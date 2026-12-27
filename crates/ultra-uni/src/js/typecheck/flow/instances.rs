use super::{F, Id, K, Project, Site, Type, accesses, filter, same_value};
use Type::*;

impl<'a> Project<'a> {
    pub(super) fn instance_guard(
        &self,
        site: Site,
        ty: Type<'a>,
        (left, right): (Id, Id),
        success: bool,
    ) -> Type<'a> {
        let ast = self.ast(site);
        if !same_value(ast, left, site.id) {
            if success
                && accesses(ast, left, site.id)
                && self.standard_instance_test(site.at(right))
            {
                return ty.without_null();
            }
            return ty;
        }
        let constructor = site.at(right);
        if ast.is_ident(right, "Promise") && self.standard_builtin_constructor(constructor) {
            return filter(ty, success, native_promise);
        }
        let Some(target) = self.instance(self.infer(constructor), None) else {
            return if success && self.standard_instance_test(constructor) {
                filter(ty, true, |part| primitive_value(part).then_some(false))
            } else {
                ty
            };
        };
        if success {
            return target;
        }
        filter(ty, false, |part| match (part, &target) {
            (Shape(a) | Applied(a, _), Shape(b) | Applied(b, _)) => {
                Some(self.primary_interface(*a) == self.primary_interface(*b))
            }
            _ => None,
        })
    }

    fn standard_instance_test(&self, constructor: Site) -> bool {
        let ast = self.ast(constructor);
        if ast.kind(constructor.id) == K::Ident
            && super::super::diagnostics::is_builtin(self.text(constructor), self.options.browser)
            && self.standard_builtin_constructor(constructor)
        {
            return true;
        }
        let Class(class) = self.infer(constructor) else {
            return false;
        };
        let ast = self.ast(class);
        if ast
            .children(class.id)
            .any(|id| ast.kind(id) == K::ClassHeritage)
        {
            return false;
        }
        ast.field(class.id, F::Body).is_some_and(|body| {
            !ast.children(body).any(|item| {
                ast.token(item, "static").is_some()
                    && ast
                        .field(item, F::Name)
                        .is_some_and(|key| ast.kind(key) == K::Computed)
            })
        })
    }

    fn standard_builtin_constructor(&self, constructor: Site) -> bool {
        let Some(decl) = self
            .declaration(constructor)
            .filter(|decl| !self.files[decl.file].path.is_empty())
        else {
            return true;
        };
        if self.files[decl.file].checked
            || self.globals.values.get(self.text(constructor)) != Some(&decl)
        {
            return false;
        }
        let Shape(shape) = self.infer(constructor) else {
            return false;
        };
        let ast = self.ast(shape);
        ast.kind(shape.id) == K::ObjectType
            && ast
                .children(shape.id)
                .any(|id| ast.kind(id) == K::ConstructSig)
            && !ast.children(shape.id).any(|id| {
                ast.kind(id) == K::IndexSig
                    || ast
                        .field(id, F::Name)
                        .is_some_and(|key| ast.kind(key) == K::Computed)
            })
    }
}

fn native_promise(part: &Type) -> Option<bool> {
    let parts = match part {
        Intersection(items) => items.as_ref(),
        other => std::slice::from_ref(other),
    };
    parts.iter().find_map(|ty| match ty {
        Promise(_) => Some(true),
        _ if primitive_value(ty) => Some(false),
        _ => None,
    })
}

fn primitive_value(part: &Type) -> bool {
    matches!(
        part,
        Literal(..)
            | Atom(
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
