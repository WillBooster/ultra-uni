use std::ops::Range;

use tree_sitter::{Node, Tree};

use crate::tree::{first_code_child, next_code_sibling, walk};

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

/// Value regions and text that the selected build hides, in document order and disjoint.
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
    collect_value_ranges(language, source, tree.root_node(), &mut ranges, true);
    if language == "php" {
        ranges.extend(php_template_ranges(source, tree.root_node()));
    }
    if language == "css" {
        ranges.extend(ambiguous_css_values(tree.root_node(), source));
    }
    if matches!(language, "php" | "javascript" | "tsx" | "css") {
        ranges = merge(ranges);
    }
    ranges
}

pub fn merge(mut ranges: Vec<Range<usize>>) -> Vec<Range<usize>> {
    ranges.sort_by_key(|range| range.start);
    let mut merged: Vec<Range<usize>> = Vec::with_capacity(ranges.len());
    for range in ranges {
        match merged.last_mut() {
            Some(last) if range.start <= last.end => last.end = last.end.max(range.end),
            _ => merged.push(range),
        }
    }
    merged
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

pub fn php_halt_start(root: Node, source: &str) -> Option<usize> {
    let mut offset = None;
    walk(root, |node, depth| {
        if offset.is_none()
            && node.kind() == "expression_statement"
            && !node.has_error()
            && first_code_child(node).is_some_and(|call| is_php_halt(call, source))
        {
            offset = Some(node.start_byte());
        }
        offset.is_none() && (depth == 0 || node.is_error())
    });
    offset
}

fn is_php_halt(call: Node, source: &str) -> bool {
    call.kind() == "function_call_expression"
        && call.child_by_field_name("function").is_some_and(|name| {
            name.kind() == "name"
                && source[name.byte_range()].eq_ignore_ascii_case("__halt_compiler")
        })
        && call
            .child_by_field_name("arguments")
            .is_some_and(|args| first_code_child(args).is_none())
}

/// Byte ranges of whitespace before each line break or the end of `source`, excluding whitespace
/// inside `values` where it is part of the value.
pub fn trailing_whitespace(source: &str, values: &[Range<usize>]) -> Vec<Range<usize>> {
    let mut ranges = Vec::new();
    let mut line_start = 0;
    for line in source.split_inclusive('\n') {
        let content = line.strip_suffix('\n').unwrap_or(line);
        let end = line_start + content.len();
        let mut start = line_start + content.trim_end_matches([' ', '\t', '\r']).len();
        let index = values.partition_point(|value| value.end <= start);
        if let Some(value) = values.get(index).filter(|value| value.start <= start) {
            start = value.end;
        }
        if start < end {
            ranges.push(start..end);
        }
        line_start += line.len();
    }
    ranges
}

/// Whether the node joins separate literals, whose parts are protected one by one because the
/// whitespace between them is code. Dart puts adjacent literals in one `string_literal` whose named
/// children are all quoted literals, while other grammars' `string_literal` holds fragments.
fn is_concatenation(node: Node) -> bool {
    if matches!(
        node.kind(),
        "concatenated_string" | "chained_string" | "string_array"
    ) {
        return true;
    }
    let mut cursor = node.walk();
    let mut count = 0;
    for part in node
        .named_children(&mut cursor)
        .filter(|child| !child.is_extra())
    {
        if !part.kind().contains("string_literal") {
            return false;
        }
        count += 1;
    }
    count > 1
}

/// Collects the outermost value nodes, because a grammar can leave value bytes outside every
/// child node, such as the leading whitespace of a Rust raw string or a whitespace-only PHP heredoc
/// body.
fn collect_value_ranges(
    language: &str,
    source: &str,
    root: Node,
    ranges: &mut Vec<Range<usize>>,
    expand_inactive: bool,
) {
    walk(root, |node, _| {
        let kind = node.kind();
        if kind == "preproc_inactive" && language == "csharp" {
            collect_inactive_values(source, node, ranges, expand_inactive);
            return false;
        }
        if kind == "jsx_element" {
            collect_jsx_gaps(node, ranges);
        }
        // Anonymous tokens are keywords and punctuation, such as TypeScript's `string` type.
        if !is_value_node(language, source, node) {
            return true;
        }
        let mut range = node.byte_range();
        if language == "css" && open_custom_property(node, source) {
            range.end = next_code_sibling(node).map_or(source.len(), |next| next.start_byte());
        }
        // The grammar ends an element without an end tag at its last child, before the whitespace
        // that is still its content.
        let mut cursor = node.walk();
        if kind == "element"
            && !node
                .children(&mut cursor)
                .any(|child| matches!(child.kind(), "end_tag" | "self_closing_tag"))
        {
            range.end += leading_whitespace(&source[range.end..]);
        }
        ranges.push(range);
        false
    });
}

fn is_value_node(language: &str, source: &str, node: Node) -> bool {
    let kind = node.kind();
    node.is_named()
            && is_literal_kind(language, kind)
            && !is_concatenation(node)
            // An escaped space is a value byte even where no value node encloses it.
            || kind.contains("escape_sequence")
            || is_preformatted_element(source, node)
            || language == "css" && custom_property(node, source)
}

fn collect_inactive_values(source: &str, node: Node, ranges: &mut Vec<Range<usize>>, expand: bool) {
    if !expand {
        ranges.push(node.byte_range());
        return;
    }
    let span = crate::csharp::inactive_body(source, node);
    let body = &source[span.clone()];
    if let Some(tree) = crate::csharp::parse_inactive_body(body) {
        let mut values = Vec::new();
        collect_value_ranges("csharp", body, tree.root_node(), &mut values, false);
        ranges.extend(
            values
                .into_iter()
                .map(|range| span.start + range.start..span.start + range.end),
        );
    } else if !span.is_empty() {
        ranges.push(span);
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
    node.kind() == "element"
        && node
            .child(0)
            .and_then(|start_tag| start_tag.named_child(0))
            .filter(|name| name.kind() == "tag_name")
            .is_some_and(|name| {
                let name = &source[name.byte_range()];
                name.eq_ignore_ascii_case("pre") || name.eq_ignore_ascii_case("textarea")
            })
}

fn is_literal_kind(language: &str, kind: &str) -> bool {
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

/// A custom property's value includes sibling comments and whitespace up to the closing brace.
pub fn open_custom_property(node: Node, source: &str) -> bool {
    custom_property(node, source)
        && node
            .child(node.child_count().saturating_sub(1))
            .is_none_or(|child| child.kind() != ";")
}

pub fn ambiguous_css_values(root: Node, source: &str) -> Vec<Range<usize>> {
    let mut ranges: Vec<Range<usize>> = Vec::new();
    walk(root, |node, _| {
        if ranges
            .last()
            .is_some_and(|value| value.contains(&node.start_byte()))
        {
            return false;
        }
        if node.kind() != "rule_set"
            || !dashed_ident(&source[node.byte_range()])
            || !node.parent().is_some_and(|parent| parent.kind() == "block")
            || !first_code_child(node)
                .is_some_and(|selectors| source[selectors.byte_range()].contains(':'))
        {
            return true;
        }
        // A nested rule starting with a custom property can consume following siblings as its value.
        let end = std::iter::successors(node.next_sibling(), Node::next_sibling)
            .find_map(css_value_terminator)
            .unwrap_or(source.len());
        ranges.push(node.start_byte()..end);
        false
    });
    ranges
}

fn css_value_terminator(node: Node) -> Option<usize> {
    if matches!(node.kind(), ";" | "}") {
        return Some(node.start_byte());
    }
    let last = node.child(node.child_count().checked_sub(1)?)?;
    (last.kind() == ";").then(|| last.start_byte())
}

pub fn custom_property(node: Node, source: &str) -> bool {
    node.kind() == "declaration" && dashed_ident(&source[node.byte_range()])
}

fn dashed_ident(text: &str) -> bool {
    strip_css_hyphen(text).and_then(strip_css_hyphen).is_some()
}

fn strip_css_hyphen(name: &str) -> Option<&str> {
    if let Some(rest) = name.strip_prefix('-') {
        return Some(rest);
    }
    let escape = name.strip_prefix('\\')?;
    if let Some(rest) = escape.strip_prefix('-') {
        return Some(rest);
    }
    let digits = escape
        .bytes()
        .take(6)
        .take_while(u8::is_ascii_hexdigit)
        .count();
    let (hex, rest) = escape.split_at(digits);
    if u32::from_str_radix(hex, 16).ok()? != u32::from(b'-') {
        return None;
    }
    Some(
        rest.strip_prefix("\r\n")
            .or_else(|| rest.strip_prefix([' ', '\t', '\r', '\n', '\x0c']))
            .unwrap_or(rest),
    )
}
