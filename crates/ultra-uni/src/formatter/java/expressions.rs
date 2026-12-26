//! Operators, assignments, and arrays.

use super::{calls, child, has_comments, optional, pieces, starts_with_comment_line, texts};
use crate::{
    formatter::{
        Doc, Formatter, LINE_WIDTH,
        layouts::{self, List, TextPart, ValueLayout},
    },
    syntax::Node,
};

/// How many rows of a table have a line each. The rows of a longer one fill the lines.
const MAX_ROWS: usize = 32;

/// The width of the values that fill the lines of an array instead of having a line each.
const SHORT_VALUE: usize = 16;

/// `node`, if it is one of the expressions that need more than spaces between their parts.
pub fn print<'a>(f: &Formatter<'a>, node: Node<'a>) -> Option<Doc> {
    Some(match node.kind() {
        "catch_type" => alternatives(f, node),
        "method_invocation" | "field_access" | "array_access" => calls::chain(f, node),
        "argument_list" => calls::arguments(f, node),
        "lambda_expression" => calls::lambda(f, node, false),
        "assignment_expression" => assignment(f, node),
        "binary_expression" => binary(f, node),
        "ternary_expression" => conditional(f, node),
        "parenthesized_expression" => parenthesized(f, node),
        "unary_expression" => unary(f, node),
        "array_initializer" | "element_value_array_initializer" => array(f, node),
        "string_literal" => texts::string(f, node),
        _ => return None,
    })
}

pub fn unary<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let (Some(operator), Some(operand)) = (node.field("operator"), child(node, "operand")) else {
        return pieces(f, node);
    };
    // `- -a` is not `--a`.
    let is_doubled = operand.text().starts_with(operator.text());
    let space = if is_doubled && operator.kind() != "!" && operator.kind() != "~" {
        f.space()
    } else {
        f.empty()
    };
    f.concat([f.text(operator.text()), space, f.node(operand)])
}

pub fn parenthesized<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let value = optional(f, node.code_children().next());
    f.group(layouts::bracketed(f, f.text("("), value, f.text(")")))
}

// code-gauge-allow functionNcss -- one pass over the operands
pub fn binary<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let level = precedence(node);
    let mut operations = vec![node];
    let mut first = child(node, "left");
    while let Some(left) = first
        && left.kind() == "binary_expression"
        && precedence(left) == level
        && !has_comments(f, left)
    {
        operations.push(left);
        first = child(left, "left");
    }
    operations.reverse();
    let is_text = operator(node) == "+"
        && first
            .into_iter()
            .chain(operations.iter().filter_map(|it| child(*it, "right")))
            .any(is_string);
    let mut previous = first;
    let operands = operations.into_iter().map(|operation| {
        let right = child(operation, "right");
        let starts_line = previous.is_some_and(|previous| {
            is_string(previous)
                && (previous.text().ends_with("\\n\"") || right.is_some_and(is_string))
                || f.forces_break(f.trailing_comments(previous))
        });
        let follows_lines = previous.is_some_and(super::texts::is_text_block);
        previous = right;
        let mark = f.text(operator(operation));
        match right {
            // The operator after the comment, so that the comment is not between it and its operand.
            Some(right) if f.has_comment_line_before(right) => TextPart {
                operator: f.concat([f.leading_comments(right), mark]),
                operand: f.node_without_leading_comments(right),
                starts_line: true,
                follows_lines: false,
            },
            _ => TextPart {
                operator: mark,
                operand: optional(f, right),
                starts_line,
                follows_lines,
            },
        }
    });
    let operands: Vec<TextPart> = operands.collect();
    let first = optional(f, first);
    let doc = if is_text {
        layouts::text_operands(f, first, operands)
    } else {
        let operands = operands
            .into_iter()
            .map(|part| (part.operator, part.operand));
        layouts::operands(f, first, operands)
    };
    f.group(if is_indented(node) {
        doc
    } else {
        f.indent(doc)
    })
}

fn is_string(node: Node) -> bool {
    node.kind() == "string_literal"
}

fn operator<'a>(node: Node<'a>) -> &'a str {
    node.field("operator").map_or("", Node::kind)
}

/// Operators of the same level read as a list. Comparisons do not chain.
fn precedence(node: Node) -> u32 {
    match operator(node) {
        "||" => 1,
        "&&" => 2,
        "|" => 3,
        "^" => 4,
        "&" => 5,
        "+" | "-" => 6,
        "*" | "/" | "%" => 7,
        _ => node.start() as u32 + 8,
    }
}

/// Whether the lines of an expression after the first one need no indentation, because it starts
/// a line that only it is on.
fn is_indented(node: Node) -> bool {
    let Some(parent) = node.parent() else {
        return false;
    };
    match parent.kind() {
        "parenthesized_expression"
        | "variable_declarator"
        | "resource"
        | "assignment_expression"
        | "element_value_pair"
        | "lambda_expression"
        | "switch_rule" => true,
        "expression_statement" => parent
            .parent()
            .is_some_and(|owner| owner.kind() == "switch_rule"),
        "argument_list" | "annotation_argument_list" => parent.code_children().nth(1).is_none(),
        _ => false,
    }
}

