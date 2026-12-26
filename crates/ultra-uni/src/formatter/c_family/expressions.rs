//! Lays out expressions, declarators, and parameter lists, which share their operators.
//!
//! A parser of tokens cannot always tell a declaration from an expression. The callers say which
//! one they expect, and [`Mode`] passes that on.
// code-gauge-allow-file fileNcss -- one parser for expressions, whose methods call each other recursively

use std::ops::Range;

use super::super::doc::Doc;
use super::{
    lexer::Kind,
    lists::LONG_TABLE,
    names,
    parser::{MAX_DEPTH, Mode, Parser},
};

/// What the last expression was, for the code that has to place it after an operator.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Shape {
    Other,
    Binary,
    Ternary,
    /// Several string literals in a row.
    Strings,
    /// Ends in braces, which break on their own.
    Braces,
}

/// What precedes the next operand in a sequence of words and operators.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Before {
    Nothing,
    Operand,
    /// An operator that the operand sticks to.
    Prefix,
    /// A keyword that a space separates from its operand.
    Keyword,
}

/// How far the dots of a fold expression can be from its parentheses.
const LONGEST_FOLD: usize = 100;

const LOWEST: u8 = 1;
const SHIFT: u8 = 8;

/// The precedence of a binary operator, higher for a tighter one.
fn precedence(operator: &str) -> Option<u8> {
    Some(match operator {
        "||" => LOWEST,
        "&&" => 2,
        "|" => 3,
        "^" => 4,
        "&" => 5,
        "==" | "!=" => 6,
        "<" | ">" | "<=" | ">=" | "<=>" => 7,
        "<<" | ">>" => SHIFT,
        "+" | "-" => 9,
        "*" | "/" | "%" => 10,
        _ => return None,
    })
}

fn is_assignment(operator: &str) -> bool {
    matches!(
        operator,
        "=" | "+=" | "-=" | "*=" | "/=" | "%=" | "&=" | "|=" | "^=" | "<<=" | ">>="
    )
}

