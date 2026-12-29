use std::collections::{HashMap, HashSet};

use serde::Serialize;
use tree_sitter::Node;

use crate::{CloneSource, Detail, FunctionMetrics, Metrics, Position, read_metrics};

mod counts;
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
    pub dep_degree: u32,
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
    Ok(tokens.finish(metrics))
}

impl Tokens {
    pub(crate) fn read(language: &str, source: &str, root: Node) -> Self {
        tokens::collect(language, source, root)
    }

    fn finish(self, metrics: Metrics) -> ExtendedMetrics {
        let functions = metrics
            .complexity
            .as_ref()
            .and_then(|complexity| complexity.functions.as_deref())
            .unwrap_or_default();
        let mut function_extras: Vec<_> = functions.iter().map(|f| self.span(f)).collect();
        let halstead = counts::measure(&self, &mut function_extras);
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
            dep_degree: 0,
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
