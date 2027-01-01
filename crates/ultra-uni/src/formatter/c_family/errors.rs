//! Finds code that is a syntax error, which must not be laid out as if it were complete.
//!
//! The parser accepts anything whose brackets match, so a statement without its semicolon would
//! share a line with the next one. Macros can look the same, and the grammar finds errors in valid
//! code with macros, so neither decides alone: what is suspected here is an error if the grammar
//! finds one at the same place that goes away with the missing token.

use std::{collections::HashSet, ops::Range};

use super::{lexer::Kind, names, view::View};
use crate::brackets::Problem;

// The tree of a larger file does not fit in the memory of a Worker.
const LARGEST_FILE: usize = 2 << 20;

/// A place where the code looks incomplete.
pub struct Suspicion {
    /// From the token before that place to the second one after it, because the grammar can still
    /// accept the first.
    place: Range<usize>,
    incomplete: Incomplete,
}

/// A place where the code lacks a token.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Incomplete {
    pub at: usize,
    /// The missing separator, or `None` for a missing operand.
    separator: Option<&'static str>,
}

impl Incomplete {
    pub fn problem(self) -> Problem {
        let missing = self.separator.unwrap_or("operand");
        (self.at..self.at, format!("Missing {missing}"))
    }

    /// The token that completes the code. Any operand does, so this takes one of a single column.
    pub fn token(self) -> &'static str {
        self.separator.unwrap_or("0")
    }

    pub fn complete(self, source: &str) -> String {
        [&source[..self.at], self.token(), &source[self.at..]].concat()
    }
}

/// The grammar accepts a call on its own line as a possible macro. A missing
/// semicolon there matters only when the token parser also suspects an error
/// after ruling out macros.
pub fn syntax_error_ranges(tree: &tree_sitter::Tree) -> Vec<Range<usize>> {
    let mut errors = crate::lint::syntax_error_ranges(tree);
    crate::tree::walk(tree.root_node(), |node, _| {
        if node.kind() == "expression_statement"
            && node.child(0).is_some_and(|child| {
                child.kind() == "call_expression" && child.end_byte() == node.end_byte()
            })
        {
            errors.push(node.end_byte()..node.end_byte());
        }
        true
    });
    errors.sort_unstable_by_key(|error| error.end);
    errors
}

/// The first of the suspicions that the grammar, whose errors `errors_of` finds, confirms.
pub fn confirmed(
    source: &str,
    suspicions: &[Suspicion],
    errors_of: impl Fn(&str) -> Vec<Range<usize>>,
) -> Option<Incomplete> {
    // Each suspicion beside an error of the grammar takes another parse.
    const MOST_BYTES: usize = 8 << 20;
    if suspicions.is_empty() || source.len() > LARGEST_FILE {
        return None;
    }
    let errors = errors_of(source);
    let is_near = |suspicion: &&Suspicion| {
        let place = &suspicion.place;
        let next = errors.partition_point(|error| error.end < place.start);
        errors
            .get(next)
            .is_some_and(|error| error.start <= place.end)
    };
    let mut checked = HashSet::new();
    suspicions
        .iter()
        .filter(is_near)
        .filter(|suspicion| checked.insert(suspicion.incomplete))
        .take(1 + MOST_BYTES / (source.len() + 1))
        .map(|suspicion| suspicion.incomplete)
        .find(|incomplete| {
            incomplete.separator.is_none()
                || errors_of(&incomplete.complete(source)).len() < errors.len()
        })
}

impl Suspicion {
    fn new(view: &View, index: usize, separator: Option<&'static str>) -> Self {
        let before = view.token(index - 1);
        let next = (view.mate_or(index) + 1).min(view.len() - 1);
        let after = view.token(view.mate_or(next));
        Self {
            place: before.start as usize..after.end as usize,
            incomplete: Incomplete {
                at: before.end as usize,
                separator,
            },
        }
    }
}

pub fn argument(view: &View, found: &mut Vec<Suspicion>, start: usize, range: Range<usize>) {
    // A macro can splice several statements from a single argument into its body.
    if start >= 2
        && view.text(start - 1) == "("
        && view.names.is_macro(view.text(start - 2))
        && names::starts_statement(view.text(range.start))
    {
        return;
    }
    item(view, found, range, ",");
}

