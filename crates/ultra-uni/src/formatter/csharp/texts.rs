//! String literals.

use crate::{
    formatter::{Doc, Formatter},
    syntax::Node,
};

/// A token as written. The lines of a raw string follow the indentation of the code.
pub fn literal<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let text = node.text();
    if !text.contains('\n') {
        return f.text(text);
    }
    if !matches!(
        node.kind(),
        "raw_string_literal" | "interpolated_string_expression"
    ) {
        return f.concat([f.line_suffix_boundary(), f.hugged_literal(text)]);
    }
    let Some(lines) = raw_lines(text) else {
        return f.concat([f.line_suffix_boundary(), f.hugged_literal(text)]);
    };
    let mut lines = lines.into_iter();
    let first = f.text(lines.next().unwrap_or_default());
    let newline = f.literal_line();
    let rest = lines.map(|line| {
        if line.is_empty() {
            newline
        } else {
            f.concat([newline, f.literal(line)])
        }
    });
    // A comment that waits for the end of the line would go into the text.
    let block = f.concat([
        f.line_suffix_boundary(),
        f.hanging_indent(f.concat([first, f.concat(rest.collect::<Vec<_>>())])),
    ]);
    // Its line breaks do not make the code around it take more lines.
    f.conditional_group([block])
}

/// Whether the elements of a list need a line each because one of them has a string on several
/// lines: behind the end of a text, the start of the next element is hard to see.
pub fn separates(elements: &[Node]) -> bool {
    elements.len() > 1 && elements.iter().any(|element| has_multiline(*element))
}

/// Whether `node` has a string on several lines.
pub fn has_multiline(node: Node) -> bool {
    let text = node.text();
    if !text.contains('\n') || !text.contains('"') {
        return false;
    }
    let mut nodes = vec![node];
    while let Some(node) = nodes.pop() {
        if is_multiline(node) {
            return true;
        }
        nodes.extend(node.children().filter(|child| child.text().contains('\n')));
    }
    false
}

/// Whether `node` is a string on several lines.
pub fn is_multiline(node: Node) -> bool {
    matches!(
        node.kind(),
        "raw_string_literal" | "verbatim_string_literal" | "interpolated_string_expression"
    ) && node.text().contains('\n')
}

/// What decides the value of a raw string literal on several lines.
pub fn raw_value(text: &str) -> Option<String> {
    raw_lines(text).map(|lines| lines.join("\n"))
}

/// The lines of a raw string literal without the indentation of its closing quotes, which the
/// compiler removes, or `None` if `text` is something else.
fn raw_lines(text: &str) -> Option<Vec<&str>> {
    let body = text.trim_start_matches('$');
    if !body.starts_with("\"\"\"") {
        return None;
    }
    let (first, content) = text.split_once('\n')?;
    let first = first.trim_end();
    // An interpolated expression on several lines has an indentation of its own.
    if !first.ends_with('"') || has_long_interpolation(text) {
        return None;
    }
    let last = content.rsplit('\n').next()?;
    let indentation = &last[..last.len() - last.trim_start_matches([' ', '\t']).len()];
    let lines = content.split('\n').map(|line| {
        // The compiler accepts a shorter line only if it is blank.
        match line.strip_prefix(indentation) {
            Some(rest) => Some(rest),
            None if line.trim().is_empty() => Some(""),
            None => None,
        }
    });
    std::iter::once(Some(first)).chain(lines).collect()
}

/// Whether an interpolation of `text` seems to have a line break in it.
fn has_long_interpolation(text: &str) -> bool {
    let braces = text.len() - text.trim_start_matches('$').len();
    if braces == 0 {
        return false;
    }
    text.lines().any(|line| {
        let count = |mark: char| line.matches(mark).count();
        count('{') != count('}')
    })
}
