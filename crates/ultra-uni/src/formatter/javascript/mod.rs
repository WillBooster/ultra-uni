//! JavaScript, JSX, TypeScript, and TSX.

mod assignments;
mod calls;
mod classes;
mod comments;
mod expressions;
mod functions;
mod jsx;
mod lists;
mod literals;
mod modules;
mod operators;
mod parentheses;
mod statements;
mod types;

use std::borrow::Cow;

use self::{
    lists::{Grouping, List, empty_list, list},
    literals::{canonical_key, canonical_number, canonical_string},
};
use super::{
    CommentContext, Doc, Formatter, Indent, LanguageFormatter, Normalized, Placement, requote,
};
use crate::{layout::is_about_next_line, syntax::Node};

pub struct JavaScript {
    /// Whether `<T>` before a parameter list would start an element.
    pub tsx: bool,
    /// Whether the code is between double quotes.
    pub in_attribute: bool,
}

/// The expression in the source `_ = (...)`.
pub fn wrapped_expression(program: Node) -> Option<Node> {
    let mut statements = program.code_children();
    let (statement, None) = (statements.next()?, statements.next()) else {
        return None;
    };
    // In `(a) + (b)`, the parentheses are not around the whole.
    child(statement.code_children().next()?, "right")
        .filter(|value| value.kind() == "parenthesized_expression")
}

impl LanguageFormatter for JavaScript {
    fn indent(&self) -> Indent {
        Indent::Spaces(2)
    }

