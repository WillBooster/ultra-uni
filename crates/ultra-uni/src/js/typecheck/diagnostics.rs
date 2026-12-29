use super::{Access, Ast, F, Id, Issue, K, Meaning, Project, Site, Type};
use Type::*;

struct Library {
    values: Vec<&'static str>,
    types: Vec<&'static str>,
}

impl<'a> Project<'a> {
    // code-gauge-allow functionNcss -- one table selects each syntax kind's applicable check
    pub(super) fn diagnose(&self, file: usize) -> Vec<Issue> {
        let input = &self.files[file];
        let ast = &input.ast;
        let mut result = Vec::new();
        for id in 0..ast.nodes.len() {
            let site = Site { file, id };
            let problem = match ast.kind(id) {
                K::ClassBody => {
                    self.check_fields(site, &mut result);
                    continue;
                }
                K::JsxOpening | K::JsxSelfClosing | K::JsxClosing => {
                    self.check_jsx(site, &mut result);
                    continue;
                }
                K::ImportStatement | K::ExportStatement | K::ImportType => {
                    self.check_module(site, &mut result)
                }
                K::MethodSig | K::FunctionSig if self.options.no_implicit_any() => {
                    self.implicit_return(site)
                }
                K::ImportSpecifier => self.check_import(site),
                K::ExportSpecifier => self.check_reexport(site),
                K::Call => self
                    .check_dynamic_import(site, &mut result)
                    .or_else(|| self.empty_resolution(site))
                    .or_else(|| self.check_call(site)),
                K::Declarator | K::Field => self.check_declaration(site),
                K::Assign => self.check_assignment(site),
                K::New => self.check_call(site),
                K::This if self.options.no_implicit_this() => self.implicit_receiver(site),
                K::Member => self.check_access(site),
                K::Subscript if self.options.no_implicit_any() => self.check_index(site),
                K::Return => self.check_return(site),
                K::Yield => self.check_yield(site),
                K::Binary => self.check_arithmetic(site),
                K::Arrow => self.check_arrow(site),
                K::RequiredParam | K::OptionalParam if self.options.no_implicit_any() => {
                    self.implicit_any(site)
                }
                _ => None,
            };
            result.extend(problem);
        }
        self.check_names(file, &mut result);
        if self.options.strict_null_checks() {
            self.check_initialization(file, &mut result);
        }
        result
    }

    fn check_names(&self, file: usize, result: &mut Vec<Issue>) {
        let input = &self.files[file];
        let ast = &input.ast;
        let Some(scopes) = &input.scopes else { return };
        for reference in &scopes.refs {
            let id = reference.id;
            if reference.symbol.is_some()
                || ast.range(id).is_empty()
                || ast.nodes[id].ambient
                || !ast.is(id, &[K::Ident, K::TypeId])
            {
                continue;
            }
            result.extend(self.check_name(Site { file, id }, reference.access));
        }
    }

    fn check_initialization(&self, file: usize, result: &mut Vec<Issue>) {
        let input = &self.files[file];
        let ast = &input.ast;
        let Some(scopes) = &input.scopes else { return };
        for symbol in &scopes.symbols {
            let [decl] = symbol.decls.as_slice() else {
                continue;
            };
            let id = decl.node;
            if !uninitialized_local(ast, id)
                || self.compatible(&Atom("undefined"), &self.infer(Site { file, id }))
            {
                continue;
            }
            let Some(owner) = execution_scope(ast, id) else {
                continue;
            };
            let uses = || {
                scopes
                    .refs_of(symbol)
                    .filter(|r| execution_scope(ast, r.id) == Some(owner))
            };
            let first_write = uses()
                .filter(|r| matches!(r.access, Access::Write | Access::ReadWrite))
                .map(|r| r.id)
                .min()
                .unwrap_or(usize::MAX);
            for reference in uses().filter(|r| {
                r.access == Access::Read
                    && (id..first_write).contains(&r.id)
                    && !asserted(ast, r.id)
            }) {
                result.push(issue(
                    ast,
                    reference.id,
                    2454,
                    format!("Variable '{}' is used before being assigned.", symbol.name),
                ));
            }
        }
    }

