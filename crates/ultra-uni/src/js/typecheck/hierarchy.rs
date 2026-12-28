use super::{
    F, K, Project, Site, Type,
    diagnostics::{is_builtin, is_library_type},
};

impl<'a> Project<'a> {
    pub(super) fn visit_hierarchy(
        &self,
        site: Site,
        class_value: bool,
        visit: &mut dyn FnMut(Site, bool) -> bool,
    ) -> bool {
        let known = (self
            .inferences
            .hierarchies
            .borrow()
            .get(&(site, class_value)))
        .cloned();
        if let Some(owners) = known {
            return owners.iter().all(|&(owner, partial)| visit(owner, partial));
        }
        let mut pending = vec![(site, false)];
        let mut visited = Vec::new();
        let mut complete = true;
        while let Some((owner, partial)) = pending.pop() {
            if visited.contains(&(owner, partial)) {
                continue;
            }
            // The bases come after all parts of the declaration, whose members hide theirs.
            let mut parts = vec![owner];
            if !class_value {
                parts.extend(self.fragments(owner).filter(|&part| part != owner));
            }
            for &part in &parts {
                if visited.len() == 256 || !visit(part, partial) {
                    return false;
                }
                visited.push((part, partial));
                complete &= self.complete_owner(part);
            }
            for &part in parts.iter().rev() {
                complete &= self.add_bases(part, &mut pending, class_value, partial);
            }
        }
        // Otherwise a base may still be inferred.
        if complete {
            (self.inferences.hierarchies.borrow_mut()).insert((site, class_value), visited.into());
        }
        complete
    }

    fn complete_owner(&self, owner: Site) -> bool {
        if !self.files[owner.file].path.is_empty() {
            return true;
        }
        static COMPLETE: std::sync::LazyLock<Vec<&str>> =
            std::sync::LazyLock::new(|| include_str!("browser-complete.txt").lines().collect());
        self.field(owner, F::Name)
            .is_some_and(|name| COMPLETE.binary_search(&self.text(name)).is_ok())
    }

    /// Whether the interface adds to one of the standard library whose declaration is not here.
    pub(super) fn adds_to_library(&self, owner: Site) -> bool {
        if self.ast(owner).kind(owner.id) != K::Interface {
            return false;
        }
        let primary = self.primary_interface(owner);
        let browser = self.options.browser;
        let Some(name) = self.field(owner, F::Name).map(|name| self.text(name)) else {
            return false;
        };
        !self.files[primary.file].path.is_empty()
            && self.globals.types.get(name) == Some(&primary)
            && (is_library_type(name, browser) || is_builtin(name, browser))
    }

    fn add_bases(
        &self,
        site: Site,
        pending: &mut Vec<(Site, bool)>,
        class_value: bool,
        optional: bool,
    ) -> bool {
        let ast = self.ast(site);
        if !ast.is(
            site.id,
            &[K::Interface, K::ClassDecl, K::Class, K::AbstractClassDecl],
        ) {
            return true;
        }
        let mut complete = true;
        for clause in ast.children(site.id) {
            let instance = ast.kind(clause) == K::ClassHeritage && !class_value;
            let mut add = |id| {
                complete &= self.collect_bases(site.at(id), instance, optional, pending);
            };
            match ast.kind(clause) {
                K::ExtendsType => ast.children(clause).for_each(add),
                K::ClassHeritage => {
                    if let Some(value) = ast
                        .extends_clause(clause)
                        .and_then(|id| ast.field(id, F::Value))
                    {
                        add(value)
                    }
                }
                _ => {}
            }
        }
        complete
    }

    fn collect_bases(
        &self,
        site: Site,
        instance: bool,
        optional: bool,
        pending: &mut Vec<(Site, bool)>,
    ) -> bool {
        let inner = self.partial_base(site);
        let ty = self.infer(inner.unwrap_or(site));
        let base = if instance {
            let Some(base) = self.instance(ty, None) else {
                return false;
            };
            base
        } else {
            ty
        };
        let mut work = vec![&base];
        let mut complete = true;
        for _ in 0..256 {
            match work.pop() {
                None => return complete,
                Some(Type::Intersection(parts)) if work.len() + parts.len() <= 256 => {
                    work.extend(parts.iter())
                }
                Some(Type::Applied(owner, _) | Type::Shape(owner) | Type::Class(owner)) => {
                    pending.push((*owner, optional || inner.is_some()))
                }
                _ => complete = false,
            }
        }
        false
    }

    fn partial_base(&self, site: Site) -> Option<Site> {
        let ast = self.ast(site);
        if ast.kind(site.id) != K::GenericType || ast.text(ast.first(site.id)?) != "Partial" {
            return None;
        }
        let args = ast
            .children(site.id)
            .find(|&id| ast.kind(id) == K::TypeArgs)?;
        Some(site.at(ast.first(args)?))
    }
}
