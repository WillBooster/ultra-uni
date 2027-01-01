//! Comments such as `// ... existing code ...`, which stand for code that an agent left out.

use std::ops::Range;

use super::{Mistake, line_at};

/// Words that say that the code exists elsewhere.
const ABSENCES: &[&str] = &[
    "existing",
    "rest",
    "remaining",
    "remainder",
    "other",
    "previous",
    "original",
    "same",
    "more",
    "additional",
    "unchanged",
    "unmodified",
    "omitted",
    "elided",
];

/// Names for a part of a program.
const CODE: &[&str] = &[
    "code",
    "file",
    "implementation",
    "implementations",
    "function",
    "functions",
    "method",
    "methods",
    "component",
    "components",
    "class",
    "classes",
    "script",
    "logic",
    "imports",
    "module",
    "program",
    "styles",
    "markup",
    "jsx",
    "html",
    "css",
];

/// Names for what a program or a data file consists of.
const PARTS: &[&str] = &[
    "animations",
    "arguments",
    "args",
    "attributes",
    "body",
    "cases",
    "columns",
    "commands",
    "config",
    "configuration",
    "constants",
    "content",
    "contents",
    "constructor",
    "declarations",
    "definitions",
    "dependencies",
    "elements",
    "endpoints",
    "entries",
    "enums",
    "exports",
    "fields",
    "handlers",
    "helpers",
    "hooks",
    "initialization",
    "interfaces",
    "items",
    "jobs",
    "keys",
    "lines",
    "members",
    "modules",
    "mutations",
    "operations",
    "options",
    "packages",
    "parameters",
    "params",
    "properties",
    "props",
    "queries",
    "resources",
    "routes",
    "rules",
    "scripts",
    "sections",
    "services",
    "settings",
    "setup",
    "state",
    "statements",
    "steps",
    "stages",
    "structs",
    "styling",
    "targets",
    "tasks",
    "tests",
    "types",
    "utilities",
    "validation",
    "validations",
    "values",
    "variables",
];

/// Words that say what becomes of that code.
const STATES: &[&str] = &[
    "unchanged",
    "unmodified",
    "untouched",
    "intact",
    "same",
    "as-is",
    "is",
    "before",
    "above",
    "here",
    "omitted",
    "elided",
    "brevity",
    "clarity",
    "continues",
    "follows",
];

const LINKS: &[&str] = &[
    "the", "your", "this", "my", "our", "all", "of", "and", "&", "in", "for", "from", "remain",
    "remains", "stay", "stays", "are", "be", "goes", "go", "exactly", "as",
];

/// Verbs that tell the reader to take over the code.
const ORDERS: &[&str] = &["keep", "leave", "retain"];

pub fn check(
    code: &str,
    comment_at: impl Fn(usize) -> Option<Range<usize>>,
    mistakes: &mut Vec<Mistake>,
) {
    let bytes = code.as_bytes();
    let mut checked = 0;
    let mut latest = None;
    for at in 0..bytes.len() {
        if at < checked || !ends_trigger(bytes, at) {
            continue;
        }
        let Some(comment) = comment_at(at) else {
            continue;
        };
        checked = comment.end;
        let Some(text) = code.get(comment.clone()).map(str::trim_end) else {
            continue;
        };
        let Some(phrase) = content(text).and_then(Phrase::read) else {
            continue;
        };
        let range = comment.start..comment.start + text.len();
        if !phrase.elides() || !phrase.fits(code, range.start, latest, &comment_at) {
            continue;
        }
        latest = Some(range.start);
        mistakes.push(Mistake {
            rule: "elided-code",
            range,
            message: "This comment stands for code that is missing here; write that code out, or delete the comment if nothing is missing".to_owned(),
        });
    }
}

