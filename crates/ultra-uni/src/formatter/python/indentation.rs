//! Whether Python sees the blocks that the grammar sees. The grammar counts every tab as eight
//! columns, but Python moves to the next multiple of eight.

use crate::syntax::{Node, SyntaxTree};

/// How deep a line is with tab stops at eight columns, and with tabs of one column.
#[derive(Clone, Copy, PartialEq)]
struct Depth {
    column: usize,
    alternative: usize,
}

/// Whether the lines of each block are as deep as each other and deeper than its header.
/// `is_strict` applies the rule of Python 3, for which this must not depend on the size of tabs.
pub fn is_consistent(tree: &SyntaxTree, is_strict: bool) -> bool {
    let depth = |node| {
        depth(node).map(|depth| Depth {
            alternative: if is_strict { depth.alternative } else { 0 },
            ..depth
        })
    };
    let is_deeper = |inner: Depth, outer: Depth| {
        inner.column > outer.column && (!is_strict || inner.alternative > outer.alternative)
    };
    tree.nodes().all(|node| match node.kind() {
        "module" | "block" => {
            let mut lines = node.code_children().filter_map(depth);
            let Some(first) = lines.next() else {
                return true;
            };
            let header = node.parent().and_then(depth);
            header.is_none_or(|header| is_deeper(first, header)) && lines.all(|line| line == first)
        }
        "elif_clause" | "else_clause" | "except_clause" | "finally_clause" => {
            match (depth(node), node.parent().and_then(depth)) {
                (Some(clause), Some(statement)) => clause == statement,
                _ => true,
            }
        }
        _ => true,
    })
}

/// The depth of `node` if it is the first on its logical line.
fn depth(node: Node) -> Option<Depth> {
    let before = &node.source()[..node.start()];
    let line_start = before.trim_end_matches([' ', '\t', '\u{c}']).len();
    let previous = &before[..line_start];
    if !previous.is_empty() && !previous.ends_with('\n') || previous.ends_with("\\\n") {
        return None;
    }
    let mut depth = Depth {
        column: 0,
        alternative: 0,
    };
    for character in before[line_start..].chars() {
        match character {
            ' ' => {
                depth.column += 1;
                depth.alternative += 1;
            }
            '\t' => {
                depth.column = (depth.column / 8 + 1) * 8;
                depth.alternative += 1;
            }
            _ => {
                depth = Depth {
                    column: 0,
                    alternative: 0,
                }
            }
        }
    }
    Some(depth)
}
