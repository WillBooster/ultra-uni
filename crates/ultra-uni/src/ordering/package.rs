use std::borrow::Cow;

use crate::{parse, syntax::Node};

const FIELDS: &[&str] = &[
    "$schema",
    "name",
    "displayName",
    "version",
    "stableVersion",
    "gitHead",
    "private",
    "description",
    "categories",
    "keywords",
    "homepage",
    "bugs",
    "license",
    "author",
    "maintainers",
    "contributors",
    "repository",
    "funding",
    "donate",
    "sponsor",
    "qna",
    "publisher",
    "man",
    "style",
    "example",
    "examplestyle",
    "assets",
    "bin",
    "source",
    "directories",
    "workspaces",
    "binary",
    "files",
    "os",
    "cpu",
    "libc",
    "type",
    "sideEffects",
    "main",
    "module",
    "browser",
    "types",
    "typings",
    "typesVersions",
    "typeScriptVersion",
    "typesPublisherContentHash",
    "react-native",
    "svelte",
    "unpkg",
    "jsdelivr",
    "jsnext:main",
    "umd",
    "umd:main",
    "es5",
    "esm5",
    "fesm5",
    "es2015",
    "esm2015",
    "fesm2015",
    "es2020",
    "esm2020",
    "fesm2020",
    "esnext",
    "imports",
    "exports",
    "publishConfig",
    "scripts",
    "betterScripts",
    "wireit",
    "dependencies",
    "devDependencies",
    "dependenciesMeta",
    "peerDependencies",
    "peerDependenciesMeta",
    "optionalDependencies",
    "bundledDependencies",
    "bundleDependencies",
    "resolutions",
    "overrides",
    "husky",
    "simple-git-hooks",
    "vite-staged",
    "lint-staged",
    "nano-staged",
    "pre-commit",
    "commitlint",
    "l10n",
    "contributes",
    "activationEvents",
    "extensionPack",
    "extensionDependencies",
    "extensionKind",
    "icon",
    "badges",
    "galleryBanner",
    "preview",
    "markdown",
    "napi",
    "flat",
    "config",
    "nodemonConfig",
    "browserify",
    "babel",
    "browserslist",
    "xo",
    "prettier",
    "eslintConfig",
    "eslintIgnore",
    "standard",
    "npmpkgjsonlint",
    "npmPackageJsonLintConfig",
    "npmpackagejsonlint",
    "release",
    "auto-changelog",
    "remarkConfig",
    "stylelint",
    "typescript",
    "typedoc",
    "tshy",
    "tsdown",
    "size-limit",
    "ava",
    "jest",
    "jest-junit",
    "jest-stare",
    "mocha",
    "nyc",
    "c8",
    "tap",
    "tsd",
    "typeCoverage",
    "oclif",
    "languageName",
    "preferGlobal",
    "devEngines",
    "engines",
    "engineStrict",
    "volta",
    "packageManager",
    "pnpm",
];

pub(super) fn order(source: &str) -> Option<String> {
    let tree = parse::custom_syntax("json", source)?;
    if !tree.errors.is_empty() {
        return None;
    }
    let object = tree.root().code_children().next()?;
    let sorted = order_object(object, true)?;
    if sorted == object.text() {
        return None;
    }
    Some(format!(
        "{}{}{}",
        &source[..object.start()],
        sorted,
        &source[object.end()..]
    ))
}

fn order_object(object: Node, top: bool) -> Option<String> {
    if object.kind() != "object" || object.children().any(|node| node.is_extra()) {
        return None;
    }
    let mut fields = Vec::new();
    let mut gaps = Vec::new();
    let mut offset = object.start();
    for pair in object.code_children() {
        let name: String = serde_json::from_str(pair.field("key")?.text()).ok()?;
        let mut text = Cow::Borrowed(pair.text());
        let mut rank = 0;
        if top {
            rank = FIELDS
                .iter()
                .position(|&key| key == name)
                .unwrap_or(FIELDS.len() + usize::from(name.starts_with('_')));
            if is_map(&name)
                && let Some(value) = pair.field("value")
                && let Some(ordered) = order_object(value, false)
            {
                text = Cow::Owned(format!(
                    "{}{}",
                    &object.source()[pair.start()..value.start()],
                    ordered
                ));
            }
        }
        gaps.push(&object.source()[offset..pair.start()]);
        fields.push((rank, name, text));
        offset = pair.end();
    }
    fields.sort_unstable_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
    if fields.windows(2).any(|pair| pair[0].1 == pair[1].1) {
        return None;
    }
    let mut output = String::with_capacity(object.text().len());
    for (gap, (_, _, pair)) in gaps.into_iter().zip(fields) {
        output.push_str(gap);
        output.push_str(&pair);
    }
    output.push_str(&object.source()[offset..object.end()]);
    Some(output)
}

fn is_map(name: &str) -> bool {
    matches!(
        name,
        "bin"
            | "dependencies"
            | "devDependencies"
            | "peerDependencies"
            | "peerDependenciesMeta"
            | "optionalDependencies"
            | "dependenciesMeta"
    )
}
