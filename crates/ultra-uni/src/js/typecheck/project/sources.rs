use super::*;

#[derive(Default, Deserialize)]
pub(crate) struct Declarations {
    files: BTreeMap<String, String>,
    pub(super) imports: HashMap<String, HashMap<String, String>>,
}

impl<'a> Project<'a> {
    pub(super) fn add_sources(
        &mut self,
        files: &'a BTreeMap<String, String>,
        mut lint: Option<project_lint::SingleFile<'_>>,
    ) -> Result<(), String> {
        let mut paths = HashSet::with_capacity(files.len());
        let mut sources = Vec::new();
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
                sources.push((key, path, source, language, checked, true));
            }
        }
        drop(paths);
        if let Some(declarations) = self.declarations {
            for (path, source) in &declarations.files {
                sources.push((path.clone(), path, source, "typescript", false, false));
            }
        }
        self.files.reserve_exact(sources.len());
        self.paths.reserve(sources.len());
        for (key, path, source, language, checked, selected) in sources {
            let esm = selected
                && self.options.module_resolution == ModuleResolution::NodeNext
                && is_esm(&key, &packages);
            self.paths.insert(key, self.files.len());
            let (parsed, scopes) = parse_input(
                path,
                source,
                language,
                checked,
                lint.as_mut().filter(|_| selected),
            )?;
            self.add_file(path, parsed, checked, esm, scopes);
        }
        Ok(())
    }
}
