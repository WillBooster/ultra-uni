mod namespaces;

use std::sync::LazyLock;

use super::*;

#[derive(Clone)]
struct Parsed<'a> {
    ast: Arc<Ast<'a>>,
    scopes: Option<Arc<Scopes<'a>>>,
    missing_expressions: Vec<Range<usize>>,
    nested_bindings: bool,
    lintable: bool,
}

pub(super) struct Source<'a> {
    key: String,
    path: &'a str,
    parsed: Parsed<'a>,
    esm: bool,
}

static COLLECTIONS: LazyLock<Result<Parsed<'static>, String>> =
    LazyLock::new(|| library(include_str!("collections.d.ts")));
static BROWSER: LazyLock<Result<Parsed<'static>, String>> =
    LazyLock::new(|| library(include_str!("browser.d.ts")));

impl<'a> Project<'a> {
    pub(super) fn load(
        files: &'a BTreeMap<String, String>,
        options: Options,
    ) -> Result<Self, String> {
        Self::from_sources(&Source::read(files, None)?, options)
    }

    pub(super) fn from_sources(sources: &[Source<'a>], options: Options) -> Result<Self, String> {
        let mut project = Self {
            paths: HashMap::with_capacity(sources.len()),
            files: Vec::with_capacity(sources.len() + 2),
            globals: Exports::default(),
            augmentations: HashMap::new(),
            primary_interfaces: HashMap::new(),
            assignments: HashMap::new(),
            ambient: BTreeMap::new(),
            options,
            members: members::Index::default(),
            depth: Cell::new(0),
            height: Cell::new(0),
            short_circuits: RefCell::default(),
            call_signatures: RefCell::default(),
        };
        project.add_file("", COLLECTIONS.clone()?, false);
        if options.browser {
            project.add_file("", BROWSER.clone()?, false);
        }
        for source in sources {
            let esm = options.module_resolution == ModuleResolution::NodeNext && source.esm;
            project
                .paths
                .insert(source.key.clone(), project.files.len());
            project.add_file(source.path, source.parsed.clone(), esm);
        }
        project.join_module_fragments();
        Ok(project)
    }

    fn join_module_fragments(&mut self) {
        let mut pairs = Vec::new();
        for (file, input) in self.files.iter().enumerate() {
            let ast = &input.ast;
            if !input.module {
                self.namespace_fragments(input, &mut pairs);
            }
            for (name, &interface) in &input.exports.types {
                if ast.kind(interface.id) == K::Interface
                    && let Some(&class) = input.exports.values.get(name)
                    && ast.is(class.id, &[K::ClassDecl, K::AbstractClassDecl])
                {
                    pairs.push((class, interface));
                }
            }
            for statement in ast.children(0) {
                if ast.kind(statement) == K::Ambient
                    && let Some(id) = ast.first(statement)
                    && ast.kind(id) == K::Module
                {
                    self.collect_module_fragments(Site { file, id }, &mut pairs);
                }
            }
        }
        for (owner, fragment) in pairs {
            self.extend_interface(
                self.primary_interface(owner),
                self.primary_interface(fragment),
            );
        }
    }

    fn collect_module_fragments(&self, site: Site, pairs: &mut Vec<(Site, Site)>) {
        let ast = self.ast(site);
        let Some(name) = ast
            .field(site.id, F::Name)
            .and_then(|key| ast.plain_string(key))
        else {
            return;
        };
        if !relative(name) {
            return;
        }
        let Some(target) = self.module(site, name).filter(|item| item.id == 0) else {
            return;
        };
        let Some(body) = ast.field(site.id, F::Body) else {
            return;
        };
        let exports = &self.files[target.file].exports;
        for (name, id) in ast.children(body).flat_map(|id| declarations(ast, id)) {
            if ast.kind(id) == K::Interface
                && let Some(owner) = exports.lookup(name, true)
                && self.ast(owner).is(
                    owner.id,
                    &[K::ClassDecl, K::AbstractClassDecl, K::Interface],
                )
            {
                pairs.push((owner, site.at(id)))
            }
        }
    }

    fn add_file(&mut self, path: &'a str, parsed: Parsed<'a>, esm: bool) {
        let Parsed {
            ast,
            scopes,
            missing_expressions,
            nested_bindings,
            lintable,
        } = parsed;
        let file = self.files.len();
        let checked = scopes.is_some();
        let exit_tests = if checked {
            super::flow::exit_tests(&ast)
        } else {
            HashMap::new()
        };
        let mut input = File {
            path,
            types: RefCell::default(),
            exit_tests,
            ast,
            missing_expressions,
            scopes,
            checked,
            lintable,
            esm,
            module: false,
            exports: Exports::default(),
            names: Exports::default(),
        };
        self.index(file, &mut input);
        if nested_bindings {
            self.namespace_interfaces(file, &input.ast);
            self.index_assignments(file, &input);
        }
        self.files.push(input);
    }

    fn index(&mut self, file: usize, input: &mut File<'a>) {
        for statement in input.ast.children(0) {
            self.augment_globals(file, &input.ast, statement);
            let export = input.ast.kind(statement) == K::ExportStatement;
            input.module |= export || input.ast.kind(statement) == K::ImportStatement;
            if let Some(specifier) = star_export(&input.ast, statement) {
                input.exports.stars.push(specifier);
            }
            for (name, id) in declarations(&input.ast, statement) {
                let site = Site { file, id };
                let kind = input.ast.kind(id);
                let primary = self.index_binding(&mut input.names, name, site, kind);
                if export {
                    input.exports.add(name, primary, kind);
                }
            }
        }
        self.index_script(input);
    }

    fn index_binding(
        &mut self,
        names: &mut Exports<'a>,
        name: &'a str,
        site: Site,
        kind: K,
    ) -> Site {
        if matches!(kind, K::ExportSpecifier | K::NamespaceExport) {
            site
        } else if kind == K::Module {
            if !relative(name) {
                self.ambient.insert(name, site);
            }
            site
        } else {
            let primary = names.add(name, site, kind);
            self.extend_interface(primary, site);
            primary
        }
    }

    fn namespace_interfaces(&mut self, file: usize, ast: &Ast<'a>) {
        let mut interfaces = HashMap::new();
        for (id, node) in ast.nodes.iter().enumerate() {
            if node.kind == K::Interface
                && let Some(name) = ast.field(id, F::Name)
                && let Some(block) = ast
                    .ancestors(id)
                    .find(|&parent| !ast.is(parent, &[K::ExportStatement, K::Ambient]))
                && ast.kind(block) == K::Block
                && matches!(ast.parent_kind(block), K::Namespace | K::Module)
            {
                let site = Site { file, id };
                let primary = *interfaces.entry((block, ast.text(name))).or_insert(site);
                self.extend_interface(primary, site);
            }
        }
    }

    fn index_script(&mut self, input: &File<'a>) {
        if !input.module {
            for (&name, &site) in input.names.types.iter().chain(input.names.values.iter()) {
                self.add_global(name, site, input.ast.kind(site.id));
            }
        }
    }

    fn augment_globals(&mut self, file: usize, ast: &Ast<'a>, statement: Id) {
        if ast.kind(statement) != K::Ambient || ast.token(statement, "global").is_none() {
            return;
        }
        let Some(body) = ast.first(statement) else {
            return;
        };
        for item in ast.children(body) {
            for (name, id) in declarations(ast, item) {
                self.add_global(name, Site { file, id }, ast.kind(id));
            }
        }
    }

    fn add_global(&mut self, name: &'a str, site: Site, kind: K) {
        let primary = self.globals.add(name, site, kind);
        self.extend_interface(primary, site);
    }

    fn extend_interface(&mut self, primary: Site, site: Site) {
        if primary == site {
            return;
        }
        let parts = self.augmentations.remove(&site).unwrap_or_default();
        let group = self.augmentations.entry(primary).or_default();
        for part in std::iter::once(site).chain(parts) {
            self.primary_interfaces.insert(part, primary);
            group.push(part);
        }
    }

    pub(super) fn primary_interface(&self, site: Site) -> Site {
        self.primary_interfaces.get(&site).copied().unwrap_or(site)
    }

    pub(super) fn fragments(&self, site: Site) -> impl Iterator<Item = Site> + '_ {
        let primary = self.primary_interface(site);
        self.augmentations
            .get(&primary)
            .into_iter()
            .flatten()
            .rev()
            .copied()
            .chain(std::iter::once(primary))
    }

