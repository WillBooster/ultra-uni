//! JSX elements.
//!
//! JSX joins the lines of a text with one space each and drops whitespace that holds a line break
//! beside a tag or an expression. So a line can break at each single space in a text, but a space
//! beside a tag has to become `{" "}` where the line breaks.

use std::borrow::Cow;

use super::{bare, child, has_comments, lists, optional, parentheses};
use crate::{
    formatter::{Doc, Formatter},
    syntax::Node,
};

const WHITESPACE: [char; 4] = [' ', '\t', '\n', '\r'];

pub fn is_element(node: Node) -> bool {
    matches!(node.kind(), "jsx_element" | "jsx_self_closing_element")
}

/// The spaces in an expression such as `{" "}`.
fn spaces(node: Node<'_>) -> Option<&str> {
    let mut children = node.children();
    let (_, value, _, None) = (
        children.next()?,
        children.next()?,
        children.next()?,
        children.next(),
    ) else {
        return None;
    };
    let text = value.text();
    let spaces = text.get(1..text.len() - 1)?;
    (value.kind() == "string" && !spaces.is_empty() && spaces.trim_matches([' ', '\t']).is_empty())
        .then_some(spaces)
}

/// Whether `node` is an expression that only holds spaces.
pub fn is_space(node: Node) -> bool {
    node.kind() == "jsx_expression" && spaces(node).is_some()
}

/// What is between the tags of an element.
enum Item<'a> {
    /// Text without a place to break. It can have several spaces in a row.
    Word(&'a str),
    Node(Node<'a>),
    /// Never next to another gap.
    Gap {
        /// The whitespace that the reader of the page gets.
        spaces: Cow<'a, str>,
        line_breaks: usize,
    },
}

fn items(node: Node<'_>) -> Vec<Item<'_>> {
    let mut items = Vec::new();
    let mut start = node.start();
    for child in node.children() {
        match child.kind() {
            "jsx_opening_element" => start = child.end(),
            "jsx_text" | "html_character_reference" => {}
            kind => {
                // Grammars leave some whitespace outside every node.
                let range = start - node.start()..child.start() - node.start();
                add_text(&node.text()[range], &mut items);
                start = child.end();
                match spaces(child).filter(|_| kind == "jsx_expression") {
                    Some(spaces) => add_gap(&mut items, spaces.into(), 0),
                    None if kind == "jsx_closing_element" => {}
                    None => items.push(Item::Node(child)),
                }
            }
        }
    }
    items
}

fn add_text<'a>(text: &'a str, items: &mut Vec<Item<'a>>) {
    let end = text.trim_end_matches(WHITESPACE).len();
    let start = text.len() - text.trim_start_matches(WHITESPACE).len();
    if start >= end {
        return add_edge(text, items);
    }
    add_edge(&text[..start], items);
    let mut word = start;
    let mut position = start;
    while let Some(offset) = text[position..end].find(WHITESPACE) {
        let gap = position + offset;
        let rest = text[gap..].trim_start_matches(WHITESPACE);
        position = text.len() - rest.len();
        let whitespace = &text[gap..position];
        let line_breaks = whitespace.matches('\n').count();
        if line_breaks > 0 || whitespace == " " {
            items.push(Item::Word(&text[word..gap]));
            add_gap(items, " ".into(), line_breaks);
            word = position;
        }
    }
    items.push(Item::Word(&text[word..end]));
    add_edge(&text[end..], items);
}

/// Adds whitespace beside a tag or an expression, which only counts if it has no line break.
fn add_edge<'a>(whitespace: &'a str, items: &mut Vec<Item<'a>>) {
    let line_breaks = whitespace.matches('\n').count();
    if line_breaks > 0 {
        add_gap(items, "".into(), line_breaks);
    } else if !whitespace.is_empty() {
        add_gap(items, whitespace.into(), 0);
    }
}

fn add_gap<'a>(items: &mut Vec<Item<'a>>, more_spaces: Cow<'a, str>, more_breaks: usize) {
    if let Some(Item::Gap {
        spaces,
        line_breaks,
    }) = items.last_mut()
    {
        spaces.to_mut().push_str(&more_spaces);
        *line_breaks = more_breaks.max(*line_breaks);
        return;
    }
    items.push(Item::Gap {
        spaces: more_spaces,
        line_breaks: more_breaks,
    });
}

/// The text of an element as the page gets it, with a mark for each tag and expression.
pub fn text_content(node: Node) -> String {
    let mut text = String::new();
    for item in items(node) {
        match item {
            Item::Word(word) => text.push_str(word),
            Item::Gap { spaces, .. } => text.push_str(&spaces),
            Item::Node(_) => text.push('\0'),
        }
    }
    text
}

