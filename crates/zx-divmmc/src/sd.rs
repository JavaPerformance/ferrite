//! An SD / SDHC memory card in SPI mode, backed by a raw disk image.
//!
//! The card is driven one byte at a time: [`SdCard::exchange`] clocks eight
//! bits out of the host (MOSI) and returns the eight bits the card drives at
//! the same time (MISO), exactly as an SPI master sees them. Chip select is
//! [`SdCard::set_selected`]. The DivMMC calls both; anything else with an SPI
//! port can too.
//!
//! What a real card does and this one does too:
//!
//! * Power-up in SD mode: only CMD0 with a valid CRC (0x95) and chip select
//!   low is answered; it switches to SPI mode, in the idle state.
//! * Responses come one byte after the command (N<sub>CR</sub> = 1). The
//!   data token of a read comes one byte after R1 (N<sub>AC</sub> = 1).
//! * Initialisation: CMD8 (R7, checked CRC), CMD55 + ACMD41 (the card stays
//!   idle for [`INIT_POLLS`] ACMD41s, and an SDHC card stays idle for ever
//!   if HCS is 0), CMD58 (OCR: power-up status bit 31, CCS bit 30 for
//!   SDHC). CMD1 starts the initialisation of a standard capacity card.
//!   In the idle state every other command is an illegal command.
//! * CMD9 / CMD10 (CSD / CID as data blocks), CMD12, CMD13 (R2), CMD16,
//!   CMD17 / CMD18 (single / multiple block read, with token and CRC16),
//!   CMD24 / CMD25 (single / multiple block write: start tokens 0xFE / 0xFC,
//!   stop token 0xFD, data response, busy), CMD32 / CMD33 / CMD38 (erase to
//!   0x00), CMD58, CMD59 (CRC checking of commands and written data),
//!   CMD6 (no function can be switched), ACMD13, ACMD22, ACMD23, ACMD42,
//!   ACMD51 (SCR).
//! * Standard capacity cards use byte addresses and CMD16 block lengths of
//!   1-512 bytes for reads (writes are 512 only); SDHC cards use block
//!   addresses and 512-byte blocks.
//! * Writes and erases are followed by [`BUSY_BYTES`] bytes of busy (MISO
//!   0x00), the last of which is the release byte [`BUSY_RELEASE`] (0x0F):
//!   a real card lets MISO go high in the middle of a byte, and esxDOS's
//!   write routine depends on that (it waits for a non-zero byte and
//!   would otherwise spin through a 12800-read timeout on 0xFF).
//! * An undefined application command (CMD55 + CMDn) runs as CMDn.
//!
//! The image may have any size. Reads past its end (inside the last,
//! partial block) return 0x00 and writes there are dropped. The CSD
//! reports the size rounded down to what the CSD can express (a multiple
//! of 512 KB for SDHC, a few KB for a standard card); accesses past the end
//! of the image fail with a parameter error.

use crate::crc::{crc7, crc16};
use std::collections::{BTreeSet, VecDeque};

/// Bytes per block.
pub const BLOCK: usize = 512;
/// ACMD41s a card answers with "idle" before it is ready.
pub const INIT_POLLS: u8 = 2;
/// Bytes of busy signalled after each written block and after an erase:
/// `BUSY_BYTES - 1` bytes of 0x00, then [`BUSY_RELEASE`].
pub const BUSY_BYTES: u32 = 8;
/// The byte in which the card releases busy: MISO goes high in mid-byte,
/// as on real cards. Drivers that wait for a non-zero byte (esxDOS) stop
/// there, drivers that wait for 0xFF read one more.
pub const BUSY_RELEASE: u8 = 0x0F;

/// Largest image presented as a standard capacity card by
/// [`SdCard::from_image`]; larger images are SDHC.
pub const SDSC_MAX: usize = 2 << 30;

// R1 bits.
const R1_IDLE: u8 = 0x01;
const R1_ILLEGAL: u8 = 0x04;
const R1_CRC: u8 = 0x08;
const R1_ADDRESS: u8 = 0x20;
const R1_PARAMETER: u8 = 0x40;

// Second byte of R2 (CMD13).
const ST_ERROR: u8 = 0x04;
const ST_WP_VIOLATION: u8 = 0x20;
const ST_ERASE_PARAM: u8 = 0x40;
const ST_OUT_OF_RANGE: u8 = 0x80;

