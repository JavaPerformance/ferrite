//! The ZX Printer and the Alphacom 32.
//!
//! # Hardware model
//!
//! The ZX Printer burns the aluminium coating off its paper with one of two
//! styli on a belt; while the motor runs, a stylus sweeps across the paper,
//! the other comes round for the next line, and the paper feeds by one row
//! per sweep. An encoder disk on the motor gives a pulse per pixel column.
//! The Alphacom 32 is a thermal printer that presents the same interface
//! (software cannot tell them apart; only the timing differs here).
//!
//! Here the belt position counts encoder pulses: a sweep is
//! [`PrinterTiming::pulses_per_line`] pulses, the first 256 of which are on
//! the paper (pixels 0-255), the rest are the stylus changeover. Each pulse
//! takes [`PrinterTiming::pulse_t`] T-states (twice that in slow mode).
//!
//! Port 0xFB (the ZX Printer decodes only A2 low; the Alphacom 32 the full
//! low byte 0xFB):
//!
//! * read bit 0: encoder pulse (latched until the next write),
//! * read bit 6: 0 = printer present,
//! * read bit 7: stylus at the left edge of the paper (latched until the
//!   next write; also reads 1 while the stylus is powered),
//! * write bit 7: stylus power (1 = black), bit 2: motor off, bit 1: slow.
//!
//! A pixel is black if the first write after the encoder pulse that starts
//! it powered the stylus; with no write during its pulse it keeps the
//! stylus state it had (the ROM writes once per pulse, just after it). The
//! row is complete when the stylus leaves the paper; a row is fed for
//! every sweep while the motor runs, printed on or not (so a program too
//! slow to keep up leaves blank rows, as on the real thing).
//!
//! On machines with a Covox on port 0xFB the two are exclusive: the
//! printer's writes would also be samples for the DAC.

use crate::png;

/// Pixels per printed row.
pub const WIDTH: usize = 256;
/// Bytes per row in [`ZxPrinter::bitmap`].
pub const ROW_BYTES: usize = WIDTH / 8;

/// Which printer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PrinterModel {
    #[default]
    ZxPrinter,
    Alphacom32,
}

/// Belt timing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PrinterTiming {
    /// T-states per encoder pulse at normal speed.
    pub pulse_t: u32,
    /// Pulses per sweep (256 on the paper plus the changeover).
    pub pulses_per_line: u32,
}

impl PrinterTiming {
    /// ZX Printer: 800 T per pulse, 320 pulses per sweep: 73 ms a row,
    /// about 1.7 text lines (55 characters) a second.
    pub const ZX_PRINTER: PrinterTiming = PrinterTiming { pulse_t: 800, pulses_per_line: 320 };
    /// Alphacom 32: somewhat faster (exact speed not documented).
    pub const ALPHACOM_32: PrinterTiming = PrinterTiming { pulse_t: 600, pulses_per_line: 300 };
}

/// A ZX Printer or Alphacom 32, with the paper it has printed.
#[derive(Clone, Debug)]
pub struct ZxPrinter {
    model: PrinterModel,
    timing: PrinterTiming,
    // Outputs (last write).
    stylus: bool,
    motor: bool,
    slow: bool,
    // Belt.
    /// Pulse the stylus is in (0..pulses_per_line); 0-255 are on the paper.
    pulse: u32,
    /// T-states into that pulse.
    phase: u32,
    /// Time up to which the belt has been run.
    t: u64,
    /// The pixel under the stylus has been written in this pulse.
    decided: bool,
    // Latches.
    encoder: bool,
    paper_edge: bool,
    // Paper.
    row: [u8; ROW_BYTES],
    row_started: bool,
    paper: Vec<u8>,
}

