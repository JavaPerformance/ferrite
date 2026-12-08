//! Test helpers: an SPI host that talks to the card through the DivMMC's
//! ports (as a Spectrum driver does), a FAT16/FAT32 formatter and a FAT
//! reader.

#![allow(dead_code)]

use zx_divmmc::{DivMmc, crc7, crc16};

// ---- SPI host --------------------------------------------------------------

/// Drives the card in `slot` through ports 0xE7 / 0xEB only.
pub struct Host<'a> {
    pub d: &'a mut DivMmc,
    pub slot: usize,
}

impl Host<'_> {
    pub fn select(&mut self) {
        self.d.port_write(0x00E7, !(1u8 << self.slot));
    }

    pub fn deselect(&mut self) {
        self.d.port_write(0x00E7, 0xFF);
    }

    pub fn out(&mut self, b: u8) {
        assert!(self.d.port_write(0x00EB, b));
    }

    /// IN A,(0xEB): the byte of the previous transfer; sends 0xFF.
    pub fn inp(&mut self) -> u8 {
        self.d.port_read(0x00EB).unwrap()
    }

    /// Send a command frame with a correct CRC; return R1 (0xFF: none).
    pub fn command(&mut self, cmd: u8, arg: u32) -> u8 {
        let mut frame = [0x40 | cmd, 0, 0, 0, 0, 0];
        frame[1..5].copy_from_slice(&arg.to_be_bytes());
        frame[5] = crc7(&frame[..5]) << 1 | 1;
        self.frame(frame)
    }

    pub fn frame(&mut self, frame: [u8; 6]) -> u8 {
        for b in frame {
            self.out(b);
        }
        self.response()
    }

    /// Wait for a byte that is not 0xFF.
    pub fn response(&mut self) -> u8 {
        for _ in 0..16 {
            let r = self.inp();
            if r != 0xFF {
                return r;
            }
        }
        0xFF
    }

    pub fn bytes(&mut self, n: usize) -> Vec<u8> {
        (0..n).map(|_| self.inp()).collect()
    }

    /// Wait for the data token and read `len` bytes; checks the CRC16.
    pub fn data(&mut self, len: usize) -> Result<Vec<u8>, u8> {
        let token = self.response();
        if token != 0xFE {
            return Err(token);
        }
        let data = self.bytes(len);
        let crc = self.bytes(2);
        assert_eq!(
            u16::from_be_bytes([crc[0], crc[1]]),
            crc16(&data),
            "data CRC"
        );
        Ok(data)
    }

    /// Wait while the card signals busy; returns the bytes of 0x00 seen.
    /// Up to two 0xFF bytes before the busy are skipped (a stuff byte, and
    /// the byte of the previous transfer that the first IN returns).
    pub fn wait_busy(&mut self) -> usize {
        let mut b = self.inp();
        for _ in 0..2 {
            if b != 0xFF {
                break;
            }
            b = self.inp();
        }
        let mut n = 0;
        while b == 0x00 {
            n += 1;
            assert!(n < 10_000, "busy for ever");
            b = self.inp();
        }
        n
    }

    /// CMD12: the byte received during the CRC (data, still) and the stuff
    /// byte that follows are not R1.
    pub fn stop(&mut self) -> u8 {
        let mut frame = [0x40 | 12, 0, 0, 0, 0, 0];
        frame[5] = crc7(&frame[..5]) << 1 | 1;
        for b in frame {
            self.out(b);
        }
        self.inp();
        self.response()
    }

    /// The initialisation a real driver does. Returns (OCR, polls of ACMD41).
    pub fn init(&mut self) -> (u32, usize) {
        self.deselect();
        for _ in 0..10 {
            self.out(0xFF);
        }
        self.select();
        assert_eq!(self.command(0, 0), 0x01, "CMD0");
        assert_eq!(self.command(8, 0x1AA), 0x01, "CMD8");
        assert_eq!(self.bytes(4), [0x00, 0x00, 0x01, 0xAA], "R7");
        let mut polls = 0;
        loop {
            assert_eq!(self.command(55, 0) & 0xFE, 0, "CMD55");
            polls += 1;
            match self.command(41, 0x4000_0000) {
                0x00 => break,
                0x01 => assert!(polls < 100, "ACMD41 never ready"),
                r => panic!("ACMD41 R1 {r:#04x}"),
            }
        }
        assert_eq!(self.command(58, 0), 0x00, "CMD58");
        let ocr = u32::from_be_bytes(self.bytes(4).try_into().unwrap());
        (ocr, polls)
    }

    /// Read a 512-byte sector with CMD17 (`sdhc`: block address).
    pub fn read_sector(&mut self, lba: u64, sdhc: bool) -> Vec<u8> {
        let arg = if sdhc { lba as u32 } else { (lba * 512) as u32 };
        assert_eq!(self.command(17, arg), 0x00, "CMD17 {lba}");
        self.data(512).expect("data token")
    }

    /// Write a sector with CMD24; returns the data response (masked).
    pub fn write_sector(&mut self, lba: u64, sdhc: bool, data: &[u8]) -> u8 {
        let arg = if sdhc { lba as u32 } else { (lba * 512) as u32 };
        assert_eq!(self.command(24, arg), 0x00, "CMD24 {lba}");
        self.out(0xFF);
        self.out(0xFE);
        for &b in data {
            self.out(b);
        }
        let crc = crc16(data);
        self.out((crc >> 8) as u8);
        self.out(crc as u8);
        let resp = self.response() & 0x1F;
        self.wait_busy();
        resp
    }
}

