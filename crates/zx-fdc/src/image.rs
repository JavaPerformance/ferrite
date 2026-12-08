//! DSK ("MV - CPCEMU Disk-File") and EDSK ("EXTENDED CPC DSK File") images.
//!
//! The in-memory model is what a µPD765 can observe on a real disk: for every
//! cylinder and side either "unformatted" or a list of sectors in physical
//! order from the index hole, each with its ID field (C, H, R, N), the FDC
//! status bits recorded for it (CRC errors, deleted data mark, missing data
//! mark) and its data, possibly several copies of it (weak sectors). The
//! track-level gap 3, filler byte, data rate and recording mode are kept too
//! (the gap is used to place sectors on the track, see `layout.rs`).

use crate::DiskError;

/// ST1 / ST2 bits that describe the sector itself (the other bits stored in
/// images, e.g. EN or ND from the dump's result phase, are kept for round
/// trips but ignored by the controller).
pub(crate) const ST1_DE: u8 = 0x20;
pub(crate) const ST1_MA: u8 = 0x01;
pub(crate) const ST2_CM: u8 = 0x40;
pub(crate) const ST2_DD: u8 = 0x20;
pub(crate) const ST2_MD: u8 = 0x01;

/// The largest size code the controller and the images use for lengths
/// (N = 8: 32 KiB; larger codes are treated as 8, as in the EDSK spec).
pub(crate) const MAX_N: u8 = 8;

/// Sector length for a size code.
pub(crate) fn size_of_n(n: u8) -> usize {
    128usize << n.min(MAX_N)
}

const STD_SIG: &[u8] = b"MV - CPC";
const EXT_SIG: &[u8] = b"EXTENDED";
const EXT_HEADER: &[u8; 34] = b"EXTENDED CPC DSK File\r\nDisk-Info\r\n";
const TRACK_SIG: &[u8; 13] = b"Track-Info\r\n\0";
const CREATOR: &[u8; 14] = b"Ferrite zx-fdc";

/// Sector entries that fit in a 256-byte Track-Info block.
const SECTORS_IN_HEADER: usize = 29;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Sector {
    pub c: u8,
    pub h: u8,
    pub r: u8,
    pub n: u8,
    pub st1: u8,
    pub st2: u8,
    /// All stored bytes; `copies` copies of `data.len() / copies` bytes.
    pub data: Vec<u8>,
    /// Number of stored copies (weak/random sector when > 1). 0 when there
    /// is no data at all.
    pub copies: usize,
    /// Which copy the next read returns (weak sectors cycle through them).
    pub next_copy: usize,
}

impl Sector {
    pub fn new(id: [u8; 4], data: Vec<u8>) -> Sector {
        let copies = usize::from(!data.is_empty());
        Sector {
            c: id[0],
            h: id[1],
            r: id[2],
            n: id[3],
            st1: 0,
            st2: 0,
            data,
            copies,
            next_copy: 0,
        }
    }

    pub fn id(&self) -> [u8; 4] {
        [self.c, self.h, self.r, self.n]
    }

    /// Bytes per stored copy.
    pub fn copy_len(&self) -> usize {
        self.data.len().checked_div(self.copies).unwrap_or(0)
    }

    /// The copy a read sees now; advances to the next copy for weak sectors.
    pub fn take_copy(&mut self) -> &[u8] {
        let len = self.copy_len();
        if len == 0 {
            return &[];
        }
        let k = self.next_copy % self.copies;
        self.next_copy = (k + 1) % self.copies;
        &self.data[k * len..(k + 1) * len]
    }

    /// The first stored copy (for building the raw track image).
    pub fn first_copy(&self) -> &[u8] {
        &self.data[..self.copy_len()]
    }

    /// The ID field has a CRC error (DE without DD in the stored status).
    pub fn id_crc_error(&self) -> bool {
        self.st1 & ST1_DE != 0 && self.st2 & ST2_DD == 0
    }

