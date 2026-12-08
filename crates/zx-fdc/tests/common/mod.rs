//! Test helpers: disk images built byte by byte, and a driver that talks to
//! the controller through the ports exactly as the +3 ROM (+3DOS, ROM 2)
//! does, with its instruction timings.

#![allow(dead_code)]

use zx_fdc::{CPU_HZ, Disk, Upd765};

/// T-states per millisecond (rounded).
pub const MS: u64 = CPU_HZ / 1000;
/// One revolution (200 ms).
pub const REV: u64 = CPU_HZ / 5;

#[derive(Clone, Debug)]
pub struct Sec {
    pub id: [u8; 4],
    pub st1: u8,
    pub st2: u8,
    /// Stored bytes (EDSK "actual data length" = len).
    pub data: Vec<u8>,
}

impl Sec {
    pub fn new(id: [u8; 4], data: Vec<u8>) -> Sec {
        Sec {
            id,
            st1: 0,
            st2: 0,
            data,
        }
    }
    pub fn flags(mut self, st1: u8, st2: u8) -> Sec {
        self.st1 = st1;
        self.st2 = st2;
        self
    }
}

#[derive(Clone, Debug)]
pub struct Trk {
    pub n: u8,
    pub gap3: u8,
    pub filler: u8,
    pub sectors: Vec<Sec>,
}

/// A recognisable byte for (cyl, side, sector, offset).
pub fn pattern(cyl: u8, side: u8, r: u8, i: usize) -> u8 {
    (cyl as usize * 7 + side as usize * 101 + r as usize * 31 + i * 3 + (i >> 8)) as u8
}

pub fn sector_data(cyl: u8, side: u8, r: u8, len: usize) -> Vec<u8> {
    (0..len).map(|i| pattern(cyl, side, r, i)).collect()
}

/// A +3-format track: 9 sectors of 512 bytes, IDs 1-9 in order.
pub fn plus3_track(cyl: u8, side: u8) -> Trk {
    plus3_track_order(cyl, side, &[1, 2, 3, 4, 5, 6, 7, 8, 9])
}

pub fn plus3_track_order(cyl: u8, side: u8, order: &[u8]) -> Trk {
    Trk {
        n: 2,
        gap3: 0x52,
        filler: 0xE5,
        sectors: order
            .iter()
            .map(|&r| Sec::new([cyl, side, r, 2], sector_data(cyl, side, r, 512)))
            .collect(),
    }
}

/// EDSK bytes, laid out exactly as `Disk::to_dsk` writes them (apart from
/// the creator field).
pub fn edsk(cyls: u8, sides: u8, f: impl Fn(u8, u8) -> Option<Trk>) -> Vec<u8> {
    let mut out = vec![0u8; 256];
    out[..34].copy_from_slice(b"EXTENDED CPC DSK File\r\nDisk-Info\r\n");
    out[0x22..0x30].copy_from_slice(b"test-builder\0\0");
    out[0x30] = cyls;
    out[0x31] = sides;
    for c in 0..cyls {
        for s in 0..sides {
            let i = c as usize * sides as usize + s as usize;
            let Some(t) = f(c, s) else { continue };
            let header = (0x18 + 8 * t.sectors.len()).div_ceil(256) * 256;
            let mut b = vec![0u8; header];
            b[..13].copy_from_slice(b"Track-Info\r\n\0");
            b[0x10] = c;
            b[0x11] = s;
            b[0x14] = t.n;
            b[0x15] = t.sectors.len() as u8;
            b[0x16] = t.gap3;
            b[0x17] = t.filler;
            for (k, sec) in t.sectors.iter().enumerate() {
                let e = &mut b[0x18 + 8 * k..0x20 + 8 * k];
                e[..4].copy_from_slice(&sec.id);
                e[4] = sec.st1;
                e[5] = sec.st2;
                e[6] = sec.data.len() as u8;
                e[7] = (sec.data.len() >> 8) as u8;
            }
            for sec in &t.sectors {
                b.extend_from_slice(&sec.data);
            }
            b.resize(b.len().div_ceil(256) * 256, 0);
            out[0x34 + i] = (b.len() / 256) as u8;
            out.extend_from_slice(&b);
        }
    }
    out
}

