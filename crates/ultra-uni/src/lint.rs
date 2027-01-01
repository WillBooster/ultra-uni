use std::collections::HashMap;
use std::{cell::OnceCell, ops::Range};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tree_sitter::{Node, Tree};

use crate::brackets::{self, Finding, Located, Parsed, Problem, Search};
use crate::format::{merge, protected_ranges, trailing_whitespace};
use crate::js;
use crate::mistakes::{self, Mistake};
use crate::syntax;
use crate::tree::walk;

#[derive(Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Diagnostic {
    pub rule: &'static str,
    pub severity: Severity,
    pub message: String,
    pub start: Position,
    pub end: Position,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fix: Option<Safety>,
}

impl Diagnostic {
    fn new(rule: &'static str, message: String, start: Position, end: Position) -> Self {
        // Broken code cannot run; the other rules judge code that can.
        let severity = if rule == "syntax-error" {
            Severity::Error
        } else {
            Severity::Warning
        };
        Self {
            rule,
            severity,
            message,
            start,
            end,
            fix: None,
        }
    }
}

#[derive(Serialize, PartialEq, Eq, Clone, Copy)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Error,
    Warning,
}

#[derive(Deserialize, Serialize, PartialEq, Eq, Clone, Copy)]
#[serde(rename_all = "lowercase")]
pub enum Safety {
    Safe,
    Unsafe,
}

#[derive(Deserialize, Clone, Copy, PartialEq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Level {
    Off,
    Warning,
    Error,
}

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Equality {
    #[default]
    Always,
    Smart,
}

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum NullComparison {
    #[default]
    Always,
    Ignore,
    Never,
}

struct Setting {
    level: Level,
    equality: Option<(Equality, NullComparison)>,
}

fn deserialize_rules<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<HashMap<String, Setting>, D::Error> {
    HashMap::<String, Value>::deserialize(deserializer)?
        .into_iter()
        .map(|(name, value)| {
            let setting = parse_setting(&name, &value)
                .map_err(|error| serde::de::Error::custom(format!("Rule {name}: {error}")))?;
            Ok((name, setting))
        })
        .collect()
}

fn parse_setting(name: &str, value: &Value) -> Result<Setting, String> {
    let Value::Array(items) = value else {
        return Ok(Setting {
            level: keyword(value)?,
            equality: None,
        });
    };
    if name != "eqeqeq" {
        return Err("does not accept options".into());
    }
    let Some((level, options)) = items.split_first() else {
        return Err("expected a severity".into());
    };
    let mode = options
        .first()
        .map(keyword)
        .transpose()?
        .unwrap_or_default();
    let null = match options {
        [] | [_] => NullComparison::Always,
        [_, Value::Object(map)] if map.is_empty() => NullComparison::Always,
        [_, Value::Object(map)] if map.len() == 1 && map.contains_key("null") => {
            if matches!(mode, Equality::Smart) {
                return Err("the null option requires always mode".into());
            }
            keyword(&map["null"])?
        }
        _ => return Err("expected only a null policy object after the mode".into()),
    };
    Ok(Setting {
        level: keyword(level)?,
        equality: Some((mode, null)),
    })
}

fn keyword<'a, T: Deserialize<'a>>(value: &'a Value) -> Result<T, String> {
    if !value.is_string() {
        return Err(format!("expected a string, got {value}"));
    }
    T::deserialize(value).map_err(|error| error.to_string())
}

/// The options of `lint` and `fix`.
#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct Options {
    #[serde(default, rename = "sourceType")]
    pub source_type: js::SourceType,
    #[serde(default, deserialize_with = "deserialize_rules")]
    rules: HashMap<String, Setting>,
    /// Whether `fix` also applies the fixes that may change what the program does.
    #[serde(default, rename = "unsafe")]
    pub(crate) allows_unsafe: bool,
}

/// The rules that do not come from the JavaScript linter.
const COMMON_RULES: &[&str] = &[
    "bare-except",
    "bidirectional-unicode",
    "constant-assertion",
    "duplicate-attribute",
    "duplicate-case",
    "duplicate-key",
    "elided-code",
    "empty-conditional",
    "invisible-tag-characters",
    "no-empty",
    "no-focused-tests",
    "swallowed-error",
    "syntax-error",
    "trailing-whitespace",
    "unreachable-code",
];

