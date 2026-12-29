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
            let is_accessed = success && accesses(ast, left, site.id);
            return if is_accessed { ty.without_null() } else { ty };
        }
        let constructor = site.at(right);
        if let Some(narrowed) = self.builtin_guard(constructor, &ty, success) {
            return narrowed;
        }
        let Some(target) = self.instance(self.infer(constructor), None) else {
            return if success {
                self.instance_of_unknown(ty, constructor)
            } else {
                ty
            };
        };
        if success {
            return self.instance_of(ty, &target);
        }
        let is_target = |part: &Type<'a>| match (part, &target) {
            (Shape(_) | Applied(..), Shape(_) | Applied(..)) => {
                Some(self.is_instance(part, &target) == Some(true))
            }
            _ => None,
        };
        if self.standard_instance_test(constructor) {
            filter(ty, false, is_target)
        } else if let Union(parts) = &ty
            && parts.iter().any(|part| is_target(part) == Some(true))
        {
            Opaque
        } else {
            ty
        }
    }

    /// `ty` after a test for a class of the language whose instances have types of their own.
    fn builtin_guard(&self, constructor: Site, ty: &Type<'a>, success: bool) -> Option<Type<'a>> {
        let is_instance = match self.text(constructor) {
            "Promise" => native_promise,
            "Array" => native_array,
            _ => return None,
        };
        let is_known = ty
            .choices()
            .iter()
            .any(|part| is_instance(part) == Some(true));
        if success && !is_known || !self.standard_builtin_constructor(constructor) {
            return None;
        }
        Some(filter(ty.clone(), success, |part| {
            is_instance(part).or((success && !part.unknown()).then_some(false))
        }))
    }

    /// `ty` after a successful test. Like TypeScript, looks at the classes before the structure.
    fn instance_of(&self, ty: Type<'a>, target: &Type<'a>) -> Type<'a> {
        let parts = ty.choices();
        let instances = |expected| {
            let mut found = (parts.iter())
                .filter(|part| self.is_instance(part, target) == expected)
                .peekable();
            found.peek().is_some().then(|| Type::union(found.cloned()))
        };
        if let Some(known) = instances(Some(true)) {
            return known;
        }
        if (parts.iter()).any(|part| self.extends(target, part) == Some(true)) {
            return target.clone();
        }
        if let Some(possible) = instances(None) {
            return Type::union(
                possible
                    .choices()
                    .iter()
                    .map(|part| Type::intersection([part.clone(), target.clone()].into())),
            );
        }
        if parts.iter().any(|part| self.has_shape_of(target, part)) {
            return target.clone();
        }
        self.is_a(ty, target)
    }

    /// Whether the class of `part` is the one of `target` or extends it, if that is known.
    fn is_instance(&self, part: &Type<'a>, target: &Type<'a>) -> Option<bool> {
        match (part, target) {
            (Shape(a) | Applied(a, _), Shape(b) | Applied(b, _))
                if self.primary_interface(*a) == self.primary_interface(*b) =>
            {
                Some(true)
            }
            _ => self.extends(part, target),
        }
    }

    /// `ty` after a test for a constructor whose instances have no known type.
    fn instance_of_unknown(&self, ty: Type<'a>, constructor: Site) -> Type<'a> {
        if self.standard_instance_test(constructor) {
            let objects = filter(ty, true, |part| part.is_primitive().then_some(false));
            if objects.choices().iter().any(|part| !part.is_primitive()) {
                Opaque
            } else {
                objects
            }
        } else if (self.infer(constructor).choices().iter())
            .any(|part| matches!(part, Opaque | Atom("any")))
        {
            Opaque
        } else {
            ty.without_null()
        }
    }

    fn standard_instance_test(&self, constructor: Site) -> bool {
        let ast = self.ast(constructor);
        if ast.kind(constructor.id) == K::Ident
            && super::super::diagnostics::is_builtin(self.text(constructor), self.options.browser)
            && self.standard_builtin_constructor(constructor)
        {
            return true;
        }
        let mut constructor = constructor;
        for _ in 0..32 {
            let Class(class) = self.infer(constructor) else {
                return false;
            };
            let ast = self.ast(class);
            let is_customized = ast.field(class.id, F::Body).is_none_or(|body| {
                ast.children(body).any(|item| {
                    ast.token(item, "static").is_some()
                        && ast
                            .field(item, F::Name)
                            .is_some_and(|key| ast.kind(key) == K::Computed)
                })
            });
            if is_customized {
                return false;
            }
            let Some(base) = (ast.children(class.id)).find_map(|id| ast.extends_clause(id)) else {
                return true;
            };
            let Some(base) = ast.field(base, F::Value) else {
                return false;
            };
            constructor = class.at(base);
        }
        false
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
        let mut constructible = false;
        for fragment in self.fragments(shape) {
            let ast = self.ast(fragment);
            let body = match ast.kind(fragment.id) {
                K::Interface => ast.field(fragment.id, F::Body),
                K::ObjectType => Some(fragment.id),
                _ => None,
            };
            let Some(body) = body else { return false };
            for id in ast.children(body) {
                if ast.kind(id) == K::IndexSig || self.custom_instance_member(fragment.at(id)) {
                    return false;
                }
                constructible |= ast.kind(id) == K::ConstructSig;
            }
        }
        constructible
    }

    fn custom_instance_member(&self, member: Site) -> bool {
        let ast = self.ast(member);
        let Some(name) = ast
            .field(member.id, F::Name)
            .filter(|&id| ast.kind(id) == K::Computed)
        else {
            return false;
        };
        !ast.first(name).is_some_and(|key| {
            ast.property_name(key) == Some("species")
                && ast
                    .field(key, F::Object)
                    .is_some_and(|owner| ast.is_ident(owner, "Symbol"))
        })
    }
}

fn native_array(part: &Type) -> Option<bool> {
    match part {
        Array(_) | Tuple(_) => Some(true),
        _ => part.is_primitive().then_some(false),
    }
}

fn native_promise(part: &Type) -> Option<bool> {
    let parts = match part {
        Intersection(items) => items.as_ref(),
        other => std::slice::from_ref(other),
    };
    parts.iter().find_map(|ty| match ty {
        Promise(_) => Some(true),
        _ if ty.is_primitive() => Some(false),
        _ => None,
    })
}
