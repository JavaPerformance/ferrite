//! S7a: code and data separated by what the session saw, and labels.
//!
//! * Bytes executed (an opcode fetch) start instructions; the
//!   instruction's other bytes are code too. They are decoded with the
//!   debugger's disassembler (`z80::disassemble`) from the memory image
//!   at the end of the session.
//! * Code bytes written during the study are self-modifying.
//! * Bytes only read are data; read and written, variables; only
//!   written, buffers. Bytes never touched stay unknown.
//! * Labels: call targets (`sub_8A3C`), jump targets (`loc_8A40`), the
//!   interrupt routine (`isr_BFBF`), other code entries (`code_6E00`),
//!   tables (`tbl_8F00`, named by how they are read), variables and
//!   buffers; ROM entry points and system variables by name.

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};

use crate::collect::{Collected, R, W, X};
use crate::names;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Class {
    Unknown,
    Code,
    /// Code written while the program ran (self-modifying or generated).
    Smc,
    /// Read only.
    Data,
    /// Read and written.
    Var,
    /// Written, never read.
    Buffer,
}

impl Class {
    pub fn name(self) -> &'static str {
        match self {
            Class::Unknown => "unknown",
            Class::Code => "code",
            Class::Smc => "self-modifying code",
            Class::Data => "data",
            Class::Var => "variables",
            Class::Buffer => "buffer",
        }
    }
}

/// A decoded instruction.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Inst {
    pub addr: u16,
    pub len: u16,
    /// The disassembler's text (`LD A,($B203)`).
    pub text: String,
}

impl Inst {
    pub fn end(&self) -> u32 {
        self.addr as u32 + self.len as u32
    }

    /// The mnemonic (`LD`, `CALL`).
    pub fn op(&self) -> &str {
        self.text.split(' ').next().unwrap_or("")
    }

    /// The operands (`A,($B203)`).
    pub fn args(&self) -> &str {
        self.text.split_once(' ').map(|(_, a)| a).unwrap_or("")
    }

    /// The 16-bit numbers in the text (`$XXXX`).
    pub fn words(&self) -> Vec<u16> {
        words_in(&self.text)
    }

    /// Execution never falls through to the next instruction.
    pub fn ends_flow(&self) -> bool {
        let t = self.text.as_str();
        matches!(t, "RET" | "RETI" | "RETN" | "JP (HL)" | "JP (IX)" | "JP (IY)" | "HALT")
            || (t.starts_with("JP $") || t.starts_with("JR $"))
    }

    /// The target of a CALL, JP, JR or DJNZ to a fixed address.
    pub fn target(&self) -> Option<u16> {
        match self.op() {
            "CALL" | "JP" | "JR" | "DJNZ" => words_in(self.args()).last().copied(),
            _ => None,
        }
    }

    pub fn is_call(&self) -> bool {
        self.op() == "CALL"
    }
}

