//! Sequences of statements: blank lines, comment lines, and code that comments keep as written.

use std::ops::Range;

use super::{has_header, heredocs, is_clause, is_suite};
use crate::{
    formatter::{Doc, Formatter},
    syntax::Node,
};

/// The statements and comments of one node that has them as children.
pub struct Suite {
    /// The comments on the line of the header.
    pub header: Vec<Doc>,
    pub lines: Option<Doc>,
    /// The comment lines that belong to the clause after the suite.
    pub after: Option<Doc>,
}

/// A statement or a comment line.
struct Item<'a> {
    node: Node<'a>,
    /// The printed comment.
    comment: Option<Doc>,
    has_blank_line: bool,
}

/// The source before `node` without the spaces that separate the two.
pub fn before<'a>(node: Node<'a>) -> &'a str {
    node.source()[..node.start()].trim_end_matches([' ', '\t'])
}

pub fn starts_line(node: Node) -> bool {
    let before = before(node);
    before.is_empty() || before.ends_with('\n')
}

fn column(node: Node) -> usize {
    let source = node.source();
    let line_start = source[..node.start()].rfind('\n').map_or(0, |at| at + 1);
    source[line_start..node.start()].chars().count()
}

/// Whether `suite` has no statements.
pub fn is_empty(suite: Node) -> bool {
    suite
        .code_children()
        .all(|child| child.kind() == "empty_statement")
}

/// The suite of `owner` unless nothing in it is printed.
pub fn body(owner: Node) -> Option<Node> {
    owner
        .field("body")
        .filter(|&body| !is_empty(body) || body.children().any(Node::is_extra))
}

/// The suite in `container` up to `end`, where the clause `next` can follow.
pub fn suite<'a>(
    f: &Formatter<'a>,
    container: Node<'a>,
    range: Range<usize>,
    next: Option<Node<'a>>,
) -> Suite {
    let mut comments = f
        .dangling(container)
        .into_iter()
        .filter(|(comment, _)| range.contains(&comment.start()))
        .peekable();
    let mut header = Vec::new();
    while let Some((_, doc)) = comments.next_if(|(comment, _)| !starts_line(*comment)) {
        header.push(doc);
    }
    let mut items = Vec::new();
    let mut add = |node: Node<'a>, comment| {
        items.push(Item {
            node,
            comment,
            has_blank_line: f.newlines_before(node.start()) > 1,
        });
    };
    let statements = container.code_children().filter(|child| {
        !matches!(container.kind(), "when" | "in_clause")
            && range.contains(&child.start())
            && child.kind() != "uninterpreted"
            && child.kind() != "empty_statement"
    });
    for statement in statements {
        while let Some((node, doc)) = comments.next_if(|(node, _)| node.start() < statement.start())
        {
            add(node, Some(doc));
        }
        add(statement, None);
    }
    for (node, doc) in comments {
        add(node, Some(doc));
    }
    let after = next.map_or(items.len(), |next| start_of_next(&items, next));
    let (body, after) = items.split_at(after);
    Suite {
        header,
        lines: (!body.is_empty()).then(|| lines(f, container, body)),
        after: after.first().map(|first| {
            let comments = lines(f, container, after);
            if first.has_blank_line && !body.is_empty() {
                f.concat([f.hard_line(), comments])
            } else {
                comments
            }
        }),
    }
}

/// The first of the comment lines at the end of `items` that is not indented more than `next`, the
/// clause that it describes.
fn start_of_next(items: &[Item], next: Node) -> usize {
    let comments = items
        .iter()
        .rposition(|item| item.comment.is_none())
        .map_or(0, |last| last + 1);
    let limit = column(next);
    let is_outside = |item: &Item| column(item.node) <= limit;
    items[comments..]
        .iter()
        .position(is_outside)
        .map_or(items.len(), |at| comments + at)
}

/// The clause that follows `suite` on the same level.
fn next_clause<'a>(suite: Node<'a>) -> Option<Node<'a>> {
    let mut node = suite;
    loop {
        let mut siblings = std::iter::successors(node.next_sibling(), |node| node.next_sibling());
        if let Some(sibling) = siblings.find(|sibling| sibling.is_named() && !sibling.is_extra()) {
            return is_clause(sibling.kind()).then_some(sibling);
        }
        node = node.parent().filter(|parent| is_clause(parent.kind()))?;
    }
}

