use super::super::{File, Inferences};
use super::{
    Ast, F, Id, K, Meaning, Outcome, Project, Site, Type,
    alternatives::narrow_union_parts,
    conditions::{accesses, depends_on, same_value},
    filter,
};
use Type::*;

impl<'a> Project<'a> {
    pub(super) fn call_guard(&self, site: Site, test: Id, ty: Type<'a>, truth: bool) -> Type<'a> {
        let ast = self.ast(site);
        let Some(callee) = ast.callee(test) else {
            return ty;
        };
        if self.assertions.contains(&site.at(test)) {
            return self.asserted(site, test, callee, ty);
        }
        let ty = optional_call_guard(ast, test, callee, site.id, ty, truth);
        let args = ast.args(test);
        let is_subject = |id| same_value(ast, id, site.id);
        let passed = args.iter().any(|&arg| is_subject(arg));
        if passed
            && let Some(narrowed) = self.argument_guard(site.at(callee), args.len(), &ty, truth)
        {
            return narrowed;
        }
        let has_part = |&id: &Id| !is_subject(id) && accesses(ast, id, site.id);
        if truth
            && args.first().is_some_and(has_part)
            && self.guards_receiver(site, site.at(callee), &args)
        {
            return ty.without_null();
        }
        let receiver = ast.field(callee, F::Object).is_some_and(is_subject);
        if !passed && !receiver {
            return ty;
        }
        if truth && receiver && ast.property_name(callee) == Some("every") {
            return self.every_guard(site, &args, ty);
        }
        match self.predicate(site.at(callee)) {
            Some((index, target)) if subject(ast, test, index).is_some_and(is_subject) => {
                self.predicate_guard(&target, ty, truth)
            }
            _ => ty,
        }
    }

    fn argument_guard(
        &self,
        callee: Site,
        arity: usize,
        ty: &Type<'a>,
        truth: bool,
    ) -> Option<Type<'a>> {
        if arity == 1 && self.is_from_missing_module(callee) {
            return Some(undecided(ty.clone()));
        }
        if self.is_global_method(callee, "Array", "isArray") {
            return Some(array_guard(ty.clone(), truth));
        }
        if self.is_global_method(callee, "ArrayBuffer", "isView") {
            return Some(Opaque);
        }
        None
    }

