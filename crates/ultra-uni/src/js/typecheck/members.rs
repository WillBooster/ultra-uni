use std::{cell::Cell, rc::Rc};

use super::{Ast, F, HashMap, Id, K, Project, RefCell, Site, Type, project::declarations};

#[derive(Default)]
pub(super) struct Index<'a> {
    groups: RefCell<HashMap<(Site, Group), Lookup<'a>>>,
    entries: Cell<usize>,
}

#[derive(Clone)]
enum Lookup<'a> {
    Seen,
    Stream,
    Indexed(Rc<[Member<'a>]>),
}

#[derive(Clone, Copy, Eq, PartialEq, Hash)]
enum Group {
    Instance,
    Static,
    Namespace,
}

#[derive(Clone, Copy)]
enum Member<'a> {
    Named(&'a str, Id),
    Parameter(&'a str, Id),
    Dynamic(Id),
}

impl<'a> Project<'a> {
    pub(super) fn own_member(&self, site: Site, key: &str, class_value: bool) -> Option<Type<'a>> {
        if class_value && key == "prototype" {
            return Some(Type::Shape(site));
        }
        let group = if class_value {
            Group::Static
        } else {
            Group::Instance
        };
        let mut incomplete = false;
        let members = self.declared_members(site, class_value);
        let found = self
            .members
            .find(site, group, members, |member| match member {
                Member::Named(name, _) | Member::Parameter(name, _) => name == key,
                Member::Dynamic(id) => self.dynamic_match(site.at(id), key, &mut incomplete),
            });
        match found {
            Some(Member::Named(_, id) | Member::Dynamic(id)) => Some(self.member_type(site.at(id))),
            Some(Member::Parameter(_, id)) => Some(self.infer(site.at(id))),
            None => incomplete.then_some(Type::Opaque),
        }
    }

    fn dynamic_match(&self, member: Site, key: &str, incomplete: &mut bool) -> bool {
        let ast = self.ast(member);
        let id = member.id;
        if ast.is(id, &[K::CallSig, K::ConstructSig]) {
            // An explicit declaration takes priority over Function.prototype's fallback.
            *incomplete |= matches!(key, "call" | "bind" | "apply" | "prototype");
        }
        if ast.kind(id) == K::Spread || ast.kind(id) == K::IndexSig && accepts_index(ast, id, key) {
            *incomplete = true;
            return false;
        }
        self.member_name(member) == Some(key)
    }

    pub(super) fn ambient_member(&self, module: Site, name: &str, qualified: bool) -> Option<Site> {
        let ast = self.ast(module);
        let body = ast.field(module.id, F::Body)?;
        let members = ast
            .children(body)
            .flat_map(|id| declarations(ast, id))
            .map(|(name, id)| Member::Named(name, id));
        let mut result = None;
        self.members
            .find(module, Group::Namespace, members, |member| {
                if let Member::Named(candidate, id) = member
                    && candidate == name
                {
                    result = Some(module.at(id));
                    return (ast.kind(id) == K::Namespace) == qualified;
                }
                false
            });
        result
    }

    fn declared_members(&self, site: Site, class_value: bool) -> impl Iterator<Item = Member<'a>> {
        let ast = self.ast(site);
        let body = ast.field(site.id, F::Body).unwrap_or(site.id);
        ast.children(body)
            .filter(move |&id| class_value == ast.token(id, "static").is_some())
            .flat_map(move |id| {
                let params = (!class_value && ast.kind(id) == K::Method)
                    .then(|| ast.field(id, F::Parameters))
                    .flatten();
                let parameters = params
                    .into_iter()
                    .flat_map(|params| ast.children(params))
                    .filter_map(|param| {
                        let name = ast.field(param, F::Pattern)?;
                        ast.is_parameter_property(param)
                            .then(|| Member::Parameter(ast.text(name), param))
                    });
                parameters.chain(self.classify_member(site.at(id)))
            })
    }

    fn classify_member(&self, site: Site) -> Option<Member<'a>> {
        let ast = self.ast(site);
        let id = site.id;
        if self.class_constructor(site) {
            return None;
        }
        // Computed names must be inferred in lookup order, outside the cache borrow.
        if ast.is(id, &[K::Spread, K::IndexSig, K::CallSig, K::ConstructSig])
            || ast
                .field(id, F::Key)
                .or_else(|| ast.field(id, F::Name))
                .is_some_and(|key| ast.kind(key) == K::Computed)
        {
            return Some(Member::Dynamic(id));
        }
        self.member_name(site).map(|name| Member::Named(name, id))
    }
}

impl<'a> Index<'a> {
    fn find(
        &self,
        site: Site,
        group: Group,
        mut members: impl Iterator<Item = Member<'a>>,
        mut matches: impl FnMut(Member<'a>) -> bool,
    ) -> Option<Member<'a>> {
        // One-off lookups can touch thousands of large catalogs. Charge one slot
        // per group and member so even repeated lookups cannot duplicate the AST.
        const SLOTS: usize = 16_384;
        let key = (site, group);
        let cached = self.groups.borrow().get(&key).cloned();
        let wanted = |member: &Member<'a>| matches(*member);
        let room = SLOTS - self.entries.get();
        match cached {
            Some(Lookup::Indexed(index)) => return index.iter().copied().find(wanted),
            Some(Lookup::Stream) => return members.find(wanted),
            _ if room == 0 => return members.find(wanted),
            None => {
                self.groups.borrow_mut().insert(key, Lookup::Seen);
                self.entries.set(self.entries.get() + 1);
                return members.find(wanted);
            }
            Some(Lookup::Seen) => {}
        }
        let prefix: Vec<_> = members.by_ref().take(room + 1).collect();
        if prefix.len() > room {
            self.groups.borrow_mut().insert(key, Lookup::Stream);
            return prefix.into_iter().chain(members).find(wanted);
        }
        let index: Rc<[_]> = prefix.into();
        self.entries.set(self.entries.get() + index.len());
        self.groups
            .borrow_mut()
            .insert(key, Lookup::Indexed(index.clone()));
        index.iter().copied().find(wanted)
    }
}

fn accepts_index(ast: &Ast, member: Id, key: &str) -> bool {
    !ast.children(member)
        .any(|child| ast.kind(child) == K::Primitive && ast.text(child) == "number")
        || key.parse::<f64>().is_ok()
}
