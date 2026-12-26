//! Calls, their arguments, and chains of members and calls.

use super::{
    Grouping, bare, child, expressions, functions, functions::ArrowPlace, has_comments, has_token,
    jsx, lists, optional,
};
use crate::{
    formatter::{Doc, Formatter, LINE_WIDTH},
    syntax::Node,
};

pub fn new_expression<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let arguments = match child(node, "arguments") {
        Some(arguments) => f.node(arguments),
        None => f.text("()"),
    };
    f.concat([
        f.text("new "),
        optional(f, child(node, "constructor")),
        optional(f, child(node, "type_arguments")),
        arguments,
    ])
}

pub fn arguments<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let arguments: Vec<Node> = node.code_children().collect();
    let is_import = node
        .parent()
        .and_then(|call| child(call, "function"))
        .is_some_and(|function| function.kind() == "import");
    let list = |broken: bool| {
        super::list(
            f,
            &super::List {
                node,
                open: "(",
                close: ")",
                items: &arguments,
                separator: ",",
                edge: f.soft_line(),
                trailing_separator: !is_import,
                grouping: Grouping::broken_if(broken),
            },
        )
    };
    if arguments.is_empty() || f.has_dangling_comments(node) {
        return list(true);
    }
    if is_effect(f, &arguments)
        || is_titled_block(f, &arguments)
        || is_held_by_comment(f, &arguments)
    {
        let docs = arguments.iter().enumerate().map(|(index, &argument)| {
            let argument = bare(f, argument);
            let is_last = index + 1 == arguments.len();
            match argument.kind() {
                "function_expression" => functions::function_with(f, argument, true),
                "arrow_function" if is_last => {
                    functions::arrow(f, argument, ArrowPlace::LastArgument)
                }
                _ => f.node(argument),
            }
        });
        let docs = f.join(f.text(", "), docs.collect::<Vec<_>>());
        return f.concat([f.text("("), docs, f.text(")")]);
    }
    let is_module_name = |argument: Node| {
        argument.kind() == "string"
            && node
                .parent()
                .and_then(|call| child(call, "function"))
                .is_some_and(|function| matches!(function.text(), "require" | "import"))
    };
    if let [only] = arguments[..]
        && !has_comments(f, only)
        && (is_module_name(only)
            || is_template(bare(f, only)) && expressions::is_multiline_template(bare(f, only)))
    {
        return f.concat([f.text("("), f.node(only), f.text(")")]);
    }
    if hugs_last(f, &arguments) {
        let (last, others) = arguments.split_last().expect("there is an argument");
        return hug(f, others, *last, &[], list);
    }
    if let [first, second] = arguments[..]
        && hugs_first(f, first, second)
    {
        return hug(f, &[], first, &[second], list);
    }
    list(false)
}

