use std::ops::Range;
use tree_sitter::Node;

pub(super) fn missing_expressions(root: Node, source: &str) -> Vec<Range<usize>> {
    let mut ranges = Vec::new();
    let mut missing = false;
    if !root.has_error() {
        return ranges;
    }
    crate::tree::walk_cursor(root, |cursor, _| {
        let node = cursor.node();
        if node.is_missing()
            && node.kind() == "identifier"
            && matches!(cursor.field_name(), Some("value" | "right"))
            || node.is_error()
                && &source[node.byte_range()] == "="
                && node.parent().is_some_and(|p| {
                    matches!(p.kind(), "variable_declaration" | "lexical_declaration")
                })
        {
            missing = true;
            return false;
        }
        if node.is_extra() || node.is_missing() {
            return false;
        }
        if missing && node.child_count() == 0 {
            ranges.push(node.byte_range());
            missing = false;
        }
        true
    });
    if missing {
        ranges.push(source.len()..source.len());
    }
    ranges
}
