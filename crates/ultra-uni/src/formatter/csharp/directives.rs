//! Files with preprocessor directives.
//!
//! Directives can be anywhere between two tokens, so each one becomes a comment that names it
//! before the code is parsed. Each configuration of a covering set is laid out on its own, without
//! the code of its inactive arms. A segment needs the same layout wherever it is active.

use std::ops::Range;

use tree_sitter::Tree;

use super::CSharp;
use crate::{
    formatter::{Output, Rejection, format_syntax, verify, with_syntax},
    preprocessor::{self, Directives, Recovery, Selection},
    read_matching, view,
};

const START: &str = "//\u{e000}";

/// The comment that stands for a directive.
#[derive(Clone, Copy)]
pub struct Mark<'a>(&'a str);

impl<'a> Mark<'a> {
    pub fn of(comment: &'a str) -> Option<Self> {
        comment.strip_prefix(START).map(Mark)
    }

    pub fn ends_arm(self) -> bool {
        self.0.starts_with('<')
    }

    fn index(self) -> Option<usize> {
        self.0.get(1..)?.parse().ok()
    }
}

pub fn is_mark(comment: &str) -> bool {
    comment.starts_with(START)
}

/// The line of a directive.
struct Directive<'a> {
    line: Range<usize>,
    text: &'a str,
}

impl Directive<'_> {
    fn words(&self) -> impl Iterator<Item = &str> {
        self.text
            .strip_prefix('#')
            .unwrap_or(self.text)
            .split_whitespace()
    }

    /// Whether it belongs to the code before it.
    fn ends_arm(&self) -> bool {
        let mut words = self.words();
        match words.next().unwrap_or_default() {
            "elif" | "else" | "endif" | "endregion" => true,
            "pragma" => words.nth(1) == Some("restore"),
            _ => false,
        }
    }

    /// A region is a part of the code. The other directives stand out at the start of the line.
    fn is_indented(&self) -> bool {
        matches!(self.words().next(), Some("region" | "endregion"))
    }

    fn mark(&self, index: usize) -> String {
        let side = if self.ends_arm() { '<' } else { '>' };
        format!("{START}{side}{index}\n")
    }
}

/// The code between two directives as one configuration lays it out.
struct Layout {
    text: String,
    /// The indentation of the directive after it.
    indentation: String,
}

/// Formats `source`, which has no carriage returns, or returns `None` if it has no directives.
pub fn format(source: &str, tree: &Tree) -> Option<Result<Output, Rejection>> {
    if !source.contains('#') {
        return None;
    }
    let conditionals = match preprocessor::read(source, "csharp", tree.root_node(), Recovery::Fail)
    {
        Ok(conditionals) => conditionals,
        Err(error) => return Some(Err(Rejection::ParseFailed(error))),
    };
    let lines = match &conditionals {
        Some(conditionals) => conditionals.lines().collect(),
        None => directive_lines(source, tree),
    };
    if lines.is_empty() {
        return None;
    }
    if source.contains('\u{e000}') {
        return Some(Err(Rejection::CodeChanged));
    }
    let directives = lines.into_iter().map(|line| Directive {
        text: source[line.clone()].trim(),
        line,
    });
    let file = File {
        source,
        directives: directives.collect(),
    };
    Some(file.format(conditionals.as_ref()))
}

/// The lines of the directives in a file without conditional ones.
fn directive_lines(source: &str, tree: &Tree) -> Vec<Range<usize>> {
    let mut lines: Vec<Range<usize>> = Vec::new();
    crate::tree::walk(tree.root_node(), |node, _| {
        let is_directive = node.is_extra()
            && (node.kind().starts_with("preproc_") || node.kind() == "file_directive");
        if is_directive {
            let start = source[..node.start_byte()]
                .rfind('\n')
                .map_or(0, |at| at + 1);
            let end = source[node.start_byte()..]
                .find('\n')
                .map_or(source.len(), |at| node.start_byte() + at + 1);
            if lines.last().is_none_or(|last| last.end <= start) {
                lines.push(start..end);
            }
        }
        !is_directive
    });
    lines
}

struct File<'a> {
    source: &'a str,
    directives: Vec<Directive<'a>>,
}

