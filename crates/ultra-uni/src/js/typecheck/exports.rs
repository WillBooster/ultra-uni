use super::{Exports, F, File, HashSet, K, Meaning, Project, Site, Type, project::declarations};

pub(super) struct Assignment {
    value: Site,
    namespace: Option<Site>,
}

pub(super) enum Export<'a> {
    Declaration(Site),
    Member(Type<'a>),
}

impl<'a> Export<'a> {
    pub(super) fn declaration(self) -> Option<Site> {
        match self {
            Self::Declaration(site) => Some(site),
            Self::Member(_) => None,
        }
    }

    pub(super) fn infer(self, project: &Project<'a>) -> Type<'a> {
        match self {
            Self::Declaration(site) => project.infer(site),
            Self::Member(value) => value,
        }
    }

    /// The type that the exported name stands for in a type position. Specifiers forward all that
    /// has the name, for example an interface together with a namespace.
    pub(super) fn infer_type(self, project: &Project<'a>) -> Type<'a> {
        match self {
            Self::Declaration(site) => {
                project.named_type(project.origin(site, Meaning::Type).unwrap_or(site))
            }
            Self::Member(value) => value.instance_shape(),
        }
    }
}

impl<'a> Project<'a> {
    pub(super) fn index_module_exports(&mut self, file: usize, input: &File<'a>) {
        let ast = &input.ast;
        for (statement, node) in ast.nodes.iter().enumerate() {
            if node.kind != K::ExportStatement {
                continue;
            }
            let (Some(body), Some(id)) = (ast.parent(statement), ast.first(statement)) else {
                continue;
            };
            let owner = if body == 0 {
                0
            } else if ast.parent_kind(body) == K::Module {
                ast.parent(body).unwrap()
            } else {
                continue;
            };
            let module = Site { file, id: owner };
            if ast.token(statement, "*").is_some()
                && let Some(source) = ast.field(statement, F::Source)
                && let Some(specifier) = ast.plain_string(source)
            {
                self.stars.entry(module).or_default().push(specifier);
            }
            if ast.token(statement, "=").is_some() {
                self.assignments
                    .insert(module, assignment(input, body, Site { file, id }));
            }
        }
    }

    pub(super) fn exported(&self, module: Site, name: &str) -> Option<Export<'a>> {
        self.export(module, name, false)
    }

    pub(super) fn export(&self, module: Site, name: &str, type_name: bool) -> Option<Export<'a>> {
        let meaning = if type_name {
            Meaning::Type
        } else {
            Meaning::Value
        };
        self.resolve_export(module, name, meaning, |value| {
            self.property(&self.infer(value), name)
        })
    }

