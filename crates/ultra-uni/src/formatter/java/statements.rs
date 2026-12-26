//! Statements and the file as a list of them.

use super::{child, expressions, is_field, join_pieces, part, parts, pieces};
use crate::{
    formatter::{Doc, Formatter, layouts},
    syntax::Node,
};

/// `node`, if it is one of the statements that need more than spaces between their parts.
// code-gauge-allow functionNcss -- one arm per kind of node
pub fn print<'a>(f: &Formatter<'a>, node: Node<'a>) -> Option<Doc> {
    Some(match node.kind() {
        "program" => program(f, node),
        "block" | "constructor_body" => block(f, node),
        "if_statement" => if_statement(f, node),
        "for_statement" => for_statement(f, node),
        "while_statement"
        | "enhanced_for_statement"
        | "synchronized_statement"
        | "catch_clause" => loop_statement(f, node),
        "do_statement" => do_statement(f, node),
        "switch_block" => switch_block(f, node),
        "switch_block_statement_group" => switch_group(f, node),
        "switch_rule" => switch_rule(f, node),
        "switch_label" => switch_label(f, node),
        "try_statement" | "try_with_resources_statement" => try_statement(f, node),
        "resource_specification" => resources(f, node),
        "labeled_statement" => labeled_statement(f, node),
        "assert_statement" => assert_statement(f, node),
        _ => return None,
    })
}

pub fn program<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let nodes: Vec<Node> = parts(node).collect();
    let is_header =
        |node: Node| matches!(node.kind(), "package_declaration" | "import_declaration");
    let lines = layouts::lines(f, &nodes, |previous, next| {
        previous.kind() != next.kind() && (is_header(previous) || is_header(next))
            || super::declarations::is_definition(previous)
            || super::declarations::is_definition(next)
    });
    lines.unwrap_or_else(|| f.dangling_comments(node))
}

pub fn block<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let nodes: Vec<Node> = parts(node)
        .filter(|part| !matches!(part.kind(), "{" | "}"))
        .collect();
    let lines = layouts::lines(f, &nodes, |_, _| false);
    layouts::block(f, node, f.text("{"), lines, f.text("}"))
}

/// The statement that `node` controls, after what is before it: a block on the same line, and
/// anything else on the next one.
fn controlled<'a>(f: &Formatter<'a>, body: Option<Node<'a>>) -> Doc {
    match body {
        Some(body) if body.kind() == "block" => f.concat([f.space(), f.node(body)]),
        Some(body) if body.is_named() => f.indent(f.concat([f.hard_line(), f.node(body)])),
        Some(body) => f.text(body.text()),
        None => f.empty(),
    }
}

pub fn if_statement<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let mut docs = Vec::new();
    let mut current = node;
    let mut trailing = Vec::new();
    loop {
        let consequence = current.field("consequence");
        docs.extend([
            f.text("if "),
            super::optional(f, child(current, "condition")),
            controlled(f, consequence),
        ]);
        let Some(alternative) = current.field("alternative") else {
            break;
        };
        if f.has_dangling_comments(current) {
            docs.extend([f.hard_line(), f.dangling_comments(current), f.hard_line()]);
        } else if consequence.is_some_and(|body| body.kind() == "block") {
            docs.push(f.space());
        } else {
            docs.push(f.hard_line());
        }
        docs.push(f.text("else"));
        if alternative.kind() != "if_statement" || f.has_leading_comments(alternative) {
            docs.push(controlled(f, Some(alternative)));
            break;
        }
        docs.push(f.space());
        trailing.push(f.trailing_comments(alternative));
        current = alternative;
    }
    docs.extend(trailing.into_iter().rev());
    f.concat(docs)
}

pub fn for_statement<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let of = |field: &'static str| {
        let nodes = node
            .children()
            .filter(move |child| is_field(*child, field) && child.is_named());
        nodes.map(|child| f.node(child)).collect::<Vec<_>>()
    };
    let values = |values: Vec<Doc>| {
        let separator = f.concat([f.text(","), f.line()]);
        f.group(f.indent(f.join(separator, values)))
    };
    let (init, condition, updates) = (of("init"), of("condition"), of("update"));
    let has_declaration =
        child(node, "init").is_some_and(|init| init.kind() == "local_variable_declaration");
    let semicolon = f.text(if has_declaration { "" } else { ";" });
    let line_if = |has_more: bool| if has_more { f.line() } else { f.empty() };
    let header = f.concat([
        if has_declaration {
            f.concat(init)
        } else {
            values(init)
        },
        semicolon,
        line_if(!condition.is_empty() || !updates.is_empty()),
        f.concat(condition),
        f.text(";"),
        line_if(!updates.is_empty()),
        values(updates),
    ]);
    f.concat([
        f.text("for "),
        f.group(layouts::bracketed(f, f.text("("), header, f.text(")"))),
        controlled(f, node.field("body")),
    ])
}

/// A keyword and a header before a body.
pub fn loop_statement<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let header = parts(node).filter(|part| !is_field(*part, "body"));
    f.concat([
        header_of(f, header.collect()),
        controlled(f, node.field("body")),
    ])
}

