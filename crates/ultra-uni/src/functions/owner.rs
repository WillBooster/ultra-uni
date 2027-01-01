//! What the code around a function calls it, and what the function is a member of.

use std::cell::Cell;

use tree_sitter::Node;

use crate::metrics::Step;
use crate::tree::{code_children, first_code_child, wrapped_value};

/// Longer names are computed keys or patterns, which can hold functions themselves.
const MAX_NAME_BYTES: usize = 256;
const MAX_KEYS: usize = 16;
/// How many nodes and children of nodes the search for a name and an owner may read. Many functions
/// can be in one node, so each would otherwise repeat what takes time in proportion to the file.
const MAX_READS: usize = 4096;
/// How many children of a type come before its name at most. Zig's types hold their members
/// directly, which can be thousands.
const MAX_HEADER: usize = 256;

/// What a function is called and what it is a member of.
pub struct Identity {
    pub name: Option<Box<str>>,
    pub container: Option<Box<str>>,
}

/// The source of a search, and how many reads it has left.
struct Reader<'s> {
    source: &'s str,
    left: Cell<usize>,
}

impl<'s> Reader<'s> {
    fn new(source: &'s str) -> Self {
        Self {
            source,
            left: Cell::new(MAX_READS),
        }
    }

    /// Takes the reads for the children of `node`, which every function here that looks at them
    /// does first. `None` if too few are left, so that nothing is known about the node.
    fn open<'t>(&self, node: Node<'t>) -> Option<Node<'t>> {
        self.take(1 + node.child_count() as usize)?;
        Some(node)
    }

    fn take(&self, reads: usize) -> Option<()> {
        self.left.set(self.left.get().checked_sub(reads)?);
        Some(())
    }

    fn text(&self, node: Node) -> &'s str {
        &self.source[node.byte_range()]
    }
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
        let reader = &Reader::new(source);
        let bound = Bound::read(function, path, reader);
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
        let container = container(function, signature, bound.as_ref(), path, reader);
        Self { name, container }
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
    fn read(node: Node<'t>, path: &[Step<'t>], reader: &Reader<'s>) -> Option<Self> {
        // Kotlin and PHP put them where other declarations have the value.
        if is_accessor(node) {
            return None;
        }
        let (holder, value) = binding(node, path, reader)?;
        let mut target = binding_target(path[holder].node, value, reader)?;
        if value.kind() == "expression_list" {
            target = paired_target(path[holder].node, target, value, node, reader)?;
        }
        let target = reader.open(target)?;
        let mut kind = Target::Name;
        let name;
        if let Some(key) = member(target, reader) {
            kind = Target::Member(word(target, reader));
            if is_known_symbol(key, reader) {
                // Like the computed name of a method.
                name = (target.children(&mut target.walk()))
                    .find(|child| child.kind() == "[")
                    .and_then(|open| bounded(&reader.source[open.start_byte()..target.end_byte()]));
            } else {
                name = word(key, reader);
            }
        } else if target.kind() == "cascade_selector" {
            // Dart's `a..b = f` and `a..['b'] = f`.
            kind = Target::Member(None);
            let is_subscript = target.child(0).is_some_and(|child| !child.is_named());
            name = first_code_child(target)
                .filter(|key| !is_subscript || string_content(*key, reader).is_some())
                .and_then(|key| word(key, reader));
        } else if target.kind() == "qualified_identifier" {
            let (scopes, key) = unqualified(target, reader)?;
            kind = Target::Scopes(scopes);
            name = word(key, reader);
        } else {
            name = word(target.child_by_field_name("name").unwrap_or(target), reader);
        }
        Some(Self {
            holder,
            name,
            target: kind,
            is_module: reader.text(target) == "module.exports",
        })
    }
}

/// The parameters that the node around the members of `path` declares for them: those of C#'s
/// indexers and Java's records.
pub fn shared_parameters<'t>(path: &[Step<'t>], source: &str) -> Option<Node<'t>> {
    let reader = Reader::new(source);
    let owner = path.get(path.len().checked_sub(2)?)?.node;
    let list = reader.open(owner)?.child_by_field_name("parameters")?;
    reader.open(list)
}

