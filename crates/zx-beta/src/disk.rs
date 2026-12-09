//! Disk images, stored as the raw byte stream of every track.
//!
//! Each track is kept as the WD1793 sees it: one byte per byte cell from the
//! index hole (6250 cells per revolution in MFM at 250 kbit/s and 300 rpm,
//! 3125 in FM), plus a bitmap marking the bytes written with a missing
//! clock (the MFM A1/C2 sync bytes, the FM address marks). Sector-based
//! formats (TRD, SCL, FDI) are converted to that form with the gaps TR-DOS's
//! own FORMAT writes, so the controller sees exactly the layout a real disk
//! would have; UDI stores tracks in this form already.

use crate::trdos;

/// Byte cells per revolution in MFM (250 kbit/s, 300 rpm).
pub(crate) const MFM_TRACK_LEN: usize = 6250;
/// Byte cells per revolution in FM (125 kbit/s, 300 rpm).
pub(crate) const FM_TRACK_LEN: usize = 3125;
/// Cylinders an image may have; the head reaches cylinder `MAX_CYLINDERS - 1`.
pub const MAX_CYLINDERS: usize = 86;

/// CRC-CCITT (polynomial 0x1021, MSB first) as used by the WD1793.
pub(crate) const fn crc_table() -> [u16; 256] {
    let mut t = [0u16; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = (i as u16) << 8;
        let mut k = 0;
        while k < 8 {
            c = if c & 0x8000 != 0 {
                (c << 1) ^ 0x1021
            } else {
                c << 1
            };
            k += 1;
        }
        t[i] = c;
        i += 1;
    }
    t
}

static CRC_TABLE: [u16; 256] = crc_table();

#[inline]
pub(crate) fn crc_byte(crc: u16, b: u8) -> u16 {
    (crc << 8) ^ CRC_TABLE[((crc >> 8) as u8 ^ b) as usize]
}

/// CRC after the three A1 sync bytes of an MFM address mark.
pub(crate) const CRC_A1A1A1: u16 = 0xCDB4;

pub(crate) fn crc_bytes(mut crc: u16, bytes: impl IntoIterator<Item = u8>) -> u16 {
    for b in bytes {
        crc = crc_byte(crc, b);
    }
    crc
}

/// One side of one cylinder: the raw bytes of a revolution. Empty `data`
/// means an unformatted (blank) track.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Track {
    pub(crate) fm: bool,
    pub(crate) data: Vec<u8>,
    marks: Vec<u64>,
}

impl std::fmt::Debug for Track {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.data.is_empty() {
            f.write_str("Track(unformatted)")
        } else {
            write!(
                f,
                "Track({}, {} bytes)",
                if self.fm { "FM" } else { "MFM" },
                self.data.len()
            )
        }
    }
}

impl Track {
    pub(crate) fn unformatted() -> Track {
        Track {
            fm: false,
            data: Vec::new(),
            marks: Vec::new(),
        }
    }

    /// A full revolution of gap bytes (0x4E MFM / 0xFF FM) with no marks.
    pub(crate) fn erased(fm: bool) -> Track {
        let len = if fm { FM_TRACK_LEN } else { MFM_TRACK_LEN };
        Track {
            fm,
            data: vec![if fm { 0xFF } else { 0x4E }; len],
            marks: vec![0; len.div_ceil(64)],
        }
    }

    /// Build from raw bytes and per-byte mark flags, padded with gap bytes
    /// or cut to exactly one revolution.
    pub(crate) fn from_raw(fm: bool, mut data: Vec<u8>, marks: &[bool]) -> Track {
        let len = if fm { FM_TRACK_LEN } else { MFM_TRACK_LEN };
        data.resize(len, if fm { 0xFF } else { 0x4E });
        let mut t = Track {
            fm,
            data,
            marks: vec![0; len.div_ceil(64)],
        };
        for (i, &m) in marks.iter().take(len).enumerate() {
            if m {
                t.marks[i / 64] |= 1 << (i % 64);
            }
        }
        t
    }

