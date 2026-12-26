//! Writes tokens, and puts the comments of the source between them.
//!
//! Whitespace waits until the next token, so that comments before that token can take the part of
//! it that suits them.

// code-gauge-allow-file fileNcss -- the parts share the state of one printer

use std::{cell::RefCell, collections::HashMap};

use super::{
    columns::Columns,
    comments::{Comments, lines_of, without_returns},
    docs,
    lines::Lines,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Space {
    Blank,
    /// Lines up what follows with the lines around it.
    Column,
    Line,
    /// A line break that also ends the columns above it.
    Section,
    Indent,
    Dedent,
    /// Taken by a comment.
    Used,
}

/// What a token means for the comments before it and the spaces around it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Token {
    Space,
    Name,
    Comma,
    OpenParen,
    CloseParen,
    OpenBracket,
    CloseBracket,
    CloseBrace,
    Import,
    End,
    Other,
}

/// A place in the source. While tokens without a known place are written, it advances as if the
/// output were the source.
#[derive(Clone, Copy)]
struct Place {
    offset: usize,
    line: i32,
    column: usize,
}

/// What stays the same for the whole file.
pub struct File<'a> {
    pub source: &'a str,
    pub lines: Lines,
    pub comments: Comments,
    /// How long the code of nodes is if it is on one line, or [`NOT_ONE_LINE`].
    pub sizes: RefCell<HashMap<u64, usize>>,
}

pub const NOT_ONE_LINE: usize = 1_000_001;

/// More lines than any source has.
pub const NO_LINE: i32 = i32::MAX / 2;

const DEPTH_LIMIT: usize = 500;

pub struct Output {
    pub text: String,
    /// The lines of the build constraints. They have no effect after the first code.
    pub constraints: Vec<i32>,
    /// The lines that have code, and where its first token is in the source.
    pub starts: Vec<(i32, usize)>,
}

pub struct Printer<'a> {
    pub file: &'a File<'a>,
    columns: Columns,
    /// Whether only the length of the output matters, and only while it has one line.
    is_measuring: bool,
    length: usize,
    pub indentation: usize,
    /// How many composite literals surround the code.
    pub literal_depth: usize,
    /// Whether a comment before the next token takes no line break of its own.
    pub keeps_comment_line: bool,
    /// Whether a comment before the next token takes no space of its own.
    pub keeps_comment_space: bool,
    /// Whether the rest of the line is not in columns, because it follows text with a line break.
    leaves_columns: bool,
    /// Whether a line break here would end the statement.
    ends_statement: bool,
    last: Token,
    opened: Option<Token>,
    last_byte: u8,
    spaces: Vec<Space>,
    place: Place,
    /// Where the last token or comment ended.
    end: Place,
    pub line: i32,
    /// Counted from 1.
    pub column: usize,
    group: usize,
    /// The output lines of tokens that [`Printer::mark_line`] asked for.
    marks: Vec<i32>,
    has_open_mark: bool,
    depth: usize,
    pub is_too_deep: bool,
    /// The line where the latest code ended, or 0 before the first one.
    code_line: i32,
    starts: Vec<(i32, usize)>,
    constraints: Vec<i32>,
}

impl<'a> Printer<'a> {
    pub fn new(file: &'a File<'a>, is_measuring: bool) -> Self {
        let start = Place {
            offset: 0,
            line: 1,
            column: 1,
        };
        Self {
            file,
            columns: Columns::default(),
            is_measuring,
            length: 0,
            indentation: 0,
            literal_depth: 0,
            keeps_comment_line: false,
            keeps_comment_space: false,
            leaves_columns: false,
            ends_statement: false,
            last: Token::Space,
            opened: None,
            last_byte: b' ',
            spaces: Vec::new(),
            place: start,
            end: start,
            line: 1,
            column: 1,
            group: if is_measuring { usize::MAX / 2 } else { 0 },
            marks: Vec::new(),
            has_open_mark: false,
            depth: 0,
            is_too_deep: false,
            code_line: 0,
            starts: Vec::new(),
            constraints: Vec::new(),
        }
    }

    /// The length of the output, or [`NOT_ONE_LINE`].
    pub fn length(&self) -> usize {
        if self.line > 1 || self.spaces.iter().any(|space| is_break(*space)) {
            NOT_ONE_LINE
        } else {
            self.length
        }
    }

