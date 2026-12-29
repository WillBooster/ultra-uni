//! Unary, binary, and conditional operators.

use super::{
    bare, child, has_comments, is_field, join_pieces, lists, optional, oxfmt, parentheses,
};
use crate::{
    formatter::{Doc, Formatter},
    syntax::Node,
};

pub fn unary<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let children = node.children().filter(|child| !child.is_extra());
    let parts: Vec<Doc> = children
        .map(|child| {
            if child.is_named() {
                f.node(child)
            } else if child.text().starts_with(|c: char| c.is_ascii_alphabetic()) {
                f.concat([f.text(child.text()), f.space()])
            } else {
                f.text(child.text())
            }
        })
        .collect();
    f.concat(parts)
}

pub fn sequence<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let mut expressions = Vec::new();
    let mut waiting: Vec<Node> = node.code_children().collect();
    waiting.reverse();
    while let Some(expression) = waiting.pop() {
        let inner = bare(f, expression);
        if inner.kind() == node.kind() && !has_comments(f, inner) {
            let start = waiting.len();
            waiting.extend(inner.code_children());
            waiting[start..].reverse();
        } else {
            expressions.push(f.node(expression));
        }
    }
    if f.oxfmt() {
        let owner = parentheses::context(node).map_or("", Node::kind);
        if !matches!(
            owner,
            "expression_statement" | "for_statement" | "for_clause"
        ) {
            let lines = f.join(f.concat([f.text(","), f.line()]), expressions);
            return match owner {
                "arrow_function" | "unary_expression" | "return_statement" | "throw_statement" => {
                    lines
                }
                _ => f.group(lines),
            };
        }
    }
    let rest = expressions.split_off(1);
    let rest = rest
        .into_iter()
        .map(|expression| f.concat([f.text(","), f.line(), expression]));
    expressions.push(f.indent(f.concat_iter(rest)));
    f.group(f.concat(expressions))
}

pub fn binary<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    if f.oxfmt() {
        return oxfmt::binary(f, node);
    }
    let mut parts = binary_parts(f, node);
    if !indents_itself(f, node) {
        return f.group(f.concat(parts));
    }
    // The brackets of a value at the end of the line only need more indentation if the operands
    // before it take several lines.
    let hugged = child(node, "right")
        .filter(|right| hugs_right(f, node, *right))
        .and_then(|_| parts.pop());
    let mut parts = parts.into_iter();
    let first = parts.next().unwrap_or(f.empty());
    let id = f.group_id();
    let operands = f.group_with_id(id, f.concat([first, f.indent(f.concat(parts))]));
    match hugged {
        Some(hugged) => f.group(f.concat([operands, f.indent_if_group_breaks(id, hugged)])),
        None => operands,
    }
}

/// A binary operation whose lines break together with those around it.
pub fn operands<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    if f.oxfmt() {
        return oxfmt::operands(f, node);
    }
    f.concat(binary_parts(f, node))
}

/// Whether the lines after the first need indentation, because nothing around them has it.
fn indents_itself<'a>(f: &Formatter<'a>, node: Node<'a>) -> bool {
    let mut current = node;
    while let Some(parent) = current.parent() {
        match parent.kind() {
            "parenthesized_expression" => {
                if has_comments(f, parent) {
                    return true;
                }
                if parent
                    .parent()
                    .is_some_and(|owner| owner.kind().ends_with("_statement"))
                {
                    return false;
                }
            }
            "arrow_function"
            | "return_statement"
            | "throw_statement"
            | "assignment_expression"
            | "augmented_assignment_expression"
            | "variable_declarator"
            | "pair"
            | "field_definition"
            | "template_substitution" => return false,
            "jsx_expression" => {
                return parent
                    .parent()
                    .is_some_and(|owner| owner.kind() == "jsx_element");
            }
            "unary_expression" | "await_expression" | "ternary_expression" => return false,
            "call_expression"
            | "member_expression"
            | "subscript_expression"
            | "new_expression"
            | "non_null_expression" => {
                return !matches!(
                    current.field_name(),
                    Some("function" | "object" | "constructor") | None
                );
            }
            // An argument on lines of its own is already indented.
            "arguments" => return parent.code_children().nth(1).is_some(),
            _ => return true,
        }
        current = parent;
    }
    true
}

