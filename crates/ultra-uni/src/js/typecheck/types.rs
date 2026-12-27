use std::rc::Rc;

use super::{F, K, Project, Site};

#[derive(Clone)]
pub(super) enum Type<'a> {
    /// No evidence for a diagnostic, distinct from the source-level type `unknown`.
    Opaque,
    Evolving,
    Atom(&'static str),
    Literal(&'static str, &'a str),
    Parameter(Site),
    Shape(Site),
    Class(Site),
    Applied(Site, Rc<[Self]>),
    Function(Site),
    Module(Site),
    Array(Rc<Self>),
    Tuple(Rc<[Self]>),
    Union(Rc<[Self]>),
    Intersection(Rc<[Self]>),
    UnknownProperty(&'a str),
    Conditional(Site),
    Promise(Rc<Self>),
    PromiseLike(Rc<Self>),
    Generator(Rc<[Self; 2]>),
    Iteration(Rc<[Self; 2]>),
    Window,
    Augmented(Site),
}

impl<'a> Type<'a> {
    pub(super) fn instance_shape(self) -> Self {
        match self {
            Self::Class(site) => Self::Shape(site),
            other => other,
        }
    }

    pub(super) fn awaited(self) -> Self {
        match self {
            Self::Promise(item) | Self::PromiseLike(item) => (*item).clone(),
            Self::Union(items) => Type::union(items.iter().map(|item| {
                if let Self::Promise(inner) | Self::PromiseLike(inner) = item {
                    (**inner).clone()
                } else {
                    item.clone()
                }
            })),
            other => other,
        }
    }

    pub(super) fn wide(&self) -> Self {
        match self {
            Self::Literal(kind, _) => Self::Atom(kind),
            _ => self.clone(),
        }
    }

    pub(super) fn unknown(&self) -> bool {
        matches!(
            self,
            Self::Opaque
                | Self::Evolving
                | Self::Conditional(_)
                | Self::Parameter(_)
                | Self::Atom("any" | "never")
        )
    }

    // code-gauge-allow functionNcss -- each arm supplies the diagnostic label of one type
    pub(super) fn label(&self, project: &Project) -> String {
        match self {
            Self::Atom(name) => (*name).into(),
            Self::Literal("string", text) => format!("{text:?}"),
            Self::Literal(_, text) => (*text).into(),
            Self::Array(_) | Self::Tuple(_) => "array".into(),
            Self::Function(_) => "function".into(),
            Self::Generator(_) => "Generator".into(),
            Self::Iteration(_) => "IteratorResult".into(),
            Self::Window => "Window".into(),
            Self::Promise(_) => "Promise".into(),
            Self::PromiseLike(_) => "PromiseLike".into(),
            Self::Module(_) => "module".into(),
            Self::Union(items) => items
                .iter()
                .take(6)
                .map(|item| item.label(project))
                .collect::<Vec<_>>()
                .join(" | "),
            Self::Intersection(_) => "intersection".into(),
            Self::UnknownProperty(name) => format!("Record<{name:?}, unknown>"),
            Self::Conditional(_) => "conditional".into(),
            Self::Shape(site)
            | Self::Class(site)
            | Self::Augmented(site)
            | Self::Applied(site, _)
            | Self::Parameter(site) => project
                .field(*site, F::Name)
                .map_or_else(|| "object".to_owned(), |name| project.text(name).to_owned()),
            Self::Opaque | Self::Evolving => "any".into(),
        }
    }
}

impl<'a> Project<'a> {
    pub(super) fn compatible(&self, actual: &Type<'a>, expected: &Type<'a>) -> bool {
        let mut budget = 1024;
        self.compare(actual, expected, 0, &mut budget)
    }

    // code-gauge-allow functionNcss -- order matters when both sides are composite types
    fn compare(
        &self,
        actual: &Type<'a>,
        expected: &Type<'a>,
        depth: usize,
        budget: &mut usize,
    ) -> bool {
        use Type::*;
        if depth > 32
            || *budget == 0
            || actual.unknown()
            || matches!(
                expected,
                Opaque | Evolving | Conditional(_) | Parameter(_) | Atom("any" | "unknown")
            )
        {
            return true;
        }
        *budget -= 1;
        let mut compare = |a: &Type<'a>, b: &Type<'a>| self.compare(a, b, depth + 1, budget);
        match (actual, expected) {
            (Atom("null" | "undefined"), _) if !self.options.strict => true,
            (Atom("undefined"), Atom("void")) => true,
            (Union(types), _) => types.iter().all(|a| compare(a, expected)),
            (_, Union(types)) => types.iter().any(|b| compare(actual, b)),
            (_, Intersection(types)) => types.iter().all(|b| compare(actual, b)),
            (Intersection(types), _) => types.iter().any(|a| compare(a, expected)),
            (Atom(a) | Literal(a, _), Atom(b)) => a == b,
            (Literal(a, x), Literal(b, y)) => a == b && same_literal(a, x, y),
            (Array(a), Array(b)) | (Promise(a) | PromiseLike(a), Promise(b) | PromiseLike(b)) => {
                compare(a, b)
            }
            (Tuple(a), Array(b)) => a.iter().all(|item| compare(item, b)),
            (Tuple(a), Tuple(b)) => {
                a.len() == b.len() && a.iter().zip(b.iter()).all(|(x, y)| compare(x, y))
            }
            (Class(a), Class(b)) | (Shape(a), Shape(b)) | (Module(a), Module(b)) if a == b => true,
            (Generator(a), Generator(b)) => compare(&a[0], &b[0]) && compare(&a[1], &b[1]),
            (_, Shape(b) | Applied(b, _)) => self.matches_shape(actual, expected, *b, &mut compare),
            (_, Class(target)) => {
                self.constructor_compatible(actual, *target, &mut compare)
                    && self.matches_shape(actual, expected, *target, &mut compare)
            }
            (_, Function(_)) => self.callable(actual).is_some(),
            (Window, Window) => true,
            (_, Atom("object")) => !matches!(
                actual,
                Atom(
                    "number"
                        | "string"
                        | "bigint"
                        | "boolean"
                        | "symbol"
                        | "void"
                        | "null"
                        | "undefined"
                ) | Literal(_, _)
            ),
            _ => false,
        }
    }

    fn matches_shape(
        &self,
        actual: &Type<'a>,
        expected: &Type<'a>,
        b: Site,
        compare: &mut impl FnMut(&Type<'a>, &Type<'a>) -> bool,
    ) -> bool {
        let Some(members) = self.members_for(b, matches!(expected, Type::Class(_))) else {
            return true;
        };
        members
            .into_iter()
            .all(|(key, optional)| match self.property(actual, key) {
                Some(value) => compare(
                    &value,
                    &self.property(expected, key).unwrap_or(Type::Opaque),
                ),
                None => optional,
            })
    }

    pub(super) fn structural_members(&self, target: Site) -> Option<Vec<(&'a str, bool)>> {
        self.members_for(target, false)
    }

    fn members_for(&self, target: Site, class_value: bool) -> Option<Vec<(&'a str, bool)>> {
        let mut members = Vec::new();
        let complete = self.visit_hierarchy(target, class_value, |owner, partial| {
            let ast = self.ast(owner);
            let body = ast.field(owner.id, F::Body).unwrap_or(owner.id);
            for member in ast.children(body) {
                if ast.is(
                    member,
                    &[K::PropertySignature, K::Field, K::MethodSig, K::Method],
                ) && let Some(key) = self.structural_key(owner.at(member), class_value)
                {
                    members.push((key, partial || ast.token(member, "?").is_some()));
                    if members.len() > 1024 {
                        return false;
                    }
                }
            }
            true
        });
        complete.then_some(members)
    }

    pub(super) fn receiver(&self, site: Site, object: Site, ty: &Type<'a>) -> (Type<'a>, bool) {
        if self.ast(site).field(site.id, F::OptionalChain).is_some()
            || self.short_circuits.borrow().contains(&object)
        {
            (ty.clone().without_null(), true)
        } else {
            (ty.clone(), false)
        }
    }

    pub(super) fn property(&self, ty: &Type<'a>, key: &str) -> Option<Type<'a>> {
        self.project_property(ty, key, 0, &mut 1024)
    }

    fn project_property(
        &self,
        ty: &Type<'a>,
        key: &str,
        depth: usize,
        budget: &mut usize,
    ) -> Option<Type<'a>> {
        if depth >= 32 || *budget == 0 {
            return Some(Type::Opaque);
        }
        *budget -= 1;
        let mut nested = |ty: &Type<'a>| self.project_property(ty, key, depth + 1, budget);
        if let Type::Union(options) = ty {
            let mut results = Vec::new();
            for option in options.iter() {
                if !matches!(option, Type::Atom("null" | "undefined")) {
                    results.push(nested(option)?);
                }
            }
            return Some(Type::union(results));
        }
        if let Type::Intersection(parts) = ty {
            return intersection_member(parts.iter().filter_map(nested));
        }
        if let Type::Shape(owner) = ty
            && let Some(clause) = self.mapped_clause(*owner)
            && let Some((source, excluded)) = self.mapped_keys(clause)
        {
            if excluded == Some(key) {
                return None;
            }
            return nested(&source);
        }
        if let Type::Module(module) = ty {
            return self
                .resolve_export(*module, key, false, nested)
                .map(|binding| binding.infer(self));
        }
        self.direct_property(ty, key)
    }

    fn direct_property(&self, ty: &Type<'a>, key: &str) -> Option<Type<'a>> {
        use Type::*;
        match ty {
            UnknownProperty(name) => (*name == key).then_some(Atom("unknown")),
            Shape(site) => self.member(*site, key, false),
            Class(site) => self.member(*site, key, true),
            Augmented(site) => self.member(*site, key, false).or(Some(Opaque)),
            Applied(site, args) => {
                let value = self.member(*site, key, false)?;
                Some(value.substitute(|param| {
                    self.type_parameter_index(*site, param)
                        .and_then(|index| args.get(index))
                        .cloned()
                        .unwrap_or(Parameter(param))
                }))
            }
            _ => self.builtin_property(ty, key),
        }
    }

    fn builtin_property(&self, ty: &Type<'a>, key: &str) -> Option<Type<'a>> {
        use Type::*;
        let library = |name: &str| {
            self.globals
                .types
                .get(name)
                .and_then(|&owner| self.member(owner, key, false))
        };
        match ty {
            Iteration(_) if key == "done" => Some(Atom("boolean")),
            Iteration(values) if key == "value" => Some(Type::union(values.iter().cloned())),
            Window => library("Window").or_else(|| {
                (super::diagnostics::is_builtin(key, self.options.browser)
                    || self.globals.values.contains_key(key))
                .then_some(Opaque)
            }),
            Function(site) => Some(
                self.merged_value(*site, key)
                    .map(|member| self.infer(member))
                    .or_else(|| {
                        self.options
                            .strict
                            .then(|| library("CallableFunction"))
                            .flatten()
                    })
                    .or_else(|| library("Function"))
                    .unwrap_or(Opaque),
            ),
            Array(_) | Tuple(_) | Atom("string") | Literal("string", _) if key == "length" => {
                Some(Atom("number"))
            }
            Array(_) | Tuple(_) => Some(Opaque),
            Atom(kind) | Literal(kind, _)
                if matches!(*kind, "string" | "number" | "boolean" | "bigint") =>
            {
                primitive_method(kind, key).then_some(Opaque)
            }
            Atom("null" | "undefined" | "void") => None,
            _ => Some(Opaque),
        }
    }

    fn member(&self, site: Site, key: &str, class_value: bool) -> Option<Type<'a>> {
        let mut found = None;
        let complete = self.visit_hierarchy(site, class_value, |owner, partial| {
            let static_members = class_value
                && self
                    .ast(owner)
                    .is(owner.id, &[K::Class, K::ClassDecl, K::AbstractClassDecl]);
            found = if class_value && let Some(member) = self.merged_value(owner, key) {
                Some(self.infer(member))
            } else {
                self.own_member(owner, key, static_members)
                    .map(|value| if partial { value.optional() } else { value })
            };
            found.is_none()
        });
        found.or_else(|| (!complete || object_member(key)).then_some(Type::Opaque))
    }

    pub(super) fn visit_hierarchy(
        &self,
        site: Site,
        class_value: bool,
        mut visit: impl FnMut(Site, bool) -> bool,
    ) -> bool {
        let mut pending = vec![(site, false)];
        let mut visited = std::collections::HashSet::new();
        let mut complete = true;
        while let Some((owner, partial)) = pending.pop() {
            if !visited.insert((owner, partial)) {
                continue;
            }
            if visited.len() > 256 || !visit(owner, partial) {
                return false;
            }
            if !class_value {
                if let Some(primary) = self.primary_interfaces.get(&owner) {
                    pending.push((*primary, partial));
                } else if let Some(extra) = self.augmentations.get(&owner) {
                    pending.extend(extra.iter().map(|item| (*item, partial)));
                }
            }
            complete &= self.complete_owner(owner);
            complete &= self.add_bases(owner, &mut pending, class_value, partial);
        }
        complete
    }

    fn complete_owner(&self, owner: Site) -> bool {
        if !self.files[owner.file].path.is_empty() {
            return true;
        }
        static COMPLETE: std::sync::LazyLock<Vec<&str>> =
            std::sync::LazyLock::new(|| include_str!("browser-complete.txt").lines().collect());
        self.field(owner, F::Name)
            .is_some_and(|name| COMPLETE.binary_search(&self.text(name)).is_ok())
    }

    fn add_bases(
        &self,
        site: Site,
        pending: &mut Vec<(Site, bool)>,
        class_value: bool,
        optional: bool,
    ) -> bool {
        let ast = self.ast(site);
        if !ast.is(
            site.id,
            &[K::Interface, K::ClassDecl, K::Class, K::AbstractClassDecl],
        ) {
            return true;
        }
        let mut complete = true;
        for clause in ast.children(site.id) {
            let instance = ast.kind(clause) == K::ClassHeritage && !class_value;
            let mut add = |id| {
                complete &= self.collect_bases(site.at(id), instance, optional, pending);
            };
            match ast.kind(clause) {
                K::ExtendsType => ast.children(clause).for_each(add),
                K::ClassHeritage => {
                    if let Some(value) = ast
                        .extends_clause(clause)
                        .and_then(|id| ast.field(id, F::Value))
                    {
                        add(value)
                    }
                }
                _ => {}
            }
        }
        complete
    }

    fn collect_bases(
        &self,
        site: Site,
        instance: bool,
        optional: bool,
        pending: &mut Vec<(Site, bool)>,
    ) -> bool {
        let inner = self.partial_base(site);
        let ty = self.infer(inner.unwrap_or(site));
        let base = if instance {
            let Some(base) = self.instance(ty, None) else {
                return false;
            };
            base
        } else {
            ty
        };
        let mut work = vec![&base];
        let mut complete = true;
        for _ in 0..256 {
            match work.pop() {
                None => return complete,
                Some(Type::Intersection(parts)) if work.len() + parts.len() <= 256 => {
                    work.extend(parts.iter())
                }
                Some(Type::Applied(owner, _) | Type::Shape(owner) | Type::Class(owner)) => {
                    pending.push((*owner, optional || inner.is_some()))
                }
                _ => complete = false,
            }
        }
        false
    }

    fn partial_base(&self, site: Site) -> Option<Site> {
        let ast = self.ast(site);
        if ast.kind(site.id) != K::GenericType || ast.text(ast.first(site.id)?) != "Partial" {
            return None;
        }
        let args = ast
            .children(site.id)
            .find(|&id| ast.kind(id) == K::TypeArgs)?;
        Some(site.at(ast.first(args)?))
    }

    pub(super) fn own_member(&self, site: Site, key: &str, class_value: bool) -> Option<Type<'a>> {
        let ast = self.ast(site);
        let body = ast.field(site.id, F::Body).unwrap_or(site.id);
        if class_value && key == "prototype" {
            return Some(Type::Shape(site));
        }
        let mut incomplete = false;
        for member in ast
            .children(body)
            .filter(|&id| class_value == ast.token(id, "static").is_some())
        {
            if ast.is(member, &[K::CallSig, K::ConstructSig]) {
                // Function.prototype is any in the standard library. An explicit member can be more precise.
                incomplete |= matches!(key, "call" | "bind" | "apply" | "prototype");
            }
            if ast.kind(member) == K::Spread
                || (ast.kind(member) == K::IndexSig && accepts_index(ast, member, key))
            {
                incomplete = true;
                continue;
            }
            if !class_value && let Some(ty) = self.parameter_property(site.at(member), key) {
                return Some(ty);
            }
            if self.class_constructor(site.at(member))
                || self.member_name(site.at(member)) != Some(key)
            {
                continue;
            }
            return Some(self.member_type(site.at(member)));
        }
        incomplete.then_some(Type::Opaque)
    }

    pub(super) fn symbol_binding(&self, key: Site) -> Option<Site> {
        if self.ast(key).kind(key.id) != K::Ident {
            return None;
        }
        let mut decl = self.declaration(key)?;
        if self.ast(decl).kind(decl.id) == K::ImportSpecifier {
            let (module, name) = self.imported(decl)?;
            decl = self.exported(module, name)?.declaration()?;
        }
        let ast = self.ast(decl);
        if ast.kind(decl.id) != K::Declarator || ast.token(ast.parent(decl.id)?, "const").is_none()
        {
            return None;
        }
        let call = ast.field(decl.id, F::Value)?;
        let symbol = ast.callee(call)?;
        (ast.kind(call) == K::Call
            && ast.is_ident(symbol, "Symbol")
            && self.declaration(decl.at(symbol)).is_none())
        .then_some(decl)
    }

    pub(super) fn symbol_property(&self, receiver: &Type<'a>, symbol: Site) -> Option<Type<'a>> {
        let choices = match receiver {
            Type::Intersection(parts) => parts.as_ref(),
            value => std::slice::from_ref(value),
        };
        choices.iter().find_map(|part| {
            let (Type::Shape(owner) | Type::Applied(owner, _)) = part else {
                return None;
            };
            let ast = self.ast(*owner);
            let body = ast.field(owner.id, F::Body).unwrap_or(owner.id);
            ast.children(body).find_map(|field| {
                let name = ast
                    .field(field, F::Name)
                    .or_else(|| ast.field(field, F::Key))?;
                if ast.kind(name) != K::Computed
                    || self.symbol_binding(owner.at(ast.first(name)?)) != Some(symbol)
                {
                    return None;
                }
                Some(self.member_type(owner.at(field)))
            })
        })
    }

    fn member_type(&self, site: Site) -> Type<'a> {
        let ty = self.infer(site);
        if self.ast(site).token(site.id, "?").is_some() {
            ty.optional()
        } else {
            ty
        }
    }

    fn structural_key(&self, member: Site, class_value: bool) -> Option<&'a str> {
        let ast = self.ast(member);
        if ast.token(member.id, "static").is_some() != class_value || self.class_constructor(member)
        {
            return None;
        }
        self.member_name(member)
    }

    pub(super) fn class_constructor(&self, member: Site) -> bool {
        let ast = self.ast(member);
        ast.parent_kind(member.id) == K::ClassBody
            && ast.is(member.id, &[K::Method, K::MethodSig])
            && ast
                .field(member.id, F::Name)
                .is_some_and(|key| ast.text(key) == "constructor")
    }

    pub(super) fn member_name(&self, member: Site) -> Option<&'a str> {
        let ast = self.ast(member);
        let id = member.id;
        if ast.kind(id) == K::ShorthandProp {
            return Some(ast.text(id));
        }
        let name = ast.field(id, F::Key).or_else(|| ast.field(id, F::Name))?;
        if ast.kind(name) == K::Computed
            && let Some(key) = ast.first(name)
            && ast.is(key, &[K::Ident, K::Str])
            && let Type::Literal("string", key) = self.infer(member.at(key))
        {
            return Some(key);
        }
        Some(ast.plain_string(name).unwrap_or_else(|| ast.text(name)))
    }

    fn parameter_property(&self, method: Site, key: &str) -> Option<Type<'a>> {
        let ast = self.ast(method);
        if ast.kind(method.id) != K::Method {
            return None;
        }
        let params = ast.field(method.id, F::Parameters)?;
        let parameter = ast.children(params).find(|&param| {
            ast.is_parameter_property(param)
                && ast
                    .field(param, F::Pattern)
                    .is_some_and(|name| ast.text(name) == key)
        })?;
        Some(self.infer(method.at(parameter)))
    }
}

