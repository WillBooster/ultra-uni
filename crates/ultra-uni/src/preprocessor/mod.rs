// Ported from code-gauge (https://github.com/WillBooster/code-gauge) at e8e30d1
// (native/src/preprocessor/mod.rs), licensed under Apache-2.0. Modified: a projection
// records which code each configuration keeps instead of building its text, the search reports a
// covering set of configurations, one work budget bounds all searches of a call, malformed conditional structure can be repaired instead of rejected, and
// `#error` stops ruling configurations out when only it leaves none feasible.

mod components;
mod condition;
mod covering;
mod dependencies;
mod lexical;
mod location;
mod macros;
mod names;
mod search;
mod spelling;
mod structure;
mod tokens;

use condition::Environment;
use lexical::{DirectiveLine, Source};
use macros::Definition;
use smtlite::{Bv, Model, Solution};
use std::cell::Cell;
use std::collections::BTreeMap;
use std::ops::Range;
use tree_sitter::Node;

enum Directive {
    If(Vec<String>),
    Elif(Vec<String>),
    Else,
    End,
    Define(Definition),
    Undef(String),
    Error,
    Line(Vec<String>),
}

struct Header {
    line: usize,
    next_line: usize,
    token_lines: Vec<usize>,
    token_spacing: Vec<bool>,
    raw_tokens: Option<Vec<String>>,
    range: Range<usize>,
    /// The start of the directive's first physical line, which `hidden` keeps with the directive.
    line_start: usize,
    directive: Directive,
}

#[derive(Clone, Copy)]
struct Component<'a> {
    owners: &'a [usize],
    index: usize,
    baseline: &'a [&'a Model],
    fixed: &'a [Option<bool>],
}

struct Arm {
    parent: bool,
    taken: bool,
}

/// The code one configuration compiles, as decisions about the directives of its file.
#[derive(Clone, PartialEq, Eq)]
pub struct Selection {
    /// Whether the code after each directive, up to the next one, is active.
    regions: Vec<bool>,
    /// Whether each directive line stays in the parsed text: only active `#define` and `#undef`.
    kept: Vec<bool>,
}

/// The conditional directives of a C, C++, or C# file.
pub struct Directives<'a> {
    source: Source<'a>,
    language: &'a str,
    headers: Vec<Header>,
    /// Malformed conditional structure that `Recovery::Repair` repaired.
    pub problems: Vec<Problem>,
    /// Directives that `Recovery::Repair` skipped, each with the start of its line.
    stray: Vec<(Range<usize>, usize)>,
    budget: Cell<usize>,
    errors_rule_out: Cell<bool>,
}

/// A directive that breaks the conditional structure, and what is wrong with it.
pub struct Problem {
    pub range: Range<usize>,
    pub message: String,
}

/// What `read` does with malformed conditional structure.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Recovery {
    Fail,
    /// Skips a stray `#elif`, `#else`, or `#endif`, and an `#elif` or `#else` after `#else`, and
    /// closes an unterminated group at the end of the file.
    Repair,
}

struct Repairs<'a> {
    recovery: Recovery,
    problems: &'a mut Vec<Problem>,
    stray: &'a mut Vec<(Range<usize>, usize)>,
}

impl Repairs<'_> {
    /// Fails, or records `directive` as a problem to skip.
    fn skip(&mut self, directive: &DirectiveLine, message: String) -> Result<(), String> {
        if self.recovery == Recovery::Fail {
            return Err(message);
        }
        self.problems.push(Problem {
            range: directive.range.clone(),
            message,
        });
        self.stray
            .push((directive.range.clone(), directive.line_start));
        Ok(())
    }
}

