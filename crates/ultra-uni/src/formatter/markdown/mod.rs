mod lines;
mod table;

use std::ops::Range;

use pulldown_cmark::{CodeBlockKind, CowStr, Event, HeadingLevel, Tag};

use super::{Document, Profile, Rejection};
use crate::syntax::markdown::parser;

type Token<'a> = (Event<'a>, Range<usize>);
type CodeChange = (Range<usize>, Range<usize>);

#[derive(Default)]
struct Layout<'a> {
    document: Document<'a>,
    output: String,
    code: Vec<CodeChange>,
    keep_gap: bool,
    dash_list: bool,
    ignore_next: bool,
    ignore_region: bool,
}

pub(super) fn format(source: &str, document: Document<'_>) -> Result<String, Rejection> {
    let normalized = source.replace("\r\n", "\n");
    if normalized.contains('\r') {
        return Err(Rejection::MixedLineEndings);
    }
    let layout = print(&normalized, document)?;
    if layout.output != normalized {
        if !layout.valid(&normalized) {
            return Err(Rejection::CodeChanged);
        }
        if print(&layout.output, document)?.output != layout.output {
            return Err(Rejection::Unstable);
        }
    }
    Ok(layout.output)
}

fn print<'a>(source: &str, document: Document<'a>) -> Result<Layout<'a>, Rejection> {
    let mut layout = Layout {
        document,
        ..Layout::default()
    };
    let mut tokens = parser(source).into_offset_iter();
    let mut end = 0;
    while let Some((event, range)) = tokens.next() {
        let Some(gap) = source.get(end..range.start) else {
            return Err(Rejection::Misread);
        };
        end = range.end;
        layout.gap(gap, &event);
        let Event::Start(tag) = event else {
            layout.rule(&source[range]);
            continue;
        };
        let mut depth = 1;
        let mut children = tokens.by_ref().take_while(|(next, _)| {
            match next {
                Event::Start(_) => depth += 1,
                Event::End(_) => depth -= 1,
                _ => {}
            }
            depth != 0
        });
        layout.block(source, tag, range, &mut children);
        children.for_each(drop);
    }
    layout.output.push_str(&source[end..]);
    if !layout.keep_gap && !layout.ignore_region {
        layout
            .output
            .truncate(layout.output.trim_end_matches([' ', '\t', '\n']).len());
    }
    if !layout.keep_gap && !layout.output.is_empty() && !layout.output.ends_with('\n') {
        layout.output.push('\n');
    }
    Ok(layout)
}

