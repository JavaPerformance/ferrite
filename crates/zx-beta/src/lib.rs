//! Beta 128 disk interface (TR-DOS): the WD1793 / KR1818VG93 floppy disk
//! controller with four drives, the TR-DOS ROM paging, and TRD / SCL / UDI /
//! FDI disk images.
//!
//! This is the disk system of the Pentagon 128 and most Russian and Eastern
//! European Spectrum clones (and the Beta 128 add-on for the 48K/128K).
//!
//! # Integration contract (summary; README.md has the details)
//!
//! * **M1 cycles.** Call [`Beta128::m1`] on every opcode fetch *before*
//!   reading the opcode, with the fetch address and whether the 48 BASIC
//!   ROM is the selected ROM (always on a 48K; 7FFD bit 4 on the 128K and
//!   Pentagon). It returns whether the TR-DOS ROM is mapped at
//!   0x0000-0x3FFF for this fetch and from then on: a fetch from
//!   0x3D00-0x3DFF with the 48 ROM selected pages TR-DOS in and the opcode
//!   comes from TR-DOS; a fetch from 0x4000 or above pages it out.
//! * **Memory.** While [`Beta128::active`], map [`Beta128::rom`] read-only
//!   at 0x0000-0x3FFF instead of whatever ROM 7FFD selects.
//! * **Ports.** Call [`Beta128::port_read`] / [`Beta128::port_write`] for
//!   every I/O cycle with the absolute T-state of the cycle. They respond
//!   only while TR-DOS is paged in (A0 = A1 = 1: A7 = 0 selects WD1793
//!   register A6 A5, A7 = 1 the system register / status lines; ports
//!   0x1F, 0x3F, 0x5F, 0x7F, 0xFF).
//! * **Time** is absolute CPU T-states (`u64`, monotonic) at the clock
//!   given to [`Beta128::new`].

#![forbid(unsafe_code)]

mod disk;
pub mod trdos;
mod wd;

pub use disk::{Disk, ImageFormat, MAX_CYLINDERS, SaveToken};
pub use trdos::{DiskInfo, FileEntry};

/// Status register bits of the WD1793.
pub mod status {
    pub use crate::wd::{
        S_BUSY, S_CRC, S_DRQ, S_HEAD, S_INDEX, S_LOST, S_NOT_READY, S_RECORD, S_RNF, S_SEEK,
        S_TRACK0, S_WP,
    };
}

/// How the interface decodes its ports (only while TR-DOS is paged in).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum PortDecoding {
    /// The Beta 128 board: A0 and A1 high, A7 selects the system register
    /// (1) or the WD1793 (0), A5-A6 the WD1793 register.
    #[default]
    Partial,
    /// Exactly 0x1F, 0x3F, 0x5F, 0x7F and 0xFF in the low byte (Fuse, MAME's
    /// Pentagon).
    Full,
}

/// Register contents for snapshots (SZX `B128` block, save states).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Registers {
    /// Last value written to port 0xFF.
    pub system: u8,
    /// Latched status bits (busy is never restored).
    pub status: u8,
    pub track: u8,
    pub sector: u8,
    pub data: u8,
    pub command: u8,
}

/// The Beta 128 interface: TR-DOS ROM paging, ports, WD1793, four drives.
#[derive(Clone, Debug)]
pub struct Beta128 {
    rom: Vec<u8>,
    active: bool,
    autoboot: bool,
    decoding: PortDecoding,
    wd: wd::Wd1793,
}

impl Beta128 {
    /// `trdos_rom` is the 16 KB TR-DOS ROM (shorter images are padded with
    /// 0xFF, longer ones cut); `cpu_hz` the CPU clock the T-states count
    /// (3 500 000 on the Pentagon, 3 546 900 on the 128K, 3 500 000 on the
    /// 48K). The interface starts as after [`Beta128::reset`].
    pub fn new(trdos_rom: Vec<u8>, cpu_hz: u32) -> Beta128 {
        let mut rom = trdos_rom;
        rom.resize(0x4000, 0xFF);
        Beta128 {
            rom,
            active: false,
            autoboot: false,
            decoding: PortDecoding::Partial,
            wd: wd::Wd1793::new(cpu_hz),
        }
    }

