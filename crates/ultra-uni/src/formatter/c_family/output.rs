//! Records the whitespace that the layout puts before each token, and writes the file with it.

use std::ops::Range;

use unicode_width::UnicodeWidthStr;

use super::{
    INDENT,
    conditionals::Group,
    directives::{self, Hashes},
    lexer::{Kind, Token, punctuation_length},
    names::Names,
    parser::Notes,
    view::View,
};

/// The whitespace before a token.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Gap {
    /// No pass has seen the token, so its whitespace stays as written.
    #[default]
    Written,
    /// This many spaces on the same line.
    Spaces(u32),
    /// A new line with this indentation, after a blank line or not.
    Line { indent: u32, blank: bool },
}

/// Records the gaps of the tokens in `range` from `text`, their layout. Returns whether `text`
/// has exactly those tokens.
// code-gauge-allow functionCognitiveComplexity -- one pass over the tokens and the gaps between them
// code-gauge-allow functionNcss -- one pass over the tokens and the gaps between them
pub fn record(
    view: &View,
    range: Range<usize>,
    text: &str,
    notes: &Notes,
    gaps: &mut [Gap],
) -> bool {
    let mut found = Vec::with_capacity(range.len());
    let mut at = 0;
    for position in range.clone() {
        let token = view.seen_token(position);
        let rest = &text[at..];
        let start = rest.trim_start_matches([' ', '\n']);
        let space = &rest[..rest.len() - start.len()];
        let content = token.text(view.source);
        if !start.starts_with(content) {
            return false;
        }
        at += space.len() + content.len();
        let newlines = space.matches('\n').count();
        let column = (space.len() - space.rfind('\n').map_or(0, |at| at + 1)) as u32;
        found.push(if newlines == 0 {
            Gap::Spaces(column)
        } else {
            Gap::Line {
                indent: column,
                blank: newlines > 1,
            }
        });
    }
    if !text[at..].trim().is_empty() {
        return false;
    }
    for (position, gap) in range.clone().zip(&mut found) {
        let token = view.seen_token(position);
        if let Gap::Line { indent, blank } = gap {
            // The layout asks for a line break before these where one can already be.
            *blank &= token.is_code() || token.newlines > 1;
            if token.kind == Kind::Directive {
                *indent = 0;
            }
        }
        if token.kind == Kind::Raw {
            *gap = Gap::Written;
        }
    }
    for &position in &notes.separated {
        if let Some(Gap::Line { blank, .. }) = found.get_mut(position - range.start) {
            *blank = true;
        }
    }
    for &position in &notes.outdented {
        if let Some(Gap::Line { indent, .. }) = found.get_mut(position - range.start) {
            *indent = indent.saturating_sub(INDENT.width() as u32);
        }
    }
    for kept in &notes.kept {
        let start = kept.start + 1 - range.start;
        found[start..kept.end - range.start].fill(Gap::Written);
    }
    for (position, gap) in range.zip(found) {
        let slot = &mut gaps[view.seen[position] as usize];
        if *slot == Gap::Written {
            *slot = gap;
        }
    }
    true
}

/// Keeps the tokens in `range` as written, on lines of their own.
pub fn keep(view: &View, range: Range<usize>, gaps: &mut [Gap]) {
    if let Some(position) = range.clone().next() {
        let token = view.seen_token(position);
        gaps[view.seen[position] as usize] = if token.newlines > 0 {
            Gap::Written
        } else {
            Gap::Line {
                indent: 0,
                blank: false,
            }
        };
    }
}

/// Keeps the code between `clang-format off` and `clang-format on` as written.
pub fn keep_disabled(source: &str, tokens: &[Token], gaps: &mut [Gap]) {
    let mut is_off = false;
    for (index, token) in tokens.iter().enumerate() {
        if is_off {
            gaps[index] = Gap::Written;
        }
        if token.is_comment() {
            let content = token.text(source).trim_matches(['/', '*', ' ']);
            if let Some(switch) = content.strip_prefix("clang-format ") {
                match switch.split([' ', ':']).next() {
                    Some("off") => is_off = true,
                    Some("on") => is_off = false,
                    _ => {}
                }
            }
        }
    }
}

