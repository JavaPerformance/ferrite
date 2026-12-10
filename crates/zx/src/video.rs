//! The ULA's picture, drawn as the beam reaches it.
//!
//! The framebuffer is divided into 8-pixel columns (4 T-states each). Each
//! column has the T-state at which the ULA produces it; the machine calls
//! [`Video::catch_up`] before any change that could alter the picture (a
//! write to screen memory, a border change, a screen-bank switch, a palette
//! write), so every column is drawn from the memory and border colour of
//! its own moment. That reproduces multicolour, border stripes and racing
//! the beam exactly, at the cost of a time comparison per column.
//!
//! Lines are cheap when nothing changed: a line drawn whole (in one
//! `draw_until`) whose inputs (its 32 bitmap and 32 attribute bytes, border,
//! mode, flash phase) are what the buffer's line was last drawn whole from is
//! left alone without looking at its columns. Each column's key is also
//! compared with the previously published frame's, which gives the lines
//! that changed from one published frame to the next (`changed_rows`).

use crate::timing::Timing;
use crate::{PAPER_X, PAPER_Y, SCREEN_HEIGHT, SCREEN_WIDTH};

const COLS: usize = SCREEN_WIDTH / 8; // 44
const BORDER_COLS: usize = PAPER_X / 8; // 6
/// u64 words of a one-bit-per-line set.
const ROW_WORDS: usize = SCREEN_HEIGHT.div_ceil(64);

/// What a line of a buffer was last drawn from, when it was drawn whole:
/// `extra` (border colour, mode, flash; 0 = not drawn whole since the buffer
/// last changed in a way the columns' keys track) and the 64 screen bytes
/// of a paper line (bitmap, then attributes or the hi-res / hi-colour bytes).
#[derive(Clone, Copy)]
struct RowSig {
    extra: u64,
    bytes: [u8; 64],
}

const NO_SIG: RowSig = RowSig { extra: 0, bytes: [0; 64] };

/// The standard palette: normal intensity 0xD7, bright 0xFF.
pub(crate) const PALETTE: [u32; 16] = [
    0xFF00_0000, 0xFF00_00D7, 0xFFD7_0000, 0xFFD7_00D7, 0xFF00_D700, 0xFF00_D7D7, 0xFFD7_D700,
    0xFFD7_D7D7, 0xFF00_0000, 0xFF00_00FF, 0xFFFF_0000, 0xFFFF_00FF, 0xFF00_FF00, 0xFF00_FFFF,
    0xFFFF_FF00, 0xFFFF_FFFF,
];

/// ULAplus state (64-colour palette, GRB 3:3:2 entries).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct UlaPlus {
    pub enabled: bool,
    pub register: u8,
    pub palette: [u8; 64],
}

impl Default for UlaPlus {
    fn default() -> Self {
        UlaPlus { enabled: false, register: 0, palette: [0; 64] }
    }
}

impl UlaPlus {
    /// GRB332 palette entry to 0xFFRRGGBB (3-bit channels expanded the way
    /// the ULAplus spec describes; blue's 2 bits get the middle bit from
    /// their OR).
    pub fn rgb(entry: u8) -> u32 {
        let g = (entry >> 5) & 7;
        let r = (entry >> 2) & 7;
        let b2 = entry & 3;
        let b = (b2 << 1) | if b2 != 0 { 1 } else { 0 };
        let x = |v: u8| -> u32 { ((v as u32) << 5) | ((v as u32) << 2) | ((v as u32) >> 1) };
        0xFF00_0000 | x(r) << 16 | x(g) << 8 | x(b)
    }
}

pub(crate) struct Video {
    /// Framebuffer pixels per Spectrum pixel horizontally (2 on the Timex,
    /// whose hi-res mode has 512 pixels per line).
    px: usize,
    /// Frame being drawn.
    work: Vec<u32>,
    /// Last complete frame.
    done: Vec<u32>,
    /// What each column of `work` / `done` was drawn from (bitmap, attribute,
    /// flash, mode / border colour); 0 = unknown. A column whose inputs are
    /// unchanged is not drawn again.
    work_keys: Vec<u32>,
    done_keys: Vec<u32>,
    /// What each line of `work` / `done` was last drawn whole from.
    work_sig: Vec<RowSig>,
    done_sig: Vec<RowSig>,
    /// Lines of the frame being drawn / of the published frame that differ
    /// from the frame published before (one bit per line).
    work_changed: [u64; ROW_WORDS],
    done_changed: [u64; ROW_WORDS],
    /// T-state of each column, row-major over the framebuffer.
    col_t: Vec<u32>,
    next: usize,
    /// FLASH swaps ink and paper every 16 frames.
    pub flash_counter: u32,
    /// Don't draw (frames that will not be shown, e.g. fast-forward). The
    /// last drawn frame stays published.
    pub skip: bool,
}

