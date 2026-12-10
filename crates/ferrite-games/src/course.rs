//! K10: the road course editor's model (the graphics studio's `road`
//! items, ui::gfx::road). A course is the records games/kit/road.asm
//! walks (`road_seg`, 8 bytes: len, curve, slope, half width, flags,
//! object, its place, the slots between objects), the fork's jumps
//! (ROAD_JUMP records: an address; conditional ones take the jump on
//! `road_alt` 1), the labels they jump to and the end (a 0: the lap
//! again). Read from an assembled game's memory, written as the
//! studio item's lines and as asm data, byte for byte
//! (tests/tideway.rs), walked by zx_gfx::road's walker for the plan and
//! the profile, and drawn by the Kit's own road_ on a flat Z80 for the
//! editor's preview.

use std::cell::RefCell;

use zx_assets::model::{Document, Item, Kind, StubItem};
use zx_gfx::road::{self, Cam, Slot, Walker};

use crate::kit_support::{self, Cpu};

/// The item's first word after `road NAME`.
pub const COURSE: &str = "course";

/// A segment record.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Seg {
    pub len: u8,
    pub curve: i8,
    pub slope: i8,
    pub hw: u8,
    pub flags: u8,
    pub obj: u8,
    pub objx: i8,
    pub gap: u8,
}

impl Seg {
    pub fn tunnel(&self) -> bool {
        self.flags & 1 != 0
    }
    pub fn noline(&self) -> bool {
        self.flags & 2 != 0
    }
    /// The other road's offset change a slot (units of 4; flags bits 4-7).
    pub fn fork_step(&self) -> i8 {
        road::fork_step(self.flags)
    }
    pub fn set_flag(&mut self, bit: u8, on: bool) {
        self.flags = if on { self.flags | bit } else { self.flags & !bit };
    }
    pub fn set_fork_step(&mut self, s: i8) {
        self.flags = self.flags & 15 | ((s.clamp(-8, 7) as u8) << 4);
    }
    pub fn to_bytes(&self) -> [u8; 8] {
        [self.len, self.curve as u8, self.slope as u8, self.hw, self.flags, self.obj, self.objx as u8, self.gap]
    }
    pub fn from_bytes(b: &[u8]) -> Seg {
        Seg { len: b[0], curve: b[1] as i8, slope: b[2] as i8, hw: b[3], flags: b[4], obj: b[5], objx: b[6] as i8, gap: b[7] }
    }
}

/// A record of the course.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Rec {
    Seg(Seg),
    /// A ROAD_JUMP record: `alt`, only on the fork's second branch
    /// (road_alt 1; the walker's state is kept for road_refork).
    Jump { alt: bool, to: String },
    /// Where a jump lands (no bytes).
    Label(String),
    /// The lap's end (one 0 byte): the course again from the start.
    End,
}

