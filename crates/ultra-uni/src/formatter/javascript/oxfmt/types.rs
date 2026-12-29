//! TypeScript types.

use super::super::{bare, child, types};
use crate::{
    formatter::{Doc, Formatter},
    syntax::Node,
};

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

/// `infer A extends b`, whose last type is on the next line if its start does not fit on this one.
pub fn infer<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let mut parts = node.code_children().map(|part| f.node(part));
    let name = f.concat([f.text("infer "), parts.next().unwrap_or(f.empty())]);
    match parts.next() {
        Some(constraint) => f.concat([name, f.text(" extends"), below(f, constraint)]),
        None => name,
    }
}

/// `extends a` or `= a` after the name of a type parameter.
pub fn type_parameter_part<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let keyword = node.first_child().map_or("", Node::text);
    let value = node.code_children().next();
    let value = value.map_or(f.empty(), |value| f.node(value));
    f.concat([f.text(keyword), below(f, value)])
}

fn below(f: &Formatter, value: Doc) -> Doc {
    let id = f.group_id();
    let line = f.group_with_id(id, f.indent(f.line()));
    f.concat([
        line,
        f.line_suffix_boundary(),
        f.indent_if_group_breaks(id, value),
    ])
}

/// `<A>b`, with `b` in parentheses if it needs several lines.
pub fn assertion<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let mut parts = node.code_children();
    let (Some(annotation), Some(value)) = (parts.next(), parts.next()) else {
        return super::super::pieces(f, node);
    };
    let (annotation, core) = (f.node(annotation), bare(f, value));
    let doc = f.node(value);
    let line = f.concat([annotation, doc]);
    if matches!(core.kind(), "array" | "object")
        || f.forces_break(annotation)
        || f.forces_break(doc)
    {
        return line;
    }
    let ends_with_object = child(core, "arguments")
        .and_then(|arguments| arguments.code_children().last())
        .is_some_and(|last| bare(f, last).kind() == "object");
    if ends_with_object {
        // An object that breaks stays broken, and then the value is beside the type.
        return f.concat([annotation, f.wrap_if_fits(doc, doc)]);
    }
    let lines = f.concat([
        f.flat(annotation),
        f.text("("),
        f.indent(f.concat([f.hard_line(), doc])),
        f.hard_line(),
        f.text(")"),
    ]);
    f.conditional_group([line, lines, line])
}
