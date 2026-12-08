//! WD1793 / KR1818VG93 floppy disk controller as wired in the Beta 128.
//!
//! The controller is advanced lazily: every access passes the absolute CPU
//! time `t`, and [`Wd1793::advance`] runs the command state machine and the
//! index pulses up to it, one event at a time. Events fall on exact byte
//! cell boundaries computed from the absolute time (no drift), so the
//! rotational position of every sector, the DRQ rate and the lost-data
//! window are those of a real 300 rpm drive.
//!
//! Beta 128 wiring modelled here (from the system register at port 0xFF):
//! drive select (bits 0-1), /MR (bit 2), HLT (bit 3, also forcing /IP
//! active when 0), side (bit 4, 0 = side 1), /DDEN (bit 6, 1 = FM). The
//! controller's HLD output drives the selected drive's motor and the
//! READY input.

use crate::disk::{CRC_A1A1A1, Disk, MAX_CYLINDERS, Track, crc_byte, crc_bytes};

pub(crate) const NEVER: u64 = u64::MAX;

/// 32 µs MFM byte cells per revolution (300 rpm, 250 kbit/s).
const REV_UNITS: u64 = 6250;
/// Width of the drive's index pulse in 32 µs units (4 ms).
const INDEX_UNITS: u64 = 125;
/// Step rates r1 r0 with the Beta's 1 MHz FDC clock.
const STEP_MS: [u64; 4] = [6, 12, 20, 30];
/// Head settling (V flag) and the E flag delay at 1 MHz.
const SETTLE_MS: u64 = 30;
/// Time from loading the command register to the start of execution.
const COMMIT_US: u64 = 12;
/// Index pulses without finding the ID before RNF / seek error.
const SEARCH_REVS: u32 = 5;
/// Index pulses with the controller idle before HLD drops.
const HLD_IDLE_REVS: u32 = 15;

pub const S_BUSY: u8 = 0x01;
/// DRQ (Type II/III) or index pulse (Type I).
pub const S_DRQ: u8 = 0x02;
pub const S_INDEX: u8 = 0x02;
/// Lost data (Type II/III) or track 0 (Type I).
pub const S_LOST: u8 = 0x04;
pub const S_TRACK0: u8 = 0x04;
pub const S_CRC: u8 = 0x08;
/// Record not found (Type II/III) or seek error (Type I).
pub const S_RNF: u8 = 0x10;
pub const S_SEEK: u8 = 0x10;
/// Record type (deleted data mark) / write fault (Type II/III) or head
/// loaded (Type I).
pub const S_RECORD: u8 = 0x20;
pub const S_HEAD: u8 = 0x20;
pub const S_WP: u8 = 0x40;
pub const S_NOT_READY: u8 = 0x80;

#[derive(Clone, Debug)]
pub(crate) struct Drive {
    pub disk: Option<Disk>,
    pub cyl: u8,
    pub connected: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Idle,
    /// Command register loaded; execution starts at `next`.
    Start,
    /// Type I: a step period has elapsed.
    Step,
    /// Verify settling (Type I) or E delay (Type II/III) has elapsed.
    Settle,
    /// Waiting for the HLT input (no timed event).
    Hlt,
    /// Looking for an ID field; `next` is the end of the next one.
    Search,
    /// Read sector: no data mark in the window, RNF at `next`.
    NoDataMark,
    /// Read sector: data byte `count` complete.
    ReadByte,
    /// Read sector: CRC complete.
    ReadCrc,
    /// Read address: ID byte `count` complete.
    AddrByte,
    /// Write sector: end of gap 2, write gate decision.
    WriteGap,
    /// Write sector: byte cell `count` of the data field begins.
    WriteByte,
    /// Write sector: CRC and the FF byte written.
    WriteDone,
    /// Read / write track: waiting for the index pulse.
    TrackIndex,
    /// Read track: byte `count` complete.
    TrackRead,
    /// Write track: byte cell `count` begins.
    TrackWrite,
}

