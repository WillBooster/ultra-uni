use std::rc::Rc;

use super::{
    F, K, Meaning, Project, Site,
    alternatives::flat_parts,
    exports::Export,
    members::{object_member, parameter_properties},
};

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
    Dictionary(Rc<Self>),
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

    pub(super) fn wide(&self) -> Self {
        match self {
            Self::Literal(kind, _) => Self::Atom(kind),
            _ => self.clone(),
        }
    }

    pub(super) fn is_primitive(&self) -> bool {
        matches!(
            self,
            Self::Literal(..)
                | Self::Atom(
                    "number"
                        | "string"
                        | "bigint"
                        | "boolean"
                        | "symbol"
                        | "null"
                        | "undefined"
                        | "void"
                )
        )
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
            Self::Dictionary(_) => "Record".into(),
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
    pub(super) fn awaited(&self, ty: Type<'a>) -> Type<'a> {
        if let Type::Union(items) = &ty {
            return Type::union(items.iter().map(|item| {
                self.fulfilled(item, &mut Vec::new())
                    .unwrap_or_else(|| item.clone())
            }));
        }
        self.fulfilled(&ty, &mut Vec::new()).unwrap_or(ty)
    }

    /// What a promise or a type that extends one resolves to. `None` is a value that `await` gives
    /// back. `seen` has the declarations looked at so far, as interfaces can share many bases.
    fn fulfilled(&self, ty: &Type<'a>, seen: &mut Vec<Site>) -> Option<Type<'a>> {
        let (owner, args) = match ty {
            Type::Promise(item) | Type::PromiseLike(item) => return Some((**item).clone()),
            Type::Shape(owner) => (*owner, &[][..]),
            Type::Applied(owner, args) => (*owner, args.as_ref()),
            _ => return None,
        };
        if seen.contains(&owner) || seen.len() == 256 {
            return None;
        }
        let is_first = seen.is_empty();
        seen.push(owner);
        let ast = self.ast(owner);
        let base = (ast.children(owner.id))
            .filter(|&id| ast.kind(id) == K::ExtendsType)
            .flat_map(|clause| ast.children(clause))
            .find_map(|base| self.fulfilled(&self.infer(owner.at(base)), seen));
        if let Some(value) = base {
            return Some(value.substitute(|key| {
                self.type_parameter_index(owner, key)
                    .and_then(|index| args.get(index).cloned())
                    .unwrap_or(Type::Opaque)
            }));
        }
        // This looks at the bases itself.
        is_first
            .then(|| self.property(ty, "then"))
            .flatten()
            .map(|_| Type::Opaque)
    }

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
            // `A & (B | C)` is a `B | C`, but may be neither a `B` nor a `C`.
            (Intersection(parts), Union(_))
                if (parts.iter()).any(|part| {
                    matches!(part, Union(_) | Intersection(_)) && compare(part, expected)
                }) =>
            {
                true
            }
            // Comparing the members of each alternative takes much longer.
            (_, Union(types)) => {
                types.iter().any(|b| actual.same_evidence(b))
                    || types.iter().any(|b| compare(actual, b))
            }
            (_, Intersection(types)) => types.iter().all(|b| compare(actual, b)),
            (Intersection(types), _) => types.iter().any(|a| compare(a, expected)),
            (Atom(a) | Literal(a, _), Atom(b)) => a == b,
            (Literal(a, x), Literal(b, y)) => a == b && same_literal(a, x, y),
            (Dictionary(a), Dictionary(b)) => compare(a, b),
            (_, Dictionary(_)) => compare(actual, &Atom("object")),
            (Array(a), Array(b)) | (Promise(a) | PromiseLike(a), Promise(b) | PromiseLike(b)) => {
                compare(a, b)
            }
            (Tuple(a), Array(b)) => a.iter().all(|item| compare(item, b)),
            (Tuple(a), Tuple(b)) => {
                a.len() == b.len() && a.iter().zip(b.iter()).all(|(x, y)| compare(x, y))
            }
            (Class(a), Class(b)) | (Shape(a), Shape(b)) | (Module(a), Module(b)) if a == b => true,
            (Applied(a, x), Applied(b, y))
                if a == b
                    && x.len() == y.len()
                    && (x.iter().zip(y.iter()))
                        .all(|(x, y)| x.unknown() || y.unknown() || x.same_evidence(y)) =>
            {
                true
            }
            (Generator(a), Generator(b)) | (Iteration(a), Iteration(b)) => {
                compare(&a[0], &b[0]) && compare(&a[1], &b[1])
            }
            (Shape(_) | Applied(..), Generator(_)) => self.property(actual, "next").is_some(),
            (Shape(_) | Applied(..), Iteration(_)) => {
                (["value", "done"].iter()).any(|key| self.property(actual, key).is_some())
            }
            (_, Shape(b) | Applied(b, _)) => self.matches_shape(actual, expected, *b, &mut compare),
            (_, Class(target)) => {
                self.constructor_compatible(actual, *target, &mut compare)
                    && self.matches_shape(actual, expected, *target, &mut compare)
            }
            (_, Function(_)) => self.can_be_called(actual),
            (Window, Window) => true,
            (_, Atom("object")) => !actual.is_primitive(),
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
        if self.adds_to_library(b) && !actual.is_primitive() {
            return true;
        }
        let Some(members) = self.members_for(b, matches!(expected, Type::Class(_))) else {
            return true;
        };
        members
            .iter()
            .all(|&(key, optional)| match self.property(actual, key) {
                Some(_) if self.only_computed(actual, key) => optional,
                Some(value) => compare(
                    &value,
                    &self.property(expected, key).unwrap_or(Type::Opaque),
                ),
                None => optional,
            })
    }

    pub(super) fn structural_members(&self, target: Site) -> Option<Rc<[(&'a str, bool)]>> {
        self.members_for(target, false)
    }

    fn members_for(&self, target: Site, class_value: bool) -> Option<Rc<[(&'a str, bool)]>> {
        let known = (self
            .inferences
            .member_lists
            .borrow()
            .get(&(target, class_value)))
        .cloned();
        if known.is_some() {
            return known;
        }
        let mut members = Vec::new();
        let complete = self.visit_hierarchy(target, class_value, &mut |owner, partial| {
            let ast = self.ast(owner);
            let body = ast.field(owner.id, F::Body).unwrap_or(owner.id);
            for member in ast.children(body) {
                if !class_value && self.class_constructor(owner.at(member)) {
                    members.extend(
                        parameter_properties(ast, member)
                            .map(|(name, id)| (name, partial || ast.kind(id) == K::OptionalParam)),
                    );
                } else if ast.is(
                    member,
                    &[K::PropertySignature, K::Field, K::MethodSig, K::Method],
                ) && let Some(key) = self.structural_key(owner.at(member), class_value)
                {
                    members.push((key, partial || ast.token(member, "?").is_some()));
                }
                if members.len() > 1024 {
                    return false;
                }
            }
            true
        });
        // Otherwise a base may still be inferred.
        complete.then(|| {
            let members: Rc<[_]> = members.into();
            (self.inferences.member_lists.borrow_mut())
                .insert((target, class_value), members.clone());
            members
        })
    }

    pub(super) fn receiver(&self, site: Site, object: Site, ty: &Type<'a>) -> (Type<'a>, bool) {
        if self.ast(site).field(site.id, F::OptionalChain).is_some()
            || self.inferences.short_circuits.borrow().contains(&object)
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
            return self.union_property(options, &mut nested);
        }
        if let Type::Intersection(parts) = ty {
            let Some(parts) = flat_parts(parts) else {
                return Some(Type::Opaque);
            };
            // An index signature is only for keys that no part declares.
            let (declaring, indexed): (Vec<_>, Vec<_>) =
                (parts.iter()).partition(|part| !self.answers_by_index(part, key));
            let member = (declaring.into_iter().filter_map(|part| nested(part)))
                .reduce(Type::meet)
                .or_else(|| {
                    (indexed.into_iter().filter_map(|part| nested(part))).reduce(Type::meet)
                });
            return member.or_else(|| {
                // `(A | B) & { type: 'a' }` can leave only the alternatives that have the property.
                let mut has_member = |ty: &Type<'a>, key: &str| {
                    (ty.choices().iter()).any(|option| {
                        self.project_property(option, key, depth + 1, budget)
                            .is_some()
                    })
                };
                let is_undecided = parts.iter().any(|part| {
                    matches!(part, Type::Union(_))
                        && has_member(part, key)
                        && parts.iter().any(|other| {
                            matches!(other, Type::Shape(site) | Type::Applied(site, _) if self
                            .structural_members(*site)
                            .is_some_and(|members| {
                                members.iter().any(|(shared, _)| has_member(part, shared))
                            }))
                        })
                });
                is_undecided.then_some(Type::Opaque)
            });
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
            return self.module_property(*module, key, &mut nested);
        }
        self.direct_property(ty, key)
    }

    fn union_property(
        &self,
        options: &[Type<'a>],
        nested: &mut dyn FnMut(&Type<'a>) -> Option<Type<'a>>,
    ) -> Option<Type<'a>> {
        let mut results = Vec::new();
        let mut is_missing = false;
        for option in options.iter() {
            if matches!(option, Type::Atom("null" | "undefined")) {
                continue;
            }
            match nested(option) {
                Some(result) => results.push(result),
                // The literals of `[{ a: 1 }, { b: 1 }]` get each other's properties.
                None if self.is_object_literal(option) => is_missing = true,
                None => return None,
            }
        }
        if is_missing {
            let is_shared = (options.iter()).any(|option| {
                option.has_unknown_part()
                    || self.is_object_literal(option) && nested(option).is_some()
            });
            if !is_shared {
                return None;
            }
            // The type that is not known can be `any`, which includes `undefined`.
            if !results.iter().any(Type::unknown) {
                results.push(Type::Atom("undefined"));
            }
        }
        Some(Type::union(results))
    }

    fn module_property(
        &self,
        module: Site,
        key: &str,
        nested: &mut dyn FnMut(&Type<'a>) -> Option<Type<'a>>,
    ) -> Option<Type<'a>> {
        let binding = self.resolve_export(module, key, Meaning::Value, |value| {
            nested(&self.infer(value))
        });
        if self.extends_library(module) {
            let is_type = |site: Site| self.ast(site).is(site.id, &[K::Interface, K::TypeAlias]);
            return match binding {
                Some(Export::Declaration(site)) if is_type(site) => Some(Type::Opaque),
                Some(binding) => Some(binding.infer(self)),
                None => Some(Type::Opaque),
            };
        }
        binding.map(|binding| binding.infer(self))
    }

    pub(super) fn is_object_literal(&self, ty: &Type<'a>) -> bool {
        matches!(ty, Type::Shape(site) if self.ast(*site).kind(site.id) == K::Object)
    }

    /// Whether the namespace adds to one of the library, such as `Intl`, whose members are not known.
    fn extends_library(&self, module: Site) -> bool {
        self.field(module, F::Name).is_some_and(|name| {
            let name = self.text(name);
            self.globals.namespaces.get(name) == Some(&module)
                && super::diagnostics::is_builtin(name, self.options.browser)
        })
    }

    fn direct_property(&self, ty: &Type<'a>, key: &str) -> Option<Type<'a>> {
        (self.declared_property(ty, key)).or_else(|| self.augmented_property(ty, key))
    }

    /// A member that the project adds to the interface that all values of this kind have.
    fn augmented_property(&self, ty: &Type<'a>, key: &str) -> Option<Type<'a>> {
        let kind = match ty {
            Type::Atom("string") | Type::Literal("string", _) => "String",
            Type::Atom("number") | Type::Literal("number", _) => "Number",
            Type::Atom("boolean") | Type::Literal("boolean", _) => "Boolean",
            Type::Atom("bigint") => "BigInt",
            Type::Class(_) => "Function",
            Type::Shape(_) | Type::Applied(..) => "Object",
            _ => return None,
        };
        [kind, "Object"].iter().find_map(|&name| {
            let &interface = self.globals.types.get(name)?;
            self.find_member(interface, key, false).0
        })
    }

    fn declared_property(&self, ty: &Type<'a>, key: &str) -> Option<Type<'a>> {
        use Type::*;
        match ty {
            Dictionary(value) => Some((**value).clone()),
            UnknownProperty(name) => (*name == key).then_some(Atom("unknown")),
            Shape(site) => self.member(*site, key, false),
            Class(site) => (self.member(*site, key, true)).or_else(|| function_member(key)),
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

    /// The type that a member of `object` takes, if it differs from the one it has.
    pub(super) fn setter_type(&self, object: &Type<'a>, key: &str) -> Option<Type<'a>> {
        let (site, class_value) = match object {
            Type::Shape(site) | Type::Applied(site, _) => (*site, false),
            Type::Class(site) => (*site, true),
            Type::Union(items) | Type::Intersection(items) => {
                // Which of the setters apply depends on the value.
                let has_setter = items
                    .iter()
                    .any(|item| self.setter_type(item, key).is_some());
                return has_setter.then_some(Type::Opaque);
            }
            _ => return None,
        };
        let mut found = None;
        self.visit_hierarchy(site, class_value, &mut |owner, _| {
            let own = self.own_setter(owner, key, class_value);
            found = own.flatten();
            own.is_none()
        });
        let (Type::Shape(_) | Type::Class(_)) = object else {
            return found.map(|_| Type::Opaque);
        };
        found.map(|setter| self.infer(setter))
    }

    pub(super) fn member_type(&self, site: Site) -> Type<'a> {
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
}

/// What a class has as a function.
pub(super) fn function_member<'a>(name: &str) -> Option<Type<'a>> {
    match name {
        "name" => Some(Type::Atom("string")),
        "length" => Some(Type::Atom("number")),
        "apply" | "arguments" | "bind" | "call" | "caller" => Some(Type::Opaque),
        _ => object_member(name).then_some(Type::Opaque),
    }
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
