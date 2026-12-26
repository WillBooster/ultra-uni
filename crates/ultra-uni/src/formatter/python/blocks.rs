//! Sequences of statements: blank lines, comment lines, and regions that comments keep as written.

use std::ops::Range;

use super::{comment_prefix, strings};
use crate::{
    formatter::{Doc, Formatter},
    syntax::Node,
};

/// A statement or a comment line.
struct Item<'a> {
    node: Node<'a>,
    /// The printed comment. Statements are printed later, because some are kept as written.
    comment: Option<Doc>,
    blank_lines: usize,
    /// The first statement from this item on, and whether no blank line comes before it.
    next: Option<Node<'a>>,
    is_adjacent: bool,
}

/// The lines of a module or a block.
// code-gauge-allow functionNcss -- one pass that carries the previous item
pub fn suite<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let items = items(f, node);
    let mut parts = Vec::new();
    let mut previous: Option<&Item> = None;
    let mut index = 0;
    while let Some(item) = items.get(index) {
        if let Some(previous) = previous {
            let is_top_level = node.kind() == "module";
            // A region that stays as written ends with its last comment.
            let ends_region = switch_of(item) == Some(Switch::On);
            let count = if ends_region {
                item.blank_lines.min(2)
            } else {
                blank_lines(node, previous, item, is_top_level)
            };
            parts.extend(std::iter::repeat_n(f.hard_line(), count + 1));
        }
        let kept = kept_until(&items, index);
        if kept > index {
            let last = &items[kept - 1];
            let end = trailing_end(f, last.node);
            parts.push(as_written(f, item.node, item.node.start()..end));
            previous = Some(last);
            index = kept;
            continue;
        }
        parts.push(match item.comment {
            Some(comment) => comment,
            None if is_ignored(f, &items[..index]) || is_skipped(f, item.node) => {
                let kept = as_written(f, item.node, item.node.range());
                f.concat([kept, f.trailing_comments(item.node)])
            }
            None => f.node(item.node),
        });
        previous = Some(item);
        index += 1;
    }
    f.concat(parts)
}

fn items<'a>(f: &Formatter<'a>, block: Node<'a>) -> Vec<Item<'a>> {
    let mut comments = f.dangling(block).into_iter().peekable();
    let mut items = Vec::new();
    let mut add = |node: Node<'a>, comment| {
        items.push(Item {
            node,
            comment,
            blank_lines: f.newlines_before(node.start()).saturating_sub(1),
            next: comment.is_none().then_some(node),
            is_adjacent: true,
        });
    };
    for statement in block.code_children() {
        while let Some((node, doc)) = comments.next_if(|(node, _)| node.start() < statement.start())
        {
            add(node, Some(doc));
        }
        add(statement, None);
    }
    for (node, doc) in comments {
        add(node, Some(doc));
    }
    for index in (1..items.len()).rev() {
        if let [item, following] = &mut items[index - 1..=index]
            && item.comment.is_some()
        {
            item.next = following.next;
            item.is_adjacent = following.is_adjacent && following.blank_lines == 0;
        }
    }
    items
}

// code-gauge-allow functionCognitiveComplexity -- one list of rules, the first of which applies
fn blank_lines(block: Node, previous: &Item, item: &Item, is_top_level: bool) -> usize {
    let most = if is_top_level { 2 } else { 1 };
    let written = item.blank_lines.min(most);
    let (next, is_adjacent) = (item.next, item.is_adjacent);
    let next_defines = next.is_some_and(is_definition);

    if previous.comment.is_some() {
        // A comment without a blank line after it belongs to the next statement.
        let separates = next_defines && is_adjacent && written > 0;
        return if separates { most } else { written };
    }
    let statement = previous.node;
    if is_definition(statement) {
        let is_stub_group = written == 0
            && item.comment.is_none()
            && is_stub(statement)
            && next.is_some_and(|next| is_definition(next) && is_stub(next));
        return if is_stub_group { 0 } else { most };
    }
    if next_defines && is_adjacent {
        return most;
    }
    let ends_imports = is_import(statement) && !next.is_some_and(is_import);
    let is_documented = matches!(
        block.parent().map(Node::kind),
        None | Some("class_definition")
    );
    if ends_imports && next.is_some() || is_documented && strings::is_docstring_statement(statement)
    {
        return written.max(1);
    }
    written
}

fn is_definition(statement: Node) -> bool {
    matches!(
        statement.kind(),
        "function_definition" | "class_definition" | "decorated_definition"
    )
}

fn is_import(statement: Node) -> bool {
    matches!(
        statement.kind(),
        "import_statement"
            | "import_from_statement"
            | "future_import_statement"
            | "lazy_import_statement"
    )
}

/// Whether `definition` has `...` for a body, which goes on the line of its header.
fn is_stub(definition: Node) -> bool {
    let definition = definition.field("definition").unwrap_or(definition);
    definition.field("body").is_some_and(is_ellipsis_block)
}

