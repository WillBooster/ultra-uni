//! Where comments go.

use super::child;
use crate::{
    formatter::{CommentContext, Placement},
    syntax::Node,
};

/// The place of a comment that the default placement would put badly.
pub fn place<'a>(context: &CommentContext<'a>) -> Option<Placement<'a>> {
    place_in_header(context)
        .or_else(|| place_in_line(context))
        .or_else(|| place_in_kind(context))
}

fn ends_line(context: &CommentContext) -> bool {
    context.ends_line || context.comment.text().starts_with("//")
}

/// A comment beside the header of a block or between the parts of a statement with blocks.
// code-gauge-allow functionCognitiveComplexity -- a list of independent cases
fn place_in_header<'a>(context: &CommentContext<'a>) -> Option<Placement<'a>> {
    let ends_line = ends_line(context);
    let enclosing = context.enclosing;
    // A comment beside an opening brace describes the block.
    if is_braced(enclosing) && context.preceding.is_none() && !context.starts_line && ends_line {
        return Some(Placement::Dangling(enclosing));
    }
    if let Some(preceding) = context.preceding
        && preceding.kind() == "modifiers"
        && context.starts_line
        && preceding
            .code_children()
            .all(|part| part.kind().ends_with("annotation"))
    {
        return Some(Placement::Trailing(preceding));
    }
    if let Some(following) = context.following {
        // A comment before the brace moves behind it.
        if is_braced(following) && (ends_line || context.starts_line) {
            return Some(Placement::Dangling(following));
        }
        let is_after_header = following.field_name() == Some("alternative")
            || enclosing.kind() == "for_statement" && following.field_name() == Some("body");
        if is_after_header && !context.precedes_token && ends_line {
            return Some(Placement::Leading(following));
        }
        if matches!(following.kind(), "catch_clause" | "finally_clause") && ends_line {
            return Some(Placement::Leading(following));
        }
    }
    None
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
    let is_before_end = super::next_part(context.comment).is_some_and(|it| it.kind() == ";");
    if is_before_end && context.following.is_none() && !context.starts_line {
        return Some(Placement::Trailing(enclosing));
    }
    if (is_before_end && context.following.is_none() || is_inside_line(context))
        && let Some(start) = start_of_line(context)
    {
        return Some(Placement::Leading(start));
    }
    None
}

/// A comment in a node that needs a rule of its own.
fn place_in_kind<'a>(context: &CommentContext<'a>) -> Option<Placement<'a>> {
    let enclosing = context.enclosing;
    if context.preceding.is_none()
        && context.following.is_none()
        && !super::prints_dangling_comments(enclosing)
    {
        return Some(Placement::Trailing(enclosing));
    }
    match enclosing.kind() {
        "if_statement" if context.precedes_token => {
            let body = context.preceding.filter(|preceding| {
                preceding.field_name() == Some("consequence") && ends_line(context)
            })?;
            Some(if context.starts_line || body.kind() == "block" {
                Placement::Dangling(enclosing)
            } else {
                Placement::Trailing(body)
            })
        }
        // The operator stays on the line of the name, so the comment describes the value.
        "variable_declarator"
        | "assignment_expression"
        | "element_value_pair"
        | "resource"
        | "lambda_expression"
        | "switch_rule"
        | "ternary_expression"
            if !context.precedes_token =>
        {
            context.following.map(Placement::Leading)
        }
        "binary_expression" => place_in_operation(context),
        "switch_block" | "switch_block_statement_group" => place_in_switch(context),
        _ => None,
    }
}

/// Whether the parts around a comment are on one line, however long that is.
fn is_inside_line(context: &CommentContext) -> bool {
    let follows = |kind: &str| context.preceding.is_some_and(|node| node.kind() == kind);
    match context.enclosing.kind() {
        "variable_declarator" | "resource" => context.precedes_token,
        "enhanced_for_statement" => {
            (context.following).is_some_and(|node| node.field_name() != Some("body"))
        }
        "class_declaration"
        | "interface_declaration"
        | "record_declaration"
        | "enum_declaration"
        | "annotation_type_declaration" => {
            let is_before_types =
                (context.following).is_some_and(|node| node.kind() == "type_parameters");
            context.preceding.is_none() || follows("modifiers") || is_before_types
        }
        "switch_rule" => context.precedes_token,
        "modifiers" => follows("visibility") || follows("modifier"),
        kind => is_line(kind),
    }
}

