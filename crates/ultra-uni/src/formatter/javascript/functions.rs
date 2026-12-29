//! Functions, methods, arrow functions, and their parameters.

use super::{
    Grouping, List, bare, child, expressions::is_multiline_template, has_comments, has_token,
    is_field, join_pieces, optional, oxfmt, unparenthesized,
};
use crate::{
    formatter::{Doc, Formatter},
    syntax::Node,
};

/// Where an arrow function stands.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ArrowPlace {
    Plain,
    /// It is the argument that starts on the line of its call, so its parameters must not break.
    Hugged,
}

pub fn function<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    function_with(f, node, false)
}

pub fn function_with<'a>(f: &Formatter<'a>, node: Node<'a>, is_flat: bool) -> Doc {
    let mut parts = Vec::new();
    if has_token(node, "async") {
        parts.push(f.text("async "));
    }
    parts.push(f.text("function"));
    if has_token(node, "*") {
        parts.push(f.text("*"));
    }
    parts.push(f.space());
    parts.push(optional(f, child(node, "name")));
    parts.push(signature(f, node, is_flat));
    parts.push(match child(node, "body") {
        Some(body) => f.concat([f.space(), f.node(body)]),
        None => f.text(";"),
    });
    f.concat(parts)
}

pub fn method<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let before = node
        .children()
        .take_while(|child| !is_field(*child, "parameters") && !is_field(*child, "type_parameters"))
        .filter(|child| !child.is_extra() && !is_field(*child, "decorator"));
    let mut parts = vec![
        super::classes::decorators(f, node),
        join_pieces(f, before),
        signature(f, node, false),
    ];
    if let Some(body) = child(node, "body") {
        parts.extend([f.space(), f.node(body)]);
    }
    f.concat(parts)
}

pub fn signature<'a>(f: &Formatter<'a>, node: Node<'a>, is_flat: bool) -> Doc {
    let parameters = child(node, "parameters").map_or(f.empty(), |parameters| {
        if is_flat && !has_comments(f, parameters) {
            flat_parameters(f, parameters)
        } else {
            f.node(parameters)
        }
    });
    let result = optional(f, child(node, "return_type"));
    let type_parameters = optional(f, child(node, "type_parameters"));
    let arrow = if node.kind() == "function_type" {
        f.text(" => ")
    } else {
        f.empty()
    };
    if f.oxfmt()
        && matches!(
            node.kind(),
            "function_type" | "call_signature" | "construct_signature" | "method_signature"
        )
    {
        // Lines of the type parameters break the parameters, too.
        let parameters = f.concat([type_parameters, parameters]);
        return before_result(f, node, [parameters, arrow, result]);
    }
    f.concat([
        if is_flat {
            f.flat(type_parameters)
        } else {
            type_parameters
        },
        before_result(f, node, [parameters, arrow, result]),
    ])
}

/// Whether the parameters of a function, or of the arrow functions that it returns, need several
/// lines.
pub fn has_broken_parameters<'a>(f: &Formatter<'a>, node: Node<'a>) -> bool {
    let breaks = |part: Option<Node<'a>>| part.is_some_and(|part| f.forces_break(f.node(part)));
    let is_broken = |function: Node<'a>| {
        breaks(child(function, "type_parameters"))
            || child(function, "parameters").is_some_and(|parameters| {
                let items: Vec<Node> = parameters.code_children().collect();
                !hugs_parameter(f, &items) && breaks(Some(parameters))
            })
    };
    std::iter::successors(Some(node), |function| {
        child(*function, "body")
            .map(|body| bare(f, body))
            .filter(|body| body.kind() == "arrow_function")
    })
    .any(is_broken)
}

