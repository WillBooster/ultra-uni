use super::{F, K, Project, Site, Type, filter};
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
            let choices = match &input {
                Union(parts) => parts.as_ref(),
                other => std::slice::from_ref(other),
            };
            return Type::alternatives(
                choices
                    .iter()
                    .filter_map(|item| self.common_type(item, &target)),
            );
        }
        filter(input, false, |item| match (&target, item) {
            (Shape(a) | Applied(a, _), Shape(b) | Applied(b, _)) => Some(a == b),
            (_, Atom("null" | "undefined" | "void")) if !target.can_be_null() => Some(false),
            _ if item.unknown() => None,
            _ => Some(self.compatible(item, &target)),
        })
    }

    fn predicate(&self, callee: Site, index: usize) -> Option<Type<'a>> {
        let Function(function) = self.infer(callee) else {
            return None;
        };
        let ast = self.ast(function);
        let annotation = ast
            .children(function.id)
            .find(|&id| ast.kind(id) == K::PredicateAnnotation)?;
        let predicate = ast.first(annotation)?;
        if ast.kind(predicate) != K::TypePredicate {
            return None;
        }
        let parameter = *self.parameters(function).get(index)?;
        let name = ast.field(predicate, F::Name)?;
        let pattern = ast.field(parameter.id, F::Pattern)?;
        if ast.text(name) != ast.text(pattern) {
            return None;
        }
        Some(self.infer(function.at(ast.field(predicate, F::Type)?)))
    }

    fn common_type(&self, item: &Type<'a>, target: &Type<'a>) -> Option<Type<'a>> {
        if target.unknown() || matches!(target, Atom("unknown")) {
            return Some(item.clone());
        }
        if item.unknown() || matches!(item, Atom("unknown")) {
            return Some(target.clone());
        }
        if matches!(item, Atom("null" | "undefined" | "void")) && !target.can_be_null() {
            return None;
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
}
