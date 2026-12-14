use std::ops::Range;

/// Whitespace that formatting inserts, removes, or replaces; it never changes other characters.
fn is_gap(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\r' | '\n')
}

/// Combines formattings of `source` that each keep their `hidden` ranges byte for byte. Each run
/// of whitespace takes the replacement that every formatting showing any of it agrees on, and
/// stays as written otherwise. A formatting that changed anything but whitespace contributes
/// nothing, which keeps every run that it shows as written.
pub fn agree(source: &str, formattings: &[(String, Vec<Range<usize>>)]) -> String {
    let runs = gaps(source);
    let proposals: Vec<Option<Vec<Range<usize>>>> = formattings
        .iter()
        .map(|(formatted, _)| {
            let proposed = gaps(formatted);
            same_tokens(source, &runs, formatted, &proposed).then_some(proposed)
        })
        .collect();
    let mut result = String::with_capacity(source.len());
    let mut last = 0;
    for (index, gap) in runs.iter().enumerate() {
        result.push_str(&source[last..gap.start]);
        last = gap.end;
        let shown = formattings
            .iter()
            .zip(&proposals)
            .filter(|((_, hidden), _)| !covers(hidden, gap))
            .map(|((formatted, _), proposed)| match proposed {
                Some(proposed) => &formatted[proposed[index].clone()],
                None => &source[gap.clone()],
            });
        result.push_str(agreed(shown).unwrap_or(&source[gap.clone()]));
    }
    result.push_str(&source[last..]);
    result
}

/// The text that every proposal makes, if there is any and they agree.
fn agreed<'a>(mut proposals: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    let first = proposals.next()?;
    proposals.all(|text| text == first).then_some(first)
}

/// The whitespace runs of `text`, one before each other character and one at the end, possibly
/// empty.
fn gaps(text: &str) -> Vec<Range<usize>> {
    let mut gaps = Vec::new();
    let mut start = 0;
    for (index, c) in text.char_indices() {
        if is_gap(c) {
            continue;
        }
        gaps.push(start..index);
        start = index + c.len_utf8();
    }
    gaps.push(start..text.len());
    gaps
}

/// Whether the characters between the gaps are the same in both texts.
fn same_tokens(
    source: &str,
    gaps: &[Range<usize>],
    formatted: &str,
    proposed: &[Range<usize>],
) -> bool {
    gaps.len() == proposed.len()
        && gaps
            .windows(2)
            .zip(proposed.windows(2))
            .all(|(a, b)| source[a[0].end..a[1].start] == formatted[b[0].end..b[1].start])
}

/// Whether `hidden`, sorted and disjoint, holds all of `gap` and the position after it, where
/// formatting can insert text after hidden text.
fn covers(hidden: &[Range<usize>], gap: &Range<usize>) -> bool {
    let index = hidden.partition_point(|range| range.end <= gap.end);
    hidden
        .get(index)
        .is_some_and(|range| range.start < gap.start || range.start == gap.start && !gap.is_empty())
}
