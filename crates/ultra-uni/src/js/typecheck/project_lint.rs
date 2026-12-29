mod promises;

use super::{
    Ast, BTreeMap, Diagnostic, F, Id, K, LineIndex, Options, Project, Severity, Site, Type, project,
};
use crate::{
    js::directives,
    lint::{Diagnostic as Finding, Level},
};
use serde::{Deserialize, Serialize};
use std::{cell::OnceCell, collections::HashSet, rc::Rc};

const METHOD: &str = "typescript/unbound-method";
const TYPES: &str = "typescript/no-redundant-type-constituents";
const FLOATING: &str = "typescript/no-floating-promises";
const AWAIT: &str = "typescript/await-thenable";

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ProjectOptions {
    #[serde(rename = "typeCheck")]
    type_check: Option<bool>,
    #[serde(flatten)]
    types: Options,
    #[serde(default)]
    rules: Rules,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Rules {
    #[serde(rename = "typescript/unbound-method")]
    method: Option<Level>,
    #[serde(rename = "typescript/no-redundant-type-constituents")]
    types: Option<Level>,
    #[serde(rename = "typescript/no-floating-promises")]
    floating: Option<Level>,
    #[serde(rename = "typescript/await-thenable")]
    awaiting: Option<Level>,
}

#[derive(Serialize)]
pub(crate) struct Results {
    pub types: BTreeMap<String, Vec<Diagnostic>>,
    pub lint: BTreeMap<String, Vec<Finding>>,
}

#[derive(Deserialize)]
pub(crate) struct Group {
    files: Vec<String>,
    options: ProjectOptions,
}

pub(super) struct SingleFile<'a> {
    pub options: &'a crate::lint::Options,
    pub results: &'a mut BTreeMap<String, Vec<Finding>>,
}

pub(crate) fn check_project(
    files: &BTreeMap<String, String>,
    options: ProjectOptions,
) -> Result<Results, String> {
    verify_project(files, options, None, BTreeMap::new())
}

pub(crate) fn verify_project(
    files: &BTreeMap<String, String>,
    options: ProjectOptions,
    single: Option<&crate::lint::Options>,
    lint: BTreeMap<String, Vec<Finding>>,
) -> Result<Results, String> {
    let group = Group {
        files: files.keys().cloned().collect(),
        options,
    };
    verify_groups(files, vec![group], single, lint)
}

pub(crate) fn verify_groups(
    files: &BTreeMap<String, String>,
    groups: Vec<Group>,
    single: Option<&crate::lint::Options>,
    mut lint: BTreeMap<String, Vec<Finding>>,
) -> Result<Results, String> {
    let checks = single.map(|options| SingleFile {
        options,
        results: &mut lint,
    });
    let sources = project::Source::read(files, checks)?;
    let mut types = BTreeMap::new();
    for group in groups {
        let options = group.options;
        let project = Project::from_sources(&sources, options.types)?;
        if options.type_check == Some(false) {
            types.extend(group.files.iter().map(|path| (path.clone(), Vec::new())));
        } else {
            let inputs = group
                .files
                .iter()
                .filter_map(|path| files.get_key_value(path));
            types.extend(project.diagnostics(inputs)?);
        }
        for path in group.files {
            let findings = project
                .paths
                .get(&project::normalize(&path)?)
                .filter(|&&index| project.files[index].lintable)
                .map_or_else(Vec::new, |&file| project.findings(file, &options.rules));
            let combined = lint.entry(path).or_default();
            if !findings.is_empty() {
                combined.extend(findings);
                combined.sort_by_key(|d| d.start);
            }
        }
    }
    Ok(Results { types, lint })
}

impl<'a> Project<'a> {
    fn findings(&self, file: usize, rules: &Rules) -> Vec<Finding> {
        let ast = &self.files[file].ast;
        let disabled = OnceCell::new();
        let lines = OnceCell::new();
        let mut findings = Vec::new();
        self.visit_rules(file, rules, |id, rule, level, message| {
            let range = ast.range(id);
            if disabled
                .get_or_init(|| directives::from_comments(ast.src, &ast.comments))
                .disables(rule, range.start)
            {
                return;
            }
            let index = lines.get_or_init(|| LineIndex::new(ast.src));
            findings.push(Finding {
                rule,
                severity: if level == Some(Level::Error) {
                    Severity::Error
                } else {
                    Severity::Warning
                },
                message: message.to_owned(),
                start: index.position(range.start),
                end: index.position(range.end),
                fix: None,
            });
        });
        findings.sort_by_key(|d| (d.start, d.end));
        findings
    }

