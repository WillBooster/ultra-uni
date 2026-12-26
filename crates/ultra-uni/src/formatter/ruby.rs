//! Ruby. Rewrites of code, such as other names for a method or `=>` in place of `:`, are left to
//! linters; the README names the few tokens that change.

mod calls;
mod compounds;
mod directives;
mod expressions;
mod heredocs;
mod lists;
mod literals;
mod parentheses;
mod suites;

use std::borrow::Cow;

use super::{
    CommentContext, Doc, Formatter, IGNORE_MARKERS, Indent, LanguageFormatter, Normalized,
    Placement,
};
use crate::syntax::{Node, SyntaxTree};

pub struct Ruby;

impl LanguageFormatter for Ruby {
    fn indent(&self) -> Indent {
        Indent::Spaces(2)
    }

    fn format_node<'a>(&self, f: &Formatter<'a>, node: Node<'a>) -> Doc {
        directives::list_item(f, node)
            .or_else(|| compounds::compound(f, node))
            .or_else(|| expressions::expression(f, node))
            .or_else(|| literals::literal(f, node))
            .unwrap_or_else(|| f.text(node.text()))
    }

    fn place_comment<'a>(&self, context: &CommentContext<'a>) -> Option<Placement<'a>> {
        place_comment(context)
    }

    fn is_block_comment(&self, _text: &str) -> bool {
        false
    }

    fn comment_text<'a>(&self, text: &'a str) -> Cow<'a, str> {
        match text.strip_prefix('#') {
            // Rack 2 reads server options from `#\`. RDoc uses `#--` and `#++`, and RBS uses `#:`.
            Some(rest)
                if !rest.is_empty()
                    && !rest.starts_with(['#', '!', '\\', ':', '-', '+', ' ', '\t']) =>
            {
                Cow::Owned(format!("# {rest}"))
            }
            _ => Cow::Borrowed(text),
        }
    }

    fn starts_at_margin(&self, text: &str) -> bool {
        text.starts_with("=begin")
    }

    fn normalize_comment(&self, text: &str) -> String {
        self.comment_text(text.trim_end()).into_owned()
    }

    fn data<'a>(&self, tree: &'a SyntaxTree<'a>) -> Option<&'a str> {
        let last = tree.root().children().last()?;
        (last.kind() == "uninterpreted").then(|| last.text())
    }

    fn is_ignore_comment(&self, text: &str) -> bool {
        IGNORE_MARKERS.contains(&text.trim_start_matches('#').trim())
    }

    fn normalize<'a>(&self, node: Node<'a>) -> Normalized<'a> {
        normalize(node)
    }
}

/// Whether statements and the comment lines between them are children of a node of this kind.
fn is_suite(kind: &str) -> bool {
    matches!(
        kind,
        "program"
            | "body_statement"
            | "then"
            | "else"
            | "do"
            | "ensure"
            | "begin"
            | "block_body"
            | "begin_block"
            | "end_block"
            | "parenthesized_statements"
    )
}

/// Whether a node of this kind has a header before its suite.
fn has_header(kind: &str) -> bool {
    matches!(
        kind,
        "class"
            | "singleton_class"
            | "module"
            | "method"
            | "singleton_method"
            | "if"
            | "unless"
            | "elsif"
            | "while"
            | "until"
            | "for"
            | "case"
            | "case_match"
            | "when"
            | "in_clause"
            | "rescue"
            | "do_block"
            | "block"
    )
}

fn is_clause(kind: &str) -> bool {
    matches!(
        kind,
        "elsif" | "else" | "rescue" | "ensure" | "when" | "in_clause"
    )
}

