//! Token-level normalization of optional punctuation and plain string quotes.

use tree_sitter::Node;

use super::units::Token;
use crate::language::{Profile, StringQuotes};
use crate::tree::{first_code_child, next_code_sibling};

pub(super) struct Frame<'a> {
    pub node: Node<'a>,
    pub kind: &'a str,
    pub prev_unnamed: &'a str,
    pub has_code_child: bool,
    pub named_children: u32,
    pub directive_prologue: bool,
}

impl<'a> Frame<'a> {
    pub fn new(node: Node<'a>, ancestors: &[Self], profile: &Profile) -> Self {
        let kind = node.kind();
        let directive_prologue = profile.string_quotes == Some(StringQuotes::JavaScript)
            && (kind == "program"
                || kind == "statement_block"
                    && ancestors.last().is_some_and(|owner| {
                        (owner.kind.contains("function")
                            || matches!(owner.kind, "method_definition" | "class_static_block"))
                            && owner.node.child_by_field_name("body") == Some(node)
                    }));
        Self {
            node,
            kind,
            prev_unnamed: "",
            has_code_child: false,
            named_children: 0,
            directive_prologue,
        }
    }

    pub fn record_child(&mut self, child: Node<'a>, source: &'a str) {
        if child.is_extra() {
            return;
        }
        if self.directive_prologue && !matches!(child.kind(), "{" | "hash_bang_line") {
            self.directive_prologue = child.kind() == "expression_statement"
                && first_code_child(child).is_some_and(|expr| expr.kind() == "string");
        }
        self.has_code_child = true;
        if child.is_named() {
            self.prev_unnamed = "";
            self.named_children += 1;
        } else {
            self.prev_unnamed = &source[child.byte_range()];
        }
    }
}

pub(super) struct PendingComma {
    pub owner: usize,
    pub token: Token,
    depth: usize,
    allow_angle: bool,
    needs_two_for_paren_tuple: bool,
}

impl PendingComma {
    pub fn is_closed_by(&self, next_node: Node, next_depth: usize, next_text: &str) -> bool {
        !next_node.is_named()
            && self.depth <= next_depth + 3
            && match next_text {
                ")" => !self.needs_two_for_paren_tuple,
                "]" | "}" => true,
                ">" => self.allow_angle,
                _ => false,
            }
    }
}

pub(super) fn is_optional_semicolon(
    node: Node,
    text: &str,
    ancestors: &[Frame],
    source: &str,
    profile: &Profile,
) -> bool {
    if text != ";" || node.is_named() {
        return false;
    }
    let Some(parent) = ancestors.last() else {
        return false;
    };
    if parent.kind.starts_with("token_") {
        return false;
    }
    let outer = ancestors.len().checked_sub(2).map(|i| &ancestors[i]);
    let has_next = node.end_byte() < parent.node.end_byte() && next_code_sibling(node).is_some();
    if !parent.has_code_child && !has_next {
        return outer.is_some_and(|outer| is_statement_container(outer.kind, profile))
            && !is_block_tail_terminator(parent.node, outer, source, profile);
    }
    if is_control_body_owner(parent.kind)
        || in_for_header(parent, outer, has_next)
        || is_block_tail_terminator(parent.node, outer, source, profile)
    {
        return false;
    }
    is_statement_container(parent.kind, profile) || !has_next
}

pub(super) fn pending_comma(
    node: Node,
    text: &str,
    depth: usize,
    ancestors: &[Frame],
    owner: usize,
    token: Token,
) -> Result<PendingComma, Token> {
    if text != "," || node.is_named() {
        return Err(token);
    }
    let Some(parent) = ancestors.last() else {
        return Err(token);
    };
    if parent.kind.starts_with("token_")
        || !parent.has_code_child
        || matches!(parent.prev_unnamed, "[" | "(" | "{" | "<" | ",")
        || parent.kind == "subscript" && parent.named_children < 3
    {
        return Err(token);
    }
    Ok(PendingComma {
        owner,
        token,
        depth,
        allow_angle: parent.kind.contains("type_"),
        needs_two_for_paren_tuple: parent.kind.contains("tuple") && parent.named_children < 2,
    })
}

pub(super) fn normalize_plain_string(
    node: Node,
    text: &str,
    ancestors: &[Frame],
    quotes: StringQuotes,
) -> Option<String> {
    if !is_plain_string_literal(node, text, ancestors, quotes) {
        return None;
    }
    let bytes = text.as_bytes();
    if bytes.len() < 2 {
        return None;
    }
    let quote = bytes[0];
    let valid_quote = matches!(quote, b'\'' | b'"')
        || quote == b'`' && quotes == StringQuotes::JavaScript && node.kind() == "template_string";
    if !valid_quote || bytes[bytes.len() - 1] != quote {
        return None;
    }
    let inner = &text[1..text.len() - 1];
    if bytes.len() >= 6
        && inner.as_bytes().starts_with(&[quote, quote])
        && inner.as_bytes().ends_with(&[quote, quote])
    {
        return None;
    }
    let directive = quotes == StringQuotes::JavaScript && is_js_directive(node, ancestors);
    if !directive && quote == b'"' && !inner.contains('\\') {
        return None;
    }
    Some(unescape_plain_string(
        inner,
        escape_mode(quotes, quote, ancestors),
        directive,
    ))
}

fn is_control_body_owner(kind: &str) -> bool {
    matches!(
        kind,
        "if_statement"
            | "if_expression"
            | "else_clause"
            | "while_statement"
            | "for_statement"
            | "for_in_statement"
            | "for_of_statement"
            | "enhanced_for_statement"
            | "foreach_statement"
            | "for_each_statement"
            | "with_statement"
    )
}