    fn check_name(&self, site: Site, access: Access) -> Option<Issue> {
        let ast = self.ast(site);
        let id = site.id;
        let name = ast.text(id);
        if is_builtin(name, self.options.browser) {
            return None;
        }
        let meaning = meaning_of(access);
        if self.files[site.file].has_namespaces {
            let has = |meaning| self.enclosing_declaration(site, name, meaning).is_some();
            if has(meaning) || access == Access::Any && has(Meaning::Value) {
                return None;
            }
        }
        if meaning == Meaning::Namespace && self.globals.lookup(name, Meaning::Type).is_none() {
            return Some(issue(
                ast,
                id,
                2503,
                format!("Cannot find namespace '{name}'."),
            ));
        }
        if self.globals.values.contains_key(name) {
            return None;
        }
        let type_name = self.globals.types.contains_key(name)
            || name == "object"
            || is_library_type(name, self.options.browser);
        if type_name && meaning != Meaning::Value {
            return None;
        }
        if type_name {
            return Some(issue(
                ast,
                id,
                2693,
                format!("'{name}' is a type and cannot be used as a value."),
            ));
        }
        Some(self.unresolved(site, name))
    }

    fn unresolved(&self, site: Site, name: &str) -> Issue {
        let ast = self.ast(site);
        if matches!(
            name,
            "process" | "Buffer" | "require" | "__dirname" | "__filename" | "module" | "global"
        ) {
            return issue(
                ast,
                site.id,
                2591,
                format!(
                    "Cannot find name '{name}'. Include the corresponding Node.js declarations."
                ),
            );
        }
        if name.len() >= 6 {
            for (length, _) in name.char_indices().rev().take(name.len() / 3) {
                let prefix = &name[..length];
                if self.globals.types.contains_key(prefix) {
                    return issue(
                        ast,
                        site.id,
                        2552,
                        format!("Cannot find name '{name}'. Did you mean '{prefix}'?"),
                    );
                }
            }
        }
        issue(ast, site.id, 2304, format!("Cannot find name '{name}'."))
    }

    fn check_module(&self, site: Site, result: &mut Vec<Issue>) -> Option<Issue> {
        let ast = self.ast(site);
        let source = ast.field(site.id, F::Source)?;
        let specifier = ast.plain_string(source)?;
        let module = self.module_candidate(site, specifier);
        if self.files[site.file].esm
            && specifier.starts_with('.')
            && let Some((code, suffix)) = missing_extension(specifier, module.map(|(_, ext)| ext))
        {
            return Some(issue(
                ast,
                source,
                code,
                format!("Relative ECMAScript imports require an explicit file extension.{suffix}"),
            ));
        }
        if let Some((module, _)) = module {
            return self.resolved_policy(site, source, specifier, module, result);
        }
        Some(issue(
            ast,
            source,
            if specifier.starts_with("node:") {
                2591
            } else if ast.kind(site.id) == K::ImportStatement
                && !ast
                    .children(site.id)
                    .any(|id| ast.kind(id) == K::ImportClause)
            {
                2882
            } else {
                2307
            },
            format!("Cannot find module '{specifier}' or its type declarations."),
        ))
    }

    fn check_import(&self, site: Site) -> Option<Issue> {
        let ast = self.ast(site);
        let (module, name) = self.imported(site)?;
        if self.exported(module, name).is_some() || self.ast(module).kind(module.id) == K::Module {
            return None;
        }
        if !self.files[module.file].module && self.files[module.file].checked {
            return None;
        }
        let at = ast.field(site.id, F::Name)?;
        Some(issue(
            ast,
            at,
            2305,
            format!("Module has no exported member '{name}'."),
        ))
    }

    fn check_declaration(&self, site: Site) -> Option<Issue> {
        let expected = self.field(site, F::Type)?;
        let value = self.field(site, F::Value)?;
        let name = self.field(site, F::Name)?;
        let target = self.infer(expected);
        let target = if self.ast(site).token(site.id, "?").is_some() {
            target.optional()
        } else {
            target
        };
        self.assignment(value, &target, name.id)
    }

