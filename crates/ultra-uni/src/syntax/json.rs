//! A parser for JSON, JSON with comments, and JSON5.
//!
//! Every dialect reads all of JSON5 and reports what it does not allow as a tolerated error.

use std::{iter::Peekable, ops::Range, str::CharIndices};

use super::{SyntaxTree, TreeBuilder};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Dialect {
    Json,
    Jsonc,
    Json5,
}

pub fn parse_json(source: &str) -> SyntaxTree<'_> {
    parse(source, Dialect::Json)
}

pub fn parse_jsonc(source: &str) -> SyntaxTree<'_> {
    parse(source, Dialect::Jsonc)
}

pub fn parse_json5(source: &str) -> SyntaxTree<'_> {
    parse(source, Dialect::Json5)
}

fn parse(source: &str, dialect: Dialect) -> SyntaxTree<'_> {
    let mut parser = Parser {
        source,
        dialect,
        builder: TreeBuilder::new(source),
        containers: Vec::new(),
        open_objects: 0,
        expected: Expected::Value,
        comma: None,
    };
    parser.builder.open("document", 0);
    parser.run();
    parser.builder.close(source.len());
    parser.builder.finish()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Token {
    /// A bracket, a brace, a colon, or a comma.
    Punctuation(u8),
    Value(&'static str),
    Identifier,
    Comment,
    Invalid,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Expected {
    /// A value, which starts an array element, a member's value, or the document.
    Value,
    /// A key, which starts a member.
    Key,
    Colon,
    /// A comma or the end of the container, or the end of the file.
    End,
}

struct Parser<'s> {
    source: &'s str,
    dialect: Dialect,
    builder: TreeBuilder<'s>,
    /// The closing punctuation of each open object and array.
    containers: Vec<u8>,
    /// How many of the containers are objects.
    open_objects: usize,
    expected: Expected,
    /// The latest comma, until a value or a key follows it.
    comma: Option<Range<usize>>,
}

impl<'s> Parser<'s> {
    // One loop over the tokens with its own stack, because nesting can be arbitrarily deep.
    fn run(&mut self) {
        let mut offset = 0;
        let mut has_code = false;
        while let Some((token, range)) = self.next_token(offset) {
            if self.builder.cancelled {
                return;
            }
            offset = range.end;
            if token == Token::Comment {
                self.builder.comment(range.clone());
                if self.dialect == Dialect::Json {
                    self.tolerate(range, "JSON does not allow comments");
                }
                continue;
            }
            has_code = true;
            self.token(token, range);
        }
        let end = self.source.trim_end().len();
        if self.expected == Expected::Value && self.containers.is_empty() {
            let message = "Expected a value".to_owned();
            // Formatting has nothing to change in an empty file.
            self.builder.error(end..end, message, !has_code);
        }
        while let Some(close) = self.containers.last().copied() {
            if self.builder.cancelled {
                return;
            }
            self.missing(end, close as char);
            self.close_container(end);
        }
    }

    // code-gauge-allow functionNcss -- one arm per token of the grammar
    // code-gauge-allow functionCognitiveComplexity -- one arm per token of the grammar
    fn token(&mut self, token: Token, range: Range<usize>) {
        match token {
            Token::Punctuation(open @ (b'{' | b'[')) => {
                if !self.start_value(range.start, "an object or an array") {
                    self.builder.token(range);
                    return;
                }
                let is_object = open == b'{';
                self.builder
                    .open(if is_object { "object" } else { "array" }, range.start);
                self.set_field();
                self.builder.token(range);
                self.containers.push(if is_object { b'}' } else { b']' });
                self.open_objects += usize::from(is_object);
                self.expected = if is_object {
                    Expected::Key
                } else {
                    Expected::Value
                };
            }
            Token::Punctuation(close @ (b'}' | b']')) => self.close(close, range),
            Token::Punctuation(b',') => {
                if self.expected == Expected::End && !self.containers.is_empty() {
                    self.comma = Some(range.clone());
                    self.expected = self.element_start();
                } else {
                    self.unexpected(range.clone());
                }
                self.builder.token(range);
            }
            Token::Punctuation(_) => {
                if self.expected == Expected::Colon {
                    self.expected = Expected::Value;
                } else {
                    self.unexpected(range.clone());
                }
                self.builder.token(range);
            }
            Token::Value(kind) => self.scalar(kind, range),
            Token::Identifier => self.scalar("identifier", range),
            Token::Comment => unreachable!("comments are handled before"),
            Token::Invalid => self.invalid_value(range),
        }
    }

    fn scalar(&mut self, kind: &'static str, range: Range<usize>) {
        if self.expected == Expected::End
            && self.containers.last() == Some(&b'}')
            && matches!(kind, "string" | "identifier")
        {
            self.missing(range.start, ',');
            self.expected = Expected::Key;
        }
        if self.expected == Expected::Key {
            // JSON5 keys are identifiers or strings, and `true` is an identifier too.
            if kind == "number" && !self.source[range.clone()].starts_with(char::is_alphabetic) {
                self.unexpected(range.clone());
            } else if kind != "string" {
                self.json5_only(range.clone(), "Quote this key");
            }
            self.comma = None;
            self.builder.open("pair", range.start);
            self.builder
                .leaf(if kind == "string" { kind } else { "identifier" }, range);
            self.builder.set_field("key");
            self.expected = Expected::Colon;
            return;
        }
        if kind == "identifier" {
            self.invalid_value(range);
            return;
        }
        if !self.start_value(range.start, "a value") {
            self.builder.leaf("ERROR", range);
            return;
        }
        let end = range.end;
        self.builder.leaf(kind, range);
        self.set_field();
        self.end_value(end);
    }

    /// Prepares for a value at `offset` and returns whether one can be there.
    fn start_value(&mut self, offset: usize, found: &str) -> bool {
        match self.expected {
            Expected::Value => {}
            Expected::Colon => self.missing(offset, ':'),
            Expected::End if self.containers.last() == Some(&b']') => self.missing(offset, ','),
            Expected::End if self.containers.is_empty() => {
                self.fail(
                    offset..offset + 1,
                    "Expected the end of the file".to_owned(),
                );
                return false;
            }
            Expected::End | Expected::Key => {
                self.fail(offset..offset + 1, format!("Expected a key, not {found}"));
                return false;
            }
        }
        self.comma = None;
        true
    }

    /// Ends the member whose value ends at `end`, if the value belongs to one.
    fn end_value(&mut self, end: usize) {
        if self.containers.last() == Some(&b'}') {
            self.builder.close(end);
        }
        self.expected = Expected::End;
    }

    fn close(&mut self, close: u8, range: Range<usize>) {
        let open_count = if close == b'}' {
            self.open_objects
        } else {
            self.containers.len() - self.open_objects
        };
        if open_count == 0 {
            self.unexpected(range.clone());
            self.builder.token(range);
            return;
        }
        while let Some(open) = self.containers.last().copied()
            && open != close
        {
            self.missing(range.start, open as char);
            self.close_container(range.start);
        }
        self.end_member(range.start);
        if let Some(comma) = self.comma.take() {
            self.json5_or_jsonc_only(comma);
        }
        let end = range.end;
        self.builder.token(range);
        self.pop_container(end);
    }

    fn close_container(&mut self, end: usize) {
        self.end_member(end);
        self.comma = None;
        self.pop_container(end);
    }

    fn pop_container(&mut self, end: usize) {
        self.open_objects -= usize::from(self.containers.pop() == Some(b'}'));
        self.builder.close(end);
        self.end_value(end);
    }

    /// Closes a member that has no value at the end of its object.
    fn end_member(&mut self, offset: usize) {
        if self.containers.last() == Some(&b'}')
            && matches!(self.expected, Expected::Colon | Expected::Value)
        {
            self.fail(offset..offset, "Expected a value".to_owned());
            self.builder.close(offset);
        }
    }

    fn element_start(&self) -> Expected {
        if self.containers.last() == Some(&b'}') {
            Expected::Key
        } else {
            Expected::Value
        }
    }

    /// Text that is no token stands for the value that it is in the place of.
    fn invalid_value(&mut self, range: Range<usize>) {
        let end = range.end;
        self.unexpected(range.clone());
        self.builder.leaf("ERROR", range);
        if self.expected == Expected::Value {
            self.comma = None;
            self.end_value(end);
        }
    }

    fn set_field(&mut self) {
        if self.containers.last() == Some(&b'}') {
            self.builder.set_field("value");
        }
    }

    fn missing(&mut self, offset: usize, token: char) {
        self.fail(offset..offset, format!("Missing {token}"));
    }

    fn unexpected(&mut self, range: Range<usize>) {
        self.fail(range, "Unexpected syntax".to_owned());
    }

    fn fail(&mut self, range: Range<usize>, message: String) {
        self.builder.error(range, message, false);
    }

    fn tolerate(&mut self, range: Range<usize>, message: &str) {
        self.builder.error(range, message.to_owned(), true);
    }

    fn json5_only(&mut self, range: Range<usize>, message: &str) {
        if self.dialect != Dialect::Json5 {
            self.tolerate(range, message);
        }
    }

    fn json5_or_jsonc_only(&mut self, comma: Range<usize>) {
        if self.dialect == Dialect::Json {
            self.tolerate(comma, "JSON does not allow a trailing comma");
        }
    }

    fn next_token(&mut self, from: usize) -> Option<(Token, Range<usize>)> {
        let mut start = from;
        let first = loop {
            let c = self.source[start..].chars().next()?;
            let is_byte_order_mark = c == '\u{feff}' && start == 0;
            if !matches!(c, ' ' | '\t' | '\n' | '\r') && !is_byte_order_mark {
                if !(c.is_whitespace() || c == '\u{feff}') {
                    break c;
                }
                let message = "Use an ordinary space or line break";
                self.json5_only(start..start + c.len_utf8(), message);
            }
            start += c.len_utf8();
        };
        let text = &self.source[start..];
        let (token, length) = match first {
            '{' | '}' | '[' | ']' | ':' | ',' => (Token::Punctuation(first as u8), 1),
            '"' | '\'' => self.string(start, first),
            '/' => comment(text),
            _ => self.word(start),
        };
        Some((token, start..start + length))
    }

    fn string(&mut self, start: usize, quote: char) -> (Token, usize) {
        let text = &self.source[start..];
        if quote == '\'' {
            self.json5_only(start..start + 1, "Use double quotes");
        }
        let mut chars = text.char_indices().peekable();
        chars.next();
        while let Some((index, c)) = chars.next() {
            match c {
                '\n' | '\r' => return (Token::Invalid, index),
                '\\' => self.escape(start, index, &mut chars),
                _ if c == quote => return (Token::Value("string"), index + 1),
                '\0'..='\x1f' => {
                    let at = start + index;
                    self.json5_only(at..at + 1, "Escape this control character");
                }
                _ => {}
            }
        }
        (Token::Invalid, text.len())
    }

    /// Reads the rest of the escape at `index` of the string that starts at `start`.
    fn escape(&mut self, start: usize, index: usize, chars: &mut Peekable<CharIndices>) {
        let Some((_, escaped)) = chars.next() else {
            return;
        };
        let digits = match escaped {
            'u' => 4,
            'x' => 2,
            _ => 0,
        };
        let is_digit = |&(_, c): &(usize, char)| c.is_ascii_hexdigit();
        let complete = (0..digits).all(|_| chars.next_if(is_digit).is_some());
        let end = chars
            .peek()
            .map_or(self.source.len(), |&(end, _)| start + end);
        if !complete {
            let message = format!("\\{escaped} takes {digits} hexadecimal digits");
            self.fail(start + index..end, message);
        }
        if escaped == '\r' {
            chars.next_if(|&(_, c)| c == '\n');
        }
        if !"\"\\/bfnrtu".contains(escaped) {
            self.json5_only(start + index..end, "JSON has no such escape");
        }
    }

    fn word(&mut self, start: usize) -> (Token, usize) {
        let text = &self.source[start..];
        let is_end = |c: char| c.is_whitespace() || "{}[]:,\"'/\u{feff}".contains(c);
        let length = text.find(is_end).unwrap_or(text.len());
        let word = &text[..length];
        let token = match word {
            "true" => Token::Value("true"),
            "false" => Token::Value("false"),
            "null" => Token::Value("null"),
            _ if is_json_number(word) => Token::Value("number"),
            _ if is_json5_number(word) => {
                self.json5_only(start..start + length, "JSON has no such number");
                Token::Value("number")
            }
            _ if is_identifier(word) => Token::Identifier,
            _ => Token::Invalid,
        };
        (token, length)
    }
}

/// The comment that `text` starts with.
fn comment(text: &str) -> (Token, usize) {
    if text.starts_with("//") {
        let is_break = |c| matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}');
        return (Token::Comment, text.find(is_break).unwrap_or(text.len()));
    }
    match text.strip_prefix("/*").map(|rest| rest.find("*/")) {
        Some(Some(end)) => (Token::Comment, end + 4),
        Some(None) => (Token::Invalid, text.len()),
        None => (Token::Invalid, 1),
    }
}

