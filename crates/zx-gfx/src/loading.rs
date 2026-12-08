//! A loading screen as the Spectrum loads it (U5.1): the tape of a
//! `LOAD ""SCREEN$` (a BASIC loader, the SCREEN$ header and its 6912-byte
//! block, all at the ROM's standard speed) and a faithful simulation of
//! that load: which bytes are in memory at a given T-state, the border
//! stripes the ROM's edge loop draws (red/cyan on the pilot tone,
//! blue/yellow on the data) and the picture of each 50 Hz frame.
//!
//! The ROM loads the block into 0x4000 upwards, so the bitmap fills in its
//! memory order (thirds; within a third the first pixel line of each of
//! the 8 character rows, then the second line of each...) and the
//! attributes arrive last, row by row. Timings are the ROM's (pilot pulse
//! 2,168 T; 8,063 pulses before a header, 3,223 before data; sync 667 and
//! 735 T; a 0 bit two pulses of 855 T, a 1 bit two of 1,710 T), so the
//! simulation takes as long as the real load of this very picture. The
//! emulator's own tape loading is checked against it in
//! `tests/loading.rs` (the same bytes in the same order, the same time).

use crate::image::Image;
use crate::palette::PALETTE;
use crate::screen::{offset_to_xy, Screen, ATTR_SIZE, BITMAP_SIZE, SCR_SIZE};

/// T-states of one pilot pulse.
pub const PILOT: u32 = 2168;
/// Pilot pulses before a header block / a data block.
pub const PILOT_HEADER: u32 = 8063;
pub const PILOT_DATA: u32 = 3223;
pub const SYNC1: u32 = 667;
pub const SYNC2: u32 = 735;
/// One pulse of a 0 bit / a 1 bit (a bit is two pulses).
pub const ZERO: u32 = 855;
pub const ONE: u32 = 1710;
/// T-states of a 48K frame and of a scan line.
pub const FRAME_T: u64 = 69_888;
pub const LINE_T: u64 = 224;
/// The pause after the header (1 s at 3.5 MHz).
pub const PAUSE_T: u64 = 3_500_000;
/// The first line of the picture (after the top border) in a 48K frame.
const FIRST_LINE_T: u64 = 14_336;

/// A tape block: length, flag, data, checksum (TAP format).
pub fn tap_block(flag: u8, data: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(data.len() + 4);
    v.extend_from_slice(&((data.len() + 2) as u16).to_le_bytes());
    v.push(flag);
    v.extend_from_slice(data);
    v.push(data.iter().fold(flag, |a, b| a ^ b));
    v
}

/// A ROM header (17 bytes): type (0 program, 3 bytes), name padded to 10,
/// length, parameter 1 and 2.
pub fn header(kind: u8, name: &str, len: u16, p1: u16, p2: u16) -> Vec<u8> {
    let mut h = vec![kind];
    let mut n: Vec<u8> = name.bytes().filter(|b| (32..127).contains(b)).take(10).collect();
    n.resize(10, b' ');
    h.extend_from_slice(&n);
    h.extend_from_slice(&len.to_le_bytes());
    h.extend_from_slice(&p1.to_le_bytes());
    h.extend_from_slice(&p2.to_le_bytes());
    h
}

/// `10 LOAD ""SCREEN$` and `20 PAUSE 0` (tokenised; auto-run at line 10).
pub fn loader_program() -> Vec<u8> {
    let mut p = Vec::new();
    let mut line = |n: u16, body: &[u8]| {
        p.extend_from_slice(&n.to_be_bytes());
        p.extend_from_slice(&((body.len() + 1) as u16).to_le_bytes());
        p.extend_from_slice(body);
        p.push(0x0D);
    };
    // LOAD "" SCREEN$
    line(10, &[0xEF, b'"', b'"', 0xAA]);
    // PAUSE 0 (the number with its hidden 5-byte form)
    line(20, &[0xF2, b'0', 0x0E, 0, 0, 0, 0, 0]);
    p
}

/// A TAP that loads `scr` (6912 bytes) as a loading screen: the loader
/// program, then the SCREEN$ header and block.
pub fn screen_tap(name: &str, scr: &[u8]) -> Vec<u8> {
    let prog = loader_program();
    let mut t = tap_block(0x00, &header(0, "loader", prog.len() as u16, 10, prog.len() as u16));
    t.extend(tap_block(0xFF, &prog));
    t.extend(tap_block(0x00, &header(3, name, SCR_SIZE as u16, 0x4000, 0x8000)));
    t.extend(tap_block(0xFF, &scr[..SCR_SIZE.min(scr.len())]));
    t
}

/// What the tape is doing (the border colours the ROM shows for it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Pilot tone and sync: red and cyan stripes.
    Pilot,
    /// Data bits: blue and yellow stripes.
    Data,
    /// The pause between blocks: the border as BORDER left it.
    Pause,
}

impl Phase {
    /// The border colour (0-7) at this level of the signal.
    pub fn border(self, level: bool) -> u8 {
        match self {
            Phase::Pilot => {
                if level {
                    5
                } else {
                    2
                }
            }
            Phase::Data => {
                if level {
                    6
                } else {
                    1
                }
            }
            Phase::Pause => 7,
        }
    }
}

