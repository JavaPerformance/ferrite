//! The far end of the Interface 1 RS232 port: a UART that decodes what the
//! Spectrum bit-bangs, and one that sends queued bytes when the Spectrum
//! raises CTS.
//!
//! The Interface 1 ROM does all the serial timing in software (delay loops
//! of `26 * (BAUD + 2)` T-states per bit, BAUD being the system variable
//! FORMAT "b";n sets), so the line is just a level that changes at OUT
//! instructions. Both directions are evaluated lazily from those change
//! times, in CPU T-states: there is nothing to clock between accesses.
//!
//! Levels: `true` is mark (idle, stop bit, logic 1), `false` is space
//! (start bit, logic 0). Frames are 8 data bits, LSB first, no parity; the
//! ROM sends two stop bits and this receiver needs one.

use std::collections::VecDeque;

/// Serial line settings of the far end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SerialConfig {
    /// Bits per second (the IF1 default is 9600; FORMAT "b";n changes the
    /// Spectrum side, so set both the same).
    pub baud: u32,
    /// CPU clock in Hz, to turn the baud rate into T-states.
    pub cpu_hz: u32,
    /// Stop bits the far end sends (1 or 2).
    pub stop_bits: u8,
}

impl Default for SerialConfig {
    fn default() -> Self {
        SerialConfig { baud: 9600, cpu_hz: 3_500_000, stop_bits: 1 }
    }
}

impl SerialConfig {
    /// Time from the start of a frame to the middle of bit `i` (0 = start bit).
    fn mid(&self, i: u64) -> u64 {
        ((2 * i + 1) * self.cpu_hz as u64) / (2 * self.baud.max(1) as u64)
    }

    /// Bit index at `dt` T-states after the start of a frame.
    fn bit_at(&self, dt: u64) -> u64 {
        dt * self.baud.max(1) as u64 / self.cpu_hz as u64
    }
}

/// Receives what the Spectrum transmits.
#[derive(Clone, Debug)]
struct Receiver {
    line: bool,
    /// Start time of the frame being received and the bits so far.
    frame: Option<(u64, u8, u16)>,
    out: Vec<u8>,
    framing_errors: u64,
}

impl Receiver {
    fn new() -> Self {
        Receiver { line: true, frame: None, out: Vec::new(), framing_errors: 0 }
    }

    /// Take every sample due before `now` (the line has been `self.line`
    /// since the last change).
    fn catch_up(&mut self, cfg: &SerialConfig, now: u64) {
        while let Some((start, n, bits)) = self.frame {
            let at = start + cfg.mid(n as u64);
            if at >= now {
                break;
            }
            let level = self.line;
            match n {
                // Middle of the start bit: still space, or it was a glitch.
                0 if level => self.frame = None,
                0 => self.frame = Some((start, 1, 0)),
                1..=8 => self.frame = Some((start, n + 1, bits | (level as u16) << (n - 1))),
                _ => {
                    if !level {
                        self.framing_errors += 1;
                    }
                    self.out.push(bits as u8);
                    self.frame = None;
                }
            }
        }
    }

    fn set_line(&mut self, cfg: &SerialConfig, now: u64, level: bool) {
        self.catch_up(cfg, now);
        if level != self.line {
            if self.line && !level && self.frame.is_none() {
                self.frame = Some((now, 0, 0));
            }
            self.line = level;
        }
    }
}

/// Sends queued bytes to the Spectrum.
#[derive(Clone, Debug)]
struct Sender {
    queue: VecDeque<u8>,
    /// Byte on the line and the time its start bit began.
    current: Option<(u8, u64)>,
    cts: bool,
}

impl Sender {
    fn new() -> Self {
        Sender { queue: VecDeque::new(), current: None, cts: false }
    }

    fn frame_bits(cfg: &SerialConfig) -> u64 {
        9 + cfg.stop_bits.clamp(1, 2) as u64
    }

