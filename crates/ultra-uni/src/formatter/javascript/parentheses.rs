//! Which parentheses around expressions are printed.

// code-gauge-allow-file fileNcss -- one table of rules that refer to each other

use super::{child, comments, has_token, is_field, lists, oxfmt};
use crate::{
    formatter::{Doc, Formatter},
    syntax::Node,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Parentheses {
    /// The code means something else without them, in a way that the syntax tree does not show.
    Meaningful,
    /// They are always printed: either the tree needs them, or the reader does.
    Helpful,
    Redundant,
}

use Parentheses::{Helpful, Meaningful, Redundant};

/// How tightly an expression binds.
mod level {
    pub const SEQUENCE: u8 = 0;
    pub const ASSIGNMENT: u8 = 1;
    pub const TERNARY: u8 = 2;
    /// Binary operators take the levels from here.
    pub const BINARY: u8 = 3;
    pub const UNARY: u8 = 20;
    pub const UPDATE: u8 = 21;
    pub const CALL: u8 = 22;
}

/// The printed form of a pair of parentheses in the source.
pub fn parenthesized<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    if is_syntax(node) {
        let content = super::optional(f, node.code_children().next());
        let annotation = node
            .children()
            .find(|child| is_field(*child, "type"))
            .map_or(f.empty(), |annotation| f.node(annotation));
        return f.concat([f.text("("), content, annotation, f.text(")")]);
    }
    let Some(inner) = node.code_children().next() else {
        return f.text(node.text());
    };
    let doc = f.node(inner);
    if protects_line(node) && node.text().contains('\n') {
        f.broken_group(lists::bracketed(f, f.text("("), doc, f.text(")")))
    } else if !is_printed(node) {
        doc
    } else if super::has_comments(f, super::without_dropped(inner))
        || f.oxfmt() && is_cast(node) && !matches!(innermost(inner).kind(), "object" | "array")
    {
        lists::parenthesized(f, doc)
    } else {
        wrap(f, node, doc)
    }
}

/// Puts `doc`, the printed form of `node`, in parentheses.
pub fn wrap<'a>(f: &Formatter<'a>, node: Node<'a>, doc: Doc) -> Doc {
    if f.oxfmt() {
        let inner = innermost(node);
        return if oxfmt::breaks_with_outer_await(inner) {
            lists::bracketed(f, f.text("("), doc, f.text(")"))
        } else if oxfmt::indents_in_parentheses(inner) {
            lists::parenthesized(f, doc)
        } else {
            f.concat([f.text("("), doc, f.text(")")])
        };
    }
    let hugs = matches!(
        innermost(node).kind(),
        "function_expression"
            | "generator_function"
            | "arrow_function"
            | "class"
            | "object"
            | "call_expression"
            | "await_expression"
            | "assignment_expression"
            | "augmented_assignment_expression"
    );
    let is_operand = node
        .parent()
        .is_some_and(|parent| parent.kind() == "binary_expression");
    if !is_operand && !hugs {
        return lists::parenthesized(f, doc);
    }
    f.concat([f.text("("), doc, f.text(")")])
}

/// Whether the `oxfmt` profile puts `node` in parentheses although it may have none in the source.
pub fn oxfmt_adds(node: Node) -> bool {
    if oxfmt_marks(node) && node.parent().is_none_or(|parent| !is_ordinary(parent)) {
        return !has_cast_comment(node);
    }
    let await_value = node.kind() == "await_expression";
    let is_spread_value = matches!(node.kind(), "yield_expression" | "type_assertion");
    let is_element = super::jsx::is_element(node);
    let is_nullish = node.kind() == "binary_expression" && operator(node) == "??";
    let is_choice = is_type_operation(node.kind()) || is_nullish;
    if !(await_value || is_choice || is_spread_value || is_element) {
        return false;
    }
    let operand = outermost(node);
    !has_cast_comment(operand)
        && operand.parent().is_some_and(|parent| match parent.kind() {
            "ternary_expression" if is_field(operand, "condition") => await_value || is_nullish,
            "ternary_expression" => is_choice,
            "spread_element" => await_value || is_spread_value,
            "as_expression" | "satisfies_expression" => await_value || is_element,
            "sequence_expression" => is_element,
            "type_assertion" => node.kind() == "type_assertion",
            _ => false,
        })
}

