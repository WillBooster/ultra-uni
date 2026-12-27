use super::{F, Id, K, Project, Site, Type, same_value};

impl<'a> Project<'a> {
    pub(in super::super) fn pattern_narrowing(
        &self,
        site: Site,
        decl: Site,
        value: Type<'a>,
    ) -> (&'a str, Type<'a>) {
        let Some(name) = self.bound_key(site, decl) else {
            return (self.text(site), value);
        };
        if matches!(value, Type::Union(_)) && self.stable_reference(site) {
            return (name, self.narrow_at(site, decl, value));
        }
        (name, value)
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
            return self.bound_key(reference, owner);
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

    fn bound_key(&self, site: Site, decl: Site) -> Option<&'a str> {
        let ast = self.ast(decl);
        let pattern = ast
            .field(decl.id, F::Name)
            .or_else(|| ast.field(decl.id, F::Pattern))?;
        let name = self.text(site);
        ast.children(pattern)
            .find_map(|child| match ast.kind(child) {
                K::ShorthandPattern if ast.text(child) == name => Some(name),
                K::PairPattern if ast.is_ident(ast.field(child, F::Value)?, name) => {
                    self.member_name(decl.at(child))
                }
                _ => None,
            })
    }
}
