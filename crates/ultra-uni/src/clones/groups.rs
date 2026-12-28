//! Groups of copies, from pairs of them.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

use super::pairs::{Pair, Run};
use super::units::CloneSource;
use super::{CloneCopy, CloneGroup};

/// Two runs are the same copy when they share at least this percentage of the longer one. The
/// pairs of one copy can end at different statements, because its partners are edited differently.
const SAME_COPY_PERCENT: u64 = 80;

struct Occurrence {
    run: Run,
    matched: Vec<u32>,
}

/// The copies of a group by where they are, with the tokens that match another copy.
type Copies = Vec<(Run, BTreeSet<u32>)>;

pub(super) fn group(
    files: &[&CloneSource],
    paths: &[&str],
    pairs: Vec<Pair>,
    min_similarity: u32,
) -> Vec<CloneGroup> {
    let occurrences: Vec<Occurrence> = pairs
        .into_iter()
        .flat_map(|pair| pair.runs.into_iter().zip(pair.matched))
        .map(|(run, matched)| Occurrence { run, matched })
        .collect();
    let mut groups = Groups::new(occurrences.len());
    // The two runs of a pair are neighbors.
    for index in (0..occurrences.len()).step_by(2) {
        groups.join(index, index + 1);
    }
    let mut order: Vec<_> = (0..occurrences.len()).collect();
    order.sort_by_key(|&index| position(&occurrences[index].run));
    // The copies of a group must not differ more than those of a pair.
    let same_percent = SAME_COPY_PERCENT.max(min_similarity.into());
    join_same_copies(files, &occurrences, &order, same_percent, &mut groups);
    let mut members: BTreeMap<usize, Copies> = BTreeMap::new();
    for index in order {
        let copies = members.entry(groups.root(index)).or_default();
        let Occurrence { run, matched } = &occurrences[index];
        match copies.last_mut().filter(|(last, _)| overlap(last, run)) {
            Some((last, tokens)) => {
                if run.units.len() > last.units.len() {
                    *last = run.clone();
                }
                tokens.extend(matched);
            }
            None => copies.push((run.clone(), matched.iter().copied().collect())),
        }
    }
    let mut members: Vec<Copies> = members.into_values().collect();
    members.retain(|copies| copies.len() > 1);
    for (run, tokens) in members.iter_mut().flatten() {
        // An overlapping run that was not kept can match beyond this one.
        let covered = files[run.file].tokens_in(&run.units);
        tokens.retain(|token| covered.contains(token));
    }
    drop_redundant(files, &mut members);
    let mut found: Vec<_> = (members.into_iter())
        .map(|copies| describe(files, paths, copies))
        .collect();
    found.sort_by_key(|group| Reverse(group.redundant_lines));
    found
}

fn position(run: &Run) -> (usize, u32, Reverse<u32>) {
    (run.file, run.units.start, Reverse(run.units.end))
}

fn overlap(a: &Run, b: &Run) -> bool {
    a.file == b.file && a.units.start < b.units.end && b.units.start < a.units.end
}

/// `order` lists the occurrences by their positions.
fn join_same_copies(
    files: &[&CloneSource],
    occurrences: &[Occurrence],
    order: &[usize],
    same_percent: u64,
    groups: &mut Groups,
) {
    // Different runs that can still overlap later ones, each by its first occurrence.
    let mut open: Vec<usize> = Vec::new();
    for &index in order {
        let run = &occurrences[index].run;
        open.retain(|&other| overlap(&occurrences[other].run, run));
        let mut is_known = false;
        for &other in &open {
            let earlier = &occurrences[other].run;
            let shared = run.units.start..run.units.end.min(earlier.units.end);
            let size = |units| u64::from(files[run.file].size_of(units));
            let longer = size(&run.units).max(size(&earlier.units));
            if size(&shared) * 100 >= longer * same_percent {
                groups.join(index, other);
            }
            is_known |= earlier == run;
        }
        if !is_known {
            open.push(index);
        }
    }
}

