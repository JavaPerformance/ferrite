//! NEC µPD765A floppy disk controller as wired in the ZX Spectrum +3.
//!
//! The controller is a discrete-event model driven by the CPU's accesses:
//! every port access (and `set_motor`) first runs [`Upd765::advance`] up to
//! the access time `t`, which processes everything that happened inside the
//! FDC and the drives in between in time order (step pulses, seek ends,
//! ready-line polling, ID fields passing under the head, data bytes
//! arriving, overrun deadlines). Between accesses nothing is computed, so the
//! cost does not depend on how often the CPU polls.
//!
//! Positions on the disk are in *bytes* from the index hole at the
//! encoding's data rate (MFM 250 kbit/s: 6250 bytes per 200 ms revolution;
//! FM: 3125). Absolute byte numbers (revolutions since t = 0 times the track
//! length plus the position) convert exactly to and from T-states, so long
//! sessions do not drift.

use crate::image::{Disk, Sector, Track, size_of_n};
use crate::layout::{self, Encoding, Layout};

/// CPU clock of the +3 in Hz; `t` arguments count T-states of this clock.
pub const CPU_HZ: u64 = 3_546_900;

/// One revolution at 300 rpm (200 ms) in T-states.
const REV: u64 = CPU_HZ / 5;

const fn us(n: u64) -> u64 {
    n * CPU_HZ / 1_000_000
}

/// Motor start until the drive reports READY.
pub(crate) const SPIN_UP: u64 = us(500_000);
/// Motor stop until READY drops.
pub(crate) const SPIN_DOWN: u64 = us(250_000);
/// The FDC polls the ready lines every 1.024 ms at 8 MHz, 2.048 ms at the
/// +3's 4 MHz.
const POLL: u64 = us(2_048);
/// Head settling time after a step pulse: the read channel sees no valid
/// address marks until it has elapsed.
const SETTLE: u64 = us(15_000);
/// Highest cylinder the head can reach (a little beyond 80-track media).
pub(crate) const MAX_CYL: u8 = 83;

// Main status register.
const RQM: u8 = 0x80;
const DIO: u8 = 0x40;
const EXM: u8 = 0x20;
const CB: u8 = 0x10;

// ST0.
const ABNORMAL: u8 = 0x40;
const INVALID: u8 = 0x80;
const READY_CHANGE: u8 = 0xC0;
const SE: u8 = 0x20;
const EC: u8 = 0x10;
const NR: u8 = 0x08;
const HD: u8 = 0x04;

// ST1.
const EN: u8 = 0x80;
const DE: u8 = 0x20;
const OR: u8 = 0x10;
const ND: u8 = 0x04;
const NW: u8 = 0x02;
const MA: u8 = 0x01;

// ST2.
const CM: u8 = 0x40;
const DD: u8 = 0x20;
const WC: u8 = 0x10;
const SH: u8 = 0x08;
const SN: u8 = 0x04;
const BC: u8 = 0x02;
const MD: u8 = 0x01;

// ST3.
const WP: u8 = 0x40;
const RY: u8 = 0x20;
const T0: u8 = 0x10;
const TS: u8 = 0x08;

/// One physical drive.
#[derive(Clone, Debug)]
struct Drive {
    connected: bool,
    disk: Option<Disk>,
    /// Cylinder under the head.
    cyl: u8,
    /// Last step pulse + settling time.
    settled_at: u64,
    motor: bool,
    /// Motor on: READY from this time (if a disk is in).
    ready_from: u64,
    /// Motor off: READY until this time (spinning down).
    ready_until: u64,
    /// Rotation phase: index pulses at `k * REV - phase`.
    phase: u64,
}

impl Drive {
    fn new(connected: bool, phase: u64) -> Drive {
        Drive {
            connected,
            disk: None,
            cyl: 0,
            settled_at: 0,
            motor: false,
            ready_from: 0,
            ready_until: 0,
            phase,
        }
    }

    fn ready(&self, t: u64) -> bool {
        self.connected
            && self.disk.is_some()
            && if self.motor {
                t >= self.ready_from
            } else {
                t < self.ready_until
            }
    }

    /// The next time after `t` at which READY changes by itself.
    fn next_ready_change(&self, t: u64) -> Option<u64> {
        if !self.connected || self.disk.is_none() {
            None
        } else if self.motor {
            (t < self.ready_from).then_some(self.ready_from)
        } else {
            (t < self.ready_until).then_some(self.ready_until)
        }
    }

    /// The first time at or after `t` at which the drive is not ready.
    fn not_ready_at(&self, t: u64) -> u64 {
        if !self.ready(t) {
            t
        } else if self.motor {
            u64::MAX
        } else {
            self.ready_until
        }
    }

    /// Absolute byte number under the head at time `t` (`len` bytes per
    /// revolution).
    fn byte_at(&self, t: u64, len: u64) -> u64 {
        ((t + self.phase) as u128 * len as u128 / REV as u128) as u64
    }

    /// The time at which absolute byte `b` reaches the head.
    fn time_of(&self, b: u64, len: u64) -> u64 {
        ((b as u128 * REV as u128).div_ceil(len as u128) as u64).saturating_sub(self.phase)
    }