/// `$XXXX` numbers in a text.
pub fn words_in(t: &str) -> Vec<u16> {
    let b = t.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'$' {
            let mut j = i + 1;
            while j < b.len() && b[j].is_ascii_hexdigit() {
                j += 1;
            }
            if j - i - 1 == 4
                && let Ok(v) = u16::from_str_radix(&t[i + 1..j], 16)
            {
                out.push(v);
            }
            i = j;
        } else {
            i += 1;
        }
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum LabelKind {
    Sub,
    Isr,
    Loc,
    Code,
    Smc,
    Table,
    Var,
    Buffer,
    SysVar,
    Rom,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Label {
    pub addr: u16,
    pub name: String,
    pub kind: LabelKind,
    /// What the access pattern suggests ("read with a stride of 8:
    /// sprite table?").
    pub note: Option<String>,
}

/// The code/data split.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Split {
    pub code: u32,
    pub smc: u32,
    pub data: u32,
    pub var: u32,
    pub buffer: u32,
    pub unknown: u32,
    /// Of RAM ($4000-$FFFF), the bytes classified (anything but unknown).
    pub ram_pct: f64,
    /// The same without the screen ($5B00-$FFFF).
    pub program_pct: f64,
    pub instructions: u32,
    /// Executed bytes inside another instruction (overlapping code).
    pub overlaps: u32,
}

/// The analysis of a session.
pub struct Analysis {
    pub class: Vec<Class>,
    /// Instructions by address (RAM only).
    pub insts: Vec<Inst>,
    /// Instruction index by its start address.
    pub at: HashMap<u16, usize>,
    pub labels: BTreeMap<u16, Label>,
    /// ROM entry points called or jumped to.
    pub rom_used: BTreeMap<u16, &'static str>,
    pub split: Split,
    /// The interrupt routine (IM 2's vector), when set up.
    pub isr: Option<u16>,
    /// The I register's value from an `LD A,n / LD I,A` that ran.
    pub im2_table: Option<u16>,
}

const PREFIX: [u8; 4] = [0xCB, 0xDD, 0xED, 0xFD];

/// Classify and label.
pub fn analyse(c: &Collected) -> Analysis {
    let img = &c.image;
    let peek = |a: u16| img[a as usize];
    let mut class = vec![Class::Unknown; 65536];
    let mut insts: Vec<Inst> = Vec::new();
    let mut overlaps = 0;
    // Instructions from executed addresses.
    let mut covered = 0x4000u32;
    let mut last: Option<(u16, u16)> = None;
    for a in 0x4000u32..0x10000 {
        if c.flags[a as usize] & X == 0 {
            continue;
        }
        if a < covered {
            // A prefix's second M1 is part of the same instruction.
            let ok = last.is_some_and(|(s, _)| a == s as u32 + 1 && PREFIX.contains(&peek(s)));
            if !ok {
                overlaps += 1;
            }
            continue;
        }
        let (text, len) = z80::disassemble(peek, a as u16);
        if a + len as u32 > 0x10000 {
            continue;
        }
        insts.push(Inst { addr: a as u16, len, text });
        last = Some((a as u16, len));
        covered = a + len as u32;
    }
    for i in &insts {
        let smc = (i.addr as u32..i.end()).any(|b| c.flags[b as usize] & W != 0);
        for b in i.addr as u32..i.end() {
            class[b as usize] = if smc { Class::Smc } else { Class::Code };
        }
    }
    for a in 0x4000..0x10000usize {
        if class[a] != Class::Unknown {
            continue;
        }
        let f = c.flags[a];
        class[a] = match (f & R != 0, f & W != 0) {
            (true, false) => Class::Data,
            (true, true) => Class::Var,
            (false, true) => Class::Buffer,
            (false, false) => Class::Unknown,
        };
    }
    let at: HashMap<u16, usize> = insts.iter().enumerate().map(|(i, x)| (x.addr, i)).collect();
    let mut split = Split { instructions: insts.len() as u32, overlaps, ..Default::default() };
    for a in 0x4000..0x10000usize {
        match class[a] {
            Class::Code => split.code += 1,
            Class::Smc => split.smc += 1,
            Class::Data => split.data += 1,
            Class::Var => split.var += 1,
            Class::Buffer => split.buffer += 1,
            Class::Unknown => split.unknown += 1,
        }
    }
    split.ram_pct = 100.0 * (0xC000 - split.unknown) as f64 / 0xC000 as f64;
    let prog_unknown = (0x5B00..0x10000usize).filter(|&a| class[a] == Class::Unknown).count();
    split.program_pct = 100.0 * (0xA500 - prog_unknown) as f64 / 0xA500 as f64;

    // ---- labels
    let mut labels: BTreeMap<u16, Label> = BTreeMap::new();
    let mut rom_used = BTreeMap::new();
    let is_start = |a: u16| at.contains_key(&a);
    let put = |labels: &mut BTreeMap<u16, Label>, addr: u16, kind: LabelKind, prefix: &str| {
        let e = labels.entry(addr).or_insert_with(|| Label { addr, name: format!("{prefix}_{addr:04X}"), kind, note: None });
        if kind < e.kind {
            e.kind = kind;
            e.name = format!("{prefix}_{addr:04X}");
        }
    };
    // The interrupt routine: LD A,n / LD I,A with IM 2.
    let mut im2_table = None;
    let im2 = insts.iter().any(|i| i.text == "IM 2");
    for w in insts.windows(2) {
        if w[1].text == "LD I,A"
            && let Some(n) = w[0].text.strip_prefix("LD A,$").and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            im2_table = Some((n as u16) << 8);
        }
    }
    let isr = im2_table.filter(|_| im2).map(|t| {
        let v = t | 0xFF;
        peek(v) as u16 | (peek(v.wrapping_add(1)) as u16) << 8
    });
    if let Some(a) = isr.filter(|&a| is_start(a)) {
        put(&mut labels, a, LabelKind::Isr, "isr");
    }
    for i in &insts {
        if let Some(t) = i.target() {
            if t < 0x4000 {
                if let Some(n) = names::rom_name(t) {
                    rom_used.insert(t, n);
                }
                continue;
            }
            if !is_start(t) {
                continue;
            }
            if i.is_call() {
                put(&mut labels, t, LabelKind::Sub, "sub");
            } else {
                put(&mut labels, t, LabelKind::Loc, "loc");
            }
        } else if i.op() == "RST" {
            continue;
        } else {
            for w in i.words() {
                if w < 0x4000 {
                    continue;
                }
                match class[w as usize] {
                    Class::Data => put(&mut labels, w, LabelKind::Table, "tbl"),
                    Class::Var => put(&mut labels, w, LabelKind::Var, "var"),
                    Class::Buffer => put(&mut labels, w, LabelKind::Buffer, "buf"),
                    Class::Code | Class::Smc if is_start(w) => {
                        // An address of code loaded into a register
                        // (a jump table, a pushed return address).
                        put(&mut labels, w, LabelKind::Code, "code")
                    }
                    _ => {}
                }
            }
        }
    }
    // Code entries not reached by falling through, and self-modifying
    // instructions.
    let mut prev_end = 0u32;
    let mut prev_flow_ends = true;
    for i in &insts {
        let entry = i.addr as u32 != prev_end || prev_flow_ends;
        if entry {
            put(&mut labels, i.addr, LabelKind::Code, "code");
        }
        if class[i.addr as usize] == Class::Smc || (i.addr as u32..i.end()).any(|b| class[b as usize] == Class::Smc) {
            put(&mut labels, i.addr, LabelKind::Smc, "smc");
        }
        prev_end = i.end();
        prev_flow_ends = i.ends_flow();
    }
    // Data runs: a label at the start of each.
    let mut a = 0x5B00usize;
    while a < 0x10000 {
        let k = class[a];
        let mut e = a + 1;
        while e < 0x10000 && class[e] == k {
            e += 1;
        }
        match k {
            Class::Data => put(&mut labels, a as u16, LabelKind::Table, "tbl"),
            Class::Var => put(&mut labels, a as u16, LabelKind::Var, "var"),
            Class::Buffer if e - a >= 16 => put(&mut labels, a as u16, LabelKind::Buffer, "buf"),
            _ => {}
        }
        a = e;
    }
    // System variables (outside code).
    for &(addr, name, _) in names::SYSVARS {
        if !matches!(class[addr as usize], Class::Code | Class::Smc) {
            labels.insert(addr, Label { addr, name: name.to_string(), kind: LabelKind::SysVar, note: Some("system variable".into()) });
        }
    }
    let mut an = Analysis { class, insts, at, labels, rom_used, split, isr, im2_table };
    name_tables(&mut an, img);
    an
}