    pub(super) fn declaration(&self, site: Site) -> Option<Site> {
        let file = &self.files[site.file];
        if let Some(scopes) = &file.scopes
            && let Some(symbol) = scopes.resolve(site.id)
        {
            let decls = &scopes.symbols[symbol].decls;
            let kind = |id| file.ast.kind(id);
            let type_name = kind(site.id) == K::TypeId;
            let namespace = file.ast.is(
                file.ast.parent(site.id).unwrap_or(site.id),
                &[K::NestedTypeId, K::NestedId],
            );
            return decls
                .iter()
                .min_by_key(|decl| match kind(decl.node) {
                    K::Namespace if namespace => 0,
                    K::ClassDecl | K::AbstractClassDecl | K::Enum => 1,
                    K::Namespace => 3,
                    K::Interface | K::TypeAlias if !type_name => 4,
                    _ => 2,
                })
                .map(|decl| site.at(decl.node));
        }
        let name = self.text(site);
        if file.scopes.is_none()
            && let Some(target) = self.enclosing_declaration(site, name)
        {
            return Some(target);
        }
        let type_name = file.ast.kind(site.id) == K::TypeId;
        let namespace = matches!(file.ast.parent_kind(site.id), K::NestedTypeId | K::NestedId);
        file.names
            .reference(name, type_name, namespace)
            .or_else(|| self.globals.reference(name, type_name, namespace))
    }

