//! Snapshot formats: .sna (48K/128K), .z80 (v1, v2, v3) and .szx (zx-state).
//!
//! Every format is converted to and from [`Snapshot`], a neutral description
//! of the machine; `Machine` applies or captures it.

use crate::Model;
use z80::Z80;

/// Everything a snapshot can describe.
#[derive(Clone, Debug)]
pub(crate) struct Snapshot {
    pub model: Model,
    pub cpu: Z80,
    pub border: u8,
    pub p7ffd: u8,
    pub p1ffd: u8,
    pub port_fe: u8,
    /// (bank number, 16 KB) for every RAM bank of the model.
    pub banks: Vec<(u8, Vec<u8>)>,
    pub ay_selected: u8,
    pub ay_regs: Option<[u8; 16]>,
    /// T-states since the start of the frame.
    pub tstates: u32,
    pub issue2: bool,
    /// ULAplus: enabled, register, palette.
    pub ulaplus: Option<(bool, u8, [u8; 64])>,
}

impl Snapshot {
    fn new(model: Model) -> Snapshot {
        Snapshot {
            model,
            cpu: Z80::new(),
            border: 7,
            p7ffd: 0,
            p1ffd: 0,
            port_fe: 0,
            banks: Vec::new(),
            ay_selected: 0,
            ay_regs: None,
            tstates: 0,
            issue2: false,
            ulaplus: None,
        }
    }

    fn bank(&self, n: u8) -> Option<&[u8]> {
        self.banks.iter().find(|(b, _)| *b == n).map(|(_, d)| d.as_slice())
    }

    fn set_bank(&mut self, n: u8, data: Vec<u8>) {
        if let Some(slot) = self.banks.iter_mut().find(|(b, _)| *b == n) {
            slot.1 = data;
        } else {
            self.banks.push((n, data));
        }
    }

    /// Read a byte of the 64K address space as paged in the snapshot.
    fn peek(&self, addr: u16) -> Option<u8> {
        let bank = match addr >> 14 {
            0 => return None,
            1 => 5,
            2 => 2,
            _ => match self.model {
                Model::Spectrum16k => return Some(0xFF),
                Model::Spectrum48k | Model::TimexTc2048 => 0,
                _ => self.p7ffd & 7,
            },
        };
        self.bank(bank).map(|b| b[(addr & 0x3FFF) as usize])
    }

    fn poke(&mut self, addr: u16, v: u8) {
        let bank = match addr >> 14 {
            0 => return,
            1 => 5,
            2 => 2,
            _ => match self.model {
                Model::Spectrum16k => return,
                Model::Spectrum48k | Model::TimexTc2048 => 0,
                _ => self.p7ffd & 7,
            },
        };
        if let Some((_, d)) = self.banks.iter_mut().find(|(b, _)| *b == bank) {
            d[(addr & 0x3FFF) as usize] = v;
        }
    }
}

/// Banks a model has, in the order 48K-style snapshots list them.
pub(crate) fn model_banks(model: Model) -> &'static [u8] {
    match model {
        Model::Spectrum16k => &[5],
        Model::Spectrum48k | Model::TimexTc2048 => &[5, 2, 0],
        _ => &[0, 1, 2, 3, 4, 5, 6, 7],
    }
}

/// .sna and .z80 have no "halted" flag: store a halted CPU with PC on the
/// HALT opcode, so it halts again when loaded.
fn unhalt(s: &Snapshot) -> Snapshot {
    let mut s = s.clone();
    if s.cpu.halted {
        s.cpu.halted = false;
        s.cpu.pc = s.cpu.pc.wrapping_sub(1);
    }
    s
}

fn w16(d: &[u8], o: usize) -> u16 {
    d[o] as u16 | (d[o + 1] as u16) << 8
}

fn err<T>(s: &str) -> Result<T, String> {
    Err(s.to_string())
}

// ===================================================================== .sna

