use super::{F, Id, K, Project, Site, Type, flow::definitely_present};
use Type::*;

impl<'a> Project<'a> {
    pub(super) fn conditional_expression(&self, site: Site) -> Type<'a> {
        let branch = |field| {
            self.field(site, field)
                .map_or(Opaque, |item| self.infer(item))
        };
        let yes = branch(F::Consequence);
        let no = branch(F::Alternative);
        if self.normalizes_to(&yes, &no) {
            no
        } else if self.normalizes_to(&no, &yes) {
            yes
        } else {
            Type::alternatives([yes, no])
        }
    }

    pub(super) fn logical_result(
        &self,
        op: &str,
        left: Type<'a>,
        right: Type<'a>,
        declared: &Type<'a>,
    ) -> Type<'a> {
        if self.options.strict && op == "||" && left.truth() == Some(true) {
            return left;
        }
        if self.options.strict && op == "??" && definitely_present(&left) {
            return left;
        }
        let kept = match op {
            "&&" | "&&=" => left.when(false),
            "||" | "||=" => left.when(true),
            _ => left.without_null(),
        };
        let target = declared.clone().without_null();
        if matches!(
            target,
            Shape(_) | Applied(_, _) | Intersection(_) | Dictionary(_)
        ) && self.normalizes_to(&right, &target)
            && !matches!(op, "&&" | "&&=")
        {
            return target;
        }
        Type::alternatives([kept, right])
    }

    pub(super) fn normalizes_to(&self, actual: &Type<'a>, target: &Type<'a>) -> bool {
        let Shape(literal) = actual else { return false };
        self.is_object_literal(actual) && self.accepts_literal(*literal, target, &mut 256)
    }

    fn accepts_literal(&self, literal: Site, target: &Type<'a>, budget: &mut usize) -> bool {
        if *budget == 0 {
            return false;
        }
        *budget -= 1;
        let ast = self.ast(literal);
        match target {
            Union(options) => options
                .iter()
                .any(|option| self.accepts_literal(literal, option, budget)),
            Intersection(parts) => {
                ast.first(literal.id).is_none()
                    && parts
                        .iter()
                        .all(|part| self.accepts_literal(literal, part, budget))
            }
            Dictionary(_) => ast.first(literal.id).is_none(),
            Shape(owner) | Applied(owner, _) => self.matches_literal(literal, target, *owner),
            _ => false,
        }
    }

    fn matches_literal(&self, literal: Site, target: &Type<'a>, owner: Site) -> bool {
        let ast = self.ast(literal);
        let mut keys = std::collections::HashSet::new();
        for field in ast.children(literal.id) {
            let Some(key) = self.member_name(literal.at(field)) else {
                return false;
            };
            keys.insert(key);
        }

        if !self.ast(owner).is(owner.id, &[K::Interface, K::ObjectType]) {
            return false;
        }
        let Some(members) = self.structural_members(owner) else {
            return false;
        };
        for &(key, optional) in members.iter() {
            if let Some(value) = self.property(&Shape(literal), key) {
                if !self
                    .property(target, key)
                    .is_some_and(|expected| self.compatible(&value, &expected))
                {
                    return false;
                }
                keys.remove(key);
            } else if !optional {
                return false;
            }
        }
        keys.is_empty()
    }

    pub(super) fn array_literal(&self, site: Site) -> Type<'a> {
        let ast = self.ast(site);
        let items = ast.children(site.id).map(|item| site.at(item));
        if ast.kind(site.id) == K::Array
            && ast.first(site.id).is_some()
            && self.widens_literals(site) != Some(false)
        {
            let element = Type::union(items.map(|item| self.element_of_literal(site, item)));
            return Array(std::rc::Rc::new(element));
        }
        // The positions behind an optional or a rest element vary.
        if ast.children(site.id).any(|item| {
            ast.is(item, &[K::OptionalType, K::RestType, K::OptionalParam])
                || ast.kind(item) == K::RequiredParam
                    && ast.children(item).any(|name| ast.kind(name) == K::Rest)
        }) {
            return Array(std::rc::Rc::new(Opaque));
        }
        Tuple(items.map(|item| self.infer(item)).collect())
    }

    pub(super) fn declared_type(&self, site: Site) -> Type<'a> {
        let ast = self.ast(site);
        let id = site.id;
        let value = || {
            self.field(site, F::Value)
                .map_or(Opaque, |value| self.infer(value))
        };
        let ty = if let Some(annotation) = self.field(site, F::Type) {
            self.infer(annotation)
        } else if ast.is(id, &[K::RequiredParam, K::OptionalParam])
            && let Some(target) = self.contextual_parameter(site)
        {
            if ast.field(id, F::Value).is_some() {
                target.without_null()
            } else {
                target
            }
        } else {
            value()
        };
        if ast.kind(id) == K::OptionalParam {
            ty.optional()
        } else if ast.field(id, F::Type).is_some() {
            ty
        } else {
            self.inferred_initializer(site, ty)
        }
    }

    fn inferred_initializer(&self, site: Site, ty: Type<'a>) -> Type<'a> {
        let ast = self.ast(site);
        let id = site.id;
        if ast.kind(id) == K::Pair
            && let Some(item) = self.field(site, F::Value)
        {
            self.element_of_literal(site, item)
        } else if ast.kind(id) == K::Field
            && ast.token(id, "readonly").is_none()
            && let Some(initializer) = self.field(site, F::Value)
        {
            self.mutable_initializer(initializer, ty, 0)
        } else if ast.kind(id) == K::RequiredParam {
            ty.wide()
        } else if ast.kind(id) == K::Declarator
            && ast
                .parent(id)
                .is_some_and(|decl| ast.token(decl, "const").is_none())
            && let Some(initializer) = self.field(site, F::Value)
        {
            if matches!(ty, Atom("null" | "undefined"))
                && !ast.is(initializer.id, &[K::AsExpr, K::TypeAssertion])
            {
                return Evolving;
            }
            // The first assignment tells what the elements are.
            let literal = ast.peel(initializer.id);
            if ast.kind(literal) == K::Array && ast.first(literal).is_none() {
                return Array(std::rc::Rc::new(Opaque));
            }
            self.mutable_initializer(initializer, ty, 0)
        } else {
            ty
        }
    }

    pub(super) fn mutable_initializer(&self, site: Site, ty: Type<'a>, depth: usize) -> Type<'a> {
        let ast = self.ast(site);
        let id = ast.peel(site.id);
        match ast.kind(id) {
            K::AsExpr | K::TypeAssertion => ty,
            K::Ternary if depth < 32 => Type::alternatives(ast.children(id).skip(1).map(|item| {
                let branch = site.at(item);
                self.mutable_initializer(branch, self.infer(branch), depth + 1)
            })),
            _ => ty.wide(),
        }
    }

    /// The type that a value in the object or array literal around `part` gives it.
    fn element_of_literal(&self, part: Site, value: Site) -> Type<'a> {
        let ty = self.infer(value);
        let widens = self.widens_literals(part);
        if widens == Some(false) {
            return ty;
        }
        let wide = self.mutable_initializer(value, ty.clone(), 0);
        if widens.is_none() && !wide.same_evidence(&ty) {
            return Opaque;
        }
        wide
    }

    /// Whether `1` in the object or array literal around `site` gives a `number`, or `None` if that
    /// depends on what a call around it is for.
    fn widens_literals(&self, site: Site) -> Option<bool> {
        let ast = self.ast(site);
        let mut value = site.id;
        for owner in ast.near_ancestors(site.id) {
            match ast.kind(owner) {
                K::Object | K::Pair | K::Array | K::Paren | K::Ternary => value = owner,
                K::Declarator | K::Field | K::RequiredParam => {
                    return Some(ast.field(owner, F::Type).is_none());
                }
                K::Call if self.takes_any_type(site.at(owner), value) => {
                    return self.has_expected_type(site.at(owner)).map(|is| !is);
                }
                _ if ast.field_of(owner) == F::Arguments => {}
                _ => break,
            }
        }
        Some(self.has_expected_type(site) == Some(false))
    }

    /// Whether every overload has a parameter for `argument` whose type is a `T` without bounds that
    /// the call does not give.
    fn takes_any_type(&self, call: Site, argument: Id) -> bool {
        let ast = self.ast(call);
        if ast.children(call.id).any(|id| ast.kind(id) == K::TypeArgs) {
            return false;
        }
        let Some(index) = ast.args(call.id).iter().position(|&id| id == argument) else {
            return false;
        };
        let Some(Function(function)) = ast.callee(call.id).map(|id| self.infer(call.at(id))) else {
            return false;
        };
        let mut parameters = (self.overloads(function).into_iter())
            .filter_map(|overload| Some((overload, *self.parameters(overload).get(index)?)))
            .peekable();
        parameters.peek().is_some()
            && parameters.all(|(overload, parameter)| {
                matches!(self.infer(parameter), Parameter(key)
                    if self.is_unbounded(key) && self.type_parameter_index(overload, key).is_some())
            })
    }
}
