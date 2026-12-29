use super::{Project, Site, Type, flat_parts};
use Type::*;

impl<'a> Project<'a> {
    pub(super) fn matches_combinations(
        &self,
        actual: &Type<'a>,
        alternatives: &[Type<'a>],
        compare: &mut impl FnMut(&Type<'a>, &Type<'a>) -> bool,
    ) -> bool {
        if !matches!(actual, Shape(_) | Applied(..) | Intersection(_))
            || !alternatives
                .iter()
                .any(|part| matches!(part, Shape(_) | Applied(..) | Intersection(_)))
        {
            return false;
        }
        let Some(groups) = alternatives
            .iter()
            .map(|part| match part {
                Intersection(parts) => flat_parts(parts),
                _ => Some(vec![part]),
            })
            .collect::<Option<Vec<_>>>()
        else {
            return true;
        };
        let mut cases = vec![Vec::new()];
        for key in self.discriminants(&groups) {
            let Some(value) = self.property(actual, key).filter(Type::has_only_units) else {
                continue;
            };
            let Union(tags) = value.split_boolean() else {
                continue;
            };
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
                groups.iter().any(|group| {
                    group.iter().all(|part| match part {
                        Shape(site) | Applied(site, _) => {
                            self.matches_shape(actual, part, *site, case, compare)
                        }
                        _ => compare(actual, part),
                    })
                })
            })
    }

    fn discriminants(&self, groups: &[Vec<&Type<'a>>]) -> Vec<&'a str> {
        let mut keys = Vec::new();
        let mut remaining = 1024;
        for part in groups.iter().flatten() {
            let (Shape(site) | Applied(site, _)) = part else {
                continue;
            };
            let Some(members) = self.structural_members(*site) else {
                continue;
            };
            for &(key, _) in members.iter() {
                if remaining == 0 {
                    return keys;
                }
                remaining -= 1;
                if !keys.contains(&key)
                    && self
                        .property(part, key)
                        .is_some_and(|ty| ty.absent() || matches!(ty, Literal(..)))
                {
                    keys.push(key);
                }
            }
        }
        keys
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