    #[inline]
    pub(crate) fn formatted(&self) -> bool {
        !self.data.is_empty()
    }

    #[inline]
    pub(crate) fn len(&self) -> usize {
        self.data.len()
    }

    #[inline]
    pub(crate) fn mark(&self, i: usize) -> bool {
        self.marks[i / 64] & (1 << (i % 64)) != 0
    }

    #[inline]
    pub(crate) fn set(&mut self, i: usize, v: u8, mark: bool) {
        self.data[i] = v;
        if mark {
            self.marks[i / 64] |= 1 << (i % 64);
        } else {
            self.marks[i / 64] &= !(1 << (i % 64));
        }
    }

    /// Byte at position `i` (any value, wraps around the revolution).
    #[inline]
    fn at(&self, i: usize) -> u8 {
        self.data[i % self.data.len()]
    }

    #[inline]
    fn mark_at(&self, i: usize) -> bool {
        self.mark(i % self.data.len())
    }

    /// Is the byte at `i` (wrapping) the last byte of an address mark with
    /// a value accepted by `ok`? MFM: three A1 sync bytes then the mark
    /// byte; FM: a byte written with the address-mark clock.
    pub(crate) fn is_mark(&self, i: usize, ok: impl Fn(u8) -> bool) -> bool {
        if !self.formatted() || !ok(self.at(i)) {
            return false;
        }
        if self.fm {
            return self.mark_at(i);
        }
        let n = self.data.len();
        let i = i % n + n; // so that i - 3 does not underflow
        (1..=3).all(|k| self.at(i - k) == 0xA1 && self.mark_at(i - k))
    }

    /// Positions of every ID address mark, in rotational order.
    pub(crate) fn id_marks(&self) -> Vec<usize> {
        (0..self.data.len())
            .filter(|&i| self.is_mark(i, |b| b == 0xFE))
            .collect()
    }

    /// The ID field following the mark at `pos`: (C, H, R, N, CRC ok).
    pub(crate) fn id_at(&self, pos: usize) -> ([u8; 4], bool) {
        let id = [
            self.at(pos + 1),
            self.at(pos + 2),
            self.at(pos + 3),
            self.at(pos + 4),
        ];
        let stored = (self.at(pos + 5) as u16) << 8 | self.at(pos + 6) as u16;
        (id, self.field_crc(pos, 4) == stored)
    }

    /// CRC of the field of `len` bytes that follows the mark at `pos`.
    pub(crate) fn field_crc(&self, pos: usize, len: usize) -> u16 {
        let start = if self.fm { 0xFFFF } else { CRC_A1A1A1 };
        crc_bytes(start, (0..=len).map(|k| self.at(pos + k)))
    }

    /// The data mark searched for after an ID whose mark is at `id_pos`:
    /// within 43 bytes (MFM) / 30 bytes (FM) of the ID's last CRC byte.
    /// Returns the mark's position.
    pub(crate) fn data_mark_after(&self, id_pos: usize) -> Option<usize> {
        let window = if self.fm { 30 } else { 43 };
        let first = id_pos + 7;
        (first..first + window).find(|&i| self.is_mark(i, |b| (0xF8..=0xFB).contains(&b)))
    }

    /// Find sector `r` (any C/H, N as given) and return its data and
    /// whether the data CRC is correct. Used for image conversion.
    pub(crate) fn read_sector(&self, r: u8, n: u8) -> Option<(Vec<u8>, bool)> {
        for pos in self.id_marks() {
            let (id, ok) = self.id_at(pos);
            if !ok || id[2] != r || id[3] & 3 != n & 3 {
                continue;
            }
            let dam = self.data_mark_after(pos)?;
            let len = 128usize << (id[3] & 3);
            let data: Vec<u8> = (0..len).map(|k| self.at(dam + 1 + k)).collect();
            let stored = (self.at(dam + 1 + len) as u16) << 8 | self.at(dam + 2 + len) as u16;
            return Some((data, self.field_crc(dam, len) == stored));
        }
        None
    }

