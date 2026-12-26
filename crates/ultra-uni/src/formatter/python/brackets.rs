//! Everything between brackets.

use super::{expressions, parentheses};
use crate::{
    formatter::{Doc, Formatter, GroupId, json},
    syntax::Node,
};

/// The elements of a list, a set, a tuple, or a dictionary, each on its own line if they do not
/// fit on one.
pub fn collection<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let brackets = match node.kind() {
        "list" | "list_pattern" => ["[", "]"],
        "set" | "dictionary" | "dict_pattern" => ["{", "}"],
        _ => ["(", ")"],
    };
    let elements: Vec<Node> = node.code_children().collect();
    if let [element] = elements[..]
        && matches!(node.kind(), "tuple" | "expression_list")
    {
        let content = f.concat([expressions::element(f, element), f.text(",")]);
        return enclosed(f, node, brackets, content);
    }
    if elements.is_empty() {
        return enclosed(f, node, brackets, f.empty());
    }
    if let Some(numbers) = numbers(f, &elements) {
        let content = f.concat([
            json::numbers(f, &numbers),
            f.if_break(f.text(","), f.empty()),
        ]);
        return enclosed(f, node, brackets, content);
    }
    let has_many = elements.len() > 1;
    let separated = separated(f, &elements, |element| {
        // Without parentheses, a list of strings on lines of their own hides a missing comma.
        if has_many && parentheses::unwrapped(f, element).kind() == "concatenated_string" {
            parentheses::optional_element(f, element)
        } else {
            sibling(f, element, has_many)
        }
    });
    enclosed(f, node, brackets, separated)
}

/// `elements` without redundant parentheses if all of them are numbers.
fn numbers<'a>(f: &Formatter<'a>, elements: &[Node<'a>]) -> Option<Vec<Node<'a>>> {
    let number = |&element: &Node<'a>| {
        let inner = parentheses::unwrapped(f, element);
        let value = match inner.kind() {
            "unary_operator" => expressions::without_parentheses(inner.field("argument")?),
            _ => inner,
        };
        let is_commented =
            parentheses::outer(element, inner).any(|node| parentheses::has_comments(f, node));
        (matches!(value.kind(), "integer" | "float") && !is_commented).then_some(inner)
    };
    elements.iter().map(number).collect()
}

fn sibling<'a>(f: &Formatter<'a>, element: Node<'a>, has_many: bool) -> Doc {
    if has_many && parentheses::unwrapped(f, element).kind() == "conditional_expression" {
        parentheses::optional_element(f, element)
    } else {
        expressions::element(f, element)
    }
}

