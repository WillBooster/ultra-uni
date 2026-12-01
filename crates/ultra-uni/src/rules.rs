use std::collections::HashSet;

use tree_sitter::Node;

use crate::tree::walk;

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
            "debugger_statement" if javascript => {
                report(node, "debugger", "Remove the debugger statement")
            }
            "except_clause" if language == "python" => check_except(node, &mut report),
            "statement_block" if javascript => check_reachability(node, &mut report),
            "block" if matches!(language, "java" | "python") => {
                check_reachability(node, &mut report)
            }
            "object" if javascript => check_keys(node, source, &mut report),
            "dictionary" if language == "python" => check_keys(node, source, &mut report),
            "start_tag" | "self_closing_tag" if language == "html" => {
                check_attributes(node, source, &mut report)
            }
            "switch_statement" if javascript || matches!(language, "c" | "cpp" | "php") => {
                check_cases(node, source, &mut report);
            }
            "if_statement" => check_conditional(node, source, &mut report),
            _ => {}
        }
        true
    });
}

fn check_except(node: Node, report: &mut impl FnMut(Node, &'static str, &'static str)) {
    if node.child_by_field_name("value").is_none()
        && let Some(keyword) = node.child(0).filter(|keyword| keyword.kind() == "except")
    {
        report(keyword, "bare-except", "Specify the exceptions to catch");
    }
}

fn check_keys(node: Node, source: &str, report: &mut impl FnMut(Node, &'static str, &'static str)) {
    let mut keys = HashSet::new();
    let mut cursor = node.walk();
    for property in node.named_children(&mut cursor) {
        let key = match property.kind() {
            "pair" => property.child_by_field_name("key"),
            "shorthand_property_identifier" => Some(property),
            _ => None,
        };
        if let Some(key) = key
            && let Some(name) = static_key(key, source)
            // The colon form sets the object's prototype instead of defining a data property.
            && !(node.kind() == "object" && property.kind() == "pair" && name == "__proto__")
            && !keys.insert(name)
        {
            report(key, "duplicate-key", "Key overwrites an earlier entry");
        }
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
    if key.kind() != "string" {
        return None;
    }
    let quote = text.chars().next()?;
    if !matches!(quote, '\'' | '"') || text.starts_with("\"\"\"") || text.starts_with("'''") {
        return None;
    }
    text.strip_prefix(quote)?.strip_suffix(quote)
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
        if declaration_only(statement) {
            continue;
        }
        if terminated {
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

fn check_conditional(
    node: Node,
    source: &str,
    report: &mut impl FnMut(Node, &'static str, &'static str),
) {
    if let Some(body) = node
        .child_by_field_name("consequence")
        .or_else(|| node.child_by_field_name("body"))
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
