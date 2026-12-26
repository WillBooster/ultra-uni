//! Where comments go.

use super::directives;
use crate::{
    formatter::{CommentContext, Placement, nodes::next_part},
    syntax::Node,
};

/// The place of a comment that the default placement would put badly.
pub fn place<'a>(context: &CommentContext<'a>) -> Option<Placement<'a>> {
    if let Some(mark) = directives::Mark::of(context.comment.text()) {
        return Some(place_directive(context, mark));
    }
    place_in_header(context)
        .or_else(|| place_in_line(context))
        .or_else(|| place_in_kind(context))
}

/// A directive stays between the same tokens. One that ends something belongs to what is before
/// it.
fn place_directive<'a>(context: &CommentContext<'a>, mark: directives::Mark) -> Placement<'a> {
    let trailing = context.preceding.filter(|_| !context.follows_token);
    let trailing = trailing.and_then(|node| {
        if node.kind() == "switch_section" {
            // With the other comments there, so that they stay in order.
            end_of_section(node)
        } else {
            Some(Placement::Trailing(node))
        }
    });
    let leading = context.following.filter(|_| !context.precedes_token);
    let leading = leading.map(Placement::Leading);
    let preferred = if mark.ends_arm() {
        trailing.or(leading)
    } else {
        leading.or(trailing)
    };
    preferred.unwrap_or(Placement::Dangling(context.enclosing))
}

fn ends_line(context: &CommentContext) -> bool {
    context.ends_line || context.comment.text().starts_with("//")
}

/// A comment beside the header of a block or between the parts of a statement with blocks.
fn place_in_header<'a>(context: &CommentContext<'a>) -> Option<Placement<'a>> {
    let ends_line = ends_line(context);
    let enclosing = context.enclosing;
    // A comment beside an opening brace describes the block.
    if is_braced(enclosing) && context.preceding.is_none() && !context.starts_line && ends_line {
        return Some(Placement::Dangling(enclosing));
    }
    let following = context.following.filter(|_| !context.precedes_token)?;
    let is_body = is_braced(following)
        || following.kind() == "initializer_expression"
        || is_control(enclosing) && is_statement(following);
    (is_body && (ends_line || context.starts_line)).then_some(Placement::Leading(following))
}

fn is_statement(node: Node) -> bool {
    node.kind() == "block" || node.kind().ends_with("_statement")
}

fn is_control(node: Node) -> bool {
    matches!(
        node.kind(),
        "if_statement"
            | "for_statement"
            | "foreach_statement"
            | "while_statement"
            | "do_statement"
            | "lock_statement"
            | "using_statement"
            | "fixed_statement"
            | "labeled_statement"
    )
}

/// A comment where the code around it has to stay on one line.
fn place_in_line<'a>(context: &CommentContext<'a>) -> Option<Placement<'a>> {
    let enclosing = context.enclosing;
    if !ends_line(context) && !context.starts_line {
        return None;
    }
    if let Some(following) = context.following
        && following.kind() == "argument_list"
    {
        return Some(match following.code_children().next() {
            Some(first) => Placement::Leading(first),
            None => Placement::Dangling(following),
        });
    }
    let is_before_end = next_part(context.comment).is_some_and(|it| it.kind() == ";");
    if is_before_end && context.following.is_none() && !context.starts_line {
        return Some(Placement::Trailing(enclosing));
    }
    None
}

/// A comment in a node that needs a rule of its own.
fn place_in_kind<'a>(context: &CommentContext<'a>) -> Option<Placement<'a>> {
    let enclosing = context.enclosing;
    if context.preceding.is_none()
        && context.following.is_none()
        && !prints_dangling_comments(enclosing)
    {
        return Some(Placement::Trailing(enclosing));
    }
    match enclosing.kind() {
        "if_statement" if context.precedes_token => {
            let body = context.preceding.filter(|preceding| {
                preceding.field_name() == Some("consequence") && ends_line(context)
            })?;
            Some(if context.starts_line {
                Placement::Dangling(enclosing)
            } else {
                Placement::Trailing(body)
            })
        }
        // The operator stays on the line of the name, so the comment describes the value.
        "variable_declarator"
        | "assignment_expression"
        | "enum_member_declaration"
        | "arrow_expression_clause"
        | "with_initializer"
        | "lambda_expression"
        | "switch_expression_arm"
        | "conditional_expression"
            if !context.precedes_token =>
        {
            context.following.map(Placement::Leading)
        }
        "binary_expression" | "or_pattern" | "and_pattern" => place_in_operation(context),
        "switch_body" | "switch_section" => place_in_switch(context),
        _ => None,
    }
}

fn prints_dangling_comments(node: Node) -> bool {
    is_braced(node)
        || matches!(
            node.kind(),
            "compilation_unit"
                | "initializer_expression"
                | "anonymous_object_creation_expression"
                | "with_expression"
                | "switch_expression"
                | "property_pattern_clause"
                | "positional_pattern_clause"
                | "list_pattern"
                | "collection_expression"
                | "argument_list"
                | "bracketed_argument_list"
                | "attribute_argument_list"
                | "parameter_list"
                | "if_statement"
                | "switch_section"
        )
}

fn is_braced(node: Node) -> bool {
    matches!(
        node.kind(),
        "block"
            | "declaration_list"
            | "extension_body"
            | "enum_member_declaration_list"
            | "accessor_list"
            | "switch_body"
    )
}

/// Whether the parts of `node` have lines of their own.
pub fn has_lines(node: Node) -> bool {
    matches!(
        node.kind(),
        "compilation_unit" | "file_scoped_namespace_declaration" | "switch_section"
    ) || is_braced(node)
}

/// The operand before a comment at the end of a line has it, and the one after a comment on a line
/// of its own, whichever side of the operator it is on.
fn place_in_operation<'a>(context: &CommentContext<'a>) -> Option<Placement<'a>> {
    if context.starts_line {
        return context.following.map(Placement::Leading);
    }
    let mut operand = context
        .preceding
        .filter(|_| context.precedes_token || context.ends_line)?;
    while operand.kind() == context.enclosing.kind()
        && let Some(right) = operand.field("right")
    {
        operand = right;
    }
    Some(Placement::Trailing(operand))
}

/// A comment between two cases describes the case below it, unless it is indented like the
/// statements above it, as `// falls through` is.
fn place_in_switch<'a>(context: &CommentContext<'a>) -> Option<Placement<'a>> {
    let section = if context.enclosing.kind() == "switch_body" {
        context.preceding?
    } else if context.following.is_none() {
        context.enclosing
    } else {
        return None;
    };
    let next = context.following.or_else(|| next_part(section));
    if context.starts_line
        && let Some(next) = next.filter(|next| next.is_named())
        && let Some(owner) = section.parent()
        && column(owner, context.comment) <= column(owner, next)
    {
        return Some(Placement::Leading(next));
    }
    if context.starts_line {
        end_of_section(section)
    } else {
        section.code_children().last().map(Placement::Trailing)
    }
}

fn end_of_section<'a>(section: Node<'a>) -> Option<Placement<'a>> {
    let last = section.code_children().last()?;
    Some(if is_statement(last) {
        Placement::Trailing(last)
    } else {
        Placement::Dangling(section)
    })
}

/// The distance of `node` from the start of its line, or from the start of `owner`.
fn column(owner: Node, node: Node) -> usize {
    let before = &owner.text()[..node.start() - owner.start()];
    before.len() - before.rfind('\n').map_or(0, |at| at + 1)
}