/// Keeps the code of a line together if a tool reads a comment that applies to that line.
pub fn keep_covered_lines(source: &str, tokens: &[Token], gaps: &mut [Gap]) {
    let mut follows_mark = false;
    let mut start = 0;
    while start < tokens.len() {
        let end = (start + 1..tokens.len())
            .find(|&index| tokens[index].newlines > 0 && !is_moved(tokens, index))
            .unwrap_or(tokens.len());
        let line = &tokens[start..end];
        let has_code = line.iter().any(|token| token.is_code());
        let has_mark = |marks: &[&str]| {
            line.iter().any(|token| {
                let content = token.text(source);
                token.is_comment() && marks.iter().any(|mark| content.contains(mark))
            })
        };
        if has_code && (follows_mark || has_mark(&LINE_MARKS) || has_mark(&NEXT_LINE_MARKS)) {
            keep_together(tokens, gaps, start + 1..end);
        }
        follows_mark = !has_code && has_mark(&NEXT_LINE_MARKS);
        start = end;
    }
}

// An operator or a brace can come before the comment that ended the line before it.
fn is_moved(tokens: &[Token], index: usize) -> bool {
    tokens
        .get(index + 1)
        .is_some_and(|next| next.start < tokens[index].start)
}

fn keep_together(tokens: &[Token], gaps: &mut [Gap], range: Range<usize>) {
    for index in range {
        let follows_comment = tokens[index - 1].kind == Kind::LineComment;
        if !follows_comment && !is_moved(tokens, index) && matches!(gaps[index], Gap::Line { .. }) {
            let is_apart = tokens[index].start != tokens[index - 1].end;
            gaps[index] = Gap::Spaces(is_apart.into());
        }
    }
}

/// What the comments of linters and coverage tools for their own line contain.
const LINE_MARKS: [&str; 8] = [
    "NOLINT",
    "NOSONAR",
    "COV_EXCL_LINE",
    "COV_EXCL_BR_LINE",
    "COVR_EXCL_LINE",
    "IWYU pragma",
    "//-V",
    "PRQA",
];

/// What the comments that also apply to the next line contain.
const NEXT_LINE_MARKS: [&str; 4] = [
    "NOLINTNEXTLINE",
    "cppcheck-suppress",
    "coverity[",
    "codeql[",
];

/// A line of output, whose last comment can move.
struct Line {
    start: usize,
    /// Where the comment at the end of the line starts.
    comment: Option<usize>,
    /// Whether it only continues the comment at the end of the line before.
    continues: bool,
}

struct Writer<'a> {
    source: &'a str,
    text: String,
    lines: Vec<Line>,
    /// The start of the current line.
    line_start: usize,
}

