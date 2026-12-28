//! The printer that fits a document into the line width.
// code-gauge-allow-file fileNcss -- measuring and printing share the command stack and line state

use std::cell::Cell;
use unicode_width::UnicodeWidthStr;

use super::doc::{Doc, Docs, GroupId, Indent, Part, Slice};
use crate::paged::Paged;

pub(super) struct Printed {
    pub text: String,
    /// The comments in printing order.
    pub comments: Vec<usize>,
    pub has_multiline_literal: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Flat,
    Break,
}

#[derive(Clone, Copy, Default)]
struct Indentation {
    levels: usize,
    align: usize,
    /// Whether it is the one of a [`Part::HangingIndent`].
    hangs: bool,
}

#[derive(Clone, Copy)]
enum Item {
    Doc(Doc),
    /// The parts of a concatenation that remain.
    Rest(Slice),
    Fill(Slice),
    Newline,
}

#[derive(Clone, Copy)]
struct Command {
    indentation: Indentation,
    mode: Mode,
    item: Item,
}

impl Command {
    fn with(self, item: Item) -> Self {
        Self { item, ..self }
    }
}

struct Printer<'d> {
    source: &'d str,
    /// The start of each comment, in document order.
    comment_starts: &'d [usize],
    parts: &'d Paged<Part<'d>>,
    breaks: &'d [bool],
    lists: &'d Paged<Doc>,
    width: usize,
    indent: Indent,
    group_modes: Vec<Mode>,
    column: usize,
    /// The indentation of the current line, or of the line that a literal on it started on.
    line: Indentation,
    /// The end of the last literal, before which whitespace is not trimmed.
    trim_limit: usize,
    commands: Vec<Command>,
    scratch: Cell<Vec<(Mode, Item)>>,
    suffixes: Vec<Command>,
    /// What follows the current line.
    after_line: Vec<Command>,
    line_comment_end: Option<usize>,
    /// Whether a hard line in a flat group ended the line that the group was measured on.
    remeasures: bool,
    printed: Printed,
}

/// Prints `root` without recursion, so its depth is not limited.
pub(super) fn print(
    docs: &Docs,
    root: Doc,
    source: &str,
    comment_starts: &[usize],
    width: usize,
    indent: Indent,
) -> Printed {
    let (parts, lists, breaks) = (
        docs.parts.borrow(),
        docs.lists.borrow(),
        docs.breaks.borrow(),
    );
    let mut printer = Printer {
        source,
        comment_starts,
        parts: &parts,
        breaks: &breaks,
        lists: &lists,
        width,
        indent,
        group_modes: vec![Mode::Flat; docs.groups.get() as usize],
        column: 0,
        line: Indentation::default(),
        trim_limit: 0,
        commands: vec![Command {
            indentation: Indentation::default(),
            mode: Mode::Break,
            item: Item::Doc(root),
        }],
        scratch: Cell::default(),
        suffixes: Vec::new(),
        after_line: Vec::new(),
        line_comment_end: None,
        remeasures: false,
        printed: Printed {
            text: String::with_capacity(source.len()),
            comments: Vec::new(),
            has_multiline_literal: false,
        },
    };
    printer.run();
    printer.printed
}

