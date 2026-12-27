use std::rc::Rc;

use super::{Ast, F, HashMap, Id, K, Project, RefCell, Site, Type, project::declarations};

#[derive(Default)]
pub(super) struct Index<'a> {
    groups: RefCell<HashMap<(Site, Group), Rc<[Member<'a>]>>>,
}

#[derive(Clone, Copy, Eq, PartialEq, Hash)]
enum Group {
    Instance,
    Static,
    Namespace,
}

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
        let members = self.members(site, group);
        let mut incomplete = false;
        for member in members.iter() {
            let id = match *member {
                Member::Named(name, id) if name == key => id,
                Member::Parameter(name, id) if name == key => return Some(self.infer(site.at(id))),
                Member::Dynamic(id) if self.dynamic_match(site.at(id), key, &mut incomplete) => id,
                _ => continue,
            };
            return Some(self.member_type(site.at(id)));
        }
        incomplete.then_some(Type::Opaque)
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
        let members = self.members(module, Group::Namespace);
        let mut fallback = None;
        for member in members.iter() {
            if let Member::Named(candidate, id) = *member
                && candidate == name
            {
                if (ast.kind(id) == K::Namespace) == qualified {
                    return Some(module.at(id));
                }
                fallback = Some(module.at(id));
            }
        }
        fallback
    }

    fn members(&self, site: Site, group: Group) -> Rc<[Member<'a>]> {
        self.members
            .groups
            .borrow_mut()
            .entry((site, group))
            .or_insert_with(|| match group {
                Group::Namespace => {
                    let ast = self.ast(site);
                    let Some(body) = ast.field(site.id, F::Body) else {
                        return Rc::default();
                    };
                    ast.children(body)
                        .flat_map(|id| declarations(ast, id))
                        .map(|(name, id)| Member::Named(name, id))
                        .collect()
                }
                Group::Static | Group::Instance => self.index_members(site, group == Group::Static),
            })
            .clone()
    }

    fn index_members(&self, site: Site, class_value: bool) -> Rc<[Member<'a>]> {
        let ast = self.ast(site);
        let body = ast.field(site.id, F::Body).unwrap_or(site.id);
        let mut members = Vec::new();
        for id in ast
            .children(body)
            .filter(|&id| class_value == ast.token(id, "static").is_some())
        {
            if !class_value
                && ast.kind(id) == K::Method
                && let Some(params) = ast.field(id, F::Parameters)
            {
                members.extend(ast.children(params).filter_map(|param| {
                    let name = ast.field(param, F::Pattern)?;
                    ast.is_parameter_property(param)
                        .then(|| Member::Parameter(ast.text(name), param))
                }));
            }
            if self.class_constructor(site.at(id)) {
                continue;
            }
            // Computed names must be inferred in lookup order, after releasing the cache borrow.
            if ast.is(id, &[K::Spread, K::IndexSig, K::CallSig, K::ConstructSig])
                || ast
                    .field(id, F::Key)
                    .or_else(|| ast.field(id, F::Name))
                    .is_some_and(|key| ast.kind(key) == K::Computed)
            {
                members.push(Member::Dynamic(id));
            } else if let Some(name) = self.member_name(site.at(id)) {
                members.push(Member::Named(name, id));
            }
        }
        members.into()
    }
}

fn accepts_index(ast: &Ast, member: Id, key: &str) -> bool {
    !ast.children(member)
        .any(|child| ast.kind(child) == K::Primitive && ast.text(child) == "number")
        || key.parse::<f64>().is_ok()
}
