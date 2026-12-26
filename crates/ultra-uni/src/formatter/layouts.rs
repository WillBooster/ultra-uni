//! Layouts of code with braces that do not depend on the kinds of nodes of a grammar.

use super::{Doc, Formatter};
use crate::syntax::Node;

/// `content` between brackets, on lines of its own if the group around it breaks.
pub fn bracketed(f: &Formatter, open: Doc, content: Doc, close: Doc) -> Doc {
    f.concat([
        open,
        f.indent(f.concat([f.soft_line(), content])),
        f.soft_line(),
        close,
    ])
}

/// Items between brackets, separated by commas, on one line or on a line each.
pub struct List {
    pub open: &'static str,
    pub close: &'static str,
    /// What is after the opening and before the closing bracket on one line.
    pub edge: Doc,
    pub items: Vec<Doc>,
    /// Whether a comma follows the last item if the items have a line each.
    pub trailing_comma: bool,
    pub is_broken: bool,
}

pub fn list(f: &Formatter, list: List) -> Doc {
    let items = f.join(f.concat([f.text(","), f.line()]), list.items);
    let brackets = [list.open, list.close];
    enclosed(
        f,
        brackets,
        list.edge,
        items,
        list.trailing_comma,
        list.is_broken,
    )
}

/// `items` between brackets, indented if they have lines of their own.
pub fn enclosed(
    f: &Formatter,
    [open, close]: [&'static str; 2],
    edge: Doc,
    items: Doc,
    trailing_comma: bool,
    is_broken: bool,
) -> Doc {
    let comma = if trailing_comma {
        f.if_break(f.text(","), f.empty())
    } else {
        f.empty()
    };
    let content = f.concat([
        f.text(open),
        f.indent(f.concat([edge, items, comma])),
        edge,
        f.text(close),
    ]);
    if is_broken {
        f.broken_group(content)
    } else {
        f.group(content)
    }
}

/// One argument of a call.
pub struct Argument {
    pub doc: Doc,
    /// The argument as it is printed next to the closing parenthesis, if it can be there while
    /// the ones before it stay on the line of the call:
    ///
    /// ```java
    /// items.forEach(item -> {
    ///     use(item);
    /// });
    /// ```
    pub hugged: Option<Doc>,
}

/// `is_broken` tells whether they get a line each even if they fit, unless one is hugged.
pub fn arguments(f: &Formatter, arguments: Vec<Argument>, is_broken: bool) -> Doc {
    let docs: Vec<Doc> = arguments.iter().map(|argument| argument.doc).collect();
    let hugged = arguments
        .iter()
        .enumerate()
        .find_map(|(index, argument)| Some((index, argument.hugged?)))
        .filter(|(position, _)| {
            let mut others = docs.iter().enumerate();
            !others.any(|(index, &doc)| index != *position && f.forces_break(doc))
        });
    let list = |is_broken| {
        list(
            f,
            List {
                open: "(",
                close: ")",
                edge: f.soft_line(),
                items: docs.clone(),
                trailing_comma: false,
                is_broken,
            },
        )
    };
    let Some((position, hugged)) = hugged else {
        return list(is_broken);
    };
    let others = |docs: &[Doc]| docs.iter().map(|&doc| f.flat(doc)).collect::<Vec<_>>();
    let mut items = others(&docs[..position]);
    items.push(hugged);
    items.extend(others(&docs[position + 1..]));
    let parts = [f.text("("), f.join(f.text(", "), items), f.text(")")];
    let hugging = f.concat(parts);
    let chosen = f.conditional_group([hugging, hugging, list(true)]);
    propagate_break(f, hugging, chosen)
}

/// `chosen`, a conditional group, which hides the forced breaks of `state` from the groups around
/// it, with those breaks.
fn propagate_break(f: &Formatter, state: Doc, chosen: Doc) -> Doc {
    if f.forces_break(state) {
        f.concat([f.break_parent(), chosen])
    } else {
        chosen
    }
}

/// `.name`, `.name(...)`, or `[index]` after a value.
pub struct Link {
    /// What is before the arguments of a call, and all of any other link.
    pub name: Doc,
    pub arguments: Option<Doc>,
    pub has_arguments: bool,
    pub takes_function: bool,
    /// Whether the last argument can stay next to the parenthesis.
    pub hugs: bool,
    /// Whether it cannot start a line, as `[0]`.
    pub sticks: bool,
    /// The comments on lines before the link.
    pub comments: Option<Doc>,
    /// Whether a comment after it ends the line.
    pub ends_line: bool,
}

pub struct Chain {
    pub head: Doc,
    /// Whether the first call reads as one unit with the head, as in `Stream.of(a)` or `sb.append(a)`.
    pub head_is_short: bool,
    pub head_ends_line: bool,
    /// Whether the head has parts that can be on lines of their own.
    pub head_can_break: bool,
    pub links: Vec<Link>,
}

/// A chain of members and calls: on one line, with a line for each call, or with only the last
/// arguments on lines of their own.
// code-gauge-allow functionNcss -- the layouts of a chain and the conditions that choose one
// code-gauge-allow functionCognitiveComplexity -- the choice reads best in one place
pub fn chain(f: &Formatter, chain: Chain) -> Doc {
    let links = &chain.links[..];
    let has_comments = chain.head_ends_line
        || links
            .iter()
            .any(|link| link.comments.is_some() || link.ends_line);
    let one_line = f.concat([chain.head, link_docs(f, links)]);
    let (last, before) = links.split_last().expect("a chain has a link");
    let (members, start) = first_line(&chain, has_comments);
    let groups = call_groups(&links[start..]);
    let has_calls = links.iter().any(|link| link.arguments.is_some());
    let is_simple = !has_calls || groups.is_empty() || groups.len() == 1 && !last.has_arguments;
    if is_simple && !has_comments {
        return one_line;
    }
    let first_member = f.concat([chain.head, link_docs(f, &links[..members])]);
    let first_call = link_docs(f, &links[members..start]);
    let lines = group_lines(f, &groups);
    let mut expanded = f.concat([first_member, first_call, lines]);
    if links[members..start].iter().any(|link| link.has_arguments) {
        // If the arguments of the first call need lines, the call starts its own.
        let merged = f.concat([first_member, f.flat(first_call), lines]);
        let own_line = f.indent(f.concat([f.hard_line(), first_call]));
        let separate = f.concat([first_member, own_line, lines]);
        let chosen = f.conditional_group([merged, merged, separate]);
        expanded = f.concat([f.break_parent(), chosen]);
    }
    let full_calls = links.iter().filter(|link| link.has_arguments).count();
    let is_pipeline = full_calls > 2 && links.iter().any(|link| link.takes_function);
    if has_comments || is_pipeline {
        return expanded;
    }
    let breaks_early = f.forces_break(chain.head)
        || before
            .iter()
            .any(|link| link.arguments.is_some_and(|it| f.forces_break(it)));
    // After a closing bracket on a line of its own, a single call needs no line.
    let keeps_beside = groups.len() == 1;
    if breaks_early {
        return if keeps_beside { one_line } else { expanded };
    }
    let chosen = if full_calls == 1 && last.has_arguments {
        let before = f.concat([chain.head, link_docs(f, before), last.name]);
        let broken = f.concat([f.flat(before), last.arguments.unwrap_or(f.empty())]);
        if keeps_beside && chain.head_can_break {
            let below = f.concat([f.flat(f.concat([first_member, first_call])), lines]);
            f.conditional_group([one_line, broken, below, one_line])
        } else if links.iter().filter(|link| link.arguments.is_some()).count() == 1 {
            return one_line;
        } else {
            f.conditional_group([one_line, broken, expanded])
        }
    } else if last.hugs {
        f.conditional_group([one_line, f.flat(one_line), expanded])
    } else {
        f.conditional_group([one_line, expanded])
    };
    propagate_break(f, one_line, chosen)
}

fn link_docs(f: &Formatter, links: &[Link]) -> Doc {
    let docs = links
        .iter()
        .flat_map(|link| [Some(link.name), link.arguments])
        .flatten();
    f.concat(docs.collect::<Vec<_>>())
}

/// How many links after the head are members before the first call, and how many stay on the line
/// of the head if the chain has a line for each call.
fn first_line(chain: &Chain, has_comments: bool) -> (usize, usize) {
    let links = &chain.links[..];
    if chain.head_ends_line {
        return (0, 0);
    }
    let members = end_of_group(links, end_of_members(links));
    let end = end_of_call(links, members);
    let first_call = &links[members..end];
    // A call without arguments, such as `stream()` or `builder()`, says little on its own line.
    let stays = !has_comments
        && first_call.iter().any(|link| link.arguments.is_some())
        && (chain.head_is_short || first_call.iter().all(|link| !link.has_arguments));
    (members, if stays { end } else { members })
}

/// The links of each call, with the members before it.
fn call_groups(links: &[Link]) -> Vec<&[Link]> {
    let mut groups = Vec::new();
    let mut position = 0;
    while position < links.len() {
        let end = end_of_call(links, position).max(position + 1);
        groups.push(&links[position..end]);
        position = end;
    }
    groups
}

/// A line for each of `groups`.
fn group_lines(f: &Formatter, groups: &[&[Link]]) -> Doc {
    let lines = groups.iter().map(|group| {
        let comments = group.iter().filter_map(|link| link.comments);
        let comments = f.concat(comments.collect::<Vec<_>>());
        f.concat([f.hard_line(), comments, link_docs(f, group)])
    });
    f.indent(f.concat(lines.collect::<Vec<_>>()))
}

/// The number of links before the member that is called first.
fn end_of_members(links: &[Link]) -> usize {
    let called = links.iter().position(|link| link.arguments.is_some());
    called.unwrap_or(links.len())
}

/// The position after `position` and the links that stay on its line.
fn end_of_group(links: &[Link], position: usize) -> usize {
    let sticking = links[position.min(links.len())..]
        .iter()
        .take_while(|link| link.sticks);
    position + sticking.count()
}

/// The position after the first call from `position` on.
fn end_of_call(links: &[Link], position: usize) -> usize {
    let called = links[position..]
        .iter()
        .position(|link| link.arguments.is_some());
    called.map_or(links.len(), |call| end_of_group(links, position + call + 1))
}

/// The operands of operators of the same precedence, each operator at the start of a line.
pub fn operands(f: &Formatter, first: Doc, rest: impl IntoIterator<Item = (Doc, Doc)>) -> Doc {
    let rest = rest
        .into_iter()
        .map(|(operator, operand)| f.concat([f.line(), operator, f.space(), operand]));
    let rest = rest.collect::<Vec<_>>();
    f.concat([first].into_iter().chain(rest))
}

/// An operand of a concatenation of strings.
pub struct TextPart {
    pub operator: Doc,
    pub operand: Doc,
    /// Whether a line of its own starts here, because a line of the text or a literal does.
    pub starts_line: bool,
}

/// A concatenation of strings, which fills the lines, so that it reads like its value.
pub fn text_operands(f: &Formatter, first: Doc, rest: impl IntoIterator<Item = TextPart>) -> Doc {
    let mut lines = Vec::new();
    let mut line = vec![first];
    for part in rest {
        if part.starts_line {
            lines.extend([f.fill(std::mem::take(&mut line)), f.line()]);
        } else {
            line.push(f.line());
        }
        line.push(f.concat([part.operator, f.space(), part.operand]));
    }
    lines.push(f.fill(line));
    f.concat(lines)
}

/// `a ? b : c`. A chain has one line per case, like a table:
///
/// ```java
/// count < 10 ? "small"
///     : count < 100 ? "medium"
///     : "large"
/// ```
///
/// `is_indented` tells whether the code around a chain already indents it.
pub fn conditional(f: &Formatter, cases: Vec<(Doc, Doc)>, last: Doc, is_indented: bool) -> Doc {
    let marked = |mark: &'static str, doc| f.concat([f.line(), f.text(mark), doc]);
    if let [(condition, result)] = cases[..] {
        let results = f.concat([marked("? ", result), marked(": ", last)]);
        return f.concat([condition, f.indent(results)]);
    }
    let mut cases = cases.into_iter();
    let (condition, result) = cases.next().expect("a conditional operator has a case");
    let first = f.group(f.concat([condition, f.indent(marked("? ", result))]));
    let rest = cases.map(|(condition, result)| {
        let result = f.indent(marked("? ", result));
        let case = f.group(f.concat([condition, result]));
        f.concat([f.line(), f.text(": "), case])
    });
    let rest = rest.chain([marked(": ", last)]).collect::<Vec<_>>();
    let rest = f.concat(rest);
    f.concat([first, if is_indented { rest } else { f.indent(rest) }])
}

/// How a value follows its operator.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ValueLayout {
    /// On the same line, whatever its length.
    Inline,
    /// On the next line if it does not fit on this one as a whole.
    Below,
    /// On the next line only if even its first part does not fit on this one.
    Fluid,
    /// On the next line, because of a comment before it.
    Separate,
}

