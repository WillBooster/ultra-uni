//! Statements.

use super::{
    declarations::{self, block, braces},
    expressions, join_pieces, pieces,
};
use crate::{
    formatter::{
        Doc, Formatter,
        layouts::{self},
        nodes::{has_comments, is_field, part, parts},
    },
    syntax::Node,
};

/// `node`, if it is one of the statements that need more than spaces between their parts.
pub fn print<'a>(f: &Formatter<'a>, node: Node<'a>) -> Option<Doc> {
    Some(match node.kind() {
        "block" => statements(f, node),
        "if_statement" => if_statement(f, node),
        "for_statement" => for_statement(f, node),
        "do_statement" => do_statement(f, node),
        "foreach_statement"
        | "while_statement"
        | "lock_statement"
        | "fixed_statement"
        | "using_statement"
        | "checked_statement"
        | "unsafe_statement"
        | "catch_clause"
        | "finally_clause" => with_body(f, node),
        "try_statement" => try_statement(f, node),
        "labeled_statement" => labeled_statement(f, node),
        "switch_statement" => with_body(f, node),
        "switch_body" => switch_body(f, node),
        "switch_section" => switch_section(f, node),
        _ => return None,
    })
}

fn statements<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let is_brace = |part: &Node| matches!(part.kind(), "{" | "}");
    let nodes: Vec<Node> = parts(node).filter(|part| !is_brace(part)).collect();
    block(f, node, lines(f, &nodes))
}

fn lines<'a>(f: &Formatter<'a>, nodes: &[Node<'a>]) -> Option<Doc> {
    layouts::lines(f, nodes, |previous, next| {
        declarations::is_definition(previous) || declarations::is_definition(next)
    })
}

/// The statement that `owner` controls, after what is before it.
fn controlled<'a>(f: &Formatter<'a>, owner: Node<'a>, body: Node<'a>) -> Doc {
    match body.kind() {
        "block" | "switch_body" => braces(f, body),
        "empty_statement" => f.node(body),
        // Several resources before one block.
        "using_statement" | "fixed_statement" if body.kind() == owner.kind() => {
            f.concat([f.hard_line(), f.node(body)])
        }
        _ => f.indent(f.concat([f.hard_line(), f.node(body)])),
    }
}

/// A keyword and a header before a body, which is the last part.
fn with_body<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let all: Vec<Node> = parts(node).collect();
    let Some((&body, header)) = all.split_last() else {
        return pieces(f, node);
    };
    f.concat([header_of(f, header), controlled(f, node, body)])
}

/// `keyword (…)`, whose parentheses have lines of their own if the content does not fit.
fn header_of<'a>(f: &Formatter<'a>, nodes: &[Node<'a>]) -> Doc {
    let is_open = |part: &Node| part.kind() == "(";
    let is_close = |part: &Node| part.kind() == ")";
    let (Some(open), Some(close)) = (
        nodes.iter().position(is_open),
        nodes.iter().rposition(is_close),
    ) else {
        return join_pieces(f, nodes.iter().copied());
    };
    let content = join_pieces(f, nodes[open + 1..close].iter().copied());
    f.concat([
        join_pieces(f, nodes[..open].iter().copied()),
        f.space(),
        f.group(layouts::bracketed(f, f.text("("), content, f.text(")"))),
    ])
}

fn if_statement<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let mut docs = Vec::new();
    let mut current = node;
    loop {
        let is_header = |part: &Node| !is_field(*part, "consequence");
        let header: Vec<Node> = parts(current).take_while(is_header).collect();
        docs.push(header_of(f, &header));
        if let Some(consequence) = current.field("consequence") {
            docs.push(controlled(f, current, consequence));
        }
        let Some(alternative) = current.field("alternative") else {
            break;
        };
        docs.push(f.hard_line());
        if f.has_dangling_comments(current) {
            docs.extend([f.dangling_comments(current), f.hard_line()]);
        }
        docs.push(f.text("else"));
        if alternative.kind() != "if_statement" || has_comments(f, alternative) {
            docs.push(controlled(f, current, alternative));
            break;
        }
        docs.push(f.space());
        current = alternative;
    }
    f.concat(docs)
}

