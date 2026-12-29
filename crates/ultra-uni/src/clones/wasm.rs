use serde::Serialize;
use wasm_bindgen::prelude::*;

use super::CloneSource;
use crate::{
    clones, extended, js_error, measure_source_with_clones, project_inputs, read_options, to_js,
    to_js_with_buffer, worker,
};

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