/// Whether the `oxfmt` profile has parentheses around `node`, an assignment or a sequence, only to
/// show that it is not a mistake.
fn oxfmt_marks(node: Node) -> bool {
    let is_sequence = node.kind() == "sequence_expression";
    let is_assignment = matches!(
        node.kind(),
        "assignment_expression" | "augmented_assignment_expression"
    );
    if !is_sequence && !is_assignment {
        return false;
    }
    let operand = outermost(node);
    operand.parent().is_some_and(|parent| match parent.kind() {
        "expression_statement" => is_sequence,
        "for_statement" | "for_clause" => is_assignment && is_field(operand, "condition"),
        "sequence_expression" => {
            let outer = outermost(parent);
            is_assignment
                && !outer
                    .parent()
                    .is_some_and(|owner| matches!(owner.kind(), "for_statement" | "for_clause"))
        }
        "for_in_statement" | "for_in_clause" => is_field(operand, "right"),
        kind => delimits_value(kind),
    })
}

/// Whether what a `kind` of node has around its value keeps any expression apart from the others.
fn delimits_value(kind: &str) -> bool {
    matches!(
        kind,
        "parenthesized_expression"
            | "ternary_expression"
            | "arrow_function"
            | "subscript_expression"
            | "return_statement"
            | "throw_statement"
            | "arguments"
            | "array"
            | "pair"
            | "variable_declarator"
            | "assignment_pattern"
            | "object_assignment_pattern"
            | "field_definition"
            | "required_parameter"
            | "optional_parameter"
            | "enum_assignment"
            | "computed_property_name"
            | "template_substitution"
            | "yield_expression"
            | "jsx_expression"
            | "export_statement"
    )
}

/// Whether the safety check compares the parentheses `node` in the output of the `oxfmt` profile.
pub fn oxfmt_keeps(node: Node) -> bool {
    is_kept(node) && !(is_ordinary(node) && oxfmt_marks(innermost(node)))
}

/// Whether `node`, which has no parentheses in the source, gets them.
pub fn adds(node: Node) -> bool {
    node.kind() != "parenthesized_expression"
        && level_of(node).is_some()
        && !is_doubled(node)
        && need(node) != Redundant
        && !has_cast_comment(node)
}

/// Whether the parentheses `node` are in the output.
pub fn is_printed(node: Node) -> bool {
    is_syntax(node)
        || is_cast(node)
        || protects_line(node)
        || !is_doubled(node) && need(innermost(node)) != Redundant
}

pub(super) fn wraps_multiline_value(node: Node) -> bool {
    super::jsx::is_element(node) || protects_line(node)
}

pub(super) fn protects_line(node: Node) -> bool {
    if node.kind() != "parenthesized_expression" {
        return false;
    }
    node.children().any(|child| {
        if !child.is_extra() || comments::directive(child) != Some(false) {
            return false;
        }
        let outer_breaks = node.parent().is_some_and(|parent| {
            matches!(parent.kind(), "arguments" | "array" | "jsx_expression")
        });
        !outer_breaks || !comments::is_line_comment(child) && node.text().contains('\n')
    })
}

/// Whether the safety check compares the parentheses `node`.
pub fn is_kept(node: Node) -> bool {
    is_syntax(node) || is_cast(node) || !is_doubled(node) && need(innermost(node)) == Meaningful
}

/// Whether `node` is in parentheses that make its own ones superfluous.
fn is_doubled(node: Node) -> bool {
    // ESLint's `no-sequences` takes the second pair in `() => ((a, b))` as a sign of intent, because
    // the syntax needs the first one.
    let is_intended = |parentheses: Node| {
        parentheses
            .parent()
            .is_some_and(|owner| owner.kind() == "arrow_function")
            && is_ordinary(node)
            && innermost(node).kind() == "sequence_expression"
    };
    node.parent()
        .is_some_and(|parent| is_ordinary(parent) && !is_intended(parent))
}

/// Parentheses that are only for grouping.
fn is_ordinary(node: Node) -> bool {
    node.kind() == "parenthesized_expression" && !is_syntax(node)
}