    /// A printer for a part of the same code that finds its length.
    pub fn for_measuring(&self) -> Self {
        let mut printer = Self::new(self.file, true);
        printer.depth = self.depth;
        printer
    }

    pub fn is_empty(&self) -> bool {
        self.columns.is_empty() && self.length == 0
    }

    /// Whether going on cannot change what [`Printer::length`] returns.
    pub fn is_measured(&self) -> bool {
        self.is_measuring && self.line > 1
    }

    /// The output, unless its columns are too large.
    pub fn finish(mut self) -> Option<Output> {
        self.ends_statement = false;
        let end = Place {
            offset: usize::MAX,
            line: NO_LINE,
            column: 0,
        };
        self.last = Token::End;
        self.write_before(end);
        Some(Output {
            text: self.columns.align()?,
            constraints: self.constraints,
            starts: self.starts,
        })
    }

    /// Runs `print` unless the code is nested too deeply for the stack.
    pub fn nested(&mut self, print: impl FnOnce(&mut Self)) {
        if self.depth >= DEPTH_LIMIT {
            self.is_too_deep = true;
            return;
        }
        if self.is_measured() {
            return;
        }
        self.depth += 1;
        print(self);
        self.depth -= 1;
    }

    /// Tells where in the source the next token is.
    pub fn at(&mut self, offset: usize) {
        self.place = self.place_of(offset);
    }

    pub fn is_at_line(&self) -> i32 {
        self.place.line
    }

    /// The line of the source that `offset` is on.
    pub fn line_of(&self, offset: usize) -> i32 {
        self.file.lines.line(offset)
    }

    /// Remembers the output line of the next token.
    pub fn mark_line(&mut self) -> usize {
        self.marks.push(0);
        self.has_open_mark = true;
        self.marks.len() - 1
    }

    /// Whether the output has moved on by more than `lines` since the token of `mark`.
    pub fn has_lines_since(&self, mark: usize, lines: i32) -> bool {
        self.line - self.marks[mark] > lines
    }

    pub fn space(&mut self, space: Space) {
        self.note_opening();
        if self.spaces.len() == 16 {
            self.write_spaces(16);
        }
        self.spaces.push(space);
        if is_break(space) {
            self.ends_statement = false;
        }
        self.last = Token::Space;
    }

    /// Breaks the line as often as the source does before `line`, but at least `minimum` and at
    /// most two times. `before` comes before the first break. Returns 0 without a break, 1 for a
    /// single one, and more if the columns end.
    pub fn break_to(
        &mut self,
        line: i32,
        minimum: i32,
        before: Option<Space>,
        ends_columns: bool,
    ) -> i32 {
        let count = (line - self.place.line).min(2).max(minimum);
        if count <= 0 {
            return 0;
        }
        if let Some(space) = before {
            self.space(space);
        }
        for index in 0..count {
            let is_section = ends_columns && index == 0;
            self.space(if is_section {
                Space::Section
            } else {
                Space::Line
            });
        }
        count + i32::from(ends_columns)
    }

    pub fn name(&mut self, text: &str) {
        self.token(Token::Name, text, true);
    }

    pub fn literal(&mut self, text: &str) {
        self.token(Token::Other, text, true);
    }

    pub fn punctuation(&mut self, text: &'static str) {
        let ends_statement = matches!(
            text,
            "break" | "continue" | "fallthrough" | "return" | "++" | "--" | ")" | "]" | "}"
        );
        let token = match text {
            "," => Token::Comma,
            "(" => Token::OpenParen,
            ")" => Token::CloseParen,
            "[" => Token::OpenBracket,
            "]" => Token::CloseBracket,
            "}" => Token::CloseBrace,
            "import" => Token::Import,
            _ => Token::Other,
        };
        self.token(token, text, ends_statement);
    }

