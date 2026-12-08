//! ZX Microdrive cartridges and drives.
//!
//! # The tape model
//!
//! A cartridge is an endless loop of tape divided into *cells*, one byte
//! each, passing the head every [`BYTE_T`] T-states while the motor runs.
//! (The real drive writes alternate bytes on two tracks; the Interface 1
//! hides that, so a single stream of bytes is what software sees.) A cell
//! is either erased (part of a gap) or holds a byte.
//!
//! Nothing is laid out in fixed sectors while the emulation runs: the
//! Interface 1 ROM decides where things go, exactly as on the real drive.
//! FORMAT writes headers and test blocks around the whole loop with its own
//! timing loops, SAVE * writes a data block a fixed time after reading the
//! header of a free sector, and so on. The drive only:
//!
//! * writes the byte waiting in the interface's write register to the cell
//!   arriving under the head while R/W is low (0x00 if none is waiting),
//! * erases arriving cells while ERASE is low and R/W is high,
//! * reports GAP when the cell under the head is erased,
//! * looks for the end of a preamble (one or more 0x00 then 0xFF 0xFF) after
//!   a gap; from then on SYNC is asserted and every cell that passes is
//!   delivered to the read register, until the next gap.
//!
//! On real tape a block is 10 zero bytes, 2 0xFF bytes, then the block
//! (15 header bytes, or a 15-byte record descriptor and 513 data bytes).
//!
//! `.mdr` images (the de-facto format: 543 bytes per sector, 15 header bytes
//! then 528 record bytes, plus a write-protect byte) are converted to and from
//! the tape: [`Cartridge::from_mdr`] lays the sectors out the way FORMAT and
//! SAVE * would have, [`Cartridge::to_mdr`] reads the loop the way the ROM
//! does and lists the sectors in tape order.

use std::fmt;

/// T-states for one byte to pass the head: 48 µs at 3.5 MHz (about 20.8 KB/s).
///
/// Not documented anywhere precise; reported figures range from 15 KB/s
/// (Sinclair's) to 25 KB/s (the QL's microdrives). The Interface 1 ROM fixes
/// the usable range: from the end of a gap it waits at most ~2,700 T for
/// SYNC (~530 T confirming the gap has ended, then polling), so the 12-byte
/// preamble must take less than that (≤ 225 T per byte) but longer than the
/// confirmation (≥ 45 T per byte). 168 T sits comfortably inside, and makes a blank
/// cartridge (254 x [`SECTOR_CELLS`] bytes) go round in 9.4 s (real
/// cartridges hold 170-200 sectors in loops of 7-8 s).
pub const BYTE_T: u32 = 168;

/// Bytes per sector in an `.mdr` image: 15 header + 15 record descriptor +
/// 512 data + 1 data checksum.
pub const MDR_SECTOR_LEN: usize = 543;
/// Most sectors a cartridge can have (FORMAT numbers them 254 down to 1).
pub const MAX_SECTORS: usize = 254;
/// Length of a full-size `.mdr` image: 254 sectors and the write-protect byte.
pub const MDR_LEN: usize = MAX_SECTORS * MDR_SECTOR_LEN + 1;

/// Header block length (after the preamble).
pub const HEADER_LEN: usize = 15;
/// Record block length (descriptor, data, checksum).
pub const RECORD_LEN: usize = 528;

/// Cells per sector in the layout of imported images and the length of
/// blank cartridges (254 of these).
///
/// FORMAT itself uses 777 cells per sector with the edition 1 ROM and 787
/// with edition 2 (measured by running the ROMs), writing 254 sectors. The
/// loop is a little shorter than that, so FORMAT goes round it more than
/// once and overwrites its first sectors, leaving 248 (edition 2) or 251
/// (edition 1). That is what real, shorter, cartridges do, and it means
/// a FORMAT erases everything: on a loop longer than its 254 sectors, the
/// part it never reached could keep an old header with a valid checksum.
pub const SECTOR_CELLS: usize = 770;
/// From the first byte of a sector header to the first byte of its record:
/// where the ROM's SAVE * (and FORMAT's final pass) put the record, measured
/// (both editions). Imported images are laid out the same way, so a SAVE
/// over an imported sector lands on the old record.
pub const RECORD_OFFSET: usize = 93;

/// An erased cell.
const GAP: u16 = 0x100;
const PREAMBLE: [u8; 12] = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xFF, 0xFF];

