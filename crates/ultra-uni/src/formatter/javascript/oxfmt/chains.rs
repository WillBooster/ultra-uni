//! Chains of members and calls.

use super::{
    super::{
        bare,
        calls::{Link, LinkKind, call_link, chain_links},
        child, expressions, parentheses,
    },
    arguments, is_call, is_callee,
};
use crate::{
    formatter::{Doc, Formatter},
    syntax::Node,
};

/// A call, a member, an index, or `!`.
pub fn chain<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    match node.kind() {
        "call_expression" => call(f, node),
        "member_expression" if is_in_type_query(node) => super::super::joined(f, node),
        "member_expression" => member(f, node),
        _ => {
            let (inner, link) = chain_links(f, node, 1);
            let link = link.first().map_or(f.empty(), |link| link.doc);
            f.concat([f.node(inner), link])
        }
    }
}

/// Whether `node` is a part of `typeof a.b.c` as a type.
fn is_in_type_query(node: Node) -> bool {
    node.first_answer("is_in_type_query", Node::parent, |part| match part.kind() {
        "type_query" => Some(true),
        "member_expression" => None,
        _ => Some(false),
    })
}

fn call<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    if let Some(chain) = Chain::of(f, node) {
        return chain.print(f, node);
    }
    let function = child(node, "function");
    let optional = child(node, "optional_chain");
    let optional = f.text(if optional.is_some() { "?." } else { "" });
    let doc = f.concat([
        super::super::optional(f, function),
        call_link(f, node, optional),
    ]);
    if function.is_some_and(|function| bare(f, function).kind() == "call_expression") {
        f.group(doc)
    } else {
        doc
    }
}

/// A call of a member, divided into what stays on the first line and one group of links per line
/// that can follow it.
struct Chain<'a> {
    head: Node<'a>,
    links: Vec<Link<'a>>,
    /// Where each group of `links` after the first line starts.
    starts: Vec<usize>,
}

impl<'a> Chain<'a> {
    fn of(f: &Formatter<'a>, node: Node<'a>) -> Option<Self> {
        let function = bare(f, child(node, "function")?);
        let list = child(node, "arguments")?;
        if !matches!(
            function.kind(),
            "member_expression" | "subscript_expression"
        ) || list.kind() != "arguments"
        {
            return None;
        }
        let values: Vec<Node> = list.code_children().collect();
        if arguments::is_multiline_template(f, &values)
            || arguments::is_module_call(f, node, &values)
            || arguments::is_test_call(f, node)
        {
            return None;
        }
        let (head, links) = chain_links(f, node, usize::MAX);
        let mut chain = Self {
            starts: Vec::new(),
            head,
            links,
        };
        let first = chain.first_length(f);
        chain.starts = chain.starts_after(first);
        if chain.merges_first(f, node) {
            chain.starts.remove(0);
        }
        Some(chain)
    }

    /// How many links the first line has whatever their length.
    fn first_length(&self, f: &Formatter<'a>) -> usize {
        if f.has_trailing_comments(self.head) {
            return 0;
        }
        let called = self.called_length();
        let rest = &self.links[called..];
        let calls = called + rest.iter().take_while(|link| continues(link)).count();
        if called > 0 {
            return calls;
        }
        let members = self.links[calls..]
            .iter()
            .take_while(|link| matches!(link.kind, LinkKind::Member | LinkKind::Index))
            .count();
        let last = if calls + members == self.links.len() {
            members
        } else {
            members.saturating_sub(1)
        };
        let commented = self.links[calls..calls + last]
            .iter()
            .position(|link| link.comments.is_some());
        calls + commented.unwrap_or(last)
    }

    /// How many links belong to the call that the chain starts with, as in `f(a).b()`.
    fn called_length(&self) -> usize {
        (0..self.links.len())
            .rev()
            .find(|&index| {
                self.links[index].kind == LinkKind::Call
                    && (index == 0 || self.links[index - 1].kind == LinkKind::NonNull)
            })
            .map_or(0, |index| index + 1)
    }

    fn starts_after(&self, first: usize) -> Vec<usize> {
        let mut starts = Vec::new();
        let mut has_call = false;
        for index in first..self.links.len() {
            let link = &self.links[index];
            let is_apart = link.comments.is_some() || index > 0 && self.links[index - 1].ends_line;
            if starts.is_empty() || is_apart || has_call && !continues(link) {
                starts.push(index);
                has_call = false;
            }
            has_call |= link.kind == LinkKind::Call;
        }
        starts
    }