/// Whether a part of the phrases that an ordinary file rarely contains ends at `at`. The parts
/// leave out the letter that can be a capital.
fn ends_trigger(bytes: &[u8], at: usize) -> bool {
    let text = &bytes[..=at];
    let triggers: &[&str] = match bytes[at] {
        b'.' => &["..."],
        // The first byte of `…`.
        0xE2 => return bytes[at..].starts_with("…".as_bytes()),
        b'd' => &["nchanged"],
        b'f' => &["est of", "emainder of"],
        b'g' => &["emaining", "xisting"],
        b'l' => &["riginal"],
        b'r' => &["ther", "mitted for"],
        b's' => &["revious"],
        _ => return false,
    };
    triggers
        .iter()
        .any(|trigger| text.ends_with(trigger.as_bytes()))
}

/// The only line of text in a comment. Documentation comments have none, because they can show
/// shortened examples.
fn content(comment: &str) -> Option<&str> {
    const DOCUMENTATION: &[&str] = &["///", "//!", "/**", "/*!", "-- |", "-- ^", "{-|", "#:"];
    const DELIMITERS: &[(&str, &str)] = &[
        ("<%--", "--%>"),
        ("<!--", "-->"),
        ("/*", "*/"),
        ("{-", "-}"),
        ("//", ""),
        ("--", ""),
        ("#", ""),
    ];
    if DOCUMENTATION.iter().any(|it| comment.starts_with(it)) {
        return None;
    }
    let inner = DELIMITERS
        .iter()
        .find_map(|(open, close)| comment.strip_prefix(open)?.strip_suffix(close))?;
    let mut lines = inner
        .split('\n')
        .filter(|line| !line.trim_matches([' ', '\t', '\r', '*']).is_empty());
    let line = lines.next()?;
    lines.next().is_none().then_some(line)
}

struct Phrase {
    words: Vec<String>,
    /// Whether dots come before or after the words.
    leads: bool,
    trails: bool,
    /// Whether the text is set off from the comment marker by more than a space, as code in a
    /// comment is.
    indented: bool,
}

impl Phrase {
    fn read(line: &str) -> Option<Self> {
        let indented = line.starts_with(['\t', ' ']) && line[1..].starts_with(['\t', ' ']);
        let (text, leads) = strip(
            line,
            |text| text.strip_prefix("...").or(text.strip_prefix('…')),
            |text| text.strip_prefix(DECORATION),
        );
        let (text, trails) = strip(
            text,
            |text| text.strip_suffix("...").or(text.strip_suffix('…')),
            |text| text.strip_suffix(DECORATION),
        );
        let text = text.strip_suffix('.').unwrap_or(text);
        if text.is_empty() || text.len() > 100 || !text.is_ascii() {
            return None;
        }
        let words: Vec<String> = text
            .split(|c: char| c.is_whitespace() || matches!(c, '(' | ')' | '[' | ']' | ',' | '/'))
            .map(|word| word.trim_matches(['.', '`', '\'', '"', '-', '*', ';', '!']))
            .filter(|word| !word.is_empty())
            .map(str::to_ascii_lowercase)
            .collect();
        Some(Self {
            words,
            leads,
            trails,
            indented,
        })
    }

    fn elides(&self) -> bool {
        let (Some(first), Some(last)) = (self.words.first(), self.words.last()) else {
            return false;
        };
        let unknown = self.words.iter().filter(|word| !is_known(word)).count();
        let orders = ORDERS.contains(&first.as_str());
        if self.leads {
            self.elides_after_dots(first, last, orders, unknown)
        } else {
            unknown == 0 && self.elides_in_words(orders)
        }
    }

    fn any(&self, list: &[&str]) -> bool {
        self.words.iter().any(|word| list.contains(&word.as_str()))
    }

    fn elides_after_dots(&self, first: &str, last: &str, orders: bool, unknown: usize) -> bool {
        let sentence = matches!(first, "and" | "as" | "for" | "from" | "in" | "is" | "of");
        let complete = is_known(last) && !LINKS.contains(&last);
        let whole = (self.any(CODE) || self.any(PARTS)) && self.any(ABSENCES)
            || self.any(&["unchanged", "omitted", "elided"])
            || self.words.len() > 2 && first == "same" && self.any(&["before", "above"])
            || orders && self.any(&["rest", "existing"])
            || self.any(&["rest"])
                && (self.any(&["same", "here"]) || self.trails && self.words.len() == 1)
            // `... implementation ...`
            || self.trails && self.words.iter().all(|word| CODE.contains(&word.as_str()));
        !sentence && (self.names_rest() || complete && whole && unknown <= 2)
    }