    // code-gauge-allow functionCognitiveComplexity -- one search over all that a module exports
    // code-gauge-allow functionNcss -- one search over all that a module exports
    pub(super) fn resolve_export(
        &self,
        module: Site,
        name: &str,
        meaning: Meaning,
        mut project: impl FnMut(Site) -> Option<Type<'a>>,
    ) -> Option<Export<'a>> {
        // If it is unknown what the module exports, only an augmentation of that can be found.
        let found = |declaration, is_known| {
            if is_known {
                Export::Declaration(declaration)
            } else {
                Export::Member(Type::Opaque)
            }
        };
        let mut pending = vec![module];
        let mut visited = HashSet::new();
        let mut values = Vec::new();
        let mut files = Vec::new();
        let mut is_known = true;
        while let Some(item) = pending.pop() {
            if !visited.insert(item) {
                continue;
            }
            let assignment = (self.fragments(item)).find_map(|part| self.assignments.get(&part));
            if let Some(assignment) = assignment {
                let assigned = self.assigned_value(assignment.value);
                let target = self.path_target(assigned, Meaning::Value);
                let value = target.unwrap_or(assigned);
                if name == "default" {
                    return Some(Export::Declaration(value));
                }
                let namespace = (assignment.namespace)
                    .or_else(|| self.path_target(assigned, Meaning::Namespace));
                is_known &= target.or(namespace).is_some();
                pending.extend(namespace.filter(|&found| self.is_namespace(found)));
                match self.ast(value).kind(value.id) {
                    K::Namespace | K::Module | K::NamespaceImport | K::ImportRequire => {
                        pending.extend(self.module_binding(value))
                    }
                    _ if meaning == Meaning::Value => values.push(value),
                    _ => {}
                }
            }
            if item.id == 0 {
                files.push(item);
            }
            if let Some(declaration) = self.direct_export(item, name, meaning, &mut pending) {
                return Some(found(declaration, is_known));
            }
        }
        let member = (values.into_iter()).find_map(|value| project(value).map(Export::Member));
        // An augmentation can only add to what the module exports by itself.
        member.or_else(|| {
            files.into_iter().find_map(|file| {
                self.ambient_member(file, name, meaning)
                    .map(|declaration| found(declaration, is_known))
            })
        })
    }

    fn assigned_value(&self, value: Site) -> Site {
        if self.ast(value).kind(value.id) == K::Ident {
            self.declaration(value).unwrap_or(value)
        } else {
            value
        }
    }

    /// The declaration behind `A.B` or an import. Any other site stands for itself.
    fn path_target(&self, site: Site, meaning: Meaning) -> Option<Site> {
        let ast = self.ast(site);
        match ast.kind(site.id) {
            K::ImportAlias => self.path(site.at(ast.children(site.id).last()?), meaning),
            K::Member => self.path(site, meaning),
            K::ImportSpecifier | K::ImportClause => {
                self.resolve_once(site, meaning, || self.origin(site, meaning))
            }
            K::Ident => None,
            _ => Some(site),
        }
    }

    fn path(&self, site: Site, meaning: Meaning) -> Option<Site> {
        self.resolve_once(site, meaning, || self.resolve_path(site, meaning))
    }

    /// Aliases and imports can lead back to themselves, and then stand for nothing.
    fn resolve_once(
        &self,
        site: Site,
        meaning: Meaning,
        resolve: impl FnOnce() -> Option<Site>,
    ) -> Option<Site> {
        let key = (site, meaning);
        if let Some(&target) = self.inferences.path_targets.borrow().get(&key) {
            return target;
        }
        if self.path_depth.get() >= 32 {
            return None;
        }
        self.inferences.path_targets.borrow_mut().insert(key, None);
        self.path_depth.set(self.path_depth.get() + 1);
        let target = resolve();
        self.path_depth.set(self.path_depth.get() - 1);
        self.inferences
            .path_targets
            .borrow_mut()
            .insert(key, target);
        target
    }

    fn resolve_path(&self, site: Site, meaning: Meaning) -> Option<Site> {
        let ast = self.ast(site);
        let declaration = if ast.kind(site.id) == K::Ident {
            let name = ast.text(site.id);
            (self.enclosing_declaration(site, name, meaning))
                .or_else(|| self.files[site.file].names.lookup(name, meaning))
                .or_else(|| self.globals.lookup(name, meaning))?
        } else {
            let mut parts = ast.children(site.id);
            let owner = self.path(site.at(parts.next()?), Meaning::Namespace)?;
            let name = ast.text(parts.last()?);
            (self.resolve_export(self.module_binding(owner)?, name, meaning, |_| None)?)
                .declaration()?
        };
        self.origin(declaration, meaning)
    }

    fn direct_export(
        &self,
        module: Site,
        name: &str,
        meaning: Meaning,
        pending: &mut Vec<Site>,
    ) -> Option<Site> {
        let direct = if module.id == 0 {
            self.files[module.file].exports.lookup(name, meaning)
        } else {
            self.ambient_member(module, name, meaning)
        };
        if direct.is_none() && name != "default" {
            for part in self.fragments(module) {
                if let Some(stars) = self.stars.get(&part) {
                    pending.extend(
                        stars
                            .iter()
                            .rev()
                            .filter_map(|spec| self.module(part, spec)),
                    );
                }
            }
        }
        direct
    }

    /// What a type name, or an imported namespace before one, stands for.
    pub(super) fn type_reference(&self, site: Site, decl: Site) -> Option<Type<'a>> {
        let ast = self.ast(site);
        if ast.parent_kind(site.id) == K::NestedTypeId
            && let Some(namespace) = (self.origin(decl, Meaning::Namespace))
                .filter(|&origin| origin != decl && self.is_namespace(origin))
        {
            return Some(Type::Module(namespace));
        }
        if ast.kind(site.id) != K::TypeId {
            return None;
        }
        if !(self.ast(decl)).is(decl.id, &[K::ImportSpecifier, K::ImportClause]) {
            return Some(self.named_type(decl));
        }
        let (module, name) = self.imported(decl)?;
        let target = self.export(module, name, true);
        Some(target.map_or(Type::Opaque, |target| target.infer_type(self)))
    }

    /// What the name of a declaration stands for in a type position. The name of a class is the type
    /// of its instances, but an alias of `typeof` a class is the type of the class.
    pub(super) fn named_type(&self, declaration: Site) -> Type<'a> {
        let ty = self.infer(declaration);
        if self.ast(declaration).kind(declaration.id) == K::TypeAlias {
            ty
        } else {
            ty.instance_shape()
        }
    }

    /// The declaration behind the import and export specifiers that lead to it.
    pub(super) fn origin(&self, mut site: Site, meaning: Meaning) -> Option<Site> {
        for _ in 0..16 {
            let ast = self.ast(site);
            let (module, name) = match ast.kind(site.id) {
                K::ImportSpecifier | K::ImportClause => self.imported(site)?,
                K::ExportSpecifier => {
                    let name = ast.text(ast.field(site.id, F::Name)?);
                    let statement = ast.ancestors(site.id).nth(1)?;
                    let Some(source) = ast.field(statement, F::Source) else {
                        site = self.exported_name(site, name, meaning)?;
                        continue;
                    };
                    (self.module(site, ast.plain_string(source)?)?, name)
                }
                // `export default Name;`
                K::Ident if ast.parent_kind(site.id) == K::ExportStatement => {
                    site = self.exported_name(site, ast.text(site.id), meaning)?;
                    continue;
                }
                K::ImportAlias => return self.path_target(site, meaning),
                _ => return Some(site),
            };
            site = (self.resolve_export(module, name, meaning, |_| None))?.declaration()?;
        }
        None
    }

    /// What a name in an export clause or behind `export default` stands for.
    fn exported_name(&self, site: Site, name: &str, meaning: Meaning) -> Option<Site> {
        // Export clauses declare nothing where they stand.
        (self.enclosing_declaration(site, name, meaning))
            .filter(|found| self.ast(*found).kind(found.id) != K::ExportSpecifier)
            .or_else(|| self.files[site.file].names.lookup(name, meaning))
    }

    pub(super) fn forwarded(&self, site: Site) -> Option<Export<'a>> {
        let ast = self.ast(site);
        let key = ast.field(site.id, F::Name)?;
        let statement = ast.ancestors(site.id).nth(1)?;
        if let Some(specifier) = ast.field(statement, F::Source) {
            let module = self.module(site, ast.plain_string(specifier)?)?;
            self.exported(module, ast.text(key))
        } else {
            self.declaration(site.at(key)).map(Export::Declaration)
        }
    }

    pub(super) fn module_binding(&self, site: Site) -> Option<Site> {
        let ast = self.ast(site);
        let statement = match ast.kind(site.id) {
            K::Namespace | K::Module => return Some(site),
            K::PropId if self.is_namespace(site) => return Some(site),
            K::ImportType | K::ImportRequire => site.id,
            K::NamespaceExport => ast.parent(site.id)?,
            K::NamespaceImport | K::ImportSpecifier | K::ImportClause => ast
                .ancestors(site.id)
                .find(|&id| ast.kind(id) == K::ImportStatement)?,
            _ => return None,
        };
        let source = ast.field(statement, F::Source)?;
        self.module(site, ast.plain_string(source)?)
    }

    pub(super) fn imported(&self, site: Site) -> Option<(Site, &'a str)> {
        let ast = self.ast(site);
        let module = self.module_binding(site)?;
        let name = match ast.kind(site.id) {
            K::ImportSpecifier => ast.text(ast.field(site.id, F::Name)?),
            K::NamespaceImport => "*",
            _ => "default",
        };
        Some((module, name))
    }
}

fn assignment(input: &File, body: usize, expression: Site) -> Assignment {
    if input.ast.kind(expression.id) != K::Ident {
        return Assignment {
            value: expression,
            namespace: None,
        };
    }
    let local;
    let names = if body == 0 {
        &input.names
    } else {
        local = ambient_names(input, expression.file, body);
        &local
    };
    let name = input.ast.text(expression.id);
    Assignment {
        value: names.values.get(name).copied().unwrap_or(expression),
        namespace: names.namespaces.get(name).copied(),
    }
}

fn ambient_names<'a>(input: &File<'a>, file: usize, body: usize) -> Exports<'a> {
    let ast = &input.ast;
    let mut names = Exports::default();
    for (name, id) in ast.children(body).flat_map(|item| declarations(ast, item)) {
        names.add(name, Site { file, id }, ast.kind(id));
    }
    names
}
