//! Parentheses that change nothing.

use super::{has_header, is_suite};
use crate::syntax::Node;

/// `node` without the parentheses around it that change nothing.
pub fn unwrapped(node: Node) -> Node {
    std::iter::successors(Some(node), |&node| {
        is_dropped(node).then(|| node.code_children().next())?
    })
    .last()
    .unwrap_or(node)
}

/// Whether `node` has parentheses that change nothing and that do not show how a reader should
/// group operators.
pub fn is_dropped(node: Node) -> bool {
    let Some(inner) = only_statement(node) else {
        return false;
    };
    if inner.kind() == "parenthesized_statements" {
        return true;
    }
    let is_double = |node: &Node| {
        only_statement(*node).is_some_and(|inner| inner.kind() == "parenthesized_statements")
    };
    let parents = std::iter::successors(Some(node), |node| node.parent().filter(is_double));
    let place = parents.last().unwrap_or(node);
    let Some(parent) = place.parent() else {
        return false;
    };
    match (parent.kind(), place.field_name()) {
        (kind, Some("condition")) if has_header(kind) || kind.ends_with("_modifier") => {
            is_condition(inner)
        }
        ("assignment" | "operator_assignment", Some("right")) => is_value(inner),
        // A brace at the start of a statement would open a block.
        (kind, field)
            if is_suite(kind) && kind != "parenthesized_statements"
                || matches!(
                    (kind, field),
                    ("if_modifier" | "unless_modifier", Some("body"))
                ) =>
        {
            matches!(inner.kind(), "binary" | "conditional")
                && is_value(inner)
                && !inner.text().starts_with('{')
        }
        ("argument_list", _) => {
            parent
                .parent()
                .is_some_and(|statement| matches!(statement.kind(), "return" | "break" | "next"))
                && parent.children().nth(1).is_none()
                && is_value(inner)
        }
        _ => false,
    }
}

/// What the parentheses `node` have in them, if it is one statement without comments.
fn only_statement(node: Node) -> Option<Node> {
    if node.kind() != "parenthesized_statements" {
        return None;
    }
    let mut children = node
        .children()
        .filter(|child| !matches!(child.kind(), "(" | ")"));
    let (inner, None) = (children.next()?, children.next()) else {
        return None;
    };
    (!inner.is_extra() && inner.kind() != "empty_statement").then_some(inner)
}

fn is_condition(node: Node) -> bool {
    let is_plain = match node.kind() {
        // The parentheses say that the assignment is no mistake.
        "assignment" | "operator_assignment" => false,
        // A literal is compared with the last line read.
        "regex" | "range" => false,
        "match_pattern" | "test_pattern" => false,
        kind => !kind.ends_with("_modifier"),
    };
    // The `do` of a loop would take a block.
    let has_do = || {
        (node.index()..node.subtree_end())
            .any(|index| matches!(node.at_index(index).kind(), "do_block" | "do"))
    };
    is_plain && !has_do()
}

/// Whether `node` binds more tightly than an assignment.
fn is_value(node: Node) -> bool {
    // Ruby rejects `a = !b c`, although the grammar accepts it.
    let last = std::iter::successors(Some(node), |node| match node.kind() {
        "unary" | "binary" | "conditional" | "range" => node.code_children().last(),
        _ => None,
    })
    .last();
    if last.is_some_and(super::calls::is_command) {
        return false;
    }
    match node.kind() {
        "binary" => node
            .field("operator")
            .is_some_and(|operator| !matches!(operator.kind(), "and" | "or")),
        "unary" => node
            .field("operator")
            .is_some_and(|operator| operator.kind() != "not"),
        "range" => node.field("end").is_some(),
        "call"
        | "conditional"
        | "element_reference"
        | "scope_resolution"
        | "identifier"
        | "constant"
        | "instance_variable"
        | "integer"
        | "float"
        | "string"
        | "array"
        | "hash"
        | "true"
        | "false"
        | "nil"
        | "self"
        | "simple_symbol"
        | "parenthesized_statements" => true,
        _ => false,
    }
}
