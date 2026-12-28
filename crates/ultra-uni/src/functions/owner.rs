//! What the code around a function calls it, and what the function is a member of.

use tree_sitter::Node;

use crate::metrics::Step;
use crate::tree::{code_children, first_code_child, wrapped_value};

/// Longer names are computed keys or patterns, which can hold functions themselves.
const MAX_NAME_BYTES: usize = 256;
const MAX_KEYS: usize = 16;

/// What a function is called and what it is a member of.
pub struct Identity {
    pub name: Option<Box<str>>,
    pub container: Option<Box<str>>,
}

impl Identity {
    /// `declared` is the name in `signature`, which is a part of `function`.
    pub fn read(
        function: Node,
        signature: Node,
        declared: Option<Box<str>>,
        path: &[Step],
        source: &str,
    ) -> Self {
        let before = path.last().and_then(|parent| parent.previous_named);
        let bound = Bound::read(function, before, path, source);
        // The own name of a function expression is known only inside it, but every CommonJS module
        // assigns to `module.exports`.
        let is_module = bound.as_ref().is_some_and(|bound| bound.is_module);
        let prefers_binding = !is_module
            && matches!(
                function.kind(),
                "function_expression" | "generator_function"
            );
        let key = bound.as_ref().and_then(|bound| bound.name).map(Into::into);
        let name = if prefers_binding {
            key.or(declared)
        } else {
            declared.or(key)
        };
        if name.is_none() || is_module {
            return Self {
                name,
                container: None,
            };
        }
        let container = container(function, signature, bound.as_ref(), path, source);
        Self { name, container }
    }
}

/// What a node is to the functions in it. Many functions can be in one node, whose parts can come
/// after many comments, so this is read once.
pub struct Surrounding {
    owner: Owner,
    /// How many parameters the node declares, which are also those of its accessors and compact
    /// constructors.
    pub parameters: u32,
}

enum Owner {
    /// The members belong to what is around the node.
    Outer,
    Type(Option<Box<str>>),
    Property(Option<Box<str>>),
    Object(Option<ObjectBinding>),
}

/// What an object is assigned to.
struct ObjectBinding {
    holder: usize,
    name: Option<Box<str>>,
    /// What [`Target::Member`] holds, if it is one.
    member: Option<Option<Box<str>>>,
}

impl Surrounding {
    /// What the last step of `path` is.
    pub fn of<'p>(path: &'p [Step], source: &str) -> Option<&'p Self> {
        let (step, outer) = path.split_last()?;
        Some(step.surrounding.get_or_init(|| {
            Box::new(Self {
                owner: Owner::read(step, outer, source),
                parameters: (step.node.child_by_field_name("parameters"))
                    .map_or(0, |list| super::list_slots(list, source)),
            })
        }))
    }
}

impl Owner {
    fn read(step: &Step, outer: &[Step], source: &str) -> Self {
        if is_type(step.kind) {
            if is_transparent(step.node) {
                return Self::Outer;
            }
            return Self::Type(type_name(step, outer, source));
        }
        if is_property(step.kind) {
            return Self::Property(property_name(step.node, source).map(Into::into));
        }
        if step.kind != "object" {
            return Self::Outer;
        }
        let bound = Bound::read(step.node, step.before, outer, source);
        Self::Object(bound.map(|bound| ObjectBinding {
            holder: bound.holder,
            name: bound.name.map(Into::into),
            member: match bound.target {
                Target::Member(target) => Some(target.map(Into::into)),
                _ => None,
            },
        }))
    }
}

/// How the code around a value refers to it, as in `const load = () => {}`,
/// `{ load: () => {} }`, and `exports.load = function () {}`.
struct Bound<'t, 's> {
    /// Where the node that binds the value is in the path to it.
    holder: usize,
    /// `None` for a computed key or a pattern.
    name: Option<&'s str>,
    target: Target<'t, 's>,
    /// Whether the value is what a CommonJS module exports.
    is_module: bool,
}

