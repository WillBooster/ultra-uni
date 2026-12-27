use std::collections::HashSet;

use tree_sitter::Node;

use crate::tree::{KindCache, next_code_sibling, walk};

pub type Report<'a> = dyn FnMut(Node, &'static str, &'static str) + 'a;

pub fn check(
    language: &str,
    source: &str,
    root: Node,
    mut report: impl FnMut(Node, &'static str, &'static str),
) {
    let mut kinds = KindCache::new();
    walk(root, |node, _| {
        if node.is_error() || node.is_missing() {
            return false;
        }
        match kinds.get(node.kind_id(), || node.kind()) {
            "except_clause" if language == "python" => check_except(node, &mut report),
            "block" if matches!(language, "java" | "python") => {
                check_reachability(node, &mut report)
            }
            "dictionary" if language == "python" => check_keys(node, source, &mut report),
            "start_tag" | "self_closing_tag" | "void_element" if language == "html" => {
                check_attributes(node, source, &mut report)
            }
            "switch_statement" if matches!(language, "c" | "cpp" | "php") => {
                check_cases(node, source, &mut report);
            }
            "if_statement" => check_conditional(node, source, &mut report),
            "if_expression" if language == "kotlin" => check_conditional(node, source, &mut report),
            "jsx_opening_element" | "jsx_self_closing_element" => {
                check_jsx_attributes(node, source, &mut report)
            }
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
    for pair in node.named_children(&mut cursor) {
        if pair.kind() == "pair"
            && let Some(key) = pair.child_by_field_name("key")
            && let Some(name) = static_key(key, source)
            && !keys.insert(name)
        {
            report(key, "duplicate-key", "Key overwrites an earlier entry");
        }
    }
}

fn static_key<'a>(key: Node, source: &'a str) -> Option<&'a str> {
    let text = &source[key.byte_range()];
    if key.kind() != "string" || key.has_error() || text.contains('\\') {
        return None;
    }
    let quote = text.chars().next()?;
    if !matches!(quote, '\'' | '"') || text.starts_with("\"\"\"") || text.starts_with("'''") {
        return None;
    }
    text.strip_prefix(quote)?.strip_suffix(quote)
}

pub fn check_jsx_attributes(node: Node, source: &str, report: &mut Report) {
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
        .filter(|child| matches!(child.kind(), "case_statement"))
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
        "empty_statement" | "global_statement" | "nonlocal_statement" => true,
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

pub fn check_conditional(node: Node, source: &str, report: &mut Report) {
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
