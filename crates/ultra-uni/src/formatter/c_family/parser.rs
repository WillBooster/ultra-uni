//! Lays out statements and declarations. `expressions.rs` lays out what is in them.
// code-gauge-allow-file fileNcss -- one parser for statements, whose methods call each other recursively

use super::{expressions::Shape, lexer::Kind, names, view::View};
use crate::formatter::doc::{Doc, Docs};

/// What a range of tokens is, where the tokens alone leave a choice.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Expression,
    /// A declaration in a function, whose parentheses hold arguments more often than parameters.
    Local,
    /// A declaration outside functions, whose parentheses hold parameters.
    Outer,
    /// A parameter or a type.
    Parameter,
}

/// What the statements of a block are part of.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Context {
    /// A file, a namespace, or a linkage block.
    File,
    Class,
    Function,
    Switch,
}

impl Context {
    /// Whether a macro can be a loop or a condition. One outside functions defines something.
    fn has_control(self) -> bool {
        matches!(self, Self::Function | Self::Switch)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ItemKind {
    Other,
    /// A function or class whose body takes several lines.
    Definition,
    Access,
    Case,
    /// Ends in a brace, after which a stray semicolon can follow.
    Block,
}

struct Item {
    doc: Doc,
    next: usize,
    kind: ItemKind,
}

/// The form of a statement that starts with neither a keyword nor a brace.
enum Form {
    /// Ends before `end`, where a semicolon can be.
    Simple {
        end: usize,
    },
    /// Has a body in the braces at `body`.
    Function {
        body: usize,
        initializers: Option<usize>,
    },
    Class {
        body: usize,
    },
    Enum {
        body: usize,
    },
    /// A C function whose parameters are declared after `end`.
    OldFunction {
        end: usize,
        body: usize,
    },
}

/// Formatting deeper statements than this could exhaust the stack.
pub const MAX_DEPTH: usize = 150;

/// What a statement needs beyond its document.
#[derive(Default)]
pub struct Notes {
    /// The tokens that are one level left of the code around them, as positions in `View::seen`.
    pub outdented: Vec<usize>,
    /// The tokens that a blank line has to precede.
    pub separated: Vec<usize>,
    /// The ranges of tokens that stay as written.
    pub kept: Vec<std::ops::Range<usize>>,
}

pub struct Parser<'d, 'a> {
    pub v: &'d View<'a>,
    pub d: &'d Docs<'a>,
    pub pos: usize,
    pub end: usize,
    pub in_ternary: bool,
    pub bare: bool,
    pub shape: Shape,
    /// The last lambda, as what is before its body, and its body.
    pub lambda: Option<(usize, Doc, Doc)>,
    pub failed: bool,
    entered: Entered,
    pub notes: Notes,
    /// How many blocks of several lines are printed. A document hides such lines in a choice of
    /// layouts, so the code around it counts them.
    pub blocks: usize,
    pub depth: usize,
    /// The token whose comments are already printed.
    introduced: usize,
}

impl<'d, 'a> Parser<'d, 'a> {
    pub fn new(v: &'d View<'a>, d: &'d Docs<'a>) -> Self {
        Self {
            v,
            d,
            pos: 0,
            end: 0,
            in_ternary: false,
            bare: false,
            shape: Shape::Other,
            lambda: None,
            entered: Entered::No,
            failed: false,
            notes: Notes::default(),
            blocks: 0,
            depth: 0,
            introduced: usize::MAX,
        }
    }

    pub fn text(&self, index: usize) -> &'a str {
        self.v.text(index)
    }

    pub fn kind(&self, index: usize) -> Kind {
        self.v.kind(index)
    }

    /// Prints the current token and moves on.
    pub fn advance(&mut self) -> Doc {
        self.pos += 1;
        self.token(self.pos - 1)
    }

    /// A token with the comments before it, and those that end its line.
    pub fn token(&mut self, index: usize) -> Doc {
        let d = self.d;
        if index >= self.v.len() {
            // The code ends before what the last tokens need.
            self.failed = true;
            return d.empty();
        }
        let text = d.text(self.v.written(index));
        let has_trivia_before = !self.v.trivia(index).is_empty();
        let trailing = self.trailing(index);
        if !has_trivia_before && trailing.is_empty() {
            return text;
        }
        let mut parts = Vec::new();
        if has_trivia_before && self.introduced != index {
            if self.follows_line_comment(index) {
                parts.push(d.break_parent());
            }
            parts.push(self.leading(index));
        }
        if self.follows_line_comment(index) {
            parts.push(d.line_suffix_boundary());
        }
        parts.push(text);
        let is_inline = self.v.precedes_closer(index + 1);
        for position in trailing {
            let comment = d.literal(self.v.seen_token(position).text(self.v.source));
            if is_inline {
                parts.extend([d.space(), comment]);
                continue;
            }
            parts.push(d.line_suffix(d.concat([d.space(), comment])));
        }
        d.concat(parts)
    }

    /// The comments after a token on its line, if no code follows them there.
    pub fn trailing(&self, index: usize) -> std::ops::Range<usize> {
        let start = self.v.trivia(index + 1).start;
        start..self.v.trailing_end(index + 1)
    }

    /// The comments and directives before a token that the token before it does not take.
    pub fn leading_range(&self, index: usize) -> std::ops::Range<usize> {
        self.v.trailing_end(index)..self.v.position(index)
    }

    /// The comments and directives before a token inside a statement.
    fn leading(&mut self, index: usize) -> Doc {
        let d = self.d;
        let mut parts = Vec::new();
        let mut at_line_start = false;
        for position in self.leading_range(index) {
            let token = self.v.seen_token(position);
            let is_inline = self.is_inline(position, index);
            if !at_line_start && !is_inline {
                parts.push(d.hard_line());
                if token.newlines > 1 {
                    parts.push(d.hard_line());
                }
            }
            let text = token.text(self.v.source);
            parts.push(d.literal(text));
            at_line_start = !is_inline;
            if at_line_start {
                parts.push(d.hard_line());
            } else if !text.ends_with("=*/") && !matches!(self.text(index), ")" | "]" | "}") {
                parts.push(d.space());
            }
        }
        d.concat(parts)
    }

    /// Whether the comment at `position` is followed by code, which starts at `index`, on its line.
    fn is_inline(&self, position: usize, index: usize) -> bool {
        let next = if position + 1 < self.v.position(index) {
            self.v.seen_token(position + 1)
        } else if index < self.v.len() {
            self.v.token(index)
        } else {
            return false;
        };
        self.v.seen_token(position).kind == Kind::BlockComment
            && next.newlines == 0
            && (next.is_code() || next.is_comment())
    }

    /// Whether a comment ends the line before the token, which has to start a new one.
    fn follows_line_comment(&self, index: usize) -> bool {
        index > 0 && !self.trailing(index - 1).is_empty() && !self.v.precedes_closer(index)
    }

    /// The comments and directives before a list element, which are then printed.
    pub fn introduce(&mut self, index: usize) -> Doc {
        let introduction = if self.leading_range(index).is_empty() {
            self.d.empty()
        } else {
            self.introduction(index, index >= self.v.len())
        };
        self.introduced = index;
        if self.follows_line_comment(index) {
            return self.d.concat([self.d.break_parent(), introduction]);
        }
        introduction
    }

    /// The comments and directives before a statement, each with the line break after it. `end`
    /// tells whether no statement follows.
    fn introduction(&mut self, index: usize, end: bool) -> Doc {
        let d = self.d;
        let mut parts = Vec::new();
        let range = self.leading_range(index);
        for position in range.clone() {
            let token = self.v.seen_token(position);
            parts.push(d.literal(token.text(self.v.source)));
            let is_last = position + 1 == range.end;
            if is_last && end {
                break;
            }
            let next = if is_last {
                self.v.token(index)
            } else {
                self.v.seen_token(position + 1)
            };
            if self.is_inline(position, index) {
                if !token.text(self.v.source).ends_with("=*/") {
                    parts.push(d.space());
                }
                continue;
            }
            parts.push(d.hard_line());
            if next.newlines > 1 {
                parts.push(d.hard_line());
            }
        }
        d.concat(parts)
    }

    /// The statement at `index` or, at the end, the comments before it. The document starts with
    /// the line breaks that separate it from the previous one.
    // code-gauge-allow functionCognitiveComplexity -- one branch per kind of token that can end or continue a statement
    // code-gauge-allow functionNcss -- one branch per kind of token that can end or continue a statement
    fn step(
        &mut self,
        index: usize,
        end: usize,
        context: Context,
        previous: Option<ItemKind>,
        keeps_edges: bool,
    ) -> Option<Item> {
        let d = self.d;
        let introduction = self.leading_range(index);
        if index >= end && introduction.is_empty() {
            return None;
        }
        let first_seen = if introduction.is_empty() {
            self.v.position(index)
        } else {
            introduction.start
        };
        let first = self.v.seen_token(first_seen);
        let intro = self.introduction(index, index >= end);
        let is_ignored = introduction
            .clone()
            .any(|position| is_ignore_comment(self.v.seen_token(position).text(self.v.source)));
        let item = if index >= end {
            Item {
                doc: d.empty(),
                next: index,
                kind: ItemKind::Other,
            }
        } else {
            self.introduced = index;
            if is_ignored {
                self.entered = Entered::No;
            }
            let item = self.item(index, end, context);
            if is_ignored {
                let last = self.v.position(item.next - 1);
                self.notes.kept.push(self.v.position(index)..last + 1);
            }
            item
        };
        let mut parts = Vec::new();
        let stays_on_line = previous.is_some()
            && self.text(index) == ";"
            && self.text(index - 1) == "}"
            && index < end
            && introduction.is_empty();
        if let Some(previous) = previous {
            let is_access = item.kind == ItemKind::Access;
            let separates =
                is_access || previous == ItemKind::Definition && item.kind == ItemKind::Definition;
            let has_directive = introduction
                .clone()
                .any(|position| !self.v.seen_token(position).is_comment());
            let separates = separates && !has_directive;
            let blank = separates || first.newlines > 1 && previous != ItemKind::Access;
            if stays_on_line {
            } else {
                parts.push(d.hard_line());
                if blank {
                    parts.push(d.hard_line());
                }
                if separates && first.newlines < 2 {
                    self.notes.separated.push(first_seen);
                }
            }
        } else if keeps_edges && first.newlines > 1 {
            parts.push(d.hard_line());
        }
        parts.push(intro);
        parts.push(item.doc);
        let doc = d.concat(parts);
        Some(Item { doc, ..item })
    }

    /// The statements in `start..end` and the comments before `end`, with line breaks between.
    fn statements(&mut self, start: usize, end: usize, context: Context, keeps_edges: bool) -> Doc {
        let d = self.d;
        let mut parts = Vec::new();
        let mut index = start;
        let mut previous = None;
        let mut in_case = false;
        while let Some(item) = self.step(index, end, context, previous, keeps_edges) {
            let is_label = item.kind == ItemKind::Case;
            in_case |= is_label;
            parts.push(if context == Context::Switch && in_case && !is_label {
                d.indent(item.doc)
            } else {
                item.doc
            });
            if item.next == index {
                break;
            }
            index = item.next;
            previous = Some(item.kind);
        }
        if keeps_edges && end < self.v.len() && self.v.token(end).newlines > 1 {
            parts.push(d.hard_line());
        }
        self.introduced = end;
        d.concat(parts)
    }

    /// One statement of a file, or of a namespace that ends at `end`, for a caller that prints them
    /// one by one. `after` is the state after the statement before it. Returns `None` at the end.
    pub fn top(&mut self, index: usize, end: usize, after: Option<TopState>) -> Option<Top> {
        let d = self.d;
        let is_nested = end < self.v.len();
        let is_first = after.is_none();
        self.entered = Entered::Asked(index);
        let item = self.step(
            index,
            end,
            Context::File,
            after.map(|state| state.0),
            is_nested,
        );
        let closes = is_nested && item.as_ref().is_none_or(|item| item.next == index);
        if item.is_none() && !closes {
            return None;
        }
        let mut parts = Vec::new();
        if is_nested && is_first {
            parts.push(d.hard_line());
        }
        let mut top = Top {
            doc: d.empty(),
            next: end,
            state: TopState(ItemKind::Other),
            entered: None,
        };
        if let Some(item) = item {
            parts.push(item.doc);
            (top.next, top.state) = (item.next, TopState(item.kind));
        }
        if closes {
            self.introduced = end;
            if self.v.token(end).newlines > 1 {
                parts.push(d.hard_line());
            }
            parts.extend([d.hard_line(), self.token(end)]);
            (top.next, top.state) = (end + 1, TopState(ItemKind::Block));
        }
        if let Entered::At(open) = self.entered {
            top.entered = Some(open);
        }
        top.doc = d.concat(parts);
        Some(top)
    }

    /// The statements of a macro body.
    pub fn body(&mut self) -> Doc {
        self.statements(0, self.v.len(), Context::Function, false)
    }

    /// Whether the body of a macro is a braced list, such as `{ #id, size },`, and not a block.
    pub fn is_value(&self) -> bool {
        if self.text(0) != "{" {
            return false;
        }
        let after = self.v.mate(0) + 1;
        let is_whole =
            after == self.v.len() || self.text(after) == "," && after + 1 == self.v.len();
        is_whole
            && after > 2
            && !(0..after)
                .any(|index| self.text(index) == ";" || names::starts_statement(self.text(index)))
    }

    /// Braces with statements, at `open`.
    pub fn block(&mut self, open: usize) -> Doc {
        self.block_in(open, Context::Function)
    }

    fn block_in(&mut self, open: usize, context: Context) -> Doc {
        let d = self.d;
        let close = self.v.mate(open);
        let before = self.token(open);
        if close == open + 1 && self.leading_range(close).is_empty() {
            let after = self.token(close);
            return d.concat([before, after]);
        }
        self.blocks += 1;
        let is_namespace = context == Context::File;
        let statements =
            self.nested(|parser| parser.statements(open + 1, close, context, is_namespace));
        let after = self.token(close);
        let body = d.concat([d.hard_line(), statements]);
        let body = if is_namespace { body } else { d.indent(body) };
        d.concat([before, body, d.hard_line(), after])
    }

    /// A block that stays on one line if it has at most one simple statement.
    pub fn short_block(&mut self, open: usize) -> Doc {
        let d = self.d;
        let close = self.v.mate(open);
        if !self.is_short(open) {
            return self.block(open);
        }
        let before = self.token(open);
        let statement = self.nested(|parser| parser.item(open + 1, close, Context::Function));
        let after = self.token(close);
        let body = d.indent(d.concat([d.line(), statement.doc]));
        d.group(d.concat([before, body, d.line(), after]))
    }

    /// Parses statements inside an expression, which goes on after them.
    fn nested<T>(&mut self, parse: impl FnOnce(&mut Self) -> T) -> T {
        let saved = (self.pos, self.end, self.in_ternary, self.bare);
        (self.in_ternary, self.bare) = (false, false);
        let parsed = parse(self);
        (self.pos, self.end, self.in_ternary, self.bare) = saved;
        parsed
    }

    // code-gauge-allow functionCognitiveComplexity -- the ordered conditions for one decision
    fn is_short(&self, open: usize) -> bool {
        let close = self.v.mate(open);
        let is_label = self.text(open + 2) == ":";
        if close == open + 1 || self.text(open + 1) == ";" || is_label {
            return false;
        }
        if (open + 1..close + 1).any(|index| !self.v.trivia(index).is_empty()) {
            return false;
        }
        let first = self.text(open + 1);
        if self.is_control(open + 1) && !matches!(first, "return" | "co_return")
            || matches!(first, "{" | "try" | "struct" | "class" | "union" | "enum")
        {
            return false;
        }
        let mut index = open + 1;
        while index < close {
            if self.text(index) == ";" {
                return index + 1 == close;
            }
            if self.text(index) == "{" && self.v.has_statements(index) {
                return false;
            }
            if index > open + 1 && self.ends_macro(open + 1, index, Context::Function) {
                return false;
            }
            index = if matches!(self.text(index), "(" | "[") {
                index + 1
            } else {
                self.v.skip(index) + 1
            };
        }
        true
    }

    fn is_control(&self, index: usize) -> bool {
        names::starts_statement(self.text(index)) || self.v.names.is_control(self.text(index))
    }

    fn item(&mut self, index: usize, end: usize, context: Context) -> Item {
        self.depth += 1;
        let item = if self.depth > MAX_DEPTH {
            self.failed = true;
            Item {
                doc: self.d.empty(),
                next: end,
                kind: ItemKind::Other,
            }
        } else {
            self.item_unchecked(index, end, context)
        };
        self.depth -= 1;
        debug_assert!(item.next > index);
        item
    }

    // code-gauge-allow functionNcss -- one arm per kind of statement
    fn item_unchecked(&mut self, index: usize, end: usize, context: Context) -> Item {
        let d = self.d;
        let next = self.text(index + 1);
        if let Some(stop) = self.v.asm_end(index) {
            return self.foreign(index, stop.min(end));
        }
        let after = self.after_attributes(index);
        if after > index && after < end && names::starts_statement(self.text(after)) {
            return self.attributed(index, after, end, context);
        }
        match self.text(index) {
            ";" => Item {
                doc: self.token(index),
                next: index + 1,
                kind: ItemKind::Other,
            },
            "{" if matches!(self.text(self.v.mate(index) + 1), "->" | "noexcept") => {
                self.compound_requirement(index, end)
            }
            "{" => Item {
                doc: self.block(index),
                next: self.v.mate(index) + 1,
                kind: ItemKind::Block,
            },
            "if" => self.conditional(index, end),
            "for" | "while" | "switch" => self.controlled(index, end),
            "do" => self.do_while(index, end),
            "else" => {
                let keyword = self.token(index);
                let (body, next) = self.body_of(index + 1, end);
                Item {
                    doc: d.concat([keyword, body]),
                    next,
                    kind: ItemKind::Other,
                }
            }
            "try" | "__try" | "__finally" if next == "{" => self.guarded(index, end),
            "catch" | "__except" if next == "(" => self.guarded(index, end),
            "case" => self.case(index, end),
            "default" if next == ":" => self.case(index, end),
            "namespace" => self.namespace(index, end),
            "inline" if next == "namespace" => self.namespace(index, end),
            "@" if matches!(next, "interface" | "implementation" | "protocol") => {
                self.foreign(index, self.objective_c_end(index, end))
            }
            "extern" if self.kind(index + 1) == Kind::Text && self.text(index + 2) == "{" => {
                self.namespace(index, end)
            }
            "template" if next == "<" => self.template(index, end, context),
            _ if self.is_access(index, end, context) => {
                self.notes.outdented.push(self.v.position(index));
                let mut parts = vec![self.token(index)];
                let mut next = index + 1;
                if self.text(next) != ":" {
                    parts.push(d.space());
                    parts.push(self.token(next));
                    next += 1;
                }
                parts.push(self.token(next));
                Item {
                    doc: d.concat(parts),
                    next: next + 1,
                    kind: ItemKind::Access,
                }
            }
            _ if context != Context::Class
                && context != Context::File
                && self.v.is_word(index)
                && next == ":"
                && !names::is_type_keyword(self.text(index)) =>
            {
                self.notes.outdented.push(self.v.position(index));
                let name = self.token(index);
                let colon = self.token(index + 1);
                Item {
                    doc: d.concat([name, colon]),
                    next: index + 2,
                    kind: ItemKind::Other,
                }
            }
            _ => self.declaration(index, end, context),
        }
    }

    /// A statement at `start` with the attributes at `index` before it.
    fn attributed(&mut self, index: usize, start: usize, end: usize, context: Context) -> Item {
        let d = self.d;
        let attributes = self.range(index, start, Mode::Expression);
        let item = self.item(start, end, context);
        Item {
            doc: d.concat([attributes, d.space(), item.doc]),
            ..item
        }
    }

    /// The end of a class of Objective-C, which starts at `index`.
    fn objective_c_end(&self, index: usize, end: usize) -> usize {
        (index..end)
            .find(|&at| {
                self.text(at) == "@" && self.text(at + 1) == "end"
                    || self.text(at) == ";" && self.text(index + 1) == "protocol" && at < index + 4
            })
            .map_or(end, |at| at + 1 + usize::from(self.text(at) == "@"))
    }

    /// Code in another language, which stays as written.
    fn foreign(&mut self, index: usize, stop: usize) -> Item {
        let d = self.d;
        let tokens: Vec<Doc> = (index..stop).map(|at| self.token(at)).collect();
        self.notes
            .kept
            .push(self.v.position(index)..self.v.position(stop - 1) + 1);
        Item {
            doc: d.join(d.space(), tokens),
            next: stop,
            kind: ItemKind::Block,
        }
    }

    fn is_access(&self, index: usize, end: usize, context: Context) -> bool {
        if context != Context::Class || index + 1 >= end || !self.v.is_word(index) {
            return false;
        }
        let is_keyword = matches!(
            self.text(index),
            "public" | "private" | "protected" | "signals" | "slots" | "Q_SIGNALS"
        );
        self.text(index + 1) == ":"
            && !names::is_type_keyword(self.text(index))
            && (is_keyword || names::is_macro_name(self.text(index)))
            || is_keyword && self.v.is_word(index + 1) && self.text(index + 2) == ":"
    }

    /// The end of attributes such as `[[likely]]` at `index`.
    pub fn after_attributes(&self, mut index: usize) -> usize {
        while self.text(index) == "[" && self.text(index + 1) == "[" {
            index = self.v.mate(index) + 1;
        }
        index
    }

    /// A requirement such as `{ a.size() } noexcept -> std::integral;`.
    fn compound_requirement(&mut self, open: usize, end: usize) -> Item {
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
    fn body_of(&mut self, index: usize, end: usize) -> (Doc, usize) {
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

    fn controlled(&mut self, index: usize, end: usize) -> Item {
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

    fn conditional(&mut self, index: usize, end: usize) -> Item {
        let d = self.d;
        let mut parts = Vec::new();
        let mut next = index;
        loop {
            let (head, start) = self.head(next);
            let (body, after) = self.body_of(start, end);
            parts.extend([head, body]);
            let mut has_block = self.text(start) == "{";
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
                has_block = self.text(next) == "{";
                let (body, after) = self.body_of(next, end);
                parts.push(body);
                next = after;
            }
        }
    }

    /// Whether a comment line or a directive is before the token.
    fn has_line_before(&self, index: usize) -> bool {
        !self.leading_range(index).is_empty()
    }

    fn do_while(&mut self, index: usize, end: usize) -> Item {
        let d = self.d;
        let keyword = self.token(index);
        let has_block = self.text(index + 1) == "{";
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
    fn guarded(&mut self, index: usize, end: usize) -> Item {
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
            let has_block = self.text(next) == "{";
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

    fn case(&mut self, index: usize, end: usize) -> Item {
        let d = self.d;
        let colon = self.case_colon(index, end);
        let mut parts = vec![self.range(index, colon, Mode::Expression)];
        let mut next = colon;
        if colon < end && self.text(colon) == ":" {
            parts.push(self.token(colon));
            next += 1;
        }
        if next < end && self.text(next) == "{" && self.leading_range(next).is_empty() {
            let block = self.block(next);
            parts.extend([d.space(), block]);
            next = self.v.mate(next) + 1;
            let is_jump = matches!(self.text(next), "break" | "continue" | "return" | "goto");
            if next < end && is_jump && self.v.trivia(next).is_empty() {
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

    fn namespace(&mut self, index: usize, end: usize) -> Item {
        let mut open = index;
        while open < end && !matches!(self.text(open), "{" | ";" | "=") {
            open = self.v.skip(open) + 1;
        }
        if open >= end || self.text(open) != "{" {
            return self.simple(index, end, Context::File);
        }
        let head = self.range(index, open, Mode::Outer);
        let close = self.v.mate(open);
        let is_empty = close == open + 1 && self.leading_range(close).is_empty();
        if self.entered == Entered::Asked(index) && !is_empty {
            self.entered = Entered::At(open);
            let brace = self.token(open);
            return Item {
                doc: self.d.concat([head, self.d.space(), brace]),
                next: open + 1,
                kind: ItemKind::Block,
            };
        }
        let block = self.block_in(open, Context::File);
        Item {
            doc: self.d.concat([head, self.d.space(), block]),
            next: self.v.mate(open) + 1,
            kind: ItemKind::Block,
        }
    }

    /// The parameters of a template have a line of their own, so that what it declares starts one.
    fn template(&mut self, index: usize, end: usize, context: Context) -> Item {
        let d = self.d;
        let Some(close) = self.v.template_end(index + 1, end) else {
            return self.declaration(index, end, context);
        };
        let mut parts = vec![self.range(index, close + 1, Mode::Parameter), d.hard_line()];
        let mut next = close + 1;
        if self.text(next) == "requires" {
            let stop = self.requirement_end(next, end);
            parts.push(self.range(next, stop, Mode::Expression));
            parts.push(d.hard_line());
            next = stop;
        }
        if next >= end {
            parts.pop();
            return Item {
                doc: d.concat(parts),
                next,
                kind: ItemKind::Other,
            };
        }
        let item = self.item(next, end, context);
        parts.push(item.doc);
        Item {
            doc: d.concat(parts),
            ..item
        }
    }

    /// The end of a `requires` clause: primary expressions joined by `&&` and `||`.
    // code-gauge-allow functionCognitiveComplexity -- one scan over the operands of a constraint
    fn requirement_end(&self, index: usize, end: usize) -> usize {
        let mut next = index + 1;
        while next < end {
            match self.text(next) {
                "(" => next = self.v.mate(next) + 1,
                "requires" => {
                    next += 1;
                    if self.text(next) == "(" {
                        next = self.v.mate(next) + 1;
                    }
                    if self.text(next) == "{" {
                        next = self.v.mate(next) + 1;
                    }
                }
                _ => {
                    while next < end {
                        next = self.v.skip(next) + 1;
                        match self.text(next) {
                            "::" => next += 1,
                            "<" if self.v.skip(next) > next => {}
                            "(" => {}
                            _ => break,
                        }
                    }
                }
            }
            if !matches!(self.text(next), "&&" | "||" | "and" | "or") {
                return next.min(end);
            }
            next += 1;
        }
        end
    }

    /// Whether the statement in `start..end` declares something. `is_condition` tells whether it
    /// is in the parentheses of a loop or condition, where an expression is as likely.
    // code-gauge-allow functionNcss -- the ordered checks that together decide one ambiguity of the grammar
    fn is_declaration(&self, start: usize, end: usize, is_condition: bool) -> bool {
        if names::is_specifier(self.text(start)) && self.text(start + 1) != "(" {
            return true;
        }
        let mut next = start;
        if self.text(next) == "::" {
            next += 1;
        }
        if !self.v.is_name(next) {
            return matches!(self.text(next), "decltype" | "alignas" | "[")
                && self.text(next + 1) != "&"
                && self.text(next) != "[";
        }
        next += 1;
        while next < end {
            match self.text(next) {
                "::" if self.v.is_word(next + 1) => next += 2,
                "<" if self.v.template_end(next, end).is_some() => {
                    next = self.v.skip_before(next, end) + 1
                }
                _ => break,
            }
        }
        if next >= end {
            return false;
        }
        if self.v.is_word(next) {
            return !(self.v.cpp && names::operator_word(self.text(next)).is_some());
        }
        match self.text(next) {
            "*" | "&" | "&&" => self.is_pointer_declaration(next, end, is_condition),
            "(" => {
                self.text(next + 1) == "*" && {
                    let close = self.v.mate(next);
                    matches!(self.text(close + 1), "(" | "[") && self.v.is_name(next + 2)
                }
            }
            _ => false,
        }
    }

    /// Whether the `*` or `&` at `star`, after what can be a type, declares a name.
    fn is_pointer_declaration(&self, star: usize, end: usize, is_condition: bool) -> bool {
        let is_known = self.v.names.is_type(self.text(star - 1));
        let is_double = self.text(star) == "&&";
        let mut next = star;
        while matches!(self.text(next), "*" | "&" | "&&" | "const" | "restrict") {
            next += 1;
        }
        if self.v.is_name(next) && self.v.is_name(next + 1) {
            return true;
        }
        if self.text(next) == "(" && !is_condition {
            return self.text(next + 1) == "*";
        }
        if !self.v.is_name(next) {
            return self.text(next) == "operator";
        }
        let mut after = next + 1;
        while self.text(after) == "::" {
            after += 2;
        }
        match self.text(after) {
            "=" | ":" => true,
            "(" => is_known || !is_double && !is_condition,
            "[" | "," | ";" | "{" => !is_double || is_known,
            _ => after >= end && (is_known || !is_double && !is_condition),
        }
    }

    fn mode(&self, start: usize, end: usize, context: Context) -> Mode {
        match context {
            Context::File | Context::Class => Mode::Outer,
            _ if self.is_declaration(start, end, false) => Mode::Local,
            _ => Mode::Expression,
        }
    }

    fn simple(&mut self, index: usize, end: usize, context: Context) -> Item {
        let mut stop = index;
        while stop < end && self.text(stop) != ";" {
            stop = self.v.skip(stop) + 1;
        }
        self.simple_until(index, stop.min(end), end, context)
    }

    /// A statement that ends before `stop`, where its semicolon can be.
    fn simple_until(&mut self, index: usize, stop: usize, end: usize, context: Context) -> Item {
        let d = self.d;
        let mode = self.mode(index, stop, context);
        let mut parts = vec![self.range(index, stop, mode)];
        let mut next = stop;
        if stop < end && self.text(stop) == ";" {
            parts.push(self.token(stop));
            next += 1;
        }
        Item {
            doc: d.concat(parts),
            next,
            kind: ItemKind::Other,
        }
    }

    fn declaration(&mut self, index: usize, end: usize, context: Context) -> Item {
        let d = self.d;
        match self.form(index, end, context) {
            Form::Simple { end: stop } => {
                if self.v.names.is_control(self.text(index))
                    && context.has_control()
                    && stop < end
                    && stop > index
                    && self.text(stop - 1) == ")"
                    && self.text(stop) != ";"
                {
                    let head = self.range(index, stop, Mode::Expression);
                    let (body, next) = self.body_of(stop, end);
                    return Item {
                        doc: d.concat([head, body]),
                        next,
                        kind: ItemKind::Other,
                    };
                }
                self.simple_until(index, stop, end, context)
            }
            Form::Function { body, initializers } => {
                self.function(index, body, initializers, end, context)
            }
            Form::OldFunction { end: stop, body } => {
                let mut parts = vec![self.range(index, stop, Mode::Outer)];
                let mut next = stop;
                while next < body {
                    let item = self.simple(next, body, Context::File);
                    parts.push(d.indent(d.concat([d.hard_line(), item.doc])));
                    next = item.next;
                }
                let block = self.block(body);
                parts.extend([d.hard_line(), block]);
                Item {
                    doc: d.concat(parts),
                    next: self.v.mate(body) + 1,
                    kind: ItemKind::Definition,
                }
            }
            Form::Class { body } => {
                let head = self.class_head(index, body);
                let block = self.block_in(body, Context::Class);
                self.after_body(d.concat([head, d.space(), block]), body, end)
            }
            Form::Enum { body } => {
                let head = self.class_head(index, body);
                let block = self.enumerators(body);
                self.after_body(d.concat([head, d.space(), block]), body, end)
            }
        }
    }

    /// Adds the names that a type declaration declares after its body.
    fn after_body(&mut self, declaration: Doc, body: usize, end: usize) -> Item {
        let d = self.d;
        let start = self.v.mate(body) + 1;
        let kind = if start == body + 2 {
            ItemKind::Other
        } else {
            ItemKind::Definition
        };
        let mut stop = start;
        while stop < end && !matches!(self.text(stop), ";" | "}") {
            stop = self.v.skip(stop) + 1;
        }
        let mut parts = vec![declaration];
        if stop < end && self.text(stop) == ";" {
            if stop > start {
                let rest = self.range(start, stop, Mode::Outer);
                parts.extend([d.space(), rest]);
            }
            parts.push(self.token(stop));
            stop += 1;
        } else {
            stop = start;
        }
        Item {
            doc: d.concat(parts),
            next: stop,
            kind,
        }
    }

    /// The code before the body of a class or an enumeration.
    fn class_head(&mut self, index: usize, body: usize) -> Doc {
        let d = self.d;
        let mut colon = index;
        while colon < body && self.text(colon) != ":" {
            colon = self.v.skip(colon) + 1;
        }
        if colon >= body {
            return self.range(index, body, Mode::Outer);
        }
        let head = self.range(index, colon, Mode::Outer);
        let list = self.colon_list(colon, body, Mode::Parameter);
        d.concat([head, list])
    }

    /// A colon and the list after it, which has a line for each item if it does not fit.
    fn colon_list(&mut self, colon: usize, end: usize, mode: Mode) -> Doc {
        let d = self.d;
        let mut parts = vec![d.line(), self.token(colon), d.space()];
        let mut items = Vec::new();
        let mut start = colon + 1;
        while start < end {
            let mut stop = start;
            while stop < end && self.text(stop) != "," {
                stop = self.v.skip(stop) + 1;
            }
            let stop = stop.min(end);
            let mut item = vec![self.range(start, stop, mode)];
            if stop < end {
                item.push(self.token(stop));
            }
            items.push(d.concat(item));
            start = stop + 1;
        }
        parts.push(d.align(2, d.join(d.line(), items)));
        d.group(d.indent(d.concat(parts)))
    }

    // code-gauge-allow functionCognitiveComplexity -- one loop over the enumerators and what stands between them
    // code-gauge-allow functionNcss -- one loop over the enumerators and what stands between them
    fn enumerators(&mut self, open: usize) -> Doc {
        let d = self.d;
        let close = self.v.mate(open);
        let before = self.token(open);
        let mut parts = Vec::new();
        let mut index = open + 1;
        while index < close {
            let mut stop = index;
            while stop < close && self.text(stop) != "," {
                stop = self.v.skip(stop) + 1;
            }
            let stop = stop.min(close);
            let introduction = self.leading_range(index);
            let first = if introduction.is_empty() {
                self.v.token(index)
            } else {
                self.v.seen_token(introduction.start)
            };
            parts.push(d.hard_line());
            if index > open + 1 && first.newlines > 1 {
                parts.push(d.hard_line());
            }
            parts.push(self.introduction(index, false));
            self.introduced = index;
            if stop > index {
                parts.push(self.range(index, stop, Mode::Expression));
            }
            if stop < close {
                parts.push(self.token(stop));
            }
            index = stop + 1;
        }
        let rest = self.leading_range(close);
        if !rest.is_empty() {
            parts.push(d.hard_line());
            if !parts.is_empty() && self.v.seen_token(rest.start).newlines > 1 && close > open + 1 {
                parts.push(d.hard_line());
            }
            parts.push(self.introduction(close, true));
        }
        self.introduced = close;
        let after = self.token(close);
        if parts.is_empty() {
            return d.concat([before, after]);
        }
        d.concat([before, d.indent(d.concat(parts)), d.hard_line(), after])
    }

    fn function(
        &mut self,
        index: usize,
        body: usize,
        initializers: Option<usize>,
        end: usize,
        context: Context,
    ) -> Item {
        let d = self.d;
        let head_end = initializers.unwrap_or(body);
        let mut mode = self.mode(index, head_end, context);
        if mode == Mode::Local {
            mode = Mode::Outer;
        }
        let is_loop = mode == Mode::Expression;
        let mut parts = vec![self.range(index, head_end, mode)];
        if let Some(colon) = initializers {
            parts.push(self.colon_list(colon, body, Mode::Expression));
        }
        parts.push(d.space());
        let is_short = context == Context::Class && self.is_short(body);
        parts.push(if is_short {
            self.short_block(body)
        } else {
            self.block(body)
        });
        let mut next = self.v.mate(body) + 1;
        while next < end && self.text(next) == "catch" && self.text(body.wrapping_sub(1)) != ")" {
            let item = self.guarded(next, end);
            parts.extend([d.space(), item.doc]);
            next = item.next;
        }
        let is_empty = self.v.mate(body) == body + 1;
        if next < end && self.text(next) == ";" && self.leading_range(next).is_empty() {
            parts.push(self.token(next));
            next += 1;
        }
        Item {
            doc: d.concat(parts),
            next,
            kind: if is_short || is_empty || is_loop {
                ItemKind::Block
            } else {
                ItemKind::Definition
            },
        }
    }

    // code-gauge-allow functionNcss -- one scan whose state every arm reads
    // code-gauge-allow functionCognitiveComplexity -- the ordered checks for each form of statement
    fn form(&self, index: usize, end: usize, context: Context) -> Form {
        let mut at = index;
        let mut has_value = false;
        let mut type_keyword = None;
        let mut parentheses = None;
        let mut colon = None;
        let mut ternaries = 0;
        while at < end {
            let text = self.text(at);
            if at > index && self.ends_macro(index, at, context) {
                return Form::Simple { end: at };
            }
            match text {
                ";" => return Form::Simple { end: at },
                "=" => has_value = true,
                "?" => ternaries += 1,
                ":" if ternaries > 0 => ternaries -= 1,
                ":" if colon.is_none() => colon = Some(at),
                "operator" => {
                    // Its symbols are a name.
                    at += 1;
                    if self.text(at) == "(" && self.text(at + 1) == ")" {
                        at += 2;
                    }
                    while at < end && !matches!(self.text(at), "(" | ";") {
                        at += 1;
                    }
                    continue;
                }
                "struct" | "class" | "union" | "enum" | "__interface"
                    if type_keyword.is_none() && !has_value && parentheses.is_none() =>
                {
                    type_keyword = Some(at);
                }
                "(" => {
                    let is_attribute = matches!(
                        self.text(at - usize::from(at > index)),
                        "__attribute__"
                            | "__attribute"
                            | "__declspec"
                            | "alignas"
                            | "_Alignas"
                            | "decltype"
                            | "noexcept"
                            | "throw"
                    );
                    if !is_attribute {
                        parentheses = Some(at);
                    }
                }
                "{" => {
                    if let Some(form) =
                        self.braced_form(index, at, has_value, type_keyword, parentheses, colon)
                    {
                        return form;
                    }
                }
                _ => {}
            }
            at = self.v.skip(at) + 1;
            if !self.v.cpp
                && context == Context::File
                && text == "("
                && !has_value
                && let Some(body) = self.old_parameters(at, end)
            {
                return Form::OldFunction { end: at, body };
            }
        }
        Form::Simple { end }
    }

    /// What the braces at `at` make of the statement, or `None` if they hold a value.
    // code-gauge-allow functionCognitiveComplexity -- the ordered checks for each form of statement with braces
    fn braced_form(
        &self,
        index: usize,
        at: usize,
        has_value: bool,
        type_keyword: Option<usize>,
        parentheses: Option<usize>,
        colon: Option<usize>,
    ) -> Option<Form> {
        if has_value || names::takes_operand(self.text(index), self.v.cpp) {
            return None;
        }
        let previous = if at > index { self.text(at - 1) } else { "" };
        if let Some(keyword) = type_keyword
            && (parentheses.is_none_or(|open| colon.is_some_and(|colon| colon < open))
                || self.v.is_word(at - 1) && !names::follows_parameters(previous))
        {
            return Some(if self.text(keyword) == "enum" {
                Form::Enum { body: at }
            } else {
                Form::Class { body: at }
            });
        }
        if matches!(
            previous,
            "," | "(" | "return" | "||" | "+" | "-" | "<<" | "?" | "!" | "co_return" | "throw"
        ) {
            return None;
        }
        let after = self.v.mate(at) + 1;
        let Some(open) = parentheses else {
            // `MACRO {` starts a block, and `Type name{1}` a value.
            let is_operator = self.kind(after) == Kind::Punctuation
                && !matches!(
                    self.text(after),
                    "{" | "}" | "*" | "&" | "::" | "~" | "++" | "--"
                );
            let is_value =
                is_operator && !self.v.has_statements(at) || previous == "]" && self.v.cpp;
            return (!is_value).then_some(Form::Function {
                body: at,
                initializers: None,
            });
        };
        if self.has_lambda(index, at) {
            return None;
        }
        let initializers = colon.filter(|&colon| colon > open || self.is_after_parameters(colon));
        if initializers.is_some()
            && (self.v.is_word(at - 1) || previous == ">")
            && !names::follows_parameters(previous)
            && matches!(self.text(after), "," | "{" | "...")
        {
            return None;
        }
        Some(Form::Function {
            body: at,
            initializers,
        })
    }

    /// Whether the colon comes after a list of parameters, as that of a constructor does.
    fn is_after_parameters(&self, colon: usize) -> bool {
        colon > 0
            && (self.text(colon - 1) == ")" || names::follows_parameters(self.text(colon - 1)))
    }

    fn has_lambda(&self, start: usize, end: usize) -> bool {
        let mut index = start;
        while index < end {
            if self.text(index) == "["
                && self.v.cpp
                && self.text(index + 1) != "["
                && (index == start
                    || !self.v.is_word(index - 1)
                        && !matches!(self.text(index - 1), ")" | "]" | ">"))
                && self.starts_lambda_body(self.v.mate(index) + 1)
            {
                return true;
            }
            index = self.v.skip(index) + 1;
        }
        false
    }

    /// Whether the token follows the captures of a lambda.
    fn starts_lambda_body(&self, index: usize) -> bool {
        let is_generic = self.text(index) == "<";
        let after = self.v.skip(index) + 1;
        matches!(self.text(index), "(" | "{")
            || is_generic && self.text(after) == "("
            || self.v.starts_lambda_specifier(index)
    }

    /// Whether the code in `start..at` is a macro that is complete without a semicolon.
    // code-gauge-allow functionCognitiveComplexity -- the ordered checks that together decide one ambiguity of the grammar
    fn ends_macro(&self, start: usize, at: usize, context: Context) -> bool {
        let text = self.text(at);
        let is_call = self.text(at - 1) == ")"
            && self.v.is_word(start)
            && self.v.mate(at - 1) == start + 1
            && !names::is_reserved(self.text(start));
        if self.v.names.is_control(self.text(start)) && is_call && context.has_control() {
            return true;
        }
        let is_alone = at == start + 1
            && (names::is_standalone_macro(self.text(start))
                || self.v.starts_line(at) && self.v.names.is_pragma(self.text(start)))
            && (self.v.is_word(at) || matches!(text, "[" | "~" | "}" | "@"));
        if is_alone {
            return true;
        }
        let is_access = is_call
            && matches!(text, "public" | "private" | "protected")
            && self.text(at + 1) == ":";
        if is_access
            || names::starts_statement(text)
            || matches!(
                text,
                "namespace" | "template" | "public" | "private" | "protected"
            ) && self.v.starts_line(at)
                && !matches!(self.text(at - 1), ":" | ",")
        {
            return self.text(at - 1) != "operator"
                && !matches!(self.text(at - 1), "extern" | "." | "->");
        }
        if !self.v.starts_line(at) || self.text(start) == "typedef" {
            return false;
        }
        let starts_next = self.v.is_word(at) && !names::follows_parameters(text)
            || matches!(text, "~" | "[" | "{" | "::" | "#" | "@");
        if !starts_next {
            return false;
        }
        let closes_table = context == Context::File && self.text(at - 1) == ")" && {
            let open = self.v.mate(at - 1);
            open > start + 1 && self.v.is_word(open - 1) && self.text(open - 2) == "}"
        };
        if closes_table {
            return true;
        }
        if is_call {
            return text != "{"
                && (context != Context::File
                    || self.v.cpp
                    || names::is_macro_name(self.text(start))
                    || self.old_parameters(at, self.v.len()).is_none());
        }
        // A type alone on its line belongs to the function name on the next one.
        at == start + 1
            && names::is_macro_name(self.text(start))
            && self.v.is_word(at)
            && self.text(at + 1) != "("
            && !matches!(self.text(at + 1), ";" | "=" | "[" | "," | "::")
    }

    /// The body after the declarations of the parameters of an old C function, which start at
    /// `index`.
    fn old_parameters(&self, index: usize, end: usize) -> Option<usize> {
        const LONGEST: usize = 400;
        if !self.v.is_word(index) || names::follows_parameters(self.text(index)) {
            return None;
        }
        let mut at = index;
        while at < end && at - index < LONGEST {
            match self.text(at) {
                "{" => return (self.text(at - 1) == ";").then_some(at),
                "*" | "," | ";" => {}
                "(" | "[" => at = self.v.mate(at),
                _ if self.v.is_word(at) => {}
                _ => return None,
            }
            at += 1;
        }
        None
    }
}

/// What the previous statement was, for [`Parser::top`].
#[derive(Clone, Copy)]
pub struct TopState(ItemKind);

/// What [`Parser::top`] parsed.
pub struct Top {
    pub doc: Doc,
    /// The code token after it.
    pub next: usize,
    pub state: TopState,
    /// The brace that opens a namespace, if only its head was parsed.
    pub entered: Option<usize>,
}

#[derive(PartialEq, Eq)]
enum Entered {
    No,
    /// Only the head of a namespace that starts at this token is needed.
    Asked(usize),
    At(usize),
}

/// Whether a comment asks to keep the statement after it as written.
fn is_ignore_comment(text: &str) -> bool {
    let content = text.trim_matches(|c: char| matches!(c, '/' | '*') || c.is_whitespace());
    crate::formatter::IGNORE_MARKERS.contains(&content)
}
