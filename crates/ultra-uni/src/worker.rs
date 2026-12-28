//! In workerd the same physical pages serve replacement instances. Each
//! new allocator must grow from the original heap boundary, even after a
//! previous request filled the shared memory.
use wasm_bindgen::prelude::*;

#[cfg(target_arch = "wasm32")]
mod pages {
    use super::*;
    use std::{
        cell::RefCell,
        sync::atomic::{AtomicUsize, Ordering::Relaxed},
    };

    const PAGE: usize = 65536;
    const MAX_PAGES: usize = 110 * 1024 * 1024 / PAGE;
    static ROOM: AtomicUsize = AtomicUsize::new(0);
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    static PRIOR: AtomicUsize = AtomicUsize::new(0);
    thread_local! {
        static STATUS: RefCell<JsValue> = const { RefCell::new(JsValue::UNDEFINED) };
    }

    #[wasm_bindgen(skip_typescript)]
    pub fn enable_worker_budget(initial: usize, marker: JsValue) {
        STATUS.set(marker);
        NEXT.store(initial / PAGE, Relaxed);
    }

    #[wasm_bindgen(skip_typescript)]
    pub fn reserve_worker_input(js_bytes: usize) -> bool {
        let room = (127 * 1024 * 1024usize).saturating_sub(js_bytes);
        ROOM.store(room, Relaxed);
        room >= physical_bytes()
    }

    #[wasm_bindgen(skip_typescript)]
    pub fn before_growth(count: usize) -> usize {
        let previous = NEXT.load(Relaxed);
        if previous == 0 {
            return count;
        }
        let next = previous.saturating_add(count);
        if next > MAX_PAGES.min(ROOM.load(Relaxed) / PAGE) {
            abort();
        }
        PRIOR.store(previous, Relaxed);
        NEXT.store(next, Relaxed);
        next.saturating_sub(core::arch::wasm32::memory_size::<0>())
    }

    #[wasm_bindgen(skip_typescript)]
    pub fn after_growth(result: usize) -> usize {
        if NEXT.load(Relaxed) == 0 {
            return result;
        }
        if result == usize::MAX {
            abort();
        }
        PRIOR.load(Relaxed)
    }

    fn abort() -> ! {
        wasm_bindgen::throw_val(STATUS.replace(JsValue::UNDEFINED))
    }

    #[wasm_bindgen]
    extern "C" {
        type WorkerStatus;
        #[wasm_bindgen(method, setter, structural, js_name = returnedError)]
        fn set_returned_error(this: &WorkerStatus, error: &JsValue);
    }

    pub(super) fn record_return(error: &JsValue) {
        STATUS.with_borrow(|status| {
            if !status.is_undefined() {
                status
                    .unchecked_ref::<WorkerStatus>()
                    .set_returned_error(error);
            }
        });
    }

    pub(super) fn is_enabled() -> bool {
        NEXT.load(Relaxed) != 0
    }

    pub(super) fn reserve_project(bytes: usize) -> bool {
        !is_enabled() || reserve_worker_input(bytes)
    }

    pub(super) fn available() -> usize {
        if !is_enabled() {
            return usize::MAX;
        }
        ROOM.load(Relaxed).saturating_sub(physical_bytes())
    }

    fn physical_bytes() -> usize {
        core::arch::wasm32::memory_size::<0>().saturating_mul(PAGE)
    }
}

pub fn caught(error: JsValue) -> JsValue {
    #[cfg(target_arch = "wasm32")]
    pages::record_return(&error);
    error
}

/// Whether the memory is that of a Worker.
pub fn has_budget() -> bool {
    #[cfg(target_arch = "wasm32")]
    return pages::is_enabled();
    #[cfg(not(target_arch = "wasm32"))]
    false
}

pub fn project_input(bytes: usize) -> Result<(), JsError> {
    #[cfg(target_arch = "wasm32")]
    if !pages::reserve_project(bytes) {
        return Err(JsError::new("Worker memory budget exceeded"));
    }
    #[cfg(not(target_arch = "wasm32"))]
    let _ = bytes;
    Ok(())
}

pub fn output(value: String) -> Result<String, JsError> {
    response(value.len().saturating_mul(2))?;
    Ok(value)
}

pub fn response(bytes: usize) -> Result<(), JsError> {
    #[cfg(target_arch = "wasm32")]
    if bytes > pages::available() {
        return Err(JsError::new("Worker memory budget exceeded"));
    }
    #[cfg(not(target_arch = "wasm32"))]
    let _ = bytes;
    Ok(())
}
