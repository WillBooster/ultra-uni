//! Finds copied code within and across files.
//!
//! A file becomes the sequence of its statements in reading order, where a compound statement is
//! its header followed by the statements it holds. Two runs of sibling statements are copies when
//! most of their tokens match in this order, so one comparison covers exact, renamed, and edited
//! copies, wherever they are.

mod groups;
mod normalize;
mod pairs;
mod prepared;
pub(crate) mod project;
pub(crate) mod units;
pub(crate) mod wasm;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::lint::Position;

pub use units::CloneSource;
pub(crate) use units::{Statement, is_unit};

#[derive(Clone, Copy, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct CloneOptions {
    /// The least number of matching tokens in a copy, where statements of one shape count once.
    pub min_tokens: u32,
    /// The least percentage of the tokens of the larger copy that must match, from 1 to 100.
    pub min_similarity: u32,
    /// The most tokens in skipped statements between matches on either side.
    pub max_gap_tokens: u32,
}

impl Default for CloneOptions {
    fn default() -> Self {
        Self {
            min_tokens: 50,
            min_similarity: 70,
            max_gap_tokens: u32::MAX,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CloneGroup {
    /// The lines that would go away if one copy replaced the others: the matching lines of every
    /// copy but the largest.
    pub redundant_lines: u32,
    /// In the order of the files, then of their positions.
    pub copies: Vec<CloneCopy>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CloneCopy {
    pub path: String,
    pub start: Position,
    pub end: Position,
    /// The tokens that match another copy.
    pub tokens: u32,
    /// The one-based lines of these tokens in ascending order.
    pub line_numbers: Vec<u32>,
}

/// The copies among `sources`, which are named by path, with the most redundant lines first.
pub fn find_clones(
    sources: &BTreeMap<String, CloneSource>,
    options: CloneOptions,
) -> Result<Vec<CloneGroup>, String> {
    if options.min_tokens == 0 {
        return Err("minTokens must be at least 1".to_owned());
    }
    if !(1..=100).contains(&options.min_similarity) {
        return Err("minSimilarity must be from 1 to 100".to_owned());
    }
    let files: Vec<_> = sources.values().collect();
    let paths: Vec<_> = sources.keys().map(String::as_str).collect();
    let pairs = pairs::find(&files, options);
    Ok(groups::group(&files, &paths, pairs, options.min_similarity))
}

#[cfg(test)]
mod tests;
