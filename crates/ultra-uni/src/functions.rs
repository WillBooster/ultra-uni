//! Which nodes are functions, and where their bodies and names are.

use std::ops::Range;

use serde::Serialize;
use tree_sitter::Node;

use crate::language::Profile;
use crate::lint::Position;
use crate::metrics::{Nesting, Step};
use crate::tree::first_code_child;

mod owner;

/// A function that a tree shows. `order` tells apart functions of one kind that end together,
/// such as C#'s `x => y => x + y`, counting from the outermost.
pub struct Function {
    pub kind: u16,
    pub order: u32,
    pub name_start: usize,
    pub details: Option<Box<FunctionDetails>>,
    pub range: Range<usize>,
    /// Whether the function counts as a statement where it is written.
    pub is_statement: bool,
    /// The place of the function's own code.
    pub place: Nesting,
    /// The function around it.
    pub parent: Option<usize>,
}

/// Whether a node of a kind in `profile.functions` defines a function here.
pub fn is_definition(node: Node, kind: &str, parent: Option<&str>, profile: &Profile) -> bool {
    (match kind {
        // The lambda that the block belongs to is the function.
        "block" | "do_block" => parent != Some("lambda"),
        // Haskell's grammar names function types `function` as well as function declarations.
        "function" => node.child_by_field_name("result").is_none(),
        // A Haskell binding without parameters can be a function written point-free or an
        // action such as `main`; one inside another definition is a local variable, and one of
        // a lambda is no function besides that lambda.
        "bind" => {
            matches!(
                parent,
                Some("declarations" | "class_declarations" | "instance_declarations")
            ) && node
                .child_by_field_name("match")
                .and_then(|equation| equation.child_by_field_name("expression"))
                .is_none_or(|value| !profile.functions.contains(&value.kind()))
        }
        _ => true,
    }) && (!profile.optional_body_functions.contains(&kind) || function_body(node).is_some())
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

pub fn declared_name(function: Node) -> Option<Node> {
    let mut node = function;
    loop {
        if let Some(name) = node.child_by_field_name("name") {
            return Some(unwrapped(name));
        }
        // Haskell's `a <> b`.
        if let Some(operator) = node
            .child_by_field_name("head")
            .and_then(|head| head.child_by_field_name("operator"))
        {
            return Some(unwrapped(operator));
        }
        if matches!(
            node.kind(),
            "identifier"
                | "field_identifier"
                | "destructor_name"
                | "operator_name"
                | "operator_cast"
        ) {
            return Some(node);
        }
        node = declarator(node)?;
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FunctionDetails {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<Box<str>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub container_name: Option<Box<str>>,
    pub node_type: Box<str>,
    pub parameter_count: u32,
    pub cognitive_contributions: Vec<Contribution>,
    pub cognitive_blocks: Vec<CognitiveBlock>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CognitiveBlock {
    pub start: Position,
    pub end: Position,
    pub cognitive_complexity: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<Box<str>>,
}

#[derive(Serialize)]
pub struct Contribution {
    pub start: Position,
    pub points: u64,
    pub kind: &'static str,
}

impl FunctionDetails {
    pub(crate) fn read(function: Node, name: Option<Node>, path: &[Step], source: &str) -> Self {
        let signature = signature_node(function).unwrap_or(function);
        let declared = signature_name(signature, name, source);
        let parameter_count = parameter_count(signature, declared.as_deref(), path, source);
        let identity = owner::Identity::read(function, signature, declared, path, source);
        Self {
            name: identity.name,
            container_name: identity.container,
            node_type: function.kind().into(),
            parameter_count,
            cognitive_contributions: Vec::new(),
            cognitive_blocks: Vec::new(),
        }
    }
}

fn signature_node(function: Node) -> Option<Node> {
    if function.kind() == "local_function_declaration" {
        return function
            .named_children(&mut function.walk())
            .find(|part| part.kind() == "function_signature");
    }
    let signature = function.child_by_field_name("signature")?;
    if signature.kind() == "method_signature" {
        return first_code_child(signature);
    }
    Some(signature)
}

fn signature_name(signature: Node, name: Option<Node>, source: &str) -> Option<Box<str>> {
    match signature.kind() {
        "property_hook" => {
            let hook = signature
                .named_children(&mut signature.walk())
                .find(|part| part.kind() == "name")?;
            return display_name(hook, source);
        }
        "getter" if name.is_none() => return Some("get".into()),
        "setter" if name.is_none() => return Some("set".into()),
        "operator_declaration" | "operator_signature" => {
            let operator = signature.child_by_field_name("operator")?;
            return Some(format!("operator {}", &source[operator.byte_range()]).into());
        }
        "conversion_operator_declaration" => {
            let conversion = signature
                .children(&mut signature.walk())
                .find(|part| matches!(part.kind(), "implicit" | "explicit"))?;
            let target = signature.child_by_field_name("type")?;
            return Some(
                format!(
                    "{} operator {}",
                    conversion.kind(),
                    &source[target.byte_range()]
                )
                .into(),
            );
        }
        _ => {}
    }
    if matches!(
        signature.kind(),
        "constructor_signature" | "factory_constructor_signature"
    ) {
        let mut cursor = signature.walk();
        let mut names = signature
            .children_by_field_name("name", &mut cursor)
            .filter(|part| part.is_named() && !part.is_extra() && !part.is_missing());
        if let (Some(owner), Some(member)) = (names.next(), names.next()) {
            return Some(
                format!(
                    "{}.{}",
                    &source[owner.byte_range()],
                    &source[member.byte_range()]
                )
                .into(),
            );
        }
    }
    display_name(
        name.or_else(|| signature.child_by_field_name("name"))?,
        source,
    )
}

fn display_name(mut name: Node, source: &str) -> Option<Box<str>> {
    while name.kind() == "qualified_identifier" {
        name = name.child_by_field_name("name")?;
    }
    if name.is_missing() {
        return None;
    }
    // A computed key can contain other methods. Copying an unbounded key at every
    // nesting level would make the output quadratic.
    if name.kind() == "computed_property_name" && name.byte_range().len() > 256 {
        return None;
    }
    if name.kind() == "operator_cast" {
        // The conversion type includes any pointer or reference before the
        // parameter list. A ref-qualifier after it belongs to the function.
        let mut inner = name.child_by_field_name("declarator")?;
        while inner.kind() != "abstract_function_declarator" {
            inner = if inner.kind() == "abstract_reference_declarator" {
                first_code_child(inner)?
            } else {
                inner.child_by_field_name("declarator")?
            };
        }
        return Some(
            source[name.start_byte()..inner.start_byte()]
                .trim_end()
                .into(),
        );
    }
    Some(source[name.byte_range()].into())
}

fn parameter_count(function: Node, name: Option<&str>, path: &[Step], source: &str) -> u32 {
    if function.kind() == "property_hook" {
        return u32::from(name.is_some_and(|hook| hook.eq_ignore_ascii_case("set")));
    }
    if function.kind() == "lambda_expression" {
        let implicit = function
            .children_by_field_name("parameters", &mut function.walk())
            .filter(|part| part.kind() == "implicit_parameter")
            .count();
        if implicit > 0 {
            return implicit as u32;
        }
    }
    if function.child_by_field_name("parameter").is_some()
        || matches!(function.kind(), "setter" | "lambda_case")
    {
        return 1;
    }
    if function.kind() == "function" {
        let operands = if function.child_by_field_name("head").is_some() {
            2
        } else {
            0
        };
        let mut cursor = function.walk();
        let patterns = function.children_by_field_name("patterns", &mut cursor);
        return operands + patterns.map(|list| list_slots(list, source)).sum::<u32>();
    }
    let assigned_value = function.kind() == "accessor_declaration"
        && matches!(name, Some("set" | "init" | "add" | "remove"));
    let list = if matches!(
        function.kind(),
        "compact_constructor_declaration" | "accessor_declaration"
    ) {
        owner::shared_parameters(path, source)
    } else {
        parameter_list(function)
    };
    list.map_or(0, |list| list_slots(list, source)) + u32::from(assigned_value)
}

fn list_slots(list: Node, source: &str) -> u32 {
    if matches!(list.kind(), "identifier" | "underscore_pattern") {
        return 1;
    }
    let mut cursor = list.walk();
    let count: u32 = list
        .children(&mut cursor)
        .filter(|node| node.is_named() || list.kind() == "closure_parameters" && node.kind() == "_")
        .filter(|node| !node.is_extra() && !node.is_missing())
        .map(|node| slots(list, node, source))
        .sum();
    if list.kind() == "block_parameters" {
        return count
            .saturating_sub(list.children_by_field_name("locals", &mut cursor).count() as u32);
    }
    count
}

fn parameter_list(function: Node) -> Option<Node> {
    if let Some(parameters) = function
        .children_by_field_name("parameters", &mut function.walk())
        .find(|part| part.kind() != "type_parameters")
    {
        return Some(parameters);
    }
    if function.kind() == "lambda_cases" {
        return function
            .child_by_field_name("alternatives")?
            .child_by_field_name("alternative")?
            .child_by_field_name("patterns");
    }
    // In a function returning a pointer to another function, the list closest to
    // the name belongs to the definition. The outer list belongs to the return type.
    let mut list = None;
    let mut node = function;
    while let Some(child) = declarator(node) {
        node = child;
        if let Some(inner) = node.child_by_field_name("parameters") {
            list = Some(inner);
        }
    }
    list.or_else(|| {
        let mut cursor = function.walk();
        function.named_children(&mut cursor).find(|child| {
            matches!(
                child.kind(),
                "patterns" | "function_value_parameters" | "lambda_parameters"
            )
        })
    })
}

fn slots(list: Node, parameter: Node, source: &str) -> u32 {
    if list.kind() == "function_value_parameters" {
        return u32::from(parameter.kind() == "parameter");
    }
    match parameter.kind() {
        "positional_separator"
        | "type_binder"
        | "hash_splat_nil"
        | "keyword_separator"
        | "attribute_item"
        | "explicit_object_parameter_declaration"
        | "self_parameter"
        | "receiver_parameter" => 0,
        "parameter"
            if parameter
                .named_children(&mut parameter.walk())
                .any(|child| {
                    child.kind() == "modifier" && &source[child.byte_range()] == "this"
                }) =>
        {
            0
        }
        "parameter" | "required_parameter"
            if parameter
                .child_by_field_name("pattern")
                .is_some_and(|pattern| matches!(pattern.kind(), "this" | "self")) =>
        {
            0
        }
        "parameter_declaration" if source[parameter.byte_range()] == *"void" => 0,
        "parameter_declaration" => {
            let mut cursor = parameter.walk();
            parameter
                .children_by_field_name("name", &mut cursor)
                .count()
                .max(1) as u32
        }
        "optional_formal_parameters" => {
            let mut cursor = parameter.walk();
            parameter
                .named_children(&mut cursor)
                .filter(|child| child.kind() == "formal_parameter")
                .count() as u32
        }
        _ => 1,
    }
}

/// The name in Haskell's `(<>)` and `` `op` ``.
fn unwrapped(name: Node) -> Node {
    matches!(name.kind(), "prefix_id" | "infix_id")
        .then(|| first_code_child(name))
        .flatten()
        .unwrap_or(name)
}

/// The part of a C or C++ declaration that holds its name.
fn declarator(node: Node) -> Option<Node> {
    // C++ gives these no `declarator` field.
    if matches!(
        node.kind(),
        "reference_declarator" | "parenthesized_declarator" | "attributed_declarator"
    ) {
        return first_code_child(node);
    }
    node.child_by_field_name("declarator")
}
