use super::{Ast, F, Id, K, Meaning, Project, Site, declarations};

impl<'a> Project<'a> {
    /// Joins the namespaces and module augmentations that extend each other, so that a lookup
    /// in one of them sees the members of all.
    pub(super) fn join_namespaces(&mut self) {
        let mut namespaces: Vec<(Site, Site)> = (self.primary_interfaces.iter())
            .filter(|(part, _)| self.ast(**part).is(part.id, &[K::Namespace, K::Module]))
            .map(|(&part, &primary)| (primary, part))
            .collect();
        namespaces.sort_by_key(|(_, part)| (part.file, part.id));
        let modules = (self.module_augmentations.iter())
            .filter_map(|&(name, site)| Some((self.module(site, name)?, site)));
        // The pairs are taken from the end. What a module exports can be a namespace, whose parts
        // come first.
        let mut pending: Vec<_> = namespaces.into_iter().chain(modules).rev().collect();
        while let Some((target, part)) = pending.pop() {
            let mut interfaces = Vec::new();
            for (owner, member) in self.shared_members(target, part) {
                let list = if self.is_namespace(member) {
                    if !self.is_namespace(owner) {
                        self.add_namespace(owner, member);
                        continue;
                    }
                    &mut pending
                } else {
                    &mut interfaces
                };
                list.push((owner, member));
            }
            self.join_interfaces(interfaces);
            self.extend_interface(self.primary_interface(target), part);
        }
    }

    /// Puts a namespace beside the class of the same name, as if both were in one file.
    fn add_namespace(&mut self, class: Site, namespace: Site) {
        if let Some(name) = self.field(class, F::Name).map(|name| self.text(name)) {
            self.inferences.path_targets.get_mut().clear();
            let names = &mut self.files[class.file].names;
            names.namespaces.entry(name).or_insert(namespace);
        }
    }

    /// The interfaces and namespaces that `part` and what was joined to it add to those in
    /// `target`.
    fn shared_members(&self, target: Site, part: Site) -> Vec<(Site, Site)> {
        let is_joined = self.primary_interface(target) == self.primary_interface(part);
        let parts = if is_joined {
            vec![part]
        } else {
            self.fragments(part).collect()
        };
        let mut shared = Vec::new();
        for part in parts {
            let ast = self.ast(part);
            shared.extend(
                namespace_members(ast, part.id)
                    .filter_map(|(name, id)| self.shared_member(target, name, part.at(id))),
            );
        }
        shared
    }

    /// The declaration of `name` in `target` and the one that adds to it.
    fn shared_member(&self, target: Site, name: &str, member: Site) -> Option<(Site, Site)> {
        let is_class =
            |site: Site| (self.ast(site)).is(site.id, &[K::ClassDecl, K::AbstractClassDecl]);
        let is_interface = |site: Site| self.ast(site).kind(site.id) == K::Interface;
        if !self.is_visible(member) {
            return None;
        }
        let meaning = if self.is_namespace(member) {
            Meaning::Namespace
        } else if is_interface(member) || is_class(member) {
            Meaning::Type
        } else {
            return None;
        };
        let owner = self
            .resolve_export(target, name, meaning, |_| None)?
            .declaration()?;
        let owner = self.origin(owner, meaning)?;
        if self.primary_interface(owner) == self.primary_interface(member) {
            return None;
        }
        // The members of an interface and a class are looked up from the class.
        if is_interface(owner) && is_class(member) {
            return Some((member, owner));
        }
        let is_shared = if meaning == Meaning::Namespace {
            self.is_namespace(owner) || is_class(owner)
        } else {
            is_interface(member) && (is_interface(owner) || is_class(owner))
        };
        is_shared.then_some((owner, member))
    }

    pub(super) fn extend_interface(&mut self, primary: Site, site: Site) {
        if primary == site || self.primary_interfaces.get(&site) == Some(&primary) {
            return;
        }
        // What a path leads to can depend on the parts.
        self.inferences.path_targets.get_mut().clear();
        let parts = self.augmentations.remove(&site).unwrap_or_default();
        let group = self.augmentations.entry(primary).or_default();
        for part in std::iter::once(site).chain(parts) {
            self.primary_interfaces.insert(part, primary);
            group.push(part);
        }
    }