pub(crate) fn load_sna(d: &[u8]) -> Result<Snapshot, String> {
    let model = match d.len() {
        49_179 => Model::Spectrum48k,
        131_103 | 147_487 => Model::Spectrum128k,
        _ => return err("not a .sna file (unexpected size)"),
    };
    let mut s = Snapshot::new(model);
    let c = &mut s.cpu;
    c.i = d[0];
    c.hl_alt = w16(d, 1);
    c.de_alt = w16(d, 3);
    c.bc_alt = w16(d, 5);
    c.af_alt = w16(d, 7);
    c.hl = w16(d, 9);
    c.de = w16(d, 11);
    c.bc = w16(d, 13);
    c.iy = w16(d, 15);
    c.ix = w16(d, 17);
    c.iff2 = d[19] & 0x04 != 0;
    c.iff1 = c.iff2;
    c.r = d[20];
    c.af = w16(d, 21);
    c.sp = w16(d, 23);
    c.im = d[25] & 3;
    s.border = d[26] & 7;
    s.port_fe = s.border;
    let page = |o: usize| d[o..o + 0x4000].to_vec();
    if model == Model::Spectrum48k {
        s.set_bank(5, page(27));
        s.set_bank(2, page(27 + 0x4000));
        s.set_bank(0, page(27 + 0x8000));
        // PC is on the stack (the snapshot was taken as if by an interrupt).
        let sp = s.cpu.sp;
        let lo = s.peek(sp).unwrap_or(0);
        let hi = s.peek(sp.wrapping_add(1)).unwrap_or(0);
        s.cpu.pc = lo as u16 | (hi as u16) << 8;
        s.cpu.sp = sp.wrapping_add(2);
    } else {
        let tail = 27 + 3 * 0x4000;
        s.cpu.pc = w16(d, tail);
        s.p7ffd = d[tail + 2];
        let paged = s.p7ffd & 7;
        s.set_bank(5, page(27));
        s.set_bank(2, page(27 + 0x4000));
        s.set_bank(paged, page(27 + 0x8000));
        let mut o = tail + 4;
        for b in [0u8, 1, 3, 4, 6, 7] {
            if b == paged {
                continue;
            }
            if o + 0x4000 > d.len() {
                return err("truncated 128K .sna");
            }
            s.set_bank(b, page(o));
            o += 0x4000;
        }
        // A 147487-byte file stores the remaining 6 banks when bank 2 or 5
        // is paged at 0xC000; that case is covered above.
    }
    Ok(s)
}

pub(crate) fn save_sna(s: &Snapshot) -> Result<Vec<u8>, String> {
    let is48 = s.model.is_48k_class();
    if !is48 && !matches!(s.model, Model::Spectrum128k | Model::SpectrumPlus2 | Model::Pentagon128) {
        return err(".sna cannot store a +2A/+3 (use .szx or .z80)");
    }
    let mut s = unhalt(s);
    let mut d = Vec::with_capacity(131_103);
    if is48 {
        // Push PC onto the stack in the copy.
        let sp = s.cpu.sp.wrapping_sub(2);
        s.poke(sp, s.cpu.pc as u8);
        s.poke(sp.wrapping_add(1), (s.cpu.pc >> 8) as u8);
        s.cpu.sp = sp;
    }
    let c = &s.cpu;
    d.push(c.i);
    for v in [c.hl_alt, c.de_alt, c.bc_alt, c.af_alt, c.hl, c.de, c.bc, c.iy, c.ix] {
        d.extend_from_slice(&v.to_le_bytes());
    }
    d.push(if c.iff2 { 0x04 } else { 0 });
    d.push(c.r);
    d.extend_from_slice(&c.af.to_le_bytes());
    d.extend_from_slice(&c.sp.to_le_bytes());
    d.push(c.im);
    d.push(s.border & 7);
    let blank = vec![0xFFu8; 0x4000];
    let bank = |n: u8| s.bank(n).unwrap_or(&blank).to_vec();
    d.extend(bank(5));
    if is48 {
        if s.model == Model::Spectrum16k {
            d.extend(vec![0xFF; 0x8000]);
        } else {
            d.extend(bank(2));
            d.extend(bank(0));
        }
    } else {
        let paged = s.p7ffd & 7;
        d.extend(bank(2));
        d.extend(bank(paged));
        d.extend_from_slice(&s.cpu.pc.to_le_bytes());
        d.push(s.p7ffd);
        d.push(0);
        for b in [0u8, 1, 3, 4, 6, 7] {
            if b != paged {
                d.extend(bank(b));
            }
        }
    }
    Ok(d)
}

// ===================================================================== .z80