    fn format_node<'a>(&self, f: &Formatter<'a>, node: Node<'a>) -> Doc {
        let mut doc = if node.kind() == "type_parameters" {
            types::type_parameters(f, node, self.tsx)
        } else if self.in_attribute
            && node.kind() == "string"
            && !(literals::is_key(node) && !canonical_key(node).ends_with(['"', '\'']))
        {
            f.literal(requote(node.text(), '\''))
        } else {
            print(f, node)
        };
        if f.has_dangling_comments(node) && !prints_dangling_comments(node) {
            doc = f.concat([doc, f.space(), f.dangling_comments(node)]);
        }
        if comments::can_have_opening_comment(node) && f.has_dangling_comments(node) {
            doc = f.concat([f.comments_at_line_end(node), doc]);
        }
        if parentheses::adds(node) {
            doc = parentheses::wrap(f, node, doc);
        }
        if is_covered_by_comment(f, node) {
            doc = if !f.forces_break(doc) {
                f.flat(doc)
            } else if node.parent().is_some_and(|it| is_covered_by_comment(f, it))
                || f.has_outer_comments(node)
            {
                // The outermost node decides for the whole line.
                doc
            } else {
                f.verbatim(node.range())
            };
        }
        if follows_covered_code(f, node) {
            doc = f.concat([f.rejoin(None), doc]);
        }
        doc
    }

    fn is_attachable(&self, node: Node) -> bool {
        node.is_named()
            && !node.is_extra()
            && !matches!(
                node.kind(),
                "jsx_text" | "html_character_reference" | "optional_chain"
            )
            && !is_removable(node)
    }

    /// TypeScript ends `f<A | B>` at a line break, where the grammar goes on with comparisons.
    fn is_misread(&self, node: Node) -> bool {
        let is_part = |node: Node| {
            node.kind() == "sequence_expression"
                || node.kind() == "binary_expression"
                    && !matches!(parentheses::operator(node), "&&" | "||" | "??")
        };
        if !is_part(node) || node.parent().is_some_and(is_part) {
            return false;
        }
        let mut open_count = 0;
        let mut end_of_greater = None;
        let mut stack = vec![node];
        while let Some(part) = stack.pop() {
            if part.is_extra() {
                continue;
            }
            if let Some(end) = end_of_greater.take()
                && node.text()[end - node.start()..part.start() - node.start()].contains('\n')
            {
                return true;
            }
            if is_part(part) {
                let first = stack.len();
                stack.extend(part.children());
                stack[first..].reverse();
            } else if part.kind() == "<" {
                open_count += 1;
            } else if matches!(part.kind(), ">" | ">>" | ">>>") && part.text().len() <= open_count {
                end_of_greater = Some(part.end());
            }
        }
        false
    }

    fn is_left_out(&self, node: Node) -> bool {
        is_dropped(node)
    }

    fn place_comment<'a>(&self, context: &CommentContext<'a>) -> Option<Placement<'a>> {
        comments::place(context)
    }

    // code-gauge-allow functionNcss -- one arm per normalization
    // code-gauge-allow functionCognitiveComplexity -- one arm per normalization
    fn normalize<'a>(&self, node: Node<'a>) -> Normalized<'a> {
        let parent = node.parent();
        let parent_kind = parent.map_or("", Node::kind);
        match node.kind() {
            ";" if !matches!(
                parent_kind,
                "for_statement" | "for_clause" | "empty_statement"
            ) =>
            {
                Normalized::Skip
            }
            "empty_statement" if is_removable(node) => Normalized::Skip,
            "," if !is_hole(node) => Normalized::Skip,
            "(" | ")" if parent_kind == "parenthesized_expression" => {
                skip_if(parent.is_some_and(|parent| !parentheses::is_kept(parent)))
            }
            "parenthesized_expression" if !parentheses::is_kept(node) => Normalized::Unwrap,
            "(" | ")" if parent_kind == "parenthesized_type" => {
                skip_if(parent.is_some_and(|parent| !types::keeps_parentheses(parent)))
            }
            "parenthesized_type" if !types::keeps_parentheses(node) => Normalized::Unwrap,
            // A union or intersection may start with its operator.
            "|" | "&" if parent.is_some_and(types::is_single_operand) => Normalized::Skip,
            "union_type" | "intersection_type" if types::is_single_operand(node) => {
                Normalized::Unwrap
            }
            // `new A` is `new A()`.
            "arguments"
                if parent_kind == "new_expression" && node.code_children().next().is_none() =>
            {
                Normalized::Skip
            }
            // `a => b` is `(a) => b`.
            "identifier" if parent_kind == "arrow_function" && is_field(node, "parameter") => {
                Normalized::Text(Cow::Borrowed(node.text()))
            }
            "formal_parameters" => match functions::bare_parameter(node) {
                Some(name) => Normalized::Text(Cow::Borrowed(name.text())),
                None => Normalized::Keep,
            },
            "string" | "property_identifier" if literals::is_key(node) => {
                Normalized::Text(canonical_key(node))
            }
            "string" => Normalized::Text(canonical_string(node)),
            "number" => Normalized::Text(canonical_number(node.text())),
            // `a, (b, c)` is `a, b, c`.
            "sequence_expression"
                if parentheses::context(node)
                    .is_some_and(|owner| owner.kind() == "sequence_expression") =>
            {
                Normalized::Unwrap
            }
            "jsx_text" | "html_character_reference" if parent_kind == "jsx_element" => {
                Normalized::Skip
            }
            "jsx_element" => Normalized::KeepWith(Cow::Owned(jsx::text_content(node))),
            _ => Normalized::Keep,
        }
    }
}

/// Whether `node` starts on the line that a comment covers, where it may go on below that line.
fn starts_on_covered_line<'a>(f: &Formatter<'a>, node: Node<'a>) -> bool {
    node.previous().is_some_and(|token| {
        // The node before a first child is its parent, which contains it.
        let between = f.source().get(token.end()..node.start());
        between.is_some_and(|it| !it.contains('\n')) && is_covered_by_comment(f, token)
    })
}

