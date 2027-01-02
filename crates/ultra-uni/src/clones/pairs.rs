//! Pairs of runs of sibling statements that copy each other.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::ops::Range;

use super::CloneOptions;
use super::units::{Class, CloneSource, Hash, Token};

/// The least number of tokens in the consecutive statements that suggest a copy. Statements that
/// agree in their names are stronger evidence than those that agree in their shape.
const TEXT_SEED_TOKENS: u32 = 11;
const SHAPE_SEED_TOKENS: u32 = 30;
// An edit inside a statement can change both seeds. Matching one edge still requires a
// token alignment, so limit the size of the statements it puts into the quadratic comparison.
const EDGE_TOKENS: usize = 20;
const MAX_EDGE_STATEMENT: usize = 120;
/// A seed is compared with this many earlier ones of its kind, so boilerplate that repeats
/// throughout a project takes linear time. Copies further apart are linked through those between.
const LINKS: usize = 8;
/// The most tokens between two seeds of one pair.
const MAX_GAP_TOKENS: u32 = 60;
/// The most statements between two seeds that are aligned one by one.
const MAX_ALIGNED_GAP: usize = 48;
/// The most tokens of a statement that is compared with one of another shape.
const MAX_EDITED_TOKENS: usize = 400;
/// The most pairs of statements between two seeds that are compared in spite of their shapes.
const MAX_EDITED_PAIRS: usize = 100;
/// How many pairs being built a seed is offered to, most recent first.
const MAX_OPEN_CHAINS: usize = 64;
/// How often all statements of a file can take part in extending chains. Statements of one shape
/// are alike at every distance, so each chain among them could otherwise extend over all of them.
const MAX_EXTENSIONS: u64 = 32;
/// How often the tokens of an alignment can be compared to find its runs. Splitting in halves
/// compares them once per level, but uneven splits would take quadratic time.
const MAX_COMPARISONS: u64 = 16;
/// The least percentage of the names and literals that must be spelled alike. Below it, two runs
/// share the shape of their code but not what it does.
const MIN_SAME_SPELLING: u32 = 50;

/// A run of sibling statements in a file, by the units it covers.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Run {
    pub file: usize,
    pub units: Range<u32>,
}