fn z80_unpack(input: &[u8], out_len: usize, v1: bool) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(out_len);
    let mut i = 0;
    while i < input.len() && out.len() < out_len {
        if v1 && input[i..].starts_with(&[0x00, 0xED, 0xED, 0x00]) {
            break;
        }
        if i + 3 < input.len() && input[i] == 0xED && input[i + 1] == 0xED {
            let n = input[i + 2] as usize;
            let b = input[i + 3];
            for _ in 0..n {
                out.push(b);
            }
            i += 4;
        } else {
            out.push(input[i]);
            i += 1;
        }
    }
    if out.len() < out_len {
        return err("truncated .z80 memory block");
    }
    out.truncate(out_len);
    Ok(out)
}

fn z80_pack(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    let mut i = 0;
    // A byte right after a literal ED is never the start of a run.
    let mut after_single_ed = false;
    while i < data.len() {
        let b = data[i];
        let mut run = 1;
        while i + run < data.len() && data[i + run] == b && run < 255 {
            run += 1;
        }
        if !after_single_ed && (run >= 5 || (b == 0xED && run >= 2)) {
            out.extend_from_slice(&[0xED, 0xED, run as u8, b]);
            i += run;
            after_single_ed = false;
        } else {
            out.push(b);
            i += 1;
            after_single_ed = b == 0xED;
        }
    }
    out
}

pub(crate) fn load_z80(d: &[u8]) -> Result<Snapshot, String> {
    if d.len() < 30 {
        return err("file too short for .z80");
    }
    let flags1 = if d[12] == 0xFF { 1 } else { d[12] };
    let mut pc = w16(d, 6);
    let mut model = Model::Spectrum48k;
    let mut ext_len = 0usize;
    let mut p7ffd = 0;
    let mut p1ffd = 0;
    let mut ay = None;
    let mut ay_sel = 0;
    let mut tstates = 0u32;
    if pc == 0 {
        if d.len() < 32 {
            return err("truncated .z80 header");
        }
        ext_len = w16(d, 30) as usize;
        if d.len() < 32 + ext_len || ext_len < 23 {
            return err("truncated .z80 extended header");
        }
        pc = w16(d, 32);
        let hw = d[34];
        let modify = d[37] & 0x80 != 0;
        // Only 3-6 differ between version 2 (23-byte header) and version 3;
        // 7 and up mean the same in both (Pentagon 9 is common in v2 files).
        model = match (hw, ext_len == 23) {
            (0..=2, _) | (3, false) => Model::Spectrum48k,
            (3 | 4, true) | (4..=6, false) => Model::Spectrum128k,
            (7 | 8, _) => Model::SpectrumPlus3,
            (9, _) => Model::Pentagon128,
            (12, _) => Model::SpectrumPlus2,
            (13, _) => Model::SpectrumPlus2A,
            (14, _) => Model::TimexTc2048,
            _ => return Err(format!("unsupported .z80 hardware type {hw}")),
        };
        if modify {
            model = match model {
                Model::Spectrum48k => Model::Spectrum16k,
                Model::Spectrum128k => Model::SpectrumPlus2,
                Model::SpectrumPlus3 => Model::SpectrumPlus2A,
                m => m,
            };
        }
        if model.has_ay() || d[37] & 0x04 != 0 {
            ay_sel = d[38];
            let mut regs = [0u8; 16];
            regs.copy_from_slice(&d[39..55]);
            ay = Some(regs);
        }
        if !model.is_48k_class() {
            p7ffd = d[35];
        }
        if ext_len >= 54 {
            let frame = model.frame_tstates();
            let quarter = frame / 4;
            let low = w16(d, 55) as u32;
            let hi = d[57] as u32;
            let q = (hi + 2) % 4;
            tstates = (q * quarter + quarter.saturating_sub(1 + low.min(quarter - 1))) % frame;
        }
        if ext_len >= 55 && matches!(model, Model::SpectrumPlus2A | Model::SpectrumPlus3) {
            p1ffd = d[86];
        }
    }
    let mut s = Snapshot::new(model);
    let c = &mut s.cpu;
    c.set_a(d[0]);
    c.set_f(d[1]);
    c.bc = w16(d, 2);
    c.hl = w16(d, 4);
    c.pc = pc;
    c.sp = w16(d, 8);
    c.i = d[10];
    c.r = (d[11] & 0x7F) | ((flags1 & 1) << 7);
    s.border = (flags1 >> 1) & 7;
    s.port_fe = s.border;
    let c = &mut s.cpu;
    c.de = w16(d, 13);
    c.bc_alt = w16(d, 15);
    c.de_alt = w16(d, 17);
    c.hl_alt = w16(d, 19);
    c.af_alt = (d[21] as u16) << 8 | d[22] as u16;
    c.iy = w16(d, 23);
    c.ix = w16(d, 25);
    c.iff1 = d[27] != 0;
    c.iff2 = d[28] != 0;
    c.im = d[29] & 3;
    s.issue2 = d[29] & 0x04 != 0;
    s.p7ffd = p7ffd;
    s.p1ffd = p1ffd;
    s.ay_regs = ay;
    s.ay_selected = ay_sel;
    s.tstates = tstates;

    if ext_len == 0 {
        // Version 1: 48K, one block.
        let body = &d[30..];
        let mem = if flags1 & 0x20 != 0 { z80_unpack(body, 0xC000, true)? } else {
            if body.len() < 0xC000 {
                return err("truncated .z80 memory");
            }
            body[..0xC000].to_vec()
        };
        s.set_bank(5, mem[0..0x4000].to_vec());
        s.set_bank(2, mem[0x4000..0x8000].to_vec());
        s.set_bank(0, mem[0x8000..0xC000].to_vec());
        return Ok(s);
    }

    let is48 = model.is_48k_class();
    let mut o = 32 + ext_len;
    while o + 3 <= d.len() {
        let len = w16(d, o) as usize;
        let page = d[o + 2];
        if len == 0 && page == 0 {
            // The end of the pages: what follows is an .slt file's levels
            // (`load_slt_levels`).
            break;
        }
        o += 3;
        let (data, used) = if len == 0xFFFF {
            if o + 0x4000 > d.len() {
                return err("truncated .z80 page");
            }
            (d[o..o + 0x4000].to_vec(), 0x4000)
        } else {
            if o + len > d.len() {
                return err("truncated .z80 page");
            }
            (z80_unpack(&d[o..o + len], 0x4000, false)?, len)
        };
        o += used;
        let bank = if is48 {
            match page {
                4 => Some(2),
                5 => Some(0),
                8 => Some(5),
                _ => None,
            }
        } else if (3..=10).contains(&page) {
            Some(page - 3)
        } else {
            None
        };
        if let Some(b) = bank {
            s.set_bank(b, data);
        }
    }
    for &b in model_banks(model) {
        if s.bank(b).is_none() {
            s.set_bank(b, vec![0; 0x4000]);
        }
    }
    Ok(s)
}

