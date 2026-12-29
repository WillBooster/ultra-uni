//! JSX elements.
//!
//! JSX joins the lines of a text with one space each and drops whitespace that holds a line break
//! beside a tag or an expression. So a line can break at each single space in a text, but not at a
//! space beside a tag. Writing it as `{" "}` would allow that, but would give the element another
//! child, which a component that takes a string rejects.

use super::{bare, child, expressions, has_comments, lists, optional, oxfmt, parentheses};
use crate::{
    formatter::{Doc, Formatter},
    syntax::Node,
};

const WHITESPACE: [char; 4] = [' ', '\t', '\n', '\r'];

pub fn is_element(node: Node) -> bool {
    matches!(node.kind(), "jsx_element" | "jsx_self_closing_element")
}

pub(super) fn is_branch_element(node: Node) -> bool {
    is_element(node) || parentheses::protects_line(node) && is_element(parentheses::innermost(node))
}

/// Whether `node` is an expression such as `{" "}`, which is there to end a line.
fn is_space(node: Node) -> bool {
    let mut values = node.code_children();
    let (Some(value), None) = (values.next(), values.next()) else {
        return false;
    };
    let spaces = value.text().trim_matches(['"', '\'']);
    node.kind() == "jsx_expression"
        && value.kind() == "string"
        && !spaces.is_empty()
        && spaces.chars().all(|c| c == ' ')
}

/// What is between the tags of an element.
pub enum Item<'a> {
    /// Text without a place to break. It can have several spaces in a row.
    Word(&'a str),
    Node(Node<'a>),
    Gap {
        /// The whitespace that the reader of the page gets.
        spaces: &'a str,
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
                if kind != "jsx_closing_element" {
                    items.push(Item::Node(child));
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
            items.push(Item::Gap {
                spaces: " ",
                line_breaks,
            });
            word = position;
        }
    }
    items.push(Item::Word(&text[word..end]));
    add_edge(&text[end..], items);
}

/// Adds whitespace beside a tag or an expression, which only counts if it has no line break.
fn add_edge<'a>(whitespace: &'a str, items: &mut Vec<Item<'a>>) {
    let line_breaks = whitespace.matches('\n').count();
    if !whitespace.is_empty() {
        items.push(Item::Gap {
            spaces: if line_breaks > 0 { "" } else { whitespace },
            line_breaks,
        });
    }
}

/// The text of an element as the page gets it, with a mark for each tag and expression.
pub fn text_content(node: Node) -> String {
    let mut text = String::new();
    let mut starts_line = false;
    for item in items(node) {
        match item {
            Item::Word(word) if starts_line => text.push_str(word.trim_start_matches(is_trimmed)),
            Item::Word(word) => text.push_str(word),
            Item::Gap {
                spaces,
                line_breaks,
            } => {
                if line_breaks > 0 {
                    text.truncate(text.trim_end_matches(is_trimmed).len());
                }
                text.push_str(spaces);
                starts_line = line_breaks > 0;
                continue;
            }
            Item::Node(_) => text.push('\0'),
        }
        starts_line = false;
    }
    text
}

/// Whether TypeScript and esbuild drop `c` at the start and the end of a line, such as a
/// full-width space. Babel keeps all but those in [`WHITESPACE`].
fn is_trimmed(c: char) -> bool {
    c.is_whitespace() || matches!(c, '\u{200b}' | '\u{feff}')
}

/// Whether a line break between two items has to stay as it is, because it decides whether a
/// space such as a full-width one is dropped.
fn has_fixed_break(previous: Option<&Item>, next: Option<&Item>) -> bool {
    matches!(previous, Some(Item::Word(word)) if word.ends_with(is_trimmed))
        || matches!(next, Some(Item::Word(word)) if word.starts_with(is_trimmed))
}

pub fn element<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let doc = if node.kind() == "jsx_self_closing_element" {
        opening_element(f, node)
    } else {
        element_with_children(f, node)
    };
    wrap_element(f, node, doc)
}

