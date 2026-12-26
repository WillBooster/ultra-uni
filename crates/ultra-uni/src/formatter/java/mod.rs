//! Java.

mod calls;
mod comments;
mod declarations;
mod expressions;
mod statements;
mod texts;

use super::{
    CommentContext, Doc, Formatter, Indent, LanguageFormatter, Normalized, Placement,
    nodes::{
        child, empty_list, has_comments, is_field, join_parts, next_part, optional, part, parts,
        starts_with_comment_line,
    },
};
use crate::syntax::Node;

pub struct Java;

impl LanguageFormatter for Java {
    fn indent(&self) -> Indent {
        Indent::Spaces(4)
    }

    fn format_node<'a>(&self, f: &Formatter<'a>, node: Node<'a>) -> Doc {
        print(f, node)
    }

    fn place_comment<'a>(&self, context: &CommentContext<'a>) -> Option<Placement<'a>> {
        comments::place(context)
    }

    fn ends_line(&self, context: &CommentContext) -> bool {
        context.comment.text().starts_with("/**")
            && context.following.is_some()
            && comments::has_lines(context.enclosing)
    }

    fn moves_comments(&self) -> bool {
        true
    }

    fn has_lines(&self, node: Node) -> bool {
        comments::has_lines(node)
    }

    fn normalize<'a>(&self, node: Node<'a>) -> Normalized<'a> {
        match node.kind() {
            "," | ";" if is_optional_separator(node) => Normalized::Skip,
            "enum_body_declarations" if node.code_children().next().is_none() => Normalized::Skip,
            "string_literal" => match texts::text_block_value(node.text()) {
                Some(value) => Normalized::Text(value.into()),
                None => Normalized::Keep,
            },
            _ => Normalized::Keep,
        }
    }
}

/// Whether `node` separates the last element of a list from nothing.
fn is_optional_separator(node: Node) -> bool {
    let Some(list) = node.parent() else {
        return false;
    };
    let is_followed_by =
        |kinds: &[&str]| next_part(node).is_some_and(|next| kinds.contains(&next.kind()));
    match (node.kind(), list.kind()) {
        (",", "array_initializer" | "element_value_array_initializer") => is_followed_by(&["}"]),
        (",", "enum_body") => is_followed_by(&["}", "enum_body_declarations"]),
        (";", "resource_specification") => is_followed_by(&[")"]),
        _ => false,
    }
}

fn prints_dangling_comments(node: Node) -> bool {
    matches!(
        node.kind(),
        "program"
            | "block"
            | "constructor_body"
            | "class_body"
            | "interface_body"
            | "annotation_type_body"
            | "enum_body"
            | "enum_body_declarations"
            | "module_body"
            | "switch_block"
            | "switch_block_statement_group"
            | "array_initializer"
            | "element_value_array_initializer"
            | "argument_list"
            | "annotation_argument_list"
            | "formal_parameters"
            | "record_header"
            | "record_pattern_body"
            | "if_statement"
    )
}

fn print<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    if node.first_child().is_none() {
        return f.literal(node.text());
    }
    statements::print(f, node)
        .or_else(|| declarations::print(f, node))
        .or_else(|| expressions::print(f, node))
        .unwrap_or_else(|| pieces(f, node))
}

/// The children of `node` on one line, with the usual spaces between them.
fn pieces<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    join_pieces(f, parts(node))
}

fn join_pieces<'a>(f: &Formatter<'a>, children: impl IntoIterator<Item = Node<'a>>) -> Doc {
    join_parts(f, children, sticks)
}

/// Whether no space separates two parts of a node.
fn sticks(left: Node, right: Node) -> bool {
    if matches!(left.kind(), "(" | "[" | "." | "::" | "@") {
        return true;
    }
    match right.kind() {
        ","
        | ";"
        | ")"
        | "]"
        | "."
        | "::"
        | "argument_list"
        | "annotation_argument_list"
        | "formal_parameters"
        | "record_header"
        | "record_pattern_body"
        | "type_parameters" => {
            // `public <T> void`
            right.kind() != "type_parameters" || left.kind() == "identifier"
        }
        "[" => left.kind() != "annotation" && left.kind() != "marker_annotation",
        "dimensions" | "dimensions_expr" => !has_leading_annotation(right),
        "type_arguments" => left.kind() != "new",
        "..." => !left.kind().ends_with("annotation"),
        "(" => left.kind() == "identifier",
        ":" => left.kind() == "identifier" && right.parent().is_some_and(is_labeled),
        "++" | "--" => true,
        _ => matches!(left.kind(), "++" | "--" | "type_arguments") && right.kind() != "class_body",
    }
}

fn is_labeled(node: Node) -> bool {
    node.kind() == "labeled_statement"
}

fn has_leading_annotation(node: Node) -> bool {
    node.first_child()
        .is_some_and(|child| child.kind().ends_with("annotation"))
}