/// Whether `node` has to stay on the line of the code before it, because a comment covers it.
fn follows_covered_code<'a>(f: &Formatter<'a>, node: Node<'a>) -> bool {
    if !has_covered_lines(f) {
        return false;
    }
    let is_first = |token: Node| {
        !token.is_named() && !matches!(token.kind(), "(" | "[" | "{" | "<") && starts_line(token)
    };
    node.first_answer("follows_covered_code", Node::previous, |node| {
        // A separator between elements can be text.
        let is_separable = node.parent().is_none_or(|it| it.kind() != "jsx_element");
        let has_code_on_line = !node.text().starts_with("(\n");
        if moves_to_next_line(node) || !is_separable || !has_code_on_line {
            return Some(false);
        }
        let previous = node.previous()?;
        // A first child follows what its parent, the node before it, follows.
        (previous.end() <= node.start())
            .then(|| starts_on_covered_line(f, node) && !is_first(previous))
    })
}

/// Whether a line break is between the start of `node` and that of the node before it.
fn starts_line(node: Node) -> bool {
    // Nodes come one after the other in the text, so asking each one reads each part of it once.
    let start = node.previous().map_or(0, |it| it.start());
    node.source()[start..node.start()].contains('\n')
}

/// Whether `node` is on the line that a comment such as `@ts-expect-error` or
/// `eslint-disable-next-line` covers, from which nothing may move.
fn is_covered_by_comment<'a>(f: &Formatter<'a>, node: Node<'a>) -> bool {
    if !has_covered_lines(f) {
        return false;
    }
    let has_break = |start: usize, end: usize| f.source()[start..end].contains('\n');
    let is_on_line = node.first_answer("is_covered_by_comment", Node::previous, |node| {
        if jsx::follows_directive(node) {
            return Some(true);
        }
        if moves_to_next_line(node) && !starts_line(first_comment_before(node)) {
            return Some(false);
        }
        match node.previous() {
            Some(comment) if comment.is_extra() => {
                if is_about_next_line(comment.text()) {
                    return Some(true);
                }
                (has_break(comment.end(), node.start()) && !starts_line(comment)).then_some(false)
            }
            _ => starts_line(node).then_some(false),
        }
    });
    is_on_line && !node.text().contains('\n')
}

/// Whether the file may have a comment that covers a line. Without one, no node needs an answer of
/// its own, which would take memory for each.
fn has_covered_lines(f: &Formatter) -> bool {
    f.tree.root().first_answer(
        "has_covered_lines",
        |_| None,
        |root| {
            let source = root.source();
            Some(source.contains("-disable-next-line") || source.contains("@ts-"))
        },
    )
}

/// Whether `node` gets a line of its own if it is not the first code on its line, because what it
/// is in goes on above or below that line.
fn moves_to_next_line(node: Node) -> bool {
    let is_candidate = match node.kind() {
        "}" | ")" | "]" => true,
        "{" | "," | ";" => false,
        _ => node.parent().is_some_and(|parent| {
            matches!(
                parent.kind(),
                "program"
                    | "statement_block"
                    | "class_body"
                    | "switch_body"
                    | "switch_case"
                    | "switch_default"
                    | "object"
                    | "object_pattern"
                    | "object_type"
                    | "interface_body"
                    | "enum_body"
            )
        }),
    };
    is_candidate
        && node.parent().is_some_and(|parent| {
            parent.first_answer("has_break", |_| None, |it| Some(it.text().contains('\n')))
        })
}

/// The first of the comments right before `node` on its line, or `node`.
fn first_comment_before(mut node: Node) -> Node {
    while let Some(comment) = node.previous().filter(|it| it.is_extra())
        && !node.source()[comment.start()..node.start()].contains('\n')
    {
        node = comment;
    }
    node
}

fn skip_if(condition: bool) -> Normalized<'static> {
    if condition {
        Normalized::Skip
    } else {
        Normalized::Keep
    }
}

/// Whether a comma follows an empty slot, which it is the only trace of.
fn is_hole(comma: Node) -> bool {
    if !comma
        .parent()
        .is_some_and(|parent| matches!(parent.kind(), "array" | "array_pattern"))
    {
        return false;
    }
    let mut previous = comma.previous();
    while let Some(node) = previous {
        if !node.is_extra() {
            return matches!(node.kind(), "[" | ",");
        }
        previous = node.previous();
    }
    false
}