pub(super) struct Pair {
    pub runs: [Run; 2],
    /// The matching tokens of each run.
    pub matched: [Vec<u32>; 2],
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Link {
    files: (u32, u32),
    units: (u32, u32),
}

pub(super) fn find(files: &[&CloneSource], options: CloneOptions) -> Vec<Pair> {
    let links = links(files, options.min_tokens);
    let mut pairs = Vec::new();
    for group in links.chunk_by(|a, b| a.files == b.files) {
        let (a, b) = group[0].files;
        let files = [files[a as usize], files[b as usize]];
        let tokens = files.map(|file| file.tokens.len()).into_iter().min();
        let comparison = Comparison {
            indexes: [a as usize, b as usize],
            files,
            options,
            extension_work: Cell::new(tokens.unwrap_or(0) as u64 * MAX_EXTENSIONS),
        };
        for aligned in comparison.alignments(comparison.chains(group)) {
            comparison.collect(&aligned, &mut pairs);
        }
    }
    pairs
}

/// The statements where equal seeds start, in ascending order.
fn links(files: &[&CloneSource], min_tokens: u32) -> Vec<Link> {
    // A longer seed would reach beyond the smallest copies.
    let [text_tokens, shape_tokens] =
        [TEXT_SEED_TOKENS, SHAPE_SEED_TOKENS].map(|tokens| tokens.min(min_tokens));
    let mut seeds = Vec::new();
    let mut edges = Vec::new();
    for (file, source) in files.iter().enumerate() {
        for (unit, _) in source.units.iter().enumerate() {
            let location = |key| (key, file as u32, unit as u32);
            seeds.extend(
                [
                    source.seed(unit, text_tokens, true),
                    source.seed(unit, shape_tokens, false),
                ]
                .into_iter()
                .flatten()
                .map(location),
            );
            edges.extend(
                [source.edge(unit, false), source.edge(unit, true)]
                    .into_iter()
                    .flatten()
                    .map(location),
            );
        }
    }
    let mut links = Vec::new();
    link_seeds(&mut links, seeds, usize::MAX);
    // A common prefix alone can link each statement in a long copy to the wrong repetition.
    // Use edges only where all occurrences can see each other.
    link_seeds(&mut links, edges, LINKS);
    links.sort_unstable();
    links.dedup();
    links
}

fn link_seeds(links: &mut Vec<Link>, mut seeds: Vec<(u64, u32, u32)>, max_count: usize) {
    seeds.sort_unstable();
    for group in seeds.chunk_by(|a, b| a.0 == b.0) {
        if group.len() > max_count {
            continue;
        }
        for (index, &(_, file, unit)) in group.iter().enumerate() {
            let earlier = &group[index.saturating_sub(LINKS)..index];
            links.extend(earlier.iter().map(|&(_, other, start)| Link {
                files: (other, file),
                units: (start, unit),
            }));
        }
    }
}

impl CloneSource {
    /// Identifies the statements from `unit` on that hold at least `tokens` tokens.
    fn seed(&self, unit: usize, tokens: u32, by_text: bool) -> Option<u64> {
        let first = self.units.get(unit)?.tokens.start;
        let mut key = Hash::default();
        key.add(u64::from(by_text));
        for unit in &self.units[unit..] {
            key.add(if by_text { unit.text } else { unit.shape });
            if unit.tokens.end - first >= tokens {
                return Some(key.0);
            }
        }
        None
    }

    fn edge(&self, unit: usize, suffix: bool) -> Option<u64> {
        let tokens = self.tokens_of(unit as u32);
        if tokens.len() <= EDGE_TOKENS || tokens.len() > MAX_EDGE_STATEMENT {
            return None;
        }
        let mut key = Hash::default();
        key.add(u64::from(suffix));
        let start = if suffix {
            tokens.len() - EDGE_TOKENS
        } else {
            0
        };
        for token in &tokens[start..start + EDGE_TOKENS] {
            key.add(token.text);
        }
        Some(key.0)
    }

    fn tokens_of(&self, unit: u32) -> &[Token] {
        let Range { start, end } = self.units[unit as usize].tokens;
        &self.tokens[start as usize..end as usize]
    }

    /// The tokens before `unit`.
    fn offset(&self, unit: u32) -> u32 {
        self.units
            .get(unit as usize)
            .map_or(self.tokens.len() as u32, |unit| unit.tokens.start)
    }

    pub(super) fn tokens_in(&self, units: &Range<u32>) -> Range<u32> {
        self.offset(units.start)..self.offset(units.end)
    }

    pub(super) fn size_of(&self, units: &Range<u32>) -> u32 {
        self.tokens_in(units).len() as u32
    }
}

/// Matching units of two files.
type Match = (u32, u32);

/// Statements that match, with the tokens that do if the renamings agree.
struct Aligned {
    units: Match,
    common: Vec<Match>,
    words: u32,
    /// How many of the names and literals are spelled alike.
    same_words: u32,
}

struct Comparison<'a> {
    indexes: [usize; 2],
    files: [&'a CloneSource; 2],
    options: CloneOptions,
    /// The tokens that chains can still extend over.
    extension_work: Cell<u64>,
}

impl Comparison<'_> {
    /// Joins links that follow each other in both files with small gaps.
    fn chains(&self, links: &[Link]) -> Vec<Vec<Match>> {
        let mut done = Vec::new();
        let mut open: Vec<Vec<Match>> = Vec::new();
        let same_file = self.indexes[0] == self.indexes[1];
        for link in links {
            let (a, b) = link.units;
            let mut index = 0;
            while index < open.len() {
                let &(last, _) = open[index].last().expect("a chain has a link");
                if self.gap(0, last, a) > MAX_GAP_TOKENS {
                    done.push(open.remove(index));
                } else {
                    index += 1;
                }
            }
            let nearest = (open.iter().enumerate().rev().take(MAX_OPEN_CHAINS))
                .filter_map(|(index, chain)| {
                    let &(last_a, last_b) = chain.last()?;
                    let overlaps = same_file && a >= chain[0].1;
                    if a <= last_a || b <= last_b || overlaps {
                        return None;
                    }
                    let gap = self.gap(1, last_b, b);
                    (gap <= MAX_GAP_TOKENS)
                        .then(|| (gap.abs_diff(self.gap(0, last_a, a)) + gap, index))
                })
                .min();
            match nearest {
                Some((_, index)) => open[index].push((a, b)),
                None => open.push(vec![(a, b)]),
            }
        }
        done.extend(open);
        done
    }