/// The type, module, or object that a function under `path` is a member of.
fn container(
    function: Node,
    signature: Node,
    bound: Option<&Bound>,
    path: &[Step],
    reader: &Reader,
) -> Option<Box<str>> {
    if let Some(owner) = written_owner(signature, reader) {
        return Some(owner);
    }
    let Some(bound) = bound else {
        return if is_accessor(function) {
            property_of(path, reader)
        } else {
            owner_around(path, reader)
        };
    };
    match &bound.target {
        Target::Name => {
            let mut around = &path[..bound.holder];
            if is_property_parameter(path[bound.holder].node) {
                let class = around.iter().rposition(|step| is_type(step.kind))?;
                around = &path[..=class];
            }
            owner_around(around, reader)
        }
        Target::Member(_) => None,
        Target::Scopes(scopes) => joined_scopes(scopes, reader),
    }
}

/// The property that an accessor under `path` belongs to.
fn property_of(path: &[Step], reader: &Reader) -> Option<Box<str>> {
    let holder = path.iter().rposition(|step| is_property(step.kind))?;
    let mut around = &path[..holder];
    if path[holder].kind == "property_promotion_parameter" {
        let constructor = around.iter().rposition(|step| step.category.function)?;
        around = &path[..constructor];
    }
    let name = property_name(reader.open(path[holder].node)?, reader)?;
    let owner = owner_around(around, reader);
    Some(joined(owner.as_deref(), &[name]))
}

// code-gauge-allow functionCognitiveComplexity -- one step outward per kind of node, which share the path of keys
/// What is around a function or a property under `path` that has it as a member.
fn owner_around(path: &[Step], reader: &Reader) -> Option<Box<str>> {
    // The keys between the function and its outermost owner, innermost first.
    let mut keys: Vec<&str> = Vec::new();
    let mut rest = path;
    while let Some((step, outer)) = rest.split_last() {
        // Each function in deeply nested objects would otherwise repeat the whole path.
        if keys.len() > MAX_KEYS {
            return None;
        }
        reader.take(1)?;
        rest = outer;
        if is_type(step.kind) {
            if !is_transparent(step.node, reader) {
                return type_name(step.node, outer, reader).map(|name| joined(Some(&name), &keys));
            }
        } else if step.kind == "object" {
            let Some(bound) = Bound::read(step.node, outer, reader) else {
                // Such as `{ a: { b() {} } }` in `return { a: { b() {} } }`.
                return (!keys.is_empty()).then(|| joined(None, &keys));
            };
            rest = &outer[..bound.holder];
            if let Target::Member(target) = bound.target {
                return target.map(|target| joined(Some(target), &keys));
            }
            keys.extend(bound.name);
            let holder = outer[bound.holder].kind;
            if holder != "pair" && !holder.contains("field_definition") {
                return bound.name.map(|_| joined(None, &keys));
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
fn type_name(node: Node, path: &[Step], reader: &Reader) -> Option<Box<str>> {
    let field = match node.kind() {
        "impl_item" => "type",
        "instance" => "head",
        "singleton_class" => "value",
        _ => "name",
    };
    let Some(name) = header_field(node, field, reader) else {
        return Bound::read(node, path, reader)?.name.map(Into::into);
    };
    if name.kind() == "qualified_identifier" {
        let (mut scopes, name) = unqualified(name, reader)?;
        scopes.push(name);
        return joined_scopes(&scopes, reader);
    }
    if node.kind() == "singleton_class" {
        return word(name, reader).map(Into::into);
    }
    text(name, reader).map(Into::into)
}

/// Whether the members belong to what is around the node, as in C++'s `namespace { }` and Ruby's
/// `class << self`.
fn is_transparent(node: Node, reader: &Reader) -> bool {
    match node.kind() {
        "namespace_definition" => header_field(node, "name", reader).is_none(),
        "singleton_class" => {
            header_field(node, "value", reader).is_some_and(|object| object.kind() == "self")
        }
        _ => false,
    }
}

/// A part of the declaration of a type that comes before its members.
fn header_field<'t>(node: Node<'t>, field: &str, reader: &Reader) -> Option<Node<'t>> {
    reader.take(MAX_HEADER.min(node.child_count() as usize))?;
    let mut cursor = node.walk();
    let mut has_next = cursor.goto_first_child();
    for _ in 0..MAX_HEADER {
        if !has_next {
            break;
        }
        if cursor.field_name() == Some(field) {
            return Some(cursor.node());
        }
        has_next = cursor.goto_next_sibling();
    }
    None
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

fn property_name<'s>(property: Node, reader: &Reader<'s>) -> Option<&'s str> {
    if property.kind() == "indexer_declaration" {
        return Some("this");
    }
    let name = declared_property(property, reader)?;
    // PHP's `$a` is `$this->a` elsewhere.
    text(name, reader).map(|name| name.trim_start_matches('$'))
}

/// The name in the declaration of a property. Kotlin and PHP nest it, and what is written before it
/// can look like a name.
fn declared_property<'t>(property: Node<'t>, reader: &Reader) -> Option<Node<'t>> {
    if let Some(name) = property.child_by_field_name("name") {
        return Some(name);
    }
    let parts = code_children(property);
    let element = (parts.into_iter())
        .find(|part| matches!(part.kind(), "variable_declaration" | "property_element"))?;
    let element = reader.open(element)?;
    (element.child_by_field_name("name")).or_else(|| first_identifier(element))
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
fn written_owner(signature: Node, reader: &Reader) -> Option<Box<str>> {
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
        return Some(text(kind, reader)?.into());
    }
    if signature.kind() == "singleton_method" {
        let object = signature.child_by_field_name("object")?;
        return (object.kind() != "self")
            .then(|| word(object, reader))?
            .map(Into::into);
    }
    let mut node = signature;
    while let Some(declarator) = super::declarator(node) {
        node = declarator;
    }
    joined_scopes(&unqualified(node, reader)?.0, reader)
}

