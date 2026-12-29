//! The one form in which each token is written.

use std::borrow::Cow;

use super::super::quotes::preferred_quotes;
use crate::syntax::Node;

/// The units that CSS defines, in their usual letter case.
const UNITS: [&str; 57] = [
    "cap", "ch", "cm", "cqb", "cqh", "cqi", "cqmax", "cqmin", "cqw", "deg", "dpcm", "dpi", "dppx",
    "dvb", "dvh", "dvi", "dvmax", "dvmin", "dvw", "em", "ex", "fr", "grad", "Hz", "ic", "in",
    "kHz", "lh", "lvb", "lvh", "lvi", "lvmax", "lvmin", "lvw", "mm", "ms", "pc", "pt", "px", "Q",
    "rad", "rcap", "rch", "rem", "rex", "ric", "rlh", "s", "svb", "svh", "svi", "svmax", "svmin",
    "svw", "turn", "vb", "vh",
];
const MORE_UNITS: [&str; 5] = ["vi", "vmax", "vmin", "vw", "x"];

pub fn token<'a>(node: Node<'a>, preferred: char) -> Cow<'a, str> {
    let text = node.text();
    match node.kind() {
        "space" => Cow::Borrowed(" "),
        "hex" | "property" | "at_keyword" => lowercase(text),
        "flag" => {
            let name = text[1..].trim_start();
            Cow::Owned(format!("!{}", name.to_ascii_lowercase()))
        }
        "number" => number(text),
        "filter" => single_spaced(text),
        "string" => Cow::Owned(preferred_quotes(text, preferred)),
        "url" => {
            let (name, rest) = text.split_at(text.find('(').map_or(0, |open| open + 1));
            let inner = &rest[..rest.len() - 1];
            Cow::Owned(format!(
                "{}{})",
                name.to_ascii_lowercase(),
                inner.trim_ascii()
            ))
        }
        "attribute" => attribute(text, preferred),
        "nth" => nth(text),
        _ => Cow::Borrowed(text),
    }
}

/// Replaces each run of whitespace outside quotes with a space.
fn single_spaced(text: &str) -> Cow<'_, str> {
    let mut result = String::with_capacity(text.len());
    let mut quote = None;
    for c in text.chars() {
        match quote {
            Some(open) if c == open => quote = None,
            None if matches!(c, '"' | '\'') => quote = Some(c),
            None if c.is_ascii_whitespace() => {
                if !result.ends_with(' ') {
                    result.push(' ');
                }
                continue;
            }
            _ => {}
        }
        result.push(c);
    }
    Cow::Owned(result)
}

fn lowercase(text: &str) -> Cow<'_, str> {
    if text.bytes().any(|byte| byte.is_ascii_uppercase()) {
        Cow::Owned(text.to_ascii_lowercase())
    } else {
        Cow::Borrowed(text)
    }
}

fn number(text: &str) -> Cow<'_, str> {
    let (sign, rest) = text.split_at(text.len() - text.trim_start_matches(['+', '-']).len());
    let after_integer = rest.trim_start_matches(is_digit);
    let integer = &rest[..rest.len() - after_integer.len()];
    let (fraction, suffix) = match after_integer.strip_prefix('.') {
        Some(rest) => rest.split_at(rest.len() - rest.trim_start_matches(is_digit).len()),
        None => ("", after_integer),
    };
    let (exponent, unit) = exponent_and_unit(suffix);
    let integer = if integer.is_empty() { "0" } else { integer };
    let has_fraction = !fraction.is_empty();
    let fraction = fraction.trim_end_matches('0');
    // Browsers take no fraction, not even `20.0`, where they need an integer, as in `z-index`.
    let fraction = if fraction.is_empty() && has_fraction && suffix.is_empty() {
        "0"
    } else {
        fraction
    };
    let point = if fraction.is_empty() { "" } else { "." };
    let number = format!("{sign}{integer}{point}{fraction}{exponent}{unit}");
    if number == text {
        Cow::Borrowed(text)
    } else {
        Cow::Owned(number)
    }
}

