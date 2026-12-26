use std::borrow::Cow;

use super::{brackets, parentheses, strings};
use crate::{
    formatter::{Doc, Formatter},
    syntax::Node,
};

/// Whether lines can break between the operators of an expression. Without brackets around it,
/// they cannot.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Lines {
    Break,
    Fixed,
    /// Only the brackets of the node with this index can break.
    Within(usize),
}

impl Lines {
    fn space(self, f: &Formatter) -> Doc {
        match self {
            Self::Break => f.line(),
            Self::Fixed | Self::Within(_) => f.space(),
        }
    }

    fn group(self, f: &Formatter, content: Doc) -> Doc {
        match self {
            Self::Break => f.group(content),
            Self::Fixed | Self::Within(_) => content,
        }
    }

    /// `brackets`, which belong to `node`.
    fn brackets(self, f: &Formatter, node: Node, brackets: Doc) -> Doc {
        match self {
            Self::Within(index) if index != node.index() => f.flat(brackets),
            _ => brackets,
        }
    }
}

/// The rank of the periods in a chain of method calls.
pub const CHAIN_RANK: u32 = 20;

/// Whether nodes of this kind have operands outside brackets, so that [`Lines`] matters.
pub fn is_spine(kind: &str) -> bool {
    matches!(
        kind,
        "attribute"
            | "call"
            | "subscript"
            | "binary_operator"
            | "boolean_operator"
            | "comparison_operator"
            | "conditional_expression"
            | "not_operator"
            | "unary_operator"
            | "await"
            | "named_expression"
            | "lambda"
            | "yield"
            | "list_splat"
            | "dictionary_splat"
            | "type"
            | "union_type"
            | "generic_type"
            | "member_type"
            | "splat_type"
            | "as_pattern"
            | "as_pattern_target"
            | "slice"
    )
}

/// How loosely the operators of `node` itself bind, lowest first, and how many it has.
pub fn rank(node: Node) -> Option<(u32, usize)> {
    Some(match node.kind() {
        "conditional_expression" => (1, 2),
        "boolean_operator" if operator(node) == "or" => (2, 1),
        "boolean_operator" => (3, 1),
        "not_operator" => (4, 1),
        "comparison_operator" => (5, node.code_children().count() - 1),
        "union_type" => (6, 1),
        "binary_operator" => (binary_rank(operator(node)), 1),
        "unary_operator" => (12, 1),
        "attribute" if follows_call(node) => (CHAIN_RANK, 1),
        _ => return None,
    })
}

fn binary_rank(operator: &str) -> u32 {
    match operator {
        "|" => 6,
        "^" => 7,
        "&" => 8,
        "<<" | ">>" => 9,
        "+" | "-" => 10,
        "**" => 13,
        _ => 11,
    }
}

/// Prints `node` without its comments.
pub fn bare<'a>(f: &Formatter<'a>, node: Node<'a>, lines: Lines) -> Doc {
    let is_shared = lines == Lines::Break || !is_fixable(node.kind());
    if is_shared && !f.has_trailing_comments(node) {
        return f.node_without_leading_comments(node);
    }
    f.nested(|| expression(f, node, lines).unwrap_or_else(|| f.text(node.text())))
}

fn is_fixable(kind: &str) -> bool {
    is_spine(kind) || kind == "concatenated_string"
}

/// `node` in a place where only its brackets can break.
pub fn fixed<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    operand(f, node, Lines::Fixed)
}

/// `node` without redundant parentheses.
pub fn operand<'a>(f: &Formatter<'a>, node: Node<'a>, lines: Lines) -> Doc {
    let inner = parentheses::unwrapped(f, node);
    let doc = if lines != Lines::Break && is_fixable(inner.kind()) {
        let content = bare(f, inner, lines);
        f.concat([
            f.leading_comments(inner),
            content,
            f.trailing_comments(inner),
        ])
    } else {
        lines.brackets(f, inner, f.node(inner))
    };
    parentheses::with_outer_comments(f, node, inner, doc)
}

