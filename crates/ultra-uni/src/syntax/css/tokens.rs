//! Parses the tokens of values, and the names after `@apply`.

use std::ops::Range;

use super::scan::{URL_FUNCTIONS, is_name, is_space};
use super::values::{Left, Mode};
use super::{Dialect, Parser};

impl Parser<'_> {
    /// The class names after `@apply`. Tailwind splits them only at whitespace, so a space in a name
    /// such as `p-2!` or `transition-[color,opacity]` would break it.
    pub fn utilities(&mut self, end: usize) {
        self.builder.open("item", self.at);
        let mut open = Vec::new();
        while self.at < end {
            let name_end = self.utility_end(end, &mut open);
            self.leaf("name", self.at..name_end);
            let (next, has_space) = self.scan.gap_end(self.at);
            self.gap_in_item(has_space && next < end);
        }
        if let Some(close) = open.pop() {
            self.fail_missing(self.at, close);
        }
        self.builder.close(self.at);
    }

    // code-gauge-allow functionCognitiveComplexity -- one arm per kind of character
    // code-gauge-allow functionNcss -- one arm per kind of character
    /// The end of the class name here. `open` has the brackets that are still to be closed.
    fn utility_end(&mut self, end: usize, open: &mut Vec<char>) -> usize {
        let mut at = self.at;
        while at < end && !self.scan.starts_with(at, "/*") {
            let next = self.scan.next(at);
            let is_interpolation = self.scan.is_interpolation(at);
            at = match self.source.as_bytes()[at] {
                byte if is_space(byte) => break,
                b'\\' => self.scan.next(next.min(self.source.len())),
                quote if is_interpolation || matches!(quote, b'"' | b'\'') => {
                    self.scan.nested_end(at).unwrap_or_else(|stop| {
                        let close = if is_interpolation { '}' } else { quote.into() };
                        self.fail_missing(stop.min(end), close);
                        stop
                    })
                }
                bracket @ (b'(' | b'[') => {
                    open.push(if bracket == b'(' { ')' } else { ']' });
                    next
                }
                close @ (b')' | b']') => {
                    if open.pop() != Some(close.into()) {
                        self.fail(at..next, "Unexpected syntax");
                    }
                    next
                }
                _ => next,
            };
        }
        at.min(end)
    }

    pub fn string(&mut self, limit: usize, is_glued: bool, mode: Mode) {
        let start = self.at;
        match self.scan.nested_end(start) {
            Ok(end) if end <= limit => {
                let kind = if mode == Mode::Raw {
                    "raw"
                } else {
                    self.string_kind(start..end, is_glued)
                };
                self.leaf(kind, start..end);
            }
            Ok(end) | Err(end) => {
                let end = end.min(limit);
                let quote = self.source[start..].chars().next().unwrap_or('"');
                self.fail_missing(end, quote);
                self.leaf("ERROR", start..end);
            }
        }
    }

    /// Whether the quotes of a string can change. LESS prints some strings as they are.
    pub fn string_kind(&self, range: Range<usize>, is_glued: bool) -> &'static str {
        let text = &self.source[range];
        let interpolates = text.contains("#{") || text.contains("@{");
        let inner = &text[1..text.len() - 1];
        let has_quotes = inner.contains(['"', '\'']);
        if has_quotes && (interpolates || is_glued || self.dialect == Dialect::Less) {
            "raw"
        } else {
            "string"
        }
    }

    pub fn number(&mut self, is_glued: bool, mode: Mode) -> Left {
        let start = self.at;
        let mut at = start + usize::from(matches!(self.scan.byte(start), Some(b'-' | b'+')));
        let digits_end = |mut at| {
            while self.scan.byte(at).is_some_and(|b| b.is_ascii_digit()) {
                at += 1;
            }
            at
        };
        at = digits_end(at);
        if self.scan.byte(at) == Some(b'.') && self.is_number(at) {
            at = digits_end(at + 1);
        }
        if matches!(self.scan.byte(at), Some(b'e' | b'E')) {
            let sign = usize::from(matches!(self.scan.byte(at + 1), Some(b'-' | b'+')));
            let exponent = at + 1 + sign;
            let end = digits_end(exponent);
            if end > exponent {
                at = end;
            }
        }
        if self.scan.byte(at) == Some(b'%') {
            at += 1;
        } else if self
            .scan
            .byte(at + usize::from(self.scan.byte(at) == Some(b'-')))
            .is_some_and(|byte| is_name(byte) && !byte.is_ascii_digit() || byte == b'\\')
        {
            at = self.scan.name_end(at);
        }
        let goes_on = matches!(
            self.scan.byte(at),
            Some(b'.' | b'$' | b'@' | b'%' | b'&' | b'#' | b'"' | b'\'' | b'(' | b'\\')
        );
        let is_kept = is_glued || goes_on || mode == Mode::Raw;
        self.leaf(if is_kept { "word" } else { "number" }, start..at);
        Left::Number
    }

    // code-gauge-allow functionCognitiveComplexity -- one branch per kind of word
    // code-gauge-allow functionNcss -- one branch per kind of word
    /// A word, a color, or a URL.
    pub fn name(&mut self, limit: usize, is_glued: bool, mode: Mode) -> Left {
        let start = self.at;
        if self.scan.byte(start) == Some(b'`') {
            match self.scan.script_end(start).filter(|&end| end <= limit) {
                Some(end) if self.dialect == Dialect::Less => self.leaf("raw", start..end),
                _ => {
                    self.fail(start..start + 1, "Unexpected `");
                    self.word("ERROR", 1);
                }
            }
            return Left::Group;
        }
        let end = self.word_end(start);
        let text = &self.source[start..end];
        if self.scan.byte(end) == Some(b'(') {
            if URL_FUNCTIONS
                .iter()
                .any(|name| text.eq_ignore_ascii_case(name))
                && let Some((end, is_valid)) = self.scan.url_end(end)
            {
                if !is_valid && self.dialect != Dialect::Less {
                    let message = "Quote this URL, because it has quotes, brackets, or spaces";
                    self.tolerate(start..end, message);
                }
                self.leaf("url", start..end);
                return Left::Group;
            }
            // The arguments are JavaScript, which old versions of Internet Explorer ran.
            if text.eq_ignore_ascii_case("expression") {
                let close = self.scan.brackets_end(end).min(limit);
                self.leaf("raw", start..close);
                return Left::Group;
            }
        }
        let is_isolated = !is_glued && mode != Mode::Raw;
        let goes_on = matches!(self.scan.byte(end), Some(b'(' | b'[' | b'$' | b'@' | b'#'));
        let kind = if is_isolated && !goes_on && is_color(text) {
            "hex"
        } else {
            "word"
        };
        self.leaf(kind, start..end);
        Left::Word
    }

    fn word_end(&self, start: usize) -> usize {
        let mut at = start;
        while let Some(byte) = self.scan.byte(at) {
            at = match byte {
                b'\\' => self.scan.escape_end(at),
                b'#' if self.scan.is_interpolation(at) => break,
                b'+' if self.source[start..at].eq_ignore_ascii_case("u")
                    && self
                        .scan
                        .byte(at + 1)
                        .is_some_and(|b| b.is_ascii_hexdigit() || b == b'?') =>
                {
                    at + 1
                }
                _ if is_name(byte) || b"#.%&?|^~".contains(&byte) => at + 1,
                _ => break,
            };
        }
        if at == start { self.scan.next(at) } else { at }
    }
}

fn is_color(text: &str) -> bool {
    text.strip_prefix('#').is_some_and(|digits| {
        matches!(digits.len(), 3 | 4 | 6 | 8) && digits.bytes().all(|b| b.is_ascii_hexdigit())
    })
}
