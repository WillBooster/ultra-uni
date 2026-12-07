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
    // Disable conditional branch selection without removing literal or comment delimiters
    // on the same line. Token spans still refer to the original physical source.
    let mut text = body.as_bytes().to_vec();
    let mut offset = 0;
    for line in body.split_inclusive('\n') {
        let trimmed = line.trim_start();
        if trimmed.strip_prefix('#').is_some_and(|rest| {
            matches!(
                rest.trim_start()
                    .split(|c: char| !c.is_alphanumeric() && c != '_')
                    .next(),
                Some("if" | "elif" | "else" | "endif")
            )
        }) {
            text[offset + line.len() - trimmed.len()] = b' ';
        }
        offset += line.len();
    }
    loop {
        let (_, tree) = crate::parse("csharp", std::str::from_utf8(&text).ok()?).ok()?;
        let tree = tree?;
        if !mask_directive_messages(&mut text, &tree) {
            return Some(tree);
        }
    }
}

fn mask_directive_messages(text: &mut [u8], tree: &Tree) -> bool {
    let mut changed = false;
    crate::tree::walk(tree.root_node(), |node, _| {
        if !matches!(
            node.kind(),
            "preproc_warning" | "preproc_error" | "preproc_region" | "preproc_endregion"
        ) {
            return true;
        }
        // Directive messages are free-form: a quote or comment opener in a message cannot
        // consume code on the following line. Only mask directives identified by the parser.
        let line = &mut text[node.start_byte()..];
        let end = line
            .iter()
            .position(|&b| b == b'\n' || b == b'\r')
            .unwrap_or(line.len());
        line[..end].fill(b' ');
        changed = true;
        false
    });
    changed
}