    fn token(&mut self, token: Token, text: &str, mut ends_statement: bool) {
        self.note_opening();
        if self.last != Token::Space && joins(self.last_byte, text.as_bytes()[0]) {
            self.spaces.push(Space::Blank);
        }
        self.last = token;
        let next = self.place;
        let (wrote_break, dropped_section) = self.write_before(next);
        if !self.ends_statement {
            // Line breaks of the source stay, except where they would end the statement.
            let mut count = (next.line - self.place.line).min(2);
            if wrote_break && count == 2 {
                count = 1;
            }
            if count > 0 {
                self.write_break(dropped_section, count);
                ends_statement = false;
            }
        }
        if self.has_open_mark {
            *self.marks.last_mut().expect("a mark is open") = self.line;
            self.has_open_mark = false;
        }
        if self.code_line != self.line && !self.is_measuring {
            self.starts.push((self.line, next.offset));
        }
        self.write_text(next, &without_returns(text));
        self.code_line = self.line;
        self.last_byte = *text.as_bytes().last().expect("a token has text");
        self.ends_statement = ends_statement;
    }

    pub fn note_opening(&mut self) {
        match self.last {
            Token::Space => {}
            Token::OpenParen | Token::OpenBracket => self.opened = Some(self.last),
            _ => self.opened = None,
        }
    }

    /// Whether a comment is due before `offset`.
    pub fn has_comment_before(&self, offset: usize) -> bool {
        let Some(group) = self.file.comments.group(self.group) else {
            return false;
        };
        group[0].start < offset && !(self.ends_statement && self.has_break(group))
    }

    /// The length of the comments that are due before `offset`.
    pub fn comment_length_before(&self, offset: usize) -> usize {
        (self.group..)
            .map_while(|index| self.file.comments.group(index))
            .take_while(|group| {
                group[0].start < offset && !(self.ends_statement && self.has_break(group))
            })
            .flatten()
            .map(|comment| comment.len())
            .sum()
    }

    fn has_break(&self, group: &[std::ops::Range<usize>]) -> bool {
        let line = self.line_of(group[0].start);
        group.iter().any(|comment| {
            let text = &self.file.source[comment.clone()];
            self.line_of(comment.start) != line || text.starts_with("//") || text.contains('\n')
        })
    }

    fn place_of(&self, offset: usize) -> Place {
        Place {
            offset,
            line: self.file.lines.line(offset),
            column: self.file.lines.column(offset),
        }
    }

    /// Writes the comments and the spaces before the token at `next`. Returns whether they ended
    /// with a line break, and whether a section break got lost.
    fn write_before(&mut self, next: Place) -> (bool, bool) {
        if self.has_comment_before(next.offset) {
            self.write_comments(next)
        } else {
            self.write_spaces(self.spaces.len());
            (false, false)
        }
    }

    // code-gauge-allow functionNcss -- where a comment goes depends on the ones before it
    // code-gauge-allow functionCognitiveComplexity -- where a comment goes depends on the ones before it
    fn write_comments(&mut self, next: Place) -> (bool, bool) {
        let source = self.file.source;
        let mut last_is_block = None;
        let mut last_line = 0;
        while self.has_comment_before(next.offset) {
            let group = self.file.comments.group(self.group).expect("one is due");
            let (first, last) = (&group[0], &group[group.len() - 1]);
            // Documentation of a declaration, which ends on the line above it.
            let is_doc = self.indentation == 0
                && !matches!(self.last, Token::Name | Token::Import | Token::End)
                && !self.spaces.contains(&Space::Indent)
                && !self.spaces.contains(&Space::Dedent)
                && next.offset <= source.len()
                && source[last.end..next.offset].trim().is_empty()
                && next.line == self.line_of(last.end - 1) + 1;
            let texts = group.iter().map(|comment| &source[comment.clone()]);
            let doc = is_doc.then(|| docs::format(&texts.clone().collect::<Vec<_>>()));
            let start = self.place_of(first.start);
            let mut write = |printer: &mut Self, place: Place, text: &str| {
                printer.write_spaces_before_comment(place, next, last_is_block);
                printer.write_comment(place, text);
                last_is_block = Some(text.starts_with("/*"));
                last_line = place.line;
            };
            if let Some(lines) = doc.flatten() {
                for line in &lines {
                    write(self, start, line);
                }
                if lines.is_empty() {
                    self.write_spaces_before_comment(start, next, last_is_block);
                }
                self.place = self.place_of(last.end);
                self.end = self.place;
                last_line = self.line_of(last.start);
                if lines.is_empty() {
                    self.place = next;
                    self.end = next;
                    self.group += 1;
                    return self.write_spaces_after_comment(false);
                }
            } else {
                for (comment, text) in group.iter().zip(texts) {
                    write(self, self.place_of(comment.start), text);
                }
            }
            self.group += 1;
        }
        let is_block = last_is_block.expect("a comment is due");
        let mut needs_break = false;
        if !self.keeps_comment_space
            && is_block
            && last_line == next.line
            && self.last != Token::Comma
            && (self.last != Token::CloseParen || self.opened == Some(Token::OpenParen))
            && (self.last != Token::CloseBracket || self.opened == Some(Token::OpenBracket))
        {
            let has_break = self.spaces.iter().any(|space| is_break(*space));
            if has_break && !self.keeps_comment_line && self.literal_depth == 0 {
                needs_break = true;
            } else {
                self.write_blank();
            }
        }
        needs_break |= !is_block
            || self.last == Token::End
            || self.last == Token::CloseBrace && !self.keeps_comment_line;
        self.write_spaces_after_comment(needs_break)
    }

