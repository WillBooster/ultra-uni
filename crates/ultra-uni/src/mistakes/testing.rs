//! Tests that cannot fail or that keep the others from running.

use tree_sitter::Node;

use super::{File, Mistake};
use crate::tree::code_children;

pub fn check(file: File, mistakes: &mut Vec<Mistake>) {
    for (end, _) in file.code.match_indices('(') {
        let text = &file.code[..end];
        let Some(name) = ["expect", "only", "fit", "fdescribe"]
            .into_iter()
            .find(|name| text.ends_with(name))
        else {
            continue;
        };
        let Some(node) = file.node_at(end - name.len()..end) else {
            continue;
        };
        if name == "expect" {
            constant(file, node, mistakes);
        } else {
            focused(file, node, mistakes);
        }
    }
}

/// `it.only('name', () => {})`.
fn focused(file: File, name: Node, mistakes: &mut Vec<Mistake>) {
    let text = file.text(name);
    let mut callee = name;
    if text == "only" {
        let Some(member) = name.parent().filter(|it| {
            it.kind() == "member_expression" && it.child_by_field_name("property") == Some(name)
        }) else {
            return;
        };
        let object = member
            .child_by_field_name("object")
            .map_or("", |it| file.text(it));
        let root = object.split('.').next().unwrap_or_default();
        if !matches!(
            root,
            "it" | "test" | "describe" | "context" | "suite" | "specify"
        ) {
            return;
        }
        callee = member;
    } else if !matches!(text, "fit" | "fdescribe") || name.kind() != "identifier" {
        return;
    }
    let Some(call) = callee.parent().filter(|it| {
        it.kind() == "call_expression" && it.child_by_field_name("function") == Some(callee)
    }) else {
        return;
    };
    let arguments = call
        .child_by_field_name("arguments")
        .map_or_else(Vec::new, code_children);
    let is_test = arguments.len() >= 2
        && matches!(arguments[0].kind(), "string" | "template_string")
        && arguments[1..]
            .iter()
            .any(|it| matches!(it.kind(), "arrow_function" | "function_expression"));
    if is_test {
        let advice = if text == "only" {
            "remove `.only`".to_owned()
        } else {
            format!("rename `{text}` to `{}`", &text[1..])
        };
        mistakes.push(Mistake {
            rule: "no-focused-tests",
            range: name.byte_range(),
            message: format!("This keeps the other tests from running; {advice}"),
        });
    }
}

/// `expect(true).toBe(true)`.
fn constant(file: File, name: Node, mistakes: &mut Vec<Mistake>) {
    let Some(expect) = name.parent().filter(|it| it.kind() == "call_expression") else {
        return;
    };
    let Some(member) = expect
        .parent()
        .filter(|it| it.kind() == "member_expression")
    else {
        return;
    };
    let Some(call) = member.parent().filter(|it| it.kind() == "call_expression") else {
        return;
    };
    let matcher = member
        .child_by_field_name("property")
        .map_or("", |it| file.text(it));
    let literal = |call: Node| {
        let arguments = call
            .child_by_field_name("arguments")
            .map_or_else(Vec::new, code_children);
        let [argument] = arguments[..] else {
            return None;
        };
        let is_literal = matches!(
            argument.kind(),
            "true" | "false" | "null" | "undefined" | "number" | "string"
        );
        is_literal.then(|| file.text(argument))
    };
    let Some(actual) = literal(expect).filter(|_| file.text(name) == "expect") else {
        return;
    };
    let same = match matcher {
        "toBe" | "toEqual" | "toStrictEqual" => literal(call) == Some(actual),
        "toBeTruthy" => actual == "true",
        "toBeFalsy" => actual == "false",
        _ => false,
    };
    if same {
        mistakes.push(Mistake {
            rule: "constant-assertion",
            range: call.byte_range(),
            message: format!("This assertion compares `{actual}` with itself and always passes; assert on a result of the code under test, or delete it"),
        });
    }
}
