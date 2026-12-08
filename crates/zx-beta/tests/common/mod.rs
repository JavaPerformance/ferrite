//! Drives the Beta 128 through its ports the way TR-DOS's loops do, with a
//! T-state clock advanced by the length of each instruction.
#![allow(dead_code)]

pub mod machine;

use zx_beta::{Beta128, Disk};

pub const HZ: u32 = 3_500_000;
/// T-states per millisecond at 3.5 MHz.
pub const MS: u64 = 3500;

pub struct Sim {
    pub b: Beta128,
    pub t: u64,
    /// System register value used for side 0 (0x3C | drive).
    pub sys: u8,
}

impl Sim {
    pub fn new(disk: Option<Disk>) -> Sim {
        let mut b = Beta128::new(vec![0; 0x4000], HZ);
        if let Some(d) = disk {
            b.insert(0, d);
        }
        assert!(b.m1(0x3D00, true), "TR-DOS pages in");
        let mut s = Sim {
            b,
            t: 1000,
            sys: 0x3C,
        };
        // Like TR-DOS: drive A, side 0, HLT, out of reset. Leaving reset runs
        // RESTORE; wait for it.
        s.out(0xFF, 0x3C);
        s.wait_intrq(10_000 * MS);
        // RESTORE with h = 1, as TR-DOS does before any transfer: on the
        // Beta 128 HLD is the READY input.
        s.command(0x08);
        s
    }

    /// OUT (n),A: 11 T, the write at the end.
    pub fn out(&mut self, port: u8, v: u8) {
        self.t += 11;
        assert!(self.b.port_write(port as u16 | 0xFF00, v, self.t));
    }

    /// IN A,(n): 11 T.
    pub fn inp(&mut self, port: u8) -> u8 {
        self.t += 11;
        self.b
            .port_read(port as u16 | 0xFF00, self.t)
            .expect("Beta port")
    }

    pub fn idle(&mut self, t: u64) {
        self.t += t;
    }

    pub fn side(&mut self, side: u8) {
        let v = if side == 0 {
            self.sys
        } else {
            self.sys & !0x10
        };
        self.out(0xFF, v);
    }

    /// Poll port 0xFF for INTRQ (TR-DOS 3D9A loop: IN / AND / JR Z, ~30 T),
    /// then read the status. Panics after `limit` T-states.
    pub fn wait_intrq(&mut self, limit: u64) -> u8 {
        let end = self.t + limit;
        while self.inp(0xFF) & 0x80 == 0 {
            self.t += 19;
            assert!(self.t < end, "no INTRQ within {limit} T");
        }
        self.inp(0x1F)
    }

    /// Issue a command and wait for INTRQ; returns the status.
    pub fn command(&mut self, c: u8) -> u8 {
        self.out(0x1F, c);
        self.wait_intrq(20_000 * MS)
    }

    /// TR-DOS's read loop (3FE5: IN A,(FF) / AND C0 / JR Z / RET M / INI /
    /// JR): reads bytes while DRQ, stops at INTRQ. `extra` T-states are added
    /// to every poll to model a slower loop.
    pub fn read_loop(&mut self, extra: u64, limit: u64) -> Vec<u8> {
        let end = self.t + limit;
        let mut out = Vec::new();
        loop {
            let s = self.inp(0xFF);
            self.t += 7 + extra; // AND C0
            if s & 0xC0 == 0 {
                self.t += 12;
                assert!(self.t < end, "transfer did not end within {limit} T");
                continue;
            }
            self.t += 7;
            if s & 0x80 != 0 {
                self.t += 6;
                return out;
            }
            self.t += 5;
            out.push(self.inp(0x7F)); // INI: 16 T
            self.t += 5 + 12;
        }
    }