/// The controller with its four drives.
#[derive(Clone, Debug)]
pub(crate) struct Wd1793 {
    cpu_hz: u64,
    // Registers and output lines.
    status: u8,
    pub track: u8,
    pub sector: u8,
    pub data: u8,
    pub cmd: u8,
    pub intrq: bool,
    pub drq: bool,
    intrq_cond: u8,
    type1: bool,
    pub hld: bool,
    /// The Beta 128 system register (port 0xFF).
    pub sys: u8,
    pub drives: [Drive; 4],
    // State machine.
    phase: Phase,
    next: u64,
    now: u64,
    /// Index edges up to this time have been processed.
    idx_seen: u64,
    /// Density of the running command (FM = true).
    fm: bool,
    /// Absolute byte cell (in the command's density) the phase refers to.
    pos: u64,
    count: usize,
    len: usize,
    index_count: u32,
    idle_revs: u32,
    dir_in: bool,
    crc: u16,
    /// Write track: the second CRC byte goes into the current cell.
    crc_low: bool,
    id_buf: [u8; 6],
    /// A read command has finished but its last byte is still in the data
    /// register: BUSY and INTRQ wait until the CPU takes it.
    end_pending: bool,
}

impl Wd1793 {
    pub(crate) fn new(cpu_hz: u32) -> Wd1793 {
        let mut w = Wd1793 {
            cpu_hz: cpu_hz.max(100_000) as u64,
            status: 0,
            track: 0,
            sector: 1,
            data: 0,
            cmd: 0x03,
            intrq: false,
            drq: false,
            intrq_cond: 0,
            type1: true,
            hld: false,
            sys: 0,
            drives: std::array::from_fn(|_| Drive {
                disk: None,
                cyl: 0,
                connected: true,
            }),
            phase: Phase::Idle,
            next: NEVER,
            now: 0,
            idx_seen: 0,
            fm: false,
            pos: 0,
            count: 0,
            len: 0,
            index_count: 0,
            idle_revs: 0,
            dir_in: false,
            crc: 0,
            crc_low: false,
            id_buf: [0; 6],
            end_pending: false,
        };
        w.master_reset();
        w
    }

    // ---- time -------------------------------------------------------------

    #[inline]
    fn unit_at(&self, t: u64) -> u64 {
        (t as u128 * 31250 / self.cpu_hz as u128) as u64
    }

    #[inline]
    fn unit_time(&self, u: u64) -> u64 {
        ((u as u128 * self.cpu_hz as u128).div_ceil(31250)) as u64
    }

    #[inline]
    fn cu(&self) -> u64 {
        if self.fm { 2 } else { 1 }
    }

    /// The byte cell under the head at `t`.
    #[inline]
    fn cell_at(&self, t: u64) -> u64 {
        self.unit_at(t) / self.cu()
    }

    #[inline]
    fn cell_start(&self, c: u64) -> u64 {
        self.unit_time(c * self.cu())
    }

    #[inline]
    fn cell_end(&self, c: u64) -> u64 {
        self.unit_time((c + 1) * self.cu())
    }

    fn us(&self, n: u64) -> u64 {
        (n as u128 * self.cpu_hz as u128 / 1_000_000) as u64
    }

    fn ms(&self, n: u64) -> u64 {
        self.us(n * 1000)
    }

    // ---- wiring -----------------------------------------------------------

    #[inline]
    pub(crate) fn selected(&self) -> usize {
        (self.sys & 3) as usize
    }

    #[inline]
    fn side(&self) -> usize {
        if self.sys & 0x10 != 0 { 0 } else { 1 }
    }

    #[inline]
    fn hlt(&self) -> bool {
        self.sys & 0x08 != 0
    }

    #[inline]
    fn mr_active(&self) -> bool {
        self.sys & 0x04 == 0
    }

    /// READY input: on the Beta 128 it is the controller's own HLD output.
    #[inline]
    fn ready(&self) -> bool {
        self.hld
    }

    fn drive(&self) -> Option<&Drive> {
        let d = &self.drives[self.selected()];
        d.connected.then_some(d)
    }

