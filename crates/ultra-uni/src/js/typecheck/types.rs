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
            Self::Promise(item) => (*item).clone(),
            Self::Union(items) => Type::union(items.iter().map(|item| {
                if let Self::Promise(inner) = item {
                    (**inner).clone()
                } else {
                    item.clone()
                }
            })),
            other => other,
        }
    }

    fn absent(&self) -> bool {
        matches!(self, Self::Atom("null" | "undefined" | "void"))
    }

    pub(super) fn without_null(self) -> Self {
        self.map_alternatives(|item| {
            if item.absent() {
                Self::Atom("never")
            } else {
                item
            }
        })
    }

    pub(super) fn when(self, truth: bool) -> Self {
        use Type::*;
        self.map_alternatives(|item| match (item, truth) {
            (Atom("string"), false) => Literal("string", ""),
            (Atom("number"), false) => Literal("number", "0"),
            (Atom("boolean"), false) => Literal("boolean", "false"),
            (value, _) if value.truth().is_some_and(|known| known != truth) => Atom("never"),
            (value, _) => value,
        })
    }

    fn map_alternatives(self, project: impl Fn(Self) -> Self) -> Self {
        match self {
            Self::Union(items) => Self::union(items.iter().cloned().map(project)),
            other => project(other),
        }
    }

    pub(super) fn truth(&self) -> Option<bool> {
        use Type::*;
        match self {
            Literal("boolean", text) => Some(*text == "true"),
            Literal("string", text) => Some(!text.is_empty()),
            Literal("number", text) => text.parse::<f64>().ok().map(|n| n != 0.0),
            Shape(_)
            | Class(_)
            | Applied(_, _)
            | Function(_)
            | Module(_)
            | Array(_)
            | Tuple(_)
            | Promise(_)
            | Generator(_)
            | Iteration(_)
            | Window
            | Atom("object" | "symbol") => Some(true),
            item if item.absent() => Some(false),
            _ => None,
        }
    }

    pub(super) fn wide(&self) -> Self {
        match self {
            Self::Literal(kind, _) => Self::Atom(kind),
            _ => self.clone(),
        }
    }

    pub(super) fn can_be_null(&self) -> bool {
        match self {
            Self::Union(items) => items.iter().any(Self::absent),
            item => item.absent(),
        }
    }

    pub(super) fn accepts_void(&self) -> bool {
        match self {
            Self::Union(parts) => parts.iter().any(|part| matches!(part, Self::Atom("void"))),
            Self::Atom("void") => true,
            _ => false,
        }
    }

    pub(super) fn optional(self) -> Self {
        Self::union([self, Self::Atom("undefined")])
    }

    pub(super) fn union(types: impl IntoIterator<Item = Self>) -> Self {
        let mut combined = Vec::new();
        for ty in types {
            match ty {
                Self::Atom("any") => return Self::Atom("any"),
                Self::Atom("never") => continue,
                Self::Union(choices) => combined.extend(choices.iter().cloned()),
                other => combined.push(other),
            }
            // A sequence of conditional expressions can double the number of paths at each step.
            if combined.len() > 128 {
                return Self::Opaque;
            }
        }
        match combined.len() {
            0 => Self::Atom("never"),
            1 => combined.pop().unwrap_or(Self::Opaque),
            _ => Self::Union(combined.into()),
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
            (Literal(a, x), Literal(b, y)) => a == b && x == y,
            (Array(a), Array(b)) | (Promise(a), Promise(b)) => compare(a, b),
            (Tuple(a), Array(b)) => a.iter().all(|item| compare(item, b)),
            (Tuple(a), Tuple(b)) => {
                a.len() == b.len() && a.iter().zip(b.iter()).all(|(x, y)| compare(x, y))
            }
            (Class(a), Class(b)) | (Shape(a), Shape(b)) if a == b => true,
            (Generator(a), Generator(b)) => compare(&a[0], &b[0]) && compare(&a[1], &b[1]),
            (_, Shape(b) | Applied(b, _)) => self.matches_shape(actual, expected, *b, &mut compare),
            (Function(_), Function(_)) | (Window, Window) => true,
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
        let Some(members) = self.structural_members(b) else {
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
        let mut members = Vec::new();
        let complete = self.visit_hierarchy(target, false, |owner, partial| {
            let ast = self.ast(owner);
            let body = ast.field(owner.id, F::Body).unwrap_or(owner.id);
            for member in ast.children(body) {
                if ast.is(
                    member,
                    &[K::PropertySignature, K::Field, K::MethodSig, K::Method],
                ) && let Some(key) = self.structural_key(owner.at(member))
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
            return parts.iter().find_map(nested);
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
            Module(site) => self.exported(*site, key).map(|target| self.infer(target)),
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
            Window => Some(library("Window").unwrap_or(Opaque)),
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
        found.or_else(|| (!complete).then_some(Type::Opaque))
    }

    fn visit_hierarchy(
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
            if let Some(primary) = self.primary_interfaces.get(&owner) {
                pending.push((*primary, partial));
            } else if let Some(extra) = self.augmentations.get(&owner) {
                pending.extend(extra.iter().map(|item| (*item, partial)));
            }
            complete &= !self.files[owner.file].path.is_empty();
            complete &= self.add_bases(owner, &mut pending, class_value, partial);
        }
        complete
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
                if let Some(base) = self.base_owner(site.at(id), instance, optional) {
                    pending.push(base);
                } else {
                    complete = false;
                }
            };
            match ast.kind(clause) {
                K::ExtendsType => ast.children(clause).for_each(add),
                K::ClassHeritage => {
                    if let Some(value) = ast
                        .children(clause)
                        .find(|&id| ast.kind(id) == K::ExtendsClause)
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

    fn base_owner(&self, site: Site, instance: bool, optional: bool) -> Option<(Site, bool)> {
        let inner = self.partial_base(site);
        let ty = self.infer(inner.unwrap_or(site));
        let base = if instance {
            self.instance(ty, None)?
        } else {
            ty
        };
        match base {
            Type::Applied(owner, _) | Type::Shape(owner) | Type::Class(owner) => {
                Some((owner, optional || inner.is_some()))
            }
            _ => None,
        }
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
        if matches!(
            key,
            "toString"
                | "valueOf"
                | "hasOwnProperty"
                | "toLocaleString"
                | "isPrototypeOf"
                | "propertyIsEnumerable"
        ) {
            return Some(Type::Opaque);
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
            if ast.is(member, &[K::IndexSig, K::Spread]) {
                incomplete = true;
            }
            if !class_value && let Some(ty) = self.parameter_property(site.at(member), key) {
                return Some(ty);
            }
            if self.member_name(site.at(member)) != Some(key) {
                continue;
            }
            return Some(self.member_type(site.at(member)));
        }
        incomplete.then_some(Type::Opaque)
    }

    fn member_type(&self, site: Site) -> Type<'a> {
        let ty = self.infer(site);
        if self.ast(site).token(site.id, "?").is_some() {
            ty.optional()
        } else {
            ty
        }
    }

    fn structural_key(&self, member: Site) -> Option<&'a str> {
        let ast = self.ast(member);
        if ast.token(member.id, "static").is_some() || self.class_constructor(member) {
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

fn primitive_method(kind: &str, name: &str) -> bool {
    if matches!(
        name,
        "valueOf"
            | "toString"
            | "toLocaleString"
            | "constructor"
            | "hasOwnProperty"
            | "isPrototypeOf"
            | "propertyIsEnumerable"
    ) {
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