/// Whether the lines of the result of a function break before its parameters.
fn breaks_result_first<'a>(f: &Formatter<'a>, function: Node<'a>, result: Doc) -> bool {
    if !f.oxfmt() {
        return f.forces_break(result);
    }
    let count = |field: &str| child(function, field).map_or(0, |it| it.code_children().count());
    let has_plain_type_parameters = count("type_parameters") < 2
        && child(function, "type_parameters")
            .and_then(|parameters| parameters.code_children().next())
            .is_none_or(|only| {
                child(only, "constraint").is_none() && child(only, "value").is_none()
            });
    let returns_object = result_type(function).is_some_and(|it| it.kind() == "object_type");
    has_plain_type_parameters
        && count("parameters") == 1
        && (returns_object || f.forces_break(result))
}

fn before_result<'a>(
    f: &Formatter<'a>,
    function: Node<'a>,
    [parameters, arrow, result]: [Doc; 3],
) -> Doc {
    let below = f.group(f.concat([parameters, arrow, result]));
    let beside = f.group(f.concat([f.group(parameters), arrow, result]));
    if breaks_result_first(f, function, result) {
        return beside;
    }
    let has_one_parameter = child(function, "parameters")
        .is_some_and(|parameters| parameters.code_children().count() == 1);
    if f.oxfmt() && has_one_parameter && result_type(function).is_some_and(wraps_object) {
        // Once the lines of the object break, oxfmt keeps the parameters on theirs.
        let head = f.concat([f.text(")"), arrow, result]);
        let mut in_lines = beside;
        if let Some(union) = result_type(function).filter(|it| it.kind() == "union_type") {
            in_lines = below;
            for part in union
                .code_children()
                .filter(|part| part.kind() == "object_type")
            {
                let part = f.concat([f.text("  | "), f.node(part)]);
                in_lines = f.if_fits_below(part, in_lines, beside);
            }
        }
        return f.if_fits_below(head, below, in_lines);
    }
    below
}

fn result_type(function: Node) -> Option<Node> {
    let result = child(function, "return_type")?;
    if result.kind() == "type_annotation" {
        result.code_children().next()
    } else {
        Some(result)
    }
}

/// Whether `node` is a type like `Promise<{ a: b }>` or `{ a: b }[]`.
fn wraps_object(node: Node) -> bool {
    let mut pending = vec![node];
    while let Some(value) = pending.pop() {
        match value.kind() {
            "array_type" | "readonly_type" | "union_type" => {
                for part in value.code_children() {
                    if part.kind() == "object_type" && part.code_children().next().is_some() {
                        return true;
                    }
                    pending.push(part);
                }
            }
            "generic_type" => {
                let Some(only) = single_type_argument(value) else {
                    continue;
                };
                if only.kind() == "object_type" {
                    return true;
                }
                pending.push(only);
            }
            _ => {}
        }
    }
    false
}

fn single_type_argument(node: Node) -> Option<Node> {
    let mut arguments = child(node, "type_arguments")?.code_children();
    let first = arguments.next()?;
    arguments.next().is_none().then_some(first)
}

pub fn parameters<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let parameters: Vec<Node> = node.code_children().collect();
    if hugs_parameter(f, &parameters) {
        return flat_parameters(f, node);
    }
    if f.oxfmt()
        && !parameters.is_empty()
        && node
            .parent()
            .is_some_and(|function| oxfmt::is_in_test_call(f, function))
    {
        let parameters = parameters.iter().map(|parameter| f.node(*parameter));
        let parameters = f.join(f.text(", "), parameters);
        return f.concat([f.text("("), parameters, f.text(")")]);
    }
    // Such parameters are fields of the class.
    let declares_fields = parameters.len() > 1
        && parameters.iter().any(|parameter| {
            parameter
                .code_children()
                .any(|child| child.kind() == "accessibility_modifier")
                || f.oxfmt() && oxfmt::has_modifier(*parameter)
        });
    super::list(
        f,
        &List {
            node,
            open: "(",
            close: ")",
            items: &parameters,
            separator: ",",
            edge: f.soft_line(),
            trailing_separator: !parameters.last().is_some_and(|last| is_rest(*last)),
            grouping: if declares_fields {
                Grouping::Broken
            } else {
                Grouping::Outer
            },
        },
    )
}

