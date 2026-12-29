//! Where a line breaks between a name and its value.

use super::{bare, child, has_comments, is_field, operators, oxfmt, pieces};
use crate::{
    formatter::{Doc, Formatter},
    syntax::Node,
};

/// How a value follows its operator.
enum Layout {
    /// On the same line, whatever its length.
    Inline,
    /// On the next line if it does not fit on this one as a whole.
    Below,
    /// On the next line only if even its first part does not fit on this one.
    Fluid,
}

pub fn assignment_expression<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let mut targets = Vec::new();
    let mut current = node;
    // `a = b = c` is one statement about one value.
    let value = loop {
        let (Some(left), Some(right)) = (child(current, "left"), child(current, "right")) else {
            return pieces(f, node);
        };
        let operator = match super::parentheses::operator(current) {
            "" => "=",
            operator => operator,
        };
        targets.push((left, operator));
        let next = bare(f, right);
        if !matches!(
            next.kind(),
            "assignment_expression" | "augmented_assignment_expression"
        ) || has_comments(f, next)
        {
            break right;
        }
        current = next;
    };
    if f.oxfmt() && (targets.len() > 2 || targets.len() == 2 && oxfmt::is_declared(node)) {
        return oxfmt::assignment_chain(f, targets, value, oxfmt::is_declared(node));
    }
    if targets.len() > 2 {
        let mut lines = targets
            .into_iter()
            .map(|(target, operator)| f.concat([f.node(target), f.space(), f.text(operator)]));
        let first = lines.next().unwrap_or(f.empty());
        let rest = lines.chain([f.node(value)]);
        let rest = rest
            .map(|line| f.concat([f.line(), line]))
            .collect::<Vec<_>>();
        return f.group(f.concat([first, f.indent(f.concat(rest))]));
    }
    let (last, operator) = targets.pop().expect("it has a target");
    let targets = targets.into_iter().map(|(target, operator)| {
        f.concat([f.node(target), f.space(), f.text(operator), f.space()])
    });
    let left = f.concat(targets.chain([f.node(last)]).collect::<Vec<_>>());
    assign(f, node, left, f.text(format!(" {operator}")), value)
}

pub fn declarator<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let Some(value) = child(node, "value") else {
        return pieces(f, node);
    };
    let before = node
        .children()
        .take_while(|child| child.kind() != "=")
        .filter(|child| !child.is_extra());
    let left = super::join_pieces(f, before);
    assign(f, node, left, f.text(" ="), value)
}

/// `a = 1` in a pattern, a parameter list, or an enum.
pub fn default_value<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let left = child(node, "left").or_else(|| child(node, "name"));
    let right = child(node, "right").or_else(|| child(node, "value"));
    let (Some(left), Some(right)) = (left, right) else {
        return pieces(f, node);
    };
    f.concat([f.node(left), f.text(" = "), f.node(right)])
}

pub fn pair<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let (Some(key), Some(value)) = (child(node, "key"), child(node, "value")) else {
        return pieces(f, node);
    };
    if node.kind() == "pair_pattern" {
        return f.concat([f.node(key), f.text(": "), f.node(value)]);
    }
    assign(f, node, f.node(key), f.text(":"), value)
}

pub fn type_alias<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let Some(value) = child(node, "value") else {
        return pieces(f, node);
    };
    let before = node
        .children()
        .take_while(|child| child.kind() != "=")
        .filter(|child| !child.is_extra());
    let left = super::join_pieces(f, before);
    f.concat([assign(f, node, left, f.text(" ="), value), f.text(";")])
}

/// `left`, `operator`, and `right`, the parts of `owner`, the value on the same line if it can start
/// there.
fn assign<'a>(
    f: &Formatter<'a>,
    owner: Node<'a>,
    target: Doc,
    operator: Doc,
    right: Node<'a>,
) -> Doc {
    let left = || f.concat([f.group(target), operator]);
    if super::starts_with_comment_line(f, right) {
        let below = f.indent(f.concat([f.hard_line(), f.node(right)]));
        return f.group(f.concat([left(), below]));
    }
    let is_short_key = |width| owner.kind() == "pair" && f.is_within(target, width);
    if f.oxfmt() {
        let target = oxfmt::Target {
            owner,
            doc: target,
            is_short: is_short_key(4),
        };
        return oxfmt::assign(f, &target, operator, right);
    }
    let value = f.node(right);
    let left = left();
    let parts = match layout(f, right, is_short_key(3)) {
        Layout::Inline => [left, f.space(), value],
        Layout::Below => {
            let below = f.indent(f.concat([f.line(), value]));
            [left, f.group(below), f.empty()]
        }
        Layout::Fluid => {
            let id = f.group_id();
            let line = f.group_with_id(id, f.indent(f.line()));
            [left, line, f.indent_if_group_breaks(id, f.group(value))]
        }
    };
    f.group(f.concat(parts))
}

// code-gauge-allow functionNcss -- one arm per kind of value
// code-gauge-allow functionCognitiveComplexity -- one arm per kind of value
fn layout<'a>(f: &Formatter<'a>, right: Node<'a>, has_short_left: bool) -> Layout {
    let value = bare(f, right);
    // A text that is as long as a line does not fit on the next one either.
    if matches!(value.kind(), "template_string" | "string")
        && !f.is_within(f.node(value), f.rules.line_width() - 4)
    {
        return Layout::Inline;
    }
    match value.kind() {
        "binary_expression" if operators::is_breakable_binary(f, value) => return Layout::Below,
        "union_type" if !super::types::hugs_union(f, value) => return Layout::Below,
        "conditional_type" => return Layout::Below,
        "ternary_expression"
            if operators::has_breakable_condition(f, value)
                || operators::uses_conditional_table(f, value) =>
        {
            return Layout::Below;
        }
        "class" => {
            return if super::classes::is_decorated(value) {
                Layout::Below
            } else {
                Layout::Inline
            };
        }
        "template_string" | "template_literal_type" => {
            return if super::expressions::is_multiline_template(value) {
                Layout::Inline
            } else {
                Layout::Below
            };
        }
        "call_expression" => {
            let is_tagged = child(value, "arguments")
                .is_some_and(|arguments| arguments.kind() == "template_string");
            let is_require = child(value, "function")
                .is_some_and(|function| matches!(function.text(), "require" | "import"));
            if is_tagged || is_require {
                return Layout::Inline;
            }
        }
        "jsx_element" | "jsx_self_closing_element" => return Layout::Inline,
        _ => {}
    }
    let mut core = value;
    while matches!(
        core.kind(),
        "unary_expression" | "await_expression" | "non_null_expression"
    ) && let Some(inner) = core.code_children().last()
    {
        core = bare(f, inner);
    }
    if super::expressions::is_atom(core) && has_short_left {
        return Layout::Inline;
    }
    if core.kind() == "string" && core.text().contains('\n') {
        return Layout::Inline;
    }
    if core.kind() == "string"
        || core.kind() == "member_expression" && !super::calls::has_call(f, core)
        || super::calls::is_poorly_breakable(f, core)
    {
        return Layout::Below;
    }
    Layout::Fluid
}

/// A class field with everything before its value.
pub fn field<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let before = node
        .children()
        .take_while(|child| child.kind() != "=")
        .filter(|child| !child.is_extra() && !is_field(*child, "decorator"));
    let mut before: Vec<Node> = before.collect();
    if f.oxfmt() {
        before.sort_by_key(|part| part.kind() != "declare");
    }
    let left = super::join_pieces(f, before);
    match child(node, "value") {
        Some(value) => assign(f, node, left, f.text(" ="), value),
        None => left,
    }
}