/// The levels of an .slt file: a version 2 or 3 .z80 snapshot of a
/// multi-load game, followed by three zero bytes (an empty page header),
/// "SLT", a table of 8-byte entries (type, level, length in the file; type
/// 0 ends it) and the entries' data in table order, each compressed as a
/// .z80 page is. Type 1 is a level, which the game asks for with the
/// instruction ED FB (A = the level, HL = where it goes; see
/// `Machine::slt_trap`). Other types (3, a loading screen) are not used.
///
/// `None` for a .z80 without levels.
pub(crate) fn load_slt_levels(d: &[u8]) -> Result<Option<Vec<(u16, Vec<u8>)>>, String> {
    if d.len() < 32 || w16(d, 6) != 0 {
        return Ok(None);
    }
    let mut o = 32 + w16(d, 30) as usize;
    loop {
        if o + 3 > d.len() {
            return Ok(None);
        }
        let len = w16(d, o) as usize;
        if len == 0 && d[o + 2] == 0 {
            break;
        }
        o += 3 + if len == 0xFFFF { 0x4000 } else { len };
    }
    if d.get(o..o + 6) != Some(b"\0\0\0SLT".as_slice()) {
        return Ok(None);
    }
    o += 6;
    let mut table = Vec::new();
    loop {
        let e = d.get(o..o + 8).ok_or("truncated .slt table")?;
        o += 8;
        let kind = u16::from_le_bytes([e[0], e[1]]);
        if kind == 0 {
            break;
        }
        let level = u16::from_le_bytes([e[2], e[3]]);
        let len = u32::from_le_bytes([e[4], e[5], e[6], e[7]]) as usize;
        table.push((kind, level, len));
    }
    let mut levels = Vec::new();
    for (kind, level, len) in table {
        let data = d.get(o..o + len).ok_or("truncated .slt level data")?;
        o += len;
        if kind == 1 {
            levels.push((level, z80_unpack_all(data)));
        }
    }
    Ok(Some(levels))
}

