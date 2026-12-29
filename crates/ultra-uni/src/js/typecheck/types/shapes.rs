use super::{Project, Site, Type};
use Type::*;

impl<'a> Project<'a> {
    pub(super) fn matches_combinations(
        &self,
        actual: &Type<'a>,
        alternatives: &[Type<'a>],
        compare: &mut impl FnMut(&Type<'a>, &Type<'a>) -> bool,
    ) -> bool {
        let Shape(owner) = actual else { return false };
        if !self.is_object_literal(actual)
            || !alternatives
                .iter()
                .any(|part| matches!(part, Shape(_) | Applied(..)))
        {
            return false;
        }
        let mut cases = vec![Vec::new()];
        for member in self.ast(*owner).children(owner.id) {
            let Some(key) = self.member_name(owner.at(member)) else {
                continue;
            };
            let Some(Union(tags)) = self.property(actual, key) else {
                continue;
            };
            if !tags.iter().all(|tag| matches!(tag, Literal(..)))
                || !alternatives
                    .iter()
                    .any(|part| matches!(self.property(part, key), Some(Literal(..))))
            {
                continue;
            }
            if cases.len() * tags.len() > 25 {
                return true;
            }
            cases = cases
                .into_iter()
                .flat_map(|case| {
                    tags.iter().map(move |tag| {
                        let mut next = case.clone();
                        next.push((key, tag.clone()));
                        next
                    })
                })
                .collect();
        }
        cases.len() > 1
            && cases.iter().all(|case| {
                alternatives.iter().any(|part| {
                    let (Shape(site) | Applied(site, _)) = part else {
                        return false;
                    };
                    self.matches_shape(actual, part, *site, case, compare)
                })
            })
    }

    pub(super) fn matches_shape(
        &self,
        actual: &Type<'a>,
        expected: &Type<'a>,
        b: Site,
        selected: &[(&'a str, Type<'a>)],
        compare: &mut impl FnMut(&Type<'a>, &Type<'a>) -> bool,
    ) -> bool {
        if self.adds_to_library(b) && !actual.is_primitive() {
            return true;
        }
        let Some(members) = self.members_for(b, matches!(expected, Type::Class(_))) else {
            return true;
        };
        members
            .iter()
            .all(|&(key, optional)| match self.property(actual, key) {
                Some(_) if self.only_computed(actual, key) => optional,
                Some(value) => compare(
                    selected
                        .iter()
                        .find(|(name, _)| *name == key)
                        .map_or(&value, |(_, tag)| tag),
                    &self.property(expected, key).unwrap_or(Type::Opaque),
                ),
                None => optional,
            })
    }
}
