//! Parentheses that only allow line breaks: removes them where they say nothing, and adds them
//! where a line is too long.

use super::{
    brackets,
    expressions::{self, Lines},
};
use crate::{
    formatter::{Doc, Formatter, Placement},
    syntax::Node,
};

/// How many ancestors a node looks at, so that a deep nest whose layers all do so takes linear
/// time.
const MAX_ANCESTORS: usize = 200;

/// The expression in redundant parentheses around `node`, or `node` itself.
pub fn unwrapped<'a>(f: &Formatter<'a>, node: Node<'a>) -> Node<'a> {
    let mut inner = node;
    while matches!(inner.kind(), "parenthesized_expression" | "type")
        && !f.has_dangling_comments(inner)
    {
        match inner.code_children().next() {
            Some(child) if inner.kind() == "type" || is_redundant(inner, child) => inner = child,
            _ => break,
        }
    }
    inner
}

/// The place of a comment line between the redundant parentheses `node` and `child`: before the
/// line that starts with the operand, which the operator before it can start.
pub fn place_first_comment<'a>(node: Node<'a>, child: Node<'a>) -> Option<Placement<'a>> {
    if !is_removable(node, child) {
        return None;
    }
    let enclosing = node;
    let mut node = node;
    for (depth, parent) in ancestors(node).enumerate() {
        if depth + 1 == MAX_ANCESTORS {
            return Some(Placement::Leading(enclosing));
        }
        let is_first = || parent.code_children().next().map(Node::index) == Some(node.index());
        let is_inside = match parent.kind() {
            "parenthesized_expression" => is_removable(parent, node),
            "attribute" | "call" | "subscript" => is_first(),
            "binary_operator"
            | "boolean_operator"
            | "comparison_operator"
            | "conditional_expression"
                if !is_first() =>
            {
                let previous = previous_operand(parent, node);
                return Some(previous.map_or(Placement::Leading(enclosing), Placement::Trailing));
            }
            _ => {
                parent.first_child().map(Node::index) == Some(node.index())
                    && (parent.kind() == "comparison_operator"
                        || expressions::rank(parent).is_some())
            }
        };
        if !is_inside {
            break;
        }
        node = parent;
    }
    Some(Placement::Leading(node))
}

/// The place of a comment at the end of the redundant parentheses `node` around `child`: after
/// everything else that ends there.
pub fn place_last_comment<'a>(node: Node<'a>, child: Node<'a>) -> Option<Placement<'a>> {
    if !is_removable(node, child) {
        return None;
    }
    let enclosing = node;
    let mut node = node;
    for (depth, parent) in ancestors(node).enumerate() {
        if depth + 1 == MAX_ANCESTORS {
            return Some(Placement::Trailing(enclosing));
        }
        let rest = &parent.source()[node.end()..parent.end()];
        let is_last = match parent.kind() {
            "parenthesized_expression" => is_removable(parent, node),
            // A comment cannot be between a function and its arguments.
            "call" | "subscript" => node.start() == parent.start() && !rest.contains('#'),
            kind => rest.is_empty() && expressions::is_spine(kind) && kind != "lambda",
        };
        if !is_last {
            break;
        }
        node = parent;
    }
    Some(Placement::Trailing(node))
}

/// The operand of `parent` before `node` if it is near, found from its end because a comparison can
/// have many operands.
fn previous_operand<'a>(parent: Node<'a>, node: Node<'a>) -> Option<Node<'a>> {
    let is_child = |node: &Node| node.parent().map(Node::index) == Some(parent.index());
    let previous = |node: &Node<'a>| {
        let last = node.at_index(node.index() - 1);
        std::iter::once(last).chain(ancestors(last)).find(is_child)
    };
    std::iter::successors(previous(&node), previous)
        .take(MAX_ANCESTORS)
        .find(|node| node.is_named() && !node.is_extra())
}

fn ancestors<'a>(node: Node<'a>) -> impl Iterator<Item = Node<'a>> {
    std::iter::successors(node.parent(), |node| node.parent()).take(MAX_ANCESTORS)
}

