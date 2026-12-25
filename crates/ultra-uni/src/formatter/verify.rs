//! Checks that formatted code still says what the source said.

use std::borrow::Cow;

use super::{LanguageFormatter, Normalized};
use crate::{format::is_literal_kind, syntax::SyntaxTree};

/// Whether both trees have the same code after the language's normalizations.
pub(super) fn same_code(
    language: &dyn LanguageFormatter,
    before: &SyntaxTree,
    after: &SyntaxTree,
) -> bool {
    events(language, before) == events(language, after)
}

/// Whether both trees have the same comments in the same order.
pub(super) fn same_comments(
    language: &dyn LanguageFormatter,
    before: &SyntaxTree,
    after: &SyntaxTree,
) -> bool {
    let comments = |tree: &SyntaxTree| -> Vec<String> {
        tree.nodes()
            .filter(|&node| language.is_comment(node))
            .map(|node| language.normalize_comment(node.text()))
            .collect()
    };
    comments(before) == comments(after)
}

#[derive(PartialEq)]
struct Event<'t> {
    depth: u32,
    kind: &'t str,
    text: Cow<'t, str>,
}

fn events<'t>(language: &dyn LanguageFormatter, tree: &'t SyntaxTree<'t>) -> Vec<Event<'t>> {
    let mut events = Vec::with_capacity(tree.len());
    // The depth that each node gives its children, or none inside a node that is not compared.
    let mut depths: Vec<Option<u32>> = Vec::with_capacity(tree.len());
    for node in tree.nodes() {
        let depth = match node.parent() {
            Some(parent) => depths[parent.index()],
            None => Some(0),
        };
        let Some(depth) = depth.filter(|_| !language.is_comment(node)) else {
            depths.push(None);
            continue;
        };
        let kind = node.kind();
        depths.push(match language.normalize(node) {
            Normalized::Skip => None,
            Normalized::Unwrap => Some(depth),
            Normalized::Text(text) => {
                events.push(Event {
                    depth,
                    kind: "",
                    text,
                });
                None
            }
            Normalized::Keep => {
                let text = if node.first_child().is_none() {
                    Cow::Borrowed(node.text())
                } else {
                    Cow::Owned(text_outside_children(node))
                };
                events.push(Event { depth, kind, text });
                Some(depth + 1)
            }
        });
    }
    events
}

/// The text that a grammar leaves outside every child. Its whitespace matters only in literals.
fn text_outside_children(node: crate::syntax::Node) -> String {
    let source = node.text();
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
    text
}