    /// The selected drive's motor runs (HLD) with a disk in it.
    fn spinning(&self) -> bool {
        self.hld && self.drive().is_some_and(|d| d.disk.is_some())
    }

    fn real_index(&self, t: u64) -> bool {
        self.spinning() && self.unit_at(t) % REV_UNITS < INDEX_UNITS
    }

    /// The /IP input (true = index pulse): the drive's index sensor, or
    /// forced by system register bit 3 = 0.
    fn ip(&self, t: u64) -> bool {
        !self.hlt() || self.real_index(t)
    }

    /// Leading edge of the next index pulse strictly after `after`.
    fn next_index_edge(&self, after: u64) -> u64 {
        if !self.hlt() || !self.spinning() {
            return NEVER;
        }
        let rev = self.unit_at(after) / REV_UNITS + 1;
        self.unit_time(rev * REV_UNITS)
    }

    fn tr00(&self) -> bool {
        self.drive().is_some_and(|d| d.cyl == 0)
    }

    fn write_protected(&self) -> bool {
        self.drive()
            .is_some_and(|d| d.disk.as_ref().is_none_or(|k| k.write_protected()))
    }

    /// The track under the head, if it can be read in the command's density.
    fn cur_track(&self) -> Option<&Track> {
        let d = self.drive()?;
        let t = d.disk.as_ref()?.track(d.cyl, self.side())?;
        (t.formatted() && t.fm == self.fm).then_some(t)
    }

    fn byte_at(&self, c: u64) -> u8 {
        match self.cur_track() {
            Some(t) => t.data[(c % t.len() as u64) as usize],
            None => 0,
        }
    }

    fn write_cell(&mut self, c: u64, v: u8, mark: bool) {
        let (sel, side, fm) = (self.selected(), self.side(), self.fm);
        let d = &mut self.drives[sel];
        if !d.connected {
            return;
        }
        let cyl = d.cyl;
        if let Some(disk) = d.disk.as_mut()
            && let Some(t) = disk.track_for_write(cyl, side)
        {
            if !t.formatted() || t.fm != fm {
                *t = Track::erased(fm);
            }
            let n = t.len() as u64;
            t.set((c % n) as usize, v, mark);
        }
    }

    // ---- lines and registers ------------------------------------------------

    fn set_hld(&mut self, on: bool) {
        if on == self.hld {
            return;
        }
        self.hld = on;
        self.idle_revs = 0;
        self.idx_seen = self.now;
        if (on && self.intrq_cond & 1 != 0) || (!on && self.intrq_cond & 2 != 0) {
            self.intrq = true;
        }
    }

    fn master_reset(&mut self) {
        self.end_pending = false;
        self.phase = Phase::Idle;
        self.next = NEVER;
        self.status = 0;
        self.drq = false;
        self.intrq = false;
        self.intrq_cond = 0;
        self.cmd = 0x03;
        self.sector = 1;
        self.type1 = true;
        self.set_hld(false);
    }

    /// Status register without side effects (for debuggers).
    pub(crate) fn peek_status(&self, t: u64) -> u8 {
        let t = t.max(self.now);
        let mut s = self.status & !(S_NOT_READY | S_DRQ);
        if !self.mr_active() && !self.ready() {
            s |= S_NOT_READY;
        }
        if self.type1 {
            s &= !(S_WP | S_HEAD | S_TRACK0 | S_INDEX);
            if self.write_protected() {
                s |= S_WP;
            }
            if self.hld && self.hlt() {
                s |= S_HEAD;
            }
            if self.tr00() {
                s |= S_TRACK0;
            }
            if self.ip(t) {
                s |= S_INDEX;
            }
        } else if self.drq {
            s |= S_DRQ;
        }
        s
    }

    pub(crate) fn read_status(&mut self, t: u64) -> u8 {
        self.advance(t);
        if self.intrq_cond & 8 == 0 {
            self.intrq = false;
        }
        self.peek_status(t)
    }