    fn every_guard(&self, site: Site, args: &[Id], ty: Type<'a>) -> Type<'a> {
        if let Array(element) = &ty
            && let Some(&callback) = args.first()
            && let Some(narrowed) = self.every_element(site.at(callback), element)
        {
            return Array(std::rc::Rc::new(narrowed));
        }
        ty
    }

    fn every_element(&self, callback: Site, element: &Type<'a>) -> Option<Type<'a>> {
        if let Some((Some(0), target)) = self.predicate(callback) {
            return Some(target);
        }
        let ast = self.ast(callback);
        if ast.kind(callback.id) != K::Arrow || self.annotation(callback).is_some() {
            return None;
        }
        let body = ast.peel(ast.field(callback.id, F::Body)?);
        if !matches!(
            ast.operator(body),
            "===" | "!==" | "==" | "!=" | "instanceof"
        ) {
            return None;
        }
        let parameter = *self.parameters(callback).first()?;
        let name = self.field(parameter, F::Pattern).unwrap_or(parameter);
        Some(self.assume(name, element.clone(), body, true))
    }

    fn guards_receiver(&self, site: Site, callee: Site, args: &[Id]) -> bool {
        matches!(args, [arg] if depends_on(self.ast(site), *arg, site.id) && self.is_from_missing_module(callee))
            || self.is_global_method(callee, "Array", "isArray")
            || self.predicate(callee).is_some_and(|(index, target)| {
                index == Some(0) && !target.unknown() && !target.can_be_null()
            })
    }

    fn asserted(&self, site: Site, call: Id, callee: Id, ty: Type<'a>) -> Type<'a> {
        let ast = self.ast(site);
        if let Some(assertion) = self.assertion(site.at(callee)) {
            return self.assertion_guard(site, call, assertion, ty);
        }
        // A missing assertion can be about the value or the condition that it gets.
        let arguments = ast.args(call);
        if (arguments.iter()).any(|&argument| same_value(ast, argument, site.id)) {
            return undecided(ty);
        }
        (arguments.into_iter()).fold(ty, |ty, argument| self.assume(site, ty, argument, true))
    }

    fn assertion_guard(
        &self,
        site: Site,
        call: Id,
        (index, target): (Option<usize>, Option<Type<'a>>),
        ty: Type<'a>,
    ) -> Type<'a> {
        let ast = self.ast(site);
        match (subject(ast, call, index), target) {
            (Some(value), None) => self.assume(site, ty, value, true),
            (Some(value), Some(target)) if same_value(ast, value, site.id) => {
                self.predicate_guard(&target, ty, true)
            }
            _ => ty,
        }
    }

    /// Whether the callee is a method like `Array.isArray` or a name for it.
    fn is_global_method(&self, mut callee: Site, owner: &str, method: &str) -> bool {
        for _ in 0..16 {
            let ast = self.ast(callee);
            if ast.property_name(callee.id) == Some(method) {
                return self.field(callee, F::Object).is_some_and(|object| {
                    ast.is_ident(ast.peel(object.id), owner) && self.declaration(object).is_none()
                });
            }
            let next = match ast.kind(callee.id) {
                K::Ident => (self.declaration(callee))
                    .and_then(|declaration| self.origin(declaration, Meaning::Value)),
                // `const isArray: typeof Array.isArray`
                K::Declarator if let Some(annotation) = self.field(callee, F::Type) => (self
                    .first(annotation))
                .filter(|query| ast.kind(query.id) == K::TypeQuery)
                .and_then(|query| self.first(query)),
                K::Declarator
                    if ast
                        .parent(callee.id)
                        .is_some_and(|id| ast.token(id, "const").is_some()) =>
                {
                    self.field(callee, F::Value)
                }
                _ => None,
            };
            let Some(next) = next else {
                return false;
            };
            callee = next;
        }
        false
    }

    fn predicate_guard(&self, target: &Type<'a>, input: Type<'a>, truth: bool) -> Type<'a> {
        if target.unknown() && !matches!(target, Atom(_))
            || truth
                && (self.is_open(target) || input.choices().iter().any(|item| self.is_open(item)))
        {
            Opaque
        } else if truth {
            self.is_a(input, target)
        } else {
            self.without(input, target)
        }
    }

    fn is_open(&self, ty: &Type<'a>) -> bool {
        match ty {
            Atom(_) => false,
            Union(parts) | Intersection(parts) => parts.iter().any(|part| self.is_open(part)),
            _ => ty.unknown() || self.has_unknown_base(ty),
        }
    }

    /// What `ty` is if it is a `target`, too.
    pub(super) fn is_a(&self, ty: Type<'a>, target: &Type<'a>) -> Type<'a> {
        let is_related = |item: &&Type<'a>| {
            item.unknown()
                || matches!(item, Atom("unknown"))
                || self.derives_from(target, item)
                || self.has_shape_of(item, target)
                || self.has_shape_of(target, item)
        };
        // The others can only be a `target` as an intersection with it.
        let has_related = ty.choices().iter().any(|item| is_related(&item));
        Type::alternatives(
            (ty.choices().iter())
                .filter(|item| !has_related || is_related(item))
                .filter_map(|item| self.common_type(item, target)),
        )
    }

    /// Finds the calls that assert something before any type is narrowed. Otherwise the type of each
    /// callee would depend on the calls before it.
    pub(in super::super) fn index_assertions(&mut self) {
        for (file, list, outcome) in self.find_assertions() {
            let file = &mut self.files[file];
            file.outcomes.entry(list).or_default().push(outcome);
        }
        // What was inferred so far lacks what the calls assert.
        self.inferences = Inferences::default();
        for file in &mut self.files {
            for (&list, entries) in &mut file.outcomes {
                entries.sort_unstable_by_key(|entry| entry.test);
                index_guards(&file.ast, &mut file.guard_indexes, list, entries);
            }
            file.types.take();
        }
    }

