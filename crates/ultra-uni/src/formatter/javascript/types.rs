//! TypeScript types.

use super::{Grouping, List, child, has_comments, has_token, is_field, list, lists, optional};
use crate::{
    formatter::{Doc, Formatter},
    syntax::Node,
};

/// Whether a union or intersection only has an operator before its operand.
pub fn is_single_operand(node: Node) -> bool {
    matches!(node.kind(), "union_type" | "intersection_type")
        && node.code_children().nth(1).is_none()
}

/// The operands of a union or intersection, whose nodes nest to the left.
fn operands<'a>(f: &Formatter<'a>, node: Node<'a>) -> Vec<Node<'a>> {
    let mut operands = Vec::new();
    let mut current = node;
    loop {
        let mut children = current.code_children();
        let (first, second) = (children.next(), children.next());
        operands.extend(second);
        let Some(first) = first else {
            break;
        };
        if first.kind() != node.kind() || has_comments(f, first) {
            operands.push(first);
            break;
        }
        current = first;
    }
    operands.reverse();
    operands
}

/// Whether a union is an object that may be missing, whose braces stay on the line.
// code-gauge-allow functionCognitiveComplexity -- one loop that counts the operands
pub fn hugs_union(node: Node) -> bool {
    let mut has_object = false;
    let mut count = 0;
    let mut current = node;
    loop {
        let mut children = current.code_children();
        let (first, second) = (children.next(), children.next());
        for operand in [first, second].into_iter().flatten() {
            if operand.kind() == node.kind() {
                continue;
            }
            count += 1;
            if operand.kind() == "object_type" {
                if has_object {
                    return false;
                }
                has_object = true;
            } else if !matches!(operand.text(), "null" | "undefined" | "void") {
                return false;
            }
        }
        match first.filter(|first| first.kind() == node.kind()) {
            Some(first) => current = first,
            None => return has_object || count == 1,
        }
    }
}

// code-gauge-allow functionNcss -- the layouts of one kind of node, from the simplest
pub fn union<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let operands = operands(f, node);
    if let [only] = operands[..] {
        return f.node(only);
    }
    if hugs_union(node) {
        return f.join(
            f.text(" | "),
            operands.iter().map(|operand| f.node(*operand)),
        );
    }
    let mut parts = Vec::new();
    for (index, &operand) in operands.iter().enumerate() {
        let comments = f.leading_comments(operand);
        let bar = if index == 0 {
            f.if_break(f.text("| "), f.empty())
        } else {
            parts.push(f.line());
            f.text("| ")
        };
        let doc = f.node_without_leading_comments(operand);
        // As in `(a && b) || c`.
        let doc = if operand.kind() == "intersection_type" {
            f.concat([f.text("("), doc, f.text(")")])
        } else {
            doc
        };
        let operand = f.align(2, doc);
        parts.extend([comments, bar, operand]);
    }
    let content = f.concat(parts);
    // These print the line break before the union and its indentation.
    let is_placed = node.parent().is_some_and(|parent| {
        matches!(
            parent.kind(),
            "type_alias_declaration"
                | "conditional_type"
                | "parenthesized_type"
                | "tuple_type"
                | "type_arguments"
        )
    }) || f.has_comment_line_before(node);
    if is_placed {
        // A type alias breaks all lines of a union together with the one after `=`.
        let is_alias = node
            .parent()
            .is_some_and(|parent| parent.kind() == "type_alias_declaration");
        return if is_alias { content } else { f.group(content) };
    }
    f.group(f.indent(f.concat([f.soft_line(), content])))
}

pub fn intersection<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let operands = operands(f, node);
    let is_object = |operand: Node| operand.kind() == "object_type";
    let mut parts = Vec::new();
    let mut previous: Option<Node> = None;
    for operand in operands {
        let doc = f.node(operand);
        match previous {
            None => parts.push(doc),
            Some(previous) if is_object(previous) || is_object(operand) => {
                parts.extend([f.text(" & "), doc]);
            }
            Some(_) => {
                parts.push(f.indent(f.concat([f.text(" &"), f.line(), doc])));
            }
        }
        previous = Some(operand);
    }
    f.group(f.concat(parts))
}

