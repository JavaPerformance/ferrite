//! What compiled code works on besides the CPU itself.
//!
//! Compiled functions are `void f(Z80* cpu, Ctx* ctx)`: they read and write
//! the caller's [`z80::Z80`] directly (field offsets from `offset_of!`, the
//! 8-bit registers being the bytes of the little-endian `af`, `bc`, ...), so
//! switching between compiled code and the interpreter (which steps the same
//! `Z80`) costs nothing. [`Ctx`] holds the rest: the T-state counter, the
//! memory map and the I/O context.

#[cfg(not(target_endian = "little"))]
compile_error!("z80-jit addresses the 8-bit halves of z80::Z80's register pairs as little-endian bytes");

use core::ffi::c_void;
use z80::fast::FastBus;

#[repr(C)]
pub(crate) struct Ctx {
    /// T-state counter and the `until` of the current `run`.
    pub t: u64,
    pub until: u64,
    /// The memory map: read and write pointer per 16 KB slot, and per slot
    /// the code map (one byte per byte of the memory that slot *writes*; non
    /// zero where compiled code depends on that byte).
    pub read: [*const u8; 4],
    pub write: [*mut u8; 4],
    pub code: [*const u8; 4],
    /// Memory id per slot (`MemoryMap::id`), for the guards between blocks
    /// of different slots.
    pub ids: [u32; 4],
    /// Bit k set: the k-th store of the last compiled instruction went into
    /// code, at address `smc[k]` (handled by the dispatcher once the
    /// function returns). Bit 2: the memory map changed.
    pub smc_n: u32,
    pub smc: [u32; 4],
    /// R as a free-running counter while a compiled function runs (bits 0-6
    /// are R's; bit 7 stays in `Z80::r`): set from `Z80::r` on entry, merged
    /// back on exit.
    pub rr: u8,
    pub _pad: [u8; 7],
    /// For the I/O trampolines.
    pub io: *mut IoCtx,
    /// Chaining: the dispatcher's entry table per slot (`lib::Entry`), and
    /// the stamp a region's handle must carry to be entered directly (it
    /// changes with the memory map and with every verification epoch).
    pub entries: [*const c_void; 4],
    pub stamp: u64,
}

impl Ctx {
    pub fn new() -> Self {
        Ctx {
            t: 0,
            until: 0,
            read: [core::ptr::null(); 4],
            write: [core::ptr::null_mut(); 4],
            code: [core::ptr::null(); 4],
            ids: [0; 4],
            smc_n: 0,
            smc: [0; 4],
            rr: 0,
            _pad: [0; 7],
            io: core::ptr::null_mut(),
            entries: [core::ptr::null(); 4],
            stamp: 1,
        }
    }
}

/// What the I/O trampolines need: the bus, and a flag for a changed map.
pub(crate) struct IoCtx {
    /// Points to a `&mut dyn FastBus` living on `run`'s stack.
    pub bus: *mut c_void,
    pub remapped: bool,
}

impl IoCtx {
    /// # Safety
    /// `self.bus` must point to a live `&mut dyn FastBus` that nothing else
    /// is using (true for the duration of a compiled call inside `run`).
    #[inline]
    pub unsafe fn bus<'a>(&mut self) -> &'a mut dyn FastBus {
        unsafe { &mut **(self.bus as *mut &mut dyn FastBus) }
    }
}

/// `IN`: called by compiled code. `t` is the T-state of the I/O cycle as
/// `Interpreter` passes it.
pub(crate) extern "C" fn jit_in(io: *mut IoCtx, port: u32, t: u64) -> u32 {
    // SAFETY: compiled code passes `Ctx::io`, set by `run` to a live IoCtx
    // whose bus pointer is valid for the whole call (see IoCtx::bus).
    unsafe { (*io).bus().input(port as u16, t) as u32 }
}

/// `OUT`: returns 1 if the memory map changed (compiled code then leaves
/// the function after the instruction; the dispatcher refetches the map).
pub(crate) extern "C" fn jit_out(io: *mut IoCtx, port: u32, value: u32, t: u64) -> u32 {
    // SAFETY: as for jit_in.
    unsafe {
        let ctx = &mut *io;
        let changed = ctx.bus().output(port as u16, value as u8, t);
        if changed {
            ctx.remapped = true;
        }
        changed as u32
    }
}
