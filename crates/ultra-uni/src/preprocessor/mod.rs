// Ported from code-gauge (https://github.com/WillBooster/code-gauge) at e8e30d1
// (native/src/preprocessor/mod.rs and factor.rs), licensed under Apache-2.0. Modified: a projection
// records which code each configuration keeps instead of building its text, the search reports
// maxima of ultra-uni's metrics and a covering set of configurations, a component of complete
// statements splits by condition inputs as factor/statements.rs splits it but sums the gains of its
// pieces instead of measuring combined witnesses, and code-gauge's other splits of one component
// (scoped.rs and factor/shared.rs) are not ported.

mod components;
mod condition;
mod definitions;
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
use lexical::Source;
use macros::Definition;
use smtlite::{Bv, Model, Solution};
use std::collections::BTreeMap;
use std::ops::Range;
use tree_sitter::Node;

use crate::language::Profile;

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

/// Additive metrics sum the contributions of independent code; `nesting` is a maximum.
#[derive(Clone, Copy, Default)]
pub struct Scores {
    pub functions: u64,
    pub cyclomatic: u64,
    pub cognitive: u64,
    pub nesting: u64,
}

impl Scores {
    fn max(self, other: Self) -> Self {
        Self {
            functions: self.functions.max(other.functions),
            cyclomatic: self.cyclomatic.max(other.cyclomatic),
            cognitive: self.cognitive.max(other.cognitive),
            nesting: self.nesting.max(other.nesting),
        }
    }
}

/// The conditional directives of a C, C++, or C# file.
pub struct Directives<'a> {
    source: Source<'a>,
    language: &'a str,
    headers: Vec<Header>,
}

