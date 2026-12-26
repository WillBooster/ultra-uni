//! Assignment targets, parameters, and the patterns of `match` statements.

use super::{brackets, expressions, parentheses};
use crate::{
    formatter::{Doc, Formatter},
    syntax::Node,
};

pub fn pattern<'a>(f: &Formatter<'a>, node: Node<'a>) -> Option<Doc> {
    Some(match node.kind() {
        "pattern_list" => targets(f, node),
        "tuple_pattern" if super::is_sequence_target(Some(node)) => targets(f, node),
        "tuple_pattern" | "list_pattern" | "dict_pattern" => sequence(f, node),
        "class_pattern" => {
            let mut children = node.code_children();
            let name = f.node(children.next()?);
            let patterns: Vec<Node> = children.collect();
            let patterns = brackets::separated(f, &patterns, |pattern| f.node(pattern));
            let arguments = brackets::enclosed(f, node, ["(", ")"], f.group(patterns));
            f.concat([name, arguments])
        }
        "case_pattern" | "complex_pattern" | "splat_pattern" | "keyword_pattern"
        | "union_pattern" => tokens(f, node.children()),
        "default_parameter" => {
            let value = parentheses::optional(f, node.field("value")?);
            f.concat([f.node(node.field("name")?), f.text("="), value])
        }
        "typed_parameter" | "typed_default_parameter" => {
            let annotation = parentheses::optional(f, node.field("type")?);
            let mut parts = vec![f.node(node.field("name")?), f.text(": "), annotation];
            if let Some(value) = node.field("value") {
                parts.extend([f.text(" = "), parentheses::optional(f, value)]);
            }
            f.concat(parts)
        }
        "default_type_parameter" => default_type_parameter(f, node),
        _ => return None,
    })
}

/// Several targets, without parentheses unless they need them.
fn targets<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let elements: Vec<Node> = node.code_children().collect();
    if let [element] = elements[..] {
        let content = f.concat([f.node(element), f.text(",")]);
        return brackets::enclosed(f, node, ["(", ")"], content);
    }
    let content = brackets::separated(f, &elements, |element| f.node(element));
    f.group(parentheses::if_broken(f, content))
}

// code-gauge-allow functionNcss -- one pass that groups tokens into elements
fn sequence<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let (open, close) = match node.kind() {
        "tuple_pattern" => ("(", ")"),
        "list_pattern" => ("[", "]"),
        _ => ("{", "}"),
    };
    // A pattern can hold tokens outside nodes, such as `_`, so commas separate the elements.
    let mut parts = Vec::new();
    let mut element = Vec::new();
    let mut commas = 0;
    let inside = node
        .children()
        .filter(|child| !child.is_extra() && child.kind() != open && child.kind() != close);
    for child in inside {
        if child.kind() == "," {
            commas += 1;
            parts.push(tokens(f, element.drain(..)));
        } else {
            element.push(child);
        }
    }
    let is_single = node.kind() == "tuple_pattern" && commas < 2;
    let has_last = !element.is_empty();
    if has_last {
        parts.push(tokens(f, element.drain(..)));
    }
    if parts.is_empty() {
        return brackets::enclosed(f, node, [open, close], f.empty());
    }
    let separator = f.concat([f.text(","), f.line()]);
    let comma = if is_single && !has_last {
        f.text(",")
    } else if is_single && commas == 0 {
        f.empty()
    } else {
        f.if_break(f.text(","), f.empty())
    };
    let content = f.concat([f.join(separator, parts), comma]);
    brackets::enclosed(f, node, [open, close], content)
}

/// The parts of a pattern in a `case`.
fn tokens<'a>(f: &Formatter<'a>, children: impl Iterator<Item = Node<'a>>) -> Doc {
    let mut parts = Vec::new();
    let mut follows_value = false;
    for child in children.filter(|child| !child.is_extra()) {
        let kind = child.kind();
        let is_binary = follows_value && matches!(kind, "+" | "-");
        follows_value = child.is_named();
        if breaks(child) && !has_parentheses(child) {
            parts.push(f.group(parentheses::if_broken(f, f.node(child))));
        } else if child.is_named() {
            parts.push(f.node(child));
        } else if is_binary {
            parts.push(f.text(format!(" {kind} ")));
        } else if kind == "|" {
            parts.extend([f.line(), f.text("| ")]);
        } else if kind == ":" {
            parts.push(f.text(": "));
        } else {
            parts.push(f.text(child.text()));
        }
    }
    f.concat(parts)
}

/// Whether the pattern `node` can have line breaks outside brackets.
fn breaks(node: Node) -> bool {
    matches!(node.kind(), "union_pattern" | "concatenated_string")
}

/// Whether parentheses around the pattern `node` stay or belong to the union it is in.
fn has_parentheses(node: Node) -> bool {
    node.parent().is_some_and(|parent| {
        parent.kind() == "union_pattern" || parent.parent().is_some_and(is_group)
    })
}

fn default_type_parameter<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let mut parts = Vec::new();
    for child in node.children().filter(|child| !child.is_extra()) {
        parts.push(match child.kind() {
            "=" => f.text(" = "),
            ":" => f.text(": "),
            _ if child.is_named() => expressions::element(f, child),
            _ => f.text(child.text()),
        });
    }
    f.concat(parts)
}

/// The pattern in parentheses that only group it, or `pattern` itself.
fn grouped<'a>(f: &Formatter<'a>, pattern: Node<'a>) -> Node<'a> {
    let mut children = pattern.code_children();
    match children.next() {
        Some(group) if is_group(group) && f.comments_in(group.range()).is_empty() => group
            .code_children()
            .next()
            .map_or(pattern, |inner| grouped(f, inner)),
        _ => pattern,
    }
}

/// Whether `node` is a pattern in parentheses, not a sequence.
pub fn is_group(node: Node) -> bool {
    node.kind() == "tuple_pattern"
        && node
            .parent()
            .is_some_and(|parent| matches!(parent.kind(), "case_pattern" | "keyword_pattern"))
        && node
            .code_children()
            .next()
            .is_some_and(|child| child.kind() == "case_pattern")
        && !node.children().any(|child| child.kind() == ",")
}

/// The patterns of a `case`, in parentheses if a single one does not fit.
pub fn case_patterns<'a>(f: &Formatter<'a>, clause: Node<'a>) -> Doc {
    let patterns: Vec<Node> = clause
        .code_children()
        .filter(|child| child.kind() == "case_pattern")
        .collect();
    let has_comma = clause.children().any(|child| child.kind() == ",");
    match patterns[..] {
        [pattern] if has_comma => f.concat([f.node(pattern), f.text(",")]),
        [pattern] => {
            let inner = grouped(f, pattern);
            let has_lost_parentheses = |child| breaks(child) && has_parentheses(child);
            if inner
                .code_children()
                .next()
                .is_some_and(has_lost_parentheses)
            {
                f.group(parentheses::if_broken(f, f.node(inner)))
            } else {
                f.node(inner)
            }
        }
        _ => f.join(
            f.text(", "),
            patterns.iter().map(|&pattern| f.node(pattern)),
        ),
    }
}