pub fn is_ellipsis_block(block: Node) -> bool {
    let mut children = block.children().filter(|child| child.kind() != ";");
    let is_ellipsis = |statement: Node| {
        statement.kind() == "expression_statement"
            && statement
                .first_child()
                .is_some_and(|value| value.kind() == "ellipsis")
            && statement.children().nth(1).is_none()
    };
    children.next().is_some_and(is_ellipsis)
        // A comment after the statement stays on its line.
        && children.all(|child| child.is_extra() && !comment_prefix(child).ends_with('\n'))
}

/// The switches that the community's formatters read.
#[derive(PartialEq, Eq)]
enum Switch {
    Off,
    On,
    Skip,
}

fn switch(comment: &str) -> Option<Switch> {
    // Several tools can share a comment: `# noqa # fmt: skip`.
    comment.split('#').find_map(|part| {
        let (tool, state) = part.split_once(':')?;
        match (tool.trim(), state.split_whitespace().next()?) {
            ("fmt", "off") | ("yapf", "disable") => Some(Switch::Off),
            ("fmt", "on") | ("yapf", "enable") => Some(Switch::On),
            ("fmt", "skip") => Some(Switch::Skip),
            _ => None,
        }
    })
}

fn switch_of(item: &Item) -> Option<Switch> {
    item.comment.and_then(|_| switch(item.node.text()))
}

/// The end of the items from `index` that a comment line switches formatting off for, or `index`.
fn kept_until(items: &[Item], index: usize) -> usize {
    if switch_of(&items[index]) != Some(Switch::Off) {
        return index;
    }
    let rest = &items[index + 1..];
    let on = rest
        .iter()
        .position(|item| switch_of(item) == Some(Switch::On));
    index + 1 + on.unwrap_or(rest.len())
}

/// Whether the comment lines just before a statement keep it as written.
fn is_ignored(f: &Formatter, before: &[Item]) -> bool {
    before
        .iter()
        .rev()
        .take_while(|item| item.comment.is_some())
        .any(|item| f.rules.is_ignore_comment(item.node.text()))
}

/// Whether a comment in or after a simple statement keeps it as written.
fn is_skipped<'a>(f: &Formatter<'a>, statement: Node<'a>) -> bool {
    let is_compound = statement.children().any(|child| child.kind() == "block")
        || matches!(statement.kind(), "decorated_definition" | "match_statement");
    !is_compound
        && (f
            .trailing(statement)
            .iter()
            .any(|(comment, _)| is_skip_comment(*comment))
            || keeps_code(f, statement.range()))
}

/// Whether the header of `node` up to `end` stays as written, because a comment asks for it or
/// has no other place.
pub fn is_header_kept<'a>(f: &Formatter<'a>, node: Node<'a>, end: usize) -> bool {
    f.dangling(node)
        .iter()
        .any(|(comment, _)| is_skip_comment(*comment))
        || keeps_code(f, node.start()..end)
}

/// The end of a clause that stays as written because its block is on the line of its header,
/// with a comment that asks for it.
pub fn kept_line_end<'a>(f: &Formatter<'a>, clause: Node<'a>) -> Option<usize> {
    let block = clause
        .code_children()
        .find(|child| child.kind() == "block")?;
    let last = block.code_children().last()?;
    let header_end = clause
        .children()
        .filter(|child| child.kind() == ":")
        .last()?
        .end();
    let first = block.code_children().next()?;
    let is_line = !f.source()[header_end..first.start()].contains('\n');
    (is_line && is_skipped(f, last)).then(|| trailing_end(f, last))
}

/// Whether a comment in `range`, which has no blocks, keeps the code around it as written.
pub fn keeps_code(f: &Formatter, range: Range<usize>) -> bool {
    f.comments_in(range).iter().any(|&comment| {
        matches!(switch(comment.text()), Some(Switch::Off | Switch::Skip))
            || comment
                .parent()
                .is_some_and(|parent| !has_place(parent, comment))
    })
}

/// Whether the formatter knows where to print `comment`, a child of `parent`. Between other
/// tokens, such as the parameters of a lambda, comments are too rare to be worth a layout.
fn has_place(parent: Node, comment: Node) -> bool {
    match parent.kind() {
        "argument_list"
        | "parameters"
        | "list"
        | "set"
        | "tuple"
        | "dictionary"
        | "list_comprehension"
        | "set_comprehension"
        | "dictionary_comprehension"
        | "generator_expression"
        | "type_parameter"
        | "list_pattern"
        | "expression_list"
        | "binary_operator"
        | "boolean_operator"
        | "comparison_operator"
        | "union_type"
        | "conditional_expression"
        | "concatenated_string"
        | "decorated_definition"
        | "decorator" => true,
        "parenthesized_expression" => !parent
            .parent()
            .is_some_and(|outer| outer.kind().starts_with("as_pattern")),
        // Before the period, which starts a line.
        // The limit keeps the time linear for many comments.
        "attribute" => std::iter::successors(comment.next_sibling(), |node| node.next_sibling())
            .take(100)
            .find(|node| !node.is_extra())
            .is_some_and(|node| node.kind() == "."),
        "pair" | "keyword_argument" => {
            // Two comments before the value would share a line.
            let rest = parent.source()[comment.end()..].trim_start_matches(['(', ' ', '\t', '\n']);
            let before = comment_prefix(comment);
            before.ends_with('\n') || before.ends_with([':', '=']) && !rest.starts_with('#')
        }
        "subscript"
        | "class_pattern"
        | "dict_pattern"
        | "import_from_statement"
        | "future_import_statement" => {
            comment_prefix(comment).ends_with(['[', '(', '{', ',', '\n']) || {
                let next = comment.next_sibling();
                next.is_none_or(|next| matches!(next.kind(), "," | "]" | ")" | "}" | "comment"))
            }
        }
        _ => false,
    }
}