/// Keeps the brackets of one argument next to those of the call:
///
/// ```js
/// items.forEach((item) => {
///   use(item);
/// });
/// ```
fn hug<'a>(
    f: &Formatter<'a>,
    before: &[Node<'a>],
    hugged: Node<'a>,
    after: &[Node<'a>],
    list: impl Fn(bool) -> Doc,
) -> Doc {
    let broken = list(true);
    let comma = f.text(", ");
    let mut parts = vec![f.text("(")];
    for &argument in before {
        let doc = f.node(argument);
        if f.forces_break(doc) {
            return broken;
        }
        parts.extend([f.flat(doc), comma]);
    }
    let value = bare(f, hugged);
    if functions::has_broken_parameters(f, value) {
        return broken;
    }
    let content = match value.kind() {
        "arrow_function" => functions::arrow(f, value, ArrowPlace::LastArgument),
        "function_expression" | "generator_function" => functions::function_with(f, value, true),
        _ => f.node(hugged),
    };
    parts.push(content);
    for &argument in after {
        let doc = f.node(argument);
        if f.forces_break(doc) {
            return broken;
        }
        parts.extend([comma, f.flat(doc)]);
    }
    parts.push(f.text(")"));
    let hugging = f.concat(parts);
    if super::starts_on_covered_line(f, hugged) || super::has_opening_comment(f, hugged) {
        return hugging;
    }
    propagate_break(f, hugging, f.conditional_group([hugging, hugging, broken]))
}

fn hugs_last<'a>(f: &Formatter<'a>, arguments: &[Node<'a>]) -> bool {
    let Some((&last, others)) = arguments.split_last() else {
        return false;
    };
    if super::has_opening_comment(f, last)
        && let Some(parent) = last.parent()
        && !f.source()[parent.start()..last.start()].contains('\n')
    {
        return true;
    }
    if arguments.iter().any(|argument| has_comments(f, *argument)) {
        return false;
    }
    let value = bare(f, last);
    let previous = others.last().map(|previous| bare(f, *previous));
    if has_comments(f, value) || previous.is_some_and(|previous| previous.kind() == value.kind()) {
        return false;
    }
    if value.kind() == "array" && !others.is_empty() {
        let is_after_arrow =
            others.len() == 1 && previous.is_some_and(|it| it.kind() == "arrow_function");
        if is_after_arrow || value.code_children().all(expressions::is_number) {
            return false;
        }
    }
    let is_data = matches!(value.kind(), "object" | "array");
    if is_data
        && others
            .iter()
            .any(|argument| takes_function(bare(f, *argument)))
    {
        return false;
    }
    can_hug(f, value)
}

fn takes_function(node: Node) -> bool {
    node.kind() == "call_expression"
        && child(node, "arguments").is_some_and(|arguments| {
            arguments
                .code_children()
                .any(|argument| matches!(argument.kind(), "arrow_function" | "function_expression"))
        })
}

fn hugs_first<'a>(f: &Formatter<'a>, first: Node<'a>, second: Node<'a>) -> bool {
    if has_comments(f, first) || has_comments(f, second) {
        return false;
    }
    let (first, second) = (bare(f, first), bare(f, second));
    let is_function = matches!(first.kind(), "function_expression" | "arrow_function")
        && child(first, "body").is_some_and(|body| body.kind() == "statement_block");
    is_function
        && !has_comments(f, first)
        && !matches!(
            second.kind(),
            "function_expression" | "arrow_function" | "ternary_expression"
        )
        && !can_hug(f, second)
}

fn can_hug<'a>(f: &Formatter<'a>, value: Node<'a>) -> bool {
    match value.kind() {
        "object" | "array" => {
            value.code_children().next().is_some() || f.has_dangling_comments(value)
        }
        "as_expression" | "satisfies_expression" | "type_assertion" => value
            .code_children()
            .find(|part| part.kind() != "type_arguments")
            .is_some_and(|inner| matches!(inner.kind(), "object" | "array") && can_hug(f, inner)),
        "function_expression" | "generator_function" => true,
        "arrow_function" => child(value, "body").is_some_and(|body| {
            if super::starts_with_comment_line(f, body) {
                return false;
            }
            let body = super::unparenthesized(f, body);
            matches!(
                body.kind(),
                "statement_block"
                    | "arrow_function"
                    | "object"
                    | "array"
                    | "call_expression"
                    | "new_expression"
                    | "ternary_expression"
                    | "template_string"
            ) || jsx::is_element(body)
        }),
        _ => false,
    }
}

/// Whether an argument or element of many lines leaves nothing to break around it, because a comment covers
/// the line of its start or end: `}, [a.length]);` below `eslint-disable-next-line`, or
/// `f(((a) => {` below `@ts-ignore`.
pub fn is_held_by_comment<'a>(f: &Formatter<'a>, arguments: &[Node<'a>]) -> bool {
    let Some((first, rest)) = arguments.split_first() else {
        return false;
    };
    let held = if rest.is_empty() { arguments } else { rest };
    first.text().contains('\n')
        && held.iter().all(|it| super::follows_covered_code(f, *it))
        && arguments.iter().all(|it| !has_comments(f, *it))
        && !ends_with_comment(*first)
}