    /// Finish frames that ended before `now`; a new one starts right away
    /// while CTS is high (the ROM drops CTS early, so at most one more byte
    /// follows, which it is ready for).
    fn catch_up(&mut self, cfg: &SerialConfig, now: u64) {
        while let Some((_, start)) = self.current {
            let end = start + Self::frame_bits(cfg) * cfg.cpu_hz as u64 / cfg.baud.max(1) as u64;
            if end > now {
                break;
            }
            self.current = match self.queue.front() {
                Some(_) if self.cts => Some((self.queue.pop_front().unwrap(), end)),
                _ => None,
            };
        }
    }

    fn set_cts(&mut self, cfg: &SerialConfig, now: u64, cts: bool) {
        self.catch_up(cfg, now);
        self.cts = cts;
        if cts
            && self.current.is_none()
            && let Some(b) = self.queue.pop_front()
        {
            self.current = Some((b, now));
        }
    }

    fn level(&mut self, cfg: &SerialConfig, now: u64) -> bool {
        self.catch_up(cfg, now);
        match self.current {
            Some((b, start)) => match cfg.bit_at(now - start) {
                0 => false,
                k @ 1..=8 => b >> (k - 1) & 1 != 0,
                _ => true,
            },
            None => true,
        }
    }
}

/// The device on the other end of the RS232 cable.
#[derive(Clone, Debug)]
pub struct Rs232 {
    cfg: SerialConfig,
    rx: Receiver,
    tx: Sender,
    /// DTR into the Interface 1: the far end is ready to receive.
    ready: bool,
    /// `take_text` ended on a CR (a following LF is part of it).
    after_cr: bool,
}

impl Default for Rs232 {
    fn default() -> Self {
        Rs232::new(SerialConfig::default())
    }
}

impl Rs232 {
    pub fn new(cfg: SerialConfig) -> Rs232 {
        Rs232 { cfg, rx: Receiver::new(), tx: Sender::new(), ready: true, after_cr: false }
    }

    pub fn config(&self) -> SerialConfig {
        self.cfg
    }

    pub fn set_config(&mut self, cfg: SerialConfig) {
        self.cfg = cfg;
    }

    /// Queue bytes for the Spectrum to receive (INPUT #, INKEY$ #, LOAD *"b").
    pub fn send(&mut self, bytes: &[u8]) {
        self.tx.queue.extend(bytes);
    }

    /// Bytes queued and not yet started.
    pub fn pending(&self) -> usize {
        self.tx.queue.len()
    }

