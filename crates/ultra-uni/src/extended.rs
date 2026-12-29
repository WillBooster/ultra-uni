use std::collections::{BTreeMap, HashMap, HashSet};

use serde::Serialize;
use tree_sitter::Node;

use crate::{CloneSource, Detail, FunctionMetrics, Metrics, Position, read_metrics};

mod counts;
mod haskell;
mod positions;
mod tokens;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtendedMetrics {
    #[serde(flatten)]
    pub metrics: Metrics,
    pub halstead: Halstead,
    pub function_extras: Vec<FunctionExtras>,
    pub tokens: Vec<i32>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FunctionExtras {
    pub halstead: Halstead,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dep_degree: Option<u32>,
    pub token_start: usize,
    pub token_end: usize,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Halstead {
    pub distinct_operators: u32,
    pub distinct_operands: u32,
    pub total_operators: u32,
    pub total_operands: u32,
    pub vocabulary: u32,
    pub length: u32,
    pub volume: f64,
    pub difficulty: f64,
    pub effort: f64,
}

#[derive(Default)]
pub(crate) struct Tokens {
    items: Vec<tokens::Token>,
    implicit: HashMap<usize, HashSet<i32>>,
    scoped_reads: Option<Vec<Position>>,
}

#[derive(Default)]
pub(crate) struct Configurations<'a> {
    terms: HashMap<&'a str, u32>,
    items: BTreeMap<Position, tokens::Token>,
    implicit: BTreeMap<Position, HashSet<i32>>,
}

pub fn measure_extended_source(language: &str, source: &str) -> Result<ExtendedMetrics, String> {
    measure(language, source, None)
}

pub fn measure_extended_source_with_clones(
    language: &str,
    source: &str,
) -> Result<(ExtendedMetrics, CloneSource), String> {
    let mut clones = CloneSource::default();
    let metrics = measure(language, source, Some(&mut clones))?;
    Ok((metrics, clones))
}

fn measure(
    language: &str,
    source: &str,
    clones: Option<&mut CloneSource>,
) -> Result<ExtendedMetrics, String> {
    let mut tokens = Tokens::default();
    let metrics = read_metrics(
        language,
        source,
        Detail::Detailed,
        clones,
        Some(&mut tokens),
    )?;
    Ok(tokens.finish(metrics, language))
}

impl<'a> Configurations<'a> {
    pub(crate) fn add(&mut self, language: &str, source: &'a str, root: Node) {
        let scan = tokens::collect(language, source, root, &mut self.terms);
        for (index, names) in scan.implicit {
            if let Some(token) = scan.items.get(index) {
                self.implicit.entry(token.start).or_default().extend(names);
            }
        }
        for token in scan.items {
            self.items.entry(token.start).or_insert(token);
        }
    }

    pub(crate) fn finish(self) -> Tokens {
        let items: Vec<_> = self.items.into_values().collect();
        let implicit = self
            .implicit
            .into_iter()
            .map(|(start, names)| (items.partition_point(|token| token.start < start), names))
            .collect();
        Tokens {
            items,
            implicit,
            scoped_reads: None,
        }
    }
}

impl Tokens {
    pub(crate) fn read(language: &str, source: &str, root: Node) -> Self {
        tokens::collect(language, source, root, &mut HashMap::new())
    }

    fn finish(self, metrics: Metrics, language: &str) -> ExtendedMetrics {
        let functions = metrics
            .complexity
            .as_ref()
            .and_then(|complexity| complexity.functions.as_deref())
            .unwrap_or_default();
        let mut function_extras: Vec<_> = functions.iter().map(|f| self.span(f)).collect();
        let dependencies = !positions::for_language(language).is_empty();
        let halstead = counts::measure(&self, &mut function_extras, dependencies);
        ExtendedMetrics {
            metrics,
            halstead,
            function_extras,
            tokens: self.items.into_iter().map(|token| token.symbol).collect(),
        }
    }

    fn span(&self, function: &FunctionMetrics) -> FunctionExtras {
        let offset = |at: Position| self.items.partition_point(|token| token.start < at);
        FunctionExtras {
            halstead: Halstead::default(),
            dep_degree: self.scoped_reads.as_ref().map(|reads| {
                let before = |at| reads.partition_point(|&owner| owner < at);
                (before(function.end) - before(function.start)) as u32
            }),
            token_start: offset(function.start),
            token_end: offset(function.end),
        }
    }
}

impl ExtendedMetrics {
    pub fn function_tokens(&self, index: usize) -> Option<Vec<i32>> {
        let function = self.function_extras.get(index)?;
        let mut sequence = self
            .tokens
            .get(function.token_start..function.token_end)?
            .to_vec();
        let mut names = HashMap::new();
        for symbol in &mut sequence {
            if *symbol < 0 {
                let next = -1 - names.len() as i32;
                *symbol = *names.entry(*symbol).or_insert(next);
            }
        }
        Some(sequence)
    }
}
