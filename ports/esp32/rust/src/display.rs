//! Core 0: the published frame (352x296 ARGB in PSRAM) -> RGB565 big-endian
//! rows -> RM67162 over QSPI DMA (components/amoled), only the rows that changed.
//!
//! Views (as in the C firmware):
//! * Fill: the 192 paper lines scaled 5:4 to the full 240-line height, the
//!   side borders (scaled too) to the full width: 536 = 48 + 440 + 48, where
//!   the outer 48 columns repeat the line's outermost border pixel.
//! * Pixel: 1:1, framebuffer lines 24..264 (24 border lines above and below
//!   the paper) and all 352 columns centred, the outer 92 columns repeat the
//!   outermost border pixel.
//!
//! Change detection: each output line remembers a 64-bit hash of the
//! framebuffer line it was drawn from; a line is sent when its hash
//! changes. Lines are sent in runs (one CASET/RASET window per run); runs
//! separated by a few clean lines are merged.

use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, AtomicUsize, Ordering::*};

use crate::ffi::{self, AMOLED_HEIGHT, AMOLED_WIDTH, now_us};

pub const VIEW_FILL: u8 = 0;
pub const VIEW_PIXEL: u8 = 1;

const SRC_W: usize = zx::SCREEN_WIDTH; // 352
const SRC_H: usize = zx::SCREEN_HEIGHT; // 296
const WORDS: usize = AMOLED_WIDTH / 2; // u32 words per output line
const STRIP_ROWS: usize = ffi::AMOLED_STRIP_PIXELS / AMOLED_WIDTH; // 16
/// Clean lines that may be sent inside a run rather than starting a new window.
const GAP: usize = 3;

// ---- hand-off from the emulator (see app.rs for the protocol)
pub static FRAME_PTR: AtomicUsize = AtomicUsize::new(0);
/// Framebuffer width in pixels (352, or 704 on the Timex).
pub static FRAME_W: AtomicUsize = AtomicUsize::new(SRC_W);
pub static VIEW: AtomicU8 = AtomicU8::new(VIEW_FILL);
pub static FORCE: AtomicBool = AtomicBool::new(true);

// ---- statistics, read and cleared by the emulator task
pub static ST_FRAMES: AtomicU32 = AtomicU32::new(0);
pub static ST_US: AtomicU32 = AtomicU32::new(0);
pub static ST_MAX_US: AtomicU32 = AtomicU32::new(0);
pub static ST_CONV_US: AtomicU32 = AtomicU32::new(0);
pub static ST_WAIT_US: AtomicU32 = AtomicU32::new(0);
pub static ST_ROWS: AtomicU32 = AtomicU32::new(0);

#[inline(always)]
fn be565(c: u32) -> u32 {
    let v = ((c >> 8) & 0xF800) | ((c >> 5) & 0x07E0) | ((c >> 3) & 0x001F);
    ((v >> 8) | (v << 8)) & 0xFFFF
}

#[inline(always)]
fn pair(a: u32, b: u32) -> u32 {
    be565(a) | be565(b) << 16
}

/// 64-bit signature of a framebuffer line: FNV-1a over the 32-bit pixels in one
/// half, their sum in the other (a single changed pixel always changes the sum).
/// Unrolled: about 4 instructions per pixel, the line is read once from PSRAM.
#[inline(never)]
#[unsafe(link_section = ".iram1.fe_hash_row")]
fn hash_row(src: &[u32]) -> u64 {
    const P: u32 = 0x0100_0193;
    let mut a: u32 = 0x811C_9DC5;
    let mut b: u32 = 0;
    let mut q = src.chunks_exact(4);
    for w in &mut q {
        a = (a ^ w[0]).wrapping_mul(P);
        b = b.wrapping_add(w[0]);
        a = (a ^ w[1]).wrapping_mul(P);
        b = b.wrapping_add(w[1]);
        a = (a ^ w[2]).wrapping_mul(P);
        b = b.wrapping_add(w[2]);
        a = (a ^ w[3]).wrapping_mul(P);
        b = b.wrapping_add(w[3]);
    }
    for &w in q.remainder() {
        a = (a ^ w).wrapping_mul(P);
        b = b.wrapping_add(w);
    }
    (a as u64) << 32 | b as u64
}

/// One output line of the fill view from framebuffer line `src` (`step`
/// framebuffer pixels per Spectrum pixel).
#[inline(never)]
#[unsafe(link_section = ".iram1.fe_row_fill")]
fn row_fill(src: &[u32], step: usize, out: &mut [u32; WORDS]) {
    let l = be565(src[0]);
    let r = be565(src[(SRC_W - 1) * step]);
    out[..24].fill(l | l << 16);
    out[WORDS - 24..].fill(r | r << 16);
    // 8 source pixels -> 10 output pixels (x*4/5: c0 c0 c1 c2 c3 d0 d0 d1 d2 d3).
    let body = &mut out[24..WORDS - 24];
    for (g, o) in body.chunks_exact_mut(5).enumerate() {
        let s = g * 8 * step;
        let c0 = be565(src[s]);
        let d0 = be565(src[s + 4 * step]);
        o[0] = c0 | c0 << 16;
        o[1] = pair(src[s + step], src[s + 2 * step]);
        o[2] = be565(src[s + 3 * step]) | d0 << 16;
        o[3] = d0 | be565(src[s + 5 * step]) << 16;
        o[4] = pair(src[s + 6 * step], src[s + 7 * step]);
    }
}

