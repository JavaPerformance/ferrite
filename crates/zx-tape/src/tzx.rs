//! TZX v1.20 parser. Every block of the specification is read; blocks that
//! produce no signal become [`Block::Info`] entries so that relative jumps,
//! loops and calls count blocks exactly as the file does.

use crate::block::{Block, DataBlock, GdbBlock, RleBlock, Symbol, T35, rom_timings};
use crate::csw::decode_pulses;
use crate::describe::{
    data_description, hardware_entry, info, rom_block_description, seconds, text,
};
use crate::reader::{Reader, Result};
use crate::{ArchiveInfo, BlockInfo, HardwareInfo, Tape, TapeError, TapeFormat};

pub(crate) const SIGNATURE: &[u8] = b"ZXTape!\x1a";

/// The signature without its end-of-text byte: some files in circulation
/// have $00 there (and "x1" as the version), and their blocks are sound.
pub(crate) fn looks_like(data: &[u8]) -> bool {
    data.starts_with(&SIGNATURE[..7])
}

struct Parsed {
    blocks: Vec<Block>,
    infos: Vec<BlockInfo>,
    archive: ArchiveInfo,
    hardware: Vec<HardwareInfo>,
}

impl Parsed {
    fn push(&mut self, block: Block, info: BlockInfo) {
        self.blocks.push(block);
        self.infos.push(info);
    }
}

pub(crate) fn parse(data: &[u8]) -> std::result::Result<Tape, TapeError> {
    if data.len() < 10 || !looks_like(data) {
        return Err(TapeError::new("TZX: missing header"));
    }
    // Every published TZX is version 1.x. A different major version (10.1
    // and "x1" are in circulation, from old writers) or a damaged signature
    // is read as 1.x when the blocks parse, with a note; a real version 2
    // would fail on an unknown block and is refused with the header named.
    let (major, minor) = (data[8], data[9]);
    let odd_header = data[7] != SIGNATURE[7] || major != 1;
    let header = || {
        let sig = if data[7] != SIGNATURE[7] { format!(", signature byte 7 is ${:02X}", data[7]) } else { String::new() };
        format!("the TZX header says version {major}.{minor}{sig}")
    };
    let mut p = Parsed {
        blocks: Vec::new(),
        infos: Vec::new(),
        archive: ArchiveInfo::default(),
        hardware: Vec::new(),
    };
    let mut r = Reader::new(&data[10..], 10, "TZX");
    while !r.at_end() {
        let start = r.file_pos();
        let id = r.u8()?;
        block(&mut r, id, &mut p).map_err(|e| {
            TapeError::new(format!(
                "{} (block {} at offset {start}, ID 0x{id:02X}){}",
                e.0,
                p.blocks.len(),
                if odd_header { format!("; {}", header()) } else { String::new() }
            ))
        })?;
    }
    let mut tape = Tape::new(
        TapeFormat::Tzx,
        p.blocks,
        p.infos,
        p.archive,
        p.hardware,
    );
    if odd_header {
        tape.notes.push(format!("{}: read as 1.x (its blocks parse)", header()));
    }
    Ok(tape)
}

fn used_bits(b: u8) -> u8 {
    if (1..=8).contains(&b) { b } else { 8 }
}

