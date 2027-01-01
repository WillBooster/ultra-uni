//! A parser for CSS, SCSS, and LESS.
//!
//! Whitespace has a meaning in many places of these languages: `a b` is a list or a descendant,
//! and `$a -$b` is not `$a - $b`. The tree therefore has a `space` node wherever whitespace has or
//! may have a meaning, and also where it has none but belongs in formatted code, such as around
//! `>` in a selector. Such a node is empty, so it has the same form in every layout. Comparing two
//! trees thus finds every change of whitespace that could change the code.

mod at_rules;
mod scan;
mod selectors;
mod tokens;
mod values;

use std::ops::Range;

use self::scan::{Scanner, is_name, is_space};
use self::values::Mode;
use super::{SyntaxTree, TreeBuilder};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Dialect {
    Css,
    Scss,
    Less,
}

/// How deep blocks and brackets can nest before their text becomes a single node. The stack of
/// this parser and of the formatter limits it.
const MAX_NESTING: usize = 200;

pub fn parse_css(source: &str) -> SyntaxTree<'_> {
    parse(source, Dialect::Css, false)
}

pub fn parse_scss(source: &str) -> SyntaxTree<'_> {
    parse(source, Dialect::Scss, false)
}

pub fn parse_less(source: &str) -> SyntaxTree<'_> {
    parse(source, Dialect::Less, false)
}

/// Parses what a rule can hold, such as the `style` attribute of an HTML element.
pub fn parse_declarations(source: &str) -> SyntaxTree<'_> {
    parse(source, Dialect::Css, true)
}

fn parse(source: &str, dialect: Dialect, in_rule: bool) -> SyntaxTree<'_> {
    let mut parser = Parser {
        source,
        scan: Scanner::new(source, dialect),
        dialect,
        builder: TreeBuilder::new(source),
        at: 0,
        nesting: 0,
        in_rule,
        in_module_interface: false,
    };
    parser.builder.open("stylesheet", 0);
    parser.prologue();
    parser.conflict_marker(0);
    parser.statements(false);
    parser.builder.close(source.len());
    parser.builder.finish()
}

struct Parser<'s> {
    source: &'s str,
    scan: Scanner<'s>,
    dialect: Dialect,
    builder: TreeBuilder<'s>,
    /// The position up to which the source is in the tree.
    at: usize,
    nesting: usize,
    /// Whether declarations can be here.
    in_rule: bool,
    /// Whether this is in an `:export` or `:import` rule of a CSS module, whose names are case
    /// sensitive.
    in_module_interface: bool,
}

impl<'s> Parser<'s> {
    /// The byte order mark, and the front matter that static site generators read.
    fn prologue(&mut self) {
        if self.source.starts_with('\u{feff}') {
            self.at = '\u{feff}'.len_utf8();
        }
        let start = self.at;
        let mut end = start;
        for (index, line) in self.source[start..].split_inclusive('\n').enumerate() {
            end += line.len();
            let is_marker = line.trim_end() == "---";
            if index == 0 && !is_marker {
                return;
            }
            if index > 0 && is_marker {
                let end = start + trim_end(&self.source[start..end]).len();
                self.leaf("front_matter", start..end);
                return;
            }
        }
    }

    fn statements(&mut self, in_block: bool) {
        loop {
            self.gap();
            match self.scan.byte(self.at) {
                None => return,
                Some(b'}') if in_block => return,
                Some(b'}') => {
                    self.fail(self.at..self.at + 1, "Unexpected }");
                    self.token(1);
                }
                Some(b';') => self.stray_semicolon(in_block),
                _ if self.scan.starts_with(self.at, "<!--") => self.word("cdo", 4),
                _ if self.scan.starts_with(self.at, "-->") => self.word("cdo", 3),
                Some(b'@') if !self.scan.is_interpolation(self.at) => self.at_statement(),
                _ => self.statement(),
            }
        }
    }

    /// In a rule, a semicolon without a declaration does nothing. Outside, it is the start of the
    /// next rule to a browser, which then ignores that rule.
    fn stray_semicolon(&mut self, in_block: bool) {
        let (next, _) = self.scan.gap_end(self.at + 1);
        let breaks_rule = self.dialect == Dialect::Css
            && !in_block
            && !self.in_rule
            && self
                .scan
                .byte(next)
                .is_some_and(|byte| !matches!(byte, b';' | b'}'));
        if breaks_rule {
            let message = "Browsers ignore the rule after this semicolon";
            self.tolerate(self.at..self.at + 1, message);
        }
        self.word(if breaks_rule { "semicolon" } else { "end" }, 1);
    }

