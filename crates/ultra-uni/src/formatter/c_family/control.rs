//! Lays out statements that control others.

use super::{
    names,
    parser::{Context, Item, ItemKind, Mode, Parser},
};
use crate::formatter::doc::Doc;

impl Parser<'_, '_> {
    /// Whether the brace opens a requirement: what follows it, or an expression without a semicolon
    /// in it, rules out a block.
    pub fn is_compound_requirement(&self, open: usize) -> bool {
        let close = self.v.mate(open);
        let content = self.text(open + 1);
        match self.text(close + 1) {
            "->" | "noexcept" => true,
            ";" => {
                self.v.cpp
                    && close > open + 1
                    && !self.v.has_statements(open)
                    && self.text(close - 1) != "}"
                    && !names::starts_statement(content)
                    && !self.v.names.is_macro(content)
            }
            _ => false,
        }
    }

    /// A requirement such as `{ a.size() } noexcept -> std::integral;`.
    pub fn compound_requirement(&mut self, open: usize, end: usize) -> Item {
        let d = self.d;
        let close = self.v.mate(open);
        let before = self.token(open);
        let content = self.range(open + 1, close, Mode::Expression);
        let mut parts = vec![before, d.space(), content, d.space(), self.token(close)];
        let mut next = close + 1;
        if self.text(next) == "noexcept" {
            parts.extend([d.space(), self.token(next)]);
            next += 1;
        }
        if self.text(next) == "->" {
            parts.extend([d.space(), self.token(next), d.space()]);
            next += 1;
        }
        let rest = self.simple(next, end, Context::Function);
        parts.push(rest.doc);
        Item {
            doc: d.concat(parts),
            next: rest.next,
            kind: ItemKind::Other,
        }
    }

    /// The statement that a header controls, with the space or line break before it.
    pub fn body_of(&mut self, index: usize, end: usize) -> (Doc, usize) {
        let d = self.d;
        if index >= end {
            return (d.empty(), index);
        }
        let open = self.after_attributes(index);
        if open < end && self.text(open) == "{" {
            let mut parts = vec![d.space()];
            if open > index {
                // Attributes such as `[[likely]]`.
                parts.extend([self.range(index, open, Mode::Expression), d.space()]);
            }
            parts.push(self.block(open));
            return (d.concat(parts), self.v.mate(open) + 1);
        }
        let item = self.item(index, end, Context::Function);
        let body = d.indent(d.concat([d.hard_line(), item.doc]));
        (body, item.next)
    }

    /// The parentheses after a keyword, with a space before them.
    // code-gauge-allow functionCognitiveComplexity -- one branch per part of a header
    // code-gauge-allow functionNcss -- one branch per part of a header
    fn header(&mut self, open: usize) -> Doc {
        let d = self.d;
        if self.text(open) != "(" {
            return d.empty();
        }
        let close = self.v.mate(open);
        let before = self.token(open);
        if close == open + 1 {
            let after = self.token(close);
            return d.concat([d.space(), before, after]);
        }
        let mut parts = Vec::new();
        let mut start = open + 1;
        while start <= close {
            let mut stop = start;
            while stop < close && self.text(stop) != ";" {
                stop = if matches!(self.text(stop), "(" | "[" | "{") {
                    self.v.mate(stop) + 1
                } else {
                    stop + 1
                };
            }
            if stop > start {
                let mode = if self.is_declaration(start, stop, true) {
                    Mode::Local
                } else {
                    Mode::Expression
                };
                parts.push(self.bare_range(start, stop, mode));
            }
            if stop == close {
                break;
            }
            parts.push(self.token(stop));
            if stop + 1 < close && self.text(stop + 1) != ";" {
                parts.push(d.line());
            }
            start = stop + 1;
        }
        let after = self.token(close);
        let body = d.indent(d.concat([d.soft_line(), d.concat(parts)]));
        d.concat([
            d.space(),
            d.group(d.concat([before, body, d.soft_line(), after])),
        ])
    }

    /// The keyword at `index` with its parentheses, and the token after them.
    fn head(&mut self, index: usize) -> (Doc, usize) {
        let d = self.d;
        let mut parts = vec![self.token(index)];
        let mut next = index + 1;
        while self.v.is_word(next) && self.text(next) != "return" && self.text(next + 1) != ";" {
            // `constexpr`, `consteval`, or a macro.
            parts.push(d.space());
            parts.push(self.token(next));
            next += 1;
        }
        if self.text(next) == "!" {
            parts.push(d.space());
            parts.push(self.token(next));
            next += 1;
            if self.v.is_word(next) {
                parts.push(self.token(next));
                next += 1;
            }
        }
        if self.text(next) == "(" {
            parts.push(self.header(next));
            next = self.v.mate(next) + 1;
        }
        (d.concat(parts), next)
    }