enum Target<'t, 's> {
    /// The owner is what is around the holder.
    Name,
    /// The target as written, without a name for one like `a[b].c`. Which object it is a member of
    /// depends on what runs before, so a function assigned to it has no owner.
    Member(Option<&'s str>),
    /// C++'s `A::b = [] {}`, which names the owner itself.
    Scopes(Vec<Node<'t>>),
}

impl<'t, 's> Bound<'t, 's> {
    /// `before` is what [`Step::before`] is for `node`, whose ancestors are `path`.
    fn read(
        node: Node<'t>,
        before: Option<Node<'t>>,
        path: &[Step<'t>],
        source: &'s str,
    ) -> Option<Self> {
        // Kotlin and PHP put them where other declarations have the value.
        if is_accessor(node) {
            return None;
        }
        let value = Value { node, before };
        let (holder, value) = binding(value, path, source)?;
        let target = binding_target(path[holder].node, value)?;
        let mut kind = Target::Name;
        let name;
        if let Some((object, key)) = member(target, source) {
            kind = Target::Member(word(target, source));
            if is_known_symbol(key, source) {
                // Like the computed name of a method.
                let key = source[object.end_byte()..target.end_byte()].trim_start();
                name = key.starts_with('[').then(|| bounded(key)).flatten();
            } else {
                name = word(key, source);
            }
        } else if target.kind() == "cascade_selector" {
            // Dart's `a..b = f` and `a..['b'] = f`.
            kind = Target::Member(None);
            let is_subscript = target.child(0).is_some_and(|child| !child.is_named());
            name = first_code_child(target)
                .filter(|key| !is_subscript || string_content(*key).is_some())
                .and_then(|key| word(key, source));
        } else if target.kind() == "qualified_identifier" {
            let (scopes, key) = unqualified(target);
            kind = Target::Scopes(scopes);
            name = word(key, source);
        } else {
            name = word(target.child_by_field_name("name").unwrap_or(target), source);
        }
        Some(Self {
            holder,
            name,
            target: kind,
            is_module: &source[target.byte_range()] == "module.exports",
        })
    }
}

/// The type, module, or object that a function under `path` is a member of.
fn container(
    function: Node,
    signature: Node,
    bound: Option<&Bound>,
    path: &[Step],
    source: &str,
) -> Option<Box<str>> {
    if let Some(owner) = written_owner(signature, source) {
        return Some(owner);
    }
    let Some(bound) = bound else {
        return if is_accessor(function) {
            property_of(path, source)
        } else {
            owner_around(path, source)
        };
    };
    match &bound.target {
        Target::Name => {
            let mut around = &path[..bound.holder];
            if is_property_parameter(path[bound.holder].node) {
                let class = around.iter().rposition(|step| is_type(step.kind))?;
                around = &path[..=class];
            }
            owner_around(around, source)
        }
        Target::Member(_) => None,
        Target::Scopes(scopes) => joined_scopes(scopes, source),
    }
}

/// The property that an accessor under `path` belongs to.
fn property_of(path: &[Step], source: &str) -> Option<Box<str>> {
    let holder = path.iter().rposition(|step| is_property(step.kind))?;
    let mut around = &path[..holder];
    if path[holder].kind == "property_promotion_parameter" {
        let constructor = around.iter().rposition(|step| step.category.function)?;
        around = &path[..constructor];
    }
    let Owner::Property(Some(name)) = &Surrounding::of(&path[..=holder], source)?.owner else {
        return None;
    };
    let owner = owner_around(around, source);
    Some(joined(owner.as_deref(), &[name]))
}

// code-gauge-allow functionCognitiveComplexity -- one step outward per kind of node, which share the path of keys
/// What is around a function or a property under `path` that has it as a member.
fn owner_around(path: &[Step], source: &str) -> Option<Box<str>> {
    // The keys between the function and its outermost owner, innermost first.
    let mut keys: Vec<&str> = Vec::new();
    let mut rest = path;
    while let Some((step, outer)) = rest.split_last() {
        // Each function in deeply nested objects would otherwise repeat the whole path.
        if keys.len() > MAX_KEYS {
            return None;
        }
        let around = rest;
        rest = outer;
        if is_type(step.kind) || step.kind == "object" {
            match &Surrounding::of(around, source)?.owner {
                Owner::Type(name) => return name.as_deref().map(|name| joined(Some(name), &keys)),
                Owner::Object(bound) => {
                    let bound = bound.as_ref()?;
                    rest = &outer[..bound.holder];
                    if let Some(target) = &bound.member {
                        return target.as_deref().map(|target| joined(Some(target), &keys));
                    }
                    keys.extend(bound.name.as_deref());
                    let holder = outer[bound.holder].kind;
                    if holder != "pair" && !holder.contains("field_definition") {
                        return bound.name.as_ref().map(|_| joined(None, &keys));
                    }
                }
                Owner::Outer | Owner::Property(_) => {}
            }
        } else if is_object(step.kind)
            || step.category.function
            // C++ declares methods without a function around their parameters.
            || step.kind.contains("parameter")
        {
            return None;
        }
    }
    None
}

/// What the declaration of a type is called, or `A` for `const A = class {}` and Zig's
/// `const A = struct {};`.
fn type_name(step: &Step, path: &[Step], source: &str) -> Option<Box<str>> {
    let node = step.node;
    let field = match node.kind() {
        "impl_item" => "type",
        "instance" => "head",
        "singleton_class" => "value",
        _ => "name",
    };
    let Some(name) = node.child_by_field_name(field) else {
        return Bound::read(node, step.before, path, source)?
            .name
            .map(Into::into);
    };
    if name.kind() == "qualified_identifier" {
        let (mut scopes, name) = unqualified(name);
        scopes.push(name);
        return joined_scopes(&scopes, source);
    }
    if node.kind() == "singleton_class" {
        return word(name, source).map(Into::into);
    }
    text(name, source).map(Into::into)
}

/// Whether the members belong to what is around the node, as in C++'s `namespace { }` and Ruby's
/// `class << self`.
fn is_transparent(node: Node) -> bool {
    match node.kind() {
        "namespace_definition" => node.child_by_field_name("name").is_none(),
        "singleton_class" => node
            .child_by_field_name("value")
            .is_some_and(|object| object.kind() == "self"),
        _ => false,
    }
}

fn is_accessor(function: Node) -> bool {
    matches!(
        function.kind(),
        "accessor_declaration" | "getter" | "setter" | "property_hook"
    )
}

/// Whether the node is Kotlin's `val a: A = {}` in the parameters of a class.
fn is_property_parameter(node: Node) -> bool {
    node.kind() == "class_parameter"
        && (node.children(&mut node.walk())).any(|child| matches!(child.kind(), "val" | "var"))
}

fn is_property(kind: &str) -> bool {
    matches!(
        kind,
        "property_declaration"
            | "property_promotion_parameter"
            | "indexer_declaration"
            | "event_declaration"
    )
}

fn property_name<'s>(property: Node, source: &'s str) -> Option<&'s str> {
    if property.kind() == "indexer_declaration" {
        return Some("this");
    }
    let name = declared_property(property)?;
    // PHP's `$a` is `$this->a` elsewhere.
    text(name, source).map(|name| name.trim_start_matches('$'))
}

/// The name in the declaration of a property. Kotlin and PHP nest it, and what is written before it
/// can look like a name.
fn declared_property(property: Node) -> Option<Node> {
    if let Some(name) = property.child_by_field_name("name") {
        return Some(name);
    }
    let parts = code_children(property);
    let element = (parts.iter())
        .find(|part| matches!(part.kind(), "variable_declaration" | "property_element"))?;
    (element.child_by_field_name("name")).or_else(|| first_identifier(*element))
}

fn first_identifier(node: Node) -> Option<Node> {
    (code_children(node).into_iter()).find(|part| part.kind() == "identifier")
}

fn joined<'s>(owner: Option<&'s str>, keys: &[&'s str]) -> Box<str> {
    let names: Vec<_> = owner
        .into_iter()
        .chain(keys.iter().rev().copied())
        .collect();
    names.join(".").into()
}

/// The owner in the signature itself: C++'s `void Rules::decide()`, Go's `func (r *Rules)
/// decide()`, and Ruby's `def Rules.decide`.
fn written_owner(signature: Node, source: &str) -> Option<Box<str>> {
    if let Some(receiver) = signature.child_by_field_name("receiver") {
        let parameter = first_code_child(receiver)?;
        let mut kind = parameter.child_by_field_name("type")?;
        while matches!(
            kind.kind(),
            "pointer_type" | "generic_type" | "parenthesized_type"
        ) {
            kind = kind
                .child_by_field_name("type")
                .or_else(|| first_code_child(kind))?;
        }
        return Some(text(kind, source)?.into());
    }
    if signature.kind() == "singleton_method" {
        let object = signature.child_by_field_name("object")?;
        return (object.kind() != "self")
            .then(|| word(object, source))?
            .map(Into::into);
    }
    let mut node = signature;
    while let Some(declarator) = super::declarator(node) {
        node = declarator;
    }
    joined_scopes(&unqualified(node).0, source)
}

/// The scopes and the name in C++'s `a::B<T>::c`.
fn unqualified(mut name: Node) -> (Vec<Node>, Node) {
    let mut scopes = Vec::new();
    while name.kind() == "qualified_identifier"
        && let Some(inner) = name.child_by_field_name("name")
    {
        scopes.extend(name.child_by_field_name("scope"));
        name = inner;
    }
    (scopes, name)
}

/// The members of `A<T>` belong to the same type whether they are written in it or outside.
fn joined_scopes(scopes: &[Node], source: &str) -> Option<Box<str>> {
    let scopes: Option<Vec<_>> = scopes.iter().map(|&scope| text(scope, source)).collect();
    bounded(&scopes?.join("::")).map(Into::into)
}

fn is_type(kind: &str) -> bool {
    matches!(
        kind,
        "abstract_class_declaration"
            | "annotation_type_declaration"
            | "class"
            | "class_declaration"
            | "class_definition"
            | "class_specifier"
            | "enum_declaration"
            | "enum_item"
            | "extension_declaration"
            | "extension_type_declaration"
            | "impl_item"
            | "instance"
            | "interface_declaration"
            | "internal_module"
            | "mixin_declaration"
            | "mod_item"
            | "module"
            | "namespace_declaration"
            | "namespace_definition"
            | "object_declaration"
            | "opaque_declaration"
            | "singleton_class"
            | "record_declaration"
            | "struct_declaration"
            | "struct_specifier"
            | "trait_declaration"
            | "trait_item"
            | "union_declaration"
            | "union_specifier"
    )
}

/// An expression with what [`Step::before`] is for it.
#[derive(Clone, Copy)]
struct Value<'t> {
    node: Node<'t>,
    before: Option<Node<'t>>,
}