    fn check_assignment(&self, site: Site) -> Option<Issue> {
        let left = self.field(site, F::Left)?;
        let right = self.field(site, F::Right)?;
        if let Some(decl) = self.declaration(left) {
            let ast = self.ast(decl);
            if self.ast(left).kind(left.id) == K::Ident
                && ast.is(
                    decl.id,
                    &[K::FunctionDecl, K::GeneratorDecl, K::FunctionSig],
                )
            {
                return Some(issue(
                    self.ast(site),
                    left.id,
                    2630,
                    format!(
                        "Cannot assign to '{}' because it is a function.",
                        self.text(left)
                    ),
                ));
            }
            if ast.kind(decl.id) == K::Declarator
                && ast
                    .parent(decl.id)
                    .is_some_and(|id| ast.token(id, "const").is_some())
            {
                return Some(issue(
                    self.ast(site),
                    left.id,
                    2588,
                    format!(
                        "Cannot assign to '{}' because it is a constant.",
                        self.text(left)
                    ),
                ));
            }
        }
        let expected = self
            .assigned_member(left)
            .unwrap_or_else(|| self.expression(left));
        self.assignment(right, &expected, left.id)
    }

    fn assigned_member(&self, target: Site) -> Option<Type<'a>> {
        let ast = self.ast(target);
        if ast.kind(target.id) != K::Member {
            return None;
        }
        let key = ast.property_name(target.id)?;
        self.setter_type(&self.infer(self.field(target, F::Object)?), key)
    }

    pub(super) fn nullable_operand(&self, object: Site, ty: &Type) -> Option<Issue> {
        let ast = self.ast(object);
        if self.options.strict_null_checks()
            && let Union(items) = ty
            && items
                .iter()
                .any(|item| matches!(item, Atom("undefined" | "null")))
        {
            let null = items.iter().any(|item| matches!(item, Atom("null")));
            return Some(issue(
                ast,
                object.id,
                nullable_code(ast, object.id, null),
                format!(
                    "'{}' is possibly '{}'.",
                    ast.excerpt(object.id),
                    if null { "null" } else { "undefined" }
                ),
            ));
        }
        None
    }

    fn check_arithmetic(&self, site: Site) -> Option<Issue> {
        let ast = self.ast(site);
        if !super::infer::is_arithmetic(ast.operator(site.id)) {
            return None;
        }
        let valid = Type::union([Atom("number"), Atom("bigint")]);
        for (field, code) in [(F::Left, 2362), (F::Right, 2363)] {
            let operand = self.field(site, field)?;
            let ty = self.infer(operand);
            if let Some(issue) = self.nullable_operand(operand, &ty) {
                return Some(issue);
            }
            if !self.compatible(&ty, &valid) {
                return Some(issue(
                    ast,
                    operand.id,
                    code,
                    format!("Type '{}' is not a numeric operand.", ty.label(self)),
                ));
            }
        }
        None
    }

    fn check_yield(&self, site: Site) -> Option<Issue> {
        let ast = self.ast(site);
        if ast.token(site.id, "*").is_some() {
            return None;
        }
        let function = ast
            .near_ancestors(site.id)
            .find(|&id| ast.is_function(id))?;
        let Generator(types) = self.infer(self.annotation(site.at(function))?) else {
            return None;
        };
        let value = self.first(site)?;
        if let Union(options) = self.infer(value)
            && options.iter().any(|ty| matches!(ty, Atom("void")))
            && !matches!(
                types[0],
                Opaque | Atom("void" | "any" | "unknown") | Union(_)
            )
        {
            return Some(self.mismatch(value, value.id, &types[0]));
        }
        self.assignment(value, &types[0], value.id)
    }

    fn check_return(&self, site: Site) -> Option<Issue> {
        let ast = self.ast(site);
        let function = ast
            .near_ancestors(site.id)
            .find(|&id| ast.is_function(id))?;
        let value = self.first(site)?;
        let annotation = self.annotation(site.at(function))?;
        self.return_value(
            site.at(function),
            annotation,
            value,
            ast.tokens(site.id).next()?,
        )
    }

    fn check_arrow(&self, site: Site) -> Option<Issue> {
        let annotation = self.annotation(site)?;
        let body = self.field(site, F::Body)?;
        if self.ast(site).kind(body.id) == K::Block {
            return None;
        }
        self.return_value(site, annotation, body, body.id)
    }

    fn return_value(&self, function: Site, annotation: Site, value: Site, at: Id) -> Option<Issue> {
        let ast = self.ast(function);
        let mut target = self.infer(annotation);
        if ast.is(function.id, &[K::Generator, K::GeneratorDecl])
            && let Generator(types) = &target
        {
            target = types[1].clone();
        }
        if ast.token(function.id, "async").is_some() {
            target = self.awaited(target);
            let actual = self.awaited(self.infer(value));
            if self.compatible(&actual, &target) {
                return self.extra_property(value, &target);
            }
            return Some(issue(
                ast,
                at,
                2322,
                format!(
                    "The awaited return type '{}' is not assignable to '{}'.",
                    actual.label(self),
                    target.label(self)
                ),
            ));
        }
        self.assignment(value, &target, at)
    }

    pub(super) fn assignment(&self, value: Site, expected: &Type<'a>, at: Id) -> Option<Issue> {
        let ast = self.ast(value);
        let actual = self.infer(value);
        if self.compatible(&actual, expected) {
            return self.extra_property(value, expected);
        }
        if ast.kind(value.id) == K::Array {
            if let Some(issue) = self.array_error(value, expected) {
                return Some(issue);
            }
        }
        if let Some(issue) = self.shape_error(value, at, expected, 0) {
            return Some(issue);
        }
        Some(self.mismatch(value, at, expected))
    }

    pub(super) fn extra_property(&self, value: Site, expected: &Type<'a>) -> Option<Issue> {
        let ast = self.ast(value);
        if ast.kind(value.id) != K::Object {
            return None;
        }
        let (Shape(target) | Applied(target, _)) = expected.clone().without_null() else {
            return None;
        };
        if self.structural_members(target)?.is_empty() {
            return None;
        }
        for property in ast.children(value.id) {
            let Some(key) = ast.field(property, F::Key) else {
                continue;
            };
            if ast.kind(key) != K::PropId {
                continue;
            }
            if self.property(expected, ast.text(key)).is_none() {
                return Some(issue(
                    ast,
                    key,
                    2353,
                    format!(
                        "Unknown property '{}' in an object of type '{}'.",
                        ast.text(key),
                        expected.label(self)
                    ),
                ));
            }
        }
        None
    }

    fn array_error(&self, value: Site, expected: &Type<'a>) -> Option<Issue> {
        let ast = self.ast(value);
        // The positions behind a spread element are not looked up.
        let children = (ast.children(value.id)).take_while(|&child| ast.kind(child) != K::Spread);
        for (index, child) in children.enumerate() {
            let target = match expected {
                Array(item) => Some(item.as_ref()),
                Tuple(items) => items.get(index),
                _ => None,
            };
            if let Some(target) = target
                && !self.compatible(&self.infer(value.at(child)), target)
            {
                return Some(self.mismatch(value.at(child), child, target));
            }
        }
        None
    }

    fn shape_error(&self, value: Site, at: Id, expected: &Type<'a>, depth: u8) -> Option<Issue> {
        let ast = self.ast(value);
        if depth >= 12 || ast.kind(value.id) != K::Object {
            return None;
        }
        let (Shape(target) | Applied(target, _)) = expected.clone().without_null() else {
            return None;
        };
        let actual = self.infer(value);
        for &(key, optional) in self.structural_members(target)?.iter() {
            if !optional && self.property(&actual, key).is_none() {
                return Some(issue(
                    ast,
                    at,
                    2741,
                    format!(
                        "Property '{key}' is missing but required in '{}'.",
                        expected.label(self)
                    ),
                ));
            }
        }
        for member in ast.children(value.id) {
            let Some(key) = ast.field(member, F::Key) else {
                continue;
            };
            if let Some(name) = self.member_name(value.at(member))
                && let Some(target) = self.property(expected, name)
                && !self.compatible(&self.infer(value.at(member)), &target)
            {
                if let Some(child) = self.field(value.at(member), F::Value)
                    && let Some(problem) = self.shape_error(child, key, &target, depth + 1)
                {
                    return Some(problem);
                }
                return Some(self.mismatch(value.at(member), key, &target));
            }
        }
        None
    }

    fn mismatch(&self, value: Site, at: Id, expected: &Type) -> Issue {
        issue(
            self.ast(value),
            at,
            2322,
            format!(
                "Cannot assign '{}' to '{}'.",
                self.infer(value).label(self),
                expected.label(self)
            ),
        )
    }

    fn check_access(&self, site: Site) -> Option<Issue> {
        let ast = self.ast(site);
        let object = self.field(site, F::Object)?;
        let property = self.field(site, F::Property)?;
        let name = self.text(property);
        let ty = self.infer(object);
        if self.options.no_implicit_any()
            && ast.is_ident(object.id, "globalThis")
            && self.declaration(object).is_none()
            && !is_builtin(name, self.options.browser)
            && !self.globals.values.contains_key(name)
        {
            return Some(issue(
                ast,
                property.id,
                7017,
                format!("Global property '{name}' has no declared type."),
            ));
        }
        let (receiver, optional) = self.receiver(site, object, &ty);
        if !optional && let Some(issue) = self.nullable_operand(object, &ty) {
            return Some(issue);
        }
        if self.property(&receiver, name).is_some() {
            return None;
        }
        Some(issue(
            ast,
            property.id,
            2339,
            format!(
                "Property '{name}' does not exist on type '{}'.",
                ty.label(self)
            ),
        ))
    }

    fn implicit_return(&self, site: Site) -> Option<Issue> {
        let ast = self.ast(site);
        if ast.children(site.id).any(|id| {
            ast.is(
                id,
                &[
                    K::TypeAnnotation,
                    K::PredicateAnnotation,
                    K::AssertsAnnotation,
                ],
            )
        }) || self.class_constructor(site)
            || ast.token(site.id, "set").is_some()
            || ast.token(site.id, "get").is_some()
        {
            return None;
        }
        let name = self.member_name(site)?;
        Some(issue(
            ast,
            site.id,
            7010,
            format!("'{name}' implicitly returns 'any'."),
        ))
    }

    fn implicit_any(&self, site: Site) -> Option<Issue> {
        let ast = self.ast(site);
        let mut pattern = ast.field(site.id, F::Pattern)?;
        if ast.field(site.id, F::Type).is_some() || ast.field(site.id, F::Value).is_some() {
            return None;
        }
        let function = ast.parent(site.id).and_then(|id| ast.parent(id))?;
        if ast.kind(function) == K::Method
            && ast.token(function, "set").is_some()
            && let Some(name) = self.member_name(site.at(function))
            && ast.children(ast.parent(function)?).any(|id| {
                ast.kind(id) == K::Method
                    && ast.token(id, "get").is_some()
                    && self.member_name(site.at(id)) == Some(name)
            })
        {
            return None;
        }
        if ast.is(function, &[K::Function, K::Arrow]) {
            if !self.unresolved_callback(site.at(function)) {
                return None;
            }
            if ast.kind(pattern) == K::ObjectPattern {
                pattern = ast
                    .children(pattern)
                    .find(|&id| ast.kind(id) == K::ShorthandPattern)?;
                return Some(issue(
                    ast,
                    pattern,
                    7031,
                    format!(
                        "Binding element '{}' implicitly has type 'any'.",
                        ast.text(pattern)
                    ),
                ));
            }
        } else if !ast.is(function, &[K::FunctionDecl, K::GeneratorDecl, K::Method])
            || ast.parent_kind(function) == K::Object
        {
            return None;
        }
        if ast.kind(pattern) != K::Ident {
            return None;
        }
        Some(issue(
            ast,
            pattern,
            7006,
            format!(
                "Parameter '{}' implicitly has type 'any'.",
                ast.text(pattern)
            ),
        ))
    }
}