/// Whether `comment` keeps the statement or the header before it as written.
fn is_skip_comment(comment: Node) -> bool {
    switch(comment.text()) == Some(Switch::Skip)
}

/// `doc`, the printed `code`, on one line if it is on one line in the source and one of the
/// `comments` after it tells a checker to accept that line. The checker would not find the comment
/// at the end of several lines.
pub fn on_checked_line<'a>(
    f: &Formatter<'a>,
    code: Range<usize>,
    comments: &[(Node<'a>, Doc)],
    doc: Doc,
) -> Doc {
    let is_checked = comments
        .iter()
        .any(|(comment, _)| accepts_line(comment.text()));
    if is_checked && !f.source()[code].contains('\n') && !f.forces_break(doc) {
        f.flat(doc)
    } else {
        doc
    }
}

/// Whether `node` is on one line up to the end of `block`, its only statement, with a comment that
/// tells a checker to accept that line.
pub fn is_checked_line<'a>(f: &Formatter<'a>, node: Node<'a>, block: Node<'a>) -> bool {
    let mut statements = block.code_children();
    let (Some(statement), None) = (statements.next(), statements.next()) else {
        return false;
    };
    let comments = f.trailing(statement);
    comments
        .iter()
        .any(|(comment, _)| accepts_line(comment.text()))
        && !f.source()[node.start()..statement.end()].contains('\n')
        && f.dangling(block).is_empty()
}

fn accepts_line(comment: &str) -> bool {
    comment.split('#').any(|part| {
        let part = part.trim_start().to_ascii_lowercase();
        let (tool, rest) = part.split_once(':').unwrap_or((&part, ""));
        match tool.trim() {
            "type" | "pyright" | "ty" => rest.trim_start().starts_with("ignore"),
            "pylint" => rest.trim_start().starts_with("disable"),
            tool => matches!(tool.split_whitespace().next(), Some("noqa" | "nosec")),
        }
    })
}

/// The end of `node` and the comments that trail it.
fn trailing_end<'a>(f: &Formatter<'a>, node: Node<'a>) -> usize {
    f.trailing(node)
        .last()
        .map_or(node.end(), |(comment, _)| comment.end())
}

/// The source text of `range`, which starts with `first`, moved to the current indentation.
// code-gauge-allow functionCognitiveComplexity -- one pass over the lines and the strings in them
pub fn as_written<'a>(f: &Formatter<'a>, first: Node<'a>, range: Range<usize>) -> Doc {
    let source = f.source();
    let line_start = source[..first.start()].rfind('\n').map_or(0, |at| at + 1);
    let indentation = &source[line_start..first.start()];
    let mut parts = Vec::new();
    let mut start = range.start;
    if indentation.trim().is_empty() {
        let mut strings = multiline_strings(f, &range).peekable();
        for (at, _) in source[range.clone()].match_indices('\n') {
            let at = range.start + at;
            while strings.next_if(|string| string.end <= at).is_some() {}
            if strings.peek().is_some_and(|string| string.start < at) {
                continue;
            }
            let next = &source[at + 1..range.end];
            let line = next.split('\n').next().unwrap_or_default();
            let removed = if line.trim().is_empty() {
                line.len()
            } else if next.starts_with(indentation) {
                indentation.len()
            } else {
                continue;
            };
            if start < at {
                parts.push(f.docs.source(start..at, true));
            }
            parts.push(f.hard_line());
            start = at + 1 + removed;
        }
    }
    if start < range.end {
        parts.push(f.docs.source(start..range.end, true));
    }
    f.concat(parts)
}

/// The strings in `range` that hold line breaks.
fn multiline_strings<'a>(
    f: &Formatter<'a>,
    range: &Range<usize>,
) -> impl Iterator<Item = Range<usize>> {
    let tree = f.tree;
    let (mut low, mut high) = (0, tree.len());
    while low < high {
        let middle = low.midpoint(high);
        if tree.node(middle).start() < range.start {
            low = middle + 1;
        } else {
            high = middle;
        }
    }
    let end = range.end;
    (low..tree.len())
        .map(|index| tree.node(index))
        .take_while(move |node| node.start() < end)
        .filter(|node| node.kind() == "string" && node.text().contains('\n'))
        .map(Node::range)
}
