//! The parser supplies collection boundaries, including sequences whose
//! dashes line up with a key. The scanner supplies punctuation and exact
//! scalar spans, so a comment-like line inside a scalar stays in the value.

mod reader;

use super::{SyntaxTree, TreeBuilder};
use reader::{Problem, Token};
use std::{iter::Peekable, ops::Range};

const MAX_DEPTH: usize = 512;

pub fn parse(source: &str) -> SyntaxTree<'_> {
    let mut builder = TreeBuilder::new(source);
    builder.open("stream", 0);
    let mut tokens = Tokens {
        source,
        through: if source.starts_with('\u{feff}') { 3 } else { 0 },
        scanner: reader::tokens(source).peekable(),
        builder,
    };
    if let Err(error) = tokens.read() {
        let at = source.floor_char_boundary(error.offset.min(source.len()));
        tokens.builder.error(at..at, error.message, false);
        tokens.builder.leaf("ERROR", tokens.through..source.len());
    }
    while !tokens.builder.open.is_empty() {
        tokens.builder.close(source.len());
    }
    tokens.builder.finish()
}

struct Tokens<'t, I: Iterator> {
    source: &'t str,
    through: usize,
    scanner: Peekable<I>,
    builder: TreeBuilder<'t>,
}

impl<I: Iterator<Item = Result<Token, Problem>>> Tokens<'_, I> {
    fn read(&mut self) -> Result<(), Problem> {
        for event in reader::events(self.source) {
            let event = event?;
            let span = event.range();
            self.advance(span.start)?;
            if let Some(kind) = event.opens() {
                // The stream and document surround every collection.
                if self.builder.open.len() >= MAX_DEPTH + 2 {
                    return Err(Problem {
                        offset: span.start,
                        message: "YAML nesting exceeds the supported depth".to_owned(),
                    });
                }
                self.builder.open(kind, span.start);
            }
            self.advance(span.end)?;
            if event.closes() {
                self.builder.close(span.end);
            }
        }
        self.advance(self.source.len())
    }

    fn advance(&mut self, end: usize) -> Result<(), Problem> {
        while let Some(token) = self
            .scanner
            .next_if(|t| t.as_ref().is_ok_and(|t| t.range.end <= end) || t.is_err())
        {
            let token = token?;
            if token.range.is_empty() {
                continue;
            }
            let range = token.range;
            self.comments(range.start);
            self.through = range.end;
            if let Some(name) = token.kind {
                self.builder.leaf(name, range);
            } else {
                self.builder.token(range);
            }
        }
        self.comments(end);
        Ok(())
    }

    fn comments(&mut self, end: usize) {
        if self.through >= end {
            return;
        }
        let mut pos = self.through;
        for line in
            self.source[pos..end].split_inclusive(['\n', '\r', '\u{85}', '\u{2028}', '\u{2029}'])
        {
            let text = line.trim_end();
            let start = text.len()
                - text
                    .trim_start_matches(|c: char| c.is_whitespace() || c == '\u{feff}')
                    .len();
            if start < text.len() {
                self.builder.comment(pos + start..pos + text.len());
            }
            pos += line.len();
        }
        self.through = end;
    }
}

pub fn literal_ranges(tree: &SyntaxTree) -> Vec<Range<usize>> {
    tree.nodes()
        .filter(|n| is_literal(n.kind()))
        .map(|n| n.range())
        .collect()
}

pub(crate) fn is_literal(kind: &str) -> bool {
    matches!(kind, "block_scalar" | "quoted_scalar")
}

pub fn equivalent(a: &str, b: &str) -> bool {
    let mut before = reader::events(a);
    let mut after = reader::events(b);
    loop {
        match (before.next(), after.next()) {
            (Some(Ok(left)), Some(Ok(right))) if left.same(&right) => {}
            (None, None) => return true,
            _ => return false,
        }
    }
}