fn is_json_number(word: &str) -> bool {
    let digits = word.strip_prefix('-').unwrap_or(word);
    let integer = digits.find(['.', 'e', 'E']).unwrap_or(digits.len());
    (integer == 1 || !digits.starts_with('0'))
        && !digits.starts_with('.')
        && !digits[integer..].starts_with(".e")
        && !digits[integer..].starts_with(".E")
        && !digits.ends_with('.')
        && is_decimal(digits)
}

fn is_json5_number(word: &str) -> bool {
    let digits = word.strip_prefix(['+', '-']).unwrap_or(word);
    if let Some(hex) = digits
        .strip_prefix("0x")
        .or_else(|| digits.strip_prefix("0X"))
    {
        return !hex.is_empty() && hex.bytes().all(|b| b.is_ascii_hexdigit());
    }
    matches!(digits, "Infinity" | "NaN")
        || is_decimal(digits) && !(digits.starts_with('0') && digits[1..].starts_with(is_digit))
}

/// Digits with an optional fraction and exponent.
fn is_decimal(text: &str) -> bool {
    let (mantissa, exponent) = match text.split_once(['e', 'E']) {
        Some((mantissa, exponent)) => (
            mantissa,
            exponent.strip_prefix(['+', '-']).unwrap_or(exponent),
        ),
        None => (text, "0"),
    };
    let (integer, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    integer.len() + fraction.len() > 0
        && !exponent.is_empty()
        && [integer, fraction, exponent]
            .iter()
            .all(|part| part.chars().all(is_digit))
}

fn is_digit(c: char) -> bool {
    c.is_ascii_digit()
}

/// Escapes such as `\u0061` are accepted without checking the character that they stand for.
fn is_identifier(word: &str) -> bool {
    let is_part =
        |c: char| c.is_alphanumeric() || matches!(c, '_' | '$' | '\\' | '\u{200c}' | '\u{200d}');
    word.starts_with(|c: char| is_part(c) && !is_digit(c)) && word.chars().all(is_part)
}
