//! Parses selectors, including the calls and the definitions of LESS mixins.

use super::scan::{is_name, is_space};
use super::values::{Context, Mode};
use super::{Dialect, MAX_NESTING, Parser, trim_end};

impl Parser<'_> {
    /// Selectors between commas, up to `end` or the closing bracket `close`.
    pub fn selectors(&mut self, end: usize, close: Option<u8>) {
        let mut comma = None;
        loop {
            self.gap();
            if self.at >= end || close.is_some() && self.scan.byte(self.at) == close {
                break;
            }
            if self.scan.byte(self.at) == Some(b',') {
                comma = Some(self.at);
                self.token(1);
                continue;
            }
            comma = None;
            let start = self.at;
            self.builder.open("selector", start);
            self.selector(end, close.is_some());
            if self.at == start {
                self.fail(start..start + 1, "Unexpected syntax");
                self.word("ERROR", 1);
            }
            self.builder.close(self.at);
        }
        if let Some(comma) = comma.filter(|_| self.dialect == Dialect::Css) {
            self.tolerate(comma..comma + 1, "Expected a selector after this comma");
        }
    }

    // code-gauge-allow functionNcss -- one arm per kind of token
    // code-gauge-allow functionCognitiveComplexity -- one arm per kind of token
    /// The rest of the open selector.
    pub fn selector(&mut self, end: usize, in_brackets: bool) {
        // Whether whitespace before the next token has a meaning.
        let mut is_free = true;
        // The name of the pseudo-class or pseudo-element that the last token ends with.
        let mut pseudo: Option<&str> = None;
        let mut follows_arguments = false;
        loop {
            let (next, has_space) = self.scan.gap_end(self.at);
            let Some(byte) = self.scan.byte(next).filter(|_| next < end) else {
                return;
            };
            if byte == b',' || in_brackets && byte == b')' {
                return;
            }
            if self.dialect == Dialect::Less
                && !in_brackets
                && (has_space || follows_arguments)
                && self.is_guard(next)
            {
                self.gap_in_item(true);
                self.builder.open("guard", self.at);
                self.word("word", "when".len());
                self.space();
                self.items(end, Mode::Script);
                self.builder.close(self.at);
                return;
            }
            let combinator = self.combinator(next);
            let is_flag = byte == b'!';
            self.gap_in_item(!is_free && (has_space || combinator.is_some() || is_flag));
            is_free = false;
            let had_arguments = std::mem::take(&mut follows_arguments);
            let previous = if has_space { None } else { pseudo.take() };
            pseudo = None;
            if let Some(length) = combinator {
                self.token(length);
                let (right, _) = self.scan.gap_end(self.at);
                let ends = right >= end || matches!(self.scan.byte(right), Some(b',' | b')'));
                if !ends {
                    self.space();
                }
                is_free = true;
                continue;
            }
            match byte {
                b'[' if had_arguments && !has_space => self.lookup(end),
                b'[' => self.attribute(end),
                b'(' => {
                    self.arguments(previous, end);
                    follows_arguments = previous.is_none() && self.dialect == Dialect::Less;
                }
                b'"' | b'\'' => self.selector_string(end),
                b'!' => self.flag(),
                _ if self.scan.is_interpolation(self.at) => self.interpolation(),
                b')' | b']' | b'}' | b';' | b'{' => {
                    self.fail(self.at..self.at + 1, "Unexpected syntax");
                    self.word("ERROR", 1);
                }
                _ => pseudo = self.compound(),
            }
        }
    }

    /// SCSS and LESS can build a selector from strings.
    fn selector_string(&mut self, end: usize) {
        let start = self.at;
        match self.scan.nested_end(start) {
            Ok(string_end) if self.dialect != Dialect::Css && string_end <= end => {
                self.leaf(self.string_kind(start..string_end, true), start..string_end);
            }
            Ok(string_end) | Err(string_end) => {
                let range = start..string_end.min(end);
                self.fail(range.clone(), "Unexpected string");
                self.leaf("ERROR", range);
            }
        }
    }

    fn is_guard(&self, at: usize) -> bool {
        self.scan.starts_with(at, "when")
            && self
                .scan
                .byte(at + "when".len())
                .is_some_and(|byte| is_space(byte) || byte == b'(' || byte == b'/')
    }

    /// The length of the combinator at `at`, if there is one.
    fn combinator(&self, at: usize) -> Option<usize> {
        match self.scan.byte(at)? {
            // LESS writes a selector in a string as `~"..."`.
            b'~' if matches!(self.scan.byte(at + 1), Some(b'"' | b'\'')) => None,
            b'>' if self.scan.starts_with(at, ">>>>") => None,
            b'>' if self.scan.starts_with(at, ">>>") => Some(3),
            b'>' | b'+' | b'~' => Some(1),
            _ => None,
        }
    }

    // code-gauge-allow functionCognitiveComplexity -- one arm per kind of character
    // code-gauge-allow functionNcss -- one arm per kind of character
    /// Names, classes, and pseudo-classes without whitespace between them. Returns the name of a
    /// pseudo-class at the end.
    fn compound(&mut self) -> Option<&'static str> {
        let start = self.at;
        let mut at = start;
        let mut is_wrong = self.is_conflict_marker(start);
        let mut escape_end = start;
        while let Some(byte) = self.scan.byte(at) {
            is_wrong |= matches!(byte, b'=' | b'<' | b'^' | b'`');
            at = match byte {
                b'\\' => {
                    escape_end = self.scan.escape_end(at);
                    escape_end
                }
                b'$' if let Some(end) = self.scan.variable_end(at) => end,
                b',' | b'(' | b')' | b'[' | b']' | b'{' | b'}' | b';' | b'"' | b'\'' | b'!'
                | b'>' | b'+' | b'~' => break,
                _ if is_space(byte) || self.scan.is_interpolation(at) => break,
                b'/' if self.scan.comment_end(at).is_some() => break,
                _ => self.scan.next(at),
            };
        }
        // `~` before a string.
        if at == start {
            at += 1;
        }
        let text = &self.source[start..at];
        let goes_on = matches!(self.scan.byte(at), Some(b'(' | b'"' | b'\''))
            || self.scan.is_interpolation(at);
        let is_open = text.ends_with([':', '.', '#']) && escape_end != at && !goes_on;
        if is_wrong || is_open {
            // A backquote starts JavaScript in LESS.
            if text.contains('`') || !text.bytes().any(is_name) || self.is_conflict_marker(start) {
                self.fail(start..at, "Unexpected syntax");
            } else {
                self.tolerate(start..at, "Unexpected syntax");
            }
        }
        let is_number = text.starts_with(|c: char| c.is_ascii_digit() || c == '.')
            && text
                .strip_suffix('%')
                .is_some_and(|number| number.parse::<f64>().is_ok());
        self.leaf(if is_number { "number" } else { "word" }, start..at);
        let (_, name) = text.rsplit_once(':')?;
        Some(pseudo_kind(name))
    }

    /// Whether a merge conflict left a marker here, which would lose its line in a selector.
    fn is_conflict_marker(&self, at: usize) -> bool {
        ["<<<<", "====", ">>>>", "||||"]
            .iter()
            .any(|marker| self.scan.starts_with(at, marker))
    }

    fn attribute(&mut self, end: usize) {
        let start = self.at;
        let mut at = start + 1;
        while let Some(byte) = self.scan.byte(at).filter(|_| at < end) {
            at = match byte {
                b']' => {
                    self.leaf("attribute", start..at + 1);
                    return;
                }
                b'\\' => self.scan.escape_end(at),
                b'"' | b'\'' => match self.scan.nested_end(at) {
                    Ok(end) => end,
                    Err(_) => break,
                },
                _ if self.scan.is_interpolation(at) => {
                    self.scan.nested_end(at).unwrap_or_else(|end| end)
                }
                _ => at + 1,
            };
        }
        let end = start + trim_end(&self.source[start..end]).len();
        self.fail_missing(at.min(end), ']');
        self.leaf("ERROR", start..end);
    }

    /// The name of a result after the call of a LESS mixin.
    fn lookup(&mut self, end: usize) {
        let context = Context {
            in_brackets: true,
            ..Context::new(Mode::Script)
        };
        self.bracketed("brackets", b']', end, context);
    }

    fn arguments(&mut self, pseudo: Option<&str>, end: usize) {
        match pseudo {
            Some("selectors") if self.nesting < MAX_NESTING => {
                self.nesting += 1;
                self.builder.open("parens", self.at);
                self.token(1);
                self.selectors(end, Some(b')'));
                if self.at < end {
                    self.token(1);
                } else {
                    self.fail_missing(trim_end(&self.source[..end]).len(), ')');
                }
                self.builder.close(self.at);
                self.nesting -= 1;
            }
            Some("nth") => {
                let close = self.source[self.at..end].find(')');
                match close.map(|length| self.at + length + 1) {
                    Some(close) if !self.source[self.at..close - 1].contains([':', '{', '/']) => {
                        self.leaf("nth", self.at..close);
                    }
                    _ => self.plain_arguments(end, Mode::Raw),
                }
            }
            Some(_) => self.plain_arguments(end, Mode::Raw),
            None => {
                if self.dialect == Dialect::Css {
                    self.tolerate(self.at..self.at + 1, "Unexpected (");
                }
                self.plain_arguments(end, Mode::Script);
            }
        }
    }

    fn plain_arguments(&mut self, end: usize, mode: Mode) {
        let context = Context {
            in_brackets: true,
            ..Context::new(mode)
        };
        self.bracketed("parens", b')', end, context);
    }
}

/// What the arguments of the pseudo-class or pseudo-element `name` are.
fn pseudo_kind(name: &str) -> &'static str {
    match name.to_ascii_lowercase().as_str() {
        "-moz-any" | "-webkit-any" | "cue" | "current" | "deep" | "extend" | "global" | "has"
        | "host" | "host-context" | "is" | "local" | "matches" | "not" | "slotted" | "v-deep"
        | "v-global" | "v-slotted" | "where" => "selectors",
        "nth-child" | "nth-col" | "nth-last-child" | "nth-last-col" | "nth-last-of-type"
        | "nth-of-type" => "nth",
        _ => "other",
    }
}
