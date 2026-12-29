//! Statements.

use super::{
    bare, child, empty_list, has_comments, is_field, is_removable, lists, operators, optional,
    oxfmt,
};
use crate::{
    formatter::{Doc, Formatter},
    syntax::Node,
};

pub fn program<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    f.concat([statements(f, node), f.dangling_comments(node)])
}

fn statements<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    f.join_lines(node.code_children().filter(|child| !is_removable(*child)))
}

fn has_statements(node: Node) -> bool {
    node.code_children().any(|child| !is_removable(child))
}

pub fn block<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    if f.oxfmt() && !has_statements(node) && f.has_dangling_comments(node) {
        return f.concat([
            f.text("{"),
            f.indent(f.concat([f.hard_line(), f.dangling_comments(node)])),
            f.hard_line(),
            f.text("}"),
        ]);
    }
    if f.oxfmt() && !has_statements(node) && keeps_line_break(node) {
        return f.concat([f.text("{"), f.hard_line(), f.text("}")]);
    }
    if !has_statements(node) {
        return empty_list(f, node, "{", "}");
    }
    f.concat([
        f.text("{"),
        f.indent(f.concat([f.hard_line(), statements(f, node)])),
        f.hard_line(),
        f.text("}"),
    ])
}

/// Whether the braces of an empty `block` are on two lines in the `oxfmt` profile.
fn keeps_line_break(block: Node) -> bool {
    block.parent().is_some_and(|parent| match parent.kind() {
        "if_statement" | "else_clause" | "try_statement" | "finally_clause"
        | "labeled_statement" | "for_in_statement" | "with_statement" | "program"
        | "switch_case" | "switch_default" => true,
        "statement_block" => parent.parent().is_none_or(|owner| {
            !matches!(
                owner.kind(),
                "arrow_function"
                    | "function_declaration"
                    | "function_expression"
                    | "generator_function"
                    | "generator_function_declaration"
                    | "method_definition"
            )
        }),
        "catch_clause" => parent
            .parent()
            .is_some_and(|statement| child(statement, "finalizer").is_some()),
        _ => false,
    })
}

pub fn expression_statement<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    f.concat([optional(f, node.code_children().next()), f.text(";")])
}

pub fn variables<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let is_declarator = |child: &Node| child.kind() == "variable_declarator";
    let keywords = node
        .children()
        .take_while(|child| !is_declarator(child))
        .filter(|child| !child.is_extra());
    let keywords = super::join_pieces(f, keywords);
    let declarators: Vec<Node> = node.code_children().filter(is_declarator).collect();
    let has_value = declarators
        .iter()
        .any(|declarator| child(*declarator, "value").is_some());
    let separator = if has_value && !is_in_for(node) {
        f.hard_line()
    } else {
        f.line()
    };
    let Some((&first, rest)) = declarators.split_first() else {
        return super::pieces(f, node);
    };
    let rest = rest
        .iter()
        .map(|&declarator| f.concat([f.text(","), separator, f.node(declarator)]));
    let rest = f.concat(rest.collect::<Vec<_>>());
    let first = if declarators.len() > 1 && has_value {
        f.indent(f.node(first))
    } else {
        f.node(first)
    };
    f.group(f.concat([keywords, f.space(), first, f.indent(rest), f.text(";")]))
}

pub(super) fn is_in_for(node: Node) -> bool {
    node.parent()
        .is_some_and(|parent| matches!(parent.kind(), "for_statement" | "for_clause"))
}

/// The statement that `if`, a loop, or a label controls.
fn controlled<'a>(f: &Formatter<'a>, body: Option<Node<'a>>) -> Doc {
    let Some(body) = body else {
        return f.empty();
    };
    match body.kind() {
        "empty_statement" => f.node(body),
        "statement_block" => f.concat([f.space(), f.node(body)]),
        _ => f.indent(f.concat([f.line(), f.node(body)])),
    }
}