/// Notes on tables from the code that reads them: a stride (`ADD HL,HL`
/// repeated before the base is added, or `LD DE,n` / `ADD HL,DE` after
/// it), words that all point at code (a jump table), or a telling size.
fn name_tables(an: &mut Analysis, img: &[u8]) {
    let addrs: Vec<u16> = an.labels.iter().filter(|(_, l)| l.kind == LabelKind::Table).map(|(a, _)| *a).collect();
    let mut refs: HashMap<u16, Vec<usize>> = HashMap::new();
    for (k, i) in an.insts.iter().enumerate() {
        if i.target().is_none() {
            for w in i.words() {
                refs.entry(w).or_default().push(k);
            }
        }
    }
    let keys: Vec<u16> = an.labels.keys().copied().collect();
    for a in addrs {
        // The table runs to the next label or class change.
        let next = keys.iter().copied().find(|&k| k > a).map(|k| k as usize).unwrap_or(0x10000);
        let mut end = a as usize + 1;
        while end < next && an.class[end] == Class::Data {
            end += 1;
        }
        let size = end - a as usize;
        let mut stride = None;
        for &k in refs.get(&a).map(|v| v.as_slice()).unwrap_or(&[]) {
            let lo = k.saturating_sub(8);
            let hi = (k + 8).min(an.insts.len());
            let win = &an.insts[lo..hi];
            // ADD HL,HL runs.
            let mut run = 0;
            let mut best = 0;
            for i in win {
                if i.text == "ADD HL,HL" {
                    run += 1;
                    best = best.max(run);
                } else {
                    run = 0;
                }
            }
            if best > 0 {
                stride = Some(1u32 << best);
            }
            for w in win.windows(2) {
                let n = w[0].text.strip_prefix("LD DE,$").or_else(|| w[0].text.strip_prefix("LD BC,$"));
                if let Some(n) = n.and_then(|h| u16::from_str_radix(h, 16).ok())
                    && (2..=256).contains(&n)
                    && w[1].text.starts_with("ADD ")
                    && (w[1].text.ends_with(",DE") || w[1].text.ends_with(",BC"))
                {
                    stride = Some(n as u32);
                }
            }
        }
        // Words pointing at code.
        let words = size / 2;
        let jump = words >= 3
            && (0..words.min(64)).all(|j| {
                let p = a as usize + 2 * j;
                let w = img[p] as u16 | (img[p + 1] as u16) << 8;
                an.at.contains_key(&w)
            });
        let note = if jump {
            Some(format!("{} words, all pointing at code: a jump table?", words))
        } else if let Some(s) = stride {
            let what = match s {
                2 => "word records: pointers?",
                8 => "sprite or font table?",
                16 | 32 => "records, or 16-pixel sprite rows?",
                _ => "records",
            };
            Some(format!("read with a stride of {s}: {what}"))
        } else if size == 768 {
            Some("768 bytes: an attribute map?".into())
        } else if size == 6912 {
            Some("6912 bytes: a screen picture?".into())
        } else if size >= 2048 && size.is_multiple_of(8) {
            Some(format!("{size} bytes, a multiple of 8: graphics?"))
        } else {
            None
        };
        if let Some(l) = an.labels.get_mut(&a) {
            l.note = note;
        }
    }
}