impl Printer<'_> {
    fn run(&mut self) {
        loop {
            let Some(command) = self.commands.pop() else {
                if !self.suffixes.is_empty() {
                    self.release_suffixes();
                } else if !self.after_line.is_empty() {
                    self.commands.extend(self.after_line.drain(..).rev());
                } else {
                    return;
                }
                continue;
            };
            match command.item {
                Item::Doc(doc) => self.part(command, doc),
                Item::Rest(slice) => {
                    let Some((first, rest)) = slice.split_first(self.lists) else {
                        continue;
                    };
                    if rest.start != rest.end {
                        self.commands.push(command.with(Item::Rest(rest)));
                    }
                    self.commands.push(command.with(Item::Doc(first)));
                }
                Item::Fill(slice) => self.fill(command, slice),
                Item::Newline if self.after_line.is_empty() => self.newline(command.indentation),
                Item::Newline => {
                    self.commands.push(command);
                    self.commands.extend(self.after_line.drain(..).rev());
                }
            }
        }
    }

    // code-gauge-allow functionNcss -- one arm per kind of part, each a few lines
    fn part(&mut self, command: Command, doc: Doc) {
        let mut inner = command;
        let part = &self.parts[doc.0 as usize];
        if self.line_comment_end.is_some() && starts_text(part, self.source) {
            self.end_line_comment(command.indentation);
        }
        let content = match part {
            Part::Text(text) => return self.text(text),
            Part::Literal(text) => return self.literal(text),
            &Part::Source {
                start,
                end,
                keep_indent,
            } => return self.source(start as usize, end as usize, keep_indent),
            Part::Line => return self.line(command, " "),
            Part::SoftLine => return self.line(command, ""),
            &Part::HardLine { literal } => return self.hard_line(command, literal),
            &Part::Concat(slice, _) => return self.commands.push(command.with(Item::Rest(slice))),
            &Part::Fill(slice) => return self.fill(command, slice),
            &Part::Conditional(slice) => return self.push_state(command, slice),
            &Part::WrapIfFits {
                content,
                wrapped,
                otherwise,
            } => self.wrap_if_fits(&mut inner, [content, wrapped, otherwise], None),
            &Part::NextLineIfFits {
                content,
                wrapped,
                next_line,
            } => self.wrap_if_fits(&mut inner, [content, wrapped, content], Some(next_line)),
            &Part::MoveBelow {
                head,
                with_rest,
                below,
                otherwise,
            } => self.move_below(command.indentation, head, with_rest, [below, otherwise]),
            &Part::IfFitsBelow {
                head,
                below,
                otherwise,
            } => self.choose_below(head, command.indentation, [below, otherwise]),
            &Part::Flat(content) => {
                inner.mode = Mode::Flat;
                self.remeasures = false;
                content
            }
            &Part::LineSuffix(content) => {
                return self.suffixes.push(command.with(Item::Doc(content)));
            }
            Part::FreshLine | Part::LineSuffixBoundary => return self.boundary(command, part),
            &Part::AfterLine(content) => return self.hold_until_line_end(content),
            Part::Margin => return self.margin(),
            Part::BreakParent => return,
            Part::LineCommentEnd => {
                return self.line_comment_end = Some(self.printed.text.len());
            }
            &Part::Group {
                content,
                id,
                broken,
            } => {
                inner.mode = self.start_group(command, content, id, broken);
                content
            }
            &Part::Comment(index, content) => return self.comment(command, index, content),
            &Part::IfBreak {
                group,
                broken,
                flat,
            } => self.branch(group, command.mode, broken, flat),
            &(Part::Indent(content)
            | Part::IndentIfBreak(_, content)
            | Part::Align(_, content)
            | Part::AlignHere(content)
            | Part::HangingIndent(content)
            | Part::DedentToRoot(content)) => {
                self.indent(&mut inner.indentation, command.mode, part);
                content
            }
        };
        self.commands.push(inner.with(Item::Doc(content)));
    }

    fn hard_line(&mut self, command: Command, literal: bool) {
        self.printed.has_multiline_literal |= literal;
        self.remeasures |= command.mode == Mode::Flat;
        self.break_line(command);
    }

    fn boundary(&mut self, command: Command, part: &Part) {
        if !self.suffixes.is_empty() || matches!(part, Part::FreshLine) && !self.is_at_start() {
            self.break_line(command);
        }
    }

    fn wrap_if_fits(
        &self,
        command: &mut Command,
        [content, wrapped, otherwise]: [Doc; 3],
        next_line: Option<Doc>,
    ) -> Doc {
        if self.fits_flat(*command, content, next_line.is_some()) {
            command.mode = Mode::Flat;
            content
        } else if self.fits_below(next_line.unwrap_or(content), command.indentation, false) {
            wrapped
        } else {
            otherwise
        }
    }

    fn hold_until_line_end(&mut self, content: Doc) {
        self.after_line.push(Command {
            indentation: self.line,
            mode: Mode::Break,
            item: Item::Doc(content),
        });
    }

    fn comment(&mut self, command: Command, index: u32, content: Doc) {
        if self.suffixes.is_empty() {
            self.printed.comments.push(index as usize);
            self.end_line_comment(command.indentation);
            self.commands.push(command.with(Item::Doc(content)));
        } else {
            // Queue the original command again so its index follows the waiting comments.
            self.trim();
            self.commands.push(command);
            self.break_line(command);
        }
    }

    fn push_state(&mut self, command: Command, slice: Slice) {
        let chosen = self.choose_state(command, slice);
        self.remeasures = false;
        self.commands.push(chosen);
    }

    /// Changes `indentation` as `part` does for its content.
    fn indent(&self, indentation: &mut Indentation, mode: Mode, part: &Part) {
        match *part {
            Part::Indent(_) => indentation.levels += 1,
            Part::IndentIfBreak(id, _) => {
                let breaks = self.mode_of(Some(id), mode) == Mode::Break;
                indentation.levels += usize::from(breaks);
            }
            Part::Align(width, _) => indentation.align += width as usize,
            Part::AlignHere(_) => {
                let base = indentation.levels * self.indent.width();
                indentation.align = self.column.saturating_sub(base);
            }
            Part::HangingIndent(_) => *indentation = self.hanging_indentation(*indentation),
            Part::DedentToRoot(_) => *indentation = Indentation::default(),
            _ => {}
        }
    }

    /// The indentation of what hangs from the current line: one level deeper than the line if it has
    /// code already. The documents around can have levels that no line shows. What starts on the
    /// last line of something that hangs is as deep as that, so that several in a row line up.
    fn hanging_indentation(&self, surrounding: Indentation) -> Indentation {
        let mut indentation = if self.is_at_start() {
            surrounding
        } else {
            let line = self.line;
            Indentation {
                levels: line.levels + usize::from(!line.hangs),
                ..line
            }
        };
        indentation.hangs = true;
        indentation
    }

    fn is_at_start(&self) -> bool {
        let text = self.printed.text.trim_end_matches([' ', '\t']);
        text.is_empty() || text.ends_with('\n')
    }

    fn text(&mut self, text: &str) {
        self.printed.text.push_str(text);
        self.column += text_width(text);
    }

    fn source(&mut self, mut start: usize, end: usize, keep_indent: bool) {
        let first = self.comment_starts.partition_point(|&at| at < start);
        let last = self.comment_starts.partition_point(|&at| at < end);
        self.printed.comments.extend(first..last);
        let source = self.source;
        if keep_indent {
            let before = source[..start].trim_end_matches([' ', '\t']);
            let printed = self.printed.text.trim_end_matches([' ', '\t']);
            if before.ends_with('\n') && printed.ends_with('\n') {
                self.trim();
                self.column = 0;
                start = before.len();
            }
        }
        self.literal(&source[start..end]);
    }

    fn line(&mut self, command: Command, flat: &str) {
        if command.mode == Mode::Break {
            return self.break_line(command);
        }
        self.printed.text.push_str(flat);
        self.column += flat.len();
    }

    /// Starts a line for code or a comment if a comment reaches the end of this line.
    fn end_line_comment(&mut self, indentation: Indentation) {
        let end = self.line_comment_end.take();
        if end.is_some_and(|end| !self.printed.text[end..].contains('\n')) {
            self.newline(indentation);
        }
    }

    /// Ends the line after the suffixes that wait for its end.
    fn break_line(&mut self, command: Command) {
        self.commands.push(command.with(Item::Newline));
        self.release_suffixes();
    }

    fn release_suffixes(&mut self) {
        self.commands.extend(self.suffixes.drain(..).rev());
    }

    fn start_group(
        &mut self,
        command: Command,
        content: Doc,
        id: Option<GroupId>,
        broken: bool,
    ) -> Mode {
        let fits = !broken && self.fits_flat(command, content, false);
        let mode = if fits { Mode::Flat } else { Mode::Break };
        self.remeasures = false;
        if let Some(id) = id {
            self.group_modes[id.position()] = mode;
        }
        mode
    }

    fn literal(&mut self, text: &str) {
        self.printed.text.push_str(text);
        self.trim_limit = self.printed.text.len();
        match text.rsplit_once('\n') {
            Some((_, last)) => {
                self.printed.has_multiline_literal = true;
                self.column = text_width(last);
            }
            None => self.column += text_width(text),
        }
    }

    fn margin(&mut self) {
        self.trim();
        self.column = 0;
    }

    /// Removes the spaces at the end of the text.
    fn trim(&mut self) {
        let text = &mut self.printed.text;
        let kept = text[self.trim_limit..].trim_end_matches([' ', '\t']).len();
        text.truncate(self.trim_limit + kept);
    }

    fn newline(&mut self, indentation: Indentation) {
        self.trim();
        self.line = indentation;
        let text = &mut self.printed.text;
        text.push('\n');
        let (unit, count) = match self.indent {
            Indent::Spaces(width) => (' ', indentation.levels * width),
            Indent::Tabs(_) => ('\t', indentation.levels),
        };
        text.extend(std::iter::repeat_n(unit, count));
        text.extend(std::iter::repeat_n(' ', indentation.align));
        self.column = indentation.levels * self.indent.width() + indentation.align;
    }

    fn mode_of(&self, group: Option<GroupId>, enclosing: Mode) -> Mode {
        group.map_or(enclosing, |id| self.group_modes[id.position()])
    }

    /// The side of an `IfBreak` that applies.
    fn branch(&self, group: Option<GroupId>, enclosing: Mode, broken: Doc, flat: Doc) -> Doc {
        match self.mode_of(group, enclosing) {
            Mode::Break => broken,
            Mode::Flat => flat,
        }
    }

    fn choose_state(&self, command: Command, slice: Slice) -> Command {
        let mut states = slice.docs(self.lists);
        let first = states.next().expect("a conditional group has a state");
        let state = |doc: Doc, mode| Command {
            mode,
            item: Item::Doc(doc),
            ..command
        };
        if !self.breaks[first.0 as usize] && self.fits_flat(command, first, false) {
            return state(first, Mode::Flat);
        }
        let last = states.next_back().unwrap_or(first);
        states
            .map(|doc| state(doc, Mode::Break))
            .find(|&candidate| self.fits(&[candidate], true, false))
            .unwrap_or(state(last, Mode::Break))
    }

    fn fill(&mut self, command: Command, slice: Slice) {
        let mut docs = slice.docs(self.lists);
        let Some(content) = docs.next() else {
            return;
        };
        let with = |doc: Doc, mode| Command {
            mode,
            item: Item::Doc(doc),
            ..command
        };
        let is_flat = command.mode == Mode::Flat && !self.remeasures;
        let fits = |next: &[Command], with_rest| is_flat || self.fits(next, with_rest, true);
        let content_mode = if fits(&[with(content, Mode::Flat)], docs.len() == 0) {
            Mode::Flat
        } else {
            Mode::Break
        };
        if let Some(separator) = docs.next() {
            let separator_mode = match docs.next() {
                Some(next) => {
                    let pair = [next, separator, content].map(|doc| with(doc, Mode::Flat));
                    if content_mode == Mode::Flat && fits(&pair, docs.len() == 0) {
                        Mode::Flat
                    } else {
                        Mode::Break
                    }
                }
                None => content_mode,
            };
            self.commands.push(command.with(Item::Fill(Slice {
                start: (slice.start + 2).min(slice.end),
                ..slice
            })));
            self.commands.push(with(separator, separator_mode));
        }
        self.commands.push(with(content, content_mode));
    }

    /// Whether `next`, a stack whose last command comes first, fits in the rest of the line up
    /// to the first line break after it. `with_rest` also measures what follows `next`, and
    /// `must_be_flat` rejects anything in `next` that breaks.
    fn fits(&self, next: &[Command], with_rest: bool, must_be_flat: bool) -> bool {
        self.fits_from(self.column, next, with_rest, must_be_flat)
    }

    /// Whether `content` of `command` fits here without line breaks.
    fn fits_flat(&self, command: Command, content: Doc, must_be_flat: bool) -> bool {
        let flat = Command {
            mode: Mode::Flat,
            item: Item::Doc(content),
            ..command
        };
        command.mode == Mode::Flat && !self.remeasures || self.fits(&[flat], true, must_be_flat)
    }

    fn move_below(
        &self,
        indentation: Indentation,
        head: Doc,
        with_rest: bool,
        [below, otherwise]: [Doc; 2],
    ) -> Doc {
        if self.fits_below(head, indentation, with_rest)
            && !self.fits_at(self.column + 1, head, indentation, with_rest)
        {
            below
        } else {
            otherwise
        }
    }

    fn choose_below(
        &self,
        head: Doc,
        indentation: Indentation,
        [below, otherwise]: [Doc; 2],
    ) -> Doc {
        let column = indentation.levels * self.indent.width() + indentation.align;
        if self.fits_at(column, head, indentation, true) {
            below
        } else {
            otherwise
        }
    }

    fn fits_below(&self, content: Doc, indentation: Indentation, with_rest: bool) -> bool {
        let column = (indentation.levels + 1) * self.indent.width() + indentation.align;
        self.fits_at(column, content, indentation, with_rest)
    }

    fn fits_at(
        &self,
        column: usize,
        content: Doc,
        indentation: Indentation,
        with_rest: bool,
    ) -> bool {
        let flat = Command {
            indentation,
            mode: Mode::Flat,
            item: Item::Doc(content),
        };
        self.fits_from(column, &[flat], with_rest, true)
    }

    fn fits_from(
        &self,
        column: usize,
        next: &[Command],
        with_rest: bool,
        must_be_flat: bool,
    ) -> bool {
        // Measuring a wrap can itself measure another layout. Each active probe owns its stack.
        let mut stack = self.scratch.take();
        stack.extend(next.iter().map(|command| (command.mode, command.item)));
        let fits = self.probe(
            column,
            next.first().map(|c| c.indentation),
            with_rest,
            must_be_flat,
            &mut stack,
        );
        stack.clear();
        self.scratch.set(stack);
        fits
    }

    // code-gauge-allow functionNcss -- one loop over a stack, whose state the arms share
    // code-gauge-allow functionCognitiveComplexity -- one loop over a stack, whose state the arms share
    fn probe(
        &self,
        column: usize,
        mut indentation: Option<Indentation>,
        with_rest: bool,
        mut must_be_flat: bool,
        stack: &mut Vec<(Mode, Item)>,
    ) -> bool {
        let Some(mut remaining) = self.width.checked_sub(column) else {
            return false;
        };
        let mut has_suffix = !self.suffixes.is_empty();
        let mut rest = if with_rest { self.commands.len() } else { 0 };
        loop {
            let Some((mode, item)) = stack.pop() else {
                if rest == 0 {
                    return true;
                }
                rest -= 1;
                must_be_flat = false;
                indentation = Some(self.commands[rest].indentation);
                stack.push((self.commands[rest].mode, self.commands[rest].item));
                continue;
            };
            let doc = match item {
                Item::Doc(doc) => doc,
                Item::Rest(slice) | Item::Fill(slice) => {
                    if let Some((first, rest)) = slice.split_first(self.lists) {
                        stack.push((mode, Item::Rest(rest)));
                        stack.push((mode, Item::Doc(first)));
                    }
                    continue;
                }
                Item::Newline => return true,
            };
            if mode == Mode::Break {
                let options = match self.parts[doc.0 as usize] {
                    Part::WrapIfFits {
                        content,
                        wrapped,
                        otherwise,
                    } => Some((content, wrapped, otherwise)),
                    Part::NextLineIfFits {
                        content,
                        wrapped,
                        next_line,
                    } => Some((next_line, wrapped, content)),
                    _ => None,
                };
                if let Some((below, wrapped, otherwise)) = options {
                    let wraps = self.fits_below(below, indentation.unwrap_or_default(), false);
                    stack.push((mode, Item::Doc(if wraps { wrapped } else { otherwise })));
                    continue;
                }
            }
            let used = match self.measure(doc, mode, has_suffix, must_be_flat) {
                Measured::Width(width) => width,
                Measured::LineEnd(width) => return width <= remaining,
                Measured::Breaks => return false,
                Measured::Suffix => {
                    has_suffix = true;
                    0
                }
                Measured::Contents(mode, item) => {
                    stack.push((mode, item));
                    0
                }
            };
            let Some(left) = remaining.checked_sub(used) else {
                return false;
            };
            remaining = left;
        }
    }

    // code-gauge-allow functionNcss -- one arm per kind of part, each an expression
    fn measure(&self, doc: Doc, mode: Mode, has_suffix: bool, must_be_flat: bool) -> Measured {
        let contents = |doc| Measured::Contents(mode, Item::Doc(doc));
        match &self.parts[doc.0 as usize] {
            Part::Text(text) => Measured::Width(text_width(text)),
            Part::Literal(text) => measure_literal(text, must_be_flat),
            &Part::Source { start, end, .. } => {
                measure_literal(&self.source[start as usize..end as usize], must_be_flat)
            }
            Part::HardLine { .. } | Part::FreshLine if must_be_flat => Measured::Breaks,
            Part::HardLine { .. } | Part::FreshLine => Measured::LineEnd(0),
            Part::Line | Part::SoftLine if mode == Mode::Break => Measured::LineEnd(0),
            Part::LineSuffixBoundary if has_suffix => Measured::LineEnd(0),
            Part::Line => Measured::Width(1),
            Part::SoftLine
            | Part::BreakParent
            | Part::LineSuffixBoundary
            | Part::AfterLine(_)
            | Part::Margin
            | Part::LineCommentEnd => Measured::Width(0),
            Part::LineSuffix(_) => Measured::Suffix,
            &Part::Concat(slice, _) | &Part::Fill(slice) => {
                Measured::Contents(mode, Item::Rest(slice))
            }
            &Part::Group { broken: true, .. } if must_be_flat => Measured::Breaks,
            &Part::Group {
                content,
                broken: true,
                ..
            } => Measured::Contents(Mode::Break, Item::Doc(content)),
            &Part::Conditional(slice) => contents(match mode {
                Mode::Flat => self.lists[slice.start as usize],
                Mode::Break => self.lists[slice.end as usize - 1],
            }),
            &Part::Flat(content) => Measured::Contents(Mode::Flat, Item::Doc(content)),
            &Part::IfBreak {
                group,
                broken,
                flat,
            } => contents(self.branch(group, mode, broken, flat)),
            &(Part::Group { content, .. }
            | Part::Comment(_, content)
            | Part::WrapIfFits { content, .. }
            | Part::NextLineIfFits { content, .. }
            | Part::MoveBelow { below: content, .. }
            | Part::IfFitsBelow { below: content, .. }
            | Part::Indent(content)
            | Part::Align(_, content)
            | Part::AlignHere(content)
            | Part::DedentToRoot(content)
            | Part::HangingIndent(content)
            | Part::IndentIfBreak(_, content)) => contents(content),
        }
    }
}