    pub(in super::super) fn primary_interface(&self, site: Site) -> Site {
        self.primary_interfaces.get(&site).copied().unwrap_or(site)
    }

    pub(in super::super) fn fragments(&self, site: Site) -> impl Iterator<Item = Site> + '_ {
        let primary = self.primary_interface(site);
        self.augmentations
            .get(&primary)
            .into_iter()
            .flatten()
            .rev()
            .copied()
            .chain(std::iter::once(primary))
    }

    pub(in super::super) fn is_namespace(&self, site: Site) -> bool {
        let ast = self.ast(site);
        ast.kind(site.id) == K::Namespace || dotted_namespace(ast, site.id).is_some()
    }

    /// Whether other parts of the namespace that the member is in see it.
    pub(in super::super) fn is_visible(&self, member: Site) -> bool {
        let ast = self.ast(member);
        if !self.files[member.file].checked || dotted_namespace(ast, member.id).is_some() {
            return true;
        }
        let mut is_inside = true;
        for id in ast.ancestors(member.id) {
            match ast.kind(id) {
                K::ExportStatement if is_inside => return true,
                K::Ambient if !is_inside => return true,
                K::Block => is_inside = false,
                _ => {}
            }
        }
        false
    }

    /// The declaration that `name` has in a namespace or module around `site`.
    pub(super) fn namespace_declaration(
        &self,
        site: Site,
        owner: Id,
        name: &str,
        meaning: Meaning,
    ) -> Option<Site> {
        let ast = self.ast(site);
        let inner = dotted_parts(ast, owner).skip(1).collect::<Vec<_>>();
        inner
            .into_iter()
            .rev()
            .chain([owner])
            .find_map(|id| self.local_member(site.at(id), name, meaning))
    }
}

/// The names that a namespace or module declares. In `namespace A.B {}`, the declaration stands for
/// `A`, whose only member is the identifier `B`, which stands for the namespace with the body.
pub(in super::super) fn namespace_members<'t, 'a>(
    ast: &'t Ast<'a>,
    namespace: Id,
) -> impl Iterator<Item = (&'a str, Id)> + 't {
    let declaration = dotted_namespace(ast, namespace).unwrap_or(namespace);
    let part = (dotted_parts(ast, declaration))
        .skip_while(|&id| namespace != declaration && id != namespace)
        .nth(1);
    let body = part
        .is_none()
        .then(|| ast.field(declaration, F::Body))
        .flatten();
    let members = (body.into_iter())
        .flat_map(|body| ast.children(body))
        .flat_map(|id| declarations(ast, id));
    part.map(|id| (ast.text(id), id)).into_iter().chain(members)
}

/// What stands for the namespace whose body the declaration has.
pub(in super::super) fn body_owner(ast: &Ast, declaration: Id) -> Id {
    dotted_parts(ast, declaration).last().unwrap_or(declaration)
}

/// The first identifier of the name in the declaration of a namespace.
pub(super) fn first_part(ast: &Ast, namespace: Id) -> Option<Id> {
    dotted_parts(ast, namespace).next()
}

/// The identifiers of `A.B.C` in `namespace A.B.C {}`.
fn dotted_parts(ast: &Ast, namespace: Id) -> impl Iterator<Item = Id> {
    (ast.field(namespace, F::Name))
        .filter(|&name| ast.kind(name) == K::NestedId)
        .into_iter()
        .flat_map(|name| ast.subtree(name))
        .filter(|&id| ast.is(id, &[K::Ident, K::PropId]))
}

/// The declaration whose dotted name has `id` as a part.
fn dotted_namespace(ast: &Ast, id: Id) -> Option<Id> {
    if ast.kind(id) != K::PropId {
        return None;
    }
    // The inner parts of a longer name are written like the access to a member.
    (ast.near_ancestors(id))
        .find(|&id| !ast.is(id, &[K::NestedId, K::Member]))
        .filter(|&owner| ast.kind(owner) == K::Namespace)
}