impl Options {
    pub fn validate(&self) -> Result<(), String> {
        let known = |name: &str| known_rules().any(|rule| rule == name);
        match self.rules.keys().find(|name| !known(name)) {
            Some(name) => Err(format!("Unknown rule: {name}")),
            None => Ok(()),
        }
    }

    pub(crate) fn equality(&self) -> Option<(Equality, NullComparison)> {
        self.rules
            .get("eqeqeq")
            .and_then(|setting| setting.equality)
    }

    pub(crate) fn is_enabled(&self, rule: &str) -> bool {
        self.rules.get(rule).map(|setting| setting.level) != Some(Level::Off)
    }

    pub(crate) fn requested_rules(&self) -> impl Iterator<Item = &str> {
        self.rules
            .iter()
            .filter_map(|(rule, setting)| (setting.level != Level::Off).then_some(rule.as_str()))
    }

    /// Drops the diagnostics of disabled rules and sets the severity of the others.
    pub fn apply(&self, diagnostics: &mut Vec<Diagnostic>) {
        diagnostics.retain_mut(|diagnostic| {
            match self.rules.get(diagnostic.rule).map(|setting| setting.level) {
                Some(Level::Off) => return false,
                Some(Level::Warning) => diagnostic.severity = Severity::Warning,
                Some(Level::Error) => diagnostic.severity = Severity::Error,
                None => {}
            }
            true
        });
    }
}

fn known_rules() -> impl Iterator<Item = &'static str> {
    COMMON_RULES
        .iter()
        .chain(js::RULES)
        .chain(js::OPTIONAL_RULES)
        .copied()
}

/// 1-based line and column, with columns counted in UTF-16 code units like JavaScript strings.
#[derive(Serialize, PartialEq, Eq, PartialOrd, Ord, Clone, Copy)]
pub struct Position {
    pub line: u32,
    pub column: u32,
}

pub struct View<'a> {
    pub source: &'a str,
    pub code: &'a str,
    pub hidden: &'a [Range<usize>],
    /// The tree of `corrected` if there is one.
    pub tree: Option<Tree>,
    pub corrected: Option<Located<'a>>,
}

pub fn lint(
    language: &str,
    source: &str,
    code: &str,
    hidden: &[Range<usize>],
    tree: Option<Tree>,
    options: &Options,
) -> Vec<Diagnostic> {
    let view = View {
        source,
        code,
        hidden,
        tree,
        corrected: None,
    };
    lint_configuration(language, view, options, &mut Search::default())
}

/// Checks one of the configurations that share `brackets`.
pub fn lint_configuration(
    language: &str,
    view: View,
    options: &Options,
    brackets: &mut Search,
) -> Vec<Diagnostic> {
    check(language, view, options, None, brackets).0
}

pub(crate) fn project_file<'a>(
    language: &str,
    source: &'a str,
    tree: Tree,
    options: &Options,
) -> (Vec<Diagnostic>, Option<js::Bindings<'a>>) {
    let view = View {
        source,
        code: source,
        hidden: &[],
        tree: Some(tree),
        corrected: None,
    };
    let (mut findings, bindings) = check(language, view, options, None, &mut Search::default());
    options.apply(&mut findings);
    (findings, bindings)
}