impl ZxPrinter {
    pub fn new(model: PrinterModel) -> ZxPrinter {
        let timing = match model {
            PrinterModel::ZxPrinter => PrinterTiming::ZX_PRINTER,
            PrinterModel::Alphacom32 => PrinterTiming::ALPHACOM_32,
        };
        ZxPrinter {
            model,
            timing,
            stylus: false,
            motor: false,
            slow: false,
            // Parked just off the right edge, so the first row starts cleanly.
            pulse: WIDTH as u32,
            phase: 0,
            t: 0,
            decided: false,
            encoder: false,
            paper_edge: false,
            row: [0; ROW_BYTES],
            row_started: false,
            paper: Vec::new(),
        }
    }

    pub fn model(&self) -> PrinterModel {
        self.model
    }

    pub fn timing(&self) -> PrinterTiming {
        self.timing
    }

    /// Change the belt timing (e.g. for tests or a faster "turbo" printer).
    pub fn set_timing(&mut self, timing: PrinterTiming) {
        self.timing = PrinterTiming {
            pulse_t: timing.pulse_t.max(1),
            pulses_per_line: timing.pulses_per_line.max(WIDTH as u32 + 1),
        };
        self.pulse %= self.timing.pulses_per_line;
        self.phase = self.phase.min(self.timing.pulse_t - 1);
    }

    /// The printer answers this port: A2 low (ZX Printer), or exactly 0xFB
    /// in the low byte (Alphacom 32).
    pub fn decodes(&self, port: u16) -> bool {
        match self.model {
            PrinterModel::ZxPrinter => port & 0x04 == 0,
            PrinterModel::Alphacom32 => port as u8 == 0xFB,
        }
    }

    /// Reset (the printer has no reset line; the Spectrum's reset leaves it
    /// as it is apart from the outputs, which the ROM rewrites anyway).
    pub fn reset(&mut self, now: u64) {
        self.update(now);
        self.motor = false;
        self.stylus = false;
        self.slow = false;
    }

    /// The machine's clock jumped (state restored): carry on from `now`
    /// with the belt where it is.
    pub fn rebase(&mut self, now: u64) {
        self.t = now;
    }

    fn period(&self) -> u32 {
        if self.slow { 2 * self.timing.pulse_t } else { self.timing.pulse_t }
    }

    fn set_pixel(&mut self, x: u32, black: bool) {
        let x = x as usize;
        if x < WIDTH {
            let mask = 0x80u8 >> (x & 7);
            if black {
                self.row[x / 8] |= mask;
            } else {
                self.row[x / 8] &= !mask;
            }
        }
    }

    /// Run the belt up to `now`.
    pub fn update(&mut self, now: u64) {
        if now <= self.t {
            return;
        }
        let mut dt = now - self.t;
        self.t = now;
        if !self.motor {
            return;
        }
        let period = self.period() as u64;
        let line = self.timing.pulses_per_line as u64;
        // Pulse by pulse to the end of this sweep, then whole sweeps at once
        // (nothing is written meanwhile, so each is a row of the stylus
        // state), then pulse by pulse again.
        let to_sweep_end = (line - self.pulse as u64) * period - self.phase as u64;
        if dt >= to_sweep_end + 2 * line * period {
            while self.pulse != 0 {
                self.next_pulse();
            }
            dt -= to_sweep_end;
            self.phase = 0;
            let sweeps = dt / (line * period) - 1;
            let fill = if self.stylus { 0xFF } else { 0x00 };
            self.paper.extend(std::iter::repeat_n(fill, sweeps as usize * ROW_BYTES));
            dt -= sweeps * line * period;
        }
        while self.phase as u64 + dt >= period {
            dt -= period - self.phase as u64;
            self.phase = 0;
            self.next_pulse();
        }
        self.phase += dt as u32;
    }

    /// The encoder pulse that ends the current pulse arrives.
    fn next_pulse(&mut self) {
        if !self.decided {
            let s = self.stylus;
            self.set_pixel(self.pulse, s);
        }
        self.decided = false;
        self.encoder = true;
        self.pulse += 1;
        if self.pulse == WIDTH as u32 {
            // Off the paper: the row is done and the paper moves on.
            self.paper.extend_from_slice(&self.row);
            self.row = [0; ROW_BYTES];
            self.row_started = false;
        }
        if self.pulse >= self.timing.pulses_per_line {
            self.pulse = 0;
            self.paper_edge = true;
            self.row_started = true;
        }
    }

