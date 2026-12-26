//! The room that a piece of code has.

use crate::formatter::LINE_WIDTH;

pub const INDENT: usize = 4;

/// `width` columns are left on the current line, which starts at `block` and `align` and is used up
/// to `block + offset`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Shape {
    pub width: usize,
    /// The indentation of the code that has the piece.
    pub block: usize,
    /// How much further the lines of the piece start.
    align: usize,
    offset: usize,
    /// Text that does not fit is kept anyway. Otherwise there is no layout for it, so that the code
    /// around it takes another one.
    pub is_lenient: bool,
}

impl Shape {
    /// The whole line at an indentation.
    pub fn indented(indentation: usize) -> Self {
        Self {
            width: LINE_WIDTH.saturating_sub(indentation),
            block: indentation,
            align: 0,
            offset: 0,
            is_lenient: false,
        }
    }

    pub fn lenient(self, is_lenient: bool) -> Self {
        Self { is_lenient, ..self }
    }

    pub fn with_width(self, width: usize) -> Self {
        Self { width, ..self }
    }

    pub fn indentation(self) -> usize {
        self.block + self.align
    }

    /// The column where the piece starts.
    pub fn used(self) -> usize {
        self.block + self.offset
    }

    /// The columns at the end of the line that the piece has to leave.
    pub fn overhead(self) -> usize {
        LINE_WIDTH.saturating_sub(self.used() + self.width)
    }

    /// The lines inside the piece, one level deeper.
    pub fn nested(self) -> Self {
        Self::indented(self.indentation() + INDENT).lenient(self.is_lenient)
    }

    /// The line that the piece is on from its start, as if nothing were before it.
    pub fn whole_line(self) -> Self {
        Self::indented(self.indentation()).lenient(self.is_lenient)
    }

    pub fn without_alignment(self) -> Self {
        Self { align: 0, ..self }
    }

    /// Lines of the piece start where it starts.
    pub fn aligned(self) -> Self {
        Self {
            align: self.offset,
            ..self
        }
    }

    pub fn narrower(self, columns: usize) -> Option<Self> {
        let width = match self.width.checked_sub(columns) {
            Some(width) => width,
            None if self.is_lenient => 0,
            None => return None,
        };
        Some(Self { width, ..self })
    }

    /// The rest of the line after `columns`.
    pub fn after(self, columns: usize) -> Option<Self> {
        let shape = self.narrower(columns)?;
        Some(Self {
            offset: shape.offset + columns,
            ..shape
        })
    }

    pub fn line_break(self) -> String {
        line_break(self.indentation())
    }
}

pub fn line_break(indentation: usize) -> String {
    let mut text = String::with_capacity(indentation + 1);
    text.push('\n');
    text.extend(std::iter::repeat_n(' ', indentation));
    text
}