    pub(crate) fn read_data(&mut self, t: u64) -> u8 {
        self.advance(t);
        self.drq = false;
        if self.end_pending {
            self.end_pending = false;
            self.end();
        }
        self.data
    }

    pub(crate) fn write_data(&mut self, v: u8, t: u64) {
        self.advance(t);
        if !self.mr_active() {
            self.data = v;
            self.drq = false;
        }
    }

    pub(crate) fn write_track_reg(&mut self, v: u8, t: u64) {
        self.advance(t);
        if !self.mr_active() {
            self.track = v;
        }
    }

    pub(crate) fn write_sector_reg(&mut self, v: u8, t: u64) {
        self.advance(t);
        if !self.mr_active() {
            self.sector = v;
        }
    }

    pub(crate) fn busy(&self) -> bool {
        self.status & S_BUSY != 0
    }

    pub(crate) fn write_command(&mut self, v: u8, t: u64) {
        self.advance(t);
        if self.mr_active() {
            return;
        }
        // Loading the command register resets INTRQ (die logic; this also
        // ends a D8 immediate interrupt).
        self.intrq = false;
        if v & 0xF0 == 0xD0 {
            self.force_interrupt(v);
            return;
        }
        // The datasheet says only Force Interrupt may be loaded while busy;
        // the chip accepts any command, which replaces the running one (as
        // in MAME). TR-DOS relies on it: with no disk, a READ SECTOR never
        // ends (no index pulses) and TR-DOS's retry issues a RESTORE.
        self.end_pending = false;
        self.cmd = v;
        self.intrq_cond = 0;
        self.status |= S_BUSY;
        self.type1 = v & 0x80 == 0;
        self.drq = false;
        self.phase = Phase::Start;
        let us = if self.sys & 0x40 != 0 {
            COMMIT_US * 2
        } else {
            COMMIT_US
        };
        self.next = self.now + self.us(us);
    }

    fn force_interrupt(&mut self, v: u8) {
        self.end_pending = false;
        if self.busy() {
            self.phase = Phase::Idle;
            self.next = NEVER;
            self.status &= !S_BUSY;
        } else {
            self.type1 = true;
            self.status = 0;
        }
        self.drq = false;
        self.idle_revs = 0;
        self.cmd = v;
        self.intrq_cond = v & 0x0F;
        if v & 8 != 0 {
            self.intrq = true;
        }
    }

    /// System register write (port 0xFF).
    pub(crate) fn write_system(&mut self, v: u8, t: u64) {
        self.advance(t);
        let old = self.sys;
        let index_before = self.ip(self.now);
        self.sys = v;
        self.idx_seen = self.now;
        if old & 4 != 0 && v & 4 == 0 {
            self.master_reset();
        } else if old & 4 == 0 && v & 4 != 0 {
            // Leaving master reset runs RESTORE (command 03) whatever READY.
            self.cmd = 0x03;
            self.status = S_BUSY;
            self.type1 = true;
            self.phase = Phase::Start;
            self.next = self.now + self.us(COMMIT_US);
        }
        if !index_before && self.ip(self.now) {
            self.index_edge();
        }
        if v & 8 != 0 && self.phase == Phase::Hlt {
            self.after_hlt();
        }
        self.inputs_changed();
    }

    /// Drive, side, density or disk changed: searches restart from now.
    pub(crate) fn inputs_changed(&mut self) {
        self.idx_seen = self.now;
        if self.phase == Phase::Search {
            self.pos = self.pos.max(self.cell_at(self.now) + 1);
            self.schedule_search();
        }
    }

    // ---- the event loop -------------------------------------------------------

    pub(crate) fn now(&self) -> u64 {
        self.now
    }

    /// Run the controller up to CPU time `t`.
    pub(crate) fn advance(&mut self, t: u64) {
        if t <= self.now {
            return;
        }
        loop {
            let ti = self.next_index_edge(self.idx_seen);
            let te = self.next;
            let n = te.min(ti);
            if n > t {
                break;
            }
            self.now = n;
            if te <= ti {
                self.next = NEVER;
                self.event();
            } else {
                self.idx_seen = ti;
                self.index_edge();
            }
        }
        self.now = t;
    }

