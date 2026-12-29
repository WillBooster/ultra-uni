//! Type checking over an in-memory project. The syntax trees and name binding are
//! shared with the JavaScript linter. Type information is requested lazily.

mod alternatives;
mod callbacks;
mod calls;
mod diagnostics;
mod directives;
mod exports;
mod fields;
mod flow;
mod generics;
mod hierarchy;
mod indices;
mod infer;
mod initializers;
mod jsx;
mod members;
mod module_policy;
mod project;
mod project_lint;
mod syntax;
#[cfg(test)]
mod tests;
mod types;

use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, HashMap, HashSet},
    ops::Range,
    rc::Rc,
    sync::Arc,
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

pub(crate) use project::Declarations;
pub(crate) use project_lint::{ProjectOptions, Results, check_project, verify_project};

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
    pub jsx: bool,
    pub browser: bool,
    pub module_resolution: ModuleResolution,
    pub allow_importing_ts_extensions: bool,
    pub isolated_modules: bool,
    pub report_unused_expect_error: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            strict: true,
            jsx: true,
            browser: true,
            module_resolution: ModuleResolution::NodeNext,
            allow_importing_ts_extensions: true,
            isolated_modules: false,
            report_unused_expect_error: false,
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
}

/// What a name is used as, which decides among declarations that share it.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Meaning {
    Value,
    Type,
    Namespace,
}

struct File<'a> {
    path: &'a str,
    // None marks an inference in progress. References back to it cannot prove a mismatch.
    types: RefCell<HashMap<Id, Option<Inferred<'a>>>>,
    ast: Arc<Ast<'a>>,
    missing_expressions: Vec<Range<usize>>,
    scopes: Option<Scopes<'a>>,
    exports: Exports<'a>,
    names: Exports<'a>,
    module: bool,
    has_namespaces: bool,
    checked: bool,
    lintable: bool,
    outcomes: HashMap<Id, Vec<flow::Outcome>>,
    guard_indexes: HashMap<Id, flow::GuardIndex<'a>>,
    histories: flow::Histories<'a>,
    writes: HashMap<&'a str, Vec<Id>>,
    last_writes: HashMap<usize, Id>,
    esm: bool,
}

#[derive(Default)]
struct Project<'a> {
    files: Vec<File<'a>>,
    paths: HashMap<String, usize>,
    declarations: Option<&'a Declarations>,
    globals: Exports<'a>,
    augmentations: HashMap<Site, Vec<Site>>,
    primary_interfaces: HashMap<Site, Site>,
    assignments: HashMap<Site, exports::Assignment>,
    stars: HashMap<Site, Vec<&'a str>>,
    ambient: BTreeMap<&'a str, Site>,
    module_augmentations: Vec<(&'a str, Site)>,
    never_names: HashSet<&'a str>,
    /// The statements that call a function which asserts something about a value.
    assertions: HashSet<Site>,
    options: Options,
    members: members::Index<'a>,
    height: Cell<usize>,
    inferences: Inferences<'a>,
    depth: Cell<usize>,
    path_depth: Cell<usize>,
}

/// What inference found out, besides the types of each file.
#[derive(Default)]
struct Inferences<'a> {
    short_circuits: RefCell<HashSet<Site>>,
    /// The declarations whose members a type has, and whether the members of each are optional.
    /// The key has whether they are those of the class itself.
    hierarchies: RefCell<HashMap<(Site, bool), Rc<[(Site, bool)]>>>,
    /// The members of a type and whether each is optional, with the keys of `hierarchies`.
    member_lists: RefCell<HashMap<(Site, bool), Rc<[(&'a str, bool)]>>>,
    overloads: RefCell<HashMap<Site, Rc<[Site]>>>,
    call_signatures: RefCell<HashMap<Site, (calls::Selection, Option<Issue>)>>,
    path_targets: RefCell<HashMap<(Site, Meaning), Option<Site>>>,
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
    Project::load(files, options)?.diagnostics(files)
}

impl Project<'_> {
    fn diagnostics(
        &self,
        files: &BTreeMap<String, String>,
    ) -> Result<BTreeMap<String, Vec<Diagnostic>>, String> {
        let mut results = BTreeMap::new();
        for (path, source) in files {
            let mut diagnostics = Vec::new();
            if let Some(&file) = self.paths.get(&project::normalize(path)?)
                && (self.files[file].checked || !self.files[file].missing_expressions.is_empty())
            {
                let input = &self.files[file];
                let mut issues = Vec::new();
                if input.checked && check_enabled(&input.ast) {
                    issues = self.diagnose(file);
                    self.apply_directives(file, &mut issues);
                }
                issues.extend(input.missing_expressions.iter().map(|range| Issue {
                    code: 1109,
                    range: range.clone(),
                    message: "Expression expected.".into(),
                }));
                let lines = LineIndex::new(source);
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
