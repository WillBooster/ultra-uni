//! Decides how the arms of `#if` groups take part in the layout.
//!
//! Most groups have arms of complete statements or list items, which are laid out one after
//! another. The arms of the others are alternatives for the same place in the code, such as two
//! signatures before one body. Each pass over the file then sees one arm of each such group, and
//! the passes together see every arm.

use super::lexer::{Kind, Token, directive_name};
use crate::formatter::Rejection;

pub struct Group {
    pub arms: Vec<Arm>,
    /// The token of its `#endif`.
    end: usize,
    /// The group and the arm that hold it.
    parent: Option<(usize, usize)>,
    /// Whether its arms are alternatives.
    exclusive: bool,
    /// How many passes see all of it.
    passes: usize,
}

impl Group {
    pub fn is_outermost(&self) -> bool {
        self.parent.is_none()
    }
}

pub struct Arm {
    pub directive: usize,
    pub end: usize,
    passes: usize,
}

/// More passes than this are not worth their time. Arms that no pass sees stay as written.
const MAX_PASSES: usize = 64;

/// What the code of an arm does to the code around it.
#[derive(Clone, Copy, Default)]
struct Effect {
    /// The change in bracket depth and its lowest value on the way.
    depth: i32,
    lowest: i32,
    has_code: bool,
    /// Whether it ends after a complete statement or list item.
    completes: bool,
    has_statement: bool,
    only_words: bool,
}

/// The groups of `tokens`, in the order of their `#if`.
pub fn read(tokens: &[Token], source: &str) -> Result<Vec<Group>, Rejection> {
    let mut groups: Vec<Group> = Vec::new();
    let mut open: Vec<usize> = Vec::new();
    for (index, token) in tokens.iter().enumerate() {
        if token.kind != Kind::Directive {
            continue;
        }
        let name = directive_name(token.text(source));
        let arm = Arm {
            directive: index,
            end: 0,
            passes: 1,
        };
        match name {
            "if" | "ifdef" | "ifndef" => {
                let parent = open
                    .last()
                    .map(|&group| (group, groups[group].arms.len() - 1));
                open.push(groups.len());
                groups.push(Group {
                    arms: vec![arm],
                    end: 0,
                    parent,
                    exclusive: false,
                    passes: 1,
                });
            }
            "elif" | "elifdef" | "elifndef" | "else" | "endif" => {
                let &group = open.last().ok_or(Rejection::SyntaxError)?;
                let group = &mut groups[group];
                let last = group.arms.last_mut().expect("a group has an arm");
                last.end = index;
                if name != "endif" && directive_name(tokens[last.directive].text(source)) == "else"
                {
                    return Err(Rejection::SyntaxError);
                }
                if name == "endif" {
                    group.end = index;
                    open.pop();
                } else {
                    group.arms.push(arm);
                }
            }
            _ => {}
        }
    }
    if open.is_empty() {
        Ok(groups)
    } else {
        Err(Rejection::SyntaxError)
    }
}

/// Keeps the arms that are not code as written: those with an unfinished literal, and those that a
/// condition that is always false hides and that are prose or do not fit in the code around them.
pub fn keep_prose(tokens: &mut Vec<Token>, source: &str) -> Result<(), Rejection> {
    let groups = read(tokens, source)?;
    let mut kept: Vec<(usize, usize)> = Vec::new();
    for group in groups.iter().rev() {
        let other_balance = group.arms.get(1).map_or(0, |arm| {
            balance(&tokens[arm.directive + 1..arm.end], source)
        });
        for arm in &group.arms {
            let content = arm.directive + 1..arm.end;
            if content.is_empty() {
                continue;
            }
            let covered = |index: usize| {
                kept.iter()
                    .any(|&(start, end)| (start..end).contains(&index))
            };
            let is_broken = content
                .clone()
                .any(|index| tokens[index].kind == Kind::Broken && !covered(index));
            if is_broken
                || is_never(tokens[arm.directive].text(source))
                    && (is_prose(&tokens[content.clone()])
                        || balance(&tokens[content.clone()], source) != other_balance)
                || is_note(&tokens[content.clone()], source)
            {
                kept.retain(|&(start, _)| !content.contains(&start));
                kept.push((content.start, content.end));
            }
        }
    }
    kept.sort_unstable();
    for &(start, end) in kept.iter().rev() {
        let raw = Token {
            end: tokens[end - 1].end,
            kind: Kind::Raw,
            ..tokens[start]
        };
        tokens.splice(start..end, [raw]);
    }
    if tokens.iter().any(|token| token.kind == Kind::Broken) {
        return Err(Rejection::SyntaxError);
    }
    Ok(())
}