/// Whether `node` is a lone semicolon among statements. One before a string has to stay, because
/// the string could become a directive.
fn is_removable(node: Node) -> bool {
    node.kind() == "empty_statement"
        && node.parent().is_some_and(|parent| {
            matches!(
                parent.kind(),
                "program" | "statement_block" | "switch_case" | "switch_default"
            )
        })
        && !node.next_sibling().is_some_and(|next| {
            next.first_answer("is_string_statement", Node::next_sibling, |next| {
                (!next.is_extra() && next.kind() != "empty_statement")
                    .then(|| is_string_statement(next))
            })
        })
}

fn is_string_statement(node: Node) -> bool {
    node.kind() == "expression_statement"
        && node
            .code_children()
            .next()
            .is_some_and(|value| value.kind() == "string")
}

fn is_field(node: Node, name: &str) -> bool {
    node.field_name() == Some(name)
}

/// The first named child in `field`. Grammars also give fields to punctuation.
fn child<'a>(node: Node<'a>, field: &str) -> Option<Node<'a>> {
    node.code_children().find(|child| is_field(*child, field))
}

fn has_token(node: Node, token: &str) -> bool {
    node.children()
        .any(|child| !child.is_named() && child.kind() == token)
}

fn has_comments<'a>(f: &Formatter<'a>, node: Node<'a>) -> bool {
    f.has_leading_comments(node) || f.has_trailing_comments(node) || f.has_dangling_comments(node)
}

/// Whether only what is in `node` is printed.
fn is_dropped(node: Node) -> bool {
    match node.kind() {
        "parenthesized_expression" => !parentheses::is_printed(node),
        "parenthesized_type" => !types::prints_parentheses(node),
        _ => types::is_single_operand(node),
    }
}

/// `node` without what is not printed around it.
fn without_dropped(mut node: Node) -> Node {
    while is_dropped(node)
        && let Some(inner) = node.code_children().next()
    {
        node = inner;
    }
    node
}

/// The expression or type in `node` without what is not printed around it, unless that has
/// comments.
fn bare<'a>(f: &Formatter<'a>, mut node: Node<'a>) -> Node<'a> {
    while is_dropped(node)
        && !has_comments(f, node)
        && let Some(inner) = node.code_children().next()
    {
        node = inner;
    }
    node
}

/// The expression in `node` without any parentheses, unless they have comments.
fn unparenthesized<'a>(f: &Formatter<'a>, mut node: Node<'a>) -> Node<'a> {
    while node.kind() == "parenthesized_expression"
        && !has_comments(f, node)
        && let Some(inner) = node.code_children().next()
        && !has_comments(f, inner)
    {
        node = inner;
    }
    node
}

/// Whether `node`, or the code that starts it, has a comment before it that ends its line.
fn starts_with_comment_line<'a>(f: &Formatter<'a>, node: Node<'a>) -> bool {
    let mut current = Some(node);
    while let Some(node) = current {
        if f.has_comment_line_before(node) {
            return true;
        }
        current = if is_dropped(node) {
            node.code_children().next()
        } else {
            node.first_child()
                .filter(|first| first.is_named() && first.start() == node.start())
        };
    }
    false
}

fn prints_dangling_comments(node: Node) -> bool {
    matches!(
        node.kind(),
        "program"
            | "statement_block"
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
            | "jsx_expression"
            | "switch_case"
            | "switch_default"
    )
}

