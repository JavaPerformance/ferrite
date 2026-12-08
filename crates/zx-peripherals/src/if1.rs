//! The Sinclair ZX Interface 1: ROM paging, microdrive controller, RS232.
//!
//! # ROM paging
//!
//! The 8 KB ROM (edition 1 or 2, supplied by the user) replaces the Spectrum
//! ROM in 0x0000-0x3FFF (mirrored: A13 is not decoded) from an opcode fetch
//! at 0x0008 (RST 8, the error restart) or 0x1708 (inside CLOSE #), whose
//! opcode already comes from the Interface 1 ROM, until an opcode fetch at
//! 0x0700, whose opcode still comes from the Interface 1 ROM (a RET there).
//! [`Interface1::m1`] implements that; call it for every M1 cycle.
//!
//! # Ports (decoded on A3 and A4 only)
//!
//! | Port | A4 A3 | Read | Write |
//! |------|-------|------|-------|
//! | 0xE7 | 0 0 | microdrive data (holds the CPU until a byte arrives) | microdrive data (holds the CPU until the previous byte has gone to tape) |
//! | 0xEF | 0 1 | bit 0 write protect (1 = writable cartridge), bit 1 SYNC (0 = sync), bit 2 GAP (1 = gap), bit 3 DTR (1 = far end ready), bit 4 network busy (0) | bit 0 COMMS DATA, bit 1 COMMS CLK, bit 2 R/W (0 = write), bit 3 ERASE (0 = erase), bit 4 CTS, bit 5 network WAIT |
//! | 0xF7 | 1 0 | bit 7 RS232 data in (1 = space), bit 0 network in (0) | bit 0 RS232 data out (inverted: 1 = space) when COMMS DATA is 1, else network out |
//!
//! The drive motors are a shift register: each falling edge of COMMS CLK
//! shifts the inverted COMMS DATA into drive 1 and every drive's bit on to
//! the next drive (1 to 8). A drive runs while its bit is set.
//!
//! The network is not emulated: its input reads 0 (idle) and the WAIT and
//! busy signals do nothing, so network commands time out as with no other
//! station on the cable.

use crate::IoRead;
use crate::microdrive::{Cartridge, Drive, Mode, WriteReg};
use crate::rs232::Rs232;
use std::fmt;

/// Size of the Interface 1 ROM.
pub const ROM_LEN: usize = 0x2000;

/// Which Interface 1 ROM is loaded (by CRC-32).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RomEdition {
    /// Edition 1 (CRC-32 0xE72A12AE).
    Edition1,
    /// Edition 2 (CRC-32 0xBB66DD1E).
    Edition2,
    /// Some other 8 KB image (a modified ROM).
    Unknown(u32),
}

/// The ROM is not 8 KB.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RomSizeError(pub usize);

impl fmt::Display for RomSizeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "the Interface 1 ROM is 8192 bytes, not {}", self.0)
    }
}

impl std::error::Error for RomSizeError {}

/// What a drive is doing, for a UI.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DriveStatus {
    pub motor: bool,
    pub cartridge: bool,
    pub write_protected: bool,
    /// The cartridge was written since it was inserted (or since
    /// [`Cartridge::clear_modified`]).
    pub modified: bool,
    /// Head position round the loop, 0..1.
    pub position: f64,
}

/// Initial (and reset) value of the control latch: read, no erase, CTS off.
const CTRL_IDLE: u8 = 0xEE;

/// The Interface 1.
#[derive(Clone)]
pub struct Interface1 {
    rom: Box<[u8]>,
    edition: RomEdition,
    paged: bool,
    /// Last value written to port 0xEF.
    ctrl: u8,
    /// Last value written to port 0xF7 (bit 0).
    f7: u8,
    drives: [Drive; 8],
    wr: WriteReg,
    rs232: Rs232,
    max_wait: u32,
}

impl fmt::Debug for Interface1 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Interface1")
            .field("edition", &self.edition)
            .field("paged", &self.paged)
            .field("ctrl", &format_args!("{:#04x}", self.ctrl))
            .finish_non_exhaustive()
    }
}