    /// Machine reset: TR-DOS paged out (in, with [`Beta128::set_autoboot`]),
    /// system register cleared, which holds the WD1793 in master reset until
    /// TR-DOS writes port 0xFF. Disks and head positions are kept. Call
    /// [`Beta128::advance`] first if the reset happens at a known time.
    pub fn reset(&mut self) {
        self.active = self.autoboot;
        let t = self.wd.now();
        self.wd.write_system(0, t);
    }

    /// The Beta 128's auto-boot switch: TR-DOS is paged in by
    /// [`Beta128::reset`], so the machine starts in TR-DOS (which boots the
    /// disk). Also the Pentagon's "reset to TR-DOS".
    pub fn set_autoboot(&mut self, on: bool) {
        self.autoboot = on;
    }

    pub fn autoboot(&self) -> bool {
        self.autoboot
    }

    pub fn set_port_decoding(&mut self, d: PortDecoding) {
        self.decoding = d;
    }

    /// Call on every M1 (opcode fetch) cycle before the opcode is read, with
    /// the fetch address and whether the 48 BASIC ROM is the selected ROM.
    /// Returns whether the TR-DOS ROM is paged in for this fetch.
    ///
    /// The rule: an M1 at 0x3D00-0x3DFF with the 48 ROM selected pages
    /// TR-DOS in, and this very opcode is read from TR-DOS; an M1 at
    /// 0x4000-0xFFFF pages it out (that opcode comes from RAM anyway).
    /// Anything else leaves the state as it is, so TR-DOS stays in while it
    /// runs from 0x0000-0x3FFF whatever 7FFD says.
    #[inline]
    pub fn m1(&mut self, pc: u16, basic_rom_selected: bool) -> bool {
        if pc >= 0x4000 {
            self.active = false;
        } else if pc & 0xFF00 == 0x3D00 && basic_rom_selected {
            self.active = true;
        }
        self.active
    }

    /// TR-DOS ROM paged in.
    #[inline]
    pub fn active(&self) -> bool {
        self.active
    }

    /// Page TR-DOS in or out directly (snapshots, the Pentagon's reset to
    /// TR-DOS).
    pub fn set_active(&mut self, on: bool) {
        self.active = on;
    }

    /// The Magic button: pages TR-DOS in; the machine then raises an NMI so
    /// that the CPU runs TR-DOS's handler at 0x0066.
    pub fn magic(&mut self) {
        self.active = true;
    }

    /// The 16 KB TR-DOS ROM, to map at 0x0000-0x3FFF while active.
    #[inline]
    pub fn rom(&self) -> &[u8] {
        &self.rom
    }

    /// Which register a port selects: `Some(0..=3)` WD1793 register,
    /// `Some(4)` system register, `None` not ours.
    #[inline]
    fn decode(&self, port: u16) -> Option<u8> {
        let low = port as u8;
        match self.decoding {
            PortDecoding::Partial => {
                if low & 0x03 != 0x03 {
                    None
                } else if low & 0x80 != 0 {
                    Some(4)
                } else {
                    Some((low >> 5) & 3)
                }
            }
            PortDecoding::Full => match low {
                0x1F => Some(0),
                0x3F => Some(1),
                0x5F => Some(2),
                0x7F => Some(3),
                0xFF => Some(4),
                _ => None,
            },
        }
    }

    /// I/O read at absolute time `t`. `Some(value)` when the interface
    /// drives the bus (TR-DOS paged in and one of its ports), `None`
    /// otherwise.
    ///
    /// Port 0xFF reads INTRQ in bit 7 and DRQ in bit 6; bits 0-5 are open
    /// bus and read as 1.
    pub fn port_read(&mut self, port: u16, t: u64) -> Option<u8> {
        if !self.active {
            return None;
        }
        Some(match self.decode(port)? {
            0 => self.wd.read_status(t),
            1 => {
                self.wd.advance(t);
                self.wd.track
            }
            2 => {
                self.wd.advance(t);
                self.wd.sector
            }
            3 => self.wd.read_data(t),
            _ => {
                self.wd.advance(t);
                0x3F | (self.wd.intrq as u8) << 7 | (self.wd.drq as u8) << 6
            }
        })
    }