/// Standard "MV - CPC" DSK bytes: every track block has the same size and
/// each sector stores 128 << (track N) bytes.
pub fn std_dsk(cyls: u8, sides: u8, f: impl Fn(u8, u8) -> Trk) -> Vec<u8> {
    let tracks: Vec<Trk> = (0..cyls)
        .flat_map(|c| (0..sides).map(move |s| (c, s)))
        .map(|(c, s)| f(c, s))
        .collect();
    let size = tracks
        .iter()
        .map(|t| 256 + t.sectors.len() * (128 << t.n))
        .max()
        .unwrap_or(256);
    let mut out = vec![0u8; 256];
    out[..34].copy_from_slice(b"MV - CPCEMU Disk-File\r\nDisk-Info\r\n");
    out[0x30] = cyls;
    out[0x31] = sides;
    out[0x32] = size as u8;
    out[0x33] = (size >> 8) as u8;
    for (i, t) in tracks.iter().enumerate() {
        let mut b = vec![0u8; 256];
        b[..12].copy_from_slice(b"Track-Info\r\n");
        b[0x10] = (i / sides as usize) as u8;
        b[0x11] = (i % sides as usize) as u8;
        b[0x14] = t.n;
        b[0x15] = t.sectors.len() as u8;
        b[0x16] = t.gap3;
        b[0x17] = t.filler;
        for (k, sec) in t.sectors.iter().enumerate() {
            let e = &mut b[0x18 + 8 * k..0x20 + 8 * k];
            e[..4].copy_from_slice(&sec.id);
            e[4] = sec.st1;
            e[5] = sec.st2;
            let mut d = sec.data.clone();
            d.resize(128 << t.n, 0);
            let _ = e;
            b.extend_from_slice(&d);
        }
        b.resize(size, 0);
        out.extend_from_slice(&b);
    }
    out
}

/// A 40-track single-sided +3 data disk.
pub fn plus3_disk() -> Disk {
    Disk::from_dsk(&edsk(40, 1, |c, s| Some(plus3_track(c, s)))).unwrap()
}

/// A 40-track double-sided disk with IDs H = side.
pub fn plus3_disk_ds() -> Disk {
    Disk::from_dsk(&edsk(40, 2, |c, s| Some(plus3_track(c, s)))).unwrap()
}

/// The CPU side: an FDC plus a T-state clock, with the +3 ROM's routines.
pub struct Plus3 {
    pub fdc: Upd765,
    pub t: u64,
}

pub const MSR_RQM: u8 = 0x80;
pub const MSR_DIO: u8 = 0x40;
pub const MSR_EXM: u8 = 0x20;
pub const MSR_CB: u8 = 0x10;

impl Plus3 {
    pub fn new() -> Plus3 {
        Plus3 {
            fdc: Upd765::new(),
            t: 1000,
        }
    }

    pub fn with_disk(disk: Disk) -> Plus3 {
        let mut p = Plus3::new();
        p.fdc.insert(0, disk);
        p
    }

    pub fn wait(&mut self, t: u64) {
        self.t += t;
    }

    pub fn wait_ms(&mut self, ms: u64) {
        self.t += ms * MS;
    }

    /// `IN A,(C)` on 0x2FFD: 12 T-states, the read happens in the I/O cycle.
    pub fn in_msr(&mut self) -> u8 {
        let v = self.fdc.read_status(self.t + 9);
        self.t += 12;
        v
    }

    pub fn in_data(&mut self) -> u8 {
        let v = self.fdc.read_data(self.t + 9);
        self.t += 12;
        v
    }

    /// `INI` (16 T-states).
    pub fn ini(&mut self) -> u8 {
        let v = self.fdc.read_data(self.t + 10);
        self.t += 16;
        v
    }

    /// `OUTI` (16 T-states).
    pub fn outi(&mut self, v: u8) {
        self.fdc.write_data(v, self.t + 13);
        self.t += 16;
    }

    pub fn motor(&mut self, on: bool) {
        // LD BC,$1FFD / OUT (C),A
        self.t += 10;
        self.fdc.set_motor(on, self.t + 9);
        self.t += 12;
    }

    /// DD_L_ON_MOTOR: motor on and wait the ROM's motor-on time (10 x
    /// 0x3548 iterations of a 26 T-state loop, about 1 s).
    pub fn motor_on_rom(&mut self) {
        self.motor(true);
        self.t += 10 * 0x3548 * 26;
    }

    /// ROM 0x2114: wait for RQM; if the FDC wants to talk (DIO) give up;
    /// else write the byte and wait 2 x EX (SP),HL.
    pub fn send(&mut self, b: u8) -> bool {
        self.t += 11 + 11 + 4 + 10;
        loop {
            let m = self.in_msr();
            self.t += 4;
            if m & MSR_RQM == 0 {
                self.t += 12;
                continue;
            }
            self.t += 7 + 4;
            if m & MSR_DIO != 0 {
                self.t += 12 + 30;
                return false;
            }
            self.t += 7 + 7;
            self.fdc.write_data(b, self.t + 9);
            self.t += 12 + 38 + 30;
            return true;
        }
    }

    pub fn command(&mut self, bytes: &[u8]) {
        for &b in bytes {
            assert!(self.send(b), "FDC refused command byte {b:02X}");
        }
    }

    /// ROM 0x2093: read result bytes while RQM && DIO.
    pub fn results(&mut self) -> Vec<u8> {
        let mut v = Vec::new();
        self.t += 11 + 11 + 10 + 7 + 6 + 11;
        loop {
            let m = self.in_msr();
            self.t += 4;
            if m & MSR_RQM == 0 {
                self.t += 12;
                continue;
            }
            self.t += 7 + 10;
            if m & MSR_DIO == 0 {
                break;
            }
            self.t += 7;
            v.push(self.in_data());
            self.t += 7 + 7 + 6 + 4 + 4 * 19 + 12;
            assert!(v.len() <= 16, "result phase never ends");
        }
        self.t += 10 + 7 + 6 + 7 + 10 + 10 + 10;
        v
    }

