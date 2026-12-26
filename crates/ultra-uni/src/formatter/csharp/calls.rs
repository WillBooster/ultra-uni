//! Calls, their arguments, chains of them, and lambda expressions.

use super::{declarations::braces, expressions, join_pieces, pieces, texts};
use crate::{
    formatter::{
        Doc, Formatter,
        layouts::{self, Argument, Chain, Link},
        nodes::{empty_list, has_comments, is_field, part, parts, starts_with_comment_line},
    },
    syntax::Node,
};

/// The width of parentheses at the start of a chain that need no lines of their own.
const SHORT_HEAD: usize = 60;

/// The width of a string after which a call never needs a line.
const SHORT_STRING: usize = 60;

/// The width of an only argument for which a call is not worth more lines.
const SHORT_ARGUMENT: usize = 25;

/// How many short arguments can stay beside a string on several lines.
const MOST_BESIDE_TEXT: usize = 2;

/// How many columns a lambda expression without braces takes at most to stay on one line where it
/// can.
const SHORT_LAMBDA: usize = 70;

/// A name of this length is not longer than an indentation.
const INDENT_WIDTH: usize = 4;

/// `a.B(c)[d]?.E()`, or a call without an object.
pub fn chain<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let mut nodes = Vec::new();
    let mut head = node;
    while let Some(object) = object(head) {
        nodes.push(head);
        head = object;
    }
    if nodes.is_empty() {
        return pieces(f, node);
    }
    nodes.reverse();
    let links = nodes.iter().map(|&link_node| {
        // `Formatter::node` adds the comments after the whole chain.
        let trailing = if link_node.index() == node.index() {
            f.empty()
        } else {
            f.trailing_comments(link_node)
        };
        link(f, link_node, trailing)
    });
    layouts::chain(
        f,
        Chain {
            head: part(f, head),
            head_is_short: is_short_head(head, &nodes),
            head_ends_line: f.forces_break(f.trailing_comments(head)),
            head_can_break: head.first_child().is_some(),
            head_is_long_string: is_long_string(head),
            links: links.collect(),
        },
    )
}

/// What `node` is a member, an element, or a call of.
pub fn object(node: Node) -> Option<Node> {
    match node.kind() {
        "invocation_expression" => {
            let function = node.field("function")?;
            if is_access(function) {
                return object(function);
            }
            // The arguments of a call without an object belong to its name.
            matches!(
                function.kind(),
                "invocation_expression" | "element_access_expression" | "postfix_unary_expression"
            )
            .then_some(function)
        }
        "member_access_expression" | "element_access_expression" => node.field("expression"),
        "conditional_access_expression" => node.field("condition"),
        "postfix_unary_expression" => {
            let operand = node.first_child()?;
            let is_chain = operand.is_named() && object(operand).is_some();
            (node.text().ends_with('!') && is_chain).then_some(operand)
        }
        _ => None,
    }
}

fn is_access(node: Node) -> bool {
    match node.kind() {
        "member_access_expression" => true,
        "conditional_access_expression" => node
            .code_children()
            .any(|part| part.kind() == "member_binding_expression"),
        _ => false,
    }
}

/// Whether the first call reads as one unit with what is before it, as in `Task.Run(a)`,
/// `"a".PadLeft(b)`, or `sb.Append(a)`.
fn is_short_head(head: Node, links: &[Node]) -> bool {
    let is_type = |name: &str| name.starts_with(|c: char| c.is_uppercase());
    let last_member = links
        .iter()
        .take_while(|link| link.kind() == "member_access_expression")
        .last();
    match last_member {
        Some(access) => access
            .field("name")
            .is_some_and(|name| is_type(name.text())),
        None => match head.kind() {
            "identifier" | "generic_name" => {
                is_type(head.text()) || head.text().len() <= INDENT_WIDTH
            }
            "this" | "base" | "predefined_type" => true,
            "string_literal" => !is_long_string(head),
            _ => false,
        },
    }
}

fn is_long_string(node: Node) -> bool {
    node.kind() == "string_literal" && node.text().len() > SHORT_STRING
}

