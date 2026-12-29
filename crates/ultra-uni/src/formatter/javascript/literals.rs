//! Strings, numbers, and property names.

use std::borrow::Cow;

use super::{child, is_field, is_string_statement};
use crate::{
    formatter::{Doc, Formatter, Profile, quotes::preferred_quotes, requote},
    syntax::Node,
};

pub fn string<'a>(f: &Formatter<'a>, node: Node<'a>, in_attribute: bool) -> Doc {
    let preferred = if f.oxfmt() { '\'' } else { '"' };
    if is_key(node) {
        let key = canonical_key(node, preferred, f.rules.profile());
        if !in_attribute || !key.ends_with(['"', '\'']) {
            return f.text(key);
        }
    }
    if in_attribute {
        return f.literal(requote(node.text(), '\''));
    }
    let string = canonical_string(node, preferred);
    // oxfmt only looks at escapes where it changes the quotes.
    if f.oxfmt() && string.get(..1) == node.text().get(..1) {
        f.literal(node.text())
    } else {
        f.literal(string)
    }
}

pub fn canonical_string(node: Node<'_>, preferred: char) -> Cow<'_, str> {
    let text = node.text();
    if text.len() < 2 {
        return Cow::Borrowed(text);
    }
    let inner = &text[1..text.len() - 1];
    let attribute = node.parent().is_some_and(|p| p.kind() == "jsx_attribute");
    let preferred = if attribute { '"' } else { preferred };
    if text.starts_with(preferred) && !inner.contains(['"', '\'']) {
        return Cow::Borrowed(text);
    }
    // Neither an attribute nor a directive has escapes for quotes.
    if !attribute && !node.parent().is_some_and(is_string_statement) {
        return Cow::Owned(preferred_quotes(text, preferred));
    }
    if inner.contains(['"', '\'']) && !(attribute && !inner.contains('"')) {
        return Cow::Borrowed(text);
    }
    Cow::Owned(format!("{preferred}{inner}{preferred}"))
}

/// Whether `node` is a property name whose quotes have no meaning.
pub fn is_key(node: Node) -> bool {
    let Some(parent) = node.parent() else {
        return false;
    };
    match parent.kind() {
        "pair" | "pair_pattern" => is_field(node, "key"),
        "property_signature" | "enum_assignment" | "enum_body" => is_field(node, "name"),
        // In a class, a quoted name can be an ordinary method called "constructor", and TypeScript
        // does not check that quoted fields are initialized.
        "method_definition" | "method_signature" => {
            is_field(node, "name")
                && parent
                    .parent()
                    .is_some_and(|owner| owner.kind() != "class_body")
        }
        _ => false,
    }
}

/// A property name without the quotes that it does not need.
pub fn canonical_key(node: Node<'_>, preferred: char, profile: Profile) -> Cow<'_, str> {
    let text = node.text();
    if node.kind() != "string" || text.len() < 2 {
        return Cow::Borrowed(text);
    }
    let name = &text[1..text.len() - 1];
    let is_letter = |c: char| c.is_ascii_alphabetic() || matches!(c, '_' | '$');
    let is_wide = |c: char| !c.is_ascii() && c != '・' && profile == Profile::Oxfmt;
    let is_part =
        |c| is_letter(c) || c.is_ascii_digit() || is_wide(c) && unicode_ident::is_xid_continue(c);
    // `new()` in a type is a constructor.
    if name.starts_with(|c| is_letter(c) || is_wide(c) && unicode_ident::is_xid_start(c))
        && name.chars().all(is_part)
        && name != "new"
    {
        return Cow::Borrowed(name);
    }
    canonical_string(node, preferred)
}

pub fn regex<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    if !f.oxfmt() {
        return f.text(node.text());
    }
    let flags = child(node, "flags").map_or("", Node::text);
    let pattern = node.text().strip_suffix(flags).unwrap_or(node.text());
    f.concat([f.text(pattern), f.text(sorted_flags(flags))])
}

pub fn sorted_flags(flags: &str) -> String {
    let mut flags: Vec<char> = flags.chars().collect();
    flags.sort_unstable();
    flags.into_iter().collect()
}

pub fn number<'a>(f: &Formatter<'a>, node: Node<'a>) -> Doc {
    let number = canonical_number(node.text());
    f.text(if f.oxfmt() {
        without_zeros(number)
    } else {
        number
    })
}

/// A number in lower case with a digit on each side of its point, or without the point.
pub fn canonical_number(text: &str) -> Cow<'_, str> {
    if text.bytes().all(|byte| byte.is_ascii_digit()) {
        return Cow::Borrowed(text);
    }
    let lower = text.to_ascii_lowercase();
    let formatted = if lower.starts_with("0x") || lower.starts_with("0b") || lower.starts_with("0o")
    {
        lower
    } else {
        let (digits, exponent) = match lower.split_once('e') {
            Some((digits, exponent)) => (digits, Some(exponent)),
            None => (lower.as_str(), None),
        };
        let mut formatted = String::with_capacity(lower.len() + 1);
        if digits.starts_with('.') {
            formatted.push('0');
        }
        formatted.push_str(digits.strip_suffix('.').unwrap_or(digits));
        if let Some(exponent) = exponent {
            formatted.push('e');
            formatted.push_str(exponent.strip_prefix('+').unwrap_or(exponent));
        }
        formatted
    };
    if formatted == text {
        Cow::Borrowed(text)
    } else {
        Cow::Owned(formatted)
    }
}

/// `1.50` as `1.5`, and `1.00` as `1.0`.
pub fn without_zeros(number: Cow<'_, str>) -> Cow<'_, str> {
    let Some((whole, rest)) = number.split_once('.') else {
        return number;
    };
    if number.contains('_') {
        return number;
    }
    let end = rest.find('e').unwrap_or(rest.len());
    let (fraction, exponent) = rest.split_at(end);
    let first = fraction.len().min(1);
    let kept = first + fraction[first..].trim_end_matches('0').len();
    if kept == fraction.len() {
        return number;
    }
    Cow::Owned(format!("{whole}.{}{exponent}", &fraction[..kept]))
}
