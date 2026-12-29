//! Binary, conditional, and type operators.

use super::{
    super::{
        bare, child, has_comments, join_pieces, jsx, lists, operators, optional, parentheses,
        starts_with_comment_line, unparenthesized,
    },
    assignments::is_indented_value,
    is_callee, is_object,
};
use crate::{
    formatter::{Doc, Formatter},
    syntax::Node,
};

pub fn binary<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let parts = binary_parts(f, node);
    let parent = parentheses::context(node);
    // The parentheses around these indent all lines.
    if parent.is_some_and(|parent| parent.kind() == "unary_expression")
        || is_object(node)
        || is_callee(node)
        || is_condition(node)
    {
        return f.concat(parts);
    }
    let inlines = |operation: Node<'a>| !operators::is_breakable_binary(f, operation);
    let is_flat = parent.is_some_and(indents)
        || if inlines(node) {
            chain(f, node).into_iter().all(inlines)
        } else {
            is_indented_value(node)
        };
    if is_flat {
        return f.group(f.concat(parts));
    }
    let mut parts = parts;
    let element = child(node, "right")
        .filter(|right| jsx::is_element(super::core(f, *right)))
        .and_then(|_| parts.pop());
    let rest = parts.split_off(1);
    let id = f.group_id();
    let operands = f.concat([f.concat(parts), f.indent(f.concat(rest))]);
    let operands = f.group_with_id(id, operands);
    match element {
        Some(element) => f.group(f.concat([operands, f.indent_if_group_breaks(id, element)])),
        None => operands,
    }
}

pub fn sequence<'a>(f: &Formatter<'a>, node: Node<'a>, expressions: Vec<Doc>) -> Doc {
    let lines = f.join(f.concat([f.text(","), f.line()]), expressions);
    match parentheses::context(node).map_or("", Node::kind) {
        "arrow_function" | "unary_expression" | "return_statement" | "throw_statement" => lines,
        "expression_statement" | "for_statement" | "for_clause" => f.group(f.indent(lines)),
        _ => f.group(lines),
    }
}

/// Whether `node` is in the parentheses of a statement such as `if`, which indent its lines and
/// break them together.
fn is_condition(node: Node) -> bool {
    parentheses::context(node).is_some_and(|parent| parent.kind() == "parenthesized_expression")
}

/// Whether `parent` indents the lines after the first one of an operation in it.
fn indents(parent: Node) -> bool {
    match parent.kind() {
        "return_statement"
        | "throw_statement"
        | "yield_expression"
        | "for_statement"
        | "for_clause"
        | "template_substitution"
        | "arrow_function" => true,
        "jsx_expression" => parent
            .parent()
            .is_some_and(|owner| owner.kind() != "jsx_element"),
        "ternary_expression" => !parentheses::context(parent).is_some_and(|owner| {
            matches!(
                owner.kind(),
                "return_statement"
                    | "throw_statement"
                    | "arguments"
                    | "call_expression"
                    | "new_expression"
            )
        }),
        "arguments" => {
            parent.code_children().nth(1).is_none()
                && parent
                    .parent()
                    .and_then(|call| child(call, "function"))
                    .is_some_and(|function| function.text() == "Boolean")
        }
        _ => false,
    }
}

/// A binary operation whose lines break together with those around it.
pub fn operands<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    f.concat(binary_parts(f, node))
}

/// `node` and the operations that it starts with, from left to right.
fn chain<'a>(f: &Formatter<'a>, node: Node<'a>) -> Vec<Node<'a>> {
    let mut chain = vec![node];
    while let Some(left) = child(chain[chain.len() - 1], "left") {
        let left = bare(f, left);
        if left.kind() != "binary_expression"
            || has_comments(f, left)
            || !parentheses::is_flat_pair(parentheses::operator(node), parentheses::operator(left))
        {
            break;
        }
        chain.push(left);
    }
    chain.reverse();
    chain
}

