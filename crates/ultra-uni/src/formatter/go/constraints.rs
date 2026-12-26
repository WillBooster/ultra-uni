//! Build constraints select which builds include a file. They precede the package clause.
//! Only legacy `// +build` constraints require a blank line before that clause.

use super::docs::{is_go_build, is_plus_build};

/// More operators than this are not understood by old versions of Go.
const OLD_SYNTAX_LIMIT: usize = 100;
const DEPTH_LIMIT: usize = 100;

/// Longer constraints stay as written, because each operator takes a level of recursion.
const LENGTH_LIMIT: usize = 2000;

#[derive(Clone, PartialEq, Debug)]
enum Condition {
    Tag(String),
    Not(Box<Condition>),
    And(Box<Condition>, Box<Condition>),
    Or(Box<Condition>, Box<Condition>),
}

use Condition::{And, Not, Or, Tag};

/// Puts the constraints, which are on `lines` of `text` counted from 1, together at the top. Those
/// in the syntax of old versions get a `//go:build` line that says the same, and follow it.
// code-gauge-allow functionNcss -- one pass decides which constraints move and where
// code-gauge-allow functionCognitiveComplexity -- one pass decides which constraints move and where
pub fn move_to_top(text: &str, lines: &[i32]) -> String {
    let all: Vec<&str> = text.lines().collect();
    let positions = lines.iter().map(|&line| line as usize - 1);
    let (new, old): (Vec<usize>, Vec<usize>) = positions
        .filter(|&at| is_go_build(all[at]) || is_plus_build(all[at]))
        .partition(|&at| is_go_build(all[at]));
    // The lowest place that is still above the code and its documentation.
    let mut top = 0;
    for (index, line) in all.iter().enumerate() {
        if line.is_empty() {
            top = index + 1;
        } else if !line.starts_with("//") {
            break;
        }
    }
    if let Some(&first) = new.first().filter(|&&first| first < top) {
        top = first;
    } else if let Some(&first) = old.first().filter(|&&first| first < top) {
        top = first;
    }
    let length: usize = lines.iter().map(|&line| all[line as usize - 1].len()).sum();
    let condition = match new[..] {
        _ if length > LENGTH_LIMIT => None,
        [] => old
            .iter()
            .map(|&at| read_old(all[at]))
            .reduce(|a, b| Some(And(a?.into(), b?.into())))
            .flatten(),
        [single] => read(all[single]),
        _ => None,
    };
    let mut output: Vec<String> = all[..top].iter().map(|&line| line.to_owned()).collect();
    match condition {
        Some(condition) => {
            output.push(format!("//go:build {}", print(&condition)));
            if !old.is_empty() {
                match old_lines(&condition) {
                    Some(lines) => output.extend(lines),
                    None => output.extend(old.iter().map(|&at| all[at].to_owned())),
                }
            }
        }
        None => output.extend(new.iter().chain(&old).map(|&at| all[at].to_owned())),
    }
    output.push(String::new());
    // The blank lines around a constraint become one.
    let mut was_moved = true;
    for (index, line) in all.iter().enumerate().skip(top) {
        let follows_blank = output.last().is_some_and(String::is_empty);
        let is_moved = lines.binary_search(&(index as i32 + 1)).is_ok();
        if !is_moved && !(was_moved && line.is_empty() && follows_blank) {
            output.push((*line).to_owned());
        }
        was_moved = is_moved;
    }
    output.push(String::new());
    output.join("\n")
}

fn read(line: &str) -> Option<Condition> {
    let mut rest = line.strip_prefix("//go:build")?.trim();
    let condition = read_or(&mut rest, 0)?;
    rest.is_empty().then_some(condition)
}

fn read_or(rest: &mut &str, depth: usize) -> Option<Condition> {
    let mut condition = read_and(rest, depth)?;
    while take(rest, "||") {
        condition = Or(condition.into(), read_and(rest, depth)?.into());
    }
    Some(condition)
}

fn read_and(rest: &mut &str, depth: usize) -> Option<Condition> {
    let mut condition = read_not(rest, depth)?;
    while take(rest, "&&") {
        condition = And(condition.into(), read_not(rest, depth)?.into());
    }
    Some(condition)
}

