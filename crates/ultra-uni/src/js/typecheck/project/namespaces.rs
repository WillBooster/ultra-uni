use super::{F, File, K, Project, Site, declarations};

impl Project<'_> {
    pub(super) fn namespace_fragments(&self, input: &File, parts: &mut Vec<(Site, Site)>) {
        let ast = &input.ast;
        for &namespace in input.names.namespaces.values() {
            let Some(target) = self.qualified_namespace(namespace) else {
                continue;
            };
            let Some(body) = ast.field(namespace.id, F::Body) else {
                continue;
            };
            for (name, member) in ast.children(body).flat_map(|id| declarations(ast, id)) {
                if ast.kind(member) == K::Interface
                    && let Some(owner) = self.ambient_member(target, name, false)
                    && self.ast(owner).is(
                        owner.id,
                        &[K::Interface, K::ClassDecl, K::AbstractClassDecl],
                    )
                {
                    parts.push((owner, namespace.at(member)));
                }
            }
        }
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
