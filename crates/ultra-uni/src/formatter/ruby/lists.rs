//! Everything between brackets, and lists without them.

use super::{calls, suites};
use crate::{
    formatter::{Doc, Formatter, json},
    syntax::Node,
};

/// `content` between brackets, on lines of its own if it does not fit on one. `padding` is what
/// separates it from the brackets on one line.
pub fn enclosed<'a>(
    f: &Formatter<'a>,
    node: Node<'a>,
    brackets: [&'a str; 2],
    padding: Doc,
    content: Doc,
) -> Doc {
    f.group(enclosed_lines(f, node, brackets, padding, content))
}

/// Whether a comment in `node` is about the elements on its line, so that they have to stay there.
pub fn keeps_lines<'a>(f: &Formatter<'a>, node: Node<'a>) -> bool {
    let starts_line = |comment: Node| {
        let source = node.source();
        let line_start = source[..comment.start()].rfind('\n').map_or(0, |at| at + 1);
        let line = &source[line_start.max(node.start())..comment.start()];
        let after_first = line.chars().skip(1);
        line_start <= node.start() && !after_first.collect::<String>().trim().is_empty()
            || line.trim_end_matches([' ', ',']).contains(", ")
    };
    f.comments_in(node.range()).iter().any(|&comment| {
        comment.parent().map(Node::index) == Some(node.index())
            && suites::is_line_directive(comment.text())
            && starts_line(comment)
    })
}

fn enclosed_lines<'a>(
    f: &Formatter<'a>,
    node: Node<'a>,
    [open, close]: [&'a str; 2],
    padding: Doc,
    content: Doc,
) -> Doc {
    let mut parts = vec![f.text(open)];
    let mut comments = Vec::new();
    for (comment, doc) in f.dangling(node) {
        if comments.is_empty() && !suites::starts_line(comment) {
            parts.push(f.line_suffix(f.concat([f.space(), doc])));
            parts.push(f.break_parent());
        } else {
            comments.push((comment, doc));
        }
    }
    let mut lines = Vec::new();
    if !comments.is_empty() {
        lines.extend([f.hard_line(), f.comment_lines(comments)]);
    }
    if content != f.empty() {
        lines.extend([padding, content]);
    }
    if !lines.is_empty() {
        parts.push(f.indent(f.concat(lines)));
        parts.push(padding);
    } else if parts.len() > 1 {
        parts.push(f.hard_line());
    }
    parts.push(f.text(close));
    f.concat(parts)
}

/// `elements` with commas between them. Blank lines between them stay where each has a line of
/// its own.
pub fn separated<'a>(f: &Formatter<'a>, elements: &[Node<'a>], last_comma: bool) -> Doc {
    let mut parts = Vec::new();
    for &element in elements {
        if !parts.is_empty() {
            parts.push(f.text(","));
            if f.blank_lines_before(element) > 0 {
                parts.push(f.soft_line());
            }
            parts.push(f.line());
        }
        parts.push(f.node(element));
    }
    if last_comma {
        parts.push(f.if_break(f.text(","), f.empty()));
    }
    if elements.len() > 1
        && elements
            .iter()
            .any(|&element| suites::has_statement_lines(element))
    {
        parts.push(f.break_parent());
    }
    f.concat(parts)
}

pub fn array<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    if keeps_lines(f, node) {
        return suites::written(f, node);
    }
    let elements: Vec<Node> = node.code_children().collect();
    let is_number = |node: &Node| {
        let is_simple = |kind: &str| matches!(kind, "integer" | "float");
        let operand = || node.field("operand").map_or("", Node::kind);
        is_simple(node.kind()) || node.kind() == "unary" && is_simple(operand())
    };
    let content = if elements.is_empty() {
        f.empty()
    } else if elements.iter().all(is_number) {
        f.concat([
            json::numbers(f, &elements),
            f.if_break(f.text(","), f.empty()),
        ])
    } else {
        separated(f, &elements, allows_last_comma(&elements))
    };
    enclosed(f, node, ["[", "]"], f.soft_line(), content)
}

pub fn hash<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    if keeps_lines(f, node) {
        return suites::written(f, node);
    }
    let elements: Vec<Node> = node.code_children().collect();
    if elements.is_empty() {
        return enclosed(f, node, ["{", "}"], f.soft_line(), f.empty());
    }
    let content = separated(f, &elements, allows_last_comma(&elements));
    enclosed(f, node, ["{", "}"], f.line(), content)
}

/// Whether a comma can follow the last one of `elements`.
pub fn allows_last_comma(elements: &[Node]) -> bool {
    let Some(last) = elements.last() else {
        return false;
    };
    let is_whole = |node: Node| match node.kind() {
        "block_argument" | "forward_argument" | "return" | "break" | "next" | "yield" => false,
        "splat_argument" | "hash_splat_argument" => node.code_children().next().is_some(),
        "call" => !calls::is_command(node),
        "unary" => node
            .field("operator")
            .is_some_and(|operator| operator.kind() != "not"),
        _ => true,
    };
    let Some(list) = last.parent() else {
        return false;
    };
    let allows_comma = match list.kind() {
        "argument_list" => list.parent().is_none_or(|owner| owner.kind() != "yield"),
        "array" | "hash" => true,
        _ => false,
    };
    allows_comma && is_whole(*last)
}

/// Whether `comma` comes after the last element of a list that means the same without it.
pub fn is_optional_comma(comma: Node) -> bool {
    let Some(parent) = comma.parent() else {
        return false;
    };
    if !matches!(
        parent.kind(),
        "argument_list" | "array" | "hash" | "element_reference"
    ) {
        return false;
    }
    std::iter::successors(comma.next_sibling(), |node| node.next_sibling())
        .find(|node| !node.is_extra())
        .is_some_and(|node| matches!(node.kind(), ")" | "]" | "}"))
}

/// Elements without brackets, each on its own line below the first one if they do not fit.
pub fn aligned<'a>(f: &Formatter<'a>, elements: &[Node<'a>]) -> Doc {
    f.group(f.align_here(separated(f, elements, false)))
}

pub fn parameters<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    if keeps_lines(f, node) {
        // RDoc's default parser overlooks a modifier inside added parentheses.
        let written = suites::written(f, node);
        return if calls::has_parentheses(node) {
            written
        } else {
            f.concat([f.space(), written])
        };
    }
    let elements: Vec<Node> = node.code_children().collect();
    if elements.is_empty() && !f.has_dangling_comments(node) {
        return f.empty();
    }
    let content = separated(f, &elements, false);
    enclosed(f, node, ["(", ")"], f.soft_line(), content)
}
