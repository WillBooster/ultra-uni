//! Helpers for the nodes of a grammar with braces.

use super::{Doc, Formatter, layouts};
use crate::syntax::Node;

pub fn is_field(node: Node, name: &str) -> bool {
    node.field_name() == Some(name)
}

/// The first named child in `field`.
pub fn child<'a>(node: Node<'a>, field: &str) -> Option<Node<'a>> {
    node.code_children().find(|child| is_field(*child, field))
}

pub fn has_comments<'a>(f: &Formatter<'a>, node: Node<'a>) -> bool {
    f.has_leading_comments(node) || f.has_trailing_comments(node) || f.has_dangling_comments(node)
}

/// Whether `node`, or the code that starts it, has a comment before it that ends its line.
pub fn starts_with_comment_line<'a>(f: &Formatter<'a>, node: Node<'a>) -> bool {
    std::iter::successors(Some(node), |node| {
        node.first_child()
            .filter(|first| first.is_named() && first.start() == node.start())
    })
    .any(|node| f.has_comment_line_before(node))
}

pub fn optional<'a>(f: &Formatter<'a>, node: Option<Node<'a>>) -> Doc {
    node.map_or(f.empty(), |node| f.node(node))
}

/// The document of a child, which is a token if it is not named.
pub fn part<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    if node.is_named() {
        f.node(node)
    } else {
        f.text(node.text())
    }
}

/// The sibling after `node` other than comments.
pub fn next_part<'a>(node: Node<'a>) -> Option<Node<'a>> {
    std::iter::successors(node.next_sibling(), |next| next.next_sibling())
        .find(|next| !next.is_extra())
}

/// The children of `node` other than comments.
pub fn parts<'a>(node: Node<'a>) -> impl Iterator<Item = Node<'a>> {
    node.children().filter(|child| !child.is_extra())
}

/// `children` on one line, with a space between two of them unless `sticks` tells otherwise.
pub fn join_parts<'a>(
    f: &Formatter<'a>,
    children: impl IntoIterator<Item = Node<'a>>,
    sticks: impl Fn(Node<'a>, Node<'a>) -> bool,
) -> Doc {
    let mut docs = Vec::new();
    let mut previous: Option<Node> = None;
    for child in children {
        if previous.is_some_and(|previous| !sticks(previous, child)) {
            docs.push(f.space());
        }
        docs.push(part(f, child));
        previous = Some(child);
    }
    f.concat(docs)
}

/// Brackets with nothing but comments in them.
pub fn empty_list<'a>(
    f: &Formatter<'a>,
    node: Node<'a>,
    open: &'static str,
    close: &'static str,
) -> Doc {
    if !f.has_dangling_comments(node) {
        return f.concat([f.text(open), f.text(close)]);
    }
    let comments = f.dangling_comments(node);
    f.group(layouts::bracketed(f, f.text(open), comments, f.text(close)))
}