fn lines<'a>(f: &Formatter<'a>, container: Node<'a>, items: &[Item<'a>]) -> Doc {
    let mut parts = Vec::new();
    for (index, item) in items.iter().enumerate() {
        if index > 0 {
            parts.push(f.hard_line());
            if item.has_blank_line || needs_blank_line(container, items, index) {
                parts.push(f.hard_line());
            }
        }
        parts.push(match item.comment {
            Some(comment) => comment,
            None => statement(f, container, &items[..index], item.node),
        });
    }
    f.concat(parts)
}

/// Whether a blank line separates the item at `index` from the one before it, whatever the source
/// has: around definitions with a body, and around `private` and the like, which change the
/// meaning of everything below them.
fn needs_blank_line(container: Node, items: &[Item], index: usize) -> bool {
    let previous = &items[index - 1];
    if previous.comment.is_some() {
        return false;
    }
    let is_separate = |node: Node| is_definition(node) || is_access_modifier(container, node);
    if is_separate(previous.node) {
        return true;
    }
    let next = items[index..].iter();
    let mut next = next.skip_while(|item| item.comment.is_some());
    // A comment before a blank line does not belong to the definition.
    let is_adjacent = |at: usize| {
        items[index + 1..=at]
            .iter()
            .all(|item| !item.has_blank_line)
    };
    let comments = items[index..]
        .iter()
        .take_while(|item| item.comment.is_some());
    let at = index + comments.count();
    next.next()
        .is_some_and(|item| is_separate(item.node) && is_adjacent(at))
}

fn is_definition(node: Node) -> bool {
    match node.kind() {
        "class" | "module" | "method" | "singleton_method" | "singleton_class" => {
            body(node).is_some() && !node.children().any(|child| child.kind() == "=")
        }
        // `private def f`
        "call" => {
            let arguments = node.field("arguments");
            let last = arguments.and_then(|arguments| arguments.code_children().last());
            node.field("receiver").is_none() && last.is_some_and(is_definition)
        }
        _ => false,
    }
}

fn is_access_modifier(container: Node, node: Node) -> bool {
    let is_body = container
        .parent()
        .is_some_and(|parent| matches!(parent.kind(), "class" | "module" | "singleton_class"));
    is_body
        && node.kind() == "identifier"
        && matches!(
            node.text(),
            "private" | "protected" | "public" | "module_function"
        )
}

fn statement<'a>(
    f: &Formatter<'a>,
    container: Node<'a>,
    before: &[Item<'a>],
    node: Node<'a>,
) -> Doc {
    let is_ignored = before
        .iter()
        .rev()
        .take_while(|item| item.comment.is_some())
        .any(|item| f.rules.is_ignore_comment(item.node.text()));
    if is_ignored || has_odd_comment(f, container, node) {
        return as_written(f, node);
    }
    // RDoc also accepts a modifier on the last line of a constant's value.
    let is_assignment = matches!(node.kind(), "assignment" | "operator_assignment");
    let is_checked = f.trailing(node).iter().any(|(comment, _)| {
        is_checker_directive(comment.text())
            || !is_assignment && comment.text().split_whitespace().any(is_rdoc_modifier)
    });
    let last_line = node.text().rsplit('\n').next().unwrap_or_default().trim();
    let is_end = last_line.starts_with("end") || last_line.chars().all(|c| ")]}".contains(c));
    if is_checked && node.text().contains('\n') && !is_end {
        return as_written(f, node);
    }
    if is_checked && !node.text().contains('\n') {
        let doc = f.node_without_leading_comments(node);
        // The trailing comment breaks the lines around it, so only the code decides.
        let code = f.rules.format_node(f, node);
        return if f.forces_break(code) {
            as_written(f, node)
        } else {
            f.flat(doc)
        };
    }
    f.node(node)
}