/// `left`, which ends with an operator, and `value`.
pub fn assign(f: &Formatter, left: Doc, value: Doc, layout: ValueLayout) -> Doc {
    match layout {
        ValueLayout::Inline => f.concat([left, f.space(), value]),
        ValueLayout::Below => {
            let below = f.indent(f.concat([f.line(), value]));
            f.concat([left, f.group(below)])
        }
        ValueLayout::Fluid => {
            let id = f.group_id();
            let line = f.group_with_id(id, f.indent(f.line()));
            f.concat([left, line, f.indent_if_group_breaks(id, f.group(value))])
        }
        ValueLayout::Separate => f.concat([left, f.indent(f.concat([f.hard_line(), value]))]),
    }
}

/// Numbers and other short values, which fill the lines, but keep rows of the same length.
/// `starts_row` tells for each value whether it starts a line in the source.
pub fn cells(f: &Formatter, values: &[(Doc, bool)], width: usize) -> Doc {
    let starts: Vec<usize> = (0..values.len())
        .filter(|&index| index == 0 || values[index].1)
        .collect();
    let length = starts.get(1).copied().unwrap_or(values.len());
    let has_rows = starts.len() > 1
        && length > 1
        && values.len().is_multiple_of(length)
        && starts
            .iter()
            .enumerate()
            .all(|(row, &start)| start == row * length)
        && values.chunks(length).all(|row| {
            let row = row.iter().flat_map(|(value, _)| [*value, f.text(", ")]);
            f.is_within(f.concat(row.collect::<Vec<_>>()), width)
        });
    let mut parts = Vec::new();
    for (index, &(value, _)) in values.iter().enumerate() {
        if index > 0 {
            parts.push(if !has_rows {
                f.line()
            } else if index % length == 0 {
                f.hard_line()
            } else {
                f.space()
            });
        }
        let is_last = index + 1 == values.len();
        let comma = if is_last { f.empty() } else { f.text(",") };
        parts.push(f.concat([value, comma]));
    }
    f.fill(parts)
}