/// The nearest node of `path` that binds `value`, with the child of it that holds `value`.
fn binding<'t>(
    mut value: Value<'t>,
    path: &[Step<'t>],
    source: &str,
) -> Option<(usize, Value<'t>)> {
    for (index, step) in path.iter().enumerate().rev() {
        if !passes_outward(path, index, value, source) {
            let outer = index.checked_sub(1).map(|outer| path[outer].node);
            let is_argument = step.kind == "keyword_argument"
                || step.kind == "pair" && outer.is_some_and(|args| args.kind() == "argument_list");
            return (!is_argument).then_some((index, value));
        }
        value = Value {
            node: step.node,
            before: step.before,
        };
    }
    None
}

/// Whether what is around the node at `index` of `path` gets the value of the expression `value`.
fn passes_outward(path: &[Step], index: usize, value: Value, source: &str) -> bool {
    let step = &path[index];
    let outer = index.checked_sub(1).map(|outer| path[outer].node);
    let Value { node, before } = value;
    match step.kind {
        "arguments" => before.is_none() && outer.is_some_and(|call| returns_argument(call, source)),
        "call_expression" => node.kind() == "arguments" && returns_argument(step.node, source),
        "call" => matches!(node.kind(), "block" | "do_block") && returns_block(step.node, source),
        // Haskell's `f = \x -> x`.
        "match" => {
            step.node.child_by_field_name("expression") == Some(node)
                && outer.is_some_and(|bind| bind.kind() == "bind")
        }
        "expression_list" | "literal_element" | "reference_expression" => true,
        // One of several possible values, as in `a || b`, does not have the name to itself.
        _ => wrapped_value(step.node) == Some(node),
    }
}

