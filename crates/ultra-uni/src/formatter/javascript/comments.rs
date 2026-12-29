//! Where comments go.

use super::{child, is_field, is_removable, parentheses, without_dropped};
use crate::{
    formatter::{CommentContext, Placement, Profile, default_placement},
    layout::{is_about_next_line, is_about_same_line},
    syntax::Node,
};

pub(super) fn directive(comment: Node) -> Option<bool> {
    let next = is_about_next_line(comment.text());
    (next || is_about_same_line(comment.text())).then_some(next)
}

/// The place of a comment that the default placement would put badly. Comments on parentheses that
/// are not printed go to what is in them.
pub fn place<'a>(context: &CommentContext<'a>, profile: Profile) -> Option<Placement<'a>> {
    let kind = context.enclosing.kind();
    let is_list = matches!(kind, "union_type" | "intersection_type");
    // The nodes of a list nest, but only its operands are printed.
    let operand = |node: Node<'a>, of: fn(Node<'a>) -> Option<Node<'a>>| {
        let mut node = without_dropped(node);
        while is_list
            && node.kind() == kind
            && let Some(inner) = of(node)
        {
            node = without_dropped(inner);
        }
        node
    };
    let context = CommentContext {
        preceding: context
            .preceding
            .map(|node| operand(node, |node| node.code_children().last())),
        following: context
            .following
            .map(|node| operand(node, |node| node.code_children().next())),
        ..*context
    };
    if profile == Profile::Oxfmt
        && let Some(placement) = place_as_oxfmt(&context)
    {
        return Some(placement);
    }
    Some(place_specially(&context).unwrap_or_else(|| default_placement(&context)))
}

fn place_as_oxfmt<'a>(context: &CommentContext<'a>) -> Option<Placement<'a>> {
    let kind = context.enclosing.kind();
    if !context.starts_line
        && !is_about_same_line(context.comment.text())
        && let Some(placement) = place_after_value(context)
    {
        return Some(placement);
    }
    if matches!(kind, "switch_body" | "switch_case" | "switch_default") {
        return place_in_oxfmt_switch(context);
    }
    if matches!(kind, "array" | "array_pattern")
        && !is_line_comment(context.comment)
        && let Some(comma) =
            std::iter::successors(context.comment.next_sibling(), |it| it.next_sibling())
                .find(|next| !next.is_extra())
        && comma.kind() == ","
        && super::is_hole(comma)
    {
        return Some(Placement::Dangling(comma));
    }
    if kind == "ternary_expression"
        && !context.starts_line
        && context.ends_line
        && is_line_comment(context.comment)
        && let Some(consequence) = context
            .preceding
            .filter(|preceding| is_field(*preceding, "consequence"))
            .filter(|preceding| {
                let between = preceding.end()..context.comment.start();
                !context.comment.source()[between].contains('\n')
            })
    {
        return Some(Placement::Trailing(consequence));
    }
    let following = context.following?;
    if kind == "call_expression" && following.kind() == "template_string" {
        return Some(Placement::Leading(following));
    }
    let is_body = is_field(following, "body") || is_field(following, "consequence");
    let is_controlled = is_body
        && matches!(
            kind,
            "if_statement" | "for_statement" | "for_in_statement" | "while_statement"
        )
        && !is_controlled_body(context.enclosing, following);
    (is_controlled && !context.precedes_token && is_line_comment(context.comment))
        .then_some(Placement::Leading(following))
}

fn place_in_oxfmt_switch<'a>(context: &CommentContext<'a>) -> Option<Placement<'a>> {
    let kind = context.enclosing.kind();
    if context.starts_line && context.following.is_none() {
        let case = match kind {
            "switch_body" => context.preceding,
            _ => Some(context.enclosing),
        };
        return case.map(Placement::Trailing);
    }
    if kind == "switch_body"
        && !context.starts_line
        && context.following.is_none()
        && let Some(case) = context
            .preceding
            .filter(|case| case.kind() == "switch_default" && case.code_children().next().is_none())
    {
        return Some(Placement::Trailing(case));
    }
    if kind == "switch_default" && context.preceding.is_none() && !context.starts_line {
        let is_block = |body: Node| body.kind() == "statement_block";
        return match context.following {
            Some(body) if is_block(body) => None,
            Some(_) => Some(Placement::Dangling(context.enclosing)),
            None => Some(Placement::Trailing(context.enclosing)),
        };
    }
    None
}