/// `node`, a block with `lines` between its brackets, which are `None` if it has only comments.
pub fn block<'a>(
    f: &Formatter<'a>,
    node: Node<'a>,
    open: Doc,
    lines: Option<Doc>,
    close: Doc,
) -> Doc {
    let (beside, below) = f.bracket_comments(node);
    let lines: Vec<Doc> = below.into_iter().chain(lines).collect();
    let end = if lines.is_empty() && !f.has_dangling_comments(node) {
        f.empty()
    } else {
        f.hard_line()
    };
    let lines = lines
        .into_iter()
        .map(|line| f.concat([f.hard_line(), line]))
        .collect::<Vec<_>>();
    f.concat([open, beside, f.indent(f.concat(lines)), end, close])
}

/// Statements or members on lines of their own. A blank line stays between them, and there is one
/// wherever `separates` tells so. Tokens, such as extra semicolons, stay on the line before them.
///
/// The ones between `@formatter:off` and `@formatter:on`, which editors know, stay as written, and
/// so does one with these markers in the middle.
pub fn lines<'a>(
    f: &Formatter<'a>,
    nodes: &[Node<'a>],
    separates: impl Fn(Node<'a>, Node<'a>) -> bool,
) -> Option<Doc> {
    let mut parts = Vec::new();
    let mut previous: Option<Node> = None;
    let mut index = 0;
    while let Some(&node) = nodes.get(index) {
        index += 1;
        if !node.is_named() && previous.is_some() {
            parts.push(f.text(node.text()));
            continue;
        }
        if let Some(previous) = previous {
            parts.push(f.hard_line());
            if f.blank_lines_before(node) > 0 || separates(previous, node) {
                parts.push(f.hard_line());
            }
        }
        previous = Some(node);
        if !node.is_named() {
            parts.push(f.text(node.text()));
        } else if let Some((written, count)) = as_written(f, &nodes[index - 1..]) {
            parts.push(written);
            index += count - 1;
            previous = Some(nodes[index - 1]);
        } else {
            parts.push(f.node(node));
        }
    }
    (!parts.is_empty()).then(|| f.concat(parts))
}

