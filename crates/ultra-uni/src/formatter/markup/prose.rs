use super::{Node, Writer, space};
use crate::formatter::{LINE_WIDTH, printer::text_width};
use std::borrow::Cow;

impl Writer<'_> {
    pub(super) fn column(&self) -> usize {
        self.output
            .chars()
            .rev()
            .take_while(|&c| c != '\n')
            .take(LINE_WIDTH + 1)
            .map(|c| text_width(c.encode_utf8(&mut [0; 4])))
            .sum()
    }

    pub(super) fn prose(&mut self, node: Node, level: usize) {
        let text = self.text(node);
        if text.contains(['{', '}']) {
            self.output.push_str(text);
            return;
        }
        let closes = node
            .next_named_sibling()
            .is_some_and(|next| next.kind() == "end_tag");
        let mut lines = text.split('\n').peekable();
        let Some(first) = lines.next() else {
            return;
        };
        self.words(
            if lines.peek().is_none() {
                first
            } else {
                first.trim_end_matches(space)
            },
            level,
        );
        while let Some(line) = lines.next() {
            let last = lines.peek().is_none();
            let content = if last {
                line.trim_start_matches(space)
            } else {
                line.trim_matches(space)
            };
            if content.is_empty() && !last {
                self.output.push('\n');
                continue;
            }
            let depth = if content.is_empty() && closes {
                level.saturating_sub(1)
            } else {
                level
            };
            self.line(depth);
            self.words(content, level);
        }
    }

    fn words(&mut self, content: &str, level: usize) {
        if content.is_empty() {
            return;
        }
        let mut column = self.column();
        if column + text_width(content) <= LINE_WIDTH || content.contains("  ") {
            self.output.push_str(content);
            return;
        }
        for (i, word) in content.split(' ').enumerate() {
            let width = text_width(word);
            if i > 0 {
                if !word.is_empty() && column + 1 + width > LINE_WIDTH {
                    self.line(level);
                    column = level * 2;
                } else {
                    self.output.push(' ');
                    column += 1;
                }
            }
            self.output.push_str(word);
            column += width;
        }
    }
}

pub(super) fn split_directive(text: &str) -> bool {
    [("{{", "}}"), ("{%", "%}"), ("{#", "#}")]
        .into_iter()
        .any(|(open, close)| {
            text.rsplit_once(open)
                .is_some_and(|(_, tail)| !tail.contains(close))
        })
}

pub(super) fn signature(text: &str) -> Cow<'_, str> {
    if text.contains(['{', '}']) || !text.contains(['\n', '\r', '\t']) && !text.contains("  ") {
        return Cow::Borrowed(text);
    }
    let mut value = String::with_capacity(text.len());
    for character in text.chars() {
        if space(character) {
            if !value.ends_with(' ') {
                value.push(' ');
            }
        } else {
            value.push(character)
        }
    }
    Cow::Owned(value)
}