pub fn element<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let doc = if node.kind() == "jsx_self_closing_element" {
        opening_element(f, node)
    } else {
        element_with_children(f, node)
    };
    if !takes_parentheses(f, node) {
        return doc;
    }
    f.group(lists::parenthesized_if_broken(f, doc))
}

/// Whether an element on several lines goes into parentheses, which set it apart from the code.
fn takes_parentheses<'a>(f: &Formatter<'a>, node: Node<'a>) -> bool {
    let mut current = node;
    while let Some(parent) = current.parent() {
        match parent.kind() {
            "parenthesized_expression" => {
                if parentheses::is_printed(parent) || has_comments(f, parent) {
                    return false;
                }
            }
            "array"
            | "arguments"
            | "jsx_attribute"
            | "jsx_element"
            | "jsx_expression"
            | "expression_statement"
            | "ternary_expression" => return false,
            _ => return !super::starts_with_comment_line(f, node),
        }
        current = parent;
    }
    true
}

// code-gauge-allow functionNcss -- the layouts of one kind of node, from the simplest
fn element_with_children<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let open = optional(f, child(node, "open_tag"));
    let close = optional(f, child(node, "close_tag"));
    let items = items(node);
    let has_content = items.iter().any(|item| match item {
        Item::Gap { spaces, .. } => !spaces.is_empty(),
        _ => true,
    });
    if !has_content {
        return f.concat([open, close]);
    }
    let mut nodes = items.iter().filter_map(|item| match item {
        Item::Node(node) => Some(*node),
        _ => None,
    });
    if let (Some(only), None) = (nodes.next(), nodes.next())
        && !items.iter().any(|item| matches!(item, Item::Word(_)))
        && only.kind() == "jsx_expression"
        && !has_comments(f, only)
        && only
            .code_children()
            .next()
            .is_some_and(|value| bare(f, value).kind() == "template_string")
    {
        return f.concat([open, f.node(only), close]);
    }
    let lines = f.concat([
        open,
        f.indent(f.concat([f.hard_line(), f.fill(children_in_lines(f, &items))])),
        f.hard_line(),
        close,
    ]);
    if has_structure(node, &items) {
        return lines;
    }
    let children = items.iter().map(|item| match item {
        Item::Word(word) => f.text(*word),
        Item::Node(node) => f.node(*node),
        Item::Gap { spaces, .. } => match &**spaces {
            "" => f.empty(),
            " " => f.space(),
            spaces => space_expression(f, spaces),
        },
    });
    let children = f.concat(children.collect::<Vec<_>>());
    if f.forces_break(open) || f.forces_break(children) {
        return lines;
    }
    f.conditional_group([f.group(f.concat([open, children, close])), lines])
}

/// Whether the children get lines of their own even if everything fits on one.
fn has_structure<'a>(node: Node<'a>, items: &[Item<'a>]) -> bool {
    let has_paragraphs = items
        .iter()
        .any(|item| matches!(item, Item::Gap { spaces, line_breaks: 2.. } if !spaces.is_empty()));
    let mut expression_count = 0;
    for item in items {
        if let Item::Node(node) = item {
            if is_element(*node) {
                return true;
            }
            expression_count += 1;
        }
    }
    let attribute_count = child(node, "open_tag").map_or(0, |open| {
        open.code_children()
            .filter(|part| super::is_field(*part, "attribute"))
            .count()
    });
    has_paragraphs || expression_count > 1 || attribute_count > 1
}

fn space_expression<'a>(f: &Formatter<'a>, spaces: &str) -> Doc {
    f.text(format!("{{\"{spaces}\"}}"))
}

/// Contents and the separators between them, for a fill.
// code-gauge-allow functionNcss -- one pass that carries the previous child and the gap after it
// code-gauge-allow functionCognitiveComplexity -- one pass that carries the previous child and the gap after it
fn children_in_lines<'a>(f: &Formatter<'a>, items: &[Item<'a>]) -> Vec<Doc> {
    let mut parts: Vec<Doc> = Vec::new();
    let mut previous: Option<&Item> = None;
    let mut gap: Option<(&str, usize)> = None;
    let blank_line = f.concat([f.hard_line(), f.hard_line()]);
    for item in items {
        let content = match item {
            Item::Gap {
                spaces,
                line_breaks,
            } => {
                gap = Some((spaces, *line_breaks));
                continue;
            }
            Item::Word(word) => f.text(*word),
            Item::Node(node) => f.node(*node),
        };
        let (spaces, line_breaks) = gap.take().unwrap_or(("", 0));
        let own_line = if line_breaks > 1 {
            blank_line
        } else {
            f.hard_line()
        };
        match previous {
            None if spaces.is_empty() => {}
            None => parts.extend([space_expression(f, spaces), own_line]),
            Some(previous) => {
                let is_text = matches!((previous, item), (Item::Word(_), Item::Word(_)));
                let are_nodes = matches!((previous, item), (Item::Node(_), Item::Node(_)));
                match spaces {
                    "" if line_breaks > 0 || are_nodes => parts.push(own_line),
                    "" => parts.push(if holds_together(previous, item) {
                        f.empty()
                    } else {
                        f.soft_line()
                    }),
                    " " if line_breaks > 1 => {
                        if !is_text {
                            append(f, &mut parts, space_expression(f, " "));
                        }
                        parts.push(blank_line);
                    }
                    " " if is_text => parts.push(f.line()),
                    " " => {
                        let broken = f.concat([space_expression(f, " "), f.soft_line()]);
                        parts.push(f.if_break(broken, f.space()));
                    }
                    spaces => {
                        append(f, &mut parts, space_expression(f, spaces));
                        parts.push(f.soft_line());
                    }
                }
            }
        }
        parts.push(content);
        previous = Some(item);
    }
    if let Some((spaces, _)) = gap.filter(|(spaces, _)| !spaces.is_empty()) {
        append(f, &mut parts, space_expression(f, spaces));
    }
    parts
}

