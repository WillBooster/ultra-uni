use super::{K, NULL, Project, Site, Type, UNDEFINED, literal_matches};
use Type::*;

impl<'a> Project<'a> {
    pub(super) fn in_guard(&self, ty: Type<'a>, key: &'a str, truth: bool) -> Type<'a> {
        if truth && !self.mentions(&ty, key) {
            let mut parts = match ty {
                Intersection(parts) if parts.len() >= 128 => return Opaque,
                Intersection(parts) => parts.to_vec(),
                other => vec![other],
            };
            parts.push(UnknownProperty(key));
            return Type::intersection(parts.into());
        }
        Type::union(
            ty.choices()
                .iter()
                .filter_map(|part| match self.property(part, key) {
                    Some(value) => {
                        let can_miss =
                            || (self.is_optional_member(part, key)).unwrap_or(value.unknown());
                        (truth || can_miss()).then(|| part.clone())
                    }
                    None if self.mentions(part, key) => Some(narrow_union_parts(part, &|part| {
                        if self.mentions(&part, key) {
                            self.in_guard(part, key, truth)
                        } else {
                            part
                        }
                    })),
                    None => (!truth).then(|| part.clone()),
                }),
        )
    }

    /// Whether the member that the type declares by the name `key` is optional.
    fn is_optional_member(&self, ty: &Type<'a>, key: &str) -> Option<bool> {
        let (Shape(owner) | Applied(owner, _)) = ty else {
            return None;
        };
        let members = self.structural_members(*owner)?;
        (members.iter().find(|(name, _)| *name == key)).map(|&(_, optional)| optional)
    }

    /// Whether any alternative of the type has the property.
    fn mentions(&self, ty: &Type<'a>, key: &str) -> bool {
        match ty {
            Union(parts) | Intersection(parts) => parts.iter().any(|part| self.mentions(part, key)),
            _ => self.property(ty, key).is_some(),
        }
    }

    pub(super) fn narrow_by_key(
        &self,
        site: Site,
        ty: Type<'a>,
        key: &str,
        values: &[(&'static str, &'a str)],
        equal: bool,
    ) -> Type<'a> {
        if self.is_undecided(&ty, key) {
            let checks_presence = !values.is_empty()
                && values
                    .iter()
                    .all(|label| matches!(*label, NULL | UNDEFINED));
            return if checks_presence && !self.has_discriminant(&ty, key) {
                ty
            } else {
                Opaque
            };
        }
        self.narrow_by(site, ty, key, equal, &|property| {
            literal_matches(property, values)
        })
    }

    pub(super) fn narrow_by(
        &self,
        site: Site,
        ty: Type<'a>,
        key: &str,
        positive: bool,
        check: &dyn Fn(&Type<'a>) -> Option<bool>,
    ) -> Type<'a> {
        if self.has_discriminant(&ty, key) || self.was_discriminated(site, &ty, key) {
            self.filter_by_key(ty, key, positive, check)
        } else {
            ty
        }
    }

    pub(super) fn has_discriminant(&self, ty: &Type<'a>, key: &str) -> bool {
        if let Intersection(parts) = ty {
            return parts.iter().any(|part| self.has_discriminant(part, key));
        }
        let Union(parts) = ty else { return false };
        let mut first: Option<Type> = None;
        let mut has_unit = false;
        let mut differs = false;
        for part in parts.iter() {
            let Some(property) = self.property(part, key) else {
                continue;
            };
            has_unit = has_unit || self.has_unit_member(part, key, &property);
            if let Some(initial) = &first {
                differs |= !initial.same_evidence(&property);
            } else {
                first = Some(property);
            }
            if has_unit && differs {
                return true;
            }
        }
        false
    }

    fn has_unit_member(&self, owner: &Type<'a>, key: &str, property: &Type<'a>) -> bool {
        if property.has_only_units() {
            return true;
        }
        match owner {
            Intersection(parts) => parts.iter().any(|part| {
                self.property(part, key)
                    .is_some_and(|value| self.has_unit_member(part, key, &value))
            }),
            Shape(site) | Applied(site, _) => {
                let ast = self.ast(*site);
                let body = ast.field(site.id, super::F::Body).unwrap_or(site.id);
                ast.children(body).any(|id| {
                    let member = site.at(id);
                    ast.kind(id) == K::PropertySignature
                        && self.member_name(member) == Some(key)
                        && self
                            .annotation(member)
                            .and_then(|annotation| self.first(annotation))
                            .is_some_and(|ty| match ast.kind(ty.id) {
                                K::TemplateLiteralType => true,
                                K::NestedTypeId => {
                                    self.first(ty).is_some_and(|name| self.is_enum(name))
                                }
                                _ => false,
                            })
                })
            }
            _ => false,
        }
    }

    fn was_discriminated(&self, site: Site, ty: &Type<'a>, key: &str) -> bool {
        matches!(ty, Shape(_) | Applied(..))
            && self.ast(site).kind(site.id) == K::Ident
            && self
                .declaration(site)
                .is_some_and(|decl| self.has_discriminant(&self.infer(decl), key))
    }

    fn filter_by_key(
        &self,
        ty: Type<'a>,
        key: &str,
        positive: bool,
        check: &dyn Fn(&Type<'a>) -> Option<bool>,
    ) -> Type<'a> {
        Type::union(ty.choices().iter().filter_map(|part| {
            match self.property(part, key).and_then(|ty| check(&ty)) {
                Some(result) => (result == positive).then(|| part.clone()),
                None => Some(narrow_union_parts(part, &|part| {
                    if self.property(&part, key).is_some() {
                        self.filter_by_key(part, key, positive, check)
                    } else {
                        part
                    }
                })),
            }
        }))
    }

    /// Whether a test of the property `key` narrows `ty` to alternatives that are not known. Members
    /// of one that may not be left would be reported as missing.
    pub(super) fn is_undecided(&self, ty: &Type<'a>, key: &str) -> bool {
        match ty {
            Union(parts) => parts.iter().any(|part| {
                (self.property(part, key)).is_some_and(|ty| ty.unknown())
                    || self.is_undecided(part, key)
            }),
            Intersection(parts) => parts.iter().any(|part| self.is_undecided(part, key)),
            _ => false,
        }
    }
}

/// Whether the type is a union, or an intersection with one.
pub(super) fn has_alternatives(ty: &Type) -> bool {
    match ty {
        Union(_) => true,
        Intersection(parts) => parts.iter().any(has_alternatives),
        _ => false,
    }
}

/// Narrows `B | C` in `A & (B | C)`.
pub(super) fn narrow_union_parts<'a>(
    ty: &Type<'a>,
    narrow: &dyn Fn(Type<'a>) -> Type<'a>,
) -> Type<'a> {
    let Intersection(parts) = ty else {
        return ty.clone();
    };
    let parts: Vec<_> = (parts.iter())
        .map(|part| match part {
            Union(_) => narrow(part.clone()),
            _ => narrow_union_parts(part, narrow),
        })
        .collect();
    if parts.iter().any(|part| matches!(part, Atom("never"))) {
        return Atom("never");
    }
    Type::intersection(parts.into())
}