/// Whether a comment is right before the parentheses that close at the end of `node`. It belongs
/// above what comes next, because the parentheses can go away.
fn ends_with_comment(node: Node) -> bool {
    let mut last = node;
    while let Some(child) = last.children().last() {
        last = child;
    }
    while last.kind() == ")"
        && last
            .parent()
            .is_some_and(|parent| parent.kind() == "parenthesized_expression")
    {
        match last.previous() {
            Some(previous) if previous.is_extra() => return true,
            Some(previous) => last = previous,
            None => return false,
        }
    }
    false
}

/// Whether a call takes a function without parameters and a list of names, as React's hooks do:
/// `useEffect(() => { ... }, [a, b])`.
fn is_effect<'a>(f: &Formatter<'a>, arguments: &[Node<'a>]) -> bool {
    let [effect, dependencies] = arguments else {
        return false;
    };
    effect.kind() == "arrow_function"
        && dependencies.kind() == "array"
        && !has_comments(f, *effect)
        && !has_comments(f, *dependencies)
        && child(*effect, "parameters").is_some_and(|parameters| {
            parameters.code_children().next().is_none() && !f.has_dangling_comments(parameters)
        })
        && child(*effect, "body").is_some_and(|body| body.kind() == "statement_block")
        && !f.has_dangling_comments(*dependencies)
        && dependencies.children().all(|dependency| {
            !dependency.is_extra()
                && (!dependency.is_named()
                    || matches!(
                        dependency.kind(),
                        "identifier" | "member_expression" | "undefined" | "number" | "string"
                    ))
        })
}

/// Whether a call has a text and a function, as in `it("...", () => { ... })`. The function stays
/// next to a text that is too long, because breaking the arguments would not shorten the text.
fn is_titled_block<'a>(f: &Formatter<'a>, arguments: &[Node<'a>]) -> bool {
    let [title, block] = arguments else {
        return false;
    };
    let is_function = matches!(block.kind(), "arrow_function" | "function_expression")
        && child(*block, "body").is_some_and(|body| body.kind() == "statement_block")
        && child(*block, "return_type").is_none();
    let has_short_parameters = child(*block, "parameters").map_or_else(
        // In the parentheses that it gets.
        || child(*block, "parameter").is_some_and(|it| f.is_within(f.node(it), LINE_WIDTH / 4 - 2)),
        |parameters| {
            !has_comments(f, parameters)
                && parameters.code_children().count() <= 1
                && f.is_within(f.node(parameters), LINE_WIDTH / 4)
        },
    );
    (title.kind() == "string" || is_template(*title))
        && is_function
        && has_short_parameters
        && !has_comments(f, *title)
        && !has_comments(f, *block)
}

fn is_template(node: Node) -> bool {
    node.kind() == "template_string" || is_tagged_template(node)
}

fn is_tagged_template(node: Node) -> bool {
    node.kind() == "call_expression"
        && child(node, "arguments").is_some_and(|arguments| arguments.kind() == "template_string")
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LinkKind {
    Member,
    /// `[a]`, which belongs to what is before it, because at the start of a line it reads as an array.
    Index,
    NonNull,
    Call,
}

/// One `.a`, `[a]`, `!`, or `(a)` of a chain.
struct Link<'a> {
    kind: LinkKind,
    node: Node<'a>,
    /// The comments on lines before the link.
    comments: Option<Doc>,
    doc: Doc,
    ends_line: bool,
}

impl Link<'_> {
    fn is_member(&self) -> bool {
        self.kind != LinkKind::Call
    }
}