    fn visit_rules(
        &self,
        file: usize,
        rules: &Rules,
        mut emit: impl FnMut(Id, &'static str, Option<Level>, &'static str),
    ) {
        let ast = &self.files[file].ast;
        for id in 0..ast.nodes.len() {
            let site = Site { file, id };
            match ast.kind(id) {
                K::ExpressionStatement
                    if rules.floating != Some(Level::Off)
                        && let Some((value, message)) = self.floating_promise(site) =>
                {
                    emit(value, FLOATING, rules.floating, message);
                }
                K::Await
                    if rules.awaiting != Some(Level::Off)
                        && let Some(value) = self.non_thenable_operand(site) =>
                {
                    emit(
                        value,
                        AWAIT,
                        rules.awaiting,
                        "This value is not thenable. Check the expression you intended to await.",
                    );
                }
                K::Member | K::Subscript
                    if rules.method != Some(Level::Off)
                        && detached(ast, id)
                        && self.unbound_member(site) =>
                {
                    let name = ast
                        .field(id, F::Property)
                        .or_else(|| ast.field(id, F::Index))
                        .unwrap_or(id);
                    emit(
                        name,
                        METHOD,
                        rules.method,
                        "Extracting this method can lose its receiver. Bind it or call it through the object in an arrow function.",
                    );
                }
                K::ObjectPattern if rules.method != Some(Level::Off) => {
                    self.destructured_methods(site, |name| {
                        emit(name, METHOD, rules.method, "Destructuring this method can lose its receiver. Call it through the object instead.");
                    });
                }
                K::UnionType | K::IntersectionType
                    if rules.types != Some(Level::Off) && ast.kind(id) != ast.parent_kind(id) =>
                {
                    self.redundant_parts(site, |part, message| {
                        emit(part, TYPES, rules.types, message)
                    });
                }
                _ => {}
            }
        }
    }

    fn unbound_member(&self, site: Site) -> bool {
        let member = self.infer(site);
        if !matches!(member, Type::Opaque) {
            return self.requires_receiver(&member);
        }
        let Some(object) = self.field(site, F::Object) else {
            return false;
        };
        let Some(name) = self.ast(site).property_name(site.id) else {
            return false;
        };
        self.property(&self.bound_receiver(object), name)
            .is_some_and(|member| self.requires_receiver(&member))
            || self.builtin_method(object, name)
    }

    fn builtin_method(&self, receiver: Site, name: &str) -> bool {
        let ast = self.ast(receiver);
        if ast.property_name(receiver.id) != Some("prototype") {
            return false;
        }
        let Some(owner) = self.field(receiver, F::Object) else {
            return false;
        };
        if ast.kind(owner.id) != K::Ident
            || self
                .declaration(owner)
                .is_some_and(|decl| !self.files[decl.file].path.is_empty())
        {
            return false;
        }
        let constructor = self.text(owner);
        super::diagnostics::is_builtin(constructor, self.options.browser)
            && matches!(
                (constructor, name),
                (
                    "Object",
                    "hasOwnProperty"
                        | "propertyIsEnumerable"
                        | "isPrototypeOf"
                        | "toString"
                        | "toLocaleString"
                        | "valueOf"
                ) | (
                    "Date",
                    "getTime" | "valueOf" | "toISOString" | "toUTCString"
                ) | (
                    "Map" | "Set",
                    "forEach" | "entries" | "keys" | "values" | "delete" | "has" | "clear"
                ) | ("Map", "get" | "set")
                    | ("Set", "add")
                    | (
                        "Array",
                        "slice"
                            | "map"
                            | "reduce"
                            | "forEach"
                            | "filter"
                            | "push"
                            | "pop"
                            | "join"
                            | "some"
                            | "every"
                    )
            )
    }