impl Video {
    pub fn new(timing: &Timing, px: usize) -> Video {
        let mut v = Video::with_offsets(timing, timing.border_delay as i64, 0);
        v.px = px.max(1);
        v.work = vec![0xFF00_0000; SCREEN_WIDTH * v.px * SCREEN_HEIGHT];
        v.done = v.work.clone();
        v
    }

    /// Colours changed without the screen bytes changing (ULAplus palette):
    /// every column must be drawn again.
    pub fn invalidate(&mut self) {
        self.work_keys.fill(0);
        self.done_keys.fill(0);
        self.work_sig.fill(NO_SIG);
        self.done_sig.fill(NO_SIG);
    }

    /// Lines of `frame()` that differ from the frame published before it
    /// (bit `y % 64` of word `y / 64`; all set after a redraw and for the
    /// first frame). A clear bit means the line is identical; a set bit
    /// that it was drawn from different data (almost always different
    /// pixels).
    pub fn changed_rows(&self) -> &[u64] {
        &self.done_changed
    }

    /// A pixel of the frame being drawn (x in Spectrum pixels of the
    /// 352-wide frame), as far as the beam has drawn it.
    pub fn pixel(&self, x: usize, y: usize) -> u32 {
        let w = SCREEN_WIDTH * self.px;
        if x >= SCREEN_WIDTH || y >= SCREEN_HEIGHT {
            return 0xFF00_0000;
        }
        self.work[y * w + x * self.px]
    }

    pub fn width(&self) -> usize {
        SCREEN_WIDTH * self.px
    }

    /// Column times with extra offsets (T-states) for border and paper
    /// columns: used to calibrate against real-hardware screenshots.
    pub fn with_offsets(timing: &Timing, border_off: i64, paper_off: i64) -> Video {
        let mut col_t = Vec::with_capacity(COLS * SCREEN_HEIGHT);
        for y in 0..SCREEN_HEIGHT as i64 {
            for k in 0..COLS as i64 {
                let paper = (PAPER_Y as i64..PAPER_Y as i64 + 192).contains(&y)
                    && (BORDER_COLS as i64..BORDER_COLS as i64 + 32).contains(&k);
                let t = timing.first_pixel as i64
                    + (y - PAPER_Y as i64) * timing.line_len as i64
                    + 4 * (k - BORDER_COLS as i64)
                    + if paper { paper_off } else { border_off };
                col_t.push(t.max(0) as u32);
            }
        }
        Video {
            px: 1,
            work_keys: vec![0; COLS * SCREEN_HEIGHT],
            done_keys: vec![0; COLS * SCREEN_HEIGHT],
            work_sig: vec![NO_SIG; SCREEN_HEIGHT],
            done_sig: vec![NO_SIG; SCREEN_HEIGHT],
            work_changed: [0; ROW_WORDS],
            done_changed: [!0; ROW_WORDS],
            work: vec![0xFF00_0000; SCREEN_WIDTH * SCREEN_HEIGHT],
            done: vec![0xFF00_0000; SCREEN_WIDTH * SCREEN_HEIGHT],
            col_t,
            next: 0,
            flash_counter: 0,
            skip: false,
        }
    }

    pub fn frame(&self) -> &[u32] {
        &self.done
    }

    /// Draw every column the beam has passed before T-state `t`.
    /// Offsets in `screen` are relative to the start of the displayed RAM bank.
    /// The standard bitmap and attributes occupy 6912 bytes. Timex modes also
    /// read a second display file at bank offset 0x2000.
    #[inline]
    pub fn catch_up(&mut self, t: u32, screen: &[u8], border: u8, ulaplus: &UlaPlus, scld: u8) {
        if self.next < self.col_t.len() && self.col_t[self.next] < t {
            self.draw_until(t, screen, border, ulaplus, scld);
        }
    }