// code-gauge-allow functionNcss -- one pass shares the positions and suppressions between rules
// code-gauge-allow functionCognitiveComplexity -- one pass shares the positions and suppressions between rules
fn check<'a>(
    language: &str,
    view: View<'a>,
    options: &Options,
    mut fixes: Option<&mut Vec<js::Fix>>,
    brackets: &mut Search,
) -> (Vec<Diagnostic>, Option<js::Bindings<'a>>) {
    let View {
        source,
        code,
        hidden,
        tree,
        corrected,
    } = view;
    let lines = OnceCell::new();
    // Masking replaces each hidden byte, so UTF-16 columns must be counted in the original.
    let position = |byte| lines.get_or_init(|| LineIndex::new(source)).position(byte);
    let mut diagnostics = Vec::new();
    let trees = tree.as_ref().map(|tree| (tree, corrected.as_ref()));
    let protected = whitespace_protection(language, code, trees, hidden, options);
    let suppressions = tree
        .as_ref()
        .filter(|_| js::supports(language))
        .map(|tree| js::suppressions(code, tree.root_node()));
    let is_suppressed = |rule: &str, start: usize| {
        suppressions
            .as_ref()
            .is_some_and(|disables| disables(rule, start))
    };
    let mistakes = match &corrected {
        Some(located) => corrected_mistakes(language, source, tree.as_ref(), located),
        None => mistakes::check(language, source, code, tree.as_ref()),
    };
    let mut bindings = None;
    if let Some(tree) = tree {
        let is_valid = !has_syntax_errors(&tree);
        let valid_js = js::supports(language) && is_valid;
        let mut add = |range: Range<usize>, rule: &'static str, message: &'static str| {
            if !options.is_enabled(rule) || is_suppressed(rule, range.start) {
                return;
            }
            diagnostics.push(Diagnostic::new(
                rule,
                message.to_owned(),
                position(range.start),
                position(range.end),
            ));
        };
        let mut report = |node: Node, rule, message| add(node.byte_range(), rule, message);
        if valid_js {
            let (findings, checked) = js::check(language, code, tree, options, Some(&mut report));
            bindings = Some(checked);
            let findings = findings
                .into_iter()
                .filter(|finding| !is_suppressed(finding.rule, finding.range.start));
            diagnostics.extend(
                findings.map(|finding| diagnostic(finding, &position, fixes.as_deref_mut())),
            );
        } else {
            let problems = if is_valid && corrected.is_none() || !brackets::supports(language) {
                crate::rules::check(language, code, tree.root_node(), report);
                tree_problems(language, code, tree.root_node())
            } else {
                let (problems, findings) = check_broken(language, code, tree, corrected, brackets);
                for (range, rule, message) in findings {
                    add(range, rule, message);
                }
                problems
            };
            diagnostics.extend(problems.into_iter().map(|(range, message)| {
                let (start, end) = (position(range.start), position(range.end));
                Diagnostic::new("syntax-error", message, start, end)
            }));
        }
    }
    diagnostics.extend(
        mistakes
            .into_iter()
            .filter(|mistake| {
                options.is_enabled(mistake.rule)
                    && !is_suppressed(mistake.rule, mistake.range.start)
            })
            .map(|mistake| mistake_diagnostic(mistake, &position)),
    );
    if let Some(ranges) = protected {
        append_whitespace(
            &mut diagnostics,
            source.len(),
            code,
            trailing_whitespace(code, &ranges),
            position,
            is_suppressed,
        );
    }
    diagnostics.sort_by_key(|diagnostic| diagnostic.start);
    (diagnostics, bindings)
}

/// The mistakes in the original code of `located`, whose text `tree` is about.
fn corrected_mistakes(
    language: &str,
    source: &str,
    tree: Option<&Tree>,
    located: &Located,
) -> Vec<Mistake> {
    let mut mistakes = mistakes::check(language, &located.correct(source), &located.text, tree);
    for mistake in &mut mistakes {
        mistake.range = located.original(&mistake.range);
    }
    mistakes
}

fn diagnostic(
    finding: js::Finding,
    position: &impl Fn(usize) -> Position,
    fixes: Option<&mut Vec<js::Fix>>,
) -> Diagnostic {
    let mut diagnostic = Diagnostic::new(
        finding.rule,
        finding.message,
        position(finding.range.start),
        position(finding.range.end),
    );
    if let Some(fix) = finding.fix {
        diagnostic.fix = Some(if fix.safe {
            Safety::Safe
        } else {
            Safety::Unsafe
        });
        if let Some(fixes) = fixes {
            fixes.push(fix);
        }
    }
    diagnostic
}

fn mistake_diagnostic(mistake: Mistake, position: &impl Fn(usize) -> Position) -> Diagnostic {
    let Mistake {
        rule,
        range,
        message,
    } = mistake;
    Diagnostic::new(rule, message, position(range.start), position(range.end))
}

pub fn custom_mistakes(language: &str, tree: &syntax::SyntaxTree) -> Vec<Diagnostic> {
    let lines = OnceCell::new();
    let position = |byte| {
        lines
            .get_or_init(|| LineIndex::new(tree.source))
            .position(byte)
    };
    mistakes::check_custom(language, tree)
        .into_iter()
        .map(|mistake| mistake_diagnostic(mistake, &position))
        .collect()
}