/// An operand that has parentheses if it consists of strings on lines of their own.
fn piece<'a>(f: &Formatter<'a>, node: Node<'a>, lines: Lines) -> Doc {
    let inner = parentheses::unwrapped(f, node);
    let is_open = match lines {
        Lines::Break => true,
        Lines::Within(index) => index == inner.index(),
        Lines::Fixed => false,
    };
    if is_open && inner.kind() == "concatenated_string" {
        let doc = strings::enclosed_concatenation(f, inner);
        let doc = f.concat([f.leading_comments(inner), doc, f.trailing_comments(inner)]);
        return parentheses::with_outer_comments(f, node, inner, doc);
    }
    operand(f, node, lines)
}

/// An expression as an element between brackets.
pub fn element<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    operand(f, node, Lines::Break)
}

/// The document of an expression, or `None` if `node` is something else.
// code-gauge-allow functionNcss -- one arm per kind of expression
pub fn expression<'a>(f: &Formatter<'a>, node: Node<'a>, lines: Lines) -> Option<Doc> {
    let only_child = || node.code_children().next();
    Some(match node.kind() {
        "string" => strings::string(f, node),
        "concatenated_string" => strings::concatenation(f, node, lines),
        "integer" | "float" => f.text(number(node.text())),
        "attribute" | "call" | "subscript" | "generic_type" | "member_type" => {
            chain(f, node, lines)
        }
        "list" | "set" | "tuple" | "dictionary" | "expression_list" => {
            brackets::collection(f, node)
        }
        "list_comprehension"
        | "set_comprehension"
        | "dictionary_comprehension"
        | "generator_expression" => brackets::comprehension(f, node),
        "argument_list" => brackets::arguments(f, node),
        "type_parameter" => brackets::type_parameters(f, node),
        "for_in_clause" => for_in_clause(f, node),
        "if_clause" => f.concat([f.text("if "), parentheses::optional(f, only_child()?)]),
        "parenthesized_expression" => brackets::parenthesized(f, node, only_child()?),
        "binary_operator" if operator(node) == "**" => power(f, node, lines),
        "binary_operator" | "boolean_operator" | "comparison_operator" | "union_type" => {
            operators(f, node, lines)
        }
        "conditional_expression" => conditional(f, node, lines),
        "not_operator" => f.concat([f.text("not "), operand(f, node.field("argument")?, lines)]),
        "await" => f.concat([f.text("await "), operand(f, only_child()?, lines)]),
        "unary_operator" => {
            let argument = node.field("argument")?;
            let value = operand(f, argument, lines);
            // `-x**2` reads like `(-x)**2`.
            let is_power = argument.kind() == "binary_operator";
            let [open, close] = if is_power { ["(", ")"] } else { ["", ""] };
            f.concat([f.text(operator(node)), f.text(open), value, f.text(close)])
        }
        "named_expression" => {
            let value = operand(f, node.field("value")?, lines);
            f.concat([f.node(node.field("name")?), f.text(" := "), value])
        }
        "lambda" => lambda(f, node),
        "yield" => yield_expression(f, node, lines),
        "list_splat"
        | "dictionary_splat"
        | "splat_type"
        | "list_splat_pattern"
        | "dictionary_splat_pattern" => {
            let star = node.first_child()?.kind();
            f.concat([f.text(star), operand(f, only_child()?, lines)])
        }
        "type" | "as_pattern_target" => operand(f, only_child()?, lines),
        "constrained_type" => {
            let types = node.code_children().map(|child| element(f, child));
            f.join(f.text(": "), types)
        }
        "keyword_argument" => {
            let value = parentheses::optional(f, node.field("value")?);
            f.concat([f.node(node.field("name")?), f.text("="), value])
        }
        "pair" => {
            let [key, value] = [node.field("key")?, node.field("value")?];
            f.concat([
                element(f, key),
                f.text(": "),
                parentheses::optional(f, value),
            ])
        }
        "slice" => slice(f, node),
        "as_pattern" => {
            let children: Vec<Node> = node.code_children().collect();
            let [value, target] = children[..] else {
                return None;
            };
            f.concat([operand(f, value, lines), f.text(" as "), fixed(f, target)])
        }
        _ => return None,
    })
}