/// The same without those that give their content a type.
pub fn is_grouping(node: Node) -> bool {
    is_ordinary(node) && !is_cast(node)
}

/// Parentheses that belong to the syntax around them, as in `if (a)`.
fn is_syntax(node: Node) -> bool {
    let kind = node.parent().map_or("", Node::kind);
    match kind {
        "if_statement" | "while_statement" | "do_statement" => is_field(node, "condition"),
        "switch_statement" => is_field(node, "value"),
        "with_statement" => is_field(node, "object"),
        "decorator" => true,
        _ => {
            node.kind() == "parenthesized_expression"
                && node.children().any(|child| is_field(child, "type"))
        }
    }
}

/// Whether a JSDoc comment gives the parenthesized expression `node` a type.
fn is_cast(node: Node) -> bool {
    node.kind() == "parenthesized_expression" && has_cast_comment(node)
}

fn has_cast_comment(node: Node) -> bool {
    let mut previous = node.previous();
    while let Some(before) = previous {
        if before.is_extra() {
            let text = before.text();
            if text.starts_with("/**")
                && text.split('@').skip(1).any(|tag| {
                    matches!(
                        tag.split_once(|c: char| c == '{' || c.is_whitespace()),
                        Some(("type" | "satisfies", _))
                    )
                })
            {
                return true;
            }
        } else if before.start() != node.start() {
            return false;
        }
        previous = before.previous();
    }
    false
}

/// What `node` is in, apart from parentheses around it.
pub fn context(node: Node) -> Option<Node> {
    let mut parent = node.parent();
    while let Some(owner) = parent.filter(|owner| is_ordinary(*owner)) {
        parent = owner.parent();
    }
    parent
}

pub(super) fn innermost(mut node: Node) -> Node {
    while is_ordinary(node)
        && let Some(inner) = node.code_children().next()
        && !is_cast(inner)
    {
        node = inner;
    }
    node
}

/// The last of the parentheses around `node`, or `node`.
pub fn outermost(mut node: Node) -> Node {
    while let Some(parent) = node.parent().filter(|parent| is_ordinary(*parent)) {
        node = parent;
    }
    node
}

/// Whether `node` needs parentheses, whether or not it has them.
// code-gauge-allow functionNcss -- one arm per kind of parent
// code-gauge-allow functionCognitiveComplexity -- one arm per kind of parent
fn need(node: Node) -> Parentheses {
    let child = outermost(node);
    let (Some(parent), Some(level)) = (child.parent(), level_of(node)) else {
        return Redundant;
    };
    let is_parenthesized = child.index() != node.index();
    let kind = node.kind();
    if is_parenthesized && (exposes_in(node) || hides_declaration(node, child, parent)) {
        return Meaningful;
    }
    if starts_statement(node, child) {
        return Helpful;
    }
    let helpful = |condition: bool| if condition { Helpful } else { Redundant };
    let kept = |condition: bool| {
        if condition {
            keep(is_parenthesized)
        } else {
            Redundant
        }
    };
    let is_sequence = level == level::SEQUENCE;
    // `if ((a = b))` tells readers and linters that the assignment is not a mistyped comparison, and
    // `return (a, b)` that the comma is intended. Adding such parentheses would hide mistakes.
    let states_intent = is_sequence || level == level::ASSIGNMENT && !is_arrow_or_yield(kind);
    match parent.kind() {
        "expression_statement" if kind == "string" || is_sequence => keep(is_parenthesized),
        "expression_statement" => Redundant,
        "binary_expression" => in_binary(node, child, parent, level),
        "unary_expression" => helpful(
            level < level::UNARY || kind == "await_expression" || is_same_sign(node, parent),
        ),
        "await_expression" | "type_assertion" | "update_expression" => {
            helpful(level < level::UNARY)
        }
        "as_expression" | "satisfies_expression" => {
            helpful(level < level::UNARY && !is_type_operation(kind))
        }
        "call_expression"
        | "member_expression"
        | "subscript_expression"
        | "non_null_expression"
        | "instantiation_expression"
        | "new_expression"
            if is_target(child) =>
        {
            in_target(node, child, parent, level)
        }
        "spread_element" => helpful(level < level::UNARY && !is_arrow_or_yield(kind)),
        "ternary_expression" if is_field(child, "condition") => {
            helpful(level <= level::TERNARY || is_type_operation(kind))
        }
        "for_in_statement" | "for_in_clause" => kept(is_field(child, "left") || states_intent),
        "class_heritage" | "extends_clause" => {
            // `extends B<T>` has the arguments in the clause, not in an expression.
            kept(
                level < level::CALL
                    || matches!(
                        kind,
                        "object" | "function_expression" | "instantiation_expression"
                    ),
            )
        }
        "assignment_expression" | "augmented_assignment_expression" if is_field(child, "left") => {
            keep(is_parenthesized)
        }
        "for_statement" | "for_clause" if !is_field(child, "condition") => Redundant,
        "sequence_expression" if is_sequence => Redundant,
        "assignment_expression"
        | "augmented_assignment_expression"
        | "sequence_expression"
        | "for_statement"
        | "for_clause" => kept(states_intent),
        kind if delimits_value(kind) => kept(states_intent),
        _ => keep(is_parenthesized),
    }
}

