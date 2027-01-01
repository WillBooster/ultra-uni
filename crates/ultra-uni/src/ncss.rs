//! Non-commenting source statements: one per declaration, statement, and clause.

use tree_sitter::{Node, TreeCursor};

use crate::functions::function_body;
use crate::language::Profile;
use crate::metrics::Step;
use crate::tree::first_code_child;

/// The statements that the node of `current` itself counts as. `path` holds its ancestors. An
/// `else` counts where its token is scored.
pub fn count(
    current: &Step,
    cursor: &TreeCursor,
    path: &[Step],
    source: &str,
    profile: &Profile,
) -> u32 {
    let node = current.node;
    let kind = current.kind;
    // C#'s grammar makes every directive an extra.
    let is_extra = current.extra && kind != "preproc_define";
    if is_extra || is_for_header(cursor, path) || is_bare_block(node, kind) {
        return 0;
    }
    let counts = (current.category.statement && declares(node, kind, path, profile))
        || is_statement_by_position(current, cursor, path, profile)
        || is_statement_by_context(current, cursor, path)
        || is_directive_statement(node, kind, source, profile);
    u32::from(counts)
        // Rust keeps the `if` of an `else if` in the clause of the `else`.
        + u32::from(kind == "else_clause" && node.child_by_field_name("condition").is_some())
}

/// Whether the node is an `#include` or a `#define`. The C++ grammar gives those in the
/// body of a class or an enumeration the kind of an unknown directive.
pub fn is_directive_statement(node: Node, kind: &str, source: &str, profile: &Profile) -> bool {
    match kind {
        "preproc_call" => node.child_by_field_name("directive").is_some_and(|name| {
            let name = source[name.byte_range()].trim_start_matches('#').trim();
            matches!(name, "include" | "define")
        }),
        kind => kind.starts_with("preproc_") && profile.statements.contains(&kind),
    }
}

/// Whether the node is Rust's statement around a block that only limits a scope.
fn is_bare_block(node: Node, kind: &str) -> bool {
    let mut expression = (kind == "expression_statement")
        .then(|| node.child(0))
        .flatten();
    while let Some(attributed) = expression.filter(|it| it.kind() == "attributed_expression") {
        expression = attributed.child_by_field_name("value");
    }
    expression.is_some_and(|expression| expression.kind() == "block")
}

/// Whether a node of a statement kind declares or does something of its own.
fn declares(node: Node, kind: &str, path: &[Step], profile: &Profile) -> bool {
    match kind {
        // `struct S { int x; }` and the forward declaration `struct S;`, but not the reference to
        // a type in `struct S s;`.
        "struct_specifier" | "enum_specifier" | "union_specifier" | "class_specifier" => {
            node.child_by_field_name("body").is_some()
                || path.last().is_some_and(|parent| {
                    parent.kind.starts_with("preproc_")
                        || matches!(
                            parent.kind,
                            "translation_unit"
                                | "compound_statement"
                                | "declaration_list"
                                | "linkage_specification"
                                | "template_declaration"
                        )
                })
        }
        // `try (r)` closes a variable declared before.
        "resource" => node.child_by_field_name("name").is_some(),
        // `get;` and `private set` belong to the declaration of the property.
        "accessor_declaration" | "getter" | "setter" | "property_hook" => {
            function_body(node).is_some()
        }
        // Haskell's grammar names function types `function` as well as function declarations.
        "function" => node.child_by_field_name("result").is_none(),
        // Haskell's grammar also uses the kind for `e :: T` in expressions, patterns, and kinds. A
        // foreign declaration owns its signature.
        "signature" => {
            (node.child_by_field_name("name").is_some()
                || node.child_by_field_name("names").is_some())
                && !path
                    .last()
                    .is_some_and(|parent| parent.kind.starts_with("foreign_"))
        }
        // `declare const x` and Zig's `defer f();` are the one statement they start, unlike
        // `declare global { }` and `defer { }`.
        "ambient_declaration"
        | "comptime_statement"
        | "nosuspend_statement"
        | "suspend_statement"
        | "defer_statement"
        | "errdefer_statement" => {
            let mut cursor = node.walk();
            !node
                .named_children(&mut cursor)
                .any(|child| profile.statements.contains(&child.kind()))
        }
        // C's empty statement, unless its `;` ends a statement that the parser could not read.
        "expression_statement" => {
            node.child(0).is_some_and(|child| child.kind() != ";")
                || path.last().is_some_and(|parent| parent.follows_error)
        }
        // `struct { int x; };` in a class is the declaration of that type alone.
        "field_declaration" => {
            node.child_by_field_name("declarator").is_some()
                || (node.child_by_field_name("type"))
                    .is_none_or(|kind| kind.child_by_field_name("body").is_none())
        }
        // `export const x = 1` is the one statement it exports.
        "export_statement" => node
            .child_by_field_name("declaration")
            .is_none_or(|declaration| {
                declaration.kind() != "ambient_declaration"
                    && !profile.statements.contains(&declaration.kind())
            }),
        _ => true,
    }
}