    fn enclosing_declaration(&self, site: Site, name: &str) -> Option<Site> {
        let ast = self.ast(site);
        for owner in ast.near_ancestors(site.id) {
            if ast.is(owner, &[K::Namespace, K::Module])
                && let Some(member) = self.ambient_member(
                    site.at(owner),
                    name,
                    matches!(ast.parent_kind(site.id), K::NestedTypeId | K::NestedId),
                )
            {
                return Some(member);
            }
            if matches!(
                ast.kind(owner),
                K::Program | K::Block | K::InterfaceBody | K::ClassBody | K::ObjectType
            ) {
                continue;
            }
            if let Some(args) = ast
                .children(owner)
                .find(|&id| ast.kind(id) == K::TypeParams)
                && let Some(matching) = ast.children(args).find(|&id| {
                    ast.field(id, F::Name)
                        .is_some_and(|key| ast.text(key) == name)
                })
            {
                return Some(site.at(matching));
            }
        }
        None
    }

    pub(super) fn module(&self, site: Site, specifier: &str) -> Option<Site> {
        self.module_candidate(site, specifier)
            .map(|(module, _)| module)
    }

    pub(super) fn module_candidate(
        &self,
        site: Site,
        specifier: &str,
    ) -> Option<(Site, &'static str)> {
        if let Some(module) = self.ambient.get(specifier) {
            return Some((*module, ""));
        }
        for (&pattern, &module) in &self.ambient {
            if let Some((prefix, suffix)) = pattern.split_once('*')
                && specifier.starts_with(prefix)
                && specifier.ends_with(suffix)
            {
                return Some((module, ""));
            }
        }
        let directory_only = matches!(specifier.rsplit('/').next(), Some("" | "." | ".."));
        if !relative(specifier) {
            return self.package_candidate(specifier, directory_only);
        }
        let from = normalize(self.files[site.file].path).ok()?;
        let dir = directory(&from);
        let joined = if dir.is_empty() {
            specifier.to_owned()
        } else {
            format!("{dir}/{specifier}")
        };
        self.file_candidate(&normalize_path(&joined).ok()?, directory_only, false)
    }