// code-gauge-allow functionNcss -- the layouts of one kind of node, from the simplest
// code-gauge-allow functionCognitiveComplexity -- the layouts of one kind of node, from the simplest
pub fn chain<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let (head, links) = links(f, node);
    let head_doc = f.node(head);
    let call_count = links
        .iter()
        .filter(|link| link.kind == LinkKind::Call)
        .count();
    let ends_line =
        |node| f.has_trailing_comments(node) && f.forces_break(f.trailing_comments(node));
    let has_comments = ends_line(head)
        || links
            .iter()
            .any(|link| link.comments.is_some() || link.ends_line);
    if call_count == 0 && !has_comments {
        let docs = links.iter().map(|link| link.doc);
        return f.concat([head_doc].into_iter().chain(docs).collect::<Vec<_>>());
    }
    let start = if ends_line(head) {
        0
    } else {
        first_group_length(&links)
    };
    let groups = groups(&links[start..]);
    let docs = |links: &[Link]| f.concat(links.iter().map(|link| link.doc).collect::<Vec<_>>());
    let first = f.concat([head_doc, docs(&links[..start])]);
    let one_line = f.concat([first, docs(&links[start..])]);
    let merges = !has_comments && merges_first_group(node, head, &links[..start], &groups);
    let total = groups.len() + 1;
    if total <= if merges { 3 } else { 2 } && !has_comments {
        return f.group(one_line);
    }
    let on_line = |group: &[Link<'a>]| {
        let comments = group.iter().filter_map(|link| link.comments);
        let comments = f.concat(comments.collect::<Vec<_>>());
        let start = child(group[0].node, "property")
            .filter(|property| super::follows_covered_code(f, *property))
            .map_or(f.empty(), |_| f.rejoin(Some("")));
        f.concat([f.hard_line(), comments, start, docs(group)])
    };
    let (merged, rest) = groups.split_at(usize::from(merges));
    let merged = merged.iter().map(|group| docs(group));
    let merged = f.concat(merged.collect::<Vec<_>>());
    let rest = rest.iter().map(|group| on_line(group));
    let rest = f.indent(f.concat(rest.collect::<Vec<_>>()));
    let expanded = f.concat([first, merged, rest]);
    let has_complex_call = call_count > 2
        && links.iter().any(|link| is_complex_call(f, link))
        && !expressions::stays_on_one_line(f, node);
    if has_comments || has_complex_call {
        return f.group(expanded);
    }
    let breaks_early = groups
        .iter()
        .take(groups.len() - 1)
        .any(|group| group.iter().any(|link| f.forces_break(link.doc)))
        || f.forces_break(first);
    if breaks_early {
        return f.group(expanded);
    }
    // Calls without arguments say little, so the last one can start on their line.
    let has_plain_calls = links[..links.len() - 1]
        .iter()
        .all(|link| link.kind != LinkKind::Call || !has_arguments(link.node));
    let first_line = if has_plain_calls {
        one_line
    } else {
        f.flat(one_line)
    };
    let chosen = f.conditional_group([one_line, first_line, expanded]);
    propagate_break(f, one_line, chosen)
}

/// How many links stay on the line of the head: its calls, or all but the last of its members.
fn first_group_length(links: &[Link]) -> usize {
    let calls = links
        .iter()
        .take_while(|link| {
            matches!(
                link.kind,
                LinkKind::Call | LinkKind::Index | LinkKind::NonNull
            ) && link.comments.is_none()
        })
        .count();
    if calls > 0 {
        return calls;
    }
    let members = links
        .windows(2)
        .take_while(|pair| pair[0].is_member() && pair[1].is_member() && pair[0].comments.is_none())
        .count();
    // `!` and `[a]` cannot start a line.
    links[..links.len().min(members + 1)]
        .iter()
        .rposition(|link| !matches!(link.kind, LinkKind::NonNull | LinkKind::Index))
        .unwrap_or(0)
}

fn is_complex_call<'a>(f: &Formatter<'a>, link: &Link<'a>) -> bool {
    link.kind == LinkKind::Call
        && child(link.node, "arguments").is_some_and(|arguments| {
            arguments
                .code_children()
                .any(|argument| !is_simple(bare(f, argument)))
        })
}