    /// The data field has a CRC error.
    pub fn data_crc_error(&self) -> bool {
        self.st2 & ST2_DD != 0
    }

    /// No data address mark follows the ID.
    pub fn missing_dam(&self) -> bool {
        self.st1 & ST1_MA != 0 || self.st2 & ST2_MD != 0
    }

    /// The data field has a deleted data address mark (F8).
    pub fn deleted(&self) -> bool {
        self.st2 & ST2_CM != 0
    }

    /// The data length the sector physically occupies on the track.
    pub fn phys_len(&self) -> usize {
        if self.missing_dam() {
            0
        } else {
            self.copy_len().min(size_of_n(self.n))
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Track {
    pub sectors: Vec<Sector>,
    /// Track-level sector size code (byte 0x14 of Track-Info).
    pub size_code: u8,
    pub gap3: u8,
    pub filler: u8,
    /// EDSK extension: 0 unknown, 1 SD/DD, 2 HD, 3 ED.
    pub data_rate: u8,
    /// EDSK extension: 0 unknown, 1 FM, 2 MFM.
    pub rec_mode: u8,
}

impl Track {
    /// Recorded in FM (single density).
    pub fn is_fm(&self) -> bool {
        self.rec_mode == 1
    }

    /// Readable at the +3's 250/125 kbit/s data rates.
    pub fn readable_rate(&self) -> bool {
        self.data_rate <= 1
    }
}

/// A floppy disk image (standard "MV - CPC" DSK or "EXTENDED CPC DSK").
#[derive(Clone, Debug)]
pub struct Disk {
    pub(crate) cyls: u8,
    pub(crate) sides: u8,
    /// Index `cyl * sides + side`; `None` = unformatted.
    pub(crate) tracks: Vec<Option<Track>>,
    pub(crate) write_protected: bool,
    pub(crate) modified: bool,
}

fn err<T>(msg: impl Into<String>) -> Result<T, DiskError> {
    Err(DiskError(msg.into()))
}

fn le16(b: &[u8], at: usize) -> usize {
    b[at] as usize | (b[at + 1] as usize) << 8
}

/// `len` bytes from `data[at..]`, zero-padded where the file is short.
fn slice_padded(data: &[u8], at: usize, len: usize) -> Vec<u8> {
    let mut v = vec![0u8; len];
    if at < data.len() {
        let n = len.min(data.len() - at);
        v[..n].copy_from_slice(&data[at..at + n]);
    }
    v
}

impl Disk {
    /// Parse a .dsk image (standard or extended).
    pub fn from_dsk(data: &[u8]) -> Result<Disk, DiskError> {
        if data.len() < 256 {
            return err("DSK image too short");
        }
        let extended = if data.starts_with(EXT_SIG) {
            true
        } else if data.starts_with(STD_SIG) {
            false
        } else {
            return err("not a DSK image (no \"MV - CPC\" or \"EXTENDED\" signature)");
        };
        let cyls = data[0x30];
        let sides = data[0x31];
        if !(1..=2).contains(&sides) {
            return err(format!("DSK image with {sides} sides"));
        }
        let count = cyls as usize * sides as usize;
        if extended && count > 256 - 0x34 {
            return err(format!(
                "EDSK image with {cyls} tracks x {sides} sides does not fit its track table"
            ));
        }
        let mut tracks = Vec::with_capacity(count);
        let mut offset = 0x100usize;
        let std_size = le16(data, 0x32);
        for i in 0..count {
            let size = if extended {
                data[0x34 + i] as usize * 256
            } else {
                std_size
            };
            if size == 0 || offset >= data.len() {
                // EDSK: size 0 = unformatted. Standard: track missing from a
                // truncated file.
                tracks.push(None);
                offset += size;
                continue;
            }
            let block = &data[offset..data.len().min(offset + size)];
            let track = parse_track(block, size, extended).map_err(|e| {
                DiskError(format!(
                    "track {} side {}: {}",
                    i / sides as usize,
                    i % sides as usize,
                    e.0
                ))
            })?;
            tracks.push(track);
            offset += size;
        }
        Ok(Disk {
            cyls,
            sides,
            tracks,
            write_protected: false,
            modified: false,
        })
    }

    /// An unformatted disk (for FORMAT): `sides` 1 or 2, `tracks` 40 or 80.
    pub fn blank(sides: u8, tracks: u8) -> Disk {
        let sides = sides.clamp(1, 2);
        let cyls = tracks.max(1);
        Disk {
            cyls,
            sides,
            tracks: vec![None; cyls as usize * sides as usize],
            write_protected: false,
            modified: false,
        }
    }

    /// Serialise as an extended DSK image (keeps everything the
    /// controller can see: sector IDs, sizes, status bytes, weak sectors).
    pub fn to_dsk(&self) -> Vec<u8> {
        let mut out = vec![0u8; 256];
        out[..34].copy_from_slice(EXT_HEADER);
        out[0x22..0x30].copy_from_slice(CREATOR);
        // The track size table holds at most 204 entries.
        let max_cyls = (256 - 0x34) / self.sides as usize;
        let cyls = (self.cyls as usize).min(max_cyls);
        out[0x30] = cyls as u8;
        out[0x31] = self.sides;
        for i in 0..cyls * self.sides as usize {
            let Some(track) = &self.tracks[i] else {
                continue;
            };
            let block = track_block(
                track,
                (i / self.sides as usize) as u8,
                (i % self.sides as usize) as u8,
            );
            out[0x34 + i] = (block.len() / 256) as u8;
            out.extend_from_slice(&block);
        }
        out
    }

    /// Changed since it was loaded (or since `clear_modified`).
    pub fn modified(&self) -> bool {
        self.modified
    }

    pub fn clear_modified(&mut self) {
        self.modified = false;
    }

    pub fn write_protected(&self) -> bool {
        self.write_protected
    }

    pub fn set_write_protected(&mut self, on: bool) {
        self.write_protected = on;
    }

    /// Number of sides in the image (1 or 2). A drive holding a two-sided
    /// image behaves as a double-headed drive (see the crate README).
    pub fn sides(&self) -> u8 {
        self.sides
    }

    /// Number of cylinders (tracks per side) in the image. FORMAT beyond
    /// the last one extends the image.
    pub fn tracks(&self) -> u8 {
        self.cyls
    }

    pub(crate) fn track(&self, cyl: u8, side: u8) -> Option<&Track> {
        if cyl >= self.cyls || side >= self.sides {
            return None;
        }
        self.tracks[cyl as usize * self.sides as usize + side as usize].as_ref()
    }

    pub(crate) fn track_mut(&mut self, cyl: u8, side: u8) -> Option<&mut Track> {
        if cyl >= self.cyls || side >= self.sides {
            return None;
        }
        self.tracks[cyl as usize * self.sides as usize + side as usize].as_mut()
    }

    /// Replace a track (FORMAT), growing the image when needed.
    pub(crate) fn set_track(&mut self, cyl: u8, side: u8, track: Track) {
        if side >= self.sides {
            return;
        }
        if cyl >= self.cyls {
            self.cyls = cyl + 1;
            self.tracks
                .resize(self.cyls as usize * self.sides as usize, None);
        }
        self.tracks[cyl as usize * self.sides as usize + side as usize] = Some(track);
        self.modified = true;
    }
}

fn parse_track(block: &[u8], size: usize, extended: bool) -> Result<Option<Track>, DiskError> {
    if block.len() < 0x18 || &block[..10] != b"Track-Info" {
        if extended {
            return err("missing Track-Info block");
        }
        // Standard images sometimes zero-fill unformatted tracks.
        return Ok(None);
    }
    let mut nsec = block[0x15] as usize;
    let size_code = block[0x14];
    let header = if extended {
        (0x18 + 8 * nsec).div_ceil(256) * 256
    } else {
        nsec = nsec.min(SECTORS_IN_HEADER);
        256
    };
    if 0x18 + 8 * nsec > block.len() {
        return err("sector list runs past the end of the image");
    }
    let mut lengths: Vec<usize> = Vec::with_capacity(nsec);
    let entry = |i: usize| &block[0x18 + 8 * i..0x20 + 8 * i];
    if extended {
        for i in 0..nsec {
            lengths.push(le16(entry(i), 6));
        }
        // Some early EDSK writers left every length at 0: fall back to the
        // sector size code when the block clearly holds data.
        if lengths.iter().all(|&l| l == 0) && size > header {
            let mut left = size - header;
            for (i, l) in lengths.iter_mut().enumerate() {
                let want = size_of_n(entry(i)[3]);
                *l = want.min(left);
                left -= *l;
            }
        }
    } else {
        let mut per = size_of_n(size_code);
        if nsec > 0 && per * nsec > size.saturating_sub(header) {
            // e.g. N = 6 tracks stored with 0x1800 bytes per sector.
            per = size.saturating_sub(header) / nsec;
        }
        lengths.resize(nsec, per);
    }
    let mut sectors = Vec::with_capacity(nsec);
    let mut at = header;
    for (i, &len) in lengths.iter().enumerate() {
        let e = entry(i);
        let data = slice_padded(block, at, len);
        at += len;
        let nominal = size_of_n(e[3]);
        let copies = if len == 0 {
            0
        } else if extended && len > nominal && len % nominal == 0 {
            len / nominal
        } else {
            1
        };
        sectors.push(Sector {
            c: e[0],
            h: e[1],
            r: e[2],
            n: e[3],
            st1: e[4],
            st2: e[5],
            data,
            copies,
            next_copy: 0,
        });
    }
    Ok(Some(Track {
        sectors,
        size_code,
        gap3: block[0x16],
        filler: block[0x17],
        data_rate: if extended { block[0x12] } else { 0 },
        rec_mode: if extended { block[0x13] } else { 0 },
    }))
}

/// One EDSK Track-Info block plus its sector data, padded to 256 bytes.
fn track_block(track: &Track, cyl: u8, side: u8) -> Vec<u8> {
    // The size table stores the block length / 256 in one byte: drop weak
    // copies (largest first) if a track would not fit.
    let mut sectors: Vec<(&Sector, usize)> =
        track.sectors.iter().map(|s| (s, s.copies.max(1))).collect();
    let header = (0x18 + 8 * sectors.len()).div_ceil(256) * 256;
    loop {
        let total: usize = header
            + sectors
                .iter()
                .map(|(s, k)| if s.copies == 0 { 0 } else { s.copy_len() * k })
                .sum::<usize>();
        if total.div_ceil(256) <= 255 {
            break;
        }
        match sectors
            .iter_mut()
            .filter(|(_, k)| *k > 1)
            .max_by_key(|(s, _)| s.copy_len())
        {
            Some((_, k)) => *k -= 1,
            None => break,
        }
    }
    let mut b = vec![0u8; header];
    b[..13].copy_from_slice(TRACK_SIG);
    b[0x10] = cyl;
    b[0x11] = side;
    b[0x12] = track.data_rate;
    b[0x13] = track.rec_mode;
    b[0x14] = track.size_code;
    b[0x15] = sectors.len() as u8;
    b[0x16] = track.gap3;
    b[0x17] = track.filler;
    let mut data = Vec::new();
    for (i, (s, k)) in sectors.iter().enumerate() {
        let len = if s.copies == 0 {
            0
        } else {
            (s.copy_len() * k).min(0xFFFF)
        };
        let e = &mut b[0x18 + 8 * i..0x20 + 8 * i];
        e[..6].copy_from_slice(&[s.c, s.h, s.r, s.n, s.st1, s.st2]);
        e[6] = len as u8;
        e[7] = (len >> 8) as u8;
        data.extend_from_slice(&s.data[..len]);
    }
    b.extend_from_slice(&data);
    let padded = b.len().div_ceil(256) * 256;
    b.resize(padded.min(255 * 256), 0);
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one_sector_edsk(n: u8, st1: u8, st2: u8, data: &[u8]) -> Vec<u8> {
        let mut img = vec![0u8; 256];
        img[..34].copy_from_slice(EXT_HEADER);
        img[0x30] = 1;
        img[0x31] = 1;
        let mut b = vec![0u8; 256];
        b[..13].copy_from_slice(TRACK_SIG);
        b[0x14] = n;
        b[0x15] = 1;
        b[0x18..0x20].copy_from_slice(&[
            0,
            0,
            1,
            n,
            st1,
            st2,
            data.len() as u8,
            (data.len() >> 8) as u8,
        ]);
        b.extend_from_slice(data);
        b.resize(b.len().div_ceil(256) * 256, 0);
        img[0x34] = (b.len() / 256) as u8;
        img.extend(b);
        img
    }

    fn sector(img: &[u8]) -> Sector {
        Disk::from_dsk(img).unwrap().track(0, 0).unwrap().sectors[0].clone()
    }

    #[test]
    fn weak_copies() {
        let data: Vec<u8> = (0..384).map(|i| (i / 128) as u8).collect();
        let mut s = sector(&one_sector_edsk(0, 0x20, 0x20, &data));
        assert_eq!(s.copies, 3);
        assert_eq!(s.copy_len(), 128);
        let firsts: Vec<u8> = (0..5).map(|_| s.take_copy()[0]).collect();
        assert_eq!(firsts, vec![0, 1, 2, 0, 1]);
    }

    #[test]
    fn longer_but_not_a_multiple_is_one_copy_with_extra_bytes() {
        let s = sector(&one_sector_edsk(1, 0, 0, &[7; 256 + 50]));
        assert_eq!(s.copies, 1);
        assert_eq!(s.copy_len(), 306);
        assert_eq!(s.phys_len(), 256);
    }

    #[test]
    fn shorter_than_nominal() {
        let s = sector(&one_sector_edsk(6, 0x20, 0x20, &[1; 0x1800]));
        assert_eq!(s.copies, 1);
        assert_eq!(s.phys_len(), 0x1800);
        assert!(s.data_crc_error());
        assert!(!s.id_crc_error());
    }

    #[test]
    fn status_flags() {
        let s = sector(&one_sector_edsk(2, 0x20, 0x00, &[0; 512]));
        assert!(s.id_crc_error() && !s.data_crc_error());
        let s = sector(&one_sector_edsk(2, 0x01, 0x01, &[]));
        assert!(s.missing_dam());
        assert_eq!(s.copies, 0);
        assert_eq!(s.phys_len(), 0);
        let s = sector(&one_sector_edsk(2, 0x00, 0x40, &[0; 512]));
        assert!(s.deleted());
        // EN / ND left in a dump's status bytes are not sector properties.
        let s = sector(&one_sector_edsk(2, 0x84, 0x00, &[0; 512]));
        assert!(!s.missing_dam() && !s.id_crc_error() && !s.data_crc_error());
    }

    #[test]
    fn set_track_grows_the_disk() {
        let mut d = Disk::blank(1, 40);
        let t = Disk::from_dsk(&one_sector_edsk(2, 0, 0, &[0; 512]))
            .unwrap()
            .track(0, 0)
            .unwrap()
            .clone();
        d.set_track(41, 0, t.clone());
        assert_eq!(d.tracks(), 42);
        assert!(d.modified());
        assert!(d.track(40, 0).is_none());
        assert!(d.track(41, 0).is_some());
        // Side 1 of a single-sided disk does not exist.
        d.set_track(0, 1, t);
        assert!(d.track(0, 1).is_none());
    }
}