/// The scopes and the name in C++'s `a::B<T>::c`.
fn unqualified<'t>(mut name: Node<'t>, reader: &Reader) -> Option<(Vec<Node<'t>>, Node<'t>)> {
    let mut scopes = Vec::new();
    while name.kind() == "qualified_identifier"
        && let Some(inner) = reader.open(name)?.child_by_field_name("name")
    {
        scopes.extend(name.child_by_field_name("scope"));
        name = inner;
    }
    Some((scopes, name))
}

/// The members of `A<T>` belong to the same type whether they are written in it or outside.
fn joined_scopes(scopes: &[Node], reader: &Reader) -> Option<Box<str>> {
    let scopes: Option<Vec<_>> = scopes.iter().map(|&scope| text(scope, reader)).collect();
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
            | "machine_declaration"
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

/// The nearest node of `path` that binds `node`, with the child of it that holds `node`.
fn binding<'t>(node: Node<'t>, path: &[Step<'t>], reader: &Reader) -> Option<(usize, Node<'t>)> {
    let mut value = node;
    for (index, step) in path.iter().enumerate().rev() {
        // A type binds none of its members.
        if is_type(step.kind) {
            return None;
        }
        reader.open(step.node)?;
        if !passes_outward(path, index, value, reader) {
            let outer = index.checked_sub(1).map(|outer| path[outer].node);
            let is_argument = step.kind == "keyword_argument"
                || step.kind == "pair" && outer.is_some_and(|args| args.kind() == "argument_list");
            return (!is_argument).then_some((index, value));
        }
        value = step.node;
    }
    None
}

/// Whether what is around the node at `index` of `path` gets the value of the expression `value`.
fn passes_outward(path: &[Step], index: usize, value: Node, reader: &Reader) -> bool {
    let step = &path[index];
    let outer = index.checked_sub(1).map(|outer| path[outer].node);
    match step.kind {
        "arguments" => {
            first_code_child(step.node) == Some(value)
                && outer.is_some_and(|call| returns_argument(call, reader))
        }
        "call_expression" => value.kind() == "arguments" && returns_argument(step.node, reader),
        "call" => matches!(value.kind(), "block" | "do_block") && returns_block(step.node, reader),
        // Haskell's `f = \x -> x`.
        "match" => {
            step.node.child_by_field_name("expression") == Some(value)
                && outer.is_some_and(|bind| bind.kind() == "bind")
        }
        "expression_list" | "literal_element" | "reference_expression" => true,
        // One of several possible values, as in `a || b`, does not have the name to itself.
        _ => wrapped_value(step.node) == Some(value),
    }
}

/// Whether the call is one of React's wrappers, whose result stands for their first argument.
fn returns_argument(call: Node, reader: &Reader) -> bool {
    let function = reader
        .open(call)
        .and_then(|call| call.child_by_field_name("function"));
    function.is_some_and(|function| {
        ["memo", "forwardRef", "useCallback"].iter().any(|wrapper| {
            (reader.text(function).strip_suffix(wrapper))
                .is_some_and(|object| object.is_empty() || object.ends_with('.'))
        })
    })
}

/// Whether the call is Ruby's `lambda { }` or `proc { }`.
fn returns_block(call: Node, reader: &Reader) -> bool {
    let has_arguments = (call.child_by_field_name("arguments")).is_some_and(|arguments| {
        reader
            .open(arguments)
            .is_none_or(|it| first_code_child(it).is_some())
    });
    !has_arguments
        && call.child_by_field_name("receiver").is_none()
        && (call.child_by_field_name("method"))
            .is_some_and(|method| matches!(reader.text(method), "lambda" | "proc"))
}

/// What `holder` gives the value `value` to.
fn binding_target<'t>(holder: Node<'t>, value: Node<'t>, reader: &Reader) -> Option<Node<'t>> {
    if holder.kind() == "cascade_section" {
        let parts = code_children(holder);
        return (parts.get(1).copied()).filter(|_| parts.last() == Some(&value));
    }
    if holder.kind() == "function_value_parameters" {
        // Kotlin writes `= {}` next to the parameter.
        return (code_children(holder).into_iter())
            .take_while(|part| *part != value)
            .last()
            .filter(|part| part.kind() == "parameter")
            .and_then(|part| first_identifier(reader.open(part)?));
    }
    if !binds_value(holder, value) {
        return None;
    }
    match holder.kind() {
        "property_declaration" => return declared_property(holder, reader),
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
                .and_then(|designator| first_code_child(reader.open(designator)?));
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
    while let Some(declarator) = super::declarator(reader.open(target)?) {
        target = declarator;
    }
    Some(target)
}

/// What gets the value with `node` in it in `a, b := f, g`, where `holder` gives the list `values`
/// to `target`, or to as many names as Go's `var a, b = f, g` has.
fn paired_target<'t>(
    holder: Node<'t>,
    target: Node<'t>,
    values: Node<'t>,
    node: Node,
    reader: &Reader,
) -> Option<Node<'t>> {
    let targets = if matches!(target.kind(), "expression_list" | "pattern_list") {
        code_children(reader.open(target)?)
    } else {
        (holder.children_by_field_name("name", &mut holder.walk()))
            .filter(Node::is_named)
            .collect()
    };
    let values = code_children(values);
    let position = (values.iter()).position(|value| value.end_byte() >= node.end_byte())?;
    // One call can give several values, and Python can assign the list as a tuple.
    (targets.len() == values.len()).then(|| targets[position])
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

/// The fixed key of a target like `a.b`, `a?.b`, `A::$b`, or `a['b']`. Grammars
/// differ in their fields, and some have none for `this`, but not in the order.
fn member<'t>(target: Node<'t>, reader: &Reader) -> Option<Node<'t>> {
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
            key = first_code_child(reader.open(key)?)?;
        }
        if string_content(key, reader).is_none() && !is_known_symbol(key, reader) {
            return None;
        }
    }
    Some(key)
}