/// One output line of the pixel-perfect view.
#[inline(never)]
#[unsafe(link_section = ".iram1.fe_row_pixel")]
fn row_pixel(src: &[u32], step: usize, out: &mut [u32; WORDS]) {
    const PAD: usize = (AMOLED_WIDTH - SRC_W) / 4; // 46 words = 92 pixels
    let l = be565(src[0]);
    let r = be565(src[(SRC_W - 1) * step]);
    out[..PAD].fill(l | l << 16);
    out[WORDS - PAD..].fill(r | r << 16);
    for (k, o) in out[PAD..WORDS - PAD].iter_mut().enumerate() {
        *o = pair(src[2 * k * step], src[(2 * k + 1) * step]);
    }
}

fn source_line(view: u8, oy: usize) -> usize {
    if view == VIEW_FILL { zx::PAPER_Y + oy * 4 / 5 } else { 24 + oy }
}

struct Sender {
    /// Strip buffer being filled (from amoled_buffer), and its rows so far.
    buf: *mut u16,
    rows: usize,
    /// Rows of `buf` up to the last changed one.
    keep: usize,
    open: bool,
    clean: usize,
    wait_us: i64,
    sent: u32,
}

impl Sender {
    fn strip(&mut self) -> &mut [u32; WORDS] {
        if self.buf.is_null() {
            let t = now_us();
            self.buf = unsafe { ffi::amoled_buffer() };
            self.wait_us += now_us() - t;
        }
        let words = self.buf as *mut u32;
        // SAFETY: amoled_buffer() returns a 4-byte aligned DMA buffer of
        // AMOLED_STRIP_PIXELS pixels, not in flight, owned by us until sent.
        unsafe { &mut *(words.add(self.rows * WORDS) as *mut [u32; WORDS]) }
    }

    fn flush(&mut self, rows: usize) {
        if rows > 0 {
            unsafe { ffi::amoled_send(self.buf, rows * AMOLED_WIDTH) };
            self.sent += rows as u32;
        }
        self.buf = core::ptr::null_mut();
        self.rows = 0;
        self.keep = 0;
    }

    fn close(&mut self) {
        if self.open {
            self.flush(self.keep);
            let t = now_us();
            unsafe { ffi::amoled_end() };
            self.wait_us += now_us() - t;
            self.open = false;
        }
    }
}

pub fn display_main() -> ! {
    let mut hashes = [u64::MAX; AMOLED_HEIGHT];
    let mut shown_view = u8::MAX;
    loop {
        unsafe { ffi::fe_frame_wait() };
        let t0 = now_us();
        let ptr = FRAME_PTR.load(Acquire) as *const u32;
        let width = FRAME_W.load(Relaxed);
        let view = VIEW.load(Relaxed);
        if FORCE.swap(false, AcqRel) || view != shown_view {
            hashes.fill(u64::MAX);
            shown_view = view;
        }
        let step = (width / SRC_W).max(1);
        // SAFETY: the emulator posted a pointer to its published frame
        // (width x 296) and does not touch that buffer until we post idle.
        let frame = unsafe { core::slice::from_raw_parts(ptr, width * SRC_H) };
        let mut s = Sender { buf: core::ptr::null_mut(), rows: 0, keep: 0, open: false, clean: 0, wait_us: 0, sent: 0 };
        let mut conv_cycles = 0u32;
        for oy in 0..AMOLED_HEIGHT {
            let sy = source_line(view, oy);
            let src = &frame[sy * width..(sy + 1) * width];
            let h = hash_row(src);
            let dirty = h != hashes[oy];
            hashes[oy] = h;
            if !dirty {
                if !s.open {
                    continue;
                }
                s.clean += 1;
                if s.clean > GAP {
                    s.close();
                    continue;
                }
            } else {
                s.clean = 0;
                if !s.open {
                    unsafe { ffi::amoled_begin(0, oy as i32, AMOLED_WIDTH as i32, (AMOLED_HEIGHT - oy) as i32) };
                    s.open = true;
                }
            }
            let out = s.strip();
            let c = ffi::cycles();
            if view == VIEW_FILL { row_fill(src, step, out) } else { row_pixel(src, step, out) }
            conv_cycles = conv_cycles.wrapping_add(ffi::cycles().wrapping_sub(c));
            s.rows += 1;
            if dirty {
                s.keep = s.rows;
            }
            if s.rows == STRIP_ROWS {
                // A full strip goes out whole (its clean tail is correct anyway).
                s.keep = STRIP_ROWS;
                s.flush(STRIP_ROWS);
            }
        }
        s.close();
        let dt = (now_us() - t0) as u32;
        ST_FRAMES.fetch_add(1, Relaxed);
        ST_US.fetch_add(dt, Relaxed);
        ST_MAX_US.fetch_max(dt, Relaxed);
        ST_CONV_US.fetch_add(conv_cycles / 240, Relaxed);
        ST_WAIT_US.fetch_add(s.wait_us as u32, Relaxed);
        ST_ROWS.fetch_add(s.sent, Relaxed);
        unsafe { ffi::fe_idle_post() };
    }
}