    fn find_assertions(&mut self) -> Vec<(usize, Id, Outcome)> {
        let has_any = (self.files.iter())
            .any(|file| (file.ast.nodes.iter()).any(|node| node.kind == K::Asserts));
        let calls: Vec<_> = self.files.iter_mut().map(take_calls).collect();
        let mut found = Vec::new();
        for (file, calls) in calls.into_iter().enumerate() {
            let has_missing = self.has_missing_import(file);
            if !has_any && !has_missing {
                continue;
            }
            for (list, outcome) in calls {
                let id = outcome.test;
                let call = Site { file, id };
                let can_assert = (self.ast(call).callee(id)).is_some_and(|callee| {
                    let callee = call.at(callee);
                    has_missing
                        && has_testable_argument(self.ast(call), id)
                        && self.is_missing_assertion(callee)
                        || has_any && self.assertion(callee).is_some()
                });
                if can_assert {
                    self.assertions.insert(call);
                    found.push((file, list, outcome));
                }
            }
        }
        found
    }

    fn has_missing_import(&self, file: usize) -> bool {
        let ast = &self.files[file].ast;
        (ast.nodes.iter().enumerate())
            .filter(|(_, node)| node.kind == K::ImportStatement)
            .any(|(id, _)| self.lacks_module(Site { file, id }))
    }

    /// Whether no file declares the module of an import statement.
    fn lacks_module(&self, import: Site) -> bool {
        let ast = self.ast(import);
        (ast.field(import.id, F::Source))
            .and_then(|source| ast.plain_string(source))
            .is_some_and(|specifier| self.module(import, specifier).is_none())
    }

    /// Whether the callee comes from a missing module and it, the import or the module has a name
    /// like `assertNever`, `node:assert` or `tiny-invariant`. Without its declaration, only these
    /// names tell it from functions that assert nothing.
    fn is_missing_assertion(&self, callee: Site) -> bool {
        let Some(import) = self.missing_import(callee) else {
            return false;
        };
        let ast = self.ast(import);
        let module = ast
            .ancestors(import.id)
            .find(|&id| ast.kind(id) == K::ImportStatement)
            .and_then(|id| self.field(import.at(id), F::Source));
        [callee, import].into_iter().chain(module).any(|site| {
            let name = self.text(site).to_ascii_lowercase();
            name.contains("assert") || name.contains("invariant")
        })
    }

    /// Whether the callee is an import, or a member of one, whose module is missing. Such a function
    /// can be a predicate.
    pub(super) fn is_from_missing_module(&self, callee: Site) -> bool {
        self.missing_import(callee).is_some()
    }

    fn missing_import(&self, callee: Site) -> Option<Site> {
        let ast = self.ast(callee);
        let object = |&id: &Id| ast.field(id, F::Object).map(|object| ast.peel(object));
        let root = std::iter::successors(Some(ast.peel(callee.id)), object)
            .take(16)
            .last()
            .filter(|&id| ast.kind(id) == K::Ident)?;
        self.declaration(callee.at(root)).filter(|&declaration| {
            (self.ast(declaration)).is(
                declaration.id,
                &[K::ImportSpecifier, K::ImportClause, K::NamespaceImport],
            ) && self.module_binding(declaration).is_none()
        })
    }

    /// The parameter that a function asserts, or `None` for `this`, and the type if it asserts that
    /// the value is one.
    pub(super) fn assertion(&self, callee: Site) -> Option<(Option<usize>, Option<Type<'a>>)> {
        let Function(function) = self.explicit_type(callee, 0)?.without_null() else {
            return None;
        };
        let ast = self.ast(function);
        let asserted = annotated(ast, function.id, K::AssertsAnnotation, K::Asserts)
            .and_then(|id| ast.first(id))?;
        if ast.kind(asserted) == K::TypePredicate {
            let (index, target) = self.predicate_of(function, asserted)?;
            return Some((index, Some(target)));
        }
        Some((self.predicate_subject(function, asserted)?, None))
    }