    /// The tokens between two units of a file.
    fn gap(&self, side: usize, from: u32, to: u32) -> u32 {
        self.files[side]
            .offset(to)
            .saturating_sub(self.files[side].offset(from + 1))
    }

    /// The units that match in order around and between the links of the chains. Each chain also
    /// takes in those that start where it extends to, so that a copy with many edits is aligned once.
    fn alignments(&self, mut chains: Vec<Vec<Match>>) -> Vec<Vec<Match>> {
        chains.sort_unstable();
        let starts: HashMap<Match, usize> = (chains.iter().enumerate())
            .map(|(index, chain)| (chain[0], index))
            .collect();
        let mut covered = HashSet::new();
        let mut alignments = Vec::new();
        for chain in &chains {
            if chain.iter().all(|link| covered.contains(link)) {
                continue;
            }
            let mut aligned = self.extend_back(chain, &covered);
            let mut links = chain;
            loop {
                self.align_links(links, &mut aligned);
                let next = self.extend(&mut aligned, &covered, &starts);
                match next {
                    Some(index) => links = &chains[index],
                    None => break,
                }
            }
            covered.extend(aligned.iter().copied());
            alignments.push(aligned);
        }
        alignments
    }

    /// The units before a chain that match, up to those that an earlier alignment covers.
    fn extend_back(&self, chain: &[Match], covered: &HashSet<Match>) -> Vec<Match> {
        let same_file = self.indexes[0] == self.indexes[1];
        let mut aligned = Vec::new();
        let (mut a, mut b) = chain[0];
        while a > 0
            && b > 0
            && !(same_file && b - 1 <= chain[chain.len() - 1].0)
            && !covered.contains(&(a - 1, b - 1))
            && self.extends_to((a - 1, b - 1))
        {
            (a, b) = (a - 1, b - 1);
            aligned.push((a, b));
        }
        aligned.reverse();
        aligned
    }

    fn align_links(&self, links: &[Match], aligned: &mut Vec<Match>) {
        let same_file = self.indexes[0] == self.indexes[1];
        for &(a, b) in links {
            if same_file && aligned.first().is_some_and(|first| a >= first.1) {
                break;
            }
            if let Some(&(last_a, last_b)) = aligned.last() {
                if a <= last_a || b <= last_b {
                    continue;
                }
                self.align_gap(last_a + 1..a, last_b + 1..b, aligned);
            }
            aligned.push((a, b));
        }
    }

    /// Adds the units after an alignment that match. Stops at the start of another chain and
    /// returns it.
    fn extend(
        &self,
        aligned: &mut Vec<Match>,
        covered: &HashSet<Match>,
        starts: &HashMap<Match, usize>,
    ) -> Option<usize> {
        let mut ends = self.files.map(|file| file.units.len() as u32);
        if self.indexes[0] == self.indexes[1] {
            // Repeated statements also match themselves shifted by one repetition.
            ends[0] = aligned[0].1;
        }
        let (mut a, mut b) = *aligned.last()?;
        while a + 1 < ends[0]
            && b + 1 < ends[1]
            && !covered.contains(&(a + 1, b + 1))
            && self.extends_to((a + 1, b + 1))
        {
            (a, b) = (a + 1, b + 1);
            aligned.push((a, b));
            if let Some(&next) = starts.get(&(a, b)) {
                return Some(next);
            }
        }
        None
    }