/// Error loading an `.mdr` image.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MdrError {
    /// Not a whole number of 543-byte sectors (plus at most one byte).
    BadLength(usize),
    /// More than 254 sectors.
    TooManySectors(usize),
}

impl fmt::Display for MdrError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MdrError::BadLength(n) => write!(f, "{n} bytes is not a microdrive image (543 bytes per sector)"),
            MdrError::TooManySectors(n) => write!(f, "{n} sectors (at most {MAX_SECTORS})"),
        }
    }
}

impl std::error::Error for MdrError {}

/// The Interface 1 checksum: the sum of the bytes modulo 255.
pub fn checksum(bytes: &[u8]) -> u8 {
    (bytes.iter().map(|&b| b as u32).sum::<u32>() % 255) as u8
}

/// A block found on the tape (see [`Cartridge::block_map`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockInfo {
    /// Cell of the first byte after the preamble.
    pub start: usize,
    /// Bytes up to the next gap.
    pub len: usize,
    /// First byte odd (a sector header).
    pub header: bool,
}

/// One sector as found on the tape.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sector {
    /// HDFLAG, HDNUMB, 2 unused, HDNAME (10), HDCHK.
    pub header: [u8; HEADER_LEN],
    /// RECFLG, RECNUM, RECLEN (2), RECNAM (10), DESCHK, 512 data bytes, DCHK;
    /// `None` if no record block followed the header.
    pub record: Option<Box<[u8; RECORD_LEN]>>,
}

impl Sector {
    /// HDNUMB, the sector number (254..1).
    pub fn number(&self) -> u8 {
        self.header[1]
    }

    /// The cartridge name in the header.
    pub fn cartridge_name(&self) -> String {
        self.header[4..14].iter().map(|&b| b as char).collect()
    }

    /// HDFLAG bit 0 set and HDCHK correct.
    pub fn header_valid(&self) -> bool {
        self.header[0] & 1 != 0 && checksum(&self.header[..14]) == self.header[14]
    }

    /// The file name in the record descriptor (empty if the sector is free).
    pub fn file_name(&self) -> Option<String> {
        let r = self.record.as_ref()?;
        let len = u16::from_le_bytes([r[2], r[3]]);
        (len != 0 || r[0] & 2 != 0).then(|| r[4..14].iter().map(|&b| b as char).collect())
    }
}

/// A microdrive cartridge: the tape loop and its write-protect tab.
#[derive(Clone, PartialEq, Eq)]
pub struct Cartridge {
    cells: Vec<u16>,
    write_protected: bool,
    modified: bool,
    /// Sectors in the image this came from (or the blank size): `to_mdr`
    /// writes at least this many.
    nominal_sectors: usize,
}

impl fmt::Debug for Cartridge {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Cartridge")
            .field("cells", &self.cells.len())
            .field("write_protected", &self.write_protected)
            .field("modified", &self.modified)
            .field("nominal_sectors", &self.nominal_sectors)
            .finish()
    }
}

impl Cartridge {
    /// A new, unformatted cartridge long enough for 254 sectors.
    pub fn blank() -> Cartridge {
        Cartridge::blank_with_sectors(MAX_SECTORS)
    }

    /// An unformatted cartridge whose loop holds `sectors` FORMAT sectors
    /// (1..=254; real cartridges hold 170-200).
    pub fn blank_with_sectors(sectors: usize) -> Cartridge {
        let sectors = sectors.clamp(1, MAX_SECTORS);
        Cartridge {
            cells: vec![GAP; sectors * SECTOR_CELLS],
            write_protected: false,
            modified: false,
            nominal_sectors: sectors,
        }
    }

    /// Load an `.mdr` image. Sectors whose 543 bytes are all the same value
    /// are left unformatted (erased tape); every other sector is laid out as
    /// a header block and a record block.
    pub fn from_mdr(data: &[u8]) -> Result<Cartridge, MdrError> {
        let sectors = data.len() / MDR_SECTOR_LEN;
        let extra = data.len() % MDR_SECTOR_LEN;
        if sectors == 0 || extra > 1 {
            return Err(MdrError::BadLength(data.len()));
        }
        if sectors > MAX_SECTORS {
            return Err(MdrError::TooManySectors(sectors));
        }
        let mut cart = Cartridge::blank_with_sectors(sectors);
        cart.write_protected = extra == 1 && data[data.len() - 1] != 0;
        for (i, sector) in data.as_chunks::<MDR_SECTOR_LEN>().0.iter().enumerate() {
            if sector.iter().all(|&b| b == sector[0]) {
                continue;
            }
            let base = i * SECTOR_CELLS;
            cart.put_block(base, &sector[..HEADER_LEN]);
            cart.put_block(base + RECORD_OFFSET, &sector[HEADER_LEN..]);
        }
        Ok(cart)
    }