// Data response tokens.
const DATA_ACCEPTED: u8 = 0x05;
const DATA_CRC_ERROR: u8 = 0x0B;
const DATA_WRITE_ERROR: u8 = 0x0D;
/// Data error token: out of range.
const ERROR_OUT_OF_RANGE: u8 = 0x08;

/// Standard capacity (byte addressed, CSD version 1) or high capacity
/// (block addressed, CSD version 2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardKind {
    Sdsc,
    Sdhc,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Phase {
    /// Waiting for (or receiving) a command.
    Command,
    /// CMD18: blocks are sent from `next` (a byte offset) until CMD12;
    /// `ended` once the end of the card was reached.
    ReadMulti { next: u64, ended: bool },
    /// CMD24 / CMD25: waiting for the host's start token.
    WriteToken { multi: bool, addr: u64 },
    /// Receiving a block (data and CRC) into `buf`.
    WriteData { multi: bool, addr: u64 },
}

/// An SD card: the disk image and the card's SPI protocol state.
#[derive(Clone)]
pub struct SdCard {
    image: Vec<u8>,
    kind: CardKind,
    write_protected: bool,
    dirty: BTreeSet<u64>,
    pub(crate) p: Protocol,
}

/// Everything that is lost when the card loses power.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Protocol {
    pub selected: bool,
    pub spi_mode: bool,
    pub ready: bool,
    pub app_cmd: bool,
    pub crc_on: bool,
    pub block_len: u32,
    pub init_polls: u8,
    pub cmd: [u8; 6],
    pub cmd_len: u8,
    pub out: VecDeque<u8>,
    pub busy: u32,
    pub phase: Phase,
    pub buf: Vec<u8>,
    pub erase_start: u64,
    pub erase_end: u64,
    pub status: u8,
    pub written: u32,
}

impl Protocol {
    fn new() -> Protocol {
        Protocol {
            selected: false,
            spi_mode: false,
            ready: false,
            app_cmd: false,
            crc_on: false,
            block_len: BLOCK as u32,
            init_polls: INIT_POLLS,
            cmd: [0; 6],
            cmd_len: 0,
            out: VecDeque::new(),
            busy: 0,
            phase: Phase::Command,
            buf: Vec::new(),
            erase_start: 0,
            erase_end: 0,
            status: 0,
            written: 0,
        }
    }
}

impl std::fmt::Debug for SdCard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SdCard")
            .field("kind", &self.kind)
            .field("len", &self.image.len())
            .field("write_protected", &self.write_protected)
            .field("dirty_blocks", &self.dirty.len())
            .field("spi_mode", &self.p.spi_mode)
            .field("ready", &self.p.ready)
            .field("phase", &self.p.phase)
            .finish()
    }
}

impl SdCard {
    /// A card holding `bytes`, a raw disk image (.img / .mmc / raw .hdf:
    /// sector 0 is the MBR or the boot sector). Images up to 2 GB
    /// ([`SDSC_MAX`]) become standard capacity cards, larger ones SDHC, as
    /// real cards of those sizes are.
    pub fn from_image(bytes: Vec<u8>) -> SdCard {
        let kind = if bytes.len() <= SDSC_MAX {
            CardKind::Sdsc
        } else {
            CardKind::Sdhc
        };
        SdCard::with_kind(bytes, kind)
    }

    /// A card of the given kind. An SDHC card should be at least 512 KB
    /// (its CSD cannot describe less), a standard card at most 4 GB.
    pub fn with_kind(bytes: Vec<u8>, kind: CardKind) -> SdCard {
        SdCard {
            image: bytes,
            kind,
            write_protected: false,
            dirty: BTreeSet::new(),
            p: Protocol::new(),
        }
    }

    pub fn kind(&self) -> CardKind {
        self.kind
    }

    /// The disk image, with every write made so far.
    pub fn image(&self) -> &[u8] {
        &self.image
    }

    /// The image for direct changes (not marked as modified).
    pub fn image_mut(&mut self) -> &mut [u8] {
        &mut self.image
    }

    pub fn into_image(self) -> Vec<u8> {
        self.image
    }

    /// True once a block has been written or erased since the card was made
    /// or [`SdCard::clear_modified`] was called.
    pub fn modified(&self) -> bool {
        !self.dirty.is_empty()
    }

