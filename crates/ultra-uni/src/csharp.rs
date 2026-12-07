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

pub fn inactive_comment_tree(body: &str) -> Option<Tree> {
    if body.is_empty() {
        return None;
    }
    // Each branch is a source fragment. Mask directive lines so the scanner cannot swallow
    // the following branch again, retaining byte and line offsets in the original text.
    let mut text = body.as_bytes().to_vec();
    let mut offset = 0;
    for line in body.split_inclusive('\n') {
        let end = offset + line.len();
        if line.trim_start().starts_with('#') {
            for byte in &mut text[offset..end] {
                if *byte != b'\n' && *byte != b'\r' {
                    *byte = b' ';
                }
            }
        }
        offset = end;
    }
    let masked = std::str::from_utf8(&text).ok()?;
    crate::parse("csharp", masked).ok()?.1
}
