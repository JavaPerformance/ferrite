//! The labelled listing, in the project assembler's syntax (z80-asm):
//! every byte of RAM from $4000 to $FFFF exactly once, in order, so that
//! it reassembles to the memory image (S7c proves it).
//!
//! * Instructions are the disassembler's text with addresses replaced by
//!   labels. An instruction the assembler would encode differently (the
//!   CPU's duplicate encodings, `NOP*`) is written as `db` with the
//!   instruction in its comment: found by assembling the listing and
//!   comparing line by line.
//! * Data is `db`, 16 bytes a line, broken at labels; runs of one value
//!   are `ds n,v`. Unknown bytes are marked so.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

use crate::analyse::{Analysis, Class, LabelKind};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LineKind {
    /// A comment or header line (no bytes).
    Note,
    Code,
    /// An instruction written as bytes (the assembler encodes its text
    /// differently).
    CodeBytes,
    Data,
}

/// One line of the listing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Line {
    pub addr: u16,
    pub len: u16,
    pub kind: LineKind,
    pub class: Option<Class>,
    pub label: Option<String>,
    /// The statement (`LD A,(var_B203)`, `db $01,$02`).
    pub text: String,
    pub comment: String,
}

/// The listing and its text.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Listing {
    pub lines: Vec<Line>,
    /// The `equ`s at the top (ROM entry points).
    pub equs: Vec<(String, u16)>,
    /// Instructions written as bytes (non-canonical encodings).
    pub as_bytes: u32,
}

/// Comments to add, by address.
pub type Comments = HashMap<u16, String>;

/// Build the listing. `names` is the final label name per address
/// (the analysis's, with the user's renames); `comments` the idiom
/// comments and the user's.
pub fn build(an: &Analysis, image: &[u8], names: &BTreeMap<u16, String>, comments: &Comments, title: &str) -> Listing {
    let mut lines = Vec::new();
    let mut equs: Vec<(String, u16)> = an.rom_used.iter().map(|(a, n)| (names.get(a).cloned().unwrap_or(n.to_string()), *a)).collect();
    equs.sort_by_key(|e| e.1);
    let _ = title;
    let mut a = 0x4000u32;
    let mut last_class: Option<Class> = None;
    while a < 0x10000 {
        let addr = a as u16;
        let cls = an.class[a as usize];
        if Some(cls) != last_class && !(matches!(cls, Class::Code | Class::Smc) && matches!(last_class, Some(Class::Code | Class::Smc))) {
            // A region header.
            let mut e = a + 1;
            while e < 0x10000 && an.class[e as usize] == cls {
                e += 1;
            }
            let what = match cls {
                Class::Unknown => "unknown: never touched in the session".to_string(),
                Class::Code | Class::Smc => "code".to_string(),
                Class::Data => "data: only read".to_string(),
                Class::Var => "variables: read and written".to_string(),
                Class::Buffer => "buffer: only written".to_string(),
            };
            lines.push(Line {
                addr,
                len: 0,
                kind: LineKind::Note,
                class: Some(cls),
                label: None,
                text: String::new(),
                comment: format!("---- ${:04X}-${:04X} {} ({} bytes)", a, e - 1, what, e - a),
            });
            last_class = Some(cls);
        }
        let label = names.get(&addr).cloned();
        let mut comment = String::new();
        if let Some(l) = an.labels.get(&addr)
            && let Some(n) = &l.note
        {
            comment.push_str(n);
        }
        if let Some(c) = comments.get(&addr) {
            if !comment.is_empty() {
                comment.push_str("; ");
            }
            comment.push_str(c);
        }
        if let Some(&k) = an.at.get(&addr) {
            let i = &an.insts[k];
            let text = substitute(&i.text, names, an);
            if cls == Class::Smc {
                if !comment.is_empty() {
                    comment.push_str("; ");
                }
                comment.push_str("self-modifying: written while the program ran");
            }
            let bytes_only = i.text.contains("NOP*");
            let mut l = Line { addr, len: i.len, kind: LineKind::Code, class: Some(cls), label, text, comment };
            if bytes_only {
                as_bytes(&mut l, image);
            }
            lines.push(l);
            a += i.len as u32;
            continue;
        }
        // Data: to the next label, instruction or class change, 16 bytes.
        let mut e = a + 1;
        while e < 0x10000
            && e - a < 16
            && an.class[e as usize] == cls
            && !names.contains_key(&(e as u16))
            && !an.at.contains_key(&(e as u16))
            && !comments.contains_key(&(e as u16))
        {
            e += 1;
        }
        // A run of one value (at least 8) is a `ds`.
        let v = image[a as usize];
        let mut r = a + 1;
        while r < 0x10000
            && image[r as usize] == v
            && an.class[r as usize] == cls
            && !names.contains_key(&(r as u16))
            && !an.at.contains_key(&(r as u16))
            && !comments.contains_key(&(r as u16))
        {
            r += 1;
        }
        let (len, text) = if r - a >= 8 {
            (r - a, format!("ds {},${:02X}", r - a, v))
        } else {
            let bytes: Vec<String> = (a..e).map(|b| format!("${:02X}", image[b as usize])).collect();
            (e - a, format!("db {}", bytes.join(",")))
        };
        lines.push(Line { addr, len: len as u16, kind: LineKind::Data, class: Some(cls), label, text, comment });
        a += len;
    }
    Listing { lines, equs, as_bytes: 0 }
}

