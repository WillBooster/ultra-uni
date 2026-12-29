//! Statements.

use super::super::{bare, child, comments, has_comments, operators, parentheses, unparenthesized};
use crate::{
    formatter::{Doc, Formatter},
    syntax::Node,
};

/// What is before `clause`, such as `else`, with its comments. `follows_block` tells whether that is
/// a block, whose brace it can be beside.
pub fn before_clause<'a>(f: &Formatter<'a>, clause: Node<'a>, follows_block: bool) -> Doc {
    let mut parts = Vec::new();
    let mut stays = follows_block;
    let mut has_new_line = false;
    for (comment, doc) in f.printed_comments(clause, |attached| &attached.leading) {
        let breaks = f.newlines_before(comment.start());
        let line_comment = comments::is_line_comment(comment);
        if line_comment && breaks == 0 {
            parts.push(f.comments_after(&[(comment, doc)]));
        } else {
            parts.extend([f.comment_separator(breaks), doc]);
        }
        has_new_line |= breaks > 0;
        stays = !line_comment
            && if has_new_line {
                f.newlines_after(comment.end()) == 0
            } else {
                follows_block
            };
    }
    parts.push(if stays { f.space() } else { f.hard_line() });
    f.concat(parts)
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