/// `z80_unpack` for data of unknown length: all of `input`.
fn z80_unpack_all(input: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(input.len() * 2);
    let mut i = 0;
    while i < input.len() {
        if i + 3 < input.len() && input[i] == 0xED && input[i + 1] == 0xED {
            out.extend(std::iter::repeat_n(input[i + 3], input[i + 2] as usize));
            i += 4;
        } else {
            out.push(input[i]);
            i += 1;
        }
    }
    out
}

pub(crate) fn save_z80(s: &Snapshot) -> Result<Vec<u8>, String> {
    let s = &unhalt(s);
    let mut d = Vec::with_capacity(70_000);
    let c = &s.cpu;
    d.push(c.a());
    d.push(c.f());
    d.extend_from_slice(&c.bc.to_le_bytes());
    d.extend_from_slice(&c.hl.to_le_bytes());
    d.extend_from_slice(&[0, 0]); // PC = 0: version 2+
    d.extend_from_slice(&c.sp.to_le_bytes());
    d.push(c.i);
    d.push(c.r & 0x7F);
    d.push((c.r >> 7) | ((s.border & 7) << 1));
    d.extend_from_slice(&c.de.to_le_bytes());
    d.extend_from_slice(&c.bc_alt.to_le_bytes());
    d.extend_from_slice(&c.de_alt.to_le_bytes());
    d.extend_from_slice(&c.hl_alt.to_le_bytes());
    d.push((c.af_alt >> 8) as u8);
    d.push(c.af_alt as u8);
    d.extend_from_slice(&c.iy.to_le_bytes());
    d.extend_from_slice(&c.ix.to_le_bytes());
    d.push(c.iff1 as u8);
    d.push(c.iff2 as u8);
    d.push((c.im & 3) | if s.issue2 { 0x04 } else { 0 });
    let plus3 = matches!(s.model, Model::SpectrumPlus2A | Model::SpectrumPlus3);
    let ext_len: u16 = if plus3 { 55 } else { 54 };
    d.extend_from_slice(&ext_len.to_le_bytes());
    d.extend_from_slice(&c.pc.to_le_bytes());
    let (hw, modify) = match s.model {
        Model::Spectrum16k => (0, true),
        Model::Spectrum48k => (0, false),
        Model::TimexTc2048 => (14, false),
        Model::Spectrum128k => (4, false),
        Model::SpectrumPlus2 => (12, false),
        Model::SpectrumPlus2A => (13, false),
        Model::SpectrumPlus3 => (7, false),
        Model::Pentagon128 => (9, false),
    };
    d.push(hw);
    d.push(s.p7ffd);
    d.push(0);
    d.push(0x03 | if modify { 0x80 } else { 0 } | if s.ay_regs.is_some() && !s.model.has_ay() { 0x04 } else { 0 });
    d.push(s.ay_selected);
    d.extend_from_slice(&s.ay_regs.unwrap_or([0; 16]));
    let frame = s.model.frame_tstates();
    let quarter = frame / 4;
    let t = s.tstates % frame;
    let low = (quarter - (t % quarter) - 1) as u16;
    d.extend_from_slice(&low.to_le_bytes());
    d.push(((2 + t / quarter) % 4) as u8);
    d.extend_from_slice(&[0u8; 28]); // bytes 58-85
    if plus3 {
        d.push(s.p1ffd);
    }
    debug_assert_eq!(d.len(), 32 + ext_len as usize);
    let pages: Vec<(u8, u8)> = match s.model {
        Model::Spectrum16k => vec![(8, 5)],
        Model::Spectrum48k | Model::TimexTc2048 => vec![(8, 5), (4, 2), (5, 0)],
        _ => (0..8).map(|b| (b + 3, b)).collect(),
    };
    for (page, bank) in pages {
        let data = s.bank(bank).ok_or("missing RAM bank")?;
        let packed = z80_pack(data);
        if packed.len() >= 0x4000 {
            d.extend_from_slice(&0xFFFFu16.to_le_bytes());
            d.push(page);
            d.extend_from_slice(data);
        } else {
            d.extend_from_slice(&(packed.len() as u16).to_le_bytes());
            d.push(page);
            d.extend_from_slice(&packed);
        }
    }
    Ok(d)
}