fn has_arguments(call: Node) -> bool {
    child(call, "arguments").is_some_and(|arguments| arguments.code_children().next().is_some())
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

/// What a chain starts with, and its links from left to right.
// code-gauge-allow functionNcss -- one arm per kind of link
// code-gauge-allow functionCognitiveComplexity -- one arm per kind of link
fn links<'a>(f: &Formatter<'a>, node: Node<'a>) -> (Node<'a>, Vec<Link<'a>>) {
    let mut links = Vec::new();
    let mut current = node;
    loop {
        let chain = if child(current, "optional_chain").is_some() {
            f.text("?.")
        } else {
            f.empty()
        };
        let mut comments = None;
        let (kind, next, doc) = match current.kind() {
            "call_expression" => (
                LinkKind::Call,
                child(current, "function"),
                call_link(f, current, chain),
            ),
            "member_expression" => {
                let Some(property) = child(current, "property") else {
                    break;
                };
                if f.has_leading_comments(property) {
                    comments = Some(f.leading_comments(property));
                }
                let dot = if has_token(current, ".") {
                    f.text(".")
                } else {
                    chain
                };
                let name = f.node_without_leading_comments(property);
                (
                    LinkKind::Member,
                    child(current, "object"),
                    f.concat([dot, name]),
                )
            }
            "subscript_expression" => {
                let Some(index) = child(current, "index") else {
                    break;
                };
                let (open, close) = (f.text("["), f.text("]"));
                let index = if matches!(bare(f, index).kind(), "number" | "string") {
                    f.concat([open, f.node(index), close])
                } else {
                    f.group(lists::bracketed(f, open, f.node(index), close))
                };
                (
                    LinkKind::Index,
                    child(current, "object"),
                    f.concat([chain, index]),
                )
            }
            "non_null_expression" => (
                LinkKind::NonNull,
                current.code_children().next(),
                f.text("!"),
            ),
            _ => break,
        };
        let Some(next) = next else {
            break;
        };
        let has_trailing = current.index() != node.index() && f.has_trailing_comments(current);
        let doc = if has_trailing {
            f.concat([doc, f.trailing_comments(current)])
        } else {
            doc
        };
        links.push(Link {
            kind,
            node: current,
            comments,
            doc,
            ends_line: has_trailing && f.forces_break(f.trailing_comments(current)),
        });
        current = bare(f, next);
        if f.has_leading_comments(current) {
            break;
        }
    }
    links.reverse();
    (current, links)
}

fn call_link<'a>(f: &Formatter<'a>, call: Node<'a>, chain: Doc) -> Doc {
    let types = optional(f, child(call, "type_arguments"));
    let arguments = optional(f, child(call, "arguments"));
    let types_first = child(call, "optional_chain")
        .zip(child(call, "type_arguments"))
        .is_some_and(|(chain, types)| types.start() < chain.start());
    if types_first {
        f.concat([types, chain, arguments])
    } else {
        f.concat([chain, types, arguments])
    }
}

/// Splits links before each member that follows a call.
fn groups<'l, 'a>(links: &'l [Link<'a>]) -> Vec<&'l [Link<'a>]> {
    let mut groups = Vec::new();
    let mut start = 0;
    let mut has_call = false;
    for (index, link) in links.iter().enumerate() {
        // A line that starts with a bracket looks like a new array.
        let continues = link.kind != LinkKind::Member;
        if index > start && (has_call && !continues || link.comments.is_some()) {
            groups.push(&links[start..index]);
            start = index;
            has_call = false;
        }
        has_call |= link.kind == LinkKind::Call;
    }
    // Members after the last call stay next to it.
    if start < links.len() {
        match groups.last_mut() {
            Some(last) if !has_call && links[start].comments.is_none() => {
                *last = &links[start - last.len()..];
            }
            _ => groups.push(&links[start..]),
        }
    }
    groups
}

