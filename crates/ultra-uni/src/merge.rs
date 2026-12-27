//! Adds up what scans of a file find. A file with conditional directives has a scan per
//! configuration, and code that several of them show counts once.

use std::collections::{HashMap, HashSet};
use std::hash::Hash;
use std::ops::Range;

use serde::Serialize;

use crate::functions::{Function, FunctionDetails};
use crate::lint::{LineIndex, Position};
use crate::metrics::{Detail, Increment, Nesting, Origin, Scan, Score, SequencePart, halstead};

mod attribution;

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Complexity {
    pub function_count: u32,
    pub cyclomatic_complexity: u32,
    // Grows quadratically with nesting, so deeply nested input would overflow `u32`.
    pub cognitive_complexity: u64,
    pub ncss: u32,
    pub max_nesting_depth: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub halstead: Option<halstead::Halstead>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub functions: Option<Vec<FunctionMetrics>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FunctionMetrics {
    pub start: Position,
    pub end: Position,
    pub cyclomatic_complexity: u32,
    pub cognitive_complexity: u64,
    pub ncss: u32,
    pub max_nesting_depth: u32,
    #[serde(flatten, skip_serializing_if = "Option::is_none")]
    pub details: Option<Box<FunctionDetails>>,
}

/// Conditional views share one increment per origin and keep the deepest reading.
/// A single scan keeps every increment, even when origins coincide. In PHP, both
/// conditional expressions in `$a ?: $b ?: $c` start at the first byte.
/// The origin index in this case records only the first match for declaration checks.
#[derive(Default)]
pub struct Merged {
    increments: Vec<Increment>,
    origins: HashMap<Origin, usize>,
    functions: Vec<Function>,
    /// Functions, joined wherever two of a kind share where their name is written or where they
    /// end, so that conditional headers sharing one body, and one header with conditional bodies,
    /// are each one function.
    same_functions: Joined<(bool, u16, u32, usize)>,
    /// Sequences of one logical operator, joined wherever two share a part.
    sequences: Joined<SequencePart>,
    /// Where each operator stands.
    operators: Vec<Nesting>,
    operator_starts: Option<Vec<usize>>,
    tokens: Vec<halstead::Token>,
    token_starts: HashSet<usize>,
}

pub struct Totals {
    file: Total,
    function_count: u32,
    functions: Option<Vec<Total>>,
}

#[derive(Clone, Default)]
struct Total {
    cyclomatic: u32,
    /// The cognitive points, with the levels around the function counted in those that nest.
    cognitive: u64,
    nested: u64,
    ncss: u32,
    max_nesting_depth: u32,
}

impl Merged {
    pub fn single(scan: Scan, source: &str, detail: Detail) -> Complexity {
        let mut merged = Self {
            increments: scan.increments,
            functions: scan.functions,
            tokens: scan.tokens,
            ..Self::new(detail)
        };
        for operator in scan.operators {
            merged.add_operator(operator.parts, operator.place);
        }
        let statements: HashSet<_> = merged
            .functions
            .iter()
            .filter(|f| f.is_statement)
            .map(|f| f.kind)
            .collect();
        if !statements.is_empty() {
            for (index, increment) in merged.increments.iter().enumerate() {
                if let Origin::Node { kind, .. } = increment.origin
                    && statements.contains(&kind)
                {
                    merged.origins.entry(increment.origin).or_insert(index);
                }
            }
        }
        let roots = (0..merged.functions.len()).collect();
        merged.finish(source, scan.running.unwrap(), roots)
    }

    pub fn new(detail: Detail) -> Self {
        Self {
            operator_starts: (detail == Detail::Detailed).then(Vec::new),
            ..Self::default()
        }
    }

    /// Adds a scan and returns the levels it found.
    pub fn add(&mut self, mut scan: Scan) -> Vec<Nesting> {
        number_origins(&mut scan.increments);
        let known = self.functions.len();
        let rebase = |mut place: Nesting| {
            place.function = place.function.map(|function| function + known);
            place
        };
        for mut function in scan.functions {
            function.parent = function.parent.map(|parent| parent + known);
            let Function { kind, order, .. } = function;
            self.same_functions.record([
                (false, kind, order, function.name_start),
                (true, kind, order, function.range.end),
            ]);
            self.functions.push(function);
        }
        for increment in scan.increments {
            self.record(Increment {
                place: rebase(increment.place),
                ..increment
            });
        }
        for operator in scan.operators {
            self.add_operator(operator.parts, rebase(operator.place));
        }
        for mut token in scan.tokens {
            if self.token_starts.insert(token.range.start) {
                token.owner = token.owner.map(|owner| owner + known);
                self.tokens.push(token);
            }
        }
        scan.levels.into_iter().map(rebase).collect()
    }

    fn add_operator(&mut self, parts: Vec<SequencePart>, place: Nesting) {
        if let Some(starts) = &mut self.operator_starts {
            starts.push(parts[0].1);
        }
        self.sequences.record(parts);
        self.operators.push(place);
    }

    pub fn record(&mut self, increment: Increment) {
        let index = *(self.origins.entry(increment.origin)).or_insert(self.increments.len());
        let Some(Increment { place, score, .. }) = self.increments.get_mut(index) else {
            self.increments.push(increment);
            return;
        };
        place.cognitive = place.cognitive.max(increment.place.cognitive);
        place.control = place.control.max(increment.place.control);
        *score = Score {
            cyclomatic: score.cyclomatic.max(increment.score.cyclomatic),
            flat: score.flat.max(increment.score.flat),
            nested: score.nested.max(increment.score.nested),
            ncss: score.ncss.max(increment.score.ncss),
        };
    }

    /// The innermost function around each of the ascending `offsets`.
    pub fn functions_at(&self, offsets: &[usize]) -> Vec<Option<usize>> {
        let mut order: Vec<usize> = (0..self.functions.len()).collect();
        order.sort_by_key(|&function| self.functions[function].range.start);
        let mut next = order.into_iter().peekable();
        let mut open: Vec<usize> = Vec::new();
        let innermost = offsets.iter().map(|&offset| {
            let has_started = |function: &usize| self.functions[*function].range.start <= offset;
            open.extend(std::iter::from_fn(|| next.next_if(has_started)));
            while (open.last()).is_some_and(|&last| self.functions[last].range.end <= offset) {
                open.pop();
            }
            open.last().copied()
        });
        innermost.collect()
    }

    /// Whether another configuration shows the function without a body, as a mere declaration.
    fn is_declared_apart(&self, function: usize) -> bool {
        let Function { kind, range, .. } = &self.functions[function];
        let declaration = Origin::Node {
            start: range.start,
            kind: *kind,
            ordinal: 0,
        };
        (self.origins.get(&declaration)).is_some_and(|&index| self.increments[index].score.ncss > 0)
    }

    pub fn complexity(mut self, source: &str, detail: Detail) -> Complexity {
        let totals = Totals::new(detail, self.functions.len());
        let roots: Vec<_> = (0..self.functions.len())
            .map(|function| self.same_functions.root(function))
            .collect();
        self.finish(source, totals, roots)
    }

    fn finish(mut self, source: &str, mut running: Totals, roots: Vec<usize>) -> Complexity {
        self.add_scores(&mut running);
        let Totals {
            mut file,
            mut function_count,
            functions: mut totals,
        } = running;
        // A function is found after the one around it, so this reaches the inner one first.
        for (index, &root) in roots.iter().enumerate().rev() {
            if index != root {
                if let Some(totals) = &mut totals {
                    let other = std::mem::take(&mut totals[index]);
                    totals[root].combine(other);
                }
                continue;
            }
            let own_statement =
                u32::from(self.functions[index].is_statement && !self.is_declared_apart(index));
            function_count += 1;
            file.cyclomatic += 1;
            file.ncss += own_statement;
            let Some(totals) = &mut totals else {
                continue;
            };
            totals[index].cyclomatic += 1;
            if let Some(parent) = self.functions[index].parent {
                let Total {
                    cognitive,
                    nested,
                    ncss,
                    ..
                } = totals[index];
                let parent = &mut totals[roots[parent]];
                parent.cognitive += cognitive;
                parent.nested += nested;
                parent.ncss += ncss + own_statement;
            }
        }
        let halstead = self.operator_starts.is_some().then(|| {
            halstead::measure(
                source,
                std::mem::take(&mut self.tokens),
                &mut self.functions,
                &roots,
            )
        });
        Complexity {
            function_count,
            cyclomatic_complexity: file.cyclomatic,
            cognitive_complexity: file.cognitive,
            ncss: file.ncss,
            max_nesting_depth: file.max_nesting_depth,
            halstead,
            functions: totals.map(|totals| self.function_metrics(source, &roots, totals)),
        }
    }

    fn add_scores(&mut self, totals: &mut Totals) {
        let sequence = Score {
            flat: 1,
            ..Score::default()
        };
        for (operator, place) in self.operators.iter().enumerate() {
            if self.sequences.root(operator) == operator {
                if let Some(starts) = &self.operator_starts {
                    self.increments.push(Increment {
                        origin: Origin::Logical(starts[operator]),
                        place: *place,
                        score: sequence,
                    });
                } else {
                    totals.add(place, &sequence);
                }
            }
        }
        for Increment { place, score, .. } in &self.increments {
            totals.add(place, score);
        }
    }

    fn function_metrics(
        mut self,
        source: &str,
        roots: &[usize],
        totals: Vec<Total>,
    ) -> Vec<FunctionMetrics> {
        self.merge_ranges(roots);
        let lines = LineIndex::new(source);
        if self.operator_starts.is_some() {
            self.attribute(&lines, roots, &totals);
        }
        let mut functions: Vec<_> = (self.functions.into_iter().zip(totals).enumerate())
            .filter(|(index, _)| roots[*index] == *index)
            .map(|(_, (function, total))| FunctionMetrics {
                start: lines.position(function.range.start),
                end: lines.position(function.range.end),
                cyclomatic_complexity: total.cyclomatic,
                cognitive_complexity: function.cognitive(total.cognitive, total.nested),
                ncss: total.ncss + 1,
                max_nesting_depth: total
                    .max_nesting_depth
                    .saturating_sub(function.place.control),
                details: function.details,
            })
            .collect();
        // A configuration can show functions that start between those of an earlier one.
        functions.sort_by_key(|function| (function.start.line, function.start.column));
        functions
    }

    fn merge_ranges(&mut self, roots: &[usize]) {
        for (index, &root) in roots.iter().enumerate() {
            if root == index {
                continue;
            }
            let Range { start, end } = self.functions[index].range;
            let name_start = self.functions[index].name_start;
            let details = self.functions[index].details.take();
            let representative = &mut self.functions[root];
            let range = &mut representative.range;
            *range = range.start.min(start)..range.end.max(end);
            if let (Some(current), Some(other)) = (&mut representative.details, details) {
                current.parameter_count = current.parameter_count.max(other.parameter_count);
                if name_start < representative.name_start {
                    representative.name_start = name_start;
                    current.name = other.name;
                }
            }
        }
    }
}

/// Distinguish coincident nodes before combining multiple views.
fn number_origins(increments: &mut [Increment]) {
    let mut ordinals = HashMap::<_, u32>::new();
    for increment in increments {
        if let Origin::Node {
            start,
            kind,
            ordinal,
        } = &mut increment.origin
        {
            let next = ordinals.entry((*start, *kind)).or_default();
            *ordinal = *next;
            *next += 1;
        }
    }
}

impl Totals {
    pub fn new(detail: Detail, count: usize) -> Self {
        Self {
            file: Total::default(),
            function_count: 0,
            functions: (detail != Detail::Summary).then(|| vec![Total::default(); count]),
        }
    }

    pub fn begin_function(&mut self, is_statement: bool) -> Option<usize> {
        if let Some(functions) = &mut self.functions {
            functions.push(Total::default());
            return None;
        }
        let index = self.function_count;
        self.function_count += 1;
        self.file.cyclomatic += 1;
        self.file.ncss += u32::from(is_statement);
        Some(index as usize)
    }

    pub fn add(&mut self, place: &Nesting, score: &Score) {
        self.file.add(place, score, true);
        if let (Some(function), Some(totals)) = (place.function, &mut self.functions) {
            totals[function].add(place, score, !place.in_class);
        }
    }
}

impl Total {
    fn combine(&mut self, other: Self) {
        self.cyclomatic += other.cyclomatic;
        self.cognitive += other.cognitive;
        self.nested += other.nested;
        self.ncss += other.ncss;
        self.max_nesting_depth = self.max_nesting_depth.max(other.max_nesting_depth);
    }

    fn add(&mut self, place: &Nesting, score: &Score, owns_paths: bool) {
        self.cognitive += score.cognitive(place);
        self.nested += u64::from(score.nested);
        self.ncss += score.ncss;
        if owns_paths {
            self.cyclomatic += score.cyclomatic;
            if score.nested > 0 {
                self.max_nesting_depth = self.max_nesting_depth.max(place.control + 1);
            }
        }
    }
}

impl Score {
    fn cognitive(&self, place: &Nesting) -> u64 {
        u64::from(self.flat) + u64::from(self.nested) * (1 + u64::from(place.cognitive))
    }
}

impl Function {
    fn cognitive(&self, points: u64, nested: u64) -> u64 {
        points.saturating_sub(nested * u64::from(self.place.cognitive))
    }
}

/// Items, each identified by several keys, joined wherever two share a key.
struct Joined<K> {
    /// The item each key belongs to.
    keys: HashMap<K, usize>,
    parents: Vec<usize>,
}

impl<K> Default for Joined<K> {
    fn default() -> Self {
        Self {
            keys: HashMap::new(),
            parents: Vec::new(),
        }
    }
}

impl<K: Eq + Hash> Joined<K> {
    fn record(&mut self, keys: impl IntoIterator<Item = K>) {
        let item = self.parents.len();
        self.parents.push(item);
        for key in keys {
            if let Some(&other) = self.keys.get(&key) {
                let (a, b) = (self.root(item), self.root(other));
                // The first of the joined items represents them.
                self.parents[a.max(b)] = a.min(b);
            } else {
                self.keys.insert(key, item);
            }
        }
    }

    fn root(&mut self, mut i: usize) -> usize {
        while self.parents[i] != i {
            self.parents[i] = self.parents[self.parents[i]];
            i = self.parents[i];
        }
        i
    }
}