pub(super) fn wrap_element<'a>(f: &Formatter<'a>, node: Node<'a>, doc: Doc) -> Doc {
    if !takes_parentheses(f, node) {
        return doc;
    }
    if f.oxfmt() && oxfmt::is_mapped_element(node) {
        return f.broken_group(lists::parenthesized_if_broken(f, doc));
    }
    f.group(lists::parenthesized_if_broken(f, doc))
}

/// Whether an element on several lines goes into parentheses, which set it apart from the code.
fn takes_parentheses<'a>(f: &Formatter<'a>, node: Node<'a>) -> bool {
    if f.oxfmt() && parentheses::oxfmt_adds(node) {
        return false;
    }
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
    let has_text = items.iter().any(|item| match item {
        Item::Gap { spaces, .. } => !spaces.is_empty(),
        Item::Word(_) => true,
        Item::Node(_) => false,
    });
    if let [] | [Item::Gap { .. }] = items[..] {
        return f.concat([open, f.concat(contents(f, &items)), close]);
    }
    let mut nodes = items.iter().filter_map(|item| match item {
        Item::Node(node) => Some(*node),
        _ => None,
    });
    if let (Some(only), None) = (nodes.next(), nodes.next())
        && !has_text
        && (!f.oxfmt() || items.len() == 1)
        && only.kind() == "jsx_expression"
        && !has_comments(f, only)
        && only.code_children().next().is_some_and(|value| {
            let value = bare(f, value);
            value.kind() == "template_string" || f.oxfmt() && expressions::is_template(value)
        })
    {
        return f.concat([open, f.node(only), close]);
    }
    let contents = contents(f, &items);
    let fill = f.fill(children_in_lines(f, &items, &contents, has_text));
    let (first, last) = (items.first(), items.last());
    let lines = f.concat([
        open,
        f.indent(f.concat([edge(f, first, has_fixed_break(None, first)), fill])),
        edge(f, last, has_fixed_break(last, None)),
        close,
    ]);
    if has_structure(f, node, &items, fill) {
        return lines;
    }
    let children = f.concat(contents);
    if f.forces_break(open) || f.forces_break(children) {
        return lines;
    }
    f.conditional_group([f.group(f.concat([open, children, close])), lines])
}

/// What is between a tag and `item`, the child beside it, if the children have lines of their own.
fn edge<'a>(f: &Formatter<'a>, item: Option<&Item<'a>>, is_fixed: bool) -> Doc {
    match item {
        Some(Item::Gap { spaces, .. }) if !spaces.is_empty() => f.text(*spaces),
        Some(Item::Word(_)) if is_fixed => f.empty(),
        _ => f.hard_line(),
    }
}

/// What each item prints on one line.
fn contents<'a>(f: &Formatter<'a>, items: &[Item<'a>]) -> Vec<Doc> {
    let mut is_ignored = false;
    let content = |item: &Item<'a>| match item {
        Item::Gap { spaces, .. } => f.text(*spaces),
        Item::Word(word) => {
            is_ignored = false;
            f.text(*word)
        }
        // A comment between children is an expression of its own.
        Item::Node(node) if node.code_children().next().is_none() && !is_element(*node) => {
            is_ignored |= node
                .children()
                .any(|child| child.is_extra() && f.is_ignore_comment(child));
            f.node(*node)
        }
        Item::Node(node) if std::mem::take(&mut is_ignored) => f.verbatim(node.range()),
        Item::Node(node) => f.node(*node),
    };
    items.iter().map(content).collect()
}

/// Whether the children get lines of their own even if everything fits on one.
fn has_structure<'a>(f: &Formatter<'a>, node: Node<'a>, items: &[Item<'a>], fill: Doc) -> bool {
    let mut expression_count = 0;
    for item in items {
        if let Item::Node(node) = item {
            if is_element(*node) {
                return true;
            }
            expression_count += usize::from(!is_space(*node));
        }
    }
    if expression_count > 1 || attribute_count(node) > 1 {
        return true;
    }
    if f.oxfmt() {
        return f.forces_break(fill);
    }
    let has_paragraphs = items
        .iter()
        .any(|item| matches!(item, Item::Gap { spaces, line_breaks: 2.. } if !spaces.is_empty()));
    let has_fixed_line = (0..items.len()).any(|index| {
        matches!(
            items[index],
            Item::Gap {
                line_breaks: 1..,
                ..
            }
        ) && has_fixed_break(
            index.checked_sub(1).map(|before| &items[before]),
            items.get(index + 1),
        )
    });
    has_paragraphs || has_fixed_line
}

