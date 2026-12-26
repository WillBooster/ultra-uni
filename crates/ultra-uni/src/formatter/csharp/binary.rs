//! Binary expressions and patterns that share an operator precedence.

use super::{directives, expressions::is_indented};
use crate::{
    formatter::{
        Doc, Formatter,
        layouts::{self, TextPart},
        nodes::{has_comments, part},
    },
    syntax::Node,
};

/// The operands of operators of the same precedence.
pub fn print<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let (first, operations) = operations(f, node);
    let is_text = operator(node) == "+"
        && first
            .into_iter()
            .chain(operations.iter().map(|(_, right)| *right))
            .any(is_string);
    let mut previous = first;
    let operands = operations.into_iter().map(|(operator, right)| {
        let starts_line = previous.is_some_and(|previous| {
            is_string(previous) && (previous.text().ends_with("\\n\"") || is_string(right))
        });
        previous = Some(right);
        let mark = f.text(operator);
        let comments = f.comments_in(f.start_with_comments(right)..right.start());
        let has_directive = comments.iter().any(|it| directives::is_mark(it.text()));
        // The operator after the comment, so that the comment is not between it and its operand.
        if f.has_comment_line_before(right) && !has_directive {
            TextPart {
                operator: f.concat([f.leading_comments(right), mark]),
                operand: f.node_without_leading_comments(right),
                starts_line: true,
            }
        } else {
            TextPart {
                operator: mark,
                operand: part(f, right),
                starts_line,
            }
        }
    });
    let operands: Vec<TextPart> = operands.collect();
    let first = first.map_or(f.empty(), |first| part(f, first));
    let doc = if is_text {
        layouts::text_operands(f, first, operands)
    } else {
        let operands = operands
            .into_iter()
            .map(|part| (part.operator, part.operand));
        layouts::operands(f, first, operands)
    };
    f.group(if is_indented(node) {
        doc
    } else {
        f.indent(doc)
    })
}

/// The first operand of `node`, and the others with the operators before them. Both the operators
/// that group to the left and `??`, which groups to the right, read as a list.
type Operations<'a> = (Option<Node<'a>>, Vec<(&'a str, Node<'a>)>);

fn operations<'a>(f: &Formatter<'a>, node: Node<'a>) -> Operations<'a> {
    let level = precedence(node);
    let continues = |next: Node<'a>| {
        next.kind() == node.kind() && precedence(next) == level && !has_comments(f, next)
    };
    let mut operations = Vec::new();
    let mut current = node;
    if operator(node) == "??" {
        let first = node.field("left");
        while let Some(right) = current.field("right") {
            if !continues(right) {
                operations.push(("??", right));
                break;
            }
            operations.extend(right.field("left").map(|left| ("??", left)));
            current = right;
        }
        return (first, operations);
    }
    loop {
        operations.extend(
            current
                .field("right")
                .map(|right| (operator(current), right)),
        );
        match current.field("left") {
            Some(left) if continues(left) => current = left,
            first => {
                operations.reverse();
                return (first, operations);
            }
        }
    }
}

fn is_string(node: Node) -> bool {
    matches!(
        node.kind(),
        "string_literal"
            | "interpolated_string_expression"
            | "verbatim_string_literal"
            | "raw_string_literal"
    )
}

fn operator<'a>(node: Node<'a>) -> &'a str {
    node.field("operator").map_or("", Node::kind)
}

/// Operators of the same level read as a list. Comparisons do not chain.
fn precedence(node: Node) -> u32 {
    match operator(node) {
        "??" => 0,
        "||" | "or" => 1,
        "&&" | "and" => 2,
        "|" => 3,
        "^" => 4,
        "&" => 5,
        "+" | "-" => 6,
        "*" | "/" | "%" => 7,
        _ => node.start() as u32 + 8,
    }
}