/// The first operand of `node`, and the others with their operators and the line breaks after them.
fn binary_parts<'a>(f: &Formatter<'a>, node: Node<'a>) -> Vec<Doc> {
    let mut operands = Vec::new();
    push_operands(f, node, None, &mut operands);
    let mut parts = Vec::new();
    for (operation, right) in operands {
        let Some(operation) = operation else {
            parts.push(f.group(f.node(right)));
            continue;
        };
        let separator = if operators::is_breakable_binary(f, operation) {
            f.line()
        } else {
            f.space()
        };
        let operator = f.text(parentheses::operator(operation));
        let doc = f.node(right);
        let doc = if jsx::is_element(super::core(f, right)) && starts_with_comment_line(f, right) {
            f.concat([
                f.text("("),
                f.indent(f.concat([f.hard_line(), doc])),
                f.hard_line(),
                f.text(")"),
            ])
        } else {
            doc
        };
        let part = f.concat([f.space(), operator, separator, doc]);
        parts.push(if stands_alone(f, operation) {
            f.group(part)
        } else {
            part
        });
    }
    parts
}

/// Collects the operands of `node`, each with the operation whose operator is before it. `outer` is
/// that of the first one.
fn push_operands<'a>(
    f: &Formatter<'a>,
    node: Node<'a>,
    outer: Option<Node<'a>>,
    operands: &mut Vec<(Option<Node<'a>>, Node<'a>)>,
) {
    let chain = chain(f, node);
    operands.extend(child(chain[0], "left").map(|left| (outer, left)));
    for operation in chain {
        let Some(right) = child(operation, "right") else {
            continue;
        };
        let inner = unparenthesized(f, right);
        if inner.index() != right.index()
            && operators::is_logical(inner)
            && parentheses::operator(inner) == parentheses::operator(operation)
        {
            push_operands(f, inner, Some(operation), operands);
        } else {
            operands.push((Some(operation), right));
        }
    }
}

/// Whether no operation of the same kind is beside `operation`, so that it needs no line break if
/// what is before it has one.
fn stands_alone<'a>(f: &Formatter<'a>, operation: Node<'a>) -> bool {
    let is_logical = operators::is_logical(operation);
    let is_same = |other: Node| {
        other.kind() == "binary_expression" && operators::is_logical(other) == is_logical
    };
    let is_same_operand = |field: &str| {
        child(operation, field).is_some_and(|operand| is_same(unparenthesized(f, operand)))
    };
    !(is_logical && is_condition(operation))
        && !parentheses::context(operation).is_some_and(is_same)
        && !is_same_operand("left")
        && !is_same_operand("right")
}

/// `a ? b : c`, and the types `A extends B ? C : D`.
pub fn conditional<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let place = Place::of(node);
    let is_jsx = is_jsx_choice(f, node);
    let doc = f.concat([
        condition(f, node),
        if is_jsx {
            elements(f, node)
        } else {
            let results = results(f, node);
            match place {
                Place::Alone | Place::Condition => f.indent(results),
                Place::Consequence | Place::Alternative => results,
            }
        },
    ]);
    if matches!(place, Place::Consequence | Place::Alternative) {
        return doc;
    }
    if is_object(node) && !is_jsx && !indents_chain(node) {
        return f.group(f.concat([doc, f.soft_line()]));
    }
    f.group(doc)
}

/// Where a conditional stands in another one.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    Alone,
    Condition,
    Consequence,
    Alternative,
}

impl Place {
    fn of(node: Node) -> Self {
        let mut outer = parentheses::outermost(node);
        while let Some(parent) = outer
            .parent()
            .filter(|parent| parent.kind() == "parenthesized_type")
        {
            outer = parent;
        }
        if outer
            .parent()
            .is_none_or(|parent| parent.kind() != node.kind())
        {
            return Self::Alone;
        }
        match outer.field_name() {
            Some("consequence") => Self::Consequence,
            Some("alternative") => Self::Alternative,
            _ => Self::Condition,
        }
    }
}

/// Whether the parentheses around a conditional that starts a chain have lines of their own.
fn indents_chain(node: Node) -> bool {
    let mut current = parentheses::outermost(node);
    let start = current;
    while let Some(parent) = current.parent() {
        let is_link = matches!(parent.kind(), "member_expression" | "subscript_expression")
            && super::is_field(current, "object")
            || parent.kind() == "call_expression" && super::is_field(current, "function")
            || parent.kind() == "non_null_expression";
        if !is_link {
            break;
        }
        current = parentheses::outermost(parent);
    }
    if let Some(parent) = current.parent().filter(|parent| {
        parent.kind() == "new_expression" && super::is_field(current, "constructor")
            || matches!(parent.kind(), "as_expression" | "satisfies_expression")
    }) {
        current = parentheses::outermost(parent);
    }
    current.index() != start.index()
        && current.parent().is_some_and(|parent| match parent.kind() {
            "variable_declarator" => super::is_field(current, "value"),
            "assignment_expression" | "augmented_assignment_expression" => {
                super::is_field(current, "right")
            }
            "return_statement" | "throw_statement" | "unary_expression" | "yield_expression"
            | "await_expression" => true,
            _ => false,
        })
}

