//! The TR-DOS file system: catalogue, disk information sector, SCL archives.
//!
//! Track 0 holds the catalogue in sectors 1-8 (128 entries of 16 bytes) and
//! the disk information in sector 9. Files are contiguous runs of sectors,
//! addressed by logical track (cylinder x 2 + side on double-sided disks)
//! and sector 0-15.

use crate::disk::Disk;

/// One catalogue entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileEntry {
    /// The 8 name bytes as stored (space padded).
    pub raw_name: [u8; 8],
    /// The type letter: `B` BASIC, `C` code, `D` data array, `#` print
    /// file, or anything else.
    pub ext: u8,
    /// First parameter: start address (code), total length (BASIC).
    pub start: u16,
    /// Second parameter: length (code), program length without variables
    /// (BASIC).
    pub length: u16,
    /// Length in sectors.
    pub sectors: u8,
    /// First sector (0-15) and logical track.
    pub first_sector: u8,
    pub first_track: u8,
    /// Erased (first name byte 0x01), still in the catalogue.
    pub deleted: bool,
}

impl FileEntry {
    /// The name with trailing spaces removed and non-printable bytes as `?`.
    pub fn name(&self) -> String {
        let s: String = self.raw_name.iter().map(|&b| printable(b)).collect();
        s.trim_end().to_string()
    }

    /// `NAME    <B>`, as TR-DOS CAT shows it.
    pub fn display_name(&self) -> String {
        let s: String = self.raw_name.iter().map(|&b| printable(b)).collect();
        format!("{s}<{}>", printable(self.ext))
    }

    fn from_bytes(e: &[u8]) -> FileEntry {
        FileEntry {
            raw_name: e[0..8].try_into().unwrap(),
            ext: e[8],
            start: u16::from_le_bytes([e[9], e[10]]),
            length: u16::from_le_bytes([e[11], e[12]]),
            sectors: e[13],
            first_sector: e[14],
            first_track: e[15],
            deleted: e[0] == 0x01,
        }
    }
}

fn printable(b: u8) -> char {
    if (0x20..0x7F).contains(&b) {
        b as char
    } else {
        '?'
    }
}

/// The disk information sector (track 0, sector 9).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiskInfo {
    /// The label given to FORMAT, trailing spaces removed.
    pub label: String,
    /// 0x16 80 tracks DS, 0x17 40 DS, 0x18 80 SS, 0x19 40 SS.
    pub disk_type: u8,
    /// Catalogue entries in use (including erased ones).
    pub files: u8,
    pub deleted_files: u8,
    pub free_sectors: u16,
    pub first_free_sector: u8,
    pub first_free_track: u8,
}

/// Fill in the disk information sector of a blank TRD image.
pub(crate) fn write_info_sector(img: &mut [u8], tracks: u8, sides: u8, label: &str) {
    let info = &mut img[0x800..0x900];
    info.fill(0);
    let total = tracks as u16 * sides as u16 * 16;
    info[0xE1] = 0;
    info[0xE2] = 1;
    info[0xE3] = match (tracks, sides) {
        (40, 2) => 0x17,
        (80, 1) => 0x18,
        (40, 1) => 0x19,
        _ => 0x16,
    };
    info[0xE4] = 0;
    info[0xE5..0xE7].copy_from_slice(&(total - 16).to_le_bytes());
    info[0xE7] = 0x10;
    info[0xEA..0xF3].fill(0x20);
    info[0xF4] = 0;
    let mut l = [0x20u8; 8];
    for (d, s) in l.iter_mut().zip(label.bytes()) {
        *d = s;
    }
    info[0xF5..0xFD].copy_from_slice(&l);
}

pub(crate) fn disk_info(disk: &Disk) -> Option<DiskInfo> {
    let s = disk.logical_sector(0, 8)?;
    if s[0xE7] != 0x10 {
        return None;
    }
    let label: String = s[0xF5..0xFD].iter().map(|&b| printable(b)).collect();
    Some(DiskInfo {
        label: label.trim_end().to_string(),
        disk_type: s[0xE3],
        files: s[0xE4],
        deleted_files: s[0xF4],
        free_sectors: u16::from_le_bytes([s[0xE5], s[0xE6]]),
        first_free_sector: s[0xE1],
        first_free_track: s[0xE2],
    })
}

/// Every entry up to the first 0x00 name byte, erased ones included.
pub(crate) fn catalogue(disk: &Disk) -> Vec<FileEntry> {
    let mut out = Vec::new();
    for sec in 0..8u8 {
        let Some(s) = disk.logical_sector(0, sec) else {
            return out;
        };
        for e in s.chunks(16) {
            if e[0] == 0 {
                return out;
            }
            out.push(FileEntry::from_bytes(e));
        }
    }
    out
}

pub(crate) fn file_data(disk: &Disk, f: &FileEntry) -> Vec<u8> {
    let mut out = Vec::with_capacity(f.sectors as usize * 256);
    let mut lt = f.first_track as usize;
    let mut sec = f.first_sector;
    for _ in 0..f.sectors {
        out.extend(disk.logical_sector(lt, sec).unwrap_or_else(|| vec![0; 256]));
        sec += 1;
        if sec == 16 {
            sec = 0;
            lt += 1;
        }
    }
    out
}