    /// Read port 0xFB at `now`.
    pub fn read(&mut self, now: u64) -> u8 {
        self.update(now);
        let mut v = 0x3E; // bits 1-5 not driven; bit 6 = 0: present
        v |= self.encoder as u8;
        v |= ((self.paper_edge || self.stylus) as u8) << 7;
        v
    }

    /// Write port 0xFB at `now`.
    pub fn write(&mut self, value: u8, now: u64) {
        self.update(now);
        let stylus = value & 0x80 != 0;
        if !self.decided && self.pulse < WIDTH as u32 {
            self.set_pixel(self.pulse, stylus);
            self.decided = true;
        }
        self.stylus = stylus;
        self.motor = value & 0x04 == 0;
        let slow = value & 0x02 != 0;
        if slow != self.slow {
            // Keep the position within the pulse when the speed changes.
            let old = self.period() as u64;
            self.slow = slow;
            self.phase = (self.phase as u64 * self.period() as u64 / old) as u32;
        }
        self.encoder = false;
        self.paper_edge = false;
    }

    /// Feed `rows` blank rows (the FEED button).
    pub fn feed(&mut self, rows: usize) {
        self.paper.extend(std::iter::repeat_n(0, rows * ROW_BYTES));
    }

    /// Rows printed (fed) so far, including one the stylus is still on.
    pub fn rows(&self) -> usize {
        self.paper.len() / ROW_BYTES + self.row_started as usize
    }

    /// The paper: `rows()` rows of 32 bytes, bit 7 of byte 0 is the leftmost
    /// pixel, 1 = black. A row the stylus is still on (or stopped on) is
    /// included.
    pub fn bitmap(&self) -> Vec<u8> {
        let mut out = self.paper.clone();
        if self.row_started {
            out.extend_from_slice(&self.row);
        }
        out
    }

    /// Pixel at (x, y) of the paper.
    pub fn pixel(&self, x: usize, y: usize) -> bool {
        let rows = self.paper.len() / ROW_BYTES;
        let byte = if y < rows {
            self.paper[y * ROW_BYTES + x / 8]
        } else if y == rows && self.row_started {
            self.row[x / 8]
        } else {
            0
        };
        x < WIDTH && byte & (0x80 >> (x & 7)) != 0
    }

    /// Tear off the paper: returns [`bitmap`](Self::bitmap) and starts a
    /// new, empty one.
    pub fn take_paper(&mut self) -> Vec<u8> {
        let out = self.bitmap();
        self.paper.clear();
        self.row = [0; ROW_BYTES];
        self.row_started = false;
        out
    }

    /// The paper as a 1-bit PNG (black ink on white).
    pub fn to_png(&self) -> Vec<u8> {
        png::encode_1bit(&self.bitmap(), WIDTH, self.rows())
    }

    /// The paper as a PBM image (P4).
    pub fn to_pbm(&self) -> Vec<u8> {
        let mut out = format!("P4\n{WIDTH} {}\n", self.rows()).into_bytes();
        out.extend(self.bitmap());
        out
    }

