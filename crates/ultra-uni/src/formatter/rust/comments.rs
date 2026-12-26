//! Comments and code that stays as written.

use std::ops::Range;

use super::{Layout, shape::line_break};
use crate::syntax::Node;

impl<'t> Layout<'t> {
    pub fn is_line_comment(&self, node: Node) -> bool {
        self.text(node).starts_with("//")
    }

    /// Where `node` ends without the line break that the grammar gives to some comments.
    pub fn end(&self, node: Node) -> usize {
        node.start() + self.text(node).len()
    }

    pub fn text(&self, node: Node<'t>) -> &'t str {
        self.source[node.range()].trim_end()
    }

    pub fn breaks_between(&self, start: usize, end: usize) -> usize {
        self.source
            .get(start..end)
            .map_or(0, |text| text.matches('\n').count())
    }

    pub fn has_blank_between(&self, start: usize, end: usize) -> bool {
        self.source
            .get(start..end)
            .is_some_and(|text| text.lines().skip(1).any(|line| line.trim().is_empty()))
            && self.breaks_between(start, end) > 1
    }

    /// Several comments in a row, whose lines are at `indentation` except the first one.
    pub fn comments(&self, comments: &[Node<'t>], indentation: usize) -> String {
        self.remarks(comments, indentation, |node| {
            self.comment(node, indentation)
        })
    }

    pub fn remarks(
        &self,
        nodes: &[Node<'t>],
        indentation: usize,
        print: impl Fn(Node<'t>) -> String,
    ) -> String {
        let mut result = String::new();
        let mut end = None;
        for &node in nodes {
            if let Some(end) = end {
                if node.is_extra() && self.breaks_between(end, node.start()) == 0 {
                    result.push(' ');
                } else {
                    if self.has_blank_between(end, node.start()) {
                        result.push('\n');
                    }
                    result.push_str(&line_break(indentation));
                }
            }
            result.push_str(&print(node));
            end = Some(self.end(node));
        }
        result
    }

    /// A comment whose lines are at `indentation`. A block comment keeps its inner layout.
    pub fn comment(&self, comment: Node<'t>, indentation: usize) -> String {
        let text = self.text(comment);
        if !text.contains('\n') {
            return text.to_owned();
        }
        let mut lines = text.lines();
        let mut result = lines.next().unwrap_or_default().trim_end().to_owned();
        let is_starred = text
            .lines()
            .skip(1)
            .all(|line| line.trim_start().starts_with('*'));
        let shift = indentation as isize - self.indentation_at(comment.start()) as isize;
        for line in lines {
            let content = line.trim();
            let old = columns(&line[..line.len() - line.trim_start().len()]);
            result.push('\n');
            if content.is_empty() {
                continue;
            }
            let new = if is_starred {
                indentation + 1
            } else {
                old.saturating_add_signed(shift)
            };
            result.extend(std::iter::repeat_n(' ', new));
            result.push_str(content);
        }
        result
    }

    /// The indentation of the line at `offset`.
    pub fn indentation_at(&self, offset: usize) -> usize {
        let start = self.source[..offset].rfind('\n').map_or(0, |at| at + 1);
        let line = &self.source[start..];
        columns(&line[..line.len() - line.trim_start_matches([' ', '\t']).len()])
    }

    /// The code of `nodes` as written, except that its lines move with the first one.
    pub fn verbatim(&self, nodes: &[Node<'t>], indentation: usize) -> String {
        let (Some(first), Some(last)) = (nodes.first(), nodes.last()) else {
            return String::new();
        };
        let start = first.start();
        let text = &self.source[start..self.end(*last)];
        let shift = indentation as isize - self.indentation_at(start) as isize;
        let literals: Vec<Range<usize>> = (first.index()..last.subtree_end())
            .map(|index| self.tree.node(index))
            .filter(|node| matches!(node.kind(), "string_literal" | "raw_string_literal"))
            .map(|node| node.range())
            .collect();
        let mut next_literal = 0;
        let mut result = String::with_capacity(text.len());
        let mut offset = start;
        for line in text.split_inclusive('\n') {
            while literals
                .get(next_literal)
                .is_some_and(|literal| literal.end <= offset)
            {
                next_literal += 1;
            }
            let is_in_literal = |at: usize| {
                literals[next_literal..]
                    .iter()
                    .take_while(|literal| literal.start < at)
                    .any(|literal| literal.end > at)
            };
            let end = offset + line.len();
            let mut content = line;
            if offset > start && !is_in_literal(offset) {
                content = line.trim_start_matches([' ', '\t']);
                let old = columns(&line[..line.len() - content.len()]);
                if !content.trim().is_empty() {
                    let new = old.saturating_add_signed(shift);
                    result.extend(std::iter::repeat_n(' ', new));
                }
            }
            if line.ends_with('\n') && !is_in_literal(end - 1) {
                result.push_str(content.trim_end());
                result.push('\n');
            } else {
                result.push_str(content);
            }
            offset = end;
        }
        result
    }
}

/// The width of whitespace. A tab counts as an indentation.
fn columns(whitespace: &str) -> usize {
    whitespace
        .chars()
        .map(|char| if char == '\t' { 4 } else { 1 })
        .sum()
}

pub fn ends_with_blank_line(text: &str) -> bool {
    let end = &text[text.trim_end().len()..];
    end.matches('\n').count() > 1
}
