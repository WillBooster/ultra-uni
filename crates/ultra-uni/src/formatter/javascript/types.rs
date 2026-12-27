//! TypeScript types.

use super::{
    Grouping, List, bare, child, functions, has_comments, has_token, is_field, list, lists,
};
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
        operands.extend(second.map(|second| bare(f, second)));
        let Some(first) = first.map(|first| bare(f, first)) else {
            break;
        };
        if first.kind() != node.kind() {
            operands.push(first);
            break;
        }
        current = first;
    }
    operands.reverse();
    operands
}

/// Whether a union is an object that may be missing, whose braces stay on the line.
pub fn hugs_union<'a>(f: &Formatter<'a>, node: Node<'a>) -> bool {
    is_optional_object(&operands(f, node))
}

fn is_optional_object(operands: &[Node]) -> bool {
    let mut others = operands
        .iter()
        .filter(|operand| !matches!(operand.text(), "null" | "undefined" | "void"));
    others
        .next()
        .is_some_and(|other| other.kind() == "object_type")
        && others.next().is_none()
}

pub fn union<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let operands = operands(f, node);
    if let [only] = operands[..] {
        return f.node(only);
    }
    if is_optional_object(&operands) {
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
            // A line suffix will follow the closing parenthesis.
            let inside = f
                .trailing(operand)
                .first()
                .is_some_and(|first| !f.forces_break(f.comments_after(&[*first])));
            wrap(f, doc, inside)
        } else {
            doc
        };
        if f.has_comment_line_before(operand) {
            parts.extend([comments, bar, f.align(2, doc)]);
        } else {
            parts.extend([bar, f.align(2, f.concat([comments, doc]))]);
        }
    }
    let content = f.concat(parts);
    place_union(f, node, content)
}

fn place_union<'a>(f: &Formatter<'a>, node: Node<'a>, content: Doc) -> Doc {
    let mut parent = node.parent();
    while let Some(dropped) = parent.filter(|parent| super::is_dropped(*parent)) {
        parent = dropped.parent();
    }
    let parent_kind = parent.map_or("", Node::kind);
    // These print the line break before the union and its indentation.
    let is_placed = matches!(
        parent_kind,
        "type_alias_declaration"
            | "conditional_type"
            | "parenthesized_type"
            | "tuple_type"
            | "type_arguments"
    ) || f.has_leading_comments(node);
    if is_placed {
        // A type alias breaks all lines of a union together with the one after `=`.
        return if parent_kind == "type_alias_declaration" {
            content
        } else {
            f.group(content)
        };
    }
    f.group(f.indent(f.concat([f.soft_line(), content])))
}

pub fn annotation<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    match node.code_children().next() {
        Some(value) if super::starts_with_comment_line(f, value) => {
            let below = f.indent(f.concat([f.hard_line(), f.node(value)]));
            f.concat([f.text(":"), below])
        }
        Some(value) if value.kind() == "union_type" && f.has_leading_comments(value) => {
            let below = f.indent(f.concat([f.line(), f.node(value)]));
            f.group(f.concat([f.text(":"), below]))
        }
        _ => super::pieces(f, node),
    }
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
            Some(_) if f.has_comment_line_before(operand) => {
                parts.push(f.indent(f.concat([f.text(" &"), f.hard_line(), doc])));
            }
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

/// Whether the parentheses around a type are printed.
pub fn prints_parentheses(node: Node) -> bool {
    keeps_parentheses(node) || is_intersection_in_union(node)
}

/// Whether the parentheses around a type are printed and compared. Of several pairs, only the
/// innermost can be.
pub fn keeps_parentheses(node: Node) -> bool {
    let Some(inner) = node.code_children().next().map(operand) else {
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
    if is_simple {
        return false;
    }
    let outer = outermost(node);
    let Some(parent) = outer.parent() else {
        return true;
    };
    // `(): () => A => { ... }` is hard to read.
    let is_returned = is_field(parent, "return_type")
        && matches!(inner.kind(), "function_type" | "constructor_type");
    let stands_alone = !is_returned
        && matches!(
            parent.kind(),
            "type_annotation"
                | "type_alias_declaration"
                | "type_arguments"
                | "opting_type_annotation"
        );
    // `operators::conditional` prints these itself.
    let is_nested_condition = inner.kind() == "conditional_type"
        && parent.kind() == "conditional_type"
        && matches!(outer.field_name(), Some("consequence" | "alternative"));
    !is_nested_condition
        && !is_intersection_in_union(node)
        && !(stands_alone && inner.kind() != "infer_type")
}

/// Whether `node` is `(a & b)` in `(a & b) | c`, whose parentheses are printed whether or not the
/// source has them.
fn is_intersection_in_union(node: Node) -> bool {
    node.code_children()
        .next()
        .map(operand)
        .is_some_and(|inner| inner.kind() == "intersection_type")
        && outermost(node)
            .parent()
            .is_some_and(|parent| parent.kind() == "union_type")
}

/// `node` without the unions and intersections around it that only have one operand.
fn operand(mut node: Node) -> Node {
    while is_single_operand(node)
        && let Some(inner) = node.code_children().next()
    {
        node = inner;
    }
    node
}

/// `node` with the parentheses and the unions and intersections of one operand around it.
fn outermost(mut node: Node) -> Node {
    while let Some(parent) = node
        .parent()
        .filter(|parent| parent.kind() == "parenthesized_type" || is_single_operand(*parent))
    {
        node = parent;
    }
    node
}

pub fn parenthesized<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let Some(inner) = node.code_children().next() else {
        return f.text(node.text());
    };
    let doc = f.node(inner);
    if !prints_parentheses(node) {
        return doc;
    }
    let core = super::without_dropped(inner);
    wrap(f, doc, core.kind() == "union_type" || has_comments(f, core))
}

fn wrap(f: &Formatter, doc: Doc, break_around: bool) -> Doc {
    if break_around {
        lists::parenthesized(f, doc)
    } else {
        f.concat([f.text("("), doc, f.text(")")])
    }
}

/// TypeScript ends `f<A | B>` at a line break, where the grammar goes on with comparisons.
pub fn misread_type_arguments(node: Node) -> bool {
    let is_part = |node: Node| {
        node.kind() == "sequence_expression"
            || node.kind() == "binary_expression"
                && !matches!(super::parentheses::operator(node), "&&" | "||" | "??")
    };
    if !is_part(node) || node.parent().is_some_and(is_part) {
        return false;
    }
    let mut open_count = 0;
    let mut end_of_greater = None;
    let mut stack = vec![node];
    while let Some(part) = stack.pop() {
        if part.is_extra() {
            continue;
        }
        if let Some(end) = end_of_greater.take()
            && node.text()[end - node.start()..part.start() - node.start()].contains('\n')
        {
            return true;
        }
        if is_part(part) {
            let first = stack.len();
            stack.extend(part.children());
            stack[first..].reverse();
        } else if part.kind() == "<" {
            open_count += 1;
        } else if matches!(part.kind(), ">" | ">>" | ">>>") && part.text().len() <= open_count {
            end_of_greater = Some(part.end());
        }
    }
    false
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

// code-gauge-allow duplicateLines -- angle brackets have their own separators and grouping in a type argument list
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

pub fn function_type<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    match node.kind() {
        "constructor_type" => super::pieces(f, node),
        "construct_signature" => {
            let prefix = if has_token(node, "abstract") {
                "abstract new "
            } else {
                "new "
            };
            f.concat([f.text(prefix), functions::signature(f, node, false)])
        }
        _ => functions::signature(f, node, false),
    }
}
