use std::collections::{HashMap, HashSet};

use tree_sitter::Node;

use crate::tree::{next_code_sibling, walk};

pub fn check(
    language: &str,
    source: &str,
    root: Node,
    mut report: impl FnMut(Node, &'static str, &'static str),
) {
    let javascript = matches!(language, "javascript" | "typescript" | "tsx");
    walk(root, |node, _| {
        if node.is_error() || node.is_missing() {
            return false;
        }
        match node.kind() {
            "except_clause" if language == "python" => check_except(node, &mut report),
            "block" if matches!(language, "java" | "python") => {
                check_reachability(node, &mut report)
            }
            "dictionary" if language == "python" => check_keys(node, source, &mut report),
            "start_tag" | "self_closing_tag" | "void_element" if language == "html" => {
                check_attributes(node, source, &mut report)
            }
            "switch_statement" if javascript || matches!(language, "c" | "cpp" | "php") => {
                check_cases(node, source, &mut report);
            }
            "if_statement" => check_conditional(node, source, &mut report),
            "if_expression" if language == "kotlin" => check_conditional(node, source, &mut report),
            _ if javascript => check_javascript(node, source, &mut report),
            _ => {}
        }
        true
    });
}

fn check_javascript(
    node: Node,
    source: &str,
    report: &mut impl FnMut(Node, &'static str, &'static str),
) {
    match node.kind() {
        "debugger_statement" => report(node, "debugger", "Remove the debugger statement"),
        "array" => check_array(node, report),
        "jsx_opening_element" | "jsx_self_closing_element" => {
            check_jsx_attributes(node, source, report)
        }
        "with_statement" => {
            if let Some(keyword) = node.child(0) {
                report(
                    keyword,
                    "with-statement",
                    "Avoid implicit name lookup through with",
                );
            }
        }
        "statement_block" | "switch_case" | "switch_default" => check_reachability(node, report),
        "object" => check_keys(node, source, report),
        _ => {}
    }
}

fn check_except(node: Node, report: &mut impl FnMut(Node, &'static str, &'static str)) {
    if node.child_by_field_name("value").is_none()
        && let Some(keyword) = node.child(0).filter(|keyword| keyword.kind() == "except")
    {
        report(keyword, "bare-except", "Specify the exceptions to catch");
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Property {
    Value,
    Getter,
    Setter,
    BothAccessors,
}

fn check_keys(node: Node, source: &str, report: &mut impl FnMut(Node, &'static str, &'static str)) {
    let mut keys = HashMap::new();
    let mut cursor = node.walk();
    for property in node.named_children(&mut cursor) {
        if let Some((key, definition)) = property_key(property)
            && let Some(name) = static_key(key, source)
            // The colon form sets the object's prototype instead of defining a data property.
            && !(node.kind() == "object" && property.kind() == "pair" && name == "__proto__")
            && let Some(previous) = keys.insert(name, definition)
        {
            let complementary = matches!(
                (previous, definition),
                (Property::Getter, Property::Setter) | (Property::Setter, Property::Getter)
            );
            if complementary || previous == Property::BothAccessors && definition != Property::Value
            {
                keys.insert(name, Property::BothAccessors);
            }
            if !complementary {
                report(key, "duplicate-key", "Key overwrites an earlier entry");
            }
        }
    }
}

fn property_key(property: Node) -> Option<(Node, Property)> {
    let mut cursor = property.walk();
    match property.kind() {
        "pair" => Some((property.child_by_field_name("key")?, Property::Value)),
        "shorthand_property_identifier" => Some((property, Property::Value)),
        "method_definition" => {
            let kind = property
                .children(&mut cursor)
                .find_map(|part| match part.kind() {
                    "get" => Some(Property::Getter),
                    "set" => Some(Property::Setter),
                    _ => None,
                })
                .unwrap_or(Property::Value);
            Some((property.child_by_field_name("name")?, kind))
        }
        _ => None,
    }
}

fn static_key<'a>(key: Node, source: &'a str) -> Option<&'a str> {
    let text = &source[key.byte_range()];
    if key.has_error() || text.contains('\\') {
        return None;
    }
    if matches!(
        key.kind(),
        "property_identifier" | "shorthand_property_identifier"
    ) {
        return Some(text);
    }
    if key.kind() == "number"
        && (text == "0" || !text.starts_with('0'))
        && text.bytes().all(|b| b.is_ascii_digit())
        && text.parse::<u64>().is_ok_and(|n| n < (1 << 53))
    {
        return Some(text);
    }
    if key.kind() != "string" {
        return None;
    }
    let quote = text.chars().next()?;
    if !matches!(quote, '\'' | '"') || text.starts_with("\"\"\"") || text.starts_with("'''") {
        return None;
    }
    text.strip_prefix(quote)?.strip_suffix(quote)
}

fn check_array(node: Node, report: &mut impl FnMut(Node, &'static str, &'static str)) {
    let mut expects_element = true;
    let mut cursor = node.walk();
    for child in node.children(&mut cursor).filter(|child| !child.is_extra()) {
        if child.kind() == "," && expects_element {
            report(
                child,
                "sparse-array",
                "Array literal contains an empty slot",
            );
        }
        expects_element = matches!(child.kind(), "[" | ",");
    }
}