/// Reads the directives of `code`, or returns `None` when no conditional directive selects code.
/// `root` is the tree of `code` as written.
pub fn read<'a>(
    code: &'a str,
    language: &'a str,
    root: Node,
    recovery: Recovery,
) -> Result<Option<Directives<'a>>, String> {
    if !matches!(language, "c" | "cpp" | "csharp") || !has_directive_marker(code, language) {
        return Ok(None);
    }
    let source = Source::new(code, language, root);
    let mut problems = Vec::new();
    let mut stray = Vec::new();
    let mut repairs = Repairs {
        recovery,
        problems: &mut problems,
        stray: &mut stray,
    };
    let Some(headers) = headers(&source, language, &mut repairs)? else {
        return Ok(None);
    };
    Ok(Some(Directives {
        source,
        language,
        headers,
        problems,
        stray,
        budget: Cell::new(WORK_LIMIT),
        errors_rule_out: Cell::new(true),
    }))
}

fn has_directive_marker(code: &str, language: &str) -> bool {
    match language {
        "c" | "cpp" => code.contains('#') || code.contains("%:"),
        _ => code.contains('#'),
    }
}

/// Bounds the configuration search identically in every environment.
const WORK_LIMIT: usize = 256 * 1024 * 1024;
const NO_FEASIBLE_ERROR: &str = "No feasible preprocessor configuration";
const WORK_LIMIT_ERROR: &str = "Preprocessor configuration analysis exceeded its work limit before covering every feasible configuration";

impl Directives<'_> {
    /// Runs `analyze`, and runs it again with `#error` not ruling configurations out when only
    /// that leaves no configuration feasible.
    fn feasible<T>(&self, mut analyze: impl FnMut() -> Result<T, String>) -> Result<T, String> {
        match analyze() {
            Err(error)
                if error == NO_FEASIBLE_ERROR
                    && self.errors_rule_out.get()
                    && self
                        .headers
                        .iter()
                        .any(|header| matches!(header.directive, Directive::Error)) =>
            {
                self.errors_rule_out.set(false);
                analyze()
            }
            result => result,
        }
    }

    fn search(&self, live: Vec<bool>) -> Search<'_> {
        Search {
            code: self.source.code,
            language: self.language,
            headers: &self.headers,
            live,
            budget: &self.budget,
            errors_rule_out: self.errors_rule_out.get(),
        }
    }

    /// The ranges of `code` that `selection` hides from the parser: every conditional directive
    /// and the code of inactive arms.
    pub fn excluded(&self, selection: &Selection) -> Vec<Range<usize>> {
        let code = self.source.code;
        let mut ranges: Vec<_> = self.stray.iter().map(|(range, _)| range.clone()).collect();
        for (i, header) in self.headers.iter().enumerate() {
            if !selection.kept[i] {
                ranges.push(header.range.clone());
            }
            let next = self
                .headers
                .get(i + 1)
                .map_or(code.len(), |h| h.range.start);
            if !selection.regions[i] {
                ranges.push(header.range.end..next);
            }
        }
        ranges.sort_by_key(|range| range.start);
        join(ranges)
    }

    /// The text that formatting under `selection` must keep byte for byte: whole directive lines
    /// except kept definitions, with their indentation and line terminators, and inactive arms.
    pub fn hidden(&self, selection: &Selection) -> Vec<Range<usize>> {
        let mut ranges = self.excluded(selection);
        for (header, &kept) in self.headers.iter().zip(&selection.kept) {
            if !kept {
                ranges.push(header.whole_lines());
            }
        }
        ranges.extend(self.stray.iter().map(|(range, start)| *start..range.end));
        crate::format::merge(ranges)
    }

    /// The text outside every directive line, in document order.
    pub fn outside_directive_lines(&self) -> Vec<Range<usize>> {
        let mut lines: Vec<_> = (self.headers.iter().map(Header::whole_lines))
            .chain(self.stray.iter().map(|(range, start)| *start..range.end))
            .collect();
        lines.sort_by_key(|line| line.start);
        let mut outside = Vec::new();
        let mut start = 0;
        for line in lines {
            if start < line.start {
                outside.push(start..line.start);
            }
            start = start.max(line.end);
        }
        if start < self.source.code.len() {
            outside.push(start..self.source.code.len());
        }
        outside
    }

    /// Whether `other`, read from a reformatted copy of this file, has the same directives, so
    /// that a selection of this file applies to it.
    pub fn matches(&self, other: &Directives) -> bool {
        let text = |directives: &Directives, header: &Header| {
            macros::tokens(&directives.source.code[header.range.clone()])
        };
        self.headers.len() == other.headers.len()
            && self
                .headers
                .iter()
                .zip(&other.headers)
                .all(|(a, b)| text(self, a) == text(other, b))
    }
}

