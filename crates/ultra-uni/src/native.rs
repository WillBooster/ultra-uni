use std::collections::BTreeMap;

use napi::bindgen_prelude::Uint32Array;
use napi_derive::napi;
use serde::{Serialize, de::DeserializeOwned};

use crate::clones::{self, CloneSource, project};
use crate::{Detail, extended, lint, typecheck, verify};

#[napi]
pub fn supported_languages() -> Vec<String> {
    crate::supported_languages()
}

#[napi]
pub fn detect_language(path: String, metrics: bool) -> Option<String> {
    if metrics {
        crate::detect_metric_language(&path)
    } else {
        crate::detect_language(&path)
    }
}

#[napi(catch_unwind)]
pub fn file(
    operation: String,
    language: String,
    source: String,
    settings: Option<String>,
) -> napi::Result<String> {
    analyze(|| {
        let (language, source) = (language.as_str(), source.as_str());
        match operation.as_str() {
            "syntaxTree" => crate::syntax_tree_source(language, source),
            "measure" => json(crate::measure_source(language, source, Detail::Full)?),
            "measureSummary" => json(crate::measure_source(language, source, Detail::Summary)?),
            "measureDetailed" => json(crate::measure_source(language, source, Detail::Detailed)?),
            "measureExtended" => json(extended::measure_extended_source(language, source)?),
            "format" => crate::format_source(language, source, options(settings)?)
                .map_err(|error| error.message),
            "formatWithDiagnostics" => {
                json(crate::format_edit(language, source, options(settings)?)?)
            }
            "lint" | "fix" | "lintAndFix" => {
                let options: lint::Options = options(settings)?;
                options.validate()?;
                match operation.as_str() {
                    "lint" => json(crate::lint_source(language, source, &options)?),
                    "fix" => crate::fix_source(language, source, &options),
                    _ => json(crate::edit(language, source, &options)?),
                }
            }
            _ => Err(format!("Unknown operation: {operation}")),
        }
    })
}

#[napi(catch_unwind)]
pub fn batch(
    operation: String,
    files: Vec<(String, String)>,
    settings: Option<String>,
    declarations: Option<String>,
) -> napi::Result<String> {
    analyze(|| {
        let files = files.into_iter().collect();
        match operation.as_str() {
            "formatFiles" => json(verify::format(files, options(settings)?)?),
            "verifyFiles" => {
                let context = declarations.map(decode).transpose()?;
                json(verify::run(files, options(settings)?, context.as_ref())?)
            }
            "typeCheck" => json(typecheck::check(&files, options(settings)?)?),
            "checkProject" => {
                let context = declarations.map(decode).transpose()?;
                json(typecheck::verify_project(
                    &files,
                    options(settings)?,
                    None,
                    BTreeMap::new(),
                    context.as_ref(),
                )?)
            }
            "findClones" => json(project::find(files, options(settings)?)?),
            "measureFiles" => json(project::measure(
                files,
                options(settings)?,
                crate::measure_source_with_clones,
            )?),
            "measureExtendedFiles" => json(project::measure(
                files,
                options(settings)?,
                extended::measure_extended_source_with_clones,
            )?),
            "measureGauge" => json(project::measure(files, options(settings)?, project::gauge)?),
            _ => Err(format!("Unknown operation: {operation}")),
        }
    })
}

#[napi(catch_unwind)]
pub fn prepare_file(
    language: String,
    source: String,
    extended: bool,
) -> napi::Result<(String, Uint32Array)> {
    analyze(|| {
        if extended {
            prepared(extended::measure_extended_source_with_clones(
                &language, &source,
            )?)
        } else {
            prepared(crate::measure_source_with_clones(&language, &source)?)
        }
    })
}

fn prepared(
    (metrics, clones): (impl Serialize, CloneSource),
) -> Result<(String, Uint32Array), String> {
    Ok((json(metrics)?, clones.encode().into()))
}

#[napi(catch_unwind)]
pub fn compare(
    files: Vec<(String, Uint32Array)>,
    settings: Option<String>,
) -> napi::Result<String> {
    analyze(|| {
        let mut sources = BTreeMap::new();
        for (path, words) in files {
            let source =
                CloneSource::decode(&words).ok_or_else(|| format!("{path}: Invalid clone data"))?;
            sources.insert(path, source);
        }
        json(clones::find_clones(&sources, options(settings)?)?)
    })
}

fn analyze<T>(run: impl FnOnce() -> Result<T, String>) -> napi::Result<T> {
    // The JS host can call from a small worker stack. Formatters recurse up to MAX_DEPTH.
    stacker::maybe_grow(8 << 20, 16 << 20, run).map_err(napi::Error::from_reason)
}

fn options<T: Default + DeserializeOwned>(value: Option<String>) -> Result<T, String> {
    value.map_or_else(|| Ok(T::default()), decode)
}

fn decode<T: DeserializeOwned>(value: String) -> Result<T, String> {
    serde_json::from_str(&value).map_err(|error| error.to_string())
}

fn json(value: impl Serialize) -> Result<String, String> {
    serde_json::to_string(&value).map_err(|error| error.to_string())
}