    /// Overwrite the data of sector `r` in place (for building images).
    pub(crate) fn write_sector(&mut self, r: u8, data: &[u8]) -> bool {
        for pos in self.id_marks() {
            let (id, ok) = self.id_at(pos);
            if !ok || id[2] != r {
                continue;
            }
            let Some(dam) = self.data_mark_after(pos) else {
                return false;
            };
            let len = (128usize << (id[3] & 3)).min(data.len());
            let n = self.data.len();
            for (k, &b) in data[..len].iter().enumerate() {
                self.data[(dam + 1 + k) % n] = b;
            }
            let crc = self.field_crc(dam, 128 << (id[3] & 3));
            let full = 128usize << (id[3] & 3);
            self.data[(dam + 1 + full) % n] = (crc >> 8) as u8;
            self.data[(dam + 2 + full) % n] = crc as u8;
            return true;
        }
        false
    }
}

/// Builds a track byte by byte, as the WD1793's Write Track would.
pub(crate) struct TrackWriter {
    fm: bool,
    data: Vec<u8>,
    marks: Vec<bool>,
    crc: u16,
}

impl TrackWriter {
    pub(crate) fn new(fm: bool) -> TrackWriter {
        TrackWriter {
            fm,
            data: Vec::with_capacity(MFM_TRACK_LEN),
            marks: Vec::new(),
            crc: 0xFFFF,
        }
    }

    fn push(&mut self, b: u8, mark: bool) {
        self.data.push(b);
        self.marks.push(mark);
    }

    /// `n` plain bytes.
    pub(crate) fn fill(&mut self, n: usize, b: u8) {
        for _ in 0..n {
            self.byte(b);
        }
    }

    /// One plain byte, included in the CRC.
    pub(crate) fn byte(&mut self, b: u8) {
        self.push(b, false);
        self.crc = crc_byte(self.crc, b);
    }

    /// An address mark (FE ID, FB data, F8 deleted data): the MFM sync
    /// bytes or the FM clock pattern, with the CRC preset.
    pub(crate) fn address_mark(&mut self, b: u8) {
        if self.fm {
            self.push(b, true);
            self.crc = crc_byte(0xFFFF, b);
        } else {
            for _ in 0..3 {
                self.push(0xA1, true);
            }
            self.push(b, false);
            self.crc = crc_byte(CRC_A1A1A1, b);
        }
    }

    /// The two CRC bytes of the current field.
    pub(crate) fn crc(&mut self) {
        let c = self.crc;
        self.push((c >> 8) as u8, false);
        self.push(c as u8, false);
    }

    /// One complete sector in IBM System 34 layout: sync, ID, gap 2,
    /// sync, data, gap 3.
    pub(crate) fn sector(
        &mut self,
        id: [u8; 4],
        data: &[u8],
        deleted: bool,
        id_crc_ok: bool,
        gap3: usize,
    ) {
        let (sync, gap) = if self.fm { (6, 0xFF) } else { (12, 0x4E) };
        self.fill(sync, 0x00);
        self.address_mark(0xFE);
        for b in id {
            self.byte(b);
        }
        if id_crc_ok {
            self.crc();
        } else {
            let c = !self.crc;
            self.push((c >> 8) as u8, false);
            self.push(c as u8, false);
        }
        self.fill(if self.fm { 11 } else { 22 }, gap);
        self.fill(sync, 0x00);
        self.address_mark(if deleted { 0xF8 } else { 0xFB });
        for &b in data {
            self.byte(b);
        }
        self.crc();
        self.fill(gap3, gap);
    }

    pub(crate) fn len(&self) -> usize {
        self.data.len()
    }

    pub(crate) fn finish(self) -> Track {
        Track::from_raw(self.fm, self.data, &self.marks)
    }
}

/// The order TR-DOS 5.0x FORMAT puts the 16 sectors in (interleave 2).
pub(crate) const TRDOS_INTERLEAVE: [u8; 16] =
    [1, 9, 2, 10, 3, 11, 4, 12, 5, 13, 6, 14, 7, 15, 8, 16];