impl File<'_> {
    fn format(&self, conditionals: Option<&Directives>) -> Result<Output, Rejection> {
        let mut layouts: Vec<Option<Layout>> = Vec::new();
        layouts.resize_with(self.directives.len() + 1, || None);
        let (text, keeps_crlf) = if let Some(directives) = conditionals {
            let selections = directives
                .coverage()
                .map_err(Rejection::ParseFailed)?
                .selections;
            for selection in &selections {
                self.lay_out(&directives.excluded(selection), true, &mut layouts)?;
            }
            let joined = self.join(&layouts);
            if joined == self.source || self.matches(&joined, directives, &selections)? {
                (joined, true)
            } else {
                (self.source.to_owned(), true)
            }
        } else {
            let keeps_crlf = self.lay_out(&[], false, &mut layouts)?;
            (self.join(&layouts), keeps_crlf)
        };
        Ok(Output {
            text,
            has_multiline_literal: keeps_crlf,
            is_draft: false,
        })
    }

    fn matches(
        &self,
        joined: &str,
        before: &Directives,
        selections: &[Selection],
    ) -> Result<bool, Rejection> {
        let Some(after) =
            read_matching("csharp", before, joined).map_err(Rejection::ParseFailed)?
        else {
            return Ok(false);
        };
        let rules = CSharp { has_arms: true };
        for selection in selections {
            let original =
                view(self.source, before.excluded(selection)).map_err(Rejection::ParseFailed)?;
            let candidate =
                view(joined, after.excluded(selection)).map_err(Rejection::ParseFailed)?;
            let valid = with_syntax("csharp", original.code(), |tree| {
                if !tree.is_formattable() {
                    return Err(Rejection::SyntaxError);
                }
                with_syntax("csharp", candidate.code(), |other| {
                    Ok(other.is_formattable() && verify::check(&rules, tree, other).is_ok())
                })
            })?;
            if !valid {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// The code before the directive `index`, or after the last one.
    fn segment(&self, index: usize) -> Range<usize> {
        let start = index
            .checked_sub(1)
            .map_or(0, |before| self.directives[before].line.end);
        let end = self
            .directives
            .get(index)
            .map_or(self.source.len(), |after| after.line.start);
        start..end
    }

    /// Lays out the configuration that hides the ranges `hidden`.
    fn lay_out(
        &self,
        hidden: &[Range<usize>],
        has_arms: bool,
        layouts: &mut [Option<Layout>],
    ) -> Result<bool, Rejection> {
        let (view, shown) = self.project(hidden);
        let rules = CSharp { has_arms };
        let output = with_syntax("csharp", &view, |tree| {
            format_syntax(&rules, "csharp", tree)
        })?;
        let segments = self.split(&output.text).ok_or(Rejection::CommentsChanged)?;
        for (index, (text, indentation)) in segments.into_iter().enumerate() {
            if !shown[index] {
                continue;
            }
            let written = &self.source[self.segment(index)];
            if characters(written, has_arms) != characters(text, has_arms) {
                return Err(Rejection::CodeChanged);
            }
            if let Some(existing) = &mut layouts[index] {
                if existing.text != text {
                    existing.text = written.to_owned();
                }
            } else {
                layouts[index] = Some(Layout {
                    text: text.to_owned(),
                    indentation: indentation.to_owned(),
                });
            }
        }
        Ok(output.has_multiline_literal)
    }

    fn project(&self, hidden: &[Range<usize>]) -> (String, Vec<bool>) {
        let mut view = String::with_capacity(self.source.len());
        let mut shown = Vec::with_capacity(self.directives.len() + 1);
        for index in 0..=self.directives.len() {
            let segment = self.segment(index);
            let next = hidden.partition_point(|range| range.end < segment.end);
            let is_hidden = hidden
                .get(next)
                .is_some_and(|range| range.start <= segment.start);
            let text = &self.source[segment];
            let visible = !is_hidden || text.trim().is_empty();
            shown.push(visible);
            if visible {
                view.push_str(text);
            }
            if let Some(directive) = self.directives.get(index) {
                view.push_str(&directive.mark(index));
            }
        }
        (view, shown)
    }

    /// The text before each mark with the indentation of the mark, and the text after the last
    /// one, or `None` if a mark is not on a line of its own.
    fn split<'t>(&self, text: &'t str) -> Option<Vec<(&'t str, &'t str)>> {
        let mut segments = Vec::with_capacity(self.directives.len() + 1);
        let mut start = 0;
        let mut offset = 0;
        for line in text.split_inclusive('\n') {
            let content = line.trim();
            if let Some(mark) = Mark::of(content) {
                if mark.index() != Some(segments.len()) {
                    return None;
                }
                let indentation = &line[..line.len() - line.trim_start().len()];
                segments.push((&text[start..offset], indentation));
                start = offset + line.len();
            }
            offset += line.len();
        }
        segments.push((&text[start..], ""));
        (segments.len() == self.directives.len() + 1).then_some(segments)
    }

    fn join(&self, layouts: &[Option<Layout>]) -> String {
        let mut text = String::with_capacity(self.source.len());
        for (index, layout) in layouts.iter().enumerate() {
            match layout {
                Some(layout) => text.push_str(&layout.text),
                None => text.push_str(&self.source[self.segment(index)]),
            }
            let Some(directive) = self.directives.get(index) else {
                break;
            };
            // A blank line does not stay after an opening bracket.
            let is_separate = (directive.ends_arm() || !text.trim_end().ends_with(['{', '(', '[']))
                && self.has_blank_end(index);
            if is_separate && layout.is_some() && !text.is_empty() && !text.ends_with("\n\n") {
                text.push('\n');
            }
            if directive.is_indented()
                && let Some(layout) = layout
            {
                text.push_str(&layout.indentation);
            }
            let line = match directive.words().next() {
                Some("if" | "else" | "elif" | "endif") => {
                    self.source[directive.line.clone()].trim_end_matches('\n')
                }
                _ => directive.text,
            };
            text.push_str(line);
            text.push('\n');
        }
        text
    }

    /// Whether a blank line is before the directive `index`. The layout drops it as one at the end
    /// of a block.
    fn has_blank_end(&self, index: usize) -> bool {
        let written = &self.source[self.segment(index)];
        let gap = &written[written.trim_end().len()..];
        gap.matches('\n').count() > usize::from(gap.len() < written.len())
    }
}

/// How often each byte is in `text`. A layout must not move code across a directive. Commas count
/// only where it cannot add them.
fn characters(text: &str, counts_commas: bool) -> Vec<usize> {
    let mut counts = vec![0; 256];
    for byte in text.bytes() {
        if !byte.is_ascii_whitespace() && (counts_commas || byte != b',') {
            counts[usize::from(byte)] += 1;
        }
    }
    counts
}