fn object_member(name: &str) -> bool {
    matches!(
        name,
        "valueOf"
            | "toString"
            | "toLocaleString"
            | "constructor"
            | "hasOwnProperty"
            | "isPrototypeOf"
            | "propertyIsEnumerable"
    )
}

fn primitive_method(kind: &str, name: &str) -> bool {
    if object_member(name) {
        return true;
    }
    match kind {
        "number" => matches!(name, "toFixed" | "toPrecision" | "toExponential"),
        "string" => matches!(
            name,
            "at" | "charAt"
                | "charCodeAt"
                | "codePointAt"
                | "concat"
                | "endsWith"
                | "includes"
                | "indexOf"
                | "lastIndexOf"
                | "localeCompare"
                | "match"
                | "matchAll"
                | "normalize"
                | "padEnd"
                | "padStart"
                | "repeat"
                | "replace"
                | "replaceAll"
                | "search"
                | "slice"
                | "split"
                | "startsWith"
                | "substring"
                | "substr"
                | "toLowerCase"
                | "toUpperCase"
                | "toLocaleLowerCase"
                | "toLocaleUpperCase"
                | "trim"
                | "trimEnd"
                | "trimStart"
                | "trimLeft"
                | "trimRight"
                | "isWellFormed"
                | "toWellFormed"
        ),
        _ => false,
    }
}

fn accepts_index(ast: &super::Ast, member: super::Id, key: &str) -> bool {
    !ast.children(member)
        .any(|child| ast.kind(child) == K::Primitive && ast.text(child) == "number")
        || key.parse::<f64>().is_ok()
}

pub(super) fn same_literal(kind: &str, left: &str, right: &str) -> bool {
    left == right
        || kind == "number"
            && number_value(left)
                .zip(number_value(right))
                .is_some_and(|(a, b)| a == b)
}

fn number_value(text: &str) -> Option<f64> {
    let token = text.replace('_', "").to_ascii_lowercase();
    let radix = match token.get(..2) {
        Some("0x") => 16,
        Some("0o") => 8,
        Some("0b") => 2,
        _ => return token.parse().ok(),
    };
    u128::from_str_radix(&token[2..], radix)
        .ok()
        .map(|n| n as f64)
}

fn intersection_member<'a>(members: impl Iterator<Item = Type<'a>>) -> Option<Type<'a>> {
    let mut fallback = None;
    for member in members {
        if !matches!(member, Type::Opaque) {
            return Some(member);
        }
        fallback = Some(member)
    }
    fallback
}
