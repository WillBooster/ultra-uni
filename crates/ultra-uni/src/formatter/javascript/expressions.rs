//! Object, array, and template literals, and the types that look like them.

use super::{Grouping, List, bare, calls, child, is_field, list, lists};
use crate::{
    formatter::{Doc, Formatter, LINE_WIDTH},
    syntax::Node,
};

pub fn object<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let members: Vec<Node> = node.code_children().collect();
    let is_type = matches!(node.kind(), "object_type" | "interface_body");
    let ends_with_rest = members
        .last()
        .is_some_and(|last| last.kind() == "rest_pattern");
    let (open, close) = if node.text().starts_with("{|") {
        ("{|", "|}")
    } else {
        ("{", "}")
    };
    list(
        f,
        &List {
            node,
            open,
            close,
            items: &members,
            separator: if is_type { ";" } else { "," },
            edge: f.line(),
            trailing_separator: !ends_with_rest,
            grouping: object_grouping(f, node, &members),
        },
    )
}

/// The widest object that stays on one line: half of the line. Wider ones hide their structure.
const OBJECT_WIDTH: usize = LINE_WIDTH / 2;

/// The line breaks of the source do not matter.
fn object_grouping<'a>(f: &Formatter<'a>, node: Node<'a>, members: &[Node<'a>]) -> Grouping {
    if is_typed_pattern(node) {
        return Grouping::Outer;
    }
    match node.kind() {
        "interface_body" => Grouping::Broken,
        "object_pattern" => {
            // A nested pattern hides the names that it binds.
            let has_nested = node
                .parent()
                .is_some_and(|parent| parent.kind() == "variable_declarator")
                && members.iter().any(|member| {
                    child(*member, "value").is_some_and(|value| {
                        value.kind() == "object_pattern" && value.code_children().next().is_some()
                    })
                });
            Grouping::broken_if(has_nested)
        }
        // Objects in an array are like the rows of a table, which look alike.
        "object" if node.parent().is_some_and(|parent| parent.kind() == "array") => Grouping::Own,
        "object_type" if is_argument_or_result(node) => Grouping::Own,
        _ if stays_on_one_line(f, node) => Grouping::Own,
        _ => Grouping::Within(OBJECT_WIDTH),
    }
}

/// Whether the type `node` is a type argument or what a function returns, apart from unions.
fn is_argument_or_result(node: Node) -> bool {
    node.first_answer("is_argument_or_result", Node::parent, |node| {
        let parent = node.parent()?;
        match parent.kind() {
            "union_type" => None,
            _ if super::is_dropped(parent) => None,
            "type_arguments" => Some(true),
            _ => Some(is_field(parent, "return_type")),
        }
    })
}

/// Whether `node` is the pattern or the type of a parameter such as `{ a }: { a: A }`, which have
/// one line per member together.
fn is_typed_pattern(node: Node) -> bool {
    let parameter = match node.kind() {
        "object_pattern" => node.parent(),
        "object_type" => node.parent().and_then(|annotation| annotation.parent()),
        _ => None,
    };
    parameter
        .filter(|it| matches!(it.kind(), "required_parameter" | "optional_parameter"))
        .is_some_and(|parameter| {
            child(parameter, "pattern").is_some_and(|it| it.kind() == "object_pattern")
                && child(parameter, "type")
                    .and_then(|annotation| annotation.code_children().next())
                    .is_some_and(|it| it.kind() == "object_type")
        })
}

/// Whether `node` is in an expression of a template or in code that a comment keeps on one line.
pub fn stays_on_one_line<'a>(f: &Formatter<'a>, node: Node<'a>) -> bool {
    node.first_answer("stays_on_one_line", Node::parent, |node| {
        match node.kind() {
            "template_substitution" | "template_type" => Some(true),
            "statement_block" | "class_body" | "program" => Some(false),
            _ => super::is_covered_by_comment(f, node).then_some(true),
        }
    })
}

pub fn enum_body<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let members: Vec<Node> = node.code_children().collect();
    list(
        f,
        &List {
            node,
            open: "{",
            close: "}",
            items: &members,
            separator: ",",
            edge: f.line(),
            trailing_separator: true,
            grouping: Grouping::Broken,
        },
    )
}

// code-gauge-allow duplicateLines -- the fields of a `List`, whose values differ
pub fn array<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let elements: Vec<Node> = node.code_children().collect();
    if has_holes(node) {
        return array_with_holes(f, node);
    }
    let is_container = |element: &&Node<'a>| {
        let element = bare(f, **element);
        matches!(
            element.kind(),
            "object" | "array" | "object_type" | "tuple_type"
        ) && element.code_children().next().is_some()
    };
    let ends_with_rest = node.kind() == "array_pattern"
        && elements
            .last()
            .is_some_and(|last| last.kind() == "rest_pattern");
    if elements.len() > 1 && elements.iter().all(|element| is_number(*element)) {
        return numbers(f, &elements);
    }
    if let [element] = elements[..]
        && calls::is_held_by_comment(f, &elements)
    {
        return f.concat([f.text("["), f.node(element), f.text("]")]);
    }
    list(
        f,
        &List {
            node,
            open: "[",
            close: "]",
            items: &elements,
            separator: ",",
            edge: f.soft_line(),
            trailing_separator: !ends_with_rest,
            grouping: if elements.iter().filter(is_container).nth(1).is_some() {
                Grouping::Within(OBJECT_WIDTH)
            } else {
                Grouping::Own
            },
        },
    )
}