impl Rec {
    pub fn size(&self) -> usize {
        match self {
            Rec::Seg(_) | Rec::Jump { .. } => 8,
            Rec::Label(_) => 0,
            Rec::End => 1,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Course {
    pub recs: Vec<Rec>,
}

/// A slot of a walk: the record it is from, the slot as the walker made
/// it, and its place on the plan (x, y: m; the heading the curves turn).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Step {
    pub rec: usize,
    pub slot: Slot,
    pub x: f64,
    pub y: f64,
}

/// The plan's turn a slot per unit of curve (degrees): the course is a
/// pseudo-3D road, so this is what the curves suggest, not a map.
pub const TURN: f64 = 1.2;
/// A slot's length on the plan (m).
pub const SLOT_M: f64 = 4.0;

impl Course {
    /// The bytes at `base` (the jumps' targets are addresses).
    pub fn to_bytes(&self, base: u16) -> Result<Vec<u8>, String> {
        let labels = self.labels(base);
        let mut out = Vec::new();
        for r in &self.recs {
            match r {
                Rec::Seg(s) => out.extend_from_slice(&s.to_bytes()),
                Rec::Jump { alt, to } => {
                    let a = labels.iter().find(|(n, _)| n == to).map(|l| l.1).ok_or_else(|| format!("jump to {to}: no such label"))?;
                    out.extend_from_slice(&[1, 0, *alt as u8, 0, road::F_JUMP, a as u8, (a >> 8) as u8, 0]);
                }
                Rec::Label(_) => {}
                Rec::End => out.push(0),
            }
        }
        Ok(out)
    }

    /// The labels' addresses with the course at `base`.
    pub fn labels(&self, base: u16) -> Vec<(String, u16)> {
        let mut at = base;
        let mut out = Vec::new();
        for r in &self.recs {
            if let Rec::Label(n) = r {
                out.push((n.clone(), at));
            }
            at = at.wrapping_add(r.size() as u16);
        }
        out
    }

    /// Each record's offset in the bytes.
    pub fn offsets(&self) -> Vec<usize> {
        let mut at = 0;
        self.recs
            .iter()
            .map(|r| {
                let o = at;
                at += r.size();
                o
            })
            .collect()
    }

    /// The course out of an assembled program: the records from `start`
    /// to the end (a 0), the jumps' targets named by the program's
    /// symbols at their addresses.
    pub fn from_memory(start: u16, symbols: &[(String, u16)], peek: &dyn Fn(u16) -> u8) -> Result<Course, String> {
        let mut raw: Vec<(u16, Option<[u8; 8]>)> = Vec::new();
        let mut at = start;
        loop {
            if raw.len() > 4096 {
                return Err("no end (a 0) in 4096 records".into());
            }
            if peek(at) == 0 {
                raw.push((at, None));
                break;
            }
            let b: [u8; 8] = std::array::from_fn(|i| peek(at.wrapping_add(i as u16)));
            raw.push((at, Some(b)));
            at = at.wrapping_add(8);
        }
        let mut targets: Vec<u16> = Vec::new();
        for (a, b) in &raw {
            if let Some(b) = b
                && b[4] & road::F_JUMP != 0
            {
                if b[0] != 1 || b[1] != 0 || b[2] > 1 || b[3] != 0 || b[4] != road::F_JUMP || b[7] != 0 {
                    return Err(format!("${a:04X}: a jump record not in the form 1,0,0|1,0,ROAD_JUMP,target,0: {b:?}"));
                }
                let t = u16::from_le_bytes([b[5], b[6]]);
                if !raw.iter().any(|(x, _)| *x == t) {
                    return Err(format!("${a:04X}: the jump's target ${t:04X} is not a record of the course"));
                }
                if !targets.contains(&t) {
                    targets.push(t);
                }
            }
        }
        let name = |t: u16| -> String {
            symbols
                .iter()
                .filter(|(n, a)| *a == t && !n.starts_with('.') && !n.starts_with('_') && !n.contains('.'))
                .map(|(n, _)| n.clone())
                .next()
                .unwrap_or_else(|| format!("at_{t:04x}"))
        };
        let mut recs = Vec::new();
        for (a, b) in &raw {
            if targets.contains(a) {
                recs.push(Rec::Label(name(*a)));
            }
            recs.push(match b {
                None => Rec::End,
                Some(b) if b[4] & road::F_JUMP != 0 => Rec::Jump { alt: b[2] == 1, to: name(u16::from_le_bytes([b[5], b[6]])) },
                Some(b) => Rec::Seg(Seg::from_bytes(b)),
            });
        }
        Ok(Course { recs })
    }

    /// The studio item's lines: `seg LEN CURVE SLOPE HW FLAGS OBJ OBJX
    /// GAP` (FLAGS in hex: 1 tunnel, 2 no centre line, bits 4-7 the
    /// fork's step), `label NAME`, `jump NAME`, `jump-alt NAME`, `end`.
    pub fn to_lines(&self) -> Vec<String> {
        self.recs
            .iter()
            .map(|r| match r {
                Rec::Seg(s) => format!("seg {} {} {} {} ${:02X} {} {} {}", s.len, s.curve, s.slope, s.hw, s.flags, s.obj, s.objx, s.gap),
                Rec::Jump { alt: false, to } => format!("jump {to}"),
                Rec::Jump { alt: true, to } => format!("jump-alt {to}"),
                Rec::Label(n) => format!("label {n}"),
                Rec::End => "end".into(),
            })
            .collect()
    }

    pub fn from_lines(lines: &[String]) -> Result<Course, String> {
        let mut recs = Vec::new();
        for (i, l) in lines.iter().enumerate() {
            let w: Vec<&str> = l.split_whitespace().collect();
            let bad = |m: &str| format!("line {}: {m}: {l}", i + 1);
            match w.first().copied() {
                None => continue,
                Some(t) if t.starts_with('#') => continue,
                Some("seg") => {
                    if w.len() != 9 {
                        return Err(bad("seg wants 8 numbers"));
                    }
                    let n = |k: usize, lo: i32, hi: i32| -> Result<i32, String> {
                        let s = w[k];
                        let v = if let Some(h) = s.strip_prefix('$') { i32::from_str_radix(h, 16) } else { s.parse::<i32>() }.map_err(|_| bad(&format!("not a number: {s}")))?;
                        if v < lo || v > hi {
                            return Err(bad(&format!("{s} out of {lo}..{hi}")));
                        }
                        Ok(v)
                    };
                    let s = Seg { len: n(1, 1, 255)? as u8, curve: n(2, -128, 127)? as i8, slope: n(3, -128, 127)? as i8, hw: n(4, 0, 255)? as u8, flags: n(5, 0, 255)? as u8, obj: n(6, 0, 255)? as u8, objx: n(7, -128, 127)? as i8, gap: n(8, 0, 255)? as u8 };
                    if s.flags & road::F_JUMP != 0 {
                        return Err(bad("flag 8 is the jump record's"));
                    }
                    recs.push(Rec::Seg(s));
                }
                Some(k @ ("jump" | "jump-alt" | "label")) if w.len() == 2 => {
                    let n = w[1].to_string();
                    if !n.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) || !n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                        return Err(bad("a label is a letter, then letters, digits, _"));
                    }
                    recs.push(match k {
                        "label" => Rec::Label(n),
                        _ => Rec::Jump { alt: k == "jump-alt", to: n },
                    });
                }
                Some("end") if w.len() == 1 => recs.push(Rec::End),
                _ => return Err(bad("not seg, jump, jump-alt, label or end")),
            }
        }
        let c = Course { recs };
        c.to_bytes(0x9000).map_err(|e| format!("{e}"))?;
        Ok(c)
    }

