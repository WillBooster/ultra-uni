use std::collections::HashSet;

use super::{F, Issue, K, Project, Site, diagnostics::issue};

impl Project<'_> {
    pub(super) fn check_dynamic_import(
        &self,
        site: Site,
        result: &mut Vec<Issue>,
    ) -> Option<Issue> {
        let ast = self.ast(site);
        if ast.text(ast.callee(site.id)?) != "import" {
            return None;
        }
        let source = ast.first(ast.field(site.id, F::Arguments)?)?;
        let specifier = ast.plain_string(source)?;
        let module = self.module(site, specifier)?;
        self.resolved_policy(site, source, specifier, module, result)
    }

    pub(super) fn resolved_policy(
        &self,
        site: Site,
        source: super::Id,
        specifier: &str,
        module: Site,
        result: &mut Vec<Issue>,
    ) -> Option<Issue> {
        let ast = self.ast(site);
        if !self.options.jsx
            && module.id == 0
            && crate::detect::detect(self.files[module.file].path) == Some("tsx")
        {
            result.push(issue(
                ast,
                source,
                6142,
                format!("Module '{specifier}' resolves to TSX but JSX support is disabled."),
            ));
        }
        if self.options.allow_importing_ts_extensions
            || !specifier.starts_with('.')
            || ast.kind(site.id) == K::ImportType
            || ast.token(site.id, "type").is_some()
        {
            return None;
        }
        if !super::project::language(specifier)?.1 {
            return None;
        }
        let (_, extension) = specifier.rsplit_once('.')?;
        Some(issue(
            ast,
            source,
            5097,
            format!(
                "An import path can only end with a '.{extension}' extension when 'allowImportingTsExtensions' is enabled."
            ),
        ))
    }

    pub(super) fn check_reexport(&self, site: Site) -> Option<Issue> {
        let ast = self.ast(site);
        if !self.options.isolated_modules || self.type_only_export(site) {
            return None;
        }
        let mut seen = HashSet::new();
        let mut decl = self.forwarded(site)?.declaration()?;
        let mut erased = false;
        while seen.insert(decl) {
            let owner = self.ast(decl);
            match owner.kind(decl.id) {
                K::ExportSpecifier => {
                    erased |= self.type_only_export(decl);
                    decl = self.forwarded(decl)?.declaration()?;
                }
                K::ImportClause | K::ImportSpecifier => {
                    let statement = owner
                        .ancestors(decl.id)
                        .find(|&id| owner.kind(id) == K::ImportStatement)?;
                    if owner.token(decl.id, "type").is_some()
                        || owner.token(statement, "type").is_some()
                    {
                        return None;
                    }
                    let (module, name) = self.imported(decl)?;
                    decl = self.exported(module, name)?.declaration()?;
                }
                K::Interface | K::TypeAlias => {
                    let message = "Use 'export type' to re-export a type with 'isolatedModules'.";
                    return Some(issue(ast, site.id, 1205, message.into()));
                }
                _ if erased => {
                    let message = "A type-only declaration requires a type-only re-export.";
                    return Some(issue(ast, site.id, 1448, message.into()));
                }
                _ => return None,
            }
        }
        None
    }

    fn type_only_export(&self, site: Site) -> bool {
        let ast = self.ast(site);
        ast.token(site.id, "type").is_some()
            || ast
                .ancestors(site.id)
                .nth(1)
                .is_some_and(|stmt| ast.token(stmt, "type").is_some())
    }
}
