use super::{
    Doc, Formatter, Node,
    layouts::{self, ValueLayout},
    parts, pieces,
};

pub(super) fn expression<'a>(f: &Formatter<'a>, node: Node<'a>) -> Option<Doc> {
    Some(match node.kind() {
        "arguments"
        | "formal_parameters"
        | "array_creation_expression"
        | "attribute_group"
        | "list_literal"
        | "anonymous_function_use_clause" => list(f, node)?,
        "parenthesized_expression" => parentheses(f, node)?,
        kind if uses_assignment_layout(kind) => assignment(f, node)?,
        "binary_expression" => binary(f, node)?,
        "conditional_expression" => conditional(f, node)?,
        "member_call_expression"
        | "nullsafe_member_call_expression"
        | "member_access_expression"
        | "nullsafe_member_access_expression" => chain(f, node)?,
        _ => return None,
    })
}

fn list<'a>(f: &Formatter<'a>, node: Node<'a>) -> Option<Doc> {
    let mut children = parts(node);
    let first = children.next()?;
    let (prefix, open) = match first.kind() {
        "(" | "[" | "#[" => (f.empty(), first),
        _ => {
            let prefix = if first.kind() == "use" {
                f.concat([f.node(first), f.space()])
            } else {
                f.node(first)
            };
            (prefix, children.next()?)
        }
    };
    let mut body = Vec::new();
    let mut previous: Option<Node> = None;
    let close = loop {
        let child = children.next()?;
        if matches!(child.kind(), ")" | "]") {
            break child;
        }
        if previous.is_some_and(|prev| prev.kind() == ",") {
            body.push(f.line());
        }
        body.push(f.node(child));
        previous = Some(child);
    };
    if children.next().is_some() {
        return None;
    }
    let content = layouts::bracketed(f, f.node(open), f.concat(body), f.node(close));
    let list = if previous.is_some_and(|item| item.kind() == ",") {
        f.broken_group(content)
    } else {
        f.group(content)
    };
    Some(f.concat([prefix, list]))
}

fn parentheses<'a>(f: &Formatter<'a>, node: Node<'a>) -> Option<Doc> {
    let mut children = parts(node);
    let (open, content, close) = (children.next()?, children.next()?, children.next()?);
    if children.next().is_some() {
        return None;
    }
    Some(f.group(layouts::bracketed(
        f,
        f.node(open),
        f.node(content),
        f.node(close),
    )))
}

pub(super) fn uses_assignment_layout(kind: &str) -> bool {
    matches!(
        kind,
        "assignment_expression"
            | "augmented_assignment_expression"
            | "array_element_initializer"
            | "property_element"
            | "const_element"
            | "match_conditional_expression"
            | "match_default_expression"
    )
}

fn assignment<'a>(f: &Formatter<'a>, node: Node<'a>) -> Option<Doc> {
    let mut children = parts(node);
    let (left, operator, value) = (children.next()?, children.next()?, children.next()?);
    if children.next().is_some() {
        return None;
    }
    let left = f.concat([f.node(left), f.space(), f.node(operator)]);
    let layout = match value.kind() {
        "array_creation_expression"
        | "anonymous_function"
        | "match_expression"
        | "arrow_function"
        | "object_creation_expression"
        | "heredoc"
        | "nowdoc" => ValueLayout::Fluid,
        _ if f.has_leading_comments(value) => ValueLayout::Separate,
        _ => ValueLayout::PreferBelow(None),
    };
    Some(f.group(layouts::assign(f, left, f.node(value), layout)))
}

fn binary<'a>(f: &Formatter<'a>, node: Node<'a>) -> Option<Doc> {
    let mut left = node;
    let mut rest = Vec::new();
    loop {
        let mut children = parts(left);
        let (a, op, b) = (children.next()?, children.next()?, children.next()?);
        if children.next().is_some() {
            return None;
        }
        rest.push((f.node(op), f.node(b)));
        left = a;
        if left.kind() != "binary_expression"
            || f.has_trailing_comments(left)
            || f.has_leading_comments(left)
        {
            break;
        }
    }
    let tail = layouts::operands(f, f.empty(), rest.into_iter().rev());
    Some(f.group(f.concat([f.node(left), f.indent(tail)])))
}

fn conditional<'a>(f: &Formatter<'a>, node: Node<'a>) -> Option<Doc> {
    let condition = f.node(node.field("condition")?);
    let other = f.node(node.field("alternative")?);
    Some(if let Some(value) = node.field("body") {
        f.group(layouts::conditional(
            f,
            vec![(condition, f.node(value))],
            other,
            false,
        ))
    } else {
        f.group(f.concat([
            condition,
            f.indent(f.concat([f.line(), f.text("?: "), other])),
        ]))
    })
}

fn chain<'a>(f: &Formatter<'a>, node: Node<'a>) -> Option<Doc> {
    let mut receiver = node;
    let mut links = Vec::new();
    let mut calls = 0;
    while let Some(object) = receiver.field("object") {
        let is_call = receiver.kind().ends_with("_call_expression");
        calls += usize::from(is_call);
        links.push(layouts::Link {
            doc: pieces(f, receiver, parts(receiver).skip(1)),
            is_call,
            sticks: false,
            comments: None,
            ends_line: false,
        });
        receiver = object;
        if f.has_leading_comments(receiver) || f.has_trailing_comments(receiver) {
            break;
        }
    }
    if links.is_empty() {
        return None;
    }
    links.reverse();
    Some(layouts::chain(
        f,
        layouts::Chain {
            head: f.node(receiver),
            head_is_call: receiver.kind() == "function_call_expression",
            head_ends_line: false,
            layout: if calls < 2 {
                layouts::ChainLayout::Single
            } else {
                layouts::ChainLayout::Wrap
            },
            links,
        },
    ))
}
