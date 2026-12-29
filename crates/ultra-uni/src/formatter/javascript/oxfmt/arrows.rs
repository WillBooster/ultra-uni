//! Arrow functions.

use super::{
    super::{
        bare, child, expressions, functions::ArrowPlace, has_token, jsx, operators, optional,
        parentheses, pieces, starts_with_comment_line, unparenthesized,
    },
    is_callee, is_field_of,
};
use crate::{
    formatter::{Doc, Formatter},
    syntax::Node,
};

// code-gauge-allow functionNcss -- the layouts of one kind of node, from the simplest
pub fn arrow<'a>(f: &Formatter<'a>, node: Node<'a>, place: ArrowPlace) -> Doc {
    let arrows = arrows(f, node, place);
    let last = arrows[arrows.len() - 1];
    let Some(body) = child(last, "body") else {
        return pieces(f, node);
    };
    if arrows.len() > 1 {
        return chain(f, &arrows, body, place);
    }
    let is_hugged = place == ArrowPlace::Hugged;
    let head = head(f, node);
    let head = f.concat([if is_hugged { f.flat(head) } else { head }, f.text(" =>")]);
    let doc = f.node(body);
    let core = super::core(f, body);
    if starts_with_comment_line(f, body) {
        let below = f.indent(f.concat([f.hard_line(), doc]));
        if jsx::is_element(core) {
            return f.concat([head, f.text(" ("), below, f.hard_line(), f.text(")")]);
        }
        let end = if is_hugged { f.hard_line() } else { f.empty() };
        return f.concat([head, below, end]);
    }
    if hugs_body(core) {
        return f.concat([head, f.space(), doc]);
    }
    let end = if is_hugged || is_in_jsx(node) {
        f.soft_line()
    } else {
        f.empty()
    };
    let below = f.indent(f.concat([f.line(), in_parentheses(f, core, doc)]));
    f.concat([head, f.group(f.concat([below, end]))])
}

/// `node` and the arrow functions that it returns one after the other.
fn arrows<'a>(f: &Formatter<'a>, node: Node<'a>, place: ArrowPlace) -> Vec<Node<'a>> {
    let mut arrows = vec![node];
    let mut last = node;
    while let Some(body) = child(last, "body") {
        let next = bare(f, body);
        if next.kind() != "arrow_function"
            || f.has_trailing_comments(next)
            || f.has_dangling_comments(next)
            || place == ArrowPlace::Hugged && f.has_comment_line_before(next)
        {
            break;
        }
        arrows.push(next);
        last = next;
    }
    arrows
}

/// The parts of an arrow function before the arrow.
pub fn head<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let start = if has_token(node, "async") {
        f.text("async ")
    } else {
        f.empty()
    };
    let signature = match child(node, "parameter") {
        Some(parameter) => {
            let doc = f.node(parameter);
            if super::is_in_test_call(f, node) {
                f.concat([f.text("("), doc, f.text(")")])
            } else {
                super::super::lists::bracketed(f, f.text("("), doc, f.text(")"))
            }
        }
        None => f.concat([
            optional(f, child(node, "type_parameters")),
            optional(f, child(node, "parameters")),
            optional(f, child(node, "return_type")),
        ]),
    };
    f.group(f.concat([start, signature]))
}

/// Whether the body starts on the line of the arrow even if it does not fit there.
fn hugs_body(body: Node) -> bool {
    matches!(
        body.kind(),
        "statement_block" | "object" | "array" | "sequence_expression"
    ) || jsx::is_element(body)
        || expressions::is_template(body)
            && expressions::is_multiline_template(body)
            && !super::starts_line(body)
}

/// A conditional body on the line of the arrow is in parentheses.
fn in_parentheses(f: &Formatter, body: Node, doc: Doc) -> Doc {
    if body.kind() != "ternary_expression" || operators::starts_with_object(body) {
        return doc;
    }
    f.concat([
        f.if_break(f.empty(), f.text("(")),
        doc,
        f.if_break(f.empty(), f.text(")")),
    ])
}

fn is_in_jsx(node: Node) -> bool {
    parentheses::context(node).is_some_and(|parent| parent.kind() == "jsx_expression")
}

