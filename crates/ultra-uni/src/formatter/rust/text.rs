//! Measures formatted text.

use unicode_width::UnicodeWidthStr;

use super::shape::Shape;
use crate::formatter::LINE_WIDTH;

pub fn width(text: &str) -> usize {
    if text.is_ascii() {
        text.len()
    } else {
        text.width()
    }
}

pub fn first_line(text: &str) -> &str {
    text.split_once('\n').map_or(text, |(first, _)| first)
}

pub fn last_line(text: &str) -> &str {
    text.rsplit_once('\n').map_or(text, |(_, last)| last)
}

pub fn is_multi_line(text: &str) -> bool {
    text.contains('\n')
}

pub fn count_breaks(text: &str) -> usize {
    text.bytes().filter(|&byte| byte == b'\n').count()
}

/// The columns that `text` adds to the line that it ends on, which starts where `shape` does.
pub fn end_offset(text: &str, shape: Shape) -> usize {
    match text.rsplit_once('\n') {
        Some((_, last)) => width(last).saturating_sub(shape.used()),
        None => width(text),
    }
}

/// Whether a line that ends with `text` can go on, because it has only closing brackets.
pub fn is_extendable(text: &str) -> bool {
    text.ends_with("\"#")
        || last_line(text)
            .chars()
            .all(|char| matches!(char, '(' | ')' | ']' | '}' | '?' | '>') || char.is_whitespace())
}

/// Whether every line of `text`, which starts at `shape`, leaves the room that it has to.
pub fn fits(text: &str, shape: Shape) -> bool {
    let mut lines = text.split('\n');
    let first = lines.next().unwrap_or_default();
    if width(first) > shape.width {
        return false;
    }
    let mut last = None;
    for line in lines {
        let line_width = width(line);
        if line_width > LINE_WIDTH && !line.trim_start().starts_with("//") {
            return false;
        }
        last = Some(line_width);
    }
    last.is_none_or(|last| last <= shape.used() + shape.width)
}