fn flat_parameters<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let parameters: Vec<Node> = node.code_children().collect();
    let separator = f.text(", ");
    let printed = f.join(
        separator,
        parameters.iter().map(|parameter| f.node(*parameter)),
    );
    let printed = if hugs_parameter(f, &parameters) {
        printed
    } else {
        f.flat(printed)
    };
    f.concat([f.text("("), printed, f.text(")")])
}

pub fn is_rest(parameter: Node) -> bool {
    parameter.kind() == "rest_pattern"
        || child(parameter, "pattern").is_some_and(|pattern| pattern.kind() == "rest_pattern")
}

/// Whether the only parameter is an object, whose braces can stay next to the parentheses.
fn hugs_parameter<'a>(f: &Formatter<'a>, parameters: &[Node<'a>]) -> bool {
    let [parameter] = parameters else {
        return false;
    };
    if has_comments(f, *parameter)
        || parameter
            .parent()
            .is_some_and(|list| f.has_dangling_comments(list))
    {
        return false;
    }
    if f.oxfmt() {
        return oxfmt::hugs_parameter(f, *parameter);
    }
    let pattern = child(*parameter, "pattern").unwrap_or(*parameter);
    let annotation = child(*parameter, "type").and_then(|it| it.code_children().next());
    let is_object_type = annotation.is_some_and(|it| it.kind() == "object_type");
    match pattern.kind() {
        "object_pattern" => child(*parameter, "value").is_none_or(is_empty_object),
        "assignment_pattern" => {
            child(pattern, "left").is_some_and(|left| left.kind() == "object_pattern")
                && child(pattern, "right").is_some_and(is_empty_object)
        }
        _ => is_object_type && child(*parameter, "value").is_none(),
    }
}

fn is_empty_object(node: Node) -> bool {
    node.kind() == "object" && node.code_children().next().is_none()
}

pub fn parameter<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let before = node
        .children()
        .take_while(|child| child.kind() != "=")
        .filter(|child| !child.is_extra() && !is_field(*child, "decorator"));
    let decorators = node
        .code_children()
        .filter(|child| is_field(*child, "decorator"));
    let mut parts = Vec::new();
    let mut ends_line = false;
    for decorator in decorators {
        parts.extend([f.node(decorator), f.line()]);
        ends_line |= decorator.source()[decorator.end()..]
            .trim_start_matches([' ', '\t', '\r'])
            .starts_with('\n');
    }
    if f.oxfmt() && !parts.is_empty() {
        let decorators = f.concat(parts);
        parts = vec![if ends_line {
            f.concat([f.break_parent(), f.broken_group(decorators)])
        } else {
            f.group(decorators)
        }];
        let rest = f.concat([join_pieces(f, before), default_of(f, node)]);
        parts.push(f.group(rest));
        return f.concat(parts);
    }
    parts.push(join_pieces(f, before));
    let is_hugged_alone = f.oxfmt()
        && node
            .parent()
            .is_some_and(|list| list.code_children().count() == 1)
        && oxfmt::hugs_parameter(f, node);
    if f.oxfmt() && !(is_hugged_alone && child(node, "value").is_none()) {
        // A broken value must not break the pattern before it.
        parts = vec![f.group(f.concat(parts))];
    }
    parts.push(default_of(f, node));
    let content = f.concat(parts);
    if is_hugged_alone {
        content
    } else {
        f.group(content)
    }
}

fn default_of<'a>(f: &Formatter<'a>, parameter: Node<'a>) -> Doc {
    child(parameter, "value").map_or(f.empty(), |value| f.concat([f.text(" = "), f.node(value)]))
}

/// Whether all of `parameters` are names without types.
pub fn are_names(parameters: Node) -> bool {
    parameters.code_children().all(|parameter| {
        parameter.kind() == "identifier"
            || parameter.kind() == "required_parameter"
                && parameter
                    .code_children()
                    .all(|part| part.kind() == "identifier")
    })
}