/// Whether the call is one of React's wrappers, whose result stands for their first argument.
fn returns_argument(call: Node, source: &str) -> bool {
    call.child_by_field_name("function")
        .is_some_and(|function| {
            matches!(
                source[function.byte_range()].rsplit('.').next(),
                Some("memo" | "forwardRef" | "useCallback")
            )
        })
}

/// Whether the call is Ruby's `lambda { }` or `proc { }`.
fn returns_block(call: Node, source: &str) -> bool {
    let has_arguments = (call.child_by_field_name("arguments"))
        .is_some_and(|arguments| first_code_child(arguments).is_some());
    !has_arguments
        && call.child_by_field_name("receiver").is_none()
        && (call.child_by_field_name("method"))
            .is_some_and(|method| matches!(&source[method.byte_range()], "lambda" | "proc"))
}

/// What `holder` gives the value `value` to.
fn binding_target<'t>(holder: Node<'t>, value: Value<'t>) -> Option<Node<'t>> {
    let Value {
        node: value,
        before,
    } = value;
    if holder.kind() == "cascade_section" {
        let parts = code_children(holder);
        return (parts.get(1).copied()).filter(|_| parts.last() == Some(&value));
    }
    if holder.kind() == "function_value_parameters" {
        // Kotlin writes `= {}` next to the parameter.
        return before
            .filter(|part| part.kind() == "parameter")
            .and_then(first_identifier);
    }
    if !binds_value(holder, value) {
        return None;
    }
    match holder.kind() {
        "property_declaration" => return declared_property(holder),
        "class_parameter" => return first_identifier(holder),
        // Rust's `A { b: || 1 }`, whose grammar calls the name differently from Dart's and Zig's.
        "field_initializer" => {
            return holder
                .child_by_field_name("field")
                .or_else(|| holder.child_by_field_name("name"));
        }
        // C++'s `{ .a = []() {} }`.
        "initializer_pair" => {
            return holder
                .children_by_field_name("designator", &mut holder.walk())
                .last()
                .filter(|designator| designator.kind() == "field_designator")
                .and_then(first_code_child);
        }
        _ => {}
    }
    let mut target = ["name", "key", "property", "pattern", "left", "declarator"]
        .iter()
        .find_map(|field| holder.child_by_field_name(field))
        .or_else(|| {
            // PHP's array elements and Zig's declarations have no field for it.
            matches!(
                holder.kind(),
                "array_element_initializer" | "variable_declaration"
            )
            .then(|| first_code_child(holder))
            .flatten()
        })
        .filter(|target| *target != value)?;
    // C++'s `auto& a = [] {}` and `void (*a)() = [] {}`.
    while let Some(declarator) = super::declarator(target) {
        target = declarator;
    }
    // Go's `f := func() {}` lists its targets.
    if target.kind() == "expression_list" {
        return match code_children(target)[..] {
            [target] => Some(target),
            _ => None,
        };
    }
    Some(target)
}

