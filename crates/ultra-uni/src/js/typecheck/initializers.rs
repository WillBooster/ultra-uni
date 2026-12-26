use super::{F, K, Project, Site, Type};
use Type::*;

impl<'a> Project<'a> {
    pub(super) fn array_literal(&self, site: Site) -> Type<'a> {
        let ast = self.ast(site);
        let items = ast.children(site.id).map(|item| site.at(item));
        if ast.kind(site.id) == K::Array
            && ast.first(site.id).is_some()
            && self.writable_literal(site)
        {
            let element =
                Type::union(items.map(|item| self.mutable_initializer(item, self.infer(item), 0)));
            return Array(std::rc::Rc::new(element));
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
            && self.writable_literal(site)
            && let Some(item) = self.field(site, F::Value)
        {
            self.mutable_initializer(item, ty, 0)
        } else if ast.is(id, &[K::Field, K::RequiredParam]) {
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
            self.mutable_initializer(initializer, ty, 0)
        } else {
            ty
        }
    }

    fn mutable_initializer(&self, site: Site, ty: Type<'a>, depth: usize) -> Type<'a> {
        let ast = self.ast(site);
        let id = ast.peel(site.id);
        match ast.kind(id) {
            K::AsExpr | K::TypeAssertion => ty,
            K::Ternary if depth < 32 => Type::union(ast.children(id).skip(1).map(|item| {
                let branch = site.at(item);
                self.mutable_initializer(branch, self.infer(branch), depth + 1)
            })),
            _ => ty.wide(),
        }
    }

    fn writable_literal(&self, site: Site) -> bool {
        let ast = self.ast(site);
        for owner in ast.near_ancestors(site.id) {
            match ast.kind(owner) {
                K::Object | K::Pair | K::Array | K::Paren | K::Ternary => continue,
                K::Declarator | K::Field | K::RequiredParam => {
                    return ast.field(owner, F::Type).is_none();
                }
                _ => return false,
            }
        }
        false
    }
}