fn is_never(directive: &str) -> bool {
    let name = directive_name(directive);
    let condition = directive.split_once(name).map_or("", |(_, rest)| rest);
    name == "if" && condition.split_whitespace().next() == Some("0")
}

/// How many more brackets the tokens open than they close.
fn balance(tokens: &[Token], source: &str) -> isize {
    tokens
        .iter()
        .map(|token| match token.text(source) {
            "(" | "[" | "{" => 1,
            ")" | "]" | "}" => -1,
            _ => 0,
        })
        .sum()
}

/// Whether many words follow each other as only those of sentences do.
fn is_prose(tokens: &[Token]) -> bool {
    let mut run = 0;
    tokens.iter().any(|token| {
        run = if token.kind == Kind::Word { run + 1 } else { 0 };
        run >= 6
    })
}

/// Whether a number precedes a word, as in `3 more times`, in what has no punctuation of code.
fn is_note(tokens: &[Token], source: &str) -> bool {
    tokens
        .windows(2)
        .any(|pair| pair[0].kind == Kind::Number && pair[1].kind == Kind::Word)
        && !tokens.iter().any(|token| {
            token.kind == Kind::Directive
                || matches!(token.text(source), ";" | "{" | "}" | "," | "=")
        })
}

/// Finds which groups have alternatives, and returns how many passes see every arm.
pub fn plan(groups: &mut [Group], tokens: &[Token], source: &str) -> usize {
    let mut effects = vec![Effect::default(); groups.len()];
    // What each `#if` token starts, so that an arm skips the groups in it.
    let starts: std::collections::HashMap<usize, usize> = groups
        .iter()
        .enumerate()
        .map(|(index, group)| (group.arms[0].directive, index))
        .collect();
    let mut passes = 1;
    // A nested group comes after the one that holds it.
    for index in (0..groups.len()).rev() {
        let group = &groups[index];
        let arms: Vec<Effect> = group
            .arms
            .iter()
            .map(|arm| {
                let content = arm.directive + 1..arm.end;
                effect(content, tokens, source, &starts, groups, &effects)
            })
            .collect();
        let exclusive = arms.len() > 1 && !are_parallel(&arms, at_statement(group, tokens, source));
        effects[index] = if exclusive {
            arms[0]
        } else {
            arms.iter()
                .copied()
                .reduce(followed_by)
                .expect("a group has an arm")
        };
        let group = &mut groups[index];
        group.exclusive = exclusive;
        let needed = group.arms.iter().map(|arm| arm.passes);
        group.passes = if exclusive {
            needed.sum()
        } else {
            needed.max().unwrap_or(1)
        };
        let needed = group.passes;
        match group.parent {
            Some((parent, arm)) => {
                let passes = &mut groups[parent].arms[arm].passes;
                *passes = needed.max(*passes);
            }
            None => passes = passes.max(needed),
        }
    }
    passes.min(MAX_PASSES)
}

/// Whether the code before the group ends a statement or opens a block.
fn at_statement(group: &Group, tokens: &[Token], source: &str) -> bool {
    tokens[..group.arms[0].directive]
        .iter()
        .rev()
        .find(|token| token.is_code())
        .is_none_or(|token| matches!(token.text(source), ";" | "{" | "}" | ":"))
}

