//! Type checking over an in-memory project. The syntax trees and name binding are
//! shared with the JavaScript linter. Type information is requested lazily.

mod calls;
mod diagnostics;
mod flow;
mod generics;
mod infer;
mod initializers;
mod project;
#[cfg(test)]
mod tests;
mod types;

use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, HashMap, HashSet},
    ops::Range,
};

use serde::{Deserialize, Serialize};

use super::{
    ast::{Ast, F, Id, K},
    scope::{Access, Scopes},
};
use crate::{
    lint::{LineIndex, Position, Severity},
    parse,
};
use types::Type;

#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ModuleResolution {
    NodeNext,
    Bundler,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct Options {
    pub strict: bool,
    pub browser: bool,
    pub module_resolution: ModuleResolution,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            strict: true,
            browser: true,
            module_resolution: ModuleResolution::NodeNext,
        }
    }
}

#[derive(Serialize)]
pub struct Diagnostic {
    pub code: String,
    pub severity: Severity,
    pub message: String,
    pub start: Position,
    pub end: Position,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
struct Site {
    file: usize,
    id: Id,
}

impl Site {
    fn at(self, id: Id) -> Self {
        Self { id, ..self }
    }
}

#[derive(Default)]
struct Exports<'a> {
    types: HashMap<&'a str, Site>,
    values: HashMap<&'a str, Site>,
    namespaces: HashMap<&'a str, Site>,
    stars: Vec<&'a str>,
}

struct File<'a> {
    path: &'a str,
    ast: Ast<'a>,
    scopes: Option<Scopes<'a>>,
    exports: Exports<'a>,
    names: Exports<'a>,
    module: bool,
    checked: bool,
    esm: bool,
}

struct Project<'a> {
    files: Vec<File<'a>>,
    paths: HashMap<String, usize>,
    globals: Exports<'a>,
    augmentations: HashMap<Site, Vec<Site>>,
    primary_interfaces: HashMap<Site, Site>,
    ambient: BTreeMap<&'a str, Site>,
    options: Options,
    // None marks an inference in progress. References back to it cannot prove a mismatch.
    types: RefCell<HashMap<Site, Option<Inferred<'a>>>>,
    height: Cell<usize>,
    short_circuits: RefCell<HashSet<Site>>,
    construction_issues: RefCell<HashMap<Site, Issue>>,
    depth: Cell<usize>,
}

struct Inferred<'a> {
    ty: Type<'a>,
    height: usize,
}

struct Issue {
    code: u32,
    range: Range<usize>,
    message: String,
}

/// Check the TypeScript files against each other and the declarations in the project.
pub fn check(
    files: &BTreeMap<String, String>,
    options: Options,
) -> Result<BTreeMap<String, Vec<Diagnostic>>, String> {
    let project = Project::load(files, options)?;
    let mut results = BTreeMap::new();
    for (path, source) in files {
        let mut diagnostics = Vec::new();
        if let Some(&file) = project.paths.get(&project::normalize(path)?)
            && project.files[file].checked
            && check_enabled(&project.files[file].ast)
        {
            let mut issues = project.diagnose(file);
            let lines = LineIndex::new(source);
            apply_directives(&project.files[file].ast, &lines, &mut issues);
            issues.sort_by_key(|issue| (issue.range.start, issue.range.end, issue.code));
            issues.dedup_by_key(|issue| (issue.range.start, issue.code));
            for issue in issues {
                diagnostics.push(Diagnostic {
                    code: format!("TS{}", issue.code),
                    severity: Severity::Error,
                    message: issue.message,
                    start: lines.position(issue.range.start),
                    end: lines.position(issue.range.end),
                });
            }
        }
        results.insert(path.clone(), diagnostics);
    }
    Ok(results)
}

fn check_enabled(ast: &Ast) -> bool {
    let first_statement = ast
        .children(0)
        .find(|&id| ast.kind(id) != K::HashBang)
        .map_or(ast.src.len(), |id| ast.range(id).start);
    let mut enabled = true;
    for range in &ast.comments {
        if range.start >= first_statement {
            break;
        }
        let Some(line) = ast.src[range.clone()].strip_prefix("//") else {
            continue;
        };
        let text = line.strip_prefix('/').unwrap_or(line).trim_start();
        if let Some(directive) = text.strip_prefix('@') {
            let name = directive
                .split(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '-' | '_'))
                .next()
                .unwrap_or("");
            if name.eq_ignore_ascii_case("ts-nocheck") {
                enabled = false;
            } else if name.eq_ignore_ascii_case("ts-check") {
                enabled = true;
            }
        }
    }
    enabled
}

fn apply_directives(ast: &Ast, lines: &LineIndex, issues: &mut Vec<Issue>) {
    let mut targets = HashMap::new();
    let mut pending = None;
    let mut offset = 0;
    let mut directives = ast
        .comments
        .iter()
        .filter(|r| crate::layout::ts_directive(&ast.src[(*r).clone()]))
        .peekable();
    let mut expected = BTreeMap::new();
    for line in ast
        .src
        .split_inclusive(['\n', '\r', '\u{2028}', '\u{2029}'])
    {
        let end = offset + line.len();
        if pending.is_some()
            && !line.trim().is_empty()
            && !line.trim_start().starts_with("//")
            && let Some(range) = pending.take()
        {
            targets.insert(lines.position(offset).line, range);
        }
        while let Some(range) = directives.next_if(|r| r.end <= end) {
            pending = Some(range.start);
            if ast.src[range.clone()].contains("@ts-expect-error") {
                expected.insert(range.start, range.clone());
            }
        }
        offset = end;
    }
    issues.retain(|issue| {
        let Some(comment) = targets.get(&lines.position(issue.range.start).line) else {
            return true;
        };
        expected.remove(comment);
        false
    });
    issues.extend(expected.into_values().map(|range| Issue {
        code: 2578,
        range,
        message: "Unused '@ts-expect-error' directive.".to_string(),
    }));
}

impl<'a> Project<'a> {
    fn ast(&self, site: Site) -> &Ast<'a> {
        &self.files[site.file].ast
    }

    fn text(&self, site: Site) -> &'a str {
        self.ast(site).text(site.id)
    }

    fn field(&self, site: Site, field: F) -> Option<Site> {
        self.ast(site).field(site.id, field).map(|id| site.at(id))
    }

    fn first(&self, site: Site) -> Option<Site> {
        self.ast(site).first(site.id).map(|id| site.at(id))
    }
}
