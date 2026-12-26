//! Code between brackets.

use crate::{
    formatter::{Doc, Formatter},
    syntax::Node,
};

/// `content` between brackets, on lines of its own if the group around it breaks.
pub fn bracketed(f: &Formatter, open: Doc, content: Doc, close: Doc) -> Doc {
    f.concat([
        open,
        f.indent(f.concat([f.soft_line(), content])),
        f.soft_line(),
        close,
    ])
}

pub fn parenthesized(f: &Formatter, content: Doc) -> Doc {
    f.group(bracketed(f, f.text("("), content, f.text(")")))
}

/// `content` with parentheses if the group around it breaks.
pub fn parenthesized_if_broken(f: &Formatter, content: Doc) -> Doc {
    let open = f.if_break(f.text("("), f.empty());
    let close = f.if_break(f.text(")"), f.empty());
    bracketed(f, open, content, close)
}

/// `items` separated by `separator` between brackets, on one line if they fit.
pub struct List<'a, 'n> {
    pub node: Node<'a>,
    pub open: &'static str,
    pub close: &'static str,
    pub items: &'n [Node<'a>],
    pub separator: &'static str,
    /// What is after the opening and before the closing bracket on one line.
    pub edge: Doc,
    pub trailing_separator: bool,
    pub grouping: Grouping,
}

/// What decides whether a list has a line for each item.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Grouping {
    /// Whether it fits on one line.
    Own,
    /// Whether it takes at most this many columns.
    Within(usize),
    /// Its structure.
    Broken,
    /// The group around it.
    Outer,
}

impl Grouping {
    pub fn broken_if(condition: bool) -> Self {
        if condition { Self::Broken } else { Self::Own }
    }
}

pub fn list<'a>(f: &Formatter<'a>, list: &List<'a, '_>) -> Doc {
    if list.items.is_empty() {
        return empty_list(f, list.node, list.open, list.close);
    }
    let mut parts = vec![list.edge];
    for (index, &item) in list.items.iter().enumerate() {
        if index > 0 {
            parts.push(f.text(list.separator));
            if f.blank_lines_before(item) > 0 {
                parts.push(f.soft_line());
            }
            parts.push(f.line());
        }
        parts.push(f.node(item));
    }
    let keep_close =
        list.node.children().last().is_some_and(|close| {
            close.kind() == list.close && super::starts_on_covered_line(f, close)
        });
    if list.trailing_separator && !keep_close {
        parts.push(f.if_break(f.text(list.separator), f.empty()));
    }
    let content = f.concat([
        f.text(list.open),
        f.indent(f.concat(parts)),
        if keep_close {
            f.flat(list.edge)
        } else {
            list.edge
        },
        f.text(list.close),
    ]);
    match list.grouping {
        Grouping::Own => f.group(content),
        Grouping::Within(width) if f.is_within(content, width) => f.group(content),
        Grouping::Within(_) => f.broken_group(content),
        Grouping::Broken => f.broken_group(content),
        Grouping::Outer => content,
    }
}

/// Brackets with nothing but comments in them.
pub fn empty_list<'a>(
    f: &Formatter<'a>,
    node: Node<'a>,
    open: &'static str,
    close: &'static str,
) -> Doc {
    if !f.has_dangling_comments(node) {
        return f.concat([f.text(open), f.text(close)]);
    }
    let comments = f.dangling_comments(node);
    if let Some(comment) = node.children().nth(1)
        && comment.is_extra()
        && crate::layout::is_about_same_line(comment.text())
        && !f.source()[node.start()..comment.start()].contains('\n')
    {
        return f.concat([
            f.text(open),
            f.space(),
            f.indent(comments),
            f.hard_line(),
            f.text(close),
        ]);
    }
    let edge = if open == "{" { f.line() } else { f.soft_line() };
    f.group(f.concat([
        f.text(open),
        f.indent(f.concat([edge, comments])),
        edge,
        f.text(close),
    ]))
}