pub fn operator<'a>(node: Node<'a>) -> &'a str {
    node.field("operator").map_or("", Node::kind)
}

/// Operators that bind equally, each at the start of a line if they do not fit on one.
fn operators<'a>(f: &Formatter<'a>, node: Node<'a>, lines: Lines) -> Doc {
    let rank_of = |node: Node| rank(node).map(|(rank, _)| rank);
    // The left operands nest deeply: `a + b + c` is `(a + b) + c`.
    let mut nodes = vec![node];
    let mut first = node;
    if node.kind() != "comparison_operator" {
        while let Some(left) = first.code_children().next().map(untyped) {
            if left.kind() != node.kind() || rank_of(left) != rank_of(node) {
                break;
            }
            nodes.push(left);
            first = left;
        }
    }
    let mut head = f.empty();
    let mut parts = Vec::new();
    for (index, &node) in nodes.iter().rev().enumerate() {
        let mut children = node.children().filter(|child| !child.is_extra());
        let left = children.next();
        // Values that fill a string stay on its last line if it has several.
        let mut strings = None;
        if let Some(left) = left.filter(|_| index == 0) {
            let inner = parentheses::unwrapped(f, left);
            let is_filled = inner.kind() == "concatenated_string"
                && operator(node) == "%"
                && nodes.len() == 1
                && f.comments_in(left.start()..node.end()).is_empty();
            if is_filled {
                let (doc, id) = strings::concatenation_group(f, inner, lines);
                head = doc;
                strings = Some(id);
            } else {
                head = piece(f, left, lines);
            }
        }
        for child in children {
            if child.is_named() {
                parts.push(piece(f, child, lines));
                continue;
            }
            // `is not` can have a line break.
            let words = child.text().split_whitespace();
            let spelling: Vec<&str> = words.filter(|&word| word != "\\").collect();
            parts.push(match strings {
                Some(id) if lines == Lines::Break => f.if_group_breaks(id, f.space(), f.line()),
                _ => lines.space(f),
            });
            parts.push(f.text(spelling.join(" ")));
            parts.push(f.space());
        }
        // The comments of `node` itself are for the caller to print.
        if index + 1 < nodes.len() {
            parts.push(f.trailing_comments(node));
        }
    }
    let rest = f.concat(parts);
    // Operators that bind more than those around them are further in.
    let outer = std::iter::successors(node.parent(), |node| node.parent())
        .find(|parent| parent.kind() != "type");
    let is_nested = outer.is_some_and(|outer| {
        matches!(
            outer.kind(),
            "binary_operator" | "boolean_operator" | "comparison_operator" | "not_operator"
        )
    });
    let is_indented = is_nested && lines == Lines::Break;
    lines.group(
        f,
        f.concat([head, if is_indented { f.indent(rest) } else { rest }]),
    )
}

/// The expression in a `type` node, which has no text of its own.
pub fn untyped(node: Node) -> Node {
    std::iter::successors(Some(node), |node| {
        node.code_children()
            .next()
            .filter(|_| node.kind() == "type")
    })
    .last()
    .unwrap_or(node)
}

/// `x**2` for simple operands, as PEP 8 shows the priority of operators, and `f(x) ** 2` for others.
fn power<'a>(f: &Formatter<'a>, node: Node<'a>, lines: Lines) -> Doc {
    let children = [node.field("left"), node.field("right")];
    let [Some(left), Some(right)] = children else {
        return f.text(node.text());
    };
    let is_tight = [left, right]
        .iter()
        .all(|&child| is_simple(parentheses::unwrapped(f, child), true));
    let is_commented = f.has_trailing_comments(left);
    let operator = if is_tight && !is_commented {
        f.text("**")
    } else {
        f.concat([lines.space(f), f.text("** ")])
    };
    let content = f.concat([operand(f, left, lines), operator, operand(f, right, lines)]);
    lines.group(f, content)
}

