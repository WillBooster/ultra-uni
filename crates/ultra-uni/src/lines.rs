use serde::Serialize;
use tree_sitter::{Node, Tree};

use crate::syntax::SyntaxTree;
use crate::tree::{KindCache, walk};

#[derive(Serialize)]
pub struct LineMetrics {
    pub total: u32,
    pub code: u32,
    pub comment: u32,
    pub blank: u32,
}

#[derive(Clone, Copy, PartialEq)]
enum LineKind {
    Blank,
    Unmarked,
    Comment,
    Code,
}

/// A line is blank when it holds only whitespace, a comment line when every token on it is part of
/// a comment, and a code line otherwise.
pub fn measure_lines(source: &str, tree: Option<&Tree>) -> LineMetrics {
    let Some(tree) = tree else {
        let mut total = 0;
        let mut blank = 0;
        for line in source.lines() {
            total += 1;
            if line.trim().is_empty() {
                blank += 1;
            }
        }
        return LineMetrics {
            total,
            code: total - blank,
            comment: 0,
            blank,
        };
    };
    let mut kinds: Vec<LineKind> = source
        .lines()
        .map(|line| {
            if line.trim().is_empty() {
                LineKind::Blank
            } else {
                LineKind::Unmarked
            }
        })
        .collect();
    mark_lines(source, tree.root_node(), &mut kinds, true);
    let mut metrics = LineMetrics {
        total: kinds.len() as u32,
        code: 0,
        comment: 0,
        blank: 0,
    };
    for kind in kinds {
        match kind {
            LineKind::Blank => metrics.blank += 1,
            LineKind::Comment => metrics.comment += 1,
            LineKind::Code | LineKind::Unmarked => metrics.code += 1,
        }
    }
    metrics
}

/// Line counts for a file parsed directly into the shared syntax tree.
pub fn measure_syntax_lines(tree: &SyntaxTree) -> LineMetrics {
    let mut lines = LineMetrics {
        total: 0,
        code: 0,
        comment: 0,
        blank: 0,
    };
    let mut leaves = tree
        .nodes()
        .filter(|node| node.first_child().is_none())
        .peekable();
    let mut start = 0;
    for line in tree.source.split_inclusive('\n') {
        let end = start + line.len();
        while leaves.next_if(|leaf| leaf.end() <= start).is_some() {}
        let mut has_comment = false;
        let mut has_code = false;
        // A leaf that reaches the next line stays for it.
        while let Some(leaf) = leaves.peek().filter(|leaf| leaf.start() < end) {
            has_comment |= leaf.is_extra();
            has_code |= !leaf.is_extra();
            if leaf.end() > end {
                break;
            }
            leaves.next();
        }
        lines.total += 1;
        if line.trim().is_empty() {
            lines.blank += 1;
        } else if has_comment && !has_code {
            lines.comment += 1;
        } else {
            lines.code += 1;
        }
        start = end;
    }
    lines
}

#[derive(Clone, Copy)]
enum TokenKind {
    Inactive,
    Comment,
    Directive,
    Other,
}

fn mark_lines(source: &str, root: Node, kinds: &mut [LineKind], expand_inactive: bool) {
    let mut tokens = KindCache::new();
    walk(root, |node, _| {
        let row = node.start_position().row;
        if kinds.get(row) == Some(&LineKind::Code) && node.end_position().row == row {
            return false;
        }
        let token = tokens.get(node.kind_id(), || TokenKind::of(node.kind()));
        if expand_inactive && matches!(token, TokenKind::Inactive) {
            mark_inactive_lines(source, node, kinds);
            return false;
        }
        let is_comment = node.is_named() && token.is_comment(source, node);
        if !is_comment && node.child_count() > 0 {
            return true;
        }
        let kind = if is_comment {
            LineKind::Comment
        } else {
            LineKind::Code
        };
        mark_token(&source[node.byte_range()], &mut kinds[row..], kind);
        false
    });
}

fn mark_token(text: &str, lines: &mut [LineKind], kind: LineKind) {
    // Template text can span lines to which it contributes only whitespace.
    for (line, segment) in lines.iter_mut().zip(text.split('\n')) {
        if *line != LineKind::Code && !segment.trim().is_empty() {
            *line = kind;
        }
    }
}

impl TokenKind {
    fn of(kind: &str) -> Self {
        match kind {
            "preproc_inactive" => Self::Inactive,
            "directive" | "output_directive" => Self::Directive,
            "haddock" => Self::Comment,
            _ if kind.contains("comment") => Self::Comment,
            _ => Self::Other,
        }
    }

    fn is_comment(self, source: &str, node: Node) -> bool {
        match self {
            Self::Comment => true,
            // The JSP grammar parses <%-- --%> as a directive.
            Self::Directive => source[node.start_byte()..].starts_with("<%--"),
            _ => false,
        }
    }
}

fn mark_inactive_lines(source: &str, node: Node, kinds: &mut [LineKind]) {
    let body = &source[crate::csharp::inactive_body(source, node)];
    if let Some(tree) = crate::csharp::inactive_comment_tree(body) {
        mark_lines(
            body,
            tree.root_node(),
            &mut kinds[node.start_position().row + 1..],
            false,
        );
    }
}
