//! Statements.

use crate::{
    formatter::{Doc, Formatter},
    syntax::Node,
};

/// What is before `clause`, such as `else`, with its comments. `follows_block` tells whether that is
/// a block, whose brace it can be beside.
pub fn before_clause<'a>(f: &Formatter<'a>, clause: Node<'a>, follows_block: bool) -> Doc {
    let needs_line = |comment: Node| {
        let before = comment.source()[..comment.start()].trim_end_matches([' ', '\t']);
        comment.text().starts_with("//") || before.ends_with('\n')
    };
    let last = f.last_leading_comment(clause);
    let stays = follows_block && !last.is_some_and(needs_line);
    let gap = if stays { f.space() } else { f.hard_line() };
    f.concat([f.comments_beside(clause), gap])
}