/// Whether the parentheses `node` around `child` say nothing and no comment depends on them.
fn is_removable(node: Node, child: Node) -> bool {
    let first = node.first_child().and_then(Node::next_sibling);
    let is_commented = first.is_some_and(|first| {
        first.is_extra() && !node.source()[node.start()..first.start()].contains('\n')
    });
    // Every comment in the innermost parentheses of a nest looks at all of it.
    let is_deep = expressions::untyped(child).kind() != "parenthesized_expression"
        && ancestors(node)
            .take_while(|node| matches!(node.kind(), "parenthesized_expression" | "type"))
            .count()
            == MAX_ANCESTORS;
    !is_commented && !is_deep && is_redundant(node, child)
}

/// `doc`, the printed `inner`, with the comments of the parentheses between it and `node`.
pub fn with_outer_comments<'a>(
    f: &Formatter<'a>,
    node: Node<'a>,
    inner: Node<'a>,
    doc: Doc,
) -> Doc {
    outer(node, inner)
        .filter(|&node| has_comments(f, node))
        .fold(doc, |doc, node| {
            f.concat([f.leading_comments(node), doc, f.trailing_comments(node)])
        })
}

/// The parentheses around `inner` up to `node`, the innermost first.
pub fn outer<'a>(node: Node<'a>, inner: Node<'a>) -> impl Iterator<Item = Node<'a>> {
    let is_inside =
        move |current: &Node<'a>| (current.index() != node.index()).then(|| current.parent())?;
    std::iter::successors(Some(inner), is_inside).skip(1)
}

/// Whether the parentheses `node` around `child` can go. Between operators they stay, because they
/// show how the operands group, except around a single value.
// code-gauge-allow functionNcss -- one arm per kind of parent
fn is_redundant(node: Node, child: Node) -> bool {
    // This is first, so that nested parentheses look for what is around them only once.
    let kind = expressions::untyped(child).kind();
    if kind == "parenthesized_expression" {
        return true;
    }
    let mut node = node;
    let parent = loop {
        match node.parent() {
            Some(parent) if matches!(parent.kind(), "parenthesized_expression" | "type") => {
                node = parent;
            }
            Some(parent) => break parent,
            None => return false,
        }
    };
    match parent.kind() {
        "print_statement" | "exec_statement" | "interpolation" | "format_expression" => false,
        // `1, (yield 2)`
        "expression_statement" if parent.code_children().nth(1).is_some() => {
            !matches!(kind, "yield" | "named_expression")
        }
        "assignment" if node.field_name() == Some("type") => {
            !matches!(kind, "yield" | "named_expression")
        }
        "assignment" | "augmented_assignment" | "expression_statement" => kind != "named_expression",
        "if_statement" | "elif_clause" | "while_statement" => kind != "yield",
        // `with (a, b):` has two items.
        "with_item" if kind == "tuple" => false,
        "return_statement" | "raise_statement" | "assert_statement" | "for_statement"
        | "typed_parameter" | "function_definition" | "type_parameter" | "constrained_type"
        | "with_item" | "except_clause" | "match_statement" | "type_alias_statement"
        | "argument_list" | "keyword_argument" | "default_parameter" | "typed_default_parameter"
        | "list" | "set" | "tuple" | "expression_list" | "list_comprehension" | "set_comprehension"
        | "generator_expression" | "subscript"
            // The value of a subscript is an operand.
            if node.field_name() != Some("value") || parent.kind() != "subscript" =>
        {
            !matches!(kind, "yield" | "named_expression")
        }
        "pair" => !matches!(kind, "yield" | "named_expression" | "lambda"),
        "lambda" => !matches!(kind, "yield" | "named_expression"),
        "for_in_clause" | "if_clause" => !matches!(
            kind,
            "yield" | "named_expression" | "lambda" | "conditional_expression"
        ),
        // The tree has other nodes for a type that starts with a name.
        "attribute" | "subscript" if starts_type(parent) => false,
        "attribute" => is_value(kind) && !matches!(kind, "integer" | "float"),
        _ => is_value(kind),
    }
}