    /// The asm data (the game's `LABEL:` and its records).
    pub fn to_asm(&self, label: &str) -> String {
        let mut s = format!("; the course (the studio's road item; ferrite_games::course)\n{label}:\n");
        for r in &self.recs {
            match r {
                Rec::Seg(g) => s += &format!("        db {}, {}, {}, {}, ${:02X}, {}, {}, {}\n", g.len, g.curve, g.slope, g.hw, g.flags, g.obj, g.objx, g.gap),
                Rec::Jump { alt, to } => s += &format!("        db 1, 0, {}, 0, ROAD_JUMP\n        dw {to}\n        db 0\n", *alt as u8),
                Rec::Label(n) => s += &format!("{n}:\n"),
                Rec::End => s += "        db 0\n",
            }
        }
        s
    }

    /// The checks: an end, the labels unique and used, the jumps' pairs.
    pub fn checks(&self) -> Vec<String> {
        let mut out = Vec::new();
        if !self.recs.iter().any(|r| *r == Rec::End) {
            out.push("no end: the walker runs off the course".into());
        }
        if let Some(p) = self.recs.iter().position(|r| *r == Rec::End)
            && p + 1 != self.recs.len()
        {
            out.push(format!("records after the end (record {p})"));
        }
        let labels: Vec<&String> = self.recs.iter().filter_map(|r| if let Rec::Label(n) = r { Some(n) } else { None }).collect();
        for (i, l) in labels.iter().enumerate() {
            if labels[..i].contains(l) {
                out.push(format!("label {l} twice"));
            }
            if !self.recs.iter().any(|r| matches!(r, Rec::Jump { to, .. } if to == *l)) {
                out.push(format!("label {l}: no jump to it"));
            }
        }
        for (a, w) in [(0u8, self.walk(0)), (1, self.walk(1))] {
            if let Some(s) = w.last()
                && s.slot.fork != 0
            {
                out.push(format!("branch {a}: the lap ends with the other road still beside (fork {})", s.slot.fork));
            }
        }
        out
    }

