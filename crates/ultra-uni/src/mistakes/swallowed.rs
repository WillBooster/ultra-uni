//! Handlers that discard an error without any code or comment.
//!
//! A handler for one specific type names the failure that the code expects, as in
//! `except KeyError: pass`, so only the types in `BROAD` count where a language has types.
//!
//! `promise.catch(() => {})` is not one of them: it also marks a promise as handled whose error
//! another caller receives.

use std::ops::Range;

use tree_sitter::Node;

use super::{File, Mistake, comments, line_at};
use crate::tree::{code_children, next_code_sibling, walk};

const MESSAGE: &str = "This handler discards the error; handle, log or rethrow it, or add a comment inside it that says why ignoring it is right";

/// Words in a comment next to a handler that explain why it has no code.
const REASONS: &[&str] = &[
    "ignor",
    "best effort",
    "best-effort",
    "swallow",
    "suppress",
    "fail",
    "error",
    "exception",
    "optional",
    "not exist",
    "already exist",
    "does not",
    "doesn't",
    "may ",
    "might",
    "missing",
    "already",
    "silent",
    "no-op",
    "noop",
    "ok if",
    "okay",
    "fine",
    "safe",
    "harmless",
    "succe",
    "throw",
    "if possible",
    "no-empty",
    "try/catch",
    "unavailable",
    "not available",
    "support",
    "無視",
    "失敗",
    "エラー",
    "例外",
];

/// Types that cover failures of many kinds, without their namespace, and the one that asks a Java
/// thread to stop.
const BROAD: &[&str] = &[
    "BaseException",
    "Error",
    "Exception",
    "ExecutionException",
    "GeneralSecurityException",
    "IOException",
    "InterruptedException",
    "Object",
    "ReflectiveOperationException",
    "RuntimeException",
    "SQLException",
    "StandardError",
    "Throwable",
];

/// Words in the documentation of a function that explain the same.
const POLICIES: &[&str] = &[
    "ignor",
    "best effort",
    "best-effort",
    "swallow",
    "suppress",
    "silent",
    "throw",
    "no-op",
    "never fail",
    "invalid",
    "return none",
    "returns none",
    "null",
    "undefined",
    "if possible",
    "try to",
    "tries to",
    "attempt",
];

/// Parts of the name of a function that explain the same, as in `closeQuietly` and
/// `test_save_with_exception`.
const NAMES: &[&str] = &[
    "exception",
    "fail",
    "ignor",
    "quiet",
    "raise",
    "silent",
    "suppress",
    "swallow",
    "throw",
    "besteffort",
    "best_effort",
];

/// Lines this long are generated code.
const MAX_LINE: usize = 300;

/// How many bytes after a handler to search for a variable.
const MAX_TEXT: usize = 100_000;

/// How many statements of a block or arms of a match to search.
const MAX_STATEMENTS: usize = 50;

/// How many `try` statements before another to search for a comment that explains all of them.
const MAX_GROUP: usize = 5;

/// How many nodes to search for a statement that throws.
const MAX_NODES: usize = 10_000;

/// How many ancestors of a handler to search for its function.
const MAX_ANCESTORS: usize = 30;

struct Handler<'a> {
    rule: &'static str,
    /// The node to report, which starts with the keyword of the handler.
    node: Node<'a>,
    body: Range<usize>,
    /// The code whose errors the handler catches, if it is a block.
    tried: Option<Node<'a>>,
    /// The name of the variable that holds the error.
    name: Option<&'a str>,
}