    /// Writes the part of the waiting spaces that belongs before the comment at `place`.
    /// `previous_is_block` tells of the comment before it since the last token.
    // code-gauge-allow functionCognitiveComplexity -- one arm per kind of waiting space
    // code-gauge-allow functionNcss -- one arm per kind of waiting space
    fn write_spaces_before_comment(
        &mut self,
        place: Place,
        next: Place,
        previous_is_block: Option<bool>,
    ) {
        if self.columns.is_empty() {
            return;
        }
        if place.line == self.end.line && previous_is_block != Some(false) {
            self.write_spaces_beside(place.line == next.line, previous_is_block.is_none());
            return;
        }
        let mut dropped_break = false;
        let mut count = 0;
        for index in 0..self.spaces.len() {
            match self.spaces[index] {
                Space::Blank | Space::Column => {
                    self.spaces[index] = Space::Used;
                    continue;
                }
                Space::Indent => continue,
                Space::Used => {}
                Space::Dedent => {
                    // All but the last one end parts of the code before. The last one closes the
                    // block, unless the comment lines up with the token after it, such as `case`.
                    if self.spaces.get(index + 1) == Some(&Space::Dedent)
                        || self.last != Token::CloseBrace && place.column == next.column
                    {
                        continue;
                    }
                }
                Space::Line | Space::Section => {
                    self.spaces[index] = Space::Used;
                    dropped_break = previous_is_block.is_none();
                }
            }
            count = index;
            break;
        }
        self.write_spaces(count);
        let mut breaks = (place.line - self.end.line).max(0);
        if self.indentation == 0 && dropped_break {
            breaks += 1;
        }
        if breaks == 0 && previous_is_block == Some(false) {
            breaks = 1;
        }
        if breaks > 0 {
            self.write_break(true, breaks.min(2));
        }
    }

    /// Writes the spaces before a comment on the line of the code before it. `is_inside` tells that
    /// code follows on the line, and `is_first` that no comment is between the code and this one.
    fn write_spaces_beside(&mut self, is_inside: bool, is_first: bool) {
        let mut is_separated = false;
        if is_first {
            let mut count = 0;
            for (index, space) in self.spaces.iter_mut().enumerate() {
                match space {
                    Space::Blank => *space = Space::Used,
                    Space::Column => is_separated = true,
                    Space::Indent => {}
                    _ => {
                        count = index;
                        break;
                    }
                }
            }
            self.write_spaces(count);
        }
        if !is_separated {
            if is_inside {
                self.write_blank();
            } else {
                self.write_cell_end(true);
            }
        }
    }

    fn write_comment(&mut self, place: Place, text: &str) {
        // A line directive works only in the first column.
        let is_line_directive = text.starts_with("//line ") && place.column == 1;
        let indentation = self.indentation;
        if is_line_directive {
            self.indentation = 0;
        }
        if self.code_line == 0 && docs::is_constraint(text) {
            self.constraints.push(self.line);
        }
        let is_newly_indented = place.column == 1 && self.indentation > 0;
        let mut place = place;
        for (index, line) in lines_of(text, is_newly_indented).iter().enumerate() {
            if index > 0 {
                self.write_break(true, 1);
                place = self.place;
            }
            if !line.is_empty() {
                self.write_text(place, line);
            }
        }
        self.indentation = indentation;
    }

