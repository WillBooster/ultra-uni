//! Calls, their arguments, chains of them, and lambda expressions.

use super::{child, has_comments, parts, pieces, starts_with_comment_line, texts};
use crate::{
    formatter::{
        Doc, Formatter,
        layouts::{self, Argument, CallArguments, Chain, Link},
    },
    syntax::Node,
};

/// The width of a string after which a call never needs a line.
const SHORT_STRING: usize = 60;

/// The width of an only argument for which a call is not worth more lines.
const SHORT_ARGUMENT: usize = 25;

/// How many short arguments can stay beside a text block.
const MOST_BESIDE_TEXT: usize = 2;

/// How many columns a lambda expression without braces takes at most to stay on one line where it
/// can.
const SHORT_LAMBDA: usize = 70;

/// A name of this length is not longer than an indentation.
const INDENT_WIDTH: usize = 4;

/// `a.b(c)[d].e()`, or a call without an object.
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
            head: f.node(head),
            head_values: if head.kind() == "method_invocation" {
                let arguments = child(head, "arguments");
                call_arguments(arguments.into_iter().flat_map(Node::code_children))
            } else {
                CallArguments::Empty
            },
            head_is_short: is_short_head(head, &nodes),
            head_ends_line: f.forces_break(f.trailing_comments(head)),
            head_can_break: head.first_child().is_some(),
            head_is_long_string: is_long_string(head),
            head_has_lines: texts::is_text_block(head),
            links: links.collect(),
        },
    )
}

/// What `node` is a member, an element, or a call of.
pub fn object(node: Node) -> Option<Node> {
    match node.kind() {
        "method_invocation" | "field_access" => child(node, "object"),
        "array_access" => child(node, "array"),
        _ => None,
    }
}

/// Whether the first call reads as one unit with what is before it, as in `Stream.of(a)`,
/// `"a".formatted(b)`, or `sb.append(a)`.
fn is_short_head(head: Node, links: &[Node]) -> bool {
    let is_type = |name: Node| name.text().starts_with(|c: char| c.is_uppercase());
    let last_field = links
        .iter()
        .take_while(|link| link.kind() == "field_access")
        .last();
    match last_field {
        Some(access) => child(*access, "field").is_some_and(is_type),
        None => match head.kind() {
            "identifier" => is_type(head) || head.text().len() <= INDENT_WIDTH,
            "this" | "super" => true,
            "string_literal" => !is_long_string(head),
            _ => false,
        },
    }
}

fn is_long_string(node: Node) -> bool {
    node.kind() == "string_literal"
        && !texts::is_text_block(node)
        && node.text().len() > SHORT_STRING
}

fn link<'a>(f: &Formatter<'a>, node: Node<'a>, trailing: Doc) -> Link {
    let object = object(node).map(Node::index);
    let is_last = |part: Node| part.kind() == "argument_list";
    let own_parts: Vec<Node> = parts(node)
        .filter(|part| Some(part.index()) != object)
        .collect();
    let sticks = node.kind() == "array_access";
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
        values: call_arguments(values.iter().copied()),
        hugs: hugs_last(f, &values) || hugged_text(f, &values).is_some(),
        sticks,
        comments,
        ends_line: f.forces_break(trailing),
    }
}

fn call_arguments<'a>(values: impl Iterator<Item = Node<'a>>) -> CallArguments {
    let mut kind = CallArguments::Empty;
    for value in values {
        if matches!(value.kind(), "lambda_expression" | "method_reference") {
            return CallArguments::WithFunction;
        }
        kind = CallArguments::Values;
    }
    kind
}

pub fn arguments<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let values: Vec<Node> = node.code_children().collect();
    if values.is_empty() {
        return super::empty_list(f, node, "(", ")");
    }
    let hugged = if hugs_last(f, &values) {
        Some(values.len() - 1)
    } else {
        hugged_text(f, &values)
    };
    let arguments = values.iter().enumerate().map(|(index, &value)| Argument {
        doc: f.node(value),
        hugged: (Some(index) == hugged).then(|| {
            if value.kind() == "lambda_expression" {
                lambda(f, value, true)
            } else {
                f.node(value)
            }
        }),
    });
    layouts::arguments(f, arguments.collect())
}