    fn extends_to(&self, units: Match) -> bool {
        let [a, b] = self.tokens(units).map(|tokens| tokens.len().max(1) as u64);
        let work = if self.has_one_shape(units) {
            a
        } else {
            // Comparing statements of different shapes takes their product, in cheaper steps.
            a.max(b).max(a * b / 64)
        };
        let Some(left) = self.extension_work.get().checked_sub(work) else {
            return false;
        };
        self.extension_work.set(left);
        self.likeness(units, true) > 0
    }

    fn has_one_shape(&self, (a, b): Match) -> bool {
        let [first, second] = [
            &self.files[0].units[a as usize],
            &self.files[1].units[b as usize],
        ];
        // Later steps index both by one position, even if the hashes collide.
        first.shape == second.shape && first.tokens.len() == second.tokens.len()
    }

    /// How many tokens two statements share, or 0 if they are different statements. Those of
    /// different shapes are alike when an edit left most of their tokens.
    fn likeness(&self, units: Match, accepts_edits: bool) -> u32 {
        let [a, b] = self.tokens(units);
        if self.has_one_shape(units) {
            return a.len().max(1) as u32;
        }
        let (shorter, longer) = (a.len().min(b.len()), a.len().max(b.len()));
        if !accepts_edits || longer > MAX_EDITED_TOKENS || shorter * 2 <= longer {
            return 0;
        }
        let shared = common_tokens(a, b).len();
        if shared * 2 > longer {
            shared as u32
        } else {
            0
        }
    }

    fn tokens(&self, (a, b): Match) -> [&[Token]; 2] {
        [self.files[0].tokens_of(a), self.files[1].tokens_of(b)]
    }

    /// Adds the matches between two links that share the most tokens in order.
    fn align_gap(&self, a: Range<u32>, b: Range<u32>, aligned: &mut Vec<Match>) {
        let (rows, columns) = (a.len(), b.len());
        if rows > MAX_ALIGNED_GAP || columns > MAX_ALIGNED_GAP {
            return;
        }
        let accepts_edits = rows * columns <= MAX_EDITED_PAIRS;
        let at = |(row, column): (usize, usize)| (a.start + row as u32, b.start + column as u32);
        aligned.extend(
            best_alignment(rows, columns, |cell| self.likeness(at(cell), accepts_edits))
                .into_iter()
                .map(at),
        );
    }

    // code-gauge-allow functionNcss -- one worklist whose steps share the candidates and the work left
    /// Adds the outermost runs of siblings among aligned units that are similar enough.
    fn collect(&self, aligned: &[Match], pairs: &mut Vec<Pair>) {
        let aligned: Vec<Aligned> = aligned.iter().map(|&units| self.compare(units)).collect();
        let mut candidates = self.siblings(&aligned);
        let size = |group: &[usize]| {
            let [a, _] = self.runs(&aligned, group);
            self.files[0].size_of(&a.units)
        };
        // A run that is taken from the end has nothing left around it.
        candidates.sort_by_cached_key(|group| (size(group), std::cmp::Reverse(group[0])));
        let total: u64 = aligned.iter().map(|it| it.common.len() as u64 + 1).sum();
        let mut work = total * MAX_COMPARISONS;
        let mut found: Vec<[Run; 2]> = Vec::new();
        while let Some(group) = candidates.pop() {
            let runs = self.runs(&aligned, &group);
            let is_inside = |outer: &[Run; 2]| {
                (runs.iter().zip(outer)).any(|(run, outer)| {
                    outer.units.start <= run.units.start && run.units.end <= outer.units.end
                })
            };
            if found.iter().any(is_inside) || size(&group) < self.options.min_tokens {
                continue;
            }
            let covered = self.covered(&aligned, &group, &runs);
            let tokens: u64 = covered.iter().map(|it| it.common.len() as u64 + 1).sum();
            let Some(left) = work.checked_sub(tokens) else {
                return;
            };
            work = left;
            let matched = self.matched(&covered);
            if let Some(parts) = self.narrow(&aligned, &group, &matched) {
                candidates.extend(
                    parts
                        .into_iter()
                        .filter(|part| !part.is_empty())
                        .map(<[_]>::to_vec),
                );
            } else if let Some(pair) = self.pair(&matched, runs) {
                found.push(pair.runs.clone());
                pairs.push(pair);
            } else if let Some((first, second)) = self.split(&aligned, &group) {
                candidates.push(first.to_vec());
                candidates.push(second.to_vec());
            }
        }
    }

