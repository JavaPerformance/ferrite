//! Where things are on a track: byte positions of ID and data fields
//! relative to the index hole, as the FDC would see them at 250 kbit/s MFM
//! (6250 bytes per revolution at 300 rpm) or 125 kbit/s FM (3125 bytes).
//!
//! DSK images do not record positions, so they are reconstructed the way
//! the µPD765 FORMAT command writes a track (IBM System 34 / 3740 layout),
//! using the gap 3 stored for the track. Tracks that would not fit in one
//! revolution first have their gap 3 shrunk and then, if still too long, all
//! positions compressed proportionally.
//!
//! `raw` builds the byte stream of a whole track (gaps, sync, address marks,
//! IDs, CRCs, data) for reads that run past the end of a sector's data
//! (READ TRACK with a larger N, DTL lengths).

use crate::image::{Sector, Track};

pub(crate) const MFM_TRACK_BYTES: u64 = 6250;
pub(crate) const FM_TRACK_BYTES: u64 = 3125;

/// Byte offsets of the parts of a sector, from the start of its ID sync.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Encoding {
    pub fm: bool,
    /// Bytes per revolution.
    pub len: u64,
    /// Gap 4a + sync + IAM + gap 1 before the first sector.
    pub pre: u64,
    /// Offset of the ID address mark (first A1 in MFM, FE in FM).
    pub mark: u64,
    /// Offset just after the ID CRC.
    pub id_end: u64,
    /// Offset of the first data byte.
    pub data: u64,
}

pub(crate) const MFM: Encoding = Encoding {
    fm: false,
    len: MFM_TRACK_BYTES,
    pre: 146,
    mark: 12,
    id_end: 22,
    data: 60,
};
pub(crate) const FM: Encoding = Encoding {
    fm: true,
    len: FM_TRACK_BYTES,
    pre: 73,
    mark: 6,
    id_end: 13,
    data: 31,
};

impl Encoding {
    pub fn of(fm: bool) -> Encoding {
        if fm { FM } else { MFM }
    }

    /// Gap filler byte.
    pub fn gap_byte(&self) -> u8 {
        if self.fm { 0xFF } else { 0x4E }
    }