/// Whether `node`, an attribute or a subscript, is a type or starts one.
fn starts_type(node: Node) -> bool {
    std::iter::once(node)
        .chain(ancestors(node))
        .find(|node| {
            !matches!(
                node.kind(),
                "attribute" | "subscript" | "parenthesized_expression"
            )
        })
        .is_some_and(|node| node.kind() == "type")
}

fn is_value(kind: &str) -> bool {
    matches!(
        kind,
        "identifier"
            | "true"
            | "false"
            | "none"
            | "ellipsis"
            | "integer"
            | "float"
            | "string"
            | "concatenated_string"
            | "attribute"
            | "call"
            | "subscript"
    ) || is_display(kind)
}

/// Whether comments in `node` need lines that only parentheses around it allow.
pub fn needs_lines<'a>(f: &Formatter<'a>, node: Node<'a>) -> bool {
    let inner = unwrapped(f, node);
    let is_line = |comment: &Node| f.newlines_before(comment.start()) > 0;
    // Those of the first operand go before the whole expression.
    let starts_inside = |outer: Node<'a>| {
        let first = f.leading(outer).last();
        first.is_some_and(|comment| comment.start() > node.start())
    };
    outer(node, inner).chain([inner]).any(starts_inside)
        || !f.comments_in(node.start()..inner.start()).is_empty()
        || f.comments_in(inner.end()..node.end()).iter().any(is_line)
        || has_comments_outside_brackets(f, inner)
}

/// Whether comments end lines within `node` outside its brackets.
pub fn has_comments_outside_brackets<'a>(f: &Formatter<'a>, node: Node<'a>) -> bool {
    Spine::new(f, node).has_comments
}

/// Whether nodes of this kind start and end with brackets.
pub fn is_display(kind: &str) -> bool {
    matches!(
        kind,
        "list"
            | "set"
            | "dictionary"
            | "tuple"
            | "expression_list"
            | "list_comprehension"
            | "set_comprehension"
            | "dictionary_comprehension"
            | "generator_expression"
            | "parenthesized_expression"
    )
}

/// An expression outside brackets, in parentheses if it needs them to fit.
pub fn optional<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let inner = unwrapped(f, node);
    if outer(node, inner)
        .chain([inner])
        .any(|node| f.has_leading_comments(node))
    {
        return enclosed(f, with_outer_comments(f, node, inner, f.node(inner)));
    }
    without_leading_comments(f, node, inner)
}

/// The message of an `assert`. Even if it is too long for a line of its own, it takes the
/// parentheses, and the condition stays whole.
pub fn message<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let inner = unwrapped(f, node);
    let is_commented = outer(node, inner)
        .chain([inner])
        .any(|node| has_comments(f, node));
    if inner.kind() != "string" || inner.text().contains('\n') || is_commented {
        return optional(f, node);
    }
    let string = f.node(inner);
    f.wrap_if_fits(string, enclosed(f, string))
}

/// An element between brackets that has parentheses of its own if it breaks. Comment lines stay
/// in front of them.
pub fn optional_element<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let inner = unwrapped(f, node);
    let element = f.concat([
        f.leading_comments(inner),
        without_leading_comments(f, node, inner),
    ]);
    outer(node, inner).fold(element, |doc, node| {
        f.concat([f.leading_comments(node), doc])
    })
}