pub fn in_parentheses(node: Node) -> bool {
    node.kind() == "comment"
        && node.parent().is_some_and(|parent| {
            matches!(
                parent.kind(),
                "parenthesized_expression" | "parenthesized_type"
            )
        })
}

/// The place of a comment after a value: behind the semicolon if nothing else is before that, or
/// behind the closing parenthesis.
fn place_after_value<'a>(context: &CommentContext<'a>) -> Option<Placement<'a>> {
    context.preceding.filter(|_| context.following.is_none())?;
    if let Some(statement) = terminated_statement(context.comment) {
        return Some(Placement::Trailing(statement));
    }
    let parentheses = context.enclosing;
    let is_kept = match parentheses.kind() {
        "parenthesized_expression" => {
            comments_can_follow(parentheses)
                && parentheses::context(parentheses)
                    .is_none_or(|owner| owner.kind() != "arrow_function")
        }
        "parenthesized_type" => parentheses
            .code_children()
            .next()
            .is_some_and(|inner| inner.kind() != "union_type"),
        _ => false,
    };
    is_kept.then_some(Placement::Trailing(parentheses))
}

/// The statement or member that ends after `comment`, apart from closing parentheses that only
/// group and a semicolon.
fn terminated_statement(comment: Node) -> Option<Node> {
    let mut current = comment;
    let mut is_closed = false;
    while let Some(parent) = current.parent() {
        let mut next = current.next_sibling();
        while let Some(token) = next {
            let is_end = token.kind() == ";"
                || token.kind() == ")"
                    && comments_can_follow(parent)
                    && !parent.code_children().any(holds_comments);
            if !token.is_extra() && !is_end {
                return None;
            }
            is_closed |= !token.is_extra();
            next = token.next_sibling();
        }
        let kind = parent.kind();
        if matches!(kind, "return_statement" | "throw_statement")
            && current.kind() == "binary_expression"
            && is_line_comment(comment)
        {
            return None;
        }
        if can_take_semicolon(parent) {
            return is_closed.then_some(parent);
        }
        current = parent;
    }
    None
}

fn can_take_semicolon(node: Node) -> bool {
    let kind = node.kind();
    kind.ends_with("_statement")
        || kind.ends_with("_declaration")
            && (!super::statements::is_in_for(node) || is_field(node, "body"))
        || matches!(kind, "field_definition" | "property_signature")
}

fn comments_can_follow(node: Node) -> bool {
    parentheses::is_grouping(node)
        && parentheses::context(node).is_none_or(|owner| {
            !matches!(
                owner.kind(),
                "unary_expression" | "return_statement" | "throw_statement"
            )
        })
}

/// Whether the parentheses around `value` stay, with the comments in them.
fn holds_comments(value: Node) -> bool {
    matches!(
        value.kind(),
        "sequence_expression" | "assignment_expression" | "augmented_assignment_expression"
    )
}

