//! Finds which bracket unbalanced code lacks, or has too much, from its indentation.
//!
//! A grammar notices a missing bracket only where the code stops making sense, which can be at the
//! end of the file. Indentation shows where the author meant a block to end. Each place that it
//! suggests is judged by how well the rest of the file fits it, and the best ones are tried in the
//! parser, so a place is reported only if completing the code there removes errors.

mod balance;
mod outline;

use std::{borrow::Cow, collections::HashSet, ops::Range};

use tree_sitter::Tree;

use self::balance::{Edit, Suggestion};
pub use self::outline::Outline;
use crate::syntax::SyntaxTree;

/// A syntax error and its message.
pub type Problem = (Range<usize>, String);

/// What another rule finds: a place, the rule and its message.
pub type Finding = (Range<usize>, &'static str, &'static str);

/// What a parser finds in a text.
pub struct Parsed {
    pub problems: Vec<Problem>,
    pub findings: Vec<Finding>,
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
pub fn locate(code: &str, parsed: Parsed, parse: impl Fn(&str) -> Option<Parsed>) -> Located<'_> {
    Search::default().locate(code, None, parsed, parse)
}

/// The search for the brackets of one file. Its configurations hide different parts of the same
/// text and mostly share their mistakes, so they also share what is known and the parsing that is
/// left to do.
pub struct Search {
    repairs: Repairs,
    /// What no bracket explains, in the original code.
    unexplained: HashSet<Problem>,
    /// The bytes that may still be parsed again.
    pub budget: usize,
}

impl Default for Search {
    fn default() -> Self {
        Self {
            repairs: Repairs::default(),
            unexplained: HashSet::new(),
            budget: MOST_BYTES,
        }
    }
}

impl Search {
    /// Applies the known corrections to `code`, which is another configuration. There is nothing to
    /// apply if it hides the brackets that they are about.
    pub fn correct<'a>(&self, code: &'a str) -> Option<Located<'a>> {
        let repairs = self.repairs.visible_in(code);
        (!repairs.0.is_empty()).then(|| Located {
            text: repairs.apply(code),
            repairs,
            problems: Vec::new(),
            findings: Vec::new(),
        })
    }

    /// Whether earlier configurations had all `problems` of `located` too.
    pub fn knows(&self, located: Option<&Located>, problems: &[Problem]) -> bool {
        problems.iter().all(|(range, message)| {
            let range = located.map_or_else(|| range.clone(), |it| it.original(range));
            self.unexplained.contains(&(range, message.clone()))
        })
    }

    /// Takes what it costs to parse `bytes` from the budget, unless too little is left.
    pub fn spend(&mut self, bytes: usize) -> bool {
        let rest = self.budget.checked_sub(bytes);
        self.budget = rest.unwrap_or(self.budget);
        rest.is_some()
    }

    /// Corrects the brackets of `code` that explain problems of `parsed`, which is about
    /// `corrected` if there is one.
    pub fn locate<'a>(
        &mut self,
        code: &'a str,
        corrected: Option<Located<'a>>,
        parsed: Parsed,
        parse: impl Fn(&str) -> Option<Parsed>,
    ) -> Located<'a> {
        let is_known = self.knows(corrected.as_ref(), &parsed.problems);
        let mut located = corrected.unwrap_or_else(|| Located {
            text: Cow::Borrowed(code),
            repairs: Repairs::default(),
            problems: Vec::new(),
            findings: Vec::new(),
        });
        let mut outline = parsed.outline;
        located.problems = parsed.problems;
        located.findings = parsed.findings;
        while !is_known
            && !located.problems.is_empty()
            && located.repairs.0.len() < MOST_BRACKETS
            && let Some((text, parsed, suggestion)) = self.best(&located, &outline, &parse)
        {
            let Located {
                text: before,
                repairs,
                problems,
                findings,
            } = &mut located;
            repairs.add(code, suggestion, before, problems);
            *before = Cow::Owned(text);
            *problems = parsed.problems;
            *findings = parsed.findings;
            outline = parsed.outline;
        }
        if self.repairs.0.len() < located.repairs.0.len() {
            self.repairs = located.repairs.clone();
        }
        self.unexplained.extend(located.unexplained());
        located
    }

    /// The suggestion that leaves the fewest problems, with its result.
    fn best(
        &mut self,
        located: &Located,
        outline: &Outline,
        parse: impl Fn(&str) -> Option<Parsed>,
    ) -> Option<(String, Parsed, Suggestion)> {
        let mut fewest = located.problems.len();
        let mut best = None;
        for suggestion in balance::suggestions(&located.text, outline) {
            if !located.repairs.accept(&suggestion) {
                continue;
            }
            let Some(text) = self.trial(&located.text, &suggestion.edit) else {
                break;
            };
            let Some(parsed) = parse(&text) else {
                break;
            };
            if parsed.problems.len() < fewest {
                fewest = parsed.problems.len();
                best = Some((text, parsed, suggestion));
                if fewest == 0 {
                    break;
                }
            }
        }
        best
    }

    /// `text` after `edit`, unless the budget has too little left to parse it. The text itself can
    /// already be too much for the memory of a Worker, so nothing of it is built before that check.
    fn trial(&mut self, text: &str, edit: &Edit) -> Option<String> {
        self.spend(text.len() + edit.added())
            .then(|| edit.apply(text))
    }
}