fn are_parallel(arms: &[Effect], at_statement: bool) -> bool {
    let with_code = || arms.iter().filter(|arm| arm.has_code);
    arms.iter().all(|arm| arm.depth == 0 && arm.lowest == 0)
        && (at_statement && with_code().all(|arm| arm.completes)
            || at_statement && with_code().all(|arm| arm.only_words)
            || !at_statement && with_code().all(|arm| !arm.has_statement))
}

fn followed_by(first: Effect, second: Effect) -> Effect {
    if !second.has_code {
        return first;
    }
    Effect {
        depth: first.depth + second.depth,
        lowest: first.lowest.min(first.depth + second.lowest),
        has_code: true,
        completes: second.completes,
        has_statement: first.has_statement || second.has_statement,
        only_words: second.only_words && (first.only_words || !first.has_code),
    }
}

fn effect(
    content: std::ops::Range<usize>,
    tokens: &[Token],
    source: &str,
    starts: &std::collections::HashMap<usize, usize>,
    groups: &[Group],
    effects: &[Effect],
) -> Effect {
    let mut total = Effect::default();
    let mut index = content.start;
    while index < content.end {
        let token = tokens[index];
        if let Some(&nested) = starts.get(&index) {
            total = followed_by(total, effects[nested]);
            index = groups[nested].end + 1;
            continue;
        }
        index += 1;
        if !token.is_code() {
            continue;
        }
        let text = token.text(source);
        let depth = match text {
            "(" | "[" | "{" => 1,
            ")" | "]" | "}" => -1,
            _ => 0,
        };
        let is_control = matches!(
            text,
            "if" | "for" | "while" | "switch" | "do" | "else" | "case" | "default" | "return"
        );
        total = followed_by(
            total,
            Effect {
                depth,
                lowest: depth.min(0),
                has_code: true,
                completes: matches!(text, ";" | "}" | ":" | ","),
                has_statement: text == ";" || is_control,
                only_words: token.kind == Kind::Word && !is_control,
            },
        );
    }
    total
}

/// Which tokens the pass with this number sees. Directives are in every pass.
pub fn visible(groups: &[Group], tokens: &[Token], pass: usize) -> Vec<bool> {
    let mut visible = vec![true; tokens.len()];
    // The pass that each group is in, counted from its own first one, or `None` if it is hidden.
    let mut own: Vec<Option<usize>> = Vec::with_capacity(groups.len());
    for group in groups {
        let pass = match group.parent {
            None => Some(pass),
            Some((parent, arm)) => {
                own[parent].and_then(|pass| arm_pass(&groups[parent], arm, pass))
            }
        };
        let pass = pass.map(|pass| if pass < group.passes { pass } else { 0 });
        own.push(pass);
        for (index, arm) in group.arms.iter().enumerate() {
            if pass.and_then(|pass| arm_pass(group, index, pass)).is_none() {
                visible[arm.directive + 1..arm.end].fill(false);
            }
        }
    }
    for (index, token) in tokens.iter().enumerate() {
        visible[index] |= token.kind == Kind::Directive;
    }
    visible
}

/// The pass that the content of an arm is in, if the group's `pass` shows the arm.
fn arm_pass(group: &Group, arm: usize, pass: usize) -> Option<usize> {
    if !group.exclusive {
        return Some(pass);
    }
    let before: usize = group.arms[..arm].iter().map(|arm| arm.passes).sum();
    pass.checked_sub(before)
        .filter(|&pass| pass < group.arms[arm].passes)
}

/// Which tokens are outside `hidden`, which is in document order. Directives always are.
pub fn outside(tokens: &[Token], hidden: &[std::ops::Range<usize>]) -> Vec<bool> {
    tokens
        .iter()
        .map(|token| {
            let start = token.start as usize;
            let next = hidden.partition_point(|range| range.end <= start);
            token.kind == Kind::Directive
                || hidden.get(next).is_none_or(|range| start < range.start)
        })
        .collect()
}