pub fn check(file: File, mistakes: &mut Vec<Mistake>) {
    let mut report = |handler: Option<Handler>| {
        if let Some(handler) = handler
            && handler.discards(file)
        {
            mistakes.push(Mistake {
                rule: handler.rule,
                range: handler.node.start_byte()..handler.body.end.max(handler.node.end_byte()),
                message: MESSAGE.to_owned(),
            });
        }
    };
    match file.language {
        "javascript" | "typescript" | "tsx" => {
            file.nodes_before_empty_block("catch").for_each(|node| {
                report(clause(file, node, "no-empty"));
            })
        }
        "java" | "php" | "csharp" | "kotlin" => file
            .nodes_before_empty_block("catch")
            .for_each(|node| report(clause(file, node, "swallowed-error"))),
        "c" | "cpp" => {
            for keyword in ["catch", "__except"] {
                file.nodes_before_empty_block(keyword)
                    .for_each(|node| report(clause(file, node, "swallowed-error")));
            }
        }
        "dart" => {
            file.nodes_before_empty_block("catch")
                .for_each(|node| report(dart_clause(file, node)));
            file.nodes_at("on ")
                .for_each(|node| report(dart_type(file, node)));
        }
        "python" => file
            .nodes_at("except")
            .for_each(|node| report(python_clause(file, node))),
        "ruby" => file
            .nodes_at("rescue")
            .for_each(|node| report(ruby_clause(file, node))),
        "go" => {
            file.nodes_at("!=")
                .for_each(|node| report(go_condition(file, node)));
            file.nodes_at("recover")
                .for_each(|node| report(go_recover(node)));
        }
        "rust" => file
            .nodes_at("Err")
            .for_each(|node| report(rust_pattern(file, node))),
        "zig" => {
            file.nodes_before_empty_block("catch")
                .for_each(|node| report(zig_catch(file, node)));
        }
        "haskell" => file
            .nodes_at("SomeException")
            .for_each(|node| report(haskell_lambda(file, node))),
        _ => {}
    }
}

impl Handler<'_> {
    fn discards(&self, file: File) -> bool {
        !self.node.has_error()
            && self.is_empty(file)
            && !self.name.is_some_and(names_intent)
            && line_at(file.code, self.node.start_byte()).len() <= MAX_LINE
            && !self.is_explained(file)
            && !self.can_be_intended(file)
            && !cleans_up(self.node)
    }

    /// Reads the source and not the code, in which another configuration can hide the handling.
    fn is_empty(&self, file: File) -> bool {
        let text = file.source.get(self.body.clone()).unwrap_or("?");
        let text = text
            .strip_prefix('{')
            .and_then(|text| text.strip_suffix('}'))
            .unwrap_or(text)
            .trim();
        matches!(
            text,
            "" | ";"
                | "()"
                | "pass"
                | "..."
                | "return ()"
                | "pure ()"
                | "recover()"
                | "_ = recover()"
        )
    }

    fn is_explained(&self, file: File) -> bool {
        let start = self.node.start_byte();
        let end = self.body.end;
        // Between the keyword and the body, as in Python, or right after the body.
        let line_end = line_at(file.code, end).end;
        let rest = &file.code[end..line_end];
        let closers = rest.len()
            - rest
                .trim_start_matches([' ', '\t', '}', ')', ']', ';', ','])
                .len();
        if comments::first_in(file, start..end).is_some()
            || comments::at(file, end + closers).is_some()
        {
            return true;
        }
        let mut text = comments::above(file, start);
        // `} catch {}` can stand before the line that explains it.
        let next = file.code[end..].trim_start_matches(|c: char| c.is_whitespace() || c == '}');
        if let Some(comment) = comments::at(file, file.code.len() - next.len()) {
            text.push_str(&file.code[comment]);
        }
        if let Some(tried) = self.tried {
            text.push_str(&comments_of_try(file, tried));
        }
        let says = |text: &str, words: &[&str]| {
            let text = text.to_lowercase();
            words.iter().any(|word| text.contains(word))
        };
        let name = std::iter::successors(self.node.parent(), Node::parent)
            .take(MAX_ANCESTORS)
            .filter(|node| is_scope(node.kind()))
            .find_map(name_of)
            .map_or("", |name| file.text(name));
        says(&text, REASONS)
            || says(name, NAMES)
            || name.to_lowercase().starts_with("try")
            || says(&documentation(file, self.node), POLICIES)
    }

    /// Whether the code expects the error, or the `try` block does more than call functions. After an
    /// assignment or a `return`, the value that remains can say that there was an error.
    fn can_be_intended(&self, file: File) -> bool {
        let Some(tried) = self.tried else {
            return false;
        };
        let statements: Vec<Node> = code_children(tried)
            .into_iter()
            .filter(|child| child.end_byte() <= self.node.start_byte())
            .collect();
        // `fail()` after a call says that the code expects to get to the handler, as in a test.
        let fails = statements.last().is_some_and(|last| {
            ["fail(", "Fail(", "unreachable("]
                .iter()
                .any(|call| file.text(*last).contains(call))
        });
        fails
            || throws(tried)
            || !statements.last().is_some_and(|last| is_call(*last))
            || !statements
                .iter()
                .all(|it| is_call(*it) || is_local_declaration(*it))
    }
}