// code-gauge-allow functionCognitiveComplexity -- one rule per kind of node that a comment is in
// code-gauge-allow functionNcss -- one rule per kind of node that a comment is in
fn place_comment<'a>(context: &CommentContext<'a>) -> Option<Placement<'a>> {
    let CommentContext {
        enclosing,
        preceding,
        following,
        starts_line,
        ..
    } = *context;
    let kind = enclosing.kind();
    // Empty clauses can end at their keyword, leaving their comments in the enclosing node.
    if following.is_none()
        && let Some(ensure) = preceding.and_then(empty_ensure)
    {
        return Some(Placement::Dangling(ensure));
    }
    if is_suite(kind) {
        return (starts_line || preceding.is_none()).then_some(Placement::Dangling(enclosing));
    }
    if let (Some(clause), "case" | "case_match") = (preceding, kind)
        && is_clause(clause.kind())
    {
        let body = clause.field("body");
        return match following {
            _ if body.is_none_or(suites::is_empty) => {
                Some(Placement::Dangling(body.unwrap_or(clause)))
            }
            _ if !starts_line => Some(Placement::Trailing(clause)),
            None => Some(Placement::Dangling(enclosing)),
            Some(_) => None,
        };
    }
    if has_header(kind) {
        if let Some(suite) = preceding
            && let Some(placement) = after_suite(suite, starts_line, following.is_none())
        {
            return Some(placement);
        }
        return match following {
            Some(clause) if is_clause(clause.kind()) => {
                let is_case = matches!(kind, "case" | "case_match");
                (!is_case || !starts_line).then_some(Placement::Dangling(enclosing))
            }
            Some(suite) if is_suite(suite.kind()) => Some(Placement::Dangling(if starts_line {
                suite
            } else {
                enclosing
            })),
            Some(_) => None,
            None => Some(Placement::Dangling(enclosing)),
        };
    }
    match kind {
        // Printed before the period that starts the next line.
        "call" if starts_line => Some(Placement::Dangling(enclosing)),
        "assignment" | "operator_assignment" => Some(Placement::Dangling(enclosing)),
        "argument_list" | "array" | "hash" | "method_parameters" if preceding.is_none() => {
            let before = suites::before(context.comment);
            before
                .ends_with(['(', '[', '{'])
                .then_some(Placement::Dangling(enclosing))
        }
        _ => None,
    }
}

// The grammar can leave embedded documents and comments after semicolons outside the final suite.
fn after_suite(mut suite: Node, starts_line: bool, is_last: bool) -> Option<Placement> {
    while suite.kind() == "elsif" {
        suite = suite
            .field("alternative")
            .or_else(|| suite.field("consequence"))?;
    }
    if starts_line {
        return (is_last && matches!(suite.kind(), "then" | "else"))
            .then_some(Placement::Dangling(suite));
    }
    if !matches!(
        suite.kind(),
        "then" | "else" | "body_statement" | "block_body" | "do"
    ) {
        return None;
    }
    suite
        .code_children()
        .filter(|node| node.kind() != "empty_statement")
        .last()
        .map(Placement::Trailing)
}

fn empty_ensure(node: Node) -> Option<Node> {
    let last = if node.kind() == "body_statement" {
        node.at_index(node.subtree_end() - 1).parent()?
    } else {
        node
    };
    (last.kind() == "ensure" && suites::is_empty(last)).then_some(last)
}

// code-gauge-allow functionCognitiveComplexity -- one arm per kind of node
// code-gauge-allow functionNcss -- one arm per kind of node
fn normalize<'a>(node: Node<'a>) -> Normalized<'a> {
    let kind = node.kind();
    let parent = node.parent().map_or("", Node::kind);
    if !node.is_named() {
        return match kind {
            ";" | "then" => Normalized::Skip,
            "do" if parent == "do" => Normalized::Skip,
            "do" | "end" | "{" | "}" if matches!(parent, "block" | "do_block") => Normalized::Skip,
            "," if lists::is_optional_comma(node) => Normalized::Skip,
            "(" | ")" => match node.parent() {
                Some(_) if matches!(parent, "method_parameters" | "lambda_parameters") => {
                    Normalized::Skip
                }
                Some(outer) if parentheses::is_dropped(outer) => Normalized::Skip,
                _ => Normalized::Keep,
            },
            _ => Normalized::Keep,
        };
    }
    match kind {
        "empty_statement" | "heredoc_body" => Normalized::Skip,
        "method_parameters" | "lambda_parameters" if node.code_children().next().is_none() => {
            Normalized::Skip
        }
        "then" | "body_statement" | "block_body" if suites::is_empty(node) => Normalized::Skip,
        "parenthesized_statements" if parentheses::is_dropped(node) => Normalized::Unwrap,
        "if" | "unless" | "if_modifier" | "unless_modifier" => {
            match compounds::condition_and_statement(node) {
                Some(parts) if kind.starts_with("if") => Normalized::Parts("if", parts.to_vec()),
                Some(parts) => Normalized::Parts("unless", parts.to_vec()),
                None => Normalized::Keep,
            }
        }
        "block" | "do_block" => Normalized::As("block"),
        "block_body" => Normalized::As("body"),
        "body_statement" if parent == "do_block" => Normalized::As("body"),
        "chained_string" => Normalized::As("adjacent"),
        "string" | "delimited_symbol" if !literals::has_code(node) => {
            Normalized::Text(Cow::Owned(literals::value(node)))
        }
        "string_array" | "symbol_array" => {
            Normalized::Text(Cow::Owned(literals::array_value(node)))
        }
        "heredoc_beginning" => Normalized::Text(Cow::Owned(heredocs::value(node))),
        _ => Normalized::Keep,
    }
}