/// Whether `value` is what `holder` binds, not another of its parts.
fn binds_value(holder: Node, value: Node) -> bool {
    let holds = |field: &str| holder.child_by_field_name(field) == Some(value);
    // Binary expressions have a right side too.
    let assigns = holder.kind().contains("assign") || holder.kind() == "short_var_declaration";
    holds("value")
        || holds("default_value")
        || holds("initializer")
        || holds("right") && assigns
        || holds("match") && holder.kind() == "bind"
        // C#, Kotlin, PHP, and Zig write the value as the last child.
        || matches!(
            holder.kind(),
            "array_element_initializer"
                | "class_parameter"
                | "variable_declarator"
                | "property_declaration"
                | "variable_declaration"
        ) && code_children(holder).last() == Some(&value)
}

/// The object and the fixed key of a target like `a.b`, `a?.b`, `A::$b`, or `a['b']`. Grammars
/// differ in their fields, and some have none for `this`, but not in the order.
fn member<'t>(target: Node<'t>, source: &str) -> Option<(Node<'t>, Node<'t>)> {
    let is_any = |words: &[&str]| words.iter().any(|word| target.kind().contains(word));
    let is_subscript = is_any(&["subscript", "index_expression", "element_", "array_access"]);
    let is_member = is_any(&[
        "member_access",
        "member_expression",
        "field_access",
        "field_expression",
        "navigation_expression",
        "property_access",
        "selector_expression",
    ]) || target.kind() == "attribute"
        // Ruby's `a.b = c` calls a method of `a`.
        || target.kind() == "call" && target.child_by_field_name("arguments").is_none();
    if !is_subscript && !is_member {
        return None;
    }
    let object = target.child(0)?;
    let mut key = (code_children(target).into_iter())
        .filter(|child| *child != object)
        .next_back()?;
    if is_subscript {
        while matches!(
            key.kind(),
            "argument" | "bracketed_argument_list" | "subscript_argument_list"
        ) {
            key = first_code_child(key)?;
        }
        if string_content(key).is_none() && !is_known_symbol(key, source) {
            return None;
        }
    }
    Some((object, key))
}

