//! Which nodes are functions, and their bodies and names.

use std::ops::Range;

use tree_sitter::Node;

use crate::language::Profile;
use crate::tree::first_code_child;

/// `parent` is the kind of the node's parent, which tells apart the kinds that are functions only
/// in some places.
pub fn is_function(node: Node, kind: &str, parent: Option<&str>, profile: &Profile) -> bool {
    profile.functions.contains(&kind)
        && match kind {
            // The lambda that the block belongs to is the function.
            "block" | "do_block" => parent != Some("lambda"),
            // Haskell's grammar names function types `function` as well as function declarations.
            "function" => node.child_by_field_name("result").is_none(),
            // A Haskell binding without parameters can be a function written point-free or an
            // action such as `main`; one inside another definition is a local variable, and one of
            // a lambda is no function besides that lambda.
            "bind" => {
                parent == Some("declarations")
                    && node
                        .child_by_field_name("match")
                        .and_then(|equation| equation.child_by_field_name("expression"))
                        .is_none_or(|value| !profile.functions.contains(&value.kind()))
            }
            _ => true,
        }
        && (!profile.optional_body_functions.contains(&kind) || function_body(node).is_some())
}

pub fn function_body(node: Node) -> Option<Node> {
    if let Some(body) = node.child_by_field_name("body") {
        return Some(body);
    }
    let mut cursor = node.walk();
    // C# properties and indexers keep an expression body in `value`, which also holds an
    // auto-property's initializer.
    node.child_by_field_name("value")
        .filter(|value| value.kind() == "arrow_expression_clause")
        .or_else(|| {
            node.children(&mut cursor)
                .find(|child| matches!(child.kind(), "function_body" | "block" | "try_statement"))
        })
}

/// Where the function's name is written, or where an anonymous function starts. A type or modifier
/// written before a conditional group can start functions with different names.
pub fn name_start(function: Node) -> usize {
    declared_name(function).map_or(function.start_byte(), |name| name.start)
}

/// Where the name a function declares is written.
pub fn declared_name(function: Node) -> Option<Range<usize>> {
    let mut node = function;
    loop {
        // Dart's `Point.origin()` has two names.
        let mut cursor = node.walk();
        let mut names = node.children_by_field_name("name", &mut cursor);
        if let Some(first) = names.next() {
            match first.kind() {
                // C++'s `A::B::f` nests the rest of the name.
                "qualified_identifier" | "operator_cast" => {
                    node = first;
                    continue;
                }
                // Haskell's `(<>) a b`.
                "prefix_id" => return Some(first_code_child(first)?.byte_range()),
                _ => {}
            }
            return Some(first.start_byte()..names.last().unwrap_or(first).end_byte());
        }
        node = match node.kind() {
            "identifier" | "field_identifier" | "destructor_name" | "operator_name" => {
                return Some(node.byte_range());
            }
            // C++'s `operator int() const` holds its own parameter list.
            "operator_cast" => {
                let parameters = std::iter::successors(Some(node), |&node| declarator(node))
                    .find_map(|node| node.child_by_field_name("parameters"));
                let end = parameters.map_or(node.end_byte(), |list| list.start_byte());
                return Some(node.start_byte()..end);
            }
            // Haskell's `a <> b` and ``a `op` b``.
            "function" => {
                let operator =
                    (node.child_by_field_name("head")?).child_by_field_name("operator")?;
                let name = (operator.kind() == "infix_id")
                    .then(|| first_code_child(operator))
                    .flatten();
                return Some(name.unwrap_or(operator).byte_range());
            }
            _ => declarator(node)?,
        };
    }
}

/// The part of a declaration that holds its name: a declarator in C and C++, a signature in
/// Dart.
fn declarator(node: Node) -> Option<Node> {
    // C++ gives these no `declarator` field.
    if matches!(
        node.kind(),
        "reference_declarator" | "abstract_reference_declarator" | "parenthesized_declarator"
    ) {
        return first_code_child(node);
    }
    let mut cursor = node.walk();
    node.child_by_field_name("declarator").or_else(|| {
        node.named_children(&mut cursor)
            .find(|child| child.kind().ends_with("_signature"))
    })
}
