//! Python. PEP 8 and the community's formatters agree on most of the layout, which is kept here
//! unless the README names a choice of our own.

mod blocks;
mod brackets;
mod expressions;
mod indentation;
mod numbers;
mod parentheses;
mod patterns;
mod statements;
mod strings;

use std::borrow::Cow;

use super::{
    CommentContext, Doc, Formatter, IGNORE_MARKERS, Indent, LanguageFormatter, Normalized,
    Placement,
};
use crate::syntax::{Node, SyntaxTree};

pub struct Python;

impl LanguageFormatter for Python {
    /// The width of Black and Ruff, which most Python code is written for.
    fn line_width(&self) -> usize {
        88
    }

    fn indent(&self) -> Indent {
        Indent::Spaces(4)
    }

    fn format_node<'a>(&self, f: &Formatter<'a>, node: Node<'a>) -> Doc {
        statements::statement(f, node)
            .or_else(|| expressions::expression(f, node, expressions::Lines::Break))
            .or_else(|| patterns::pattern(f, node))
            .unwrap_or_else(|| f.text(node.text()))
    }

    fn place_comment<'a>(&self, context: &CommentContext<'a>) -> Option<Placement<'a>> {
        place_comment(context)
    }

    fn is_block_comment(&self, _text: &str) -> bool {
        false
    }

    fn comment_gap(&self) -> &'static str {
        "  "
    }

    fn comment_text<'a>(&self, text: &'a str) -> Cow<'a, str> {
        match text.strip_prefix('#') {
            // `#!` starts a script, and `#:` documents an attribute for Sphinx.
            Some(rest) if !rest.is_empty() && !rest.starts_with(['#', '!', ':', ' ', '\t']) => {
                Cow::Owned(format!("# {rest}"))
            }
            _ => Cow::Borrowed(text),
        }
    }

    fn is_ignore_comment(&self, text: &str) -> bool {
        IGNORE_MARKERS.contains(&text.trim_start_matches('#').trim())
    }

    fn is_sound(&self, tree: &SyntaxTree, is_output: bool) -> bool {
        indentation::is_consistent(tree, is_output)
    }

    fn normalize<'a>(&self, node: Node<'a>) -> Normalized<'a> {
        normalize(node)
    }
}

fn place_comment<'a>(context: &CommentContext<'a>) -> Option<Placement<'a>> {
    let CommentContext {
        comment,
        enclosing,
        preceding,
        following,
        ..
    } = *context;
    match enclosing.kind() {
        // The block prints comment lines between its statements.
        "module" | "block" if context.starts_line => return Some(Placement::Dangling(enclosing)),
        // The operator starts the next line.
        "binary_operator"
        | "boolean_operator"
        | "comparison_operator"
        | "conditional_expression" => return preceding.map(Placement::Trailing),
        // The operands are in nodes of their own, which the layout of a chain of operators skips.
        "union_type" => return preceding.map(expressions::untyped).map(Placement::Trailing),
        // Printed before the period of a method call that starts a line.
        "attribute" if context.starts_line => return Some(Placement::Dangling(enclosing)),
        "parenthesized_expression" if context.starts_line && preceding.is_none() => {
            return parentheses::place_first_comment(enclosing, following?);
        }
        // Only the name of the class is there.
        "class_pattern" if enclosing.code_children().nth(1).is_none() => {
            return Some(Placement::Dangling(enclosing));
        }
        "parenthesized_expression" if following.is_none() => {
            return parentheses::place_last_comment(enclosing, preceding?);
        }
        _ => {}
    }
    if let Some(block) = following.filter(|node| node.kind() == "block") {
        // After the colon of a header.
        return Some(Placement::Dangling(if context.starts_line {
            block
        } else {
            enclosing
        }));
    }
    let before = comment_prefix(comment);
    before
        .ends_with(['(', '[', '{'])
        .then_some(Placement::Dangling(enclosing))
}

/// The source before `comment` without the spaces that separate the two.
fn comment_prefix<'a>(comment: Node<'a>) -> &'a str {
    comment.source()[..comment.start()].trim_end_matches([' ', '\t'])
}

// code-gauge-allow functionNcss -- one arm per kind of node
fn normalize<'a>(node: Node<'a>) -> Normalized<'a> {
    let parent = || node.parent().map_or("", Node::kind);
    match node.kind() {
        ";" | "line_continuation" => Normalized::Skip,
        "," if is_optional_comma(node) => Normalized::Skip,
        "(" | ")" => match parent() {
            "parenthesized_expression"
            | "tuple"
            | "with_clause"
            | "import_from_statement"
            | "future_import_statement" => Normalized::Skip,
            "tuple_pattern"
                if is_sequence_target(node.parent())
                    || node.parent().is_some_and(patterns::is_group) =>
            {
                Normalized::Skip
            }
            _ => Normalized::Keep,
        },
        "parenthesized_expression" | "type" | "case_pattern" => Normalized::Unwrap,
        "tuple_pattern" if patterns::is_group(node) => Normalized::Unwrap,
        "tuple" | "expression_list" => Normalized::As("tuple"),
        "pattern_list" => Normalized::As("targets"),
        "tuple_pattern" if is_sequence_target(Some(node)) => Normalized::As("targets"),
        "argument_list"
            if parent() == "class_definition" && node.code_children().next().is_none() =>
        {
            Normalized::Skip
        }
        "string" | "concatenated_string" => Normalized::Text(Cow::Owned(strings::value(node))),
        "integer" | "float" => Normalized::Text(numbers::spelling(node.text())),
        _ => Normalized::Keep,
    }
}

/// Whether `node` is an assignment target like `(a, b)`, which `a, b` means too.
fn is_sequence_target(node: Option<Node>) -> bool {
    node.is_some_and(|node| {
        node.kind() == "tuple_pattern"
            && node.field_name() == Some("left")
            && node.children().any(|child| child.kind() == ",")
    })
}

/// Whether adding or removing `comma` leaves the meaning alone. Commas between elements count
/// too, because the elements tell where they are.
fn is_optional_comma(comma: Node) -> bool {
    let Some(parent) = comma.parent() else {
        return false;
    };
    let follows = std::iter::successors(comma.next_sibling(), |node| node.next_sibling())
        .any(|node| node.is_named() && !node.is_extra());
    match parent.kind() {
        "tuple_pattern" if is_sequence_target(Some(parent)) => true,
        // Python 2 prints no line break after a trailing comma.
        "print_statement" => follows,
        // A single element before a comma is a tuple.
        "subscript"
        | "type_parameter"
        | "tuple_pattern"
        | "expression_statement"
        | "for_in_clause"
        | "case_clause"
        | "match_statement" => {
            follows
                || parent
                    .children()
                    .find(|node| node.kind() == ",")
                    .map(Node::index)
                    != Some(comma.index())
        }
        _ => true,
    }
}
