use std::ops::Range;

use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

use super::{SyntaxTree, TreeBuilder};

pub(crate) fn parser(source: &str) -> Option<Parser<'_>> {
    if crate::worker::enabled() {
        // pulldown-cmark builds its tree before yielding the first event.
        // Its initial capacity scales with input length. Dense lists and
        // short paragraphs can use over 100 bytes per break or delimiter
        // while the growing tree and its replacement coexist.
        let density = source
            .bytes()
            .filter(|b| b.is_ascii_punctuation() || matches!(b, b'\n' | b'\r'))
            .count();
        let estimate = density
            .saturating_mul(128)
            .max(source.len().saturating_mul(2));
        if !crate::worker::has_room(estimate)
            || !crate::worker::has_room(
                estimate.saturating_add(table_cells(source).saturating_mul(128)),
            )
        {
            return None;
        }
    }
    Some(Parser::new_ext(
        source,
        Options::ENABLE_GFM
            | Options::ENABLE_TABLES
            | Options::ENABLE_TASKLISTS
            | Options::ENABLE_FOOTNOTES
            | Options::ENABLE_STRIKETHROUGH
            | Options::ENABLE_YAML_STYLE_METADATA_BLOCKS
            | Options::ENABLE_PLUSES_DELIMITED_METADATA_BLOCKS
            | Options::ENABLE_MATH,
    ))
}

fn table_cells(source: &str) -> usize {
    if !source.contains('|') {
        return 0;
    }
    // GFM fills omitted cells before yielding events. Ask the parser
    // about header pairs alone so the probe never expands body rows.
    let (mut previous, mut start) = (0, 0);
    let (mut columns, mut cells) = (0, 0usize);
    for line in source.split_inclusive('\n') {
        let end = start + line.len();
        if line.trim().is_empty() {
            columns = 0;
        } else if line.contains('-') && line.contains('|') {
            let mut pair = Parser::new_ext(&source[previous..end], Options::ENABLE_TABLES);
            if let Some(width) = pair.find_map(|event| match event {
                Event::Start(Tag::Table(alignments)) => Some(alignments.len()),
                _ => None,
            }) {
                columns = width;
            }
        }
        cells = cells.saturating_add(columns);
        previous = start;
        start = end;
    }
    cells
}

pub fn parse(source: &str) -> SyntaxTree<'_> {
    let mut builder = TreeBuilder::new(source);
    let Some(markdown) = parser(source) else {
        builder.cancelled = true;
        return builder.finish();
    };
    builder.open("document", 0);
    // The event stream resolves links but does not emit their definitions.
    let mut definitions: Vec<_> = markdown
        .reference_definitions()
        .iter()
        .map(|(_, link)| link.span.clone())
        .collect();
    definitions.sort_unstable_by_key(|span| span.start);
    let mut definitions = definitions.into_iter().peekable();
    let mut events = markdown.into_offset_iter().peekable();
    while let Some((event, range)) = events.next() {
        let boundary = if matches!(event, Event::End(_)) {
            range.end
        } else {
            range.start
        };
        while let Some(span) = definitions.next_if(|span| span.end <= boundary) {
            builder.leaf("link_definition", span);
        }
        if matches!(event, Event::Start(Tag::HtmlBlock)) {
            builder.open("html_block", range.start);
            html(&mut builder, &source[range.clone()], range.start);
            while events
                .next_if(|(e, _)| !matches!(e, Event::End(TagEnd::HtmlBlock)))
                .is_some()
            {}
        } else {
            append(&mut builder, event, range);
        }
    }
    for span in definitions {
        builder.leaf("link_definition", span);
    }
    builder.close(source.len());
    builder.finish()
}

fn html(builder: &mut TreeBuilder, block: &str, offset: usize) {
    // Markdown splits raw HTML into lines. Only the HTML grammar knows where a
    // comment ends and whether a comment marker occurs inside a script.
    let mut start = 0;
    if let Ok((_, Some(tree))) = crate::parse::parse("html", block) {
        crate::tree::walk(tree.root_node(), |node, _| {
            if node.kind() != "comment" {
                return true;
            }
            raw(builder, &block[start..node.start_byte()], offset + start);
            builder.comment(offset + node.start_byte()..offset + node.end_byte());
            start = node.end_byte();
            false
        });
    }
    raw(builder, &block[start..], offset + start);
}

fn raw(builder: &mut TreeBuilder, text: &str, offset: usize) {
    let content = text.trim_ascii();
    if !content.is_empty() {
        let start = offset + text.len() - text.trim_ascii_start().len();
        builder.leaf("html", start..start + content.len());
    }
}

fn append(builder: &mut TreeBuilder, event: Event, range: Range<usize>) {
    match event {
        Event::Start(tag) => builder.open(label(&tag), range.start),
        Event::End(_) => builder.close(range.end),
        Event::InlineHtml(text) if text.starts_with("<!--") => builder.comment(range),
        Event::Html(_) | Event::InlineHtml(_) => builder.leaf("html", range),
        Event::Text(_) => builder.leaf("text", range),
        Event::Code(_) => builder.leaf("code", range),
        Event::InlineMath(_) | Event::DisplayMath(_) => builder.leaf("math", range),
        Event::SoftBreak => builder.leaf("soft_break", range),
        Event::HardBreak => builder.leaf("hard_break", range),
        Event::FootnoteReference(_) => builder.leaf("footnote_reference", range),
        Event::Rule => builder.leaf("thematic_break", range),
        Event::TaskListMarker(_) => builder.leaf("task_marker", range),
    }
}

// code-gauge-allow functionNcss -- one label for each Markdown construct
fn label(tag: &Tag) -> &'static str {
    match tag {
        Tag::Paragraph => "paragraph",
        Tag::Heading { .. } => "heading",
        Tag::BlockQuote(_) => "block_quote",
        Tag::CodeBlock(_) => "code_block",
        Tag::List(_) => "list",
        Tag::Item => "item",
        Tag::FootnoteDefinition(_) => "footnote_definition",
        Tag::Table(_) => "table",
        Tag::TableHead => "table_head",
        Tag::TableRow => "table_row",
        Tag::TableCell => "table_cell",
        Tag::Emphasis => "emphasis",
        Tag::Strong => "strong",
        Tag::Strikethrough => "strikethrough",
        Tag::Link { .. } => "link",
        Tag::Image { .. } => "image",
        Tag::MetadataBlock(_) => "front_matter",
        _ => "inline",
    }
}

pub(crate) fn protected(tree: &SyntaxTree) -> Vec<Range<usize>> {
    let mut ranges = Vec::new();
    let mut end = 0;
    for node in tree.nodes() {
        if node.start() >= end
            && matches!(
                node.kind(),
                "code"
                    | "code_block"
                    | "html"
                    | "html_block"
                    | "math"
                    | "front_matter"
                    | "hard_break"
            )
        {
            ranges.push(node.range());
            end = node.end();
        }
    }
    ranges
}
