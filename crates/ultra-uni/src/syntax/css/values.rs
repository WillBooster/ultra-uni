//! Parses values, the conditions of at-rules, and arguments: everything but selectors.

use super::scan::{is_name, is_space};
use super::{Dialect, MAX_NESTING, Parser, trim_end};

/// Which whitespace has no meaning.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Only that around commas and at the edges of brackets, as in the value of a custom property
    /// or in an at-rule that is not known.
    Raw,
    /// Also that around the operators of a media query.
    Query,
    /// Also that around the operators of SCSS and LESS.
    Script,
    Value(Slash),
}

/// How to write a slash. Its whitespace never has a meaning in CSS.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Slash {
    /// As in `font: 12px/1.5 serif`.
    Tight,
    /// As in `grid-row: 1 / span 2`.
    Spaced,
    /// Spaced only between operands of a division. Between words it can be a path.
    Division,
}

#[derive(Clone, Copy)]
pub struct Context {
    pub mode: Mode,
    pub in_brackets: bool,
    /// Whether brackets hold the arguments of a SCSS mixin or function definition.
    pub has_arguments: bool,
}

impl Context {
    pub fn new(mode: Mode) -> Self {
        Self {
            mode,
            in_brackets: false,
            has_arguments: false,
        }
    }
}

/// What comes before a token.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Left {
    /// Nothing, or an operator after which whitespace has no meaning.
    Free,
    /// An operator that keeps the whitespace after it.
    Operator,
    Number,
    Variable,
    /// Brackets, or a string.
    Group,
    Word,
    Interpolation,
}

impl Left {
    fn is_operand(self) -> bool {
        !matches!(self, Self::Free | Self::Operator)
    }

    fn can_be_calculated(self) -> bool {
        matches!(self, Self::Number | Self::Variable | Self::Group)
    }
}

/// How to write an operator.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Spacing {
    AsWritten,
    Tight,
    Spaced,
    /// Only after it, as for a colon.
    After,
}

