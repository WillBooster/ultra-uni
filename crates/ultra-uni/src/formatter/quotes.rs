/// Puts a string literal in double quotes, or in single quotes if that takes fewer escapes. The
/// literal starts and ends with either quote and escapes characters with a backslash.
pub fn normalize_quotes(literal: &str) -> String {
    preferred_quotes(literal, '"')
}

pub(super) fn preferred_quotes(literal: &str, preferred: char) -> String {
    let inner = &literal[1..literal.len() - 1];
    let count = |quote: char| inner.matches(quote).count();
    let quote = match count('"').cmp(&count('\'')) {
        std::cmp::Ordering::Less => '"',
        std::cmp::Ordering::Equal => preferred,
        std::cmp::Ordering::Greater => '\'',
    };
    requote(literal, quote)
}

/// Puts a string literal in `quote`.
pub fn requote(literal: &str, quote: char) -> String {
    let inner = &literal[1..literal.len() - 1];
    let mut normalized = String::with_capacity(literal.len() + 2);
    normalized.push(quote);
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        let c = match c {
            '\\' => match chars.next() {
                Some(escaped @ ('"' | '\'')) => escaped,
                escaped => {
                    normalized.extend(std::iter::once('\\').chain(escaped));
                    continue;
                }
            },
            _ => c,
        };
        if c == quote {
            normalized.push('\\');
        }
        normalized.push(c);
    }
    normalized.push(quote);
    normalized
}