/// The operands of `node` and of the operations that it starts with, each with its operator and
/// the line break after it.
fn binary_parts<'a>(f: &Formatter<'a>, node: Node<'a>) -> Vec<Doc> {
    let mut chain = vec![node];
    let mut first = child(node, "left");
    while let Some(left) = first {
        let left = bare(f, left);
        if left.kind() != "binary_expression"
            || has_comments(f, left)
            || !parentheses::is_flat_pair(parentheses::operator(node), parentheses::operator(left))
        {
            break;
        }
        chain.push(left);
        first = child(left, "left");
    }
    let mut parts = vec![super::optional(f, first)];
    for operation in chain.into_iter().rev() {
        let Some(right) = child(operation, "right") else {
            continue;
        };
        let stays = hugs_right(f, operation, right);
        let separator = if stays { f.space() } else { f.line() };
        let operator = f.text(parentheses::operator(operation));
        parts.push(f.concat([f.space(), operator, separator, f.node(right)]));
    }
    parts
}

/// Whether the right side of a logical operation can start at the end of the line, as in
/// `options || {`.
fn hugs_right<'a>(f: &Formatter<'a>, node: Node<'a>, right: Node<'a>) -> bool {
    if !is_logical(node) {
        return false;
    }
    if super::starts_with_comment_line(f, right) {
        return f.oxfmt() && super::jsx::is_element(oxfmt::core(f, right));
    }
    let right = bare(f, right);
    match right.kind() {
        "object" | "array" => right.code_children().next().is_some(),
        "jsx_element" | "jsx_self_closing_element" => true,
        _ => false,
    }
}

pub fn is_logical(node: Node) -> bool {
    node.kind() == "binary_expression" && matches!(parentheses::operator(node), "&&" | "||" | "??")
}

/// Whether `node` is an operation whose lines break after an operator.
pub fn is_breakable_binary<'a>(f: &Formatter<'a>, node: Node<'a>) -> bool {
    node.kind() == "binary_expression"
        && !child(node, "right").is_some_and(|right| hugs_right(f, node, right))
}

/// Whether a conditional `node` starts with an object, as in `{}.a ? b : c`.
pub fn starts_with_object(node: Node) -> bool {
    node.first_answer(
        "starts_with_object",
        |node| node.code_children().next(),
        |node| (node.kind() == "object").then_some(true),
    )
}

/// Whether `node` is `a && b ? c : d`.
pub fn has_breakable_condition<'a>(f: &Formatter<'a>, node: Node<'a>) -> bool {
    node.kind() == "ternary_expression"
        && child(node, "condition").is_some_and(|test| is_breakable_binary(f, bare(f, test)))
}

/// `a ? b : c`, and the types `A extends B ? C : D`.
///
/// A chain has one line per case, like a table:
///
/// ```js
/// const size =
///   count < 10 ? "small"
///   : count < 100 ? "medium"
///   : "large";
/// ```
pub fn conditional<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    if f.oxfmt() && !has_many_cases(f, node) {
        return oxfmt::conditional(f, node);
    }
    let doc = ungrouped_conditional(f, node, |case| condition(f, case));
    if !is_consequence(node) {
        return f.group(doc);
    }
    // On the line of the outer condition, it needs parentheses to be read.
    f.group(f.concat([
        f.if_break(f.empty(), f.text("(")),
        doc,
        f.if_break(f.empty(), f.text(")")),
    ]))
}

/// Whether each case with the indentation of the one before it would make the size of the output grow
/// quadratically.
fn has_many_cases<'a>(f: &Formatter<'a>, node: Node<'a>) -> bool {
    let next = |case: &Node<'a>| {
        child(*case, "alternative")
            .map(|alternative| bare(f, alternative))
            .filter(|next| next.kind() == node.kind())
    };
    std::iter::successors(Some(node), next)
        .nth(f.rules.line_width() / 6)
        .is_some()
}