    fn elides_in_words(&self, orders: bool) -> bool {
        let omitted = self.ends_with(&["omitted", "for", "brevity"])
            || self.ends_with(&["omitted", "for", "clarity"]);
        let noun = self
            .words
            .iter()
            .position(|word| CODE.contains(&word.as_str()));
        let Some(noun) = noun else {
            return omitted;
        };
        let begins = matches!(
            self.words.iter().find(|word| !matches!(word.as_str(), "the" | "all" | "your")),
            Some(word) if matches!(
                word.as_str(),
                "existing" | "rest" | "remaining" | "remainder" | "other" | "previous" | "original"
            ) || orders
        );
        let state = self.words[noun..]
            .iter()
            .any(|word| STATES.contains(&word.as_str()));
        let whole_rest = self.any(&["rest", "remainder"])
            && noun + 1 == self.words.len()
            && !matches!(
                self.words[noun].as_str(),
                "imports" | "functions" | "methods"
            );
        omitted || begins && (state || whole_rest || self.trails)
    }

    /// Whether the words after the dots start with the code that is missing, as in `... rest of the
    /// code for the form`.
    fn names_rest(&self) -> bool {
        let mut words = self
            .words
            .iter()
            .map(String::as_str)
            .filter(|word| !matches!(*word, "the" | "your" | "this" | "of"));
        let first = words.next().unwrap_or_default();
        let second = words.next().unwrap_or_default();
        first == "rest" && CODE.contains(&second)
    }

    fn ends_with(&self, words: &[&str]) -> bool {
        self.words.len() >= words.len()
            && self.words[self.words.len() - words.len()..]
                .iter()
                .zip(words)
                .all(|(a, b)| a == b)
    }

    /// Whether the comment stands where code could, rather than in a longer text. `latest` is the
    /// elision before this one.
    fn fits(
        &self,
        code: &str,
        start: usize,
        latest: Option<usize>,
        comment_at: &impl Fn(usize) -> Option<Range<usize>>,
    ) -> bool {
        let line = line_at(code, start);
        let before = code[line.start..start].trim_end();
        if !before.is_empty() {
            return self.leads && before.ends_with(['{', '(', '[', '>', ',', ';', ':'])
                || before.ends_with('{');
        }
        let Some(end) = line.start.checked_sub(1) else {
            return true;
        };
        let above = line_at(code, end);
        let content = code[above.clone()].trim_start();
        let at = above.end - content.len();
        if content.trim().is_empty() || latest == Some(at) || comment_at(at).is_none() {
            return true;
        }
        // The comment continues the one above it.
        self.leads && self.trails && !self.indented
    }
}

const DECORATION: fn(char) -> bool = |c| {
    c.is_whitespace()
        || matches!(
            c,
            '-' | '='
                | '*'
                | '~'
                | '#'
                | '<'
                | '>'
                | '['
                | ']'
                | '('
                | ')'
                | '{'
                | '}'
                | '/'
                | '|'
                | '_'
                | '+'
        )
};

/// Strips dots and decoration from one side of `text`, and tells whether it had dots.
fn strip<'t>(
    mut text: &'t str,
    dots: impl Fn(&'t str) -> Option<&'t str>,
    decoration: impl Fn(&'t str) -> Option<&'t str>,
) -> (&'t str, bool) {
    let mut dotted = false;
    loop {
        if let Some(rest) = dots(text) {
            dotted = true;
            text = rest;
        } else if let Some(rest) = decoration(text) {
            text = rest;
        } else {
            return (text, dotted);
        }
    }
}

fn is_known(word: &str) -> bool {
    [ABSENCES, CODE, PARTS, STATES, LINKS, ORDERS]
        .iter()
        .any(|list| list.contains(&word))
        || word.bytes().all(|b| b.is_ascii_digit())
}
