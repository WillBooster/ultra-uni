use pulldown_cmark::{Alignment, Event, Tag, TagEnd};

use super::Token;

/// How many cells a table can have for each byte of its source. The parser completes short rows
/// with empty cells, so a wide header could otherwise make the output quadratic.
const MAX_CELLS_PER_BYTE: usize = 4;

/// The rows with one space around each cell, so that an edit of a cell changes only its own row.
pub(super) fn compact<'a>(
    source: &str,
    size: usize,
    columns: &[Alignment],
    tokens: impl Iterator<Item = Token<'a>>,
) -> Option<String> {
    let mut output = String::with_capacity(size);
    let mut cells = 0;
    let mut end = 0;
    for (event, range) in tokens {
        match event {
            Event::Start(Tag::TableCell) => {
                cells += 1;
                if cells > size.saturating_mul(MAX_CELLS_PER_BYTE) {
                    return None;
                }
                let content = source[range.clone()].trim_matches([' ', '\t']);
                let space = if content.is_empty() { "" } else { " " };
                output.extend(["| ", content, space]);
                end = range.end;
            }
            Event::End(row @ (TagEnd::TableHead | TagEnd::TableRow)) => {
                // The parser omits cells to the right of the declared columns.
                if !matches!(source.get(end..range.end)?.trim_ascii(), "" | "|") {
                    return None;
                }
                output.push_str("|\n");
                if row == TagEnd::TableHead {
                    output.extend(columns.iter().map(delimiter));
                    output.push_str("|\n");
                }
            }
            _ => {}
        }
    }
    (cells > 0).then_some(output)
}

fn delimiter(alignment: &Alignment) -> &'static str {
    match alignment {
        Alignment::None => "| --- ",
        Alignment::Left => "| :-- ",
        Alignment::Right => "| --: ",
        Alignment::Center => "| :-: ",
    }
}
