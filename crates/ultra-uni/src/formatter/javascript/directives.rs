//! Verify coverage by the positions of the tokens in the normalized program, so an
//! optional comma or pair of parentheses does not change the count.

use std::ops::Range;

use super::JavaScript;
use crate::{
    formatter::{LanguageFormatter, verify},
    layout::{is_about_next_line, is_about_same_line},
    syntax::{Node, SyntaxTree},
};

const BREAKS: [char; 4] = ['\n', '\r', '\u{2028}', '\u{2029}'];

struct Coverage {
    tokens: Range<usize>,
    empty: bool,
    owner: usize,
}

pub(super) fn changed_coverage(
    language: &JavaScript,
    before: &SyntaxTree,
    after: &SyntaxTree,
) -> Vec<usize> {
    let source = before.source;
    if !source.contains("-disable-") && !source.contains("@ts-") {
        return Vec::new();
    }
    let mut keep = Vec::new();
    for (original, printed) in coverage(language, before).zip(coverage(language, after)) {
        if original.tokens != printed.tokens || original.empty != printed.empty {
            keep.push(enclosing_statement(before.node(original.owner)).index());
        }
    }
    keep.sort_unstable();
    keep.dedup();
    keep
}

fn coverage<'t>(language: &JavaScript, tree: &'t SyntaxTree<'t>) -> impl Iterator<Item = Coverage> {
    let mut lines = code_lines(language, tree).peekable();
    let mut current = lines.next();
    let mut breaks = tree.source.match_indices(BREAKS).peekable();
    let mut row = 0;
    tree.nodes()
        .filter(|&node| language.is_comment(node))
        .filter_map(move |comment| {
            let next = is_about_next_line(comment.text());
            if !next && !is_about_same_line(comment.text()) {
                return None;
            }
            while breaks.next_if(|(at, _)| *at < comment.end()).is_some() {
                row += 1;
            }
            let target = row + usize::from(next);
            while current.as_ref().is_some_and(|line| line.0 < row) {
                current = lines.next();
            }
            let code = match &current {
                Some((number, _, _)) if *number < target => lines.peek(),
                other => other.as_ref(),
            };
            // A comment can itself be followed by other directives. Preserve both
            // the absence of code on the target line and the next line with code.
            let (tokens, owner, empty) = match code {
                Some((number, tokens, owner)) if next || *number == target => {
                    (tokens.clone(), *owner, *number != target)
                }
                _ => (0..0, comment.index(), true),
            };
            Some(Coverage {
                tokens,
                owner,
                empty,
            })
        })
}

fn code_lines<'t>(
    language: &JavaScript,
    tree: &'t SyntaxTree<'t>,
) -> impl Iterator<Item = (usize, Range<usize>, usize)> {
    let mut tokens = verify::tokens(language, tree).peekable();
    let mut position = 0;
    tree.source
        .match_indices(BREAKS)
        .map(|(index, _)| index)
        .chain([tree.source.len()])
        .enumerate()
        .filter_map(move |(number, end)| {
            let first = position;
            let mut owner = tokens.next_if(|token| token.start() < end)?;
            position += 1;
            while let Some(token) = tokens.next_if(|node| node.start() < end) {
                position += 1;
                while owner.subtree_end() <= token.index() {
                    owner = owner.parent()?;
                }
            }
            Some((number, first..position, owner.index()))
        })
}

fn enclosing_statement(mut node: Node) -> Node {
    while let Some(parent) = node.parent() {
        if node.is_named()
            && matches!(
                parent.kind(),
                "program"
                    | "statement_block"
                    | "class_body"
                    | "object"
                    | "object_type"
                    | "interface_body"
                    | "jsx_element"
                    | "switch_case"
                    | "switch_default"
            )
        {
            break;
        }
        node = parent;
    }
    node
}
