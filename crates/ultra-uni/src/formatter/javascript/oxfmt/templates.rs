//! Template literals.

use super::super::{bare, expressions::is_substitution, has_comments};
use crate::{
    formatter::{Doc, Formatter},
    syntax::Node,
};

pub fn template<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let source = node.text();
    let mut parts = Vec::new();
    let mut end = node.start();
    let mut base = 0;
    for substitution in node.code_children().filter(is_substitution) {
        let text = &source[end - node.start()..substitution.start() - node.start()];
        parts.push(f.literal(text));
        if let Some((_, line)) = text.rsplit_once('\n') {
            base = indentation(line);
        }
        let expression = f.node(substitution);
        // Code on several lines continues from the indentation of the text around it.
        parts.push(if text.ends_with('\n') {
            f.dedent_to_root(expression)
        } else if base > 0 {
            f.dedent_to_root(f.align(base, expression))
        } else {
            expression
        });
        end = substitution.end();
    }
    parts.push(f.literal(&source[end - node.start()..]));
    f.concat(parts)
}

fn indentation(line: &str) -> usize {
    let mut width = 0;
    for c in line.chars() {
        match c {
            '\t' => width += 2 - width % 2,
            ' ' => width += 1,
            _ => break,
        }
    }
    width
}

/// `${...}`, which stays on one line if it is on one in the source.
pub fn substitution<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let contents = node.code_children().map(|child| f.node(child));
    let contents = f.concat(contents.collect::<Vec<_>>());
    let is_multiline = node.text().contains('\n') || f.forces_break(contents);
    let has_own_lines = || {
        node.code_children().next().is_some_and(|value| {
            has_comments(f, value)
                || matches!(
                    bare(f, value).kind(),
                    "ternary_expression"
                        | "sequence_expression"
                        | "as_expression"
                        | "satisfies_expression"
                        | "binary_expression"
                        | "identifier"
                        | "undefined"
                        | "member_expression"
                        | "subscript_expression"
                )
        })
    };
    let contents = if !is_multiline {
        f.flat(contents)
    } else if has_own_lines() {
        f.concat([f.indent(f.concat([f.soft_line(), contents])), f.soft_line()])
    } else {
        contents
    };
    f.group(f.concat([
        f.text("${"),
        contents,
        f.line_suffix_boundary(),
        f.text("}"),
    ]))
}