/// Keeps parentheses in places that no rule covers.
fn keep(is_parenthesized: bool) -> Parentheses {
    if is_parenthesized {
        Meaningful
    } else {
        Redundant
    }
}

fn is_arrow_or_yield(kind: &str) -> bool {
    matches!(kind, "arrow_function" | "yield_expression")
}

fn is_type_operation(kind: &str) -> bool {
    matches!(kind, "as_expression" | "satisfies_expression")
}

/// The binding level of an expression, or `None` for a node that never takes parentheses.
fn level_of(node: Node) -> Option<u8> {
    Some(match node.kind() {
        "sequence_expression" => level::SEQUENCE,
        "assignment_expression"
        | "augmented_assignment_expression"
        | "arrow_function"
        | "yield_expression" => level::ASSIGNMENT,
        "ternary_expression" => level::TERNARY,
        "binary_expression" => level::BINARY + precedence(operator(node)),
        "as_expression" | "satisfies_expression" => level::BINARY + precedence("<"),
        "unary_expression" | "await_expression" | "type_assertion" => level::UNARY,
        "update_expression" => level::UPDATE,
        "call_expression"
        | "member_expression"
        | "subscript_expression"
        | "non_null_expression"
        | "instantiation_expression"
        | "new_expression"
        | "function_expression"
        | "generator_function"
        | "class"
        | "object"
        | "array"
        | "string"
        | "template_string"
        | "number"
        | "regex"
        | "identifier"
        | "this"
        | "super"
        | "true"
        | "false"
        | "null"
        | "undefined"
        | "meta_property"
        | "jsx_element"
        | "jsx_self_closing_element"
        | "parenthesized_expression" => level::CALL,
        _ => return None,
    })
}

pub fn operator<'a>(node: Node<'a>) -> &'a str {
    node.children()
        .find(|child| is_field(*child, "operator"))
        .map_or("", Node::text)
}

fn precedence(operator: &str) -> u8 {
    match operator {
        "??" => 0,
        "||" => 1,
        "&&" => 2,
        "|" => 3,
        "^" => 4,
        "&" => 5,
        "==" | "===" | "!=" | "!==" => 6,
        "<" | "<=" | ">" | ">=" | "in" | "instanceof" => 7,
        "<<" | ">>" | ">>>" => 8,
        "+" | "-" => 9,
        "*" | "/" | "%" => 10,
        _ => 11,
    }
}

/// Whether `a inner b outer c` reads well without parentheses around `a inner b`.
pub fn is_flat_pair(outer: &str, inner: &str) -> bool {
    if precedence(outer) != precedence(inner) {
        return false;
    }
    match precedence(outer) {
        // `**` groups to the right, and chains of comparisons and shifts are rarely meant.
        11 | 6 | 8 => false,
        10 => outer == inner && outer != "%",
        _ => true,
    }
}