/// The name of a function, or of the variable or property that holds it. C and C++ nest the name in
/// declarators, and Dart has the signature before the body.
fn name_of(function: Node) -> Option<Node> {
    let owner = function.parent().filter(|owner| {
        ["value", "right"]
            .iter()
            .any(|field| owner.child_by_field_name(field) == Some(function))
    });
    let mut node = function
        .child_by_field_name("name")
        .or_else(|| function.child_by_field_name("declarator"))
        .or_else(|| {
            let owner = owner?;
            ["name", "key", "property", "left"]
                .iter()
                .find_map(|field| owner.child_by_field_name(field))
        })
        .or_else(|| {
            function
                .prev_named_sibling()
                .filter(|it| it.kind().contains("signature"))
        })?;
    while let Some(inner) = ["declarator", "name"]
        .iter()
        .find_map(|field| node.child_by_field_name(field))
        .or_else(|| {
            node.named_child(0)
                .filter(|it| it.kind().contains("signature"))
        })
    {
        node = inner;
    }
    Some(node)
}

/// The comments above a `try` statement and in its block.
fn comments_of_try(file: File, tried: Node) -> String {
    let mut text = String::new();
    let statement = statement_of(tried).start_byte();
    text.push_str(&comments::above(file, statement));
    // `let value;` can stand between a comment and its `try`.
    let previous = line_at(file.code, statement).start.saturating_sub(1);
    text.push_str(&comments::above(file, previous));
    // One comment can explain several `try` statements in a row.
    let kind = statement_of(tried).kind();
    std::iter::successors(statement_of(tried).prev_named_sibling(), |node| {
        node.prev_named_sibling()
    })
    .take(MAX_GROUP)
    .take_while(|node| node.kind() == kind)
    .for_each(|node| text.push_str(&comments::above(file, node.start_byte())));
    let mut cursor = tried.walk();
    for child in tried.named_children(&mut cursor).take(MAX_STATEMENTS) {
        if child.is_extra() {
            text.push_str(file.text(child));
        }
    }
    let header = tried.start_byte()..line_at(file.code, tried.start_byte()).end;
    let header = header.start..header.end.min(tried.end_byte());
    if let Some(comment) = comments::first_in(file, header) {
        text.push_str(&file.code[comment]);
    }
    text
}

/// Whether `node` is in a handler that throws, which makes the first error the one to report, as in
/// `catch (e) { try { close(); } catch {} throw e; }`.
fn cleans_up(node: Node) -> bool {
    std::iter::successors(node.parent(), Node::parent)
        .take(MAX_ANCESTORS)
        .take_while(|node| !is_scope(node.kind()))
        .find(|node| {
            matches!(
                node.kind(),
                "catch_clause" | "catch_block" | "except_clause"
            )
        })
        .is_some_and(throws)
}

/// The statement that holds `tried` and its handler. In Ruby they share one node.
fn statement_of(tried: Node) -> Node {
    if tried.kind() == "begin" {
        return tried;
    }
    tried.parent().unwrap_or(tried)
}

/// The comments above the function around `node`, or its docstring.
fn documentation(file: File, node: Node) -> String {
    let Some(function) = std::iter::successors(node.parent(), Node::parent)
        .take(MAX_ANCESTORS)
        .find(|node| is_scope(node.kind()))
    else {
        return String::new();
    };
    let mut text = comments::above(file, function.start_byte());
    let docstring = function
        .child_by_field_name("body")
        .filter(|_| file.language == "python")
        .and_then(|body| body.named_child(0))
        .filter(|first| first.kind() == "expression_statement");
    text.push_str(docstring.map_or("", |it| file.text(it)));
    text
}

fn is_scope(kind: &str) -> bool {
    [
        "function",
        "method",
        "lambda",
        "closure",
        "program",
        "module",
        "source_file",
    ]
    .iter()
    .any(|scope| kind.contains(scope))
}

fn throws(tried: Node) -> bool {
    let mut found = false;
    let mut count = 0;
    walk(tried, |node, _| {
        count += 1;
        let kind = node.kind();
        found |= matches!(
            kind,
            "throw" | "throw_statement" | "throw_expression" | "raise_statement"
        );
        let conditional = ["if", "switch", "match", "when", "try"]
            .iter()
            .any(|branch| kind.starts_with(branch));
        !found && !conditional && count < MAX_NODES
    });
    found
}

