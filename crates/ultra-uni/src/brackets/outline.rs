//! The brackets of a text and the indentation of its lines, without what is inside literals.

use std::ops::Range;

use tree_sitter::Node;

use crate::format::is_literal_kind;
use crate::syntax::SyntaxTree;
use crate::tree::walk;

#[derive(Default)]
pub struct Outline {
    pub lines: Vec<Line>,
    pub brackets: Vec<Bracket>,
    /// The end of the last token.
    pub code_end: u32,
    /// The end of the last token or comment.
    pub end: u32,
}

/// A line that has a token or a comment.
pub struct Line {
    /// The first token or comment that starts on the line.
    pub start: u32,
    pub indent: u32,
    pub starts_with: Start,
    /// The position in `brackets` of the first bracket on the line or after it.
    pub first_bracket: u32,
    /// The end of the last token before the line.
    pub code_end: u32,
    /// The end of the last token or comment before the line.
    pub end: u32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Start {
    /// A token that can start a statement or an item.
    Item,
    /// A token that can continue the line before.
    Operator,
    Close,
    Comment,
    /// A `case` or another label, whose indentation follows other rules.
    Label,
    /// The rest of a literal that started on an earlier line.
    Literal,
}

pub struct Bracket {
    pub at: u32,
    pub text: u8,
    /// Whether no token follows it on its line.
    pub ends_line: bool,
}

/// The width of a tab, which matters only in files that mix tabs and spaces.
const TAB: u32 = 4;

/// The most lines and brackets to describe. A file with more of them is data, and the description
/// would need more memory than a Worker has left beside the tree.
const MOST_ENTRIES: usize = 1 << 17;

/// The outline is empty if the code has more than `MOST_ENTRIES`.
impl Outline {
    pub fn from_tree_sitter(language: &str, code: &str, root: Node) -> Self {
        let mut builder = Builder::new(code);
        walk(root, |node, _| {
            let is_comment = node.is_extra() && node.kind().contains("comment");
            if !is_comment && node.child_count() > 0 {
                if node.start_position().row < node.end_position().row {
                    builder.part(language, node);
                }
                return true;
            }
            // A parser that cannot read a token makes an error of it.
            let is_named = node.is_named() && !node.is_error();
            builder.leaf(node.byte_range(), is_named, is_comment);
            false
        });
        builder.outline
    }

    pub fn from_syntax_tree(tree: &SyntaxTree) -> Self {
        let mut builder = Builder::new(tree.source);
        for node in tree.nodes().filter(|node| node.first_child().is_none()) {
            let is_comment = node.is_extra() && node.kind().contains("comment");
            builder.leaf(node.range(), node.is_named(), is_comment);
        }
        builder.outline
    }
}

struct Builder<'s> {
    code: &'s str,
    outline: Outline,
    has_too_many_entries: bool,
    line_end: usize,
    /// The literals around the current token and the code in them, the innermost last.
    parts: Vec<Part>,
}

struct Part {
    range: Range<usize>,
    is_literal: bool,
}

impl<'s> Builder<'s> {
    fn new(code: &'s str) -> Self {
        Self {
            code,
            outline: Outline::default(),
            has_too_many_entries: false,
            line_end: 0,
            parts: Vec::new(),
        }
    }

    fn part(&mut self, language: &str, node: Node) {
        let kind = node.kind();
        let is_code = kind.contains("interpolation") || kind.contains("substitution");
        if is_code || is_literal_kind(language, kind) {
            let range = node.byte_range();
            self.parts.retain(|part| part.range.end > range.start);
            self.parts.push(Part {
                range,
                is_literal: !is_code,
            });
        }
    }

    /// Whether the line that starts at `line_start` continues the text of a literal.
    fn is_in_literal(&self, line_start: usize) -> bool {
        let mut parts = self.parts.iter().rev();
        parts
            .find(|part| (part.range.start + 1..part.range.end).contains(&line_start))
            .is_some_and(|part| part.is_literal)
    }

    fn leaf(&mut self, mut range: Range<usize>, is_named: bool, is_comment: bool) {
        if self.has_too_many_entries {
            return;
        }
        // Some grammars have tokens for line breaks, or that start with one.
        let token_start = range.start;
        range.start = range.end - self.code[range.clone()].trim_start().len();
        if range.is_empty() || range.start < self.outline.end as usize {
            return;
        }
        if range.start >= self.line_end || self.outline.lines.is_empty() {
            self.start_line(token_start, range.start, is_comment);
        }
        if !is_comment {
            if !is_named && range.len() <= 3 {
                self.brackets(range.start, &self.code[range.clone()]);
            }
            self.outline.code_end = range.end as u32;
        }
        self.outline.end = range.end as u32;
        if self.outline.lines.len() + self.outline.brackets.len() > MOST_ENTRIES {
            self.outline = Outline::default();
            self.has_too_many_entries = true;
        }
    }

    /// Starts a line with the token at `token_start`, whose first visible character is at `start`.
    fn start_line(&mut self, token_start: usize, start: usize, is_comment: bool) {
        let line_start = self.code[..start].rfind('\n').map_or(0, |at| at + 1);
        self.line_end = self.code[start..]
            .find('\n')
            .map_or(self.code.len(), |length| start + length);
        let indentation = self.code[line_start..start]
            .bytes()
            .take_while(|byte| matches!(byte, b' ' | b'\t'));
        let indent = indentation.fold(0, |width, byte| {
            if byte == b'\t' {
                width / TAB * TAB + TAB
            } else {
                width + 1
            }
        });
        let is_in_literal = self.is_in_literal(line_start);
        let outline = &mut self.outline;
        let is_literal = is_in_literal
            || token_start < line_start
            || outline.end as usize > line_start
            || outline.code_end as usize == line_start && line_start > 0
            || !self.code[line_start..start].trim_start().is_empty();
        let text = &self.code[start..self.line_end];
        if let Some(bracket) = outline.brackets.last_mut() {
            bracket.ends_line |= bracket.at + 1 == outline.code_end;
        }
        outline.lines.push(Line {
            start: start as u32,
            indent,
            starts_with: if is_literal {
                Start::Literal
            } else if is_comment {
                Start::Comment
            } else {
                Start::of(text)
            },
            first_bracket: outline.brackets.len() as u32,
            code_end: outline.code_end,
            end: outline.end,
        });
    }

    fn brackets(&mut self, start: usize, text: &str) {
        for (offset, byte) in text.bytes().enumerate() {
            if matches!(byte, b'(' | b')' | b'[' | b']' | b'{' | b'}') {
                self.outline.brackets.push(Bracket {
                    at: (start + offset) as u32,
                    text: byte,
                    ends_line: false,
                });
            }
        }
    }
}

impl Start {
    fn of(line: &str) -> Self {
        let first = line.as_bytes()[0];
        let is_word = |c: char| c.is_alphanumeric() || c == '_';
        match first {
            b')' | b']' | b'}' => Self::Close,
            b'#' if !line.starts_with("#[") && !line.starts_with("#!") => Self::Label,
            b'"' | b'\'' | b'`' | b'@' | b'$' | b'#' | b'{' | b'[' | b'(' | b'<' => Self::Item,
            _ if !line.starts_with(is_word) => Self::Operator,
            _ => {
                let rest = line.trim_start_matches(is_word);
                let word = &line[..line.len() - rest.len()];
                let rest = rest.trim_start();
                let is_label = rest.trim_end() == ":"
                    || word == "case"
                    || word == "default" && rest.starts_with([':', '-', '=']);
                if is_label { Self::Label } else { Self::Item }
            }
        }
    }
}
