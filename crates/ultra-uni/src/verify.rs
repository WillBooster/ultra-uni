use super::{
    BTreeMap, FormatOptions, JsError, detect, diagnose, edit, format_edit, js, js_error, lint,
    typecheck,
};
use serde::{Deserialize, Serialize};

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Options {
    format: Option<FormatOptions>,
    lint: lint::Options,
    fix: Option<lint::Safety>,
    project: Option<typecheck::ProjectOptions>,
}

#[derive(Serialize)]
pub(super) struct Results {
    files: BTreeMap<String, String>,
    #[serde(flatten)]
    checks: typecheck::Results,
}

pub(super) fn run(
    mut files: BTreeMap<String, String>,
    mut options: Options,
    declarations: Option<&typecheck::Declarations>,
) -> Result<Results, JsError> {
    options.lint.validate().map_err(js_error)?;
    options.lint.allows_unsafe = options.fix == Some(lint::Safety::Unsafe);
    let shared = options.project.is_some() && options.fix.is_none();
    let mut lint = BTreeMap::new();
    for (path, source) in &mut files {
        let Some(language) = detect::detect(path) else {
            lint.insert(path.clone(), Vec::new());
            continue;
        };
        if let Some(mut format) = options.format {
            format.sort_package_json &= is_package_manifest(path);
            *source = format_edit(language, source, format)?.code;
        }
        if shared && js::supports(language) {
            continue;
        }
        let findings = if options.fix.is_some() && js::supports(language) {
            let result = edit(language, source, &options.lint)?;
            *source = result.code;
            result.diagnostics
        } else {
            let mut findings = diagnose(language, source, &options.lint)?;
            options.lint.apply(&mut findings);
            findings
        };
        lint.insert(path.clone(), findings);
    }
    let checks = match options.project {
        Some(project) => typecheck::verify_project(
            &files,
            project,
            shared.then_some(&options.lint),
            lint,
            declarations,
        )
        .map_err(js_error)?,
        None => typecheck::Results {
            types: files
                .keys()
                .map(|path| (path.clone(), Vec::new()))
                .collect(),
            lint,
        },
    };
    Ok(Results { files, checks })
}

fn is_package_manifest(path: &str) -> bool {
    let Some(prefix) = path.strip_suffix("package.json") else {
        return false;
    };
    prefix.is_empty()
        || prefix.ends_with(['/', '\\'])
        || matches!(prefix.as_bytes(), [drive, b':'] if drive.is_ascii_alphabetic())
}
