use super::{F, K, Project, Site, Type};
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
            Type::union([yes, no])
        }
    }

    fn normalizes_to(&self, actual: &Type<'a>, target: &Type<'a>) -> bool {
        let Shape(literal) = actual else { return false };
        if let Union(options) = target {
            return options
                .iter()
                .any(|option| self.normalizes_to(actual, option));
        }
        let ast = self.ast(*literal);
        if ast.kind(literal.id) != K::Object {
            return false;
        }
        let mut keys = std::collections::HashSet::new();
        for field in ast.children(literal.id) {
            let Some(key) = self.member_name(literal.at(field)) else {
                return false;
            };
            keys.insert(key);
        }
        if keys.is_empty() {
            return false;
        }
        let mut pending = vec![(target.clone(), false)];
        let mut visited = std::collections::HashSet::new();
        while let Some((ty, partial)) = pending.pop() {
            let (Applied(owner, _) | Shape(owner)) = ty else {
                return false;
            };
            if !visited.insert((owner, partial)) {
                continue;
            }
            if visited.len() > 64 || !self.ast(owner).is(owner.id, &[K::Interface, K::ObjectType]) {
                return false;
            }
            for fragment in self.fragments(owner) {
                if !self.match_fragment(fragment, actual, partial, &mut keys, &mut pending) {
                    return false;
                }
            }
        }
        keys.is_empty()
    }

    fn match_fragment(
        &self,
        owner: Site,
        actual: &Type<'a>,
        partial: bool,
        keys: &mut std::collections::HashSet<&'a str>,
        pending: &mut Vec<(Type<'a>, bool)>,
    ) -> bool {
        let ast = self.ast(owner);
        let body = ast.field(owner.id, F::Body).unwrap_or(owner.id);
        for member in ast.children(body) {
            let Some(key) = self.structural_key(owner.at(member)) else {
                continue;
            };
            if let Some(value) = self.property(actual, key) {
                if !self.compatible(&value, &self.infer(owner.at(member))) {
                    return false;
                }
                keys.remove(key);
            } else if !partial && ast.token(member, "?").is_none() {
                return false;
            }
        }
        for clause in ast
            .children(owner.id)
            .filter(|&id| ast.kind(id) == K::ExtendsType)
        {
            for base in ast.children(clause) {
                let base = owner.at(base);
                if let Some(inner) = self.partial_base(base) {
                    pending.push((self.infer(inner), true));
                } else {
                    pending.push((self.infer(base), partial));
                }
            }
        }
        true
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