impl Interface1 {
    /// An Interface 1 with this ROM (8192 bytes, either edition).
    pub fn new(rom: &[u8]) -> Result<Interface1, RomSizeError> {
        if rom.len() != ROM_LEN {
            return Err(RomSizeError(rom.len()));
        }
        let edition = match crate::crc32(rom) {
            0xE72A_12AE => RomEdition::Edition1,
            0xBB66_DD1E => RomEdition::Edition2,
            crc => RomEdition::Unknown(crc),
        };
        Ok(Interface1 {
            rom: rom.into(),
            edition,
            paged: false,
            ctrl: CTRL_IDLE,
            f7: 0,
            drives: Default::default(),
            wr: WriteReg::default(),
            rs232: Rs232::default(),
            max_wait: 32_768,
        })
    }

    pub fn edition(&self) -> RomEdition {
        self.edition
    }

    /// Reset (the Spectrum's reset button): ROM paged out, motors stopped,
    /// control latch idle. Cartridges stay in. `now` as for the ports.
    pub fn reset(&mut self, now: u64) {
        self.update(now);
        self.paged = false;
        self.ctrl = CTRL_IDLE;
        self.f7 = 0;
        self.wr = WriteReg::default();
        for d in &mut self.drives {
            d.set_motor(false, now);
            d.resync();
        }
        self.rs232.reset();
    }

    // ------------------------------------------------------------ ROM

    /// Call on every M1 cycle (opcode fetch, including the opcode bytes after
    /// CB/DD/ED/FD prefixes) *before* reading the opcode. Returns whether
    /// this opcode comes from the Interface 1 ROM. Afterwards [`paged`](Self::paged)
    /// says where the rest of the instruction's (and later) reads of
    /// 0x0000-0x3FFF go.
    pub fn m1(&mut self, pc: u16) -> bool {
        match pc {
            0x0008 | 0x1708 => {
                self.paged = true;
                true
            }
            0x0700 => std::mem::replace(&mut self.paged, false),
            _ => self.paged,
        }
    }

    /// The Interface 1 ROM is in 0x0000-0x3FFF (writes there do nothing).
    pub fn paged(&self) -> bool {
        self.paged
    }

    /// For snapshots and debuggers.
    pub fn set_paged(&mut self, paged: bool) {
        self.paged = paged;
    }

    /// A byte of the ROM as seen at `addr` (0x0000-0x3FFF, mirrored every 8 KB).
    pub fn rom_read(&self, addr: u16) -> u8 {
        self.rom[addr as usize & (ROM_LEN - 1)]
    }

    pub fn rom(&self) -> &[u8] {
        &self.rom
    }

    // ------------------------------------------------------------ ports

    /// The Interface 1 answers ports with A3 or A4 low (0xE7, 0xEF, 0xF7 and
    /// their mirrors).
    pub const fn decodes(port: u16) -> bool {
        port & 0x18 != 0x18
    }

    /// Longest time a microdrive data access holds the CPU when no byte
    /// can come (motor running but in a gap, or nothing to write to). The
    /// real interface would wait forever (the "IN 0 crash"); after this the
    /// access completes with 0xFF. Default 32768 T.
    pub fn set_max_wait(&mut self, t: u32) {
        self.max_wait = t.max(1);
    }

    fn mode(&self) -> Mode {
        Mode { write: self.ctrl & 0x04 == 0, erase: self.ctrl & 0x08 == 0 }
    }

    fn advance_all(&mut self, now: u64) {
        let mode = self.mode();
        for d in &mut self.drives {
            d.advance(now, mode, &mut self.wr);
        }
    }

    /// The drive the interface talks to: the lowest-numbered one running.
    fn active(&self) -> Option<usize> {
        self.drives.iter().position(|d| d.motor)
    }

    /// RS232 data out level (true = mark): only while COMMS DATA selects
    /// RS232; otherwise the line idles.
    fn tx_level(&self) -> bool {
        self.ctrl & 1 == 0 || self.f7 & 1 == 0
    }

    /// I/O read of a port the Interface 1 decodes, at `now` (CPU T-states
    /// since power-on, at the sampling T-state of the I/O cycle). The bus
    /// adds `wait` to its clock.
    pub fn read(&mut self, port: u16, now: u64) -> IoRead {
        match port & 0x18 {
            0x00 => self.read_data(now),
            0x08 => {
                self.advance_all(now);
                let (gap, sync, writable) = match self.active() {
                    Some(i) => self.drives[i].status(),
                    None => (true, false, false),
                };
                let mut v = 0xE0;
                v |= writable as u8;
                v |= (!sync as u8) << 1;
                v |= (gap as u8) << 2;
                v |= (self.rs232.ready() as u8) << 3;
                IoRead { value: v, wait: 0 }
            }
            0x10 => {
                let space = !self.rs232.line_in(now);
                IoRead { value: 0x7E | (space as u8) << 7, wait: 0 }
            }
            _ => IoRead { value: 0xFF, wait: 0 },
        }
    }

