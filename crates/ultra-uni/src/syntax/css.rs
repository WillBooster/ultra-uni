//! A parser for CSS, SCSS, and LESS.
//!
//! Whitespace has a meaning in many places of these languages: `a b` is a list or a descendant,
//! and `$a -$b` is not `$a - $b`. The tree therefore has a `space` node wherever whitespace has or
//! may have a meaning, and also where it has none but belongs in formatted code, such as around
//! `>` in a selector. Such a node is empty, so it has the same form in every layout. Comparing two
//! trees thus finds every change of whitespace that could change the code.

mod scan;
mod selectors;
mod tokens;
mod values;

use std::ops::Range;

use self::scan::{Scanner, is_name, is_space};
use self::values::{Context, Left, Mode};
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

/// The syntax of what comes between the name of an at-rule and its block.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Prelude {
    Values(Mode),
    /// The name of a mixin or a function, whose arguments can follow after whitespace.
    Call,
    Selectors,
    /// Names between whitespace.
    Utilities,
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
        let name = header.colon.and_then(|colon| self.property_name(colon));
        if self.scan.byte(end) != Some(b'{') {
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
                self.fail(
                    start..start + trim_end(&self.source[start..end]).len(),
                    "Unexpected syntax",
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
        let mut at = start;
        while at < colon {
            let byte = self.scan.byte(at)?;
            at = match byte {
                _ if self.scan.is_interpolation(at) => self.scan.nested_end(at).ok()?,
                b'\\' => self.scan.escape_end(at),
                _ if is_name(byte) || matches!(byte, b'$' | b'.' | b'+') => at + 1,
                b'*' | b'!' if at == start => at + 1,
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
        } else if self.in_rule {
            self.fail(start..end, "Unexpected syntax");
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
        let kind = if is_plain && !is_custom && !self.in_module_interface {
            "property"
        } else {
            "name"
        };
        self.leaf(kind, name.clone());
        self.gap();
        self.token(1);
        self.value(text, is_custom, end);
        self.end_statement(end);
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
        if self.skip_to(end) {
            match self.scan.byte(end) {
                Some(b'{') => self.block(),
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
            self.fail(self.at..self.at + length, "Unexpected syntax");
            self.leaf("ERROR", self.at..self.at + length);
            self.gap();
        }
        if self.at > end {
            self.fail(end..self.at, "Unexpected syntax");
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

    // code-gauge-allow functionNcss -- one branch per kind of at-rule
    /// An at-rule, or a LESS variable or the call of one.
    fn at_statement(&mut self) {
        let start = self.at;
        let mut name_end = self.scan.name_end(start + 1);
        while self.scan.is_interpolation(name_end) {
            let end = self.scan.nested_end(name_end).unwrap_or_else(|end| {
                self.fail_missing(end, '}');
                end
            });
            name_end = self.scan.name_end(end);
        }
        let name = self.source[start + 1..name_end].to_ascii_lowercase();
        let plain_name = name.trim_start_matches(['-']);
        let plain_name = ["webkit-", "moz-", "ms-", "o-"]
            .iter()
            .find_map(|prefix| plain_name.strip_prefix(prefix))
            .unwrap_or(plain_name);
        let has_blocks = self.dialect == Dialect::Less;
        let header = self.scan.header(name_end, has_blocks, false);
        if self.dialect == Dialect::Less {
            let (colon, _) = self.scan.gap_end(name_end);
            let is_variable = self.scan.byte(colon) == Some(b':')
                && (self.scan.byte(header.end) != Some(b'{')
                    || self.scan.gap_end(colon + 1).0 == header.end);
            if is_variable {
                self.declaration(start..name_end, header.end);
                return;
            }
            if !is_css_at_rule(plain_name)
                && matches!(self.scan.byte(name_end), Some(b'(' | b'['))
                && self.scan.byte(header.end) != Some(b'{')
            {
                self.builder.open("call", start);
                self.builder.open("selector", start);
                self.leaf("name", start..name_end);
                self.item_rest(header.end, Context::new(Mode::Script), Left::Word);
                self.builder.close(self.at);
                self.end_statement(header.end);
                return;
            }
        }
        self.builder.open("at_rule", start);
        if name.is_empty() {
            self.fail(start..start + 1, "Expected the name of an at-rule");
        }
        let kind = if is_css_at_rule(plain_name) {
            "at_keyword"
        } else {
            "name"
        };
        self.leaf(kind, start..name_end);
        self.prelude(plain_name, header.end);
        if self.scan.byte(header.end) != Some(b'{')
            && needs_block(plain_name)
            && (plain_name != "mixin" || self.dialect == Dialect::Scss)
        {
            let end = trim_end(&self.source[..header.end]).len();
            self.fail_missing(end, '{');
        }
        self.end_statement(header.end);
    }

    // code-gauge-allow functionNcss -- one arm per group of at-rules
    fn prelude(&mut self, name: &str, end: usize) {
        let (start, _) = self.scan.gap_end(self.at);
        if start >= end {
            return;
        }
        self.builder.open("prelude", self.at);
        self.gap();
        let syntax = match name {
            "extend" | "nest" => Prelude::Selectors,
            "apply" => Prelude::Utilities,
            "at-root" if self.scan.byte(start) != Some(b'(') => Prelude::Selectors,
            "media" | "supports" | "container" | "custom-media" | "layer" | "import"
            | "at-root" => Prelude::Values(Mode::Query),
            "include" | "mixin" | "function" => Prelude::Call,
            "if" | "else" | "elseif" | "while" | "for" | "each" | "return" | "use" | "forward"
            | "debug" | "warn" | "error" | "content" => Prelude::Values(Mode::Script),
            _ => Prelude::Values(Mode::Raw),
        };
        match syntax {
            Prelude::Values(mode) => self.items(end, mode),
            Prelude::Call => {
                self.builder.open("item", start);
                self.call_head(end);
                let context = Context {
                    has_arguments: self.dialect == Dialect::Scss,
                    ..Context::new(Mode::Script)
                };
                self.item_rest(end, context, Left::Word);
                self.builder.close(self.at);
                self.gap();
                // A LESS or PostCSS mixin can take a list without parentheses.
                if self.scan.byte(self.at) == Some(b',') {
                    self.token(1);
                    self.items(end, Mode::Script);
                }
            }
            Prelude::Selectors => self.selectors(end, None),
            Prelude::Utilities => self.utilities(end),
        }
        self.skip_to(end);
        self.builder.close(self.at);
    }

    /// Adds the comments at the current position, which moves past them and the whitespace.
    fn gap(&mut self) {
        loop {
            self.at = self.scan.space_end(self.at);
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

    fn space(&mut self) {
        self.builder.leaf("space", self.at..self.at);
    }

    fn fail_missing(&mut self, offset: usize, token: char) {
        self.fail(offset..offset, &format!("Missing {token}"));
    }

    fn fail(&mut self, range: Range<usize>, message: &str) {
        self.builder.error(range, message.to_owned(), false);
    }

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

fn needs_block(name: &str) -> bool {
    matches!(
        name,
        "container"
            | "each"
            | "else"
            | "font-face"
            | "for"
            | "function"
            | "if"
            | "keyframes"
            | "media"
            | "mixin"
            | "page"
            | "supports"
            | "while"
    )
}

/// Whether CSS defines the at-rule or SCSS does, so that it is no LESS variable and its name has no
/// letter case.
fn is_css_at_rule(name: &str) -> bool {
    needs_block(name)
        || matches!(
            name,
            "charset"
                | "counter-style"
                | "custom-media"
                | "custom-selector"
                | "document"
                | "font-feature-values"
                | "font-palette-values"
                | "import"
                | "include"
                | "layer"
                | "namespace"
                | "plugin"
                | "position-try"
                | "property"
                | "scope"
                | "starting-style"
                | "view-transition"
                | "viewport"
        )
}