    fn end(&mut self) {
        self.phase = Phase::Idle;
        self.next = NEVER;
        if self.drq && self.status & S_LOST == 0 && matches!(self.cmd >> 4, 8 | 9 | 0xC | 0xE) {
            // The final byte has not been read yet (real chips hold BUSY
            // and INTRQ until it is, as MAME found).
            self.end_pending = true;
            return;
        }
        self.status &= !S_BUSY;
        if self.status & S_LOST != 0 && !self.type1 {
            self.drq = false;
        }
        self.intrq = true;
        self.idle_revs = 0;
    }

    fn index_edge(&mut self) {
        match self.phase {
            Phase::Search => {
                self.index_count += 1;
                if self.index_count >= SEARCH_REVS {
                    self.status |= S_RNF; // seek error for Type I
                    self.end();
                }
            }
            Phase::TrackIndex => self.start_track(),
            Phase::TrackRead | Phase::TrackWrite => self.end(),
            Phase::Idle if self.hld && !self.busy() => {
                self.idle_revs += 1;
                if self.idle_revs >= HLD_IDLE_REVS {
                    self.set_hld(false);
                }
            }
            _ => {}
        }
        if self.intrq_cond & 4 != 0 {
            self.intrq = true;
        }
    }

    fn event(&mut self) {
        match self.phase {
            Phase::Idle | Phase::Hlt => {}
            Phase::Start => self.start(),
            Phase::Step => self.step_done(),
            Phase::Settle => {
                if self.hlt() {
                    self.after_hlt();
                } else {
                    self.phase = Phase::Hlt;
                }
            }
            Phase::Search => self.id_found(),
            Phase::NoDataMark => {
                self.status |= S_RNF;
                self.end();
            }
            Phase::ReadByte => self.read_byte(),
            Phase::ReadCrc => self.read_crc(),
            Phase::AddrByte => self.addr_byte(),
            Phase::WriteGap => self.write_gap(),
            Phase::WriteByte => self.write_byte(),
            Phase::WriteDone => {
                if self.cmd & 0x10 != 0 {
                    self.sector = self.sector.wrapping_add(1);
                    self.begin_search();
                } else {
                    self.end();
                }
            }
            Phase::TrackIndex => {}
            Phase::TrackRead => self.track_read_byte(),
            Phase::TrackWrite => self.track_write_byte(),
        }
    }

    // ---- command execution ----------------------------------------------------

    fn start(&mut self) {
        self.fm = self.sys & 0x40 != 0;
        let kind = self.cmd >> 4;
        if kind < 8 {
            self.status &= !(S_CRC | S_SEEK);
            self.type1 = true;
            self.set_hld(self.cmd & 0x08 != 0);
            match kind {
                0 => {
                    self.track = 0xFF;
                    self.data = 0;
                    self.seek_step();
                }
                1 => self.seek_step(),
                _ => {
                    match kind {
                        4 | 5 => self.dir_in = true,
                        6 | 7 => self.dir_in = false,
                        _ => {}
                    }
                    if self.cmd & 0x10 != 0 {
                        self.track = if self.dir_in {
                            self.track.wrapping_add(1)
                        } else {
                            self.track.wrapping_sub(1)
                        };
                    }
                    self.pulse();
                    self.phase = Phase::Step;
                    self.next = self.now + self.ms(STEP_MS[(self.cmd & 3) as usize]);
                }
            }
            return;
        }
        self.status &= !(S_LOST | S_CRC | S_RNF | S_RECORD | S_WP);
        self.type1 = false;
        if !self.ready() {
            self.end();
            return;
        }
        self.set_hld(true);
        if self.cmd & 0x04 != 0 {
            self.phase = Phase::Settle;
            self.next = self.now + self.ms(SETTLE_MS);
        } else if self.hlt() {
            self.after_hlt();
        } else {
            self.phase = Phase::Hlt;
        }
    }