    fn narrow<'g>(
        &self,
        aligned: &[Aligned],
        group: &'g [usize],
        matched: &[(&Aligned, Vec<Match>)],
    ) -> Option<[&'g [usize]; 2]> {
        let inner = trimmed(aligned, group, matched);
        if inner.len() < group.len() {
            return Some([inner, &[]]);
        }
        let limit = self.options.max_gap_tokens;
        if limit == u32::MAX {
            return None;
        }
        let (_, after) = matched
            .windows(2)
            .enumerate()
            .filter_map(|(index, pair)| {
                let (a, b) = pair[0].0.units;
                let after = pair[1].0.units;
                (self.gap(0, a, after.0).max(self.gap(1, b, after.1)) > limit)
                    .then_some((index.abs_diff(matched.len() / 2), after))
            })
            .min()?;
        let cut = group.partition_point(|&index| aligned[index].units < after);
        // A gap inside the last sibling disqualifies that sibling.
        Some([&group[..cut.min(group.len() - 1)], &group[cut..]])
    }

    /// The indexes of the matches in the same lists of statements.
    fn siblings(&self, aligned: &[Aligned]) -> Vec<Vec<usize>> {
        let mut siblings: Vec<_> = (aligned.iter().enumerate())
            .map(|(index, found)| (self.lists(found.units), index))
            .collect();
        siblings.sort_unstable();
        siblings
            .chunk_by(|a, b| a.0 == b.0)
            .map(|group| group.iter().map(|&(_, index)| index).collect())
            .collect()
    }

    fn lists(&self, (a, b): Match) -> [u32; 2] {
        [
            self.files[0].units[a as usize].list,
            self.files[1].units[b as usize].list,
        ]
    }

    /// The statements from the first to the last match of `group`, which are siblings.
    fn runs(&self, aligned: &[Aligned], group: &[usize]) -> [Run; 2] {
        let first = aligned[group[0]].units;
        let last = aligned[group[group.len() - 1]].units;
        [(0, first.0, last.0), (1, first.1, last.1)].map(|(side, start, last)| Run {
            file: self.indexes[side],
            units: start..self.files[side].units[last as usize].subtree_end,
        })
    }

    /// The matches within the runs that start and end with those of `group`.
    fn covered<'a>(
        &self,
        aligned: &'a [Aligned],
        group: &[usize],
        runs: &[Run; 2],
    ) -> Vec<&'a Aligned> {
        aligned[group[0]..]
            .iter()
            .take_while(|it| it.units.0 < runs[0].units.end)
            .filter(|it| runs[1].units.contains(&it.units.1))
            .collect()
    }

    /// The statements of a run that still match most of their tokens when each name stands for one
    /// other throughout the run, with those tokens.
    fn matched<'a>(&self, covered: &[&'a Aligned]) -> Vec<(&'a Aligned, Vec<Match>)> {
        let mut names = Renamings::default();
        covered
            .iter()
            .filter(|it| self.shares_multiline_text(it))
            .map(|&it| (it, self.agreeing(it, &mut names)))
            .filter(|(it, tokens)| {
                let [a, b] = self.tokens(it.units);
                tokens.len() * 2 > a.len().max(b.len())
            })
            .collect()
    }

    fn shares_multiline_text(&self, aligned: &Aligned) -> bool {
        let multiline = |token: &Token| {
            token.class == Class::Literal && !token.jsx_text && token.lines.0 != token.lines.1
        };
        let [a, b] = self.tokens(aligned.units);
        !a.iter().chain(b).any(multiline)
            || aligned.common.iter().any(|&(left, right)| {
                let token = &self.files[0].tokens[left as usize];
                let other = &self.files[1].tokens[right as usize];
                multiline(token) && multiline(other) && token.text == other.text
            })
    }

    fn agreeing(&self, aligned: &Aligned, names: &mut Renamings) -> Vec<Match> {
        (aligned.common.iter().copied())
            .filter(|&(at_a, at_b)| {
                let a = &self.files[0].tokens[at_a as usize];
                let b = &self.files[1].tokens[at_b as usize];
                if a.class == Class::Name {
                    names.agree(a.text, b.text)
                } else {
                    a.text == b.text
                }
            })
            .collect()
    }

    fn pair(&self, matched: &[(&Aligned, Vec<Match>)], runs: [Run; 2]) -> Option<Pair> {
        let is_same_file = runs[0].file == runs[1].file;
        if is_same_file && runs[0].units.end > runs[1].units.start {
            return None;
        }
        let tokens: usize = matched.iter().map(|(_, tokens)| tokens.len()).sum();
        let words: u32 = matched.iter().map(|(it, _)| it.words).sum();
        let same_words: u32 = matched.iter().map(|(it, _)| it.same_words).sum();
        let size = (0..2)
            .map(|side| self.files[side].size_of(&runs[side].units))
            .max()?;
        // Statements that repeat one shape hold no more to extract than one of them.
        let mut shapes = HashMap::new();
        for (it, tokens) in matched {
            let shape = self.files[0].units[it.units.0 as usize].shape;
            let most = shapes.entry(shape).or_insert(0);
            *most = (tokens.len() as u32).max(*most);
        }
        let distinct: u32 = shapes.values().sum();
        let is_similar = tokens as u64 * 100
            >= u64::from(size) * u64::from(self.options.min_similarity)
            && same_words * 100 >= words * MIN_SAME_SPELLING;
        let tokens = || matched.iter().flat_map(|(_, tokens)| tokens);
        (is_similar && distinct >= self.options.min_tokens).then(|| Pair {
            matched: [
                tokens().map(|token| token.0).collect(),
                tokens().map(|token| token.1).collect(),
            ],
            runs,
        })
    }

    /// Splits a run where the most tokens of either file lie between two matches.
    fn split<'g>(
        &self,
        aligned: &[Aligned],
        group: &'g [usize],
    ) -> Option<(&'g [usize], &'g [usize])> {
        let gap = |index: usize| {
            let (before, after) = (aligned[group[index - 1]].units, aligned[group[index]].units);
            let end = |side: usize, unit: u32| self.files[side].units[unit as usize].subtree_end;
            self.files[0].size_of(&(end(0, before.0)..after.0))
                + self.files[1].size_of(&(end(1, before.1)..after.1))
        };
        let widest = (1..group.len()).max_by_key(|&index| gap(index))?;
        (gap(widest) > 0).then(|| group.split_at(widest))
    }

    fn compare(&self, units: Match) -> Aligned {
        let [first, second] = self.tokens(units);
        let common = if self.has_one_shape(units) {
            (0..first.len()).map(|index| (index, index)).collect()
        } else {
            common_tokens(first, second)
        };
        let words = || (common.iter()).filter(|&&(a, _)| first[a].class != Class::Fixed);
        let same_words = words().filter(|&&(a, b)| first[a].text == second[b].text);
        let (start_a, start_b) = (self.files[0].offset(units.0), self.files[1].offset(units.1));
        Aligned {
            units,
            words: words().count() as u32,
            same_words: same_words.count() as u32,
            common: (common.iter())
                .map(|&(a, b)| (start_a + a as u32, start_b + b as u32))
                .collect(),
        }
    }
}