/// A conditional group as written: the directives that open its arms, in order, and its
/// `#endif`.
#[derive(Clone)]
pub struct Conditional {
    pub arms: Vec<ArmDirective>,
    /// The header of the `#endif`, after which the code is active exactly when the code before
    /// the group's `#if` is.
    pub end: usize,
    /// Whether the group has an `#else`, so that some arm is active whenever the group is.
    pub has_else: bool,
}

#[derive(Clone)]
pub struct ArmDirective {
    /// The header that opens the arm, whose region `Selection::active` reports.
    pub header: usize,
    /// The directive, without its line terminator.
    pub directive: Range<usize>,
    /// The code between the directive and the next directive of the group.
    pub code: Range<usize>,
    pub is_else: bool,
}

impl Directives<'_> {
    /// The conditional groups, in the order of their `#if`.
    pub fn conditionals(&self) -> Vec<Conditional> {
        let mut groups: Vec<Conditional> = Vec::new();
        let mut open: Vec<usize> = Vec::new();
        let code = self.source.code;
        for (i, header) in self.headers.iter().enumerate() {
            let directive = header.range.start
                ..header.range.start
                    + code[header.range.clone()]
                        .trim_end_matches(['\r', '\n'])
                        .len();
            let arm = ArmDirective {
                header: i,
                directive,
                code: header.range.end..header.range.end,
                is_else: matches!(header.directive, Directive::Else),
            };
            match header.directive {
                Directive::If(_) => {
                    open.push(groups.len());
                    groups.push(Conditional {
                        arms: vec![arm],
                        end: i,
                        has_else: false,
                    });
                }
                Directive::Elif(_) | Directive::Else | Directive::End => {
                    let group = &mut groups[*open.last().unwrap()];
                    group.arms.last_mut().unwrap().code.end = header.range.start;
                    if matches!(header.directive, Directive::End) {
                        group.end = i;
                        open.pop();
                    } else {
                        group.has_else |= arm.is_else;
                        group.arms.push(arm);
                    }
                }
                _ => {}
            }
        }
        groups
    }
}

impl Selection {
    /// Whether the code after header `header`, up to the next header, is active.
    pub fn active(&self, header: usize) -> bool {
        self.regions[header]
    }
}

/// Merges adjacent ranges and drops empty ones, as `SourceView::selected` requires.
fn join(ranges: Vec<Range<usize>>) -> Vec<Range<usize>> {
    let mut joined: Vec<Range<usize>> = Vec::with_capacity(ranges.len());
    for range in ranges.into_iter().filter(|range| !range.is_empty()) {
        match joined.last_mut() {
            Some(last) if last.end >= range.start => last.end = last.end.max(range.end),
            _ => joined.push(range),
        }
    }
    joined
}

struct Search<'a> {
    code: &'a str,
    language: &'a str,
    headers: &'a [Header],
    live: Vec<bool>,
    /// The work units left for the call, shared by every search over the same directives.
    budget: &'a Cell<usize>,
    /// Whether a configuration that reaches an `#error` is infeasible.
    errors_rule_out: bool,
}