    /// Preamble, block and two trailing zero bytes (what the ROM's write
    /// routines leave), starting at cell `at`.
    fn put_block(&mut self, at: usize, block: &[u8]) {
        let bytes = PREAMBLE.iter().chain(block).chain(&[0u8, 0]);
        for (k, &b) in bytes.enumerate() {
            let n = (at + k) % self.cells.len();
            self.cells[n] = b as u16;
        }
    }

    /// The cartridge as an `.mdr` image: the sectors in tape order (from the
    /// first header after a gap at or before cell 0), padded with zero
    /// sectors to the cartridge's nominal size, then the write-protect byte.
    pub fn to_mdr(&self) -> Vec<u8> {
        let sectors = self.sectors();
        let count = sectors.len().max(self.nominal_sectors).min(MAX_SECTORS);
        let mut out = vec![0u8; count * MDR_SECTOR_LEN + 1];
        for (i, s) in sectors.iter().take(count).enumerate() {
            let o = i * MDR_SECTOR_LEN;
            out[o..o + HEADER_LEN].copy_from_slice(&s.header);
            if let Some(r) = &s.record {
                out[o + HEADER_LEN..o + MDR_SECTOR_LEN].copy_from_slice(&r[..]);
            }
        }
        out[count * MDR_SECTOR_LEN] = self.write_protected as u8;
        out
    }

    /// Where the blocks are: for each, the cell of its first byte (after the
    /// preamble), its length up to the next gap, and whether it is a header
    /// (first byte odd). In tape order from cell 0. For tape maps and tests.
    pub fn block_map(&self) -> Vec<BlockInfo> {
        let len = self.cells.len();
        let mut scan = Scanner::default();
        let mut out: Vec<BlockInfo> = Vec::new();
        let mut open = false;
        for n in 0..len {
            let cell = self.cells[n];
            match scan.feed(cell) {
                Some(b) => {
                    if !open {
                        out.push(BlockInfo { start: n, len: 0, header: b & 1 != 0 });
                        open = true;
                    }
                    out.last_mut().unwrap().len += 1;
                }
                None => open = false,
            }
        }
        out
    }

    /// Every block on the tape, in tape order: the bytes from the end of a
    /// preamble to the next gap (or once round the loop).
    fn blocks(&self) -> Vec<Vec<u8>> {
        let len = self.cells.len();
        // Start just after the last gap cell at or before cell 0, so that no
        // block is cut in two and an imported image keeps its sector order.
        let start = (0..len).map(|k| (len - k) % len).find(|&n| self.cells[n] == GAP);
        let Some(start) = start else {
            // No gap anywhere: not a usable tape.
            return Vec::new();
        };
        let mut scan = Scanner::default();
        let mut blocks = Vec::new();
        let mut current: Option<Vec<u8>> = None;
        for k in 1..=len {
            let cell = self.cells[(start + k) % len];
            match scan.feed(cell) {
                Some(b) => current.get_or_insert_with(Vec::new).push(b),
                None => {
                    if let Some(block) = current.take() {
                        blocks.push(block);
                    }
                    if scan.synced {
                        current = Some(Vec::new());
                    }
                }
            }
        }
        if let Some(block) = current.take() {
            blocks.push(block);
        }
        blocks
    }

