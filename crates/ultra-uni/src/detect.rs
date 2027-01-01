struct Names {
    language: &'static str,
    /// Lowercase, without the leading dot.
    extensions: &'static [&'static str],
    /// Lowercase file names, which win over extensions.
    file_names: &'static [&'static str],
}

const LANGUAGES: &[Names] = &[
    names("c", &["c"], &[]),
    // Only C++ can parse the headers of both languages.
    names(
        "cpp",
        &[
            "c++", "cc", "cp", "cpp", "cxx", "h", "hh", "hpp", "hxx", "inl", "ipp", "tcc",
        ],
        &[],
    ),
    names("csharp", &["cs", "csx"], &[]),
    names("css", &["css"], &[]),
    names("dart", &["dart"], &[]),
    names("dunlin", &["dunlin"], &[]),
    names("go", &["go"], &[]),
    names("graphql", &["gql", "graphql", "graphqls"], &[]),
    names("haskell", &["hs"], &[]),
    names("html", &["htm", "html", "xht", "xhtml"], &[]),
    names("java", &["java"], &[]),
    names(
        "javascript",
        &[
            "cjs",
            "es6",
            "jake",
            "javascript",
            "js",
            "jscad",
            "jsfl",
            "jslib",
            "jsm",
            "jsx",
            "mjs",
            "ssjs",
        ],
        &["jakefile"],
    ),
    names(
        "json",
        &[
            "avsc",
            "geojson",
            "gltf",
            "har",
            "importmap",
            "json",
            "mcmeta",
            "sarif",
            "tfstate",
            "topojson",
            "webapp",
            "webmanifest",
        ],
        &[
            ".all-contributorsrc",
            ".arcconfig",
            ".nycrc",
            ".watchmanconfig",
            "composer.lock",
            "pipfile.lock",
        ],
    ),
    names("json5", &["json5"], &[]),
    names(
        "jsonc",
        &[
            "code-snippets",
            "code-workspace",
            "hujson",
            "jsonc",
            "sublime-build",
            "sublime-color-scheme",
            "sublime-commands",
            "sublime-completions",
            "sublime-keymap",
            "sublime-macro",
            "sublime-menu",
            "sublime-mousemap",
            "sublime-project",
            "sublime-settings",
            "sublime-theme",
            "sublime-workspace",
            "sublime_metrics",
        ],
        &[
            ".babelrc",
            ".babelrc.json",
            ".cspell.config.json",
            ".cspell.json",
            ".devcontainer.json",
            ".ember-cli",
            ".eslintrc.json",
            ".hintrc",
            ".jsfmtrc",
            ".jshintrc",
            ".jslintrc",
            ".oxfmtrc.json",
            ".oxlintrc.json",
            ".swcrc",
            "angular.json",
            "api-extractor.json",
            "babel.config.json",
            "bun.lock",
            "cspell.config.json",
            "cspell.json",
            "deno.json",
            "devcontainer.json",
            "firebase.json",
            "language-configuration.json",
            "nx.json",
            "rush.json",
            "tslint.json",
            "turbo.json",
            "typedoc.json",
            "wrangler.json",
        ],
    ),
    names("jsp", &["jsp", "jspf", "tag"], &[]),
    names("kotlin", &["kt", "kts"], &[]),
    names("less", &["less"], &[]),
    names(
        "markdown",
        &[
            "markdown", "md", "mdown", "mdwn", "mkd", "mkdn", "mkdown", "ronn",
        ],
        &[],
    ),
    names("php", &["php", "phtml"], &[".php_cs", ".php_cs.dist"]),
    names(
        "python",
        &["py", "pyi", "pyw"],
        &["sconscript", "sconstruct"],
    ),
    names(
        "ruby",
        &["gemspec", "podspec", "rake", "rb", "ru"],
        &[
            "brewfile",
            "capfile",
            "dangerfile",
            "fastfile",
            "gemfile",
            "guardfile",
            "podfile",
            "rakefile",
            "vagrantfile",
        ],
    ),
    names("rust", &["rs"], &[]),
    names("scss", &["scss"], &[]),
    names("text", &["text", "txt"], &[]),
    names("tsx", &["tsx"], &[]),
    names("typescript", &["cts", "mts", "ts"], &[]),
    names("vue", &["vue"], &[]),
    names(
        "yaml",
        &["sublime-syntax", "yaml", "yaml-tmlanguage", "yml"],
        &[
            ".clang-format",
            ".clang-tidy",
            ".clangd",
            ".gemrc",
            "citation.cff",
        ],
    ),
    names("zig", &["zig", "zon"], &[]),
];

const fn names(
    language: &'static str,
    extensions: &'static [&'static str],
    file_names: &'static [&'static str],
) -> Names {
    Names {
        language,
        extensions,
        file_names,
    }
}

/// The language of the file at `path`, judged by the path in any letter case.
pub fn detect(path: &str) -> Option<&'static str> {
    // Compilers read `.c` as C and `.C` as C++.
    if path.ends_with(".C") {
        return Some("cpp");
    }
    let mut segments = path.rsplit(['/', '\\']);
    let name = segments.next()?;
    let lower;
    let file_name = if name
        .bytes()
        .all(|b| b.is_ascii() && !b.is_ascii_uppercase())
    {
        name
    } else {
        lower = name.to_lowercase();
        &lower
    };
    let named = LANGUAGES
        .iter()
        .find(|names| names.file_names.contains(&file_name));
    if let Some(names) = named {
        return Some(names.language);
    }
    let (_, extension) = file_name.rsplit_once('.')?;
    if extension == "json" && allows_comments(path, file_name, segments.next()) {
        return Some("jsonc");
    }
    LANGUAGES
        .iter()
        .find(|names| names.extensions.contains(&extension))
        .map(|names| names.language)
}

/// Whether the tool that reads a `.json` file accepts comments in it.
fn allows_comments(path: &str, file_name: &str, directory: Option<&str>) -> bool {
    directory.is_some_and(|name| name.eq_ignore_ascii_case(".vscode"))
        || file_name.starts_with("appsettings.")
        || file_name.starts_with("tsconfig")
        || file_name.starts_with("jsconfig")
        || file_name.ends_with(".tsconfig.json")
        || {
            let path = path.to_ascii_lowercase().replace('\\', "/");
            path.contains("common/config/rush/") || path.contains("common/config/subspaces/")
        }
}
