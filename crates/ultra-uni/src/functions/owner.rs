//! What the code around a function calls it, and what the function is a member of.

use tree_sitter::Node;

use crate::metrics::Step;
use crate::tree::{first_code_child, next_code_sibling, wrapped_value};

/// Longer names are computed keys or patterns, which can hold functions themselves.
const MAX_NAME_BYTES: usize = 256;
const MAX_KEYS: usize = 16;
/// How many functions that each belong to `this` of the one around it are looked through.
const MAX_LEVELS: usize = 16;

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
        let bound = Bound::read(function, path, source);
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
        let container = container(
            function,
            signature,
            bound.as_ref(),
            path,
            source,
            MAX_LEVELS,
        );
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
    /// What the target itself names as the owner. Without one, the owner is what is around the
    /// holder.
    receiver: Option<Receiver<'t>>,
    /// Whether the value is what a CommonJS module exports.
    is_module: bool,
}

enum Receiver<'t> {
    Object(Node<'t>),
    Scopes(Vec<Node<'t>>),
}

impl<'t, 's> Bound<'t, 's> {
    fn read(node: Node<'t>, path: &[Step<'t>], source: &'s str) -> Option<Self> {
        let (holder, value) = binding(node, path, source)?;
        let target = binding_target(path[holder].node, value)?;
        let mut receiver = None;
        let name;
        if let Some((object, key)) = member(target, source) {
            receiver = Some(Receiver::Object(object));
            if is_known_symbol(key, source) {
                // Like the computed name of a method.
                let key = source[object.end_byte()..target.end_byte()].trim_start();
                name = key.starts_with('[').then(|| bounded(key)).flatten();
            } else {
                name = word(key, source);
            }
        } else if target.kind() == "cascade_selector" {
            // Dart's `a..b = f` and `a..['b'] = f`.
            let cascade = path[holder.checked_sub(1)?].node;
            receiver = (cascade.named_children(&mut cascade.walk()))
                .take_while(|part| part.kind() != "cascade_section")
                .last()
                .map(Receiver::Object);
            let is_subscript = target.child(0).is_some_and(|child| !child.is_named());
            name = first_code_child(target)
                .filter(|key| !is_subscript || string_content(*key).is_some())
                .and_then(|key| word(key, source));
        } else if target.kind() == "qualified_identifier" {
            let (scopes, key) = unqualified(target);
            receiver = Some(Receiver::Scopes(scopes));
            name = word(key, source);
        } else {
            name = word(target.child_by_field_name("name").unwrap_or(target), source);
        }
        Some(Self {
            holder,
            name,
            receiver,
            is_module: &source[target.byte_range()] == "module.exports",
        })
    }
}

/// The type, module, or object that a function under `path` is a member of. `levels` limits the
/// recursion.
fn container(
    function: Node,
    signature: Node,
    bound: Option<&Bound>,
    path: &[Step],
    source: &str,
    levels: usize,
) -> Option<Box<str>> {
    if let Some(owner) = written_owner(signature, source) {
        return Some(owner);
    }
    let around = bound.map_or(path, |bound| &path[..bound.holder]);
    match bound.and_then(|bound| bound.receiver.as_ref()) {
        Some(receiver) => receiver_name(receiver, around, source, levels),
        None => owner_around(function, around, source, levels),
    }
}

// code-gauge-allow functionCognitiveComplexity -- one step outward per kind of node, which share the path of keys
/// What is around a function under `path` that has it as a member.
fn owner_around(function: Node, path: &[Step], source: &str, levels: usize) -> Option<Box<str>> {
    // The keys between the function and its outermost owner, innermost first.
    let mut keys: Vec<&str> = Vec::new();
    let mut rest = path;
    while let Some((step, outer)) = rest.split_last() {
        // Each function in deeply nested objects would otherwise repeat the whole path.
        if keys.len() > MAX_KEYS {
            return None;
        }
        rest = outer;
        let node = step.node;
        if is_accessor(function) && is_property(step.kind) {
            // An indexer has no name.
            let name = node.child_by_field_name("name");
            keys.push(name.map_or(Some("this"), |name| text(name, source))?);
        } else if is_type(step.kind) {
            if !is_transparent(node) {
                return type_name(node, outer, source).map(|name| joined(Some(&name), &keys));
            }
        } else if step.kind == "object" {
            let bound = Bound::read(node, outer, source)?;
            rest = &outer[..bound.holder];
            let receiver = (bound.receiver.as_ref())
                .and_then(|receiver| receiver_name(receiver, rest, source, levels));
            // The members of a class's prototype belong to the class.
            let is_prototype = receiver.is_some() && bound.name == Some("prototype");
            keys.extend(bound.name.filter(|_| !is_prototype));
            let holder = outer[bound.holder].kind;
            let is_member = holder == "pair" || holder.contains("field_definition");
            if bound.receiver.is_some() || !is_member {
                return bound.name.map(|_| joined(receiver.as_deref(), &keys));
            }
        } else if is_object(step.kind) || step.category.function {
            return None;
        }
    }
    None
}

