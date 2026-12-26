use std::{
    alloc::{GlobalAlloc, Layout, System},
    sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
};

static ENABLED: AtomicBool = AtomicBool::new(false);
static EXCEEDED: AtomicBool = AtomicBool::new(false);
static LIVE: AtomicUsize = AtomicUsize::new(0);

pub fn enable() {
    ENABLED.store(true, Relaxed);
}

pub fn enabled() -> bool {
    ENABLED.load(Relaxed)
}

pub fn allows(additional: usize) -> bool {
    if !enabled() {
        return true;
    }
    if !fits(additional) {
        EXCEEDED.store(true, Relaxed);
    }
    !EXCEEDED.load(Relaxed)
}

pub fn fits(additional: usize) -> bool {
    LIVE.load(Relaxed).saturating_add(additional) <= super::HEAP_LIMIT
}

pub fn take_exceeded() -> bool {
    EXCEEDED.swap(false, Relaxed)
}

// WebAssembly memory never shrinks. Its size would keep rejecting smaller
// inputs after the first cancellation, even after the parse tree was freed.
#[global_allocator]
static ALLOCATOR: Meter = Meter;
struct Meter;

// SAFETY: every request goes unchanged to System. The counters do not
// allocate or change the allocator's pointers, sizes or alignment.
unsafe impl GlobalAlloc for Meter {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc(layout) };
        if enabled() && !ptr.is_null() {
            LIVE.fetch_add(layout.size(), Relaxed);
        }
        ptr
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc_zeroed(layout) };
        if enabled() && !ptr.is_null() {
            LIVE.fetch_add(layout.size(), Relaxed);
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) };
        if enabled() {
            released(layout.size());
        }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        let ptr = unsafe { System.realloc(ptr, layout, size) };
        if enabled() && !ptr.is_null() {
            released(layout.size());
            LIVE.fetch_add(size, Relaxed);
        }
        ptr
    }
}

fn released(bytes: usize) {
    // A buffer allocated during module startup can predate opt-in.
    LIVE.update(Relaxed, Relaxed, |live| live.saturating_sub(bytes));
}
