//! The spelling of number literals.

use std::borrow::Cow;

/// `0xFF`, `1e5`, and `1j`: letters that name the notation are lowercase, and digits uppercase.
pub fn spelling(text: &str) -> Cow<'_, str> {
    let lower = text.to_ascii_lowercase();
    let normalized = match lower.strip_prefix("0x") {
        Some(digits) => format!("0x{}", digits.to_ascii_uppercase()),
        // Python 2 marks long integers.
        None if lower.starts_with("0b") || lower.starts_with("0o") => lower.replace('l', "L"),
        None => with_digits_around_period(&lower.replace('l', "L")),
    };
    if normalized == text {
        Cow::Borrowed(text)
    } else {
        Cow::Owned(normalized)
    }
}

/// `1.` and `.5` as `1.0` and `0.5`, whose period is easier to see.
fn with_digits_around_period(number: &str) -> String {
    let Some((whole, rest)) = number.split_once('.') else {
        return number.to_owned();
    };
    let whole = if whole.is_empty() { "0" } else { whole };
    let zero = if rest.starts_with(|c: char| c.is_ascii_digit()) {
        ""
    } else {
        "0"
    };
    format!("{whole}.{zero}{rest}")
}
