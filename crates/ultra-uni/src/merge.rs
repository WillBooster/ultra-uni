//! Adds up what scans of a file find. A file with conditional directives has a scan per
//! configuration, and code that several of them show counts once.

use std::collections::{HashMap, HashSet};
use std::hash::Hash;
use std::ops::Range;

use serde::Serialize;

use crate::lint::{LineIndex, Position};
use crate::metrics::{Detail, Function, Increment, Nesting, Origin, Scan, Score, SequencePart};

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
}

#[derive(Clone, Default)]
pub struct Total {
    cyclomatic: u32,
    /// The cognitive points, with the levels around the function counted in those that nest.
    cognitive: u64,
    nested: u64,
    ncss: u32,
    max_nesting_depth: u32,
}

impl Merged {
    pub fn single(mut scan: Scan, source: &str, detail: Detail) -> Complexity {
        let mut merged = Self {
            increments: std::mem::take(&mut scan.increments),
            ..Self::default()
        };
        let file = scan.running.take().unwrap_or_default();
        merged.add(scan);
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
        merged.finish(source, detail, file)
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
            self.sequences.record(operator.parts);
            self.operators.push(rebase(operator.place));
        }
        scan.levels.into_iter().map(rebase).collect()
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

    pub fn complexity(self, source: &str, detail: Detail) -> Complexity {
        self.finish(source, detail, Total::default())
    }

    fn finish(mut self, source: &str, detail: Detail, mut file: Total) -> Complexity {
        let roots: Vec<_> = (0..self.functions.len())
            .map(|function| self.same_functions.root(function))
            .collect();
        let mut totals = (detail == Detail::Full).then(|| vec![Total::default(); roots.len()]);
        let mut function_count = 0;
        for operator in 0..self.operators.len() {
            if self.sequences.root(operator) == operator {
                self.increments.push(Increment {
                    origin: Origin::TopLevel,
                    place: self.operators[operator],
                    score: Score {
                        flat: 1,
                        ..Score::default()
                    },
                });
            }
        }
        for Increment { place, score, .. } in &self.increments {
            file.add(place, score, 0, true);
            if let (Some(function), Some(totals)) = (place.function, &mut totals) {
                let outside = self.functions[roots[function]].place.control;
                totals[roots[function]].add(place, score, outside, !place.in_class);
            }
        }
        // A function is found after the one around it, so this reaches the inner one first.
        for index in (0..roots.len())
            .rev()
            .filter(|&index| roots[index] == index)
        {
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
        Complexity {
            function_count,
            cyclomatic_complexity: file.cyclomatic,
            cognitive_complexity: file.cognitive,
            ncss: file.ncss,
            max_nesting_depth: file.max_nesting_depth,
            functions: totals.map(|totals| self.function_metrics(source, &roots, totals)),
        }
    }

    fn function_metrics(
        mut self,
        source: &str,
        roots: &[usize],
        totals: Vec<Total>,
    ) -> Vec<FunctionMetrics> {
        for (index, &root) in roots.iter().enumerate() {
            let Range { start, end } = self.functions[index].range;
            let range = &mut self.functions[root].range;
            *range = range.start.min(start)..range.end.max(end);
        }
        let lines = LineIndex::new(source);
        let mut functions: Vec<_> = (self.functions.into_iter().zip(totals).enumerate())
            .filter(|(index, _)| roots[*index] == *index)
            .map(|(_, (function, total))| {
                let outside = total.nested * u64::from(function.place.cognitive);
                FunctionMetrics {
                    start: lines.position(function.range.start),
                    end: lines.position(function.range.end),
                    cyclomatic_complexity: total.cyclomatic,
                    cognitive_complexity: total.cognitive.saturating_sub(outside),
                    ncss: total.ncss + 1,
                    max_nesting_depth: total.max_nesting_depth,
                }
            })
            .collect();
        // A configuration can show functions that start between those of an earlier one.
        functions.sort_by_key(|function| (function.start.line, function.start.column));
        functions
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

impl Total {
    /// `outside` is the depth of the control structures around the code that is totaled, and
    /// `owns_paths` whether the paths of the increment are its own.
    pub fn add(&mut self, place: &Nesting, score: &Score, outside: u32, owns_paths: bool) {
        let nested = u64::from(score.nested);
        self.cognitive += u64::from(score.flat) + nested * (1 + u64::from(place.cognitive));
        self.nested += nested;
        self.ncss += score.ncss;
        if owns_paths {
            self.cyclomatic += score.cyclomatic;
            if nested > 0 {
                let depth = (place.control + 1).saturating_sub(outside);
                self.max_nesting_depth = self.max_nesting_depth.max(depth);
            }
        }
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