// code-gauge-allow functionCognitiveComplexity -- flat list of the pairs of operators that need parentheses
fn in_binary(node: Node, child: Node, parent: Node, level: u8) -> Parentheses {
    let outer = operator(parent);
    let is_left = is_field(child, "left");
    let kind = node.kind();
    if is_left && is_marked_operand(node, outer) {
        return keep(child.index() != node.index());
    }
    if kind != "binary_expression" {
        return if outer == "**" && is_left && level == level::UNARY {
            Meaningful
        } else if level < level::BINARY || kind == "await_expression" || is_type_operation(kind) {
            Helpful
        } else {
            Redundant
        };
    }
    let inner = operator(node);
    let (outer_level, inner_level) = (precedence(outer), precedence(inner));
    if outer == "??" && matches!(inner, "||" | "&&") || inner == "??" && outer != "??" {
        return Meaningful;
    }
    let is_helpful = if inner_level == outer_level {
        if is_left {
            !is_flat_pair(outer, inner)
        } else {
            outer != "**"
        }
    } else {
        let is_bitwise = matches!(outer, "|" | "^" | "&" | "<<" | ">>" | ">>>");
        inner_level < outer_level
            || is_bitwise
            || outer == "||" && inner == "&&"
            || inner == "%" && matches!(outer, "+" | "-")
    };
    if is_helpful { Helpful } else { Redundant }
}

/// Whether parentheses around `node`, the left operand of `outer`, tell readers and linters that it
/// is not a mistake, as in `(a < b) < c`, `(!a) in b`, and `(a!) == b`.
fn is_marked_operand(node: Node, outer: &str) -> bool {
    let is_equality = |operator: &str| precedence(operator) == precedence("==");
    let is_relation = |operator: &str| precedence(operator) == precedence("<");
    if !is_equality(outer) && !is_relation(outer) {
        return false;
    }
    let is_like_outer = match node.kind() {
        "binary_expression" => {
            let inner = operator(node);
            is_equality(outer) && is_equality(inner) || is_relation(outer) && is_relation(inner)
        }
        "unary_expression" => operator(node) == "!",
        _ => false,
    };
    is_like_outer
        || node.text().ends_with('!') && matches!(outer, "==" | "===" | "in" | "instanceof")
}

/// Whether `node` is what its parent calls, constructs, or takes a member of.
fn is_target(node: Node) -> bool {
    match node.parent().map_or("", Node::kind) {
        "call_expression" => is_field(node, "function"),
        "new_expression" => is_field(node, "constructor"),
        "member_expression" | "subscript_expression" => is_field(node, "object"),
        "non_null_expression" => true,
        "instantiation_expression" => node.field_name().is_none(),
        _ => false,
    }
}

fn in_target(node: Node, child: Node, parent: Node, level: u8) -> Parentheses {
    let is_parenthesized = child.index() != node.index();
    if is_parenthesized && has_in_chain(node, |link| has_child(link, "optional_chain")) {
        return Meaningful;
    }
    let is_member = matches!(parent.kind(), "member_expression" | "subscript_expression");
    let is_helpful = match node.kind() {
        "function_expression" | "generator_function" | "class" => {
            !is_member && parent.kind() != "non_null_expression"
        }
        "number" => parent.kind() == "member_expression",
        "jsx_element" | "jsx_self_closing_element" => true,
        _ => {
            level < level::CALL
                || is_parenthesized
                    && has_in_chain(node, |link| link.kind() == "call_expression")
                    && is_constructor(child)
                || is_parenthesized && node.kind() == "instantiation_expression"
        }
    };
    if is_helpful { Helpful } else { Redundant }
}

/// Whether `node` is, or starts, what `new` applies to, as in `new (f()).A()`.
fn is_constructor(mut node: Node) -> bool {
    while let Some(parent) = node.parent() {
        match parent.kind() {
            "parenthesized_expression" => {}
            _ if !is_target(node) => return false,
            "new_expression" => return true,
            "member_expression" | "subscript_expression" | "non_null_expression" => {}
            _ => return false,
        }
        node = parent;
    }
    false
}

fn has_child(node: Node, field: &str) -> bool {
    child(node, field).is_some()
}

/// Whether `test` holds for `node` or for what its members and calls start with, up to inner
/// parentheses, which are judged on their own. So deeply nested code is not searched repeatedly.
fn has_in_chain(node: Node, test: impl Fn(Node) -> bool) -> bool {
    let mut current = Some(node);
    while let Some(link) = current {
        if test(link) {
            return true;
        }
        current = match link.kind() {
            "call_expression" => child(link, "function"),
            "member_expression" | "subscript_expression" => child(link, "object"),
            "non_null_expression" => link.code_children().next(),
            _ => None,
        };
    }
    false
}

