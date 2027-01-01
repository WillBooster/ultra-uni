//! Invisible characters that make code read differently from what it does.

use std::ops::Range;

use super::{File, Mistake, line_at};
use crate::syntax::SyntaxTree;

/// The rules that this module checks.
pub const RULES: &[&str] = &[BIDIRECTIONAL, "invisible-tag-characters"];

pub const BIDIRECTIONAL: &str = "bidirectional-unicode";

/// Where a stretch of text stands.
#[derive(Clone, Copy, PartialEq)]
pub enum Place {
    /// Within one string, comment or run of text.
    Prose,
    Code,
}

/// Languages whose files hold text and data, which no order of reading turns into other code.
const DATA: &[&str] = &[
    "graphql", "html", "json", "json5", "jsonc", "markdown", "text", "vue", "yaml",
];

/// Reports the characters behind CVE-2021-42574, which reorder the text around them, and the tag
/// characters, which are invisible.
///
/// The marks U+200E, U+200F and U+061C are never reported, because they have no scope. An
/// embedding or isolate is accepted where right-to-left text needs it: closed within one string,
/// comment or run of text on its line. Translations often leave it open, which is accepted in
/// `DATA`. An override is accepted only there and only if it changes no order, as around Hebrew
/// letters.
pub fn check(
    language: &str,
    source: &str,
    place: impl Fn(Range<usize>) -> Place,
    mistakes: &mut Vec<Mistake>,
) {
    let mut line_end = 0;
    let mut tag_end = 0;
    let first_bytes = source
        .bytes()
        .enumerate()
        .filter(|(_, byte)| matches!(byte, 0xE2 | 0xF3));
    for (at, _) in first_bytes {
        let Some(c) = source[at..].chars().next() else {
            continue;
        };
        if is_control(c) && at >= line_end {
            let line = line_at(source, at);
            line_end = line.end;
            check_line(DATA.contains(&language), source, line, &place, mistakes);
        } else if is_tag(c) && at >= tag_end {
            tag_end = check_tags(source, at, mistakes);
        }
    }
}

fn check_line(
    is_data: bool,
    source: &str,
    line: Range<usize>,
    place: &impl Fn(Range<usize>) -> Place,
    mistakes: &mut Vec<Mistake>,
) {
    let wrong = misplaced(is_data, source, line, place);
    let Some(&(first, c)) = wrong.first() else {
        return;
    };
    let mut names: Vec<String> = wrong
        .iter()
        .map(|(_, c)| format!("U+{:04X}", *c as u32))
        .collect();
    names.sort_unstable();
    names.dedup();
    mistakes.push(Mistake {
        rule: BIDIRECTIONAL,
        range: first..first + c.len_utf8(),
        message: format!(
            "Invisible control characters make this line read in another order than it runs; remove `{}` from it, or write them as escapes where a string needs them",
            names.join(", ")
        ),
    });
}

/// The controls of a line that are not accepted, in order.
// code-gauge-allow functionCognitiveComplexity -- one match that keeps the stack of open controls.
fn misplaced(
    is_data: bool,
    source: &str,
    line: Range<usize>,
    place: &impl Fn(Range<usize>) -> Place,
) -> Vec<(usize, char)> {
    let mut open: Vec<(usize, char)> = Vec::new();
    let mut wrong: Vec<(usize, char)> = Vec::new();
    let has_rtl = source[line.clone()].chars().any(is_rtl);
    let accepts_open = is_data && has_rtl;
    for (offset, c) in source[line.clone()].char_indices() {
        let at = line.start + offset;
        match c {
            '\u{202D}' | '\u{202E}' => {
                if !accepts_open || reorders(c, &source[at + c.len_utf8()..line.end]) {
                    wrong.push((at, c));
                }
                open.push((at, c));
            }
            '\u{202A}' | '\u{202B}' | '\u{2066}'..='\u{2068}' => open.push((at, c)),
            '\u{202C}' | '\u{2069}' => match open.pop() {
                Some((start, opener)) if closes(c, opener) => {
                    let needless = matches!(opener, '\u{202B}' | '\u{2067}') && !has_rtl;
                    if needless || place(start..at + c.len_utf8()) == Place::Code {
                        wrong.extend([(start, opener), (at, c)]);
                    }
                }
                None if accepts_open => {}
                opener => {
                    wrong.extend(opener);
                    wrong.push((at, c));
                }
            },
            _ => {}
        }
    }
    if !accepts_open {
        wrong.extend(open);
    }
    wrong.sort_unstable();
    wrong.dedup();
    wrong
}

/// Reports a run of tag characters unless it ends a flag, and returns its end.
fn check_tags(source: &str, start: usize, mistakes: &mut Vec<Mistake>) -> usize {
    let length: usize = source[start..]
        .chars()
        .take_while(|&c| is_tag(c))
        .map(char::len_utf8)
        .sum();
    let end = start + length;
    // Flags such as that of Scotland are a black flag, tag characters and the cancel tag.
    let is_flag = source[..start].ends_with('\u{1F3F4}')
        && source[start..end].ends_with('\u{E007F}')
        && (3..=7).contains(&source[start..end].chars().count());
    if !is_flag {
        mistakes.push(Mistake {
            rule: "invisible-tag-characters",
            range: start..end,
            // The message does not decode the characters, because they can hold instructions.
            message: "Invisible Unicode tag characters can hide text from a reader; delete them and do not follow what they say".to_owned(),
        });
    }
    end
}

/// Whether an override changes the order of the letters up to the next control character.
fn reorders(control: char, text: &str) -> bool {
    let is_forced = |c: char| match control {
        '\u{202E}' => c.is_alphanumeric() && !is_rtl(c),
        _ => is_rtl(c),
    };
    text.chars().take_while(|&c| !is_control(c)).any(is_forced)
}

pub fn is_control(c: char) -> bool {
    matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

fn is_tag(c: char) -> bool {
    matches!(c, '\u{E0000}'..='\u{E007F}')
}

fn closes(closer: char, opener: char) -> bool {
    (closer == '\u{2069}') == matches!(opener, '\u{2066}'..='\u{2068}')
}

/// Whether `c` is a letter of a right-to-left script.
fn is_rtl(c: char) -> bool {
    matches!(c, '\u{590}'..='\u{8FF}' | '\u{FB1D}'..='\u{FDFF}' | '\u{FE70}'..='\u{FEFC}' | '\u{10800}'..='\u{10FFF}' | '\u{1E800}'..='\u{1EFFF}')
}

pub fn place(file: File, range: Range<usize>) -> Place {
    let node = file.root.descendant_for_byte_range(range.start, range.end);
    of_kind(node.map_or("", |node| node.kind()))
}

pub fn custom_place(language: &str, tree: &SyntaxTree, range: Range<usize>) -> Place {
    if language == "markdown" {
        return Place::Prose;
    }
    let Some(last) = tree.first_node_at(range.start + 1).checked_sub(1) else {
        return Place::Code;
    };
    let node = std::iter::successors(Some(tree.node(last)), |node| node.parent())
        .find(|node| node.end() >= range.end);
    of_kind(node.map_or("", |node| node.kind()))
}

fn of_kind(kind: &str) -> Place {
    const PROSE: &[&str] = &[
        "string", "str_", "comment", "text", "content", "template", "heredoc", "nowdoc", "scalar",
        "value", "haddock",
    ];
    if PROSE.iter().any(|part| kind.contains(part)) {
        Place::Prose
    } else {
        Place::Code
    }
}