/// Whether `statement` calls a function and discards its result.
fn is_call(statement: Node) -> bool {
    let mut node = statement;
    while matches!(
        node.kind(),
        "expression_statement" | "await_expression" | "await"
    ) {
        let Some(inner) = code_children(node).last().copied() else {
            return false;
        };
        node = inner;
    }
    // Dart has no node for a call, and Ruby needs no parentheses.
    node.kind().contains("call")
        || node.kind().contains("invocation")
        || matches!(node.kind(), "selector" | "identifier")
}

/// Whether `statement` declares a variable that exists only in its block.
fn is_local_declaration(statement: Node) -> bool {
    matches!(
        statement.kind(),
        "lexical_declaration"
            | "local_variable_declaration"
            | "local_declaration_statement"
            | "property_declaration"
            | "declaration"
    )
}

/// Whether the name of an error variable says that it is meant to be ignored.
fn names_intent(name: &str) -> bool {
    let name = name.trim_start_matches(['_', '$']).to_ascii_lowercase();
    ["ignor", "expected", "tolerated", "optional"]
        .iter()
        .any(|intent| name.starts_with(intent))
}

fn clause<'a>(file: File<'a>, keyword: Node<'a>, rule: &'static str) -> Option<Handler<'a>> {
    let node = keyword.parent().filter(|node| {
        matches!(
            node.kind(),
            "catch_clause" | "catch_block" | "seh_except_clause"
        ) && node.start_byte() == keyword.start_byte()
    })?;
    let body = node.child_by_field_name("body").or_else(|| {
        code_children(node)
            .last()
            .copied()
            .filter(|it| it.kind() == "block")
    })?;
    let name = node
        .child_by_field_name("parameter")
        .or_else(|| node.child_by_field_name("name"))
        .or_else(|| {
            let parameter = code_children(node).into_iter().find(|child| {
                matches!(
                    child.kind(),
                    "catch_formal_parameter" | "identifier" | "simple_identifier"
                )
            })?;
            Some(parameter.child_by_field_name("name").unwrap_or(parameter))
        })
        .map(|name| file.text(name));
    if !catches_everything(file, node, body)
        || matches!(file.language, "java" | "kotlin") && name == Some("_")
        || file.language == "php" && name.is_some_and(|name| is_read_after(file, body, name))
    {
        return None;
    }
    let parent = node.parent()?;
    Some(Handler {
        rule,
        node,
        body: body.byte_range(),
        tried: parent.child_by_field_name("body").or_else(|| {
            code_children(parent)
                .into_iter()
                .find(|it| it.kind() == "block")
        }),
        name,
    })
}

/// Whether the types between the keyword and the body of a clause are broad.
fn catches_everything(file: File, clause: Node, body: Node) -> bool {
    if matches!(file.language, "javascript" | "typescript" | "tsx")
        || clause.kind() == "seh_except_clause"
    {
        return true;
    }
    let children = code_children(clause);
    if children
        .iter()
        .any(|child| child.kind() == "catch_filter_clause")
    {
        return false;
    }
    let header = file
        .code
        .get(clause.start_byte()..body.start_byte())
        .unwrap_or_default();
    let Some((_, header)) = header.split_once('(') else {
        return true;
    };
    header.contains("...")
        || header
            .split(|c: char| !c.is_alphanumeric() && !matches!(c, '_' | '$' | '\\' | '.' | ':'))
            .filter_map(|path| path.rsplit(['\\', '.', ':']).next())
            .any(|word| match file.language {
                "csharp" => word == "Exception",
                "cpp" => word == "exception",
                _ => BROAD.contains(&word),
            })
}

/// Whether code after a handler in the same function reads the variable `name`.
fn is_read_after(file: File, handler: Node, name: &str) -> bool {
    let end = std::iter::successors(handler.parent(), Node::parent)
        .take(MAX_ANCESTORS)
        .find(|node| is_scope(node.kind()))
        .map_or(file.code.len(), |scope| scope.end_byte());
    let rest = file.code.get(handler.end_byte()..end).unwrap_or_default();
    let rest = &rest[..rest.floor_char_boundary(MAX_TEXT)];
    let is_part = |c: char| c.is_alphanumeric() || matches!(c, '_' | '$');
    let first = rest.match_indices(name).find(|(at, _)| {
        !rest[..*at].ends_with(is_part) && !rest[at + name.len()..].starts_with(is_part)
    });
    // The next handler gives the variable another error.
    first.is_some_and(|(at, _)| {
        let before = &rest[line_at(rest, at).start..at];
        !before.contains("catch") && !before.contains("rescue")
    })
}