    /// Whether the first call stays next to what it is called on, as in `$(a).b()`, `this.a()`, and
    /// `z.object()`, where a line of its own would say nothing.
    fn merges_first(&self, f: &Formatter<'a>, node: Node<'a>) -> bool {
        let Some(first) = self.starts.first().map(|start| &self.links[*start]) else {
            return false;
        };
        if first.comments.is_some() || f.has_trailing_comments(self.head) {
            return false;
        }
        let is_index = first.kind == LinkKind::Index;
        match self.links[..self.starts[0]].last() {
            None => match self.head.kind() {
                "this" => true,
                "identifier" => {
                    let name = self.head.text();
                    let is_statement = || {
                        parentheses::context(node)
                            .is_some_and(|parent| parent.kind() == "expression_statement")
                    };
                    is_index || is_factory(name) || f.is_within(f.text(name), 2) && is_statement()
                }
                _ => false,
            },
            Some(link) => {
                link.kind == LinkKind::Member
                    && (is_index
                        || child(link.node, "property").is_some_and(|it| is_factory(it.text())))
            }
        }
    }

    // code-gauge-allow functionNcss -- the layouts of one kind of node, from the simplest
    // code-gauge-allow functionCognitiveComplexity -- the layouts of one kind of node, from the simplest
    fn print(&self, f: &Formatter<'a>, node: Node<'a>) -> Doc {
        let docs = |links: &[Link]| f.concat(links.iter().map(|it| it.doc).collect::<Vec<_>>());
        let first_length = self.starts.first().copied().unwrap_or(self.links.len());
        let first = f.concat([f.node(self.head), docs(&self.links[..first_length])]);
        let groups: Vec<&[Link]> = self
            .starts
            .iter()
            .enumerate()
            .map(|(index, &start)| {
                let end = self.starts.get(index + 1).copied();
                &self.links[start..end.unwrap_or(self.links.len())]
            })
            .collect();
        let one_line = f.concat([first, docs(&self.links[first_length..])]);
        let has_fixed_lines = self
            .links
            .iter()
            .any(|link| link.comments.is_some() || link.ends_line)
            || f.has_trailing_comments(self.head)
            || groups.iter().any(|group| has_gap(&group[0]));
        if groups.is_empty() || groups.len() == 1 && !has_fixed_lines {
            return if arguments::is_long_curried_call(node) {
                one_line
            } else {
                f.group(one_line)
            };
        }
        let lines = groups.iter().map(|group| {
            let gap = if has_gap(&group[0]) {
                f.concat([f.hard_line(), f.hard_line()])
            } else {
                f.hard_line()
            };
            let comments = group[0].comments.unwrap_or(f.empty());
            f.concat([gap, comments, docs(group)])
        });
        let lines = f.indent(f.concat(lines.collect::<Vec<_>>()));
        let expanded = f.concat([first, lines]);
        let breaks = |group: &&[Link]| group.iter().any(|link| f.forces_break(link.doc));
        let (last, others) = groups.split_last().expect("there is a group");
        if has_fixed_lines
            || self.has_elaborate_calls(f)
            || f.forces_break(first)
            || others.iter().any(breaks)
            || breaks(last) && self.takes_function_early()
        {
            return f.group(expanded);
        }
        let expanded = if !breaks(last)
            && !self.takes_function_early()
            && let Some(value) = self.hugged_result(f)
        {
            let beside = f.conditional_group([one_line, one_line, expanded]);
            if value.kind() == "object" {
                f.if_fits_below(docs(last), expanded, beside)
            } else {
                conditional_layout(f, value, expanded, beside)
            }
        } else {
            expanded
        };
        let chosen = f.conditional_group([one_line, f.flat(one_line), expanded]);
        // A conditional group hides the lines that it needs from the groups around it.
        if breaks(last) {
            f.concat([f.break_parent(), chosen])
        } else {
            chosen
        }
    }

    fn calls(&self) -> impl DoubleEndedIterator<Item = Node<'a>> {
        self.links
            .iter()
            .filter(|link| link.kind == LinkKind::Call)
            .map(|link| link.node)
    }

    fn has_elaborate_calls(&self, f: &Formatter<'a>) -> bool {
        self.calls().nth(2).is_some()
            && self.calls().any(|call| {
                child(call, "arguments").is_some_and(|arguments| {
                    arguments
                        .code_children()
                        .any(|argument| !is_simple_at(f, argument, 0))
                })
            })
    }

    fn hugged_result(&self, f: &Formatter<'a>) -> Option<Node<'a>> {
        let list = self
            .calls()
            .next_back()
            .and_then(|call| child(call, "arguments"))?;
        let arguments: Vec<_> = list.code_children().collect();
        let (&last, others) = arguments.split_last()?;
        let mut value = super::core(f, last);
        while value.kind() == "arrow_function" {
            value = super::core(f, child(value, "body")?);
        }
        (matches!(value.kind(), "object" | "ternary_expression")
            && value.code_children().next().is_some()
            && arguments::hugged_argument(f, &arguments) == Some(others.len()))
        .then_some(value)
    }

    /// Whether a call before the last one takes a function.
    fn takes_function_early(&self) -> bool {
        self.calls().rev().skip(1).any(arguments::takes_function)
    }
}