    // code-gauge-allow functionCognitiveComplexity -- one branch per kind of statement
    // code-gauge-allow functionNcss -- one branch per kind of statement
    /// A declaration, a rule, or a call of a LESS mixin.
    fn statement(&mut self) {
        let start = self.at;
        let has_blocks = self.dialect == Dialect::Less;
        let is_custom = self.scan.starts_with(start, "--");
        let mut header = self.scan.header(start, has_blocks, false);
        if is_custom && let Some(colon) = header.colon {
            header = self.scan.header(colon + 1, has_blocks, true);
            header.colon = Some(colon);
        }
        let end = header.end;
        let has_block = self.scan.byte(end) == Some(b'{');
        // Sass and people who support old browsers write `#zoom: 1`.
        let is_id = self.scan.byte(start) == Some(b'#')
            && !self.scan.is_interpolation(start)
            && (has_block || self.dialect == Dialect::Less);
        let name = header
            .colon
            .filter(|_| !is_id)
            .and_then(|colon| self.property_name(colon));
        if !has_block {
            match name {
                Some(name) => {
                    let is_verbatim = is_custom || is_filter(&self.source[start..end]);
                    if is_verbatim && header.is_unclosed {
                        let message = "This value has an unclosed bracket or quote";
                        self.fail(name.clone(), message);
                    }
                    self.declaration(name, end);
                }
                None if self.is_call() => self.call(end),
                None => self.invalid_statement(&header),
            }
            return;
        }
        if let (Some(name), Some(colon)) = (name, header.colon)
            && self.scan.byte(colon + 1).is_some_and(is_space_or_brace)
        {
            if is_custom || self.dialect == Dialect::Scss && self.is_nested_property(colon + 1..end)
            {
                self.declaration(name, end);
                return;
            }
            // The code reads as a declaration, and the brace belongs to the next rule.
            let text_end = colon + trim_end(&self.source[colon..end]).len();
            if let Some(line_break) = header.line_break.filter(|&at| at < text_end) {
                let declaration_end = colon + trim_end(&self.source[colon..line_break]).len();
                match header.open_quote {
                    Some((quote, end)) => self.fail_missing(end, quote),
                    None => self.fail_missing(declaration_end, ';'),
                }
                self.leaf("ERROR", start..declaration_end);
                self.gap();
            } else {
                self.unexpected(
                    start..start + trim_end(&self.source[start..end]).len(),
                    false,
                );
            }
        }
        self.rule(end);
    }

    /// Whether the value before the braces of properties such as `font: bold { family: x }` is one,
    /// and not the start of a rule after a declaration without a semicolon.
    fn is_nested_property(&self, value: Range<usize>) -> bool {
        let value = self.source[value].trim();
        !value.contains('\n')
            && !value
                .split_whitespace()
                .any(|word| word.starts_with(['.', '&']) && !word[1..].starts_with(is_digit))
    }

    /// The name before the colon, if it is one.
    fn property_name(&self, colon: usize) -> Option<Range<usize>> {
        let start = self.at;
        let is_custom = self.scan.starts_with(start, "--");
        let mut at = start;
        while at < colon {
            let byte = self.scan.byte(at)?;
            at = match byte {
                _ if self.scan.is_interpolation(at) => self.scan.nested_end(at).ok()?,
                b'\\' => self.scan.escape_end(at),
                b'$' if let Some(end) = self.scan.variable_end(at) => end,
                _ if is_name(byte) || matches!(byte, b'$' | b'.' | b'+') => at + 1,
                b'*' | b'!' | b'#' if at == start => at + 1,
                // Tailwind resets a group of variables with `--color-*: initial`.
                b'*' if is_custom => at + 1,
                _ => break,
            };
        }
        let is_selector = self.scan.byte(start) == Some(b'.');
        let (after, _) = self.scan.gap_end(at);
        // LESS merges properties with `+:` and `+_:`.
        if self.dialect == Dialect::Less
            && at > start
            && after > at
            && matches!(&self.source[after..colon], "+" | "+_")
        {
            return Some(start..colon);
        }
        (at > start && after == colon && !is_selector).then_some(start..at)
    }

    /// Whether the statement calls a LESS mixin or function, or extends a selector.
    fn is_call(&self) -> bool {
        let name = self.scan.name_end(self.at);
        self.dialect == Dialect::Less
            && (matches!(self.scan.byte(self.at), Some(b'.' | b'#' | b'&'))
                || self.scan.is_interpolation(self.at)
                || name > self.at && self.scan.byte(name) == Some(b'('))
    }