/// Whether a directive in the header of `owner` applies to all the code from `start`.
pub fn has_line_directive<'a>(f: &Formatter<'a>, owner: Node<'a>, start: usize) -> bool {
    f.dangling(owner).iter().any(|(comment, _)| {
        is_line_directive(comment.text())
            && !comment.source()[start..comment.start()].contains('\n')
    })
}

/// Whether the first line of `range` ends with a directive in the range.
pub fn is_checked(f: &Formatter, range: Range<usize>) -> bool {
    let first = f.comments_in(range.clone()).first();
    first.is_some_and(|comment| {
        is_line_directive(comment.text())
            && !comment.source()[range.start..comment.start()].contains('\n')
    })
}

/// The first statement of the suite in `container` if a directive applies to it together with the
/// header of `owner`, which is on its line.
fn checked_with_header<'a>(
    f: &Formatter<'a>,
    owner: Node<'a>,
    container: Node<'a>,
) -> Option<Node<'a>> {
    if matches!(
        owner.kind(),
        "block" | "do_block" | "parenthesized_statements"
    ) || matches!(container.kind(), "when" | "in_clause")
    {
        return None;
    }
    let statement = container.code_children().next()?;
    let line = owner.start()..statement.end();
    let is_whole = f.comments_in(line.clone()).is_empty() && !owner.source()[line].contains('\n');
    let after = owner.start()..owner.source().len();
    let is_trailed = || f.has_trailing_comments(statement) && is_checked(f, after);
    (is_whole && is_trailed()).then_some(statement)
}

/// Whether `comment` tells a tool to accept what it finds on its line.
pub fn is_line_directive(comment: &str) -> bool {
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

/// `node` with its trailing comments, without changes other than its indentation.
fn as_written<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    f.concat([written(f, node), f.trailing_comments(node)])
}

/// `node` without its trailing comments and without changes other than its indentation.
pub fn written<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let is_literal = |node: Node| {
        matches!(
            node.kind(),
            "string"
                | "heredoc_body"
                | "regex"
                | "subshell"
                | "delimited_symbol"
                | "string_array"
                | "symbol_array"
                | "comment"
        )
    };
    let code = f.moved(node, node.range(), is_literal);
    f.concat([code, heredocs::bodies_after(f, node)])
}

/// Whether a comment in `statement`, but not in a suite inside it, is in a place without a layout.
fn has_odd_comment<'a>(f: &Formatter<'a>, container: Node<'a>, statement: Node<'a>) -> bool {
    f.comments_in(statement.range()).iter().any(|&comment| {
        comment.parent().is_some_and(|parent| {
            let enclosing_suite = || {
                std::iter::successors(Some(parent), |node| node.parent())
                    .find(|node| is_suite(node.kind()))
            };
            !has_place(parent, comment)
                && enclosing_suite().is_none_or(|suite| suite.index() == container.index())
        })
    })
}

/// Whether the formatter knows where to print `comment`, a child of `parent`.
fn has_place(parent: Node, comment: Node) -> bool {
    let next = || {
        std::iter::successors(comment.next_sibling(), |node| node.next_sibling())
            .take(100)
            .find(|node| !node.is_extra())
    };
    match parent.kind() {
        kind if is_suite(kind) => true,
        kind if has_header(kind) => {
            next().is_none_or(|next| {
                !next.is_named() && matches!(next.kind(), "end" | "}" | "then")
                    || is_suite(next.kind())
                    || is_clause(next.kind())
            }) || before(comment).ends_with(',')
        }
        "argument_list" | "array" | "hash" | "method_parameters" | "exceptions" => true,
        "binary" | "conditional" => next().is_none_or(|next| next.is_named()),
        "call" => next().is_some_and(|next| next.field_name() == Some("operator")),
        "assignment" | "operator_assignment" => {
            next().is_some_and(|next| next.field_name() == Some("right"))
        }
        _ => false,
    }
}