// code-gauge-allow functionCognitiveComplexity -- one pass over the tokens, whose state every step uses
// code-gauge-allow functionNcss -- one pass over the tokens, whose state every step uses
pub fn write(
    source: &str,
    tokens: &[Token],
    gaps: &[Gap],
    groups: &[Group],
    names: &Names,
    cpp: bool,
) -> String {
    let all: Vec<&str> = tokens
        .iter()
        .filter(|token| token.kind == Kind::Directive)
        .map(|token| token.text(source))
        .collect();
    let hashes = Hashes::new(&all, directives::is_guarded(groups, &all));
    let mut writer = Writer {
        source,
        text: String::with_capacity(source.len() + source.len() / 8),
        lines: Vec::new(),
        line_start: 0,
    };
    writer.start_line(0);
    let mut directive = 0;
    let mut comment_column = None;
    let mut is_blank_delayed = false;
    let mut columns = Columns {
        source,
        position: 0,
        column: 0,
    };
    for (index, &token) in tokens.iter().enumerate() {
        let before = index.checked_sub(1).map(|index| tokens[index]);
        let mut gap = effective_gap(source, before, token, gaps[index]);
        let text = token.text(source);
        let ends_line = tokens.get(index + 1).is_none_or(|next| {
            matches!(
                effective_gap(source, Some(token), *next, gaps[index + 1]),
                Gap::Line { .. }
            ) || gaps[index + 1] == Gap::Written && next.newlines > 0
        });
        let own_line = matches!(gap, Gap::Line { .. });
        let column = (matches!(token.kind, Kind::LineComment | Kind::BlockComment)
            && gaps[index] != Gap::Written)
            .then(|| columns.at(token.start as usize));
        let continues = own_line
            && column.is_some()
            && comment_column == column
            && token.newlines == 1
            && ends_line;
        if let Gap::Line { blank, .. } = &mut gap {
            // A blank line before the comment would detach it from the one that it continues.
            let is_due = *blank || is_blank_delayed;
            *blank = is_due && !continues;
            is_blank_delayed = is_due && continues;
        }
        writer.gap(before, token, gap);
        if continues {
            writer.lines.last_mut().expect("a line is open").continues = true;
        }
        match token.kind {
            Kind::Directive => {
                let printed = if gaps[index] == Gap::Written {
                    directives::Printed {
                        text: text.to_owned(),
                        comment: None,
                    }
                } else {
                    directives::print(text, directive, &hashes, names, cpp)
                };
                directive += 1;
                writer.lines(&printed.text);
                comment_column = None;
                if let Some(comment) = printed.comment {
                    let start = token.end as usize - comment.len();
                    comment_column = Some(columns.at(start));
                    writer.text.push(' ');
                    writer.mark_comment();
                    writer.text.push_str(&comment);
                }
            }
            Kind::LineComment | Kind::BlockComment if let Some(column) = column => {
                if !own_line {
                    let is_trailing = ends_line && !text.contains('\n');
                    if is_trailing && before.is_some() {
                        writer.mark_comment();
                    }
                    // The comments below a brace on a line of its own describe the block.
                    let follows_brace =
                        before.is_some_and(|token| token.newlines > 0 && token.text(source) == "{");
                    comment_column = (is_trailing && !follows_brace).then_some(column);
                } else if !continues {
                    comment_column = None;
                }
                writer.comment(text, column);
            }
            _ => {
                comment_column = None;
                writer.text.push_str(text);
            }
        }
    }
    let Writer { text, lines, .. } = writer;
    let mut text = place_comments(&text, &lines);
    text.truncate(text.trim_end().len());
    if !text.is_empty() {
        text.push('\n');
    }
    text
}

/// The gap that keeps `token` apart from `before` where the layout has too little space.
// code-gauge-allow functionNcss -- the ordered exceptions to a gap
fn effective_gap(source: &str, before: Option<Token>, token: Token, gap: Gap) -> Gap {
    let Some(before) = before else {
        return if gap == Gap::Written && token.newlines > 0 {
            gap
        } else {
            Gap::Spaces(0)
        };
    };
    let Gap::Spaces(spaces) = gap else {
        return if gap == Gap::Written && before.end > token.start {
            Gap::Spaces(1)
        } else {
            gap
        };
    };
    let ends_line =
        |token: Token| matches!(token.kind, Kind::LineComment | Kind::Directive | Kind::Raw);
    if ends_line(before) || matches!(token.kind, Kind::Directive | Kind::Raw) {
        return Gap::Line {
            indent: 0,
            blank: false,
        };
    }
    let (left, right) = (before.text(source), token.text(source));
    let touches = before.end == token.start;
    if touches && matches!((left, right), (">" | "->", ">" | "=" | "==")) {
        // One operator, even if the parser took it for the end of template arguments.
        return Gap::Spaces(0);
    }
    if spaces > 0 {
        return gap;
    }
    let is_joined = match (before.kind, token.kind) {
        (Kind::Word | Kind::Number, Kind::Word | Kind::Number) => true,
        (Kind::Word, Kind::Text) => !touches,
        (Kind::Number, Kind::Punctuation) => right.starts_with('.'),
        (Kind::Text, Kind::Word) => !touches,
        (Kind::Punctuation, Kind::Punctuation) => match (left, right) {
            (">", ">" | "=" | "==") | ("<", "::") => !touches,
            _ => punctuation_length(&format!("{left}{right}")) != left.len() || left == "/",
        },
        (Kind::Punctuation, Kind::LineComment | Kind::BlockComment) => left == "/",
        (Kind::Punctuation, Kind::Number) => left == ".",
        _ => false,
    };
    Gap::Spaces(u32::from(is_joined))
}