/// `node`, parentheses that belong to a statement, with their content indented if it breaks.
fn condition<'a>(f: &Formatter<'a>, node: Option<Node<'a>>) -> Doc {
    let Some(node) = node else {
        return f.empty();
    };
    let Some(content) = node
        .code_children()
        .next()
        .filter(|_| !has_comments(f, node))
    else {
        return f.node(node);
    };
    let inner = bare(f, content);
    if f.oxfmt() && oxfmt::is_negated_choice(f, content) {
        return f.concat([f.text("("), f.node(content), f.text(")")]);
    }
    // Once a condition breaks, each operand gets a line.
    let content_doc = if inner.kind() == "binary_expression"
        && !has_comments(f, content)
        && !has_comments(f, inner)
    {
        operators::operands(f, inner)
    } else {
        f.node(content)
    };
    lists::parenthesized(f, content_doc)
}

/// A chain of `else if` is printed in a loop, because generated code has long ones.
pub fn if_statement<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let mut parts = Vec::new();
    let mut current = node;
    loop {
        let consequence = child(current, "consequence");
        parts.push(f.group(f.concat([
            f.text("if "),
            condition(f, child(current, "condition")),
            controlled(f, consequence),
        ])));
        let Some(alternative) = child(current, "alternative") else {
            break;
        };
        let block = consequence.filter(|it| it.kind() == "statement_block");
        parts.push(if f.oxfmt() {
            oxfmt::before_clause(f, alternative, block.is_some())
        } else {
            let is_beside_brace = block.is_some_and(|block| !f.has_trailing_comments(block))
                && !f.has_leading_comments(alternative);
            let gap = if is_beside_brace {
                f.space()
            } else {
                f.hard_line()
            };
            f.concat([gap, f.leading_comments(alternative)])
        });
        let next = alternative
            .code_children()
            .next()
            .filter(|next| next.kind() == "if_statement" && !has_comments(f, *next));
        let Some(next) = next.filter(|_| !f.has_trailing_comments(alternative)) else {
            parts.push(f.node_without_leading_comments(alternative));
            break;
        };
        parts.push(f.text("else "));
        current = next;
    }
    f.concat(parts)
}

pub fn else_clause<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let body = node.code_children().next();
    let content = match body {
        Some(body) if body.kind() == "if_statement" => f.concat([f.space(), f.node(body)]),
        _ => controlled(f, body),
    };
    f.group(f.concat([f.text("else"), content]))
}

pub fn for_statement<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let is_in = node.kind() == "for_in_statement";
    let header = match child(node, "header") {
        Some(header) => f.node(header),
        None if is_in => for_in_clause(f, node),
        None => for_clause(f, node),
    };
    let keyword = if is_in && node.children().take(3).any(|child| child.kind() == "await") {
        "for await "
    } else {
        "for "
    };
    f.group(f.concat([f.text(keyword), header, controlled(f, child(node, "body"))]))
}

pub fn for_clause<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let part = |field: &str| child(node, field).filter(|part| part.kind() != "empty_statement");
    let (initializer, condition, increment) =
        (part("initializer"), part("condition"), part("increment"));
    if initializer.is_none() && condition.is_none() && increment.is_none() {
        return f.text("(;;)");
    }
    let is_declaration =
        initializer.is_some_and(|initializer| initializer.kind().ends_with("_declaration"));
    let content = f.concat([
        f.soft_line(),
        optional(f, initializer),
        f.text(if is_declaration { "" } else { ";" }),
        f.line(),
        optional(f, condition),
        f.text(";"),
        increment.map_or(f.empty(), |increment| {
            f.concat([f.line(), f.node(increment)])
        }),
    ]);
    f.group(f.concat([f.text("("), f.indent(content), f.soft_line(), f.text(")")]))
}

pub fn for_in_clause<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let children = node
        .children()
        .skip_while(|child| child.kind() != "(")
        .filter(|child| !child.is_extra() && !is_field(*child, "body"));
    f.group(super::join_pieces(f, children))
}

pub fn while_statement<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let keyword = node.first_child().map_or("", Node::text);
    let head = child(node, "condition").or_else(|| child(node, "object"));
    f.group(f.concat([
        f.text(keyword),
        f.space(),
        condition(f, head),
        controlled(f, child(node, "body")),
    ]))
}