    fn write_spaces_after_comment(&mut self, mut needs_break: bool) -> (bool, bool) {
        let mut wrote_break = false;
        let mut dropped_section = false;
        for space in &mut self.spaces {
            match space {
                Space::Blank | Space::Column => *space = Space::Used,
                Space::Line | Space::Section => {
                    if needs_break {
                        needs_break = false;
                        wrote_break = true;
                    } else {
                        dropped_section |= *space == Space::Section;
                        *space = Space::Used;
                    }
                }
                Space::Indent | Space::Dedent | Space::Used => {}
            }
        }
        self.write_spaces(self.spaces.len());
        if needs_break {
            self.write_break(false, 1);
            wrote_break = true;
        }
        (wrote_break, dropped_section)
    }

    /// Writes the first `count` of the waiting spaces.
    fn write_spaces(&mut self, count: usize) {
        let mut index = 0;
        while index < count {
            match self.spaces[index] {
                Space::Used => {}
                Space::Indent => self.indentation += 1,
                Space::Dedent => self.indentation = self.indentation.saturating_sub(1),
                Space::Line | Space::Section
                    if index + 1 < count && self.spaces[index + 1] == Space::Dedent =>
                {
                    // The line of a label starts further left. It ends the columns, because the
                    // width of a label must not move the indentation above it.
                    self.spaces[index] = Space::Dedent;
                    self.spaces[index + 1] = Space::Section;
                    continue;
                }
                Space::Line => self.write_break(false, 1),
                Space::Section => self.write_break(true, 1),
                Space::Blank => self.write_blank(),
                Space::Column => self.write_cell_end(false),
            }
            index += 1;
        }
        self.spaces.drain(..count);
    }

    fn write_blank(&mut self) {
        self.write_indentation();
        if !self.is_measuring {
            self.columns.push(" ");
        }
        self.length += 1;
        self.advance(1);
    }

    fn write_cell_end(&mut self, keeps_width: bool) {
        if self.leaves_columns {
            self.write_blank();
            return;
        }
        self.write_indentation();
        if !self.is_measuring {
            self.columns.end_cell(keeps_width);
        }
        self.length += 1;
        self.advance(1);
    }

    fn write_break(&mut self, ends_columns: bool, count: i32) {
        self.write_indentation();
        for _ in 0..count {
            self.columns.end_line(ends_columns || self.leaves_columns);
        }
        self.leaves_columns = false;
        self.place.offset += count as usize;
        self.place.line += count;
        self.line += count;
        self.place.column = 1;
        self.column = 1;
    }

    /// Writes text of the source at `place`, which can have line breaks.
    fn write_text(&mut self, place: Place, text: &str) {
        self.write_indentation();
        self.place = place;
        let mut lines = text.split('\n');
        self.write_plain(lines.next().unwrap_or_default());
        for line in lines {
            self.columns.end_line(true);
            self.leaves_columns = true;
            self.place.offset += 1;
            self.place.line += 1;
            self.line += 1;
            self.place.column = 1;
            self.column = 1;
            self.write_plain(line);
        }
        self.end = self.place;
    }

    fn write_indentation(&mut self) {
        if self.column != 1 {
            return;
        }
        let count = self.indentation;
        if !self.is_measuring {
            (0..count).for_each(|_| self.columns.end_cell(true));
        }
        self.length += count;
        self.advance(count);
    }

    fn write_plain(&mut self, text: &str) {
        if !self.is_measuring {
            self.columns.push_literal(text);
        }
        self.length += text.len();
        self.advance(text.len());
    }

    fn advance(&mut self, count: usize) {
        self.place.offset += count;
        self.place.column += count;
        self.column += count;
    }
}

fn is_break(space: Space) -> bool {
    matches!(space, Space::Line | Space::Section)
}

/// Whether two tokens would be read as another one without a space between them.
fn joins(last: u8, next: u8) -> bool {
    matches!(
        (last, next),
        (b'+', b'+') | (b'-', b'-') | (b'/', b'*') | (b'<', b'-' | b'<') | (b'&', b'&' | b'^')
    )
}