pub fn custom_whitespace(
    language: &str,
    tree: &syntax::SyntaxTree,
    options: &Options,
) -> Vec<Diagnostic> {
    if !options.is_enabled("trailing-whitespace") {
        return Vec::new();
    }
    let mut literals = tree
        .nodes()
        .filter(|node| match language {
            "graphql" => node.kind() == "string",
            "markdown" => syntax::markdown::is_protected(node.kind()),
            "yaml" => syntax::yaml::is_literal(node.kind()),
            _ => false,
        })
        .peekable();
    let ranges = trailing_whitespace(tree.source, &[]).filter_map(|mut range| {
        while let Some(node) = literals.peek().filter(|node| node.start() <= range.start) {
            if node.end() >= range.end {
                return None;
            }
            range.start = range.start.max(node.end());
            literals.next();
        }
        Some(range)
    });
    let lines = OnceCell::new();
    let position = |byte| {
        lines
            .get_or_init(|| LineIndex::new(tree.source))
            .position(byte)
    };
    let mut diagnostics = Vec::new();
    append_whitespace(
        &mut diagnostics,
        tree.source.len(),
        tree.source,
        ranges,
        position,
        |_, _| false,
    );
    diagnostics
}

fn append_whitespace(
    diagnostics: &mut Vec<Diagnostic>,
    source_len: usize,
    code: &str,
    ranges: impl Iterator<Item = Range<usize>>,
    position: impl Fn(usize) -> Position,
    is_suppressed: impl Fn(&str, usize) -> bool,
) {
    for mut range in ranges {
        if range.end == code.len() && range.end < source_len {
            continue;
        }
        // `format` converts CRLF, but a CRLF line ending alone is not trailing whitespace.
        if code[range.clone()].ends_with('\r') {
            range.end -= 1;
        }
        if range.is_empty() || is_suppressed("trailing-whitespace", range.start) {
            continue;
        }
        diagnostics.push(Diagnostic::new(
            "trailing-whitespace",
            "Trailing whitespace".to_owned(),
            position(range.start),
            position(range.end),
        ));
    }
}

fn whitespace_protection(
    language: &str,
    code: &str,
    tree: Option<(&Tree, Option<&Located>)>,
    hidden: &[Range<usize>],
    options: &Options,
) -> Option<Vec<Range<usize>>> {
    if !options.is_enabled("trailing-whitespace") {
        return None;
    }
    // Literal protection can only remove or shorten a range outside the mask.
    if tree.is_some() && !trailing_whitespace(code, hidden).any(|range| &code[range] != "\r") {
        return None;
    }
    let Some((tree, Some(corrected))) = tree else {
        let tree = tree.map(|(tree, _)| tree);
        return Some(protected_ranges(language, code, tree, hidden));
    };
    let literals = protected_ranges(language, &corrected.text, Some(tree), &[]);
    let literals = literals.iter().map(|range| corrected.original(range));
    Some(merge(literals.chain(hidden.iter().cloned()).collect()))
}

/// Rounds of fixes, since one fix can overlap or enable another.
const MAX_ROUNDS: usize = 10;

/// The most fixes to try one by one when they do not parse together.
const MAX_PARSES: usize = 50;

/// Applies the fixes of the enabled rules. Code with syntax errors stays as it is, and so does any
/// part whose fix would cause one.
pub fn fix(
    source: &str,
    language: &str,
    options: &Options,
    parse: impl Fn(&str) -> Option<Tree>,
) -> String {
    fix_rounds(source, language, options, parse, false).0
}

pub fn fix_rounds(
    source: &str,
    language: &str,
    options: &Options,
    parse: impl Fn(&str) -> Option<Tree>,
    report: bool,
) -> (String, Option<Vec<Diagnostic>>) {
    let mut text = source.to_owned();
    if !js::supports(language) {
        return (text, None);
    }
    let checked = |text: &str| parse(text).filter(|tree| !has_syntax_errors(tree));
    let Some(mut tree) = checked(&text) else {
        return (text, None);
    };
    for _ in 0..MAX_ROUNDS {
        let mut fixes = Vec::new();
        let diagnostics = if report {
            let view = View {
                source: &text,
                code: &text,
                hidden: &[],
                tree: Some(tree),
                corrected: None,
            };
            let brackets = &mut Search::default();
            Some(check(language, view, options, Some(&mut fixes), brackets).0)
        } else {
            let is_suppressed = js::suppressions(&text, tree.root_node());
            fixes.extend(
                js::check(language, &text, tree, options, None)
                    .0
                    .into_iter()
                    .filter(|finding| !is_suppressed(finding.rule, finding.range.start))
                    .filter_map(|finding| finding.fix),
            );
            None
        };
        fixes.retain(|fix| fix.safe || options.allows_unsafe);
        match apply_fixes(&text, &fixes, &checked) {
            Some((fixed, parsed)) if fixed != text => {
                text = fixed;
                tree = parsed;
            }
            _ => return (text, diagnostics),
        }
    }
    (text, None)
}