    /// I/O write at absolute time `t`; returns whether it was one of the
    /// interface's ports (only while TR-DOS is paged in).
    ///
    /// Port 0xFF (system register): bits 0-1 drive A-D, bit 2 = 0 holds the
    /// WD1793 in master reset, bit 3 HLT (0 also forces the index input
    /// active), bit 4 side (0 = side 1, 1 = side 0), bit 6 density (0 =
    /// MFM, 1 = FM).
    pub fn port_write(&mut self, port: u16, value: u8, t: u64) -> bool {
        if !self.active {
            return false;
        }
        match self.decode(port) {
            Some(0) => self.wd.write_command(value, t),
            Some(1) => self.wd.write_track_reg(value, t),
            Some(2) => self.wd.write_sector_reg(value, t),
            Some(3) => self.wd.write_data(value, t),
            Some(_) => self.wd.write_system(value, t),
            None => return false,
        }
        true
    }

    /// Run the controller up to `t` without a port access (for example
    /// before [`Beta128::insert`] / [`Beta128::eject`], so that the change
    /// happens at `t`; otherwise it happens at the time of the last access).
    pub fn advance(&mut self, t: u64) {
        self.wd.advance(t);
    }

    /// Put a disk in drive 0-3 (A-D).
    pub fn insert(&mut self, drive: usize, disk: Disk) {
        if let Some(d) = self.wd.drives.get_mut(drive) {
            d.disk = Some(disk);
            self.wd.inputs_changed();
        }
    }

    pub fn eject(&mut self, drive: usize) -> Option<Disk> {
        let d = self.wd.drives.get_mut(drive)?.disk.take();
        self.wd.inputs_changed();
        d
    }

    pub fn disk(&self, drive: usize) -> Option<&Disk> {
        self.wd.drives.get(drive)?.disk.as_ref()
    }

    pub fn disk_mut(&mut self, drive: usize) -> Option<&mut Disk> {
        self.wd.drives.get_mut(drive)?.disk.as_mut()
    }

    /// Whether drive 0-3 is on the cable (all four by default). An absent
    /// drive gives no TRACK 00, index or write-protect signal.
    pub fn set_drive_connected(&mut self, drive: usize, on: bool) {
        if let Some(d) = self.wd.drives.get_mut(drive) {
            d.connected = on;
            self.wd.inputs_changed();
        }
    }

    pub fn drive_connected(&self, drive: usize) -> bool {
        self.wd.drives.get(drive).is_some_and(|d| d.connected)
    }

    /// Cylinder under drive 0-3's head (for a track display).
    pub fn drive_cylinder(&self, drive: usize) -> u8 {
        self.wd.drives.get(drive).map_or(0, |d| d.cyl)
    }

    /// The drive whose motor runs (the selected one while the WD1793's HLD
    /// output is active): the drive light.
    pub fn activity(&self) -> Option<usize> {
        let sel = self.wd.selected();
        (self.wd.hld && self.wd.drives[sel].connected).then_some(sel)
    }

    /// INTRQ and DRQ lines.
    pub fn intrq(&self) -> bool {
        self.wd.intrq
    }

    pub fn drq(&self) -> bool {
        self.wd.drq
    }

    /// WD1793 status as a status read at `t` would return it, without
    /// clearing INTRQ or advancing the controller (for debuggers).
    pub fn peek_status(&self, t: u64) -> u8 {
        self.wd.peek_status(t)
    }

    /// Register contents (snapshots).
    pub fn registers(&self) -> Registers {
        Registers {
            system: self.wd.sys,
            status: self.wd.raw_status(),
            track: self.wd.track,
            sector: self.wd.sector,
            data: self.wd.data,
            command: self.wd.cmd,
        }
    }

    /// Restore register contents (snapshots): the controller is idle
    /// afterwards; `t` is the current time.
    pub fn set_registers(&mut self, r: &Registers, t: u64) {
        self.wd.advance(t);
        let now = self.wd.now();
        if r.system & 4 != 0 {
            // Leave reset without the automatic RESTORE.
            self.wd.write_system(r.system & !4, now);
            self.wd.sys = r.system;
        } else {
            self.wd.write_system(r.system, now);
        }
        self.wd
            .load_registers(r.status, r.track, r.sector, r.data, r.command);
        self.wd.inputs_changed();
    }
}
