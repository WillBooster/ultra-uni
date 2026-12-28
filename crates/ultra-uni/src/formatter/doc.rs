//! The document that a formatter builds.
//!
//! [`Docs`] owns every part of a document, and a [`Doc`] is a small copyable handle to one, so a
//! document can appear in several alternatives of [`Docs::conditional_group`] at no cost.
//! Builders take `&self`, so calls nest: `d.group(d.indent(d.text("a")))`.

use std::{
    borrow::Cow,
    cell::{Cell, RefCell},
    num::NonZeroU32,
    ops::Range,
};

use super::printer::text_width;
use crate::paged::Paged;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Doc(pub(super) u32);

/// Names a group so that content outside it can depend on whether it broke.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct GroupId(NonZeroU32);

impl GroupId {
    pub(super) fn position(self) -> usize {
        self.0.get() as usize - 1
    }
}

#[derive(Clone, Copy)]
pub(super) struct Slice {
    pub start: u32,
    pub end: u32,
}

impl Slice {
    pub fn docs(
        self,
        list: &Paged<Doc>,
    ) -> impl ExactSizeIterator<Item = Doc> + DoubleEndedIterator + '_ {
        (self.start..self.end).map(|index| list[index as usize])
    }

    pub fn split_first(self, list: &Paged<Doc>) -> Option<(Doc, Slice)> {
        if self.start == self.end {
            return None;
        }
        let rest = Slice {
            start: self.start + 1,
            ..self
        };
        Some((list[self.start as usize], rest))
    }
}

#[derive(Clone)]
pub(super) enum Part<'a> {
    Text(Cow<'a, str>),
    /// Text printed exactly, whose line breaks take no indentation.
    Literal(Cow<'a, str>),
    /// Source text, including the comments in it.
    Source {
        start: u32,
        end: u32,
        keep_indent: bool,
    },
    /// The comment with this index and its printed form.
    Comment(u32, Doc),
    /// A line break, or in a flat group a space.
    Line,
    /// A line break, or in a flat group nothing.
    SoftLine,
    HardLine {
        literal: bool,
    },
    // EMPTY keeps the variant at three words on wasm32 even when no head is needed.
    Concat(Slice, Doc),
    /// Alternates contents and separators.
    Fill(Slice),
    Group {
        content: Doc,
        id: Option<GroupId>,
        broken: bool,
    },
    Conditional(Slice),
    /// `content` if it fits here, `wrapped` if it fits only on a line of its own one level
    /// deeper, and `otherwise` if it fits nowhere.
    WrapIfFits {
        content: Doc,
        wrapped: Doc,
        otherwise: Doc,
    },
    /// Use `content` itself as a fallback, measuring without its gap on the next line.
    NextLineIfFits {
        content: Doc,
        wrapped: Doc,
        next_line: Doc,
    },
    IfFitsBelow {
        head: Doc,
        below: Doc,
        otherwise: Doc,
    },
    MoveBelow {
        head: Doc,
        with_rest: bool,
        below: Doc,
        otherwise: Doc,
    },
    /// Contents whose groups stay flat.
    Flat(Doc),
    Indent(Doc),
    Align(u32, Doc),
    AlignHere(Doc),
    DedentToRoot(Doc),
    HangingIndent(Doc),
    IfBreak {
        group: Option<GroupId>,
        broken: Doc,
        flat: Doc,
    },
    IndentIfBreak(GroupId, Doc),
    LineSuffix(Doc),
    LineSuffixBoundary,
    AfterLine(Doc),
    Margin,
    FreshLine,
    /// The end of a comment that nothing can follow on its line.
    LineCommentEnd,
    BreakParent,
}

// A large layout can hold over a million parts. An extra optional Doc in even
// one variant makes every part two words larger.
#[cfg(target_arch = "wasm32")]
const _: () = assert!(size_of::<Part>() <= 16);

/// Parts that every document shares, at their positions in `Docs::parts`.
const EMPTY: Doc = Doc(0);
const SPACE: Doc = Doc(1);
const LINE: Doc = Doc(2);
const SOFT_LINE: Doc = Doc(3);
const HARD_LINE: Doc = Doc(4);
const BREAK_PARENT: Doc = Doc(5);

pub struct Docs<'a> {
    pub(super) parts: RefCell<Paged<Part<'a>>>,
    /// Whether each part forces the groups around it to break.
    pub(super) breaks: RefCell<Vec<bool>>,
    /// The texts of one ASCII character, which repeat most.
    characters: [Cell<Option<Doc>>; 128],
    pub(super) lists: RefCell<Paged<Doc>>,
    pub(super) groups: Cell<u32>,
}

