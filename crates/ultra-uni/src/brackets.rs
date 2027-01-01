//! Finds which bracket unbalanced code lacks, or has too much, from its indentation.
//!
//! A grammar notices a missing bracket only where the code stops making sense, which can be at the
//! end of the file. Indentation shows where the author meant a block to end. Each place that it
//! suggests is judged by how well the rest of the file fits it, and the best ones are tried in the
//! parser, so a place is reported only if completing the code there removes errors.

mod balance;
mod outline;

use std::ops::Range;

use tree_sitter::Tree;

use self::balance::{Edit, Suggestion};
pub use self::outline::Outline;
use crate::syntax::SyntaxTree;

/// A syntax error and its message.
pub type Problem = (Range<usize>, String);

/// What a parser finds in a text.
pub struct Parsed {
    pub problems: Vec<Problem>,
    pub outline: Outline,
}

/// The most brackets to report in one file. More of them are rather another kind of mistake.
const MOST_BRACKETS: usize = 5;

/// The most bytes to parse again for one file.
const MOST_BYTES: usize = 2 << 20;

/// Whether indentation is evidence in `language`. Markup has its own check for end tags, and the
/// rest of it is text.
pub fn supports(language: &str) -> bool {
    !matches!(
        language,
        "html" | "jsp" | "markdown" | "text" | "vue" | "yaml"
    )
}

/// Corrects the brackets of `code` that explain problems of `parsed`.
pub fn locate(code: &str, parsed: Parsed, parse: impl Fn(&str) -> Option<Parsed>) -> Located {
    let Parsed {
        mut problems,
        mut outline,
    } = parsed;
    let mut repairs = Repairs::default();
    let mut text = code.to_owned();
    let mut budget = MOST_BYTES;
    while !problems.is_empty() && repairs.0.len() < MOST_BRACKETS {
        let suggestions = balance::suggestions(&text, &outline);
        let mut best: Option<(String, Parsed, Suggestion)> = None;
        for suggestion in suggestions.into_iter().filter(|it| repairs.accept(it)) {
            let Some(rest) = budget.checked_sub(text.len()) else {
                break;
            };
            budget = rest;
            let repaired = suggestion.edit.apply(&text);
            let Some(parsed) = parse(&repaired) else {
                break;
            };
            let fewest = best
                .as_ref()
                .map_or(problems.len(), |(_, best, _)| best.problems.len());
            if parsed.problems.len() < fewest {
                let is_complete = parsed.problems.is_empty();
                best = Some((repaired, parsed, suggestion));
                if is_complete {
                    break;
                }
            }
        }
        let Some((repaired, parsed, suggestion)) = best else {
            break;
        };
        repairs.add(code, suggestion, &text, &problems);
        text = repaired;
        Parsed { problems, outline } = parsed;
    }
    Located {
        text,
        repairs,
        problems,
    }
}

/// Code with its located brackets corrected.
pub struct Located {
    text: String,
    repairs: Repairs,
    /// What is wrong even with the corrections.
    problems: Vec<Problem>,
}

impl Located {
    /// The corrected code, or `None` if it is the original.
    pub fn corrected(&self) -> Option<&str> {
        (!self.repairs.0.is_empty()).then_some(&self.text)
    }

    /// The place in the original code of a range of the corrected one.
    pub fn original(&self, range: &Range<usize>) -> Range<usize> {
        self.repairs.original(range.start)..self.repairs.original(range.end)
    }

    /// The problems of the original code, where each located bracket replaces those that it
    /// explains. There are none only if the code had none.
    pub fn problems(self) -> Vec<Problem> {
        let rest = self.problems.iter();
        let rest: Vec<Problem> = rest
            .map(|(range, message)| (self.original(range), message.clone()))
            .collect();
        let located = self.repairs.0.into_iter().map(|(_, problem)| problem);
        located.chain(rest).collect()
    }
}

/// The accepted edits in the order of their application, each with its place in the text before it.
#[derive(Default)]
struct Repairs(Vec<(Edit, Problem)>);

impl Repairs {
    /// Whether `suggestion` is about brackets of the original code only.
    fn accept(&self, suggestion: &Suggestion) -> bool {
        let removed = match suggestion.edit {
            Edit::Remove { at } => Some(at),
            Edit::Insert { .. } => None,
        };
        let mut brackets = removed.into_iter().chain(suggestion.partner);
        brackets.all(|mut offset| {
            self.0.iter().rev().all(|(edit, _)| {
                let is_kept = !edit.has_inserted(offset);
                offset = edit.before(offset);
                is_kept
            })
        })
    }

    fn add(&mut self, code: &str, suggestion: Suggestion, text: &str, problems: &[Problem]) {
        let Suggestion { edit, partner } = suggestion;
        let problem = match edit {
            Edit::Insert { at, bracket, .. } => {
                let partner = partner.expect("an inserted bracket has a partner");
                let at =
                    self.original(missing_beside(text, partner, bracket, problems).unwrap_or(at));
                let partner = self.original(partner);
                let line = 1 + code[..partner].matches('\n').count();
                let other = &code[partner..partner + 1];
                let verb = if bracket == '{' { "open" } else { "close" };
                let message = format!("Missing {bracket} to {verb} the {other} on line {line}");
                (at..at, message)
            }
            Edit::Remove { at } => {
                let at = self.original(at);
                let range = at..at + 1;
                let message = format!("Unexpected {} that closes nothing", &code[range.clone()]);
                (range, message)
            }
        };
        self.0.push((edit, problem));
    }

    /// The place in the original code of `offset` in the latest text.
    fn original(&self, offset: usize) -> usize {
        self.0
            .iter()
            .rev()
            .fold(offset, |offset, (edit, _)| edit.before(offset))
    }
}

/// Where the parser misses `bracket` on the line of its partner. It knows more about a line than the
/// indentation does.
fn missing_beside(
    text: &str,
    partner: usize,
    bracket: char,
    problems: &[Problem],
) -> Option<usize> {
    let line_end = text[partner..].find('\n').unwrap_or(text.len() - partner) + partner;
    let message = format!("Missing {bracket}");
    problems
        .iter()
        .filter(|(range, found)| (partner..=line_end).contains(&range.start) && *found == message)
        .map(|(range, _)| range.start)
        .next()
}

impl Parsed {
    pub fn from_tree_sitter(code: &str, tree: &Tree) -> Self {
        Self {
            problems: crate::lint::grammar_problems(code, tree.root_node()),
            outline: Outline::from_tree_sitter(code, tree.root_node()),
        }
    }

    pub fn from_syntax_tree(tree: SyntaxTree) -> Self {
        let outline = Outline::from_syntax_tree(&tree);
        let problems = tree
            .errors
            .into_iter()
            .map(|error| (error.range, error.message));
        Self {
            problems: problems.collect(),
            outline,
        }
    }
}