/// Write an instruction line as bytes, keeping its text in the comment.
fn as_bytes(l: &mut Line, image: &[u8]) {
    let bytes: Vec<String> = (0..l.len).map(|i| format!("${:02X}", image[l.addr.wrapping_add(i) as usize])).collect();
    let was = std::mem::replace(&mut l.text, format!("db {}", bytes.join(",")));
    l.comment = if l.comment.is_empty() { format!("{was} (encoded differently by the assembler)") } else { format!("{was} (encoded differently by the assembler); {}", l.comment) };
    l.kind = LineKind::CodeBytes;
}

/// The instruction's text with addresses replaced by labels: RAM labels
/// anywhere, ROM names in calls and jumps only, system variables in
/// memory operands and 16-bit loads.
fn substitute(text: &str, names: &BTreeMap<u16, String>, an: &Analysis) -> String {
    let flow = matches!(text.split(' ').next(), Some("CALL" | "JP" | "JR" | "DJNZ"));
    let mut out = String::with_capacity(text.len() + 8);
    let b = text.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'$' {
            let mut j = i + 1;
            while j < b.len() && b[j].is_ascii_hexdigit() {
                j += 1;
            }
            if j - i - 1 == 4
                && let Ok(v) = u16::from_str_radix(&text[i + 1..j], 16)
            {
                let name = if v < 0x4000 {
                    flow.then(|| an.rom_used.get(&v).map(|_| names.get(&v).cloned().unwrap_or_else(|| an.rom_used[&v].to_string()))).flatten()
                } else {
                    names.get(&v).cloned().filter(|_| {
                        let sys = an.labels.get(&v).is_some_and(|l| l.kind == LabelKind::SysVar);
                        !sys || text.contains('(') || text.starts_with("LD ")
                    })
                };
                if let Some(n) = name {
                    out.push_str(&n);
                    i = j;
                    continue;
                }
            }
            out.push_str(&text[i..j]);
            i = j;
        } else {
            out.push(b[i] as char);
            i += 1;
        }
    }
    out
}

impl Listing {
    /// The assembler text. `line_of[i]` is the text line (1-based) of
    /// `lines[i]`.
    pub fn render(&self, header: &[String]) -> (String, Vec<usize>) {
        let mut s = String::new();
        let mut n = 0;
        let mut line_of = Vec::with_capacity(self.lines.len());
        for h in header {
            let _ = writeln!(s, "; {h}");
            n += 1;
        }
        for (name, a) in &self.equs {
            let _ = writeln!(s, "{name} equ ${a:04X}");
            n += 1;
        }
        let _ = writeln!(s, "        org $4000");
        n += 1;
        for l in &self.lines {
            n += 1;
            line_of.push(n);
            if l.kind == LineKind::Note {
                let _ = writeln!(s, "; {}", l.comment);
                continue;
            }
            let lab = l.label.as_ref().map(|x| format!("{x}:")).unwrap_or_default();
            let stmt = if lab.len() >= 16 { format!("{lab} {}", l.text) } else { format!("{lab:<16}{}", l.text) };
            if l.comment.is_empty() {
                let _ = writeln!(s, "{stmt}");
            } else {
                let _ = writeln!(s, "{stmt:<40} ; {}", l.comment.replace('\n', " "));
            }
        }
        (s, line_of)
    }

    /// Assemble and turn the instructions the assembler encodes
    /// differently into bytes, until the listing assembles to `image`
    /// line by line (a few rounds at most).
    pub fn settle(&mut self, image: &[u8], header: &[String]) {
        for _ in 0..8 {
            let (text, line_of) = self.render(header);
            let mut culprits = Vec::new();
            match z80_asm::assemble(&text) {
                Ok(asm) => {
                    let by_line: HashMap<usize, &z80_asm::ListingLine> = asm.listing.iter().map(|l| (l.line, l)).collect();
                    for (k, l) in self.lines.iter().enumerate() {
                        if l.kind != LineKind::Code {
                            continue;
                        }
                        let Some(got) = by_line.get(&line_of[k]) else { continue };
                        let want: Vec<u8> = (0..l.len).map(|i| image[l.addr.wrapping_add(i) as usize]).collect();
                        if got.bytes.len() != want.len() || (got.address == l.addr && got.bytes != want) {
                            culprits.push(k);
                        }
                    }
                }
                Err(errs) => {
                    let lines: HashMap<usize, usize> = line_of.iter().enumerate().map(|(k, n)| (*n, k)).collect();
                    for e in errs {
                        if let Some(&k) = lines.get(&e.line)
                            && self.lines[k].kind == LineKind::Code
                        {
                            culprits.push(k);
                        }
                    }
                }
            }
            if culprits.is_empty() {
                return;
            }
            for k in culprits {
                as_bytes(&mut self.lines[k], image);
                self.as_bytes += 1;
            }
        }
    }
}
