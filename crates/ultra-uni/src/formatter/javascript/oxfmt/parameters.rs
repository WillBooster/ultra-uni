//! The parameters of functions.

use super::super::{child, functions, has_comments, is_field};
use crate::{formatter::Formatter, syntax::Node};

/// Whether `parameter`, the only one, is an object or an array, or has the type of one, so that its
/// brackets can stay next to the parentheses.
pub fn hugs_parameter<'a>(f: &Formatter<'a>, parameter: Node<'a>) -> bool {
    if has_comments(f, parameter)
        || has_modifier(parameter)
        || parameter
            .code_children()
            .any(|part| is_field(part, "decorator"))
    {
        return false;
    }
    let pattern = child(parameter, "pattern").unwrap_or(parameter);
    let is_pattern = |node: Node| matches!(node.kind(), "object_pattern" | "array_pattern");
    match pattern.kind() {
        "object_pattern" | "array_pattern" => child(parameter, "value").is_none_or(is_bare_value),
        "assignment_pattern" => {
            child(pattern, "left").is_some_and(is_pattern)
                && child(pattern, "right").is_some_and(is_bare_value)
        }
        "identifier" | "this" => {
            child(parameter, "value").is_none()
                && child(parameter, "type")
                    .and_then(|annotation| annotation.code_children().next())
                    .is_some_and(|annotation| annotation.kind() == "object_type")
        }
        _ => false,
    }
}

/// Whether `parameter` also declares a field of its class.
pub fn has_modifier(parameter: Node) -> bool {
    parameter.children().any(|part| {
        matches!(
            part.kind(),
            "accessibility_modifier" | "readonly" | "override" | "override_modifier"
        )
    })
}

fn is_bare_value(value: Node) -> bool {
    value.kind() == "identifier"
        || matches!(value.kind(), "object" | "array") && value.code_children().next().is_none()
}

/// Whether the object type or pattern `node` breaks its lines together with those of the
/// parameters or the declaration that it is in.
pub fn shares_lines<'a>(f: &Formatter<'a>, node: Node<'a>) -> bool {
    let Some(parent) = node.parent() else {
        return false;
    };
    let is_parameter = |node: Node| {
        matches!(
            node.kind(),
            "required_parameter" | "optional_parameter" | "formal_parameters"
        )
    };
    let is_hugged = |parameter: Node<'a>| {
        hugs_parameter(f, parameter)
            && parameter
                .parent()
                .is_some_and(|list| list.code_children().nth(1).is_none())
    };
    if node.kind() == "object_pattern" {
        return match parent.kind() {
            "variable_declarator"
            | "assignment_expression"
            | "required_parameter"
            | "optional_parameter" => true,
            // JavaScript has no node around the pattern and its default value.
            "formal_parameters" => is_hugged(node),
            "assignment_pattern" => parent.parent().is_some_and(is_parameter) && is_hugged(parent),
            _ => false,
        };
    }
    parent.parent().is_some_and(|parameter| {
        is_parameter(parameter)
            && child(parameter, "value").is_none()
            && is_hugged(parameter)
            && !is_receiver_type(parameter)
    })
}

fn is_receiver_type(parameter: Node) -> bool {
    child(parameter, "pattern").is_some_and(|pattern| pattern.kind() == "this")
        && parameter
            .parent()
            .and_then(Node::parent)
            .is_some_and(functions::is_type_signature)
}

/// Whether the object pattern `node` holds another pattern, which hides the names that it binds.
pub fn has_nested_pattern(node: Node) -> bool {
    let is_part = node.parent().is_some_and(|parent| {
        !matches!(
            parent.kind(),
            "catch_clause"
                | "required_parameter"
                | "optional_parameter"
                | "formal_parameters"
                | "assignment_pattern"
                | "object_assignment_pattern"
        )
    });
    is_part
        && node.code_children().any(|member| {
            child(member, "value")
                .is_some_and(|value| matches!(value.kind(), "object_pattern" | "array_pattern"))
        })
}