/// The parts of a `for` header belong to the loop, even where the grammar makes them statements.
fn is_for_header(cursor: &TreeCursor, path: &[Step]) -> bool {
    let Some(parent) = path.last() else {
        return false;
    };
    match parent.kind {
        "for_statement" | "for_clause" | "for_range_loop" => matches!(
            cursor.field_name(),
            Some("init" | "initializer" | "condition" | "update" | "increment")
        ),
        "init_statement" => path.len() > 1 && path[path.len() - 2].kind == "for_range_loop",
        _ => false,
    }
}

/// Whether the node is a statement because it stands where statements do, for grammars that give
/// statements no kind of their own.
fn is_statement_by_position(
    current: &Step,
    cursor: &TreeCursor,
    path: &[Step],
    profile: &Profile,
) -> bool {
    if profile.uncounted.contains(&current.kind)
        // A Kotlin lambda holds statements, and is itself an expression.
        || (profile.statement_lists.contains(&current.kind) && current.kind != "lambda_literal")
    {
        return false;
    }
    path.last()
        .is_some_and(|parent| profile.statement_lists.contains(&parent.holder))
        // A body without braces is the one statement that braces would hold.
        || path
            .last()
            .is_some_and(|parent| profile.bare_bodies.contains(&parent.kind))
            && matches!(
                cursor.field_name(),
                Some("consequence" | "alternative" | "body")
            )
        // Ruby's `(x = 1) if a`.
        || matches!(
            path,
            [.., owner, parentheses] if parentheses.kind == "parenthesized_statements"
                && profile.bare_bodies.contains(&owner.kind)
                && owner.node.child_by_field_name("body") == Some(parentheses.node)
        )
}

/// Whether a node of `kind` holds statements, or members of a type, in the place of the node around it.
pub fn is_transparent(kind: &str) -> bool {
    matches!(
        kind,
        "parenthesized_statements"
            | "attributed_declaration"
            | "intersection_type"
            | "union_type"
            | "parenthesized_type"
    )
}

// code-gauge-allow functionNcss -- one arm per place where a grammar gives a statement no kind of its own.
fn is_statement_by_context(current: &Step, cursor: &TreeCursor, path: &[Step]) -> bool {
    let node = current.node;
    let Some(parent) = path.last() else {
        return false;
    };
    let ancestor = |distance: usize| {
        path.len()
            .checked_sub(distance)
            .map_or("", |index| path[index].kind)
    };
    match (parent.kind, current.kind) {
        // Java's instance initializer.
        ("class_body" | "enum_body_declarations", "block") => true,
        (
            "interface_body",
            "property_signature"
            | "method_signature"
            | "index_signature"
            | "construct_signature"
            | "call_signature",
        )
        | ("class_body", "method_signature" | "index_signature") => true,
        // `type A = B & { x: number }` declares what an interface does.
        (
            "object_type",
            "property_signature"
            | "method_signature"
            | "index_signature"
            | "construct_signature"
            | "call_signature",
        ) => path.len() > 1 && path[path.len() - 2].holder == "type_alias_declaration",
        ("match_arm", kind) => kind != "block" && cursor.field_name() == Some("value"),
        // Ruby's `def f(x) = x`.
        ("method" | "singleton_method", kind) => {
            kind != "body_statement" && cursor.field_name() == Some("body")
        }
        ("friend_declaration", _) => false,
        (_, "friend_declaration") => first_code_child(node)
            .is_none_or(|child| !matches!(child.kind(), "declaration" | "function_definition")),
        (_, "macro_invocation") => {
            let holder = if parent.kind == "attributed_declaration" {
                ancestor(2)
            } else {
                parent.kind
            };
            matches!(holder, "source_file" | "declaration_list")
        }
        // The members of a Go type, and not those of a type written inside another declaration.
        ("field_declaration_list", "field_declaration") => {
            ancestor(2) == "struct_type" && matches!(ancestor(3), "type_spec" | "type_alias")
        }
        ("interface_type", "method_elem" | "type_elem") => {
            matches!(ancestor(2), "type_spec" | "type_alias")
        }
        // Dunlin's parameters have the same kind as the fields of a structure.
        ("struct_declaration", "field") => true,
        // The fields of a Zig container, and not the names of an enumeration.
        (kind, "container_field") => kind != "enum_declaration",
        // Dart's `int f() => 1`, whose expression is the one statement that braces would hold.
        (
            "function_declaration" | "method_declaration" | "local_function_declaration",
            "function_body",
        ) => node.child(0).is_some_and(|token| token.kind() == "=>"),
        ("try_statement", "block") => is_dart_handler(cursor, parent),
        _ => false,
    }
}

/// Whether the node is the body of a Dart exception handler, whose `on` type and `catch` clause
/// the grammar keeps as siblings of its block.
pub fn is_dart_handler(cursor: &TreeCursor, parent: &Step) -> bool {
    parent.kind == "try_statement"
        && cursor.node().kind() == "block"
        && cursor.field_name() != Some("body")
}