/// Whether `node` is a name or a number, possibly with a sign or, with `attributes`, periods.
pub fn is_simple(node: Node, attributes: bool) -> bool {
    let mut node = node;
    loop {
        node = match node.kind() {
            "identifier" | "integer" | "float" | "true" | "false" | "none" | "ellipsis" => {
                return true;
            }
            "attribute" if attributes => match node.field("object") {
                Some(object) => object,
                None => return false,
            },
            "unary_operator" => match node.field("argument") {
                Some(argument) if argument.kind() != "unary_operator" => argument,
                _ => return false,
            },
            _ => return false,
        }
    }
}

/// Whether `node`, an attribute, belongs to the result of a call or a subscript.
fn follows_call(node: Node) -> bool {
    node.field("object")
        .is_some_and(|object| matches!(object.kind(), "call" | "subscript"))
}

/// Attributes, calls, and subscripts of one value. A chain of method calls has a line for each
/// call if it does not fit on one.
fn chain<'a>(f: &Formatter<'a>, node: Node<'a>, lines: Lines) -> Doc {
    let mut links = Vec::new();
    let mut base = node;
    while let "attribute" | "call" | "subscript" | "generic_type" | "member_type" = base.kind() {
        let Some(value) = base.first_child() else {
            break;
        };
        links.push(base);
        // Redundant parentheses around the value hold a part of the same chain.
        let inner = parentheses::unwrapped(f, value);
        let is_commented =
            f.has_trailing_comments(value) || !f.comments_in(value.range()).is_empty();
        if inner.index() != value.index() && !is_commented {
            base = inner;
        } else {
            base = value;
        }
    }
    let mut line_ended = f.has_trailing_comments(base);
    let is_long = links.iter().filter(|&&link| follows_call(link)).count() > 1;
    let mut parts = vec![piece(f, base, lines)];
    for (index, &link) in links.iter().rev().enumerate() {
        match link.kind() {
            "attribute" | "member_type" => {
                if line_ended && !f.has_dangling_comments(link) {
                    parts.push(f.hard_line());
                }
                parts.push(period(f, link, is_long && follows_call(link), lines));
                if link
                    .first_child()
                    .is_some_and(|value| value.kind() == "integer")
                {
                    // `1.real` would be a float.
                    let period = parts.pop().unwrap_or(f.empty());
                    parts.push(f.concat([f.space(), period]));
                }
            }
            "subscript" => {
                parts.push(lines.brackets(f, link, brackets::subscript(f, link)));
            }
            _ => {
                let arguments = link.code_children().nth(1);
                parts.extend(arguments.map(|node| lines.brackets(f, node, f.node(node))));
            }
        }
        if index + 1 < links.len() {
            parts.push(f.trailing_comments(link));
        }
        line_ended = f.has_trailing_comments(link);
    }
    lines.group(f, f.concat(parts))
}

fn period<'a>(f: &Formatter<'a>, link: Node<'a>, breaks: bool, lines: Lines) -> Doc {
    let name = link
        .code_children()
        .nth(1)
        .map_or(f.empty(), |name| f.node(name));
    let name = f.concat([f.text("."), name]);
    if f.has_dangling_comments(link) {
        let comments = f.dangling_comments(link);
        return f.concat([f.hard_line(), comments, f.hard_line(), name]);
    }
    if breaks && lines == Lines::Break {
        return f.concat([f.soft_line(), name]);
    }
    name
}

fn conditional<'a>(f: &Formatter<'a>, node: Node<'a>, lines: Lines) -> Doc {
    let mut parts = Vec::new();
    let mut node = node;
    // `a if b else c if d else e` nests to the right.
    loop {
        let children: Vec<Node> = node.code_children().collect();
        let [value, condition, otherwise] = children[..] else {
            return f.text(node.text());
        };
        parts.push(piece(f, value, lines));
        parts.push(lines.space(f));
        parts.push(f.text("if "));
        parts.push(piece(f, condition, lines));
        parts.push(lines.space(f));
        parts.push(f.text("else "));
        let is_chain = otherwise.kind() == "conditional_expression"
            && !f.has_leading_comments(otherwise)
            && !f.has_trailing_comments(otherwise);
        if !is_chain {
            parts.push(piece(f, otherwise, lines));
            return lines.group(f, f.concat(parts));
        }
        node = otherwise;
    }
}