/// A track exactly as TR-DOS 5.03 FORMAT writes it: 10 x 4E, then per
/// sector 12 x 00, A1 A1 A1 FE, C, H = 0, R, N = 1, CRC, 22 x 4E, 12 x 00,
/// A1 A1 A1 FB, 256 data bytes, CRC, 50 x 4E; 4E to the index.
pub(crate) fn trdos_track(cyl: u8, sector: impl Fn(u8) -> [u8; 256]) -> Track {
    let mut w = TrackWriter::new(false);
    w.fill(10, 0x4E);
    for &r in &TRDOS_INTERLEAVE {
        w.sector([cyl, 0, r, 1], &sector(r), false, true, 50);
    }
    w.finish()
}

/// A disk in one of the four drives: up to [`MAX_CYLINDERS`] cylinders of
/// two sides, each a raw track.
#[derive(Clone, Debug)]
pub struct Disk {
    tracks: Vec<[Track; 2]>,
    sides: u8,
    write_protected: bool,
    modified: bool,
    // Host bookkeeping. The first write after a save snapshot invalidates its token.
    save_token: Option<SaveToken>,
}

#[derive(Clone, Debug)]
pub struct SaveToken(std::sync::Arc<()>);

impl PartialEq for Disk {
    fn eq(&self, other: &Self) -> bool {
        self.tracks == other.tracks && self.sides == other.sides
            && self.write_protected == other.write_protected && self.modified == other.modified
    }
}

impl Eq for Disk {}

/// What [`Disk::open`] recognised.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageFormat {
    Trd,
    Scl,
    Udi,
    Fdi,
}

impl Disk {
    fn with_tracks(cylinders: usize, sides: u8) -> Disk {
        Disk {
            tracks: (0..cylinders)
                .map(|_| [Track::unformatted(), Track::unformatted()])
                .collect(),
            sides: sides.clamp(1, 2),
            write_protected: false,
            modified: false,
            save_token: None,
        }
    }

    /// An unformatted disk (for FORMAT): `tracks` cylinders (40 or 80;
    /// at most 86), `sides` 1 or 2. Note the argument order (tracks
    /// first), unlike `zx_fdc::Disk::blank(sides, tracks)`.
    pub fn blank(tracks: u8, sides: u8) -> Disk {
        Disk::with_tracks((tracks as usize).clamp(1, MAX_CYLINDERS), sides)
    }

    /// A freshly formatted, empty TR-DOS disk, as FORMAT "label" leaves
    /// it: 16 sectors of 256 bytes per track, catalogue and disk info in
    /// track 0. `tracks` 40 or 80, `sides` 1 or 2.
    pub fn new_trdos(tracks: u8, sides: u8, label: &str) -> Disk {
        let tracks = if tracks <= 40 { 40 } else { 80 };
        let sides = sides.clamp(1, 2);
        let mut img = vec![0u8; tracks as usize * sides as usize * 4096];
        trdos::write_info_sector(&mut img, tracks, sides, label);
        Disk::from_sectors(&img, tracks as usize, sides)
    }

    /// Recognise a TRD, SCL, UDI or FDI image by its contents.
    pub fn open(data: &[u8]) -> Result<(Disk, ImageFormat), String> {
        if data.starts_with(b"SINCLAIR") {
            Ok((Disk::from_scl(data)?, ImageFormat::Scl))
        } else if data.starts_with(b"UDI!") {
            Ok((Disk::from_udi(data)?, ImageFormat::Udi))
        } else if data.starts_with(b"udi!") {
            Err("compressed UDI images are not supported".into())
        } else if data.starts_with(b"FDI") {
            Ok((Disk::from_fdi(data)?, ImageFormat::Fdi))
        } else {
            Ok((Disk::from_trd(data)?, ImageFormat::Trd))
        }
    }