fn check_jsx_attributes(
    node: Node,
    source: &str,
    report: &mut impl FnMut(Node, &'static str, &'static str),
) {
    let mut names = HashSet::new();
    let mut cursor = node.walk();
    for attribute in node
        .named_children(&mut cursor)
        .filter(|child| child.kind() == "jsx_attribute")
    {
        let Some(name) = crate::tree::first_code_child(attribute) else {
            continue;
        };
        let key = if name.kind() == "jsx_namespace_name" {
            let mut cursor = name.walk();
            let mut parts = name
                .named_children(&mut cursor)
                .filter(|part| !part.is_extra());
            let (Some(namespace), Some(local)) = (parts.next(), parts.next()) else {
                continue;
            };
            (
                Some(&source[namespace.byte_range()]),
                &source[local.byte_range()],
            )
        } else {
            (None, &source[name.byte_range()])
        };
        if !names.insert(key) {
            report(name, "duplicate-attribute", "Duplicate JSX attribute");
        }
    }
}

fn check_attributes(
    node: Node,
    source: &str,
    report: &mut impl FnMut(Node, &'static str, &'static str),
) {
    let mut names = HashSet::new();
    let mut cursor = node.walk();
    for attribute in node
        .named_children(&mut cursor)
        .filter(|child| child.kind() == "attribute")
    {
        if let Some(name) = attribute.named_child(0)
            && !names.insert(source[name.byte_range()].to_ascii_lowercase())
        {
            report(name, "duplicate-attribute", "Duplicate HTML attribute");
        }
    }
}

fn check_cases(
    node: Node,
    source: &str,
    report: &mut impl FnMut(Node, &'static str, &'static str),
) {
    let Some(body) = node.child_by_field_name("body") else {
        return;
    };
    let mut seen = HashSet::new();
    let mut cursor = body.walk();
    for case in body
        .named_children(&mut cursor)
        .filter(|child| matches!(child.kind(), "case_statement" | "switch_case"))
    {
        if let Some(value) = case.child_by_field_name("value")
            && static_case(value)
            && !seen.insert(&source[value.byte_range()])
        {
            report(
                value,
                "duplicate-case",
                "An earlier case matches the same literal",
            );
        }
    }
}

fn static_case(value: Node) -> bool {
    match value.kind() {
        "encapsed_string" => static_string_contents(value),
        "heredoc" => value
            .child_by_field_name("value")
            .is_none_or(static_string_contents),
        "nowdoc" => true,
        "number_literal" | "char_literal" | "number" | "integer" | "float" | "string" | "true"
        | "false" | "boolean" | "null" => true,
        _ => false,
    }
}

fn static_string_contents(value: Node) -> bool {
    let mut cursor = value.walk();
    value
        .named_children(&mut cursor)
        .all(|part| matches!(part.kind(), "string_content" | "escape_sequence"))
}

fn check_reachability(node: Node, report: &mut impl FnMut(Node, &'static str, &'static str)) {
    let mut terminated = false;
    let mut cursor = node.walk();
    for statement in node
        .named_children(&mut cursor)
        .filter(|child| !child.is_extra())
    {
        if terminated {
            if declaration_only(statement) {
                continue;
            }
            report(
                statement,
                "unreachable-code",
                "Statement after an unconditional control transfer",
            );
            break;
        }
        terminated = matches!(
            statement.kind(),
            "return_statement"
                | "throw_statement"
                | "raise_statement"
                | "break_statement"
                | "continue_statement"
        );
    }
}

fn declaration_only(statement: Node) -> bool {
    match statement.kind() {
        "expression_statement" => statement.named_child(0).is_some_and(local_annotation),
        "variable_declaration" => {
            let mut cursor = statement.walk();
            statement
                .named_children(&mut cursor)
                .filter(|child| child.kind() == "variable_declarator")
                .all(|declarator| declarator.child_by_field_name("value").is_none())
        }
        "function_declaration"
        | "function_signature"
        | "generator_function_declaration"
        | "empty_statement"
        | "ambient_declaration"
        | "interface_declaration"
        | "type_alias_declaration"
        | "global_statement"
        | "nonlocal_statement" => true,
        _ => false,
    }
}

fn local_annotation(assignment: Node) -> bool {
    if assignment.kind() != "assignment"
        || assignment.child_by_field_name("right").is_some()
        || assignment.child_by_field_name("type").is_none()
        || !assignment
            .child_by_field_name("left")
            .is_some_and(|target| target.kind() == "identifier")
    {
        return false;
    }
    std::iter::successors(assignment.parent(), |node| node.parent())
        .find(|node| matches!(node.kind(), "function_definition" | "class_definition"))
        .is_some_and(|scope| scope.kind() == "function_definition")
}

fn check_conditional(
    node: Node,
    source: &str,
    report: &mut impl FnMut(Node, &'static str, &'static str),
) {
    if let Some(body) = node
        .child_by_field_name("consequence")
        .or_else(|| node.child_by_field_name("body"))
        .or_else(|| {
            let mut cursor = node.walk();
            node.children(&mut cursor)
                .find(|child| child.kind() == ")")
                .and_then(next_code_sibling)
        })
        && matches!(
            body.kind(),
            "empty_statement" | "expression_statement" | ";"
        )
        && &source[body.byte_range()] == ";"
    {
        report(
            body,
            "empty-conditional",
            "The if body is an empty statement",
        );
    }
}