pub(crate) fn add_file(
    disk: &mut Disk,
    name: &str,
    ext: u8,
    start: u16,
    length: u16,
    data: &[u8],
) -> Result<(), String> {
    let mut info = disk
        .logical_sector(0, 8)
        .ok_or("no TR-DOS disk information sector")?;
    if info[0xE7] != 0x10 {
        return Err("not a TR-DOS disk".into());
    }
    let slot = info[0xE4] as usize;
    if slot >= 128 {
        return Err("catalogue full".into());
    }
    let sectors = data.len().div_ceil(256);
    if sectors > 255 {
        return Err("file too long".into());
    }
    let free = u16::from_le_bytes([info[0xE5], info[0xE6]]) as usize;
    if sectors > free {
        return Err("disk full".into());
    }
    let (mut sec, mut lt) = (info[0xE1], info[0xE2] as usize);
    let (first_sector, first_track) = (sec, lt as u8);
    for chunk in data.chunks(256) {
        let mut buf = [0u8; 256];
        buf[..chunk.len()].copy_from_slice(chunk);
        if !disk.write_logical_sector(lt, sec, &buf) {
            return Err(format!("cannot write logical track {lt} sector {sec}"));
        }
        sec += 1;
        if sec == 16 {
            sec = 0;
            lt += 1;
        }
    }
    let mut entry = [0x20u8; 16];
    for (d, s) in entry[..8].iter_mut().zip(name.bytes()) {
        *d = s;
    }
    entry[8] = ext;
    entry[9..11].copy_from_slice(&start.to_le_bytes());
    entry[11..13].copy_from_slice(&length.to_le_bytes());
    entry[13] = sectors as u8;
    entry[14] = first_sector;
    entry[15] = first_track;
    let csec = (slot / 16) as u8;
    let mut cat = disk.logical_sector(0, csec).ok_or("catalogue unreadable")?;
    cat[(slot % 16) * 16..(slot % 16) * 16 + 16].copy_from_slice(&entry);
    disk.write_logical_sector(0, csec, &cat);
    info[0xE1] = sec;
    info[0xE2] = lt as u8;
    info[0xE4] += 1;
    info[0xE5..0xE7].copy_from_slice(&((free - sectors) as u16).to_le_bytes());
    disk.write_logical_sector(0, 8, &info);
    disk.set_modified();
    Ok(())
}

/// Build an 80-track double-sided TRD image holding the files of an SCL
/// archive.
pub(crate) fn scl_to_trd(data: &[u8]) -> Result<Vec<u8>, String> {
    if data.len() < 9 || !data.starts_with(b"SINCLAIR") {
        return Err("not an SCL archive".into());
    }
    let n = data[8] as usize;
    if n > 128 {
        return Err(format!("SCL archive with {n} files (at most 128)"));
    }
    let hdr_end = 9 + 14 * n;
    if data.len() < hdr_end {
        return Err("SCL archive truncated (headers)".into());
    }
    let total: usize = (0..n).map(|i| data[9 + 14 * i + 13] as usize).sum();
    if data.len() < hdr_end + total * 256 {
        return Err("SCL archive truncated (file data)".into());
    }
    if total > 2544 {
        return Err(format!(
            "SCL archive needs {total} sectors (an 80-track disk has 2544)"
        ));
    }
    let mut img = vec![0u8; 80 * 2 * 4096];
    write_info_sector(&mut img, 80, 2, "");
    let (mut sec, mut lt) = (0usize, 1usize);
    let mut deleted = 0u8;
    let mut src = hdr_end;
    for i in 0..n {
        let h = &data[9 + 14 * i..9 + 14 * i + 14];
        let e = &mut img[16 * i..16 * i + 16];
        e[..14].copy_from_slice(h);
        e[14] = sec as u8;
        e[15] = lt as u8;
        if h[0] == 0x01 {
            deleted += 1;
        }
        let len = h[13] as usize * 256;
        let dst = (lt * 16 + sec) * 256;
        img[dst..dst + len].copy_from_slice(&data[src..src + len]);
        src += len;
        let s = lt * 16 + sec + h[13] as usize;
        lt = s / 16;
        sec = s % 16;
    }
    let info = &mut img[0x800..0x900];
    info[0xE1] = sec as u8;
    info[0xE2] = lt as u8;
    info[0xE4] = n as u8;
    info[0xE5..0xE7].copy_from_slice(&((2544 - total) as u16).to_le_bytes());
    info[0xF4] = deleted;
    Ok(img)
}

/// Build an SCL archive (with its checksum) from files: `(14-byte header,
/// data)`. Used by tests and handy for exporting.
pub fn build_scl(files: &[([u8; 14], Vec<u8>)]) -> Vec<u8> {
    let mut out = b"SINCLAIR".to_vec();
    out.push(files.len() as u8);
    for (h, _) in files {
        out.extend_from_slice(h);
    }
    for (h, d) in files {
        let mut d = d.clone();
        d.resize(h[13] as usize * 256, 0);
        out.extend_from_slice(&d);
    }
    let sum: u32 = out.iter().map(|&b| b as u32).fold(0, u32::wrapping_add);
    out.extend_from_slice(&sum.to_le_bytes());
    out
}