fn nullable_code(ast: &Ast, mut expr: Id, null: bool) -> u32 {
    for _ in 0..16 {
        expr = ast.peel(expr);
        if ast.kind(expr) == K::Ident {
            return if null { 18047 } else { 18048 };
        }
        let Some(receiver) = ast.field(expr, F::Object) else {
            break;
        };
        expr = receiver;
    }
    if null { 2531 } else { 2532 }
}

fn uninitialized_local(ast: &Ast, id: Id) -> bool {
    ast.kind(id) == K::Declarator
        && !ast.nodes[id].ambient
        && ast.field(id, F::Value).is_none()
        && ast.field(id, F::Type).is_some()
        && ast.token(id, "!").is_none()
}

fn asserted(ast: &Ast, id: Id) -> bool {
    ast.near_ancestors(id)
        .find(|&node| ast.kind(node) != K::Paren)
        .is_some_and(|node| ast.kind(node) == K::NonNull)
}

fn execution_scope(ast: &Ast, id: Id) -> Option<Id> {
    ast.near_ancestors(id).find(|&parent| {
        if ast.kind(parent) == K::Program {
            return true;
        }
        if !ast.is_function(parent) {
            return false;
        }
        !ast.near_ancestors(parent)
            .find(|&node| ast.kind(node) != K::Paren)
            .is_some_and(|node| ast.kind(node) == K::Call && ast.callee(node) == Some(parent))
    })
}