/// Checks the line boundaries that the parser read as part of a single item.
/// The nested lists and blocks have their own items.
pub fn item(view: &View, found: &mut Vec<Suspicion>, range: Range<usize>, separator: &'static str) {
    if range.is_empty() || view.source.len() > LARGEST_FILE {
        return;
    }
    let mut at = view.skip_before(range.start, range.end) + 1;
    while at < range.end {
        if may_separate(view, at) && !is_ambiguous(view, at) {
            found.push(Suspicion::new(view, at, Some(separator)));
        }
        at = view.skip_before(at, range.end) + 1;
    }
    if separator == ";"
        && at == range.end
        && at < view.len()
        && view.text(at) != ";"
        && !(at == range.start + 1 && view.is_name(range.start))
        && !is_ambiguous(view, at)
    {
        found.push(Suspicion::new(view, at, Some(separator)));
    }
}

fn is_ambiguous(view: &View, index: usize) -> bool {
    let previous = if view.text(index - 1) == ")" {
        view.mate(index - 1).wrapping_sub(1)
    } else {
        index - 1
    };
    let next = view.text(index);
    let name = view.text(previous);
    let is_value = matches!(
        before(view, previous, 1),
        "return" | "co_return" | "=" | "::"
    );
    follows_directive(view, index)
        || name == ")"
        || view.cpp
            && view.text(index - 1) == ")"
            && names::follows_parameters(next)
            && !names::is_asm(next)
        || view.names.is_macro(name) && !is_value
        || view.names.is_macro(next) && !starts_declaration(view, index)
}

fn starts_declaration(view: &View, index: usize) -> bool {
    let next = view.text(index + 1);
    view.starts_line(index)
        && (next == "*" || view.is_name(index + 1) && !view.names.is_macro(next))
}

fn may_separate(view: &View, index: usize) -> bool {
    let last = index - 1;
    let ends_value = matches!(view.kind(last), Kind::Number | Kind::Text | Kind::Word)
        || matches!(view.text(last), ")" | "]" | "}" | "++" | "--");
    if !ends_value {
        return false;
    }
    if !view.starts_line(index) {
        return view.is_word(index)
            && (view.kind(last) == Kind::Number || names::starts_statement(view.text(index)));
    }
    view.is_word(index)
        || view.kind(index) == Kind::Number
        || matches!(view.text(index), "(" | "[" | "++" | "--")
}

fn follows_directive(view: &View, index: usize) -> bool {
    view.trivia(index)
        .any(|position| !view.seen_token(position).is_comment())
}

pub fn operands(view: &View, found: &mut Vec<Suspicion>) {
    if view.source.len() > LARGEST_FILE {
        return;
    }
    let mut index = 0;
    while index < view.len() {
        if let Some(end) = view.foreign_end(index) {
            index = end;
            continue;
        }
        if view.text(index) == "<"
            && let Some(close) = view.template_end(index, view.len())
        {
            index = close + 1;
            continue;
        }
        if index > 0
            && lacks_operand(view, index)
            && needs_operand(view, index)
            && !follows_directive(view, index)
        {
            found.push(Suspicion::new(view, index, None));
        }
        index += 1;
    }
    if index > 1 && lacks_operand(view, index) {
        let last = view.token(index - 1);
        found.push(Suspicion {
            place: last.start as usize..last.end as usize,
            incomplete: Incomplete {
                at: last.end as usize,
                separator: None,
            },
        });
    }
}

fn needs_operand(view: &View, index: usize) -> bool {
    match view.text(index) {
        ";" => true,
        ")" => {
            // A macro can take an operator, or code that ends with one, as its argument.
            let open = view.mate(index);
            let is_argument =
                open > 0 && view.is_word(open - 1) && !names::starts_statement(view.text(open - 1));
            !is_argument && !matches!(before(view, index, 2), "(" | "...")
        }
        _ => false,
    }
}

/// The token `offset` tokens before `index`.
fn before<'a>(view: &View<'a>, index: usize, offset: usize) -> &'a str {
    index.checked_sub(offset).map_or("", |at| view.text(at))
}

/// Whether the token before `index` is an operator without its last operand, and not a part of a
/// name such as `operator>>=`.
fn lacks_operand(view: &View, index: usize) -> bool {
    const LONGEST_OPERATOR: usize = 3;
    is_binary(view.text(index - 1))
        && !(2..=LONGEST_OPERATOR + 1).any(|offset| before(view, index, offset) == "operator")
}

/// Whether an operator always needs an operand after it.
fn is_binary(text: &str) -> bool {
    matches!(
        text,
        "=" | "+="
            | "-="
            | "*="
            | "/="
            | "%="
            | "=="
            | "!="
            | "<="
            | "||"
            | "+"
            | "-"
            | "/"
            | "%"
            | "|"
            | "^"
            | "<<"
            | "?"
    )
}
