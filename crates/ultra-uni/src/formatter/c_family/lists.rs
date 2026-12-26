//! Lays out braced lists of values and tables.

use std::ops::Range;

use unicode_width::UnicodeWidthStr;

use super::super::{
    LINE_WIDTH,
    doc::{Doc, Docs},
    printer,
};
use super::{
    INDENT,
    expressions::Shape,
    lexer::Kind,
    parser::{Mode, Parser},
};

/// Rows of numbers such as `{8, 80}` have a line each in a list of up to this many, and fill the
/// lines in a longer one.
const MOST_ROWS: usize = 32;

/// The most elements of a table whose documents exist at the same time.
pub const LONG_TABLE: usize = 1000;

impl<'a> Parser<'_, 'a> {
    /// A braced list of values.
    // code-gauge-allow functionCognitiveComplexity -- the ordered choice between the layouts of a list
    // code-gauge-allow functionNcss -- the ordered choice between the layouts of a list
    pub fn braces(&mut self) -> Doc {
        let d = self.d;
        let start = self.pos;
        let end = self.v.mate(start);
        let is_initializer = start > 0 && self.text(start - 1) == "=";
        let open = self.advance();
        if end - start > LONG_TABLE
            && let elements = self.elements(start + 1, end)
            && elements.len() > LONG_TABLE
        {
            let table = self.table(&elements, end);
            self.pos = end;
            let comments = self.closing_comments(end);
            let close = self.advance();
            self.shape = Shape::Braces;
            let body = d.indent(d.concat([d.hard_line(), table, comments]));
            return d.concat([open, body, d.hard_line(), close]);
        }
        let (elements, items): (Vec<_>, Vec<_>) = self
            .introduced_items(start + 1, end, |_| Mode::Expression)
            .into_iter()
            .unzip();
        self.pos = end;
        let has_comments = !self.v.trivia(end).is_empty();
        let comments = if items.is_empty() {
            d.empty()
        } else {
            self.closing_comments(end)
        };
        let close = self.advance();
        self.shape = Shape::Braces;
        if items.is_empty() {
            return if has_comments {
                d.concat([open, d.indent(d.hard_line()), close])
            } else {
                d.concat([open, close])
            };
        }
        let is_long = elements.len() > MOST_ROWS;
        let has_macros = elements
            .iter()
            .any(|element| element.end < end && self.text(element.end) != ",");
        let is_scalars = !has_macros
            && elements.iter().all(|element| {
                self.is_scalar(element) || is_long && self.is_row_of_numbers(element)
            });
        let has_trailing_comma = self.text(end - 1) == ",";
        let nested = elements
            .iter()
            .filter(|element| self.text(element.start) == "{" && element.end > element.start + 2)
            .count();
        let list = if is_scalars && items.len() > 2 {
            self.filled(&items, &elements)
        } else {
            let mut parts = Vec::new();
            for (index, (introduction, item)) in items.into_iter().enumerate() {
                if index > 0 {
                    parts.push(d.line());
                    if self.token_newlines(elements[index].start) > 1 {
                        parts.push(d.soft_line());
                    }
                }
                parts.extend([introduction, item]);
            }
            d.concat(parts)
        };
        let body = d.indent(d.concat([d.soft_line(), list, comments]));
        let content = d.concat([open, body, d.soft_line(), close]);
        if has_trailing_comma || has_macros || is_initializer && nested > 1 {
            d.broken_group(content)
        } else {
            d.group(content)
        }
    }

    /// The ranges between the commas in `start..end`.
    pub fn elements(&self, start: usize, end: usize) -> Vec<Range<usize>> {
        let mut elements = Vec::new();
        let mut index = start;
        while index < end {
            let first = index;
            while index < end && self.text(index) != "," {
                index = self.v.skip(index) + 1;
            }
            elements.push(first..index);
            index += 1;
        }
        elements
    }

    fn is_scalar(&self, element: &Range<usize>) -> bool {
        element.len() <= 1
            || element.len() == 2 && matches!(self.text(element.start), "-" | "+" | "&" | "~")
    }

    /// The rows of a list with so many elements that keeping a document for each takes too much
    /// memory. They break like those of shorter lists.
    // code-gauge-allow functionCognitiveComplexity -- one pass that fills each row in turn
    // code-gauge-allow functionNcss -- one pass that fills each row in turn
    fn table(&mut self, elements: &[Range<usize>], end: usize) -> Doc {
        let d = self.d;
        let fills = elements
            .iter()
            .all(|element| self.is_scalar(element) || self.is_row_of_numbers(element));
        let row = if fills {
            self.row_length(elements)
        } else {
            Some(1)
        };
        let room = LINE_WIDTH.saturating_sub(2 * self.v.depth(elements[0].start));
        let mut parts = Vec::new();
        let mut text = String::new();
        let mut width = 0;
        for (index, element) in elements.iter().enumerate() {
            let printed = self.table_element(element, end);
            let lines = printed.as_deref().unwrap_or_default();
            let length = lines.lines().next().unwrap_or_default().width();
            if index > 0 {
                let newlines = self.token_newlines(element.start);
                let breaks = row.map_or(width + 1 + length > room, |row| index % row == 0)
                    || !self.trailing(element.start - 1).is_empty()
                    || printed.is_err()
                    || lines.contains('\n');
                let continues = fills && self.follows_directive(element.start - 1);
                if continues || newlines < 2 && !breaks {
                    text.push(' ');
                    width += 1;
                } else {
                    if !text.is_empty() {
                        parts.push(d.text(std::mem::take(&mut text)));
                    }
                    parts.push(d.hard_line());
                    if newlines > 1 {
                        parts.push(d.hard_line());
                    }
                    width = 0;
                }
            }
            match printed {
                Ok(line) if !line.contains('\n') => {
                    width += length;
                    text.push_str(&line);
                }
                printed => {
                    // Without a last line to measure, the next element starts one.
                    let last = printed.as_deref().map(|lines| lines.lines().last());
                    width = last.map_or(LINE_WIDTH, |line| line.unwrap_or_default().width());
                    if !text.is_empty() {
                        parts.push(d.text(std::mem::take(&mut text)));
                    }
                    parts.push(self.lines(printed));
                }
            }
        }
        parts.push(d.text(text));
        d.concat(parts)
    }

    /// The text of an element of a table that ends at `end`, with its comma and comments.
    fn table_element(&mut self, element: &Range<usize>, end: usize) -> Result<String, Doc> {
        let tokens = element.start..(element.end + 1).min(end);
        let is_plain = self.is_scalar(element)
            && tokens.clone().all(|index| {
                self.leading_range(index).is_empty() && self.trailing(index).is_empty()
            });
        if is_plain {
            return Ok(tokens.map(|index| self.v.written(index)).collect());
        }
        self.printed(tokens.clone(), |parser| {
            let items = parser.items_of_list(tokens.start, tokens.end, |_| Mode::Expression);
            parser.d.concat(items.into_iter().map(|(_, item)| item))
        })
    }

    /// Prints what `parse` makes of the tokens at once, so that only its text takes memory.
    pub fn apart(
        &mut self,
        tokens: Range<usize>,
        parse: impl FnOnce(&mut Parser<'_, 'a>) -> Doc,
    ) -> Doc {
        let printed = self.printed(tokens, parse);
        self.lines(printed)
    }

    /// The text for the tokens, or a document if their lines cannot be indented like others.
    fn printed(
        &mut self,
        tokens: Range<usize>,
        parse: impl FnOnce(&mut Parser<'_, 'a>) -> Doc,
    ) -> Result<String, Doc> {
        let mut seen = self.v.trivia(tokens.start).start..self.v.position(tokens.end);
        if seen.any(|position| {
            self.v
                .seen_token(position)
                .text(self.v.source)
                .contains('\n')
        }) {
            return Err(parse(self));
        }
        let docs = Docs::new();
        let mut parser = Parser::new(self.v, &docs);
        parser.depth = self.depth;
        let doc = parse(&mut parser);
        self.failed |= parser.failed;
        self.notes.append(parser.notes);
        let width = LINE_WIDTH.saturating_sub(2 * self.v.depth(tokens.start));
        let Some(output) = printer::print(&docs, doc, "", &[], width, INDENT) else {
            self.failed = true;
            return Err(self.d.empty());
        };
        Ok(output.text)
    }

    fn lines(&self, printed: Result<String, Doc>) -> Doc {
        match printed {
            Err(doc) => doc,
            Ok(text) if !text.contains('\n') => self.d.text(text),
            Ok(text) => {
                let lines = text.lines().map(|line| self.d.text(line.to_owned()));
                self.d.join(self.d.hard_line(), lines)
            }
        }
    }

    fn is_row_of_numbers(&self, element: &Range<usize>) -> bool {
        self.text(element.start) == "{"
            && self.v.mate(element.start) + 1 == element.end
            && self
                .elements(element.start + 1, element.end - 1)
                .iter()
                .all(|number| self.is_number(number))
    }

    pub fn is_number(&self, element: &Range<usize>) -> bool {
        element.end > element.start
            && element.len() <= 2
            && self.kind(element.end - 1) == Kind::Number
            && (element.len() == 1 || matches!(self.text(element.start), "-" | "+"))
    }

    /// Short values that fill the lines, or that keep their rows if all rows have the same length,
    /// as the rows of a matrix and of a table of eight values per line do.
    pub fn filled(&self, items: &[(Doc, Doc)], elements: &[Range<usize>]) -> Doc {
        let d = self.d;
        let row = self.row_length(elements);
        let mut parts = Vec::new();
        let mut first = d.empty();
        for (index, &(introduction, item)) in items.iter().enumerate() {
            if index == 0 {
                first = introduction;
            } else {
                let breaks = row.is_some_and(|row| index % row == 0)
                    || !self.trailing(elements[index].start - 1).is_empty();
                let separator = match self.token_newlines(elements[index].start) {
                    2 => d.concat([d.hard_line(), d.hard_line()]),
                    // The comma is on a new line already.
                    _ if self.follows_directive(elements[index].start - 1) => d.space(),
                    _ if breaks || d.forces_break(introduction) => d.hard_line(),
                    _ => d.line(),
                };
                parts.push(d.concat([separator, introduction]));
            }
            parts.push(item);
        }
        d.concat([first, d.fill(parts)])
    }

    fn follows_directive(&self, index: usize) -> bool {
        self.v
            .trivia(index)
            .any(|position| !self.v.seen_token(position).is_comment())
    }

    fn row_length(&self, elements: &[Range<usize>]) -> Option<usize> {
        let starts_row =
            |index: usize| index > 0 && self.v.token(elements[index].start).newlines > 0;
        let row = (1..elements.len()).find(|&index| starts_row(index))?;
        // A directive beside an element breaks its row, whatever the length.
        let has_directive = |index: usize| {
            self.follows_directive(elements[index].start)
                || self.follows_directive(elements[index].end)
        };
        let is_regular = (1..elements.len())
            .all(|index| starts_row(index) == (index % row == 0) || has_directive(index));
        if row < 2 || !is_regular {
            return None;
        }
        // The rows have to fit, or they would break in the middle.
        let width = |elements: &[Range<usize>]| -> usize {
            let first = elements.first().map_or(0, |element| element.start);
            let last = elements.last().map_or(0, |element| element.end);
            (first..last)
                .map(|index| self.text(index).len())
                .sum::<usize>()
                + 2 * elements.len()
        };
        let widest = elements.chunks(row).map(width).max().unwrap_or(0);
        let indentation = 2 * (self.v.depth(elements[0].start) + 2);
        (widest + indentation <= LINE_WIDTH).then_some(row)
    }

    fn token_newlines(&self, index: usize) -> u8 {
        let trivia = self.v.trivia(index);
        self.v.seen_token(trivia.start).newlines
    }
}
