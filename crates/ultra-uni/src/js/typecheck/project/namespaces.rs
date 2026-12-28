use super::{F, K, Project, Site, declarations};

impl<'a> Project<'a> {
    /// Joins the namespaces and module augmentations that extend each other, so that a lookup
    /// in one of them sees the members of all.
    pub(super) fn join_namespaces(&mut self) {
        let mut pending: Vec<(Site, Site)> = (self.primary_interfaces.iter())
            .filter(|(part, _)| self.ast(**part).is(part.id, &[K::Namespace, K::Module]))
            .map(|(&part, &primary)| (primary, part))
            .collect();
        let dotted = self.globals.namespaces.values().filter_map(|&namespace| {
            let target = self.qualified_namespace(namespace)?;
            Some((target, namespace))
        });
        pending.extend(dotted);
        let modules = self
            .module_augmentations
            .iter()
            .filter_map(|&(name, site)| {
                let target = self.module(site, name)?;
                Some((target, site))
            });
        pending.extend(modules);
        pending.sort_by_key(|(target, part)| (part.file, part.id, target.file, target.id));
        while let Some((target, part)) = pending.pop() {
            let interfaces = self.shared_members(target, part, &mut pending);
            self.join_interfaces(interfaces);
            self.extend_interface(self.primary_interface(target), part);
        }
    }

    /// The interfaces that `part` adds to those in `target`. Adds the shared namespaces to
    /// `namespaces`.
    fn shared_members(
        &self,
        target: Site,
        part: Site,
        namespaces: &mut Vec<(Site, Site)>,
    ) -> Vec<(Site, Site)> {
        let ast = self.ast(part);
        let Some(body) = ast.field(part.id, F::Body) else {
            return Vec::new();
        };
        let mut interfaces = Vec::new();
        for (name, id) in ast.children(body).flat_map(|id| declarations(ast, id)) {
            let member = part.at(id);
            let is_namespace = ast.kind(id) == K::Namespace;
            if !is_namespace && ast.kind(id) != K::Interface {
                continue;
            }
            let owner = if is_namespace || target.id != 0 {
                self.ambient_member(target, name, is_namespace)
            } else {
                self.export(target, name, true)
                    .and_then(|export| export.declaration())
            };
            let Some(owner) = owner
                .filter(|&owner| self.primary_interface(owner) != self.primary_interface(member))
            else {
                continue;
            };
            match self.ast(owner).kind(owner.id) {
                K::Namespace if is_namespace => namespaces.push((owner, member)),
                K::Interface | K::ClassDecl | K::AbstractClassDecl if !is_namespace => {
                    interfaces.push((owner, member));
                }
                _ => {}
            }
        }
        interfaces
    }

    fn qualified_namespace(&self, namespace: Site) -> Option<Site> {
        let ast = self.ast(namespace);
        let name = ast.field(namespace.id, F::Name)?;
        if ast.kind(name) != K::NestedId {
            return None;
        }
        let mut parts = ast
            .subtree(name)
            .filter(|&id| ast.is(id, &[K::Ident, K::PropId]));
        let mut target = *self.globals.namespaces.get(ast.text(parts.next()?))?;
        for part in parts {
            target = self.ambient_member(target, ast.text(part), true)?;
            if self.ast(target).kind(target.id) != K::Namespace {
                return None;
            }
        }
        Some(target)
    }
}
