//! Calls, their arguments, chains of them, and lambda expressions.

use super::{child, has_comments, parts, pieces, starts_with_comment_line, texts};
use crate::{
    formatter::{
        Doc, Formatter,
        layouts::{self, ChainLayout, Link},
        nodes::ChainRules,
    },
    syntax::Node,
};

const MAX_ARGUMENT_WIDTH_BESIDE_TEXT: usize = 25;
const MAX_ARGUMENTS_BESIDE_TEXT: usize = 2;

/// How many columns a lambda expression without braces takes at most to stay on one line where it
/// can.
const SHORT_LAMBDA: usize = 70;

const CHAIN: ChainRules = ChainRules {
    call_kind: "method_invocation",
    object,
    is_function: |value| matches!(value.kind(), "lambda_expression" | "method_reference"),
};

pub fn chain<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    CHAIN
        .print(f, node, link)
        .unwrap_or_else(|| pieces(f, node))
}

/// What `node` is a member, an element, or a call of.
pub fn object(node: Node) -> Option<Node> {
    match node.kind() {
        "method_invocation" | "field_access" => child(node, "object"),
        "array_access" => child(node, "array"),
        _ => None,
    }
}

fn link<'a>(f: &Formatter<'a>, node: Node<'a>, trailing: Doc) -> Link {
    let object = object(node).map(Node::index);
    let sticks = node.kind() == "array_access";
    let mut comments = None;
    let mut docs = Vec::new();
    for part in parts(node).filter(|part| Some(part.index()) != object) {
        if !part.is_named() {
            docs.push(f.text(part.text()));
        } else if !sticks
            && part.kind() != "argument_list"
            && f.has_comment_line_before(part)
            && comments.is_none()
        {
            comments = Some(f.leading_comments(part));
            docs.push(f.node_without_leading_comments(part));
        } else {
            docs.push(f.node(part));
        }
    }
    docs.push(trailing);
    Link {
        doc: f.concat(docs),
        is_call: CHAIN.is_call(node),
        sticks,
        comments,
        ends_line: f.forces_break(trailing),
    }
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
    let docs: Vec<Doc> = values.iter().map(|&value| f.node(value)).collect();
    let alternative = hugged.map(|index| {
        let value = values[index];
        let doc = if value.kind() == "lambda_expression" {
            lambda(f, value, true)
        } else {
            docs[index]
        };
        (index, doc)
    });
    layouts::arguments(f, ["(", ")"], docs, alternative)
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
    if values.len() > MAX_ARGUMENTS_BESIDE_TEXT + 1
        || values.iter().any(|value| has_comments(f, *value))
    {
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
        .all(|value| f.is_within(f.node(*value), MAX_ARGUMENT_WIDTH_BESIDE_TEXT))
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
        || f.forces_break(content) && wraps_arguments(body);
    if is_inline && !starts_with_comment_line(f, body) {
        let prefix = f.concat([head, f.space()]);
        if body.kind() == "block" {
            return f.prepend(prefix, content);
        }
        return f.concat_with_head([prefix, content], Some(head));
    }
    let edge = if is_hugged { f.soft_line() } else { f.empty() };
    let below = f.indent(f.concat([f.line(), content]));
    f.concat_with_head([head, f.group(f.concat([below, edge]))], Some(head))
}

fn wraps_arguments(body: Node) -> bool {
    body.kind() == "object_creation_expression"
        || CHAIN.layout(std::iter::successors(Some(body), |link| object(*link)))
            == ChainLayout::Single
}