fn dart_clause<'a>(file: File<'a>, keyword: Node<'a>) -> Option<Handler<'a>> {
    let node = keyword.parent().filter(|it| it.kind() == "catch_clause")?;
    let name = node
        .child_by_field_name("exception")
        .map(|name| file.text(name));
    // The `empty_catches` lint of Dart accepts `catch (_) {}`.
    if name.is_some_and(|name| name.trim_matches('_').is_empty()) {
        return None;
    }
    let body = next_code_sibling(node).filter(|it| it.kind() == "block")?;
    let caught = node.prev_named_sibling().filter(|it| it.kind() == "type");
    if caught.is_some_and(|caught| !BROAD.contains(&file.text(caught))) {
        return None;
    }
    Some(dart_handler(node, body, name))
}

/// `on Exception {}`.
fn dart_type<'a>(file: File<'a>, node: Node<'a>) -> Option<Handler<'a>> {
    if node.kind() != "on" {
        return None;
    }
    let caught = next_code_sibling(node).filter(|it| BROAD.contains(&file.text(*it)))?;
    let body = next_code_sibling(caught).filter(|it| it.kind() == "block")?;
    Some(dart_handler(node, body, None))
}

fn dart_handler<'a>(node: Node<'a>, body: Node<'a>, name: Option<&'a str>) -> Handler<'a> {
    Handler {
        rule: "swallowed-error",
        node,
        body: body.byte_range(),
        tried: node.parent().and_then(|it| it.child_by_field_name("body")),
        name,
    }
}

/// Only for handlers that catch everything: `except KeyError: pass` names the failure that the
/// code expects.
fn python_clause<'a>(file: File<'a>, keyword: Node<'a>) -> Option<Handler<'a>> {
    let node = keyword.parent().filter(|it| it.kind() == "except_clause")?;
    let broad = |node: Node| {
        let name = file.text(node);
        matches!(
            name.strip_prefix("builtins.").unwrap_or(name),
            "Exception" | "BaseException"
        )
    };
    let everything = node.child_by_field_name("value").is_none_or(|value| {
        broad(value) || value.kind() == "tuple" && code_children(value).into_iter().any(broad)
    });
    let body = code_children(node)
        .pop()
        .filter(|it| it.kind() == "block")?;
    if !everything {
        return None;
    }
    let parent = node.parent()?;
    Some(Handler {
        rule: "swallowed-error",
        node,
        body: body.byte_range(),
        tried: parent.child_by_field_name("body"),
        name: node
            .child_by_field_name("alias")
            .map(|name| file.text(name)),
    })
}

/// Only for handlers without a type, `StandardError` and `Exception`, as in Python.
fn ruby_clause<'a>(file: File<'a>, keyword: Node<'a>) -> Option<Handler<'a>> {
    let node = keyword.parent().filter(|it| {
        it.kind() == "rescue" && it.is_named() && it.start_byte() == keyword.start_byte()
    })?;
    let mut end = keyword.end_byte();
    let mut name = None;
    let mut cursor = node.walk();
    for child in node.children(&mut cursor).skip(1) {
        match child.kind() {
            "exceptions" if matches!(file.text(child), "StandardError" | "Exception") => {}
            "exception_variable" => name = child.named_child(0).map(|name| file.text(name)),
            // The grammar calls both the keyword and the body `then`.
            "then" | ";" if !child.is_named() => {}
            _ => return None,
        }
        end = child.end_byte();
    }
    // An instance or global variable keeps the error for other code.
    if name.is_some_and(|name| name.starts_with(['@', '$']) || is_read_after(file, node, name))
        || ruby_raises(file, node)
    {
        return None;
    }
    // A comment on a later line is a child of the clause or follows it.
    let next = node
        .next_sibling()
        .map_or(node.end_byte(), |next| next.start_byte());
    let is_explained =
        comments::first_in(file, node.start_byte()..next.max(node.end_byte())).is_some();
    let has_else = next_code_sibling(node).is_some_and(|next| next.kind() == "else");
    (!is_explained && !has_else).then(|| Handler {
        rule: "swallowed-error",
        node,
        body: end..end,
        tried: node.parent(),
        name,
    })
}

