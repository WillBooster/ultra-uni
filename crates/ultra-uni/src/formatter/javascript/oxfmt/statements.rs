//! Statements.

use super::super::{bare, child, has_comments, operators, parentheses, unparenthesized};
use crate::{
    formatter::{Doc, Formatter},
    syntax::Node,
};

/// What is before `clause`, such as `else`, with its comments. `follows_block` tells whether that is
/// a block, whose brace it can be beside.
pub fn before_clause<'a>(f: &Formatter<'a>, clause: Node<'a>, follows_block: bool) -> Doc {
    let needs_line =
        |comment: Node| comment.text().starts_with("//") || super::starts_line(comment);
    let last = f.last_leading_comment(clause);
    let stays = follows_block && !last.is_some_and(needs_line);
    let gap = if stays { f.space() } else { f.hard_line() };
    f.concat([f.comments_beside(clause), gap])
}

/// Whether `condition` is `!(a && b)`, whose parentheses are beside those of the statement.
pub fn is_negated_choice<'a>(f: &Formatter<'a>, condition: Node<'a>) -> bool {
    let operand = |node: Node<'a>| {
        (node.kind() == "unary_expression" && parentheses::operator(node) == "!")
            .then(|| child(node, "argument"))
            .flatten()
            .map(|argument| unparenthesized(f, argument))
    };
    !has_comments(f, condition)
        && operand(bare(f, condition))
            .is_some_and(|inner| operators::is_logical(operand(inner).unwrap_or(inner)))
}