pub fn is_number(node: Node) -> bool {
    node.kind() == "number"
        || node.kind() == "unary_expression"
            && child(node, "argument").is_some_and(|argument| argument.kind() == "number")
}

/// As many numbers on each line as fit.
fn numbers<'a>(f: &Formatter<'a>, elements: &[Node<'a>]) -> Doc {
    let id = f.group_id();
    let mut parts = Vec::new();
    for (index, &element) in elements.iter().enumerate() {
        let is_last = index + 1 == elements.len();
        let comma = if is_last {
            f.if_group_breaks(id, f.text(","), f.empty())
        } else {
            f.text(",")
        };
        let number = f.concat([f.node(element), comma]);
        parts.push(number);
        if let Some(&next) = elements.get(index + 1) {
            parts.push(if f.blank_lines_before(next) > 0 {
                f.concat([f.hard_line(), f.hard_line()])
            } else if f.forces_break(number) || f.has_comment_line_before(next) {
                f.hard_line()
            } else {
                f.line()
            });
        }
    }
    f.group_with_id(
        id,
        lists::bracketed(f, f.text("["), f.fill(parts), f.text("]")),
    )
}

fn has_holes(node: Node) -> bool {
    let mut after_element = false;
    for child in node.children().filter(|child| !child.is_extra()) {
        if child.kind() == "," && !after_element {
            return true;
        }
        after_element = child.is_named();
    }
    false
}

/// An array such as `[, a, , b]`, whose last comma also counts.
fn array_with_holes<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let mut parts = Vec::new();
    let mut after_element = false;
    let mut needs_line = false;
    for child in node.children().filter(|child| !child.is_extra()) {
        match child.kind() {
            "[" | "]" => {}
            "," => {
                if needs_line && !after_element {
                    parts.push(f.line());
                }
                parts.push(f.text(","));
                after_element = false;
                needs_line = true;
            }
            _ => {
                if needs_line {
                    parts.push(f.line());
                }
                parts.push(f.node(child));
                after_element = true;
            }
        }
    }
    f.group(lists::bracketed(
        f,
        f.text("["),
        f.concat(parts),
        f.text("]"),
    ))
}

fn is_substitution(node: &Node) -> bool {
    matches!(node.kind(), "template_substitution" | "template_type")
}

/// Whether the text of a template, tagged or not, has a line break outside its expressions.
pub fn is_multiline_template(node: Node) -> bool {
    let template = child(node, "arguments").unwrap_or(node);
    let line_breaks = |node: Node| node.text().matches('\n').count();
    let in_expressions: usize = template
        .code_children()
        .filter(is_substitution)
        .map(line_breaks)
        .sum();
    line_breaks(template) > in_expressions
}

/// A template keeps its text as written. Its expressions add line breaks to it only if they are
/// longer than a line.
pub fn template<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let source = node.text();
    let mut parts = Vec::new();
    let mut end = node.start();
    let mut base: Option<usize> = None;
    for substitution in node.code_children().filter(is_substitution) {
        let text = &source[end - node.start()..substitution.start() - node.start()];
        parts.push(f.hugged_literal(text));
        if let Some((_, line)) = text.rsplit_once('\n') {
            let indentation = line.len() - line.trim_start_matches([' ', '\t']).len();
            base = Some(
                line[..indentation]
                    .chars()
                    .map(|c| if c == '\t' { 2 } else { 1 })
                    .sum(),
            );
        }
        let expression = f.node(substitution);
        // Code on several lines continues from the indentation of the text around it.
        parts.push(match base {
            Some(base) if !f.is_within(expression, LINE_WIDTH) => {
                f.dedent_to_root(f.align(base, expression))
            }
            _ => expression,
        });
        end = substitution.end();
    }
    parts.push(f.hugged_literal(&source[end - node.start()..]));
    f.concat(parts)
}

pub fn substitution<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let contents = node.code_children().map(|child| f.node(child));
    let contents = f.concat(contents.collect::<Vec<_>>());
    f.concat([
        f.text("${"),
        if f.is_within(contents, LINE_WIDTH) {
            f.flat(contents)
        } else {
            contents
        },
        f.line_suffix_boundary(),
        f.text("}"),
    ])
}

/// Whether `node` is a string, a template, or a name, which has no place to break.
pub fn is_atom(mut node: Node) -> bool {
    while node.kind() == "unary_expression"
        && let Some(argument) = child(node, "argument")
    {
        node = argument;
    }
    match node.kind() {
        "string"
        | "number"
        | "identifier"
        | "this"
        | "true"
        | "false"
        | "null"
        | "undefined"
        | "regex"
        | "super"
        | "property_identifier" => true,
        "template_string" => node
            .code_children()
            .all(|child| child.kind() != "template_substitution"),
        "literal_type" | "predefined_type" | "type_identifier" => true,
        _ => is_field(node, "label"),
    }
}
