use std::ops::Range;

use tree_sitter::{Node, Tree};

use crate::tree::{KindCache, walk};

/// Removes trailing whitespace (including the `\r` of CRLF) and trailing blank lines outside
/// value regions and `hidden` text, and ends non-empty code with a single newline unless it ends
/// inside one.
pub fn format(
    language: &str,
    source: &str,
    tree: Option<&Tree>,
    hidden: &[Range<usize>],
) -> String {
    let values = value_ranges(language, source, tree);
    // A newline appended inside a value reaching EOF (for example Ruby __END__ data)
    // would change that value. Hidden text ends at a line break, so it takes one.
    let ends_in_value = values.last().is_some_and(|range| range.end == source.len());
    let ranges = protect_hidden(values, hidden);
    // A value region can reach the end of the file, where the trailing blank run then stops.
    let trimmed_end = source.trim_end_matches(['\n', ' ', '\t', '\r']).len();
    let content_end = trimmed_end.max(ranges.last().map_or(0, |range| range.end));
    let mut formatted = String::with_capacity(content_end + 1);
    let mut last = 0;
    for range in trailing_whitespace(source, &ranges) {
        if range.start >= content_end {
            break;
        }
        formatted.push_str(&source[last..range.start]);
        last = range.end;
    }
    formatted.push_str(&source[last..content_end]);
    if !formatted.is_empty() && !ends_in_value && !formatted.ends_with('\n') {
        formatted.push('\n');
    }
    formatted
}

/// Value regions and `hidden` text, in document order and disjoint.
pub fn protected_ranges(
    language: &str,
    source: &str,
    tree: Option<&Tree>,
    hidden: &[Range<usize>],
) -> Vec<Range<usize>> {
    protect_hidden(value_ranges(language, source, tree), hidden)
}

fn protect_hidden(values: Vec<Range<usize>>, hidden: &[Range<usize>]) -> Vec<Range<usize>> {
    if hidden.is_empty() {
        return values;
    }
    merge(values.into_iter().chain(hidden.iter().cloned()).collect())
}

/// Byte ranges of the outermost value regions, in document order and disjoint.
fn value_ranges(language: &str, source: &str, tree: Option<&Tree>) -> Vec<Range<usize>> {
    let Some(tree) = tree else {
        return Vec::new();
    };
    let mut ranges = Vec::new();
    collect_value_ranges(language, source, tree.root_node(), &mut ranges);
    if language == "php" {
        ranges.extend(php_template_ranges(source, tree.root_node()));
    }
    if matches!(language, "php" | "javascript" | "tsx") {
        ranges = merge(ranges);
    }
    ranges
}

pub fn merge(mut ranges: Vec<Range<usize>>) -> Vec<Range<usize>> {
    ranges.sort_unstable_by_key(|range| range.start);
    ranges.dedup_by(|next, previous| {
        if next.start <= previous.end {
            previous.end = previous.end.max(next.end);
            true
        } else {
            false
        }
    });
    ranges
}

/// Everything outside `<?php ... ?>` is template text that PHP prints, including whitespace the
/// grammar leaves outside every node.
fn php_template_ranges(source: &str, root: Node) -> Vec<Range<usize>> {
    let mut ranges = Vec::new();
    let mut template_start = Some(0);
    walk(root, |node, _| {
        match node.kind() {
            "php_tag" => {
                if let Some(start) = template_start.take() {
                    ranges.push(start..node.start_byte());
                }
            }
            "php_end_tag" => template_start = Some(node.end_byte()),
            _ => return true,
        }
        false
    });
    if let Some(start) = template_start {
        ranges.push(start..source.len());
    }
    ranges.retain(|range| !range.is_empty());
    ranges
}

pub fn php_halt_start(root: Node) -> Option<usize> {
    let mut offset = None;
    walk(root, |node, depth| {
        if offset.is_none() && node.kind() == "halt_compiler_statement" {
            offset = Some(node.start_byte());
        }
        offset.is_none() && (depth == 0 || node.is_error())
    });
    offset
}

/// Byte ranges of whitespace before each line break or the end of `source`, excluding whitespace
/// inside `values` where it is part of the value.
pub fn trailing_whitespace(
    source: &str,
    values: &[Range<usize>],
) -> impl Iterator<Item = Range<usize>> {
    let mut line_start = 0;
    let mut values = values;
    source.split_inclusive('\n').filter_map(move |line| {
        let content = line.strip_suffix('\n').unwrap_or(line);
        let end = line_start + content.len();
        let mut start = line_start + content.trim_end_matches([' ', '\t', '\r']).len();
        line_start += line.len();
        if start == end {
            return None;
        }
        while values.first().is_some_and(|value| value.end <= start) {
            values = &values[1..];
        }
        if let Some(value) = values.first().filter(|value| value.start <= start) {
            start = value.end;
        }
        (start < end).then_some(start..end)
    })
}