/// Adds `doc` to the last content, so that no line break comes between them.
fn append<'a>(f: &Formatter<'a>, parts: &mut Vec<Doc>, doc: Doc) {
    match parts.last_mut() {
        Some(last) => *last = f.concat([*last, doc]),
        None => parts.push(doc),
    }
}

/// Whether the reader would miss a line break between `<b>a</b>` and `.`.
fn holds_together(previous: &Item, next: &Item) -> bool {
    let is_punctuation = |item: &Item| {
        matches!(item, Item::Word(word)
            if word.chars().all(|c| c.is_ascii_punctuation()) || word.chars().count() == 1)
    };
    is_punctuation(previous) || is_punctuation(next)
}

pub fn opening_element<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let is_closed = node.kind() == "jsx_self_closing_element";
    let start = f.concat([
        f.text("<"),
        optional(f, child(node, "name")),
        optional(f, child(node, "type_arguments")),
    ]);
    let attributes: Vec<Node> = node
        .code_children()
        .filter(|part| super::is_field(*part, "attribute"))
        .collect();
    let end = f.text(if is_closed { " />" } else { ">" });
    if attributes.is_empty() {
        return f.concat([start, end]);
    }
    if let [only] = attributes[..]
        && !has_comments(f, only)
        && only.code_children().last().is_some_and(|value| {
            value.kind() == "string" && !value.text().contains('\n')
                || value.kind() == "jsx_expression"
                    && value.code_children().next().is_some_and(|value| {
                        let value = bare(f, value);
                        value.kind() == "template_string" && value.text().contains('\n')
                    })
        })
    {
        return f.concat([start, f.space(), f.node(only), end]);
    }
    let attributes = attributes
        .into_iter()
        .map(|attribute| f.concat([f.line(), f.node(attribute)]));
    let attributes = f.concat(attributes.collect::<Vec<_>>());
    f.group(f.concat([
        start,
        f.indent(attributes),
        if is_closed { f.line() } else { f.soft_line() },
        f.text(if is_closed { "/>" } else { ">" }),
    ]))
}

/// The parts of `node` without spaces between them.
pub fn joined<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let parts = node.children().filter(|part| !part.is_extra()).map(|part| {
        if part.is_named() {
            f.node(part)
        } else {
            f.text(part.text())
        }
    });
    f.concat(parts.collect::<Vec<_>>())
}

pub fn attribute<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    joined(f, node)
}

pub fn expression<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let Some(value) = node.code_children().next() else {
        let comments = f.dangling_comments(node);
        if !f.forces_break(comments) {
            return f.concat([f.text("{"), comments, f.text("}")]);
        }
        return f.concat([
            f.text("{"),
            f.indent(f.concat([f.hard_line(), comments])),
            f.hard_line(),
            f.text("}"),
        ]);
    };
    let doc = f.node(value);
    let is_child = node
        .parent()
        .is_some_and(|parent| parent.kind() == "jsx_element");
    let core = bare(f, value);
    let hugs = !has_comments(f, value)
        && match core.kind() {
            "object"
            | "array"
            | "arrow_function"
            | "function_expression"
            | "call_expression"
            | "template_string"
            | "await_expression"
            | "spread_element" => true,
            "ternary_expression" | "binary_expression" => is_child,
            _ => is_element(core),
        };
    if hugs {
        return f.group(f.concat([f.text("{"), doc, f.line_suffix_boundary(), f.text("}")]));
    }
    f.group(f.concat([
        f.text("{"),
        f.indent(f.concat([f.soft_line(), doc])),
        f.soft_line(),
        f.line_suffix_boundary(),
        f.text("}"),
    ]))
}