    /// TR-DOS's write loop (3FCA, with OUTI): writes `data` while DRQ,
    /// stops at INTRQ. Returns how many bytes were taken.
    pub fn write_loop(&mut self, data: &[u8], extra: u64, limit: u64) -> usize {
        let end = self.t + limit;
        let mut i = 0;
        loop {
            let s = self.inp(0xFF);
            self.t += 7 + extra;
            if s & 0xC0 == 0 {
                self.t += 12;
                assert!(self.t < end, "transfer did not end within {limit} T");
                continue;
            }
            self.t += 7;
            if s & 0x80 != 0 {
                self.t += 6;
                return i;
            }
            self.t += 5;
            self.out(0x7F, data.get(i).copied().unwrap_or(0)); // OUTI
            i += 1;
            self.t += 5 + 12;
        }
    }

    /// Seek (h = 1, 6 ms) to `track`.
    pub fn seek(&mut self, track: u8) -> u8 {
        self.out(0x7F, track);
        self.command(0x18)
    }

    /// TR-DOS style sector read: track/sector registers, command 0x80,
    /// read loop; returns (data, status).
    pub fn read_sector(&mut self, track: u8, sector: u8) -> (Vec<u8>, u8) {
        self.out(0x3F, track);
        self.out(0x5F, sector);
        self.out(0x1F, 0x80);
        let d = self.read_loop(0, 20_000 * MS);
        let s = self.inp(0x1F);
        (d, s)
    }

    pub fn write_sector(&mut self, track: u8, sector: u8, data: &[u8]) -> (usize, u8) {
        self.out(0x3F, track);
        self.out(0x5F, sector);
        self.out(0x1F, 0xA0);
        let n = self.write_loop(data, 0, 20_000 * MS);
        let s = self.inp(0x1F);
        (n, s)
    }

    /// Write Track with the byte sequence of TR-DOS 5.03's FORMAT (1FFD):
    /// side byte 0, interleave 1,9,2,10,..., then 4E until INTRQ.
    pub fn format_track_trdos(&mut self, cyl: u8) -> u8 {
        let mut bytes = vec![0x4E; 10];
        for &r in &[1u8, 9, 2, 10, 3, 11, 4, 12, 5, 13, 6, 14, 7, 15, 8, 16] {
            bytes.extend([0u8; 12]);
            bytes.extend([0xF5; 3]);
            bytes.extend([0xFE, cyl, 0, r, 1, 0xF7]);
            bytes.extend([0x4E; 22]);
            bytes.extend([0u8; 12]);
            bytes.extend([0xF5; 3]);
            bytes.push(0xFB);
            bytes.extend([0u8; 256]);
            bytes.push(0xF7);
            bytes.extend([0x4E; 50]);
        }
        bytes.extend(vec![0x4E; 2000]);
        self.write_track(&bytes)
    }

    /// Write Track (0xF4, E = 1 like TR-DOS) feeding `bytes`; returns status.
    pub fn write_track(&mut self, bytes: &[u8]) -> u8 {
        self.out(0x1F, 0xF4);
        self.write_loop(bytes, 0, 2_000 * MS);
        self.inp(0x1F)
    }
}

/// A TRD image whose every sector is filled with a recognisable pattern
/// (logical track, sector, offset), with a TR-DOS disk-info sector.
pub fn pattern_trd(cyls: usize, sides: usize) -> Vec<u8> {
    let mut img = vec![0u8; cyls * sides * 4096];
    for (i, b) in img.iter_mut().enumerate() {
        let lt = i / 4096;
        let sec = (i / 256) % 16;
        *b = (lt as u8).wrapping_mul(7) ^ (sec as u8).wrapping_mul(29) ^ (i as u8);
    }
    let info = &mut img[0x800..0x900];
    info.fill(0);
    info[0xE2] = 1;
    info[0xE3] = match (cyls, sides) {
        (40, 2) => 0x17,
        (80, 1) => 0x18,
        (40, 1) => 0x19,
        _ => 0x16,
    };
    info[0xE7] = 0x10;
    img
}