    fn read_data(&mut self, now: u64) -> IoRead {
        self.advance_all(now);
        let Some(i) = self.active().filter(|&i| self.drives[i].running()) else {
            return IoRead { value: 0xFF, wait: 0 };
        };
        if let Some(b) = self.drives[i].take_byte() {
            return IoRead { value: b, wait: 0 };
        }
        let limit = now + self.max_wait as u64;
        loop {
            let tb = self.drives[i].next_boundary();
            if tb > limit {
                self.advance_all(limit);
                return IoRead { value: 0xFF, wait: self.max_wait };
            }
            self.advance_all(tb);
            if let Some(b) = self.drives[i].take_byte() {
                return IoRead { value: b, wait: (tb - now) as u32 };
            }
        }
    }

    /// I/O write to a port the Interface 1 decodes. Returns the T-states
    /// the interface holds the CPU (add them to the clock).
    pub fn write(&mut self, port: u16, value: u8, now: u64) -> u32 {
        match port & 0x18 {
            0x00 => self.write_data(value, now),
            0x08 => {
                self.write_control(value, now);
                0
            }
            0x10 => {
                self.f7 = value;
                let level = self.tx_level();
                self.rs232.set_line(now, level);
                0
            }
            _ => 0,
        }
    }

    fn write_data(&mut self, value: u8, now: u64) -> u32 {
        self.advance_all(now);
        if !self.wr.full {
            self.wr = WriteReg { full: true, value };
            return 0;
        }
        let writing = self.mode().write && self.active().is_some_and(|i| self.drives[i].running());
        if !writing {
            // Nothing takes the byte: it replaces the waiting one.
            self.wr.value = value;
            return 0;
        }
        let i = self.active().unwrap();
        let tb = self.drives[i].next_boundary();
        self.advance_all(tb);
        self.wr = WriteReg { full: true, value };
        (tb - now) as u32
    }

    fn write_control(&mut self, value: u8, now: u64) {
        self.advance_all(now);
        let old = self.ctrl;
        self.ctrl = value;
        if old & 0x02 != 0 && value & 0x02 == 0 {
            // COMMS CLK falling edge: shift the motor register.
            let mut bits = [value & 1 == 0; 8];
            for (b, d) in bits[1..].iter_mut().zip(&self.drives) {
                *b = d.motor;
            }
            for (d, on) in self.drives.iter_mut().zip(bits) {
                if d.motor != on {
                    d.set_motor(on, now);
                    d.resync();
                }
            }
        }
        if (old ^ value) & 0x04 != 0 {
            // Switching between read and write: the read side loses sync,
            // and a byte left in the write register never goes out.
            for d in &mut self.drives {
                d.resync();
            }
            self.wr.full = false;
        }
        let level = self.tx_level();
        self.rs232.set_line(now, level);
        if (old ^ value) & 0x10 != 0 {
            self.rs232.set_cts(now, value & 0x10 != 0);
        }
    }

    /// Bring everything up to `now` (tapes, serial line). Optional: every
    /// port access does it; call it before looking at cartridges or RS232
    /// output, e.g. at the end of each frame.
    pub fn update(&mut self, now: u64) {
        self.advance_all(now);
        self.rs232.update(now);
    }

    /// The machine's clock jumped (a state was restored, the T-state count
    /// restarted): carry on from `now` with the tapes where they are.
    pub fn rebase(&mut self, now: u64) {
        for d in &mut self.drives {
            d.rebase(now);
        }
        self.rs232.rebase();
    }

    // ------------------------------------------------------------ microdrives

    fn slot(drive: usize) -> Option<usize> {
        (1..=8).contains(&drive).then(|| drive - 1)
    }

    /// Put a cartridge into drive 1..=8, returning the one that was there.
    pub fn insert(&mut self, drive: usize, cartridge: Cartridge) -> Option<Cartridge> {
        let d = &mut self.drives[Self::slot(drive)?];
        d.pos = 0;
        d.resync();
        d.cart.replace(cartridge)
    }