// ---- FAT formatter -----------------------------------------------------------

pub use zx_divmmc::fat::{format, short_name, Fat};

/// All files under `dir` on the host, with paths relative to `dir`
/// prefixed by `prefix` (directories that are empty are skipped).
pub fn host_files(dir: &std::path::Path, prefix: &str) -> Vec<(String, Vec<u8>)> {
    let mut out = Vec::new();
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    entries.sort();
    for p in entries {
        let name = p.file_name().unwrap().to_str().unwrap().to_string();
        let path = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}/{name}")
        };
        if p.is_dir() {
            out.extend(host_files(&p, &path));
        } else {
            out.push((path, std::fs::read(&p).unwrap()));
        }
    }
    out
}

// ---- FAT reader --------------------------------------------------------------

/// Reads files from a FAT16/FAT32 volume through `read(lba)`.
pub struct FatReader<F: FnMut(u64) -> Vec<u8>> {
    read: F,
    pub fat: Fat,
    spc: u64,
    fat_start: u64,
    root_start: u64,
    root_sectors: u64,
    data_start: u64,
    root_cluster: u32,
}

impl<F: FnMut(u64) -> Vec<u8>> FatReader<F> {
    pub fn open(mut read: F) -> Self {
        let mbr = read(0);
        assert_eq!(&mbr[510..], &[0x55, 0xAA]);
        let start = u32::from_le_bytes(mbr[454..458].try_into().unwrap()) as u64;
        let b = read(start);
        assert_eq!(&b[510..], &[0x55, 0xAA], "boot sector signature");
        let u16_at = |o: usize| u16::from_le_bytes([b[o], b[o + 1]]) as u64;
        let u32_at = |o: usize| u32::from_le_bytes(b[o..o + 4].try_into().unwrap()) as u64;
        assert_eq!(u16_at(11), 512);
        let spc = b[13] as u64;
        let reserved = u16_at(14);
        let fats = b[16] as u64;
        let root_entries = u16_at(17);
        let total = if u16_at(19) != 0 {
            u16_at(19)
        } else {
            u32_at(32)
        };
        let fat_size = if u16_at(22) != 0 {
            u16_at(22)
        } else {
            u32_at(36)
        };
        let root_sectors = (root_entries * 32).div_ceil(512);
        let fat_start = start + reserved;
        let root_start = fat_start + fats * fat_size;
        let data_start = root_start + root_sectors;
        let clusters = (total - (data_start - start)) / spc;
        let fat = if clusters < 65525 {
            Fat::Fat16
        } else {
            Fat::Fat32
        };
        let root_cluster = if fat == Fat::Fat32 {
            u32_at(44) as u32
        } else {
            0
        };
        FatReader {
            read,
            fat,
            spc,
            fat_start,
            root_start,
            root_sectors,
            data_start,
            root_cluster,
        }
    }