/// The load of one SCREEN$ from its header on: every pulse's end time.
#[derive(Clone, Debug)]
pub struct Loading {
    /// End time (T from the header's pilot) of each pulse, increasing.
    ends: Vec<u64>,
    /// The phase of each pulse.
    phases: Vec<Phase>,
    /// When each byte of the screen (0..6912) is in memory.
    byte_done: Vec<u64>,
    /// When the data block's pilot starts.
    data_start: u64,
    total: u64,
}

impl Loading {
    /// The header block (19 bytes on tape), a pause, then the data block
    /// (flag, 6912 bytes, checksum).
    pub fn new(name: &str, scr: &[u8]) -> Loading {
        let mut l = Loading { ends: Vec::new(), phases: Vec::new(), byte_done: Vec::with_capacity(SCR_SIZE), data_start: 0, total: 0 };
        let mut t = 0u64;
        let push = |l: &mut Loading, t: &mut u64, len: u64, ph: Phase| {
            *t += len;
            l.ends.push(*t);
            l.phases.push(ph);
        };
        let block = |l: &mut Loading, t: &mut u64, pilot: u32, bytes: &[u8], record: bool| {
            for _ in 0..pilot {
                push(l, t, PILOT as u64, Phase::Pilot);
            }
            push(l, t, SYNC1 as u64, Phase::Pilot);
            push(l, t, SYNC2 as u64, Phase::Pilot);
            for (i, &b) in bytes.iter().enumerate() {
                for bit in (0..8).rev() {
                    let p = if b >> bit & 1 == 1 { ONE } else { ZERO } as u64;
                    push(l, t, p, Phase::Data);
                    push(l, t, p, Phase::Data);
                }
                // The flag (first) and checksum (last) bytes are not stored.
                if record && (1..=SCR_SIZE).contains(&i) {
                    l.byte_done.push(*t);
                }
            }
        };
        let h = header(3, name, SCR_SIZE as u16, 0x4000, 0x8000);
        let mut hb = vec![0x00];
        hb.extend_from_slice(&h);
        hb.push(h.iter().fold(0, |a, b| a ^ b));
        block(&mut l, &mut t, PILOT_HEADER, &hb, false);
        push(&mut l, &mut t, PAUSE_T, Phase::Pause);
        l.data_start = t;
        let mut data = vec![0xFF];
        let mut scr6912 = scr[..SCR_SIZE.min(scr.len())].to_vec();
        scr6912.resize(SCR_SIZE, 0);
        data.extend_from_slice(&scr6912);
        data.push(scr6912.iter().fold(0xFF, |a, b| a ^ b));
        block(&mut l, &mut t, PILOT_DATA, &data, true);
        l.total = t;
        l
    }

    /// The whole load (T-states, at 3.5 MHz: / 3,500,000 for seconds).
    pub fn total_t(&self) -> u64 {
        self.total
    }

    /// When the data block's pilot tone starts.
    pub fn data_start_t(&self) -> u64 {
        self.data_start
    }

    /// When screen byte `i` is in memory.
    pub fn byte_time(&self, i: usize) -> Option<u64> {
        self.byte_done.get(i).copied()
    }

    /// Screen bytes in memory at time `t` (0..=6912).
    pub fn bytes_at(&self, t: u64) -> usize {
        self.byte_done.partition_point(|&d| d <= t)
    }

    /// The signal's phase and level at time `t` (None after the end).
    pub fn signal_at(&self, t: u64) -> Option<(Phase, bool)> {
        let i = self.ends.partition_point(|&e| e <= t);
        (i < self.ends.len()).then(|| (self.phases[i], i % 2 == 1))
    }

    /// The border colour at time `t`.
    pub fn border_at(&self, t: u64) -> u8 {
        self.signal_at(t).map_or(7, |(p, l)| p.border(l))
    }

    /// The 6912 bytes in memory at time `t`: the picture's first bytes, the
    /// rest still `before` (what was on the screen: CLS leaves 0 pixels
    /// and attributes 0x38).
    pub fn memory_at(&self, t: u64, scr: &[u8], before: &[u8]) -> Vec<u8> {
        let n = self.bytes_at(t).min(scr.len());
        let mut m = before[..SCR_SIZE].to_vec();
        m[..n].copy_from_slice(&scr[..n]);
        m
    }