    fn bound_receiver(&self, site: Site) -> Type<'a> {
        let mut ty = self.infer(site);
        for _ in 0..32 {
            let Type::Parameter(parameter) = ty else {
                break;
            };
            ty = self.constraint(parameter).unwrap_or(Type::Opaque);
        }
        ty
    }

    fn requires_receiver(&self, ty: &Type) -> bool {
        let mut stack = vec![ty];
        let mut seen = HashSet::new();
        while let Some(ty) = stack.pop() {
            match ty {
                Type::Function(decl) if self.method_needs_receiver(*decl) => return true,
                Type::Union(parts) | Type::Intersection(parts)
                    if seen.insert(Rc::as_ptr(parts)) =>
                {
                    stack.extend(parts.iter());
                }
                _ => {}
            }
        }
        false
    }

    fn method_needs_receiver(&self, decl: Site) -> bool {
        let ast = self.ast(decl);
        if !ast.is(decl.id, &[K::Method, K::MethodSig]) {
            return false;
        }
        if let Some(receiver) = self.explicit_receiver(decl) {
            return !self.void_receiver(receiver);
        }
        let Some(owner) = ast
            .parent(decl.id)
            .and_then(|body| ast.parent(body))
            .filter(|&id| ast.kind(id) == K::Interface)
        else {
            return true;
        };
        if self.files[decl.file].path.is_empty() {
            return ast
                .field(owner, F::Name)
                .is_none_or(|name| ast.text(name) != "Console");
        }
        let global_math = ast
            .field(owner, F::Name)
            .is_some_and(|name| ast.text(name) == "Math")
            && self
                .fragments(decl.at(owner))
                .any(|part| self.files[part.file].path.is_empty());
        !global_math || !self.standard_math_method(decl)
    }

    fn void_receiver(&self, receiver: Site) -> bool {
        let ast = self.ast(receiver);
        ast.field(receiver.id, F::Type)
            .and_then(|ty| ast.first(ty))
            .is_some_and(|ty| ast.text(ty) == "void")
    }

    fn standard_math_method(&self, decl: Site) -> bool {
        let Some(name) = self.member_name(decl) else {
            return false;
        };
        let (arity, rest) = match name {
            "min" | "max" | "hypot" => (1, true),
            "atan2" | "imul" | "pow" => (2, false),
            "abs" | "acos" | "acosh" | "asin" | "asinh" | "atan" | "atanh" | "cbrt" | "ceil"
            | "clz32" | "cos" | "cosh" | "exp" | "expm1" | "floor" | "fround" | "f16round"
            | "log" | "log1p" | "log2" | "log10" | "round" | "sign" | "sin" | "sinh" | "sqrt"
            | "tan" | "tanh" | "trunc" => (1, false),
            "random" => (0, false),
            _ => return false,
        };
        let params = self.parameters(decl);
        let ast = self.ast(decl);
        let expected = if rest { "number[]" } else { "number" };
        params.len() == arity
            && params.iter().all(|param| {
                ast.children(param.id).any(|id| ast.kind(id) == K::Rest) == rest
                    && ast
                        .field(param.id, F::Type)
                        .and_then(|ty| ast.first(ty))
                        .is_some_and(|ty| ast.text(ty) == expected)
            })
    }

    fn destructured_methods(&self, site: Site, mut report: impl FnMut(Id)) {
        let ast = self.ast(site);
        let Some(source) = pattern_source(ast, site.id) else {
            return;
        };
        let mut stack = vec![(site.id, self.bound_receiver(site.at(source)))];
        while let Some((pattern, ty)) = stack.pop() {
            for child in ast.children(pattern) {
                let name = match ast.kind(child) {
                    K::ShorthandPattern => Some(child),
                    K::PairPattern => ast.field(child, F::Key),
                    K::ObjectAssignPattern => ast.field(child, F::Left),
                    _ => None,
                };
                let Some(name) = name else { continue };
                let Some(member) = self.property(&ty, ast.text(name)) else {
                    continue;
                };
                if let Some(inner) = ast
                    .field(child, F::Value)
                    .filter(|&id| ast.kind(id) == K::ObjectPattern)
                {
                    stack.push((inner, member));
                } else if self.requires_receiver(&member) {
                    report(name);
                }
            }
        }
    }

    fn redundant_parts(&self, site: Site, mut report: impl FnMut(Id, &'static str)) {
        let ast = self.ast(site);
        let kind = ast.kind(site.id);
        let union = kind == K::UnionType;
        let mut stack = vec![site.id];
        let mut parts = Vec::new();
        let (mut literals, mut broad) = (0, 0);
        while let Some(id) = stack.pop() {
            if ast.kind(id) == kind {
                stack.extend(ast.children(id));
            } else {
                let ty = self.constituent(site.at(id)).unwrap_or(Type::Opaque);
                match &ty {
                    Type::Literal(name, _) => literals |= primitive(name),
                    Type::Atom(name) => broad |= primitive(name),
                    _ => {}
                }
                parts.push((id, ty));
            }
        }
        if parts.len() < 2 {
            return;
        }
        for (id, ty) in parts {
            if let Some(message) = redundancy(ty, union, literals, broad) {
                report(id, message);
            }
        }
    }

    // Inference can widen an escaped string or signed number to its
    // primitive, which cannot prove that another literal is redundant.
    fn constituent(&self, mut site: Site) -> Option<Type<'_>> {
        for _ in 0..32 {
            let ast = self.ast(site);
            site = match ast.kind(site.id) {
                K::ParenthesizedType => self.first(site)?,
                K::TypeId => self.declaration(site)?,
                K::TypeAlias => self.field(site, F::Value)?,
                K::ImportSpecifier | K::ImportClause | K::ExportSpecifier => {
                    self.export_declaration(site)?
                }
                K::Primitive => return Some(self.infer(site)),
                K::UnionType => return literal_union(self, site),
                K::LiteralType => {
                    let literal = self.first(site)?;
                    let ty = self.infer(literal);
                    return Some(match ty {
                        Type::Atom(name) if primitive(name) != 0 => {
                            Type::Literal(name, self.text(literal))
                        }
                        _ => ty,
                    });
                }
                _ => return None,
            };
        }
        None
    }

    fn export_declaration(&self, site: Site) -> Option<Site> {
        let export = if self.ast(site).kind(site.id) == K::ExportSpecifier {
            self.forwarded(site)?
        } else {
            let (module, name) = self.imported(site)?;
            self.export(module, name, true)?
        };
        match export {
            super::exports::Export::Declaration(origin) => Some(origin),
            super::exports::Export::Member(_) => None,
        }
    }
}