    fn next_cluster(&mut self, c: u32) -> Option<u32> {
        let bytes = if self.fat == Fat::Fat16 { 2 } else { 4 };
        let off = c as u64 * bytes;
        let s = (self.read)(self.fat_start + off / 512);
        let o = (off % 512) as usize;
        let v = if self.fat == Fat::Fat16 {
            u16::from_le_bytes([s[o], s[o + 1]]) as u32
        } else {
            u32::from_le_bytes(s[o..o + 4].try_into().unwrap()) & 0x0FFF_FFFF
        };
        let eoc = if self.fat == Fat::Fat16 {
            0xFFF8
        } else {
            0x0FFF_FFF8
        };
        (v >= 2 && v < eoc).then_some(v)
    }

    fn chain(&mut self, first: u32) -> Vec<u8> {
        let mut out = Vec::new();
        let mut c = Some(first);
        while let Some(cl) = c {
            for i in 0..self.spc {
                out.extend((self.read)(
                    self.data_start + (cl as u64 - 2) * self.spc + i,
                ));
            }
            c = self.next_cluster(cl);
        }
        out
    }

    fn dir(&mut self, cluster: u32) -> Vec<u8> {
        if cluster == 0 && self.fat == Fat::Fat16 {
            (0..self.root_sectors)
                .flat_map(|i| (self.read)(self.root_start + i))
                .collect()
        } else {
            self.chain(if cluster == 0 {
                self.root_cluster
            } else {
                cluster
            })
        }
    }

    /// The names in a directory (path "" = root).
    pub fn list(&mut self, path: &str) -> Vec<String> {
        let cluster = if path.is_empty() {
            0
        } else {
            self.find(path).expect("no such directory").0
        };
        let raw = self.dir(cluster);
        let mut names = Vec::new();
        for e in raw.chunks(32) {
            if e[0] == 0 {
                break;
            }
            if e[0] == 0xE5 || e[11] & 0x08 != 0 || e[0] == b'.' {
                continue;
            }
            let base = String::from_utf8_lossy(&e[..8]).trim_end().to_string();
            let ext = String::from_utf8_lossy(&e[8..11]).trim_end().to_string();
            names.push(if ext.is_empty() {
                base
            } else {
                format!("{base}.{ext}")
            });
        }
        names
    }

    /// (first cluster, size, is directory) of `path`.
    pub fn find(&mut self, path: &str) -> Option<(u32, u32, bool)> {
        let mut cluster = 0;
        let mut found = None;
        for part in path.split('/') {
            let want = short_name(part);
            let raw = self.dir(cluster);
            found = None;
            for e in raw.chunks(32) {
                if e[0] == 0 {
                    break;
                }
                if e[..11] == want && e[11] & 0x08 == 0 {
                    let c = (u16::from_le_bytes([e[20], e[21]]) as u32) << 16
                        | u16::from_le_bytes([e[26], e[27]]) as u32;
                    let size = u32::from_le_bytes(e[28..32].try_into().unwrap());
                    found = Some((c, size, e[11] & 0x10 != 0));
                    break;
                }
            }
            cluster = found?.0;
        }
        found
    }

    pub fn read_file(&mut self, path: &str) -> Option<Vec<u8>> {
        let (cluster, size, dir) = self.find(path)?;
        assert!(!dir);
        if size == 0 {
            return Some(vec![]);
        }
        let mut data = self.chain(cluster);
        data.truncate(size as usize);
        Some(data)
    }
}
