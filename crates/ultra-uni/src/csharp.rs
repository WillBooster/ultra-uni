use std::ops::Range;

use tree_sitter::{Node, Tree};

pub fn inactive_body(source: &str, node: Node) -> Range<usize> {
    let span = node.byte_range();
    let text = &source[span.clone()];
    let Some((header, rest)) = text.split_once('\n') else {
        return span.end..span.end;
    };
    let start = span.start + header.len() + 1;
    let last = rest.rsplit('\n').next().unwrap_or_default();
    let end = last.trim_start().strip_prefix('#').and_then(|directive| {
        let name = directive
            .trim_start()
            .split(|c: char| !c.is_ascii_alphabetic())
            .next()?;
        matches!(name, "elif" | "else" | "endif").then_some(span.end - last.len())
    });
    start..end.unwrap_or(span.end)
}

pub fn parse_inactive_body(body: &str) -> Option<Tree> {
    if body.is_empty() || body.lines().any(|line| line.trim_start().starts_with('#')) {
        return None;
    }
    let (_, tree) = crate::parse("csharp", body).ok()?;
    tree.filter(|tree| !tree.root_node().has_error())
}