/// Whether a key is one like `Symbol.iterator`.
fn is_known_symbol(key: Node, reader: &Reader) -> bool {
    key.kind() == "member_expression" && reader.text(key).starts_with("Symbol.")
}

fn is_object(kind: &str) -> bool {
    matches!(
        kind,
        "object" | "anonymous_class" | "object_creation_expression" | "object_literal"
    )
}

/// Whether the node is a name or a key, and not a pattern.
fn is_word(node: Node, reader: &Reader) -> bool {
    if node.kind() == "literal_element" {
        return (reader.open(node).and_then(first_code_child))
            .is_some_and(|key| is_word(key, reader));
    }
    node.kind() == "computed_property_name"
        || string_content(node, reader).is_some()
        || reader
            .text(node)
            .chars()
            .take(MAX_NAME_BYTES + 1)
            .all(|char| char.is_alphanumeric() || "_$#@-'\"./?!:>".contains(char))
}

fn word<'s>(node: Node, reader: &Reader<'s>) -> Option<&'s str> {
    is_word(node, reader).then(|| text(node, reader)).flatten()
}

/// The text of a name without type arguments and quotes.
fn text<'s>(node: Node, reader: &Reader<'s>) -> Option<&'s str> {
    let node = match reader.open(node)?.kind() {
        "generic_type" => node.child_by_field_name("type")?,
        "template_type" => node.child_by_field_name("name")?,
        "literal_element" | "dependent_name" => return text(first_code_child(node)?, reader),
        _ => node,
    };
    let range = string_content(node, reader).unwrap_or(node.byte_range());
    bounded(&reader.source[range])
}

/// What a string or symbol literal without interpolation spells.
fn string_content(node: Node, reader: &Reader) -> Option<std::ops::Range<usize>> {
    if node.kind() == "simple_symbol" {
        // Ruby's `:save`.
        return Some(node.start_byte() + 1..node.end_byte());
    }
    if !node.kind().contains("string") && node.kind() != "delimited_symbol" {
        return None;
    }
    let mut cursor = node.walk();
    let mut parts = (reader.open(node)?.named_children(&mut cursor))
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