fn literal_union<'a>(project: &'a Project, site: Site) -> Option<Type<'a>> {
    let ast = project.ast(site);
    let mut stack = vec![site.id];
    let mut common = None;
    while let Some(id) = stack.pop() {
        if ast.kind(id) == K::UnionType {
            stack.extend(ast.children(id));
            continue;
        }
        if ast.kind(id) != K::LiteralType {
            return None;
        }
        let Type::Literal(kind, _) = project.infer(site.at(id)) else {
            return None;
        };
        if common
            .replace(kind)
            .is_some_and(|previous| previous != kind)
        {
            return None;
        }
    }
    Some(Type::Literal(common?, project.text(site)))
}

fn pattern_source(ast: &Ast, id: Id) -> Option<Id> {
    let parent = ast.parent(id)?;
    match ast.kind(parent) {
        K::Declarator => ast.field(parent, F::Value),
        K::Assign => ast.field(parent, F::Right),
        K::RequiredParam | K::OptionalParam => ast.field(parent, F::Type),
        _ => None,
    }
}

fn redundancy(ty: Type, union: bool, literals: u8, broad: u8) -> Option<&'static str> {
    Some(match ty {
        Type::Atom("any") => {
            "The any type overrides the other constituents. Replace it with a more specific type."
        }
        Type::Atom("unknown") if union => {
            "The unknown type absorbs the other union members. Use unknown alone or narrow it."
        }
        Type::Atom("unknown") => "Remove unknown from this intersection. It adds no constraint.",
        Type::Atom("never") if union => "Remove never from this union. It adds no possible values.",
        Type::Atom("never") => {
            "This intersection is always never. Check whether the constraints can be satisfied."
        }
        Type::Literal(name, _) if union && primitive(name) & broad != 0 => {
            "Remove this literal from the union. Its primitive type already includes it."
        }
        Type::Atom(name) if !union && primitive(name) & literals != 0 => {
            "Remove this primitive from the intersection. Its literal already constrains the value."
        }
        _ => return None,
    })
}

fn detached(ast: &Ast, mut id: Id) -> bool {
    while let Some(parent) = ast.parent(id) {
        let field = ast.field_of(id);
        match ast.kind(parent) {
            K::Paren
            | K::NonNull
            | K::AsExpr
            | K::TypeAssertion
            | K::Satisfies
            | K::Instantiation => id = parent,
            K::Member
            | K::Subscript
            | K::Computed
            | K::Call
            | K::New
            | K::Unary
            | K::Update
            | K::TypeQuery
            | K::AugAssign
            | K::ExpressionStatement => return false,
            K::Assign => return field == F::Right,
            K::Binary
                if matches!(ast.operator(parent), "&&" | "||" | "??") && field == F::Right =>
            {
                id = parent
            }
            K::Binary => return false,
            _ => return field != F::Condition,
        }
    }
    false
}

fn primitive(name: &str) -> u8 {
    match name {
        "string" => 1,
        "number" => 2,
        "boolean" => 4,
        "bigint" => 8,
        _ => 0,
    }
}