// code-gauge-allow functionNcss -- the layouts of one kind of node, from the simplest
// code-gauge-allow functionCognitiveComplexity -- the layouts of one kind of node, from the simplest
fn ungrouped_conditional<'a>(
    f: &Formatter<'a>,
    node: Node<'a>,
    test: impl Fn(Node<'a>) -> Doc,
) -> Doc {
    let mut cases = vec![node];
    let mut last = node;
    loop {
        let Some(alternative) = child(last, "alternative") else {
            return super::pieces(f, node);
        };
        let next = bare(f, alternative);
        if next.kind() != node.kind() || has_comments(f, next) {
            break;
        }
        cases.push(next);
        last = next;
    }
    let results = cases
        .iter()
        .filter_map(|case| child(*case, "consequence"))
        .chain(child(last, "alternative"));
    if results
        .into_iter()
        .any(|result| super::jsx::is_element(bare(f, result)))
    {
        return jsx_conditional(f, &cases, test);
    }
    let alternative = super::optional(f, child(last, "alternative"));
    // The `? ` before a nested condition already indents it.
    let indents_results = !is_consequence(node) || f.has_comment_line_before(node);
    if let [case] = cases[..] {
        let results = f.concat([
            f.line(),
            f.text("? "),
            f.align(2, optional(f, child(case, "consequence"))),
            f.line(),
            f.text(": "),
            f.align(2, alternative),
        ]);
        let results = if indents_results {
            f.indent(results)
        } else {
            results
        };
        return f.concat([test(case), results]);
    }
    let mut parts = Vec::new();
    for (index, case) in cases.into_iter().enumerate() {
        let test = test(case);
        let test = if index > 0 {
            parts.extend([f.line(), f.text(": ")]);
            f.align(2, test)
        } else {
            test
        };
        let result = f.concat([
            f.line(),
            f.text("? "),
            f.align(2, optional(f, child(case, "consequence"))),
        ]);
        let result = if index > 0 || indents_results {
            f.indent(result)
        } else {
            result
        };
        parts.push(f.group(f.concat([test, result])));
    }
    parts.extend([f.line(), f.text(": "), f.align(2, alternative)]);
    f.concat(parts)
}

/// Whether `node` is what another condition of its kind results in if it holds.
fn is_consequence(mut node: Node) -> bool {
    let kind = node.kind();
    while let Some(parent) = node.parent() {
        if parent.kind() == kind {
            return is_field(node, "consequence");
        }
        if !matches!(
            parent.kind(),
            "parenthesized_expression" | "parenthesized_type"
        ) {
            return false;
        }
        node = parent;
    }
    false
}

/// The value of a `return`, `doc`, in parentheses if its condition takes several lines.
pub fn returned_conditional<'a>(f: &Formatter<'a>, node: Node<'a>, doc: Doc) -> Doc {
    let lines = f.indent(f.concat([f.hard_line(), doc]));
    let wrapped = f.concat([f.text("("), lines, f.hard_line(), f.text(")")]);
    if f.forces_break(condition(f, node)) {
        return wrapped;
    }
    let one_line_condition = f.concat([
        f.leading_comments(node),
        ungrouped_conditional(f, node, |case| f.flat(condition(f, case))),
        f.trailing_comments(node),
    ]);
    f.conditional_group([doc, one_line_condition, wrapped])
}

pub fn uses_conditional_table<'a>(f: &Formatter<'a>, node: Node<'a>) -> bool {
    !f.oxfmt()
        && matches!(node.kind(), "ternary_expression" | "conditional_type")
        && child(node, "alternative").is_some_and(|next| bare(f, next).kind() == node.kind())
}

fn condition<'a>(f: &Formatter<'a>, case: Node<'a>) -> Doc {
    match child(case, "condition") {
        Some(condition) => f.node(condition),
        None => {
            let before_mark = case
                .children()
                .take_while(|child| child.kind() != "?")
                .filter(|child| !child.is_extra());
            join_pieces(f, before_mark)
        }
    }
}

/// Conditions that choose between elements put the elements in parentheses:
///
/// ```jsx
/// ready ? (
///   <Page />
/// ) : (
///   <Spinner />
/// )
/// ```
fn jsx_conditional<'a>(
    f: &Formatter<'a>,
    cases: &[Node<'a>],
    test: impl Fn(Node<'a>) -> Doc,
) -> Doc {
    let wrapped = |result: Option<Node<'a>>| {
        let Some(result) = result else {
            return f.empty();
        };
        let doc = f.node(result);
        if matches!(bare(f, result).kind(), "null" | "undefined") {
            return doc;
        }
        lists::parenthesized_if_broken(f, doc)
    };
    let mut parts = Vec::new();
    for &case in cases {
        parts.extend([
            test(case),
            f.text(" ? "),
            wrapped(child(case, "consequence")),
            f.text(" : "),
        ]);
    }
    let last = cases.last().and_then(|case| child(*case, "alternative"));
    parts.push(wrapped(last));
    f.concat(parts)
}
