//! The paths that the cases of a switch add.

use tree_sitter::Node;

use crate::language::Profile;
use crate::tree::{first_code_child, walk};

/// Consecutive case labels that share the statements after them, as in `case 1: case 2: f();`,
/// which are one path together, and none when one of them is the default.
#[derive(Clone, Copy, Default)]
pub struct Labels {
    count: u32,
    defaults: u32,
    /// Whether a default without a guard is among them.
    absorbed: bool,
}

impl Labels {
    /// Adds `case` and returns whether the statements it leads to are a path of their own.
    pub fn add(&mut self, case: Node, source: &str, profile: &Profile) -> bool {
        let is_default = is_default(case, source, profile);
        self.count += 1;
        self.defaults += u32::from(is_default);
        self.absorbed |= is_default && !is_guarded(case, profile);
        if profile.stacks_labels && is_label_only(case, profile) {
            return false;
        }
        let labels = std::mem::take(self);
        !labels.absorbed && labels.defaults < labels.count
    }
}

/// Whether the case has no statements of its own, so that it runs those of the next case.
fn is_label_only(case: Node, profile: &Profile) -> bool {
    let mut cursor = case.walk();
    let mut more = cursor.goto_first_child();
    while more {
        let node = cursor.node();
        let kind = node.kind();
        // The arm of a switch expression has a value, which can be a keyword such as `this`.
        let is_label = (!node.is_named() && kind != "=>")
            || node.is_extra()
            || matches!(cursor.field_name(), Some("value" | "end_value"))
            || kind.ends_with("pattern")
            || matches!(kind, "switch_label" | "discard" | "when_clause")
            || profile.cases.contains(&kind);
        if !is_label {
            return false;
        }
        more = cursor.goto_next_sibling();
    }
    true
}

fn is_guarded(case: Node, profile: &Profile) -> bool {
    // Ruby's `when` starts a case, and Dart's and C#'s follows a pattern.
    let is_guard = |node: Node| {
        profile.chained_branches.contains(&node.kind())
            || (node.kind() == "when" && node.start_byte() > case.start_byte())
    };
    any_child(case, |child| {
        is_guard(child) || (child.kind() == "switch_label" && any_child(child, is_guard))
    })
}

/// Whether the case is what remains when no other case matches: it is written `default` or `else`,
/// or its pattern matches anything. A guard on it is a path of its own, scored apart.
fn is_default(case: Node, source: &str, profile: &Profile) -> bool {
    let is_keyword =
        |node: Node| !node.is_named() && matches!(node.kind(), "default" | "else" | "_");
    any_child(case, |child| {
        is_keyword(child) || (child.kind() == "switch_label" && any_child(child, is_keyword))
    }) || (profile.pattern_cases.contains(&case.kind()) && matches_anything(case, source, profile))
}

fn matches_anything(case: Node, source: &str, profile: &Profile) -> bool {
    let Some(mut pattern) = case
        .child_by_field_name("pattern")
        .or_else(|| first_code_child(case))
    else {
        return false;
    };
    if pattern.kind() == "match_pattern" {
        // Rust's grammar keeps the guard in the pattern.
        pattern = pattern.child(0).unwrap_or(pattern);
    }
    // A comma after the pattern makes the label a sequence, as in Python's `case _,:`.
    let mut cursor = case.walk();
    let next = (case.children(&mut cursor))
        .skip_while(|child| child.start_byte() < pattern.end_byte())
        .find(|child| !child.is_extra());
    if next.is_some_and(|next| next.kind() == ",") {
        return false;
    }
    let tokens: Vec<_> = (first_tokens(pattern).into_iter())
        .map(|token| (token.kind(), &source[token.byte_range()]))
        .collect();
    match tokens[..] {
        // A name in a Haskell guard is a condition, not a pattern.
        [(_, text)] if case.kind() == "guards" => matches!(text, "otherwise" | "True"),
        [(_, "_")] | [_, (_, "@"), (_, "_")] | [(_, "_"), (_, "as"), _] => true,
        // Rust writes constants in upper case, which its compiler warns about otherwise.
        [(_, text)] if case.kind() == "match_arm" && text.starts_with(char::is_uppercase) => false,
        [(kind, _)] => Some(kind) == profile.binding,
        // C#'s and Dart's `var x`.
        [(_, "var" | "final"), ("identifier" | "_", _)] => true,
        _ => false,
    }
}

/// The first tokens of `pattern`, up to one more than a catch-all has. It leaves out grouping
/// parentheses, the `&`, `ref`, and `mut` of Rust, and the `!` and `~` of Haskell, which say how a
/// value is bound and not which values match.
fn first_tokens(pattern: Node) -> Vec<Node> {
    let mut tokens = Vec::new();
    walk(pattern, |node, _| {
        if tokens.len() > 3 || node.is_extra() {
            return false;
        }
        // The parenthesis of a class pattern such as Python's `A()` follows a name.
        let is_prefix = matches!(node.kind(), "(" | "!" | "~") && tokens.is_empty();
        if node.child_count() == 0
            && !is_prefix
            && !matches!(node.kind(), ")" | "&" | "&&" | "ref" | "mutable_specifier")
        {
            tokens.push(node);
        }
        true
    });
    tokens
}

fn any_child(node: Node, matches: impl FnMut(Node) -> bool) -> bool {
    let mut cursor = node.walk();
    node.children(&mut cursor).any(matches)
}