    /// The type of a callee if each name in it has a declared type, as assertions require.
    fn explicit_type(&self, callee: Site, depth: usize) -> Option<Type<'a>> {
        let ast = self.ast(callee);
        let id = ast.peel(callee.id);
        match ast.kind(id) {
            K::This => Some(self.expression(callee.at(id))),
            K::Ident => {
                let declaration = self.declaration(callee.at(id))?;
                let decl_ast = self.ast(declaration);
                let is_bare_param = decl_ast.kind(declaration.id) == K::Ident
                    && decl_ast.field_of(declaration.id) == F::Parameter;
                let is_inferred = (is_bare_param
                    || decl_ast.is(
                        declaration.id,
                        &[K::Declarator, K::RequiredParam, K::OptionalParam, K::ForIn],
                    ))
                    && self.field(declaration, F::Type).is_none();
                (!is_inferred).then(|| self.expression(callee.at(id)))
            }
            K::Member if depth < 16 => {
                let object = self.explicit_type(callee.at(ast.field(id, F::Object)?), depth + 1)?;
                self.property(&object.without_null(), ast.property_name(id)?)
            }
            _ => None,
        }
    }

    /// The parameter that a function tests, or `None` for `this`, and what it is if that succeeds.
    pub(super) fn predicate(&self, callee: Site) -> Option<(Option<usize>, Type<'a>)> {
        let tested = |function: &Type<'a>| {
            let &Function(function) = function else {
                return None;
            };
            let ast = self.ast(function);
            let predicate = annotated(ast, function.id, K::PredicateAnnotation, K::TypePredicate)?;
            self.predicate_of(function, predicate)
        };
        match self.infer(callee).without_null() {
            // The methods of a union can test for different types.
            Union(functions) => functions
                .iter()
                .find_map(tested)
                .map(|(index, _)| (index, Opaque)),
            function => tested(&function),
        }
    }

    fn predicate_of(&self, function: Site, predicate: Id) -> Option<(Option<usize>, Type<'a>)> {
        let ast = self.ast(function);
        let index = self.predicate_subject(function, ast.field(predicate, F::Name)?)?;
        let target = ast.field(predicate, F::Type)?;
        // Which member of a type a call tests for depends on its arguments.
        let target = if ast.kind(target) == K::LookupType {
            Opaque
        } else {
            self.infer(function.at(target))
        };
        Some((index, target))
    }

    fn predicate_subject(&self, function: Site, name: Id) -> Option<Option<usize>> {
        let ast = self.ast(function);
        if ast.text(name) == "this" {
            return Some(None);
        }
        (self.parameters(function).iter())
            .position(|parameter| {
                (ast.field(parameter.id, F::Pattern))
                    .is_some_and(|pattern| ast.text(pattern) == ast.text(name))
            })
            .map(Some)
    }

    /// The alternatives of `ty` that are not a `target`.
    fn without(&self, ty: Type<'a>, target: &Type<'a>) -> Type<'a> {
        let mut uncertain = false;
        let left = filter(ty, false, |item| match (target, item) {
            (Shape(a) | Applied(a, _), Shape(b) | Applied(b, _)) => {
                if a == b || self.derives_from(item, target) {
                    return Some(true);
                }
                if !self.has_shape_of(item, target) {
                    return Some(false);
                }
                uncertain |= self.structural_members(*a).is_none_or(|members| {
                    members.iter().any(|(key, _)| {
                        [item, target]
                            .iter()
                            .any(|owner| self.property(owner, key).is_none_or(|ty| ty.unknown()))
                    })
                });
                Some(true)
            }
            (_, Atom("null" | "undefined" | "void")) if !target.can_be_null() => Some(false),
            _ if item.unknown() => None,
            _ if self.is_other_kind(item, target) => Some(false),
            _ => Some(self.compatible(item, target)),
        });
        if uncertain {
            return Opaque;
        }
        Type::union(
            (left.choices().iter())
                .map(|item| narrow_union_parts(item, &|part| self.without(part, target))),
        )
    }

    /// Whether the type is `{}` or `object`, which tell nothing about the members of a value.
    fn is_any_object(&self, ty: &Type<'a>) -> bool {
        match ty {
            Atom("object") => true,
            Shape(site) => self
                .structural_members(*site)
                .is_some_and(|members| members.is_empty()),
            _ => false,
        }
    }

    /// Whether `ty` is an interface or a class that extends or could extend `base`.
    fn derives_from(&self, ty: &Type<'a>, base: &Type<'a>) -> bool {
        self.extends(ty, base) != Some(false)
    }

    /// Whether `ty` is an interface or a class that extends `base`, if its bases are known.
    pub(super) fn extends(&self, ty: &Type<'a>, base: &Type<'a>) -> Option<bool> {
        let (Shape(owner) | Applied(owner, _), Shape(base) | Applied(base, _)) = (ty, base) else {
            return Some(false);
        };
        let (owner, base) = (
            self.primary_interface(*owner),
            self.primary_interface(*base),
        );
        if owner == base {
            return Some(false);
        }
        let mut is_found = false;
        let is_complete = self.visit_hierarchy(owner, false, &mut |part, _| {
            is_found = self.primary_interface(part) == base;
            !is_found
        });
        (is_found || is_complete).then_some(is_found)
    }

    /// Whether `ty` is assignable to `base` and declares its optional members, too.
    pub(super) fn has_shape_of(&self, ty: &Type<'a>, base: &Type<'a>) -> bool {
        // Only the type of an object literal has the keys of an index signature implicitly.
        let lacks_index = match (ty, base) {
            (Shape(own) | Applied(own, _), Shape(expected) | Applied(expected, _)) => {
                self.has_index_signature(*expected)
                    && self.ast(*own).kind(own.id) == K::Interface
                    && !self.has_index_signature(*own)
            }
            _ => false,
        };
        if lacks_index || !self.compatible(ty, base) {
            return false;
        }
        self.shared_members_count(ty, base)
            .is_none_or(|(declared, all)| declared == all)
    }

    /// Whether the value is a primitive one that only the unknown base of a type could make a `target`.
    fn is_other_kind(&self, item: &Type<'a>, target: &Type<'a>) -> bool {
        item.is_primitive()
            && match target {
                Union(parts) => {
                    let (open, known): (Vec<_>, Vec<_>) = parts
                        .iter()
                        .partition(|part| self.is_other_kind(item, part));
                    !open.is_empty() && !known.iter().any(|part| self.compatible(item, part))
                }
                Intersection(parts) => parts.iter().any(|part| self.is_other_kind(item, part)),
                _ => self.has_unknown_base(target),
            }
    }

    fn has_unknown_base(&self, ty: &Type<'a>) -> bool {
        matches!(ty, Shape(site) | Applied(site, _) if self.structural_members(*site).is_none())
    }

    /// How many members of `base` the other type declares, and how many there are.
    fn shared_members_count(&self, ty: &Type<'a>, base: &Type<'a>) -> Option<(usize, usize)> {
        let members = |ty: &Type<'a>| match ty {
            Shape(site) | Applied(site, _) => self.structural_members(*site),
            _ => None,
        };
        let expected = members(base)?;
        // Such a value is compatible with an object of options, but is none.
        if ty.is_primitive() && expected.iter().all(|(_, is_optional)| *is_optional) {
            return Some((0, expected.len()));
        }
        let own = members(ty)?;
        let declared = (expected.iter())
            .filter(|(name, _)| own.iter().any(|(other, _)| other == name))
            .count();
        Some((declared, expected.len()))
    }

    fn common_type(&self, item: &Type<'a>, target: &Type<'a>) -> Option<Type<'a>> {
        if let Some(known) = self.known_type(item, target) {
            return Some(known);
        }
        if matches!(item, Atom("null" | "undefined" | "void")) && !target.can_be_null() {
            return None;
        }
        if self.derives_from(target, item) {
            return Some(target.clone());
        }
        match (
            self.has_shape_of(item, target),
            self.has_shape_of(target, item),
        ) {
            // They may differ in what is not known about their members.
            (true, true) if is_object(item) && !item.same_evidence(target) => return Some(Opaque),
            (true, _) => return Some(item.clone()),
            (_, true) => return Some(target.clone()),
            _ => {}
        }
        // A type is not assignable to one that has only optional members if it declares none of them.
        let is_weak = matches!(self.shared_members_count(item, target), Some((0, 1..)));
        if self.compatible(item, target) && !is_weak {
            return Some(item.clone());
        }
        if self.compatible(target, item) {
            return Some(target.clone());
        }
        match (item, target) {
            (Atom(_) | Literal(..), Atom(_) | Literal(..)) => None,
            _ => Some(with_part(item, target)),
        }
    }

    /// What is left if one of the types says nothing.
    fn known_type(&self, item: &Type<'a>, target: &Type<'a>) -> Option<Type<'a>> {
        match (item, target) {
            (Atom("unknown"), _) => Some(target.clone()),
            (_, Atom("unknown")) => Some(item.clone()),
            _ if target.unknown() => Some(item.clone()),
            (Opaque | Atom("any"), _) if self.is_any_object(target) => Some(Opaque),
            _ => item.unknown().then(|| target.clone()),
        }
    }
}