    pub fn eject(&mut self, drive: usize) -> Option<Cartridge> {
        let d = &mut self.drives[Self::slot(drive)?];
        d.resync();
        d.cart.take()
    }

    /// The cartridge in drive 1..=8 (call [`update`](Self::update) first
    /// for an up-to-date image).
    pub fn cartridge(&self, drive: usize) -> Option<&Cartridge> {
        self.drives[Self::slot(drive)?].cart.as_ref()
    }

    pub fn cartridge_mut(&mut self, drive: usize) -> Option<&mut Cartridge> {
        self.drives[Self::slot(drive)?].cart.as_mut()
    }

    pub fn drive_status(&self, drive: usize) -> Option<DriveStatus> {
        let d = &self.drives[Self::slot(drive)?];
        Some(DriveStatus {
            motor: d.motor,
            cartridge: d.cart.is_some(),
            write_protected: d.cart.as_ref().is_some_and(|c| c.write_protected()),
            modified: d.cart.as_ref().is_some_and(|c| c.is_modified()),
            position: d.position(),
        })
    }

    /// Any motor running (for a drive LED).
    pub fn any_motor(&self) -> bool {
        self.drives.iter().any(|d| d.motor)
    }

    /// Bytes that arrived from tape before the previous one was read
    /// (should stay 0 with the real ROM).
    pub fn overruns(&self) -> u64 {
        self.drives.iter().map(|d| d.overruns).sum()
    }

    // ------------------------------------------------------------ RS232

    pub fn rs232(&self) -> &Rs232 {
        &self.rs232
    }