impl Layout<'_> {
    fn gap(&mut self, gap: &str, event: &Event) {
        let keep = std::mem::take(&mut self.keep_gap);
        let sensitive = matches!(
            event,
            Event::Start(Tag::CodeBlock(CodeBlockKind::Indented) | Tag::HtmlBlock)
        );
        if self.ignore_region
            || self.ignore_next
            || !gap.trim_ascii().is_empty()
            || (keep || sensitive) && !gap.contains('\n') && !self.output.ends_with("\n\n")
        {
            self.output.push_str(gap);
            return;
        }
        if !self.output.is_empty() {
            if !keep {
                let end = self.output.trim_end_matches([' ', '\t', '\n']).len();
                self.output.truncate(end);
            }
            if !self.output.ends_with('\n') {
                self.output.push('\n');
            }
            if !self.output.ends_with("\n\n") {
                self.output.push('\n');
            }
        }
        if sensitive || keep || matches!(event, Event::Start(Tag::CodeBlock(_))) {
            self.output
                .push_str(gap.rsplit('\n').next().unwrap_or_default());
        }
    }

    fn block<'a>(
        &mut self,
        source: &'a str,
        tag: Tag,
        range: Range<usize>,
        children: &mut impl Iterator<Item = Token<'a>>,
    ) {
        let block = &source[range.clone()];
        // Consecutive lists with the same marker would become one loose list.
        self.dash_list = matches!(tag, Tag::List(None)) && !self.dash_list;
        let skipped = self.ignore_region || std::mem::take(&mut self.ignore_next);
        self.keep_gap = skipped
            || matches!(
                tag,
                Tag::HtmlBlock | Tag::CodeBlock(CodeBlockKind::Indented) | Tag::Table(_)
            );
        if matches!(tag, Tag::HtmlBlock) {
            self.directive(block);
        }
        if skipped {
            self.output.push_str(block);
            return;
        }
        let replacement = match tag {
            Tag::Heading { level, .. } => heading(source, range, level, children),
            Tag::Table(columns) => table::aligned(source, block.len(), &columns, children),
            Tag::CodeBlock(CodeBlockKind::Fenced(info)) => {
                if self.fence(source, range, &info, children) {
                    return;
                }
                None
            }
            Tag::Paragraph | Tag::List(_) => {
                let bullet = if matches!(tag, Tag::List(None)) && !self.dash_list {
                    "*"
                } else {
                    "-"
                };
                lines::write(&mut self.output, source, range, children, bullet);
                return;
            }
            _ => None,
        };
        self.output
            .push_str(replacement.as_deref().unwrap_or(block));
    }

    fn directive(&mut self, block: &str) {
        let Some(contents) = block
            .trim_ascii()
            .strip_prefix("<!--")
            .and_then(|s| s.strip_suffix("-->"))
        else {
            return;
        };
        let name = contents.trim_ascii();
        match name {
            "prettier-ignore-start" => self.ignore_region = true,
            "prettier-ignore-end" => self.ignore_region = false,
            _ => self.ignore_next = super::IGNORE_MARKERS.contains(&name),
        }
    }

    fn rule(&mut self, block: &str) {
        self.dash_list = false;
        if self.ignore_region || std::mem::take(&mut self.ignore_next) {
            self.output.push_str(block);
        } else {
            self.output.push_str("---\n");
        }
    }

    fn fence<'a>(
        &mut self,
        source: &str,
        range: Range<usize>,
        info: &str,
        children: &mut impl Iterator<Item = Token<'a>>,
    ) -> bool {
        let Some((Event::Text(code), body)) = children.next() else {
            return false;
        };
        if body.end >= range.end
            || children.next().is_some()
            || code.as_ref() != &source[body.clone()]
            || range.start > 0 && !source[..range.start].ends_with('\n')
        {
            return false;
        }
        let language = match info {
            "js" | "jsx" => "javascript",
            "ts" => "typescript",
            "typescript" | "javascript" | "tsx" | "json" | "json5" | "jsonc" | "css" | "scss"
            | "less" => info,
            _ => return false,
        };
        let Some(formatted) = example(language, &code, self.document.profile) else {
            return false;
        };
        self.document.formatted(language);
        self.output.push_str(&source[range.start..body.start]);
        let start = self.output.len();
        self.output.push_str(&formatted);
        self.code.push((body.clone(), start..self.output.len()));
        self.output.push_str(&source[body.end..range.end]);
        true
    }

    fn valid(&self, source: &str) -> bool {
        let mut changes = self.code.iter().peekable();
        let original = parser(source).into_offset_iter().map(|(event, range)| {
            if matches!(event, Event::Text(_))
                && changes.peek().is_some_and(|(body, _)| *body == range)
            {
                let (_, formatted) = changes.next().unwrap();
                Event::Text(CowStr::Borrowed(&self.output[formatted.clone()]))
            } else {
                event
            }
        });
        let visible = |event: &Event| !matches!(event, Event::Text(s) if s.is_empty());
        original
            .filter(visible)
            .eq(parser(&self.output).filter(visible))
    }
}

fn example(language: &str, code: &str, profile: Profile) -> Option<String> {
    let (spec, tree) = crate::parse::parse(language, code).ok()?;
    if spec
        .parser
        .is_some_and(|parse| !parse(code).errors.is_empty())
    {
        return None;
    }
    if let Some(tree) = &tree {
        let root = tree.root_node();
        // A property copied from a configuration object also parses as a label.
        if root.has_error()
            || root
                .named_children(&mut root.walk())
                .any(|node| node.kind() == "labeled_statement")
        {
            return None;
        }
    }
    super::format_prepared(language, code, tree.as_ref(), None, profile.into())?.ok()
}

fn heading<'a>(
    source: &'a str,
    range: Range<usize>,
    level: HeadingLevel,
    children: impl Iterator<Item = Token<'a>>,
) -> Option<String> {
    let mut contents = children
        .filter(|(_, span)| !span.is_empty())
        .map(|(_, span)| span);
    let first = contents.next()?;
    let end = contents.last().map_or(first.end, |span| span.end);
    let marker = "#".repeat(level as usize);
    let prefix = source.get(range.start..first.start)?;
    let title = source.get(first.start..end)?;
    if title.contains('\n') || !prefix.is_empty() && prefix.trim_ascii() != marker {
        return None;
    }
    Some(format!("{marker} {title}\n"))
}
