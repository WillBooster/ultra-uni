//! Calls, their arguments, chains of them, and lambda expressions.

use super::{declarations::braces, expressions, join_pieces, pieces, texts};
use crate::{
    formatter::{
        Doc, Formatter,
        layouts::{self, Link},
        nodes::{
            ChainRules, empty_list, has_comments, is_field, part, parts, starts_with_comment_line,
        },
    },
    syntax::Node,
};

/// The width of an only argument for which a call is not worth more lines.
const SHORT_ARGUMENT: usize = 25;

/// How many short arguments can stay beside a string on several lines.
const MOST_BESIDE_TEXT: usize = 2;

/// How many columns a lambda expression without braces takes at most to stay on one line where it
/// can.
const SHORT_LAMBDA: usize = 70;

const CHAIN: ChainRules = ChainRules {
    call_kind: "invocation_expression",
    object,
    is_function: |argument| {
        matches!(
            value_of(argument).kind(),
            "lambda_expression" | "anonymous_method_expression"
        )
    },
};

pub fn chain<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    CHAIN
        .print(f, node, link)
        .unwrap_or_else(|| pieces(f, node))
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
    let sticks = !own_parts.first().is_some_and(|first| {
        matches!(first.kind(), "." | "->")
            || first.kind() == "?"
                && own_parts
                    .get(1)
                    .is_some_and(|next| next.kind() == "member_binding_expression")
    });
    let mut comments = None;
    let mut docs = Vec::new();
    for part in own_parts {
        if part.kind() == "argument_list" {
            docs.push(inner);
            inner = f.empty();
        }
        if part.is_named()
            && !sticks
            && part.kind() != "argument_list"
            && f.has_comment_line_before(part)
            && comments.is_none()
        {
            comments = Some(f.leading_comments(part));
            docs.push(f.node_without_leading_comments(part));
        } else {
            docs.push(super::super::nodes::part(f, part));
        }
    }
    docs.extend([inner, trailing]);
    Link {
        doc: f.concat(docs),
        is_call: CHAIN.is_call(node),
        sticks,
        comments,
        ends_line: f.forces_break(trailing),
    }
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
    let docs: Vec<_> = values.iter().map(|&argument| f.node(argument)).collect();
    let alternative = hugged.map(|index| {
        let argument = values[index];
        let value = value_of(argument);
        let doc = if value.kind() == "lambda_expression" {
            let before = parts(argument).take_while(|part| part.index() != value.index());
            let lambda = lambda(f, value, true);
            if value.start() == argument.start() {
                lambda
            } else {
                f.concat([join_pieces(f, before), f.space(), lambda])
            }
        } else {
            docs[index]
        };
        (index, doc)
    });
    layouts::arguments(f, [open, close], docs, alternative)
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
