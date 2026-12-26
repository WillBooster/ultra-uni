//! Splits C and C++ into tokens without a grammar, so that code whose macros no grammar can read
//! still has a layout.

/// What a token is. A directive is one token from its `#` to the end of its last line.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Word,
    Number,
    /// A string or character literal.
    Text,
    Punctuation,
    LineComment,
    BlockComment,
    Directive,
    /// Lines of a conditional arm that are not code and stay as written.
    Raw,
    /// A literal or comment without an end.
    Broken,
}

#[derive(Clone, Copy, Debug)]
pub struct Token {
    pub start: u32,
    pub end: u32,
    pub kind: Kind,
    /// The line breaks before it, at most 2.
    pub newlines: u8,
}

impl Token {
    pub fn text(self, source: &str) -> &str {
        &source[self.start as usize..self.end as usize]
    }

    pub fn is_comment(self) -> bool {
        matches!(self.kind, Kind::LineComment | Kind::BlockComment)
    }

    pub fn is_code(self) -> bool {
        !matches!(
            self.kind,
            Kind::LineComment | Kind::BlockComment | Kind::Directive | Kind::Raw
        )
    }
}

/// Where the text comes from, which decides what `#` and raw strings mean.
#[derive(Clone, Copy)]
pub struct Dialect {
    pub cpp: bool,
    /// Whether the text is a part of a directive, in which `#` is an operator.
    pub in_directive: bool,
}

/// `None` if a line splice is inside a token, which nothing here can move.
// code-gauge-allow functionCognitiveComplexity -- one branch per kind of token, in the order they must be tried
// code-gauge-allow functionNcss -- one branch per kind of token, in the order they must be tried
pub fn lex(source: &str, dialect: Dialect) -> Option<Vec<Token>> {
    let initial = source.len() / 5;
    if !tokens_fit(initial) {
        return None;
    }
    let mut tokens = Vec::with_capacity(initial);
    let bytes = source.as_bytes();
    let mut at = 0;
    let mut newlines = 0;
    // Whether only whitespace and comments precede on the line.
    let mut line_start = true;
    while at < bytes.len() {
        let byte = bytes[at];
        if byte == b'\n' {
            newlines = (newlines + 1).min(2);
            line_start = true;
            at += 1;
            continue;
        }
        if let Some(length) = splice(&bytes[at..]) {
            // No token contains one of these and something else.
            let touches = |byte: Option<&u8>| {
                byte.is_some_and(|byte| !byte.is_ascii_whitespace() && !b"(){}[],;".contains(byte))
            };
            if touches(at.checked_sub(1).and_then(|before| bytes.get(before)))
                && touches(bytes.get(at + length))
            {
                return None;
            }
            newlines = newlines.max(1);
            at += length;
            continue;
        }
        if byte.is_ascii_whitespace() || byte == 0x0b {
            at += 1;
            continue;
        }
        let is_directive = byte == b'#' && line_start && !dialect.in_directive;
        let header = (byte == b'<' && dialect.cpp && follows_import(source, &tokens))
            .then(|| header_length(&source[at..]))
            .flatten();
        let (kind, length) = if let Some(length) = header {
            (Kind::Text, length)
        } else if is_directive {
            (
                Kind::Directive,
                directive_length(&source[at..], dialect.cpp),
            )
        } else {
            token(&source[at..], dialect.cpp)
        };
        if tokens.len() == tokens.capacity() && !tokens_fit(tokens.len().saturating_mul(2).max(4)) {
            return None;
        }
        tokens.push(Token {
            start: at as u32,
            end: (at + length) as u32,
            kind,
            newlines,
        });
        newlines = 0;
        line_start &= kind == Kind::BlockComment;
        at += length;
    }
    Some(tokens)
}

fn tokens_fit(count: usize) -> bool {
    crate::worker::has_room(count.saturating_mul(std::mem::size_of::<Token>()))
}

/// Whether the tokens end with the `import` of a statement that can name a header.
fn follows_import(source: &str, tokens: &[Token]) -> bool {
    let mut before = tokens.iter().rev().filter(|token| !token.is_comment());
    let mut is_next = |word: &str| {
        before
            .next()
            .is_some_and(|token| token.text(source) == word)
    };
    is_next("import") && {
        let first = before.next();
        let first = match first {
            Some(token) if token.text(source) == "export" => before.next(),
            first => first,
        };
        first.is_none_or(|token| {
            token.kind == Kind::Directive || matches!(token.text(source), ";" | "}")
        })
    }
}

/// The length of a name such as `<a/b.h>`, whose spaces count.
fn header_length(text: &str) -> Option<usize> {
    let line = text.lines().next()?;
    line.find('>').map(|end| end + 1)
}

/// The length of a backslash and the line break that it hides.
fn splice(bytes: &[u8]) -> Option<usize> {
    let rest = bytes.strip_prefix(b"\\")?;
    let blanks = rest
        .iter()
        .take_while(|byte| matches!(byte, b' ' | b'\t' | b'\r'))
        .count();
    (rest.get(blanks) == Some(&b'\n')).then_some(blanks + 2)
}