    /// The written or erased 512-byte blocks (byte offset / 512), in order,
    /// so that a frontend can write back only those.
    pub fn dirty_blocks(&self) -> impl Iterator<Item = u64> + '_ {
        self.dirty.iter().copied()
    }

    pub fn clear_modified(&mut self) {
        self.dirty.clear();
    }

    pub fn write_protected(&self) -> bool {
        self.write_protected
    }

    /// The write-protect tab: writes and erases fail (write error / WP
    /// violation) and the CSD's temporary write protection bit is set.
    pub fn set_write_protected(&mut self, on: bool) {
        self.write_protected = on;
    }

    /// Capacity in bytes as reported by the CSD.
    pub fn capacity(&self) -> u64 {
        match self.kind {
            CardKind::Sdhc => (self.sdhc_c_size() as u64 + 1) * 512 * 1024,
            CardKind::Sdsc => {
                let (bl_len, c_size, mult) = self.sdsc_geometry();
                (c_size as u64 + 1) << (mult + 2 + bl_len)
            }
        }
    }

    /// Removes power: the card returns to SD mode and must be initialised
    /// again (the image is kept).
    pub fn power_cycle(&mut self) {
        let selected = self.p.selected;
        self.p = Protocol::new();
        self.p.selected = selected;
    }

    /// Chip select (true = asserted, i.e. the /CS line low). Raising it
    /// abandons a partly received command, any response not yet clocked
    /// out, a multiple block read and a write waiting for its data; the
    /// application command flag (after CMD55) and the busy state are kept.
    pub fn set_selected(&mut self, selected: bool) {
        if self.p.selected && !selected {
            self.p.cmd_len = 0;
            self.p.out.clear();
            self.p.phase = Phase::Command;
        }
        self.p.selected = selected;
    }

    pub fn selected(&self) -> bool {
        self.p.selected
    }

    /// True after a successful initialisation (ACMD41 / CMD1 returned 0).
    pub fn ready(&self) -> bool {
        self.p.ready
    }

    /// One SPI byte: the host sends `mosi`, the card returns what it drove
    /// on MISO meanwhile. A deselected card does not drive MISO (0xFF).
    pub fn exchange(&mut self, mosi: u8) -> u8 {
        if !self.p.selected {
            return 0xFF;
        }
        let was_busy = self.p.busy > 0;
        let miso = match self.p.out.pop_front() {
            Some(b) => b,
            None if was_busy => {
                self.p.busy -= 1;
                if self.p.busy == 0 { BUSY_RELEASE } else { 0x00 }
            }
            None => 0xFF,
        };
        self.receive(mosi, was_busy);
        if let Phase::ReadMulti { next, ended: false } = self.p.phase
            && self.p.out.is_empty()
            && self.p.busy == 0
        {
            self.queue_next_block(next);
        }
        miso
    }

    fn receive(&mut self, mosi: u8, busy: bool) {
        match self.p.phase {
            Phase::WriteData { multi, addr } => {
                self.p.buf.push(mosi);
                if self.p.buf.len() == BLOCK + 2 {
                    self.finish_write(multi, addr);
                }
            }
            Phase::WriteToken { multi, addr } => {
                if busy || mosi == 0xFF {
                    return;
                }
                match (mosi, multi) {
                    (0xFE, false) | (0xFC, true) => {
                        self.p.buf.clear();
                        self.p.phase = Phase::WriteData { multi, addr };
                    }
                    (0xFD, true) => {
                        // Stop transmission: one stuff byte, then busy.
                        self.p.phase = Phase::Command;
                        self.p.out.push_back(0xFF);
                        self.p.busy = BUSY_BYTES;
                    }
                    _ if mosi & 0xC0 == 0x40 => {
                        self.p.phase = Phase::Command;
                        self.command_byte(mosi);
                    }
                    _ => {}
                }
            }
            Phase::Command | Phase::ReadMulti { .. } => {
                if !busy {
                    self.command_byte(mosi);
                }
            }
        }
    }

    fn command_byte(&mut self, mosi: u8) {
        if self.p.cmd_len == 0 && mosi & 0xC0 != 0x40 {
            return;
        }
        self.p.cmd[self.p.cmd_len as usize] = mosi;
        self.p.cmd_len += 1;
        if self.p.cmd_len == 6 {
            self.p.cmd_len = 0;
            let cmd = self.p.cmd;
            self.execute(cmd);
        }
    }

    fn r1(&self, flags: u8) -> u8 {
        flags | if self.p.ready { 0 } else { R1_IDLE }
    }

    /// Queue a response (after the one byte of N<sub>CR</sub>), replacing
    /// whatever was still to be sent.
    fn respond(&mut self, bytes: &[u8]) {
        self.p.out.clear();
        self.p.out.push_back(0xFF);
        self.p.out.extend(bytes);
    }

    fn respond_r1(&mut self, flags: u8) {
        let r1 = self.r1(flags);
        self.respond(&[r1]);
    }

    /// R1 followed by a data block: N<sub>AC</sub>, start token, data, CRC16.
    fn respond_data(&mut self, data: &[u8]) {
        self.respond_r1(0);
        self.queue_block(data);
    }

    fn queue_block(&mut self, data: &[u8]) {
        let crc = crc16(data);
        self.p.out.push_back(0xFF);
        self.p.out.push_back(0xFE);
        self.p.out.extend(data);
        self.p.out.push_back((crc >> 8) as u8);
        self.p.out.push_back(crc as u8);
    }

    /// Byte offset of a read/write argument.
    fn address(&self, arg: u32) -> u64 {
        match self.kind {
            CardKind::Sdhc => arg as u64 * BLOCK as u64,
            CardKind::Sdsc => arg as u64,
        }
    }

    /// Bytes addressable: the image rounded up to whole blocks.
    fn limit(&self) -> u64 {
        (self.image.len() as u64).div_ceil(BLOCK as u64) * BLOCK as u64
    }

    fn read_len(&self) -> usize {
        match self.kind {
            CardKind::Sdhc => BLOCK,
            CardKind::Sdsc => self.p.block_len as usize,
        }
    }

    fn read_bytes(&self, addr: u64, len: usize) -> Vec<u8> {
        let mut data = vec![0u8; len];
        let start = (addr as usize).min(self.image.len());
        let end = (addr as usize + len).min(self.image.len());
        data[..end - start].copy_from_slice(&self.image[start..end]);
        data
    }

    /// Check a read starting at `addr`: R1 error flags, or 0.
    fn check_read(&self, addr: u64) -> u8 {
        let len = self.read_len() as u64;
        if addr + len > self.limit() {
            R1_PARAMETER
        } else if self.kind == CardKind::Sdsc && addr % BLOCK as u64 + len > BLOCK as u64 {
            // READ_BLK_MISALIGN = 0: a read may not cross a physical block.
            R1_ADDRESS
        } else {
            0
        }
    }

    fn check_write(&self, addr: u64) -> u8 {
        let aligned = addr.is_multiple_of(BLOCK as u64);
        if self.kind == CardKind::Sdsc && !aligned {
            // WRITE_BLK_MISALIGN = 0.
            R1_ADDRESS
        } else if self.kind == CardKind::Sdsc && self.p.block_len as usize != BLOCK {
            // WRITE_BL_PARTIAL = 0.
            R1_PARAMETER
        } else if addr + BLOCK as u64 > self.limit() {
            R1_PARAMETER
        } else {
            0
        }
    }

    fn queue_next_block(&mut self, next: u64) {
        let len = self.read_len();
        if next + len as u64 > self.limit() {
            self.p.out.push_back(0xFF);
            self.p.out.push_back(ERROR_OUT_OF_RANGE);
            self.p.status |= ST_OUT_OF_RANGE;
            self.p.phase = Phase::ReadMulti { next, ended: true };
            return;
        }
        let data = self.read_bytes(next, len);
        self.queue_block(&data);
        self.p.phase = Phase::ReadMulti {
            next: next + len as u64,
            ended: false,
        };
    }

    fn finish_write(&mut self, multi: bool, addr: u64) {
        let data = std::mem::take(&mut self.p.buf);
        let crc = u16::from_be_bytes([data[BLOCK], data[BLOCK + 1]]);
        let token = if self.p.crc_on && crc != crc16(&data[..BLOCK]) {
            DATA_CRC_ERROR
        } else if self.write_protected {
            self.p.status |= ST_WP_VIOLATION;
            DATA_WRITE_ERROR
        } else if addr + BLOCK as u64 > self.limit() {
            self.p.status |= ST_OUT_OF_RANGE;
            DATA_WRITE_ERROR
        } else {
            self.store(addr, &data[..BLOCK]);
            self.p.written += 1;
            DATA_ACCEPTED
        };
        self.p.buf = data;
        self.p.buf.clear();
        self.p.out.push_back(token);
        self.p.busy = BUSY_BYTES;
        let next = if token == DATA_ACCEPTED {
            addr + BLOCK as u64
        } else {
            addr
        };
        self.p.phase = if multi {
            Phase::WriteToken { multi, addr: next }
        } else {
            Phase::Command
        };
    }

    fn store(&mut self, addr: u64, data: &[u8]) {
        let start = (addr as usize).min(self.image.len());
        let end = (addr as usize + data.len()).min(self.image.len());
        self.image[start..end].copy_from_slice(&data[..end - start]);
        self.dirty.insert(addr / BLOCK as u64);
    }

    fn execute(&mut self, cmd: [u8; 6]) {
        let index = cmd[0] & 0x3F;
        let arg = u32::from_be_bytes([cmd[1], cmd[2], cmd[3], cmd[4]]);
        let crc_ok = cmd[5] == crc7(&cmd[..5]) << 1 | 1;
        if !self.p.spi_mode {
            // SD mode: CRC always checked, nothing answered on the SPI
            // lines except the CMD0 that selects SPI mode.
            if index == 0 && crc_ok {
                self.p.spi_mode = true;
                self.go_idle();
            }
            return;
        }
        let app = std::mem::take(&mut self.p.app_cmd);
        // Any command ends a multiple block read (CMD12 is the one meant to).
        if let Phase::ReadMulti { .. } = self.p.phase {
            self.p.phase = Phase::Command;
        }
        // In SPI mode the CRC is checked when CMD59 turned checking on, and
        // always for CMD8.
        if (self.p.crc_on || index == 8) && !crc_ok {
            self.respond_r1(R1_CRC);
            return;
        }
        // In the idle state only these are accepted.
        if !self.p.ready && !matches!(index, 0 | 1 | 8 | 41 | 55 | 58 | 59) {
            self.respond_r1(R1_ILLEGAL);
            return;
        }
        if app {
            self.app_command(index, arg);
        } else {
            self.command(index, arg);
        }
    }

    fn go_idle(&mut self) {
        self.p.ready = false;
        self.p.app_cmd = false;
        self.p.crc_on = false;
        self.p.block_len = BLOCK as u32;
        self.p.init_polls = INIT_POLLS;
        self.p.phase = Phase::Command;
        self.p.busy = 0;
        self.p.status = 0;
        self.respond_r1(0);
    }

    fn command(&mut self, index: u8, arg: u32) {
        match index {
            0 => self.go_idle(),
            1 if self.kind == CardKind::Sdsc => self.initialise(true),
            6 => {
                let status = self.switch_status(arg);
                self.respond_data(&status);
            }
            8 => {
                let r1 = self.r1(0);
                let vhs = (arg >> 8) as u8 & 0x0F;
                self.respond(&[r1, 0x00, 0x00, if vhs == 1 { 1 } else { 0 }, arg as u8]);
            }
            9 => {
                let csd = self.csd();
                self.respond_data(&csd);
            }
            10 => {
                let cid = self.cid();
                self.respond_data(&cid);
            }
            12 => {
                // Stop transmission: a stuff byte, then R1 (R1b, no busy).
                self.p.phase = Phase::Command;
                self.respond_r1(0);
            }
            13 => {
                let r1 = self.r1(0);
                let status = std::mem::take(&mut self.p.status);
                self.respond(&[r1, status]);
            }
            16 => {
                if self.kind == CardKind::Sdhc {
                    self.respond_r1(0);
                } else if (1..=BLOCK as u32).contains(&arg) {
                    self.p.block_len = arg;
                    self.respond_r1(0);
                } else {
                    self.respond_r1(R1_PARAMETER);
                }
            }
            17 | 18 => {
                let addr = self.address(arg);
                let err = self.check_read(addr);
                if err != 0 {
                    self.p.status |= if err == R1_PARAMETER {
                        ST_OUT_OF_RANGE
                    } else {
                        0
                    };
                    self.respond_r1(err);
                } else if index == 17 {
                    let data = self.read_bytes(addr, self.read_len());
                    self.respond_data(&data);
                } else {
                    self.respond_r1(0);
                    self.p.phase = Phase::ReadMulti {
                        next: addr,
                        ended: false,
                    };
                }
            }
            24 | 25 => {
                let addr = self.address(arg);
                let err = self.check_write(addr);
                if err != 0 {
                    self.respond_r1(err);
                } else {
                    self.p.written = 0;
                    self.respond_r1(0);
                    self.p.phase = Phase::WriteToken {
                        multi: index == 25,
                        addr,
                    };
                }
            }
            32 => {
                self.p.erase_start = self.address(arg);
                self.respond_r1(0);
            }
            33 => {
                self.p.erase_end = self.address(arg);
                self.respond_r1(0);
            }
            38 => self.erase(),
            55 => {
                self.p.app_cmd = true;
                self.respond_r1(0);
            }
            58 => {
                let mut ocr: u32 = 0x00FF_8000; // 2.7-3.6 V
                if self.p.ready {
                    ocr |= 0x8000_0000;
                    if self.kind == CardKind::Sdhc {
                        ocr |= 0x4000_0000;
                    }
                }
                let r1 = self.r1(0);
                let o = ocr.to_be_bytes();
                self.respond(&[r1, o[0], o[1], o[2], o[3]]);
            }
            59 => {
                self.p.crc_on = arg & 1 != 0;
                self.respond_r1(0);
            }
            _ => self.respond_r1(R1_ILLEGAL),
        }
    }

    fn app_command(&mut self, index: u8, arg: u32) {
        match index {
            13 => {
                let r1 = self.r1(0);
                self.respond(&[r1, 0x00]);
                self.queue_block(&[0u8; 64]);
            }
            22 => {
                let n = self.p.written.to_be_bytes();
                self.respond_data(&n);
            }
            23 | 42 => self.respond_r1(0),
            41 => self.initialise(arg & 0x4000_0000 != 0),
            51 => {
                let scr = self.scr();
                self.respond_data(&scr);
            }
            // ACMD6 (bus width) is for SD mode only.
            6 => self.respond_r1(R1_ILLEGAL),
            // Not an application command: handled as the ordinary one.
            _ => self.command(index, arg),
        }
    }

    /// ACMD41 / CMD1: answer idle a few times, then become ready. An SDHC
    /// card asked without HCS never becomes ready.
    fn initialise(&mut self, hcs: bool) {
        if !self.p.ready {
            if self.p.init_polls > 0 {
                self.p.init_polls -= 1;
            } else if hcs || self.kind == CardKind::Sdsc {
                self.p.ready = true;
            }
        }
        self.respond_r1(0);
    }

    fn erase(&mut self) {
        let (start, end) = (self.p.erase_start, self.p.erase_end);
        let r1 = if start > end || end + BLOCK as u64 > self.limit() {
            self.p.status |= ST_ERASE_PARAM;
            self.r1(R1_PARAMETER)
        } else if self.write_protected {
            self.p.status |= ST_WP_VIOLATION | ST_ERROR;
            self.r1(0)
        } else {
            let first = start / BLOCK as u64;
            let last = end / BLOCK as u64;
            let zero = [0u8; BLOCK];
            for block in first..=last {
                self.store(block * BLOCK as u64, &zero);
            }
            self.r1(0)
        };
        self.respond(&[r1]);
        self.p.busy = BUSY_BYTES;
    }

    fn switch_status(&self, arg: u32) -> [u8; 64] {
        let mut s = [0u8; 64];
        s[1] = 100; // maximum current 100 mA
        // Function groups 6..1: only function 0 (the default) supported.
        for g in 0..6 {
            s[2 + 2 * g + 1] = 0x01;
        }
        // Selected functions: 0 where 0 or "no change" (0xF) was asked,
        // 0xF ("cannot switch") otherwise. Groups 6..1, a nibble each.
        let mut sel = 0u32;
        for g in 0..6 {
            let f = (arg >> (4 * g)) & 0xF;
            let r = if f == 0 || f == 0xF { 0 } else { 0xF };
            sel |= r << (4 * g);
        }
        s[14] = (sel >> 16) as u8;
        s[15] = (sel >> 8) as u8;
        s[16] = sel as u8;
        s
    }

    fn sdhc_c_size(&self) -> u32 {
        ((self.image.len() as u64 / (512 * 1024)).max(1) - 1).min(0x3F_FFFF) as u32
    }

    /// (READ_BL_LEN, C_SIZE, C_SIZE_MULT) of a standard capacity card.
    fn sdsc_geometry(&self) -> (u32, u32, u32) {
        let len = self.image.len() as u64;
        let bl_len = if len <= 1 << 30 {
            9
        } else if len <= 2 << 30 {
            10
        } else {
            11
        };
        for mult in 0..8 {
            let granules = len >> (mult + 2 + bl_len);
            if granules <= 4096 {
                return (bl_len, (granules.max(1) - 1) as u32, mult);
            }
        }
        (bl_len, 4095, 7)
    }

    /// The CSD register (16 bytes, CRC7 included).
    pub fn csd(&self) -> [u8; 16] {
        let mut bits = Bits([0; 16]);
        bits.set(119, 8, 0x0E); // TAAC 1 ms
        bits.set(111, 8, 0x00); // NSAC
        bits.set(103, 8, 0x32); // TRAN_SPEED 25 MHz
        bits.set(95, 12, 0x5B5); // CCC: classes 0, 2, 4, 5, 7, 8, 10
        bits.set(46, 1, 1); // ERASE_BLK_EN
        bits.set(45, 7, 0x7F); // SECTOR_SIZE
        bits.set(28, 3, 2); // R2W_FACTOR
        bits.set(25, 4, 9); // WRITE_BL_LEN 512
        bits.set(14, 1, 1); // COPY
        bits.set(12, 1, self.write_protected as u32); // TMP_WRITE_PROTECT
        match self.kind {
            CardKind::Sdhc => {
                bits.set(127, 2, 1); // CSD_STRUCTURE 2.0
                bits.set(83, 4, 9); // READ_BL_LEN
                bits.set(69, 22, self.sdhc_c_size());
            }
            CardKind::Sdsc => {
                let (bl_len, c_size, mult) = self.sdsc_geometry();
                bits.set(83, 4, bl_len);
                bits.set(79, 1, 1); // READ_BL_PARTIAL
                bits.set(73, 12, c_size);
                bits.set(61, 3, 5); // VDD_R_CURR_MIN
                bits.set(58, 3, 5); // VDD_R_CURR_MAX
                bits.set(55, 3, 5); // VDD_W_CURR_MIN
                bits.set(52, 3, 5); // VDD_W_CURR_MAX
                bits.set(49, 3, mult);
            }
        }
        bits.finish()
    }

    /// The CID register (16 bytes, CRC7 included).
    pub fn cid(&self) -> [u8; 16] {
        let mut c = [0u8; 16];
        c[0] = 0x00; // MID
        c[1..3].copy_from_slice(b"FE"); // OID
        c[3..8].copy_from_slice(b"FERRT"); // PNM
        c[8] = 0x10; // PRV 1.0
        c[9..13].copy_from_slice(&0x0000_0001u32.to_be_bytes()); // PSN
        let mdt: u16 = (26 << 4) | 11; // November 2026
        c[13] = (mdt >> 8) as u8 & 0x0F;
        c[14] = mdt as u8;
        c[15] = crc7(&c[..15]) << 1 | 1;
        c
    }

    /// The SCR register (8 bytes): SD specification 2.00, 1 and 4 bit bus,
    /// data after erase 0x00.
    pub fn scr(&self) -> [u8; 8] {
        let security = if self.kind == CardKind::Sdhc { 3 } else { 2 };
        [0x02, (security << 4) | 0x05, 0, 0, 0, 0, 0, 0]
    }
}

/// A 128-bit register, bit 127 first.
struct Bits([u8; 16]);

impl Bits {
    /// Store `value` in the `width` bits whose top bit is `high`.
    fn set(&mut self, high: u32, width: u32, value: u32) {
        for i in 0..width {
            let bit = high - i;
            let v = (value >> (width - 1 - i)) & 1;
            let byte = 15 - (bit / 8) as usize;
            let mask = 1u8 << (bit % 8);
            if v != 0 {
                self.0[byte] |= mask;
            } else {
                self.0[byte] &= !mask;
            }
        }
    }

    fn finish(mut self) -> [u8; 16] {
        self.0[15] = crc7(&self.0[..15]) << 1 | 1;
        self.0
    }
}
