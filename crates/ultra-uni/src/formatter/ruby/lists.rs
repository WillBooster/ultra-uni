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
    if last_comma && let Some(&last) = elements.last() {
        parts.push(trailing_comma(f, last));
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

fn trailing_comma<'a>(f: &Formatter<'a>, last: Node<'a>) -> Doc {
    if last
        .parent()
        .is_some_and(|list| list.kind() == "argument_list")
    {
        return f.text(",");
    }
    f.if_break(f.text(","), f.empty())
}

pub fn has_final_comma(last: Node) -> bool {
    std::iter::successors(last.next_sibling(), |node| node.next_sibling())
        .find(|node| !node.is_extra())
        .is_some_and(|node| node.kind() == ",")
}

pub fn array<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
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
    match list.kind() {
        // RDoc's Ruby parser can consume the next declaration after an added comma.
        "argument_list" => has_final_comma(*last),
        "array" | "hash" => is_whole(*last),
        _ => false,
    }
}

/// Whether `comma` comes after the last element of a list that means the same without it.
pub fn is_optional_comma(comma: Node) -> bool {
    let Some(parent) = comma.parent() else {
        return false;
    };
    if !matches!(parent.kind(), "array" | "hash" | "element_reference") {
        return false;
    }
    std::iter::successors(comma.next_sibling(), |node| node.next_sibling())
        .find(|node| !node.is_extra())
        .is_some_and(|node| matches!(node.kind(), ")" | "]" | "}"))
}

/// Elements without brackets, each on its own line below the first one if they do not fit. Only for
/// elements after a keyword, because the column of elements after a name changes with the name.
pub fn aligned<'a>(f: &Formatter<'a>, elements: &[Node<'a>]) -> Doc {
    f.group(f.align_here(separated(f, elements, false)))
}

/// Elements without brackets, all but the first one indented on lines of their own if they do not fit.
pub fn continued<'a>(f: &Formatter<'a>, elements: &[Node<'a>]) -> Doc {
    let Some((&first, rest)) = elements.split_first() else {
        return f.empty();
    };
    if rest.is_empty() {
        return f.node(first);
    }
    let rest = separated(f, rest, false);
    f.group(f.concat([
        f.node(first),
        f.text(","),
        f.indent(f.concat([f.line(), rest])),
    ]))
}

pub fn parameters<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let elements: Vec<Node> = node.code_children().collect();
    if elements.is_empty() && !f.has_dangling_comments(node) {
        return f.empty();
    }
    let content = separated(f, &elements, false);
    enclosed(f, node, ["(", ")"], f.soft_line(), content)
}