/// Whether the code before `rescue` raises an error unconditionally, as in a test.
fn ruby_raises(file: File, rescue: Node) -> bool {
    let mut found = false;
    let mut count = 0;
    let Some(tried) = rescue.parent() else {
        return false;
    };
    walk(tried, |node, _| {
        count += 1;
        let kind = node.kind();
        found |= node.start_byte() < rescue.start_byte()
            && kind == "identifier"
            && file.text(node) == "raise";
        let conditional = ["if", "unless", "case", "rescue"]
            .iter()
            .any(|branch| kind.starts_with(branch));
        !found && !conditional && count < MAX_NODES
    });
    found
}

/// `if err != nil {}`.
fn go_condition<'a>(file: File<'a>, operator: Node<'a>) -> Option<Handler<'a>> {
    let condition = operator
        .parent()
        .filter(|it| it.kind() == "binary_expression")?;
    let name = file.text(condition.child_by_field_name("left")?);
    let lower = name.to_ascii_lowercase();
    if file.text(condition.child_by_field_name("right")?) != "nil"
        || !(lower.starts_with("err") || lower.ends_with("err"))
    {
        return None;
    }
    let node = condition.parent().filter(|it| {
        it.kind() == "if_statement" && it.child_by_field_name("condition") == Some(condition)
    })?;
    Some(Handler {
        rule: "swallowed-error",
        node: condition,
        body: node.child_by_field_name("consequence")?.byte_range(),
        tried: None,
        name: Some(name),
    })
}

/// `defer func() { recover() }()`.
fn go_recover(name: Node) -> Option<Handler> {
    let call = name.parent().filter(|it| {
        it.kind() == "call_expression" && it.child_by_field_name("function") == Some(name)
    })?;
    let body = std::iter::successors(call.parent(), Node::parent)
        .take(5)
        .find(|it| it.kind() == "block")?;
    let node = body.parent().filter(|it| it.kind() == "func_literal")?;
    let deferred = node.parent()?.parent()?;
    (deferred.kind() == "defer_statement").then(|| Handler {
        rule: "swallowed-error",
        node,
        body: body.byte_range(),
        tried: None,
        name: None,
    })
}

/// `Err(_) => {}` and `if let Err(_) = result {}`.
fn rust_pattern<'a>(file: File<'a>, constructor: Node<'a>) -> Option<Handler<'a>> {
    let pattern = constructor.parent().filter(|it| {
        it.kind() == "tuple_struct_pattern" && it.child_by_field_name("type") == Some(constructor)
    })?;
    let name = file
        .text(pattern)
        .strip_prefix("Err(")?
        .strip_suffix(')')?
        .trim();
    // Another pattern names the failure that the code expects.
    if !name.starts_with(|c: char| c == '_' || c.is_ascii_lowercase())
        || name.contains(|c: char| !c.is_ascii_alphanumeric() && c != '_')
    {
        return None;
    }
    let parent = pattern.parent()?;
    let (node, body) = match parent.kind() {
        "match_pattern" if parent.child_by_field_name("condition").is_none() => {
            let arm = parent.parent().filter(|it| it.kind() == "match_arm")?;
            // Another arm handles the errors that matter.
            let handles = |other: &Node| {
                let pattern = other.child_by_field_name("pattern");
                *other != arm && pattern.is_some_and(|it| file.text(it).contains("Err"))
            };
            let arms = arm.parent()?;
            if arms.named_child_count() > MAX_STATEMENTS {
                return None;
            }
            let arms = code_children(arms);
            // A test panics when the call succeeds.
            let expects_error = arms
                .iter()
                .filter(|other| other.kind() == "match_arm" && **other != arm)
                .all(|other| panics(file, other));
            if expects_error || arms.iter().any(handles) {
                return None;
            }
            (arm, arm.child_by_field_name("value")?)
        }
        "let_condition" => {
            let owner = parent.parent().filter(|it| it.kind() == "if_expression")?;
            (pattern, owner.child_by_field_name("consequence")?)
        }
        _ => return None,
    };
    matches!(body.kind(), "block" | "unit_expression").then(|| Handler {
        rule: "swallowed-error",
        node,
        body: body.byte_range(),
        tried: None,
        name: Some(name),
    })
}

