use std::ops::Range;

use super::{File, MAX_DEPTH, line_at};
use crate::syntax::SyntaxTree;

/// Openers of the comments of every language, the longest first.
const MARKERS: &[&str] = &["<%--", "<!--", "//", "/*", "{-", "--", "#"];

/// How many lines of comments above a statement to read.
const MAX_LINES: usize = 20;

/// The comment that covers `byte`.
pub fn at(file: File, byte: usize) -> Option<Range<usize>> {
    // `Node::parent` starts at the root every time, so this goes down once instead of up.
    let mut cursor = file.root.walk();
    for _ in 0..MAX_DEPTH {
        let node = cursor.node();
        let is_comment = node.is_named() && node.kind().contains("comment")
            // The JSP grammar reads `<%-- --%>` as a directive.
            || node.kind() == "dash_directive" && file.text(node).starts_with("<%--");
        if is_comment {
            return (node.start_byte() <= byte).then(|| node.byte_range());
        }
        cursor.goto_first_child_for_byte(byte)?;
    }
    None
}

pub fn custom_at(tree: &SyntaxTree, byte: usize) -> Option<Range<usize>> {
    let last = tree.first_node_at(byte + 1).checked_sub(1)?;
    std::iter::successors(Some(tree.node(last)), |node| node.parent())
        .take(4)
        .find(|node| node.kind() == "comment")
        .map(|node| node.range())
}

/// The first comment that starts in `range`.
pub fn first_in(file: File, range: Range<usize>) -> Option<Range<usize>> {
    let text = file.code.get(range.clone())?;
    let mut offsets: Vec<usize> = MARKERS
        .iter()
        .flat_map(|marker| text.match_indices(marker).map(|(offset, _)| offset))
        .collect();
    offsets.sort_unstable();
    offsets
        .into_iter()
        .find_map(|offset| at(file, range.start + offset).filter(|it| it.start >= range.start))
}

/// The text of the comment lines directly above the line of `byte`.
pub fn above(file: File, byte: usize) -> String {
    let mut text = String::new();
    let mut line = line_at(file.code, byte);
    for _ in 0..MAX_LINES {
        let Some(end) = line.start.checked_sub(1) else {
            break;
        };
        line = line_at(file.code, end);
        let content = file.code[line.clone()].trim_start();
        let start = line.end - content.len();
        if content.trim().is_empty() || at(file, start).is_none() {
            break;
        }
        text.push_str(content);
        text.push('\n');
    }
    text
}