impl Search<'_> {
    fn baseline(&mut self) -> Result<Model, String> {
        let count = self.headers.len();
        let fixed = vec![None; count];
        let all = vec![0; count];
        let Solution::Sat(empty) = smtlite::Solver::new().check() else {
            unreachable!()
        };
        let empty = vec![&empty; count];
        self.explore(Component {
            owners: &all,
            index: 0,
            baseline: &empty,
            fixed: &fixed,
        })?
        .ok_or_else(|| NO_FEASIBLE_ERROR.into())
    }

    /// Projects the configuration that assigns each header the model of its component.
    fn project_with(
        &mut self,
        models: &[&Model],
        owners: &[usize],
    ) -> Result<Option<Selection>, String> {
        self.charge_projection()?;
        let fixed = vec![None; self.headers.len()];
        let mut env = Environment::new(self.language)?;
        project(
            self,
            &mut env,
            None,
            &mut Vec::new(),
            Component {
                owners,
                index: usize::MAX,
                baseline: models,
                fixed: &fixed,
            },
        )
    }

    /// The model of the first feasible configuration of the component, which the search finds by
    /// enumerating the values of the conditions depth first.
    fn explore(&mut self, component: Component<'_>) -> Result<Option<Model>, String> {
        let mut env = Environment::new(self.language)?;
        let mut paths = search::Paths::default();
        loop {
            self.charge_projection()?;
            let mut path = Vec::new();
            let answer = env
                .solver
                .check_assumptions_with_budget(&paths.assumptions, 100_000);
            match answer {
                Solution::Unknown => {
                    return Err(
                        "The solver could not decide which preprocessor configurations are feasible"
                            .into(),
                    );
                }
                Solution::Sat(model) => {
                    if project(self, &mut env, Some(&model), &mut path, component)?.is_some() {
                        return Ok(Some(model));
                    }
                }
                Solution::Unsat => {}
            }
            if !paths.advance(path) {
                return Ok(None);
            }
        }
    }

    fn projection_cost(&self) -> usize {
        self.code.len().max(65536)
    }

    fn charge_projection(&mut self) -> Result<(), String> {
        let remaining = self
            .budget
            .get()
            .checked_sub(self.projection_cost())
            .ok_or(WORK_LIMIT_ERROR)?;
        self.budget.set(remaining);
        Ok(())
    }
}

// code-gauge-allow functionNcss -- the directive match validates nesting while preserving source offsets
// code-gauge-allow functionCognitiveComplexity -- the directive match validates nesting while preserving source offsets
fn headers(
    source: &Source<'_>,
    language: &str,
    repairs: &mut Repairs,
) -> Result<Option<Vec<Header>>, String> {
    let mut headers = Vec::new();
    let mut open = Vec::new();
    let mut conditional = false;
    let starts: Vec<_> = std::iter::once(0)
        .chain(source.code.match_indices('\n').map(|(i, _)| i + 1))
        .collect();
    for line in source.directives() {
        let name = line.name.as_str();
        let original = line.argument.trim();
        let normalized = macros::normalize_source(original);
        let argument = normalized.as_ref();
        let directive = match name {
            "if" | "ifdef" | "ifndef" => {
                open.push((line.range.clone(), false));
                conditional = true;
                Directive::If(condition_tokens(name, argument)?)
            }
            "elif" | "elifdef" | "elifndef" | "else" | "endif" if open.is_empty() => {
                repairs.skip(line, format!("Unexpected #{name} without #if"))?;
                continue;
            }
            "elif" | "elifdef" | "elifndef" | "else" if open.last().is_some_and(|(_, e)| *e) => {
                repairs.skip(line, format!("Unexpected #{name} after #else"))?;
                continue;
            }
            "elif" | "elifdef" | "elifndef" => Directive::Elif(condition_tokens(name, argument)?),
            "else" => {
                if let Some((_, after_else)) = open.last_mut() {
                    *after_else = true;
                }
                Directive::Else
            }
            "endif" => {
                open.pop();
                Directive::End
            }
            "define" => Directive::Define(Definition::parse(argument, language == "csharp")?),
            "undef" => Directive::Undef(directive_identifier(argument)?.into()),
            "error" => Directive::Error,
            "line" if language != "csharp" => Directive::Line(macros::tokens(argument)),
            n if language != "csharp" && !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => {
                let mut tokens = vec![n.to_owned()];
                tokens.extend(macros::tokens(argument));
                Directive::Line(tokens)
            }
            _ => continue,
        };
        headers.push(Header {
            line_start: line.line_start,
            ..Header::new(
                source,
                line.range.clone(),
                (name, original),
                language,
                &starts,
                directive,
            )
        });
    }
    if !open.is_empty() && repairs.recovery == Recovery::Fail {
        return Err("Missing #endif".into());
    }
    let end = source.code.len();
    for (range, _) in open.into_iter().rev() {
        repairs.problems.push(Problem {
            range,
            message: "Missing #endif".into(),
        });
        let header = Header::new(
            source,
            end..end,
            ("endif", ""),
            language,
            &starts,
            Directive::End,
        );
        headers.push(header);
    }
    repairs.problems.sort_by_key(|problem| problem.range.start);
    if !conditional && repairs.problems.is_empty() {
        return Ok(None);
    }
    Ok(Some(headers))
}