fn panics(file: File, arm: &Node) -> bool {
    let value = arm
        .child_by_field_name("value")
        .map_or("", |value| file.text(value));
    let value = value.trim_start_matches(['{', ' ', '\n', '\r', '\t']);
    ["panic!", "unreachable!", "todo!", "unimplemented!"]
        .iter()
        .any(|call| value.starts_with(call))
}

/// `call() catch {}`.
fn zig_catch<'a>(file: File<'a>, keyword: Node<'a>) -> Option<Handler<'a>> {
    let node = keyword
        .parent()
        .filter(|it| it.kind() == "catch_expression")?;
    // `_ = call() catch {};` says that the code wants neither the value nor the error, and a
    // `defer` cannot pass an error on.
    let start = line_at(file.code, node.start_byte()).start;
    let is_deferred = std::iter::successors(node.parent(), Node::parent)
        .take(MAX_ANCESTORS)
        .take_while(|node| !is_scope(node.kind()))
        .any(|node| node.kind().contains("defer"));
    if is_deferred || file.code[start..node.start_byte()].trim() == "_ =" || zig_stops(file, node) {
        return None;
    }
    // Nothing can report that a report failed, the receiver does not show whether output goes to a
    // terminal, and a sleep fails only when it is canceled.
    let call = node.named_child(0).map_or("", |it| file.text(it));
    let (called, arguments) = call.split_once('(').unwrap_or((call, ""));
    // `unexpected(err) catch {}` passes the first error on.
    let passes_error = arguments
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .any(|word| matches!(word, "err" | "status"));
    let method = called.rsplit('.').next().unwrap_or_default();
    // The last four clean up, and nothing is left to do when that fails.
    let accepted = [
        "print",
        "write",
        "dump",
        "setColor",
        "cancel",
        "close",
        "delete",
        "unregister",
    ];
    if passes_error || accepted.iter().any(|it| method.starts_with(it)) {
        return None;
    }
    let lower = called.to_ascii_lowercase();
    if [
        "stderr",
        "stdout",
        "log",
        "terminal",
        "setname",
        "sleep",
        "flush",
        "report",
        "senderror",
    ]
    .iter()
    .any(|part| lower.contains(part))
    {
        return None;
    }
    let children = code_children(node);
    let body = children.last().filter(|it| it.kind() == "block")?;
    let payload = children.iter().find(|it| it.kind() == "payload");
    Some(Handler {
        rule: "swallowed-error",
        node: keyword,
        body: body.byte_range(),
        tried: None,
        name: payload.map(|it| file.text(*it).trim_matches('|')),
    })
}

/// Whether a block around `node` ends by stopping the program or returning an error, which makes that
/// failure the one to report.
fn zig_stops(file: File, node: Node) -> bool {
    std::iter::successors(node.parent(), Node::parent)
        .take(MAX_ANCESTORS)
        .take_while(|node| !is_scope(node.kind()))
        .filter(|node| node.kind() == "block")
        .filter_map(|block| {
            (0..block.named_child_count())
                .rev()
                .filter_map(|index| block.named_child(index as u32))
                .find(|child| !child.is_extra())
        })
        .any(|last| {
            let text = file.text(last);
            let called = text.split('(').next().unwrap_or_default();
            text.starts_with("return error.")
                || text.starts_with("unreachable")
                || ["@panic", "@trap", "exit", "fatal"]
                    .iter()
                    .any(|stop| called.ends_with(stop))
        })
}

/// `\(_ :: SomeException) -> return ()` as an argument of `catch` or `handle`.
fn haskell_lambda<'a>(file: File<'a>, constructor: Node<'a>) -> Option<Handler<'a>> {
    let lambda = std::iter::successors(constructor.parent(), Node::parent)
        .take(5)
        .find(|it| it.kind() == "lambda")?;
    let body = lambda.child_by_field_name("expression")?;
    if constructor.start_byte() >= body.start_byte() {
        return None;
    }
    let mut argument = lambda;
    while let Some(parent) = argument.parent().filter(|it| it.kind() == "parens") {
        argument = parent;
    }
    let call = argument.parent()?;
    let before = file.code.get(call.start_byte()..argument.start_byte())?;
    let catches = before
        .split(|c: char| !c.is_alphanumeric() && c != '_' && c != '\'')
        .any(|word| matches!(word, "catch" | "handle"));
    catches.then(|| Handler {
        rule: "swallowed-error",
        node: lambda,
        body: body.byte_range(),
        tried: None,
        name: None,
    })
}
