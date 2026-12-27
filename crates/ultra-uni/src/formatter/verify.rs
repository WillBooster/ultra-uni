//! Checks that formatted code still says what the source said.

use std::borrow::Cow;

use super::{LanguageFormatter, Normalized, Rejection};
use crate::{
    format::is_literal_kind,
    syntax::{Node, SyntaxTree},
    tree::KindCache,
};

pub(super) fn check(
    rules: &dyn LanguageFormatter,
    tree: &SyntaxTree,
    after: &SyntaxTree,
) -> Result<(), Rejection> {
    if !rules.is_sound(after, true) {
        return Err(Rejection::Unsound);
    }
    if !same_code(rules, tree, after) {
        return Err(Rejection::CodeChanged);
    }
    if !same_comments(rules, tree, after) {
        return Err(Rejection::CommentsChanged);
    }
    Ok(())
}

/// Whether both trees have the same code after the language's normalizations.
fn same_code(language: &dyn LanguageFormatter, before: &SyntaxTree, after: &SyntaxTree) -> bool {
    events(language, before)
        .map(|(_, event)| event)
        .eq(events(language, after).map(|(_, event)| event))
}

/// Nodes carrying the spelling of the program, in the same order in both verified trees.
pub(super) fn tokens<'t>(
    language: &dyn LanguageFormatter,
    tree: &'t SyntaxTree<'t>,
) -> impl Iterator<Item = Node<'t>> {
    events(language, tree).filter_map(|(node, event)| {
        (event.kind.is_empty() || !event.text.is_empty()).then_some(node)
    })
}

/// Whether both trees have the same comments in the same order.
fn same_comments(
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
) -> impl Iterator<Item = (Node<'t>, Event<'t>)> {
    // The nodes to compare next as ranges of positions with their depth, the first one on top.
    let mut open = Vec::new();
    push_range(&mut open, 0, tree.len(), 0);
    let mut literals = KindCache::new();
    std::iter::from_fn(move || {
        while let Some((index, end, depth)) = open.pop() {
            let node = tree.node(index);
            let next = node.subtree_end();
            push_range(&mut open, next, end, depth);
            if language.is_comment(node) {
                continue;
            }
            let (depth_inside, kind, text) = match language.normalize(node) {
                Normalized::Skip => continue,
                Normalized::Unwrap => {
                    push_range(&mut open, index + 1, next, depth);
                    continue;
                }
                Normalized::Parts(kind, parts) => {
                    let parts = parts.into_iter().rev();
                    open.extend(parts.map(|part| (part.index(), part.subtree_end(), depth + 1)));
                    return Some((
                        node,
                        Event {
                            depth,
                            kind,
                            text: Cow::Borrowed(""),
                        },
                    ));
                }
                Normalized::Text(text) => {
                    return Some((
                        node,
                        Event {
                            depth,
                            kind: "",
                            text,
                        },
                    ));
                }
                Normalized::KeepWith(text) => (depth + 1, node.kind(), text),
                Normalized::As(kind) => (
                    depth + 1,
                    kind,
                    text_outside_children(node, || is_literal_kind("", kind)),
                ),
                Normalized::Keep => {
                    let kind = node.kind();
                    let text = text_outside_children(node, || {
                        literals.get(node.kind_id(), || is_literal_kind("", kind))
                    });
                    (depth + 1, kind, text)
                }
            };
            push_range(&mut open, index + 1, next, depth_inside);
            return Some((node, Event { depth, kind, text }));
        }
        None
    })
}

fn push_range(open: &mut Vec<(usize, usize, u32)>, start: usize, end: usize, depth: u32) {
    if start < end {
        open.push((start, end, depth));
    }
}

/// The text that a grammar leaves outside every child of `node`, which is compared as a `kind`. Its
/// whitespace matters only in literals.
fn text_outside_children<'t>(node: Node<'t>, is_literal: impl FnOnce() -> bool) -> Cow<'t, str> {
    let source = node.text();
    if node.first_child().is_none() {
        return Cow::Borrowed(source);
    }
    let literal = node.is_named() && is_literal();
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