    /// The lap as the Kit's walker makes it (zx_gfx::road::Walker),
    /// taking branch `alt` at the fork: a step a slot.
    pub fn walk(&self, alt: u8) -> Vec<Step> {
        let Ok(bytes) = self.to_bytes(0x9000) else { return Vec::new() };
        let offs = self.offsets();
        let mut w = Walker::at(&bytes, 0x9000);
        w.alt = alt;
        let mut ring = [Slot::default(); road::RING];
        let (mut x, mut y, mut hd) = (0.0f64, 0.0f64, 0.0f64);
        let mut out = Vec::new();
        for n in 0..20000u16 {
            let cam = Cam { slot: n.wrapping_sub(road::SLOTS as u16 + 3), ..Default::default() };
            w.fill_ring(&cam, &mut ring);
            let s = ring[n as usize & (road::RING - 1)];
            let at = w.seg - 8;
            let rec = offs.iter().rposition(|o| *o == at).unwrap_or(0);
            // (a label shares its record's offset: the record is the last)
            out.push(Step { rec, slot: s, x, y });
            hd += s.curve as f64 * TURN;
            x += hd.to_radians().sin() * SLOT_M;
            y += hd.to_radians().cos() * SLOT_M;
            if w.left == 0 && w.seg < bytes.len() && bytes[w.seg] == 0 {
                break;
            }
        }
        out
    }

    /// The first slot of record `rec` on branch `alt`'s lap, if on it.
    pub fn slot_of(&self, rec: usize, alt: u8) -> Option<u16> {
        self.walk(alt).iter().position(|s| s.rec == rec).map(|p| p as u16)
    }
}

/// The `road` items of a document: (name, its course or the error).
pub fn items(doc: &Document) -> Vec<(String, Result<Course, String>)> {
    doc.items
        .iter()
        .filter_map(|it| match it {
            Item::Stub(s) if s.kind == Kind::Road && s.args.split_whitespace().next() == Some(COURSE) => Some((s.name.clone(), Course::from_lines(&s.lines))),
            _ => None,
        })
        .collect()
}

/// A `road NAME course [LABEL]` item (LABEL: the asm's, `course`).
pub fn stub(name: &str, c: &Course, label: &str) -> StubItem {
    let args = if label == "course" { COURSE.to_string() } else { format!("{COURSE} {label}") };
    StubItem { kind: Kind::Road, name: name.into(), args, lines: c.to_lines() }
}

/// The asm label an item's export writes (its args' second word).
pub fn label_of(st: &StubItem) -> String {
    st.args.split_whitespace().nth(1).unwrap_or("course").to_string()
}

/// games/tideway/gfx/tideway.zxa: the course for the studio's course
/// editor, made from data.asm (the game builds from data.asm).
pub fn tideway_zxa() -> Result<String, String> {
    let c = tideway()?;
    let mut s = String::from(
        "# Tideway (games/tideway): the Kit's course for the studio's course\n\
         # editor (K10). Made by ferrite_games::course::tideway_zxa from the\n\
         # game's data.asm; the game builds from that (the editor's Export\n\
         # writes the same records as asm).\n",
    );
    s += "road tideway course\n";
    for l in c.to_lines() {
        s += &format!("~ {l}\n");
    }
    Ok(s)
}

/// data.asm (a game's course data) assembled alone at $8000, with the
/// Kit's road constants: its bytes (from $8000) and labels.
pub fn assemble_data(asm: &str) -> Result<(Vec<u8>, Vec<(String, u16)>), String> {
    let text = format!("ROAD_TUNNEL equ 1\nROAD_NOLINE equ 2\nROAD_JUMP equ 8\n        org $8000\n{asm}\ndata_end__:\n");
    let a = z80_asm::assemble(&text).map_err(|e| format!("{e:?}"))?;
    let mut mem = vec![0u8; 65536];
    for (at, b) in &a.chunks {
        mem[*at as usize..*at as usize + b.len()].copy_from_slice(b);
    }
    let end = a.symbols.iter().find(|(n, _)| n == "data_end__").map(|s| s.1).unwrap_or(0x8000);
    Ok((mem[0x8000..end as usize].to_vec(), a.symbols.clone()))
}

/// Tideway's course: games/tideway/data.asm's `course`.
pub fn tideway() -> Result<Course, String> {
    let text = std::fs::read_to_string(crate::games_dir().join("tideway/data.asm")).map_err(|e| e.to_string())?;
    let (bytes, syms) = assemble_data(&text)?;
    let at = syms.iter().find(|(n, _)| n == "course").ok_or("no course label")?.1;
    Course::from_memory(at, &syms, &|a| bytes.get((a.wrapping_sub(0x8000)) as usize).copied().unwrap_or(0))
}