    pub fn rs232_mut(&mut self) -> &mut Rs232 {
        &mut self.rs232
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::microdrive::BYTE_T;

    fn if1() -> Interface1 {
        let mut rom = vec![0u8; ROM_LEN];
        rom[0x0008] = 0x11;
        rom[0x0700] = 0xC9;
        rom[0x1708] = 0x22;
        Interface1::new(&rom).unwrap()
    }

    #[test]
    fn rom_paging() {
        let mut i = if1();
        assert_eq!(i.edition(), RomEdition::Unknown(crate::crc32(i.rom())));
        assert!(Interface1::new(&[0; 100]).is_err());
        assert!(!i.m1(0x0000));
        assert!(!i.m1(0x0700), "0x0700 does nothing when not paged");
        assert!(i.m1(0x0008), "the opcode at 0x0008 comes from the IF1 ROM");
        assert!(i.paged());
        assert_eq!(i.rom_read(0x0008), 0x11);
        assert_eq!(i.rom_read(0x2008), 0x11, "mirrored");
        assert!(i.m1(0x1234));
        assert!(i.m1(0x0700), "the opcode at 0x0700 still comes from the IF1 ROM");
        assert!(!i.paged(), "then it is paged out");
        assert!(!i.m1(0x0701));
        assert!(i.m1(0x1708));
        i.reset(0);
        assert!(!i.paged());
    }

    #[test]
    fn port_decoding() {
        for port in [0x00E7u16, 0x00EF, 0x00F7, 0x12E7, 0xFFEF, 0x0007] {
            assert!(Interface1::decodes(port), "{port:04x}");
        }
        for port in [0x00FEu16, 0x7FFD, 0xFFFD, 0x001F, 0x00FB, 0xFF3B, 0xFBDF] {
            assert!(!Interface1::decodes(port), "{port:04x}");
        }
    }

    /// Clock a byte pattern into the motor shift register as the ROM's
    /// SEL-DRIVE routine does (bit for drive 8 first).
    fn select(i: &mut Interface1, drive: usize, now: &mut u64) {
        for n in (1..=8).rev() {
            let data = if n == drive { 0 } else { 1 };
            i.write(0xEF, 0xEE | data, *now);
            *now += 3500;
            i.write(0xEF, 0xEC | data, *now);
            *now += 3500;
        }
        i.write(0xEF, 0xEE, *now);
    }

    #[test]
    fn shift_register_selects_one_drive() {
        let mut i = if1();
        let mut now = 0;
        for drive in 1..=8 {
            select(&mut i, drive, &mut now);
            for n in 1..=8 {
                assert_eq!(i.drive_status(n).unwrap().motor, n == drive, "select {drive}: drive {n}");
            }
        }
        select(&mut i, 0, &mut now);
        assert!(!i.any_motor());
        // A falling edge with COMMS DATA low shifts in a running drive 1.
        i.write(0xEF, 0xEE, now);
        i.write(0xEF, 0xEC, now + 10);
        assert!(i.drive_status(1).unwrap().motor);
        assert!(i.drive_status(9).is_none());
    }

    #[test]
    fn status_bits() {
        let mut i = if1();
        let mut now = 0;
        // No drive running: gap, no sync, not writable, DTR (far end ready).
        assert_eq!(i.read(0xEF, now).value, 0xE0 | 0x04 | 0x02 | 0x08);
        i.rs232_mut().set_ready(false);
        assert_eq!(i.read(0xEF, now).value & 0x08, 0);
        i.insert(1, Cartridge::blank());
        select(&mut i, 1, &mut now);
        assert_eq!(i.read(0xEF, now).value & 7, 0x07, "blank tape: gap, writable");
        i.cartridge_mut(1).unwrap().set_write_protected(true);
        assert_eq!(i.read(0xEF, now).value & 7, 0x06);
        // Data reads with nothing on the tape give up after the maximum wait.
        i.set_max_wait(1000);
        assert_eq!(i.read(0xE7, now), IoRead { value: 0xFF, wait: 1000 });
    }

    #[test]
    fn write_then_read_back_through_ports() {
        let mut i = if1();
        i.insert(2, Cartridge::blank_with_sectors(2));
        let mut now = 100;
        select(&mut i, 2, &mut now);
        let start = now;
        // Write: erase + write on, then OTIR a preamble and a block.
        i.write(0xEF, 0xE2, now);
        let block: Vec<u8> =
            [0u8; 10].iter().chain(&[0xFF, 0xFF]).chain(b"HELLO, TAPE!\x00\x00\x00").copied().collect();
        let mut waited = 0;
        for &b in &block {
            now += 11;
            let w = i.write(0xE7, b, now);
            waited += w;
            now += w as u64 + 10;
        }
        // The CPU was paced by the tape: about one byte time per byte.
        let per = (now - start) / block.len() as u64;
        assert!(per.abs_diff(BYTE_T as u64) < 25, "{per} T per byte (waited {waited})");
        i.write(0xEF, 0xE6, now + 30); // write off, erase on
        i.write(0xEF, 0xEE, now + 60); // erase off
        assert!(i.drive_status(2).unwrap().modified);
        // Go round the loop and read it back after the sync.
        let loop_t = i.cartridge(2).unwrap().loop_t();
        let mut t = start + loop_t - 50 * BYTE_T as u64;
        while i.read(0xEF, t).value & 0x02 != 0 {
            t += 40;
            assert!(t < start + 2 * loop_t, "no sync");
        }
        let mut got = Vec::new();
        for _ in 0..12 {
            t += 21;
            let r = i.read(0xE7, t);
            got.push(r.value);
            t += r.wait as u64;
        }
        assert_eq!(&got, b"HELLO, TAPE!");
        assert_eq!(i.overruns(), 0);
    }

    #[test]
    fn rs232_through_ports() {
        let mut i = if1();
        let bit = 26 * 14u64; // 9600 baud as the ROM times it
        let mut now = 1000;
        // Select RS232 (COMMS DATA = 1), idle line (F7 bit 0 = 0).
        i.write(0xEF, 0xEF, now);
        i.write(0xF7, 0x00, now);
        for &b in b"OK" {
            // Start bit = 1 on F7, data inverted, stop bits = 0.
            let mut bits = vec![1u8];
            bits.extend((0..8).map(|k| !(b >> k) & 1));
            bits.extend([0, 0]);
            for v in bits {
                i.write(0xF7, v, now);
                now += bit;
            }
        }
        i.write(0xEF, 0xEE, now);
        i.update(now + 10_000);
        assert_eq!(i.rs232_mut().take_output(), b"OK");
        // Receiving: idle line reads bit 7 = 0; raise CTS and a queued byte starts.
        i.rs232_mut().send(&[0x80]);
        assert_eq!(i.read(0xF7, now).value & 0x80, 0);
        i.write(0xEF, 0xFE, now);
        assert_eq!(i.read(0xF7, now + 100).value & 0x80, 0x80, "start bit (space)");
        let b7 = now + 3_500_000 / 9600 * 8 + 180;
        assert_eq!(i.read(0xF7, b7).value & 0x80, 0x80 ^ 0x80, "bit 7 = 1 is a mark: reads 0");
    }
}
