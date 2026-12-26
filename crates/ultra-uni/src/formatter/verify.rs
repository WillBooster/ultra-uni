//! Checks that formatted code still says what the source said.

use std::borrow::Cow;

use super::{LanguageFormatter, Normalized, Rejection};
use crate::{
    format::is_literal_kind,
    syntax::{Node, SyntaxTree},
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
// code-gauge-allow functionNcss -- each normalization updates the same traversal stack
fn events<'t>(
    language: &dyn LanguageFormatter,
    tree: &'t SyntaxTree<'t>,
) -> impl Iterator<Item = (Node<'t>, Event<'t>)> {
    // Each open node that has children to compare, as where it ends and the depth that it gives
    // them.
    let mut open: Vec<(usize, u32)> = Vec::new();
    let mut index = 0;
    std::iter::from_fn(move || {
        while index < tree.len() {
            let node = tree.node(index);
            while open.pop_if(|(end, _)| *end <= index).is_some() {}
            let depth = open.last().map_or(0, |&(_, depth)| depth);
            let end = node.subtree_end();
            index = end;
            if language.is_comment(node) {
                continue;
            }
            match language.normalize(node) {
                Normalized::Skip => {}
                Normalized::Unwrap => {
                    open.push((end, depth));
                    index = node.index() + 1;
                }
                Normalized::As(kind) => {
                    open.push((end, depth + 1));
                    index = node.index() + 1;
                    return Some((
                        node,
                        Event {
                            depth,
                            kind,
                            text: text_outside_children(node),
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
                kept @ (Normalized::Keep | Normalized::KeepWith(_)) => {
                    open.push((end, depth + 1));
                    index = node.index() + 1;
                    return Some((
                        node,
                        Event {
                            depth,
                            kind: node.kind(),
                            text: match kept {
                                Normalized::KeepWith(text) => text,
                                _ => text_outside_children(node),
                            },
                        },
                    ));
                }
            }
        }
        None
    })
}

/// The text that a grammar leaves outside every child. Its whitespace matters only in literals.
fn text_outside_children(node: Node) -> Cow<str> {
    let source = node.text();
    if node.first_child().is_none() {
        return Cow::Borrowed(source);
    }
    let literal = node.is_named() && is_literal_kind("", node.kind());
    let mut text = String::new();
    let mut add = |gap: &str| {
        if literal {
            text.push_str(gap);
        } else {
            text.extend(gap.split_whitespace());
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
