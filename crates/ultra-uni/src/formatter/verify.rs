//! Checks that formatted code still says what the source said.

use std::borrow::Cow;

use super::{LanguageFormatter, Normalized};
use crate::{
    format::is_literal_kind,
    syntax::{Node, SyntaxTree},
};

/// Whether both trees have the same code after the language's normalizations.
pub(super) fn same_code(
    language: &dyn LanguageFormatter,
    before: &SyntaxTree,
    after: &SyntaxTree,
) -> bool {
    events(language, before).eq(events(language, after))
}

/// Whether both trees have the same comments in the same order.
pub(super) fn same_comments(
    language: &dyn LanguageFormatter,
    before: &SyntaxTree,
    after: &SyntaxTree,
) -> bool {
    comments(language, before).eq(comments(language, after))
}

fn comments<'t>(
    language: &dyn LanguageFormatter,
    tree: &'t SyntaxTree<'t>,
) -> impl Iterator<Item = String> {
    tree.nodes()
        .filter(|&node| language.is_comment(node))
        .map(|node| language.normalize_comment(node.text()))
}

#[derive(PartialEq)]
struct Event<'t> {
    depth: u32,
    kind: &'t str,
    text: Cow<'t, str>,
}

/// Made one by one, because a list for each tree would take more memory than the trees.
// code-gauge-allow functionNcss -- one arm per normalization
fn events<'t>(
    language: &dyn LanguageFormatter,
    tree: &'t SyntaxTree<'t>,
) -> impl Iterator<Item = Event<'t>> {
    // The nodes to compare next as ranges of positions with their depth, the first one on top.
    let mut open: Vec<(usize, usize, u32)> = vec![(0, tree.len(), 0)];
    std::iter::from_fn(move || {
        while let Some((index, end, depth)) = open.pop() {
            if index >= end {
                continue;
            }
            let node = tree.node(index);
            let children = (index + 1, node.subtree_end());
            open.push((node.subtree_end(), end, depth));
            if language.is_comment(node) {
                continue;
            }
            let (depth_inside, kind, text) = match language.normalize(node) {
                Normalized::Skip => continue,
                Normalized::Unwrap => {
                    open.push((children.0, children.1, depth));
                    continue;
                }
                Normalized::Parts(kind, parts) => {
                    let parts = parts.into_iter().rev();
                    open.extend(parts.map(|part| (part.index(), part.subtree_end(), depth + 1)));
                    return Some(Event {
                        depth,
                        kind,
                        text: Cow::Borrowed(""),
                    });
                }
                Normalized::Text(text) => {
                    return Some(Event {
                        depth,
                        kind: "",
                        text,
                    });
                }
                Normalized::As(kind) => (depth + 1, kind, text_outside_children(node, kind)),
                Normalized::Keep => {
                    let kind = node.kind();
                    (depth + 1, kind, text_outside_children(node, kind))
                }
            };
            open.push((children.0, children.1, depth_inside));
            return Some(Event { depth, kind, text });
        }
        None
    })
}

/// The text that a grammar leaves outside every child of `node`, which is compared as a `kind`. Its
/// whitespace matters only in literals.
fn text_outside_children<'t>(node: Node<'t>, kind: &str) -> Cow<'t, str> {
    let source = node.text();
    if node.first_child().is_none() {
        return Cow::Borrowed(source);
    }
    let literal = node.is_named() && is_literal_kind("", kind);
    let mut text = String::new();
    let mut add = |gap: &str| {
        if literal {
            text.push_str(gap);
        } else {
            // A backslash at the end of a line only joins it with the next one.
            text.extend(gap.split_whitespace().filter(|&word| word != "\\"));
        }
    };
    let mut end = node.start();
    for child in node.children() {
        if end < child.start() {
            add(&source[end - node.start()..child.start() - node.start()]);
        }
        end = end.max(child.end());
    }
    if end < node.end() {
        add(&source[end - node.start()..]);
    }
    Cow::Owned(text)
}