fn apply_fixes(
    text: &str,
    fixes: &[js::Fix],
    checked: &dyn Fn(&str) -> Option<Tree>,
) -> Option<(String, Tree)> {
    let validate = |fixed: String| checked(&fixed).map(|tree| (fixed, tree));
    let combined = js::apply(text, fixes)?;
    validate(combined).or_else(|| {
        if fixes.len() > MAX_PARSES {
            return None;
        }
        let sound = fixes
            .iter()
            .filter(|fix| js::apply(text, [*fix]).is_some_and(|fixed| checked(&fixed).is_some()));
        js::apply(text, sound).and_then(validate)
    })
}

/// `syntax-error` diagnostics for `errors`, each a range of `source` and its message. A range's
/// line terminator is not part of the diagnostic.
pub fn syntax_errors(
    source: &str,
    errors: impl IntoIterator<Item = (Range<usize>, String)>,
) -> Vec<Diagnostic> {
    let lines = OnceCell::new();
    errors
        .into_iter()
        .map(|(range, message)| {
            let lines = lines.get_or_init(|| LineIndex::new(source));
            let content = source[range.clone()].trim_end_matches(['\n', '\r']).len();
            Diagnostic::new(
                "syntax-error",
                message,
                lines.position(range.start),
                lines.position(range.start + content),
            )
        })
        .collect()
}

/// Diagnostics of several configurations of one file in position order, each reported once.
pub fn sorted(mut diagnostics: Vec<Diagnostic>) -> Vec<Diagnostic> {
    diagnostics.sort_by(|a, b| {
        (a.start, a.end, a.rule, &a.message).cmp(&(b.start, b.end, b.rule, &b.message))
    });
    diagnostics.dedup();
    diagnostics
}

/// Checks for visible grammar errors. `Node::has_error` also counts invisible
/// MISSING tokens, such as an implicit end tag after an unclosed HTML `<pre>`.
/// HTML checks for missing required end tags separately.
pub fn has_syntax_errors(tree: &Tree) -> bool {
    let mut found = false;
    walk(tree.root_node(), |node, _| {
        if found || !node.has_error() {
            return false;
        }
        if node.is_error() || node.is_missing() {
            found = true;
            return false;
        }
        true
    });
    found
}

/// Byte ranges of visible grammar errors, excluding the separate HTML end-tag check.
pub fn syntax_error_ranges(tree: &Tree) -> Vec<Range<usize>> {
    let mut ranges = Vec::new();
    walk_syntax_errors(tree.root_node(), |node| ranges.push(node.byte_range()));
    ranges
}

/// The syntax errors of `tree`, which `parse` read from its source.
pub fn custom_problems(
    language: &str,
    tree: syntax::SyntaxTree,
    parse: impl for<'t> Fn(&'t str) -> Option<syntax::SyntaxTree<'t>>,
) -> Vec<Problem> {
    let source = tree.source;
    if tree.is_formattable() || !brackets::supports(language) {
        let errors = tree.errors.into_iter();
        return errors.map(|error| (error.range, error.message)).collect();
    }
    let parsed = Parsed::from_syntax_tree(tree);
    brackets::locate(source, parsed, |text| {
        parse(text).map(Parsed::from_syntax_tree)
    })
    .problems()
}

fn tree_problems(language: &str, code: &str, root: Node) -> Vec<Problem> {
    let problems = grammar_problems(code, root);
    if problems.is_empty() && language == "html" {
        return missing_end_tags(code, root);
    }
    problems
}

/// The syntax errors of `tree`, which is that of `corrected` if there is one, and the findings of
/// the other rules. A misplaced bracket must not cause any of the latter, so they come from the code
/// with that bracket corrected.
fn check_broken(
    language: &str,
    code: &str,
    tree: Tree,
    mut corrected: Option<Located>,
    brackets: &mut Search,
) -> (Vec<Problem>, Vec<Finding>) {
    let parse = |text: &str| {
        let tree = crate::parse::parse(language, text).ok()?.1?;
        let needs_outline = |problems: &[Problem]| !problems.is_empty();
        Some(Parsed::from_tree_sitter(
            language,
            text,
            tree,
            needs_outline,
        ))
    };
    let text = corrected.as_ref().map_or(code, |it| &it.text);
    let needs_outline = |problems: &[Problem]| !brackets.knows(corrected.as_ref(), problems);
    let mut parsed = Parsed::from_tree_sitter(language, text, tree, needs_outline);
    // A bracket that another configuration lacks can be right in this one.
    if corrected.is_some()
        && !brackets.knows(corrected.as_ref(), &parsed.problems)
        && brackets.spend(code.len())
        && let Some(original) = parse(code)
        && original.problems.len() <= parsed.problems.len()
    {
        parsed = original;
        corrected = None;
    }
    let located = brackets.locate(code, corrected, parsed, parse);
    let findings = located.findings();
    (located.problems(), findings)
}