fn block(r: &mut Reader, id: u8, p: &mut Parsed) -> Result<()> {
    match id {
        0x10 => {
            let pause_ms = r.u16()?;
            let len = r.u16()? as usize;
            let data = r.bytes(len)?.to_vec();
            let info = info("Standard", rom_block_description(&data), true);
            p.push(Block::Data(DataBlock::standard(data, pause_ms)), info);
        }
        0x11 => {
            let pilot = r.u16()?;
            let sync1 = r.u16()?;
            let sync2 = r.u16()?;
            let zero = r.u16()?;
            let one = r.u16()?;
            let pilot_count = r.u16()?;
            let used = used_bits(r.u8()?);
            let pause_ms = r.u16()?;
            let len = r.u24()? as usize;
            let data = r.bytes(len)?.to_vec();
            let rom = used == 8
                && !data.is_empty()
                && rom_timings(pilot, pilot_count as u32, sync1, sync2, zero, one);
            let mut d = data_description(&data);
            if !rom {
                d.push_str(&format!(
                    " (pilot {pilot}x{pilot_count}, sync {sync1}/{sync2}, bits {zero}/{one})"
                ));
            }
            let block = DataBlock {
                pilot,
                pilot_count,
                sync1,
                sync2,
                zero,
                one,
                used_bits: used,
                pause_ms,
                has_leader: true,
                rom,
                data,
            };
            p.push(Block::Data(block), info("Turbo", d, true));
        }
        0x12 => {
            let pulse = r.u16()?;
            let count = r.u16()?;
            p.push(
                Block::Tone { pulse, count },
                info("Pure tone", format!("{count} x {pulse} T"), false),
            );
        }
        0x13 => {
            let n = r.u8()? as usize;
            let mut v = Vec::with_capacity(n);
            for _ in 0..n {
                v.push(r.u16()?);
            }
            p.push(
                Block::Pulses(v),
                info("Pulses", format!("{n} pulses"), false),
            );
        }
        0x14 => {
            let zero = r.u16()?;
            let one = r.u16()?;
            let used = used_bits(r.u8()?);
            let pause_ms = r.u16()?;
            let len = r.u24()? as usize;
            let data = r.bytes(len)?.to_vec();
            let d = format!("{} (bits {zero}/{one})", data_description(&data));
            let block = DataBlock {
                pilot: 0,
                pilot_count: 0,
                sync1: 0,
                sync2: 0,
                zero,
                one,
                used_bits: used,
                pause_ms,
                has_leader: false,
                rom: false,
                data,
            };
            p.push(Block::Data(block), info("Pure data", d, true));
        }
        0x15 => {
            let tps = r.u16()?;
            let pause_ms = r.u16()?;
            let used = used_bits(r.u8()?);
            let len = r.u24()? as usize;
            let data = r.bytes(len)?.to_vec();
            let samples = if len == 0 {
                0
            } else {
                (len as u64 - 1) * 8 + used as u64
            };
            let hz = if tps == 0 { 0 } else { T35 / tps as u32 };
            let d = format!(
                "{} samples, {} Hz, {}",
                samples,
                hz,
                seconds(samples * tps as u64, T35)
            );
            p.push(
                Block::Direct {
                    tps,
                    pause_ms,
                    samples,
                    data,
                },
                info("Direct recording", d, false),
            );
        }
        0x16 | 0x17 => {
            let len = r.u32()? as usize;
            r.skip(len)?;
            let what = if id == 0x16 {
                "C64 ROM data"
            } else {
                "C64 turbo data"
            };
            p.push(
                Block::Info,
                info("Deprecated", format!("{what} (ignored)"), false),
            );
        }
        0x18 => {
            let len = r.u32()? as usize;
            let body = r.bytes(len)?;
            let mut b = Reader::new(body, 0, "TZX CSW block");
            let pause_ms = b.u16()?;
            let rate = b.u24()?;
            let compression = b.u8()?;
            let _stored_pulses = b.u32()?;
            let rest = b.bytes(b.remaining())?;
            if rate == 0 {
                return Err(TapeError::new("CSW recording with sample rate 0"));
            }
            let pulses = decode_pulses(rest, compression, "TZX CSW block")?;
            let total: u64 = pulses.iter().map(|&x| x as u64).sum();
            let kind = if compression == 2 { "Z-RLE" } else { "RLE" };
            let d = format!(
                "{} pulses, {} Hz {kind}, {}",
                pulses.len(),
                rate,
                seconds(total, rate)
            );
            p.push(
                Block::Rle(RleBlock {
                    rate,
                    pause_ms,
                    initial: None,
                    pulses,
                }),
                info("CSW recording", d, false),
            );
        }
        0x19 => {
            let len = r.u32()? as usize;
            let body = r.bytes(len)?;
            let (g, d) = generalized(body)?;
            let has_data = g.totd > 0;
            p.push(
                Block::Gdb(Box::new(g)),
                info("Generalized data", d, has_data),
            );
        }
        0x20 => {
            let ms = r.u16()?;
            let i = if ms == 0 {
                info("Stop", "Stop the tape", false)
            } else {
                info("Pause", format!("Pause {ms} ms"), false)
            };
            p.push(Block::Pause(ms), i);
        }
        0x21 => {
            let n = r.u8()? as usize;
            let name = text(r.bytes(n)?);
            p.push(Block::Info, info("Group", name, false));
        }
        0x22 => p.push(Block::Info, info("Group end", "", false)),
        0x23 => {
            let off = r.i16()?;
            let target = p.blocks.len() as i64 + off as i64;
            p.push(
                Block::Jump(off),
                info("Jump", format!("Jump to block {target} ({off:+})"), false),
            );
        }
        0x24 => {
            let n = r.u16()?;
            p.push(
                Block::LoopStart(n),
                info("Loop", format!("Repeat {n} times"), false),
            );
        }
        0x25 => p.push(Block::LoopEnd, info("Loop end", "", false)),
        0x26 => {
            let n = r.u16()? as usize;
            let mut offs = Vec::with_capacity(n);
            for _ in 0..n {
                offs.push(r.i16()?);
            }
            let here = p.blocks.len() as i64;
            let list: Vec<String> = offs
                .iter()
                .map(|&o| (here + o as i64).to_string())
                .collect();
            p.push(
                Block::Call(offs),
                info("Call", format!("Call blocks {}", list.join(", ")), false),
            );
        }
        0x27 => p.push(Block::Return, info("Return", "", false)),
        0x28 => {
            let len = r.u16()? as usize;
            let body = r.bytes(len)?;
            let here = p.blocks.len() as i64;
            // The block's own length is authoritative: a malformed body
            // only spoils the description.
            let items = (|| -> Result<Vec<String>> {
                let mut b = Reader::new(body, 0, "TZX select block");
                let n = b.u8()? as usize;
                let mut items = Vec::with_capacity(n);
                for _ in 0..n {
                    let off = b.i16()?;
                    let l = b.u8()? as usize;
                    let t = text(b.bytes(l)?);
                    items.push(format!("{t} (block {})", here + off as i64));
                }
                Ok(items)
            })();
            let d = items.map_or_else(|_| "(malformed)".to_string(), |i| i.join(" | "));
            p.push(Block::Info, info("Select", d, false));
        }
        0x2A => {
            let len = r.u32()? as usize;
            r.skip(len)?;
            p.push(
                Block::Stop48k,
                info("Stop if 48K", "Stop the tape in 48K mode", false),
            );
        }
        0x2B => {
            let len = r.u32()? as usize;
            let body = r.bytes(len)?;
            let level = body.first().is_some_and(|&b| b != 0);
            let d = if level { "Level high" } else { "Level low" };
            p.push(Block::SetLevel(level), info("Set level", d, false));
        }
        0x30 => {
            let n = r.u8()? as usize;
            let t = text(r.bytes(n)?);
            p.push(Block::Info, info("Text", t, false));
        }
        0x31 => {
            let secs = r.u8()?;
            let n = r.u8()? as usize;
            let t = text(r.bytes(n)?);
            let d = if secs > 0 {
                format!("{t} ({secs} s)")
            } else {
                t
            };
            p.push(Block::Info, info("Message", d, false));
        }
        0x32 => {
            let len = r.u16()? as usize;
            let body = r.bytes(len)?;
            let mut b = Reader::new(body, 0, "TZX archive info");
            let n = b.u8().unwrap_or(0) as usize;
            let mut local = ArchiveInfo::default();
            let mut entries = 0;
            for _ in 0..n {
                // Keep what is readable of a malformed block.
                let Ok(tid) = b.u8() else { break };
                let Ok(l) = b.u8() else { break };
                let Ok(raw) = b.bytes(l as usize) else { break };
                let t = text(raw);
                local.set(tid, t.clone());
                p.archive.set(tid, t);
                entries += 1;
            }
            p.push(
                Block::Info,
                info("Archive info", archive_summary(&local, entries), false),
            );
        }
        0x33 => {
            let n = r.u8()? as usize;
            let mut items = Vec::with_capacity(n);
            for _ in 0..n {
                let e = r.bytes(3)?;
                p.hardware.push(HardwareInfo {
                    hw_type: e[0],
                    hw_id: e[1],
                    info: e[2],
                });
                items.push(hardware_entry(e[0], e[1], e[2]));
            }
            p.push(Block::Info, info("Hardware", items.join("; "), false));
        }
        0x34 => {
            r.skip(8)?;
            p.push(
                Block::Info,
                info("Deprecated", "Emulation info (ignored)", false),
            );
        }
        0x35 => {
            let ident = text(r.bytes(16)?);
            let len = r.u32()? as usize;
            r.skip(len)?;
            let d = format!("{} ({len} bytes)", ident.trim_end());
            p.push(Block::Info, info("Custom info", d, false));
        }
        0x40 => {
            let kind = r.u8()?;
            let len = r.u24()? as usize;
            r.skip(len)?;
            let k = match kind {
                0 => ".Z80",
                1 => ".SNA",
                _ => "unknown",
            };
            p.push(
                Block::Info,
                info(
                    "Deprecated",
                    format!("Snapshot {k}, {len} bytes (ignored)"),
                    false,
                ),
            );
        }
        0x5A => {
            r.skip(9)?;
            p.push(Block::Info, info("Glue", "", false));
        }
        _ => {
            // Unknown (post-1.10 style) block: a 4-byte length follows the ID.
            let len = r.u32()? as usize;
            r.skip(len)?;
            p.push(
                Block::Info,
                info(
                    "Unknown",
                    format!("Block ID 0x{id:02X}, {len} bytes (ignored)"),
                    false,
                ),
            );
        }
    }
    Ok(())
}