// code-gauge-allow functionNcss -- one arm per kind of node
fn print<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    match node.kind() {
        "program" => statements::program(f, node),
        "statement_block" => statements::block(f, node),
        "expression_statement" => statements::expression_statement(f, node),
        "variable_declaration" | "lexical_declaration" | "using_declaration" => {
            statements::variables(f, node)
        }
        "if_statement" => statements::if_statement(f, node),
        "else_clause" => statements::else_clause(f, node),
        "for_statement" | "for_in_statement" => statements::for_statement(f, node),
        "for_clause" => statements::for_clause(f, node),
        "for_in_clause" => statements::for_in_clause(f, node),
        "while_statement" | "with_statement" => statements::while_statement(f, node),
        "do_statement" => statements::do_statement(f, node),
        "switch_statement" => statements::switch_statement(f, node),
        "switch_body" => statements::switch_body(f, node),
        "switch_case" | "switch_default" => statements::switch_case(f, node),
        "try_statement" => statements::try_statement(f, node),
        "catch_clause" => statements::catch_clause(f, node),
        "return_statement" | "throw_statement" => statements::return_statement(f, node),
        "break_statement" | "continue_statement" | "debugger_statement" => {
            f.concat([pieces(f, node), f.text(";")])
        }
        "empty_statement" => f.text(";"),
        "labeled_statement" => statements::labeled_statement(f, node),

        "import_statement" => modules::import_statement(f, node),
        "export_statement" => modules::export_statement(f, node),
        "import_clause" => modules::import_clause(f, node),
        "named_imports" | "export_clause" => modules::specifiers(f, node),
        "import_alias" => f.concat([pieces(f, node), f.text(";")]),
        "ambient_declaration" => modules::ambient_declaration(f, node),
        "module" | "internal_module" => modules::module(f, node),

        "function_declaration"
        | "generator_function_declaration"
        | "function_expression"
        | "generator_function"
        | "function_signature" => functions::function(f, node),
        "arrow_function" => functions::arrow(f, node, functions::ArrowPlace::Plain),
        "formal_parameters" => functions::parameters(f, node),
        "required_parameter" | "optional_parameter" => functions::parameter(f, node),
        "method_definition" | "method_signature" => functions::method(f, node),

        "class" | "class_declaration" | "abstract_class_declaration" => classes::class(f, node),
        "class_heritage" | "extends_clause" | "implements_clause" | "extends_type_clause" => {
            classes::heritage(f, node)
        }
        "class_body" => classes::body(f, node),
        "field_definition" => classes::field(f, node),
        "class_static_block" => {
            let body = child(node, "body");
            f.concat([f.text("static "), optional(f, body)])
        }
        "decorator" => pieces(f, node),

        "call_expression"
        | "member_expression"
        | "subscript_expression"
        | "non_null_expression" => calls::chain(f, node),
        "new_expression" => calls::new_expression(f, node),
        "arguments" => calls::arguments(f, node),

        "parenthesized_expression" => parentheses::parenthesized(f, node),
        "assignment_expression" | "augmented_assignment_expression" => {
            assignments::assignment_expression(f, node)
        }
        "variable_declarator" => assignments::declarator(f, node),
        "assignment_pattern" | "object_assignment_pattern" | "enum_assignment" => {
            assignments::default_value(f, node)
        }
        "pair" | "pair_pattern" => assignments::pair(f, node),
        "type_alias_declaration" => assignments::type_alias(f, node),

        "binary_expression" => operators::binary(f, node),
        "ternary_expression" | "conditional_type" => operators::conditional(f, node),
        "unary_expression" | "update_expression" => operators::unary(f, node),
        "sequence_expression" => operators::sequence(f, node),
        "as_expression" | "satisfies_expression" => pieces(f, node),
        "type_assertion" => pieces(f, node),

        "object" | "object_pattern" | "object_type" | "interface_body" => {
            expressions::object(f, node)
        }
        "array" | "array_pattern" | "tuple_type" => expressions::array(f, node),
        "computed_property_name" => pieces(f, node),
        "yield_expression" => {
            let keyword = if has_token(node, "*") {
                "yield*"
            } else {
                "yield"
            };
            match node.code_children().next() {
                Some(value) => f.concat([f.text(keyword), f.space(), f.node(value)]),
                None => f.text(keyword),
            }
        }
        "template_string" | "template_literal_type" => expressions::template(f, node),
        "template_substitution" | "template_type" => expressions::substitution(f, node),
        "string" if literals::is_key(node) => f.text(canonical_key(node)),
        "string" => f.literal(canonical_string(node)),
        "number" => f.text(canonical_number(node.text())),

        "jsx_element" | "jsx_self_closing_element" => jsx::element(f, node),
        "jsx_opening_element" => jsx::opening_element(f, node),
        "jsx_closing_element" | "jsx_namespace_name" => joined(f, node),
        "jsx_attribute" => joined(f, node),
        "jsx_expression" => jsx::expression(f, node),

        "interface_declaration" => classes::interface(f, node),
        "enum_declaration" => pieces(f, node),
        "enum_body" => expressions::enum_body(f, node),
        "type_arguments" => types::type_arguments(f, node),
        "type_annotation" => types::annotation(f, node),
        "union_type" => types::union(f, node),
        "intersection_type" => types::intersection(f, node),
        "parenthesized_type" => types::parenthesized(f, node),
        "function_type" | "constructor_type" | "call_signature" | "construct_signature" => {
            types::function_type(f, node)
        }
        "array_type" | "optional_type" | "lookup_type" => joined(f, node),

        _ if node.first_child().is_none() => f.literal(node.text()),
        "regex" | "optional_chain" => f.text(node.text()),
        _ => pieces(f, node),
    }
}