    /// One iteration of the RESTORE / SEEK loop.
    fn seek_step(&mut self) {
        if self.track == self.data {
            if self.cmd >> 4 == 0 && !self.tr00() {
                // 255 steps and still no TRACK 00.
                self.status |= S_SEEK;
                self.end();
                return;
            }
            self.verify();
            return;
        }
        self.dir_in = self.data > self.track;
        if !self.dir_in && self.tr00() {
            self.track = 0;
            self.verify();
            return;
        }
        self.pulse();
        self.track = if self.dir_in {
            self.track.wrapping_add(1)
        } else {
            self.track.wrapping_sub(1)
        };
        self.phase = Phase::Step;
        self.next = self.now + self.ms(STEP_MS[(self.cmd & 3) as usize]);
    }

    fn step_done(&mut self) {
        if self.cmd >> 4 <= 1 {
            self.seek_step();
        } else {
            self.verify();
        }
    }

    /// Step pulse to the selected drive.
    fn pulse(&mut self) {
        let sel = self.selected();
        let d = &mut self.drives[sel];
        if d.connected {
            d.cyl = if self.dir_in {
                (d.cyl + 1).min(MAX_CYLINDERS as u8 - 1)
            } else {
                d.cyl.saturating_sub(1)
            };
        }
    }

    fn verify(&mut self) {
        if self.cmd & 0x04 == 0 {
            self.end();
            return;
        }
        self.set_hld(true);
        self.phase = Phase::Settle;
        self.next = self.now + self.ms(SETTLE_MS);
    }

    /// The head is loaded and engaged: carry on with the command.
    fn after_hlt(&mut self) {
        match self.cmd >> 4 {
            0..=7 | 8 | 9 | 0xC => self.begin_search(),
            0xA | 0xB => {
                if self.write_protected() {
                    self.status |= S_WP;
                    self.end();
                } else {
                    self.begin_search();
                }
            }
            0xE => self.phase = Phase::TrackIndex,
            0xF => {
                if self.write_protected() {
                    self.status |= S_WP;
                    self.end();
                } else {
                    self.drq = true;
                    self.phase = Phase::TrackIndex;
                }
            }
            _ => self.end(),
        }
    }

    fn begin_search(&mut self) {
        self.index_count = 0;
        self.phase = Phase::Search;
        self.pos = self.cell_at(self.now) + 1;
        self.schedule_search();
    }

    /// Schedule the event for the next ID mark at or after cell `pos`: the
    /// end of the mark for READ ADDRESS (its bytes are transferred as they
    /// pass), the end of the ID's CRC otherwise.
    fn schedule_search(&mut self) {
        self.next = NEVER;
        let Some(t) = self.cur_track() else { return };
        let n = t.len() as u64;
        let found = (self.pos..self.pos + n).find(|&c| t.is_mark((c % n) as usize, |b| b == 0xFE));
        if let Some(c) = found {
            self.pos = c;
            self.next = if self.cmd >> 4 == 0xC {
                self.cell_end(c)
            } else {
                self.cell_end(c + 6)
            };
        }
    }

