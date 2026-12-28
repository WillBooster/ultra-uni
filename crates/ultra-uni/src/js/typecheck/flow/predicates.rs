use super::{F, Id, K, Project, Site, Type, alternatives::narrow_union_parts, filter};
use Type::*;

impl<'a> Project<'a> {
    pub(super) fn predicate_guard(
        &self,
        callee: Site,
        index: usize,
        input: Type<'a>,
        truth: bool,
    ) -> Type<'a> {
        let Some(target) = self.predicate(callee, index) else {
            return input;
        };
        if truth {
            return Type::alternatives(
                input
                    .choices()
                    .iter()
                    .filter_map(|item| self.common_type(item, &target)),
            );
        }
        self.without(input, &target)
    }

    /// The alternatives of `ty` that are not a `target`.
    fn without(&self, ty: Type<'a>, target: &Type<'a>) -> Type<'a> {
        let left = filter(ty, false, |item| match (target, item) {
            (Shape(a) | Applied(a, _), Shape(b) | Applied(b, _)) => Some(a == b),
            (_, Atom("null" | "undefined" | "void")) if !target.can_be_null() => Some(false),
            _ if item.unknown() => None,
            _ => Some(self.compatible(item, target)),
        });
        Type::union(
            (left.choices().iter())
                .map(|item| narrow_union_parts(item, &|part| self.without(part, target))),
        )
    }

    fn predicate(&self, callee: Site, index: usize) -> Option<Type<'a>> {
        let Function(function) = self.infer(callee) else {
            return None;
        };
        let ast = self.ast(function);
        // A function type has no annotation around the predicate.
        let predicate = (ast.children(function.id))
            .filter_map(|id| match ast.kind(id) {
                K::PredicateAnnotation => ast.first(id),
                _ => Some(id),
            })
            .find(|&id| ast.kind(id) == K::TypePredicate)?;
        let parameter = *self.parameters(function).get(index)?;
        let name = ast.field(predicate, F::Name)?;
        let pattern = ast.field(parameter.id, F::Pattern)?;
        if ast.text(name) != ast.text(pattern) {
            return None;
        }
        Some(self.infer(function.at(ast.field(predicate, F::Type)?)))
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

    /// Whether `ty` is an interface or a class that extends `base`.
    fn derives_from(&self, ty: &Type<'a>, base: &Type<'a>) -> bool {
        let (Shape(owner) | Applied(owner, _), Shape(base) | Applied(base, _)) = (ty, base) else {
            return false;
        };
        let (owner, base) = (
            self.primary_interface(*owner),
            self.primary_interface(*base),
        );
        owner != base
            && !self.visit_hierarchy(owner, false, &mut |part, _| {
                self.primary_interface(part) != base
            })
    }

    fn common_type(&self, item: &Type<'a>, target: &Type<'a>) -> Option<Type<'a>> {
        if matches!(item, Atom("unknown")) {
            return Some(target.clone());
        }
        if target.unknown() || matches!(target, Atom("unknown")) {
            return Some(item.clone());
        }
        if item.unknown() {
            let is_unresolved = matches!(item, Opaque | Atom("any")) && self.is_any_object(target);
            return Some(if is_unresolved {
                Opaque
            } else {
                target.clone()
            });
        }
        if matches!(item, Atom("null" | "undefined" | "void")) && !target.can_be_null() {
            return None;
        }
        if self.derives_from(target, item) {
            return Some(target.clone());
        }
        if self.compatible(item, target) {
            return Some(item.clone());
        }
        if self.compatible(target, item) {
            return Some(target.clone());
        }
        match (item, target) {
            (Atom(_) | Literal(..), Atom(_) | Literal(..)) => None,
            (Intersection(parts), _) if parts.len() >= 32 => Some(item.clone()),
            (Intersection(parts), _) => {
                let mut both = parts.to_vec();
                both.push(target.clone());
                Some(Intersection(both.into()))
            }
            _ => Some(Intersection([item.clone(), target.clone()].into())),
        }
    }

    /// Whether `==` between a property and a literal gives what `===` gives, as both have the same
    /// primitive type.
    pub(super) fn is_same_loosely(
        &self,
        site: Site,
        ty: &Type<'a>,
        subject: Id,
        literal: Id,
    ) -> bool {
        let Some((key, (kind, _))) =
            (self.guard_key(site, subject)).zip(self.singleton(site.at(literal)))
        else {
            return false;
        };
        (ty.choices().iter())
            .filter_map(|part| self.property(part, key))
            .all(|value| {
                (value.choices().iter()).all(|part| {
                    part.absent() || matches!(part, Atom(name) | Literal(name, _) if *name == kind)
                })
            })
    }
}
