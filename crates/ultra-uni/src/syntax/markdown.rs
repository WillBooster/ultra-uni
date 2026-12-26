use std::ops::Range;

use pulldown_cmark::{Event, Options, Parser, Tag};

use super::{SyntaxTree, TreeBuilder};

pub(crate) fn parser(source: &str) -> Parser<'_> {
    Parser::new_ext(
        source,
        Options::ENABLE_GFM
            | Options::ENABLE_TABLES
            | Options::ENABLE_TASKLISTS
            | Options::ENABLE_FOOTNOTES
            | Options::ENABLE_STRIKETHROUGH
            | Options::ENABLE_YAML_STYLE_METADATA_BLOCKS
            | Options::ENABLE_PLUSES_DELIMITED_METADATA_BLOCKS
            | Options::ENABLE_MATH,
    )
}

pub fn parse(source: &str) -> SyntaxTree<'_> {
    let mut builder = TreeBuilder::new(source);
    builder.open("document", 0);
    for (event, range) in parser(source).into_offset_iter() {
        append(&mut builder, event, range);
    }
    builder.close(source.len());
    builder.finish()
}

fn append(builder: &mut TreeBuilder, event: Event, range: Range<usize>) {
    match event {
        Event::Start(tag) => builder.open(label(&tag), range.start),
        Event::End(_) => builder.close(range.end),
        Event::Html(text) | Event::InlineHtml(text) if text.starts_with("<!--") => {
            builder.comment(range)
        }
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
        Tag::HtmlBlock => "html_block",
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