impl<'a> Docs<'a> {
    pub(super) fn new() -> Self {
        let docs = Self {
            parts: RefCell::default(),
            breaks: RefCell::default(),
            characters: [const { Cell::new(None) }; 128],
            lists: RefCell::default(),
            groups: Cell::new(0),
        };
        let shared = [
            (docs.concat([]), EMPTY),
            (docs.text(" "), SPACE),
            (docs.add(Part::Line, false), LINE),
            (docs.add(Part::SoftLine, false), SOFT_LINE),
            (docs.add(Part::HardLine { literal: false }, true), HARD_LINE),
            (docs.add(Part::BreakParent, true), BREAK_PARENT),
        ];
        debug_assert!(shared.iter().all(|(doc, position)| doc == position));
        docs
    }

    fn add(&self, part: Part<'a>, breaks: bool) -> Doc {
        let mut parts = self.parts.borrow_mut();
        parts.push(part);
        self.breaks.borrow_mut().push(breaks);
        Doc(parts.len() as u32 - 1)
    }

    fn list(&self, docs: &[Doc]) -> (Slice, bool) {
        let forced = self.breaks.borrow();
        let breaks = docs.iter().any(|doc| forced[doc.0 as usize]);
        let mut lists = self.lists.borrow_mut();
        let start = lists.len() as u32;
        for &doc in docs {
            lists.push(doc);
        }
        let end = lists.len() as u32;
        (Slice { start, end }, breaks)
    }

    /// How many documents there are, which tells how much memory they take.
    pub fn count(&self) -> usize {
        self.parts.borrow().len()
    }

    /// Whether `doc` makes the groups around it break, as a hard line does.
    pub fn forces_break(&self, doc: Doc) -> bool {
        self.breaks.borrow()[doc.0 as usize]
    }

    /// Whether `doc` has a place to break a line.
    pub fn has_line(&self, doc: Doc) -> bool {
        let (parts, lists) = (self.parts.borrow(), self.lists.borrow());
        let mut stack = vec![doc];
        while let Some(doc) = stack.pop() {
            match &parts[doc.0 as usize] {
                Part::Line | Part::SoftLine | Part::HardLine { .. } => return true,
                &(Part::Concat(slice, _) | Part::Fill(slice) | Part::Conditional(slice)) => {
                    stack.extend(slice.docs(&lists));
                }
                &(Part::Group { content, .. }
                | Part::Comment(_, content)
                | Part::Indent(content)
                | Part::Align(_, content)
                | Part::IndentIfBreak(_, content)) => stack.push(content),
                _ => {}
            }
        }
        false
    }