/// Whether the last argument can stay next to the parentheses of the call.
fn hugs_last<'a>(f: &Formatter<'a>, values: &[Node<'a>]) -> bool {
    let Some((&last, others)) = values.split_last() else {
        return false;
    };
    if values.iter().any(|value| has_comments(f, *value))
        || others.iter().any(|value| value.kind() == last.kind())
    {
        return false;
    }
    match last.kind() {
        "lambda_expression" => {
            // A shorter one has a line of its own, instead of a line break before its result.
            let is_long = || !f.is_within(f.node(last), SHORT_LAMBDA);
            child(last, "body").is_some_and(|body| !starts_with_comment_line(f, body)) && is_long()
        }
        _ => ends_with_braces(last),
    }
}

fn hugged_text<'a>(f: &Formatter<'a>, values: &[Node<'a>]) -> Option<usize> {
    if values.len() > MOST_BESIDE_TEXT + 1 || values.iter().any(|value| has_comments(f, *value)) {
        return None;
    }
    if let [only] = values
        && let Some(arguments) = child(*only, "arguments")
    {
        let mut inner = arguments.code_children();
        if inner.next().is_some_and(texts::starts_with_text_block) && inner.next().is_none() {
            return Some(0);
        }
    }
    let position = values
        .iter()
        .position(|value| texts::starts_with_text_block(*value))?;
    values[..position]
        .iter()
        .chain(&values[position + 1..])
        .all(|value| f.is_within(f.node(*value), SHORT_ARGUMENT))
        .then_some(position)
}

/// Whether `node` has its longest part in braces at its end, as an anonymous class does.
pub fn ends_with_braces(node: Node) -> bool {
    match node.kind() {
        "object_creation_expression" => node
            .code_children()
            .any(|child| child.kind() == "class_body"),
        "array_creation_expression" => child(node, "value").is_some(),
        "switch_expression" | "array_initializer" | "element_value_array_initializer" => true,
        "lambda_expression" => child(node, "body").is_some_and(|body| body.kind() == "block"),
        "cast_expression" => child(node, "value").is_some_and(ends_with_braces),
        _ => false,
    }
}

/// `is_hugged` tells whether the lambda is next to the closing parenthesis of a call, which then
/// has its own line if the body has.
pub fn lambda<'a>(f: &Formatter<'a>, node: Node<'a>, is_hugged: bool) -> Doc {
    let (Some(parameters), Some(body)) = (child(node, "parameters"), child(node, "body")) else {
        return pieces(f, node);
    };
    let parameters = f.node(parameters);
    // Lines for the parameters would hide where the arguments of the call end.
    let parameters = if is_hugged {
        f.flat(parameters)
    } else {
        parameters
    };
    let head = f.concat([parameters, f.text(" ->")]);
    let content = f.node(body);
    let is_inline = body.kind() == "block"
        || ends_with_braces(body)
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

fn is_single_call(node: Node) -> bool {
    let calls = std::iter::successors(Some(node), |link| object(*link))
        .filter(|link| child(*link, "arguments").is_some());
    calls.count() == 1
}

/// Whether the parentheses of the only call in `node` hold too little to break there.
pub fn is_poorly_breakable<'a>(f: &Formatter<'a>, node: Node<'a>) -> bool {
    let mut current = Some(node);
    let mut calls = 0;
    while let Some(link) = current {
        if let Some(arguments) = child(link, "arguments") {
            let mut values = arguments.code_children();
            let is_plain = match (values.next(), values.next()) {
                (None, _) => true,
                (Some(value), None) => {
                    !ends_with_braces(value) && f.is_within(f.node(value), SHORT_ARGUMENT)
                }
                _ => false,
            };
            calls += 1;
            if !is_plain || has_comments(f, arguments) {
                return false;
            }
        }
        current = object(link);
    }
    calls <= 2
}