/// Code with its located brackets corrected.
pub struct Located<'a> {
    pub text: Cow<'a, str>,
    repairs: Repairs,
    /// What is wrong even with the corrections.
    problems: Vec<Problem>,
    /// What the other rules find in the corrected code.
    findings: Vec<Finding>,
}

impl Located<'_> {
    /// Applies the corrections to `source`, of which the original code hides parts.
    pub fn correct<'a>(&self, source: &'a str) -> Cow<'a, str> {
        self.repairs.apply(source)
    }

    /// The place in the original code of a range of the corrected one.
    pub fn original(&self, range: &Range<usize>) -> Range<usize> {
        self.repairs.original(range.start)..self.repairs.original(range.end)
    }

    /// The problems of the original code, where each located bracket replaces those that it
    /// explains. There are none only if the code had none.
    pub fn problems(self) -> Vec<Problem> {
        let rest: Vec<Problem> = self.unexplained().collect();
        let located = self.repairs.0.into_iter().map(|repair| repair.problem);
        located.chain(rest).collect()
    }

    /// What the other rules find, in the original code.
    pub fn findings(&self) -> Vec<Finding> {
        let findings = self.findings.iter();
        findings
            .map(|(range, rule, message)| (self.original(range), *rule, *message))
            .collect()
    }

    fn unexplained(&self) -> impl Iterator<Item = Problem> {
        let problems = self.problems.iter();
        problems.map(|(range, message)| (self.original(range), message.clone()))
    }
}

#[derive(Clone)]
struct Repair {
    /// Its place is the one in the text with all earlier repairs.
    edit: Edit,
    /// The place in the original code of the bracket that is removed or gets a partner.
    bracket: usize,
    problem: Problem,
}

/// The accepted edits in the order of their application.
#[derive(Clone, Default)]
struct Repairs(Vec<Repair>);

impl Repairs {
    fn apply<'a>(&self, code: &'a str) -> Cow<'a, str> {
        self.0.iter().fold(Cow::Borrowed(code), |text, repair| {
            Cow::Owned(repair.edit.apply(&text))
        })
    }

    /// The first repairs, up to one about a bracket that `code` hides. Later ones build on it.
    fn visible_in(&self, code: &str) -> Self {
        let repairs = self.0.iter();
        let visible = repairs
            .take_while(|repair| !code.as_bytes()[repair.bracket].is_ascii_whitespace())
            .cloned();
        Self(visible.collect())
    }

    /// Whether `suggestion` is about brackets of the original code only.
    fn accept(&self, suggestion: &Suggestion) -> bool {
        let removed = match suggestion.edit {
            Edit::Remove { at } => Some(at),
            Edit::Insert { .. } => None,
        };
        let mut brackets = removed.into_iter().chain(suggestion.partner);
        brackets.all(|mut offset| {
            self.0.iter().rev().all(|Repair { edit, .. }| {
                let is_kept = !edit.has_inserted(offset);
                offset = edit.before(offset);
                is_kept
            })
        })
    }

    fn add(&mut self, code: &str, suggestion: Suggestion, text: &str, problems: &[Problem]) {
        let Suggestion { edit, partner } = suggestion;
        let (bracket, problem) = match edit {
            Edit::Insert { at, bracket, .. } => {
                let partner = partner.expect("an inserted bracket has a partner");
                let at =
                    self.original(missing_beside(text, partner, bracket, problems).unwrap_or(at));
                let partner = self.original(partner);
                let line = 1 + code[..partner].matches('\n').count();
                let other = &code[partner..partner + 1];
                let verb = if bracket == '{' { "open" } else { "close" };
                let message = format!("Missing {bracket} to {verb} the {other} on line {line}");
                (partner, (at..at, message))
            }
            Edit::Remove { at } => {
                let at = self.original(at);
                let range = at..at + 1;
                let message = format!("Unexpected {} that closes nothing", &code[range.clone()]);
                (at, (range, message))
            }
        };
        self.0.push(Repair {
            edit,
            bracket,
            problem,
        });
    }

    /// The place in the original code of `offset` in the latest text.
    fn original(&self, offset: usize) -> usize {
        let latest_first = self.0.iter().rev();
        latest_first.fold(offset, |offset, repair| repair.edit.before(offset))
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
    /// Takes the tree, because two trees of a large file do not fit in the memory of a Worker.
    /// The outline is empty unless `needs_outline` for the problems.
    pub fn from_tree_sitter(
        language: &str,
        code: &str,
        tree: Tree,
        needs_outline: impl FnOnce(&[Problem]) -> bool,
    ) -> Self {
        let root = tree.root_node();
        let mut findings = Vec::new();
        crate::rules::check(language, code, root, |node, rule, message| {
            findings.push((node.byte_range(), rule, message));
        });
        let problems = crate::lint::grammar_problems(code, root);
        let outline = if needs_outline(&problems) {
            Outline::from_tree_sitter(language, code, root)
        } else {
            Outline::default()
        };
        Self {
            problems,
            findings,
            outline,
        }
    }

    pub fn from_syntax_tree(tree: SyntaxTree) -> Self {
        let outline = if tree.errors.is_empty() {
            Outline::default()
        } else {
            Outline::from_syntax_tree(&tree)
        };
        let problems = tree
            .errors
            .into_iter()
            .map(|error| (error.range, error.message));
        Self {
            problems: problems.collect(),
            findings: Vec::new(),
            outline,
        }
    }
}