    /// ID mark at cell `pos` has passed (READ ADDRESS) or the whole ID.
    fn id_found(&mut self) {
        let id_cell = self.pos;
        let Some(t) = self.cur_track() else {
            self.pos = id_cell + 1;
            self.schedule_search();
            return;
        };
        let n = t.len() as u64;
        let (id, crc_ok) = t.id_at((id_cell % n) as usize);
        // Data mark (position, mark byte) for READ SECTOR.
        let dam = t
            .data_mark_after((id_cell % n) as usize)
            .map(|d| (d as u64, t.data[d % n as usize]));
        let kind = self.cmd >> 4;
        if kind == 0xC {
            self.pos = id_cell + 1;
            self.count = 0;
            self.phase = Phase::AddrByte;
            self.next = self.cell_end(self.pos);
            return;
        }
        self.pos = id_cell + 7;
        if kind < 8 {
            // Verify: the first ID with a good CRC decides.
            if !crc_ok {
                self.status |= S_CRC;
                self.schedule_search();
            } else {
                self.status &= !S_CRC;
                if id[0] != self.track {
                    self.status |= S_SEEK;
                }
                self.end();
            }
            return;
        }
        let side_ok = self.cmd & 0x02 == 0 || (id[1] & 1) == (self.cmd >> 3) & 1;
        if id[0] != self.track || id[2] != self.sector || !side_ok {
            self.schedule_search();
            return;
        }
        if !crc_ok {
            self.status |= S_CRC;
            self.schedule_search();
            return;
        }
        self.status &= !S_CRC;
        self.len = 128 << (id[3] & 3);
        if kind <= 9 {
            match dam {
                None => {
                    self.phase = Phase::NoDataMark;
                    let window = if self.fm { 30 } else { 43 };
                    self.next = self.cell_end(id_cell + 6 + window);
                }
                Some((dam, mark)) => {
                    let dam_cell = id_cell + (dam + n - id_cell % n) % n;
                    if mark <= 0xF9 {
                        self.status |= S_RECORD;
                    }
                    self.crc = crc_byte(if self.fm { 0xFFFF } else { CRC_A1A1A1 }, mark);
                    self.pos = dam_cell + 1;
                    self.count = 0;
                    self.phase = Phase::ReadByte;
                    self.next = self.cell_end(self.pos);
                }
            }
        } else {
            // Write sector: DRQ now, the first byte must arrive within gap 2.
            self.drq = true;
            let gap = if self.fm { 11 } else { 22 };
            self.pos = id_cell + 7 + gap;
            self.phase = Phase::WriteGap;
            self.next = self.cell_start(self.pos);
        }
    }

    fn transfer_in(&mut self, b: u8) {
        if self.drq {
            self.status |= S_LOST;
        }
        self.data = b;
        self.drq = true;
    }

    fn read_byte(&mut self) {
        let b = self.byte_at(self.pos + self.count as u64);
        self.transfer_in(b);
        self.crc = crc_byte(self.crc, b);
        self.count += 1;
        if self.count < self.len {
            self.next = self.cell_end(self.pos + self.count as u64);
        } else {
            self.phase = Phase::ReadCrc;
            self.next = self.cell_end(self.pos + self.len as u64 + 1);
        }
    }

    fn read_crc(&mut self) {
        let c = self.pos + self.len as u64;
        let stored = (self.byte_at(c) as u16) << 8 | self.byte_at(c + 1) as u16;
        if stored != self.crc {
            self.status |= S_CRC;
            self.end();
        } else if self.cmd & 0x10 != 0 {
            self.sector = self.sector.wrapping_add(1);
            self.begin_search();
        } else {
            self.end();
        }
    }

    fn addr_byte(&mut self) {
        let b = self.byte_at(self.pos + self.count as u64);
        self.transfer_in(b);
        self.id_buf[self.count] = b;
        self.count += 1;
        if self.count < 6 {
            self.next = self.cell_end(self.pos + self.count as u64);
            return;
        }
        let start = if self.fm { 0xFFFF } else { CRC_A1A1A1 };
        let crc = crc_bytes(
            start,
            std::iter::once(0xFE).chain(self.id_buf[..4].iter().copied()),
        );
        if crc != (self.id_buf[4] as u16) << 8 | self.id_buf[5] as u16 {
            self.status |= S_CRC;
        }
        self.sector = self.id_buf[0];
        self.end();
    }

    fn write_gap(&mut self) {
        if self.drq {
            self.status |= S_LOST;
            self.end();
            return;
        }
        let c = self.pos;
        let mark = if self.cmd & 1 != 0 { 0xF8 } else { 0xFB };
        let mut k = 0;
        for _ in 0..if self.fm { 6 } else { 12 } {
            self.write_cell(c + k, 0x00, false);
            k += 1;
        }
        if self.fm {
            self.write_cell(c + k, mark, true);
            self.crc = crc_byte(0xFFFF, mark);
        } else {
            for _ in 0..3 {
                self.write_cell(c + k, 0xA1, true);
                k += 1;
            }
            self.write_cell(c + k, mark, false);
            self.crc = crc_byte(CRC_A1A1A1, mark);
        }
        self.pos = c + k + 1;
        self.count = 0;
        self.phase = Phase::WriteByte;
        self.next = self.cell_start(self.pos);
    }

