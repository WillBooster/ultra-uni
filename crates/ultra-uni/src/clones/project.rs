use std::collections::BTreeMap;

use serde::Serialize;

use super::{CloneGroup, CloneOptions, CloneSource, find_clones};
use crate::{detect, extended};

pub(crate) fn find(
    files: BTreeMap<String, String>,
    options: CloneOptions,
) -> Result<Vec<CloneGroup>, String> {
    compare_files(files, options, &mut |_, language, source| {
        CloneSource::read(language, source)
    })
}

pub(crate) fn gauge(
    language: &str,
    source: &str,
) -> Result<(extended::ExtendedMetrics, CloneSource), String> {
    let (mut metrics, clones) = extended::measure_extended_source_with_clones(language, source)?;
    metrics.tokens = Vec::new();
    Ok((metrics, clones))
}

#[derive(Serialize)]
pub(crate) struct ProjectMetrics<T> {
    metrics: BTreeMap<String, T>,
    clones: Vec<CloneGroup>,
}

pub(crate) fn measure<T>(
    files: BTreeMap<String, String>,
    options: CloneOptions,
    measure: fn(&str, &str) -> Result<(T, CloneSource), String>,
) -> Result<ProjectMetrics<T>, String> {
    let mut metrics = BTreeMap::new();
    let clones = compare_files(files, options, &mut |path, language, source| {
        let (result, clones) = measure(language, source)?;
        metrics.insert(path.to_owned(), result);
        Ok(clones)
    })?;
    Ok(ProjectMetrics { metrics, clones })
}

fn compare_files(
    files: BTreeMap<String, String>,
    options: CloneOptions,
    read: &mut dyn FnMut(&str, &str, &str) -> Result<CloneSource, String>,
) -> Result<Vec<CloneGroup>, String> {
    let mut sources = BTreeMap::new();
    for (path, source) in files {
        let Some(language) = detect::detect(&path) else {
            continue;
        };
        let read = read(&path, language, &source)?;
        sources.insert(path, read);
    }
    find_clones(&sources, options)
}