/// `(a) => (b) => c`, whose heads get a line each if they do not fit on one.
// code-gauge-allow functionCognitiveComplexity -- a flat list of the parts of one layout
fn chain<'a>(f: &Formatter<'a>, arrows: &[Node<'a>], body: Node<'a>, place: ArrowPlace) -> Doc {
    let node = arrows[0];
    let is_hugged = place == ArrowPlace::Hugged;
    let is_callee = is_callee(node);
    let core = unparenthesized(f, body);
    let has_body_below = !matches!(
        core.kind(),
        "statement_block" | "object" | "array" | "sequence_expression"
    ) && !jsx::is_element(core)
        || starts_with_comment_line(f, body);
    let heads = heads(f, arrows, is_hugged, is_callee || is_value(node));
    let id = f.group_id();
    let heads = if is_callee && has_body_below || is_last_value(node) {
        f.group_with_id(id, f.concat([f.break_parent(), heads]))
    } else {
        f.group_with_id(id, heads)
    };
    let doc = in_parentheses(f, core, f.node(body));
    let tail = if has_body_below {
        let end = if is_in_jsx(node) {
            f.soft_line()
        } else {
            f.empty()
        };
        f.concat([f.indent(f.concat([f.line(), doc])), end])
    } else {
        f.concat([f.space(), doc])
    };
    let tail = if is_hugged {
        f.group(tail)
    } else {
        f.indent_if_group_breaks(id, tail)
    };
    let end = if is_callee {
        f.if_group_breaks(id, f.soft_line(), f.empty())
    } else {
        f.empty()
    };
    f.group(f.concat([heads, f.text(" =>"), tail, end]))
}

fn heads<'a>(f: &Formatter<'a>, arrows: &[Node<'a>], is_hugged: bool, starts_below: bool) -> Doc {
    let first = head(f, arrows[0]);
    let mut parts = vec![if is_hugged { f.flat(first) } else { first }];
    for &arrow in &arrows[1..] {
        let head = f.concat([f.leading_comments(arrow), head(f, arrow)]);
        let part = if is_hugged {
            f.concat([f.text(" => "), f.flat(head)])
        } else {
            f.concat([f.text(" =>"), f.line(), head])
        };
        parts.push(if starts_below { part } else { f.indent(part) });
    }
    if arrows.iter().any(|arrow| has_elaborate_head(*arrow)) {
        parts.push(f.break_parent());
    }
    let heads = f.group(f.concat(parts));
    if starts_below {
        f.indent(f.concat([f.soft_line(), heads]))
    } else {
        heads
    }
}

/// Whether an arrow function has more in front of the arrow than names and their types.
fn has_elaborate_head(arrow: Node) -> bool {
    if child(arrow, "type_parameters").is_some() {
        return true;
    }
    let Some(parameters) = child(arrow, "parameters") else {
        return false;
    };
    let mut parameters = parameters.code_children().peekable();
    parameters.peek().is_some() && child(arrow, "return_type").is_some()
        || parameters.any(|parameter| {
            let name = child(parameter, "pattern").unwrap_or(parameter);
            name.kind() != "identifier" || child(parameter, "value").is_some()
        })
}

const ASSIGNMENTS: [&str; 2] = ["assignment_expression", "augmented_assignment_expression"];

/// Whether `node` is what a name, a target, or a key gets.
fn is_value(node: Node) -> bool {
    is_field_of(
        node,
        &["variable_declarator", "pair", "field_definition"],
        "value",
    ) || is_field_of(node, &ASSIGNMENTS, "right")
}

/// Whether `node` is `c` in an `a = b = c` that is itself a value.
fn is_last_value(node: Node) -> bool {
    is_field_of(node, &ASSIGNMENTS, "right")
        && parentheses::context(node).is_some_and(|assignment| {
            is_field_of(assignment, &ASSIGNMENTS, "right")
                && parentheses::context(assignment)
                    .and_then(parentheses::context)
                    .is_some_and(|owner| {
                        !matches!(owner.kind(), "arrow_function" | "expression_statement")
                    })
        })
}
