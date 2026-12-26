//! Text whose lines have cells that line up with those of the lines around them.
//!
//! A column is a run of consecutive lines that all have a cell at the same position, and is as wide
//! as its widest cell. The last text of a line is not in a cell.

const TAB_WIDTH: usize = 8;

/// The most spaces that a file gets. Each line of a column is as long as its longest one, so that a
/// small file could otherwise take more memory than there is. Real files need less than 1 MiB.
const PADDING_LIMIT: usize = 8 << 20;

/// The most cells that a file gets. Each level of indentation is one on each of its lines. Real files
/// of 2 MiB need less than a million.
const CELL_LIMIT: usize = 1 << 20;

#[derive(Default)]
pub struct Columns {
    text: String,
    cells: Vec<Cell>,
    lines: Vec<Line>,
    has_dropped_cell: bool,
    /// Where the text ends that keeps its trailing whitespace.
    literal_end: u32,
}

struct Cell {
    /// Where its text ends. It starts where the previous one ends.
    end: u32,
    /// Whether an empty column of such cells keeps its width, as indentation does.
    keeps_width: bool,
}

struct Line {
    /// Where its text ends, and the end of its cells.
    end: u32,
    cells: u32,
    literal_end: u32,
    /// Whether no column continues on the next line.
    ends_columns: bool,
}

impl Columns {
    pub fn is_empty(&self) -> bool {
        self.text.is_empty() && self.lines.is_empty() && self.cells.is_empty()
    }

    pub fn push(&mut self, text: &str) {
        self.text.push_str(text);
    }

    pub fn push_literal(&mut self, text: &str) {
        self.text.push_str(text);
        self.literal_end = self.text.len() as u32;
    }

    pub fn end_cell(&mut self, keeps_width: bool) {
        if self.cells.len() == CELL_LIMIT {
            self.has_dropped_cell = true;
            return;
        }
        self.cells.push(Cell {
            end: self.text.len() as u32,
            keeps_width,
        });
    }

    pub fn end_line(&mut self, ends_columns: bool) {
        self.lines.push(Line {
            end: self.text.len() as u32,
            cells: self.cells.len() as u32,
            literal_end: self.literal_end,
            ends_columns,
        });
    }

    /// The finished text, unless its columns are too large.
    // code-gauge-allow functionNcss -- one walk over the cells of a column
    pub fn align(mut self) -> Option<String> {
        if self.has_dropped_cell {
            return None;
        }
        if self.text.len() as u32 > self.lines.last().map_or(0, |line| line.end) {
            self.end_line(true);
        }
        let widths = self.widths();
        let mut output = String::with_capacity(self.text.len() + self.text.len() / 4);
        let mut room = PADDING_LIMIT;
        let (mut position, mut cell) = (0, 0);
        for line in &self.lines {
            let start = output.len();
            let mut in_indentation = true;
            while cell < line.cells as usize {
                let end = self.cells[cell].end as usize;
                let text = &self.text[position..end];
                in_indentation &= text.is_empty();
                output.push_str(text);
                let width = widths[cell] as usize;
                if in_indentation {
                    let tabs = width.div_ceil(TAB_WIDTH);
                    room = room.checked_sub(tabs)?;
                    output.extend(std::iter::repeat_n('\t', tabs));
                } else {
                    let spaces = width.saturating_sub(text.chars().count());
                    room = room.checked_sub(spaces)?;
                    output.extend(std::iter::repeat_n(' ', spaces));
                }
                position = end;
                cell += 1;
            }
            let last_text = position;
            output.push_str(&self.text[position..line.end as usize]);
            position = line.end as usize;
            let trimmed = start + output[start..].trim_end_matches([' ', '\t']).len();
            let literal_end = output.len() - (line.end - line.literal_end) as usize;
            let has_literal = line.literal_end as usize > last_text;
            output.truncate(trimmed.max(if has_literal { literal_end } else { 0 }));
            output.push('\n');
        }
        Some(output)
    }

    /// The width of the column of each cell.
    fn widths(&self) -> Vec<u32> {
        struct Column {
            cells: Vec<u32>,
            width: u32,
            is_kept: bool,
        }
        let mut widths = vec![0; self.cells.len()];
        let mut open: Vec<Column> = Vec::new();
        let mut close = |column: Column| {
            if column.is_kept {
                for cell in column.cells {
                    widths[cell as usize] = column.width;
                }
            }
        };
        let (mut position, mut first) = (0, 0);
        for line in &self.lines {
            let cells = first..line.cells;
            open.drain(open.len().min(cells.len())..)
                .for_each(&mut close);
            for (index, cell) in cells.enumerate() {
                let Cell { end, keeps_width } = self.cells[cell as usize];
                let text = &self.text[position as usize..end as usize];
                position = end;
                if index == open.len() {
                    open.push(Column {
                        cells: Vec::new(),
                        width: 0,
                        is_kept: false,
                    });
                }
                let column = &mut open[index];
                column.cells.push(cell);
                column.width = column.width.max(text.chars().count() as u32 + 1);
                column.is_kept |= keeps_width || !text.is_empty();
            }
            (position, first) = (line.end, line.cells);
            if line.ends_columns {
                open.drain(..).for_each(&mut close);
            }
        }
        open.into_iter().for_each(close);
        widths
    }
}