    /// Bytes the Spectrum has transmitted so far (call
    /// [`Interface1::update`](crate::Interface1::update) first so that the
    /// last frame's stop bit has been sampled).
    pub fn take_output(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.rx.out)
    }

    /// [`take_output`](Self::take_output) as text, for a terminal or a
    /// printer log: CR LF, CR and LF become `'\n'`, other control codes are
    /// dropped, bytes 0x80-0xFF are taken as Latin-1.
    pub fn take_text(&mut self) -> String {
        let mut text = String::new();
        for b in self.take_output() {
            let after_cr = std::mem::replace(&mut self.after_cr, b == b'\r');
            match b {
                b'\n' if after_cr => {}
                b'\r' | b'\n' => text.push('\n'),
                0x20..=0x7E | 0x80..=0xFF => text.push(b as char),
                _ => {}
            }
        }
        text
    }

    /// Received bytes without taking them.
    pub fn output(&self) -> &[u8] {
        &self.rx.out
    }

    /// Frames whose stop bit was not a mark.
    pub fn framing_errors(&self) -> u64 {
        self.rx.framing_errors
    }

    /// DTR (the far end is ready). With DTR low the ROM waits before each
    /// byte it sends (BREAK gets out).
    pub fn set_ready(&mut self, ready: bool) {
        self.ready = ready;
    }

    pub fn ready(&self) -> bool {
        self.ready
    }

    // Called by the Interface 1.

    pub(crate) fn set_line(&mut self, now: u64, mark: bool) {
        self.rx.set_line(&self.cfg, now, mark);
    }

    pub(crate) fn set_cts(&mut self, now: u64, cts: bool) {
        self.tx.set_cts(&self.cfg, now, cts);
    }

    /// The level the far end drives into the Spectrum at `now` (true = mark).
    pub(crate) fn line_in(&mut self, now: u64) -> bool {
        self.tx.level(&self.cfg, now)
    }

    pub(crate) fn update(&mut self, now: u64) {
        self.rx.catch_up(&self.cfg, now);
        self.tx.catch_up(&self.cfg, now);
    }

    /// The clock jumped: abandon frames in progress (a byte being sent to
    /// the Spectrum is sent again).
    pub(crate) fn rebase(&mut self) {
        self.rx.frame = None;
        if let Some((b, _)) = self.tx.current.take() {
            self.tx.queue.push_front(b);
        }
    }

    pub(crate) fn reset(&mut self) {
        self.rx.frame = None;
        self.rx.line = true;
        self.tx.current = None;
        self.tx.cts = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Bit-bang a byte the way the IF1 ROM does (start, 8 data, 2 stop).
    fn send_byte(r: &mut Rs232, t: &mut u64, bit_t: u64, b: u8) {
        let mut levels = vec![false];
        levels.extend((0..8).map(|i| b >> i & 1 != 0));
        levels.extend([true, true]);
        for l in levels {
            r.set_line(*t, l);
            *t += bit_t;
        }
    }

    #[test]
    fn receives_bit_banged_bytes() {
        let mut r = Rs232::default();
        // The ROM's bit time at 9600 baud: 26 * (BAUD + 2), BAUD = 12.
        let bit_t = 26 * 14;
        let mut t = 1000;
        // A glitch shorter than half a bit is not a start bit.
        r.set_line(t, false);
        r.set_line(t + 18, true);
        t += 5000;
        for &b in b"Hi\r\n\x00\xFF" {
            send_byte(&mut r, &mut t, bit_t, b);
        }
        r.update(t + 10_000);
        assert_eq!(r.take_output(), b"Hi\r\n\x00\xFF");
        assert_eq!(r.framing_errors(), 0);
        // As text, with a CR LF split across two calls.
        for &b in b"10 PRINT\r" {
            send_byte(&mut r, &mut t, bit_t, b);
        }
        r.update(t + 10_000);
        assert_eq!(r.take_text(), "10 PRINT\n");
        for &b in b"\n\x01OK\r\r" {
            send_byte(&mut r, &mut t, bit_t, b);
        }
        r.update(t + 10_000);
        assert_eq!(r.take_text(), "OK\n\n");
    }

    #[test]
    fn sends_only_while_cts() {
        let cfg = SerialConfig { baud: 9600, cpu_hz: 3_500_000, stop_bits: 1 };
        let mut r = Rs232::new(cfg);
        r.send(&[0x41, 0x42]);
        assert!(r.line_in(0));
        r.set_cts(1000, true);
        let bit = 3_500_000 / 9600;
        // Start bit, then 0x41 = 1000 0010 LSB first: 1,0,0,0,0,0,1,0, stop.
        let want = [false, true, false, false, false, false, false, true, false, true];
        for (i, &w) in want.iter().enumerate() {
            assert_eq!(r.line_in(1000 + i as u64 * bit + bit / 2), w, "bit {i}");
        }
        // CTS dropped during the first byte: the second one does not start.
        r.set_cts(1000 + 9 * bit, false);
        assert!(r.line_in(1000 + 12 * bit));
        assert!(r.line_in(1000 + 20 * bit));
        assert_eq!(r.pending(), 1);
        // CTS again: it starts at once.
        r.set_cts(100_000, true);
        assert!(!r.line_in(100_000 + bit / 2));
        // 0x42 = 0100 0010: bit 0 space, bit 1 mark.
        assert!(!r.line_in(100_000 + bit + bit / 2));
        assert!(r.line_in(100_000 + 2 * bit + bit / 2));
    }
}