    fn package_candidate(
        &self,
        specifier: &str,
        directory_only: bool,
    ) -> Option<(Site, &'static str)> {
        let direct = normalize_path(&format!("node_modules/{specifier}")).ok()?;
        if let Some(found) = self.file_candidate(&direct, directory_only, true) {
            return Some(found);
        }
        let package = if let Some((scope, path)) = specifier
            .strip_prefix('@')
            .and_then(|name| name.split_once('/'))
        {
            format!("{scope}__{path}")
        } else {
            specifier.to_owned()
        };
        let declarations = normalize_path(&format!("node_modules/@types/{package}")).ok()?;
        self.file_candidate(&declarations, directory_only, true)
            .or_else(|| self.file_candidate(&direct, directory_only, false))
    }

    fn file_candidate(
        &self,
        path: &str,
        directory_only: bool,
        typed: bool,
    ) -> Option<(Site, &'static str)> {
        let stem = [".js", ".jsx", ".mjs", ".cjs"]
            .iter()
            .find_map(|suffix| path.strip_suffix(suffix))
            .unwrap_or(path);
        for &suffix in candidate_extensions(path) {
            let index = suffix.starts_with('/');
            if (directory_only && !index) || (typed && javascript_path(suffix)) {
                continue;
            }
            let candidate = if index && path.is_empty() {
                suffix[1..].to_owned()
            } else if index {
                format!("{path}{suffix}")
            } else {
                format!("{stem}{suffix}")
            };
            if let Some(&file) = self.paths.get(&candidate) {
                return Some((Site { file, id: 0 }, suffix));
            }
        }
        if typed && javascript_path(path) {
            return None;
        }
        let file = *self.paths.get(path)?;
        Some((Site { file, id: 0 }, ""))
    }

    pub(super) fn merged_value(&self, site: Site, name: &str) -> Option<Site> {
        let names = &self.files[site.file].names;
        let owner = self.text(self.field(site, F::Name)?);
        if names.values.get(owner) != Some(&site) {
            let ast = self.ast(site);
            let block = ast
                .near_ancestors(site.id)
                .find(|&id| ast.kind(id) == K::Block)?;
            if !ast.is(ast.parent(block)?, &[K::Namespace, K::Module]) {
                return None;
            }
            return ast
                .children(block)
                .flat_map(|id| declarations(ast, id))
                .filter(|&(key, id)| key == owner && ast.kind(id) == K::Namespace)
                .find_map(|(_, id)| self.ambient_member(site.at(id), name, false));
        }
        let module = *names.namespaces.get(owner)?;
        let ast = self.ast(module);
        let body = ast.field(module.id, F::Body)?;
        ast.children(body)
            .filter(|&id| ast.kind(id) == K::ExportStatement)
            .flat_map(|id| declarations(ast, id))
            .find_map(|(candidate, id)| {
                (candidate == name && !ast.is(id, &[K::Interface, K::TypeAlias]))
                    .then_some(module.at(id))
            })
    }
}

impl<'a> Exports<'a> {
    fn reference(&self, name: &str, type_name: bool, namespace: bool) -> Option<Site> {
        if namespace && let Some(owner) = self.namespaces.get(name) {
            return Some(*owner);
        }
        if type_name {
            return self.lookup(name, true);
        }
        self.values.get(name).copied()
    }

    pub(super) fn lookup(&self, name: &str, type_name: bool) -> Option<Site> {
        let (preferred, fallback) = if type_name {
            (&self.types, &self.values)
        } else {
            (&self.values, &self.types)
        };
        preferred.get(name).or_else(|| fallback.get(name)).copied()
    }

    pub(super) fn add(&mut self, name: &'a str, site: Site, kind: K) -> Site {
        match kind {
            K::Namespace => {
                let prior = self.namespaces.insert(name, site);
                let value = self.values.entry(name).or_insert(site);
                if Some(*value) == prior {
                    *value = site;
                }
            }
            K::Interface => return *self.types.entry(name).or_insert(site),
            K::TypeAlias => {
                self.types.insert(name, site);
            }
            _ => {
                self.values.insert(name, site);
            }
        }
        site
    }
}

pub(super) fn normalize(path: &str) -> Result<String, String> {
    let key = normalize_path(path)?;
    if key.is_empty() {
        return Err(format!("Expected a file path: {path}"));
    }
    Ok(key)
}

