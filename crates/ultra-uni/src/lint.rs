use std::{cell::OnceCell, ops::Range};

use serde::Serialize;
use tree_sitter::{Node, Tree};

use crate::format::{protected_ranges, trailing_whitespace};
use crate::tree::walk;

#[derive(Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Diagnostic {
    pub rule: &'static str,
    pub message: String,
    pub start: Position,
    pub end: Position,
}

/// 1-based line and column, with columns counted in UTF-16 code units like JavaScript strings.
#[derive(Serialize, PartialEq, Eq, PartialOrd, Ord, Clone, Copy)]
pub struct Position {
    pub line: u32,
    pub column: u32,
}

/// Lints the parsed prefix `code` of the parser text for `source`. Positions refer to `source`, and
/// `hidden` text is not linted.
pub fn lint(
    language: &str,
    source: &str,
    code: &str,
    hidden: &[Range<usize>],
    tree: Option<&Tree>,
) -> Vec<Diagnostic> {
    let lines = OnceCell::new();
    // Masking replaces each hidden byte, so UTF-16 columns must be counted in the original.
    let position = |byte| lines.get_or_init(|| LineIndex::new(source)).position(byte);
    let mut diagnostics = Vec::new();
    if let Some(tree) = tree {
        collect_syntax_errors(&position, tree.root_node(), &mut diagnostics);
        crate::rules::check(language, code, tree.root_node(), |node, rule, message| {
            diagnostics.push(Diagnostic {
                rule,
                message: message.to_owned(),
                start: position(node.start_byte()),
                end: position(node.end_byte()),
            });
        });
    }
    let protected = protected_ranges(language, code, tree, hidden);
    for mut range in trailing_whitespace(code, &protected) {
        if range.end == code.len() && range.end < source.len() {
            continue;
        }
        // `format` converts CRLF, but a CRLF line ending alone is not trailing whitespace.
        if code[range.clone()].ends_with('\r') {
            range.end -= 1;
        }
        if range.is_empty() {
            continue;
        }
        diagnostics.push(Diagnostic {
            rule: "trailing-whitespace",
            message: "Trailing whitespace".to_owned(),
            start: position(range.start),
            end: position(range.end),
        });
    }
    diagnostics.sort_by_key(|diagnostic| (diagnostic.start.line, diagnostic.start.column));
    diagnostics
}

/// `syntax-error` diagnostics for `errors`, each a range of `source` and its message. A range's
/// line terminator is not part of the diagnostic.
pub fn syntax_errors(
    source: &str,
    errors: impl IntoIterator<Item = (Range<usize>, String)>,
) -> Vec<Diagnostic> {
    let lines = LineIndex::new(source);
    errors
        .into_iter()
        .map(|(range, message)| {
            let content = source[range.clone()].trim_end_matches(['\n', '\r']).len();
            Diagnostic {
                rule: "syntax-error",
                message,
                start: lines.position(range.start),
                end: lines.position(range.start + content),
            }
        })
        .collect()
}

/// Diagnostics of several configurations of one file in position order, each reported once.
pub fn sorted(mut diagnostics: Vec<Diagnostic>) -> Vec<Diagnostic> {
    diagnostics.sort_by(|a, b| {
        (a.start, a.end, a.rule, &a.message).cmp(&(b.start, b.end, b.rule, &b.message))
    });
    diagnostics.dedup();
    diagnostics
}

/// Whether `lint` reports a `syntax-error`. `Node::has_error` also counts invisible zero-width
/// MISSING tokens, such as the implicit end tag that tree-sitter-html inserts after an unclosed
/// `<pre>`.
pub fn has_syntax_errors(tree: &Tree) -> bool {
    let mut found = false;
    walk(tree.root_node(), |node, _| {
        if found || !node.has_error() {
            return false;
        }
        if node.is_error() || node.is_missing() {
            found = true;
            return false;
        }
        true
    });
    found
}

fn collect_syntax_errors(
    position: &impl Fn(usize) -> Position,
    root: Node,
    diagnostics: &mut Vec<Diagnostic>,
) {
    walk(root, |node, depth| {
        if !node.has_error() {
            return false;
        }
        // A grammar can wrap a file it cannot reduce in an ERROR root, whose nested errors still
        // locate the problems.
        if depth == 0 && node.is_error() && node.children(&mut node.walk()).any(|c| c.has_error()) {
            return true;
        }
        let message = if node.is_error() {
            "Unexpected syntax".to_owned()
        } else if node.is_missing() {
            format!("Missing {}", node.kind())
        } else {
            return true;
        };
        diagnostics.push(Diagnostic {
            rule: "syntax-error",
            message,
            start: position(node.start_byte()),
            end: position(node.end_byte()),
        });
        false
    });
}

pub struct LineIndex<'a> {
    source: &'a str,
    checkpoints: Vec<(usize, u32, u32)>,
}

impl<'a> LineIndex<'a> {
    pub fn new(source: &'a str) -> Self {
        let mut checkpoints = vec![(0, 1, 1)];
        let (mut line, mut column) = (1, 1);
        let mut checkpoint = 0;
        for (start, ch) in source.char_indices() {
            let end = start + ch.len_utf8();
            if ch == '\n' {
                line += 1;
                column = 1;
            } else {
                column += ch.len_utf16() as u32;
            }
            if ch == '\n' || end - checkpoint >= 256 {
                checkpoints.push((end, line, column));
                checkpoint = end;
            }
        }
        Self {
            source,
            checkpoints,
        }
    }

    pub fn position(&self, byte: usize) -> Position {
        let index = self
            .checkpoints
            .partition_point(|&(start, _, _)| start <= byte)
            - 1;
        let (start, line, column) = self.checkpoints[index];
        Position {
            line,
            column: column + self.source[start..byte].encode_utf16().count() as u32,
        }
    }
}
