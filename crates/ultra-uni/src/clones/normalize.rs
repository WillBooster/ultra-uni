//! Token-level normalization of optional punctuation and plain string quotes.

use tree_sitter::Node;

use crate::language::{Profile, StringQuotes};
use crate::tree::first_code_child;

pub(super) fn is_optional_punctuation(
    node: Node,
    text: &str,
    source: &str,
    profile: &Profile,
) -> bool {
    if node.is_named() {
        return false;
    }
    let Some(parent) = node.parent() else {
        return false;
    };
    if parent.kind().starts_with("token_") {
        return false;
    }
    match text {
        ";" => is_statement_semicolon(node, parent, profile),
        "," => is_trailing_comma(node, parent, source),
        _ => false,
    }
}

pub(super) fn normalize_plain_string(
    node: Node,
    text: &str,
    quotes: StringQuotes,
) -> Option<String> {
    if !is_plain_string_literal(node, text, quotes) {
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
    let directive = quotes == StringQuotes::JavaScript && is_js_directive(node);
    if !directive && quote == b'"' && !inner.contains('\\') {
        return None;
    }
    Some(unescape_plain_string(
        inner,
        escape_mode(quotes, quote),
        directive,
    ))
}

fn is_statement_semicolon(node: Node, parent: Node, profile: &Profile) -> bool {
    if prev_code_sibling(node).is_none() && next_code_sibling(node).is_none() {
        return parent
            .parent()
            .is_some_and(|outer| is_statement_container(outer.kind(), profile))
            && !is_block_tail_terminator(parent, profile);
    }
    if is_control_body_owner(parent.kind())
        || in_for_header(node, parent)
        || is_block_tail_terminator(parent, profile)
    {
        return false;
    }
    next_code_sibling(node).is_none() || is_statement_container(parent.kind(), profile)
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

fn is_block_tail_terminator(statement: Node, profile: &Profile) -> bool {
    profile.tail_semicolon_discards_value
        && matches!(
            statement.kind(),
            "expression_statement" | "empty_statement" | "macro_invocation"
        )
        && statement
            .parent()
            .is_some_and(|block| block.kind() == "block")
        && std::iter::successors(statement.next_sibling(), |n| n.next_sibling())
            .find(|n| !n.is_extra() && n.kind() != "empty_statement")
            .is_some_and(|next| !next.is_named() && next.kind() == "}")
}

fn in_for_header(node: Node, parent: Node) -> bool {
    if parent.kind().contains("for") && next_code_sibling(node).is_some() {
        return true;
    }
    parent.parent().is_some_and(|outer| {
        outer.kind().contains("for") && outer.child_by_field_name("body") != Some(parent)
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

fn is_trailing_comma(node: Node, parent: Node, source: &str) -> bool {
    let allow_angle = parent.kind().contains("type_");
    let Some(close) = next_following_token(node).filter(|next| !next.is_named()) else {
        return false;
    };
    let close_text = &source[close.byte_range()];
    let is_close = match close_text {
        ")" | "]" | "}" => true,
        ">" => allow_angle,
        _ => false,
    };
    if !is_close {
        return false;
    }
    if prev_code_sibling(node).is_none_or(|prev| {
        !prev.is_named() && matches!(&source[prev.byte_range()], "[" | "(" | "{" | "<" | ",")
    }) {
        return false;
    }
    let min_elements = if close_text == ")" && parent.kind().contains("tuple") {
        2
    } else if parent.kind() == "subscript" {
        3
    } else {
        return true;
    };
    let mut cursor = parent.walk();
    parent
        .named_children(&mut cursor)
        .filter(|child| !child.is_extra())
        .nth(min_elements - 1)
        .is_some()
}

fn next_following_token(mut node: Node) -> Option<Node> {
    for _ in 0..4 {
        if let Some(mut next) = next_code_sibling(node) {
            while next.child_count() > 0 {
                let mut cursor = next.walk();
                next = next.children(&mut cursor).find(|child| !child.is_extra())?;
            }
            return Some(next);
        }
        node = node.parent()?;
    }
    None
}

fn next_code_sibling(node: Node) -> Option<Node> {
    std::iter::successors(node.next_sibling(), |n| n.next_sibling()).find(|n| !n.is_extra())
}

fn prev_code_sibling(node: Node) -> Option<Node> {
    std::iter::successors(node.prev_sibling(), |n| n.prev_sibling()).find(|n| !n.is_extra())
}

fn is_plain_string_literal(node: Node, text: &str, quotes: StringQuotes) -> bool {
    match (quotes, node.kind()) {
        (StringQuotes::JavaScript | StringQuotes::Standard | StringQuotes::Ruby, "string")
        | (StringQuotes::Php, "string" | "encapsed_string") => true,
        (StringQuotes::JavaScript, "template_string") => {
            !text.contains('\n') && !is_tagged_template(node)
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

fn is_tagged_template(node: Node) -> bool {
    node.parent().is_some_and(|parent| {
        parent.kind() == "call_expression" && parent.child_by_field_name("arguments") == Some(node)
    })
}

fn is_js_directive(node: Node) -> bool {
    if node.kind() != "string" {
        return false;
    }
    let Some(stmt) = node.parent().filter(|p| p.kind() == "expression_statement") else {
        return false;
    };
    if first_code_child(stmt) != Some(node) {
        return false;
    }
    let Some(container) = stmt.parent() else {
        return false;
    };
    let is_directive_scope = container.kind() == "program"
        || container.kind() == "statement_block"
            && container.parent().is_some_and(|owner| {
                owner.child_by_field_name("body") == Some(container)
                    && (owner.kind().contains("function")
                        || matches!(owner.kind(), "method_definition" | "class_static_block"))
            });
    is_directive_scope
        && std::iter::successors(stmt.prev_sibling(), |n| n.prev_sibling())
            .filter(|n| !n.is_extra() && n.kind() != "{")
            .all(|prev| {
                prev.kind() == "expression_statement"
                    && first_code_child(prev).is_some_and(|expr| expr.kind() == "string")
            })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum EscapeMode {
    JavaScript,
    BothQuotes,
    RawSingle,
    PhpDouble,
}

fn escape_mode(quotes: StringQuotes, quote: u8) -> EscapeMode {
    match (quotes, quote) {
        (StringQuotes::JavaScript, _) => EscapeMode::JavaScript,
        (StringQuotes::Ruby | StringQuotes::Php, b'\'') => EscapeMode::RawSingle,
        (StringQuotes::Php, _) => EscapeMode::PhpDouble,
        (StringQuotes::Standard | StringQuotes::Ruby, _) => EscapeMode::BothQuotes,
    }
}

fn unescape_plain_string(inner: &str, mode: EscapeMode, directive: bool) -> String {
    let prefix = if directive { "directive:\"" } else { "\"" };
    let mut out = String::with_capacity(inner.len() + prefix.len() + 4);
    out.push_str(prefix);
    let mut chars = inner.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        match (mode, chars.next()) {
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
    out.push('"');
    out
}

fn is_php_double_escape(ch: char) -> bool {
    matches!(
        ch,
        'n' | 'r' | 't' | 'v' | 'e' | 'f' | 'x' | 'u' | '0'..='7'
    )
}