fn normalize_path(path: &str) -> Result<String, String> {
    if path.starts_with(['/', '\\']) {
        return Err(format!("Expected a project-relative path: {path}"));
    }
    let mut parts = Vec::new();
    for part in path.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => {
                parts
                    .pop()
                    .ok_or_else(|| format!("Path escapes the project: {path}"))?;
            }
            _ if parts.is_empty()
                && matches!(part.as_bytes(), [drive, b':', ..] if drive.is_ascii_alphabetic()) =>
            {
                return Err(format!("Expected a project-relative path: {path}"));
            }
            _ => parts.push(part),
        }
    }
    Ok(parts.join("/"))
}

fn candidate_extensions(path: &str) -> &'static [&'static str] {
    match path.rsplit_once('.').map(|(_, ext)| ext) {
        Some("mjs") => &[".mts", ".d.mts", ".mjs"],
        Some("cjs") => &[".cts", ".d.cts", ".cjs"],
        _ => &[
            ".ts",
            ".tsx",
            ".d.ts",
            ".js",
            ".jsx",
            "/index.ts",
            "/index.tsx",
            "/index.d.ts",
            "/index.js",
        ],
    }
}

fn javascript_path(path: &str) -> bool {
    matches!(path.rsplit('.').next(), Some("js" | "jsx" | "mjs" | "cjs"))
}

fn relative(specifier: &str) -> bool {
    matches!(specifier, "." | "..") || specifier.starts_with("./") || specifier.starts_with("../")
}

fn directory(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(dir, _)| dir)
}

fn is_esm(path: &str, packages: &HashMap<String, bool>) -> bool {
    match path
        .rsplit_once('.')
        .map(|(_, ext)| ext.to_ascii_lowercase())
        .as_deref()
    {
        Some("mts" | "mjs") => true,
        Some("cts" | "cjs") => false,
        _ => nearest_setting(path, packages),
    }
}

fn nearest_setting(path: &str, settings: &HashMap<String, bool>) -> bool {
    let mut dir = directory(path);
    loop {
        if let Some(&value) = settings.get(dir) {
            return value;
        }
        if dir.is_empty() {
            return false;
        }
        dir = directory(dir);
    }
}

impl<'a> Source<'a> {
    pub(super) fn read(
        files: &'a BTreeMap<String, String>,
        mut lint: Option<project_lint::SingleFile<'_>>,
    ) -> Result<Vec<Self>, String> {
        let mut paths = HashSet::with_capacity(files.len());
        let mut sources = Vec::with_capacity(files.len());
        let mut packages = HashMap::new();
        for (path, source) in files {
            let key = normalize(path)?;
            if key.rsplit('/').next() == Some("package.json") {
                let module = serde_json::from_str::<serde_json::Value>(source)
                    .is_ok_and(|json| json["type"] == "module");
                packages.insert(directory(&key).to_owned(), module);
            }
            if !paths.insert(key.clone()) {
                return Err(format!("More than one file resolves to {key}"));
            }
            if let Some((language, checked)) = language(path) {
                sources.push((key, path, source, language, checked));
            }
        }
        drop(paths);
        sources
            .into_iter()
            .map(|(key, path, source, language, checked)| {
                Ok(Self {
                    esm: is_esm(&key, &packages),
                    key,
                    path,
                    parsed: parse_input(path, source, language, checked, lint.as_mut())?,
                })
            })
            .collect()
    }
}

