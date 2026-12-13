use std::cell::OnceCell;

use serde::Serialize;
use tree_sitter::{Node, SourceView, Tree};

use crate::format::{protected_ranges, trailing_whitespace};
use crate::tree::walk;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Diagnostic {
    pub rule: &'static str,
    pub message: String,
    pub start: Position,
    pub end: Position,
}

/// 1-based line and column, with columns counted in UTF-16 code units like JavaScript strings.
#[derive(Serialize)]
pub struct Position {
    pub line: u32,
    pub column: u32,
}

/// Lints the parsed prefix `code` of `view`'s parser text. Positions refer to the original source,
/// and text that the selected build hides is not linted.
pub fn lint(language: &str, view: &SourceView, code: &str, tree: Option<&Tree>) -> Vec<Diagnostic> {
    let lines = OnceCell::new();
    // Masking replaces each hidden byte, so UTF-16 columns must be counted in the original.
    let position = |byte| {
        lines
            .get_or_init(|| LineIndex::new(view.source()))
            .position(byte)
    };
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
    let hidden = view.excluded().unwrap_or_default();
    let protected = protected_ranges(language, code, tree, hidden);
    for mut range in trailing_whitespace(code, &protected) {
        if range.end == code.len() && range.end < view.source().len() {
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
    walk(root, |node, _| {
        if !node.has_error() {
            return false;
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

struct LineIndex<'a> {
    source: &'a str,
    checkpoints: Vec<(usize, u32, u32)>,
}

impl<'a> LineIndex<'a> {
    fn new(source: &'a str) -> Self {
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

    fn position(&self, byte: usize) -> Position {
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