fn attribute_count(element: Node) -> usize {
    child(element, "open_tag").map_or(0, |open| {
        open.code_children()
            .filter(|part| super::is_field(*part, "attribute"))
            .count()
    })
}

/// Contents and the separators between them, for a fill.
fn children_in_lines<'a>(
    f: &Formatter<'a>,
    items: &[Item<'a>],
    contents: &[Doc],
    has_text: bool,
) -> Vec<Doc> {
    let collapse = f.oxfmt()
        && (has_text
            || items
                .iter()
                .any(|item| matches!(item, Item::Node(node) if is_space(*node))));
    let mut parts: Vec<Doc> = Vec::new();
    // What stays on one line up to the next separator.
    let mut piece: Vec<Doc> = Vec::new();
    let mut previous: Option<&Item> = None;
    let mut gap = ("", 0);
    for (index, (item, content)) in items.iter().zip(contents).enumerate() {
        if let Item::Gap {
            spaces,
            line_breaks,
        } = item
        {
            gap = (
                spaces,
                if collapse {
                    (*line_breaks).min(1)
                } else {
                    *line_breaks
                },
            );
            continue;
        }
        let (spaces, line_breaks) = std::mem::replace(&mut gap, ("", 0));
        if let Some(previous) = previous {
            match separator(f, previous, item, &items[index + 1..], spaces, line_breaks) {
                Some(separator) => {
                    parts.extend([f.concat(std::mem::take(&mut piece)), separator]);
                }
                None => piece.push(f.text(spaces)),
            }
        }
        piece.push(*content);
        previous = Some(item);
    }
    parts.push(f.concat(piece));
    parts
}

/// Where the line can break between two items.
fn separator<'a>(
    f: &Formatter<'a>,
    previous: &Item<'a>,
    next: &Item<'a>,
    following: &[Item<'a>],
    spaces: &str,
    line_breaks: usize,
) -> Option<Doc> {
    let own_line = if line_breaks > 1 {
        f.concat([f.hard_line(), f.hard_line()])
    } else {
        f.hard_line()
    };
    match (previous, next) {
        _ if has_fixed_break(Some(previous), Some(next)) => (line_breaks > 0).then_some(own_line),
        (Item::Word(_), Item::Word(_)) if line_breaks > 1 => Some(own_line),
        (Item::Word(_), Item::Word(_)) => Some(f.line()),
        _ if !spaces.is_empty() => None,
        (_, Item::Node(node)) if is_space(*node) => None,
        (Item::Node(node), _) if is_space(*node) && (!f.oxfmt() || line_breaks > 0) => {
            Some(own_line)
        }
        _ if f.oxfmt() => Some(oxfmt::jsx_separator(
            f,
            previous,
            next,
            following,
            line_breaks,
        )),
        (Item::Node(_), Item::Node(_)) => Some(own_line),
        _ if line_breaks > 0 => Some(own_line),
        _ => (!holds_together(previous, next)).then(|| f.soft_line()),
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
                || !f.oxfmt()
                    && value.kind() == "jsx_expression"
                    && value.code_children().next().is_some_and(|value| {
                        let value = bare(f, value);
                        value.kind() == "template_string"
                            && expressions::is_multiline_template(value)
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

pub fn expression<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let Some(value) = node.code_children().next() else {
        let comments = f.dangling_comments(node);
        if node
            .children()
            .filter(|child| child.is_extra())
            .all(|comment| f.rules.is_block_comment(comment.text()))
        {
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
    if f.oxfmt() && is_space(node) {
        return f.concat([f.text("{"), doc, f.text("}")]);
    }
    let hugs = !has_comments(f, core)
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
            _ => is_element(core) && !f.oxfmt(),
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
