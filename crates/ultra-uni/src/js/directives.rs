//! `eslint-disable` and `oxlint-disable` comments.

use std::collections::HashMap;
use std::ops::Range;

use tree_sitter::Node;

use crate::tree::walk;

pub struct Regions<'a> {
    /// The disjoint byte ranges in source order in which each rule is off. `None` is every rule.
    regions: HashMap<Option<&'a str>, Vec<Range<usize>>>,
}

// code-gauge-allow functionCognitiveComplexity -- each comment opens or closes regions of the same ordered list
// code-gauge-allow functionNcss -- each comment opens or closes regions of the same ordered list
pub fn regions<'a>(source: &'a str, root: Node) -> Regions<'a> {
    let mut comments = Vec::new();
    walk(root, |node, _| {
        if node.kind() == "comment" {
            comments.push(node.byte_range());
        }
        true
    });
    let mut regions: HashMap<Option<&str>, Vec<Range<usize>>> = HashMap::new();
    let mut open: HashMap<Option<&str>, usize> = HashMap::new();
    let mut line = 0..0;
    for comment in comments {
        let Some((name, rules)) = parse(&source[comment.clone()]) else {
            continue;
        };
        match name {
            "disable-line" => {
                line = line_of(source, comment.start, line);
                for rule in rules {
                    regions.entry(rule).or_default().push(line.clone());
                }
            }
            "disable-next-line" => {
                line = line_of(source, comment.end, line);
                line = line_of(source, (line.end + 1).min(source.len()), line);
                for rule in rules {
                    regions.entry(rule).or_default().push(line.clone());
                }
            }
            "disable" => {
                for rule in rules {
                    open.entry(rule).or_insert(comment.start);
                }
            }
            "enable" => {
                let ended = if rules.contains(&None) {
                    open.keys().copied().collect()
                } else {
                    rules
                };
                for rule in ended {
                    if let Some(start) = open.remove(&rule) {
                        regions.entry(rule).or_default().push(start..comment.start);
                    }
                }
            }
            _ => {}
        }
    }
    for (rule, start) in open {
        regions.entry(rule).or_default().push(start..usize::MAX);
    }
    for ranges in regions.values_mut() {
        ranges.sort_by_key(|range| range.start);
        ranges.dedup_by(|next, kept| {
            let joined = next.start <= kept.end;
            if joined {
                kept.end = kept.end.max(next.end);
            }
            joined
        });
    }
    Regions { regions }
}

/// The part of a comment after `eslint-` or `oxlint-`, and the rules it lists.
fn parse(comment: &str) -> Option<(&str, Vec<Option<&str>>)> {
    let body = comment
        .trim_start_matches(['/', '*'])
        .trim_end_matches("*/")
        .trim();
    let body = body
        .strip_prefix("eslint-")
        .or_else(|| body.strip_prefix("oxlint-"))?;
    // Text after `--` explains the comment.
    let body = body.split_once("--").map_or(body, |(body, _)| body);
    let (name, list) = body.split_once(char::is_whitespace).unwrap_or((body, ""));
    let mut rules: Vec<Option<&str>> = list
        .split(',')
        .map(|rule| base_name(rule.trim()))
        .filter(|rule| !rule.is_empty())
        .map(Some)
        .collect();
    if rules.is_empty() {
        rules.push(None);
    }
    Some((name, rules))
}

impl Regions<'_> {
    pub fn disables(&self, rule: &str, start: usize) -> bool {
        [None, Some(base_name(rule))]
            .iter()
            .filter_map(|rule| self.regions.get(rule))
            .any(|ranges| {
                let after = ranges.partition_point(|range| range.start <= start);
                after
                    .checked_sub(1)
                    .is_some_and(|index| start < ranges[index].end)
            })
    }
}

/// A rule name without its plugin, because tools spell the plugins differently.
fn base_name(rule: &str) -> &str {
    rule.rsplit('/').next().unwrap_or(rule)
}

/// The line of `byte` without its line feed. `known` is a line that may already be the answer.
fn line_of(source: &str, byte: usize, known: Range<usize>) -> Range<usize> {
    if known.contains(&byte) {
        return known;
    }
    let start = source[..byte].rfind('\n').map_or(0, |index| index + 1);
    let end = source[byte..]
        .find('\n')
        .map_or(source.len(), |length| byte + length);
    start..end
}