    #[inline(never)]
    fn draw_until(&mut self, t: u32, screen: &[u8], border: u8, ulaplus: &UlaPlus, scld: u8) {
        // Column times only increase, so the columns to draw are a prefix.
        let end = self.next + self.col_t[self.next..].partition_point(|&c| c < t);
        if self.skip {
            self.next = end;
            return;
        }
        let flash = (self.flash_counter & 16) != 0;
        let plus = ulaplus.enabled;
        let mode = scld & 7;
        let hires = mode == 6;
        let hires_ink = PALETTE[((scld >> 3) & 7) as usize];
        let hires_paper = PALETTE[(7 - ((scld >> 3) & 7)) as usize];
        let border_rgb = if hires {
            hires_paper
        } else if plus {
            UlaPlus::rgb(ulaplus.palette[8 + border as usize])
        } else {
            PALETTE[border as usize]
        };
        // Timex screen 1 (0x6000) and hi-colour attributes (8x1 at 0x6000).
        let (bitmap_off, attr_mode) = match mode {
            1 => (0x2000, 1),
            2 => (0, 2),
            _ => (0, 0),
        };
        let px = self.px;
        let width = SCREEN_WIDTH * px;
        // Key bits: paper cells carry bit 24 (and their inputs below it),
        // borders are their colour (alpha 0xFF), so the two never collide.
        let mode_key = (mode as u32) << 17 | (plus as u32) << 20 | 1 << 24;
        // Lines drawn whole are checked against `work_sig` first; the
        // border-only lines depend on the border colour alone.
        let paper_extra = (border_rgb as u64) << 32 | (mode_key | (flash as u32) << 16 | (scld as u32 & 0x38) << 13) as u64;
        let border_extra = (border_rgb as u64) << 32 | 1;
        let mut i = self.next;
        while i < end {
            let y = i / COLS;
            let k0 = i % COLS;
            let k1 = (end - y * COLS).min(COLS);
            let line = y.wrapping_sub(PAPER_Y);
            let (line_addr, bitmap_base, attr_base) = if line < 192 {
                let line_addr = ((line & 0xC0) << 5) | ((line & 0x07) << 8) | ((line & 0x38) << 2);
                let attr_base = match attr_mode {
                    0 => 0x1800 + (line >> 3) * 32,
                    1 => 0x3800 + (line >> 3) * 32,
                    _ => 0x2000 + line_addr,
                };
                (line_addr, bitmap_off + line_addr, attr_base)
            } else {
                (0, 0, 0)
            };
            let whole = k0 == 0 && k1 == COLS;
            let mut sig = NO_SIG;
            if whole {
                if line >= 192 {
                    sig.extra = border_extra;
                } else {
                    let (a, b) = if hires { (line_addr, 0x2000 + line_addr) } else { (bitmap_base, attr_base) };
                    sig.extra = paper_extra;
                    sig.bytes[..32].copy_from_slice(&screen[a..a + 32]);
                    sig.bytes[32..].copy_from_slice(&screen[b..b + 32]);
                }
                let w = &self.work_sig[y];
                if w.extra == sig.extra && w.bytes == sig.bytes {
                    // Exactly what this buffer's line already shows.
                    let d = &self.done_sig[y];
                    let same = (d.extra == w.extra && d.bytes == w.bytes)
                        || self.work_keys[y * COLS..(y + 1) * COLS] == self.done_keys[y * COLS..(y + 1) * COLS];
                    if !same {
                        self.work_changed[y / 64] |= 1 << (y % 64);
                    }
                    i = (y + 1) * COLS;
                    continue;
                }
            }
            let row_keys = &mut self.work_keys[y * COLS..(y + 1) * COLS];
            let prev_keys = &self.done_keys[y * COLS..(y + 1) * COLS];
            let row = &mut self.work[y * width..(y + 1) * width];
            let mut changed = false;
            let (p0, p1) = if line >= 192 {
                (k1, k1)
            } else {
                (k0.clamp(BORDER_COLS, BORDER_COLS + 32), k1.clamp(BORDER_COLS, BORDER_COLS + 32))
            };
            // Border columns before and after the paper.
            for k in (k0..p0).chain(p1.max(k0)..k1) {
                changed |= prev_keys[k] != border_rgb;
                if row_keys[k] != border_rgb {
                    row_keys[k] = border_rgb;
                    row[k * 8 * px..(k + 1) * 8 * px].fill(border_rgb);
                }
            }
            if p0 < p1 {
                for k in p0..p1 {
                    let cell = k - BORDER_COLS;
                    if hires {
                        // 16 pixels: the byte at 0x4000 then the one at 0x6000.
                        let bits = (screen[line_addr + cell] as u32) << 8 | screen[0x2000 + line_addr + cell] as u32;
                        let key = bits | (scld as u32 & 0x38) << 13 | mode_key;
                        changed |= prev_keys[k] != key;
                        if row_keys[k] == key {
                            continue;
                        }
                        row_keys[k] = key;
                        let diff = hires_ink ^ hires_paper;
                        for (j, p) in row[k * 8 * px..(k + 1) * 8 * px].iter_mut().enumerate() {
                            let set = 0u32.wrapping_sub((bits >> (15 - j)) & 1);
                            *p = hires_paper ^ (diff & set);
                        }
                        continue;
                    }
                    let bits = screen[bitmap_base + cell] as u32;
                    let attr = screen[attr_base + cell];
                    let flashing = attr & 0x80 != 0 && flash;
                    let key = bits | (attr as u32) << 8 | (flashing as u32) << 16 | mode_key;
                    changed |= prev_keys[k] != key;
                    if row_keys[k] == key {
                        continue;
                    }
                    row_keys[k] = key;
                    let (ink, paper) = if plus {
                        let clut = ((attr >> 6) as usize) * 16;
                        (
                            UlaPlus::rgb(ulaplus.palette[clut + (attr & 7) as usize]),
                            UlaPlus::rgb(ulaplus.palette[clut + 8 + ((attr >> 3) & 7) as usize]),
                        )
                    } else {
                        let bright = ((attr >> 3) & 8) as usize;
                        let ink = PALETTE[(attr & 7) as usize | bright];
                        let paper = PALETTE[((attr >> 3) & 7) as usize | bright];
                        if flashing { (paper, ink) } else { (ink, paper) }
                    };
                    let diff = ink ^ paper;
                    let out = &mut row[k * 8 * px..(k + 1) * 8 * px];
                    if px == 1 {
                        let out: &mut [u32; 8] = out.try_into().unwrap();
                        for (j, p) in out.iter_mut().enumerate() {
                            let set = 0u32.wrapping_sub((bits >> (7 - j)) & 1);
                            *p = paper ^ (diff & set);
                        }
                    } else {
                        for (j, pair) in out.chunks_exact_mut(px).enumerate() {
                            let set = 0u32.wrapping_sub((bits >> (7 - j)) & 1);
                            pair.fill(paper ^ (diff & set));
                        }
                    }
                }
            }
            if changed {
                self.work_changed[y / 64] |= 1 << (y % 64);
            }
            // A line drawn in pieces mixes moments: no signature for it.
            self.work_sig[y] = sig;
            i = y * COLS + k1;
        }
        self.next = end;
    }