/// Collects the outermost value nodes, because a grammar can leave value bytes outside every
/// child node, such as the leading whitespace of a Rust raw string or a whitespace-only PHP heredoc
/// body.
fn collect_value_ranges(language: &str, source: &str, root: Node, ranges: &mut Vec<Range<usize>>) {
    let mut kinds = KindCache::new();
    walk(root, |node, _| {
        let kind = kinds.get(node.kind_id(), || value_kind(language, node.kind()));
        match kind {
            ValueKind::Dart => {
                collect_dart_strings(node, ranges);
                return false;
            }
            ValueKind::Jsx => {
                collect_jsx_gaps(node, ranges);
                return true;
            }
            ValueKind::Element if !is_preformatted_element(source, node) => return true,
            // Anonymous tokens include keywords such as TypeScript's `string` type.
            ValueKind::Literal if !node.is_named() => return true,
            ValueKind::Other => return true,
            _ => {}
        }
        let mut range = node.byte_range();
        // The grammar ends an element without an end tag at its last child, before the whitespace
        // that is still its content.
        if matches!(kind, ValueKind::Element)
            && !node
                .children(&mut node.walk())
                .any(|child| matches!(child.kind(), "end_tag" | "self_closing_tag"))
        {
            range.end += leading_whitespace(&source[range.end..]);
        }
        ranges.push(range);
        false
    });
}

#[derive(Clone, Copy)]
enum ValueKind {
    Dart,
    Jsx,
    Element,
    Escape,
    Literal,
    Other,
}

fn value_kind(language: &str, kind: &str) -> ValueKind {
    match kind {
        "string_literal" if language == "dart" => ValueKind::Dart,
        "jsx_element" => ValueKind::Jsx,
        "element" => ValueKind::Element,
        "concatenated_string" | "chained_string" | "string_array" => ValueKind::Other,
        // An escaped space is a value byte even outside a literal.
        _ if kind.contains("escape_sequence") => ValueKind::Escape,
        _ if is_literal_kind(language, kind) => ValueKind::Literal,
        _ => ValueKind::Other,
    }
}

fn collect_dart_strings(node: Node, ranges: &mut Vec<Range<usize>>) {
    let mut cursor = node.walk();
    let mut start = node.start_byte();
    for part in node.children(&mut cursor) {
        match part.kind() {
            "string_start" => start = part.start_byte(),
            "string_end" => ranges.push(start..part.end_byte()),
            _ => {}
        }
    }
}

fn collect_jsx_gaps(node: Node, ranges: &mut Vec<Range<usize>>) {
    // The scanner can leave whitespace-only text between tags and expressions outside any token.
    let mut end = node.start_byte();
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if end < child.start_byte() {
            ranges.push(end..child.start_byte());
        }
        end = child.end_byte();
    }
}

fn leading_whitespace(text: &str) -> usize {
    text.bytes().take_while(u8::is_ascii_whitespace).count()
}

/// An HTML `<pre>` or `<textarea>` element, whose text keeps its whitespace; the grammar's `text`
/// nodes exclude the whitespace at their edges.
fn is_preformatted_element(source: &str, node: Node) -> bool {
    node.child(0)
        .and_then(|start_tag| start_tag.named_child(0))
        .filter(|name| name.kind() == "tag_name")
        .is_some_and(|name| {
            let name = &source[name.byte_range()];
            name.eq_ignore_ascii_case("pre") || name.eq_ignore_ascii_case("textarea")
        })
}

pub fn is_literal_kind(language: &str, kind: &str) -> bool {
    [
        "string",
        "heredoc",
        "nowdoc",
        "quasiquote",
        "uninterpreted",
        "regex",
        "subshell",
        "attribute_value",
    ]
    .iter()
    .any(|keyword| kind.contains(keyword))
        // HTML raw text, and JSP (embedded-template) text and code, whose inner literals no
        // grammar models.
        || matches!(kind, "raw_text" | "jsx_text")
        || (language == "jsp" && matches!(kind, "code" | "content"))
}

#[cfg(test)]
mod tests {
    #[test]
    fn whitespace_cleanup_adds_a_newline_after_the_typescript_string_keyword() {
        let source = "type A = string";
        let (_, tree) = crate::parse::parse("typescript", source).unwrap();
        let tree = tree.unwrap();
        assert_eq!(
            super::format("typescript", source, Some(&tree), &[]),
            "type A = string\n"
        );
    }
}