fn link<'a>(f: &Formatter<'a>, node: Node<'a>, trailing: Doc) -> Link {
    let object = object(node).map(Node::index);
    let mut own_parts: Vec<Node> = Vec::new();
    let mut inner = f.empty();
    for part in parts(node) {
        if is_field(part, "function") && Some(part.index()) != object {
            own_parts.extend(parts(part).filter(|part| Some(part.index()) != object));
            inner = f.trailing_comments(part);
        } else if Some(part.index()) != object {
            own_parts.push(part);
        }
    }
    let is_last = |part: Node| part.kind() == "argument_list";
    let sticks = !own_parts.first().is_some_and(|first| {
        matches!(first.kind(), "." | "->")
            || first.kind() == "?"
                && own_parts
                    .get(1)
                    .is_some_and(|next| next.kind() == "member_binding_expression")
    });
    let mut comments = None;
    let mut name = Vec::new();
    for &part in own_parts.iter().filter(|part| !is_last(**part)) {
        if !part.is_named() {
            name.push(f.text(part.text()));
        } else if !sticks && f.has_comment_line_before(part) && comments.is_none() {
            comments = Some(f.leading_comments(part));
            name.push(f.node_without_leading_comments(part));
        } else {
            name.push(f.node(part));
        }
    }
    name.push(inner);
    let arguments = own_parts.last().copied().filter(|part| is_last(*part));
    if arguments.is_none() {
        name.push(trailing);
    }
    let values: Vec<Node> = arguments
        .into_iter()
        .flat_map(Node::code_children)
        .collect();
    Link {
        name: f.concat(name),
        arguments: arguments.map(|arguments| f.concat([f.node(arguments), trailing])),
        has_arguments: !values.is_empty(),
        takes_function: values
            .iter()
            .any(|argument| is_function(value_of(*argument))),
        hugs: hugs_last(f, &values) || hugged_text(f, &values).is_some(),
        sticks,
        comments,
        ends_line: f.forces_break(trailing),
    }
}

fn is_function(node: Node) -> bool {
    matches!(
        node.kind(),
        "lambda_expression" | "anonymous_method_expression"
    )
}

/// The value of an argument, without its name and `ref`.
fn value_of(argument: Node) -> Node {
    if argument.kind() != "argument" {
        return argument;
    }
    argument.code_children().last().unwrap_or(argument)
}

pub fn arguments<'a>(f: &Formatter<'a>, node: Node<'a>, [open, close]: [&'static str; 2]) -> Doc {
    let values: Vec<Node> = node.code_children().collect();
    if values.is_empty() {
        return empty_list(f, node, open, close);
    }
    let hugged = if hugs_last(f, &values) {
        Some(values.len() - 1)
    } else {
        hugged_text(f, &values)
    };
    // Behind the end of a text, the start of the next argument is hard to see.
    let has_text = values.len() > 1
        && values
            .iter()
            .enumerate()
            .any(|(index, value)| Some(index) != hugged && texts::has_multiline(*value));
    let hugged = hugged.filter(|_| !has_text);
    let arguments = values
        .iter()
        .enumerate()
        .map(|(index, &argument)| Argument {
            doc: f.node(argument),
            hugged: (Some(index) == hugged).then(|| {
                let value = value_of(argument);
                if value.kind() != "lambda_expression" {
                    return f.node(argument);
                }
                let before = parts(argument).take_while(|part| part.index() != value.index());
                let before = join_pieces(f, before);
                let lambda = lambda(f, value, true);
                if value.start() == argument.start() {
                    lambda
                } else {
                    f.concat([before, f.space(), lambda])
                }
            }),
        });
    let has_text = has_text
        || values
            .iter()
            .any(|value| texts::is_multiline(value_of(*value)));
    layouts::arguments(f, [open, close], arguments.collect(), has_text)
}

/// Whether the last argument can stay next to the parentheses of the call.
fn hugs_last<'a>(f: &Formatter<'a>, arguments: &[Node<'a>]) -> bool {
    let Some((&last, others)) = arguments.split_last() else {
        return false;
    };
    let value = value_of(last);
    if arguments
        .iter()
        .any(|argument| has_comments(f, *argument) || has_comments(f, value_of(*argument)))
        || others
            .iter()
            .any(|other| value_of(*other).kind() == value.kind())
    {
        return false;
    }
    if value.kind() != "lambda_expression" || expressions::ends_with_braces(value) {
        return expressions::ends_with_braces(value);
    }
    // A shorter one has a line of its own, instead of a line break before its result.
    let is_long = || !f.is_within(f.node(value), SHORT_LAMBDA);
    value
        .field("body")
        .is_some_and(|body| !starts_with_comment_line(f, body))
        && is_long()
}