/// An object that wraps on its own branch forces a line break on the next pass.
fn conditional_layout<'a>(f: &Formatter<'a>, value: Node<'a>, expanded: Doc, beside: Doc) -> Doc {
    let mut layout = expanded;
    for (field, prefix) in [("consequence", "    ? "), ("alternative", "    : ")] {
        if let Some(branch) = child(value, field)
            && super::core(f, branch).kind() == "object"
        {
            let line = f.concat([f.text(prefix), f.node(branch)]);
            layout = f.if_fits_below(line, layout, beside);
        }
    }
    layout
}

/// Whether a link stays on the line of the call before it.
fn continues(link: &Link) -> bool {
    match link.kind {
        LinkKind::Call | LinkKind::NonNull => true,
        LinkKind::Index => child(link.node, "index").is_some_and(|index| index.kind() == "number"),
        LinkKind::Member => false,
    }
}

fn is_factory(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_uppercase())
        || name.chars().all(|c| matches!(c, '_' | '$'))
}

/// Whether the source has an empty line before a member, apart from one after the first call of a
/// function.
fn has_gap(link: &Link) -> bool {
    let (Some(object), Some(property)) = (child(link.node, "object"), child(link.node, "property"))
    else {
        return false;
    };
    let is_first_call = object.kind() == "call_expression"
        && child(object, "function").is_some_and(|function| {
            !matches!(
                function.kind(),
                "member_expression" | "subscript_expression" | "call_expression"
            )
        });
    if is_first_call {
        return false;
    }
    let between = &link.node.source()[object.end()..property.start()];
    let lines: Vec<&str> = between.split('\n').collect();
    lines.len() > 2 && lines[1].trim().is_empty()
}

/// Whether `node`, a call, can take several lines, one for each call.
pub fn is_breakable_chain<'a>(f: &Formatter<'a>, node: Node<'a>) -> bool {
    Chain::of(f, node).is_some_and(|chain| chain.starts.len() > 1)
}

fn member<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let (object, links) = chain_links(f, node, 1);
    let Some(link) = links.first() else {
        return super::super::pieces(f, node);
    };
    let doc = f.node(object);
    if let Some(comments) = link.comments {
        let below = f.indent(f.concat([f.hard_line(), comments, link.doc]));
        return f.concat([doc, below]);
    }
    if breaks_before_member(f, node, object) {
        f.concat([doc, f.group(f.indent(f.concat([f.soft_line(), link.doc])))])
    } else {
        f.concat([doc, link.doc])
    }
}

fn breaks_before_member<'a>(f: &Formatter<'a>, node: Node<'a>, object: Node<'a>) -> bool {
    let is_link = |node: Node| matches!(node.kind(), "member_expression" | "subscript_expression");
    let mut current = parentheses::outermost(node);
    while let Some(parent) = current
        .parent()
        .filter(|parent| parent.kind() == "non_null_expression")
    {
        current = parentheses::outermost(parent);
    }
    let Some(parent) = current.parent() else {
        return false;
    };
    if matches!(
        parent.kind(),
        "assignment_expression" | "augmented_assignment_expression" | "variable_declarator"
    ) {
        let call = without_assertions(f, object);
        let has_arguments = is_call(call)
            && child(call, "arguments").is_some_and(|it| it.code_children().next().is_some());
        if has_arguments || ends_with_breakable_chain(f, object) {
            return false;
        }
    }
    if !is_link(parent) && matches!(object.kind(), "identifier" | "this" | "super") {
        return false;
    }
    let mut parent = Some(parent);
    while let Some(link) =
        parent.filter(|parent| is_link(*parent) || parent.kind() == "non_null_expression")
    {
        current = parentheses::outermost(link);
        parent = current.parent();
    }
    match parent.map_or("", Node::kind) {
        "new_expression" => !is_callee(current),
        "assignment_expression" | "augmented_assignment_expression" => parent
            .and_then(|parent| child(parent, "left"))
            .is_some_and(|left| left.kind() == "identifier"),
        _ => true,
    }
}

