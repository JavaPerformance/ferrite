//! PZX v1: `PZXT` header, `PULS`, `DATA`, `PAUS`, `BRWS`, `STOP`; unknown
//! blocks are skipped by their size.

use crate::block::{Block, PzxData};
use crate::describe::{data_description, info, text};
use crate::reader::{Reader, Result};
use crate::{ArchiveInfo, BlockInfo, Tape, TapeError, TapeFormat};

pub(crate) fn parse(data: &[u8]) -> std::result::Result<Tape, TapeError> {
    let mut blocks = Vec::new();
    let mut infos: Vec<BlockInfo> = Vec::new();
    let mut archive = ArchiveInfo::default();
    let mut r = Reader::new(data, 0, "PZX");
    let mut first = true;
    while !r.at_end() {
        let start = r.file_pos();
        let tag: [u8; 4] = r.bytes(4)?.try_into().expect("4 bytes");
        let size = r.u32()? as usize;
        let body = r.bytes(size)?;
        if first && &tag != b"PZXT" {
            return Err(TapeError::new("PZX: file does not start with a PZXT block"));
        }
        first = false;
        let (block, i) = pzx_block(&tag, body, &mut archive).map_err(|e| {
            TapeError::new(format!(
                "{} (block {} at offset {start})",
                e.0,
                blocks.len()
            ))
        })?;
        blocks.push(block);
        infos.push(i);
    }
    Ok(Tape::new(
        TapeFormat::Pzx,
        blocks,
        infos,
        archive,
        Vec::new(),
    ))
}

/// Null-terminated strings of a PZXT/BRWS body.
fn strings(body: &[u8]) -> Vec<String> {
    let body = body.strip_suffix(&[0]).unwrap_or(body);
    if body.is_empty() {
        return Vec::new();
    }
    body.split(|&b| b == 0).map(text).collect()
}

fn pzx_block(tag: &[u8; 4], body: &[u8], archive: &mut ArchiveInfo) -> Result<(Block, BlockInfo)> {
    let mut b = Reader::new(body, 0, "PZX block");
    Ok(match tag {
        b"PZXT" => {
            let major = b.u8()?;
            let minor = b.u8()?;
            if major != 1 {
                return Err(TapeError::new(format!(
                    "PZX: unsupported version {major}.{minor}"
                )));
            }
            let s = strings(&body[2..]);
            let mut it = s.into_iter();
            let title = it.next();
            if let Some(t) = &title {
                archive.set(0x00, t.clone());
            }
            while let Some(key) = it.next() {
                let value = it.next().unwrap_or_default();
                let id = match key.as_str() {
                    "Publisher" => Some(0x01),
                    "Author" => Some(0x02),
                    "Year" => Some(0x03),
                    "Language" => Some(0x04),
                    "Type" => Some(0x05),
                    "Price" => Some(0x06),
                    "Protection" => Some(0x07),
                    "Origin" => Some(0x08),
                    "Comment" => Some(0xFF),
                    _ => None,
                };
                match id {
                    Some(id) => archive.set(id, value),
                    None => archive.other.push((key, value)),
                }
            }
            (
                Block::Info,
                info(
                    "Header",
                    title.unwrap_or_else(|| format!("PZX {major}.{minor}")),
                    false,
                ),
            )
        }
        b"PULS" => {
            let mut pulses = Vec::new();
            let mut n: u64 = 0;
            while !b.at_end() {
                let mut count = 1u32;
                let mut dur = b.u16()? as u32;
                if dur > 0x8000 {
                    count = dur & 0x7FFF;
                    dur = b.u16()? as u32;
                }
                if dur >= 0x8000 {
                    dur = (dur & 0x7FFF) << 16 | b.u16()? as u32;
                }
                n += count as u64;
                pulses.push((count, dur));
            }
            (
                Block::PzxPulses(pulses),
                info("Pulses", format!("{n} pulses"), false),
            )
        }
        b"DATA" => {
            let count = b.u32()?;
            let initial = count & 0x8000_0000 != 0;
            let bits = count & 0x7FFF_FFFF;
            let tail = b.u16()?;
            let p0 = b.u8()? as usize;
            let p1 = b.u8()? as usize;
            let mut s0 = Vec::with_capacity(p0);
            for _ in 0..p0 {
                s0.push(b.u16()?);
            }
            let mut s1 = Vec::with_capacity(p1);
            for _ in 0..p1 {
                s1.push(b.u16()?);
            }
            let data = b.bytes((bits as usize).div_ceil(8))?.to_vec();
            let d = if bits % 8 == 0 {
                data_description(&data)
            } else {
                format!("{bits} bits")
            };
            (
                Block::PzxData(Box::new(PzxData {
                    initial,
                    bits,
                    tail,
                    s0,
                    s1,
                    data,
                })),
                info("Data", d, bits > 0),
            )
        }
        b"PAUS" => {
            let v = b.u32()?;
            let dur = v & 0x7FFF_FFFF;
            let level = v & 0x8000_0000 != 0;
            let ms = dur as f64 / 3500.0;
            (
                Block::PzxPause { dur, level },
                info("Pause", format!("Pause {ms:.0} ms"), false),
            )
        }
        b"BRWS" => {
            let t = strings(body).join(" ");
            (Block::Info, info("Browse", t, false))
        }
        b"STOP" => {
            let flags = b.u16()?;
            if flags == 1 {
                (
                    Block::Stop48k,
                    info("Stop if 48K", "Stop the tape in 48K mode", false),
                )
            } else {
                (Block::Stop, info("Stop", "Stop the tape", false))
            }
        }
        _ => {
            let name: String = tag
                .iter()
                .map(|&c| if c.is_ascii_graphic() { c as char } else { '?' })
                .collect();
            (
                Block::Info,
                info(
                    "Unknown",
                    format!("Block {name}, {} bytes (ignored)", body.len()),
                    false,
                ),
            )
        }
    })
}