/// Whether the first call stays next to what it is called on, as in `$(a).b()`, `this.a()`, and
/// `z.object()`, where a line of its own would say nothing.
fn merges_first_group<'a>(
    node: Node<'a>,
    head: Node<'a>,
    first: &[Link<'a>],
    groups: &[&[Link<'a>]],
) -> bool {
    if groups.is_empty() {
        return false;
    }
    let is_factory = |name: &str| {
        name.starts_with(|c: char| c.is_ascii_uppercase())
            || name.chars().all(|c| matches!(c, '_' | '$'))
    };
    match first.last() {
        None => match head.kind() {
            "this" => true,
            "identifier" => {
                let is_statement = node
                    .parent()
                    .is_some_and(|parent| parent.kind() == "expression_statement");
                is_factory(head.text()) || head.text().len() <= 2 && is_statement
            }
            _ => false,
        },
        Some(last) => {
            last.kind == LinkKind::Member
                && child(last.node, "property").is_some_and(|name| is_factory(name.text()))
        }
    }
}

/// Whether an argument is understood at a glance, so that several calls can share a line.
fn is_simple(argument: Node) -> bool {
    // With the number of calls around each node.
    let mut stack = vec![(argument, 0)];
    while let Some((node, depth)) = stack.pop() {
        let is_call = matches!(node.kind(), "call_expression" | "new_expression");
        let Some(parts) = parts_of_simple(node).filter(|_| !is_call || depth < 2) else {
            return false;
        };
        stack.extend(parts.into_iter().map(|part| {
            let is_inside_call = part.kind() == "arguments";
            (part, depth + usize::from(is_inside_call))
        }));
    }
    true
}

/// The parts of `node` that have to be simple for it to be so, if it can be.
fn parts_of_simple(node: Node) -> Option<Vec<Node>> {
    let parts = match node.kind() {
        "template_string" => node
            .code_children()
            .filter(|child| child.kind() == "template_substitution")
            .collect(),
        "template_substitution"
        | "object"
        | "array"
        | "arguments"
        | "non_null_expression"
        | "parenthesized_expression" => node.code_children().collect(),
        "pair" => vec![child(node, "value")?],
        "call_expression" | "new_expression" => {
            let callee = child(node, "function").or_else(|| child(node, "constructor"))?;
            [callee]
                .into_iter()
                .chain(child(node, "arguments"))
                .collect()
        }
        "member_expression" => vec![child(node, "object")?],
        "subscript_expression" => vec![child(node, "object")?, child(node, "index")?],
        "unary_expression" | "update_expression" => vec![child(node, "argument")?],
        "import" | "shorthand_property_identifier" => Vec::new(),
        _ if expressions::is_atom(node) => Vec::new(),
        _ => return None,
    };
    Some(parts)
}

/// Whether a chain of members holds a call.
pub fn has_call<'a>(f: &Formatter<'a>, node: Node<'a>) -> bool {
    let mut current = Some(node);
    while let Some(link) = current {
        let link = bare(f, link);
        current = match link.kind() {
            "call_expression" => return true,
            "member_expression" | "subscript_expression" => child(link, "object"),
            "non_null_expression" => link.code_children().next(),
            _ => {
                return !matches!(
                    link.kind(),
                    "identifier" | "this" | "super" | "parenthesized_expression"
                );
            }
        };
    }
    false
}

/// Whether the only places to break in a chain are inside nearly empty parentheses.
pub fn is_poorly_breakable<'a>(f: &Formatter<'a>, node: Node<'a>) -> bool {
    let mut call_count = 0;
    let mut current = node;
    loop {
        let next = match current.kind() {
            "call_expression" => {
                call_count += 1;
                let Some(arguments) = child(current, "arguments") else {
                    return false;
                };
                let mut values = arguments.code_children();
                let is_short = match (values.next(), values.next()) {
                    (None, _) => !f.has_dangling_comments(arguments),
                    (Some(only), None) => is_short(f, only) && !has_comments(f, only),
                    _ => false,
                };
                if !is_short || child(current, "type_arguments").is_some() {
                    return false;
                }
                child(current, "function")
            }
            "member_expression" => child(current, "object"),
            "non_null_expression" => current.code_children().next(),
            _ => break,
        };
        let Some(next) = next else {
            return false;
        };
        current = next;
    }
    (1..=2).contains(&call_count) && matches!(current.kind(), "identifier" | "this")
}

fn is_short<'a>(f: &Formatter<'a>, node: Node<'a>) -> bool {
    expressions::is_atom(node) && f.is_within(f.node(node), LINE_WIDTH / 4)
}