/// The elements with commas between them and, if they break, after them. Blank lines between them
/// stay where each has a line of its own.
pub fn separated<'a>(
    f: &Formatter<'a>,
    elements: &[Node<'a>],
    print: impl Fn(Node<'a>) -> Doc,
) -> Doc {
    let mut parts = Vec::new();
    for &element in elements {
        if !parts.is_empty() {
            parts.push(f.text(","));
            if f.blank_lines_before(element) > 0 {
                parts.push(f.soft_line());
            }
            parts.push(f.line());
        }
        parts.push(print(element));
    }
    if !elements.is_empty() && allows_last_comma(elements) {
        parts.push(f.if_break(f.text(","), f.empty()));
    }
    f.concat(parts)
}

/// Whether Python 2 accepts a comma after `elements` if they are arguments or parameters: not after
/// a last `*args` or `**kwargs`, and in a call not even after others that follow `*args`.
fn allows_last_comma(elements: &[Node]) -> bool {
    let is_splat = |node: &Node| node.kind().contains("_splat");
    let is_unpacked =
        |node: &Node| is_splat(node) || node.first_child().is_some_and(|child| is_splat(&child));
    let list = elements.last().and_then(|last| last.parent());
    match list.map_or("", Node::kind) {
        "argument_list" => !elements.iter().any(is_splat),
        "parameters" => !elements.last().is_some_and(is_unpacked),
        _ => true,
    }
}

/// `content` between brackets, on lines of its own if it does not fit.
pub fn enclosed<'a>(
    f: &Formatter<'a>,
    node: Node<'a>,
    brackets: [&'static str; 2],
    content: Doc,
) -> Doc {
    enclosed_group(f, node, brackets, content).0
}

/// The same with the group that breaks if the content is on lines of its own.
fn enclosed_group<'a>(
    f: &Formatter<'a>,
    node: Node<'a>,
    [open, close]: [&'static str; 2],
    content: Doc,
) -> (Doc, GroupId) {
    let mut parts = vec![f.text(open)];
    let mut lines = Vec::new();
    for (comment, doc) in f.dangling(node) {
        if lines.is_empty() && f.newlines_before(comment.start()) == 0 {
            parts.push(f.line_suffix(f.concat([f.text("  "), doc])));
            parts.push(f.break_parent());
        } else {
            lines.extend([f.hard_line(), doc]);
        }
    }
    if content != f.empty() {
        lines.extend([f.soft_line(), content]);
    }
    if !lines.is_empty() {
        parts.push(f.indent(f.concat(lines)));
    }
    if parts.len() > 1 {
        parts.push(f.soft_line());
    }
    parts.push(f.text(close));
    let id = f.group_id();
    (f.group_with_id(id, f.concat(parts)), id)
}

/// Arguments, parameters, and the like: on the line of the brackets, or together on the next one,
/// or each on its own.
fn list<'a>(
    f: &Formatter<'a>,
    node: Node<'a>,
    brackets: [&'static str; 2],
    elements: &[Node<'a>],
    print: impl Fn(Node<'a>) -> Doc,
) -> Doc {
    let content = match elements {
        [] => f.empty(),
        &[element] => f.group(print(element)),
        _ => f.group(separated(f, elements, print)),
    };
    enclosed(f, node, brackets, content)
}

pub fn arguments<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let elements: Vec<Node> = node.code_children().collect();
    if let [element] = elements[..]
        && let Some(doc) = hugged(f, node, element)
    {
        return f.concat([f.text("("), doc, f.text(")")]);
    }
    let has_many = elements.len() > 1;
    list(f, node, ["(", ")"], &elements, |element| {
        sibling(f, element, has_many)
    })
}

/// The only element between brackets if its own brackets can share their lines: `f([` ... `])`.
fn hugged<'a>(f: &Formatter<'a>, node: Node<'a>, element: Node<'a>) -> Option<Doc> {
    let inner = parentheses::unwrapped(f, element);
    let is_hugged = match inner.kind() {
        // A line for each element of a short tuple would hide that it is one value.
        "tuple" | "generator_expression" | "parenthesized_expression" => false,
        "string" => inner.text().contains('\n'),
        kind => parentheses::is_display(kind) && inner.code_children().next().is_some(),
    };
    let is_commented = f.has_dangling_comments(node)
        || f.has_leading_comments(inner)
        || f.has_trailing_comments(inner)
        || parentheses::outer(element, inner).any(|node| parentheses::has_comments(f, node));
    (is_hugged && !is_commented).then(|| f.node(inner))
}

/// The parameters of a function and the group that breaks with them.
pub fn parameters<'a>(f: &Formatter<'a>, node: Node<'a>) -> (Doc, GroupId) {
    let elements: Vec<Node> = node.code_children().collect();
    let content = f.group(separated(f, &elements, |element| f.node(element)));
    let content = if elements.is_empty() {
        f.empty()
    } else {
        content
    };
    enclosed_group(f, node, ["(", ")"], content)
}

pub fn type_parameters<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let elements: Vec<Node> = node.code_children().collect();
    indices(f, node, &elements)
}