fn lambda<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let mut parts = vec![f.text("lambda")];
    if let Some(parameters) = node.field("parameters") {
        let parameters = parameters.code_children().map(|child| f.node(child));
        parts.push(f.space());
        parts.push(f.flat(f.join(f.text(", "), parameters)));
    }
    parts.push(f.text(": "));
    parts.extend(
        node.field("body")
            .map(|body| parentheses::optional(f, body)),
    );
    f.concat(parts)
}

fn yield_expression<'a>(f: &Formatter<'a>, node: Node<'a>, lines: Lines) -> Doc {
    let is_from = node.children().any(|child| child.kind() == "from");
    let keyword = f.text(if is_from { "yield from" } else { "yield" });
    let Some(value) = node.code_children().next() else {
        return keyword;
    };
    let value = match lines {
        Lines::Break => operand(f, value, lines),
        Lines::Fixed | Lines::Within(_) => value_or_tuple(f, value),
    };
    f.concat([keyword, f.space(), value])
}

/// The value of a `return` or a `yield`, whose tuple has parentheses only if it needs them.
pub fn value_or_tuple<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let inner = parentheses::unwrapped(f, node);
    match inner.kind() {
        "tuple" | "expression_list" => brackets::bare_tuple(f, inner),
        _ => parentheses::optional(f, node),
    }
}

fn for_in_clause<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let is_async = node.children().any(|child| child.kind() == "async");
    let target = node.field("left").map_or(f.empty(), |left| f.node(left));
    let values = node
        .children()
        .filter(|child| child.field_name() == Some("right"));
    let values: Vec<Node> = values.filter(|child| child.is_named()).collect();
    let has_comma = node.children().any(|child| child.kind() == ",");
    let comma = if has_comma && values.len() == 1 {
        ","
    } else {
        ""
    };
    let values = values.iter().map(|&value| parentheses::optional(f, value));
    f.concat([
        f.text(if is_async { "async for " } else { "for " }),
        target,
        f.text(" in "),
        f.join(f.text(", "), values),
        f.text(comma),
    ])
}

/// `a[1:2]`, but `a[x + 1 : y]`, because the colon binds least.
fn slice<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let is_spaced = node
        .code_children()
        .any(|child| !is_simple(parentheses::unwrapped(f, child), false));
    let mut parts = Vec::new();
    let mut colon_before = false;
    for child in node.children().filter(|child| !child.is_extra()) {
        if child.is_named() {
            if colon_before && is_spaced {
                parts.push(f.space());
            }
            parts.push(fixed(f, child));
            colon_before = false;
        } else {
            if !parts.is_empty() && !colon_before && is_spaced {
                parts.push(f.space());
            }
            parts.push(f.text(":"));
            colon_before = true;
        }
    }
    f.concat(parts)
}

/// `1.` and `.5` as `1.0` and `0.5`, whose period is easier to see.
fn with_digits_around_period(number: &str) -> String {
    let Some((whole, rest)) = number.split_once('.') else {
        return number.to_owned();
    };
    let whole = if whole.is_empty() { "0" } else { whole };
    let zero = if rest.starts_with(|c: char| c.is_ascii_digit()) {
        ""
    } else {
        "0"
    };
    format!("{whole}.{zero}{rest}")
}

/// `0xFF`, `1e5`, and `1j`: letters that name the notation are lowercase, and digits uppercase.
pub fn number(text: &str) -> Cow<'_, str> {
    let lower = text.to_ascii_lowercase();
    let normalized = match lower.strip_prefix("0x") {
        Some(digits) => format!("0x{}", digits.to_ascii_uppercase()),
        // Python 2 marks long integers.
        None if lower.starts_with("0b") || lower.starts_with("0o") => lower.replace('l', "L"),
        None => with_digits_around_period(&lower.replace('l', "L")),
    };
    if normalized == text {
        Cow::Borrowed(text)
    } else {
        Cow::Owned(normalized)
    }
}