/// What the declaration of a type is called, or `A` for `const A = class {}` and Zig's
/// `const A = struct {};`.
fn type_name(node: Node, path: &[Step], source: &str) -> Option<Box<str>> {
    let field = match node.kind() {
        "impl_item" => "type",
        "instance" => "head",
        "singleton_class" => "value",
        _ => "name",
    };
    let Some(name) = node.child_by_field_name(field) else {
        return Bound::read(node, path, source)?.name.map(Into::into);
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

fn is_property(kind: &str) -> bool {
    matches!(
        kind,
        "property_declaration" | "indexer_declaration" | "event_declaration"
    )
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

/// The nearest node of `path` that binds `node`, with the child of it that holds `node`.
fn binding<'t>(node: Node<'t>, path: &[Step<'t>], source: &str) -> Option<(usize, Node<'t>)> {
    let mut value = node;
    for (index, step) in path.iter().enumerate().rev() {
        if !passes_outward(path, index, value, source) {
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
fn passes_outward(path: &[Step], index: usize, value: Node, source: &str) -> bool {
    let step = &path[index];
    let outer = index.checked_sub(1).map(|outer| path[outer].node);
    match step.kind {
        "arguments" => {
            first_code_child(step.node) == Some(value)
                && outer.is_some_and(|call| returns_argument(call, source))
        }
        "call_expression" => value.kind() == "arguments" && returns_argument(step.node, source),
        "call" => matches!(value.kind(), "block" | "do_block") && returns_block(step.node, source),
        // Haskell's `f = \x -> x`.
        "match" => {
            step.node.child_by_field_name("expression") == Some(value)
                && outer.is_some_and(|bind| bind.kind() == "bind")
        }
        _ => passes_value(step.node, value, source),
    }
}

/// Whether the result of the call is its first argument, or only wraps it, as with React's `memo`
/// and Rust's `Box::new`.
fn returns_argument(call: Node, source: &str) -> bool {
    call.child_by_field_name("function")
        .is_some_and(|function| {
            let function = &source[function.byte_range()];
            let is_react = matches!(
                function.rsplit('.').next(),
                Some("memo" | "forwardRef" | "useCallback")
            );
            is_react
                || matches!(
                    function,
                    "Object.freeze" | "Object.seal" | "Box::new" | "Rc::new" | "Arc::new"
                )
        })
}

/// Whether the call is Ruby's `lambda { }`, `proc { }`, or `Proc.new { }`.
fn returns_block(call: Node, source: &str) -> bool {
    let part = |field: &str| {
        call.child_by_field_name(field)
            .map(|part| &source[part.byte_range()])
    };
    let has_arguments = (call.child_by_field_name("arguments"))
        .is_some_and(|arguments| arguments.named_child_count() > 0);
    !has_arguments
        && matches!(
            (part("receiver"), part("method")),
            (None, Some("lambda" | "proc")) | (Some("Proc"), Some("new"))
        )
}

/// Whether `node` can have the value of the expression `value` in it.
fn passes_value(node: Node, value: Node, source: &str) -> bool {
    if wrapped_value(node) == Some(value) {
        return true;
    }
    match node.kind() {
        "reference_expression" | "expression_list" | "literal_element" => true,
        "ternary_expression" | "conditional_expression" | "conditional" => {
            let condition = if node.child_by_field_name("alternative").is_some() {
                node.named_child(0)
            } else {
                // Python's `a if condition else b`.
                node.named_child(1)
            };
            condition != Some(value)
        }
        "binary" | "binary_expression" | "boolean_operator" => {
            // Dart and Kotlin have no field for the operator.
            let operator = first_code_child(node).and_then(next_code_sibling);
            operator.is_some_and(|operator| {
                operator != value
                    && matches!(
                        &source[operator.byte_range()],
                        "||" | "&&" | "??" | "?:" | "or" | "and"
                    )
            })
        }
        // C++'s `+[]() {}` is a function pointer.
        "unary_expression" => node.child(0).is_some_and(|operator| operator.kind() == "+"),
        _ => false,
    }
}

/// What `holder` gives the value `value` to.
fn binding_target<'t>(holder: Node<'t>, value: Node<'t>) -> Option<Node<'t>> {
    let holds = |field: &str| holder.child_by_field_name(field) == Some(value);
    if holder.kind() == "cascade_section" {
        let is_last = holder.named_children(&mut holder.walk()).last() == Some(value);
        return holder.named_child(1).filter(|_| is_last);
    }
    // Binary expressions have a right side too.
    let assigns = holder.kind().contains("assign") || holder.kind() == "short_var_declaration";
    let is_value = holds("value")
        || holds("initializer")
        || holds("right") && assigns
        || holds("match") && holder.kind() == "bind"
        // C#, Kotlin, PHP, and Zig write the value as the last child.
        || matches!(
            holder.kind(),
            "array_element_initializer"
                | "variable_declarator"
                | "property_declaration"
                | "variable_declaration"
        ) && holder.named_children(&mut holder.walk()).last() == Some(value);
    if !is_value {
        return None;
    }
    let target = ["name", "key", "property", "pattern", "left", "declarator"]
        .iter()
        .find_map(|field| holder.child_by_field_name(field))
        .or_else(|| first_code_child(holder))
        .filter(|target| *target != value)?;
    // Go's `f := func() {}` lists its targets, and Kotlin's `val f = {}` declares one.
    if matches!(target.kind(), "expression_list" | "variable_declaration") {
        return (target.named_child_count() == 1)
            .then(|| first_code_child(target))
            .flatten();
    }
    Some(target)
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
    let mut key = target
        .named_children(&mut target.walk())
        .filter(|child| !child.is_extra() && *child != object)
        .last()?;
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

/// What the target of an assignment under `path` names as the owner, unless that is an expression
/// without a name.
fn receiver_name(
    receiver: &Receiver,
    path: &[Step],
    source: &str,
    levels: usize,
) -> Option<Box<str>> {
    let object = match receiver {
        Receiver::Scopes(scopes) => return joined_scopes(scopes, source),
        Receiver::Object(object) => *object,
    };
    let name = text(object, source)?;
    if matches!(name, "this" | "self" | "$this" | "static") {
        return type_of_this(path, source, levels);
    }
    // The members of a prototype belong to its class.
    word(object, source).map(|name| name.strip_suffix(".prototype").unwrap_or(name).into())
}

/// The type or the object that `this` is under `path`: the owner of the method around it.
fn type_of_this(path: &[Step], source: &str, mut levels: usize) -> Option<Box<str>> {
    let mut rest = path;
    while let Some((step, outer)) = rest.split_last() {
        rest = outer;
        if is_type(step.kind) && !is_transparent(step.node) {
            return (!is_namespace(step.node))
                .then(|| type_name(step.node, outer, source))
                .flatten();
        }
        // An object literal in JavaScript does not define `this`.
        if is_object(step.kind) && step.kind != "object" {
            return None;
        }
        if !step.category.function {
            continue;
        }
        levels = levels.checked_sub(1)?;
        let keeps_this = ["arrow", "lambda", "closure", "anonymous_function"]
            .iter()
            .any(|word| step.kind.contains(word));
        if !keeps_this {
            let method = step.node;
            let signature = super::signature_node(method).unwrap_or(method);
            let bound = Bound::read(method, outer, source);
            let is_free = bound.as_ref().is_none_or(|bound| bound.receiver.is_none())
                && (outer.iter().rev())
                    .find(|step| is_type(step.kind) || is_object(step.kind))
                    .is_some_and(|step| is_namespace(step.node))
                && written_owner(signature, source).is_none();
            return (!is_free)
                .then(|| container(method, signature, bound.as_ref(), outer, source, levels))
                .flatten();
        }
    }
    None
}

/// Whether the node has members but no instances.
fn is_namespace(node: Node) -> bool {
    matches!(
        node.kind(),
        "internal_module" | "mod_item" | "namespace_declaration" | "namespace_definition"
    ) || node.kind() == "module"
        // Ruby's modules are mixed into classes, and TypeScript's are not.
        && (node.child_by_field_name("body")).is_some_and(|body| body.kind() == "statement_block")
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