    pub fn controlled(&mut self, index: usize, end: usize) -> Item {
        let is_switch = self.text(index) == "switch";
        let (head, next) = self.head(index);
        let (body, next) = if is_switch && self.text(next) == "{" && next < end {
            let block = self.block_in(next, Context::Switch);
            let body = self.d.concat([self.d.space(), block]);
            (body, self.v.mate(next) + 1)
        } else {
            self.body_of(next, end)
        };
        Item {
            doc: self.d.concat([head, body]),
            next,
            kind: ItemKind::Other,
        }
    }

    pub fn conditional(&mut self, index: usize, end: usize) -> Item {
        let d = self.d;
        let mut parts = Vec::new();
        let mut next = index;
        loop {
            let (head, start) = self.head(next);
            let (body, after) = self.body_of(start, end);
            parts.extend([head, body]);
            let mut has_block = self.starts_block(start);
            next = after;
            loop {
                if next >= end || self.text(next) != "else" {
                    return Item {
                        doc: d.concat(parts),
                        next,
                        kind: ItemKind::Other,
                    };
                }
                parts.push(if has_block { d.space() } else { d.hard_line() });
                parts.push(self.token(next));
                next += 1;
                if self.text(next) == "if" && next < end && !self.has_line_before(next) {
                    parts.push(d.space());
                    break;
                }
                has_block = self.starts_block(next);
                let (body, after) = self.body_of(next, end);
                parts.push(body);
                next = after;
            }
        }
    }

    fn starts_block(&self, index: usize) -> bool {
        self.text(self.after_attributes(index)) == "{"
    }

    /// Whether a comment line or a directive is before the token.
    fn has_line_before(&self, index: usize) -> bool {
        !self.leading_range(index).is_empty()
    }

    pub fn do_while(&mut self, index: usize, end: usize) -> Item {
        let d = self.d;
        let keyword = self.token(index);
        let has_block = self.starts_block(index + 1);
        let (body, mut next) = self.body_of(index + 1, end);
        let mut parts = vec![keyword, body];
        if next < end && self.text(next) == "while" {
            parts.push(if has_block { d.space() } else { d.hard_line() });
            let (head, after) = self.head(next);
            parts.push(head);
            next = after;
            if next < end && self.text(next) == ";" {
                parts.push(self.token(next));
                next += 1;
            }
        }
        Item {
            doc: d.concat(parts),
            next,
            kind: ItemKind::Other,
        }
    }

    /// `try` or `catch` with its block and the handlers after it.
    pub fn guarded(&mut self, index: usize, end: usize) -> Item {
        let d = self.d;
        let mut parts = Vec::new();
        let mut next = index;
        loop {
            parts.push(self.token(next));
            next += 1;
            if self.text(next) == "(" {
                let close = self.v.mate(next);
                let open = self.token(next);
                let content = if close > next + 1 {
                    self.range(next + 1, close, Mode::Parameter)
                } else {
                    d.empty()
                };
                let after = self.token(close);
                parts.extend([d.space(), open, content, after]);
                next = close + 1;
            }
            let has_block = self.starts_block(next);
            let (body, after) = self.body_of(next, end);
            parts.push(body);
            next = after;
            if next >= end
                || !matches!(self.text(next), "catch" | "__except" | "__finally")
                || !has_block
            {
                break;
            }
            parts.push(d.space());
        }
        Item {
            doc: d.concat(parts),
            next,
            kind: ItemKind::Other,
        }
    }

    pub fn case(&mut self, index: usize, end: usize) -> Item {
        let d = self.d;
        let colon = self.case_colon(index, end);
        let mut parts = vec![self.range(index, colon, Mode::Expression)];
        let mut next = colon;
        if colon < end && self.text(colon) == ":" {
            parts.push(self.token(colon));
            next += 1;
        }
        if next < end && self.starts_block(next) && self.leading_range(next).is_empty() {
            let (block, after) = self.body_of(next, end);
            parts.push(block);
            next = after;
            if next < end && self.ends_case(next) && self.v.trivia(next).is_empty() {
                let jump = self.item(next, end, Context::Function);
                parts.extend([d.space(), jump.doc]);
                next = jump.next;
            }
        }
        Item {
            doc: d.concat(parts),
            next,
            kind: ItemKind::Case,
        }
    }

    /// Whether a jump or an attribute such as `[[fallthrough]];` is at `index`.
    fn ends_case(&self, index: usize) -> bool {
        let after = self.after_attributes(index);
        matches!(
            self.text(index),
            "break" | "continue" | "return" | "goto" | "co_return" | "throw"
        ) || after > index && self.text(after) == ";"
    }

    /// The colon after the value of a `case` at `index`.
    fn case_colon(&self, index: usize, end: usize) -> usize {
        let mut colon = index;
        let mut ternaries = 0;
        while colon < end {
            match self.text(colon) {
                ":" if ternaries == 0 => break,
                ":" => ternaries -= 1,
                "?" => ternaries += 1,
                ";" | "{" => break,
                _ => {}
            }
            colon = if matches!(self.text(colon), "(" | "[") {
                self.v.mate(colon) + 1
            } else {
                colon + 1
            };
        }
        colon
    }
}
