//! Changes the lines of the source where Go leaves a choice, so that the layout depends less on how
//! the code was written.

use std::ops::Range;

use super::{
    lines::Lines,
    statements::statements_of,
    width::{follows_instruction, precedes_instruction},
};
use crate::syntax::{Node, SyntaxTree};

/// Removes blank lines at the start and end of blocks and lists, and gives each statement of a
/// function a line.
pub fn normalize(tree: &SyntaxTree, lines: &mut Lines) {
    let source = tree.source;
    let mut joined = Vec::new();
    let mut breaks = Vec::new();
    for node in tree.nodes() {
        match node.kind() {
            "{" | "(" | ":" if opens_block(node, lines) => {
                joined.extend(blank_lines(source, node.end()));
            }
            "}" | ")" => {
                let before = source[..node.start()].trim_end().len();
                joined.extend(blank_lines(source, before));
            }
            "block" if is_function_body(node) => {
                let statements = statements_of(node);
                let close = node.end() - 1;
                match statements[..] {
                    [] => {
                        let is_empty = source[node.start() + 1..close].trim().is_empty();
                        joined.extend(is_empty.then_some(node.start() + 1..close + 1));
                    }
                    [first, _, ..] => {
                        let is_one_line = lines.line(node.start()) == lines.line(close)
                            && !precedes_instruction(source, node.end())
                            && !follows_instruction(source, start_of_line(source, node.start()));
                        breaks.extend(is_one_line.then_some([first.start(), close]));
                    }
                    [_] => {}
                }
            }
            _ => {}
        }
    }
    joined.sort_unstable_by_key(|range| (range.start, std::cmp::Reverse(range.end)));
    joined.dedup_by(|next, range| next.start < range.end);
    lines.join(&joined);
    lines.break_at(breaks.into_iter().flatten());
}

fn start_of_line(source: &str, offset: usize) -> usize {
    source[..offset].rfind('\n').map_or(0, |at| at + 1)
}

fn is_function_body(block: Node) -> bool {
    block.field_name() == Some("body")
        && block.parent().is_some_and(|parent| {
            matches!(
                parent.kind(),
                "function_declaration" | "method_declaration" | "func_literal"
            )
        })
}

fn opens_block(token: Node, lines: &Lines) -> bool {
    let Some(parent) = token.parent() else {
        return false;
    };
    match parent.kind() {
        // A blank line keeps the lines of a long signature apart from the body.
        "block" if is_function_body(parent) => {
            let function = parent.parent().expect("a body has a function");
            lines.line(function.start()) == lines.line(token.start())
        }
        "keyed_element" | "slice_expression" => false,
        "labeled_statement" => false,
        kind => token.kind() != ":" || kind.ends_with("_case"),
    }
}

/// Where the lines start that are blank in the whitespace after `offset`.
fn blank_lines(source: &str, offset: usize) -> Option<Range<usize>> {
    let gap = &source[offset..];
    let gap = &gap[..gap.len() - gap.trim_start().len()];
    let (first, last) = (gap.find('\n')?, gap.rfind('\n')?);
    (first < last).then_some(offset + first + 1..offset + last + 1)
}