    fn call(&mut self, end: usize) {
        self.builder.open("call", self.at);
        self.selector(end, false);
        self.end_statement(end);
    }

    fn invalid_statement(&mut self, header: &scan::Header) {
        let start = self.at;
        let end = start + trim_end(&self.source[start..header.end]).len();
        if self.in_rule && header.colon.is_none() {
            self.fail_missing(self.scan.name_end(start).clamp(start, end), ':');
        } else if self.in_rule && !header.is_unclosed && !self.source[start..end].contains('\n') {
            self.unexpected(start..end, true);
            self.builder.open("declaration", start);
            self.leaf("raw", start..end);
            self.end_statement(header.end);
            return;
        } else if self.in_rule {
            self.unexpected(start..end, false);
        } else {
            self.fail_missing(end, '{');
        }
        self.leaf("ERROR", start..end);
        self.gap();
        if self.scan.byte(self.at) == Some(b';') {
            self.word("end", 1);
        }
    }

    fn declaration(&mut self, name: Range<usize>, end: usize) {
        let text = &self.source[name.clone()];
        let is_variable = text.contains(['$', '@']) && !text.contains('{');
        if !self.in_rule && !is_variable && !text.contains('{') {
            let message = "This declaration is outside a rule";
            self.tolerate(name.clone(), message);
            // Once is enough for a file that another one includes in a rule.
            self.in_rule = true;
        }
        let is_plain = text
            .bytes()
            .all(|byte| byte.is_ascii_alphabetic() || byte == b'-');
        let is_custom = text.starts_with("--");
        self.builder.open("declaration", name.start);
        // The key of a LESS map looks like a property, and its letter case matters.
        let has_case = is_custom || self.in_module_interface || self.dialect == Dialect::Less;
        let kind = if is_plain && !has_case {
            "property"
        } else {
            "name"
        };
        self.leaf(kind, name.clone());
        self.gap();
        self.token(1);
        self.value(text, is_custom, end);
        self.end_with(end, text.starts_with('@'));
    }

    // code-gauge-allow functionCognitiveComplexity -- one branch per kind of value
    // code-gauge-allow functionNcss -- one branch per kind of value
    fn value(&mut self, name: &str, is_custom: bool, end: usize) {
        let (start, _) = self.scan.gap_end(self.at);
        let text = &self.source[start.min(end)..end];
        let has_block = self.scan.byte(end) == Some(b'{');
        if self.dialect == Dialect::Less && has_block && start >= end {
            self.gap();
            return;
        }
        if text.is_empty() {
            self.gap();
            if !is_custom && !has_block && self.dialect != Dialect::Less {
                self.tolerate(self.at..self.at, "Expected a value");
            }
            return;
        }
        self.builder.open("value", self.at);
        self.gap();
        let mut blocks = text.match_indices('{');
        let raw = if is_custom && blocks.any(|(at, _)| !text[..at].ends_with(['#', '@'])) {
            Some("raw")
        } else if is_filter(text) && !text.starts_with(['"', '\'', '~']) {
            Some("filter")
        } else {
            None
        };
        if let Some(kind) = raw {
            self.builder.open("item", self.at);
            self.leaf(kind, start..start + trim_end(text).len());
            self.builder.close(self.at);
            self.gap();
        } else {
            let mode = if is_custom {
                Mode::Raw
            } else {
                self.value_mode(name)
            };
            self.items(end, mode);
        }
        self.builder.close(self.at);
    }

    /// Reads the block or the semicolon at `end`, where the open statement ends.
    fn end_statement(&mut self, end: usize) {
        self.end_with(end, false);
    }

    fn end_with(&mut self, end: usize, is_detached: bool) {
        if self.skip_to(end) {
            match self.scan.byte(end) {
                Some(b'{') => {
                    self.block();
                    if is_detached && self.scan.byte(self.at) == Some(b';') {
                        self.word("end", 1);
                    }
                }
                Some(b';') => self.word("end", 1),
                _ => {}
            }
        }
        self.builder.close(self.at);
    }

    /// Reports what is left before `end`, if anything is. Returns `false` if `end` is in a token of
    /// broken code, which the scanner and the parser can split differently.
    fn skip_to(&mut self, end: usize) -> bool {
        self.gap();
        if self.at < end {
            let length = trim_end(&self.source[self.at..end]).len();
            self.unexpected(self.at..self.at + length, false);
            self.leaf("ERROR", self.at..self.at + length);
            self.gap();
        }
        if self.at > end {
            self.unexpected(end..self.at, false);
        }
        self.at == end
    }

