use std::collections::HashMap;

use super::tokens::{Role, Term, Token};
use super::{FunctionExtras, Halstead, Tokens};

#[derive(Default)]
struct Sweep {
    ranges: Ranges,
    last: HashMap<Term, usize>,
    scopes: Vec<usize>,
    bindings: HashMap<i32, Vec<Definition>>,
}

struct Definition {
    scope_end: usize,
    bucket: usize,
}

#[derive(Clone, Copy, Default)]
struct Counts {
    operators: u32,
    operands: u32,
    distinct_operators: u32,
    distinct_operands: u32,
    reads: u32,
}

// Sweep in source order. Bucket 1 starts at the last function, bucket 2 at the
// penultimate one, etc. At each function's end a prefix sum therefore covers its
// exact range, even for overlapping ranges from conditional compilation.
#[derive(Default)]
struct Ranges(Vec<Counts>);

pub(super) fn measure(
    tokens: &Tokens,
    functions: &mut [FunctionExtras],
    dependencies: bool,
) -> Halstead {
    let mut sweep = Sweep {
        ranges: Ranges(vec![Counts::default(); functions.len() + 2]),
        ..Sweep::default()
    };
    let mut ends: Vec<_> = (0..functions.len()).collect();
    ends.sort_unstable_by_key(|&index| functions[index].token_end);
    let mut ends = ends.into_iter().peekable();
    let mut started = 0;
    for index in 0..=tokens.items.len() {
        while let Some(i) = ends.next_if(|&i| functions[i].token_end == index) {
            let counts = sweep.ranges.sum(functions.len() - i);
            functions[i].halstead = counts.halstead();
            if dependencies {
                functions[i].dep_degree = Some(counts.reads);
            }
        }
        if let Some(token) = tokens.items.get(index) {
            while let Some(function) = functions.get(started).filter(|f| f.token_start == index) {
                sweep.scopes.push(function.token_end);
                started += 1;
                for &name in tokens.implicit.get(&index).into_iter().flatten() {
                    sweep.variable(index, name, Role::Write, functions.len() + 1 - started);
                }
            }
            sweep.record(index, token, functions.len() + 1 - started);
        }
    }
    sweep.ranges.sum(functions.len() + 1).halstead()
}

impl Sweep {
    fn record(&mut self, index: usize, token: &Token, bucket: usize) {
        let Some(term) = token.term else { return };
        let previous = self.last.insert(term, bucket);
        // The latest occurrence alone tells every still-open range whether it holds this term.
        if let Some(old) = previous.filter(|&old| old != bucket) {
            self.ranges
                .update(old, |counts| *counts.distinct(term) -= 1);
        }
        self.ranges.update(bucket, |counts| {
            match term {
                Term::Operator(_) => counts.operators += 1,
                Term::Operand(_) => counts.operands += 1,
            }
            if previous != Some(bucket) {
                *counts.distinct(term) += 1;
            }
        });
        if token.role != Role::Other {
            self.variable(index, token.symbol, token.role, bucket);
        }
    }

    fn variable(&mut self, index: usize, symbol: i32, role: Role, bucket: usize) {
        while self.scopes.last().is_some_and(|&end| end <= index) {
            self.scopes.pop();
        }
        let Some(&scope_end) = self.scopes.last() else {
            return;
        };
        let bindings = self.bindings.entry(symbol).or_default();
        while bindings.last().is_some_and(|d| d.scope_end <= index) {
            bindings.pop();
        }
        // Charge the definition's bucket so a closure read of a captured name
        // counts in the enclosing function but not in the closure on its own.
        if role != Role::Write
            && let Some(definition) = bindings.last()
        {
            self.ranges
                .update(definition.bucket, |counts| counts.reads += 1);
        }
        if role != Role::Read {
            if bindings.last().is_some_and(|d| d.scope_end == scope_end) {
                bindings.pop();
            }
            bindings.push(Definition { scope_end, bucket });
        }
    }
}

impl Counts {
    fn distinct(&mut self, term: Term) -> &mut u32 {
        match term {
            Term::Operator(_) => &mut self.distinct_operators,
            Term::Operand(_) => &mut self.distinct_operands,
        }
    }

    fn halstead(self) -> Halstead {
        let vocabulary = self.distinct_operators + self.distinct_operands;
        let length = self.operators + self.operands;
        let volume = f64::from(length) * f64::from(vocabulary.max(1)).log2();
        let difficulty = f64::from(self.distinct_operators) / 2.0
            * (f64::from(self.operands) / f64::from(self.distinct_operands.max(1)));
        Halstead {
            distinct_operators: self.distinct_operators,
            distinct_operands: self.distinct_operands,
            total_operators: self.operators,
            total_operands: self.operands,
            vocabulary,
            length,
            volume,
            difficulty,
            effort: volume * difficulty,
        }
    }
}

impl Ranges {
    fn update(&mut self, mut bucket: usize, change: impl Fn(&mut Counts)) {
        while bucket < self.0.len() {
            change(&mut self.0[bucket]);
            bucket += bucket & bucket.wrapping_neg();
        }
    }

    fn sum(&self, mut bucket: usize) -> Counts {
        let mut counts = Counts::default();
        while bucket > 0 {
            let part = self.0[bucket];
            counts.operators += part.operators;
            counts.operands += part.operands;
            counts.distinct_operators += part.distinct_operators;
            counts.distinct_operands += part.distinct_operands;
            counts.reads += part.reads;
            bucket &= bucket - 1;
        }
        counts
    }
}