/// Whether the parentheses around a type are printed and compared.
pub fn keeps_parentheses(node: Node) -> bool {
    let Some(inner) = node.code_children().next() else {
        return true;
    };
    let is_simple = matches!(
        inner.kind(),
        "type_identifier"
            | "nested_type_identifier"
            | "predefined_type"
            | "generic_type"
            | "object_type"
            | "array_type"
            | "tuple_type"
            | "literal_type"
            | "lookup_type"
            | "template_literal_type"
            | "this_type"
            | "parenthesized_type"
    );
    // `(): () => A => { ... }` is hard to read.
    let is_returned = node.parent().is_some_and(|parent| {
        is_field(parent, "return_type")
            && matches!(inner.kind(), "function_type" | "constructor_type")
    });
    let stands_alone = !is_returned
        && node.parent().is_some_and(|parent| {
            matches!(
                parent.kind(),
                "type_annotation"
                    | "type_alias_declaration"
                    | "type_arguments"
                    | "opting_type_annotation"
                    | "parenthesized_type"
            )
        });
    // `operators::conditional` prints these itself.
    let is_nested_condition = inner.kind() == "conditional_type"
        && node
            .parent()
            .is_some_and(|parent| parent.kind() == "conditional_type")
        && matches!(node.field_name(), Some("consequence" | "alternative"));
    !is_simple
        && !is_nested_condition
        && !is_intersection_in_union(node)
        && !(stands_alone && inner.kind() != "infer_type")
}

/// Whether `node` is `(a & b)` in `(a & b) | c`, whose parentheses are printed whether or not the
/// source has them.
fn is_intersection_in_union(node: Node) -> bool {
    let mut inner = node;
    while inner.kind() == "parenthesized_type"
        && let Some(next) = inner.code_children().next()
    {
        inner = next;
    }
    inner.kind() == "intersection_type"
        && node
            .parent()
            .is_some_and(|parent| parent.kind() == "union_type")
}

pub fn parenthesized<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let Some(inner) = node.code_children().next() else {
        return f.text(node.text());
    };
    let doc = f.node(inner);
    if !keeps_parentheses(node) && !is_intersection_in_union(node) {
        return doc;
    }
    if inner.kind() == "union_type" {
        return lists::parenthesized(f, doc);
    }
    f.concat([f.text("("), doc, f.text(")")])
}

/// TypeScript rejects a comma after the last argument.
pub fn type_arguments<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let arguments: Vec<Node> = node.code_children().collect();
    angle_brackets(f, node, &arguments, false)
}

pub fn type_parameters<'a>(f: &Formatter<'a>, node: Node<'a>, tsx: bool) -> Doc {
    let parameters: Vec<Node> = node.code_children().collect();
    let is_arrow = node
        .parent()
        .is_some_and(|parent| parent.kind() == "arrow_function");
    if tsx
        && is_arrow
        && let [only] = parameters[..]
        && child(only, "constraint").is_none()
    {
        return f.concat([f.text("<"), f.node(only), f.text(",>")]);
    }
    angle_brackets(f, node, &parameters, true)
}

fn angle_brackets<'a>(
    f: &Formatter<'a>,
    node: Node<'a>,
    items: &[Node<'a>],
    trailing_separator: bool,
) -> Doc {
    if let [only] = items
        && !has_comments(f, *only)
        && matches!(
            only.kind(),
            "object_type"
                | "predefined_type"
                | "type_identifier"
                | "nested_type_identifier"
                | "literal_type"
                | "array_type"
                | "this_type"
        )
    {
        return f.concat([f.text("<"), f.node(*only), f.text(">")]);
    }
    list(
        f,
        &List {
            node,
            open: "<",
            close: ">",
            items,
            separator: ",",
            edge: f.soft_line(),
            trailing_separator,
            grouping: Grouping::Own,
        },
    )
}

/// `(a: A) => B`, `new (a: A) => B`, and signatures in object types.
pub fn function_type<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let mut parts = Vec::new();
    if has_token(node, "abstract") {
        parts.push(f.text("abstract "));
    }
    if has_token(node, "new") {
        parts.push(f.text("new "));
    }
    if node.kind() == "call_signature" {
        return super::functions::signature(f, node, false);
    }
    parts.push(optional(f, child(node, "type_parameters")));
    let parameters = optional(f, child(node, "parameters"));
    let result = node
        .code_children()
        .find(|child| is_field(*child, "type") || is_field(*child, "return_type"));
    let arrow = f.text(if has_token(node, "=>") { " => " } else { "" });
    parts.push(super::functions::before_result(
        f,
        parameters,
        arrow,
        optional(f, result),
    ));
    f.concat(parts)
}

/// `A[]`, `A?`, and `A[B]`.
pub fn postfix<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let parts = node
        .children()
        .filter(|child| !child.is_extra())
        .map(|child| {
            if child.is_named() {
                f.node(child)
            } else {
                f.text(child.text())
            }
        });
    f.concat(parts.collect::<Vec<_>>())
}