/// Drops the groups that say nothing new: those whose copies are each a part of a copy of one
/// larger group that has the same matching lines there, and those whose copies each consist of several copies of a smaller group.
fn drop_redundant(files: &[&CloneSource], groups: &mut Vec<Copies>) {
    let mut copies: Vec<(&Run, usize, &BTreeSet<u32>)> = (groups.iter().enumerate())
        .flat_map(|(group, copies)| {
            copies
                .iter()
                .map(move |(run, matched)| (run, group, matched))
        })
        .collect();
    copies.sort_by_key(|&(run, group, _)| (position(run), group));
    let size = |run: &Run| u64::from(files[run.file].size_of(&run.units));
    // For a pair of an outer and an inner group, how many inner copies each outer copy holds, and
    // the tokens and the last of those.
    let mut held: BTreeMap<(usize, usize), BTreeMap<usize, (usize, u64, usize)>> = BTreeMap::new();
    let mut open: Vec<usize> = Vec::new();
    for (index, &(run, group, _)) in copies.iter().enumerate() {
        open.retain(|&outer| overlap(copies[outer].0, run));
        for &outer in &open {
            let (holder, other, _) = copies[outer];
            if other != group && holder != run && run.units.end <= holder.units.end {
                let (count, tokens, last) = held
                    .entry((other, group))
                    .or_default()
                    .entry(outer)
                    .or_default();
                *count += 1;
                *tokens += size(run);
                *last = index;
            }
        }
        open.push(index);
    }
    let mut is_redundant = vec![false; groups.len()];
    let repeats = |(&copy, &(count, tokens, _)): (&usize, &(usize, u64, usize))| {
        count > 1 && tokens * 100 >= size(copies[copy].0) * SAME_COPY_PERCENT
    };
    for (&(outer, _), holders) in &held {
        is_redundant[outer] |= holders.len() == groups[outer].len() && holders.iter().all(repeats);
    }
    let shows_lines = |(&outer, &(count, _, inner)): (&usize, &(usize, u64, usize))| {
        let (run, _, matched) = copies[outer];
        count == 1 && has_lines(files[run.file], matched, copies[inner].2)
    };
    // A group that goes away shows its parts no more.
    let is_shown: Vec<bool> = is_redundant
        .iter()
        .map(|is_redundant| !is_redundant)
        .collect();
    for (&(outer, inner), holders) in &held {
        is_redundant[inner] |= is_shown[outer]
            && holders.len() == groups[inner].len()
            && holders.iter().all(shows_lines);
    }
    let mut is_redundant = is_redundant.into_iter();
    groups.retain(|_| !is_redundant.next().unwrap_or(false));
}

/// Whether each line with a token of `part` has one of `whole`.
fn has_lines(file: &CloneSource, whole: &BTreeSet<u32>, part: &BTreeSet<u32>) -> bool {
    part.difference(whole).all(|&token| {
        let (first, last) = file.tokens[token as usize].lines;
        let has_line = |neighbor: Option<&u32>| {
            neighbor.is_some_and(|&neighbor| {
                let lines = file.tokens[neighbor as usize].lines;
                lines.0 <= first && last <= lines.1
            })
        };
        has_line(whole.range(..token).next_back()) || has_line(whole.range(token..).next())
    })
}

fn describe(files: &[&CloneSource], paths: &[&str], copies: Copies) -> CloneGroup {
    let copies: Vec<CloneCopy> = (copies.into_iter())
        .map(|(run, matched)| {
            let file = files[run.file];
            let mut lines = BTreeSet::new();
            for &token in &matched {
                let (first, last) = file.tokens[token as usize].lines;
                lines.extend(first..=last);
            }
            let first = &file.units[run.units.start as usize];
            // The last sibling ends the run, and what it holds ends no later.
            let end = (file.units[run.units.start as usize..run.units.end as usize].iter())
                .map(|unit| unit.end)
                .max()
                .unwrap_or(first.end);
            CloneCopy {
                path: paths[run.file].to_owned(),
                start: first.start,
                end,
                tokens: matched.len() as u32,
                line_numbers: lines.into_iter().collect(),
            }
        })
        .collect();
    let lines = copies.iter().map(|copy| copy.line_numbers.len() as u32);
    CloneGroup {
        redundant_lines: lines.clone().sum::<u32>() - lines.max().unwrap_or(0),
        copies,
    }
}

/// Occurrences joined into groups, each represented by its first member.
struct Groups(Vec<usize>);

impl Groups {
    fn new(count: usize) -> Self {
        Self((0..count).collect())
    }

    fn join(&mut self, a: usize, b: usize) {
        let (a, b) = (self.root(a), self.root(b));
        self.0[a.max(b)] = a.min(b);
    }

    fn root(&mut self, mut index: usize) -> usize {
        while self.0[index] != index {
            self.0[index] = self.0[self.0[index]];
            index = self.0[index];
        }
        index
    }
}
