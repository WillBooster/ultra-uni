use super::{F, Id, K, Project, Site, Type, definitely_present};
use Type::*;

impl<'a> Project<'a> {
    pub(super) fn after_write(
        &self,
        site: Site,
        test: Id,
        ty: Type<'a>,
        declared: &Type<'a>,
    ) -> Type<'a> {
        let ast = self.ast(site);
        let Some(right) = ast.field(test, F::Right) else {
            return ty;
        };
        let rhs = self.infer(site.at(right));
        let op = ast.operator(test);
        if matches!(op, "??=" | "||=" | "&&=") {
            return self.logical_result(op, ty, self.assigned(rhs, declared), declared);
        }
        if ast.kind(test) == K::Assign && self.compatible(&rhs, declared) {
            if !matches!(declared, Union(_) | Evolving | Atom("boolean"))
                && !rhs.choices().iter().any(Type::unknown)
            {
                return declared.clone();
            }
            let target = declared.clone().without_null();
            // `a = b = {}` gives both what the literal is.
            let value = std::iter::successors(Some(ast.peel(right)), |&id| {
                (ast.kind(id) == K::Assign)
                    .then(|| ast.field(id, F::Right))
                    .flatten()
                    .map(|id| ast.peel(id))
            });
            if value.take(16).any(|id| ast.kind(id) == K::Object) {
                let mut matching =
                    (target.choices().iter()).filter(|part| self.normalizes_to(&rhs, part));
                if let Some(first) = matching.next()
                    && matching.next().is_none()
                {
                    return first.clone();
                }
            }
            return self.assigned(rhs, declared);
        }
        if ast.kind(test) == K::AugAssign {
            return Type::alternatives(ty.choices().iter().map(Type::wide));
        }
        if definitely_present(&rhs) {
            return declared.clone().without_null();
        }
        declared.clone()
    }

    /// The alternatives of `declared` that a value of the type `value` can be. A part of it that
    /// fits several is unknown, as `compatible` accepts what it cannot decide.
    fn assigned(&self, value: Type<'a>, declared: &Type<'a>) -> Type<'a> {
        if matches!(declared, Evolving) {
            return value;
        }
        let parts = value.choices().iter().map(|part| {
            let is_object = matches!(part, Shape(_) | Applied(..) | Intersection(_));
            let fits: Vec<_> = (declared.choices().iter())
                .filter(|choice| is_object && !choice.absent() && self.compatible(part, choice))
                .cloned()
                .collect();
            match &fits[..] {
                [] => part.clone(),
                [only] => only.clone(),
                _ if fits.iter().any(|choice| part.same_evidence(choice)) => part.clone(),
                _ => Opaque,
            }
        });
        Type::alternatives(parts.collect::<Vec<_>>())
    }
}