    /// The sectors on the tape, in tape order: each header block with the
    /// first record block after it (a record that comes before any header
    /// belongs to the last header, the loop being endless). Truncated blocks
    /// are ignored.
    pub fn sectors(&self) -> Vec<Sector> {
        let mut sectors: Vec<Sector> = Vec::new();
        let mut orphan: Option<Box<[u8; RECORD_LEN]>> = None;
        for block in self.blocks() {
            if block.is_empty() {
                continue;
            }
            if block[0] & 1 != 0 {
                if block.len() >= HEADER_LEN {
                    let mut header = [0u8; HEADER_LEN];
                    header.copy_from_slice(&block[..HEADER_LEN]);
                    sectors.push(Sector { header, record: None });
                }
            } else if block.len() >= RECORD_LEN {
                let mut record = Box::new([0u8; RECORD_LEN]);
                record.copy_from_slice(&block[..RECORD_LEN]);
                match sectors.last_mut() {
                    Some(s) if s.record.is_none() => s.record = Some(record),
                    Some(_) => {}
                    None => orphan = Some(record),
                }
            }
        }
        if let (Some(r), Some(last)) = (orphan, sectors.last_mut())
            && last.record.is_none()
        {
            last.record = Some(r);
        }
        sectors
    }

    pub fn write_protected(&self) -> bool {
        self.write_protected
    }

    pub fn set_write_protected(&mut self, on: bool) {
        self.write_protected = on;
    }

    /// Something was written or erased since loading (or the last
    /// [`clear_modified`](Self::clear_modified)).
    pub fn is_modified(&self) -> bool {
        self.modified
    }

    pub fn clear_modified(&mut self) {
        self.modified = false;
    }

    /// Length of the loop in cells (bytes).
    pub fn len(&self) -> usize {
        self.cells.len()
    }

    pub fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }

    /// Time for the loop to go round once, in T-states.
    pub fn loop_t(&self) -> u64 {
        self.cells.len() as u64 * BYTE_T as u64
    }

    fn set_cell(&mut self, n: usize, v: u16) {
        if self.cells[n] != v {
            self.cells[n] = v;
            self.modified = true;
        }
    }
}

/// Finds the end of a preamble and then passes block bytes on (the IF1
/// ULA's read side).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Scanner {
    pub synced: bool,
    zero: bool,
    ffs: u8,
}

impl Scanner {
    /// A cell has passed the head; returns its byte if it is block data.
    fn feed(&mut self, cell: u16) -> Option<u8> {
        if cell == GAP {
            *self = Scanner::default();
            return None;
        }
        let b = cell as u8;
        if self.synced {
            return Some(b);
        }
        match b {
            0x00 => {
                self.zero = true;
                self.ffs = 0;
            }
            0xFF if self.zero => {
                self.ffs += 1;
                if self.ffs == 2 {
                    *self = Scanner { synced: true, zero: false, ffs: 0 };
                }
            }
            _ => {
                self.zero = false;
                self.ffs = 0;
            }
        }
        None
    }
}

/// What the interface is doing to the tape (its R/W and ERASE outputs).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Mode {
    pub write: bool,
    pub erase: bool,
}

/// The interface's write register: the byte the CPU wrote to port 0xE7
/// that has not reached the tape yet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct WriteReg {
    pub full: bool,
    pub value: u8,
}

/// One drive: motor, head position and the read side of the interface for
/// it.
#[derive(Clone, Debug, Default)]
pub(crate) struct Drive {
    pub cart: Option<Cartridge>,
    pub motor: bool,
    /// Cell under the head.
    pub pos: usize,
    /// When the head reached the start of cell `pos` (motor running).
    t_cell: u64,
    /// T-states into cell `pos` when the motor stopped.
    frac: u32,
    scan: Scanner,
    /// The read register: the last complete block byte, and whether the CPU
    /// has not read it yet.
    data: u8,
    data_full: bool,
    /// A byte of this block was overwritten before the CPU read it.
    lost: bool,
    /// Reads that came after bytes had been lost (the CPU too slow for the
    /// tape).
    pub overruns: u64,
}

impl Drive {
    pub fn set_motor(&mut self, on: bool, now: u64) {
        if on == self.motor {
            return;
        }
        if on {
            self.t_cell = now - self.frac as u64;
        } else {
            self.frac = (now.saturating_sub(self.t_cell) % BYTE_T as u64) as u32;
        }
        self.motor = on;
    }

    pub fn running(&self) -> bool {
        self.motor && self.cart.is_some()
    }

    /// Time of the next cell boundary (motor running).
    pub fn next_boundary(&self) -> u64 {
        self.t_cell + BYTE_T as u64
    }