fn read_not(rest: &mut &str, depth: usize) -> Option<Condition> {
    if depth > DEPTH_LIMIT {
        return None;
    }
    if take(rest, "!") {
        return (!rest.starts_with('!'))
            .then(|| read_not(rest, depth + 1))?
            .map(|condition| Not(condition.into()));
    }
    if take(rest, "(") {
        let condition = read_or(rest, depth + 1)?;
        return take(rest, ")").then_some(condition);
    }
    let length = rest.find(|c| !is_tag_character(c)).unwrap_or(rest.len());
    let (tag, after) = rest.split_at(length);
    *rest = after.trim_start();
    (!tag.is_empty()).then(|| Tag(tag.to_owned()))
}

fn take(rest: &mut &str, token: &str) -> bool {
    match rest.strip_prefix(token) {
        Some(after) => {
            *rest = after.trim_start();
            true
        }
        None => false,
    }
}

fn is_tag_character(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '.'
}

/// Reads alternatives with spaces between them, each of which has tags with commas between them.
fn read_old(line: &str) -> Option<Condition> {
    let text = line.strip_prefix("//")?.trim().strip_prefix("+build")?;
    let read_tag = |text: &str| {
        let (is_negated, tag) = match text.strip_prefix('!') {
            Some(tag) => (true, tag),
            None => (false, text),
        };
        if tag.is_empty() || !tag.chars().all(is_tag_character) {
            return Tag("ignore".to_owned());
        }
        let tag = Tag(tag.to_owned());
        if is_negated { Not(tag.into()) } else { tag }
    };
    let alternatives = text.split_whitespace().map(|clause| {
        clause
            .split(',')
            .map(read_tag)
            .reduce(|a, b| And(a.into(), b.into()))
            .expect("splitting gives a part")
    });
    if text.matches([' ', '\t', ',']).count() > OLD_SYNTAX_LIMIT {
        return None;
    }
    let condition = alternatives.reduce(|a, b| Or(a.into(), b.into()));
    Some(condition.unwrap_or_else(|| Tag("ignore".to_owned())))
}

fn print(condition: &Condition) -> String {
    let enclose = |condition: &Condition, needs_parentheses: bool| {
        let text = print(condition);
        if needs_parentheses {
            format!("({text})")
        } else {
            text
        }
    };
    match condition {
        Tag(tag) => tag.clone(),
        Not(content) => format!(
            "!{}",
            enclose(content, matches!(**content, And(..) | Or(..)))
        ),
        And(a, b) => {
            let [a, b] = [a, b].map(|side| enclose(side, matches!(**side, Or(..))));
            format!("{a} && {b}")
        }
        Or(a, b) => {
            let [a, b] = [a, b].map(|side| enclose(side, matches!(**side, And(..))));
            format!("{a} || {b}")
        }
    }
}

/// `condition` in the syntax of old versions, or `None` if that cannot express it without much
/// repetition.
fn old_lines(condition: &Condition) -> Option<Vec<String>> {
    let condition = push_down_not(condition, false);
    let mut lines = Vec::new();
    for part in split(&condition, true) {
        let mut alternatives = Vec::new();
        for alternative in split(part, false) {
            let tags = split(alternative, true);
            if tags.iter().any(|tag| !matches!(tag, Tag(_) | Not(_))) {
                return None;
            }
            alternatives.push(tags.into_iter().map(print).collect::<Vec<_>>());
        }
        lines.push(alternatives);
    }
    if lines.iter().all(|alternatives| alternatives.len() == 1) {
        lines = vec![vec![lines.into_iter().flatten().flatten().collect()]];
    }
    let print_line = |alternatives: Vec<Vec<String>>| {
        let alternatives: Vec<String> = alternatives.iter().map(|tags| tags.join(",")).collect();
        format!("// +build {}", alternatives.join(" "))
    };
    Some(lines.into_iter().map(print_line).collect())
}

/// The same condition with only tags negated.
fn push_down_not(condition: &Condition, is_negated: bool) -> Condition {
    let push = |condition: &Condition| Box::new(push_down_not(condition, is_negated));
    match condition {
        Tag(_) if is_negated => Not(condition.clone().into()),
        Tag(_) => condition.clone(),
        Not(content) => push_down_not(content, !is_negated),
        And(a, b) if is_negated => Or(push(a), push(b)),
        Or(a, b) if is_negated => And(push(a), push(b)),
        And(a, b) => And(push(a), push(b)),
        Or(a, b) => Or(push(a), push(b)),
    }
}

/// The operands of the outermost `&&` or `||` operators.
fn split(condition: &Condition, at_and: bool) -> Vec<&Condition> {
    match condition {
        And(a, b) if at_and => [split(a, at_and), split(b, at_and)].concat(),
        Or(a, b) if !at_and => [split(a, at_and), split(b, at_and)].concat(),
        _ => vec![condition],
    }
}