/// Removes the outcomes of calls, each with the list of statements it is in.
fn take_calls(file: &mut File) -> Vec<(Id, Outcome)> {
    let mut calls = Vec::new();
    for (&list, outcomes) in &mut file.outcomes {
        calls.extend(
            (outcomes.extract_if(.., |outcome| outcome.call().is_some())).map(|call| (list, call)),
        );
        index_guards(&file.ast, &mut file.guard_indexes, list, outcomes);
    }
    calls
}

fn index_guards<'a>(
    ast: &Ast<'a>,
    indexes: &mut std::collections::HashMap<Id, super::GuardIndex<'a>>,
    list: Id,
    entries: &[Outcome],
) {
    if entries.len() > 16 {
        indexes.insert(list, super::GuardIndex::build(ast, entries));
    }
}

/// The alternatives of a value of which it is not known what a test says about them.
fn undecided(ty: Type) -> Type {
    Type::union((ty.choices().iter()).map(|item| {
        if item.unknown() || matches!(item, Atom("unknown")) {
            Opaque
        } else {
            with_part(item, &Opaque)
        }
    }))
}

/// Whether an argument is a value or a condition, unlike a text or a function.
fn has_testable_argument(ast: &Ast, call: Id) -> bool {
    (ast.args(call).iter()).any(|&argument| {
        ast.is(
            ast.peel(argument),
            &[
                K::Ident,
                K::Member,
                K::Subscript,
                K::Unary,
                K::Binary,
                K::Call,
            ],
        )
    })
}

