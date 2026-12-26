//! The comments of a file, and how their lines are indented.

use std::{borrow::Cow, ops::Range};

use super::lines::Lines;
use crate::syntax::SyntaxTree;

#[derive(Default)]
pub struct Comments {
    /// In the order of the source.
    list: Vec<Range<usize>>,
    /// Comments without a blank line or code between them, as ranges of `list`.
    groups: Vec<Range<usize>>,
}

impl Comments {
    pub fn collect(tree: &SyntaxTree, lines: &Lines) -> Self {
        let list: Vec<Range<usize>> = tree
            .nodes()
            .filter(|node| node.kind() == "comment")
            .map(|node| node.range())
            .collect();
        let source = tree.source;
        let mut groups: Vec<Range<usize>> = Vec::new();
        // Whether the current group follows code on its line. It then holds only that line.
        let mut follows_code = false;
        for (index, comment) in list.iter().enumerate() {
            let previous = index.checked_sub(1).map(|index| &list[index]);
            let continues = previous.is_some_and(|previous| {
                let distance = lines.line(comment.start) - lines.line(previous.end - 1);
                source[previous.end..comment.start].trim().is_empty()
                    && distance <= i32::from(!follows_code)
            });
            if continues {
                groups.last_mut().expect("a comment precedes").end = index + 1;
                continue;
            }
            groups.push(index..index + 1);
            let is_apart = previous.is_some_and(|previous| {
                let between = &source[previous.end..comment.start];
                between.trim().is_empty() && !between.contains('\n')
            });
            follows_code = !starts_line(source, comment.start) && !is_apart;
        }
        Self { list, groups }
    }

    pub fn group(&self, group: usize) -> Option<&[Range<usize>]> {
        self.groups
            .get(group)
            .map(|group| &self.list[group.clone()])
    }

    /// The first group that starts at or after `offset`.
    pub fn group_after(&self, offset: usize) -> usize {
        self.groups
            .partition_point(|group| self.list[group.start].start < offset)
    }

    /// Whether a comment at the end of the line describes the code that ends at `end`.
    pub fn is_after(&self, end: usize, source: &str, lines: &Lines) -> bool {
        let Some(group) = self.group(self.group_after(end)) else {
            return false;
        };
        let (start, last) = (group[0].start, group[group.len() - 1].end);
        let next = source[last..].trim_start_matches([' ', '\t', '\r']);
        lines.line(start) == lines.line(end - 1)
            && source[end..start].trim_matches([' ', '\t', ';']).is_empty()
            && (next.is_empty() || next.starts_with(['\n', ';']))
    }

    /// Whether a comment right above `start` describes the code there.
    pub fn is_before(&self, start: usize, source: &str, lines: &Lines) -> bool {
        let Some(index) = self.group_after(start).checked_sub(1) else {
            return false;
        };
        let group = self.group(index).expect("the group exists");
        let (first, end) = (group[0].start, group[group.len() - 1].end);
        source[end..start].trim().is_empty()
            && lines.line(end - 1) + 1 == lines.line(start)
            && starts_line(source, first)
    }
}

/// Whether only whitespace is before `offset` on its line.
pub(super) fn starts_line(source: &str, offset: usize) -> bool {
    let before = source[..offset].trim_end_matches(|c: char| c.is_whitespace() && c != '\n');
    before.is_empty() || before.ends_with('\n')
}

/// The lines of a comment without trailing whitespace. The indentation that all lines after the
/// first one share is gone, because the lines take that of the code.
pub fn lines_of(text: &str, is_newly_indented: bool) -> Vec<Cow<'_, str>> {
    if text.starts_with("//") || !text.contains('\n') {
        return vec![without_returns(text.trim_end())];
    }
    let mut lines: Vec<Cow<str>> = text.split('\n').map(without_returns).collect();
    if is_newly_indented {
        // Looks as if it had been indented before, so that formatting again changes nothing.
        for line in &mut lines[1..] {
            *line = Cow::Owned(format!("   {line}"));
        }
    }
    strip_shared_indentation(&mut lines);
    lines
        .iter()
        .map(|line| Cow::Owned(line.trim_end().to_owned()))
        .collect()
}

pub fn without_returns(text: &str) -> Cow<'_, str> {
    if text.contains('\r') {
        Cow::Owned(text.replace('\r', ""))
    } else {
        Cow::Borrowed(text)
    }
}

fn strip_shared_indentation(lines: &mut [Cow<str>]) {
    let last = lines.len() - 1;
    let mut shared: Option<String> = None;
    for line in &mut lines[1..last] {
        if is_blank(line) {
            *line = Cow::Borrowed("");
        } else {
            let prefix = shared.as_deref().unwrap_or(line);
            shared = Some(shared_prefix(prefix, line).to_owned());
        }
    }
    let mut prefix = shared.unwrap_or_else(|| shared_prefix(&lines[last], &lines[last]).to_owned());
    let has_stars = prefix.contains('*');
    if let Some(star) = prefix.find('*') {
        prefix.truncate(star);
        // The space keeps the asterisks below the one of the opening.
        if prefix.ends_with(' ') {
            prefix.pop();
        }
    } else {
        keep_relative_indentation(&mut prefix, &lines[0]);
    }
    let (before_end, _) = lines[last].split_once("*/").expect("the comment is closed");
    if is_blank(before_end) {
        let end = if has_stars { " */" } else { "*/" };
        lines[last] = Cow::Owned(format!("{prefix}{end}"));
    } else {
        prefix = shared_prefix(&prefix, &lines[last]).to_owned();
    }
    for line in lines[1..].iter_mut().filter(|line| !line.is_empty()) {
        *line = Cow::Owned(line[prefix.len()..].to_owned());
    }
}

/// Shortens `prefix` so that text that is indented in relation to the opening stays so.
fn keep_relative_indentation(prefix: &mut String, first: &str) {
    if is_blank(&first[2..]) {
        let spaces = prefix.len() - prefix.trim_end_matches(' ').len();
        if spaces > 0 {
            prefix.truncate(prefix.len() - spaces.min(3));
        } else if prefix.ends_with('\t') {
            prefix.pop();
        }
        return;
    }
    let text = first[2..].trim_start_matches(|c: char| c <= ' ');
    let gap = &first[2..first.len() - text.len()];
    // A tab makes up for the width of the opening, which otherwise counts as two spaces.
    let suffix = if gap.starts_with('\t') {
        gap.to_owned()
    } else {
        format!("  {gap}")
    };
    if prefix.ends_with(&suffix) {
        prefix.truncate(prefix.len() - suffix.len());
    }
}

fn is_blank(text: &str) -> bool {
    text.bytes().all(|byte| byte <= b' ')
}

fn shared_prefix<'a>(a: &'a str, b: &str) -> &'a str {
    let length = a
        .bytes()
        .zip(b.bytes())
        .take_while(|&(a, b)| a == b && (a <= b' ' || a == b'*'))
        .count();
    &a[..length]
}