fn starts_text(part: &Part, source: &str) -> bool {
    let text = match part {
        Part::Text(text) | Part::Literal(text) => text.as_ref(),
        &Part::Source { start, end, .. } => &source[start as usize..end as usize],
        _ => return false,
    };
    !text.is_empty() && !text.starts_with('\n')
}

/// What a part adds to the line that `Printer::fits` measures.
enum Measured {
    Width(usize),
    /// The line ends after this width.
    LineEnd(usize),
    /// The part cannot be flat.
    Breaks,
    /// The part waits for the end of the line.
    Suffix,
    Contents(Mode, Item),
}

fn measure_literal(text: &str, must_be_flat: bool) -> Measured {
    match text.split_once('\n') {
        Some(_) if must_be_flat => Measured::Breaks,
        Some((first, _)) => Measured::LineEnd(text_width(first)),
        None => Measured::Width(text_width(text)),
    }
}

pub(super) fn text_width(text: &str) -> usize {
    if text.is_ascii() {
        text.len()
    } else {
        text.width()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Prints what `build` makes within 10 columns.
    fn printed(indent: Indent, build: impl FnOnce(&Docs<'static>) -> Doc) -> String {
        let docs = Docs::new();
        let root = build(&docs);
        print(&docs, root, "", &[], 10, indent).text
    }

    #[test]
    fn conditional_group_takes_the_first_state_that_fits() {
        let call = |name: &'static str| {
            printed(Indent::Spaces(2), |d| {
                let body = d.indent(d.concat([d.hard_line(), d.text("x")]));
                let hugged = d.concat([
                    d.text(name),
                    d.text("({"),
                    body,
                    d.hard_line(),
                    d.text("})"),
                ]);
                let expanded = d.concat([
                    d.text(name),
                    d.text("("),
                    d.indent(d.concat([d.hard_line(), d.text("{ x }")])),
                    d.hard_line(),
                    d.text(")"),
                ]);
                let flat = d.concat([d.text(name), d.text("({ x })")]);
                d.conditional_group([flat, hugged, expanded])
            })
        };
        assert_eq!(call("abc"), "abc({ x })");
        assert_eq!(call("abcdef"), "abcdef({\n  x\n})");
        assert_eq!(call("abcdefghi"), "abcdefghi(\n  { x }\n)");
    }

    #[test]
    fn alignment_follows_tabs() {
        let text = printed(Indent::Tabs(4), |d| {
            let arguments = d.concat([d.text("a,"), d.line(), d.text("b")]);
            let call = d.concat([d.text("f("), d.align_here(arguments), d.text(")")]);
            d.indent(d.concat([d.hard_line(), d.broken_group(call)]))
        });
        assert_eq!(text, "\n\tf(a,\n\t  b)");
    }

    #[test]
    fn line_suffix_waits_for_the_line_break_and_takes_no_width() {
        let text = printed(Indent::Spaces(2), |d| {
            let comment = d.line_suffix(d.text(" // long comment"));
            let list = d.concat([d.text("a"), comment, d.text(","), d.line(), d.text("b")]);
            d.concat([d.group(list), d.line_suffix_boundary(), d.text("c")])
        });
        assert_eq!(text, "a, b // long comment\nc");
    }

    #[test]
    fn literal_keeps_its_trailing_whitespace_and_wide_characters_take_two_columns() {
        let text = printed(Indent::Spaces(2), |d| {
            let words = ["日本", "語", "字"].map(|word| d.text(word));
            let words = d.join(d.line(), words);
            d.concat([
                d.literal("`a \nb "),
                d.hard_line(),
                d.fill([words]),
                d.hard_line(),
            ])
        });
        assert_eq!(text, "`a \nb \n日本 語 字\n");
        assert_eq!(text_width("日本語"), 6);
    }

    #[test]
    fn group_ids_carry_the_mode_of_an_earlier_group() {
        let text = |name: &'static str| {
            printed(Indent::Spaces(2), |d| {
                let id = d.group_id();
                let head = d.group_with_id(id, d.concat([d.text(name), d.line(), d.text("=")]));
                let body = d.concat([d.hard_line(), d.text("v")]);
                d.concat([head, d.indent_if_group_breaks(id, body)])
            })
        };
        assert_eq!(text("abc"), "abc =\nv");
        assert_eq!(text("abcdefghi"), "abcdefghi\n=\n  v");
    }
}