// ===================================================================== .szx

const SZX_MACHINES: [(u8, Model); 8] = [
    (0, Model::Spectrum16k),
    (1, Model::Spectrum48k),
    (2, Model::Spectrum128k),
    (3, Model::SpectrumPlus2),
    (4, Model::SpectrumPlus2A),
    (5, Model::SpectrumPlus3),
    (7, Model::Pentagon128),
    (8, Model::TimexTc2048),
];

pub(crate) fn load_szx(d: &[u8]) -> Result<Snapshot, String> {
    if d.len() < 8 || &d[0..4] != b"ZXST" {
        return err("not a .szx file");
    }
    let id = d[6];
    let model = SZX_MACHINES
        .iter()
        .find(|(i, _)| *i == id)
        .map(|(_, m)| *m)
        .ok_or_else(|| format!("unsupported .szx machine type {id}"))?;
    let mut s = Snapshot::new(model);
    let mut o = 8;
    while o + 8 <= d.len() {
        let tag = &d[o..o + 4];
        let size = u32::from_le_bytes(d[o + 4..o + 8].try_into().unwrap()) as usize;
        o += 8;
        if o + size > d.len() {
            return err("truncated .szx block");
        }
        let b = &d[o..o + size];
        o += size;
        match tag {
            b"Z80R" if size >= 37 => {
                let c = &mut s.cpu;
                c.af = w16(b, 0);
                c.bc = w16(b, 2);
                c.de = w16(b, 4);
                c.hl = w16(b, 6);
                c.af_alt = w16(b, 8);
                c.bc_alt = w16(b, 10);
                c.de_alt = w16(b, 12);
                c.hl_alt = w16(b, 14);
                c.ix = w16(b, 16);
                c.iy = w16(b, 18);
                c.sp = w16(b, 20);
                c.pc = w16(b, 22);
                c.i = b[24];
                c.r = b[25];
                c.iff1 = b[26] != 0;
                c.iff2 = b[27] != 0;
                c.im = b[28] & 3;
                s.tstates = u32::from_le_bytes(b[29..33].try_into().unwrap());
                let flags = b[34];
                c.ei_pending = flags & 1 != 0;
                c.halted = flags & 2 != 0;
                c.wz = w16(b, 35);
                // Fuse/Spectaculator store a halted CPU with PC on the HALT
                // opcode; this core keeps PC past it (as the real chip does).
                if c.halted {
                    c.pc = c.pc.wrapping_add(1);
                }
            }
            b"SPCR" if size >= 4 => {
                s.border = b[0] & 7;
                s.p7ffd = b[1];
                s.p1ffd = b[2];
                s.port_fe = b[3];
            }
            b"RAMP" if size >= 3 => {
                let flags = w16(b, 0);
                let page = b[2];
                let data = if flags & 1 != 0 {
                    // A page is 16 KB: stop inflating there (a crafted page
                    // could otherwise expand to gigabytes before the check).
                    miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(&b[3..], 0x4000)
                        .map_err(|_| "corrupt compressed .szx page".to_string())?
                } else {
                    b[3..].to_vec()
                };
                if data.len() != 0x4000 {
                    return err("bad .szx page size");
                }
                if page < 8 {
                    s.set_bank(page, data);
                }
            }
            b"AY\0\0" if size >= 18 => {
                s.ay_selected = b[1];
                let mut regs = [0u8; 16];
                regs.copy_from_slice(&b[2..18]);
                s.ay_regs = Some(regs);
            }
            b"KEYB" if size >= 4 => {
                s.issue2 = u32::from_le_bytes(b[0..4].try_into().unwrap()) & 1 != 0;
            }
            b"PLTT" if size >= 66 => {
                let mut pal = [0u8; 64];
                pal.copy_from_slice(&b[2..66]);
                s.ulaplus = Some((b[0] & 1 != 0, b[1], pal));
            }
            _ => {}
        }
    }
    for &b in model_banks(model) {
        if s.bank(b).is_none() {
            s.set_bank(b, vec![0; 0x4000]);
        }
    }
    Ok(s)
}

