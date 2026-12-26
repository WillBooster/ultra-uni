//! Keep code on the line covered by a lint or type-check directive.

use super::jsx;
use crate::{
    formatter::{Doc, Formatter},
    layout::{is_about_next_line, is_about_same_line},
    syntax::Node,
};

pub(super) fn keep_on_line<'a>(f: &Formatter<'a>, node: Node<'a>, mut doc: Doc) -> Doc {
    if is_covered_by_comment(f, node) {
        doc = if !f.forces_break(doc) {
            f.flat(doc)
        } else if node.parent().is_some_and(|it| is_covered_by_comment(f, it))
            || f.has_outer_comments(node)
        {
            // The outermost node decides for the whole line.
            doc
        } else {
            f.verbatim(node.start()..end_before_trailing_comments(f, node))
        };
    }
    if follows_covered_code(f, node) {
        doc = f.concat([f.rejoin(None), doc]);
    }
    doc
}

fn end_before_trailing_comments<'a>(f: &Formatter<'a>, node: Node<'a>) -> usize {
    // A statement with an implicit semicolon can include its own trailing comment.
    let end = f.trailing(node).first().map_or(node.end(), |(first, _)| {
        first.start().clamp(node.start(), node.end())
    });
    node.start() + f.source()[node.start()..end].trim_end().len()
}

/// Whether `node` starts on the line that a comment covers, where it may go on below that line.
pub(super) fn starts_on_covered_line<'a>(f: &Formatter<'a>, node: Node<'a>) -> bool {
    node.previous().is_some_and(|token| {
        // The node before a first child is its parent, which contains it.
        let between = f.source().get(token.end()..node.start());
        between.is_some_and(|it| !it.contains('\n')) && is_covered_by_comment(f, token)
    })
}

/// Whether `node` has to stay on the line of the code before it, because a comment covers it.
pub(super) fn follows_covered_code<'a>(f: &Formatter<'a>, node: Node<'a>) -> bool {
    if !has_covered_lines(f) {
        return false;
    }
    node.first_answer("follows_covered_code", Node::previous, |node| {
        // A separator between elements can be text.
        let is_separable = node.parent().is_none_or(|it| it.kind() != "jsx_element");
        let has_code_on_line = !node.text().starts_with("(\n");
        if moves_to_next_line(node) || !is_separable || !has_code_on_line {
            return Some(false);
        }
        let previous = node.previous()?;
        // A first child follows what its parent, the node before it, follows.
        (previous.end() <= node.start())
            .then(|| starts_on_covered_line(f, node) && !starts_with_operators(previous))
    })
}

fn starts_with_operators(token: Node) -> bool {
    token.first_answer("starts_with_operators", Node::previous, |node| {
        if node.first_child().is_none()
            && (node.is_named() || matches!(node.kind(), "(" | ")" | "[" | "]" | "{" | "}" | "<"))
        {
            return Some(false);
        }
        starts_line(node).then_some(true)
    })
}

/// Whether a line break is between the start of `node` and that of the node before it.
fn starts_line(node: Node) -> bool {
    // Nodes come one after the other in the text, so asking each one reads each part of it once.
    let start = node.previous().map_or(0, |it| it.start());
    node.source()[start..node.start()].contains('\n')
}

/// Whether `node` is on the line that a comment such as `@ts-expect-error` or
/// `eslint-disable-next-line` covers, from which nothing may move.
pub(super) fn is_covered_by_comment<'a>(f: &Formatter<'a>, node: Node<'a>) -> bool {
    if !has_covered_lines(f) {
        return false;
    }
    let has_break = |start: usize, end: usize| f.source()[start..end].contains('\n');
    let is_on_line = node.first_answer("is_covered_by_comment", Node::previous, |node| {
        if jsx::follows_directive(node) {
            return Some(true);
        }
        if moves_to_next_line(node) && !starts_line(first_comment_before(node)) {
            return Some(false);
        }
        match node.previous() {
            Some(comment) if comment.is_extra() => {
                if is_about_next_line(comment.text()) {
                    return Some(true);
                }
                (has_break(comment.end(), node.start()) && !starts_line(comment)).then_some(false)
            }
            _ => starts_line(node).then_some(false),
        }
    });
    (is_on_line || precedes_directive(f, node)) && !node.text().contains('\n')
}

fn precedes_directive<'a>(f: &Formatter<'a>, node: Node<'a>) -> bool {
    if !has_same_line_directives(f) {
        return false;
    }
    node.first_answer(
        "precedes_directive",
        |node| {
            let index = node.index() + 1;
            (index < f.tree.len())
                .then(|| f.tree.node(index))
                .filter(|next| !starts_line(*next))
        },
        |node| (node.is_extra() && is_about_same_line(node.text())).then_some(true),
    )
}

/// Whether the file may have a comment that covers a line. Without one, no node needs an answer of
/// its own, which would take memory for each.
fn has_covered_lines(f: &Formatter) -> bool {
    f.tree.root().first_answer(
        "has_covered_lines",
        |_| None,
        |root| {
            let source = root.source();
            Some(
                source.contains("-disable-next-line")
                    || source.contains("@ts-")
                    || has_same_line_directives(f),
            )
        },
    )
}

fn has_same_line_directives(f: &Formatter) -> bool {
    f.tree.root().first_answer(
        "has_same_line_directives",
        |_| None,
        |root| Some(root.source().contains("-disable-line")),
    )
}

/// Whether `node` gets a line of its own if it is not the first code on its line, because what it
/// is in goes on above or below that line.
fn moves_to_next_line(node: Node) -> bool {
    let is_candidate = match node.kind() {
        "}" => true,
        // Such a bracket stays next to the end of what is hugged in it, as in `}, 300)`.
        ")" | "]" => !node.first_answer("follows_closing_bracket", Node::previous, |node| {
            starts_line(node).then(|| matches!(node.kind(), "}" | ")" | "]"))
        }),
        "{" | "," | ";" => false,
        _ => node.parent().is_some_and(|parent| {
            matches!(
                parent.kind(),
                "program"
                    | "statement_block"
                    | "class_body"
                    | "switch_body"
                    | "switch_case"
                    | "switch_default"
                    | "object"
                    | "object_pattern"
                    | "object_type"
                    | "interface_body"
                    | "enum_body"
            )
        }),
    };
    is_candidate
        && node.parent().is_some_and(|parent| {
            parent.first_answer("has_break", |_| None, |it| Some(it.text().contains('\n')))
        })
}

/// The first of the comments right before `node` on its line, or `node`.
fn first_comment_before(mut node: Node) -> Node {
    while let Some(comment) = node.previous().filter(|it| it.is_extra())
        && !node.source()[comment.start()..node.start()].contains('\n')
    {
        node = comment;
    }
    node
}