/// The first of `nodes`, which are next to each other, and those after it that markers keep as
/// written, and how many they are.
///
/// Nodes stay as written from the one with the opening marker to the one with the closing marker,
/// which can be in different blocks. Without a closing marker, the nodes after the opening one do.
pub fn as_written<'a>(f: &Formatter<'a>, nodes: &[Node<'a>]) -> Option<(Doc, usize)> {
    let node = *nodes.first()?;
    let start = f.start_with_comments(node);
    let markers = || {
        f.comments_from(start)
            .filter_map(|comment| Some((comment, formatter_marker(comment.text())?)))
    };
    let is_on = |marker: &str| marker.starts_with("@formatter:on");
    let mut opening: Option<Node> = None;
    // Whether a pair is around comments before the node only.
    let mut keeps_comments = false;
    for (comment, marker) in markers().take_while(|(comment, _)| comment.start() < node.end()) {
        if !is_on(marker) {
            opening = opening.or(Some(comment));
        } else if comment.start() < node.start() {
            keeps_comments |= opening.take().is_some();
        } else {
            // A pair in an inner block is a matter of that block.
            opening = opening
                .filter(|opening| opening.start() < node.start() || !f.is_in_block(*opening, node));
            if opening.is_some() {
                break;
            }
        }
    }
    let comments = if keeps_comments {
        f.verbatim(start..node.start())
    } else {
        f.leading_comments(node)
    };
    let Some(opening) = opening else {
        let node = f.node_without_leading_comments(node);
        return keeps_comments.then(|| (f.concat([comments, node]), 1));
    };
    let closing = markers()
        .find(|(comment, marker)| comment.start() > opening.start() && is_on(marker))
        .map(|(comment, _)| comment.start());
    let count = match closing {
        Some(closing) => {
            let is_before = |node: &&Node<'a>| node.start() < closing;
            nodes.iter().take_while(is_before).count().max(1)
        }
        None if opening.start() < node.start() => nodes.len(),
        None if f.is_in_block(opening, node) && !keeps_comments => return None,
        None => 1,
    };
    let last = nodes[count - 1];
    let written = f.concat([
        comments,
        f.verbatim(node.start()..last.end()),
        f.trailing_comments_of(last),
    ]);
    Some((written, count))
}

/// The text of a comment that starts with a marker for formatters. Documentation can quote them.
fn formatter_marker(comment: &str) -> Option<&str> {
    let text = comment.trim_start_matches(['/', '*', ' ', '\t']);
    (text.starts_with("@formatter:") && !comment.starts_with("/**")).then_some(text)
}