    /// Run the tape up to `now` in `mode`, taking bytes to write from `wr`.
    pub fn advance(&mut self, now: u64, mode: Mode, wr: &mut WriteReg) {
        if !self.motor {
            return;
        }
        let Some(cart) = self.cart.as_mut() else {
            // No tape: just keep the phase.
            let elapsed = now.saturating_sub(self.t_cell);
            self.t_cell += elapsed - elapsed % BYTE_T as u64;
            return;
        };
        let len = cart.cells.len();
        let mut n = now.saturating_sub(self.t_cell) / BYTE_T as u64;
        if n > 2 * len as u64 {
            // Long unattended run: going round once more is enough to reach
            // the same state (every cell rewritten, the scanner settled).
            let skip = n - len as u64 - n % len as u64;
            self.t_cell += skip * BYTE_T as u64;
            n -= skip;
        }
        let writable = !cart.write_protected;
        for _ in 0..n {
            // Cell `pos` has passed the head (the read side is off while
            // writing).
            if !mode.write {
                let was_synced = self.scan.synced;
                match self.scan.feed(cart.cells[self.pos]) {
                    Some(b) => {
                        self.lost |= self.data_full;
                        self.data = b;
                        self.data_full = true;
                    }
                    // A new block (or a gap): the byte assembly starts
                    // afresh, nothing stale is left to read.
                    None if self.scan.synced != was_synced || !self.scan.synced => {
                        self.data_full = false;
                        self.lost = false;
                    }
                    None => {}
                }
            }
            self.pos = (self.pos + 1) % len;
            self.t_cell += BYTE_T as u64;
            // The next one arrives: write or erase it.
            if mode.write {
                let b = if wr.full { wr.value } else { 0 };
                wr.full = false;
                if writable {
                    cart.set_cell(self.pos, b as u16);
                }
            } else if mode.erase && writable {
                cart.set_cell(self.pos, GAP);
            }
        }
    }

    /// The machine's clock jumped: continue at `now` from the same cell.
    pub fn rebase(&mut self, now: u64) {
        if self.motor {
            self.t_cell = now;
        }
    }

    /// The mode changed: the read circuit loses sync.
    pub fn resync(&mut self) {
        self.scan = Scanner::default();
        self.data_full = false;
        self.lost = false;
    }

    /// GAP (erased tape, or no cartridge), SYNC (preamble found), and the
    /// write-protect input (1 = a cartridge with its tab is in).
    pub fn status(&self) -> (bool, bool, bool) {
        match &self.cart {
            Some(c) => (c.cells[self.pos] == GAP, self.scan.synced, !c.write_protected),
            None => (true, false, false),
        }
    }

    /// Take the read register if a byte is waiting.
    pub fn take_byte(&mut self) -> Option<u8> {
        if self.data_full {
            self.data_full = false;
            if std::mem::take(&mut self.lost) {
                self.overruns += 1;
            }
            Some(self.data)
        } else {
            None
        }
    }