    /// Finish the frame (draw what is left with the current state), publish
    /// it and start the next one.
    pub fn end_frame(&mut self, screen: &[u8], border: u8, ulaplus: &UlaPlus, scld: u8) {
        self.catch_up(u32::MAX, screen, border, ulaplus, scld);
        if !self.skip {
            std::mem::swap(&mut self.work, &mut self.done);
            std::mem::swap(&mut self.work_keys, &mut self.done_keys);
            std::mem::swap(&mut self.work_sig, &mut self.done_sig);
            self.done_changed = std::mem::take(&mut self.work_changed);
        }
        self.next = 0;
        self.flash_counter = self.flash_counter.wrapping_add(1);
    }

    /// Redraw the whole current state into the published frame (after a
    /// snapshot load, so the display is right before the first frame).
    /// Called between frames; the next frame is drawn from the start.
    pub fn redraw(&mut self, screen: &[u8], border: u8, ulaplus: &UlaPlus, scld: u8) {
        let skip = std::mem::replace(&mut self.skip, false);
        self.next = 0;
        self.draw_until(u32::MAX, screen, border, ulaplus, scld);
        self.done.copy_from_slice(&self.work);
        self.done_keys.copy_from_slice(&self.work_keys);
        self.done_sig.copy_from_slice(&self.work_sig);
        self.work_changed = [0; ROW_WORDS];
        self.done_changed = [!0; ROW_WORDS];
        self.next = 0;
        self.skip = skip;
    }
}