/// Finds the columns of ascending positions without reading a long line again for each.
struct Columns<'a> {
    source: &'a str,
    position: usize,
    column: usize,
}

impl Columns<'_> {
    fn at(&mut self, position: usize) -> usize {
        let passed = &self.source[self.position..position];
        self.column = match passed.rfind('\n') {
            Some(end) => columns_after(0, &passed[end + 1..]),
            None => columns_after(self.column, passed),
        };
        self.position = position;
        self.column
    }
}

fn columns(text: &str) -> usize {
    columns_after(0, text)
}

fn columns_after(column: usize, text: &str) -> usize {
    text.chars().fold(column, |column, c| match c {
        '\t' => (column / 8 + 1) * 8,
        _ => column + unicode_width::UnicodeWidthChar::width(c).unwrap_or(0),
    })
}

impl Writer<'_> {
    fn start_line(&mut self, indent: usize) {
        self.line_start = self.text.len();
        self.lines.push(Line {
            start: self.line_start,
            comment: None,
            continues: false,
        });
        self.text.extend(std::iter::repeat_n(' ', indent));
    }

    fn gap(&mut self, before: Option<Token>, token: Token, gap: Gap) {
        match gap {
            Gap::Spaces(count) => self.text.extend(std::iter::repeat_n(' ', count as usize)),
            Gap::Line { indent, blank } => {
                self.text.push('\n');
                if blank {
                    self.start_line(0);
                    self.text.push('\n');
                }
                self.start_line(indent as usize);
            }
            Gap::Written => {
                let start = before.map_or(0, |token| token.end);
                let space = &self.source[start as usize..token.start as usize];
                for line in space.split_inclusive('\n') {
                    self.text.push_str(line);
                    if line.ends_with('\n') {
                        self.start_line(0);
                    }
                }
            }
        }
    }

    /// Writes text whose lines keep their indentation.
    fn lines(&mut self, text: &str) {
        for (index, line) in text.split('\n').enumerate() {
            if index > 0 {
                self.text.push('\n');
                self.start_line(0);
            }
            self.text.push_str(line);
        }
    }

    fn mark_comment(&mut self) {
        self.lines.last_mut().expect("a line is open").comment = Some(self.text.len());
    }

    /// Writes a comment, whose further lines keep their place relative to the first one.
    fn comment(&mut self, text: &str, old_column: usize) {
        if !text.contains('\n') {
            // Measuring the line each time would take quadratic time for many comments on it.
            return self.text.push_str(text.trim_end());
        }
        let new_column = self.text[self.line_start..].width();
        let mut lines = text.lines().map(str::trim_end);
        self.text.push_str(lines.next().unwrap_or_default());
        let has_stars = text
            .lines()
            .skip(1)
            .all(|line| line.trim_start().starts_with('*'));
        for line in lines {
            let content = line.trim_start();
            self.text.push('\n');
            let indent = if has_stars {
                new_column + 1
            } else {
                let old = columns(&line[..line.len() - content.len()]);
                (old + new_column).saturating_sub(old_column)
            };
            self.start_line(if content.is_empty() { 0 } else { indent });
            self.text.push_str(content);
        }
    }
}

/// Puts each comment at the end of a line one space after its code, and the lines that continue it
/// below it.
fn place_comments(text: &str, lines: &[Line]) -> String {
    let mut result = String::with_capacity(text.len());
    let mut column = 0;
    for (index, line) in lines.iter().enumerate() {
        let end = lines.get(index + 1).map_or(text.len(), |line| line.start);
        if let Some(start) = line.comment {
            let code = text[line.start..start].trim_end();
            column = code.width() + 1;
            result.push_str(code);
            result.push(' ');
            result.push_str(&text[start..end]);
        } else if line.continues {
            result.extend(std::iter::repeat_n(' ', column));
            result.push_str(text[line.start..end].trim_start_matches(' '));
        } else {
            result.push_str(&text[line.start..end]);
        }
    }
    result
}