fn is_block_tail_terminator(
    statement: Node,
    outer: Option<&Frame>,
    source: &str,
    profile: &Profile,
) -> bool {
    if !profile.tail_semicolon_discards_value
        || !matches!(
            statement.kind(),
            "expression_statement" | "empty_statement" | "macro_invocation"
        )
    {
        return false;
    }
    let Some(block) = outer.filter(|frame| frame.kind == "block") else {
        return false;
    };
    let tail = source[statement.end_byte()..block.node.end_byte()]
        .trim_start_matches(|ch: char| ch.is_ascii_whitespace() || ch == ';');
    if tail == "}" {
        return true;
    }
    tail.starts_with('/')
        && std::iter::successors(statement.next_sibling(), |n| n.next_sibling())
            .find(|n| !n.is_extra() && n.kind() != "empty_statement")
            .is_some_and(|next| !next.is_named() && next.kind() == "}")
}

fn in_for_header(parent: &Frame, outer: Option<&Frame>, has_next: bool) -> bool {
    if parent.kind.contains("for") && has_next {
        return true;
    }
    outer.is_some_and(|outer| {
        outer.kind.contains("for") && outer.node.child_by_field_name("body") != Some(parent.node)
    })
}

fn is_statement_container(kind: &str, profile: &Profile) -> bool {
    profile.statement_lists.contains(&kind)
        || matches!(
            kind,
            "program"
                | "module"
                | "source_file"
                | "translation_unit"
                | "block"
                | "statement_block"
                | "statement_list"
                | "compound_statement"
                | "declaration_list"
                | "class_body"
                | "interface_body"
                | "object_type"
        )
}

fn is_plain_string_literal(
    node: Node,
    text: &str,
    ancestors: &[Frame],
    quotes: StringQuotes,
) -> bool {
    match (quotes, node.kind()) {
        (StringQuotes::JavaScript | StringQuotes::Standard | StringQuotes::Ruby, "string")
        | (StringQuotes::Php, "string" | "encapsed_string") => true,
        (StringQuotes::JavaScript, "template_string") => {
            !text.contains('\n') && !is_tagged_template(node, ancestors)
        }
        (StringQuotes::Standard, "string_literal") => {
            let mut cursor = node.walk();
            node.children(&mut cursor)
                .filter(|child| child.kind() == "string_start")
                .nth(1)
                .is_none()
        }
        _ => false,
    }
}

fn is_tagged_template(node: Node, ancestors: &[Frame]) -> bool {
    ancestors.last().is_some_and(|parent| {
        parent.kind == "call_expression"
            && parent.node.child_by_field_name("arguments") == Some(node)
    })
}

fn is_js_directive(node: Node, ancestors: &[Frame]) -> bool {
    node.kind() == "string"
        && ancestors.len() >= 2
        && ancestors[ancestors.len() - 1].kind == "expression_statement"
        && !ancestors[ancestors.len() - 1].has_code_child
        && ancestors[ancestors.len() - 2].directive_prologue
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum EscapeMode {
    JavaScript,
    BothQuotes,
    RawSingle,
    PhpDouble,
    Verbatim,
}

fn escape_mode(quotes: StringQuotes, quote: u8, ancestors: &[Frame]) -> EscapeMode {
    match (quotes, quote) {
        (StringQuotes::JavaScript, _)
            if ancestors.last().is_some_and(|p| p.kind == "jsx_attribute") =>
        {
            EscapeMode::Verbatim
        }
        (StringQuotes::JavaScript, _) => EscapeMode::JavaScript,
        (StringQuotes::Ruby | StringQuotes::Php, b'\'') => EscapeMode::RawSingle,
        (StringQuotes::Php, _) => EscapeMode::PhpDouble,
        (StringQuotes::Standard | StringQuotes::Ruby, _) => EscapeMode::BothQuotes,
    }
}

fn unescape_plain_string(inner: &str, mode: EscapeMode, directive: bool) -> String {
    let prefix = if directive { "directive:\"" } else { "\"" };
    if mode == EscapeMode::Verbatim {
        return format!("{prefix}{}\"", inner.replace('\\', "\\\\"));
    }
    let mut out = String::with_capacity(inner.len() + prefix.len() + 4);
    out.push_str(prefix);
    let mut chars = inner.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            push_escape(&mut out, mode, chars.next());
        } else {
            out.push(ch);
        }
    }
    out.push('"');
    out
}

fn push_escape(out: &mut String, mode: EscapeMode, next: Option<char>) {
    match (mode, next) {
        (_, Some('\\')) => out.push_str("\\\\"),
        (EscapeMode::JavaScript, Some(escaped @ ('\'' | '"' | '`')))
        | (EscapeMode::BothQuotes, Some(escaped @ ('\'' | '"')))
        | (EscapeMode::RawSingle, Some(escaped @ '\''))
        | (EscapeMode::PhpDouble, Some(escaped @ ('"' | '$'))) => out.push(escaped),
        (EscapeMode::RawSingle, Some(other)) => {
            out.push_str("\\\\");
            out.push(other);
        }
        (EscapeMode::PhpDouble, Some(other)) if !is_php_double_escape(other) => {
            out.push_str("\\\\");
            out.push(other);
        }
        (_, Some(other)) => {
            out.push('\\');
            out.push(other);
        }
        (_, None) => out.push('\\'),
    }
}

fn is_php_double_escape(ch: char) -> bool {
    matches!(
        ch,
        'n' | 'r' | 't' | 'v' | 'e' | 'f' | 'x' | 'u' | '0'..='7'
    )
}