/// The position of the only string on several lines, if the other arguments are short enough to
/// stay beside it.
fn hugged_text<'a>(f: &Formatter<'a>, values: &[Node<'a>]) -> Option<usize> {
    let mut texts = values.iter().enumerate();
    let position = texts
        .find(|(_, value)| texts::is_multiline(value_of(**value)))?
        .0;
    let is_only = !texts.any(|(_, value)| value.text().contains('\n'));
    let is_short = |value: &Node<'a>| f.is_within(f.node(*value), SHORT_ARGUMENT);
    let others = values[..position].iter().chain(&values[position + 1..]);
    let hugs = is_only
        && values.iter().all(|value| !has_comments(f, *value))
        && others.clone().count() <= MOST_BESIDE_TEXT
        && others.clone().all(is_short);
    hugs.then_some(position)
}

/// `is_hugged` tells whether the lambda is next to the closing parenthesis of a call, which then
/// has its own line if the body has.
pub fn lambda<'a>(f: &Formatter<'a>, node: Node<'a>, is_hugged: bool) -> Doc {
    let Some(body) = node.field("body") else {
        return pieces(f, node);
    };
    let head = signature(f, node);
    // Lines for the parameters would hide where the arguments of the call end.
    let head = if is_hugged { f.flat(head) } else { head };
    if body.kind() == "block" {
        return f.concat([head, braces(f, body)]);
    }
    let content = part(f, body);
    let is_inline = expressions::ends_with_braces(body)
        || body.kind() == "lambda_expression"
        // Breaking before a call that has lines in its parentheses would only move it to the right.
        || is_single_call(body) && f.forces_break(content);
    if is_inline && !starts_with_comment_line(f, body) {
        return f.concat([head, f.space(), content]);
    }
    let edge = if is_hugged { f.soft_line() } else { f.empty() };
    let below = f.indent(f.concat([f.line(), content]));
    f.concat([head, f.group(f.concat([below, edge]))])
}

/// `static async (x) =>`
fn signature<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let (parameters, before): (Vec<Node>, Vec<Node>) = parts(node)
        .take_while(|part| !is_field(*part, "body"))
        .partition(|part| is_field(*part, "parameters") || part.kind() == "=>");
    // The grammar has no node for the opening parenthesis of `(x, out y) =>`.
    let lacks_parenthesis = parameters.iter().any(|part| part.kind() == ")");
    f.concat([
        join_pieces(f, before.iter().copied()),
        if before.is_empty() {
            f.empty()
        } else {
            f.space()
        },
        f.text(if lacks_parenthesis { "(" } else { "" }),
        join_pieces(f, parameters),
    ])
}

/// `delegate (int x) { … }`
pub fn anonymous_method<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let head = join_pieces(f, parts(node).take_while(|part| part.kind() != "block"));
    let body = node.code_children().find(|part| part.kind() == "block");
    let body = body.map_or(f.empty(), |body| braces(f, body));
    f.concat([head, body])
}

fn is_single_call(node: Node) -> bool {
    calls_in(node) == 1
}

/// Whether `node` has several calls in a row.
pub fn is_chain(node: Node) -> bool {
    calls_in(node) > 1
}

fn calls_in(node: Node) -> usize {
    std::iter::successors(Some(node), |link| object(*link))
        .filter(|link| link.kind() == "invocation_expression")
        .count()
}

/// Whether the parentheses of the calls in `node` hold too little to break there.
pub fn is_poorly_breakable<'a>(f: &Formatter<'a>, node: Node<'a>) -> bool {
    let mut current = Some(node);
    let mut calls = 0;
    while let Some(link) = current {
        if let Some(arguments) = link.field("arguments") {
            let mut values = arguments.code_children();
            let is_plain = match (values.next(), values.next()) {
                (None, _) => true,
                (Some(value), None) => {
                    !expressions::ends_with_braces(value_of(value))
                        && f.is_within(f.node(value), SHORT_ARGUMENT)
                }
                _ => false,
            };
            calls += 1;
            if !is_plain || has_comments(f, arguments) {
                return false;
            }
        }
        // Parentheses at the start are a good place for the line breaks of what they hold.
        if link.kind() == "parenthesized_expression" && !f.is_within(f.node(link), SHORT_HEAD) {
            return false;
        }
        current = object(link);
    }
    calls <= 2
}
