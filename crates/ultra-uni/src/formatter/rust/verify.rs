//! Checks that the laid out program is the one that the source has.

use super::{
    blocks::{can_lack_semicolon, ends_with_semicolon},
    control::is_jump,
    patterns::alternatives_of,
};
use crate::{
    formatter::Rejection,
    syntax::{Node, SyntaxTree},
};

pub fn same_program(before: &SyntaxTree, after: &SyntaxTree) -> Result<(), Rejection> {
    if !after.is_formattable() || code(before).ne(code(after)) {
        Err(Rejection::CodeChanged)
    } else if comments(before).ne(comments(after)) {
        Err(Rejection::CommentsChanged)
    } else {
        Ok(())
    }
}

/// The words of each comment, including a boundary between adjacent comments.
fn comments<'t>(tree: &'t SyntaxTree<'t>) -> impl Iterator<Item = Option<&'t str>> {
    tree.nodes()
        .filter(|node| matches!(node.kind(), "line_comment" | "block_comment"))
        .flat_map(|node| node.text().split_whitespace().map(Some).chain([None]))
}

#[derive(PartialEq, Eq)]
enum Event<'t> {
    Node(&'t str),
    Token(&'t str),
}

fn code<'t>(tree: &'t SyntaxTree<'t>) -> impl Iterator<Item = Event<'t>> {
    let mut skip_until = 0;
    tree.nodes()
        .filter_map(move |node| {
            if node.index() < skip_until {
                return None;
            }
            let kind = node.kind();
            if kind.ends_with("comment") {
                skip_until = node.subtree_end();
                return None;
            }
            if node.first_child().is_some() && !kind.ends_with("_literal") {
                return (!is_optional_node(node)).then_some([Some(Event::Node(kind)), None, None]);
            }
            skip_until = node.subtree_end();
            (!node.text().is_empty() && !is_optional_token(node)).then(|| token(node))
        })
        .flatten()
        .flatten()
}

fn token(node: Node) -> [Option<Event>; 3] {
    use Event::{Node, Token};
    let parent = node.parent();
    let kind = parent.map_or("", crate::syntax::Node::kind);
    match (node.text(), kind) {
        ("&&", "reference_type" | "reference_pattern") => {
            [Some(Token("&")), Some(Node(kind)), Some(Token("&"))]
        }
        ("||", "closure_parameters") => [Some(Token("|")), Some(Token("|")), None],
        ("extern", "extern_modifier") if parent.is_some_and(has_no_abi) => {
            [Some(Token("extern")), Some(Token("\"C\"")), None]
        }
        (text, _) => [Some(Token(text)), None, None],
    }
}

fn has_no_abi(node: Node) -> bool {
    node.code_children().next().is_none()
}

/// A node that says nothing more than its children.
fn is_optional_node(node: Node) -> bool {
    match node.kind() {
        "block" | "expression_statement" | "empty_statement" | "closure_parameters" => true,
        "or_pattern" => alternatives_of(node).count() == 1,
        "parenthesized_expression" => is_double(node),
        "where_clause" => node.code_children().next().is_none(),
        _ => false,
    }
}

fn is_double(node: Node) -> bool {
    node.parent()
        .is_some_and(|parent| parent.kind() == "parenthesized_expression")
}

fn is_optional_token(node: Node) -> bool {
    let Some(parent) = node.parent() else {
        return false;
    };
    match node.kind() {
        "," => is_optional_comma(node, parent),
        ";" if parent.kind() == "empty_statement" => is_optional_token(parent),
        ";" => match parent.kind() {
            "expression_statement" => is_optional_semicolon(parent),
            _ => node.index() == parent.index(),
        },
        "empty_statement" => {
            let before =
                std::iter::successors(node.previous_sibling(), |node| node.previous_sibling());
            let mut before = before.skip_while(|node| node.is_extra());
            before.next().is_none_or(|statement| {
                !can_lack_semicolon(statement)
                    || statement.kind() == "expression_statement"
                        && is_optional_semicolon(statement)
            })
        }
        "{" | "}" => parent.kind() == "block" && is_optional_block(parent),
        "(" | ")" => parent.kind() == "parenthesized_expression" && is_double(parent),
        "|" => parent.kind() == "or_pattern" && alternatives_of(parent).count() == 1,
        "where" => parent.kind() == "where_clause" && parent.code_children().next().is_none(),
        _ => false,
    }
}

fn is_optional_comma(node: Node, parent: Node) -> bool {
    let closes = node.next_sibling().is_none_or(|next| {
        let mut next = next;
        while next.is_extra() {
            match next.next_sibling() {
                Some(after) => next = after,
                None => return true,
            }
        }
        matches!(next.kind(), ")" | "]" | "}" | ">" | "|")
    });
    match parent.kind() {
        "match_arm" => true,
        "token_tree" => closes && is_in_attribute(parent),
        "tuple_expression" | "tuple_type" | "tuple_pattern" => {
            closes && parent.code_children().count() > 1
        }
        _ => closes,
    }
}

fn is_in_attribute(node: Node) -> bool {
    let mut node = node;
    while let Some(parent) = node.parent() {
        match parent.kind() {
            "token_tree" => node = parent,
            kind => return kind == "attribute",
        }
    }
    false
}

/// The semicolon after a loop, whose value is not used, and after `return` and other jumps.
fn is_optional_semicolon(statement: Node) -> bool {
    let Some(expression) = statement.code_children().next() else {
        return false;
    };
    let value = match expression.kind() {
        "attributed_expression" => expression.field("value").unwrap_or(expression),
        _ => expression,
    };
    let is_last = || {
        let mut next = statement.next_sibling();
        while let Some(node) = next {
            if !node.is_extra() && node.kind() != "empty_statement" {
                return node.kind() == "}";
            }
            next = node.next_sibling();
        }
        true
    };
    match value.kind() {
        "while_expression" | "for_expression" => true,
        "loop_expression" => !is_last(),
        _ => is_jump(value),
    }
}

/// Braces around the only expression of a closure or of a match arm.
fn is_optional_block(block: Node) -> bool {
    let mut children = block
        .children()
        .filter(|child| !child.is_extra() && child.kind() != "empty_statement");
    if children.next().is_none_or(|child| child.kind() != "{") {
        return false;
    }
    let Some(only) = children.next() else {
        return false;
    };
    if children.next().is_none_or(|child| child.kind() != "}") {
        return false;
    }
    if only.kind() == "expression_statement" {
        let has_semicolon = ends_with_semicolon(only);
        if has_semicolon && !is_optional_semicolon(only) {
            return false;
        }
    } else if !only.kind().ends_with("_expression") && !is_value(only.kind()) {
        return false;
    }
    block.parent().is_some_and(|parent| match parent.kind() {
        "closure_expression" | "match_arm" => true,
        "block" => is_optional_block(parent),
        "expression_statement" => parent
            .parent()
            .is_some_and(|parent| parent.kind() == "block" && is_optional_block(parent)),
        _ => false,
    })
}

fn is_value(kind: &str) -> bool {
    kind.ends_with("_literal")
        || kind.ends_with("block")
        || matches!(
            kind,
            "identifier"
                | "self"
                | "scoped_identifier"
                | "generic_function"
                | "macro_invocation"
                | "compound_assignment_expr"
                | "metavariable"
        )
}