/// `item & target`.
fn with_part<'a>(item: &Type<'a>, target: &Type<'a>) -> Type<'a> {
    match item {
        Intersection(parts) if parts.len() >= 32 => item.clone(),
        Intersection(parts) => {
            let mut both = parts.to_vec();
            both.push(target.clone());
            Type::intersection(both.into())
        }
        _ => Type::intersection([item.clone(), target.clone()].into()),
    }
}

/// The node of the kind in the return type of a function. A function type has no annotation
/// around it.
fn annotated(ast: &Ast, function: Id, annotation: K, kind: K) -> Option<Id> {
    (ast.children(function))
        .filter_map(|id| {
            if ast.kind(id) == annotation {
                ast.first(id)
            } else {
                Some(id)
            }
        })
        .find(|&id| ast.kind(id) == kind)
}

fn is_object(ty: &Type) -> bool {
    matches!(ty, Shape(_) | Applied(..))
}

/// The value that a predicate is about. The receiver is what a method calls `this`.
fn subject(ast: &Ast, call: Id, index: Option<usize>) -> Option<Id> {
    match index {
        Some(index) => ast.args(call).get(index).copied(),
        None => ast.field(ast.callee(call)?, F::Object),
    }
}

fn optional_call_guard<'a>(
    ast: &Ast,
    test: Id,
    callee: Id,
    id: Id,
    ty: Type<'a>,
    truth: bool,
) -> Type<'a> {
    if !truth || !accesses(ast, callee, id) {
        return ty;
    }
    let chain = std::iter::successors(Some(callee), |&id| ast.field(id, F::Object));
    if std::iter::once(test)
        .chain(chain.take(16))
        .any(|id| ast.field(id, F::OptionalChain).is_some())
    {
        ty.without_null()
    } else {
        ty
    }
}

fn array_guard(ty: Type, truth: bool) -> Type {
    if truth && matches!(ty, Atom("unknown")) {
        return Array(std::rc::Rc::new(Atom("any")));
    }
    filter(ty, truth, |item| match item {
        Array(_) | Tuple(_) => Some(true),
        _ if item.unknown() => None,
        _ => Some(false),
    })
}