/// Whether a key is one like `Symbol.iterator`.
fn is_known_symbol(key: Node, source: &str) -> bool {
    key.kind() == "member_expression" && source[key.byte_range()].starts_with("Symbol.")
}

fn is_object(kind: &str) -> bool {
    matches!(
        kind,
        "object" | "anonymous_class" | "object_creation_expression" | "object_literal"
    )
}

/// Whether the node is a name or a key, and not a pattern.
fn is_word(node: Node, source: &str) -> bool {
    if node.kind() == "literal_element" {
        return first_code_child(node).is_some_and(|key| is_word(key, source));
    }
    node.kind() == "computed_property_name"
        || string_content(node).is_some()
        || source[node.byte_range()]
            .chars()
            .all(|char| char.is_alphanumeric() || "_$#@-'\"./?!:>".contains(char))
}

fn word<'s>(node: Node, source: &'s str) -> Option<&'s str> {
    is_word(node, source).then(|| text(node, source)).flatten()
}

/// The text of a name without type arguments and quotes.
fn text<'s>(node: Node, source: &'s str) -> Option<&'s str> {
    let node = match node.kind() {
        "generic_type" => node.child_by_field_name("type")?,
        "template_type" => node.child_by_field_name("name")?,
        "literal_element" | "dependent_name" => return text(first_code_child(node)?, source),
        _ => node,
    };
    let range = string_content(node).unwrap_or(node.byte_range());
    bounded(&source[range])
}

/// What a string or symbol literal without interpolation spells.
fn string_content(node: Node) -> Option<std::ops::Range<usize>> {
    if node.kind() == "simple_symbol" {
        // Ruby's `:save`.
        return Some(node.start_byte() + 1..node.end_byte());
    }
    if !node.kind().contains("string") && node.kind() != "delimited_symbol" {
        return None;
    }
    let mut cursor = node.walk();
    let mut parts = (node.named_children(&mut cursor))
        .filter(|part| !matches!(part.kind(), "string_start" | "string_end"));
    let first = parts.next()?;
    let is_text = |part: &Node| {
        ["content", "fragment", "escape"]
            .iter()
            .any(|word| part.kind().contains(word))
    };
    let mut end = first.end_byte();
    if !is_text(&first) {
        return None;
    }
    for part in parts {
        if !is_text(&part) {
            return None;
        }
        end = part.end_byte();
    }
    Some(first.start_byte()..end)
}

fn bounded(name: &str) -> Option<&str> {
    (!name.is_empty() && name.len() <= MAX_NAME_BYTES).then_some(name)
}
