//! C#.

mod binary;
mod calls;
mod comments;
mod declarations;
pub(super) mod directives;
mod expressions;
mod statements;
mod texts;

use super::{
    CommentContext, Doc, Formatter, Indent, LanguageFormatter, Normalized, Placement,
    nodes::{join_parts, next_part, parts},
};
use crate::syntax::Node;

pub struct CSharp {
    /// Whether the code is one of several configurations of a file, which have to agree on
    /// everything but whitespace.
    pub has_arms: bool,
}

impl LanguageFormatter for CSharp {
    fn indent(&self) -> Indent {
        Indent::Spaces(4)
    }

    fn format_node<'a>(&self, f: &Formatter<'a>, node: Node<'a>) -> Doc {
        print(f, node)
    }

    fn place_comment<'a>(&self, context: &CommentContext<'a>) -> Option<Placement<'a>> {
        comments::place(context)
    }

    fn keeps_place(&self, comment: &str) -> bool {
        directives::is_mark(comment)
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

    fn adds_commas(&self) -> bool {
        !self.has_arms
    }

    fn normalize<'a>(&self, node: Node<'a>) -> Normalized<'a> {
        match node.kind() {
            "," if !self.has_arms && is_optional_comma(node) => Normalized::Skip,
            "preproc_arg" => Normalized::KeepWith(node.text().trim_end().into()),
            "raw_string_literal" | "interpolated_string_expression" => {
                match texts::raw_value(node.text()) {
                    Some(value) => Normalized::Text(value.into()),
                    None => Normalized::Keep,
                }
            }
            _ => Normalized::Keep,
        }
    }

    fn keeps_crlf_in_literals(&self) -> bool {
        true
    }
}

/// Whether `comma` separates the last item of a list from nothing.
fn is_optional_comma(comma: Node) -> bool {
    comma
        .parent()
        .is_some_and(|list| allows_trailing_comma(list.kind()))
        && next_part(comma).is_some_and(|next| matches!(next.kind(), "}" | "]"))
}

fn allows_trailing_comma(kind: &str) -> bool {
    matches!(
        kind,
        "enum_member_declaration_list"
            | "initializer_expression"
            | "anonymous_object_creation_expression"
            | "switch_expression"
            | "with_expression"
            | "collection_expression"
            | "property_pattern_clause"
            | "list_pattern"
    )
}

fn print<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    if node.first_child().is_none() || is_literal(node.kind()) {
        return texts::literal(f, node);
    }
    statements::print(f, node)
        .or_else(|| declarations::print(f, node))
        .or_else(|| expressions::print(f, node))
        .unwrap_or_else(|| pieces(f, node))
}

fn is_literal(kind: &str) -> bool {
    matches!(
        kind,
        "string_literal"
            | "raw_string_literal"
            | "interpolated_string_expression"
            | "character_literal"
    )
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
    let parent = right.parent().map_or("", Node::kind);
    if parent == "function_pointer_type" {
        return left.kind() != ",";
    }
    if matches!(
        left.kind(),
        "(" | "[" | "." | "->" | "::" | "~" | ".." | "explicit_interface_specifier"
    ) {
        return true;
    }
    match right.kind() {
        "," | ";" | ")" | "]" | "." | "->" | "::" | ".." => true,
        "argument_list"
        | "attribute_argument_list"
        | "bracketed_argument_list"
        | "bracketed_parameter_list"
        | "type_parameter_list"
        | "type_argument_list"
        | "array_rank_specifier"
        | "positional_pattern_clause"
        | "union_case_list" => true,
        "parameter_list" => {
            !matches!(left.kind(), "delegate" | "modifier" | "attribute_list") && {
                // `int (x) => x`
                parent != "lambda_expression"
            }
        }
        "[" => left.kind() != "stackalloc" || parent == "implicit_stackalloc_expression",
        "(" => matches!(
            left.kind(),
            "typeof"
                | "sizeof"
                | "default"
                | "checked"
                | "unchecked"
                | "unsafe"
                | "new"
                | "extension"
                | "type_parameter_list"
                | "__makeref"
                | "__reftype"
                | "__refvalue"
        ),
        ":" => matches!(
            parent,
            "argument"
                | "attribute_argument"
                | "subpattern"
                | "attribute_target_specifier"
                | "labeled_statement"
                | "switch_section"
                | "global_attribute"
        ),
        "?" => matches!(
            parent,
            "nullable_type" | "type_parameter_constraint" | "conditional_access_expression"
        ),
        "*" => parent == "pointer_type",
        "++" | "--" | "!" => parent == "postfix_unary_expression",
        _ => left.kind() == ")" && parent == "cast_expression",
    }
}