fn is_line(kind: &str) -> bool {
    matches!(
        kind,
        "method_declaration"
            | "constructor_declaration"
            | "compact_constructor_declaration"
            | "annotation_type_element_declaration"
            | "field_declaration"
            | "constant_declaration"
            | "local_variable_declaration"
            | "formal_parameter"
            | "spread_parameter"
            | "catch_formal_parameter"
            | "record_component"
            | "type_parameter"
            | "wildcard"
            | "cast_expression"
            | "requires_module_directive"
            | "variable_declarator"
            | "import_declaration"
            | "package_declaration"
            | "array_type"
            | "generic_type"
            | "dimensions"
            | "scoped_identifier"
            | "scoped_type_identifier"
            | "method_reference"
            | "object_creation_expression"
            | "array_creation_expression"
            | "annotation"
            | "marker_annotation"
            | "array_access"
            | "instanceof_expression"
            | "inferred_parameters"
            | "type_bound"
            | "update_expression"
    )
}

/// The node that starts the line which a comment is in the middle of, if no other comment is
/// between them, because comments keep their order.
fn start_of_line<'a>(context: &CommentContext<'a>) -> Option<Node<'a>> {
    let mut start = context.enclosing;
    while let Some(parent) = start.parent()
        && (is_line(parent.kind())
            || matches!(start.kind(), "modifiers" | "inferred_parameters")
            || parent.kind() == "enhanced_for_statement"
            || super::calls::object(parent).is_some_and(|it| it.index() == start.index()))
    {
        start = parent;
    }
    while let Some(parent) = start.parent()
        && parent.start() == start.start()
        && parent.parent().is_some()
    {
        start = parent;
    }
    let mut stack: Vec<Node> = vec![start];
    while let Some(node) = stack.pop() {
        if node.is_extra() {
            return (node.index() == context.comment.index()).then_some(start);
        }
        let first = stack.len();
        stack.extend(node.children());
        stack[first..].reverse();
    }
    None
}

fn is_braced(node: Node) -> bool {
    matches!(
        node.kind(),
        "block"
            | "constructor_body"
            | "class_body"
            | "interface_body"
            | "annotation_type_body"
            | "enum_body"
            | "module_body"
            | "switch_block"
    )
}

/// Whether the parts of `node` have lines of their own.
pub fn has_lines(node: Node) -> bool {
    matches!(node.kind(), "program" | "enum_body_declarations") || is_braced(node)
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
    while operand.kind() == "binary_expression"
        && let Some(right) = child(operand, "right")
    {
        operand = right;
    }
    Some(Placement::Trailing(operand))
}

/// A comment between two cases describes the case below it, unless it is indented like the
/// statements above it, as `// falls through` is.
fn place_in_switch<'a>(context: &CommentContext<'a>) -> Option<Placement<'a>> {
    let group = if context.enclosing.kind() == "switch_block" {
        context.preceding?
    } else if context.following.is_none() {
        context.enclosing
    } else {
        return None;
    };
    let next = context.following.or_else(|| super::next_part(group));
    if context.starts_line
        && let Some(next) = next.filter(|next| next.is_named())
        && let Some(owner) = group.parent()
        && column(owner, context.comment) <= column(owner, next)
    {
        return Some(Placement::Leading(next));
    }
    let last = group.code_children().last()?;
    Some(if last.kind() == "switch_label" {
        Placement::Dangling(group)
    } else {
        Placement::Trailing(last)
    })
}

/// The distance of `node` from the start of its line, or from the start of `owner`.
fn column(owner: Node, node: Node) -> usize {
    let before = &owner.text()[..node.start() - owner.start()];
    before.len() - before.rfind('\n').map_or(0, |at| at + 1)
}
