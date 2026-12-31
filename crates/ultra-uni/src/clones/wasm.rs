use std::collections::BTreeMap;

use serde::Serialize;
use wasm_bindgen::prelude::*;

use super::CloneSource;
use crate::{
    clones, detect, extended, js_error, measure_source_with_clones, project_files, project_inputs,
    read_options, to_js, to_js_with_buffer, worker,
};

/// Finds copied code within and across files, with the most redundant lines first. Copies can
/// rename variables and edit statements. Files of languages without complexity metrics have none.
#[wasm_bindgen(js_name = findClones, unchecked_return_type = "CloneGroup[]")]
pub fn find_clones(
    #[wasm_bindgen(unchecked_param_type = "Record<string, string>")] files: JsValue,
    #[wasm_bindgen(unchecked_optional_param_type = "CloneOptions")] options: JsValue,
) -> Result<JsValue, JsValue> {
    let clones = compare_files(&files, &options, &mut |_, language, source| {
        CloneSource::read(language, source)
    })?;
    to_js(&clones).map_err(Into::into)
}

#[derive(Serialize)]
struct ProjectMetrics<T> {
    metrics: BTreeMap<String, T>,
    clones: Vec<clones::CloneGroup>,
}

/// Detailed metrics for each recognized path and copies within and across those files.
#[wasm_bindgen(js_name = measureFiles, unchecked_return_type = "ProjectMetrics")]
pub fn measure_files(
    #[wasm_bindgen(unchecked_param_type = "Record<string, string>")] files: JsValue,
    #[wasm_bindgen(unchecked_optional_param_type = "CloneOptions")] options: JsValue,
) -> Result<JsValue, JsValue> {
    project_metrics(&files, &options, measure_source_with_clones)
}

/// Extended metrics for each recognized path and copies within and across those files.
#[wasm_bindgen(js_name = measureExtendedFiles, unchecked_return_type = "ProjectMetrics<ExtendedMetrics>")]
pub fn measure_extended_files(
    #[wasm_bindgen(unchecked_param_type = "Record<string, string>")] files: JsValue,
    #[wasm_bindgen(unchecked_optional_param_type = "CloneOptions")] options: JsValue,
) -> Result<JsValue, JsValue> {
    project_metrics(
        &files,
        &options,
        extended::measure_extended_source_with_clones,
    )
}

#[wasm_bindgen(js_name = measureGauge, skip_typescript)]
pub fn measure_gauge(files: JsValue, options: JsValue) -> Result<JsValue, JsValue> {
    project_metrics(&files, &options, |language, source| {
        let (mut metrics, clones) =
            extended::measure_extended_source_with_clones(language, source)?;
        metrics.tokens = Vec::new();
        Ok((metrics, clones))
    })
}

fn project_metrics<T: Serialize>(
    files: &JsValue,
    options: &JsValue,
    measure: fn(&str, &str) -> Result<(T, CloneSource), String>,
) -> Result<JsValue, JsValue> {
    let mut metrics = BTreeMap::new();
    let clones = compare_files(files, options, &mut |path, language, source| {
        let (result, clones) = measure(language, source)?;
        metrics.insert(path.to_owned(), result);
        Ok(clones)
    })?;
    to_js(&ProjectMetrics { metrics, clones }).map_err(Into::into)
}

fn compare_files(
    files: &JsValue,
    options: &JsValue,
    read: &mut dyn FnMut(&str, &str, &str) -> Result<CloneSource, String>,
) -> Result<Vec<clones::CloneGroup>, JsValue> {
    let files = project_files(files, false)?;
    let options = read_options(options)?;
    let mut sources = BTreeMap::new();
    for (path, source) in files {
        let Some(language) = detect::detect(&path) else {
            continue;
        };
        let read = read(&path, language, &source).map_err(js_error)?;
        sources.insert(path, read);
    }
    clones::find_clones(&sources, options).map_err(|message| js_error(message).into())
}

/// Measure a file and prepare transferable clone data in one parse.
#[wasm_bindgen(js_name = prepareFile, unchecked_return_type = "PreparedFile")]
pub fn prepare_file(
    #[wasm_bindgen(unchecked_param_type = "Language")] language: &str,
    source: &str,
) -> Result<JsValue, JsError> {
    prepared(measure_source_with_clones(language, source).map_err(js_error)?)
}

/// Prepare transferable clone data together with extended metrics.
#[wasm_bindgen(js_name = prepareExtendedFile, unchecked_return_type = "PreparedFile<ExtendedMetrics>")]
pub fn prepare_extended_file(
    #[wasm_bindgen(unchecked_param_type = "Language")] language: &str,
    source: &str,
) -> Result<JsValue, JsError> {
    prepared(extended::measure_extended_source_with_clones(language, source).map_err(js_error)?)
}

fn prepared<T: Serialize>((metrics, clones): (T, CloneSource)) -> Result<JsValue, JsError> {
    #[derive(Serialize)]
    struct Prepared<T> {
        metrics: T,
    }
    let words = clones.encode();
    drop(clones);
    let result = to_js_with_buffer(&Prepared { metrics }, size_of_val(&words[..]))?;
    result.unchecked_ref::<PreparedFile>().set_data(words);
    Ok(result)
}

/// Compare files prepared independently by the same package version.
#[wasm_bindgen(js_name = findPreparedClones, unchecked_return_type = "CloneGroup[]")]
pub fn find_prepared_clones(
    #[wasm_bindgen(unchecked_param_type = "Record<string, Uint32Array>")] files: JsValue,
    #[wasm_bindgen(unchecked_optional_param_type = "CloneOptions")] options: JsValue,
) -> Result<JsValue, JsValue> {
    let sources = project_inputs(
        &files,
        |value| {
            let data = value
                .dyn_ref::<CloneData>()
                .ok_or_else(|| JsError::new("Expected Uint32Array clone data"))?;
            data.byte_length().map_err(worker::caught)
        },
        |path, data| {
            let words = data
                .unchecked_ref::<CloneData>()
                .words()
                .map_err(worker::caught)?;
            CloneSource::decode(&words)
                .ok_or_else(|| JsError::new(&format!("{path}: Invalid clone data")).into())
        },
    )?;
    let clones = clones::find_clones(&sources, read_options(&options)?).map_err(js_error)?;
    to_js(&clones).map_err(Into::into)
}

#[wasm_bindgen]
extern "C" {
    type PreparedFile;
    #[wasm_bindgen(method, setter, structural, js_name = cloneData)]
    fn set_data(this: &PreparedFile, words: Vec<u32>);

    #[wasm_bindgen(js_name = Uint32Array)]
    type CloneData;
    #[wasm_bindgen(method, getter, structural, catch, js_name = byteLength)]
    fn byte_length(this: &CloneData) -> Result<usize, JsValue>;
    #[wasm_bindgen(method, structural, catch, js_name = subarray)]
    fn words(this: &CloneData) -> Result<Vec<u32>, JsValue>;
}