    fn write_byte(&mut self) {
        let b = if self.drq {
            self.status |= S_LOST;
            0x00
        } else {
            self.data
        };
        let c = self.pos + self.count as u64;
        self.write_cell(c, b, false);
        self.crc = crc_byte(self.crc, b);
        self.count += 1;
        if self.count < self.len {
            self.drq = true;
            self.next = self.cell_start(c + 1);
        } else {
            let crc = self.crc;
            self.write_cell(c + 1, (crc >> 8) as u8, false);
            self.write_cell(c + 2, crc as u8, false);
            self.write_cell(c + 3, 0xFF, false);
            self.phase = Phase::WriteDone;
            self.next = self.cell_end(c + 3);
        }
    }

    /// Index pulse during READ TRACK / WRITE TRACK: the transfer starts.
    fn start_track(&mut self) {
        self.pos = self.cell_at(self.now);
        self.count = 0;
        if self.cmd >> 4 == 0xE {
            self.phase = Phase::TrackRead;
            self.next = self.cell_end(self.pos);
        } else if self.drq {
            // Nothing in the data register when the index came.
            self.status |= S_LOST;
            self.end();
        } else {
            self.crc_low = false;
            self.crc = 0xFFFF;
            self.phase = Phase::TrackWrite;
            self.next = self.now;
        }
    }

    fn rev_cells(&self) -> usize {
        (REV_UNITS / self.cu()) as usize
    }

    fn track_read_byte(&mut self) {
        let b = self.byte_at(self.pos + self.count as u64);
        self.transfer_in(b);
        self.count += 1;
        self.next = self.cell_end(self.pos + self.count as u64);
    }

    fn track_write_byte(&mut self) {
        if self.count >= self.rev_cells() {
            self.end(); // back at the index
            return;
        }
        let c = self.pos + self.count as u64;
        self.count += 1;
        self.next = self.cell_start(c + 1);
        if self.crc_low {
            self.crc_low = false;
            self.write_cell(c, self.crc as u8, false);
            return;
        }
        let v = if self.drq {
            self.status |= S_LOST;
            0x00
        } else {
            self.data
        };
        self.drq = true;
        match (self.fm, v) {
            (false, 0xF5) => {
                self.write_cell(c, 0xA1, true);
                self.crc = CRC_A1A1A1;
            }
            (false, 0xF6) => self.write_cell(c, 0xC2, true),
            (_, 0xF7) => {
                self.write_cell(c, (self.crc >> 8) as u8, false);
                self.crc_low = true;
            }
            (true, 0xF8..=0xFB | 0xFE) => {
                self.write_cell(c, v, true);
                self.crc = crc_byte(0xFFFF, v);
            }
            (true, 0xFC) => {
                self.write_cell(c, v, true);
                self.crc = crc_byte(self.crc, v);
            }
            _ => {
                self.write_cell(c, v, false);
                self.crc = crc_byte(self.crc, v);
            }
        }
    }

    // ---- snapshots ------------------------------------------------------------

    /// The latched status bits (for save states).
    pub(crate) fn raw_status(&self) -> u8 {
        self.status
    }

    /// Load registers from a snapshot: the controller is idle afterwards.
    pub(crate) fn load_registers(&mut self, status: u8, track: u8, sector: u8, data: u8, cmd: u8) {
        self.phase = Phase::Idle;
        self.next = NEVER;
        self.status = status & !S_BUSY;
        self.track = track;
        self.sector = sector;
        self.data = data;
        self.cmd = cmd;
        self.type1 = cmd & 0x80 == 0 || cmd & 0xF0 == 0xD0;
        self.drq = false;
        self.intrq = false;
        self.intrq_cond = 0;
        self.end_pending = false;
    }
}