// code-gauge-allow functionNcss -- one arm per kind of parent
// code-gauge-allow functionCognitiveComplexity -- one arm per kind of parent
fn place_specially<'a>(context: &CommentContext<'a>) -> Option<Placement<'a>> {
    let kind = context.enclosing.kind();
    if context.preceding.is_none()
        && !context.starts_line
        && super::is_bracketed_list(context.enclosing)
        && is_about_same_line(context.comment.text())
    {
        return Some(Placement::Dangling(context.enclosing));
    }
    if let Some(placement) = place_between(context) {
        return Some(placement);
    }
    if let Some(following) = context.following
        && is_controlled_body(context.enclosing, following)
        && (context.ends_line || context.starts_line || is_line_comment(context.comment))
    {
        return Some(at_start_of(following));
    }
    if context.ends_line
        && context.following.is_none()
        && let Some(statement) = unterminated_statement(context.comment, context.starts_line)
    {
        let alternative = statement
            .parent()
            .filter(|_| is_field(statement, "consequence"))
            .and_then(|parent| child(parent, "alternative"));
        return Some(match alternative {
            Some(alternative) => Placement::Leading(alternative),
            _ => Placement::Trailing(statement),
        });
    }
    match kind {
        // The operator stays on the line of the name, so the comment describes the value.
        "variable_declarator"
        | "assignment_expression"
        | "augmented_assignment_expression"
        | "pair"
        | "pair_pattern"
        | "field_definition"
        | "type_alias_declaration"
        | "enum_assignment"
        | "assignment_pattern"
        | "object_assignment_pattern"
            if !context.precedes_token =>
        {
            context.following.map(Placement::Leading)
        }
        "ternary_expression" | "conditional_type" | "arrow_function" if !context.precedes_token => {
            context.following.map(Placement::Leading)
        }
        // The last operand before the comment has it, whichever side of the operator it is on.
        "binary_expression" if context.starts_line && context.following.is_some() => {
            context.following.map(Placement::Leading)
        }
        "binary_expression" => {
            let is_after_operand =
                context.precedes_token || context.ends_line && !context.starts_line;
            let mut operand = context.preceding.filter(|_| is_after_operand)?;
            let operator = parentheses::operator(context.enclosing);
            while operand.kind() == "binary_expression"
                && parentheses::is_flat_pair(operator, parentheses::operator(operand))
                && let Some(right) = child(operand, "right")
            {
                operand = right;
            }
            Some(Placement::Trailing(operand))
        }
        "union_type" | "intersection_type" => match context.following {
            Some(following) if context.starts_line => Some(Placement::Leading(following)),
            _ => None,
        },
        // `else`, `catch`, and `finally` take the comments before them.
        "if_statement" | "try_statement" => match context.following {
            Some(following) if following.kind().ends_with("_clause") => {
                Some(Placement::Leading(following))
            }
            _ => None,
        },
        "call_expression" | "new_expression" => context
            .following
            .filter(|following| following.kind() == "arguments")
            .map(Placement::Leading),
        // Its lines cannot break.
        "mapped_type_clause" => context.enclosing.parent().map(Placement::Leading),
        "meta_property" => Some(Placement::Trailing(context.enclosing)),
        "switch_body" | "switch_case" | "switch_default" => place_in_switch(context),
        _ => None,
    }
}

fn place_between<'a>(context: &CommentContext<'a>) -> Option<Placement<'a>> {
    let preceding = context.preceding?;
    let following = context.following?;
    let stays_before = matches!(following.kind(), "class_body" | "interface_body")
        && !is_line_comment(context.comment);
    if !context.starts_line && stays_before {
        return Some(Placement::Trailing(preceding));
    }
    if preceding.kind() == "decorator" {
        return place_after_decorator(context, preceding, following);
    }
    None
}

/// The outermost statement that ends with `comment`, apart from a semicolon below it. Such a
/// comment is in the statement.
fn unterminated_statement(comment: Node, starts_line: bool) -> Option<Node> {
    let mut statement = None;
    let mut current = comment;
    while let Some(parent) = current.parent() {
        let is_list = matches!(
            parent.kind(),
            "program" | "statement_block" | "switch_case" | "switch_default"
        );
        let rest = &parent.text()[comment.end() - parent.start()..];
        let is_last = rest.trim_start() == ";" || rest.is_empty() && !starts_line;
        if is_list || !is_last {
            break;
        }
        if parent.kind().ends_with("_statement") || parent.kind().ends_with("_declaration") {
            statement = Some(parent);
        }
        current = parent;
    }
    statement
}

