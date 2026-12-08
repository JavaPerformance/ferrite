//! Heap placement: internal SRAM or PSRAM.
//!
//! The machine allocates everything on the heap (`zx::Machine::new` /
//! `set_model`): 256 KB of memory pages, two 416 KB framebuffers, the per-T-state
//! contention table, the ULA's per-column times and keys... ESP-IDF's malloc puts
//! blocks above 16 KB in PSRAM. This allocator does the same, except for the
//! block sizes listed in `HOT`, which go to internal RAM while enough of it is
//! left (`RESERVE` stays free for stacks, DMA and drivers). The machine's
//! allocations are recognised by size because the core crates cannot be changed
//! from here; `set_hot` changes the list at run time, and the next machine
//! (re)construction (`set_model`) allocates accordingly ("alloc" command).

use core::alloc::{GlobalAlloc, Layout};
use core::ffi::c_void;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

use crate::ffi::{self, MALLOC_CAP_8BIT, MALLOC_CAP_INTERNAL, MALLOC_CAP_SPIRAM};

/// Internal RAM that must stay free.
const RESERVE: usize = 40 * 1024;

pub const HOT_SLOTS: usize = 6;
/// Default: nothing extra (see README: measured placements).
pub const DEFAULT_HOT: &[(u32, u32)] = &[];
/// Inclusive size ranges [lo, hi] that should be in internal RAM (0,0 = unused).
static HOT: [(AtomicU32, AtomicU32); HOT_SLOTS] = [const { (AtomicU32::new(0), AtomicU32::new(0)) }; HOT_SLOTS];

pub fn set_hot(ranges: &[(u32, u32)]) {
    for (i, slot) in HOT.iter().enumerate() {
        let (lo, hi) = ranges.get(i).copied().unwrap_or((0, 0));
        slot.0.store(lo, Relaxed);
        slot.1.store(hi, Relaxed);
    }
}

pub fn hot() -> Vec<(u32, u32)> {
    HOT.iter().map(|s| (s.0.load(Relaxed), s.1.load(Relaxed))).filter(|&(lo, hi)| hi > 0 && lo <= hi).collect()
}

fn wants_internal(size: usize) -> bool {
    if size < 16 * 1024 {
        return true;
    }
    let s = size as u32;
    HOT.iter().any(|slot| {
        let (lo, hi) = (slot.0.load(Relaxed), slot.1.load(Relaxed));
        hi > 0 && lo <= s && s <= hi
    }) && unsafe { ffi::heap_caps_get_largest_free_block(MALLOC_CAP_INTERNAL | MALLOC_CAP_8BIT) } >= size + RESERVE
}

unsafe fn raw(size: usize, align: usize, caps: u32) -> *mut u8 {
    unsafe {
        if align <= 4 {
            ffi::heap_caps_malloc(size, caps) as *mut u8
        } else {
            ffi::heap_caps_aligned_alloc(align, size, caps) as *mut u8
        }
    }
}

pub struct EspAlloc;

unsafe impl GlobalAlloc for EspAlloc {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let size = l.size().max(1);
        let first = if wants_internal(size) { MALLOC_CAP_INTERNAL } else { MALLOC_CAP_SPIRAM };
        unsafe {
            let p = raw(size, l.align(), first | MALLOC_CAP_8BIT);
            if !p.is_null() {
                return p;
            }
            raw(size, l.align(), MALLOC_CAP_8BIT)
        }
    }

    unsafe fn dealloc(&self, p: *mut u8, _l: Layout) {
        unsafe { ffi::heap_caps_free(p as *mut c_void) }
    }

    unsafe fn realloc(&self, p: *mut u8, l: Layout, new_size: usize) -> *mut u8 {
        unsafe {
            if l.align() <= 4 {
                // Stays where it is if it can (any 8-bit capable memory).
                let q = ffi::heap_caps_realloc(p as *mut c_void, new_size.max(1), MALLOC_CAP_8BIT) as *mut u8;
                if !q.is_null() {
                    return q;
                }
                return core::ptr::null_mut();
            }
            let new = Layout::from_size_align_unchecked(new_size, l.align());
            let q = self.alloc(new);
            if !q.is_null() {
                core::ptr::copy_nonoverlapping(p, q, l.size().min(new_size));
                self.dealloc(p, l);
            }
            q
        }
    }
}

/// Where a pointer points, for the log.
pub fn where_is(p: *const u8) -> &'static str {
    if unsafe { ffi::fe_is_psram(p as *const c_void) } { "psram" } else { "internal" }
}