    /// ROM 0x2185/0x219B: execution-phase read loop storing up to `keep`
    /// bytes and discarding the rest, until EXM drops.
    pub fn read_exec(&mut self, keep: usize) -> Vec<u8> {
        let mut v = Vec::new();
        self.t += 10 + 7 + 12;
        loop {
            let m = self.in_msr();
            if m & MSR_RQM == 0 {
                self.t += 10;
                continue;
            }
            self.t += 10 + 4 + 10;
            if m & MSR_EXM == 0 {
                break;
            }
            self.t += 7;
            let b = self.ini();
            self.t += 7 + 4 + 10;
            if v.len() < keep {
                v.push(b);
            }
            assert!(v.len() < 1 << 20);
        }
        v
    }

    /// ROM 0x21D4/0x21E0: execution-phase write loop (OUTI while EXM).
    /// Returns how many bytes the FDC took.
    pub fn write_exec(&mut self, data: &[u8]) -> usize {
        let mut i = 0;
        self.t += 10 + 7 + 12;
        loop {
            let m = self.in_msr();
            if m & MSR_RQM == 0 {
                self.t += 10;
                continue;
            }
            self.t += 10 + 4 + 10;
            if m & MSR_EXM == 0 {
                break;
            }
            self.t += 7;
            self.outi(data.get(i).copied().unwrap_or(0));
            i += 1;
            self.t += 7;
        }
        i
    }

    /// SENSE INTERRUPT STATUS.
    pub fn sense_int(&mut self) -> Vec<u8> {
        self.command(&[0x08]);
        self.results()
    }

    /// ROM 0x206F: SENSE INTERRUPT STATUS until it answers "invalid".
    /// Returns everything it reported before that.
    pub fn drain(&mut self) -> Vec<Vec<u8>> {
        let mut seen = Vec::new();
        loop {
            let r = self.sense_int();
            if r[0] & 0xC0 == 0x80 {
                return seen;
            }
            seen.push(r);
            assert!(seen.len() < 16);
        }
    }

    pub fn sense_drive(&mut self, unit: u8) -> u8 {
        self.command(&[0x04, unit]);
        let r = self.results();
        assert_eq!(r.len(), 1);
        r[0]
    }

    /// The ROM's SPECIFY: SRT 12 ms (0xA at 4 MHz), HUT 0xF, HLT 1, non-DMA.
    pub fn specify_rom(&mut self) {
        self.command(&[0x03, 0xAF, 0x03]);
    }

    /// RECALIBRATE as ROM 0x1FBB: wait (tracks-1) x 12 ms + 30 ms, then
    /// SENSE INTERRUPT STATUS.
    pub fn recalibrate_rom(&mut self, unit: u8, tracks: u64) -> Vec<u8> {
        self.command(&[0x07, unit]);
        self.wait_ms((tracks - 1) * 12 + 30);
        self.sense_int()
    }

    /// SEEK as ROM 0x1FDB: wait |steps| x 12 ms + 30 ms, then sense.
    pub fn seek_rom(&mut self, unit_head: u8, cyl: u8, steps: u64) -> Vec<u8> {
        self.command(&[0x0F, unit_head, cyl]);
        self.wait_ms(steps * 12 + 30);
        self.sense_int()
    }

    /// READ DATA (MFM) of sectors r..=eot as the ROM issues it, returning
    /// the data and the 7 result bytes.
    #[allow(clippy::too_many_arguments)]
    pub fn read_data(
        &mut self,
        cmd: u8,
        unit_head: u8,
        c: u8,
        h: u8,
        r: u8,
        n: u8,
        eot: u8,
    ) -> (Vec<u8>, Vec<u8>) {
        self.drain();
        self.command(&[cmd, unit_head, c, h, r, n, eot, 0x2A, 0xFF]);
        let d = self.read_exec(usize::MAX);
        let res = self.results();
        (d, res)
    }

    pub fn write_data(
        &mut self,
        cmd: u8,
        unit_head: u8,
        id: [u8; 4],
        eot: u8,
        data: &[u8],
    ) -> (usize, Vec<u8>) {
        self.drain();
        self.command(&[cmd, unit_head, id[0], id[1], id[2], id[3], eot, 0x2A, 0xFF]);
        let n = self.write_exec(data);
        let res = self.results();
        (n, res)
    }

    pub fn read_id(&mut self, unit_head: u8) -> Vec<u8> {
        self.drain();
        self.command(&[0x4A, unit_head]);
        self.results()
    }

    /// Wait until RQM is set (polling like the ROM), returning the MSR.
    pub fn wait_rqm(&mut self) -> u8 {
        loop {
            let m = self.in_msr();
            if m & MSR_RQM != 0 {
                return m;
            }
            self.t += 10;
        }
    }
}