    /// Bytes the FDC looks for a data address mark after an ID before it
    /// gives up (MA + MD).
    pub fn dam_timeout(&self) -> u64 {
        if self.fm { 21 } else { 43 }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct SecPos {
    /// Start of the ID sync bytes, in bytes from the index.
    pub start: u64,
}

#[derive(Clone, Debug)]
pub(crate) struct Layout {
    pub enc: Encoding,
    pub secs: Vec<SecPos>,
}

/// Physical length of a sector from ID sync to the end of its gap 3.
fn sector_span(enc: &Encoding, s: &Sector, gap3: u64) -> u64 {
    if s.missing_dam() {
        // ID field and gap 2, no data field.
        enc.data - (if enc.fm { 7 } else { 16 }) + gap3
    } else {
        enc.data + s.phys_len() as u64 + 2 + gap3
    }
}

impl Layout {
    pub fn new(track: &Track) -> Layout {
        let enc = Encoding::of(track.is_fm());
        let n = track.sectors.len() as u64;
        let mut gap3 = track.gap3 as u64;
        let fixed: u64 = track.sectors.iter().map(|s| sector_span(&enc, s, 0)).sum();
        if n > 0 && enc.pre + fixed + n * gap3 > enc.len {
            gap3 = enc.len.saturating_sub(enc.pre + fixed) / n;
        }
        let mut secs = Vec::with_capacity(n as usize);
        let mut pos = enc.pre;
        for s in &track.sectors {
            secs.push(SecPos { start: pos });
            pos += sector_span(&enc, s, gap3);
        }
        if pos > enc.len {
            // Still too long: squeeze everything into one revolution.
            for p in &mut secs {
                p.start = p.start * enc.len / pos;
            }
        }
        Layout { enc, secs }
    }

    /// Offset of sector `i`'s ID address mark from the index.
    pub fn mark(&self, i: usize) -> u64 {
        self.secs[i].start + self.enc.mark
    }
}

/// CRC-CCITT (polynomial 0x1021) as used by the µPD765, starting at 0xFFFF.
pub(crate) fn crc16(init: u16, bytes: &[u8]) -> u16 {
    let mut crc = init;
    for &b in bytes {
        crc ^= (b as u16) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 {
                crc << 1 ^ 0x1021
            } else {
                crc << 1
            };
        }
    }
    crc
}

/// The whole track as a byte stream of `layout.enc.len` bytes, starting at
/// the index hole. Data fields hold each sector's first stored copy.
pub(crate) fn raw(track: &Track, layout: &Layout) -> Vec<u8> {
    let enc = &layout.enc;
    let len = enc.len as usize;
    let mut t = vec![enc.gap_byte(); len];
    let mut put = |at: u64, bytes: &[u8]| {
        for (k, &b) in bytes.iter().enumerate() {
            t[(at as usize + k) % len] = b;
        }
    };
    // Index address mark.
    if enc.fm {
        put(40, &[0; 6]);
        put(46, &[0xFC]);
    } else {
        put(80, &[0; 12]);
        put(92, &[0xC2, 0xC2, 0xC2, 0xFC]);
    }
    let (sync, marks): (usize, &[u8]) = if enc.fm {
        (6, &[])
    } else {
        (12, &[0xA1, 0xA1, 0xA1])
    };
    for (s, p) in track.sectors.iter().zip(&layout.secs) {
        let mut id = Vec::with_capacity(10);
        id.extend_from_slice(marks);
        id.push(0xFE);
        id.extend_from_slice(&s.id());
        let mut crc = crc16(0xFFFF, &id);
        if s.id_crc_error() {
            crc ^= 0x5A5A;
        }
        put(p.start, &vec![0; sync]);
        put(p.start + sync as u64, &id);
        put(p.start + enc.id_end - 2, &crc.to_be_bytes());
        if s.missing_dam() {
            continue;
        }
        let mut dam = Vec::with_capacity(4);
        dam.extend_from_slice(marks);
        dam.push(if s.deleted() { 0xF8 } else { 0xFB });
        let data = &s.first_copy()[..s.phys_len()];
        let mut crc = crc16(crc16(0xFFFF, &dam), data);
        if s.data_crc_error() {
            crc ^= 0x5A5A;
        }
        put(
            p.start + enc.data - dam.len() as u64 - sync as u64,
            &vec![0; sync],
        );
        put(p.start + enc.data - dam.len() as u64, &dam);
        put(p.start + enc.data, data);
        put(p.start + enc.data + data.len() as u64, &crc.to_be_bytes());
    }
    t
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(n: usize, size: u8, gap3: u8) -> Track {
        Track {
            sectors: (1..=n as u8)
                .map(|r| {
                    Sector::new(
                        [0, 0, r, size],
                        (0..crate::image::size_of_n(size))
                            .map(|i| i as u8)
                            .collect(),
                    )
                })
                .collect(),
            size_code: size,
            gap3,
            filler: 0xE5,
            data_rate: 0,
            rec_mode: 0,
        }
    }

    #[test]
    fn crc_known_answers() {
        // CRC-16/CCITT-FALSE check value.
        assert_eq!(crc16(0xFFFF, b"123456789"), 0x29B1);
        // The MFM sync marks preset the CRC to 0xCDB4.
        assert_eq!(crc16(0xFFFF, &[0xA1, 0xA1, 0xA1]), 0xCDB4);
    }

    #[test]
    fn plus3_track_layout() {
        let t = track(9, 2, 0x52);
        let l = Layout::new(&t);
        assert_eq!(l.enc.len, 6250);
        // 146 bytes of pre-index gap, then one sector every 656 bytes.
        for (i, p) in l.secs.iter().enumerate() {
            assert_eq!(p.start, 146 + 656 * i as u64);
        }
        let raw = raw(&t, &l);
        assert_eq!(raw.len(), 6250);
        assert_eq!(&raw[92..96], &[0xC2, 0xC2, 0xC2, 0xFC]);
        assert_eq!(&raw[146..158], &[0; 12]);
        assert_eq!(&raw[158..166], &[0xA1, 0xA1, 0xA1, 0xFE, 0, 0, 1, 2]);
        let id_crc = crc16(0xFFFF, &raw[158..166]);
        assert_eq!(&raw[166..168], &id_crc.to_be_bytes());
        assert!(raw[168..190].iter().all(|&b| b == 0x4E));
        assert_eq!(&raw[202..206], &[0xA1, 0xA1, 0xA1, 0xFB]);
        assert_eq!(&raw[206..206 + 512], &t.sectors[0].data[..]);
        // CRC over the DAM and data checks to zero with the CRC appended.
        assert_eq!(crc16(0xFFFF, &raw[202..206 + 514]), 0);
        // Gap 4b up to the index.
        assert!(raw[146 + 9 * 656..].iter().all(|&b| b == 0x4E));
    }

    #[test]
    fn crc_errors_and_deleted_marks_in_raw() {
        let mut t = track(2, 2, 0x52);
        t.sectors[0].st1 = 0x20; // ID CRC error
        t.sectors[1].st1 = 0x20;
        t.sectors[1].st2 = 0x60; // deleted + data CRC error
        let l = Layout::new(&t);
        let raw = raw(&t, &l);
        assert_ne!(crc16(0xFFFF, &raw[158..168]), 0);
        assert_eq!(crc16(0xFFFF, &raw[202..206 + 514]), 0);
        let s = 146 + 656;
        assert_eq!(crc16(0xFFFF, &raw[s + 12..s + 22]), 0);
        assert_eq!(raw[s + 59], 0xF8);
        assert_ne!(crc16(0xFFFF, &raw[s + 56..s + 60 + 514]), 0);
    }

    #[test]
    fn overlong_tracks_are_squeezed_into_one_revolution() {
        // Ten 512-byte sectors only fit with a smaller gap 3.
        let l = Layout::new(&track(10, 2, 0x52));
        assert!(l.secs[9].start + 60 + 514 <= 6250);
        assert_eq!(l.secs[1].start - l.secs[0].start, 574 + 36);
        // An 8K sector cannot fit at all: positions stay inside the track.
        let l = Layout::new(&track(1, 6, 0x52));
        assert!(l.secs[0].start < 6250);
        let l = Layout::new(&track(3, 5, 0x52));
        assert!(l.secs.iter().all(|p| p.start < 6250));
        assert!(l.secs.windows(2).all(|w| w[0].start < w[1].start));
    }

    #[test]
    fn fm_layout() {
        let mut t = track(16, 0, 0x10);
        t.rec_mode = 1;
        let l = Layout::new(&t);
        assert_eq!(l.enc.len, 3125);
        assert_eq!(l.secs[0].start, 73);
        assert_eq!(l.secs[1].start - l.secs[0].start, 31 + 128 + 2 + 0x10);
        let raw = raw(&t, &l);
        assert_eq!(raw[46], 0xFC);
        assert_eq!(&raw[79..84], &[0xFE, 0, 0, 1, 0]);
        assert_eq!(crc16(0xFFFF, &raw[79..86]), 0);
        assert_eq!(raw[103], 0xFB);
    }
}