fn archive_summary(a: &ArchiveInfo, n: usize) -> String {
    let mut s = String::new();
    if let Some(t) = &a.title {
        s.push_str(t);
    }
    if let Some(pb) = &a.publisher {
        if !s.is_empty() {
            s.push_str(" - ");
        }
        s.push_str(pb);
    }
    if let Some(y) = &a.year {
        if s.is_empty() {
            s.push_str(y);
        } else {
            s.push_str(&format!(" ({y})"));
        }
    }
    if s.is_empty() {
        s = match a.fields().first() {
            Some((k, v)) => format!("{k}: {v}"),
            None => format!("{n} entries"),
        };
    }
    s.replace('\n', " ")
}

fn symbols(b: &mut Reader, count: usize, max_pulses: usize) -> Result<Vec<Symbol>> {
    let mut v = Vec::with_capacity(count);
    for _ in 0..count {
        let flags = b.u8()?;
        let mut pulses = Vec::with_capacity(max_pulses);
        let mut ended = false;
        for k in 0..max_pulses {
            let len = b.u16()?;
            if k > 0 && len == 0 {
                ended = true;
            }
            if !ended {
                pulses.push(len);
            }
        }
        v.push(Symbol {
            flags: flags & 3,
            pulses,
        });
    }
    Ok(v)
}

