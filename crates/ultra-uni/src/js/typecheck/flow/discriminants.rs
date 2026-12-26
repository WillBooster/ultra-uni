use super::{F, Id, K, Project, Site, Type, conditions, filter, string_matches};
use Type::*;

impl<'a> Project<'a> {
    pub(super) fn boolean_property(&self, value: Type<'a>, name: &str, truth: bool) -> Type<'a> {
        filter(value, truth, |part| match self.property(part, name)? {
            Literal("boolean", symbol) => Some(symbol == "true"),
            _ => None,
        })
    }

    pub(in super::super) fn pattern_narrowing(
        &self,
        site: Site,
        decl: Site,
        mut value: Type<'a>,
    ) -> (&'a str, Type<'a>) {
        let Some(name) = self.bound_key(site, decl) else {
            return (self.text(site), value);
        };
        if !matches!(value, Union(_)) || !self.stable_reference(site) {
            return (name, value);
        }
        let ast = self.ast(site);
        for (test, truth) in conditions(ast, site.id, true).into_iter().rev() {
            let Some((subject, literal, equal)) = self.tested_binding(site, test, truth) else {
                continue;
            };
            if self.declaration(subject) != Some(decl) || !self.stable_reference(subject) {
                continue;
            }
            let Some(key) = self.bound_key(subject, decl) else {
                continue;
            };
            value = match literal {
                Some(string) => filter(value, equal, |part| {
                    string_matches(&self.property(part, key)?, &[string])
                }),
                None => self.boolean_property(value, key, equal),
            };
        }
        (name, value)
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

    fn tested_binding(
        &self,
        site: Site,
        test: Id,
        truth: bool,
    ) -> Option<(Site, Option<&'a str>, bool)> {
        let ast = self.ast(site);
        let test = ast.peel(test);
        let (subject, literal, equal) = match ast.operator(test) {
            "!" => (ast.field(test, F::Argument)?, None, !truth),
            op @ ("==" | "===" | "!=" | "!==") => {
                let left = ast.field(test, F::Left)?;
                let right = ast.field(test, F::Right)?;
                let (subject, literal) = if ast.kind(left) == K::Str {
                    (right, left)
                } else {
                    (left, right)
                };
                (
                    subject,
                    Some(ast.plain_string(literal)?),
                    truth != matches!(op, "!=" | "!=="),
                )
            }
            _ => (test, None, truth),
        };
        (ast.kind(subject) == K::Ident).then_some((site.at(subject), literal, equal))
    }
}