impl Header {
    fn new(
        source: &Source<'_>,
        range: Range<usize>,
        parts: (&str, &str),
        language: &str,
        starts: &[usize],
        mut directive: Directive,
    ) -> Self {
        if language == "csharp" {
            qualify_csharp_symbols(&mut directive);
        }
        let line = starts.partition_point(|p| *p <= range.start);
        let next_line = starts.partition_point(|p| *p <= range.end);
        let (name, argument) = parts;
        let keep_spelling = language != "csharp" && argument.contains('\\');
        let raw_tokens = if keep_spelling && matches!(name, "if" | "elif" | "line") {
            Some(macros::tokens(argument))
        } else {
            None
        };
        if keep_spelling && let Directive::Define(definition) = &mut directive {
            definition.retain_spelling(argument);
        }
        let token_spacing = if matches!(name, "if" | "elif" | "line") {
            macros::spacing(argument)
        } else {
            Vec::new()
        };
        let token_lines = if language != "csharp" && matches!(name, "if" | "elif" | "line") {
            source.directive_token_lines(&range, starts)
        } else {
            Vec::new()
        };
        Header {
            line_start: range.start,
            range,
            directive,
            line,
            next_line,
            token_lines,
            token_spacing,
            raw_tokens,
        }
    }

    /// The directive's whole lines, with indentation and line terminators.
    fn whole_lines(&self) -> Range<usize> {
        self.line_start..self.range.end
    }
}

fn qualify_csharp_symbols(directive: &mut Directive) {
    let qualify = |token: &mut String| {
        if !matches!(token.as_str(), "true" | "false") && lexical::identifier(token) {
            token.insert_str(0, "cs_");
        }
    };
    match directive {
        Directive::If(tokens) | Directive::Elif(tokens) => tokens.iter_mut().for_each(qualify),
        Directive::Define(definition) => qualify(&mut definition.name),
        Directive::Undef(name) => qualify(name),
        _ => {}
    }
}

fn directive_identifier(argument: &str) -> Result<&str, String> {
    let first = lexical::Tokens::new(argument)
        .next()
        .map(|(_, t)| t)
        .unwrap_or("");
    if lexical::identifier(first) {
        Ok(first)
    } else {
        Err("missing preprocessor identifier".into())
    }
}

fn condition_tokens(name: &str, argument: &str) -> Result<Vec<String>, String> {
    match name {
        "if" | "elif" => Ok(macros::tokens(argument)),
        "ifdef" | "elifdef" => defined_tokens(argument, false),
        _ => defined_tokens(argument, true),
    }
}

fn defined_tokens(argument: &str, negative: bool) -> Result<Vec<String>, String> {
    let mut tokens = vec![
        "defined".into(),
        "(".into(),
        directive_identifier(argument)?.into(),
        ")".into(),
    ];
    if negative {
        tokens.insert(0, "!".into());
    }
    Ok(tokens)
}

