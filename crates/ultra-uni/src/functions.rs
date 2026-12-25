//! Which nodes are functions, and their bodies, names, and parameters.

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
            // a lambda names that function.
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

/// The name a function declares, or else the name of the variable, field, or key whose `value` in
/// `parent` is the function, possibly wrapped.
pub fn name(function: Node, value: Node, parent: Option<Node>, source: &str) -> Option<String> {
    let name = declared_name(function).or_else(|| {
        let parent = parent?;
        let kind = parent.kind();
        let holds = |field| parent.child_by_field_name(field) == Some(value);
        // These have no field for the value.
        let is_declaration = matches!(
            kind,
            "argument" | "bind" | "variable_declarator" | "property_declaration"
        );
        // An expression such as `a || b` has a right side too.
        let is_assigned =
            (kind.contains("assignment") || kind == "short_var_declaration") && holds("right");
        if matches!(
            kind,
            "array_element_initializer" | "named_argument" | "value_argument"
        ) {
            // These have no field for the key either.
            let key = first_code_child(parent).filter(|&key| key != value)?;
            let label = (key.kind() == "label").then(|| first_code_child(key));
            return Some(label.flatten().unwrap_or(key).byte_range());
        }
        if !is_declaration && !is_assigned && !holds("value") {
            return None;
        }
        ["name", "key", "field", "left", "pattern", "declarator"]
            .iter()
            .find_map(|field| parent.child_by_field_name(field))
            .or_else(|| {
                // Kotlin's `val f: () -> Unit = { }`.
                let variable = child_of_kind(parent, "variable_declaration")?;
                child_of_kind(variable, "identifier")
            })
            .map(|name| name.byte_range())
    })?;
    let text = source[name].trim();
    (!text.is_empty()).then(|| text.to_owned())
}

fn child_of_kind<'t>(node: Node<'t>, kind: &str) -> Option<Node<'t>> {
    let mut cursor = node.walk();
    node.named_children(&mut cursor)
        .find(|child| child.kind() == kind)
}

/// Where the name a function declares is written.
// code-gauge-allow functionNcss -- one arm per way a grammar writes a name.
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
                let end = parameter_list(node).map_or(node.end_byte(), |list| list.start_byte());
                return Some(node.start_byte()..end);
            }
            // Haskell's `a <> b` and ``a `op` b``.
            "function" => {
                let operator = infix_head(node)?.child_by_field_name("operator")?;
                let name = (operator.kind() == "infix_id")
                    .then(|| first_code_child(operator))
                    .flatten();
                return Some(name.unwrap_or(operator).byte_range());
            }
            // Dart and C#, which name no part of `operator []` and `operator int`.
            "operator_signature" | "operator_declaration" | "conversion_operator_declaration" => {
                let mut cursor = node.walk();
                let keyword = (node.children(&mut cursor)).find(|c| c.kind() == "operator")?;
                let parameters = node.child_by_field_name("parameters")?;
                return Some(keyword.start_byte()..parameters.start_byte());
            }
            // Zig's `test name { }` and `test "name" { }`.
            "test_declaration" => {
                return first_code_child(node)
                    .filter(|child| child.kind() != "block")
                    .map(|name| name.byte_range());
            }
            "property_hook" => return child_of_kind(node, "name").map(|name| name.byte_range()),
            _ => declarator(node)?,
        };
    }
}

/// The left side of a Haskell equation that defines an operator between its first two parameters.
fn infix_head(function: Node) -> Option<Node> {
    function
        .child_by_field_name("head")
        .filter(|head| head.kind() == "infix")
}

/// The part of a declaration that holds its name and parameters: a declarator in C and C++, a
/// signature in Dart.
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

/// The parameters a function declares, apart from its receiver.
pub fn parameter_count(function: Node, source: &str) -> u32 {
    // JavaScript's `x => x + 1` has no parameter list.
    // Kotlin's grammar leaves the one of a setter without a list or a kind of its own.
    if function.child_by_field_name("parameter").is_some() || function.kind() == "setter" {
        return 1;
    }
    let operands = if infix_head(function).is_some() { 2 } else { 0 };
    operands + parameter_list(function).map_or(0, |list| count_parameters(list, source))
}

fn parameter_list(function: Node) -> Option<Node> {
    // The outer lists of C's `void (*signal(int number, void (*handler)(int)))(int)` belong to the
    // function pointers it returns.
    std::iter::successors(Some(function), |&node| declarator(node))
        .filter_map(own_parameter_list)
        .last()
}

fn own_parameter_list(node: Node) -> Option<Node> {
    let mut cursor = node.walk();
    node.child_by_field_name("parameters")
        .or_else(|| node.child_by_field_name("patterns"))
        .or_else(|| {
            node.named_children(&mut cursor).find(|child| {
                matches!(
                    child.kind(),
                    "function_value_parameters" | "lambda_parameters" | "parameter"
                )
            })
        })
}

// code-gauge-allow functionNcss -- one arm per way a grammar writes a parameter.
fn count_parameters(list: Node, source: &str) -> u32 {
    // A list of one parameter without parentheses, as in Java's `x -> x + 1`.
    if list.named_child_count() == 0 {
        // A name that is also a keyword, such as C#'s `property`, is a node with one token.
        let is_bare_name = list.child_count() < 2 && list.child(0).is_none_or(|c| c.kind() != "||");
        return u32::from(is_bare_name);
    }
    // C# spells a `params` array out as fields of the list itself.
    let array_type = list.child_by_field_name("type");
    // Ruby's `|a; b|` ends with local variables.
    let locals = list.child_by_field_name("locals");
    let mut cursor = list.walk();
    let mut count = 0;
    let mut more = cursor.goto_first_child();
    while more {
        let node = cursor.node();
        count += match node.kind() {
            _ if !node.is_named() || node.is_extra() => 0,
            _ if Some(node) == array_type => 0,
            _ if locals.is_some_and(|local| local.start_byte() <= node.start_byte()) => 0,
            "self_parameter"
            | "receiver_parameter"
            | "attribute_list"
            | "positional_separator"
            | "keyword_separator"
            | "parameter_modifiers" => 0,
            // TypeScript's `this: T` and Rust's `self: T` type the receiver.
            "parameter" | "required_parameter" => {
                let pattern = node.child_by_field_name("pattern");
                u32::from(pattern.is_none_or(|p| !matches!(p.kind(), "this" | "self")))
            }
            // Kotlin default values are siblings of their parameter.
            _ if list.kind() == "function_value_parameters" => 0,
            "optional_formal_parameters" => {
                let mut inner = node.walk();
                let parameters = node.named_children(&mut inner);
                parameters
                    .filter(|n| n.kind() == "formal_parameter")
                    .count() as u32
            }
            // C's `f(void)` declares none, and Go's `a, b int` declares two.
            "parameter_declaration" => {
                let mut inner = node.walk();
                let names = node.children_by_field_name("name", &mut inner).count() as u32;
                let is_void = names == 0
                    && node.child_by_field_name("declarator").is_none()
                    && &source[node.byte_range()] == "void";
                if is_void { 0 } else { names.max(1) }
            }
            _ => 1,
        };
        more = cursor.goto_next_sibling();
    }
    count
}
