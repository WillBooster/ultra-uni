//! Prints words, operators, and brackets in a row.

use super::super::{Doc, Formatter};
use crate::syntax::Node;

/// What is printed without a line break in it, unless it has brackets.
struct Word<'a> {
    first: Node<'a>,
    last: Node<'a>,
    doc: Doc,
    ends_line: bool,
}

/// The words of a selector, an item, or a guard, as many on each line as fit.
pub fn words<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let words = split(f, node, false);
    if let [word] = &words[..] {
        return word.doc;
    }
    let mut parts = Vec::with_capacity(words.len() * 2);
    let mut separator = None;
    for word in &words {
        let is_first = separator.is_none();
        parts.extend(separator.take());
        let content = if is_first {
            word.doc
        } else {
            f.indent(word.doc)
        };
        let line = f.indent(if word.ends_line {
            f.hard_line()
        } else {
            f.line()
        });
        if !word.ends_line && is_bracket(word.last) {
            // The line that a broken bracket ends has room for the next word.
            let id = f.group_id();
            parts.push(f.group_with_id(id, content));
            separator = Some(f.if_group_breaks(id, f.group(line), line));
        } else {
            parts.push(content);
            separator = Some(line);
        }
    }
    f.fill(parts)
}

fn is_bracket(node: Node) -> bool {
    matches!(node.kind(), "parens" | "list" | "arguments")
}

/// How loosely the operator `node` binds, or 0 if it is none. Lines break only before the operators
/// that bind most loosely, because these show the structure.
fn looseness(node: Node) -> u8 {
    match node.text() {
        "or" => 5,
        "and" => 4,
        _ if node.is_named() => 0,
        "+" | "-" => 2,
        "*" | "/" => 1,
        ":" => 0,
        _ => 3,
    }
}

// code-gauge-allow functionCognitiveComplexity -- one condition per reason to keep words together
// code-gauge-allow functionNcss -- one condition per reason to keep words together
/// Splits `node` where a line can break: at whitespace, but not after an operator or before a flag
/// such as `!important`. A slash joins two parts of a value, except in a grid.
fn split<'a>(f: &Formatter<'a>, node: Node<'a>, breaks_at_slash: bool) -> Vec<Word<'a>> {
    let is_selector = node.kind() == "selector";
    let loosest = node.children().map(looseness).max().unwrap_or(0);
    let mut words = Vec::new();
    let mut parts = Vec::new();
    let mut first = None;
    let mut last: Option<Node> = None;
    let mut spaced = false;
    for child in node.children() {
        if child.kind() == "space" {
            let next = child.next_sibling();
            let is_flag = next.is_some_and(|next| next.kind() == "flag");
            let is_clause = [last, next]
                .iter()
                .flatten()
                .any(|node| matches!(node.text(), "with" | "using"));
            let introduces = is_clause || last.is_some_and(|last| last.text() == "when");
            let binds = |node: Node| {
                !is_selector
                    && ((1..loosest).contains(&looseness(node))
                        || node.kind() == "/" && !breaks_at_slash)
            };
            let follows_operator =
                last.is_some_and(|last| looseness(last) > 0 || last.kind() == ":");
            let is_kept = is_flag || introduces || follows_operator || next.is_some_and(binds);
            if last.is_some_and(is_line_comment) || !is_kept {
                push_word(f, &mut words, &mut parts, first.take(), last);
            } else {
                parts.push(f.space());
            }
            spaced = true;
            continue;
        }
        if last.is_some_and(|last| last.kind() == ",") {
            push_word(f, &mut words, &mut parts, first.take(), last);
        }
        let follows_comment = last.is_some_and(Node::is_extra);
        if last.is_some_and(is_line_comment) && !parts.is_empty() {
            push_word(f, &mut words, &mut parts, first.take(), last);
        } else if (child.is_extra() || follows_comment)
            && !spaced
            && last.is_some_and(|last| {
                f.source()[last.end()..child.start()].contains([' ', '\n', '\t'])
            })
        {
            parts.push(f.space());
        }
        spaced = false;
        first.get_or_insert(child);
        last = Some(child);
        parts.push(if child.is_extra() {
            f.verbatim(child.range())
        } else {
            f.node(child)
        });
    }
    push_word(f, &mut words, &mut parts, first, last);
    words
}

fn push_word<'a>(
    f: &Formatter<'a>,
    words: &mut Vec<Word<'a>>,
    parts: &mut Vec<Doc>,
    first: Option<Node<'a>>,
    last: Option<Node<'a>>,
) {
    let (Some(first), Some(last)) = (first, last) else {
        return;
    };
    words.push(Word {
        first,
        last,
        doc: f.concat(parts.as_slice()),
        ends_line: is_line_comment(last),
    });
    parts.clear();
}

fn is_line_comment(node: Node) -> bool {
    node.is_extra() && node.text().starts_with("//")
}

// code-gauge-allow functionCognitiveComplexity -- one condition per kind of grid value
/// The value of the grid property `name` with the whitespace before it, if it has rows: each
/// string draws a row of areas, and each line name starts a track.
pub fn grid_rows<'a>(f: &Formatter<'a>, name: &str, item: Node<'a>) -> Option<Doc> {
    if !name.starts_with("grid") || item.children().any(Node::is_extra) {
        return None;
    }
    let is_string = |word: &Word| matches!(word.first.kind(), "string" | "raw");
    let is_name = |word: &Word| word.first.kind() == "brackets";
    let count = |kinds: &[&str]| {
        let children = item.children();
        children
            .filter(|child| kinds.contains(&child.kind()))
            .nth(1)
    };
    let has_areas = count(&["string", "raw"]).is_some();
    if !has_areas && count(&["brackets"]).is_none() {
        return None;
    }
    let words = split(f, item, true);
    let mut rows: Vec<Vec<Doc>> = Vec::new();
    for (index, word) in words.iter().enumerate() {
        let follows_name = index > 0 && is_name(&words[index - 1]);
        let starts_row = if has_areas {
            is_string(word) && !follows_name
                || is_name(word) && words.get(index + 1).is_some_and(is_string)
                || word.first.kind() == "/"
        } else {
            is_name(word) && !follows_name
        };
        match rows.last_mut() {
            Some(row) if !starts_row => row.push(word.doc),
            _ => rows.push(vec![word.doc]),
        }
    }
    let rows = rows.into_iter().map(|row| f.join(f.space(), row));
    let rows = f.concat([f.line(), f.join(f.line(), rows)]);
    Some(if has_areas {
        f.broken_group(f.indent(rows))
    } else {
        f.group(f.indent(rows))
    })
}