    /// Paper and ink colours a frontend may use (0xRRGGBB): silver and grey
    /// for the ZX Printer's metallised paper, white and black for thermal.
    pub fn colours(&self) -> (u32, u32) {
        match self.model {
            PrinterModel::ZxPrinter => (0xD8D8D8, 0x303038),
            PrinterModel::Alphacom32 => (0xF4F4EC, 0x101010),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The 48K ROM's COPY-LINE protocol, for one row of 32 bytes.
    fn copy_line(p: &mut ZxPrinter, now: &mut u64, row: &[u8; 32], slow: bool) {
        let motor = if slow { 2 } else { 0 };
        p.write(motor, *now);
        // Wait for the left edge (polling with a BREAK check, ~70 T a loop).
        loop {
            *now += 70;
            let v = p.read(*now);
            assert_eq!(v & 0x40, 0);
            if v & 0x80 != 0 {
                break;
            }
        }
        for &byte in row {
            *now += 30;
            for bit in 0..8 {
                *now += 24;
                loop {
                    *now += 22;
                    if p.read(*now) & 1 != 0 {
                        break;
                    }
                }
                *now += 4;
                let ink = byte << bit & 0x80;
                p.write(ink | motor, *now);
                *now += 13;
            }
        }
        *now += 150;
    }

    fn pattern(r: usize) -> [u8; 32] {
        std::array::from_fn(|i| ((r * 37 + i * 11) as u8).rotate_left(r as u32 % 8) ^ 0x5A)
    }

    #[test]
    fn copy_protocol_prints_rows() {
        for model in [PrinterModel::ZxPrinter, PrinterModel::Alphacom32] {
            let mut p = ZxPrinter::new(model);
            let mut now = 1000;
            let n = 12;
            for r in 0..n {
                copy_line(&mut p, &mut now, &pattern(r), n - r < 3);
            }
            p.write(0x04, now); // motor off
            assert_eq!(p.rows(), n, "{model:?}");
            let bm = p.bitmap();
            for r in 0..n {
                assert_eq!(&bm[r * 32..r * 32 + 32], &pattern(r), "{model:?} row {r}");
            }
            // Printing again later continues on the next row.
            now += 10_000_000;
            copy_line(&mut p, &mut now, &[0xFF; 32], false);
            p.write(0x04, now);
            assert_eq!(p.rows(), n + 1);
            assert!(p.pixel(255, n) && p.pixel(0, n) && !p.pixel(0, n + 1));
        }
    }

    #[test]
    fn slow_cpu_leaves_blank_rows_and_motor_feeds_paper() {
        let mut p = ZxPrinter::new(PrinterModel::ZxPrinter);
        let sweep = 800 * 320;
        p.write(0, 0);
        p.update(10 * sweep);
        p.write(4, 10 * sweep);
        assert_eq!(p.rows(), 10);
        assert!(p.bitmap().iter().all(|&b| b == 0));
        p.feed(3);
        assert_eq!(p.rows(), 13);
    }

    #[test]
    fn latches_and_ports() {
        let mut p = ZxPrinter::new(PrinterModel::ZxPrinter);
        assert!(p.decodes(0x00FB) && p.decodes(0x12FB) && p.decodes(0x00F3) && !p.decodes(0x00FE));
        assert!(!ZxPrinter::new(PrinterModel::Alphacom32).decodes(0x00F3));
        assert_eq!(p.read(0) & 0xC1, 0, "idle: no pulse, no edge, present");
        p.write(0x80, 10);
        assert_eq!(p.read(20) & 0x80, 0x80, "the stylus powered reads as paper");
        p.write(0x00, 30);
        // Motor on: a pulse every 800 T sets bit 0 until the next write.
        assert_eq!(p.read(500) & 1, 0);
        assert_eq!(p.read(900) & 1, 1);
        assert_eq!(p.read(1200) & 1, 1);
        p.write(0x00, 1300);
        assert_eq!(p.read(1400) & 1, 0);
        // The left edge comes after the changeover (64 pulses from the
        // parked position; the motor started at 10).
        let edge = 10 + 64 * 800;
        assert_eq!(p.read(edge - 10) & 0x80, 0);
        assert_eq!(p.read(edge + 10) & 0x80, 0x80);
    }

    #[test]
    fn exports() {
        let mut p = ZxPrinter::new(PrinterModel::ZxPrinter);
        let mut now = 0;
        copy_line(&mut p, &mut now, &[0xF0; 32], false);
        p.write(4, now);
        let pbm = p.to_pbm();
        assert!(pbm.starts_with(b"P4\n256 1\n"));
        assert_eq!(pbm.len(), 9 + 32);
        let png = p.to_png();
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        assert_eq!(p.take_paper().len(), 32);
        assert_eq!(p.rows(), 0);
    }
}
