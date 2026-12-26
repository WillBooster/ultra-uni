//! The workerd entry point opts into cooperative cancellation. There can be
//! multiple attempts in one API call (notably fix and conditional parsing).
//! An abandoned attempt must not look like success or a syntax error.

use std::ops::ControlFlow;

use tree_sitter::{ParseOptions, Parser, Tree};
use wasm_bindgen::prelude::*;

#[cfg(target_arch = "wasm32")]
mod allocation;

pub const ERROR: &str = "Worker memory budget exceeded";
const CANCELLED: &str = "Parsing was cancelled";

// Leave 24 MiB of the isolate's 128 MiB for the module, stack, allocator
// overhead, JavaScript and response buffers. These are estimates, not a
// guarantee about the memory used by the rest of the application.
#[cfg(target_arch = "wasm32")]
const HEAP_LIMIT: usize = 104 * 1024 * 1024;

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen(skip_typescript)]
pub fn enable_worker_budget() -> usize {
    allocation::enable();
    HEAP_LIMIT
}

pub fn text(operation: impl FnOnce() -> Result<String, JsError>) -> Result<String, JsError> {
    let result = run(operation)?;
    // Allow two bytes per character in the JS string.
    response(result.len().saturating_mul(2))?;
    Ok(result)
}

pub fn run<T>(operation: impl FnOnce() -> Result<T, JsError>) -> Result<T, JsError> {
    let result = operation();
    #[cfg(target_arch = "wasm32")]
    if enabled() && allocation::take_exceeded() {
        return Err(JsError::new(ERROR));
    }
    result
}

pub fn parse(parser: &mut Parser, source: &str) -> Result<Tree, String> {
    if !enabled() {
        return parser.parse(source).ok_or_else(|| CANCELLED.to_owned());
    }
    if !has_room(0) {
        return Err(ERROR.to_owned());
    }
    let input = source.as_bytes();
    let mut progress = |_: &tree_sitter::ParseState| {
        if has_room(0) {
            ControlFlow::Continue(())
        } else {
            ControlFlow::Break(())
        }
    };
    let options = ParseOptions::new().progress_callback(&mut progress);
    let result = parser.parse_with_options(
        &mut |at, _| input.get(at..).unwrap_or_default(),
        Some(options),
    );
    result.ok_or_else(|| {
        // Without reset, Tree-sitter resumes a cancelled parse on the next input.
        parser.reset();
        CANCELLED.to_owned()
    })
}

pub fn grammar_sexp(root: tree_sitter::Node) -> Result<String, JsError> {
    let bytes = root.descendant_count().saturating_mul(36);
    #[cfg(target_arch = "wasm32")]
    let bytes = if enabled() && !allocation::fits(bytes) && !root.has_error() {
        // A grammar tree can be mostly anonymous punctuation. Before
        // rejecting it, count the named nodes and field labels it prints.
        let mut size = 0usize;
        let mut deepest = 0;
        crate::tree::walk_cursor(root, |cursor, depth| {
            let node = cursor.node();
            deepest = deepest.max(depth);
            if node.is_named() {
                let field = cursor.field_name().map_or(0, |name| name.len() + 2);
                size = size.saturating_add(node.kind().len() + field + 3);
            }
            true
        });
        size.saturating_mul(3)
            .saturating_add(deepest.saturating_mul(128))
    } else {
        bytes
    };
    if !has_room(bytes) {
        return Err(JsError::new(ERROR));
    }
    Ok(root.to_sexp())
}

pub fn report(entries: usize) -> Result<(), JsError> {
    // A typical diagnostic or function record takes 150–225 bytes of JSON.
    // Its growing Wasm buffer and the JS string and objects can overlap.
    if has_room(entries.saturating_mul(768)) {
        Ok(())
    } else {
        Err(JsError::new(ERROR))
    }
}

pub fn rewrite(source: &str, layout: Option<&str>) -> Result<(), JsError> {
    // Include the caller's JS string and the new output. With a single
    // large literal even a tiny tree can require normalization, printing
    // and verification buffers. Measured growth reaches about 12 input
    // lengths in C++ and 10 in CSS including the live Wasm input.
    let additional = match layout {
        None | Some("text") => 2,
        Some("c" | "cpp" | "css" | "scss" | "less") => 11,
        Some(_) => 7,
    };
    if has_room(source.len().saturating_mul(additional)) {
        Ok(())
    } else {
        Err(JsError::new(ERROR))
    }
}

pub fn response(js_bytes: usize) -> Result<(), JsError> {
    // After rendering, Wasm can reuse its free pages but JS cannot. Count
    // all retained pages, including any growth during serialization.
    #[cfg(target_arch = "wasm32")]
    if enabled() {
        let retained = core::arch::wasm32::memory_size::<0>().saturating_mul(65536);
        if retained.saturating_add(js_bytes) > 128 * 1024 * 1024 {
            return Err(JsError::new(ERROR));
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    let _ = js_bytes;
    Ok(())
}

pub fn enabled() -> bool {
    #[cfg(target_arch = "wasm32")]
    return allocation::enabled();
    #[cfg(not(target_arch = "wasm32"))]
    false
}

pub fn can_collect<T>(records: &Vec<T>) -> bool {
    // At a capacity boundary allow a doubled vector and scratch space
    // for the index or ordering of its records.
    records.len() < records.capacity()
        || has_room(std::mem::size_of_val(records.as_slice()).saturating_mul(3))
}

pub fn function_space(count: usize) -> bool {
    // Each function can have two endpoint keys, their hash table slots,
    // a union-find entry, a score and an output record during merging.
    has_room(count.saturating_mul(224))
}

pub fn has_room(additional: usize) -> bool {
    #[cfg(target_arch = "wasm32")]
    return allocation::allows(additional);
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = additional;
        true
    }
}
