use std::cmp::Reverse;
use std::ops::Range;

use crate::functions::{CognitiveBlock, Function, FunctionDetails};
use crate::lint::LineIndex;

pub(super) fn rank(
    functions: &mut [Function],
    controls: Vec<(usize, Range<usize>)>,
    lines: &LineIndex,
) {
    for (owner, range) in controls {
        add(&mut functions[owner], range, None, lines);
    }
    for index in 0..functions.len() {
        let function = &functions[index];
        if let Some(parent) = function.parent {
            let name = function.details.as_ref().unwrap().name.clone();
            let range = function.range.clone();
            add(&mut functions[parent], range, name, lines);
        }
    }
    for function in functions {
        select(function.details.as_mut().unwrap());
    }
}

fn add(function: &mut Function, range: Range<usize>, name: Option<Box<str>>, lines: &LineIndex) {
    let details = function.details.as_mut().unwrap();
    details.cognitive_blocks.push(CognitiveBlock {
        start: lines.position(range.start),
        end: lines.position(range.end),
        cognitive_complexity: 0,
        name,
    });
}

fn select(details: &mut FunctionDetails) {
    let contributions = &details.cognitive_contributions;
    let blocks = &mut details.cognitive_blocks;
    if contributions.is_empty() || blocks.is_empty() {
        blocks.clear();
        return;
    }
    let mut prefix = Vec::with_capacity(contributions.len() + 1);
    prefix.push(0);
    let mut total = 0;
    for contribution in contributions {
        total += contribution.points;
        prefix.push(total);
    }
    let before = |position| prefix[contributions.partition_point(|item| item.start < position)];
    blocks.sort_unstable_by_key(|block| (block.start, Reverse(block.end)));
    // Contributions identify their starts only. Two controls starting together
    // cannot be separated by position, so only the enclosing range is eligible.
    blocks.dedup_by_key(|block| block.start);
    for block in blocks.iter_mut() {
        block.cognitive_complexity = before(block.end) - before(block.start);
    }
    blocks.retain(|block| block.cognitive_complexity > 0);
    discard_wrappers(blocks, total);
    blocks.sort_by_key(|block| Reverse(block.cognitive_complexity));
    blocks.truncate(3);
    blocks.shrink_to_fit();
}

fn discard_wrappers(blocks: &mut Vec<CognitiveBlock>, total: u64) {
    let mut next = 0;
    let mut kept = 0;
    while next < blocks.len() {
        let block = &blocks[next];
        let rest = &blocks[next + 1..];
        let count = rest.partition_point(|child| child.start < block.end);
        let points = block.cognitive_complexity;
        if points > total / 2 && child_points(&rest[..count]) >= points - points / 4 {
            next += 1;
        } else {
            blocks.swap(kept, next);
            kept += 1;
            next += count + 1;
        }
    }
    blocks.truncate(kept);
}

fn child_points(mut children: &[CognitiveBlock]) -> u64 {
    let mut sum = 0;
    while let Some((child, rest)) = children.split_first() {
        sum += child.cognitive_complexity;
        children = &rest[rest.partition_point(|other| other.start < child.end)..];
    }
    sum
}