/// Whether `node` is a chain of calls with members after it.
fn ends_with_breakable_chain<'a>(f: &Formatter<'a>, node: Node<'a>) -> bool {
    let mut current = node;
    while current.kind() == "member_expression"
        && let Some(object) = child(current, "object")
    {
        current = bare(f, object);
    }
    current.kind() == "call_expression" && is_breakable_chain(f, current)
}

/// `node` without `!` after it.
pub fn without_assertions<'a>(f: &Formatter<'a>, node: Node<'a>) -> Node<'a> {
    let mut current = bare(f, node);
    while current.kind() == "non_null_expression"
        && let Some(inner) = current.code_children().next()
    {
        current = bare(f, inner);
    }
    current
}

/// Whether `node`, inside `depth` calls and literals, is understood at a glance, so that several
/// calls can share a line.
pub fn is_simple_at<'a>(f: &Formatter<'a>, node: Node<'a>, depth: usize) -> bool {
    let mut stack = vec![(node, depth)];
    while let Some((node, depth)) = stack.pop() {
        let node = bare(f, node);
        if depth >= 2 {
            return false;
        }
        let Some((parts, inner)) = simple_parts(node, depth) else {
            return false;
        };
        stack.extend(parts.into_iter().map(|part| (part, depth)));
        stack.extend(inner.into_iter().map(|part| (part, depth + 1)));
    }
    true
}

/// The parts of `node` that have to be simple for it to be so, if it can be: those as deep as it,
/// and those one level deeper.
// code-gauge-allow functionNcss -- one arm per kind of node
// code-gauge-allow functionCognitiveComplexity -- one arm per kind of node
fn simple_parts(node: Node, depth: usize) -> Option<(Vec<Node>, Vec<Node>)> {
    let field = |name: &str| child(node, name).map(|part| vec![part]);
    let parts = match node.kind() {
        "identifier" | "undefined" | "this" | "super" | "null" | "true" | "false" | "number"
        | "string" => (Vec::new(), Vec::new()),
        "regex" => {
            let is_short = child(node, "pattern").is_some_and(|it| it.text().len() <= 5);
            is_short.then_some((Vec::new(), Vec::new()))?
        }
        "template_string" if !expressions::is_multiline_template(node) => {
            let values = node
                .code_children()
                .filter(expressions::is_substitution)
                .filter_map(|it| it.code_children().next());
            (Vec::new(), values.collect())
        }
        "object" => {
            let values = node.code_children().map(|member| match member.kind() {
                "shorthand_property_identifier" => Some(None),
                "pair" if child(member, "key")?.kind() != "computed_property_name" => {
                    child(member, "value").map(Some)
                }
                _ => None,
            });
            let values: Option<Vec<Option<Node>>> = values.collect();
            (Vec::new(), values?.into_iter().flatten().collect())
        }
        "array" => {
            let elements: Vec<Node> = node.code_children().collect();
            if elements.iter().any(|it| it.kind() == "spread_element") {
                return None;
            }
            (Vec::new(), elements)
        }
        "unary_expression" if matches!(parentheses::operator(node), "!" | "-" | "+" | "~") => {
            (field("argument")?, Vec::new())
        }
        "update_expression" if child(node, "argument")?.kind() == "identifier" => {
            (Vec::new(), Vec::new())
        }
        "non_null_expression" => (node.code_children().collect(), Vec::new()),
        "member_expression" => (field("object")?, Vec::new()),
        "subscript_expression" => {
            let parts = vec![child(node, "object")?, child(node, "index")?];
            (parts, Vec::new())
        }
        "call_expression" | "new_expression" => {
            let function = child(node, "function").or_else(|| child(node, "constructor"))?;
            let arguments: Vec<Node> = match child(node, "arguments") {
                Some(list) if list.kind() != "arguments" => return None,
                Some(list) => list.code_children().collect(),
                None => Vec::new(),
            };
            if function.kind() == "import" {
                return (arguments.len() == 1).then_some((Vec::new(), Vec::new()));
            }
            if arguments.len() + depth > 2 {
                return None;
            }
            (vec![function], arguments)
        }
        _ => return None,
    };
    Some(parts)
}

/// Whether the calls and members that `node` starts with have a comment on a line of its own between
/// them.
pub fn has_comment_line_in_chain<'a>(f: &Formatter<'a>, node: Node<'a>) -> bool {
    let (_, links) = chain_links(f, bare(f, node), usize::MAX);
    links.iter().any(|link| link.comments.is_some())
}
