//! `eslint-disable` and `oxlint-disable` comments.

use std::collections::HashMap;
use std::ops::Range;

use tree_sitter::Node;

use crate::tree::walk;

/// The positions in source order where each rule is turned off (`true`) or on. `None` is every rule.
type Switches<'a> = HashMap<Option<&'a str>, Vec<(usize, bool)>>;

#[derive(Default)]
pub struct Regions<'a> {
    switches: Switches<'a>,
    /// The disjoint lines in source order in which each rule is off.
    lines: HashMap<Option<&'a str>, Vec<Range<usize>>>,
}

pub fn regions<'a>(source: &'a str, root: Node) -> Regions<'a> {
    let mut markers = source.match_indices("lint-").map(|(at, _)| at).peekable();
    if markers.peek().is_none() {
        return Regions::default();
    }
    let mut comments = Vec::new();
    walk(root, |node, _| {
        // Preorder visits nodes in nondecreasing byte order. Only subtrees
        // spanning a possible directive need a closer look.
        while markers.next_if(|&at| at < node.start_byte()).is_some() {}
        if markers.peek().is_none_or(|&at| at >= node.end_byte()) {
            return false;
        }
        if node.kind() == "comment" {
            comments.push(node.byte_range());
        }
        true
    });
    from_comments(source, &comments)
}

pub(super) fn from_comments<'a>(source: &'a str, comments: &[Range<usize>]) -> Regions<'a> {
    let mut switches = Switches::new();
    let mut lines: HashMap<Option<&str>, Vec<Range<usize>>> = HashMap::new();
    let index = std::cell::OnceCell::new();
    let line_of = |byte| index.get_or_init(|| line_finder(source))(byte);
    for comment in comments {
        let Some((name, rules)) = parse(&source[comment.clone()]) else {
            continue;
        };
        let line = match name {
            "disable-line" => line_of(comment.start),
            "disable-next-line" => {
                let line = line_of(comment.end);
                line_of((line.end + 1).min(source.len()))
            }
            "disable" | "enable" => {
                for rule in rules {
                    switches
                        .entry(rule)
                        .or_default()
                        .push((comment.start, name == "disable"));
                }
                continue;
            }
            _ => continue,
        };
        for rule in rules {
            lines.entry(rule).or_default().push(line.clone());
        }
    }
    for ranges in lines.values_mut() {
        ranges.sort_by_key(|range| range.start);
        ranges.dedup();
    }
    Regions { switches, lines }
}

/// Returns a function that finds the line of a byte, without its line feed.
fn line_finder(source: &str) -> impl Fn(usize) -> Range<usize> {
    let breaks: Vec<usize> = source.match_indices('\n').map(|(at, _)| at).collect();
    let length = source.len();
    move |byte| {
        let after = breaks.partition_point(|&at| at < byte);
        let start = after.checked_sub(1).map_or(0, |before| breaks[before] + 1);
        start..breaks.get(after).copied().unwrap_or(length)
    }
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
        let keys = [None, Some(base_name(rule))];
        let on_line = keys
            .iter()
            .filter_map(|key| self.lines.get(key))
            .any(|lines| {
                let after = lines.partition_point(|line| line.start <= start);
                after
                    .checked_sub(1)
                    .is_some_and(|index| start < lines[index].end)
            });
        // The latest comment decides, whether it lists the rule or means every rule.
        let latest = keys
            .iter()
            .filter_map(|key| self.switches.get(key))
            .filter_map(|switches| {
                let after = switches.partition_point(|(at, _)| *at <= start);
                switches[..after].last()
            })
            .max();
        on_line || latest.is_some_and(|(_, off)| *off)
    }
}

/// A rule name without its plugin, because tools spell the plugins differently.
fn base_name(rule: &str) -> &str {
    rule.rsplit('/').next().unwrap_or(rule)
}