/// `inner` instead of `node`, the redundant parentheses around it.
// code-gauge-allow functionNcss -- the layouts share the comments
fn without_leading_comments<'a>(f: &Formatter<'a>, node: Node<'a>, inner: Node<'a>) -> Doc {
    let spine = Spine::new(f, inner);
    let trailing: Vec<(Node, Doc)> = std::iter::once(inner)
        .chain(outer(node, inner))
        .flat_map(|node| f.trailing(node))
        .collect();
    let is_line = |(comment, _): &(Node, Doc)| f.newlines_before(comment.start()) > 0;
    let inside = trailing.partition_point(|(comment, _)| comment.start() < node.end());
    let (inside, outside) = trailing.split_at(inside);
    if spine.has_comments || is_followed(f, node, inside) || inside.iter().any(is_line) {
        let content = expressions::bare(f, inner, Lines::Break);
        let content = f.concat([content, f.comments_after(inside)]);
        return f.concat([enclosed(f, content), f.comments_after(outside)]);
    }
    // An element beside it has to stay on another line.
    let line_end = if !inside.is_empty() && is_between_brackets(node) {
        f.break_parent()
    } else {
        f.empty()
    };
    let suffix = f.concat(inside.iter().map(|&(_, comment)| {
        let separated = f.concat([f.text("  "), comment]);
        f.line_suffix(separated)
    }));
    let fixed = f.concat([expressions::bare(f, inner, Lines::Fixed), suffix]);
    let content = match spine.layout(inner) {
        Layout::Alone => fixed,
        Layout::Value => f.wrap_if_fits(fixed, fixed),
        Layout::Brackets(_) if f.forces_break(fixed) => fixed,
        Layout::Brackets(index) => breaking_brackets(f, inner, &spine, index, [fixed, suffix]),
        Layout::Parentheses => {
            let content = expressions::bare(f, inner, Lines::Break);
            let content = f.concat([content, f.if_break(suffix, f.empty())]);
            let content = if_broken(f, content);
            f.group(f.concat([content, f.if_break(f.empty(), suffix)]))
        }
    };
    f.concat([content, line_end, f.comments_after(outside)])
}

/// Whether the last of `comments`, which are in the redundant parentheses `node`, would be on the
/// line of a comment after `node` without them.
fn is_followed<'a>(f: &Formatter<'a>, node: Node<'a>, comments: &[(Node<'a>, Doc)]) -> bool {
    if comments.is_empty() {
        return false;
    }
    let rest = &f.source()[node.end()..];
    let line = node.end()..node.end() + rest.find('\n').unwrap_or(rest.len());
    f.comments_in(line).first().is_some_and(|comment| {
        let between = f.source()[node.end()..comment.start()].trim();
        !is_between_brackets(node) || matches!(between, "" | ",")
    })
}

fn is_between_brackets(node: Node) -> bool {
    std::iter::successors(node.parent(), |node| node.parent())
        .take_while(|node| node.kind() != "block")
        .any(|node| {
            is_display(node.kind())
                || matches!(node.kind(), "argument_list" | "subscript" | "parameters")
        })
}

/// `inner` on one line, as in `fixed`, or with line breaks in the brackets of the node with
/// `index`, or else in parentheses of its own. `suffix` holds the comments after it.
fn breaking_brackets<'a>(
    f: &Formatter<'a>,
    inner: Node<'a>,
    spine: &Spine<'a>,
    index: usize,
    [fixed, suffix]: [Doc; 2],
) -> Doc {
    let within = expressions::bare(f, inner, Lines::Within(index));
    let mut states = vec![fixed, f.concat([within, suffix])];
    if spine.is_simple() {
        states.push(f.wrap_if_fits(fixed, fixed));
    }
    let content = f.concat([expressions::bare(f, inner, Lines::Break), suffix]);
    // Strings before a method call have parentheses of their own.
    let starts_with_strings = spine
        .first
        .is_some_and(|first| first.kind() == "concatenated_string");
    if spine.is_simple() && starts_with_strings {
        states.pop();
        states.push(content);
    } else {
        states.push(enclosed(f, content));
    }
    let states = f.conditional_group(states);
    // A call reads best in one piece, but a collection grows line by line.
    let breaks_call = matches!(f.tree.node(index).kind(), "argument_list" | "subscript");
    if breaks_call && !spine.is_simple() {
        f.wrap_if_fits(fixed, states)
    } else {
        states
    }
}

/// `content` in parentheses on lines of its own.
fn enclosed(f: &Formatter, content: Doc) -> Doc {
    f.concat([
        f.text("("),
        f.indent(f.concat([f.hard_line(), content])),
        f.hard_line(),
        f.text(")"),
    ])
}

/// `content` with parentheses that the enclosing group shows when it breaks.
pub fn if_broken(f: &Formatter, content: Doc) -> Doc {
    f.concat([
        f.if_break(f.text("("), f.empty()),
        f.indent(f.concat([f.soft_line(), content])),
        f.soft_line(),
        f.if_break(f.text(")"), f.empty()),
    ])
}

pub fn has_comments<'a>(f: &Formatter<'a>, node: Node<'a>) -> bool {
    f.has_leading_comments(node) || f.has_trailing_comments(node)
}