/// The brackets of `node`, a subscript, and what is in them.
pub fn subscript<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let elements: Vec<Node> = node.code_children().skip(1).collect();
    if has_simple_index(node) {
        let index = elements.first().map(|&index| expressions::fixed(f, index));
        let index = index.unwrap_or(f.empty());
        let on_line = f.concat([f.text("["), index, f.text("]")]);
        let is_code = |c: &char| !c.is_whitespace() && *c != '\\';
        let width = |&index: &Node| {
            let text = expressions::without_parentheses(index).text();
            text.chars().filter(is_code).count()
        };
        if elements
            .first()
            .is_none_or(|index| width(index) < MIN_BREAKING_INDEX)
        {
            return on_line;
        }
        // Everything around it breaks first.
        let on_own_line = enclosed(f, node, ["[", "]"], index);
        return f.conditional_group([on_line, on_own_line, on_line]);
    }
    indices(f, node, &elements)
}

fn indices<'a>(f: &Formatter<'a>, node: Node<'a>, elements: &[Node<'a>]) -> Doc {
    let &[element] = elements else {
        return list(f, node, ["[", "]"], elements, |element| {
            expressions::element(f, element)
        });
    };
    if node.children().any(|child| child.kind() == ",") {
        let content = f.concat([expressions::element(f, element), f.text(",")]);
        return enclosed(f, node, ["[", "]"], content);
    }
    match hugged(f, node, element) {
        Some(doc) => f.concat([f.text("["), doc, f.text("]")]),
        None => enclosed(
            f,
            node,
            ["[", "]"],
            f.group(expressions::element(f, element)),
        ),
    }
}

/// The shortest index that gets a line of its own if nothing else makes a line fit.
const MIN_BREAKING_INDEX: usize = 12;

/// Whether the index of `node`, a subscript, is too short to be worth a line of its own.
pub fn has_simple_index(node: Node) -> bool {
    let is_part = |child: &Node| !child.is_extra() && (child.is_named() || child.kind() == ",");
    let mut indices = node.children().skip(1).filter(is_part);
    let is_short = |index: Node| {
        let index = expressions::without_parentheses(index);
        let is_on_line = |string: Node| !string.is_extra() && !string.text().contains('\n');
        expressions::is_simple(index, true)
            || index.kind() == "string" && is_on_line(index)
            || index.kind() == "concatenated_string" && index.children().all(is_on_line)
            || index.kind() == "slice"
                && index
                    .code_children()
                    .all(|part| expressions::is_simple(part, false))
                && index.children().all(|part| !part.is_extra())
    };
    let has_comment = |node: Node| {
        let mut children = node.children();
        children.any(|child| child.is_extra() && child.kind() == "comment")
    };
    let has_outer_comment = |node: Node| {
        parentheses::outer(node, expressions::without_parentheses(node)).any(has_comment)
    };
    let is_commented = has_comment(node)
        || node.children().skip(1).filter(is_part).any(|index| {
            has_outer_comment(index)
                || index.kind() == "slice" && index.code_children().any(has_outer_comment)
        });
    !is_commented && indices.next().is_some_and(is_short) && indices.next().is_none()
}

pub fn comprehension<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let brackets = match node.kind() {
        "list_comprehension" => ["[", "]"],
        "generator_expression" => ["(", ")"],
        _ => ["{", "}"],
    };
    let parts = node
        .code_children()
        .map(|child| expressions::element(f, child));
    enclosed(f, node, brackets, f.group(f.join(f.line(), parts)))
}

pub fn parenthesized<'a>(f: &Formatter<'a>, node: Node<'a>, child: Node<'a>) -> Doc {
    enclosed(f, node, ["(", ")"], f.group(expressions::element(f, child)))
}

/// A tuple without parentheses, unless it needs them.
pub fn bare_tuple<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let elements: Vec<Node> = node.code_children().collect();
    // Before Python 3.8, an unpacked element needs the parentheses.
    let is_unpacked = elements
        .iter()
        .any(|element| element.kind() == "list_splat");
    if elements.len() < 2 || is_unpacked || !f.comments_in(node.range()).is_empty() {
        return collection(f, node);
    }
    let content = separated(f, &elements, |element| expressions::element(f, element));
    f.group(parentheses::if_broken(f, content))
}