    /// A TRD image: logical tracks of 16 x 256-byte sectors, logical track
    /// = cylinder x 2 + side on double-sided disks. The geometry comes from
    /// the disk-type byte (offset 0x8E3: 0x16 80 tracks DS, 0x17 40 DS, 0x18
    /// 80 SS, 0x19 40 SS; anything else is taken as 80 DS); a shorter file
    /// is padded with zero sectors (TRD files often omit unused tracks), a
    /// longer one adds cylinders.
    pub fn from_trd(data: &[u8]) -> Result<Disk, String> {
        if data.is_empty() {
            return Err("empty TRD image".into());
        }
        if !data.len().is_multiple_of(256) {
            return Err(format!(
                "TRD image size {} is not a whole number of sectors",
                data.len()
            ));
        }
        let (mut cyls, sides) = match data.get(0x8E3) {
            Some(0x17) => (40, 2),
            Some(0x18) => (80, 1),
            Some(0x19) => (40, 1),
            _ => (80, 2),
        };
        let per_cyl = 4096 * sides as usize;
        cyls = cyls.max(data.len().div_ceil(per_cyl));
        if cyls > MAX_CYLINDERS {
            return Err(format!("TRD image too large ({} bytes)", data.len()));
        }
        Ok(Disk::from_sectors(data, cyls, sides))
    }

    fn from_sectors(data: &[u8], cyls: usize, sides: u8) -> Disk {
        let mut disk = Disk::with_tracks(cyls, sides);
        for c in 0..cyls {
            for s in 0..sides as usize {
                let base = (c * sides as usize + s) * 4096;
                disk.tracks[c][s] = trdos_track(c as u8, |r| {
                    let mut buf = [0u8; 256];
                    let off = base + (r as usize - 1) * 256;
                    if off < data.len() {
                        let n = (data.len() - off).min(256);
                        buf[..n].copy_from_slice(&data[off..off + n]);
                    }
                    buf
                });
            }
        }
        disk
    }

    /// An SCL archive ("SINCLAIR", file count, 14-byte headers, the files'
    /// sectors, 32-bit sum), laid out on a new 80-track double-sided
    /// TR-DOS disk as TR-DOS would copy them: files one after the other from
    /// track 1, catalogue and disk info filled in. A wrong checksum is
    /// accepted (many archives have one); truncated archives are not.
    pub fn from_scl(data: &[u8]) -> Result<Disk, String> {
        let img = trdos::scl_to_trd(data)?;
        Ok(Disk::from_sectors(&img, 80, 2))
    }