/// The preview's machine: maths.asm and road.asm on a flat Z80, the
/// road's tables made, Tideway's patterns, panorama and colours.
fn rig() -> Cpu {
    let a = kit_support::assemble(
        "
scr_hi  equ $5B0D
db_on   equ $5B0F
MX_TRIG equ 0
MX_RECIP equ 0
MX_QSQ  equ $A000
ROAD_TAB equ $B000
ROAD_LUT equ $A400
        org $6000
start:  call mx_init
        ld hl,$9000
        jp road_init
        include \"maths.asm\"
        include \"road.asm\"
code_end:
        assert code_end <= $9000
",
    );
    let mut cpu = Cpu::new(&a);
    cpu.poke(0x9000, 0);
    let rt = cpu.sym("ROAD_TAB");
    cpu.poke(rt + 0x29D, 0xC0);
    cpu.call_sym("start");
    for (p, rows) in crate::tideway::patterns().iter().enumerate() {
        for (r, b) in rows.iter().enumerate() {
            cpu.poke(0x9800 + (p * 8 + r) as u16, *b);
        }
    }
    cpu.cpu.hl = 0x9800;
    cpu.call_sym("road_patterns");
    for (r, row) in crate::tideway::panorama().iter().enumerate() {
        for (i, b) in row.iter().enumerate() {
            cpu.poke(0x9900 + (r * 32 + i) as u16, *b);
        }
    }
    cpu
}

thread_local! {
    static RIG: RefCell<Option<Cpu>> = const { RefCell::new(None) };
}

/// Tideway's colours: the sky, the ground (BRIGHT, blue ink).
pub const SKY: u8 = 0x40 | 5 << 3 | 1;
pub const GROUND: u8 = 0x40 | 6 << 3 | 1;

/// The view at slot `slot` of branch `alt`'s lap (the camera `x` units
/// off the centre, the water at `water`), as the Kit's road_ draws it
/// (road_move, road_refork at the fork, road_project, road_draw,
/// road_sky, road_attrs): a screen's 6,912 bytes, the view's rows
/// (64-175) and their colours; the T-states of project + draw + sky.
pub fn preview(c: &Course, alt: u8, slot: u16, x: i8, water: i16, far: u8) -> Result<(Vec<u8>, u64), String> {
    let bytes = c.to_bytes(0x9000)?;
    if bytes.len() > 0x800 {
        return Err(format!("the course is {} bytes: the preview holds 2048", bytes.len()));
    }
    let mut cpu = RIG.with(|r| r.borrow_mut().get_or_insert_with(rig).clone());
    for (i, b) in bytes.iter().enumerate() {
        cpu.poke(0x9000 + i as u16, *b);
    }
    let rt = cpu.sym("ROAD_TAB");
    cpu.poke(rt + 0x29D, 0xC0);
    cpu.cpu.hl = 0x9000;
    cpu.call_sym("road_init");
    cpu.poke(rt + 0x289, 0x00);
    cpu.poke(rt + 0x28A, 0x99);
    cpu.poke(rt + 0x28B, SKY);
    cpu.poke(rt + 0x28C, GROUND);
    cpu.poke(rt + 0x284, 35);
    cpu.poke(rt + 0x285, 100);
    let mut forked = alt == 0;
    for _ in 0..slot {
        cpu.cpu.hl = 256;
        cpu.call_sym("road_move");
        let at = cpu.word(rt + 0x281);
        if !forked && cpu.peek(rt + (at as u16 & 31) * 8 + 7) != 0 {
            cpu.set_a(1);
            cpu.call_sym("road_refork");
            forked = true;
        }
    }
    cpu.poke(rt + 0x283, x as u8);
    cpu.poke(rt + 0x286, water as u8);
    cpu.poke(rt + 0x287, (water >> 8) as u8);
    cpu.poke(rt + 0x2BD, far.clamp(1, road::SLOTS as u8));
    let mut t = cpu.call_sym("road_project");
    t += cpu.call_sym("road_draw");
    t += cpu.call_sym("road_sky");
    cpu.call_sym("road_attrs");
    let mut scr: Vec<u8> = (0..6912u16).map(|i| cpu.peek(0xC000 + i)).collect();
    for i in 0..6144usize {
        let y = (i >> 5 & 0xC0) | (i >> 8 & 7) | (i >> 2 & 0x38);
        if !(64..176).contains(&y) {
            scr[i] = 0;
        }
    }
    for r in 0..24usize {
        for cx in 0..32 {
            if r < 8 {
                scr[6144 + r * 32 + cx] = SKY;
            } else if r >= 22 {
                scr[6144 + r * 32 + cx] = 0;
            }
        }
    }
    Ok((scr, t))
}