/// The part of `group` from the first to the last statement that is in `matched`.
fn trimmed<'g>(
    aligned: &[Aligned],
    group: &'g [usize],
    matched: &[(&Aligned, Vec<Match>)],
) -> &'g [usize] {
    let is_match = |&index: &usize| {
        let units = aligned[index].units;
        (matched.binary_search_by_key(&units, |(it, _)| it.units)).is_ok()
    };
    let start = group.iter().position(is_match).unwrap_or(group.len());
    let end = (group.iter().rposition(is_match)).map_or(start, |last| last + 1);
    &group[start..end]
}

/// Which name of one copy stands for which of the other.
#[derive(Default)]
struct Renamings([HashMap<u64, u64>; 2]);

impl Renamings {
    /// Whether two names stand for each other here as they did where either came first.
    fn agree(&mut self, a: u64, b: u64) -> bool {
        let Self([forward, backward]) = self;
        *forward.entry(a).or_insert(b) == b && *backward.entry(b).or_insert(a) == a
    }
}

/// The tokens that two statements of different shapes share in order.
fn common_tokens(a: &[Token], b: &[Token]) -> Vec<(usize, usize)> {
    // Punctuation and other names are no evidence that one statement is an edit of the other.
    let same = |(a, b): (&Token, &Token)| {
        a.class == b.class && (a.class == Class::Literal || a.text == b.text)
    };
    let start = a.iter().zip(b).take_while(|&pair| same(pair)).count();
    let end = (a[start..].iter().rev())
        .zip(b[start..].iter().rev())
        .take_while(|&pair| same(pair))
        .count();
    let (rows, columns) = (a.len() - start - end, b.len() - start - end);
    let mut common: Vec<_> = (0..start).map(|index| (index, index)).collect();
    common.extend(
        best_alignment(rows, columns, |(row, column)| {
            let (a, b) = (&a[start + row], &b[start + column]);
            // Prefer the same literal to another one.
            u32::from(same((a, b))) * (1 + u32::from(a.text == b.text))
        })
        .into_iter()
        .map(|(row, column)| (start + row, start + column)),
    );
    common.extend((0..end).map(|index| (a.len() - end + index, b.len() - end + index)));
    common
}

/// The cells of an ascending path through a table that have the highest total score.
fn best_alignment(
    rows: usize,
    columns: usize,
    score: impl Fn((usize, usize)) -> u32,
) -> Vec<(usize, usize)> {
    let mut found = Vec::new();
    if rows == 0 || columns == 0 {
        return found;
    }
    let index = |row: usize, column: usize| row * (columns + 1) + column;
    let mut totals = vec![0u32; (rows + 1) * (columns + 1)];
    for row in (0..rows).rev() {
        for column in (0..columns).rev() {
            let own = score((row, column));
            let skipped = totals[index(row + 1, column)].max(totals[index(row, column + 1)]);
            totals[index(row, column)] = if own > 0 {
                skipped.max(own + totals[index(row + 1, column + 1)])
            } else {
                skipped
            };
        }
    }
    let (mut row, mut column) = (0, 0);
    while row < rows && column < columns {
        let total = totals[index(row, column)];
        if total == totals[index(row + 1, column)] {
            row += 1;
        } else if total == totals[index(row, column + 1)] {
            column += 1;
        } else {
            found.push((row, column));
            (row, column) = (row + 1, column + 1);
        }
    }
    found
}