impl Parser<'_> {
    /// The value mode of a property.
    pub fn value_mode(&self, property: &str) -> Mode {
        const SLASHED: [&str; 7] = [
            "grid",
            "aspect-ratio",
            "background",
            "border",
            "mask",
            "offset",
            "-webkit-mask",
        ];
        let property = property.to_ascii_lowercase();
        Mode::Value(if property == "font" {
            Slash::Tight
        } else if self.dialect == Dialect::Css
            || SLASHED.iter().any(|prefix| property.starts_with(prefix))
        {
            Slash::Spaced
        } else {
            Slash::Division
        })
    }

    /// Items between commas, up to `end` or a token that cannot be here.
    pub fn items(&mut self, end: usize, mode: Mode) {
        loop {
            self.gap();
            if self.at >= end {
                return;
            }
            match self.scan.byte(self.at) {
                Some(b',') => self.token(1),
                Some(byte) if ends_item(byte) => return,
                _ => {
                    self.item(end, Context::new(mode));
                }
            }
        }
    }

    /// Returns whether the item has a key.
    fn item(&mut self, end: usize, context: Context) -> bool {
        self.builder.open("item", self.at);
        let has_key = self.item_rest(end, context, Left::Free);
        self.builder.close(self.at);
        has_key
    }

    /// The name of a mixin or a function. No whitespace stays before its arguments.
    pub fn call_head(&mut self, end: usize) {
        let start = self.at;
        while self.at < end
            && self
                .scan
                .byte(self.at)
                .is_some_and(|byte| !is_space(byte) && byte != b'(' && !ends_item(byte))
            && self.scan.comment_end(self.at).is_none()
        {
            self.at = if self.scan.is_interpolation(self.at) {
                self.scan.nested_end(self.at).unwrap_or_else(|end| end)
            } else {
                self.scan.next(self.at)
            };
        }
        if self.at > start {
            self.leaf("name", start..self.at.min(end));
        }
        let (next, _) = self.scan.gap_end(self.at);
        if self.scan.byte(next) == Some(b'(') {
            self.gap();
        }
    }

    // code-gauge-allow functionNcss -- one arm per kind of token
    // code-gauge-allow functionCognitiveComplexity -- one arm per kind of token
    /// Reads tokens up to `end` or the end of the item, and returns whether it has a key.
    pub fn item_rest(&mut self, end: usize, context: Context, mut left: Left) -> bool {
        let mut has_key = false;
        // The end of the last token before a line break.
        let mut line_end = None;
        loop {
            let (next, has_space) = self.scan.gap_end(self.at);
            let Some(byte) = self.scan.byte(next).filter(|_| next < end) else {
                return has_key;
            };
            if ends_item(byte) {
                return has_key;
            }
            if self.source[self.at..next].contains('\n') {
                line_end = Some(self.at);
            }
            let is_glued = !has_space && left.is_operand();
            let operator = self.operator(next, end, left, has_space, context);
            let spacing = operator.map(|(_, spacing)| spacing);
            let is_flag = byte == b'!' && operator.is_none();
            let joins_words = context.mode == Mode::Query
                && left == Left::Group
                && is_glued
                && byte.is_ascii_alphabetic();
            let is_spaced = left != Left::Free
                && match spacing {
                    Some(Spacing::Spaced) => true,
                    Some(Spacing::Tight | Spacing::After) => false,
                    Some(Spacing::AsWritten) | None => has_space || is_flag || joins_words,
                };
            self.gap_in_item(is_spaced);
            if let Some((length, spacing)) = operator {
                if byte == b':' && !context.in_brackets && matches!(context.mode, Mode::Value(_)) {
                    self.fail_statement_end(line_end);
                }
                if self.dialect == Dialect::Css && self.scan.starts_with(self.at, "//") {
                    self.fail(self.at..self.at + 2, "Unexpected //");
                }
                self.token(length);
                has_key |= spacing == Spacing::After;
                left = match spacing {
                    Spacing::AsWritten => Left::Operator,
                    Spacing::Tight => Left::Free,
                    Spacing::Spaced | Spacing::After => {
                        self.space();
                        Left::Free
                    }
                };
                continue;
            }
            left = self.operand(byte, end, context, left, is_glued, line_end);
        }
    }

    // code-gauge-allow functionNcss -- one arm per kind of token
    /// Reads the token at the current position, which starts with `byte` and is no operator.
    fn operand(
        &mut self,
        byte: u8,
        end: usize,
        context: Context,
        left: Left,
        is_glued: bool,
        line_end: Option<usize>,
    ) -> Left {
        match byte {
            b'"' | b'\'' => {
                self.string(end, is_glued, context.mode);
                Left::Group
            }
            b'(' | b'[' => {
                self.brackets(end, context, left, is_glued);
                Left::Group
            }
            b'{' => {
                if self.dialect == Dialect::Less {
                    self.block();
                } else {
                    self.fail(self.at..self.at + 1, "Unexpected {");
                    self.word("ERROR", 1);
                }
                Left::Group
            }
            b'!' => {
                self.flag();
                Left::Word
            }
            _ if self.scan.is_interpolation(self.at) => {
                self.interpolation();
                Left::Interpolation
            }
            b'@' if self.dialect != Dialect::Less
                && (line_end.is_some() || context.mode != Mode::Raw) =>
            {
                self.fail_statement_end(line_end);
                self.word("ERROR", 1);
                Left::Word
            }
            b'$' | b'@' => {
                let is_indirect = self.scan.starts_with(self.at, "@@");
                let name = self.at + 1 + usize::from(is_indirect);
                self.leaf("variable", self.at..self.scan.name_end(name));
                Left::Variable
            }
            b'+' | b'-' | b'.' | b'0'..=b'9' if self.is_number(self.at) => {
                self.number(is_glued, context.mode)
            }
            _ => self.name(end, is_glued, context.mode),
        }
    }

    /// A word such as `!important`.
    pub fn flag(&mut self) {
        let name = self.scan.space_end(self.at + 1);
        self.leaf("flag", self.at..self.scan.name_end(name));
    }

    /// Adds the comments before the next token, and a space node where the first whitespace is.
    pub fn gap_in_item(&mut self, is_spaced: bool) {
        let starts_with_comment = self.scan.comment_end(self.at).is_some();
        if is_spaced && !starts_with_comment {
            self.space();
        }
        self.gap();
        if is_spaced && starts_with_comment {
            self.space();
        }
    }

    // code-gauge-allow functionNcss -- one arm per operator
    /// The length of the operator at `at` and how to write it. `None` if the token there is an
    /// operand.
    // code-gauge-allow functionCognitiveComplexity -- one arm per operator
    fn operator(
        &self,
        at: usize,
        end: usize,
        left: Left,
        space_before: bool,
        context: Context,
    ) -> Option<(usize, Spacing)> {
        let byte = self.scan.byte(at)?;
        let length = match byte {
            b'=' | b'!' | b'<' | b'>' if self.scan.byte(at + 1) == Some(b'=') => 2,
            b'=' if self.scan.byte(at + 1) == Some(b'<') => 2,
            b'=' | b'<' | b'>' | b'+' | b'-' | b'*' | b'/' | b':' => 1,
            _ => return None,
        };
        let (right, space_after) = self.scan.gap_end(at + length);
        let has_right = right < end && self.scan.byte(right).is_some_and(|b| !ends_item(b));
        let is_infix = left.is_operand() && has_right;
        let is_even = space_before == space_after;
        let mode = context.mode;
        let calculates = self.dialect != Dialect::Css && mode != Mode::Raw;
        let is_calculation = is_infix && left.can_be_calculated() && self.is_operand(right);
        let spaced_if = |condition| {
            if condition {
                Spacing::Spaced
            } else {
                Spacing::AsWritten
            }
        };
        let spacing = match byte {
            b'-' | b'+' => {
                let is_sum = calculates
                    && is_calculation
                    && is_even
                    && (byte == b'+' || space_before || left != Left::Variable);
                if !is_sum && (byte == b'-' && !space_after || self.is_number(at)) {
                    return None;
                }
                spaced_if(is_sum)
            }
            b'*' => spaced_if(mode != Mode::Raw && is_infix && left.can_be_calculated()),
            b'/' => match mode {
                Mode::Raw => Spacing::AsWritten,
                Mode::Value(Slash::Tight) if is_infix => Spacing::Tight,
                Mode::Value(Slash::Spaced) => spaced_if(is_infix),
                _ => spaced_if(is_calculation),
            },
            b':' if is_infix
                && context.in_brackets
                && mode != Mode::Raw
                && self.scan.byte(at + 1) != Some(b':') =>
            {
                Spacing::After
            }
            b':' => Spacing::AsWritten,
            _ => {
                let compares = matches!(mode, Mode::Query | Mode::Script)
                    || calculates && self.source[at..at + length] != *"=";
                spaced_if(is_infix && compares)
            }
        };
        // A space after a hexadecimal escape would belong to it, as in `1px\0/IE8`.
        if matches!(spacing, Spacing::Spaced) && self.scan.follows_open_escape(at) {
            return Some((length, Spacing::AsWritten));
        }
        Some((length, spacing))
    }

    /// Whether what is at `at` can be calculated with.
    fn is_operand(&self, at: usize) -> bool {
        let at = at + usize::from(matches!(self.scan.byte(at), Some(b'-' | b'+')));
        match self.scan.byte(at) {
            Some(b'(' | b'$' | b'"' | b'\'') => true,
            Some(b'@') => self.dialect == Dialect::Less,
            Some(_) if self.is_number(at) => true,
            Some(byte) if is_name(byte) || byte == b'.' => {
                let mut end = at;
                while self
                    .scan
                    .byte(end)
                    .is_some_and(|byte| is_name(byte) || byte == b'.')
                {
                    end += 1;
                }
                // A function, or a variable of a SCSS module.
                matches!(self.scan.byte(end), Some(b'(')) || self.scan.byte(end) == Some(b'$')
            }
            _ => false,
        }
    }

    pub fn is_number(&self, at: usize) -> bool {
        let at = at + usize::from(matches!(self.scan.byte(at), Some(b'-' | b'+')));
        let is_digit = |at| self.scan.byte(at).is_some_and(|b| b.is_ascii_digit());
        is_digit(at) || self.scan.byte(at) == Some(b'.') && is_digit(at + 1)
    }

    /// Reports that the declaration ends before this token, or that the token is wrong.
    fn fail_statement_end(&mut self, line_end: Option<usize>) {
        match line_end {
            Some(line_end) => self.fail_missing(line_end, ';'),
            None => self.fail(self.at..self.at + 1, "Unexpected syntax"),
        }
    }

    fn brackets(&mut self, end: usize, context: Context, left: Left, is_glued: bool) {
        let is_round = self.scan.byte(self.at) == Some(b'(');
        let is_call = is_glued && matches!(left, Left::Word | Left::Interpolation);
        let is_scss = self.dialect == Dialect::Scss;
        let mode = match context.mode {
            _ if is_call
                && ["selector", "at-rule"]
                    .iter()
                    .any(|name| self.scan.follows_name(self.at, name)) =>
            {
                Mode::Raw
            }
            Mode::Value(Slash::Tight) if self.dialect == Dialect::Css => Mode::Value(Slash::Spaced),
            Mode::Value(Slash::Tight) => Mode::Value(Slash::Division),
            mode => mode,
        };
        let kind = if !is_round {
            "brackets"
        } else if context.has_arguments {
            "arguments"
        } else if is_scss && !is_call && matches!(mode, Mode::Script | Mode::Value(_)) {
            "list"
        } else {
            "parens"
        };
        let close = if is_round { b')' } else { b']' };
        let context = Context {
            mode,
            in_brackets: true,
            has_arguments: false,
        };
        self.bracketed(kind, close, end, context);
    }

    // code-gauge-allow functionNcss -- one arm per kind of token
    /// Brackets with items between commas or semicolons.
    pub fn bracketed(&mut self, kind: &'static str, close: u8, end: usize, context: Context) {
        if self.nesting == MAX_NESTING {
            self.leaf("raw", self.at..end);
            return;
        }
        self.nesting += 1;
        self.builder.open(kind, self.at);
        self.token(1);
        let mut count = 0;
        let mut follows_item = false;
        let mut has_keys = false;
        let mut semicolon = None;
        loop {
            self.gap();
            let byte = self.scan.byte(self.at).filter(|_| self.at < end);
            match byte {
                None => {
                    let end = trim_end(&self.source[..end]).len();
                    self.fail_missing(semicolon.unwrap_or(end), close as char);
                    break;
                }
                Some(byte) if byte == close => {
                    self.token(1);
                    break;
                }
                Some(b',') => {
                    let (next, _) = self.scan.gap_end(self.at + 1);
                    let is_optional = std::mem::take(&mut follows_item)
                        && self.scan.byte(next) == Some(close)
                        && (kind == "arguments" && count > 0
                            || kind == "list" && (count > 1 || has_keys));
                    if is_optional {
                        self.word("trailing_comma", 1);
                    } else {
                        self.token(1);
                    }
                }
                Some(b';') => {
                    semicolon.get_or_insert(self.at);
                    self.token(1);
                }
                Some(b')' | b']' | b'}') => {
                    self.fail(self.at..self.at + 1, "Unexpected syntax");
                    self.token(1);
                }
                Some(_) => {
                    has_keys |= self.item(end, context);
                    count += 1;
                    follows_item = true;
                }
            }
        }
        self.builder.close(self.at);
        self.nesting -= 1;
    }

    pub fn interpolation(&mut self) {
        let start = self.at;
        let end = match self.scan.nested_end(start) {
            Ok(end) => end,
            Err(end) => {
                self.fail_missing(end, '}');
                self.leaf("ERROR", start..end);
                return;
            }
        };
        if self.dialect == Dialect::Less || self.nesting == MAX_NESTING {
            self.leaf("raw", start..end);
            return;
        }
        self.nesting += 1;
        self.builder.open("interpolation", start);
        self.token(2);
        self.items(end - 1, Mode::Script);
        if self.skip_to(end - 1) {
            self.token(1);
        }
        self.builder.close(self.at);
        self.nesting -= 1;
    }
}

/// Whether a token with this byte ends an item, or cannot be in one.
fn ends_item(byte: u8) -> bool {
    matches!(byte, b',' | b';' | b')' | b']' | b'}')
}