impl<'a> Parser<'_, 'a> {
    /// Everything in `start..end`, separated by commas as in a declaration.
    pub fn range(&mut self, start: usize, end: usize, mode: Mode) -> Doc {
        self.within(start, end, |parser| parser.comma_separated(mode))
    }

    /// Like [`Parser::range`] for the content of parentheses that break when it does.
    pub fn bare_range(&mut self, start: usize, end: usize, mode: Mode) -> Doc {
        self.within(start, end, |parser| {
            parser.bare = true;
            parser.comma_separated(mode)
        })
    }

    fn within(&mut self, start: usize, end: usize, run: impl FnOnce(&mut Self) -> Doc) -> Doc {
        let outer = (self.pos, self.end, self.in_ternary, self.bare);
        (self.pos, self.end, self.in_ternary, self.bare) = (start, end, false, false);
        let doc = run(self);
        self.failed |= self.pos != end;
        (self.pos, self.end, self.in_ternary, self.bare) = outer;
        doc
    }

    fn comma_separated(&mut self, mode: Mode) -> Doc {
        let d = self.d;
        let first = self.element(mode);
        if self.pos == self.end {
            return first;
        }
        let mut rest = Vec::new();
        while self.pos < self.end {
            let separator = self.advance();
            rest.push(separator);
            if self.pos < self.end {
                rest.push(d.line());
                rest.push(self.element(mode));
            }
        }
        self.shape = Shape::Other;
        let rest = d.indent(d.concat(rest));
        d.group(d.concat([first, rest]))
    }

    /// Code up to the next comma or semicolon.
    // code-gauge-allow functionCognitiveComplexity -- the operator case and the general case read the same tokens in turn
    fn element(&mut self, mode: Mode) -> Doc {
        let d = self.d;
        let mut parts = Vec::new();
        if let Some(end) = self.lone_operators() {
            // A macro can turn them into a string such as the name of the operator `->>`.
            while self.pos < end {
                if !parts.is_empty() && !self.v.touches_next(self.pos - 1) {
                    parts.push(d.space());
                }
                parts.push(self.advance());
            }
        }
        while self.pos < self.end && !matches!(self.text(self.pos), "," | ";") {
            if !parts.is_empty() {
                parts.push(d.space());
            }
            if self.text(self.pos) == "=" && parts.is_empty() {
                // A capture of everything by value.
                parts.push(self.advance());
                continue;
            }
            let before = self.pos;
            parts.push(self.assignment(mode));
            if self.pos == before {
                parts.push(self.advance());
            }
        }
        d.concat(parts)
    }

    /// The end of the operators without operands that fill the current argument.
    fn lone_operators(&self) -> Option<usize> {
        let is_operator = |&at: &usize| {
            self.kind(at) == Kind::Punctuation
                && !matches!(
                    self.text(at),
                    "(" | ")" | "[" | "]" | "{" | "}" | "," | ";" | "..."
                )
        };
        let end = self.pos + (self.pos..self.end).take_while(is_operator).count();
        (end > self.pos && matches!(self.text(end), "," | ")")).then_some(end)
    }

    fn assignment(&mut self, mode: Mode) -> Doc {
        let d = self.d;
        let mut doc = self.ternary(mode);
        while self.pos < self.end {
            if self.text(self.pos) == ":" && !self.in_ternary {
                let colon = self.advance();
                if self.pos >= self.end || matches!(self.text(self.pos), ")" | ",") {
                    doc = d.concat([doc, d.space(), colon]);
                    break;
                }
                let value = self.ternary(Mode::Expression);
                doc = d.concat([doc, d.space(), colon, d.space(), value]);
                continue;
            }
            let length = self.operator_length();
            if !is_assignment(self.operator(length)) {
                break;
            }
            let operator = self.take_operator(length);
            self.shape = Shape::Other;
            let introduction = self.introduce(self.pos);
            let value = self.ternary(Mode::Expression);
            doc = if introduction == d.empty() {
                self.assigned(doc, operator, value)
            } else {
                let value = d.indent(d.concat([d.line(), introduction, value]));
                d.concat([doc, d.space(), operator, d.group(value)])
            };
        }
        doc
    }

    /// A value after `=`, on the next line if it does not start well on this one.
    fn assigned(&mut self, target: Doc, operator: Doc, value: Doc) -> Doc {
        let d = self.d;
        let head = d.concat([target, d.space(), operator]);
        match self.shape {
            Shape::Braces | Shape::Ternary => d.concat([head, d.space(), value]),
            Shape::Binary | Shape::Strings => {
                let value = d.indent(d.concat([d.line(), value]));
                d.concat([head, d.group(value)])
            }
            Shape::Other => {
                let id = d.group_id();
                let line = d.group_with_id(id, d.indent(d.line()));
                d.concat([head, line, d.indent_if_group_breaks(id, value)])
            }
        }
    }

    fn ternary(&mut self, mode: Mode) -> Doc {
        self.depth += 1;
        let doc = if self.depth > 2 * MAX_DEPTH || self.v.is_deep(self.pos) {
            self.failed = true;
            self.pos = self.end;
            self.d.empty()
        } else {
            self.ternary_unchecked(mode)
        };
        self.depth -= 1;
        doc
    }

    // code-gauge-allow functionNcss -- one loop over the cases of a ternary
    fn ternary_unchecked(&mut self, mode: Mode) -> Doc {
        let d = self.d;
        let bare = std::mem::take(&mut self.bare);
        let first = self.binary(LOWEST, mode, bare);
        if self.pos >= self.end || self.text(self.pos) != "?" {
            return first;
        }
        let outer = std::mem::replace(&mut self.in_ternary, true);
        // Each case is a condition with its value, and the last one only a value.
        let mut cases = Vec::new();
        let mut condition = first;
        let mut colon = None;
        let last = loop {
            if self.pos >= self.end || self.text(self.pos) != "?" {
                break condition;
            }
            let question = self.advance();
            let is_empty = self.text(self.pos) == ":";
            let mut value = if is_empty {
                d.empty()
            } else {
                self.assignment(Mode::Expression)
            };
            while self.pos < self.end && self.text(self.pos) == "," {
                let comma = self.advance();
                let next = self.assignment(Mode::Expression);
                value = d.concat([value, comma, d.space(), next]);
            }
            cases.push((colon, condition, question, value));
            if self.pos >= self.end || self.text(self.pos) != ":" {
                break d.empty();
            }
            colon = Some(d.concat([self.advance(), d.space()]));
            condition = self.binary(LOWEST, Mode::Expression, false);
        };
        self.in_ternary = outer;
        self.shape = Shape::Ternary;
        self.cases(cases, colon, last)
    }

    /// Lays out the cases of a ternary, each with the colon before it, its condition, its question
    /// mark, and its value, and then the value of the last case.
    fn cases(
        &self,
        cases: Vec<(Option<Doc>, Doc, Doc, Doc)>,
        colon: Option<Doc>,
        last: Doc,
    ) -> Doc {
        let d = self.d;
        let is_table = cases.len() > 1;
        let mut lines = Vec::new();
        let mut head = d.empty();
        for (index, (colon, condition, question, value)) in cases.into_iter().enumerate() {
            let value = if value == d.empty() {
                question
            } else {
                d.concat([question, d.space(), value])
            };
            if index == 0 {
                head = condition;
                lines.push(if is_table { d.space() } else { d.line() });
                lines.push(value);
            } else {
                lines.push(d.line());
                lines.extend(colon);
                lines.extend([condition, d.space(), value]);
            }
        }
        lines.push(d.line());
        lines.extend(colon);
        lines.push(last);
        d.group(d.concat([head, d.indent(d.concat(lines))]))
    }

    /// The operator that starts at the current token, which can be several `>` and `=`.
    fn operator(&self, length: usize) -> &'static str {
        const ALL: [&str; 32] = [
            "||", "&&", "|", "^", "&", "==", "!=", "<", ">", "<=", ">=", "<=>", "<<", ">>", "+",
            "-", "*", "/", "%", "=", "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "<<=", ">>=",
            "##", "",
        ];
        let text = self.text(self.pos);
        if self.v.cpp
            && let Some(operator) = names::operator_word(text)
        {
            return operator;
        }
        let text = match (text, length) {
            (">", 2) if self.text(self.pos + 1) == "=" => ">=",
            (">", 2) => ">>",
            (">", 3) => ">>=",
            _ => text,
        };
        ALL.into_iter()
            .find(|&operator| operator == text)
            .unwrap_or("")
    }

    fn operator_length(&self) -> usize {
        if self.text(self.pos) != ">" {
            return 1;
        }
        let touches = |index: usize| index + 1 < self.end && self.v.touches_next(index);
        match self.text(self.pos + 1) {
            "=" if touches(self.pos) => 2,
            ">" if touches(self.pos) => {
                2 + usize::from(touches(self.pos + 1) && self.text(self.pos + 2) == "=")
            }
            _ => 1,
        }
    }

    fn take_operator(&mut self, length: usize) -> Doc {
        let parts: Vec<Doc> = (0..length).map(|_| self.advance()).collect();
        self.d.concat(parts)
    }

    /// The binary operator at the current token, as its precedence and its number of tokens.
    fn binary_operator(&self) -> Option<(u8, usize)> {
        if self.pos >= self.end {
            return None;
        }
        let length = self.operator_length();
        Some((precedence(self.operator(length))?, length))
    }

    /// Operands joined by operators that bind at least as tightly as `lowest`. A `bare` result
    /// has no group of its own.
    fn binary(&mut self, lowest: u8, mode: Mode, bare: bool) -> Doc {
        let d = self.d;
        let blocks = self.blocks;
        let broken_lists = self.broken_lists;
        let mut left = self.sequence(mode);
        while let Some((level, _)) = self.binary_operator().filter(|&(level, _)| level >= lowest) {
            let mut operands = vec![(None, left)];
            let mut ends_line = Vec::new();
            let mut breaks = false;
            while let Some((_, length)) = self.binary_operator().filter(|&(next, _)| next == level)
            {
                breaks |= self.blocks > blocks;
                let operator = self.take_operator(length);
                let start = self.pos;
                let mut introduction = self.introduce(start);
                if level == SHIFT && introduction != d.empty() && self.starts_with_line(start) {
                    introduction = d.concat([d.hard_line(), introduction]);
                }
                let operand = self.binary(level + 1, Mode::Expression, false);
                let operand = d.concat([introduction, operand]);
                ends_line.push(self.ends_output_line(start));
                operands.push((Some(operator), operand));
                if self.failed {
                    self.pos = self.end;
                }
            }
            left = if level == SHIFT {
                self.stream(operands, &ends_line)
            } else {
                let is_last = self.pos == self.end;
                breaks |= self.broken_lists > broken_lists;
                self.joined(operands, bare && is_last, breaks)
            };
            self.shape = Shape::Binary;
        }
        left
    }

    fn joined(&self, operands: Vec<(Option<Doc>, Doc)>, bare: bool, breaks: bool) -> Doc {
        let d = self.d;
        let mut parts = Vec::new();
        let mut first = d.empty();
        for (operator, operand) in operands {
            match operator {
                None => first = operand,
                Some(operator) => parts.extend([d.space(), operator, d.line(), operand]),
            }
        }
        if breaks {
            parts.push(d.break_parent());
        }
        let rest = d.concat(parts);
        if bare {
            d.concat([first, rest])
        } else {
            d.group(d.concat([first, d.indent(rest)]))
        }
    }

    /// Whether the operand from `start` to the current token is `std::endl` or ends with `\n`.
    fn ends_output_line(&self, start: usize) -> bool {
        let last = self.text(self.pos - 1);
        let is_single = self.pos == start + 1;
        last == "endl" && (is_single || self.text(self.pos - 2) == "::")
            || is_single && (last.ends_with("\\n\"") || last == "'\\n'")
    }

    /// A chain of `<<` or `>>`, whose operands read like the words of a text. A chain that takes
    /// several lines has a new one after each end of a printed line.
    fn stream(&self, operands: Vec<(Option<Doc>, Doc)>, ends_line: &[bool]) -> Doc {
        let d = self.d;
        let mut flat = Vec::new();
        let mut filled = Vec::new();
        let last = operands.len() - 1;
        for (index, (operator, operand)) in operands.into_iter().enumerate() {
            let Some(operator) = operator else {
                flat.push(operand);
                filled.push(operand);
                continue;
            };
            let item = d.concat([operator, d.space(), operand]);
            flat.extend([d.line(), item]);
            let breaks = index > 1 && ends_line[index - 2] && index <= last;
            filled.push(if breaks { d.hard_line() } else { d.line() });
            filled.push(item);
        }
        let flat = d.concat(flat);
        let filled = d.indent(d.fill(filled));
        d.conditional_group([d.group(flat), filled])
    }

    /// Whether `*`, `&`, or `&&` after an operand belongs to a type.
    fn is_declarator(&self, index: usize, mode: Mode) -> bool {
        if mode != Mode::Expression {
            return true;
        }
        let mut next = index + 1;
        while next < self.end && matches!(self.text(next), "*" | "&" | "&&") {
            next += 1;
        }
        if self.text(next) == "..." {
            return !self.is_fold(next, self.end);
        }
        if next >= self.end
            || matches!(self.text(next), ")" | ">" | "," | "]" | "[")
            || matches!(
                self.text(next),
                "const" | "volatile" | "restrict" | "__restrict"
            )
        {
            return true;
        }
        names::is_type_keyword(self.text(index - 1))
    }

    /// Whether the dots at `index`, in code that ends at `end`, are an operand of a fold
    /// expression such as `(is_valid && ...)`, and not a parameter such as `T &&...`.
    fn is_fold(&self, index: usize, end: usize) -> bool {
        if !matches!(self.text(index - 1), "*" | "&" | "&&") {
            return false;
        }
        if index + 1 < end {
            return precedence(self.text(index + 1)).is_some();
        }
        let is_grouped = || {
            let open = self.v.mate(end);
            let before = open.checked_sub(1).map_or("", |at| self.text(at));
            matches!(before, "requires" | "return" | "if")
                || !self.v.is_word(open.wrapping_sub(1)) && !matches!(before, ")" | "]" | ">")
        };
        self.text(end) == ")" && is_grouped()
    }

    /// Words, operands, and the operators that stick to them, as in `static const char *name`.
    // code-gauge-allow functionCognitiveComplexity -- one arm per kind of token, which all update the same state
    // code-gauge-allow functionNcss -- one arm per kind of token, which all update the same state
    fn sequence(&mut self, mode: Mode) -> Doc {
        let d = self.d;
        let mut parts = Vec::new();
        let mut before = Before::Nothing;
        self.shape = Shape::Other;
        while self.pos < self.end {
            let index = self.pos;
            let text = self.text(index);
            let is_operand = before == Before::Operand;
            match text {
                "," | ";" | ")" | "]" | "}" | "?" | "=" => break,
                "*" | "&" | "&&" if is_operand && !self.is_declarator(index, mode) => break,
                "^" | "!" | "-" | "+" | "++" | "--" | "#" | "%" if is_operand => break,
                "*" | "&" | "&&" | "^" | "!" | "~" | "-" | "+" | "++" | "--" | "#" | "%" | "@" => {
                    if matches!(before, Before::Operand | Before::Keyword) {
                        parts.push(d.space());
                    }
                    parts.push(self.advance());
                    before = Before::Prefix;
                }
                "->" => {
                    if is_operand {
                        parts.push(d.space());
                    }
                    parts.push(self.advance());
                    before = Before::Keyword;
                }
                "##" => {
                    parts.push(self.advance());
                    before = Before::Prefix;
                }
                "..." if is_operand && self.is_range(index) => {
                    parts.extend([d.space(), self.advance()]);
                    before = Before::Keyword;
                }
                "..." => {
                    parts.push(self.advance());
                    if before != Before::Prefix {
                        before = Before::Operand;
                    }
                }
                _ if self.kind(index) == Kind::Punctuation
                    && !matches!(text, "(" | "[" | "{" | "." | "::" | "@" | "$" | "`" | "\\") =>
                {
                    break;
                }
                _ if self.v.cpp && is_operand && names::operator_word(text).is_some() => break,
                _ => {
                    let qualifies = before == Before::Prefix
                        && self.v.cpp
                        && matches!(text, "override" | "final" | "noexcept" | "requires");
                    // `args...[0]` is an element of a pack.
                    let is_index = text == "[" && self.text(index.wrapping_sub(1)) == "...";
                    if !is_index && matches!(before, Before::Operand | Before::Keyword) || qualifies
                    {
                        parts.push(d.space());
                    }
                    before = self.operand(&mut parts, mode, before);
                }
            }
            if self.pos == index {
                parts.push(self.advance());
            }
        }
        d.concat(parts)
    }

    /// Whether the dots at `index`, after an operand, make a range, such as `case FIRST ... LAST`,
    /// and not a parameter pack.
    fn is_range(&self, index: usize) -> bool {
        let next = index + 1;
        next < self.end
            && (!self.v.cpp
                || matches!(self.kind(next), Kind::Number | Kind::Text)
                || matches!(self.text(self.end), ":" | "]") && self.text(next) != "[")
    }

    /// An operand with what sticks to its end.
    // code-gauge-allow functionCognitiveComplexity -- one arm per kind of operand
    // code-gauge-allow functionNcss -- one arm per kind of operand
    fn operand(&mut self, parts: &mut Vec<Doc>, mode: Mode, before: Before) -> Before {
        let index = self.pos;
        let text = self.text(index);
        match text {
            "(" if self.is_cast(index) => {
                let end = self.v.mate(index);
                let open = self.advance();
                let content = self.range(index + 1, end, Mode::Parameter);
                self.pos = end;
                let close = self.advance();
                parts.extend([open, content, close]);
                return Before::Prefix;
            }
            "operator" if self.v.cpp => {
                let doc = self.operator_name();
                parts.push(doc);
                if self.text(self.pos) == "(" {
                    parts.push(self.arguments(mode));
                }
                return Before::Operand;
            }
            _ if self.kind(index) == Kind::Text => {
                let strings = self.strings();
                parts.push(strings);
                if self.pos < self.end && self.text(self.pos) == "[" {
                    parts.push(self.brackets());
                }
                return Before::Operand;
            }
            "defined" if self.text(index + 1) != "(" => {
                parts.push(self.advance());
                return Before::Keyword;
            }
            _ if names::takes_operand(text, self.v.cpp)
                && (self.text(index + 1) != "("
                    || !matches!(text, "sizeof" | "throw" | "delete")) =>
            {
                parts.push(self.advance());
                if text == "delete" && self.text(self.pos) == "[" {
                    parts.push(self.advance());
                    parts.push(self.advance());
                }
                if text == "sizeof" && self.text(self.pos) == "..." {
                    parts.push(self.advance());
                    return Before::Prefix;
                }
                if text == "new" && self.text(self.pos) == "(" {
                    let place = self.arguments(Mode::Expression);
                    parts.extend([self.d.space(), place]);
                }
                return Before::Keyword;
            }
            _ => {}
        }
        let doc = self.chain(mode, before);
        parts.push(doc);
        Before::Operand
    }

    /// `operator` with the operator or the type that it defines.
    fn operator_name(&mut self) -> Doc {
        let d = self.d;
        let mut parts = vec![self.advance()];
        if matches!(self.text(self.pos), "new" | "delete" | "co_await") {
            parts.extend([d.space(), self.advance()]);
            if self.text(self.pos) == "[" {
                parts.extend([self.advance(), self.advance()]);
            }
            return d.concat(parts);
        }
        if self.v.is_word(self.pos) {
            // A conversion.
            let start = self.pos;
            let mut end = start;
            while end < self.end && self.text(end) != "(" {
                end = self.v.skip(end) + 1;
            }
            parts.push(d.space());
            parts.push(self.range(start, end, Mode::Parameter));
            self.pos = end;
            return d.concat(parts);
        }
        if self.text(self.pos) == "(" && self.text(self.pos + 1) == ")" {
            parts.push(self.advance());
            parts.push(self.advance());
            return d.concat(parts);
        }
        while self.pos < self.end && !matches!(self.text(self.pos), "(" | ";" | ",") {
            parts.push(self.advance());
        }
        if self.text(self.pos) == "," && parts.len() == 1 {
            parts.push(self.advance());
        }
        d.concat(parts)
    }

    /// Literals in a row, each on its own line, with macros such as `PRIu64` or `STRINGIFY(x)`
    /// between them.
    fn strings(&mut self) -> Doc {
        let d = self.d;
        let mut parts = vec![self.advance()];
        let is_text =
            |parser: &Self, index: usize| index < parser.end && parser.kind(index) == Kind::Text;
        while self.pos < self.end
            && (is_text(self, self.pos)
                || self.v.is_name(self.pos)
                    && (names::is_macro_name(self.text(self.pos))
                        || self.text(self.pos + 1) == "("))
        {
            let has_macro = !is_text(self, self.pos) || !is_text(self, self.pos - 1);
            let is_end = self.text(self.pos - 1).ends_with("\\n\"");
            parts.push(if has_macro && !is_end {
                d.line()
            } else {
                d.hard_line()
            });
            let mut part = self.advance();
            if self.pos < self.end && self.text(self.pos) == "(" {
                part = d.concat([part, self.arguments(Mode::Expression)]);
            }
            parts.push(part);
        }
        if parts.len() == 1 {
            return parts[0];
        }
        self.shape = Shape::Strings;
        d.fill(parts)
    }

    /// Whether the parentheses at `open` hold a type that converts the operand after them.
    // code-gauge-allow functionCognitiveComplexity -- the ordered checks that together decide one ambiguity of the grammar
    // code-gauge-allow functionNcss -- the ordered checks that together decide one ambiguity of the grammar
    fn is_cast(&self, open: usize) -> bool {
        let close = self.v.mate(open);
        if close + 1 >= self.end || close == open + 1 {
            return false;
        }
        let mut is_certain = false;
        let mut words = 0;
        let mut index = open + 1;
        while index < close {
            let text = self.text(index);
            match text {
                "::" => {}
                "*" | "&" | "&&" => {
                    let next = self.text(index + 1);
                    if !matches!(
                        next,
                        ")" | "*" | "&" | "(" | "const" | "volatile" | "restrict"
                    ) {
                        return false;
                    }
                    is_certain |= next == ")" || next == "*";
                }
                "[" | "<"
                    if let close = self.v.skip(index)
                        && close > index =>
                {
                    index = close;
                }
                "(" if self.text(index + 1) == "*" => {
                    is_certain = true;
                    index = self.v.mate(index);
                }
                "(" if self.text(index - 1) == ")" => index = self.v.mate(index),
                _ if self.v.is_word(index) => {
                    words += 1;
                    is_certain |= self.v.names.is_type(text) || words > 1;
                }
                _ => return false,
            }
            index += 1;
        }
        let next = close + 1;
        words > 0
            && match self.kind(next) {
                Kind::Word => {
                    names::operator_word(self.text(next)).is_none()
                        && !names::follows_parameters(self.text(next))
                }
                Kind::Number | Kind::Text => true,
                _ => match self.text(next) {
                    "~" | "!" => true,
                    "(" | "-" | "+" | "*" | "&" | "++" | "--" | "{" | "[" | "::" => is_certain,
                    _ => false,
                },
            }
    }

    /// An operand with the calls, subscripts, and members after it.
    // code-gauge-allow functionCognitiveComplexity -- one arm per kind of suffix, which all update the same state
    // code-gauge-allow functionNcss -- one arm per kind of suffix, which all update the same state
    fn chain(&mut self, mode: Mode, before: Before) -> Doc {
        let d = self.d;
        let start = self.pos;
        let mut head = vec![self.primary(mode)];
        // Each link starts with `.` or `->`.
        let mut links: Vec<Vec<Doc>> = Vec::new();
        let mut calls = 0;
        while self.pos < self.end {
            let index = self.pos;
            let text = self.text(index);
            let follows_word = self.v.is_word(index - 1);
            let doc = match text {
                "(" if self.starts_declarator(index, start, mode, before) => break,
                "(" => {
                    calls += usize::from(!links.is_empty());
                    let arguments = self.arguments(mode);
                    self.shape = Shape::Other;
                    arguments
                }
                "[" if self.text(index + 1) == "[" => break,
                "[" if self.text(index - 1) == "auto" => break,
                "[" => {
                    let brackets = self.brackets();
                    self.shape = Shape::Other;
                    brackets
                }
                "{" if self.v.has_statements(index) => {
                    let block = self.nested_block(index);
                    self.pos = self.v.mate(index) + 1;
                    self.shape = Shape::Braces;
                    d.concat([d.space(), block])
                }
                "{" if follows_word || matches!(self.text(index - 1), ")" | ">" | "]") => {
                    self.braces()
                }
                "<" if let Some(close) = self.v.template_end(index, self.end)
                    && close < self.end =>
                {
                    self.template_arguments(close)
                }
                "::" if follows_word && names::is_specifier(self.text(index - 1)) => break,
                "::" | "##" => {
                    let doc = self.member();
                    if self.text(self.pos - 1) == "::" && self.text(self.pos) == "*" {
                        // A pointer to a member.
                        let star = self.advance();
                        head.extend([doc, star]);
                        if self.v.is_word(self.pos) {
                            head.push(self.advance());
                        }
                        continue;
                    }
                    doc
                }
                "->" if mode == Mode::Parameter
                    || mode == Mode::Outer
                        && (before == Before::Operand
                            || self.text(index + 1) == self.text(start)) =>
                {
                    break;
                }
                "." | "->" | ".*" | "->*" => {
                    links.push(vec![self.member()]);
                    continue;
                }
                "++" | "--" => self.advance(),
                _ => break,
            };
            links.last_mut().unwrap_or(&mut head).push(doc);
        }
        self.linked(head, links, calls)
    }

    /// The operator before the name of a member, with that name.
    fn member(&mut self) -> Doc {
        let d = self.d;
        let mut parts = vec![self.advance()];
        if self.pos < self.end {
            match self.text(self.pos) {
                "template" if self.v.cpp => {
                    parts.extend([self.advance(), d.space(), self.advance()]);
                }
                "~" => parts.extend([self.advance(), self.advance()]),
                "operator" if self.v.cpp => parts.push(self.operator_name()),
                _ if self.v.is_word(self.pos) => parts.push(self.advance()),
                _ => {}
            }
        }
        d.concat(parts)
    }

    /// Members after an operand. Several calls that do not fit on one line get a line each.
    fn linked(&self, head: Vec<Doc>, links: Vec<Vec<Doc>>, calls: usize) -> Doc {
        let d = self.d;
        let mut flat = head.clone();
        flat.extend(links.iter().flatten());
        let flat = d.concat(flat);
        if calls < 3 {
            return flat;
        }
        let mut first = head;
        let mut lines = Vec::new();
        for link in links {
            // Fields before the first call belong to the object that the calls are on.
            if link.len() == 1 && lines.is_empty() {
                first.extend(link);
                continue;
            }
            // A field after a call stays with the next one.
            lines.push(d.hard_line());
            lines.extend(link);
        }
        first.push(d.indent(d.concat(lines)));
        d.conditional_group([flat, d.concat(first)])
    }

    /// Whether parentheses after a word hold a declarator such as `(*callback)`, so that they are
    /// not arguments.
    fn starts_declarator(&self, open: usize, start: usize, mode: Mode, before: Before) -> bool {
        let previous = self.text(open - 1);
        let is_asm = open > 1 && names::is_asm(self.text(open - 2));
        if names::is_type_keyword(previous) && !self.v.cpp && !is_asm {
            return true;
        }
        if !matches!(self.text(open + 1), "*" | "&" | "&&" | "^") && !self.is_member_pointer(open) {
            return false;
        }
        let close = self.v.mate(open);
        let is_followed = matches!(self.text(close + 1), "(" | "[");
        names::is_type_keyword(previous)
            || is_followed
                && self.v.is_word(open - 1)
                && (mode != Mode::Expression || before == Before::Operand)
                && self.text(start) != "decltype"
            || mode == Mode::Parameter && matches!(previous, ">") && is_followed
    }

    fn is_member_pointer(&self, open: usize) -> bool {
        let mut index = open + 1;
        while self.v.is_word(index) && self.text(index + 1) == "::" {
            index += 2;
        }
        index > open + 1 && self.text(index) == "*"
    }

    // code-gauge-allow functionNcss -- one arm per kind of operand
    fn primary(&mut self, mode: Mode) -> Doc {
        let d = self.d;
        let index = self.pos;
        match self.text(index) {
            "(" if self.text(index + 1) == "{" && self.v.has_statements(index + 1) => {
                let open = self.advance();
                let block = self.nested_block(index + 1);
                self.pos = self.v.mate(index + 1) + 1;
                let mut parts = vec![open, block];
                while self.pos <= self.v.mate(index) {
                    parts.push(self.advance());
                }
                self.shape = Shape::Braces;
                d.concat(parts)
            }
            "(" => self.parenthesized(mode),
            "[" => self.lambda_or_brackets(),
            "{" if self.v.has_statements(index) => {
                let block = self.nested_block(index);
                self.pos = self.v.mate(index) + 1;
                self.shape = Shape::Braces;
                block
            }
            "{" => self.braces(),
            "::" | "." => self.member(),
            "template" => {
                let keyword = self.advance();
                if self.text(self.pos) != "<" {
                    return keyword;
                }
                let close = self.v.template_end(self.pos, self.end);
                let arguments = self.template_arguments(close.unwrap_or(self.pos));
                d.concat([keyword, d.space(), arguments])
            }
            _ => self.advance(),
        }
    }

    /// Parentheses around one expression.
    fn parenthesized(&mut self, mode: Mode) -> Doc {
        let d = self.d;
        let start = self.pos;
        let end = self.v.mate(start);
        let open = self.advance();
        let has_fold = (start + 1..end)
            .take(LONGEST_FOLD)
            .any(|index| self.text(index) == "..." && self.is_fold(index, end));
        // `HOOK(int, run, (request *r, char *name))`
        let are_parameters = || {
            let elements = self.elements(start + 1, end);
            elements.len() > 1
                && elements.len() < LONG_TABLE
                && elements
                    .iter()
                    .all(|element| self.is_parameter(element.start, element.end, true))
        };
        let is_expression = mode == Mode::Expression
            && !self.is_parameter(start + 1, end, false)
            && !are_parameters();
        let mode = if has_fold || is_expression {
            Mode::Expression
        } else {
            Mode::Parameter
        };
        let content = self.bare_range(start + 1, end, mode);
        let is_binary = self.shape == Shape::Binary;
        self.pos = end;
        let close = self.advance();
        self.shape = Shape::Other;
        if is_binary && self.is_operand_of_binary(start, end) {
            return d.group(d.concat([open, d.indent(content), close]));
        }
        let body = d.indent(d.concat([d.soft_line(), content]));
        d.group(d.concat([open, body, d.soft_line(), close]))
    }

    /// Whether the parentheses in `open..=close` only group a part of a longer expression.
    fn is_operand_of_binary(&self, open: usize, close: usize) -> bool {
        let joins = |text: &str| precedence(text).is_some();
        open > 0 && (joins(self.text(open - 1)) || matches!(self.text(open - 1), "!" | "("))
            || close + 1 < self.end && joins(self.text(close + 1))
    }

    fn brackets(&mut self) -> Doc {
        let start = self.pos;
        let end = self.v.mate(start);
        let open = self.advance();
        let content = self.range(start + 1, end, Mode::Expression);
        self.pos = end;
        let close = self.advance();
        self.d.concat([open, content, close])
    }

    fn lambda_or_brackets(&mut self) -> Doc {
        let d = self.d;
        let open = self.pos;
        let captures = self.brackets();
        let after = self.pos;
        let is_lambda = self.v.cpp
            && self.text(open + 1) != "["
            && after < self.end
            && (matches!(self.text(after), "(" | "{" | "<" | "->")
                || self.v.starts_lambda_specifier(after));
        if !is_lambda {
            return captures;
        }
        let mut parts = vec![captures];
        if self.text(self.pos) == "<"
            && let Some(close) = self.v.template_end(self.pos, self.end)
        {
            parts.push(self.template_arguments(close));
        }
        if self.text(self.pos) == "(" {
            parts.push(self.arguments(Mode::Outer));
        }
        let mut body = self.pos;
        while body < self.end && !matches!(self.text(body), "{" | "," | ";") {
            body = self.v.skip(body) + 1;
        }
        if body > self.pos {
            parts.push(d.space());
            parts.push(self.range(self.pos, body, Mode::Parameter));
            self.pos = body;
        }
        if self.pos >= self.end || self.text(self.pos) != "{" {
            return d.concat(parts);
        }
        parts.push(d.space());
        let head = d.concat(parts);
        let block = self.short_block(body);
        self.pos = self.v.mate(body) + 1;
        self.shape = Shape::Braces;
        self.lambda = Some((open, head, block));
        d.concat([head, block])
    }

    /// The template argument list from the current token to the `>` at `end`.
    fn template_arguments(&mut self, end: usize) -> Doc {
        let d = self.d;
        let start = self.pos;
        let open = self.advance();
        let items = self.items_of_list(start + 1, end, |parser| {
            if parser.is_parameter(parser.pos, end, true) {
                Mode::Parameter
            } else {
                Mode::Expression
            }
        });
        self.pos = end;
        let close = self.advance();
        if items.is_empty() {
            return d.concat([open, close]);
        }
        let body = d.indent(d.concat([
            d.soft_line(),
            d.join(d.line(), items.into_iter().map(|(_, item)| item)),
        ]));
        d.group(d.concat([open, body, d.soft_line(), close]))
    }

    /// The elements in `start..end`, each with the comma or semicolon after it.
    pub fn items_of_list(
        &mut self,
        start: usize,
        end: usize,
        mode: impl Fn(&Self) -> Mode,
    ) -> Vec<(Range<usize>, Doc)> {
        let items = self.introduced_items(start, end, mode);
        items
            .into_iter()
            .map(|(range, (introduction, item))| (range, self.d.concat([introduction, item])))
            .collect()
    }

    /// Like [`Parser::items_of_list`] with the comments and directives before each element apart.
    pub fn introduced_items(
        &mut self,
        start: usize,
        end: usize,
        mode: impl Fn(&Self) -> Mode,
    ) -> Vec<(Range<usize>, (Doc, Doc))> {
        let d = self.d;
        let mut items = Vec::new();
        self.within(start, end, |parser| {
            let blocks = parser.blocks;
            while parser.pos < end && !parser.failed {
                let breaks = parser.blocks > blocks;
                let mode = mode(parser);
                let introduction = parser.introduce(parser.pos);
                let first = parser.pos;
                let mut item = if let Some(stop) = parser.macro_entry_end(first, end) {
                    parser.pos = stop;
                    parser.range(first, stop, mode)
                } else {
                    parser.element(mode)
                };
                let range = first..parser.pos;
                if parser.pos < end && matches!(parser.text(parser.pos), "," | ";") {
                    item = d.concat([item, parser.advance()]);
                }
                if breaks {
                    item = d.concat([d.break_parent(), item]);
                }
                items.push((range, (introduction, item)));
            }
            d.empty()
        });
        items
    }

    /// The end of a macro at `start` that stands for entries of a braced list with their commas, if
    /// the next entry starts a line right after it.
    fn macro_entry_end(&self, start: usize, end: usize) -> Option<usize> {
        if self.text(end) != "}" || !names::is_macro_name(self.text(start)) {
            return None;
        }
        let stop = if self.text(start + 1) == "(" {
            self.v.mate(start + 1) + 1
        } else {
            start + 1
        };
        let is_entry = self.v.is_name(stop) || self.text(stop) == "{";
        (stop < end && is_entry && self.v.starts_line(stop)).then_some(stop)
    }

    /// Whether a declaration of a parameter starts at `index`. `is_certain` tells whether the list
    /// can hold nothing but parameters and types.
    // code-gauge-allow functionCognitiveComplexity -- the ordered checks that together decide one ambiguity of the grammar
    fn is_parameter(&self, index: usize, end: usize, is_certain: bool) -> bool {
        let index = self.after_attributes(index);
        let first = self.text(index);
        if names::is_type_keyword(first) || first == "register" {
            // `int(x)` converts a value.
            return is_certain
                || self.text(index + 1) != "("
                || matches!(self.text(index + 2), "*" | "&");
        }
        let mut next = index + usize::from(first == "::");
        if !self.v.is_name(next) {
            return false;
        }
        next += 1;
        while next < end {
            match self.text(next) {
                "::" if self.v.is_word(next + 1) => next += 2,
                "<" if let Some(close) = self.v.template_end(next, end) => next = close + 1,
                _ => break,
            }
        }
        let is_known = is_certain
            || self.text(next - 1) == ">"
            || self.text(index) == "std"
            || self.v.names.is_type(self.text(next - 1));
        match self.text(next) {
            "&" | "&&" if !self.v.cpp => false,
            "*" | "&" | "&&" => {
                while matches!(self.text(next), "*" | "&" | "&&" | "const") {
                    next += 1;
                }
                let is_call = || {
                    self.text(next + 1) == "("
                        && matches!(self.text(self.v.mate(next + 1) + 1), "," | ")")
                };
                next >= end
                    || matches!(self.text(next), "," | "..." | "=")
                    || is_certain && self.text(next) == "(" && self.holds_types(next)
                    // `Object *UNUSED(self)`
                    || is_certain && self.v.is_name(next) && is_call()
                    || self.v.is_name(next) && next + 1 < end && self.v.is_name(next + 1)
                    || is_known
                        && (self.v.is_name(next) || self.text(next) == "(")
                        && (next + 1 >= end || matches!(self.text(next + 1), "," | "=" | "[" | "*"))
            }
            "const" | "..." => true,
            _ => {
                next < end
                    && (self.v.is_name(next)
                        || self.v.is_word(next) && names::is_specifier(self.text(next)))
                    || is_known
                        && self.text(next) == "("
                        && matches!(self.text(next + 1), "*" | "&" | "&&")
            }
        }
    }

    /// Whether the parentheses at `open` hold inline assembly.
    fn is_assembly(&self, open: usize) -> bool {
        let keyword = (0..open).rev().find(|&at| {
            !matches!(
                self.text(at),
                "volatile" | "__volatile__" | "goto" | "inline"
            )
        });
        keyword.is_some_and(|at| names::is_asm(self.text(at)))
    }

    /// The instructions of inline assembly and the lists of its operands, each after its colon. They
    /// have a line each if they do not fit on one.
    fn assembly(&mut self, open: Doc, start: usize, end: usize) -> Doc {
        let d = self.d;
        let is_colon = |parser: &Self, index: usize| matches!(parser.text(index), ":" | "::");
        let mut sections = vec![d.soft_line()];
        let mut index = start;
        while index < end {
            let first = index;
            while index < end && is_colon(self, index) {
                if index > first && !self.v.touches_next(index - 1) {
                    sections.push(d.space());
                }
                sections.push(self.token(index));
                index += 1;
            }
            let mut stop = index;
            while stop < end && !is_colon(self, stop) {
                stop = self.v.mate_or(stop) + 1;
            }
            if stop > index {
                if index > first {
                    sections.push(d.space());
                }
                sections.push(self.range(index, stop, Mode::Expression));
            }
            if stop < end {
                sections.push(d.line());
            }
            index = stop;
        }
        self.pos = end;
        let close = self.advance();
        self.shape = Shape::Other;
        let body = d.indent(d.concat(sections));
        d.group(d.concat([open, body, d.soft_line(), close]))
    }

    /// Whether the parentheses at `open` can hold parameters or a declarator, and not a value.
    fn holds_types(&self, open: usize) -> bool {
        let mut index = open + 1;
        while index < self.v.mate(open) {
            let text = self.text(index);
            let is_operator = !matches!(text, "*" | "&" | "<" | ">") && precedence(text).is_some();
            if is_operator || text == "!" || self.kind(index) == Kind::Number {
                return false;
            }
            index = self.v.skip(index) + 1;
        }
        true
    }

    /// The arguments of a call or the parameters of a function.
    // code-gauge-allow functionCognitiveComplexity -- the ordered choice between the layouts of a list
    // code-gauge-allow functionNcss -- the ordered choice between the layouts of a list
    pub fn arguments(&mut self, mode: Mode) -> Doc {
        let d = self.d;
        let start = self.pos;
        let end = self.v.mate(start);
        let open = self.advance();
        if self.is_assembly(start) {
            return self.assembly(open, start + 1, end);
        }
        let is_outer = mode == Mode::Outer;
        let broken_lists = self.broken_lists;
        let (elements, items): (Vec<_>, Vec<_>) = self
            .items_of_list(start + 1, end, |parser| {
                if parser.is_parameter(parser.pos, end, is_outer) {
                    Mode::Parameter
                } else {
                    Mode::Expression
                }
            })
            .into_iter()
            .unzip();
        self.pos = end;
        let first_brace = self.v.lone_braces.partition_point(|&at| at < start);
        if self
            .v
            .lone_braces
            .get(first_brace)
            .is_some_and(|&at| at < end)
        {
            self.notes
                .kept
                .push(self.v.position(start)..self.v.position(end) + 1);
        }
        let Some(last) = elements.last().map(|element| element.start) else {
            return d.concat([open, self.advance()]);
        };
        let comments = self.closing_comments(end);
        let close = self.advance();
        let hugs =
            self.can_hug(last, end) && self.v.trivia(last).is_empty() && comments == d.empty();
        let is_numbers = items.len() > 4
            && elements.iter().all(|element| {
                self.is_number(element) && (element.end == end || self.text(element.end) == ",")
            });
        let list = if is_numbers {
            let items: Vec<(Doc, Doc)> = items.iter().map(|&item| (d.empty(), item)).collect();
            self.filled(&items, &elements)
        } else {
            d.join(d.line(), items.iter().copied())
        };
        let body = d.indent(d.concat([d.soft_line(), list, comments]));
        let content = [open, body, d.soft_line(), close];
        if !hugs {
            let content = d.concat(content);
            // Groups around a list with a choice of layouts do not see that it takes several lines.
            return if self.broken_lists > broken_lists {
                d.broken_group(content)
            } else {
                d.group(content)
            };
        }
        let (final_item, others) = items.split_last().expect("the list has an item");
        let mut hugged = vec![open];
        for &item in others {
            if d.forces_break(item) {
                return d.group(d.concat(content));
            }
            hugged.extend([item, d.space()]);
        }
        // The parameters of a lambda do not break when only its body can.
        hugged.push(match self.lambda {
            Some((open, head, block)) if open == last => d.concat([d.flat(head), block]),
            _ => *final_item,
        });
        hugged.push(close);
        let hugged = d.concat(hugged);
        if d.forces_break(*final_item) {
            self.broken_lists += usize::from(!self.v.has_statements(self.v.mate(end - 1)));
            return d.conditional_group([hugged, hugged, d.broken_group(d.concat(content))]);
        }
        d.conditional_group([d.concat(content), hugged, d.broken_group(d.concat(content))])
    }

    /// Whether the last argument, which ends at `end`, is a lambda or a braced list.
    fn can_hug(&self, start: usize, end: usize) -> bool {
        if self.text(end - 1) != "}" {
            return false;
        }
        let open = self.v.mate(end - 1);
        match self.text(start) {
            "[" => true,
            "{" => open == start,
            _ if self.v.has_statements(open) => true,
            _ if self.text(open + 1) != "." => false,
            "(" => self.v.mate(start) + 1 == open,
            _ => {
                let mut index = start;
                while self.v.is_word(index) || self.text(index) == "::" {
                    index += 1;
                }
                index == open || self.text(index) == "<" && self.v.skip(index) + 1 == open
            }
        }
    }
}
