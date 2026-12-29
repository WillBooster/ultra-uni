//! TypeScript types.

use super::{
    Grouping, List, bare, child, functions, has_comments, has_token, is_field, list, lists, oxfmt,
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
    is_optional_object(f, &operands(f, node))
}

fn is_optional_object<'a>(f: &Formatter<'a>, operands: &[Node<'a>]) -> bool {
    if f.oxfmt() {
        return oxfmt::is_optional_object(operands)
            && !operands.iter().any(|&operand| has_comments(f, operand));
    }
    let mut others = operands
        .iter()
        .filter(|operand| !matches!(operand.text(), "null" | "undefined" | "void"));
    others
        .next()
        .is_some_and(|other| other.kind() == "object_type")
        && others.next().is_none()
}

// code-gauge-allow functionCognitiveComplexity -- the layouts of one kind of node, from the simplest
pub fn union<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let operands = operands(f, node);
    if let [only] = operands[..] {
        return f.node(only);
    }
    if is_optional_object(f, &operands) {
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
            if f.oxfmt() && f.has_comment_line_before(operand) && f.blank_lines_before(operand) > 0
            {
                parts.push(f.hard_line());
            }
            parts.push(f.line());
            f.text("| ")
        };
        let doc = f.node_without_leading_comments(operand);
        // As in `(a && b) || c`.
        let doc = if operand.kind() == "intersection_type" && !f.oxfmt() {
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
    let mut outer = node;
    while let Some(dropped) = outer
        .parent()
        .filter(|parent| super::is_dropped(*parent) || f.oxfmt() && oxfmt_drops(*parent))
    {
        outer = dropped;
    }
    let parent = outer.parent();
    let parent_kind = parent.map_or("", Node::kind);
    if f.oxfmt()
        && parent_kind == "tuple_type"
        && parent.is_some_and(|tuple| tuple.code_children().nth(1).is_some())
    {
        return f.group(lists::parenthesized_if_broken(f, content));
    }
    let is_result = matches!(outer.field_name(), Some("consequence" | "alternative"));
    // These print the line break before the union and its indentation.
    let is_placed = matches!(
        parent_kind,
        "type_alias_declaration"
            | "conditional_type"
            | "parenthesized_type"
            | "tuple_type"
            | "type_arguments"
    ) && !(f.oxfmt() && parent_kind == "conditional_type" && !is_result)
        || f.has_leading_comments(node);
    if is_placed {
        // A type alias breaks all lines of a union together with the one after `=`.
        // So do the parentheses of the profile.
        return if parent_kind == "type_alias_declaration"
            || f.oxfmt() && parent_kind == "parenthesized_type"
        {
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
    let mut is_indented = false;
    for (index, operand) in operands.into_iter().enumerate() {
        let doc = f.node(operand);
        match previous {
            None => parts.push(doc),
            Some(_) if f.has_comment_line_before(operand) => {
                parts.push(f.indent(f.concat([f.text(" &"), f.hard_line(), doc])));
            }
            Some(previous) if is_object(previous) || is_object(operand) => {
                if is_object(previous) != is_object(operand) {
                    is_indented = f.oxfmt() && index > 1;
                }
                parts.push(f.text(" & "));
                parts.push(if is_indented { f.indent(doc) } else { doc });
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

/// Whether the `oxfmt` profile leaves out the parentheses `node` that the default one keeps.
pub fn oxfmt_drops(node: Node) -> bool {
    if node.kind() != "parenthesized_type" {
        return false;
    }
    let (Some(inner), Some(parent)) = (
        node.code_children().next().map(operand),
        outermost(node).parent(),
    ) else {
        return false;
    };
    let is_function = matches!(inner.kind(), "function_type" | "constructor_type");
    let is_operation = matches!(
        inner.kind(),
        "union_type" | "intersection_type" | "type_query" | "index_type_query"
    );
    let is_conditional = inner.kind() == "conditional_type";
    match parent.kind() {
        "as_expression"
        | "satisfies_expression"
        | "default_type"
        | "type_predicate"
        | "tuple_type" => is_function || is_operation || is_conditional,
        "constraint" => is_function || is_operation,
        "type_annotation" => is_function && !is_returned_function(inner),
        "conditional_type" => {
            is_operation
                || is_function
                    && super::is_field(outermost(node), "right")
                    && !ends_with_constraint(inner)
        }
        _ => false,
    }
}

/// Whether `function` is a type like `() => infer A extends b`, whose end reads as a condition.
fn ends_with_constraint(function: Node) -> bool {
    function
        .code_children()
        .last()
        .is_some_and(|result| match result.kind() {
            "infer_type" => result.code_children().nth(1).is_some(),
            kind => kind == "type_predicate",
        })
}

/// Whether the `oxfmt` profile has parentheses around `node` that the source does not have.
pub fn oxfmt_adds(node: Node) -> bool {
    (is_marked(node) || is_intersection_operand(node))
        && node
            .parent()
            .is_some_and(|parent| parent.kind() != "parenthesized_type")
}

/// Whether `node` is `a & b` in `(a & b) | c`.
fn is_intersection_operand(node: Node) -> bool {
    node.kind() == "intersection_type"
        && !is_single_operand(node)
        && outermost(node)
            .parent()
            .is_some_and(|parent| parent.kind() == "union_type" && !is_single_operand(parent))
}

/// Whether the safety check compares the parentheses `node` in the output of the `oxfmt` profile.
pub fn oxfmt_keeps(node: Node) -> bool {
    !oxfmt_drops(node)
        && !node
            .code_children()
            .next()
            .map(operand)
            .is_some_and(is_marked)
}

/// Whether the `oxfmt` profile has parentheses around `node` in any case.
fn is_marked(node: Node) -> bool {
    is_queried_owner(node) || is_returned_function(node) || is_conditional_constraint(node)
}

/// Whether `node` is the condition of `<T extends (A extends B ? C : D)>`.
fn is_conditional_constraint(node: Node) -> bool {
    node.kind() == "conditional_type"
        && outermost(node)
            .parent()
            .is_some_and(|parent| parent.kind() == "constraint")
}

/// Whether `node` is the `() => a` of `(): (() => a) => { … }`.
fn is_returned_function(node: Node) -> bool {
    node.kind() == "function_type"
        && outermost(node).parent().is_some_and(|parent| {
            is_field(parent, "return_type")
                && parent
                    .parent()
                    .is_some_and(|owner| owner.kind() == "arrow_function")
        })
}

/// Whether `node` is the `typeof a` of `(typeof a)[]` or `(typeof a)[b]`.
fn is_queried_owner(node: Node) -> bool {
    if node.kind() != "type_query" {
        return false;
    }
    let outer = outermost(node);
    outer.parent().is_some_and(|parent| {
        matches!(parent.kind(), "array_type" | "lookup_type")
            && parent
                .code_children()
                .next()
                .is_some_and(|owner| owner.start() == outer.start())
    })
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

/// `K in T` between the brackets of a mapped type.
pub fn mapped_clause<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let clause = super::pieces(f, node);
    if f.oxfmt() {
        f.group(lists::bracketed(f, f.empty(), clause, f.empty()))
    } else {
        clause
    }
}

pub fn parenthesized<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let Some(inner) = node.code_children().next() else {
        return f.text(node.text());
    };
    let doc = f.node(inner);
    if !prints_parentheses(node) || f.oxfmt() && oxfmt_drops(node) {
        return doc;
    }
    let core = super::without_dropped(inner);
    let is_checked = f.oxfmt()
        && core.kind() == "conditional_type"
        && outermost(node).parent().is_some_and(|parent| {
            parent.kind() == "conditional_type"
                && !matches!(
                    outermost(node).field_name(),
                    Some("consequence" | "alternative")
                )
        });
    wrap(
        f,
        doc,
        core.kind() == "union_type" || is_checked || has_comments(f, core),
    )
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

fn angle_brackets<'a>(
    f: &Formatter<'a>,
    node: Node<'a>,
    items: &[Node<'a>],
    trailing_separator: bool,
) -> Doc {
    let stays_on_line = |only: Node<'a>| {
        if f.oxfmt() && node.kind() == "type_arguments" {
            return oxfmt::hugs_type_argument(f, node, only);
        }
        matches!(
            only.kind(),
            "object_type"
                | "predefined_type"
                | "type_identifier"
                | "nested_type_identifier"
                | "literal_type"
                | "array_type"
                | "this_type"
        )
    };
    if let [only] = items
        && !has_comments(f, *only)
        && stays_on_line(*only)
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