/// Reads the directives of `code`, or returns `None` when no conditional directive selects code.
/// `root` is the tree of `code` as written.
pub fn read<'a>(
    code: &'a str,
    language: &'a str,
    root: Node,
    combine_flags: bool,
) -> Result<Option<Directives<'a>>, String> {
    if !matches!(language, "c" | "cpp" | "csharp") || !has_directive_marker(code, language) {
        return Ok(None);
    }
    let source = Source::new(code, language, root);
    let Some(headers) = headers(&source, language, combine_flags)? else {
        return Ok(None);
    };
    Ok(Some(Directives {
        source,
        language,
        headers,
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
const WORK_LIMIT_ERROR: &str = "Preprocessor configuration analysis exceeded its work limit before covering every feasible configuration";

impl Directives<'_> {
    /// The maximum of each metric over the feasible configurations, which `measure` scores. Code
    /// whose directives cannot change the metrics keeps one configuration.
    pub fn maxima(
        &self,
        profile: &Profile,
        mut measure: impl FnMut(&Selection) -> Result<Scores, String>,
    ) -> Result<Scores, String> {
        let layout = self.source.declaration_layout();
        let structure = structure::Structure::read(
            &self.source,
            &layout,
            &self.headers,
            self.language,
            profile,
        )?;
        let live = dependencies::required(&self.headers, &structure, |i| structure.relevant[i]);
        let mut search = self.search(live);
        let fixed = vec![None; self.headers.len()];
        let baseline = search.baseline()?;
        let models = vec![&baseline; self.headers.len()];
        let owners = if structure.complete {
            components::components(
                &self.headers,
                &structure.scopes,
                &fixed,
                self.language,
                &search.live,
            )
        } else {
            vec![0; self.headers.len()]
        };
        let root = Component {
            owners: &owners,
            index: owners[0],
            baseline: &models,
            fixed: &fixed,
        };
        let mut base = Scores::default();
        search
            .explore(root, true, |projection| {
                base = measure(projection)?;
                Ok(true)
            })?
            .ok_or("No feasible preprocessor configuration")?;
        let mut total = base;
        let indices: std::collections::BTreeSet<_> = owners
            .iter()
            .zip(&structure.relevant)
            .filter(|(_, relevant)| **relevant)
            .map(|(&owner, _)| owner)
            .collect();
        for index in indices {
            let split = statement_pieces(&structure, &search, &owners, index, &fixed);
            let (pieces, owners) = split.unwrap_or_else(|| (vec![index], owners.clone()));
            for piece in pieces {
                let component = Component {
                    owners: &owners,
                    index: piece,
                    ..root
                };
                let mut best = base;
                search.explore(component, true, |projection| {
                    best = best.max(measure(projection)?);
                    Ok(false)
                })?;
                total.functions += best.functions - base.functions;
                total.cyclomatic += best.cyclomatic - base.cyclomatic;
                total.cognitive += best.cognitive - base.cognitive;
                total.nesting = total.nesting.max(best.nesting);
            }
        }
        Ok(total)
    }

    /// Feasible configurations in which every arm that any feasible configuration activates is
    /// active at least once. Each independent group of conditions contributes at most one
    /// configuration per arm, and the groups share configurations.
    pub fn covering(&self) -> Result<Vec<Selection>, String> {
        let count = self.headers.len();
        let mut search = self.search(vec![true; count]);
        let none = vec![None; count];
        let owners = components::components(&self.headers, &[], &none, self.language, &search.live);
        let baseline = search.baseline()?;
        let models = vec![&baseline; count];
        let mut covered = vec![false; count];
        let mut chosen: BTreeMap<usize, Vec<Model>> = BTreeMap::new();
        let base = search
            .project_with(&models, &owners)?
            .ok_or("No feasible preprocessor configuration")?;
        mark(&mut covered, &base);
        for (i, header) in self.headers.iter().enumerate() {
            if covered[i]
                || !matches!(
                    header.directive,
                    Directive::If(_) | Directive::Elif(_) | Directive::Else
                )
            {
                continue;
            }
            let mut fixed = none.clone();
            fixed[i] = Some(true);
            let component = Component {
                owners: &owners,
                index: owners[i],
                baseline: &models,
                fixed: &fixed,
            };
            let mut found = None;
            let result = search.explore(component, false, |projection| {
                found = Some(projection.clone());
                Ok(true)
            })?;
            let (Some((_, model)), Some(found)) = (result, found) else {
                continue;
            };
            mark(&mut covered, &found);
            chosen.entry(owners[i]).or_default().push(model);
        }
        let rounds = chosen.values().map(Vec::len).max().unwrap_or(0);
        let mut selections = vec![base];
        for round in 0..rounds {
            let combined: Vec<&Model> = owners
                .iter()
                .map(|owner| {
                    chosen
                        .get(owner)
                        .and_then(|models| models.get(round))
                        .unwrap_or(&baseline)
                })
                .collect();
            let selection = search
                .project_with(&combined, &owners)?
                .ok_or("Independent preprocessor conditions could not be combined")?;
            if !selections.contains(&selection) {
                selections.push(selection);
            }
        }
        Ok(selections)
    }

    fn search(&self, live: Vec<bool>) -> Search<'_> {
        Search {
            code: self.source.code,
            language: self.language,
            headers: &self.headers,
            live,
            remaining: WORK_LIMIT,
        }
    }

    /// The ranges of `code` that `selection` hides from the parser: every conditional directive
    /// and the code of inactive arms.
    pub fn excluded(&self, selection: &Selection) -> Vec<Range<usize>> {
        let code = self.source.code;
        let mut ranges = Vec::new();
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
        join(ranges)
    }

    /// The text that formatting under `selection` must keep byte for byte: whole directive lines
    /// except kept definitions, with their indentation and line terminators, and inactive arms.
    pub fn hidden(&self, selection: &Selection) -> Vec<Range<usize>> {
        let code = self.source.code;
        let mut ranges = self.excluded(selection);
        for (header, &kept) in self.headers.iter().zip(&selection.kept) {
            if !kept {
                let start = code[..header.range.start]
                    .rfind(['\n', '\r'])
                    .map_or(0, |i| i + 1);
                let content = code[..header.range.end]
                    .trim_end_matches(['\n', '\r'])
                    .len();
                ranges.push(start..crate::line_end(code, content.max(header.range.start)));
            }
        }
        crate::format::merge(ranges)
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

/// Splits a component whose groups all hold complete statements of one block, which contribute
/// to the metrics independently of each other, into the pieces that share no condition input.
/// Returns the pieces and the owner of each header, or `None` when the component stays whole.
fn statement_pieces(
    structure: &structure::Structure,
    search: &Search,
    owners: &[usize],
    index: usize,
    fixed: &[Option<bool>],
) -> Option<(Vec<usize>, Vec<usize>)> {
    if !structure.complete {
        return None;
    }
    let mut openers = Vec::new();
    for group in &structure.groups {
        let opener = group.tests[0];
        if search.live[opener] && owners[opener] == index {
            group.statements.as_ref()?;
            openers.push(opener);
        }
    }
    let mut split =
        components::components(search.headers, &[], fixed, search.language, &search.live);
    for (owner, &original) in split.iter_mut().zip(owners) {
        if original != index {
            *owner = usize::MAX;
        }
    }
    let pieces: std::collections::BTreeSet<_> = openers.iter().map(|&i| split[i]).collect();
    (pieces.len() > 1).then(|| (pieces.into_iter().collect(), split))
}

fn mark(covered: &mut [bool], selection: &Selection) {
    for (flag, &active) in covered.iter_mut().zip(&selection.regions) {
        *flag |= active;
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
    remaining: usize,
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
        let (_, model) = self
            .explore(
                Component {
                    owners: &all,
                    index: 0,
                    baseline: &empty,
                    fixed: &fixed,
                },
                false,
                |_| Ok(true),
            )?
            .ok_or("No feasible preprocessor configuration")?;
        Ok(model)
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

    fn explore(
        &mut self,
        component: Component<'_>,
        mut first: bool,
        mut visit: impl FnMut(&Selection) -> Result<bool, String>,
    ) -> Result<Option<(bool, Model)>, String> {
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
                    if let Some(selection) = project(
                        self,
                        &mut env,
                        (!first).then_some(&model),
                        &mut path,
                        component,
                    )? && visit(&selection)?
                    {
                        return Ok(Some((first, model)));
                    }
                }
                Solution::Unsat => {}
            }
            first = false;
            if !paths.advance(path) {
                return Ok(None);
            }
        }
    }

    fn charge_projection(&mut self) -> Result<(), String> {
        let cost = self.code.len().max(65536);
        self.remaining = self.remaining.checked_sub(cost).ok_or(WORK_LIMIT_ERROR)?;
        Ok(())
    }
}

fn headers(
    source: &Source<'_>,
    language: &str,
    combine_flags: bool,
) -> Result<Option<Vec<Header>>, String> {
    let mut headers = Vec::new();
    let mut depth = 0_usize;
    let mut conditional = false;
    let starts: Vec<_> = std::iter::once(0)
        .chain(source.code.match_indices('\n').map(|(i, _)| i + 1))
        .collect();
    for (range, name, argument) in source.directives() {
        let name = name.as_str();
        let original = argument.trim();
        let normalized = macros::normalize_source(original);
        let argument = normalized.as_ref();
        let directive = match name {
            "if" | "ifdef" | "ifndef" => {
                depth += 1;
                conditional = true;
                Directive::If(condition_tokens(name, argument)?)
            }
            "elif" | "elifdef" | "elifndef" | "else" | "endif" if depth == 0 => {
                return Err(format!("Unexpected #{name} without #if"));
            }
            "elif" | "elifdef" | "elifndef" => Directive::Elif(condition_tokens(name, argument)?),
            "else" => Directive::Else,
            "endif" => {
                depth -= 1;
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
        headers.push(Header::new(
            source,
            range.clone(),
            (name, original),
            language,
            &starts,
            directive,
        ));
    }
    if depth != 0 {
        return Err("Missing #endif".into());
    }
    if !conditional {
        return Ok(None);
    }
    if combine_flags && language != "csharp" {
        headers = definitions::combine_flag_writers(source.code, headers);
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
            range,
            directive,
            line,
            next_line,
            token_lines,
            token_spacing,
            raw_tokens,
        }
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
            Directive::Error if self.active => return Ok(None),
            _ => {}
        }
        Ok(Some(keep))
    }
}
