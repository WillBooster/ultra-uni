//! TypeScript types.

use super::super::{bare, child, types};
use crate::{formatter::Formatter, syntax::Node};

/// Whether `operands` are those of a union of an object or a name and otherwise only `null` and
/// `void`.
pub fn is_optional_object(operands: &[Node]) -> bool {
    let mut others = operands
        .iter()
        .filter(|operand| !matches!(operand.text(), "null" | "void"));
    others.next().is_some_and(|other| {
        matches!(
            other.kind(),
            "object_type" | "generic_type" | "type_identifier" | "nested_type_identifier"
        )
    }) && others.next().is_none()
}

/// Whether `only`, the one type in `arguments`, starts and ends on the lines of their brackets.
pub fn hugs_type_argument<'a>(f: &Formatter<'a>, arguments: Node<'a>, only: Node<'a>) -> bool {
    stays_on_line(f, bare(f, only)) && (only.kind() == "object_type" || !types_arrow(arguments))
}

fn stays_on_line<'a>(f: &Formatter<'a>, only: Node<'a>) -> bool {
    matches!(
        only.kind(),
        "object_type"
            | "predefined_type"
            | "type_identifier"
            | "nested_type_identifier"
            | "literal_type"
            | "template_literal_type"
            | "this_type"
    ) || only.kind() == "union_type" && types::hugs_union(f, only)
}

/// Whether `arguments` belong to the type of a variable that gets an arrow function.
fn types_arrow(arguments: Node) -> bool {
    arguments
        .parent()
        .filter(|reference| reference.kind() == "generic_type")
        .and_then(Node::parent)
        .filter(|annotation| annotation.kind() == "type_annotation")
        .and_then(Node::parent)
        .filter(|declarator| declarator.kind() == "variable_declarator")
        .and_then(|declarator| child(declarator, "value"))
        .is_some_and(|value| value.kind() == "arrow_function")
}