fn optional<'a>(f: &Formatter<'a>, node: Option<Node<'a>>) -> Doc {
    node.map_or(f.empty(), |node| f.node(node))
}

/// The children of `node` on one line, with the usual spaces around punctuation.
fn pieces<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let children = node
        .children()
        .filter(|child| !child.is_extra() && child.kind() != ";");
    join_pieces(f, children)
}

fn join_pieces<'a>(f: &Formatter<'a>, children: impl IntoIterator<Item = Node<'a>>) -> Doc {
    let mut parts = Vec::new();
    let mut previous: Option<Node> = None;
    for child in children {
        if let Some(previous) = previous
            && !sticks_to_next(previous)
            && !sticks_to_previous(child)
        {
            parts.push(f.space());
        }
        parts.push(if child.is_named() {
            f.node(child)
        } else {
            f.text(child.text())
        });
        previous = Some(child);
    }
    f.concat(parts)
}

/// The parts of `node` without spaces between them.
fn joined<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let parts = node.children().filter(|part| !part.is_extra()).map(|part| {
        if part.is_named() {
            f.node(part)
        } else {
            f.text(part.text())
        }
    });
    f.concat(parts.collect::<Vec<_>>())
}

fn sticks_to_next(node: Node) -> bool {
    if node.kind() == "type_arguments" {
        return node
            .parent()
            .is_some_and(|parent| parent.kind() == "type_assertion");
    }
    !node.is_named()
        && (matches!(node.kind(), "(" | "[" | "<" | "..." | "." | "@" | "!" | "*")
            && !is_star_import(node)
            || node.kind() == "?" && node.parent().is_some_and(|p| p.kind() == "flow_maybe_type")
            || node.kind() == ">" && node.parent().is_some_and(|p| p.kind() == "type_assertion")
            || is_sign(node))
}

fn is_star_import(node: Node) -> bool {
    node.kind() == "*"
        && node.parent().is_some_and(|parent| {
            matches!(
                parent.kind(),
                "namespace_import" | "namespace_export" | "export_statement"
            )
        })
}

/// Whether `node` is the sign of `-readonly` in a mapped type or of a literal type.
fn is_sign(node: Node) -> bool {
    matches!(node.kind(), "-" | "+")
        && node
            .parent()
            .is_some_and(|parent| matches!(parent.kind(), "index_signature" | "unary_expression"))
}

fn sticks_to_previous(node: Node) -> bool {
    if node.is_named() {
        return matches!(
            node.kind(),
            "type_annotation"
                | "asserts_annotation"
                | "type_predicate_annotation"
                | "omitting_type_annotation"
                | "adding_type_annotation"
                | "opting_type_annotation"
                | "type_arguments"
                | "type_parameters"
                | "formal_parameters"
        ) || node.kind() == "arguments";
    }
    matches!(
        node.kind(),
        ")" | "]" | ">" | "," | "." | "?" | ":" | "!" | "("
    )
}