fn szx_block(out: &mut Vec<u8>, tag: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(tag);
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(data);
}

pub(crate) fn save_szx(s: &Snapshot) -> Result<Vec<u8>, String> {
    let id = SZX_MACHINES.iter().find(|(_, m)| *m == s.model).map(|(i, _)| *i).unwrap();
    let mut d = Vec::with_capacity(70_000);
    d.extend_from_slice(b"ZXST");
    d.extend_from_slice(&[1, 4, id, 0]);

    let mut crtr = vec![0u8; 32];
    let name = b"Ferrite";
    crtr[..name.len()].copy_from_slice(name);
    crtr.extend_from_slice(&0u16.to_le_bytes());
    crtr.extend_from_slice(&1u16.to_le_bytes());
    szx_block(&mut d, b"CRTR", &crtr);

    let c = &s.cpu;
    let mut z = Vec::with_capacity(37);
    let pc = if c.halted { c.pc.wrapping_sub(1) } else { c.pc };
    for v in [c.af, c.bc, c.de, c.hl, c.af_alt, c.bc_alt, c.de_alt, c.hl_alt, c.ix, c.iy, c.sp, pc] {
        z.extend_from_slice(&v.to_le_bytes());
    }
    z.extend_from_slice(&[c.i, c.r, c.iff1 as u8, c.iff2 as u8, c.im]);
    z.extend_from_slice(&s.tstates.to_le_bytes());
    z.push(0);
    z.push((c.ei_pending as u8) | ((c.halted as u8) << 1));
    z.extend_from_slice(&c.wz.to_le_bytes());
    szx_block(&mut d, b"Z80R", &z);

    szx_block(&mut d, b"SPCR", &[s.border, s.p7ffd, s.p1ffd, s.port_fe, 0, 0, 0, 0]);

    for &bank in model_banks(s.model) {
        let data = s.bank(bank).ok_or("missing RAM bank")?;
        let packed = miniz_oxide::deflate::compress_to_vec_zlib(data, 6);
        let mut r = Vec::with_capacity(packed.len() + 3);
        r.extend_from_slice(&1u16.to_le_bytes());
        r.push(bank);
        r.extend_from_slice(&packed);
        szx_block(&mut d, b"RAMP", &r);
    }

    if let Some(regs) = s.ay_regs {
        let mut a = vec![if s.model.has_ay() { 0 } else { 2 }, s.ay_selected];
        a.extend_from_slice(&regs);
        szx_block(&mut d, b"AY\0\0", &a);
    }

    let mut k = (s.issue2 as u32).to_le_bytes().to_vec();
    k.push(0);
    szx_block(&mut d, b"KEYB", &k);

    if let Some((enabled, reg, pal)) = &s.ulaplus {
        let mut p = vec![*enabled as u8, *reg];
        p.extend_from_slice(pal);
        szx_block(&mut d, b"PLTT", &p);
    }
    Ok(d)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Security review: a compressed RAMP page inflated without a limit
    /// (a ~510 KB file reached ~512 MB before the size check).
    #[test]
    fn oversized_compressed_pages_are_rejected() {
        let big = miniz_oxide::deflate::compress_to_vec_zlib(&vec![0u8; 1 << 20], 9);
        let mut d = b"ZXST".to_vec();
        d.extend([1, 4, 1, 0]); // version 1.4, 48K, flags
        let mut ramp = vec![1, 0, 0]; // compressed, page 0
        ramp.extend(&big);
        d.extend(b"RAMP");
        d.extend((ramp.len() as u32).to_le_bytes());
        d.extend(&ramp);
        assert!(load_szx(&d).is_err());
        // A correct compressed page still loads.
        let ok = miniz_oxide::deflate::compress_to_vec_zlib(&[0x55u8; 0x4000], 6);
        let mut d = b"ZXST".to_vec();
        d.extend([1, 4, 1, 0]);
        let mut ramp = vec![1, 0, 5];
        ramp.extend(&ok);
        d.extend(b"RAMP");
        d.extend((ramp.len() as u32).to_le_bytes());
        d.extend(&ramp);
        assert!(load_szx(&d).is_ok());
    }

    #[test]
    fn z80_pack_roundtrip() {
        let mut data = vec![0u8; 0x4000];
        for (i, b) in data.iter_mut().enumerate() {
            *b = match i % 97 {
                0..=9 => 0xED,
                10..=40 => 7,
                41 => 0xED,
                42..=50 => 3,
                _ => (i * 31) as u8,
            };
        }
        let packed = z80_pack(&data);
        let unpacked = z80_unpack(&packed, 0x4000, false).unwrap();
        assert_eq!(unpacked, data);
    }

    #[test]
    fn z80_tstates_roundtrip() {
        for model in [Model::Spectrum48k, Model::Spectrum128k] {
            for t in [0u32, 1, 100, 17_471, 17_472, 30_000, 69_000] {
                let mut s = Snapshot::new(model);
                for &b in model_banks(model) {
                    s.set_bank(b, vec![0; 0x4000]);
                }
                s.tstates = t;
                let bytes = save_z80(&s).unwrap();
                let back = load_z80(&bytes).unwrap();
                assert_eq!(back.tstates, t, "{model:?} t={t}");
            }
        }
    }

    /// Version 2 `.z80` files (23-byte extended header) give hardware types
    /// 7 and up the meaning they have in version 3. 19 Pentagon snapshots
    /// (type 9) in the collection were refused (docs/compat/SWEEP.md,
    /// bug 3). Types 3 and 4 keep their version 2 meaning (128K).
    #[test]
    fn z80_v2_hardware_types() {
        for (model, hw) in [
            (Model::Pentagon128, 9u8),
            (Model::SpectrumPlus3, 7),
            (Model::SpectrumPlus3, 8),
            (Model::SpectrumPlus2, 12),
            (Model::SpectrumPlus2A, 13),
            (Model::Spectrum128k, 3),
            (Model::Spectrum128k, 4),
            (Model::Spectrum48k, 0),
            (Model::TimexTc2048, 14),
        ] {
            let mut s = Snapshot::new(model);
            for &b in model_banks(model) {
                s.set_bank(b, (0..0x4000u32).map(|i| (i * 7 + b as u32 * 13) as u8).collect());
            }
            if !model.is_48k_class() {
                s.p7ffd = 0x13;
            }
            s.cpu.pc = 0x8123;
            s.cpu.sp = 0x6000;
            let v3 = save_z80(&s).unwrap();
            // The same file with a version 2 header.
            let old_len = v3[30] as usize | (v3[31] as usize) << 8;
            let mut v2 = v3[..32 + 23].to_vec();
            v2[30] = 23;
            v2[31] = 0;
            v2[34] = hw;
            v2.extend_from_slice(&v3[32 + old_len..]);
            let back = load_z80(&v2).unwrap_or_else(|e| panic!("{model:?} type {hw}: {e}"));
            assert_eq!(back.model, model, "type {hw}");
            assert_eq!(back.p7ffd, s.p7ffd, "{model:?}");
            assert_eq!((back.cpu.pc, back.cpu.sp), (0x8123, 0x6000), "{model:?}");
            for &b in model_banks(model) {
                assert_eq!(back.bank(b), s.bank(b), "{model:?} bank {b}");
            }
        }
        // Unknown types stay refused.
        let mut s = Snapshot::new(Model::Spectrum48k);
        for &b in model_banks(Model::Spectrum48k) {
            s.set_bank(b, vec![0; 0x4000]);
        }
        let mut v2 = save_z80(&s).unwrap();
        v2[34] = 11;
        assert!(load_z80(&v2).is_err());
    }

    /// A `.z80` file's AY flag and joystick reach the assessment's
    /// hardware options (option_hint.rs, `z80_option_hints`).
    #[test]
    fn z80_header_options_in_the_assessment() {
        let mut s = Snapshot::new(Model::Spectrum48k);
        for &b in model_banks(Model::Spectrum48k) {
            s.set_bank(b, vec![0; 0x4000]);
        }
        s.ay_regs = Some([0; 16]);
        let mut d = save_z80(&s).unwrap();
        d[29] = (d[29] & 0x3F) | 3 << 6;
        d[37] |= 0x04;
        let a = crate::assess("game.z80", &d, &crate::Known::default(), crate::Budget::STATIC).unwrap();
        let got: Vec<_> = a.options.iter().map(|o| (o.option, o.firm)).collect();
        assert_eq!(got, vec![(crate::Peripheral::AyOn48k, true), (crate::Peripheral::Sinclair1, false)]);
    }
}