pub fn conditional<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let mut cases = Vec::new();
    let mut last = node;
    // A text block hides that its line ends, but after calls on one, the next case is hard to see.
    let mut hides_case = false;
    while last.kind() == node.kind() && (last.index() == node.index() || !has_comments(f, last)) {
        cases.push((
            optional(f, child(last, "condition")),
            optional(f, child(last, "consequence")),
        ));
        hides_case |= child(last, "consequence").is_some_and(|result| {
            !texts::is_text_block(result) && texts::starts_with_text_block(result)
        });
        let Some(alternative) = child(last, "alternative") else {
            return pieces(f, node);
        };
        last = alternative;
    }
    let content = layouts::conditional(f, cases, f.node(last), is_indented(node));
    if hides_case {
        f.broken_group(content)
    } else {
        f.group(content)
    }
}

/// `A | B` in a `catch`.
pub fn alternatives<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let mut types = node.code_children().map(|part| f.node(part));
    let first = types.next().unwrap_or(f.empty());
    let rest: Vec<_> = types.map(|part| (f.text("|"), part)).collect();
    f.group(layouts::operands(f, first, rest))
}

pub fn assignment<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let (Some(left), Some(operator), Some(right)) = (
        child(node, "left"),
        node.field("operator"),
        child(node, "right"),
    ) else {
        return pieces(f, node);
    };
    let left = f.concat([f.node(left), f.space(), f.text(operator.text())]);
    f.group(assign(f, left, right))
}

/// `left`, which ends with an operator, and `value`.
pub fn assign<'a>(f: &Formatter<'a>, left: Doc, value: Node<'a>) -> Doc {
    layouts::assign(f, left, f.node(value), value_layout(f, value))
}

pub fn value_layout<'a>(f: &Formatter<'a>, value: Node<'a>) -> ValueLayout {
    if starts_with_comment_line(f, value) {
        return ValueLayout::Separate;
    }
    let mut core = value;
    while matches!(core.kind(), "cast_expression" | "unary_expression")
        && let Some(inner) = child(core, "value").or_else(|| child(core, "operand"))
    {
        core = inner;
    }
    if calls::ends_with_braces(core) && core.kind() != "object_creation_expression" {
        return ValueLayout::Inline;
    }
    match core.kind() {
        _ if texts::starts_with_text_block(core) => ValueLayout::Inline,
        // A text that is as long as a line does not fit on the next one either.
        "string_literal" if core.text().len() > LINE_WIDTH - 4 => ValueLayout::Inline,
        "assignment_expression" | "lambda_expression" => ValueLayout::Inline,
        "ternary_expression" => {
            let is_simple = child(core, "condition")
                .is_some_and(|it| it.kind() != "binary_expression")
                && child(core, "alternative").is_some_and(|it| it.kind() != "ternary_expression");
            if is_simple {
                ValueLayout::Fluid
            } else {
                ValueLayout::Below
            }
        }
        "method_invocation" | "field_access" | "object_creation_expression"
            if calls::is_poorly_breakable(f, core) && !calls::ends_with_braces(core) =>
        {
            ValueLayout::Below
        }
        "method_invocation"
        | "field_access"
        | "object_creation_expression"
        | "parenthesized_expression"
        | "array_creation_expression" => ValueLayout::Fluid,
        _ => ValueLayout::Below,
    }
}

/// Whether `node` is a name or a literal.
pub fn is_atom(node: Node) -> bool {
    match node.kind() {
        "identifier" | "this" | "true" | "false" | "null_literal" | "character_literal"
        | "string_literal" => true,
        "unary_expression" => child(node, "operand").is_some_and(is_atom),
        "field_access" => child(node, "object").is_some_and(is_atom),
        kind => kind.ends_with("_integer_literal") || kind.ends_with("_point_literal"),
    }
}

pub fn array<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let values: Vec<Node> = node.code_children().collect();
    if values.is_empty() {
        return super::empty_list(f, node, "{", "}");
    }
    let are_short = values
        .iter()
        .all(|value| !has_comments(f, *value) && is_short(*value));
    let is_table = values.iter().all(|value| value.kind() == node.kind());
    if are_short && (!is_table || values.len() > MAX_ROWS) {
        return cells(f, node, &values);
    }
    layouts::list(
        f,
        List {
            open: "{",
            close: "}",
            edge: f.soft_line(),
            items: values.iter().map(|value| f.node(*value)).collect(),
            trailing_comma: true,
            // The rows of a table are easier to read below each other.
            is_broken: texts::separates(&values)
                || is_table
                    && values.len() > 1
                    && values
                        .iter()
                        .all(|row| row.code_children().next().is_some()),
        },
    )
}

/// Whether `value` takes little room, so that a line of its own would waste space.
fn is_short(value: Node) -> bool {
    value.text().len() <= SHORT_VALUE
        && (is_atom(value) && value.kind() != "string_literal"
            || value.kind() == "array_initializer" && value.code_children().all(is_atom))
}

fn cells<'a>(f: &Formatter<'a>, node: Node<'a>, values: &[Node<'a>]) -> Doc {
    let mut line_end = node.start();
    let cells = values.iter().map(|value| {
        let starts_line = f.source()[line_end..value.start()].contains('\n');
        line_end = value.end();
        (f.node(*value), starts_line)
    });
    let content = layouts::cells(f, &cells.collect::<Vec<_>>(), LINE_WIDTH / 5 * 4);
    f.group(f.concat([layouts::bracketed(
        f,
        f.text("{"),
        f.concat([content, f.if_break(f.text(","), f.empty())]),
        f.text("}"),
    )]))
}
