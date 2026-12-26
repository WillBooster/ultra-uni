use std::ops::Range;

use super::Fix;

/// Applies the fixes in source order and skips each that overlaps an applied one, which another
/// round can pick up from the new text. Returns `None` if nothing applies.
pub fn apply<'f>(source: &str, fixes: impl IntoIterator<Item = &'f Fix>) -> Option<String> {
    let mut fixes: Vec<(Range<usize>, &Fix)> = fixes
        .into_iter()
        .filter_map(|fix| {
            let start = fix.edits.iter().map(|(range, _)| range.start).min()?;
            let end = fix.edits.iter().map(|(range, _)| range.end).max()?;
            Some((start..end, fix))
        })
        .collect();
    fixes.sort_by_key(|(range, _)| (range.start, range.end));
    let mut edits: Vec<&(Range<usize>, String)> = Vec::new();
    let mut reached = None;
    for (range, fix) in fixes {
        // Adjacent fixes conflict too: two insertions at one place have no defined order.
        if reached.is_some_and(|reached| range.start <= reached) {
            continue;
        }
        reached = Some(range.end);
        edits.extend(&fix.edits);
    }
    if edits.is_empty() {
        return None;
    }
    edits.sort_by_key(|(range, _)| range.start);
    let mut output = String::with_capacity(source.len());
    let mut copied = 0;
    for (range, text) in edits {
        output.push_str(&source[copied..range.start]);
        output.push_str(text);
        copied = range.end;
    }
    output.push_str(&source[copied..]);
    Some(output)
}