    /// The frame that starts at `t0` as a TV shows it: the screen with a
    /// border of `bw` pixels left and right and `bh` above and below, the
    /// border colour taken where the beam is at each 8-pixel step (so
    /// stripes run across lines as on the real machine).
    pub fn frame(&self, t0: u64, scr: &[u8], before: &[u8], bw: usize, bh: usize) -> Image {
        let mem = self.memory_at(t0 + FIRST_LINE_T, scr, before);
        let screen = Screen::from_scr(&mem).expect("6912 bytes");
        let pic = screen.render(false);
        let (w, h) = (256 + 2 * bw, 192 + 2 * bh);
        let mut img = Image::new(w, h);
        // The pulse index walks forward with the beam.
        let mut i = self.ends.partition_point(|&e| e <= t0);
        for row in 0..h {
            let line = row as i64 - bh as i64;
            let line_t = (t0 + FIRST_LINE_T) as i64 + line * LINE_T as i64;
            for x0 in (0..w).step_by(8) {
                let inside = row >= bh && row < bh + 192 && x0 >= bw && x0 < bw + 256;
                let c = if inside {
                    None
                } else {
                    let t = (line_t + (x0 as i64 - bw as i64) / 2).max(0) as u64;
                    while i < self.ends.len() && self.ends[i] <= t {
                        i += 1;
                    }
                    let colour = if i < self.ends.len() { self.phases[i].border(i % 2 == 1) } else { 7 };
                    Some(PALETTE[colour as usize])
                };
                for x in x0..(x0 + 8).min(w) {
                    let px = match c {
                        Some(rgb) => [rgb[0], rgb[1], rgb[2], 255],
                        None => pic.get(x - bw, row - bh),
                    };
                    img.set(x, row, px);
                }
            }
        }
        img
    }
}

/// Where each byte of a SCREEN$ lands, in the order it loads: bitmap bytes
/// as (byte column, pixel line), then attributes as (column, character
/// row + 192) so callers can tell them apart.
pub fn load_order() -> impl Iterator<Item = (usize, usize)> {
    (0..BITMAP_SIZE).map(offset_to_xy).chain((0..ATTR_SIZE).map(|i| (i % 32, 192 + i / 32)))
}

/// The pixel lines in the order they load (each line's 32 bytes in a row).
pub fn line_order() -> Vec<usize> {
    (0..BITMAP_SIZE).step_by(32).map(|o| offset_to_xy(o).1).collect()
}

/// The memory a `CLS` leaves (black ink on white paper, no pixels).
pub fn cls_memory() -> Vec<u8> {
    let mut m = vec![0u8; SCR_SIZE];
    m[BITMAP_SIZE..].fill(0x38);
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_load_in_memory_order() {
        let o = line_order();
        assert_eq!(o.len(), 192);
        // The first pixel line of each character row of the top third,
        // then their second lines...
        assert_eq!(&o[..10], &[0, 8, 16, 24, 32, 40, 48, 56, 1, 9]);
        // ... the third's last line, then the middle third.
        assert_eq!(o[63], 63);
        assert_eq!(o[64], 64);
        assert_eq!(o[128], 128);
        // Every line exactly once.
        let mut s = o.clone();
        s.sort();
        assert_eq!(s, (0..192).collect::<Vec<_>>());
        // Attributes after the bitmap, row by row.
        let all: Vec<_> = load_order().collect();
        assert_eq!(all.len(), 6912);
        assert_eq!(all[6144], (0, 192));
        assert_eq!(all[6144 + 33], (1, 193));
    }

    #[test]
    fn tape_blocks_and_timing() {
        let mut scr = vec![0u8; 6912];
        scr[0] = 0xFF;
        let tap = screen_tap("title", &scr);
        // Four blocks: header (19+2), program, header, data (6914+2).
        let prog = loader_program();
        assert_eq!(tap.len(), 21 + prog.len() + 4 + 21 + 6916);
        let data = &tap[tap.len() - 6916..];
        assert_eq!(u16::from_le_bytes([data[0], data[1]]), 6914);
        assert_eq!(data[2], 0xFF);
        assert_eq!(data[data.len() - 1], 0xFF ^ 0xFF);
        let l = Loading::new("title", &scr);
        // The header: 8063 pilot pulses, sync, 19 bytes.
        assert!(l.data_start_t() > PILOT_HEADER as u64 * PILOT as u64 + PAUSE_T);
        // Byte 0 (0xFF: eight 1 bits) takes 8 x 2 x 1710 T after the flag.
        let flag = 16 * ONE as u64; // the flag 0xFF
        let start = l.data_start_t() + PILOT_DATA as u64 * PILOT as u64 + (SYNC1 + SYNC2) as u64;
        assert_eq!(l.byte_time(0), Some(start + flag + 16 * ONE as u64));
        assert_eq!(l.byte_time(1), Some(start + flag + 16 * ONE as u64 + 16 * ZERO as u64));
        assert_eq!(l.bytes_at(start), 0);
        assert_eq!(l.bytes_at(l.total_t()), 6912);
        // Border: red/cyan on the pilot, blue/yellow on data.
        assert!([2, 5].contains(&l.border_at(1000)));
        assert!([1, 6].contains(&l.border_at(start + flag + 10)));
        assert_eq!(l.border_at(l.data_start_t() - 10), 7);
        // A frame mid-load shows the loaded bytes and stripes.
        let mid = l.byte_time(3000).unwrap();
        let f = l.frame(mid, &scr, &cls_memory(), 32, 24);
        assert_eq!((f.width, f.height), (320, 240));
        let m = l.memory_at(mid, &scr, &cls_memory());
        assert_eq!(&m[..3000], &scr[..3000]);
        assert_eq!(m[6144], 0x38);
    }
}