    /// A TRD image of the disk: for each logical track the 16 sectors
    /// numbered 1-16 with 256 bytes (found by their ID, wherever they are on
    /// the track); missing or unreadable sectors are written as zeros.
    pub fn to_trd(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.tracks.len() * self.sides as usize * 4096);
        for cyl in &self.tracks {
            for track in cyl.iter().take(self.sides as usize) {
                for r in 1..=16u8 {
                    match track.read_sector(r, 1) {
                        Some((d, _)) => out.extend_from_slice(&d),
                        None => out.extend_from_slice(&[0; 256]),
                    }
                }
            }
        }
        out
    }

    /// True when the controller has written to the disk since it was
    /// created or since [`Disk::clear_modified`].
    pub fn modified(&self) -> bool {
        self.modified
    }

    pub fn clear_modified(&mut self) {
        self.modified = false;
    }

    /// Identify the current mounted track contents across an asynchronous host write.
    pub fn save_token(&mut self) -> SaveToken {
        self.save_token.get_or_insert_with(|| SaveToken(std::sync::Arc::new(()))).clone()
    }

    /// Clear the dirty flag only if this is still the disk and revision that were written.
    pub fn mark_saved(&mut self, token: &SaveToken) -> bool {
        if self.save_token.as_ref().is_some_and(|t| std::sync::Arc::ptr_eq(&t.0, &token.0)) {
            self.clear_modified();
            true
        } else {
            false
        }
    }

    pub fn write_protected(&self) -> bool {
        self.write_protected
    }

    pub fn set_write_protected(&mut self, on: bool) {
        self.write_protected = on;
    }

    /// Number of cylinders in the image (FORMAT beyond them adds more).
    pub fn cylinders(&self) -> u8 {
        self.tracks.len() as u8
    }

    /// 1 or 2 (writing to side 1 of a one-sided image makes it 2).
    pub fn sides(&self) -> u8 {
        self.sides
    }

    /// Data of sector `r` (with 256 bytes) on a cylinder and side, if it
    /// can be found: `(data, crc_ok)`.
    pub fn read_sector(&self, cyl: u8, side: u8, r: u8) -> Option<(Vec<u8>, bool)> {
        self.track(cyl, side as usize)?.read_sector(r, 1)
    }

    /// Read the 256-byte sector of a TR-DOS logical position (logical
    /// track = cylinder x sides + side, sector 0-15).
    pub(crate) fn logical_sector(&self, lt: usize, sector: u8) -> Option<Vec<u8>> {
        let sides = self.sides as usize;
        let t = self.track((lt / sides) as u8, lt % sides)?;
        t.read_sector(sector + 1, 1).map(|(d, _)| d)
    }

    pub(crate) fn write_logical_sector(&mut self, lt: usize, sector: u8, data: &[u8]) -> bool {
        let sides = self.sides as usize;
        let (c, s) = (lt / sides, lt % sides);
        let wrote = self.tracks.get_mut(c).is_some_and(|cyl| cyl[s].write_sector(sector + 1, data));
        if wrote {
            self.set_modified();
        }
        wrote
    }

    pub(crate) fn track(&self, cyl: u8, side: usize) -> Option<&Track> {
        self.tracks.get(cyl as usize).map(|c| &c[side & 1])
    }

    /// The track to write to (growing the image when FORMAT goes past its
    /// last cylinder or onto side 1 of a one-sided image); `None` past
    /// [`MAX_CYLINDERS`].
    pub(crate) fn track_for_write(&mut self, cyl: u8, side: usize) -> Option<&mut Track> {
        let cyl = cyl as usize;
        if cyl >= MAX_CYLINDERS {
            return None;
        }
        while self.tracks.len() <= cyl {
            self.tracks
                .push([Track::unformatted(), Track::unformatted()]);
        }
        if side == 1 {
            self.sides = 2;
        }
        self.set_modified();
        Some(&mut self.tracks[cyl][side & 1])
    }

    /// UDI ("Ultra Disk Image") 1.0: raw tracks with their sync-byte
    /// bitmap. Track types 0 (MFM), 1 (FM) and 2 (mixed, read as MFM) are
    /// accepted; weak-sector (0x80+) and compressed images are not. The
    /// CRC is checked.
    pub fn from_udi(data: &[u8]) -> Result<Disk, String> {
        if data.len() < 20 || !data.starts_with(b"UDI!") {
            return Err("not a UDI image".into());
        }
        let size = u32::from_le_bytes([data[4], data[5], data[6], data[7]]) as usize;
        if size + 4 != data.len() {
            return Err("UDI image size does not match its header".into());
        }
        let stored =
            u32::from_le_bytes([data[size], data[size + 1], data[size + 2], data[size + 3]]);
        if udi_crc(&data[..size]) != stored {
            return Err("UDI image CRC error".into());
        }
        if data[8] != 0 {
            return Err(format!("unsupported UDI version {}", data[8]));
        }
        let cyls = data[9] as usize + 1;
        let sides = data[10] as usize + 1;
        if cyls > MAX_CYLINDERS || sides > 2 {
            return Err(format!("UDI geometry {cyls} x {sides} not supported"));
        }
        let ext = u32::from_le_bytes([data[12], data[13], data[14], data[15]]) as usize;
        let mut p = 16 + ext;
        let mut disk = Disk::with_tracks(cyls, sides as u8);
        for c in 0..cyls {
            for s in 0..sides {
                let hdr = data.get(p..p + 3).ok_or("UDI image truncated")?;
                let (ttype, len) = (hdr[0], u16::from_le_bytes([hdr[1], hdr[2]]) as usize);
                if ttype > 2 {
                    return Err(format!("UDI track type {ttype:#04x} not supported"));
                }
                let clen = len.div_ceil(8);
                let bytes = data.get(p + 3..p + 3 + len).ok_or("UDI image truncated")?;
                let clocks = data
                    .get(p + 3 + len..p + 3 + len + clen)
                    .ok_or("UDI image truncated")?;
                p += 3 + len + clen + if ttype == 2 { clen } else { 0 };
                if len == 0 {
                    continue;
                }
                let marks: Vec<bool> = (0..len)
                    .map(|i| clocks[i / 8] & (1 << (i % 8)) != 0)
                    .collect();
                disk.tracks[c][s] = Track::from_raw(ttype == 1, bytes.to_vec(), &marks);
            }
        }
        Ok(disk)
    }

    /// UDI 1.0 image of the disk (exact raw tracks, unformatted tracks as
    /// length 0).
    pub fn to_udi(&self) -> Vec<u8> {
        let mut out = b"UDI!\0\0\0\0".to_vec();
        out.push(0);
        out.push(self.tracks.len() as u8 - 1);
        out.push(self.sides - 1);
        out.extend_from_slice(&[0; 5]);
        for cyl in &self.tracks {
            for t in cyl.iter().take(self.sides as usize) {
                out.push(t.fm as u8);
                out.extend_from_slice(&(t.len() as u16).to_le_bytes());
                out.extend_from_slice(&t.data);
                let mut clocks = vec![0u8; t.len().div_ceil(8)];
                for i in 0..t.len() {
                    if t.mark(i) {
                        clocks[i / 8] |= 1 << (i % 8);
                    }
                }
                out.extend_from_slice(&clocks);
            }
        }
        let size = out.len() as u32;
        out[4..8].copy_from_slice(&size.to_le_bytes());
        let crc = udi_crc(&out);
        out.extend_from_slice(&crc.to_le_bytes());
        out
    }

    /// FDI (UKV Spectrum Debugger / Unreal) image: per-track sector lists
    /// with their IDs. Sectors are laid out with TR-DOS gaps (squeezed when
    /// a track holds more); a sector whose flags have no size bit set gets
    /// an ID CRC error and no data, flag bit 7 a deleted data mark.
    pub fn from_fdi(data: &[u8]) -> Result<Disk, String> {
        let rd16 = |o: usize| -> Result<usize, String> {
            data.get(o..o + 2)
                .map(|b| u16::from_le_bytes([b[0], b[1]]) as usize)
                .ok_or_else(|| "FDI image truncated".to_string())
        };
        if data.len() < 14 || !data.starts_with(b"FDI") {
            return Err("not an FDI image".into());
        }
        let cyls = rd16(4)?;
        let sides = rd16(6)?;
        if cyls == 0 || cyls > MAX_CYLINDERS || sides == 0 || sides > 2 {
            return Err(format!("FDI geometry {cyls} x {sides} not supported"));
        }
        let data_off = rd16(0x0A)?;
        let mut h = 0x0E + rd16(0x0C)?;
        let mut disk = Disk::with_tracks(cyls, sides as u8);
        disk.write_protected = data[3] == 1;
        for c in 0..cyls {
            for s in 0..sides {
                let th = data.get(h..h + 7).ok_or("FDI image truncated")?;
                let toff = u32::from_le_bytes([th[0], th[1], th[2], th[3]]) as usize;
                let n = th[6] as usize;
                let mut secs = Vec::with_capacity(n);
                for k in 0..n {
                    let sh = data
                        .get(h + 7 + 7 * k..h + 14 + 7 * k)
                        .ok_or("FDI image truncated")?;
                    let len = 128usize << (sh[3] & 3);
                    let soff = data_off + toff + u16::from_le_bytes([sh[5], sh[6]]) as usize;
                    let has_data = sh[4] & 0x3F != 0;
                    let bytes = if has_data {
                        let mut b = data
                            .get(soff..(soff + len).min(data.len()))
                            .ok_or("FDI sector data missing")?
                            .to_vec();
                        b.resize(len, 0);
                        b
                    } else {
                        Vec::new()
                    };
                    secs.push(([sh[0], sh[1], sh[2], sh[3]], bytes, sh[4] & 0x80 != 0));
                }
                h += 7 + 7 * n;
                if n == 0 {
                    continue;
                }
                disk.tracks[c][s] = layout_track(&secs);
            }
        }
        Ok(disk)
    }

    fn set_modified(&mut self) {
        self.modified = true;
        self.save_token = None;
    }

    /// TR-DOS catalogue entries (deleted files excluded), for a file
    /// browser. Empty if the disk has no readable TR-DOS catalogue.
    pub fn catalogue(&self) -> Vec<trdos::FileEntry> {
        trdos::catalogue(self)
            .into_iter()
            .filter(|f| !f.deleted)
            .collect()
    }

    /// The TR-DOS disk information (label, free space, ...), if track 0
    /// sector 9 is readable and carries the TR-DOS id byte 0x10.
    pub fn info(&self) -> Option<trdos::DiskInfo> {
        trdos::disk_info(self)
    }

    /// The contents of a catalogue entry's sectors (`sectors x 256` bytes,
    /// so including the padding of the last sector).
    pub fn file_data(&self, entry: &trdos::FileEntry) -> Vec<u8> {
        trdos::file_data(self, entry)
    }

    /// Add a file to a TR-DOS disk as TR-DOS SAVE would: after the last
    /// file, catalogue and disk info updated. `start` and `length` are the
    /// catalogue's two parameters (for CODE: load address and length).
    pub fn add_file(
        &mut self,
        name: &str,
        ext: u8,
        start: u16,
        length: u16,
        data: &[u8],
    ) -> Result<(), String> {
        trdos::add_file(self, name, ext, start, length, data)
    }
}

