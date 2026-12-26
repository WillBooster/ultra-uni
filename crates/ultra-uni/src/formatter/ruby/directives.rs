//! The source spans a tool reads together with an inline directive.

use super::{has_header, is_clause, is_suite, lists, suites};
use crate::{
    formatter::{Doc, Formatter},
    syntax::Node,
};

pub(super) fn statement<'a>(f: &Formatter<'a>, node: Node<'a>) -> Option<Doc> {
    // RDoc also accepts a modifier on the last line of a constant's value.
    let is_assignment = matches!(node.kind(), "assignment" | "operator_assignment");
    if f.trailing(node).iter().any(|(comment, _)| {
        is_checker_directive(comment.text())
            || !is_assignment && comment.text().split_whitespace().any(is_rdoc_modifier)
    }) && !node
        .text()
        .rsplit_once('\n')
        .is_some_and(|(_, line)| line.trim() == "end")
    {
        return Some(suites::as_written(f, node));
    }
    let (comment, owner) = local_directive(f, node)?;
    let owner = match owner.kind() {
        "method_parameters" => owner.parent()?,
        "array" | "hash" | "argument_list" => {
            let before = owner
                .code_children()
                .take_while(|item| item.start() < comment.start());
            if let Some(last) = before.last() {
                if suites::starts_line(last) {
                    return None;
                }
                return Some(
                    list(f, node, owner, comment).unwrap_or_else(|| suites::as_written(f, node)),
                );
            }
            owner
        }
        kind if has_header(kind) => owner,
        _ => return Some(suites::as_written(f, node)),
    };
    if owner.index() == node.index() {
        return None;
    }
    if f.has_leading_comments(owner) || f.has_trailing_comments(owner) {
        return Some(suites::as_written(f, node));
    }
    // The entire prefix, including assignment operators and call delimiters, belongs to this
    // header. Formatting only the owner keeps the surrounding expression from splitting it.
    let prefix = suites::source(f, node, node.start()..owner.start());
    let suffix = suites::source(f, node, owner.end()..node.end());
    Some(f.concat([prefix, f.node(owner), suffix, f.trailing_comments(node)]))
}

pub(super) fn list_item<'a>(f: &Formatter<'a>, node: Node<'a>) -> Option<Doc> {
    if !f.has_trailing_comments(node)
        || !matches!(node.parent()?.kind(), "array" | "hash" | "argument_list")
        || !suites::starts_line(node)
    {
        return None;
    }
    f.trailing(node)
        .iter()
        .any(|(comment, _)| is_line_directive(comment.text()))
        .then(|| suites::written(f, node))
}

fn local_directive<'a>(f: &Formatter<'a>, node: Node<'a>) -> Option<(Node<'a>, Node<'a>)> {
    f.comments_in(node.range()).iter().find_map(|&comment| {
        let parent = comment.parent()?;
        if !is_line_directive(comment.text()) || suites::starts_line(comment) {
            return None;
        }
        // Inner suites and clauses make their own decisions at their statement boundaries.
        let mut ancestors = std::iter::successors(Some(parent), |node| node.parent())
            .take_while(|ancestor| ancestor.index() != node.index());
        if ancestors.any(|ancestor| is_suite(ancestor.kind()) || is_clause(ancestor.kind())) {
            return None;
        }
        Some((comment, parent))
    })
}

fn list<'a>(
    f: &Formatter<'a>,
    statement: Node<'a>,
    list: Node<'a>,
    comment: Node<'a>,
) -> Option<Doc> {
    let close = list.children().last()?;
    if !matches!(close.kind(), ")" | "]" | "}")
        || !f.comments_in(comment.end()..statement.end()).is_empty()
    {
        return None;
    }
    let rest: Vec<_> = list
        .code_children()
        .filter(|item| item.start() > comment.end())
        .collect();
    rest.first()?;
    let prefix = suites::source(f, statement, statement.start()..comment.end());
    let content = lists::separated(f, &rest, lists::allows_last_comma(&rest));
    let suffix = suites::source(f, statement, close.start()..statement.end());
    Some(f.concat([
        prefix,
        f.indent(f.concat([f.hard_line(), content])),
        f.hard_line(),
        suffix,
        f.trailing_comments(statement),
    ]))
}

pub(super) fn header<'a>(
    f: &Formatter<'a>,
    owner: Node<'a>,
    header: Doc,
    container: Option<Node<'a>>,
    comments: &[(Node<'a>, Doc)],
) -> (Doc, usize) {
    if let Some(statement) = container.and_then(|container| shares_header(f, owner, container)) {
        let line = f.verbatim(owner.start()..statement.end());
        return (
            f.concat([line, f.trailing_comments(statement)]),
            statement.end(),
        );
    }
    if let Some(parameters) = owner.field("parameters")
        && f.comments_in(parameters.range())
            .iter()
            .any(|comment| is_line_directive(comment.text()))
    {
        // RDoc overlooks a modifier when a bare parameter list gains parentheses around it.
        return (suites::source(f, owner, owner.start()..parameters.end()), 0);
    }
    if let Some(&(comment, _)) = comments
        .iter()
        .find(|(comment, _)| is_line_directive(comment.text()))
    {
        if is_checker_directive(comment.text()) {
            let end = suites::before(comment).len().max(owner.start());
            return (suites::source(f, owner, owner.start()..end), 0);
        }
        return (f.flat(header), 0);
    }
    (header, 0)
}

fn shares_header<'a>(f: &Formatter<'a>, owner: Node<'a>, container: Node<'a>) -> Option<Node<'a>> {
    if matches!(
        owner.kind(),
        "block" | "do_block" | "parenthesized_statements"
    ) || matches!(container.kind(), "when" | "in_clause")
    {
        return None;
    }
    let statement = container.code_children().next()?;
    let line = owner.start()..statement.end();
    if !f.comments_in(line.clone()).is_empty() || owner.source()[line].contains('\n') {
        return None;
    }
    f.trailing(statement)
        .iter()
        .any(|(comment, _)| is_line_directive(comment.text()))
        .then_some(statement)
}

/// Whether `comment` tells a tool to accept what it finds on its line.
fn is_line_directive(comment: &str) -> bool {
    is_checker_directive(comment) || comment.split_whitespace().any(is_rdoc_modifier)
}

fn is_checker_directive(comment: &str) -> bool {
    let text = comment.trim_start_matches('#').trim_start();
    [
        "rubocop:",
        "standard:",
        "steep:ignore",
        "nosec",
        "brakeman:",
        "noqa",
    ]
    .iter()
    .any(|tool| text.starts_with(tool))
        || comment.contains("# rubocop:")
}

fn is_rdoc_modifier(word: &str) -> bool {
    let Some((name, _)) = word.trim_start_matches(['#', ':']).split_once(':') else {
        return false;
    };
    [
        "nodoc", "arg", "args", "yield", "yields", "notnew", "not-new", "not_new", "doc",
    ]
    .iter()
    .any(|modifier| name.eq_ignore_ascii_case(modifier))
}
