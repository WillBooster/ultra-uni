use std::ops::Range;

use pulldown_cmark::{Event, Tag, TagEnd};

use super::Token;

struct Lines<'a> {
    source: &'a str,
    output: &'a mut String,
    bullet: &'static str,
    copied: usize,
    column: usize,
    loose_end: usize,
}

pub(super) fn write<'a>(
    output: &mut String,
    source: &str,
    range: Range<usize>,
    children: impl Iterator<Item = Token<'a>>,
    bullet: &'static str,
) {
    let mut lines = Lines {
        output,
        bullet,
        source,
        copied: range.start,
        column: 0,
        loose_end: 0,
    };
    let mut tokens = children.peekable();
    let mut parents = Vec::new();
    let mut link_end = 0;
    while let Some((event, span)) = tokens.next() {
        match event {
            Event::SoftBreak => lines.soft_break(span),
            Event::HardBreak if source[span.clone()].trim_ascii().is_empty() => {
                lines.replace(span, "  \n");
            }
            Event::Start(Tag::Item) => {
                parents.push(lines.column);
                if let Some(first) = tokens.peek() {
                    lines.item(span, first);
                }
            }
            Event::End(TagEnd::Item) => lines.column = parents.pop().unwrap(),
            Event::TaskListMarker(done) => lines.task(done, span, tokens.peek()),
            Event::Start(Tag::Link { .. } | Tag::Image { .. }) => link_end = link_end.max(span.end),
            Event::Start(Tag::Emphasis) if span.end > link_end => lines.emphasis(span, true),
            Event::End(TagEnd::Emphasis) if span.end > link_end => lines.emphasis(span, false),
            _ => {}
        }
    }
    lines.output.push_str(&source[lines.copied..range.end]);
}

impl Lines<'_> {
    fn soft_break(&mut self, span: Range<usize>) {
        if let Some(before) = self.source.get(self.copied..span.start) {
            let start = self.copied + before.trim_end_matches([' ', '\t']).len();
            self.replace(start..span.end, "\n");
        }
    }

    fn item(&mut self, span: Range<usize>, (event, first): &Token) {
        if matches!(event, Event::Start(Tag::Paragraph)) {
            self.loose_end = self.loose_end.max(span.end);
        }
        let start = span.start;
        let Some(prefix) = self.source.get(start..first.start) else {
            return;
        };
        let token = prefix.trim_matches([' ', '\t']);
        let marker = match token {
            "*" | "+" | "-" => self.bullet,
            number
                if number
                    .strip_suffix(['.', ')'])
                    .is_some_and(|n| n.parse::<u32>().is_ok()) =>
            {
                number
            }
            _ => return,
        };
        if start < self.loose_end {
            let offset = start + prefix.len() - prefix.trim_start_matches([' ', '\t']).len();
            self.replace(offset..offset + token.len(), marker);
            return;
        }
        let Some(before) = self.source.get(self.copied..start) else {
            return;
        };
        let line = before.trim_end_matches([' ', '\t']);
        if (!line.is_empty() && !line.ends_with('\n'))
            || self.column > 4 * (before.len() - line.len())
        {
            return;
        }
        self.output.push_str(line);
        self.output.extend(std::iter::repeat_n(' ', self.column));
        self.output.push_str(marker);
        self.output.push(' ');
        self.column += marker.len() + 1;
        self.copied = first.start;
    }

    fn task(&mut self, done: bool, span: Range<usize>, next: Option<&Token>) {
        if let Some((_, first)) = next
            && self
                .source
                .get(span.end..first.start)
                .is_some_and(|gap| gap.trim_matches([' ', '\t']).is_empty())
        {
            self.replace(span.start..first.start, if done { "[x] " } else { "[ ] " });
        }
    }

    fn emphasis(&mut self, span: Range<usize>, open: bool) {
        if !self.source[span.clone()].starts_with('*')
            || self.source[..span.start].ends_with(char::is_alphanumeric)
            || self.source[span.end..].starts_with(char::is_alphanumeric)
        {
            return;
        }
        let offset = if open { span.start } else { span.end - 1 };
        self.replace(offset..offset + 1, "_");
    }

    fn replace(&mut self, span: Range<usize>, replacement: &str) {
        if let Some(before) = self.source.get(self.copied..span.start) {
            self.output.push_str(before);
            self.output.push_str(replacement);
            self.copied = span.end;
        }
    }
}