/// The visible grammar errors, excluding the separate HTML end-tag check.
pub(crate) fn grammar_problems(code: &str, root: Node) -> Vec<Problem> {
    let mut problems = Vec::new();
    walk_syntax_errors(root, |node| {
        let message = if node.is_error() {
            syntax::unexpected(code, node.byte_range())
        } else {
            format!("Missing {}", node.kind())
        };
        problems.push((node.byte_range(), message));
    });
    problems
}

fn missing_end_tags(code: &str, root: Node) -> Vec<Problem> {
    crate::parse::html::missing_end_tags(code, root)
        .into_iter()
        .map(|(tag, close)| {
            let range = close.byte_range();
            let message = format!("Missing </{tag}> before {}", &code[range.clone()]);
            (range, message)
        })
        .collect()
}

fn walk_syntax_errors(root: Node, mut report: impl FnMut(Node)) {
    walk(root, |node, depth| {
        if !node.has_error() {
            return false;
        }
        // A grammar can wrap a file it cannot reduce in an ERROR root, whose nested errors still
        // locate the problems.
        if depth == 0 && node.is_error() && node.children(&mut node.walk()).any(|c| c.has_error()) {
            return true;
        }
        if !node.is_error() && !node.is_missing() {
            return true;
        }
        report(node);
        false
    });
}

pub struct LineIndex<'a> {
    source: &'a str,
    checkpoints: Vec<(usize, Position)>,
}

impl<'a> LineIndex<'a> {
    pub fn new(source: &'a str) -> Self {
        const STRIDE: usize = 256;
        let mut checkpoints = Vec::with_capacity(source.len() / STRIDE + 1);
        let mut position = Position { line: 1, column: 1 };
        checkpoints.push((0, position));
        let mut checkpoint = 0;
        for (start, ch) in source.char_indices() {
            let end = start + ch.len_utf8();
            position.advance(ch);
            if end - checkpoint >= STRIDE {
                checkpoints.push((end, position));
                checkpoint = end;
            }
        }
        Self {
            source,
            checkpoints,
        }
    }

    pub fn position(&self, byte: usize) -> Position {
        let index = self
            .checkpoints
            .partition_point(|&(start, _)| start <= byte)
            - 1;
        let (start, mut position) = self.checkpoints[index];
        for ch in self.source[start..byte].chars() {
            position.advance(ch);
        }
        position
    }
}

impl Position {
    pub(crate) fn in_source_order(source: &str) -> impl FnMut(usize) -> Self {
        let mut position = Self { line: 1, column: 1 };
        let mut previous = 0;
        move |byte| {
            for ch in source[previous..byte].chars() {
                position.advance(ch);
            }
            previous = byte;
            position
        }
    }

    fn advance(&mut self, ch: char) {
        if ch == '\n' {
            self.line += 1;
            self.column = 1;
        } else {
            self.column += ch.len_utf16() as u32;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_the_next_round_on_the_tree_that_validated_the_fix() {
        let parses = std::cell::Cell::new(0);
        let output = fix(
            "if (!!ready) start();",
            "javascript",
            &Options::default(),
            |text| {
                parses.set(parses.get() + 1);
                crate::parse::parse("javascript", text).unwrap().1
            },
        );
        assert_eq!(output, "if (ready) start();");
        assert_eq!(parses.get(), 2);
    }

    #[test]
    fn declares_every_rule_in_the_type_definitions() {
        let declared: Vec<&str> = include_str!("lib.rs")
            .lines()
            .skip_while(|line| !line.contains("type Rule"))
            .skip(1)
            .map_while(|line| {
                line.trim_end_matches(';')
                    .strip_prefix("  | '")?
                    .strip_suffix('\'')
            })
            .collect();
        let rules: Vec<&str> = known_rules().collect();
        assert_eq!(declared, rules);
    }
}
