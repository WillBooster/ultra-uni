use super::{F, Id, K, Project, Site, Type, same_value};

impl<'a> Project<'a> {
    /// `value` after the tests of the variable `site` and of the others that `decl` takes out of it.
    pub(in super::super) fn pattern_narrowing(
        &self,
        site: Site,
        decl: Site,
        value: Type<'a>,
    ) -> Type<'a> {
        if matches!(value, Type::Union(_)) && self.stable_reference(site) {
            return self.narrow_at(site, decl, value);
        }
        value
    }

    /// Whether a condition around a declaration is about the member `key` of its value.
    pub(in super::super) fn tests_member(&self, decl: Site, key: &str) -> bool {
        let ast = self.ast(decl);
        let Some(value) = ast.field(decl.id, F::Value).map(|value| ast.peel(value)) else {
            return false;
        };
        let is_member = |id| {
            ast.property_name(id) == Some(key)
                && (ast.field(id, F::Object)).is_some_and(|object| same_value(ast, object, value))
        };
        ast.is(value, &[K::Ident, K::Member, K::This])
            && (self.conditions(decl.at(value), false).into_iter())
                .filter(|&(test, _)| test != super::conditions::UNKNOWN)
                .any(|(test, _)| (test..=ast.last(test)).any(is_member))
    }

    pub(super) fn guard_key(&self, owner: Site, subject: Id) -> Option<&'a str> {
        let ast = self.ast(owner);
        if ast
            .field(subject, F::Object)
            .is_some_and(|object| same_value(ast, object, owner.id))
        {
            return ast.property_name(subject);
        }
        let reference = owner.at(subject);
        if ast.kind(subject) == K::Ident
            && self.stable_reference(reference)
            && self.declaration(reference) == Some(owner)
        {
            return (self.bound_key(reference, owner))
                .filter(|(_, has_default)| !has_default)
                .map(|(key, _)| key);
        }
        None
    }

    pub(super) fn stable_reference(&self, site: Site) -> bool {
        self.files[site.file].scopes.as_ref().is_some_and(|scopes| {
            scopes
                .resolve(site.id)
                .is_some_and(|index| !scopes.symbols[index].written)
        })
    }

    /// The key of the property that a pattern takes out for a variable, and whether the variable has a
    /// default. There is none for a variable in a nested pattern or for the rest of the value.
    pub(in super::super) fn bound_key(&self, site: Site, decl: Site) -> Option<(&'a str, bool)> {
        let ast = self.ast(decl);
        let pattern = ast
            .field(decl.id, F::Name)
            .or_else(|| ast.field(decl.id, F::Pattern))?;
        let name = self.text(site);
        ast.children(pattern)
            .find_map(|child| match ast.kind(child) {
                K::ShorthandPattern if ast.text(child) == name => Some((name, false)),
                K::ObjectAssignPattern if ast.text(ast.field(child, F::Left)?) == name => {
                    Some((name, true))
                }
                K::PairPattern => {
                    let value = ast.field(child, F::Value)?;
                    let has_default = ast.kind(value) == K::AssignPattern;
                    let variable = if has_default {
                        ast.field(value, F::Left)?
                    } else {
                        value
                    };
                    (ast.is_ident(variable, name))
                        .then(|| self.member_name(decl.at(child)))
                        .flatten()
                        .map(|key| (key, has_default))
                }
                _ => None,
            })
    }
}