fn library(source: &'static str) -> Result<Parsed<'static>, String> {
    parse_input("", source, "typescript", false, None)
}

fn parse_input<'a>(
    path: &str,
    source: &'a str,
    language: &str,
    checked: bool,
    lint: Option<&mut project_lint::SingleFile<'_>>,
) -> Result<Parsed<'a>, String> {
    let (_, tree) = parse::parse(language, source)?;
    let tree = tree.ok_or_else(|| format!("Missing grammar for {language}"))?;
    let valid = !tree.root_node().has_error();
    let missing_expressions = if checked || language == "javascript" {
        super::syntax::missing_expressions(tree.root_node(), source)
    } else {
        Vec::new()
    };
    let (ast, scopes) = if let Some(lint) = lint {
        let fallback = (!valid).then(|| tree.clone());
        let (findings, bindings) = crate::lint::project_file(language, source, tree, lint.options);
        lint.results.insert(path.to_owned(), findings);
        match bindings {
            Some(bindings) => (bindings.ast, Some(bindings.scopes)),
            None => (Ast::new(source, fallback.unwrap().root_node(), None), None),
        }
    } else {
        (Ast::new(source, tree.root_node(), None), None)
    };
    let nested_bindings = ast
        .nodes
        .iter()
        .any(|node| matches!(node.kind, K::Namespace | K::Module | K::ExportStatement));
    Ok(Parsed {
        scopes: checked.then(|| Arc::new(scopes.unwrap_or_else(|| Scopes::new(&ast)))),
        ast: Arc::new(ast),
        nested_bindings,
        lintable: language != "javascript" && valid,
        missing_expressions,
    })
}

pub(super) fn language(path: &str) -> Option<(&'static str, bool)> {
    match crate::detect::detect(path)? {
        "typescript" => {
            let (stem, _) = path.rsplit_once('.')?;
            let declaration = stem.ends_with(".d") || stem.ends_with(".D");
            Some(("typescript", !declaration))
        }
        "tsx" => Some(("tsx", true)),
        "javascript" => Some(("javascript", false)),
        _ => None,
    }
}

fn star_export<'a>(ast: &Ast<'a>, statement: Id) -> Option<&'a str> {
    if ast.kind(statement) != K::ExportStatement || ast.token(statement, "*").is_none() {
        return None;
    }
    ast.plain_string(ast.field(statement, F::Source)?)
}

pub(super) fn declarations<'a>(ast: &Ast<'a>, mut id: Id) -> Vec<(&'a str, Id)> {
    while ast.is(
        id,
        &[K::Ambient, K::ExportStatement, K::ExpressionStatement],
    ) {
        if ast.kind(id) == K::ExportStatement {
            if ast.token(id, "=").is_some() {
                return Vec::new();
            }
            if ast.token(id, "default").is_some() {
                return ast
                    .first(id)
                    .map(|item| vec![("default", item)])
                    .unwrap_or_default();
            }
        }
        let Some(next) = ast.first(id) else {
            return Vec::new();
        };
        id = next;
    }
    let name = |id| {
        let field = ast.field(id, F::Name)?;
        let text = ast.plain_string(field).unwrap_or_else(|| ast.text(field));
        Some((text, id))
    };
    match ast.kind(id) {
        K::ImportStatement => imports(ast, id),
        K::LexicalDecl | K::VarDecl => ast.children(id).filter_map(name).collect(),
        K::NamespaceExport => ast
            .first(id)
            .map(|item| vec![(ast.text(item), id)])
            .unwrap_or_default(),
        K::ExportClause => ast
            .children(id)
            .filter_map(|item| {
                let key = ast
                    .field(item, F::Alias)
                    .or_else(|| ast.field(item, F::Name))?;
                Some((ast.text(key), item))
            })
            .collect(),
        K::ClassDecl
        | K::AbstractClassDecl
        | K::GeneratorDecl
        | K::FunctionDecl
        | K::FunctionSig
        | K::Interface
        | K::TypeAlias
        | K::Namespace
        | K::Module
        | K::Enum => name(id).into_iter().collect(),
        _ => Vec::new(),
    }
}

fn imports<'a>(ast: &Ast<'a>, id: Id) -> Vec<(&'a str, Id)> {
    ast.subtree(id)
        .filter_map(|item| match ast.kind(item) {
            K::ImportSpecifier => ast
                .field(item, F::Alias)
                .or_else(|| ast.field(item, F::Name))
                .map(|key| (ast.text(key), item)),
            K::NamespaceImport | K::ImportRequire => {
                ast.first(item).map(|key| (ast.text(key), item))
            }
            K::Ident if ast.parent_kind(item) == K::ImportClause => {
                Some((ast.text(item), ast.parent(item)?))
            }
            _ => None,
        })
        .collect()
}