// code-gauge-allow functionNcss -- conditional selection and macro definitions share the active arm in source order
/// Evaluates the directives under `model` for the component's headers and the baseline for the
/// others, recording on `path` the symbolic value of each condition it decides. Returns `None`
/// for an infeasible configuration or one that contradicts `component.fixed`.
fn project(
    search: &Search<'_>,
    env: &mut Environment,
    model: Option<&Model>,
    path: &mut Vec<Bv>,
    component: Component,
) -> Result<Option<Selection>, String> {
    let mut mapping = location::Mapping::default();
    let mut selection = Selection {
        regions: Vec::with_capacity(search.headers.len()),
        kept: Vec::with_capacity(search.headers.len()),
    };
    let mut state = Active {
        active: true,
        errors_rule_out: search.errors_rule_out,
        stack: Vec::new(),
        definitions: BTreeMap::new(),
    };
    let mut evaluated = BTreeMap::new();
    let mut names = names::Names::default();
    for (i, (header, &owner)) in search.headers.iter().zip(component.owners).enumerate() {
        let mut ignored = Vec::new();
        let model = if component.index == owner {
            model.unwrap_or(component.baseline[i])
        } else {
            component.baseline[i]
        };
        let path = if component.index == owner {
            &mut *path
        } else {
            &mut ignored
        };
        let csharp = env.csharp;
        let value = std::cell::RefCell::new(|text| env.select(text, model, path, &mut evaluated));
        let resolve = std::cell::RefCell::new(|parts: &[spelling::Part]| {
            names.resolve(parts, search.headers, &mut |text| {
                value.borrow_mut()(text)?.ok_or_else(|| "invalid symbolic macro name".into())
            })
        });
        let lookup = |parts: &[spelling::Part]| resolve.borrow_mut()(parts);
        let select = |expr: &[String],
                      defs: &macros::Definitions<'_>,
                      enabled: bool|
         -> Result<Option<bool>, String> {
            if !enabled || !search.live[i] {
                return Ok(Some(false));
            }
            let site = location::Site {
                cpp: search.language == "cpp",
                mapping: &mapping,
                header,
                lookup: &lookup,
            };
            let text = tokens::condition_text(
                expr,
                defs,
                search.language == "cpp",
                csharp,
                (!csharp).then_some(&site),
            )?;
            value.borrow_mut()(text)
        };
        let Some(keep) = state.apply(&header.directive, select)? else {
            return Ok(None);
        };
        if let Some(valid) = mapping.apply(header, &state, search.language == "cpp", &lookup)?
            && value.borrow_mut()(valid)? != Some(true)
        {
            return Ok(None);
        }
        if component.fixed[i].is_some_and(|expected| expected != state.active) {
            return Ok(None);
        }
        selection.kept.push(keep);
        selection.regions.push(state.active);
    }
    Ok(Some(selection))
}

struct Active<'a> {
    active: bool,
    errors_rule_out: bool,
    stack: Vec<Arm>,
    definitions: macros::Definitions<'a>,
}

impl<'a> Active<'a> {
    fn apply(
        &mut self,
        directive: &'a Directive,
        mut select: impl FnMut(
            &[String],
            &macros::Definitions<'a>,
            bool,
        ) -> Result<Option<bool>, String>,
    ) -> Result<Option<bool>, String> {
        let mut keep = false;
        match directive {
            Directive::If(expr) => {
                let Some(selected) = select(expr, &self.definitions, self.active)? else {
                    return Ok(None);
                };
                self.stack.push(Arm {
                    parent: self.active,
                    taken: selected,
                });
                self.active = selected;
            }
            Directive::Elif(expr) => {
                let group = self.stack.last_mut().unwrap();
                let Some(selected) = select(expr, &self.definitions, group.parent && !group.taken)?
                else {
                    return Ok(None);
                };
                self.active = selected;
                group.taken |= self.active;
            }
            Directive::Else => {
                let group = self.stack.last_mut().unwrap();
                self.active = group.parent && !group.taken;
                group.taken = true;
            }
            Directive::End => self.active = self.stack.pop().unwrap().parent,
            Directive::Define(definition) if self.active => {
                self.definitions
                    .insert(definition.name.as_str(), Some(definition));
                keep = true;
            }
            Directive::Undef(key) if self.active => {
                self.definitions.insert(key.as_str(), None);
                keep = true;
            }
            Directive::Error if self.active && self.errors_rule_out => return Ok(None),
            _ => {}
        }
        Ok(Some(keep))
    }
}
