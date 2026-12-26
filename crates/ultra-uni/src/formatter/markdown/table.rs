use pulldown_cmark::{Alignment, Event, Tag, TagEnd};
use unicode_width::UnicodeWidthStr;

use super::Token;

pub(super) fn aligned<'a>(
    source: &str,
    size: usize,
    columns: &[Alignment],
    tokens: impl Iterator<Item = Token<'a>>,
) -> Option<String> {
    if columns.is_empty() {
        return None;
    }
    let mut widths = vec![3; columns.len()];
    let mut cells = Vec::new();
    let mut end = 0;
    for (event, range) in tokens {
        match event {
            Event::Start(Tag::TableCell) => {
                let content = source[range.clone()].trim_matches([' ', '\t']);
                let column = cells.len() % columns.len();
                let width = content.width();
                widths[column] = widths[column].max(width);
                cells.push((content, width));
                end = range.end;
            }
            Event::End(TagEnd::TableHead | TagEnd::TableRow) => {
                // The parser omits cells to the right of the declared columns.
                if !matches!(source.get(end..range.end)?.trim_ascii(), "" | "|") {
                    return None;
                }
            }
            _ => {}
        }
    }
    let row_width = widths.iter().sum::<usize>() + 3 * columns.len() + 2;
    let total = row_width.checked_mul(cells.len() / columns.len() + 1)?;
    if total > size.saturating_mul(8) {
        return None;
    }
    Some(rows(&cells, columns, &widths))
}

fn rows(cells: &[(&str, usize)], columns: &[Alignment], widths: &[usize]) -> String {
    let mut out = String::new();
    for (index, row) in cells.chunks(columns.len()).enumerate() {
        out.push('|');
        for ((cell, width), (max, align)) in row.iter().zip(widths.iter().zip(columns)) {
            let gap = max - width;
            let left = match align {
                Alignment::Right => gap,
                Alignment::Center => gap / 2,
                _ => 0,
            };
            out.push_str(&" ".repeat(left + 1));
            out.push_str(cell);
            out.push_str(&" ".repeat(gap - left + 1));
            out.push('|');
        }
        out.push('\n');
        if index == 0 {
            separator(&mut out, columns, widths);
        }
    }
    out
}

fn separator(out: &mut String, columns: &[Alignment], widths: &[usize]) {
    out.push('|');
    for (align, width) in columns.iter().zip(widths) {
        out.push(' ');
        out.push(if matches!(align, Alignment::Left | Alignment::Center) {
            ':'
        } else {
            '-'
        });
        out.push_str(&"-".repeat(width - 2));
        out.push(if matches!(align, Alignment::Right | Alignment::Center) {
            ':'
        } else {
            '-'
        });
        out.push_str(" |");
    }
    out.push('\n');
}