fn condition<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let doc = match child(node, "condition") {
        Some(condition) => f.node(condition),
        None => {
            let before_mark = node
                .children()
                .take_while(|child| child.kind() != "?")
                .filter(|child| !child.is_extra());
            join_pieces(f, before_mark)
        }
    };
    if Place::of(node) == Place::Alternative {
        f.align(2, doc)
    } else {
        doc
    }
}

fn results<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let consequence = child(node, "consequence");
    let doc = f.align(2, optional(f, consequence));
    let is_nested = consequence.is_some_and(|it| bare(f, it).kind() == node.kind());
    let doc = if is_nested {
        // On the line of the outer condition, it needs parentheses to be read.
        f.concat([
            f.if_break(f.empty(), f.text("(")),
            doc,
            f.if_break(f.empty(), f.text(")")),
        ])
    } else {
        doc
    };
    f.concat([
        f.line(),
        f.text("? "),
        doc,
        f.line(),
        f.text(": "),
        f.align(2, optional(f, child(node, "alternative"))),
    ])
}

/// Whether `node` belongs to a conditional that chooses between elements.
fn is_jsx_choice<'a>(f: &Formatter<'a>, node: Node<'a>) -> bool {
    node.kind() == "ternary_expression"
        && node.first_answer("is_jsx_choice", parentheses::context, |conditional| {
            (Place::of(conditional) == Place::Alone).then(|| has_elements(f, conditional))
        })
}

fn has_elements<'a>(f: &Formatter<'a>, conditional: Node<'a>) -> bool {
    let mut waiting = vec![conditional];
    while let Some(conditional) = waiting.pop() {
        for part in conditional.code_children() {
            let part = bare(f, part);
            if jsx::is_element(part) {
                return true;
            }
            if part.kind() == "ternary_expression" {
                waiting.push(part);
            }
        }
    }
    false
}

/// The results of a condition that chooses between elements, which are in parentheses:
///
/// ```jsx
/// ready ? (
///   <Page />
/// ) : (
///   <Spinner />
/// )
/// ```
fn elements<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let result = |field: &str| {
        let Some(result) = child(node, field) else {
            return f.empty();
        };
        let doc = f.node(result);
        let kind = bare(f, result).kind();
        if kind == "null"
            || bare(f, result).text() == "undefined"
            || kind == "ternary_expression" && field == "alternative"
        {
            return doc;
        }
        lists::parenthesized_if_broken(f, doc)
    };
    f.concat([
        f.text(" ? "),
        result("consequence"),
        f.text(" : "),
        result("alternative"),
    ])
}

/// Whether the parentheses around `node` have lines of their own if it takes several.
pub fn indents_in_parentheses(node: Node) -> bool {
    match node.kind() {
        "binary_expression" => {
            is_object(node)
                || is_callee(node)
                || parentheses::context(node).is_some_and(|it| it.kind() == "unary_expression")
        }
        "as_expression" | "satisfies_expression" | "await_expression" => {
            is_object(node) || is_callee(node)
        }
        "ternary_expression" => indents_chain(node) || Place::of(node) == Place::Condition,
        "sequence_expression" => parentheses::context(node).is_some_and(|parent| {
            matches!(
                parent.kind(),
                "arrow_function" | "unary_expression" | "return_statement" | "throw_statement"
            )
        }),
        _ => jsx::is_element(node),
    }
}

/// Whether `node` is the `await a` of `await (await a).b()`, whose parentheses have lines of their
/// own as soon as the rest of the outer value has several.
pub fn breaks_with_outer_await(node: Node) -> bool {
    if node.kind() != "await_expression" || !(is_object(node) || is_callee(node)) {
        return false;
    }
    let start = parentheses::outermost(node).start();
    std::iter::successors(node.parent(), |outer| outer.parent())
        .find(|outer| outer.start() < start)
        .is_some_and(|outer| outer.kind() == "await_expression")
}