/// `keyword (…)`, whose parentheses have lines of their own if the content does not fit.
fn header_of<'a>(f: &Formatter<'a>, parts: Vec<Node<'a>>) -> Doc {
    let position = parts.iter().position(|part| part.kind() == "(");
    let (Some(open), Some(")")) = (position, parts.last().map(|part| part.kind())) else {
        return join_pieces(f, parts);
    };
    let content = &parts[open + 1..parts.len() - 1];
    let content = match content.iter().position(|part| part.kind() == ":") {
        Some(colon) => {
            let (variable, collection) = content.split_at(colon + 1);
            let collection = join_pieces(f, collection.iter().copied());
            f.group(f.concat([
                join_pieces(f, variable.iter().copied()),
                f.indent(f.concat([f.line(), collection])),
            ]))
        }
        None => join_pieces(f, content.iter().copied()),
    };
    f.concat([
        join_pieces(f, parts[..open].iter().copied()),
        f.space(),
        f.group(layouts::bracketed(f, f.text("("), content, f.text(")"))),
    ])
}

pub fn do_statement<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let body = node.field("body");
    let condition = child(node, "condition");
    let has_comment_line = condition.is_some_and(|it| f.has_comment_line_before(it));
    let separator = if body.is_some_and(|body| body.kind() == "block") && !has_comment_line {
        f.space()
    } else {
        f.hard_line()
    };
    f.concat([
        f.text("do"),
        controlled(f, body),
        separator,
        condition.map_or(f.empty(), |it| f.leading_comments(it)),
        f.text("while "),
        condition.map_or(f.empty(), |it| f.node_without_leading_comments(it)),
        f.text(";"),
    ])
}

pub fn labeled_statement<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let mut parts = parts(node);
    let (Some(name), Some(colon), Some(statement)) = (parts.next(), parts.next(), parts.next())
    else {
        return pieces(f, node);
    };
    f.concat([
        part(f, name),
        part(f, colon),
        f.hard_line(),
        part(f, statement),
    ])
}

pub fn assert_statement<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let mut values = node.code_children();
    let condition = super::optional(f, values.next());
    let message = values.map(|message| {
        // The colon after the comment, so that the comment does not hide what the line is.
        let comments = f.leading_comments(message);
        let message = f.node_without_leading_comments(message);
        f.indent(f.concat([f.line(), comments, f.text(": "), message]))
    });
    let message = f.concat(message.collect::<Vec<_>>());
    f.group(f.concat([f.text("assert "), condition, message, f.text(";")]))
}

pub fn try_statement<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let mut docs = Vec::new();
    for part in parts(node) {
        if !docs.is_empty() {
            docs.push(if f.has_comment_line_before(part) {
                f.hard_line()
            } else {
                f.space()
            });
        }
        docs.push(super::part(f, part));
    }
    f.concat(docs)
}

pub fn resources<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let resources: Vec<Doc> = node.code_children().map(|part| f.node(part)).collect();
    let end = if resources.len() > 1 {
        f.if_break(f.text(";"), f.empty())
    } else {
        f.empty()
    };
    let separator = f.concat([f.text(";"), f.line()]);
    let content = f.concat([f.join(separator, resources), end]);
    f.group(layouts::bracketed(f, f.text("("), content, f.text(")")))
}

pub fn switch_block<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let nodes: Vec<Node> = node.code_children().collect();
    let lines = layouts::lines(f, &nodes, |_, _| false);
    layouts::block(f, node, f.text("{"), lines, f.text("}"))
}

/// Labels such as `case 1:` and the statements after them.
pub fn switch_group<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let is_label = |part: &Node| part.kind() == "switch_label";
    let labels = node
        .code_children()
        .filter(is_label)
        .map(|label| f.concat([f.node(label), f.text(":")]));
    let labels = f.join(f.hard_line(), labels.collect::<Vec<_>>());
    let statements: Vec<Node> = parts(node)
        .filter(|part| !is_label(part) && part.kind() != ":")
        .collect();
    let comments = f
        .has_dangling_comments(node)
        .then(|| f.dangling_comments(node));
    if let [block] = statements[..]
        && block.kind() == "block"
        && comments.is_none()
        && !f.has_comment_line_before(block)
    {
        return f.concat([labels, f.space(), f.node(block)]);
    }
    let lines = comments
        .into_iter()
        .chain(layouts::lines(f, &statements, |_, _| false))
        .map(|line| f.concat([f.hard_line(), line]));
    f.concat([labels, f.indent(f.concat(lines.collect::<Vec<_>>()))])
}

pub fn switch_rule<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let mut children = node.code_children();
    let (Some(label), Some(body)) = (children.next(), children.next()) else {
        return pieces(f, node);
    };
    let left = f.concat([f.node(label), f.text(" ->")]);
    if f.has_comment_line_before(body) {
        return f.concat([left, f.indent(f.concat([f.hard_line(), f.node(body)]))]);
    }
    let value = body
        .code_children()
        .next()
        .filter(|_| body.kind() == "expression_statement");
    match value {
        Some(value) => {
            let layout = expressions::value_layout(f, value);
            f.group(layouts::assign(f, left, f.node(body), layout))
        }
        None => f.concat([left, f.space(), f.node(body)]),
    }
}

pub fn switch_label<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let mut parts_after = parts(node).skip(1);
    let mut docs = Vec::new();
    for value in parts_after.by_ref() {
        docs.push(match value.kind() {
            "," => f.concat([f.text(","), f.line()]),
            "guard" => f.concat([f.line(), f.node(value)]),
            _ => part(f, value),
        });
    }
    if docs.is_empty() {
        return f.text("default");
    }
    f.group(f.concat([f.text("case "), f.indent(f.concat(docs))]))
}