    /// The physical side a head-select value reaches: a drive holding a
    /// one-sided image is a single-headed drive and ignores side select.
    fn side(&self, hd: u8) -> u8 {
        match &self.disk {
            Some(d) if d.sides == 2 => hd & 1,
            _ => 0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Command,
    Exec,
    Result,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Op {
    ReadData,
    ReadDeleted,
    WriteData,
    WriteDeleted,
    ReadTrack,
    ReadId,
    Format,
    ScanEqual,
    ScanLowOrEqual,
    ScanHighOrEqual,
}

impl Op {
    fn is_scan(self) -> bool {
        matches!(
            self,
            Op::ScanEqual | Op::ScanLowOrEqual | Op::ScanHighOrEqual
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cmd {
    Data(Op, usize),
    Specify,
    SenseDrive,
    Recalibrate,
    SenseInt,
    Seek,
    Invalid,
}

/// Decode a command byte. Commands without variable bits are decoded
/// completely; the others by their low five bits (MS-DOS formats with 0xCD).
fn decode(b: u8) -> Cmd {
    match b {
        0x03 => return Cmd::Specify,
        0x04 => return Cmd::SenseDrive,
        0x07 => return Cmd::Recalibrate,
        0x08 => return Cmd::SenseInt,
        0x0F => return Cmd::Seek,
        _ => {}
    }
    match b & 0x1F {
        0x02 => Cmd::Data(Op::ReadTrack, 9),
        0x05 => Cmd::Data(Op::WriteData, 9),
        0x06 => Cmd::Data(Op::ReadData, 9),
        0x09 => Cmd::Data(Op::WriteDeleted, 9),
        0x0A => Cmd::Data(Op::ReadId, 2),
        0x0C => Cmd::Data(Op::ReadDeleted, 9),
        0x0D => Cmd::Data(Op::Format, 6),
        0x11 => Cmd::Data(Op::ScanEqual, 9),
        0x19 => Cmd::Data(Op::ScanLowOrEqual, 9),
        0x1D => Cmd::Data(Op::ScanHighOrEqual, 9),
        _ => Cmd::Invalid,
    }
}

fn cmd_len(c: Cmd) -> usize {
    match c {
        Cmd::Data(_, n) => n,
        Cmd::Specify | Cmd::Seek => 3,
        Cmd::SenseDrive | Cmd::Recalibrate => 2,
        Cmd::SenseInt | Cmd::Invalid => 1,
    }
}

/// A SEEK or RECALIBRATE in progress on one unit.
#[derive(Clone, Debug)]
struct SeekOp {
    recal: bool,
    ncn: u8,
    at: u64,
    /// The next action is a step pulse (else a check of PCN / TRACK 0).
    step_next: bool,
    steps: u32,
    /// Finished: ST0 to post at `at`.
    done: Option<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Next {
    /// Look for the next ID field.
    Search,
    /// Wait for the index hole, then `Search` (READ TRACK) or start
    /// formatting.
    Index,
    FormatBegin,
    /// The four ID bytes of a FORMAT sector are in.
    FormatId,
    FormatEnd,
    /// The data field (or the skipped sector) has passed.
    SectorDone,
    Finish,
}

/// A run of bytes exchanged with the CPU, one per byte cell of the disk.
/// Byte `i` is requested (RQM) at absolute byte `first` (i = 0) or
/// `base + i` and must be serviced before `base + i + 1`.
#[derive(Clone, Debug)]
struct Xfer {
    to_fdc: bool,
    buf: Vec<u8>,
    len: usize,
    idx: usize,
    first: u64,
    base: u64,
    /// When the FDC is done with the field (after its CRC).
    end: u64,
    then: Next,
    /// µPD765A: an overrun on the last byte of a sector is not reported.
    quirk: bool,
}

impl Xfer {
    fn req(&self, i: usize) -> u64 {
        if i == 0 {
            self.first
        } else {
            self.base + i as u64
        }
    }

    fn deadline(&self, i: usize) -> u64 {
        self.base + i as u64 + 1
    }
}

#[derive(Clone, Debug)]
enum Stage {
    Wait { at: u64, then: Next },
    Xfer(Xfer),
}

/// Execution phase of a data command.
#[derive(Clone, Debug)]
struct Exec {
    op: Op,
    phys: usize,
    hd: u8,
    mt: bool,
    mf: bool,
    sk: bool,
    eot: u8,
    gpl: u8,
    dtl: u8,
    st0: u8,
    st1: u8,
    st2: u8,
    enc: Encoding,
    stage: Stage,
    /// Physical track and sector of the current transfer.
    cyl: u8,
    side: u8,
    sector: usize,
    crc_error: bool,
    /// Deleted-mark mismatch with SK = 0: stop after this sector.
    stop_after: bool,
    skipped: bool,
    /// SCAN: the disk bytes of the current sector.
    disk_bytes: Vec<u8>,
    /// READ TRACK sectors read / FORMAT sectors written.
    count: u8,
    /// FORMAT: N, SC, D, written sectors and the next sector's position.
    fmt_n: u8,
    fmt_sc: u8,
    fmt_fill: u8,
    fmt: Vec<Sector>,
    fmt_next: u64,
}

/// Next event inside `advance`.
#[derive(Clone, Copy, Debug)]
enum Ev {
    Seek(usize),
    Exec { lost_ready: bool },
    Poll(usize),
}

/// The µPD765A with up to two drives (the +3 has drive A: built in; B: is
/// an external second drive).
#[derive(Clone, Debug)]
pub struct Upd765 {
    drives: [Drive; 2],
    // SPECIFY.
    srt: u8,
    hut: u8,
    hlt: u8,
    nd: bool,
    /// Present cylinder number per unit (the FDC counts four units even
    /// though the +3 only wires US0).
    pcn: [u8; 4],
    seeks: [Option<SeekOp>; 4],
    /// Interrupt status waiting for SENSE INTERRUPT STATUS, per unit.
    pending: [Option<u8>; 4],
    /// The pending status is a seek end (drive busy bit stays set).
    seek_end: [bool; 4],
    /// Ready line as last seen by the polling logic.
    polled: [bool; 4],
    idle_since: u64,
    phase: Phase,
    cmd: [u8; 9],
    cmd_n: usize,
    res: [u8; 7],
    res_n: usize,
    res_i: usize,
    /// INT from entering the result phase of a data command.
    int_result: bool,
    /// Head loaded until (head unload time after the last command).
    head_until: u64,
    /// ID register: C, H, R, N.
    idr: [u8; 4],
    /// Last byte on the data bus.
    latch: u8,
    now: u64,
    exec: Option<Exec>,
}

impl Default for Upd765 {
    fn default() -> Self {
        Self::new()
    }
}

impl Upd765 {
    pub fn new() -> Self {
        Upd765 {
            drives: [Drive::new(true, 0), Drive::new(false, REV / 3)],
            srt: 0,
            hut: 0,
            hlt: 0,
            nd: true,
            pcn: [0; 4],
            seeks: Default::default(),
            pending: [None; 4],
            seek_end: [false; 4],
            polled: [false; 4],
            idle_since: 0,
            phase: Phase::Command,
            cmd: [0; 9],
            cmd_n: 0,
            res: [0; 7],
            res_n: 0,
            res_i: 0,
            int_result: false,
            head_until: 0,
            idr: [0; 4],
            latch: 0xFF,
            now: 0,
            exec: None,
        }
    }

    /// Hardware reset (the +3 has no software-visible reset line; this is
    /// for machine reset).
    pub fn reset(&mut self) {
        self.phase = Phase::Command;
        self.cmd_n = 0;
        self.res_n = 0;
        self.res_i = 0;
        self.exec = None;
        self.seeks = Default::default();
        self.pending = [None; 4];
        self.seek_end = [false; 4];
        self.polled = [false; 4];
        self.idle_since = self.now;
        self.int_result = false;
        self.head_until = 0;
    }

    /// Put a disk in drive 0 (A:) or 1 (B:). Inserting into drive 1 also
    /// connects it.
    pub fn insert(&mut self, drive: usize, disk: Disk) {
        let now = self.now;
        let Some(d) = self.drives.get_mut(drive) else {
            return;
        };
        d.disk = Some(disk);
        d.connected = true;
        // The new disk starts from rest.
        if d.motor {
            d.ready_from = now + SPIN_UP;
        } else {
            d.ready_until = d.ready_until.min(now);
        }
    }

    pub fn eject(&mut self, drive: usize) -> Option<Disk> {
        let d = self.drives.get_mut(drive)?;
        let disk = d.disk.take();
        if !d.motor {
            d.ready_until = d.ready_until.min(self.now);
        }
        disk
    }

    pub fn disk(&self, drive: usize) -> Option<&Disk> {
        self.drives.get(drive)?.disk.as_ref()
    }

    pub fn disk_mut(&mut self, drive: usize) -> Option<&mut Disk> {
        self.drives.get_mut(drive)?.disk.as_mut()
    }

    /// Whether a drive is attached to the cable. Drive 0 (the +3's
    /// internal drive) is connected by default, drive 1 only once a disk
    /// has been inserted into it or this is set. An unconnected drive
    /// returns all its status lines inactive (SENSE DRIVE STATUS: not
    /// ready, not write protected), which is how +3DOS tells that there is
    /// no drive B.
    pub fn set_drive_connected(&mut self, drive: usize, connected: bool) {
        if let Some(d) = self.drives.get_mut(drive) {
            d.connected = connected;
        }
    }

    pub fn drive_connected(&self, drive: usize) -> bool {
        self.drives.get(drive).is_some_and(|d| d.connected)
    }

    /// Cylinder the drive's head is on (for a UI track display).
    pub fn drive_cylinder(&self, drive: usize) -> u8 {
        self.drives.get(drive).map_or(0, |d| d.cyl)
    }

    /// Motor line state (port 0x1FFD bit 3 drives both motors).
    pub fn motor(&self) -> bool {
        self.drives[0].motor
    }

    /// Port 0x1FFD bit 3 (both drives' motors), at time `t`.
    pub fn set_motor(&mut self, on: bool, t: u64) {
        self.advance(t);
        let t = self.now;
        for d in &mut self.drives {
            if on && !d.motor {
                // Still spinning down: ready straight away.
                d.ready_from = if d.ready(t) { t } else { t + SPIN_UP };
                d.motor = true;
            } else if !on && d.motor {
                let was = d.ready(t);
                d.motor = false;
                d.ready_until = if was { t + SPIN_DOWN } else { t };
            }
        }
    }

    /// Port 0x2FFD: main status register.
    pub fn read_status(&mut self, t: u64) -> u8 {
        self.advance(t);
        self.msr()
    }

    /// Port 0x3FFD read: data register.
    pub fn read_data(&mut self, t: u64) -> u8 {
        self.advance(t);
        match self.phase {
            Phase::Result => {
                let v = self.res[self.res_i];
                self.res_i += 1;
                self.int_result = false;
                if self.res_i >= self.res_n {
                    self.phase = Phase::Command;
                    self.idle_since = self.now;
                }
                self.latch = v;
            }
            Phase::Exec => {
                let now = self.now;
                let nd = self.nd;
                if let Some(e) = &mut self.exec
                    && let Stage::Xfer(x) = &mut e.stage
                    && nd
                    && !x.to_fdc
                    && x.idx < x.len
                    && now >= self.drives[e.phys].time_of(x.req(x.idx), e.enc.len)
                {
                    self.latch = x.buf[x.idx];
                    x.idx += 1;
                }
            }
            Phase::Command => {}
        }
        self.latch
    }

    /// Port 0x3FFD write: data register.
    pub fn write_data(&mut self, value: u8, t: u64) {
        self.advance(t);
        self.latch = value;
        match self.phase {
            Phase::Command => {
                self.cmd[self.cmd_n] = value;
                self.cmd_n += 1;
                if self.cmd_n >= cmd_len(decode(self.cmd[0])) {
                    self.cmd_n = 0;
                    self.execute();
                }
            }
            Phase::Exec => {
                let now = self.now;
                let nd = self.nd;
                if let Some(e) = &mut self.exec
                    && let Stage::Xfer(x) = &mut e.stage
                    && nd
                    && x.to_fdc
                    && x.idx < x.len
                    && now >= self.drives[e.phys].time_of(x.req(x.idx), e.enc.len)
                {
                    x.buf.push(value);
                    x.idx += 1;
                }
            }
            Phase::Result => {}
        }
    }

    /// Activity for a drive LED: Some(drive) while a command is accessing
    /// a drive.
    pub fn active_drive(&self) -> Option<usize> {
        if let Some(e) = &self.exec {
            return Some(e.phys);
        }
        (0..4).find(|&u| self.seeks[u].is_some()).map(|u| u & 1)
    }

    /// The FDC's INT output at time `t`. Not wired to the Z80 on the +3;
    /// asserted for each byte request in the non-DMA execution phase, on
    /// entering the result phase of a data command (until the first result
    /// byte is read) and while a seek-end or ready-change status waits for
    /// SENSE INTERRUPT STATUS.
    pub fn interrupt(&mut self, t: u64) -> bool {
        self.advance(t);
        let exec_req = self.phase == Phase::Exec && self.msr() & RQM != 0;
        self.int_result || exec_req || self.pending.iter().any(Option::is_some)
    }

    // ---------------------------------------------------------------
    // Time.

    fn srt_t(&self) -> u64 {
        // (16 - SRT) ms at 8 MHz, doubled at the +3's 4 MHz.
        us(2_000 * (16 - self.srt as u64))
    }

    fn hut_t(&self) -> u64 {
        let units = if self.hut == 0 { 16 } else { self.hut as u64 };
        us(32_000 * units)
    }

    fn hlt_t(&self) -> u64 {
        let units = if self.hlt == 0 { 128 } else { self.hlt as u64 };
        us(4_000 * units)
    }

    /// Bring the controller and drives up to time `t` without accessing a
    /// port (every port access does this implicitly). Calling it before
    /// `insert` / `eject` makes the disk change happen at `t` rather than
    /// at the last access, which matters for the spin-up of a disk
    /// inserted while the motor runs and for the ready-change interrupt.
    pub fn advance(&mut self, t: u64) {
        let t = t.max(self.now);
        loop {
            let mut best: Option<(u64, Ev)> = None;
            let mut consider = |at: u64, ev: Ev| {
                if best.is_none_or(|(b, _)| at < b) {
                    best = Some((at, ev));
                }
            };
            for u in 0..4 {
                if let Some(s) = &self.seeks[u] {
                    consider(s.at.max(self.now), Ev::Seek(u));
                }
            }
            if let Some(e) = &self.exec {
                let (at, lost) = self.exec_time(e);
                consider(at.max(self.now), Ev::Exec { lost_ready: lost });
            }
            if let Some((at, u)) = self.next_poll() {
                consider(at, Ev::Poll(u));
            }
            match best {
                Some((at, ev)) if at <= t => {
                    self.now = at;
                    match ev {
                        Ev::Seek(u) => self.seek_event(u),
                        Ev::Exec { lost_ready } => self.exec_event(lost_ready),
                        Ev::Poll(u) => self.poll_event(u),
                    }
                }
                _ => break,
            }
        }
        self.now = t;
    }

    fn idle(&self) -> bool {
        self.phase == Phase::Command && self.cmd_n == 0
    }

    // ---------------------------------------------------------------
    // Ready polling.

    fn next_poll(&self) -> Option<(u64, usize)> {
        if !self.idle() {
            return None;
        }
        let from = self.now.max(self.idle_since);
        let mut best: Option<(u64, usize)> = None;
        for u in 0..4 {
            let d = &self.drives[u & 1];
            let change = if d.ready(from) != self.polled[u] {
                Some(from)
            } else {
                d.next_ready_change(from)
            };
            if let Some(c) = change {
                let at = c.div_ceil(POLL) * POLL;
                if best.is_none_or(|(b, _)| at < b) {
                    best = Some((at, u));
                }
            }
        }
        best
    }

    fn poll_event(&mut self, u: usize) {
        let r = self.drives[u & 1].ready(self.now);
        if r != self.polled[u] {
            self.polled[u] = r;
            if self.pending[u].is_none() {
                self.pending[u] = Some(READY_CHANGE | u as u8);
            }
        }
    }

    // ---------------------------------------------------------------
    // Seek / recalibrate.

    fn start_seek(&mut self, u: usize, recal: bool, ncn: u8) {
        let t = self.now;
        self.pending[u] = None;
        self.seek_end[u] = false;
        let done = (!self.drives[u & 1].ready(t)).then_some(ABNORMAL | SE | NR | u as u8);
        self.seeks[u] = Some(SeekOp {
            recal,
            ncn,
            at: t,
            step_next: false,
            steps: 0,
            done,
        });
    }

    fn seek_event(&mut self, u: usize) {
        let t = self.now;
        let Some(mut s) = self.seeks[u].take() else {
            return;
        };
        let phys = u & 1;
        if let Some(st0) = s.done {
            if s.recal {
                self.pcn[u] = 0;
            }
            self.pending[u] = Some(st0);
            self.seek_end[u] = true;
            return;
        }
        if !self.drives[phys].ready(t) {
            s.done = Some(ABNORMAL | SE | NR | u as u8);
        } else if s.step_next {
            let out = s.recal || self.pcn[u] > s.ncn;
            let d = &mut self.drives[phys];
            d.cyl = if out {
                d.cyl.saturating_sub(1)
            } else {
                (d.cyl + 1).min(MAX_CYL)
            };
            d.settled_at = t + SETTLE;
            if !s.recal {
                self.pcn[u] = if out {
                    self.pcn[u] - 1
                } else {
                    self.pcn[u] + 1
                };
            }
            s.steps += 1;
            s.step_next = false;
            s.at = t + self.srt_t();
        } else {
            let arrived = if s.recal {
                self.drives[phys].cyl == 0
            } else {
                self.pcn[u] == s.ncn
            };
            if arrived {
                s.done = Some(SE | u as u8);
                s.at = t + us(if s.recal { 20 } else { 10 });
            } else if s.recal && s.steps >= 77 {
                s.done = Some(ABNORMAL | SE | EC | u as u8);
            } else {
                s.step_next = true;
            }
        }
        self.seeks[u] = Some(s);
    }

    // ---------------------------------------------------------------
    // Command phase.

    fn result(&mut self, bytes: &[u8]) {
        self.res[..bytes.len()].copy_from_slice(bytes);
        self.res_n = bytes.len();
        self.res_i = 0;
        self.phase = Phase::Result;
    }

    fn st3(&self, unit: u8, hd: u8) -> u8 {
        let d = &self.drives[unit as usize & 1];
        let mut s = unit | hd << 2;
        if d.connected {
            // The +3 has the drive's write-protect line on the FDC's
            // multiplexed WP/TS pin, so "two side" reads as write protect.
            // An empty drive reports write protect.
            if d.disk.as_ref().is_none_or(|k| k.write_protected) {
                s |= WP | TS;
            }
            if d.ready(self.now) {
                s |= RY;
            }
            if d.cyl == 0 {
                s |= T0;
            }
        }
        s
    }

    fn execute(&mut self) {
        let c = self.cmd;
        let t = self.now;
        match decode(c[0]) {
            Cmd::Invalid => self.result(&[INVALID]),
            Cmd::Specify => {
                self.srt = c[1] >> 4;
                self.hut = c[1] & 0x0F;
                self.hlt = c[2] >> 1;
                self.nd = c[2] & 1 != 0;
                self.idle_since = t;
            }
            Cmd::SenseDrive => {
                let st3 = self.st3(c[1] & 3, c[1] >> 2 & 1);
                self.result(&[st3]);
            }
            Cmd::SenseInt => match (0..4).find(|&u| self.pending[u].is_some()) {
                Some(u) => {
                    let st0 = self.pending[u].take().unwrap_or(INVALID);
                    self.seek_end[u] = false;
                    self.result(&[st0, self.pcn[u]]);
                }
                None => self.result(&[INVALID]),
            },
            Cmd::Recalibrate => {
                self.start_seek(c[1] as usize & 3, true, 0);
                self.idle_since = t;
            }
            Cmd::Seek => {
                self.start_seek(c[1] as usize & 3, false, c[2]);
                self.idle_since = t;
            }
            Cmd::Data(op, _) => self.begin(op),
        }
    }

    // ---------------------------------------------------------------
    // Execution phase.

    fn begin(&mut self, op: Op) {
        let c = self.cmd;
        let t = self.now;
        let unit = c[1] & 3;
        let hd = c[1] >> 2 & 1;
        let mf = c[0] & 0x40 != 0;
        let mut e = Exec {
            op,
            phys: unit as usize & 1,
            hd,
            mt: c[0] & 0x80 != 0,
            mf,
            sk: c[0] & 0x20 != 0,
            eot: c[6],
            gpl: c[7],
            dtl: c[8],
            st0: unit | hd << 2,
            st1: 0,
            st2: 0,
            enc: Encoding::of(!mf),
            stage: Stage::Wait {
                at: t,
                then: Next::Finish,
            },
            cyl: 0,
            side: 0,
            sector: 0,
            crc_error: false,
            stop_after: false,
            skipped: false,
            disk_bytes: Vec::new(),
            count: 0,
            fmt_n: 0,
            fmt_sc: 0,
            fmt_fill: 0,
            fmt: Vec::new(),
            fmt_next: 0,
        };
        match op {
            Op::ReadId => {}
            Op::Format => {
                e.fmt_n = c[2];
                e.fmt_sc = c[3];
                e.gpl = c[4];
                e.fmt_fill = c[5];
            }
            _ => self.idr.copy_from_slice(&c[2..6]),
        }
        self.phase = Phase::Exec;
        let d = &self.drives[e.phys];
        let writes = matches!(op, Op::WriteData | Op::WriteDeleted | Op::Format);
        if !d.ready(t) {
            e.st0 |= ABNORMAL | NR;
        } else if writes && d.disk.as_ref().is_some_and(|k| k.write_protected) {
            e.st0 |= ABNORMAL;
            e.st1 |= NW;
        } else {
            let loaded = t < self.head_until;
            let at = if loaded { t } else { t + self.hlt_t() };
            let then = if matches!(op, Op::ReadTrack | Op::Format) {
                Next::Index
            } else {
                Next::Search
            };
            e.stage = Stage::Wait { at, then };
            self.head_until = u64::MAX;
        }
        self.exec = Some(e);
    }

    /// When the execution phase needs attention next, and whether that is
    /// because the drive stops being ready first.
    fn exec_time(&self, e: &Exec) -> (u64, bool) {
        let d = &self.drives[e.phys];
        let at = match &e.stage {
            Stage::Wait { at, .. } => *at,
            Stage::Xfer(x) => d.time_of(
                if x.idx < x.len {
                    x.deadline(x.idx)
                } else {
                    x.end
                },
                e.enc.len,
            ),
        };
        let lost = d.not_ready_at(self.now);
        if lost < at { (lost, true) } else { (at, false) }
    }

    fn exec_event(&mut self, lost_ready: bool) {
        let Some(mut e) = self.exec.take() else {
            return;
        };
        if lost_ready {
            // Ready went away during execution: IC = 11.
            e.st0 = (e.st0 & 0x07) | READY_CHANGE | NR;
            if e.op == Op::Format {
                self.commit_format(&e);
            }
            return self.finish(e);
        }
        let next = match &mut e.stage {
            Stage::Wait { then, .. } => *then,
            Stage::Xfer(x) => {
                if x.idx < x.len {
                    // Byte x.idx was not serviced in time.
                    if x.quirk && x.idx + 1 == x.len {
                        if x.to_fdc {
                            x.buf.push(0);
                        }
                        x.idx += 1;
                        self.exec = Some(e);
                        return;
                    }
                    e.st0 |= ABNORMAL;
                    e.st1 |= OR;
                    match e.op {
                        Op::WriteData | Op::WriteDeleted => self.commit_write(&e, true),
                        Op::Format => self.commit_format(&e),
                        _ => {}
                    }
                    return self.finish(e);
                }
                x.then
            }
        };
        match next {
            Next::Finish => self.finish(e),
            Next::Index => {
                let d = &self.drives[e.phys];
                let len = e.enc.len;
                let b = d.byte_at(self.now, len);
                let idx = if d.time_of(b, len) == self.now && b.is_multiple_of(len) {
                    b
                } else {
                    (b / len + 1) * len
                };
                let then = if e.op == Op::Format {
                    Next::FormatBegin
                } else {
                    Next::Search
                };
                e.stage = Stage::Wait {
                    at: d.time_of(idx, len),
                    then,
                };
                self.exec = Some(e);
            }
            Next::Search => self.search(e),
            Next::SectorDone => self.sector_done(e),
            Next::FormatBegin => {
                let d = &self.drives[e.phys];
                e.cyl = d.cyl;
                e.side = d.side(e.hd);
                e.fmt_next = d.byte_at(self.now, e.enc.len) + e.enc.pre;
                self.format_sector(e);
            }
            Next::FormatId => {
                let Stage::Xfer(x) = &e.stage else {
                    unreachable!()
                };
                let id = [x.buf[0], x.buf[1], x.buf[2], x.buf[3]];
                self.idr = id;
                let size = size_of_n(e.fmt_n);
                let mut s = Sector::new(id, vec![e.fmt_fill; size]);
                s.copies = 1;
                e.fmt.push(s);
                e.fmt_next += e.enc.data + size as u64 + 2 + e.gpl as u64;
                e.count += 1;
                self.format_sector(e);
            }
            Next::FormatEnd => {
                self.commit_format(&e);
                self.finish(e);
            }
        }
    }

    fn finish(&mut self, e: Exec) {
        let i = self.idr;
        self.result(&[e.st0, e.st1, e.st2, i[0], i[1], i[2], i[3]]);
        self.int_result = true;
        if self.head_until == u64::MAX {
            self.head_until = self.now + self.hut_t();
        }
        self.latch = e.st0;
    }

    /// The track under the head of drive `phys` on `side`, if the FDC can
    /// read it with the command's encoding.
    fn track_view(&self, e: &Exec, cyl: u8, side: u8) -> Option<(&Track, Layout)> {
        let tr = self.drives[e.phys].disk.as_ref()?.track(cyl, side)?;
        (tr.is_fm() != e.mf && tr.readable_rate()).then(|| (tr, Layout::new(tr)))
    }

    /// ID fields passing the head from absolute byte `b0` until the second
    /// index pulse, and that pulse's position.
    fn candidates(layout: Option<&Layout>, b0: u64, len: u64) -> (Vec<(usize, u64)>, u64) {
        let rev0 = b0 / len;
        let stop = (rev0 + 2) * len;
        let mut v = Vec::new();
        if let Some(l) = layout {
            for rev in rev0..rev0 + 2 {
                for i in 0..l.secs.len() {
                    let abs = rev * len + l.mark(i);
                    if abs >= b0 && abs < stop {
                        v.push((i, abs));
                    }
                }
            }
        }
        (v, stop)
    }

    fn search(&mut self, mut e: Exec) {
        let t = self.now;
        let len = e.enc.len;
        let (b0, cyl, side) = {
            let d = &self.drives[e.phys];
            // While the head settles nothing valid is read.
            (d.byte_at(t.max(d.settled_at), len), d.cyl, d.side(e.hd))
        };
        e.cyl = cyl;
        e.side = side;
        let any = matches!(e.op, Op::ReadId | Op::ReadTrack);
        // Find the sector, keeping only plain values once the track has been
        // looked at (the transfer needs the disk mutably).
        let found = {
            let view = self.track_view(&e, cyl, side);
            let (cands, stop) = Self::candidates(view.as_ref().map(|v| &v.1), b0, len);
            let mut found = None;
            if let Some((tr, layout)) = &view {
                for &(i, abs) in &cands {
                    let s = &tr.sectors[i];
                    if any || s.id() == self.idr {
                        found = Some((i, abs - layout.enc.mark, s.clone(), layout.clone()));
                        break;
                    }
                    if s.c != self.idr[0] {
                        e.st2 |= WC;
                        if s.c == 0xFF {
                            e.st2 |= BC;
                        }
                    }
                }
            }
            match found {
                Some(f) => f,
                None => {
                    e.st0 |= ABNORMAL;
                    e.st1 |= match (e.op, cands.is_empty()) {
                        // The datasheet also mentions ND here, but +3DOS
                        // reports "No data" and refuses to FORMAT a new
                        // (unformatted) disk then, which real +3s do format;
                        // Fuse reports MA alone too.
                        (Op::ReadId, _) => MA,
                        (_, true) => MA,
                        (_, false) => ND,
                    };
                    e.stage = Stage::Wait {
                        at: self.drives[e.phys].time_of(stop, len),
                        then: Next::Finish,
                    };
                    self.exec = Some(e);
                    return;
                }
            }
        };
        let (i, start, s, layout) = found;
        e.st2 &= !(WC | BC);
        e.sector = i;
        let id_end = start + e.enc.id_end;
        let data = start + e.enc.data;
        let full = size_of_n(self.idr[3]);
        // N = 0: DTL bytes go to the processor (SCAN has STP there).
        let xlen = if self.idr[3] == 0 && e.dtl < 128 && !e.op.is_scan() {
            e.dtl as usize
        } else {
            full
        };
        let end = data + full as u64 + 2;
        let at = |fdc: &Self, b: u64| fdc.drives[e.phys].time_of(b, len);

        if e.op == Op::ReadId {
            self.idr = s.id();
            if s.id_crc_error() {
                e.st0 |= ABNORMAL;
                e.st1 |= DE | ND;
            }
            e.stage = Stage::Wait {
                at: at(self, id_end),
                then: Next::Finish,
            };
            self.exec = Some(e);
            return;
        }
        if e.op == Op::ReadTrack {
            if s.id() != self.idr {
                e.st1 |= ND;
            }
            if s.id_crc_error() {
                e.st1 |= DE;
            }
        } else if s.id_crc_error() {
            e.st0 |= ABNORMAL;
            e.st1 |= DE;
            e.stage = Stage::Wait {
                at: at(self, id_end),
                then: Next::Finish,
            };
            self.exec = Some(e);
            return;
        }
        if matches!(e.op, Op::WriteData | Op::WriteDeleted) {
            e.stage = Stage::Xfer(Xfer {
                to_fdc: true,
                buf: Vec::with_capacity(xlen),
                len: xlen,
                idx: 0,
                first: id_end,
                base: data - 1,
                end,
                then: Next::SectorDone,
                quirk: true,
            });
            self.exec = Some(e);
            return;
        }
        if s.missing_dam() {
            e.st0 |= ABNORMAL;
            e.st1 |= MA;
            e.st2 |= MD;
            e.stage = Stage::Wait {
                at: at(self, id_end + e.enc.dam_timeout()),
                then: Next::Finish,
            };
            self.exec = Some(e);
            return;
        }
        if e.op == Op::ReadTrack {
            if s.deleted() {
                e.st2 |= CM;
            }
            // The CRC is checked after N bytes: right only for the
            // sector's own, complete size.
            let crc_ok = !s.data_crc_error() && size_of_n(s.n) == full && s.phys_len() == full;
            if !crc_ok {
                e.st1 |= DE;
                e.st2 |= DD;
            }
        } else {
            if s.deleted() != (e.op == Op::ReadDeleted) {
                e.st2 |= CM;
                if e.sk {
                    // Skipped: no transfer, no CRC check.
                    e.skipped = true;
                    e.stage = Stage::Wait {
                        at: at(self, data),
                        then: Next::SectorDone,
                    };
                    self.exec = Some(e);
                    return;
                }
                e.stop_after = true;
            }
            e.crc_error = s.data_crc_error();
        }
        let bytes = self.sector_bytes(&e, i, &layout, xlen);
        let scan = e.op.is_scan();
        let buf = if scan {
            e.disk_bytes = bytes;
            Vec::with_capacity(xlen)
        } else {
            bytes
        };
        e.stage = Stage::Xfer(Xfer {
            to_fdc: scan,
            buf,
            len: xlen,
            idx: 0,
            first: data + 1,
            base: data + 1,
            end,
            then: Next::SectorDone,
            quirk: !scan,
        });
        self.exec = Some(e);
    }

    /// `len` bytes from the start of sector `i`'s data field: the sector's
    /// current copy (weak sectors rotate), then whatever follows it on the
    /// track.
    fn sector_bytes(&mut self, e: &Exec, i: usize, layout: &Layout, len: usize) -> Vec<u8> {
        let Some(tr) = self.drives[e.phys]
            .disk
            .as_mut()
            .and_then(|k| k.track_mut(e.cyl, e.side))
        else {
            return vec![0; len];
        };
        let mut out = Vec::with_capacity(len);
        let copy = tr.sectors[i].take_copy();
        out.extend_from_slice(&copy[..copy.len().min(len)]);
        if out.len() < len {
            let raw = layout::raw(tr, layout);
            let pos = layout.secs[i].start + layout.enc.data;
            let tlen = raw.len() as u64;
            while out.len() < len {
                out.push(raw[((pos + out.len() as u64) % tlen) as usize]);
            }
        }
        out
    }

    fn sector_done(&mut self, mut e: Exec) {
        match e.op {
            Op::ReadTrack => {
                e.count = e.count.wrapping_add(1);
                if e.count == e.eot {
                    e.st0 |= ABNORMAL;
                    e.st1 |= EN;
                    return self.finish(e);
                }
                self.idr[2] = self.idr[2].wrapping_add(1);
                e.stage = Stage::Wait {
                    at: self.now,
                    then: Next::Search,
                };
                self.exec = Some(e);
                return;
            }
            Op::WriteData | Op::WriteDeleted => self.commit_write(&e, false),
            _ => {
                if e.skipped {
                    e.skipped = false;
                } else {
                    if e.crc_error {
                        e.st0 |= ABNORMAL;
                        e.st1 |= DE;
                        e.st2 |= DD;
                        return self.finish(e);
                    }
                    if e.stop_after {
                        return self.finish(e);
                    }
                    if e.op.is_scan() && self.scan_hit(&mut e) {
                        return self.finish(e);
                    }
                }
            }
        }
        // Next sector, the other side (MT) or end of cylinder. The +3 has
        // no TC line, so a transfer that is not stopped otherwise always
        // ends here with EN and the ID register left on the last sector.
        let step = if e.op.is_scan() { e.dtl.max(1) } else { 1 };
        if self.idr[2] == e.eot {
            if e.mt && self.idr[1] & 1 == 0 {
                self.idr[1] |= 1;
                self.idr[2] = 1;
                e.hd = 1;
                e.st0 |= HD;
            } else {
                e.st0 |= ABNORMAL;
                e.st1 |= EN;
                if e.op.is_scan() {
                    e.st2 |= SN;
                }
                return self.finish(e);
            }
        } else {
            self.idr[2] = self.idr[2].wrapping_add(step);
        }
        e.stage = Stage::Wait {
            at: self.now,
            then: Next::Search,
        };
        self.exec = Some(e);
    }

    /// Evaluate a scanned sector. On a hit the command ends normally (SH if
    /// all bytes were equal) and the ID register advances as for a terminal
    /// count.
    fn scan_hit(&mut self, e: &mut Exec) -> bool {
        let Stage::Xfer(x) = &e.stage else {
            return false;
        };
        let mut equal = true;
        let mut ok = true;
        for (&fdd, &cpu) in e.disk_bytes.iter().zip(&x.buf) {
            if fdd == 0xFF || cpu == 0xFF {
                continue;
            }
            equal &= fdd == cpu;
            ok &= match e.op {
                Op::ScanEqual => fdd == cpu,
                Op::ScanLowOrEqual => fdd <= cpu,
                _ => fdd >= cpu,
            };
        }
        if !ok {
            return false;
        }
        if equal {
            e.st2 |= SH;
        }
        if self.idr[2] == e.eot {
            if e.mt && self.idr[1] & 1 == 0 {
                self.idr[1] ^= 1;
            } else {
                self.idr[0] = self.idr[0].wrapping_add(1);
            }
            self.idr[2] = 1;
        } else {
            self.idr[2] = self.idr[2].wrapping_add(1);
        }
        true
    }

    fn commit_write(&mut self, e: &Exec, partial: bool) {
        let Stage::Xfer(x) = &e.stage else { return };
        let full = size_of_n(self.idr[3]);
        let deleted = e.op == Op::WriteDeleted;
        let Some(disk) = self.drives[e.phys].disk.as_mut() else {
            return;
        };
        let Some(s) = disk
            .track_mut(e.cyl, e.side)
            .and_then(|tr| tr.sectors.get_mut(e.sector))
        else {
            return;
        };
        let mut data = x.buf.clone();
        data.resize(full, 0);
        s.data = data;
        s.copies = 1;
        s.next_copy = 0;
        s.st1 &= !(crate::image::ST1_DE | crate::image::ST1_MA);
        s.st2 &= !(crate::image::ST2_DD | crate::image::ST2_MD | crate::image::ST2_CM);
        if deleted {
            s.st2 |= crate::image::ST2_CM;
        }
        if partial {
            // The data field was cut short: its CRC is wrong.
            s.st1 |= crate::image::ST1_DE;
            s.st2 |= crate::image::ST2_DD;
        }
        disk.modified = true;
    }

    fn format_sector(&mut self, mut e: Exec) {
        let d = &self.drives[e.phys];
        let len = e.enc.len;
        if e.count >= e.fmt_sc {
            // Gap 4b up to the index hole.
            let idx = e.fmt_next.div_ceil(len) * len;
            e.stage = Stage::Wait {
                at: d.time_of(idx, len),
                then: Next::FormatEnd,
            };
        } else {
            let s = e.fmt_next;
            let id_start = s + e.enc.id_end - 6;
            e.stage = Stage::Xfer(Xfer {
                to_fdc: true,
                buf: Vec::with_capacity(4),
                len: 4,
                idx: 0,
                first: s,
                base: id_start - 1,
                end: s + e.enc.id_end,
                then: Next::FormatId,
                quirk: false,
            });
        }
        self.exec = Some(e);
    }

    fn commit_format(&mut self, e: &Exec) {
        if e.stage_is_before_format() {
            return;
        }
        let track = Track {
            sectors: e.fmt.clone(),
            size_code: e.fmt_n,
            gap3: e.gpl,
            filler: e.fmt_fill,
            data_rate: 1,
            rec_mode: if e.mf { 2 } else { 1 },
        };
        if let Some(disk) = self.drives[e.phys].disk.as_mut() {
            disk.set_track(e.cyl, e.side, track);
        }
    }

    fn msr(&self) -> u8 {
        let mut m = 0;
        for u in 0..4 {
            if self.seeks[u].is_some() || self.seek_end[u] {
                m |= 1 << u;
            }
        }
        match self.phase {
            Phase::Command => {
                m |= RQM;
                if self.cmd_n > 0 {
                    m |= CB;
                }
            }
            Phase::Exec => {
                m |= CB;
                if self.nd {
                    m |= EXM;
                    if let Some(e) = &self.exec
                        && let Stage::Xfer(x) = &e.stage
                        && x.idx < x.len
                        && self.now >= self.drives[e.phys].time_of(x.req(x.idx), e.enc.len)
                    {
                        m |= RQM;
                        if !x.to_fdc {
                            m |= DIO;
                        }
                    }
                }
            }
            Phase::Result => m |= RQM | DIO | CB,
        }
        m
    }
}

impl Exec {
    /// FORMAT has not started writing yet (no track to commit).
    fn stage_is_before_format(&self) -> bool {
        self.op != Op::Format || self.fmt_next == 0
    }
}