    fn rule(&mut self, end: usize) {
        self.builder.open("rule", self.at);
        if self.at == end {
            self.fail(end..end + 1, "Expected a selector before {");
        }
        let was_interface = self.in_module_interface;
        self.in_module_interface = [":export", ":import"]
            .iter()
            .any(|name| self.scan.starts_with(self.at, name));
        self.builder.open("selector_list", self.at);
        self.selectors(end, None);
        self.builder.close(self.at);
        self.end_statement(end);
        self.in_module_interface = was_interface;
    }

    fn block(&mut self) {
        let start = self.at;
        self.builder.open("block", start);
        if self.nesting == MAX_NESTING {
            self.leaf("raw", start..self.scan.brackets_end(start));
            self.builder.close(self.at);
            return;
        }
        self.token(1);
        self.nesting += 1;
        let was_in_rule = std::mem::replace(&mut self.in_rule, true);
        self.statements(true);
        self.in_rule = was_in_rule;
        self.nesting -= 1;
        if self.scan.byte(self.at) == Some(b'}') {
            self.token(1);
        } else {
            self.fail_missing(trim_end(self.source).len(), '}');
        }
        self.builder.close(self.at);
    }

    /// Adds the comments at the current position, which moves past them and the whitespace.
    fn gap(&mut self) {
        loop {
            let end = self.scan.space_end(self.at);
            if end > self.at {
                self.conflict_marker(end);
            }
            self.at = end;
            if self.scan.byte(self.at) != Some(b'/') {
                return;
            }
            let start = self.at;
            match self.scan.comment_end(start) {
                None => return,
                Some(Ok(end)) => {
                    if self.dialect == Dialect::Css && self.scan.starts_with(start, "//") {
                        self.tolerate(start..end, "CSS has no // comments: use /* */");
                    }
                    self.builder.comment(start..end);
                    self.at = end;
                }
                Some(Err(end)) => {
                    self.fail(start..start + 2, "Missing */");
                    self.leaf("ERROR", start..end);
                }
            }
        }
    }

    fn token(&mut self, length: usize) {
        self.builder.token(self.at..self.at + length);
        self.at += length;
    }

    fn word(&mut self, kind: &'static str, length: usize) {
        self.leaf(kind, self.at..self.at + length);
    }

    fn leaf(&mut self, kind: &'static str, range: Range<usize>) {
        let text = &self.source[range.clone()];
        if !text.is_ascii() && !matches!(kind, "string" | "raw" | "filter" | "url" | "front_matter")
        {
            let wide_spaces = text.match_indices(['\u{a0}', '\u{3000}']);
            for (at, space) in wide_spaces {
                let start = range.start + at;
                self.tolerate(start..start + space.len(), "Use an ordinary space");
            }
        }
        self.at = range.end;
        self.builder.leaf(kind, range);
    }

    fn conflict_marker(&mut self, at: usize) {
        if self.scan.is_conflict_marker(at) {
            self.fail(at..at + 7, "Resolve this merge conflict");
        }
    }

    fn space(&mut self) {
        self.builder.leaf("space", self.at..self.at);
    }

    fn fail_missing(&mut self, offset: usize, token: char) {
        self.fail(offset..offset, &format!("Missing {token}"));
    }

    fn unexpected(&mut self, range: Range<usize>, tolerated: bool) {
        let message = super::unexpected(self.source, range.clone());
        self.builder.error(range, message, tolerated);
    }

    /// Reports an error that hides where a string, a bracket, or a statement ends.
    fn fail(&mut self, range: Range<usize>, message: &str) {
        self.builder.error(range, message.to_owned(), false);
    }

    /// Reports an error that leaves the rest of the code clear, so that it can be formatted.
    fn tolerate(&mut self, range: Range<usize>, message: &str) {
        self.builder.error(range, message.to_owned(), true);
    }
}

/// Whether `text` has a filter of old versions of Internet Explorer, whose syntax is not that of CSS.
fn is_filter(text: &str) -> bool {
    text.to_ascii_lowercase().contains("progid:")
}

/// Trims only what these languages take for whitespace.
fn trim_end(text: &str) -> &str {
    text.trim_end_matches(|c: char| u8::try_from(c).is_ok_and(is_space))
}

fn is_space_or_brace(byte: u8) -> bool {
    is_space(byte) || byte == b'{'
}

fn is_digit(c: char) -> bool {
    c.is_ascii_digit()
}