    /// Position on the loop as a fraction (0..1), for a UI.
    pub fn position(&self) -> f64 {
        match &self.cart {
            Some(c) => self.pos as f64 / c.cells.len() as f64,
            None => 0.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A formatted sector as the ROM writes it.
    pub(crate) fn sector_bytes(number: u8, name: &str, file: Option<(&str, &[u8])>) -> Vec<u8> {
        let mut s = vec![0u8; MDR_SECTOR_LEN];
        s[0] = 1;
        s[1] = number;
        let mut cname = [b' '; 10];
        cname[..name.len()].copy_from_slice(name.as_bytes());
        s[4..14].copy_from_slice(&cname);
        s[14] = checksum(&s[..14]);
        let r = &mut s[15..];
        if let Some((fname, data)) = file {
            r[0] = 4 | 2; // EOF, last record
            r[2..4].copy_from_slice(&(data.len() as u16).to_le_bytes());
            let mut f = [b' '; 10];
            f[..fname.len()].copy_from_slice(fname.as_bytes());
            r[4..14].copy_from_slice(&f);
            r[15..15 + data.len()].copy_from_slice(data);
        }
        r[14] = checksum(&r[..14]);
        r[527] = checksum(&r[15..527]);
        s
    }

    fn image(n: usize) -> Vec<u8> {
        let mut img = Vec::new();
        for i in 0..n {
            let file = (i == 3).then_some(("hello", &b"some data"[..]));
            img.extend(sector_bytes((n - i) as u8, "test", file));
        }
        img.push(0);
        img
    }

    #[test]
    fn checksum_is_mod_255() {
        assert_eq!(checksum(&[]), 0);
        assert_eq!(checksum(&[254]), 254);
        assert_eq!(checksum(&[255]), 0);
        assert_eq!(checksum(&[200, 100]), 45);
    }

    #[test]
    fn mdr_round_trip() {
        let img = image(MAX_SECTORS);
        assert_eq!(img.len(), MDR_LEN);
        let cart = Cartridge::from_mdr(&img).unwrap();
        assert_eq!(cart.len(), MAX_SECTORS * SECTOR_CELLS);
        let sectors = cart.sectors();
        assert_eq!(sectors.len(), MAX_SECTORS);
        assert_eq!(sectors[0].number(), 254);
        assert!(sectors[0].header_valid());
        assert_eq!(sectors[0].cartridge_name(), "test      ");
        assert_eq!(sectors[3].file_name().as_deref(), Some("hello     "));
        assert_eq!(sectors[4].file_name(), None);
        assert_eq!(cart.to_mdr(), img);
        assert!(!cart.is_modified());
    }

    #[test]
    fn mdr_short_image_and_write_protect() {
        let mut img = image(180);
        *img.last_mut().unwrap() = 1;
        let cart = Cartridge::from_mdr(&img).unwrap();
        assert!(cart.write_protected());
        assert_eq!(cart.to_mdr(), img);
        // Without the write-protect byte.
        let cart = Cartridge::from_mdr(&img[..img.len() - 1]).unwrap();
        assert!(!cart.write_protected());
        assert_eq!(cart.to_mdr().len(), img.len());
    }

    #[test]
    fn mdr_bad_lengths() {
        assert_eq!(Cartridge::from_mdr(&[]), Err(MdrError::BadLength(0)));
        assert_eq!(Cartridge::from_mdr(&[0; 545]), Err(MdrError::BadLength(545)));
        assert_eq!(Cartridge::from_mdr(&vec![0; 255 * 543 + 1]), Err(MdrError::TooManySectors(255)));
    }

    #[test]
    fn blank_sectors_stay_unformatted() {
        let mut img = image(10);
        // Sector 5 erased (all zero), as other emulators store unused slots.
        img[5 * MDR_SECTOR_LEN..6 * MDR_SECTOR_LEN].fill(0);
        let cart = Cartridge::from_mdr(&img).unwrap();
        assert_eq!(cart.sectors().len(), 9);
        // Exported: the nine sectors in order, then a zero sector.
        let out = cart.to_mdr();
        assert_eq!(out.len(), img.len());
        assert_eq!(out[5 * MDR_SECTOR_LEN..6 * MDR_SECTOR_LEN], img[6 * MDR_SECTOR_LEN..7 * MDR_SECTOR_LEN]);
        assert!(out[9 * MDR_SECTOR_LEN..10 * MDR_SECTOR_LEN].iter().all(|&b| b == 0));
    }

    #[test]
    fn blank_cartridge() {
        let cart = Cartridge::blank();
        assert!(cart.sectors().is_empty());
        let mdr = cart.to_mdr();
        assert_eq!(mdr.len(), MDR_LEN);
        assert!(mdr.iter().all(|&b| b == 0));
        assert_eq!(Cartridge::blank_with_sectors(1000).len(), Cartridge::blank().len());
        // About 9.4 s round the loop at 3.5 MHz.
        let secs = cart.loop_t() as f64 / 3.5e6;
        assert!((9.0..10.5).contains(&secs), "{secs}");
    }

    #[test]
    fn record_before_first_header_belongs_to_last() {
        let img = image(4);
        let mut cart = Cartridge::from_mdr(&img).unwrap();
        // Rotate the loop so that it starts between sector 0's header and its
        // record: the scan sees that record first.
        cart.cells.rotate_left(RECORD_OFFSET - 10);
        let s = cart.sectors();
        assert_eq!(s.len(), 4);
        assert_eq!(s[3].number(), 4);
        assert!(s.iter().all(|s| s.record.is_some()));
        assert_eq!(s[3].record.as_ref().unwrap()[..], img[HEADER_LEN..MDR_SECTOR_LEN]);
    }

    fn run(d: &mut Drive, from: u64, to: u64, mode: Mode, wr: &mut WriteReg) -> Vec<(u64, u8)> {
        // Poll every 21 T (an INIR) and collect what arrives.
        let mut got = Vec::new();
        let mut t = from;
        while t < to {
            d.advance(t, mode, wr);
            if let Some(b) = d.take_byte() {
                got.push((t, b));
            }
            t += 21;
        }
        got
    }

    #[test]
    fn loop_timing_and_sync() {
        let img = image(3);
        let cart = Cartridge::from_mdr(&img).unwrap();
        let len = cart.len() as u64;
        let mut d = Drive { cart: Some(cart), ..Default::default() };
        let mut wr = WriteReg::default();
        let mode = Mode::default();
        d.set_motor(true, 1000);
        // At the start the head is on the first preamble byte: not a gap, no sync.
        assert_eq!(d.status(), (false, false, true));
        // The preamble (12 cells) passes, then the header bytes arrive one per cell.
        let got = run(&mut d, 1000, 1000 + 40 * BYTE_T as u64, mode, &mut wr);
        let bytes: Vec<u8> = got.iter().map(|g| g.1).collect();
        assert_eq!(bytes[..15], img[..15]);
        let t0 = 1000 + 13 * BYTE_T as u64; // end of the first header byte
        assert!(got[0].0 >= t0 && got[0].0 < t0 + 21, "{:?}", got[0]);
        for w in got.windows(2).take(14) {
            assert!((w[1].0 - w[0].0).abs_diff(BYTE_T as u64) <= 21);
        }
        // Then the gap after the header: GAP set, sync lost.
        d.advance(1000 + 40 * BYTE_T as u64, mode, &mut wr);
        assert_eq!(d.status(), (true, false, true));
        // A full loop later the head is back where it was (motor stop/start
        // keeps the phase). The caller advances the tape before switching.
        d.advance(1000 + 50 * BYTE_T as u64 + 7, mode, &mut wr);
        d.set_motor(false, 1000 + 50 * BYTE_T as u64 + 7);
        d.set_motor(true, 5_000_000);
        d.advance(5_000_000 + (len - 50) * BYTE_T as u64 - 7, mode, &mut wr);
        assert_eq!(d.pos, 0);
    }

    #[test]
    fn write_and_erase() {
        let mut d = Drive { cart: Some(Cartridge::blank_with_sectors(1)), ..Default::default() };
        let mut wr = WriteReg::default();
        d.set_motor(true, 0);
        let write = Mode { write: true, erase: true };
        // Write a preamble and three bytes, one per cell boundary.
        let mut t = 10;
        for &b in PREAMBLE.iter().chain(&[0x12u8, 0x34, 0x56, 0x00]) {
            d.advance(t, write, &mut wr);
            if wr.full {
                // The CPU waits for the register to empty.
                t = d.next_boundary();
                d.advance(t, write, &mut wr);
            }
            wr = WriteReg { full: true, value: b };
            t += 21;
        }
        // Write off, erase on for a few cells, then read back.
        d.advance(t + 30, Mode { write: false, erase: true }, &mut wr);
        wr.full = false;
        d.advance(t + 30 + 5 * BYTE_T as u64, Mode { write: false, erase: true }, &mut wr);
        let cart = d.cart.as_ref().unwrap();
        assert!(cart.is_modified());
        let cells: Vec<u16> = cart.cells[1..18].to_vec();
        let mut want: Vec<u16> = PREAMBLE.iter().chain(&[0x12u8, 0x34, 0x56]).map(|&b| b as u16).collect();
        want.extend([GAP; 2]);
        assert_eq!(cells[..17], want[..], "{cells:x?}");
        // Write-protected cartridges are not touched.
        let mut d = Drive { cart: Some(Cartridge::blank_with_sectors(1)), ..Default::default() };
        d.cart.as_mut().unwrap().set_write_protected(true);
        d.set_motor(true, 0);
        d.advance(10_000, write, &mut WriteReg { full: true, value: 0x55 });
        assert!(!d.cart.as_ref().unwrap().is_modified());
        assert_eq!(d.status(), (true, false, false));
    }

    #[test]
    fn no_cartridge_reads_as_gap() {
        let mut d = Drive::default();
        d.set_motor(true, 0);
        d.advance(100_000, Mode::default(), &mut WriteReg::default());
        assert_eq!(d.status(), (true, false, false));
        assert_eq!(d.take_byte(), None);
    }
}
