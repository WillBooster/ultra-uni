// Ported from code-gauge (https://github.com/WillBooster/code-gauge) at e8e30d1
// (native/src/preprocessor/structure/statements.rs), licensed under Apache-2.0. Modified: function
// nodes follow ultra-uni's metric definitions, and a block records only its range.

use super::{Directive, Group, Header};
use crate::language::Profile;
use std::ops::Range;
use tree_sitter::Node;

pub(super) fn record(
    groups: &mut [Group],
    headers: &[Header],
    root: Node,
    text: &str,
    profile: &Profile,
) {
    for group in groups.iter_mut().filter(|g| g.splittable) {
        let start = group.tests[0];
        if headers[start + 1..group.end]
            .iter()
            .any(|h| !matches!(h.directive, Directive::Elif(_) | Directive::Else))
        {
            group.splittable = false;
            continue;
        }
        let span = headers[start].range.end..headers[group.end].range.start;
        let arm = &text.as_bytes()[span.clone()];
        let Some(first) = arm.iter().position(|b| !b.is_ascii_whitespace()) else {
            continue;
        };
        let last = arm.iter().rposition(|b| !b.is_ascii_whitespace()).unwrap() + 1;
        let block = statement_block(root, span.start + first..span.start + last, profile);
        if block.is_none()
            || group
                .statements
                .as_ref()
                .is_some_and(|old| Some(old) != block.as_ref())
        {
            group.splittable = false;
            group.statements = None;
        } else {
            group.statements = block;
        }
    }
}

fn statement_block(root: Node, span: Range<usize>, profile: &Profile) -> Option<Range<usize>> {
    let mut node = root.descendant_for_byte_range(span.start, span.start + 1)?;
    loop {
        let parent = node.parent()?;
        if matches!(parent.kind(), "block" | "compound_statement") {
            break;
        }
        node = parent;
    }
    if !node.is_named() || node.start_byte() != span.start {
        return None;
    }
    let parent = node.parent()?;
    std::iter::successors(Some(parent), |n| n.parent())
        .find(|&n| crate::metrics::is_function_definition(n, profile))?;
    loop {
        if node.end_byte() > span.end || !is_statement(node, profile) {
            return None;
        }
        if node.end_byte() == span.end {
            return Some(parent.byte_range());
        }
        node = node.next_sibling()?;
    }
}

fn is_statement(node: Node, profile: &Profile) -> bool {
    if node.has_error()
        || (!node.is_named() && node.kind() != ";")
        || node.kind().starts_with("preproc_")
    {
        return false;
    }
    let mut nodes = vec![node];
    while let Some(n) = nodes.pop() {
        if crate::metrics::is_function_definition(n, profile) || n.kind().contains("lambda") {
            return false;
        }
        nodes.extend(n.named_children(&mut n.walk()));
    }
    true
}