fn for_statement<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let mut nodes = parts(node).skip(2);
    let mut clauses = vec![Vec::new()];
    for part in nodes.by_ref() {
        match part.kind() {
            ")" if !is_field(part, "condition") => break,
            ";" => clauses.push(Vec::new()),
            _ => clauses.last_mut().expect("there is a clause").push(part),
        }
    }
    let mut header = Vec::new();
    for (index, clause) in clauses.into_iter().enumerate() {
        if index > 0 {
            header.push(f.text(";"));
            if !clause.is_empty() {
                header.push(f.line());
            }
        }
        header.push(join_pieces(f, clause));
    }
    let header = f.concat(header);
    let body = nodes.next().map(|body| controlled(f, node, body));
    f.concat([
        f.text("for "),
        f.group(layouts::bracketed(f, f.text("("), header, f.text(")"))),
        body.unwrap_or(f.empty()),
    ])
}

fn do_statement<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let is_while = |part: &Node| part.kind() == "while";
    let body = node.field("body").map(|body| controlled(f, node, body));
    let end: Vec<Node> = parts(node).skip_while(|part| !is_while(part)).collect();
    f.concat([
        f.text("do"),
        body.unwrap_or(f.empty()),
        f.hard_line(),
        header_of(f, &end),
        f.text(";"),
    ])
}

fn try_statement<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let mut docs = Vec::new();
    for part in parts(node) {
        docs.push(match part.kind() {
            "try" => f.text("try"),
            "block" => braces(f, part),
            _ => f.concat([f.hard_line(), f.node(part)]),
        });
    }
    f.concat(docs)
}

fn labeled_statement<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let all: Vec<Node> = parts(node).collect();
    match all[..] {
        [name, _, statement] => f.concat([
            part(f, name),
            f.text(":"),
            f.hard_line(),
            f.node(statement),
        ]),
        _ => pieces(f, node),
    }
}

fn switch_body<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let nodes: Vec<Node> = node.code_children().collect();
    block(f, node, layouts::lines(f, &nodes, |_, _| false))
}

/// A label such as `case 1:` and the statements after it.
fn switch_section<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let all: Vec<Node> = parts(node).collect();
    let end = label_end(node, &all);
    let label = &all[..end.min(all.len())];
    let label = match label.split_first() {
        Some((keyword, values)) if keyword.kind() == "case" => {
            let mut docs = Vec::new();
            for value in values {
                docs.push(if value.kind() == "when_clause" {
                    f.concat([f.line(), f.node(*value)])
                } else {
                    f.node(*value)
                });
            }
            f.group(f.concat([f.text("case "), f.indent(f.concat(docs))]))
        }
        _ => f.text("default"),
    };
    let label = f.concat([label, f.text(":")]);
    let statements = &all[(end + 1).min(all.len())..];
    let comments = f
        .has_dangling_comments(node)
        .then(|| f.dangling_comments(node));
    let starts_with_block = statements.first().is_some_and(|first| {
        first.kind() == "block" && !has_comments(f, *first) && comments.is_none()
    });
    let is_jump = |part: &Node| {
        matches!(
            part.kind(),
            "break_statement" | "return_statement" | "continue_statement" | "goto_statement"
        )
    };
    if starts_with_block && statements[1..].iter().all(is_jump) && statements.len() <= 2 {
        let rest = statements[1..]
            .iter()
            .map(|part| f.indent(f.concat([f.hard_line(), f.node(*part)])));
        let rest = f.concat(rest.collect::<Vec<_>>());
        return f.concat([label, braces(f, statements[0]), rest]);
    }
    let lines = comments
        .into_iter()
        .chain(lines(f, statements))
        .map(|line| f.concat([f.hard_line(), line]));
    f.concat([label, f.indent(f.concat(lines.collect::<Vec<_>>()))])
}

/// The position of the colon after the label of `section`, which has the parts `all`.
pub fn label_end(_section: Node, all: &[Node]) -> usize {
    all.iter()
        .position(|part| part.kind() == ":")
        .unwrap_or(all.len())
}

/// `value` after `left` on the next line if a comment is before it.
pub fn arm<'a>(f: &Formatter<'a>, left: Doc, value: Node<'a>) -> Doc {
    f.group(expressions::assign(f, left, value))
}