/// Lay out sectors on an MFM track with TR-DOS gaps, shrinking gap 3 (and
/// then gap 2 and the sync runs) when they do not fit in a revolution.
fn layout_track(secs: &[([u8; 4], Vec<u8>, bool)]) -> Track {
    let data_len: usize = secs
        .iter()
        .map(|s| s.1.len().max(128 << (s.0[3] & 3)))
        .sum();
    let n = secs.len();
    // Fixed per-sector overhead without gap 3: 12+4+4+2+22+12+4+2.
    let fixed = 62;
    let room = MFM_TRACK_LEN.saturating_sub(10 + data_len + n * fixed);
    let gap3 = (room / n.max(1)).min(50);
    let mut w = TrackWriter::new(false);
    w.fill(10, 0x4E);
    for (id, bytes, deleted) in secs {
        if bytes.is_empty() {
            // ID with a CRC error and no data field.
            w.fill(12, 0x00);
            w.address_mark(0xFE);
            for b in id {
                w.byte(*b);
            }
            let c = !w.crc;
            w.push((c >> 8) as u8, false);
            w.push(c as u8, false);
            w.fill(22 + gap3, 0x4E);
        } else {
            w.sector(*id, bytes, *deleted, true, gap3);
        }
        if w.len() > MFM_TRACK_LEN {
            break;
        }
    }
    w.finish()
}

/// The CRC-32 variant used by UDI (as in the format's reference code: the
/// register is a signed 32-bit integer, so the right shift is arithmetic).
pub(crate) fn udi_crc(data: &[u8]) -> u32 {
    let mut crc: i32 = -1;
    for &b in data {
        crc ^= -1 ^ b as i32;
        for _ in 0..8 {
            let temp = -(crc & 1);
            crc >>= 1;
            crc ^= 0xEDB8_8320u32 as i32 & temp;
        }
        crc ^= -1;
    }
    crc as u32
}