fn exponent_and_unit(suffix: &str) -> (String, &str) {
    let unit = suffix
        .strip_prefix(['e', 'E'])
        .map(|rest| rest.strip_prefix(['+', '-']).unwrap_or(rest))
        .filter(|rest| rest.starts_with(is_digit))
        .map_or(suffix, |rest| rest.trim_start_matches(is_digit));
    let exponent = suffix[..suffix.len() - unit.len()].to_ascii_lowercase();
    let unit = UNITS
        .iter()
        .chain(&MORE_UNITS)
        .copied()
        .find(|known| known.eq_ignore_ascii_case(unit))
        .unwrap_or(unit);
    (exponent, unit)
}

fn is_digit(c: char) -> bool {
    c.is_ascii_digit()
}

fn attribute(text: &str, preferred: char) -> Cow<'_, str> {
    if text.contains("#{") || text.contains("@{") || text.contains("/*") {
        return quoted_attribute(text, preferred);
    }
    let inner = text[1..text.len() - 1].trim_ascii();
    let Some((before, after)) = inner.split_once('=') else {
        return Cow::Owned(format!("[{inner}]"));
    };
    let name = before.trim_end_matches(['~', '|', '^', '$', '*']);
    let operator = &before[name.len()..];
    let after = after.trim_ascii_start();
    let quote = after.chars().next().filter(|c| matches!(c, '"' | '\''));
    let value_end = match quote {
        Some(_) => after.rfind(['"', '\'']).map_or(after.len(), |end| end + 1),
        None => after
            .find(|c: char| c.is_ascii_whitespace())
            .unwrap_or(after.len()),
    };
    let (value, flag) = after.split_at(value_end);
    let value = attribute_value(value, quote, preferred);
    let flag = flag.trim_ascii();
    let space = if flag.is_empty() { "" } else { " " };
    let name = name.trim_ascii_end();
    Cow::Owned(format!("[{name}{operator}={value}{space}{flag}]"))
}

fn quoted_attribute(text: &str, preferred: char) -> Cow<'_, str> {
    let (other, replacement) = if preferred == '"' {
        ('\'', "\"")
    } else {
        ('"', "'")
    };
    if text.matches(other).count() == 2 && !text.contains(preferred) {
        Cow::Owned(text.replace(other, replacement))
    } else {
        Cow::Borrowed(text)
    }
}

fn attribute_value(value: &str, quote: Option<char>, preferred: char) -> Cow<'_, str> {
    let is_name = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_');
    match quote {
        Some(quote) if value.len() > 1 && !value[1..value.len() - 1].contains(quote) => {
            Cow::Owned(preferred_quotes(value, preferred))
        }
        // Browsers drop a rule with another value, such as a number, unless it has quotes.
        None if value.chars().all(is_name) && starts_identifier(value) => {
            Cow::Owned(format!("{preferred}{value}{preferred}"))
        }
        _ => Cow::Borrowed(value),
    }
}

fn starts_identifier(text: &str) -> bool {
    let start = text.strip_prefix('-').unwrap_or(text);
    !start.is_empty() && !start.starts_with(|c: char| c.is_ascii_digit())
}

/// The arguments of `:nth-child()` in lower case and with spaces around the sign in the middle.
fn nth(text: &str) -> Cow<'_, str> {
    let inner = text[1..text.len() - 1].trim_ascii();
    let lower = inner.to_ascii_lowercase();
    let is_number = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    let formula = (|| {
        let (step, offset) = lower.split_once('n')?;
        let digits = step.strip_prefix(['+', '-']).unwrap_or(step);
        if !digits.is_empty() && !is_number(digits) {
            return None;
        }
        let offset = offset.trim_ascii_start();
        if offset.is_empty() {
            return Some(format!("({step}n)"));
        }
        let number = offset.strip_prefix(['+', '-'])?.trim_ascii_start();
        is_number(number).then(|| format!("({step}n {} {number})", &offset[..1]))
    })();
    Cow::Owned(match formula {
        Some(formula) => formula,
        None if matches!(lower.as_str(), "odd" | "even") => format!("({lower})"),
        None if inner.contains(['"', '\'']) => format!("({inner})"),
        None => {
            let words: Vec<&str> = inner.split_ascii_whitespace().collect();
            format!("({})", words.join(" "))
        }
    })
}