/// Whether both operators of `+(+a)` would read as one.
fn is_same_sign(node: Node, parent: Node) -> bool {
    let (outer, inner) = (operator(parent), operator(node));
    matches!(outer, "+" | "-")
        && inner.starts_with(outer)
        && match node.kind() {
            "unary_expression" => true,
            "update_expression" => node
                .first_child()
                .is_some_and(|first| is_field(first, "operator")),
            _ => false,
        }
}

/// At the start of a statement TypeScript reads `type satisfies never` as a type
/// declaration, even though the grammar accepts it as an expression.
fn hides_declaration(node: Node, child: Node, parent: Node) -> bool {
    if !is_type_operation(node.kind())
        && !(node.kind() == "identifier" && is_type_operation(parent.kind()))
    {
        return false;
    }
    let starts_with_keyword = node.first_answer(
        "starts_with_declaration_keyword",
        |node| node.code_children().next(),
        |node| match node.kind() {
            "as_expression" | "satisfies_expression" | "parenthesized_expression" => None,
            "identifier" => Some(matches!(
                node.text(),
                "type" | "module" | "namespace" | "using"
            )),
            _ => Some(false),
        },
    );
    starts_with_keyword
        && child.first_answer("starts_expression_statement", Node::parent, |node| {
            let parent = node.parent()?;
            if parent.kind() == "expression_statement" {
                return Some(true);
            }
            (parent.start() != node.start()).then_some(false)
        })
}

/// Whether `node`, in the parentheses `child` if it has any, would start a statement, or the body
/// of an arrow function, that then reads as something else.
// code-gauge-allow functionNcss -- one arm per kind of parent
fn starts_statement(node: Node, child: Node) -> bool {
    let is_object = match node.kind() {
        "object" => true,
        "assignment_expression"
            if node
                .first_child()
                .is_some_and(|left| left.kind() == "object_pattern") =>
        {
            true
        }
        "function_expression" | "generator_function" | "class" => false,
        _ => return false,
    };
    let is_parenthesized = child.index() != node.index();
    let mut current = child;
    let mut is_direct = true;
    while let Some(parent) = current.parent() {
        match parent.kind() {
            "expression_statement" => return true,
            "arrow_function" => return is_object && is_field(current, "body"),
            "export_statement" => {
                return !is_object
                    && is_field(current, "value")
                    && (!is_direct || is_parenthesized);
            }
            "parenthesized_expression" if is_ordinary(parent) => {
                if is_printed(parent) {
                    return false;
                }
            }
            _ if parent.start() != current.start()
                && !parent
                    .first_child()
                    .is_some_and(|first| first.index() == current.index()) =>
            {
                return false;
            }
            _ if adds(parent) => return false,
            _ => is_direct = false,
        }
        current = parent;
    }
    false
}

/// Whether removing the parentheses around `node` would expose an `in` to the head of a `for`.
fn exposes_in(node: Node) -> bool {
    has_in(node)
        && node.first_answer("exposes_in", Node::parent, |node| {
            let kind = node.parent()?.kind();
            if matches!(kind, "for_statement" | "for_clause") {
                return Some(is_field(node, "initializer"));
            }
            let is_enclosed = kind.ends_with("_statement")
                || matches!(
                    kind,
                    "program" | "statement_block" | "arguments" | "array" | "object" | "class_body"
                );
            is_enclosed.then_some(false)
        })
}

fn has_in(node: Node) -> bool {
    let mut stack = vec![node];
    while let Some(node) = stack.pop() {
        if node.kind() == "binary_expression" && has_token(node, "in") {
            return true;
        }
        // Brackets keep what is in them away from the `for`. Inner parentheses do so as well,
        // because they stay if they have an `in`.
        if !matches!(
            node.kind(),
            "statement_block"
                | "class_body"
                | "formal_parameters"
                | "arguments"
                | "object"
                | "array"
                | "template_string"
                | "parenthesized_expression"
        ) {
            stack.extend(node.code_children());
        }
    }
    false
}
