//! Lint rules for the mistakes that coding agents leave behind, in every language that has them.
//!
//! The rules look for the few places in the text where a mistake can be and then ask the syntax
//! tree what is there, so most files cost no traversal of their tree. The search for
//! embedded code walks the trees of HTML, Vue and JSP even when it finds none.

mod comments;
mod elision;
mod embedded;
mod swallowed;
mod testing;
#[cfg(test)]
mod tests;
mod unicode;

use std::ops::Range;

use tree_sitter::{Node, Tree};

use crate::syntax::SyntaxTree;

/// How deep a node can be. `Node::parent` and the search for a node start at the root, so their time
/// grows with the depth, and with many mistakes in nested code it would grow without bound.
const MAX_DEPTH: usize = 200;

/// How many bytes the header of a handler can have.
const MAX_HEADER: usize = 1000;

pub struct Mistake {
    pub rule: &'static str,
    pub range: Range<usize>,
    pub message: String,
}

/// A parsed file. `code` can hide parts of `source` behind spaces at the same offsets.
#[derive(Clone, Copy)]
struct File<'a> {
    language: &'a str,
    source: &'a str,
    code: &'a str,
    root: Node<'a>,
}

pub fn check(language: &str, source: &str, code: &str, tree: Option<&Tree>) -> Vec<Mistake> {
    let mut mistakes = Vec::new();
    // Qt keeps translations in XML files with the extension of TypeScript.
    let tree = tree.filter(|_| !source.trim_start().starts_with("<?xml"));
    let Some(tree) = tree else {
        unicode::check("text", source, |_| unicode::Place::Prose, &mut mistakes);
        return mistakes;
    };
    let file = File {
        language,
        source,
        code,
        root: tree.root_node(),
    };
    unicode::check(
        language,
        source,
        |range| unicode::place(file, range),
        &mut mistakes,
    );
    check_code(file, &mut mistakes);
    embedded::check(file, &mut mistakes);
    mistakes
}

/// Checks a file whose language has a parser other than Tree-sitter.
pub fn check_custom(language: &str, tree: &SyntaxTree) -> Vec<Mistake> {
    let mut mistakes = Vec::new();
    let place = |range| unicode::custom_place(language, tree, range);
    unicode::check(language, tree.source, place, &mut mistakes);
    check_custom_comments(tree, &mut mistakes);
    mistakes
}

fn check_custom_comments(tree: &SyntaxTree, mistakes: &mut Vec<Mistake>) {
    elision::check(
        tree.source,
        |byte| comments::custom_at(tree, byte),
        mistakes,
    );
}

fn check_code(file: File, mistakes: &mut Vec<Mistake>) {
    elision::check(file.code, |byte| comments::at(file, byte), mistakes);
    swallowed::check(file, mistakes);
    if matches!(file.language, "javascript" | "typescript" | "tsx") {
        testing::check(file, mistakes);
    }
}

impl<'a> File<'a> {
    fn text(&self, node: Node) -> &'a str {
        self.code.get(node.byte_range()).unwrap_or_default()
    }

    /// The smallest node at each place where `text` is written. A space at its end is not part of
    /// the node.
    fn nodes_at(self, text: &'static str) -> impl Iterator<Item = Node<'a>> {
        let length = text.trim_end().len();
        self.code
            .match_indices(text)
            .filter_map(move |(at, _)| self.node_at(at..at + length))
    }

    /// The same for the keywords before an empty block. It reads the text first, because finding a
    /// node takes time in a deep tree.
    fn nodes_before_empty_block(self, keyword: &'static str) -> impl Iterator<Item = Node<'a>> {
        self.code
            .match_indices(keyword)
            .filter(move |(at, _)| {
                let text = &self.source[*at..];
                text[..text.floor_char_boundary(MAX_HEADER)]
                    .split_once('{')
                    .is_some_and(|(_, body)| body.trim_start().starts_with(['}', ';']))
            })
            .filter_map(move |(at, text)| self.node_at(at..at + text.len()))
    }

    /// The smallest node that covers `range` and starts where it does.
    fn node_at(self, range: Range<usize>) -> Option<Node<'a>> {
        let mut cursor = self.root.walk();
        let is_deep =
            (0..MAX_DEPTH).all(|_| cursor.goto_first_child_for_byte(range.start).is_some());
        if is_deep {
            return None;
        }
        self.root
            .descendant_for_byte_range(range.start, range.end)
            .filter(|node| node.start_byte() == range.start && !node.is_missing())
    }
}

/// The line that contains `byte`, without its line feed.
fn line_at(source: &str, byte: usize) -> Range<usize> {
    let start = source[..byte].rfind('\n').map_or(0, |at| at + 1);
    let end = source[byte..]
        .find('\n')
        .map_or(source.len(), |at| byte + at);
    start..end
}