    /// Whether `doc` has no forced break and takes at most `width` columns on one line.
    // code-gauge-allow functionNcss -- one loop over a stack with one arm per kind of part
    pub fn is_within(&self, doc: Doc, width: usize) -> bool {
        let (parts, lists) = (self.parts.borrow(), self.lists.borrow());
        let mut left = width;
        let mut stack = vec![doc];
        while let Some(doc) = stack.pop() {
            if self.forces_break(doc) {
                return false;
            }
            let used = match &parts[doc.0 as usize] {
                Part::Text(text) | Part::Literal(text) if text.contains('\n') => return false,
                Part::Text(text) | Part::Literal(text) => text_width(text),
                Part::Source { start, end, .. } => (end - start) as usize,
                Part::Line => 1,
                &(Part::Concat(slice, _) | Part::Fill(slice)) => {
                    // A part takes no width only if it is a mark, so this ends soon.
                    stack.extend(slice.docs(&lists).rev());
                    0
                }
                &Part::Conditional(slice) => {
                    stack.push(lists[slice.start as usize]);
                    0
                }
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
                | Part::Flat(content)
                | Part::LineSuffix(content)
                | Part::IndentIfBreak(_, content)
                | Part::IfBreak { flat: content, .. }) => {
                    stack.push(content);
                    0
                }
                Part::SoftLine
                | Part::HardLine { .. }
                | Part::FreshLine
                | Part::AfterLine(_)
                | Part::Margin
                | Part::LineSuffixBoundary
                | Part::LineCommentEnd
                | Part::BreakParent => 0,
            };
            let Some(rest) = left.checked_sub(used) else {
                return false;
            };
            left = rest;
        }
        true
    }

    pub fn empty(&self) -> Doc {
        EMPTY
    }

    /// Text without line breaks. Text that has one is printed like [`Docs::literal`].
    pub fn text(&self, text: impl Into<Cow<'a, str>>) -> Doc {
        let text = text.into();
        if text.contains('\n') {
            return self.literal(text);
        }
        let shared = match text.as_bytes() {
            [byte] => self.characters.get(usize::from(*byte)),
            _ => None,
        };
        if let Some(doc) = shared.and_then(Cell::get) {
            return doc;
        }
        let doc = self.add(Part::Text(text), false);
        if let Some(shared) = shared {
            shared.set(Some(doc));
        }
        doc
    }

    /// Text printed exactly, such as a multi-line string. A line break in it breaks the groups
    /// around it.
    pub fn literal(&self, text: impl Into<Cow<'a, str>>) -> Doc {
        let text = text.into();
        let breaks = text.contains('\n');
        self.add(Part::Literal(text), breaks)
    }

    /// Like [`Docs::literal`], but the groups around it stay flat when its first line fits.
    pub fn hugged_literal(&self, text: impl Into<Cow<'a, str>>) -> Doc {
        self.add(Part::Literal(text.into()), false)
    }

    /// The source text of `range` as written. The comments in it count as printed.
    pub(super) fn source(&self, range: Range<usize>, breaks: bool) -> Doc {
        self.source_range(range, breaks, false)
    }

    pub(super) fn source_range(&self, range: Range<usize>, breaks: bool, keep_indent: bool) -> Doc {
        self.add(
            Part::Source {
                start: range.start as u32,
                end: range.end as u32,
                keep_indent,
            },
            breaks,
        )
    }

    pub(super) fn comment_mark(&self, index: usize, content: Doc) -> Doc {
        let breaks = self.forces_break(content);
        self.add(Part::Comment(index as u32, content), breaks)
    }

    pub(super) fn line_comment_end(&self) -> Doc {
        self.add(Part::LineCommentEnd, false)
    }

    pub fn space(&self) -> Doc {
        SPACE
    }

    /// A space, or a line break when the group breaks.
    pub fn line(&self) -> Doc {
        LINE
    }

    /// Nothing, or a line break when the group breaks. Before another line it prints a blank
    /// line, but only in a broken group.
    pub fn soft_line(&self) -> Doc {
        SOFT_LINE
    }

    /// A line break that also breaks the groups around it.
    pub fn hard_line(&self) -> Doc {
        HARD_LINE
    }

    /// A hard line whose line ending contributes to a literal's value.
    pub fn literal_line(&self) -> Doc {
        self.add(Part::HardLine { literal: true }, true)
    }

    pub(super) fn concat_iter(&self, docs: impl Iterator<Item = Doc>) -> Doc {
        self.concat(docs.collect::<Vec<_>>())
    }

    pub fn concat(&self, docs: impl AsRef<[Doc]>) -> Doc {
        self.concat_with_head(docs, None)
    }

    /// The opening part that a surrounding layout can try to fit on one line.
    pub fn head(&self, doc: Doc) -> Option<Doc> {
        match self.parts.borrow()[doc.0 as usize] {
            Part::Concat(_, head) if head != EMPTY => Some(head),
            _ => None,
        }
    }

    pub fn concat_with_head(&self, docs: impl AsRef<[Doc]>, head: Option<Doc>) -> Doc {
        let (slice, breaks) = self.list(docs.as_ref());
        self.add(Part::Concat(slice, head.unwrap_or(EMPTY)), breaks)
    }

    pub fn prepend(&self, prefix: Doc, value: Doc) -> Doc {
        let head = self.head(value).map(|head| self.concat([prefix, head]));
        self.concat_with_head([prefix, value], head)
    }

    pub fn join(&self, separator: Doc, docs: impl IntoIterator<Item = Doc>) -> Doc {
        let mut parts = Vec::new();
        for doc in docs {
            if !parts.is_empty() {
                parts.push(separator);
            }
            parts.push(doc);
        }
        self.concat(parts)
    }

    /// Puts as many contents on each line as fit. `docs` alternates contents and separators, and
    /// each separator breaks only when the content after it does not fit. What follows the fill
    /// on the same line has to fit too.
    pub fn fill(&self, docs: impl AsRef<[Doc]>) -> Doc {
        let (slice, breaks) = self.list(docs.as_ref());
        self.add(Part::Fill(slice), breaks)
    }

    /// Prints flat if that fits, and otherwise breaks every line directly in it.
    pub fn group(&self, content: Doc) -> Doc {
        self.add_group(content, None, false)
    }

    /// Prints on one line whether or not it fits, except for what a forced break in it breaks.
    pub fn flat(&self, content: Doc) -> Doc {
        self.add(Part::Flat(content), self.forces_break(content))
    }

    pub fn broken_group(&self, content: Doc) -> Doc {
        self.add_group(content, None, true)
    }

    pub fn group_id(&self) -> GroupId {
        let count = self.groups.get() + 1;
        self.groups.set(count);
        GroupId(NonZeroU32::new(count).expect("a count is positive"))
    }

    pub fn group_with_id(&self, id: GroupId, content: Doc) -> Doc {
        self.add_group(content, Some(id), false)
    }

    fn add_group(&self, content: Doc, id: Option<GroupId>, broken: bool) -> Doc {
        let broken = broken || self.forces_break(content);
        self.add(
            Part::Group {
                content,
                id,
                broken,
            },
            broken,
        )
    }

    /// Prints the first of `states` that fits: the first one flat, the others with their own
    /// lines broken but the groups in them flat where possible, and the last one regardless. A
    /// forced break in a state does not break the groups around this one.
    pub fn conditional_group(&self, states: impl AsRef<[Doc]>) -> Doc {
        let (slice, _) = self.list(states.as_ref());
        assert!(slice.start < slice.end, "a conditional group has a state");
        self.add(Part::Conditional(slice), false)
    }

    /// Puts `content` on a line of its own in parentheses if it fits there but not here, and
    /// prints `otherwise` if it fits nowhere.
    pub fn wrap_if_fits(&self, content: Doc, otherwise: Doc) -> Doc {
        let body = self.indent(self.concat([self.hard_line(), content]));
        let wrapped = self.concat([self.text("("), body, self.hard_line(), self.text(")")]);
        let part = Part::WrapIfFits {
            content,
            wrapped,
            otherwise,
        };
        self.add(part, self.forces_break(content))
    }

    /// `content` after `gap` if it fits here, and otherwise on the next line one level deeper if it
    /// fits there.
    pub fn next_line_if_fits(&self, gap: Doc, content: Doc) -> Doc {
        let here = self.concat([gap, content]);
        let part = Part::NextLineIfFits {
            content: here,
            wrapped: self.indent(self.concat([HARD_LINE, content])),
            next_line: content,
        };
        self.add(part, self.forces_break(content))
    }

    /// Move a space-separated value down one line when only there its head fits.
    /// Measure what follows too when the head is the whole value.
    pub fn move_below(&self, head: Doc, with_rest: bool, below: Doc, otherwise: Doc) -> Doc {
        let part = Part::MoveBelow {
            head,
            with_rest,
            below,
            otherwise,
        };
        self.add(part, self.forces_break(below))
    }

    /// Prints `below` if `head` and what follows it fit on a line without further indentation.
    pub fn if_fits_below(&self, head: Doc, below: Doc, otherwise: Doc) -> Doc {
        let part = Part::IfFitsBelow {
            head,
            below,
            otherwise,
        };
        self.add(part, self.forces_break(below))
    }

    pub fn indent(&self, content: Doc) -> Doc {
        self.add(Part::Indent(content), self.forces_break(content))
    }

    /// Indents by `width` spaces, whatever the language's indentation is.
    pub fn align(&self, width: usize, content: Doc) -> Doc {
        let breaks = self.forces_break(content);
        self.add(Part::Align(width as u32, content), breaks)
    }

    /// Indents to the column where `content` starts.
    pub fn align_here(&self, content: Doc) -> Doc {
        self.add(Part::AlignHere(content), self.forces_break(content))
    }

    pub fn dedent_to_root(&self, content: Doc) -> Doc {
        self.add(Part::DedentToRoot(content), self.forces_break(content))
    }

    /// Indents `content` unless it starts a line, so that its later lines are deeper than that one.
    pub fn hanging_indent(&self, content: Doc) -> Doc {
        self.add(Part::HangingIndent(content), self.forces_break(content))
    }

    /// `broken` if the enclosing group breaks, `flat` otherwise. A hard line in either one
    /// forces the break.
    pub fn if_break(&self, broken: Doc, flat: Doc) -> Doc {
        self.add_if_break(None, broken, flat)
    }

    /// Like [`Docs::if_break`] for the group `id`, which must be printed earlier.
    pub fn if_group_breaks(&self, id: GroupId, broken: Doc, flat: Doc) -> Doc {
        self.add_if_break(Some(id), broken, flat)
    }

    fn add_if_break(&self, group: Option<GroupId>, broken: Doc, flat: Doc) -> Doc {
        let breaks = self.forces_break(broken) || self.forces_break(flat);
        self.add(
            Part::IfBreak {
                group,
                broken,
                flat,
            },
            breaks,
        )
    }

    /// Indents `content` if the group `id`, which must be printed earlier, breaks.
    pub fn indent_if_group_breaks(&self, id: GroupId, content: Doc) -> Doc {
        let breaks = self.forces_break(content);
        self.add(Part::IndentIfBreak(id, content), breaks)
    }

    /// Holds `content` back until just before the next line break, as a comment at the end of a
    /// line needs. It takes no width.
    pub fn line_suffix(&self, content: Doc) -> Doc {
        self.add(Part::LineSuffix(content), self.forces_break(content))
    }

    /// Holds `content`, which starts with a line break, back until the current line ends, after its
    /// line suffixes, as the body of a heredoc needs. It is indented like the current line.
    pub fn after_line(&self, content: Doc) -> Doc {
        self.add(Part::AfterLine(content), false)
    }

    /// Removes the indentation before it.
    pub fn margin(&self) -> Doc {
        self.add(Part::Margin, false)
    }

    /// Breaks the line here unless it is at its start, and the groups around it.
    pub fn fresh_line(&self) -> Doc {
        self.add(Part::FreshLine, true)
    }

    /// Breaks the line here if a line suffix is waiting.
    pub fn line_suffix_boundary(&self) -> Doc {
        self.add(Part::LineSuffixBoundary, false)
    }

    /// Breaks the groups around it without printing anything.
    pub fn break_parent(&self) -> Doc {
        BREAK_PARENT
    }
}

#[derive(Clone, Copy)]
pub enum Indent {
    Spaces(usize),
    /// Tabs, each counted as this many columns.
    Tabs(usize),
}

impl Indent {
    pub(super) fn width(self) -> usize {
        match self {
            Self::Spaces(width) | Self::Tabs(width) => width,
        }
    }
}