// code-gauge-allow functionCognitiveComplexity -- one branch per kind of token, in the order they must be tried
fn token(text: &str, cpp: bool) -> (Kind, usize) {
    let bytes = text.as_bytes();
    let first = bytes[0];
    let next = bytes.get(1).copied().unwrap_or(0);
    if first == b'/' && next == b'/' {
        return (Kind::LineComment, spliced_line_length(text));
    }
    if first == b'/' && next == b'*' {
        return match text[2..].find("*/") {
            Some(end) => (Kind::BlockComment, end + 4),
            None => (Kind::Broken, text.len()),
        };
    }
    if first.is_ascii_digit() || first == b'.' && next.is_ascii_digit() {
        return (Kind::Number, number_length(bytes));
    }
    if matches!(first, b'"' | b'\'') {
        return quoted(text, 0, cpp);
    }
    if is_word_byte(first) || first == b'\\' && matches!(next, b'u' | b'U') {
        let length = word_length(bytes);
        let quote = bytes.get(length).copied().unwrap_or(0);
        return match &text[..length] {
            "R" | "LR" | "uR" | "UR" | "u8R" if cpp && quote == b'"' => raw_string(text, length),
            "L" | "u" | "U" | "u8" if matches!(quote, b'"' | b'\'') => quoted(text, length, cpp),
            _ => (Kind::Word, length),
        };
    }
    (Kind::Punctuation, punctuation_length(text))
}

fn is_word_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'$') || !byte.is_ascii()
}

fn word_length(bytes: &[u8]) -> usize {
    let mut length = 0;
    while let Some(&byte) = bytes.get(length) {
        let is_escape = byte == b'\\' && matches!(bytes.get(length + 1), Some(b'u' | b'U'));
        if !is_word_byte(byte) && !is_escape {
            break;
        }
        length += 1;
    }
    length
}

fn number_length(bytes: &[u8]) -> usize {
    let mut length = 1;
    while let Some(&byte) = bytes.get(length) {
        let follows_exponent = matches!(bytes[length - 1], b'e' | b'E' | b'p' | b'P')
            // `0x1e+1` has no exponent, but the preprocessor reads it as one number too.
            && matches!(byte, b'+' | b'-');
        let separates = byte == b'\''
            && bytes
                .get(length + 1)
                .is_some_and(|&byte| is_word_byte(byte));
        if !is_word_byte(byte) && byte != b'.' && !follows_exponent && !separates {
            break;
        }
        length += 1;
    }
    length
}

/// A literal whose quote is at `open`, with the suffix that is a part of it in C++.
fn quoted(text: &str, open: usize, cpp: bool) -> (Kind, usize) {
    let bytes = text.as_bytes();
    let quote = bytes[open];
    let mut at = open + 1;
    while let Some(&byte) = bytes.get(at) {
        if byte == b'\\' {
            at += splice(&bytes[at..]).unwrap_or(2);
            continue;
        }
        if byte == b'\n' {
            break;
        }
        at += 1;
        if byte == quote {
            let suffix = if cpp { word_length(&bytes[at..]) } else { 0 };
            return (Kind::Text, at + suffix);
        }
    }
    let end = text[open..].find('\n').map_or(text.len(), |end| open + end);
    (Kind::Broken, end)
}

fn raw_string(text: &str, open: usize) -> (Kind, usize) {
    let content = &text[open + 1..];
    let Some(delimiter) = content.find('(').filter(|&length| length <= 16) else {
        return quoted(text, open, true);
    };
    let end = format!("){}\"", &content[..delimiter]);
    match content.find(&end) {
        Some(at) => {
            let length = open + 1 + at + end.len();
            (Kind::Text, length + word_length(&text.as_bytes()[length..]))
        }
        None => (Kind::Broken, text.len()),
    }
}

/// The length of the longest operator that `text` starts with. `>` is always alone, because only
/// the code around it tells whether `>>` closes two template argument lists.
pub fn punctuation_length(text: &str) -> usize {
    // `<::` is `<` and `::` unless another `:` or a `>` follows.
    if text.starts_with("<::") && !matches!(text.as_bytes().get(3), Some(b':' | b'>')) {
        return 1;
    }
    const OPERATORS: [&str; 38] = [
        "<=>", "<<=", "->*", "...", "::", "->", ".*", "++", "--", "<<", "<=", "==", "!=", "&&",
        "||", "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "##", "<:", ":>", "<%", "%>", "%:",
        "<", ">", "=", "+", "-", "*", "/", "&", "|",
    ];
    OPERATORS
        .iter()
        .find(|operator| text.starts_with(*operator))
        .map_or_else(
            || text.chars().next().map_or(1, char::len_utf8),
            |operator| operator.len(),
        )
}

/// The length of the line, including the lines that splices join to it.
fn spliced_line_length(text: &str) -> usize {
    let mut length = 0;
    for line in text.split_inclusive('\n') {
        let content = line.trim_end_matches(['\n', '\r']);
        length += line.len();
        if !content.trim_end_matches([' ', '\t']).ends_with('\\') || !line.ends_with('\n') {
            return length - (line.len() - content.len());
        }
    }
    text.trim_end().len().max(2)
}

// code-gauge-allow functionCognitiveComplexity -- one scan that skips comments and strings
fn directive_length(text: &str, cpp: bool) -> usize {
    let bytes = text.as_bytes();
    // Prose such as that of `#error` can have a single apostrophe.
    let has_literals = matches!(directive_name(text), "define" | "if" | "elif" | "include");
    let mut at = 1;
    while at < bytes.len() {
        let byte = bytes[at];
        if let Some(length) = splice(&bytes[at..]) {
            at += length;
            continue;
        }
        if byte == b'\n' {
            break;
        }
        let is_comment = byte == b'/' && matches!(bytes.get(at + 1), Some(b'/' | b'*'));
        let is_literal = has_literals && (matches!(byte, b'"' | b'\'') || is_word_byte(byte));
        at += if is_comment || is_literal {
            match token(&text[at..], cpp) {
                // The end of the line ends an unfinished literal.
                (Kind::Broken, _) if !is_comment => 1,
                (_, length) => length,
            }
        } else {
            1
        };
    }
    text[..at].trim_end().len()
}

/// The word after the `#` of a directive.
pub fn directive_name(text: &str) -> &str {
    let rest = text[1..].trim_start_matches([' ', '\t']);
    &rest[..word_length(rest.as_bytes())]
}