pub fn is_line_comment(comment: Node) -> bool {
    !comment.text().starts_with("/*")
}

/// Whether `body` is a block that `owner` runs, such as the body of a function or a loop.
fn is_controlled_body(owner: Node, body: Node) -> bool {
    match body.kind() {
        "statement_block" => {
            is_field(body, "body") && !owner.kind().starts_with("switch_")
                || is_field(body, "consequence")
                || owner.kind() == "else_clause"
        }
        "class_body" | "interface_body" | "enum_body" | "switch_body" => true,
        "if_statement" => {
            owner.kind() == "else_clause"
                && child(body, "consequence")
                    .is_some_and(|consequence| consequence.kind() == "statement_block")
        }
        _ => false,
    }
}

fn at_start_of<'a>(body: Node<'a>) -> Placement<'a> {
    let body = if body.kind() == "if_statement" {
        child(body, "consequence").unwrap_or(body)
    } else {
        body
    };
    match body.code_children().find(|child| !is_removable(*child)) {
        Some(first) => Placement::Leading(first),
        None => Placement::Dangling(body),
    }
}

fn place_after_decorator<'a>(
    context: &CommentContext<'a>,
    decorator: Node<'a>,
    following: Node<'a>,
) -> Option<Placement<'a>> {
    if context.follows_token {
        // `classes::class` prints the comments of the name before `export`.
        return (is_field(following, "name") && !context.ends_line)
            .then_some(Placement::Leading(following));
    }
    // A line break after `async` or `static` would end the member.
    (context.starts_line && !context.enclosing.kind().starts_with("class"))
        .then_some(Placement::Trailing(decorator))
}

/// A comment between two cases describes the case below it, unless it is indented like the
/// statements above it, as `// falls through` is.
fn place_in_switch<'a>(context: &CommentContext<'a>) -> Option<Placement<'a>> {
    let is_case = |node: &Node| matches!(node.kind(), "switch_case" | "switch_default");
    let previous = if context.enclosing.kind() == "switch_body" {
        context.preceding.filter(is_case)?
    } else if context.following.is_none() {
        context.enclosing
    } else {
        return None;
    };
    if context.starts_line
        && let Some(next) = context.following
        && context
            .comment
            .first_answer("leads_case", Node::previous, |comment| {
                let follows_comment = comment.previous().is_some_and(|previous| {
                    previous.is_extra()
                        && !comment.source()[previous.end()..comment.start()].contains('\n')
                });
                (!follows_comment)
                    .then(|| column(context.enclosing, comment) <= column(context.enclosing, next))
            })
    {
        return Some(Placement::Leading(next));
    }
    let last = previous
        .code_children()
        .filter(|child| is_field(*child, "body") && !is_removable(*child))
        .last();
    Some(match last {
        Some(last) => Placement::Trailing(last),
        None if context.starts_line => Placement::Dangling(previous),
        None => match child(previous, "value") {
            Some(value) => Placement::Trailing(value),
            None => Placement::Dangling(previous),
        },
    })
}

/// The distance of `node` from the start of its line, or from the start of `owner`.
fn column(owner: Node, node: Node) -> usize {
    let before = &owner.text()[..node.start() - owner.start()];
    before.len() - before.rfind('\n').map_or(0, |at| at + 1)
}

pub fn prints_dangling_comments(node: Node) -> bool {
    is_bracketed_list(node)
        || matches!(
            node.kind(),
            "program" | "jsx_expression" | "switch_case" | "switch_default"
        )
}

pub fn is_bracketed_list(node: Node) -> bool {
    matches!(
        node.kind(),
        "statement_block"
            | "class_body"
            | "switch_body"
            | "object"
            | "object_pattern"
            | "array"
            | "array_pattern"
            | "arguments"
            | "formal_parameters"
            | "named_imports"
            | "export_clause"
            | "object_type"
            | "interface_body"
            | "enum_body"
            | "tuple_type"
    )
}
