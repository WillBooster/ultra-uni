//! Layouts of the `oxfmt` profile that differ from the default ones in more than a detail.

mod arguments;
mod arrows;
mod assignments;
mod chains;
mod jsx;
mod operators;
mod parameters;
mod statements;
mod templates;
mod types;

pub use arguments::{arguments, is_in_test_call, is_mapped_element};
pub use arrows::arrow;
pub use assignments::{Target, assign, assignment_chain, is_declared};
pub use chains::{chain, has_comment_line_in_chain};
pub use jsx::{element, is_text_space};
pub use operators::{
    binary, breaks_with_outer_await, conditional, indents_in_parentheses, operands, sequence,
};
pub use parameters::{has_modifier, has_nested_pattern, hugs_parameter, shares_lines};
pub use statements::{before_clause, is_negated_choice};
pub use templates::{substitution, template};
pub use types::{assertion, hugs_type_argument, infer, is_optional_object, type_parameter_part};

use super::{child, is_field, parentheses, unparenthesized, without_dropped};
use crate::{formatter::Formatter, syntax::Node};

/// Whether `node`, apart from parentheses around it, is `field` of a `kind`.
fn is_field_of(node: Node, kinds: &[&str], field: &str) -> bool {
    let outer = parentheses::outermost(node);
    is_field(outer, field)
        && outer
            .parent()
            .is_some_and(|parent| kinds.contains(&parent.kind()))
}

/// Whether `node` is what a member or an index is taken of.
pub fn is_object(node: Node) -> bool {
    is_field_of(
        node,
        &["member_expression", "subscript_expression"],
        "object",
    )
}

pub fn is_callee(node: Node) -> bool {
    is_field_of(node, &["call_expression"], "function")
        || is_field_of(node, &["new_expression"], "constructor")
}

fn is_function(node: Node) -> bool {
    matches!(
        node.kind(),
        "arrow_function" | "function_expression" | "generator_function"
    )
}

/// Whether `node` is a call with parentheses, not a tagged template.
fn is_call(node: Node) -> bool {
    node.kind() == "call_expression"
        && child(node, "arguments").is_some_and(|arguments| arguments.kind() == "arguments")
}

/// The expression in `node` without the parentheses that are not printed, and without printed ones
/// that have no comments.
pub fn core<'a>(f: &Formatter<'a>, node: Node<'a>) -> Node<'a> {
    unparenthesized(f, without_dropped(node))
}

/// Whether nothing is before `node` on its line of the source.
fn starts_line(node: Node) -> bool {
    node.source()[..node.start()]
        .trim_end_matches([' ', '\t', '\r'])
        .ends_with('\n')
}