/// The name in a parameter list that only holds a name, which an arrow function can have without
/// parentheses.
pub fn bare_parameter(parameters: Node) -> Option<Node> {
    if parameters
        .parent()
        .is_none_or(|parent| parent.kind() != "arrow_function")
    {
        return None;
    }
    let mut names = parameters.code_children();
    let (first, None) = (names.next()?, names.next()) else {
        return None;
    };
    let name = if first.kind() == "required_parameter" {
        let mut parts = first.children().filter(|part| !part.is_extra());
        let (part, None) = (parts.next()?, parts.next()) else {
            return None;
        };
        part
    } else {
        first
    };
    (name.kind() == "identifier").then_some(name)
}

// code-gauge-allow functionNcss -- the parts of one layout
pub fn arrow<'a>(f: &Formatter<'a>, node: Node<'a>, place: ArrowPlace) -> Doc {
    if f.oxfmt() {
        return oxfmt::arrow(f, node, place);
    }
    let is_flat = place == ArrowPlace::Hugged;
    let mut heads = vec![arrow_head(f, node, is_flat)];
    let mut last = node;
    while let Some(body) = child(last, "body") {
        let next = bare(f, body);
        if next.kind() != "arrow_function" || has_comments(f, next) {
            break;
        }
        heads.push(arrow_head(f, next, is_flat));
        last = next;
    }
    let Some(body) = child(last, "body") else {
        return super::pieces(f, node);
    };
    let separator = f.concat([f.text(" =>"), f.line()]);
    let mut heads = heads.into_iter();
    let first = heads.next().unwrap_or(f.empty());
    let rest = heads.map(|head| f.concat([separator, head]));
    let rest = f.concat(rest.collect::<Vec<_>>());
    let head = f.group(f.concat([first, f.indent(rest), f.text(" =>")]));
    let doc = f.node(body);
    if super::starts_with_comment_line(f, body) {
        let below = f.indent(f.concat([f.hard_line(), doc]));
        return f.concat([head, below]);
    }
    if hugs_body(f, body) {
        return f.group(f.concat([head, f.space(), doc]));
    }
    let doc = if bare(f, body).kind() == "ternary_expression" {
        f.concat([
            f.if_break(f.empty(), f.text("(")),
            doc,
            f.if_break(f.empty(), f.text(")")),
        ])
    } else {
        doc
    };
    let below = f.indent(f.concat([f.line(), doc]));
    let end = if is_flat {
        f.concat([f.if_break(f.text(","), f.empty()), f.soft_line()])
    } else {
        f.empty()
    };
    let below = f.group(f.concat([below, end]));
    f.group(f.concat([head, below]))
}

/// Whether the body starts on the line of the arrow even if it does not fit there.
fn hugs_body<'a>(f: &Formatter<'a>, body: Node<'a>) -> bool {
    let body = unparenthesized(f, body);
    matches!(
        body.kind(),
        "statement_block"
            | "object"
            | "array"
            | "jsx_element"
            | "jsx_self_closing_element"
            | "sequence_expression"
    ) || body.kind() == "template_string" && is_multiline_template(body)
        || body.kind() == "call_expression"
            && child(body, "arguments")
                .is_some_and(|arguments| arguments.kind() == "template_string")
}

fn arrow_head<'a>(f: &Formatter<'a>, node: Node<'a>, is_flat: bool) -> Doc {
    let start = if has_token(node, "async") {
        f.text("async ")
    } else {
        f.empty()
    };
    let signature = match child(node, "parameter") {
        Some(parameter) if is_flat => f.concat([f.text("("), f.node(parameter), f.text(")")]),
        Some(parameter) => {
            let parameters = [parameter];
            let list = List {
                node,
                open: "(",
                close: ")",
                items: &parameters,
                separator: ",",
                edge: f.soft_line(),
                trailing_separator: true,
                grouping: Grouping::Outer,
            };
            f.group(super::list(f, &list))
        }
        None => signature(f, node, is_flat),
    };
    f.concat([start, signature])
}