pub(super) fn issue(ast: &Ast, id: Id, code: u32, message: String) -> Issue {
    Issue {
        code,
        range: ast.range(id),
        message,
    }
}

fn missing_extension(specifier: &str, suffix: Option<&str>) -> Option<(u32, String)> {
    let name = specifier.trim_end_matches('/').rsplit('/').next()?;
    let directory = suffix.is_some_and(|suffix| suffix.starts_with('/'));
    let dot = matches!(name, "." | "..");
    let extension = name
        .rsplit_once('.')
        .is_some_and(|(base, end)| !base.is_empty() && !end.is_empty());
    if !dot && !directory && extension {
        return None;
    }
    let (code, suggestion) = if directory {
        let path = specifier.trim_end_matches('/');
        (if dot { 2307 } else { 2834 }, format!("{path}/index.js"))
    } else if dot || specifier.ends_with('/') {
        return Some((if dot { 2307 } else { 2834 }, String::new()));
    } else if matches!(suffix, Some(".ts" | ".d.ts" | ".tsx" | ".js")) {
        (2835, format!("{specifier}.js"))
    } else {
        return Some((2834, String::new()));
    };
    Some((code, format!(" Did you mean '{suggestion}'?")))
}

fn meaning_of(access: Access) -> Meaning {
    match access {
        Access::Namespace => Meaning::Namespace,
        Access::Read | Access::Write | Access::ReadWrite | Access::TypeOf => Meaning::Value,
        _ => Meaning::Type,
    }
}

pub(super) fn is_builtin(name: &str, browser: bool) -> bool {
    matches!(name, "globalThis" | "arguments" | "undefined")
        || libraries(browser).any(|lib| lib.values.binary_search(&name).is_ok())
}

pub(super) fn is_library_type(name: &str, browser: bool) -> bool {
    libraries(browser).any(|lib| lib.types.binary_search(&name).is_ok())
}

fn libraries(browser: bool) -> impl Iterator<Item = &'static Library> {
    use std::sync::LazyLock;
    static ECMASCRIPT: LazyLock<Library> = LazyLock::new(|| Library {
        values: include_str!("ecmascript/values.txt").lines().collect(),
        types: include_str!("ecmascript/types.txt").lines().collect(),
    });
    static DOM: LazyLock<Library> = LazyLock::new(|| Library {
        values: include_str!("dom/values.txt").lines().collect(),
        types: include_str!("dom/types.txt").lines().collect(),
    });
    std::iter::once(&*ECMASCRIPT).chain(browser.then(|| &*DOM))
}