/// `header` with the suite of `owner` below it, and the comments that describe what follows.
// code-gauge-allow functionCognitiveComplexity -- the parts of a section in source order
// code-gauge-allow functionNcss -- the parts of a section in source order
pub fn section<'a>(
    f: &Formatter<'a>,
    owner: Node<'a>,
    header: Doc,
    container: Option<Node<'a>>,
) -> Doc {
    let mut comments = Vec::new();
    let mut body_comments = Vec::new();
    // Embedded documents after the suite, which the grammar leaves outside it.
    let mut last = Vec::new();
    if container.is_none_or(|container| container.index() != owner.index()) {
        let clause = owner
            .code_children()
            .find(|child| matches!(owner.kind(), "case" | "case_match") && is_clause(child.kind()));
        for (comment, doc) in f.dangling(owner) {
            if clause.is_some_and(|clause| clause.start() < comment.start()) {
                continue;
            }
            if !starts_line(comment) {
                comments.push((comment, doc));
            } else if container.is_some_and(|container| container.start() < comment.start()) {
                let is_apart = f.newlines_before(comment.start()) > 1;
                let blank_line = if is_apart { f.hard_line() } else { f.empty() };
                last.extend([f.hard_line(), blank_line, doc]);
            } else {
                body_comments.push((comment, doc));
            }
        }
    }
    let is_checked = comments
        .iter()
        .any(|(comment, _)| is_line_directive(comment.text()));
    let mut parts = vec![if is_checked { f.flat(header) } else { header }];
    parts.extend(comments.into_iter().map(|(_, doc)| header_comment(f, doc)));
    let mut lines = Vec::new();
    if !body_comments.is_empty() {
        lines.push(f.comment_lines(body_comments));
    }
    let Some(container) = container else {
        if !lines.is_empty() {
            let lines = f.join(f.hard_line(), lines);
            parts.push(f.indent(f.concat([f.hard_line(), lines])));
        }
        return f.concat(parts);
    };
    let clauses: Vec<Node> = if matches!(container.kind(), "body_statement" | "begin") {
        let is_clause = |child: &Node| is_clause(child.kind());
        container.code_children().filter(is_clause).collect()
    } else {
        Vec::new()
    };
    let end = clauses.first().map_or(usize::MAX, |clause| clause.start());
    let next = clauses.first().copied().or_else(|| next_clause(container));
    let mut start = 0;
    if let Some(statement) = checked_with_header(f, owner, container) {
        start = statement.end();
        let line = f.docs.source(owner.start()..start, false);
        parts = vec![line, f.trailing_comments(statement)];
    }
    let suite = suite(f, container, start..end, next);
    parts.extend(suite.header.into_iter().map(|doc| header_comment(f, doc)));
    lines.extend(suite.lines);
    if !lines.is_empty() {
        let lines = f.join(f.hard_line(), lines);
        parts.push(f.indent(f.concat([f.hard_line(), lines])));
    }
    if clauses.is_empty() {
        parts.push(f.indent(f.concat(std::mem::take(&mut last))));
    }
    parts.extend(suite.after.map(|after| f.concat([f.hard_line(), after])));
    for clause in clauses {
        parts.extend([f.hard_line(), f.node(clause)]);
    }
    parts.push(f.indent(f.concat(last)));
    f.concat(parts)
}

/// Whether `node` takes several lines even if it is short, because it has statements that each get
/// a line.
pub fn has_statement_lines(node: Node) -> bool {
    let mut index = node.index();
    while index < node.subtree_end() {
        let inner = node.at_index(index);
        index += 1;
        if !inner.is_named() {
            continue;
        }
        match inner.kind() {
            "string" | "regex" | "subshell" | "delimited_symbol" | "heredoc_body" => {
                index = inner.subtree_end();
            }
            "do_block" | "case" | "case_match" | "begin" | "if" | "unless" | "while" | "until"
            | "for" | "then" => return true,
            "block_body" if inner.code_children().nth(1).is_some() => return true,
            "class" | "module" | "method" | "singleton_method" | "singleton_class"
                if inner
                    .field("body")
                    .is_some_and(|body| body.kind() == "body_statement") =>
            {
                return true;
            }
            _ => {}
        }
    }
    false
}

fn header_comment(f: &Formatter, comment: Doc) -> Doc {
    f.concat([
        f.line_suffix(f.concat([f.space(), comment])),
        f.break_parent(),
    ])
}