pub fn do_statement<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let body = child(node, "body");
    let is_block = body.is_some_and(|body| body.kind() == "statement_block");
    f.concat([
        f.group(f.concat([f.text("do"), controlled(f, body)])),
        if is_block { f.space() } else { f.hard_line() },
        f.text("while "),
        condition(f, child(node, "condition")),
        f.text(";"),
    ])
}

pub fn switch_statement<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    f.concat([
        f.text("switch "),
        condition(f, child(node, "value")),
        f.space(),
        optional(f, child(node, "body")),
    ])
}

pub fn switch_body<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    if node.code_children().next().is_none() {
        return empty_list(f, node, "{", "}");
    }
    f.concat([
        f.text("{"),
        f.indent(f.concat([f.hard_line(), f.join_lines(node.code_children())])),
        f.hard_line(),
        f.text("}"),
    ])
}

pub fn switch_case<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let value = child(node, "value");
    let label = match value {
        Some(value) => f.concat([f.text("case "), f.node(value), f.text(":")]),
        None => f.text("default:"),
    };
    let statements: Vec<Node> = node
        .code_children()
        .filter(|child| is_field(*child, "body") && !is_removable(*child))
        .collect();
    let is_commented = f.has_dangling_comments(node);
    let label = if f.oxfmt() && is_commented && !statements.is_empty() {
        f.concat([label, f.space(), f.dangling_comments(node)])
    } else {
        label
    };
    let body = match statements[..] {
        [] if is_commented => f.indent(f.concat([f.hard_line(), f.dangling_comments(node)])),
        [] => f.empty(),
        [only]
            if only.kind() == "statement_block"
                && !f.has_leading_comments(only)
                && !value.is_some_and(|value| {
                    f.trailing(value)
                        .iter()
                        .any(|(comment, _)| !f.rules.is_block_comment(comment.text()))
                }) =>
        {
            f.concat([f.space(), f.node(only)])
        }
        _ => f.indent(f.concat([f.hard_line(), f.join_lines(statements)])),
    };
    f.concat([label, body])
}

pub fn try_statement<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let mut parts = vec![f.text("try "), optional(f, child(node, "body"))];
    for clause in ["handler", "finalizer"] {
        if let Some(clause) = child(node, clause) {
            if f.oxfmt() {
                parts.push(oxfmt::before_clause(f, clause, true));
                parts.push(f.node_without_leading_comments(clause));
                continue;
            }
            let is_apart = f.has_comment_line_before(clause);
            parts.push(if is_apart { f.hard_line() } else { f.space() });
            parts.push(f.node(clause));
        }
    }
    f.concat(parts)
}

pub fn catch_clause<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let mut parts = vec![f.text("catch ")];
    if let Some(parameter) = child(node, "parameter") {
        parts.extend([
            f.text("("),
            f.node(parameter),
            optional(f, child(node, "type")),
            f.text(") "),
        ]);
    }
    parts.push(optional(f, child(node, "body")));
    f.concat(parts)
}

/// `return` or `throw`, whose value must start on the same line.
pub fn return_statement<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let keyword = node.first_child().map_or("", Node::text);
    let Some(value) = node.code_children().next() else {
        return f.concat([f.text(keyword), f.text(";")]);
    };
    let doc = f.node(value);
    let content = bare(f, value);
    let content = if super::starts_with_comment_line(f, value)
        || f.oxfmt() && oxfmt::has_comment_line_in_chain(f, value)
    {
        f.concat([
            f.text("("),
            f.indent(f.concat([f.hard_line(), doc])),
            f.hard_line(),
            f.text(")"),
        ])
    } else if operators::is_breakable_binary(f, content)
        || f.oxfmt() && content.kind() == "binary_expression"
        || operators::uses_conditional_table(f, content)
    {
        f.group(lists::parenthesized_if_broken(f, doc))
    } else if operators::has_breakable_condition(f, content) && !f.oxfmt() {
        operators::returned_conditional(f, content, doc)
    } else {
        doc
    };
    f.concat([f.text(keyword), f.space(), content, f.text(";")])
}

pub fn labeled_statement<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let body = child(node, "body");
    let is_empty = body.is_some_and(|body| body.kind() == "empty_statement");
    f.concat([
        optional(f, child(node, "label")),
        f.text(if is_empty { ":" } else { ": " }),
        optional(f, body),
    ])
}