enum Layout {
    /// Parentheses would not help.
    Alone,
    /// Nothing in it can break.
    Value,
    /// The brackets of the node with this index break first.
    Brackets(usize),
    Parentheses,
}

/// The part of an expression outside all brackets.
struct Spine<'a> {
    /// The operators that bind least, which break first, and how many there are.
    rank: u32,
    count: usize,
    first: Option<Node<'a>>,
    last: Option<Node<'a>>,
    last_brackets: Option<Node<'a>>,
    /// Whether comments end lines between the brackets.
    has_comments: bool,
}

impl<'a> Spine<'a> {
    fn new(f: &Formatter<'a>, root: Node<'a>) -> Self {
        let mut spine = Self {
            rank: u32::MAX,
            count: 0,
            first: None,
            last: None,
            last_brackets: None,
            has_comments: false,
        };
        // Each node, and whether only its own brackets remain.
        let mut stack = vec![(root, false)];
        while let Some((node, is_end)) = stack.pop() {
            if is_end {
                spine.add_end(node);
                continue;
            }
            let inner = unwrapped(f, node);
            spine.has_comments |= node.index() != root.index() && has_comments(f, node)
                || inner.index() != node.index() && has_comments(f, inner);
            let kind = inner.kind();
            // The body of a lambda has parentheses of its own.
            if is_display(kind) || !expressions::is_spine(kind) || kind == "lambda" {
                spine.has_comments |= kind == "concatenated_string"
                    && inner.index() != root.index()
                    && !f.comments_in(inner.range()).is_empty();
                spine.add_end(inner);
                continue;
            }
            // Those of a subscript are in its brackets.
            spine.has_comments |= kind != "subscript" && f.has_dangling_comments(inner);
            spine.add_operators(inner);
            if kind == "subscript" {
                stack.push((inner, true));
                stack.extend(inner.field("value").map(|value| (value, false)));
                continue;
            }
            let start = stack.len();
            stack.extend(inner.code_children().map(|child| (child, false)));
            stack[start..].reverse();
        }
        spine
    }

    fn add_operators(&mut self, node: Node) {
        let Some((rank, count)) = expressions::rank(node) else {
            return;
        };
        if rank < self.rank {
            self.rank = rank;
            self.count = 0;
        }
        if rank == self.rank {
            self.count += count;
        }
    }

    fn add_end(&mut self, node: Node<'a>) {
        if breaks_inside(node) {
            self.last_brackets = Some(node);
        }
        self.first.get_or_insert(node);
        self.last = Some(node);
    }

    /// Whether it has neither operators nor a chain of method calls.
    fn is_simple(&self) -> bool {
        self.count == 0 || self.rank == expressions::CHAIN_RANK && self.count == 1
    }

    fn layout(&self, node: Node) -> Layout {
        let brackets = if self.is_simple() {
            self.last_brackets
        } else {
            let is_open = |end: &Node| self.count == 1 && breaks_inside(*end);
            // Values that fill a string stay on its last line.
            let is_filled = expressions::operator(node) == "%";
            let is_first =
                |end: &Node| is_open(end) && !(is_filled && end.kind() == "concatenated_string");
            self.last.filter(is_open).or(self.first.filter(is_first))
        };
        match node.kind() {
            "concatenated_string" => Layout::Parentheses,
            "lambda" | "yield" => Layout::Alone,
            kind if is_display(kind) => Layout::Alone,
            "string" if node.text().contains('\n') => Layout::Alone,
            _ => match brackets {
                Some(brackets) => Layout::Brackets(brackets.index()),
                None if self.is_simple() => Layout::Value,
                None => Layout::Parentheses,
            },
        }
    }
}

/// Whether `node` has brackets with something in them, or a string with line breaks.
fn breaks_inside(node: Node) -> bool {
    match node.kind() {
        "argument_list" | "type_parameter" => node.code_children().next().is_some(),
        "subscript" => !brackets::has_simple_index(node),
        "string" => node.text().contains('\n'),
        "concatenated_string" => true,
        kind => is_display(kind) && node.code_children().next().is_some(),
    }
}