/// Block 0x19 body (after its length field).
fn generalized(body: &[u8]) -> Result<(GdbBlock, String)> {
    let mut b = Reader::new(body, 0, "TZX generalized data block");
    let pause_ms = b.u16()?;
    let totp = b.u32()? as usize;
    let npp = b.u8()? as usize;
    let asp = match b.u8()? {
        0 => 256,
        n => n as usize,
    };
    let totd = b.u32()?;
    let npd = b.u8()? as usize;
    let asd = match b.u8()? {
        0 => 256,
        n => n as usize,
    };
    let (pilot_syms, prle) = if totp > 0 {
        let syms = symbols(&mut b, asp, npp)?;
        if b.remaining() / 3 < totp {
            return Err(TapeError::new("generalized data: pilot stream truncated"));
        }
        let mut prle = Vec::with_capacity(totp);
        for _ in 0..totp {
            let s = b.u8()?;
            let reps = b.u16()?;
            if s as usize >= syms.len() {
                return Err(TapeError::new(format!(
                    "generalized data: pilot symbol {s} not defined"
                )));
            }
            prle.push((s, reps));
        }
        (syms, prle)
    } else {
        (Vec::new(), Vec::new())
    };
    let mut nb = 0u8;
    while (1usize << nb) < asd {
        nb += 1;
    }
    let (data_syms, data) = if totd > 0 {
        let syms = symbols(&mut b, asd, npd)?;
        let bytes = (nb as u64 * totd as u64).div_ceil(8) as usize;
        (syms, b.bytes(bytes)?.to_vec())
    } else {
        (Vec::new(), Vec::new())
    };
    let pilot_count: u64 = prle.iter().map(|&(_, r)| r as u64).sum();
    let mut d = if totd == 0 {
        format!("{pilot_count} pilot/sync symbols")
    } else if nb == 1 && totd % 8 == 0 {
        data_description(&data)
    } else {
        format!("{totd} symbols of {nb} bits")
    };
    if pause_ms > 0 {
        d.push_str(&format!(", pause {pause_ms} ms"));
    }
    Ok((
        GdbBlock {
            pause_ms,
            pilot_syms,
            prle,
            data_syms,
            totd,
            nb,
            data,
        },
        d,
    ))
}
