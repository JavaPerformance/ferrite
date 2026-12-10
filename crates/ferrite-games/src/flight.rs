//! Kit's tools' model (docs/kit/FLIGHT.md §7): the records the flight
//! module reads, as the graphics studio's flight editors edit them, with
//! no UI here (crates/ferrite/src/ui/gfx/flight*.rs is their face).
//!
//! * the world ([`World`]): `wd_poly` islands, strips and bars, `wd_rwy`
//!   runways, `wd_mark` landmarks and plain byte tables, in the groups a
//!   game's data names (`;@ var isles:wd_poly[4]`);
//! * the aircraft ([`Craft`]): the 18-byte `fl_craft` record, with the
//!   f64 model of the same equations ([`Model`]) and the Kit's own
//!   `fl_step` on a flat Z80 ([`Sim`]) for the tuner's curves ([`curves`]);
//! * the panel ([`Panel`]): `pn_inst` records (10 bytes);
//! * the flight recorder ([`Recording`]): replay.asm's `rec_` format
//!   (the seed, runs of controls and elapsed frames), replayed through the
//!   Kit's asm into `fl_state` ([`FlState`], 48 bytes) at every step.
//!
//! Each record set is a studio item (`flight NAME world|craft|panel|rec`,
//! a stub item of zx_assets: its `~` lines are the text below) and goes
//! to and from its bytes exactly.

use std::sync::OnceLock;

use crate::kit_support::{self, Cpu};
use zx_assets::model::{Document, Item, Kind, StubItem};

/// What a flight item holds (its stub's first argument).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    World,
    Craft,
    Panel,
    Rec,
}

impl What {
    pub const ALL: [What; 4] = [What::World, What::Craft, What::Panel, What::Rec];
    pub fn word(self) -> &'static str {
        match self {
            What::World => "world",
            What::Craft => "craft",
            What::Panel => "panel",
            What::Rec => "rec",
        }
    }
    pub fn from_word(w: &str) -> Option<What> {
        What::ALL.into_iter().find(|k| k.word() == w)
    }
}

/// The flight items of a document: (name, what).
pub fn items(doc: &Document) -> Vec<(String, What)> {
    doc.items
        .iter()
        .filter_map(|i| match i {
            Item::Stub(s) if s.kind == Kind::Flight => What::from_word(s.args.split_whitespace().next().unwrap_or("")).map(|w| (s.name.clone(), w)),
            _ => None,
        })
        .collect()
}

/// A flight item's stub.
pub fn stub<'a>(doc: &'a Document, name: &str) -> Option<&'a StubItem> {
    doc.items.iter().find_map(|i| match i {
        Item::Stub(s) if s.kind == Kind::Flight && s.name == name => Some(s),
        _ => None,
    })
}

fn num(w: &str) -> Result<i64, String> {
    let w = w.trim_end_matches(',');
    let r = if let Some(h) = w.strip_prefix("0x").or_else(|| w.strip_prefix('$')) {
        i64::from_str_radix(h, 16)
    } else {
        w.parse::<i64>()
    };
    r.map_err(|_| format!("not a number: {w}"))
}

fn u8_of(w: &str) -> Result<u8, String> {
    let v = num(w)?;
    if (-128..=255).contains(&v) { Ok(v as u8) } else { Err(format!("{w} is not a byte")) }
}

fn u16_of(w: &str) -> Result<u16, String> {
    let v = num(w)?;
    if (-32768..=65535).contains(&v) { Ok(v as u16) } else { Err(format!("{w} is not a word")) }
}

fn w16(out: &mut Vec<u8>, v: u16) {
    out.push(v as u8);
    out.push((v >> 8) as u8);
}

fn r16(b: &[u8], o: usize) -> u16 {
    b[o] as u16 | (b[o + 1] as u16) << 8
}

// ---------------------------------------------------------------------
// The world

/// A ground polygon (`wd_poly`, 32 bytes): its vertex count, pattern
/// ($80 + an attribute: cells with smooth edges), the culling circle's
/// centre and radius (m), and up to 6 vertices (m).
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Poly {
    pub pattern: u8,
    pub cx: u16,
    pub cy: u16,
    pub r: u16,
    pub xy: Vec<(u16, u16)>,
    /// The unused vertex slots' bytes (zero as made; kept as they are).
    pub rest: Vec<u8>,
}

pub const POLY_SIZE: usize = 32;
pub const RWY_SIZE: usize = 8;
pub const MARK_SIZE: usize = 7;

impl Poly {
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut b = vec![self.xy.len() as u8, self.pattern];
        for v in [self.cx, self.cy, self.r] {
            w16(&mut b, v);
        }
        for &(x, y) in &self.xy {
            w16(&mut b, x);
            w16(&mut b, y);
        }
        b.extend(&self.rest);
        b.resize(POLY_SIZE, 0);
        b
    }
    pub fn from_bytes(b: &[u8]) -> Result<Poly, String> {
        let n = b[0] as usize;
        if !(3..=6).contains(&n) {
            return Err(format!("a wd_poly of {n} vertices (3-6)"));
        }
        let xy = (0..n).map(|i| (r16(b, 8 + 4 * i), r16(b, 10 + 4 * i))).collect();
        Ok(Poly { pattern: b[1], cx: r16(b, 2), cy: r16(b, 4), r: r16(b, 6), xy, rest: b[8 + 4 * n..POLY_SIZE].to_vec() })
    }
    /// The circle round the vertices (centre the mean, radius the
    /// farthest vertex plus `margin` m), as the tool sets it.
    pub fn fit_circle(&mut self, margin: u16) {
        if self.xy.is_empty() {
            return;
        }
        let n = self.xy.len() as i64;
        let cx = self.xy.iter().map(|v| v.0 as i64).sum::<i64>() / n;
        let cy = self.xy.iter().map(|v| v.1 as i64).sum::<i64>() / n;
        let r = self.xy.iter().map(|v| (((v.0 as i64 - cx).pow(2) + (v.1 as i64 - cy).pow(2)) as f64).sqrt()).fold(0.0, f64::max);
        self.cx = cx as u16;
        self.cy = cy as u16;
        self.r = r.ceil() as u16 + margin;
    }
    /// Convex, with the vertices in one turning direction?
    pub fn convex(&self) -> bool {
        let n = self.xy.len();
        let mut sign = 0i64;
        for i in 0..n {
            let (a, b, c) = (self.xy[i], self.xy[(i + 1) % n], self.xy[(i + 2) % n]);
            let cross = (b.0 as i64 - a.0 as i64) * (c.1 as i64 - b.1 as i64) - (b.1 as i64 - a.1 as i64) * (c.0 as i64 - b.0 as i64);
            if cross != 0 {
                if sign != 0 && cross.signum() != sign {
                    return false;
                }
                sign = cross.signum();
            }
        }
        true
    }
}

/// A runway (`wd_rwy`, 8 bytes): the threshold (m), the landing
/// direction (256 a turn), the width (m) and length (m).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Rwy {
    pub x: u16,
    pub y: u16,
    pub heading: u8,
    pub width: u8,
    pub length: u16,
}

impl Rwy {
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut b = Vec::new();
        w16(&mut b, self.x);
        w16(&mut b, self.y);
        b.push(self.heading);
        b.push(self.width);
        w16(&mut b, self.length);
        b
    }
    pub fn from_bytes(b: &[u8]) -> Rwy {
        Rwy { x: r16(b, 0), y: r16(b, 2), heading: b[4], width: b[5], length: r16(b, 6) }
    }
    /// The far end (m).
    pub fn end(&self) -> (f64, f64) {
        let a = self.heading as f64 * std::f64::consts::TAU / 256.0;
        (self.x as f64 + self.length as f64 * a.sin(), self.y as f64 + self.length as f64 * a.cos())
    }
}

/// A landmark (`wd_mark`, 7 bytes): its foot (m), height (m), width
/// (1/4 m) and pattern ($80 + an attribute).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Mark {
    pub x: u16,
    pub y: u16,
    pub h: u8,
    pub w: u8,
    pub pattern: u8,
}

impl Mark {
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut b = Vec::new();
        w16(&mut b, self.x);
        w16(&mut b, self.y);
        b.extend([self.h, self.w, self.pattern]);
        b
    }
    pub fn from_bytes(b: &[u8]) -> Mark {
        Mark { x: r16(b, 0), y: r16(b, 2), h: b[4], w: b[5], pattern: b[6] }
    }
}

/// A group's records.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Recs {
    Poly(Vec<Poly>),
    Rwy(Vec<Rwy>),
    Mark(Vec<Mark>),
    Bytes(Vec<u8>),
}

impl Recs {
    pub fn word(&self) -> &'static str {
        match self {
            Recs::Poly(_) => "poly",
            Recs::Rwy(_) => "rwy",
            Recs::Mark(_) => "mark",
            Recs::Bytes(_) => "byte",
        }
    }
    /// The record type's name in the Kit (`;@ var name:TYPE[N]`).
    pub fn kit_type(&self) -> &'static str {
        match self {
            Recs::Poly(_) => "wd_poly",
            Recs::Rwy(_) => "wd_rwy",
            Recs::Mark(_) => "wd_mark",
            Recs::Bytes(_) => "u8",
        }
    }
    pub fn len(&self) -> usize {
        match self {
            Recs::Poly(v) => v.len(),
            Recs::Rwy(v) => v.len(),
            Recs::Mark(v) => v.len(),
            Recs::Bytes(v) => v.len(),
        }
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    pub fn to_bytes(&self) -> Vec<u8> {
        match self {
            Recs::Poly(v) => v.iter().flat_map(|p| p.to_bytes()).collect(),
            Recs::Rwy(v) => v.iter().flat_map(|p| p.to_bytes()).collect(),
            Recs::Mark(v) => v.iter().flat_map(|p| p.to_bytes()).collect(),
            Recs::Bytes(v) => v.clone(),
        }
    }
    /// `n` records of the Kit type `ty` from bytes.
    pub fn from_bytes(ty: &str, b: &[u8], n: usize) -> Result<Recs, String> {
        let need = |size: usize| if b.len() < size * n { Err(format!("{n} x {ty} need {} bytes, {} given", size * n, b.len())) } else { Ok(()) };
        Ok(match ty {
            "wd_poly" => {
                need(POLY_SIZE)?;
                Recs::Poly(b.chunks(POLY_SIZE).take(n).map(Poly::from_bytes).collect::<Result<_, _>>()?)
            }
            "wd_rwy" => {
                need(RWY_SIZE)?;
                Recs::Rwy(b.chunks(RWY_SIZE).take(n).map(Rwy::from_bytes).collect())
            }
            "wd_mark" => {
                need(MARK_SIZE)?;
                Recs::Mark(b.chunks(MARK_SIZE).take(n).map(Mark::from_bytes).collect())
            }
            "u8" => {
                need(1)?;
                Recs::Bytes(b[..n].to_vec())
            }
            _ => return Err(format!("{ty}: not a world record (wd_poly, wd_rwy, wd_mark, u8)")),
        })
    }
}

/// A named group of records (an asm label: `isles:`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    pub name: String,
    pub recs: Recs,
}

/// The world: its groups in their order.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct World {
    pub groups: Vec<Group>,
}

/// `;@ var name:TYPE[N]` lines of an asm source: (name, type, N).
pub fn var_lines(asm: &str) -> Vec<(String, String, usize)> {
    asm.lines()
        .filter_map(|l| {
            let rest = l.trim().strip_prefix(";@ var ")?;
            let (name, ty) = rest.split_once(':')?;
            let ty = ty.split_whitespace().next()?;
            let (t, n) = match ty.split_once('[') {
                Some((t, n)) => (t, n.trim_end_matches(']').parse().ok()?),
                None => (ty, 1),
            };
            Some((name.trim().to_string(), t.to_string(), n))
        })
        .collect()
}

impl World {
    /// The world's groups out of an assembled program: every `;@ var` of
    /// a world record type (wd_poly, wd_rwy, wd_mark; u8 tables named
    /// `*_isle` with them), read at its label.
    pub fn from_memory(vars: &[(String, String, usize)], symbols: &[(String, u16)], peek: &dyn Fn(u16) -> u8) -> Result<World, String> {
        let mut groups = Vec::new();
        for (name, ty, n) in vars {
            let world_type = matches!(ty.as_str(), "wd_poly" | "wd_rwy" | "wd_mark") || (ty == "u8" && name.ends_with("_isle"));
            if !world_type {
                continue;
            }
            let at = symbols.iter().find(|(s, _)| s == name).ok_or_else(|| format!("no label {name}"))?.1;
            let size = match ty.as_str() {
                "wd_poly" => POLY_SIZE,
                "wd_rwy" => RWY_SIZE,
                "wd_mark" => MARK_SIZE,
                _ => 1,
            };
            let bytes: Vec<u8> = (0..(size * n) as u16).map(|i| peek(at.wrapping_add(i))).collect();
            groups.push(Group { name: name.clone(), recs: Recs::from_bytes(ty, &bytes, *n)? });
        }
        Ok(World { groups })
    }

    pub fn group(&self, name: &str) -> Option<&Group> {
        self.groups.iter().find(|g| g.name == name)
    }

    /// The bytes of every group, in order.
    pub fn to_bytes(&self) -> Vec<u8> {
        self.groups.iter().flat_map(|g| g.recs.to_bytes()).collect()
    }

    /// The asm data (labels, `db`/`dw` lines), as gen/world.asm is.
    pub fn to_asm(&self) -> String {
        let mut s = String::from("; the world (the studio's world editor; ferrite_games::flight)\n");
        for g in &self.groups {
            s += &format!("{}:\n", g.name);
            match &g.recs {
                Recs::Poly(v) => {
                    for p in v {
                        let b = p.to_bytes();
                        s += &format!("        db {}, {}\n", b[0], b[1]);
                        let words: Vec<String> = (0..15).map(|i| r16(&b, 2 + 2 * i).to_string()).collect();
                        s += &format!("        dw {}\n", words[..3].join(", "));
                        s += &format!("        dw {}\n", words[3..].join(", "));
                    }
                }
                Recs::Rwy(v) => {
                    for r in v {
                        s += &format!("        dw {}, {}\n        db {}, {}\n        dw {}\n", r.x, r.y, r.heading, r.width, r.length);
                    }
                }
                Recs::Mark(v) => {
                    for m in v {
                        s += &format!("        dw {}, {}\n        db {}, {}, {}\n", m.x, m.y, m.h, m.w, m.pattern);
                    }
                }
                Recs::Bytes(v) => {
                    for b in v {
                        s += &format!("        db {b}\n");
                    }
                }
            }
        }
        s
    }

    /// The stub's lines: `poly GROUP pattern cx cy r x y x y ...`,
    /// `rwy GROUP x y heading width length`, `mark GROUP x y h w pattern`,
    /// `byte GROUP v`.
    pub fn to_lines(&self) -> Vec<String> {
        let mut out = Vec::new();
        for g in &self.groups {
            let n = &g.name;
            match &g.recs {
                Recs::Poly(v) => {
                    for p in v {
                        let mut l = format!("poly {n} 0x{:02X} {} {} {}", p.pattern, p.cx, p.cy, p.r);
                        for (x, y) in &p.xy {
                            l += &format!(" {x} {y}");
                        }
                        if p.rest.iter().any(|&b| b != 0) {
                            l += " rest";
                            for b in &p.rest {
                                l += &format!(" {b}");
                            }
                        }
                        out.push(l);
                    }
                }
                Recs::Rwy(v) => out.extend(v.iter().map(|r| format!("rwy {n} {} {} {} {} {}", r.x, r.y, r.heading, r.width, r.length))),
                Recs::Mark(v) => out.extend(v.iter().map(|m| format!("mark {n} {} {} {} {} 0x{:02X}", m.x, m.y, m.h, m.w, m.pattern))),
                Recs::Bytes(v) => out.extend(v.iter().map(|b| format!("byte {n} {b}"))),
            }
            if g.recs.is_empty() {
                out.push(format!("{} {n}", g.recs.word()));
            }
        }
        out
    }

    pub fn from_lines(lines: &[String]) -> Result<World, String> {
        let mut w = World::default();
        for (i, l) in lines.iter().enumerate() {
            let e = |m: String| format!("line {}: {m}", i + 1);
            let t: Vec<&str> = l.split_whitespace().collect();
            if t.len() < 2 {
                continue;
            }
            let name = t[1].to_string();
            let empty = match t[0] {
                "poly" => Recs::Poly(Vec::new()),
                "rwy" => Recs::Rwy(Vec::new()),
                "mark" => Recs::Mark(Vec::new()),
                "byte" => Recs::Bytes(Vec::new()),
                other => return Err(e(format!("unknown record {other}"))),
            };
            if w.group(&name).is_none() {
                w.groups.push(Group { name: name.clone(), recs: empty });
            }
            let g = w.groups.iter_mut().find(|g| g.name == name).unwrap();
            let a = &t[2..];
            if a.is_empty() {
                continue;
            }
            match &mut g.recs {
                Recs::Poly(v) => {
                    let (verts, rest) = match a.iter().position(|w| *w == "rest") {
                        Some(k) => (&a[..k], a[k + 1..].iter().map(|w| u8_of(w)).collect::<Result<Vec<u8>, _>>().map_err(e)?),
                        None => (a, Vec::new()),
                    };
                    if verts.len() < 4 || (verts.len() - 4) % 2 != 0 {
                        return Err(e("poly: pattern cx cy r then x y pairs".into()));
                    }
                    let xy: Vec<(u16, u16)> = verts[4..].chunks(2).map(|c| Ok((u16_of(c[0])?, u16_of(c[1])?))).collect::<Result<_, String>>().map_err(e)?;
                    if !(3..=6).contains(&xy.len()) {
                        return Err(e(format!("poly: {} vertices (3-6)", xy.len())));
                    }
                    let mut rest = rest;
                    if rest.is_empty() {
                        rest = vec![0; POLY_SIZE - 8 - 4 * xy.len()];
                    }
                    v.push(Poly { pattern: u8_of(verts[0]).map_err(e)?, cx: u16_of(verts[1]).map_err(e)?, cy: u16_of(verts[2]).map_err(e)?, r: u16_of(verts[3]).map_err(e)?, xy, rest });
                }
                Recs::Rwy(v) => {
                    if a.len() != 5 {
                        return Err(e("rwy: x y heading width length".into()));
                    }
                    v.push(Rwy { x: u16_of(a[0]).map_err(e)?, y: u16_of(a[1]).map_err(e)?, heading: u8_of(a[2]).map_err(e)?, width: u8_of(a[3]).map_err(e)?, length: u16_of(a[4]).map_err(e)? });
                }
                Recs::Mark(v) => {
                    if a.len() != 5 {
                        return Err(e("mark: x y h w pattern".into()));
                    }
                    v.push(Mark { x: u16_of(a[0]).map_err(e)?, y: u16_of(a[1]).map_err(e)?, h: u8_of(a[2]).map_err(e)?, w: u8_of(a[3]).map_err(e)?, pattern: u8_of(a[4]).map_err(e)? });
                }
                Recs::Bytes(v) => v.push(u8_of(a[0]).map_err(e)?),
            }
        }
        Ok(w)
    }

    /// The world's extent (m): min x, min y, max x, max y.
    pub fn bounds(&self) -> (f64, f64, f64, f64) {
        let mut b = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
        let mut add = |x: f64, y: f64| {
            b.0 = b.0.min(x);
            b.1 = b.1.min(y);
            b.2 = b.2.max(x);
            b.3 = b.3.max(y);
        };
        for g in &self.groups {
            match &g.recs {
                Recs::Poly(v) => v.iter().flat_map(|p| &p.xy).for_each(|&(x, y)| add(x as f64, y as f64)),
                Recs::Rwy(v) => v.iter().for_each(|r| add(r.x as f64, r.y as f64)),
                Recs::Mark(v) => v.iter().for_each(|m| add(m.x as f64, m.y as f64)),
                Recs::Bytes(_) => {}
            }
        }
        if b.0 > b.2 { (0.0, 0.0, 1000.0, 1000.0) } else { b }
    }

    /// Checks: polygons convex with 3-6 vertices and inside their circle;
    /// each line a finding.
    pub fn checks(&self) -> Vec<String> {
        let mut out = Vec::new();
        for g in &self.groups {
            if let Recs::Poly(v) = &g.recs {
                for (i, p) in v.iter().enumerate() {
                    if !p.convex() {
                        out.push(format!("{}[{i}]: not convex (wd_ground draws convex polygons: split it)", g.name));
                    }
                    let far = p.xy.iter().map(|&(x, y)| ((x as f64 - p.cx as f64).powi(2) + (y as f64 - p.cy as f64).powi(2)).sqrt()).fold(0.0, f64::max);
                    if far > p.r as f64 {
                        out.push(format!("{}[{i}]: a vertex {far:.0} m from the centre, outside the circle ({} m): culled too soon", g.name, p.r));
                    }
                }
            }
        }
        out
    }
}

// ---------------------------------------------------------------------
// The aircraft

/// fl_craft's fields, in order (games/kit/flight.asm's `;@ struct`).
pub const CRAFT_FIELDS: [(&str, &str); 18] = [
    ("kind", "0 fixed-wing"),
    ("kl", "lift per unit CL and (V/16)^2, /256"),
    ("cl0", "CL at alpha 0, /256"),
    ("cla", "CL per alpha unit (1.4 deg), /256"),
    ("a_stall", "the stalling alpha (units of 1.4 deg)"),
    ("cd0", "drag at CL 0, /256"),
    ("k", "induced drag per CL^2, /256"),
    ("tw0", "thrust/weight at rest, full throttle, /256"),
    ("tw1", "thrust lost per V/16, /256"),
    ("p_rate", "pitch rate of the controls"),
    ("r_rate", "roll rate"),
    ("bank", "the bank the stick commands"),
    ("mu_roll", "rolling friction, /256"),
    ("mu_brake", "braking friction, /256"),
    ("v_rot", "rotation speed (m/s)"),
    ("land_vs", "the sink a touchdown may have (0.1 m/s)"),
    ("land_bank", "the bank a touchdown may have"),
    ("eye", "the eye's height over the wheels (m)"),
];

/// The 18-byte `fl_craft` record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Craft(pub [u8; 18]);

impl Craft {
    pub fn to_lines(&self) -> Vec<String> {
        vec![CRAFT_FIELDS.iter().zip(self.0).map(|((n, _), v)| format!("{n} {v}")).collect::<Vec<_>>().join(" ")]
    }
    pub fn from_lines(lines: &[String]) -> Result<Craft, String> {
        let words: Vec<&str> = lines.iter().flat_map(|l| l.split_whitespace()).collect();
        let mut b = [0u8; 18];
        let mut seen = [false; 18];
        for p in words.chunks(2) {
            let [n, v] = p else { return Err(format!("{}: a field without a value", p[0])) };
            let i = CRAFT_FIELDS.iter().position(|(f, _)| f == n).ok_or_else(|| format!("{n}: not an fl_craft field"))?;
            b[i] = u8_of(v)?;
            seen[i] = true;
        }
        if let Some(i) = seen.iter().position(|s| !s) {
            return Err(format!("fl_craft: {} is missing", CRAFT_FIELDS[i].0));
        }
        Ok(Craft(b))
    }
    pub fn to_asm(&self, label: &str) -> String {
        format!("{label}:  db {}\n", self.0.iter().map(|b| b.to_string()).collect::<Vec<_>>().join(", "))
    }
}

// ---------------------------------------------------------------------
// The panel

/// A `pn_inst` (10 bytes): kind, column, row, width (cells), ink (the
/// lit colour), off (the unlit), and what each screen shows (FFFF: drawn
/// again).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Inst {
    pub name: String,
    pub kind: u8,
    pub col: u8,
    pub row: u8,
    pub width: u8,
    pub ink: u8,
    pub off: u8,
    pub shown: [u16; 2],
    /// What it shows (a word for the preview and the cost: digits, bar,
    /// light, tape).
    pub show: String,
}

pub const INST_SIZE: usize = 10;

impl Inst {
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut b = vec![self.kind, self.col, self.row, self.width, self.ink, self.off];
        w16(&mut b, self.shown[0]);
        w16(&mut b, self.shown[1]);
        b
    }
    pub fn from_bytes(name: &str, show: &str, b: &[u8]) -> Inst {
        Inst { name: name.into(), kind: b[0], col: b[1], row: b[2], width: b[3], ink: b[4], off: b[5], shown: [r16(b, 6), r16(b, 8)], show: show.into() }
    }
    /// The panel routine's cost a call (T), changed and unchanged
    /// (panel.asm's `;@ cost` lines).
    pub fn cost(&self) -> (u32, u32) {
        let w = self.width as u32;
        match self.show.as_str() {
            "bar" => (150 + 120 * w, 90),
            "light" => (120 + 30 * w, 120 + 30 * w),
            "tape" => (300 + 450 * w, 90),
            _ => (200 + 480 * w, 90),
        }
    }
}

/// A panel: its instruments.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Panel {
    pub insts: Vec<Inst>,
}

impl Panel {
    pub fn to_bytes(&self) -> Vec<u8> {
        self.insts.iter().flat_map(|i| i.to_bytes()).collect()
    }
    /// `inst NAME SHOW kind col row width ink off shown0 shown1`
    pub fn to_lines(&self) -> Vec<String> {
        self.insts
            .iter()
            .map(|i| format!("inst {} {} {} {} {} {} 0x{:02X} 0x{:02X} 0x{:04X} 0x{:04X}", i.name, i.show, i.kind, i.col, i.row, i.width, i.ink, i.off, i.shown[0], i.shown[1]))
            .collect()
    }
    pub fn from_lines(lines: &[String]) -> Result<Panel, String> {
        let mut p = Panel::default();
        for l in lines {
            let t: Vec<&str> = l.split_whitespace().collect();
            if t.first() != Some(&"inst") {
                continue;
            }
            if t.len() != 11 {
                return Err(format!("{l}: inst NAME SHOW kind col row width ink off shown0 shown1"));
            }
            let mut b = Vec::new();
            for w in &t[3..9] {
                b.push(u8_of(w)?);
            }
            for w in &t[9..11] {
                w16(&mut b, u16_of(w)?);
            }
            p.insts.push(Inst::from_bytes(t[1], t[2], &b));
        }
        Ok(p)
    }
    pub fn to_asm(&self) -> String {
        let mut s = String::from("; the panel (the studio's panel layout tool; ferrite_games::flight): pn_inst records\n");
        for i in &self.insts {
            s += &format!("p_{}:   db {}, {}, {}, {}, ${:02X}, ${:02X}\n        dw ${:04X}, ${:04X}\n", i.name, i.kind, i.col, i.row, i.width, i.ink, i.off, i.shown[0], i.shown[1]);
        }
        s
    }
    /// The panel's cost an update (T): every instrument changed, and none.
    pub fn cost(&self) -> (u32, u32) {
        self.insts.iter().fold((0, 0), |(a, b), i| (a + i.cost().0, b + i.cost().1))
    }
    /// Overlaps and cells off the screen.
    pub fn checks(&self) -> Vec<String> {
        let mut out = Vec::new();
        for (k, a) in self.insts.iter().enumerate() {
            if a.col as u16 + a.width as u16 > 32 || a.row > 23 {
                out.push(format!("{}: off the screen", a.name));
            }
            for b in &self.insts[k + 1..] {
                if a.row == b.row && a.col < b.col + b.width && b.col < a.col + a.width {
                    out.push(format!("{} and {} overlap on row {}", a.name, b.name, a.row));
                }
            }
        }
        out
    }
}

/// Glyph planes from a gen/glyphs.asm (line n of glyph g at
/// glyphs + n * 256 + g): the 2,048 bytes the Kit's GLYPHS points at.
pub fn glyph_planes(asm: &str) -> Result<Vec<u8>, String> {
    let a = z80_asm::assemble(&format!("        org $F800\n{asm}"))
        .map_err(|e| e.first().map_or("glyphs: assembly failed".to_string(), |e| format!("glyphs, line {}: {}", e.line, e.message)))?;
    let mut out = vec![0u8; 2048];
    for (at, b) in &a.chunks {
        for (i, x) in b.iter().enumerate() {
            if let Some(o) = (*at as usize + i).checked_sub(0xF800).filter(|&o| o < 2048) {
                out[o] = *x;
            }
        }
    }
    Ok(out)
}

/// The panel as the Kit's own pn_ routines draw it (games/kit/panel.asm
/// on kit_support's flat Z80, screen 0, cleared): each instrument reset, then
/// drawn with its value: digits the u16, a bar, light or tape the low
/// byte (a tape reads `strip`, at most 256 bytes). The screen's 6,912
/// bytes. `glyphs`: the 2,048 bytes of glyph planes (`glyph_planes`).
pub fn panel_screen(panel: &Panel, values: &[u16], glyphs: &[u8], strip: &[u8]) -> Vec<u8> {
    const INSTS: u16 = 0xBA00;
    const STRIP: u16 = 0xB900;
    static A: OnceLock<z80_asm::Assembly> = OnceLock::new();
    let a = A.get_or_init(|| {
        kit_support::assemble(
            "
frames  equ $5B00
scr_hi  equ $5B0D
GLYPHS  equ $F800
MX_QSQ  equ $A000
MX_SIN  equ $A400
        org $6400
start:  jp mx_init
        include \"maths.asm\"
        include \"screen.asm\"
        include \"panel.asm\"
code_end:
        assert code_end <= MX_QSQ
",
        )
    });
    let mut cpu = Cpu::new(a);
    cpu.call_sym("start");
    for (i, b) in glyphs.iter().take(2048).enumerate() {
        cpu.poke(0xF800 + i as u16, *b);
    }
    for (i, b) in strip.iter().take(256).enumerate() {
        cpu.poke(STRIP + i as u16, *b);
    }
    for a in 0x4000..0x5B00u16 {
        cpu.poke(a, 0);
    }
    cpu.poke(0x5B0D, 0x40);
    for (k, inst) in panel.insts.iter().enumerate().take(48) {
        let at = INSTS + (k * INST_SIZE) as u16;
        for (i, b) in inst.to_bytes().iter().enumerate() {
            cpu.poke(at + i as u16, *b);
        }
        cpu.cpu.hl = at;
        cpu.call_sym("pn_reset");
        let v = values.get(k).copied().unwrap_or(0);
        cpu.cpu.hl = at;
        match inst.show.as_str() {
            "bar" => {
                cpu.set_a(v as u8);
                cpu.call_sym("pn_bar");
            }
            "light" => {
                cpu.set_a(v as u8);
                cpu.call_sym("pn_light");
            }
            "tape" => {
                cpu.set_a(v as u8);
                cpu.cpu.de = STRIP;
                cpu.call_sym("pn_tape");
            }
            _ => {
                cpu.cpu.de = v;
                cpu.call_sym("pn_digits");
            }
        }
    }
    (0x4000..0x5B00u16).map(|a| cpu.peek(a)).collect()
}

/// Sample values for a panel's preview, `t` from 0 to 1 sweeping each
/// instrument's range: digits up to their width's largest number, bars
/// and tapes 0-255, lights on in the second half.
pub fn sweep_values(panel: &Panel, t: f64) -> Vec<u16> {
    let t = t.clamp(0.0, 1.0);
    panel
        .insts
        .iter()
        .map(|i| match i.show.as_str() {
            "bar" | "tape" => (t * 255.0).round() as u16,
            "light" => (t >= 0.5) as u16,
            _ => (t * (10f64.powi(i.width.min(4) as i32) - 1.0)).round() as u16,
        })
        .collect()
}

// ---------------------------------------------------------------------
// fl_state and the recorder

/// `fl_state` (48 bytes), decoded: positions in m, speeds in m/s, angles
/// in degrees; `raw` keeps the bytes (the round trip is exact).
#[derive(Clone, Debug, PartialEq)]
pub struct FlState {
    pub raw: [u8; 48],
}

impl FlState {
    pub fn from_bytes(b: &[u8]) -> FlState {
        let mut raw = [0u8; 48];
        raw.copy_from_slice(&b[..48]);
        FlState { raw }
    }
    pub fn to_bytes(&self) -> Vec<u8> {
        self.raw.to_vec()
    }
    fn u24(&self, o: usize) -> f64 {
        (self.raw[o] as u32 | (self.raw[o + 1] as u32) << 8 | (self.raw[o + 2] as u32) << 16) as f64 / 256.0
    }
    fn w(&self, o: usize) -> u16 {
        r16(&self.raw, o)
    }
    pub fn x(&self) -> f64 {
        self.u24(0)
    }
    pub fn y(&self) -> f64 {
        self.u24(3)
    }
    pub fn h(&self) -> f64 {
        self.u24(6)
    }
    pub fn v(&self) -> f64 {
        self.w(9) as f64 / 256.0
    }
    pub fn gam(&self) -> f64 {
        self.w(11) as i16 as f64 * 360.0 / 65536.0
    }
    pub fn psi(&self) -> f64 {
        self.w(13) as f64 * 360.0 / 65536.0
    }
    pub fn phi(&self) -> f64 {
        self.w(15) as i16 as f64 * 360.0 / 65536.0
    }
    pub fn the(&self) -> f64 {
        self.w(17) as i16 as f64 * 360.0 / 65536.0
    }
    pub fn thr(&self) -> u8 {
        self.raw[25]
    }
    pub fn flags(&self) -> u8 {
        self.raw[31]
    }
    pub fn steps(&self) -> u16 {
        self.w(32)
    }
    pub fn trip(&self) -> f64 {
        self.u24(41)
    }
    pub fn events(&self) -> u8 {
        self.raw[44]
    }
    /// (name, value) of the fields shown, in order.
    pub fn fields(&self) -> Vec<(&'static str, String)> {
        vec![
            ("x", format!("{:.1} m", self.x())),
            ("y", format!("{:.1} m", self.y())),
            ("h", format!("{:.1} m", self.h())),
            ("v", format!("{:.1} m/s ({:.0} kt)", self.v(), self.v() * 1.944)),
            ("path (gam)", format!("{:.1} deg", self.gam())),
            ("heading (psi)", format!("{:.1} deg", self.psi())),
            ("bank (phi)", format!("{:.1} deg", self.phi())),
            ("pitch (the)", format!("{:.1} deg", self.the())),
            ("throttle", format!("{}", self.thr())),
            ("flags", format!("{:08b} (ground 1, stall 2, crash 4)", self.flags())),
            ("steps", format!("{}", self.steps())),
            ("trip", format!("{:.0} m", self.trip())),
            ("events", format!("{:08b}", self.events())),
        ]
    }
}

/// A recording (replay.asm's format): the random seed, then runs of
/// (count, in_now | (elapsed - 1) << 5); a count of 0 ends it.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Recording {
    pub seed: u16,
    pub runs: Vec<(u8, u8)>,
}

impl Recording {
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut b = Vec::new();
        w16(&mut b, self.seed);
        for &(n, v) in &self.runs {
            b.push(n);
            b.push(v);
        }
        b.push(0);
        b
    }
    pub fn from_bytes(b: &[u8]) -> Result<Recording, String> {
        if b.len() < 3 {
            return Err("a recording is at least 3 bytes".into());
        }
        let mut r = Recording { seed: r16(b, 0), runs: Vec::new() };
        let mut i = 2;
        loop {
            match b.get(i) {
                None => return Err("the recording has no end (a count of 0)".into()),
                Some(0) => return Ok(r),
                Some(&n) => {
                    let v = *b.get(i + 1).ok_or("a run without its byte")?;
                    r.runs.push((n, v));
                    i += 2;
                }
            }
        }
    }
    /// The updates: (in_now, elapsed frames).
    pub fn updates(&self) -> Vec<(u8, u8)> {
        self.runs.iter().flat_map(|&(n, v)| std::iter::repeat_n((v & 0x1F, (v >> 5) + 1), n as usize)).collect()
    }
    /// From updates (in_now, elapsed 1-8).
    pub fn from_updates(seed: u16, ups: &[(u8, u8)]) -> Recording {
        let mut r = Recording { seed, runs: Vec::new() };
        for &(now, el) in ups {
            let b = (now & 0x1F) | (el.clamp(1, 8) - 1) << 5;
            match r.runs.last_mut() {
                Some((n, last)) if *last == b && *n < 255 => *n += 1,
                _ => r.runs.push((1, b)),
            }
        }
        r
    }
    /// `seed 0x1234` and `runs N:0xBB ...` (16 a line).
    pub fn to_lines(&self) -> Vec<String> {
        let mut out = vec![format!("seed 0x{:04X}", self.seed)];
        for c in self.runs.chunks(16) {
            out.push(format!("runs {}", c.iter().map(|(n, v)| format!("{n}:0x{v:02X}")).collect::<Vec<_>>().join(" ")));
        }
        out
    }
    pub fn from_lines(lines: &[String]) -> Result<Recording, String> {
        let mut r = Recording::default();
        for l in lines {
            let mut t = l.split_whitespace();
            match t.next() {
                Some("seed") => r.seed = u16_of(t.next().ok_or("seed: a value")?)?,
                Some("runs") => {
                    for w in t {
                        let (n, v) = w.split_once(':').ok_or_else(|| format!("{w}: COUNT:BYTE"))?;
                        let n = u8_of(n)?;
                        if n == 0 {
                            return Err("a run of 0 updates".into());
                        }
                        r.runs.push((n, u8_of(v)?));
                    }
                }
                _ => {}
            }
        }
        Ok(r)
    }
}

// ---------------------------------------------------------------------
// The Kit's flight model on a flat Z80

const STATE: u16 = 0xBC00;
const CRAFT: u16 = 0xBC40;

fn assembly() -> &'static z80_asm::Assembly {
    static A: OnceLock<z80_asm::Assembly> = OnceLock::new();
    A.get_or_init(|| {
        kit_support::assemble(
            "
frames  equ $5B00
scr_hi  equ $5B0D
MX_QSQ  equ $A000
MX_SIN  equ $A400
GX_TAB  equ $A800
SD_VARS equ $AD00
SD_ROWS equ $AE00
SD_TRIG equ $B600
FL_VARS equ $B800
WD_VARS equ $B900
        org $6400
start:  jp mx_init
        include \"maths.asm\"
        include \"pixel.asm\"
        include \"solid.asm\"
        include \"cells.asm\"
        include \"flight.asm\"
        include \"world.asm\"
code_end:
        assert code_end <= MX_QSQ
",
        )
    })
}

/// fl_ on a flat Z80: the Kit's own code (games/kit/flight.asm).
pub struct Sim {
    pub cpu: Cpu,
}

impl Sim {
    /// fl_init with the craft: on the ground at 0, 0.
    pub fn new(craft: &Craft) -> Sim {
        let mut cpu = Cpu::new(assembly());
        cpu.call_sym("start");
        for (i, b) in craft.0.iter().enumerate() {
            cpu.poke(CRAFT + i as u16, *b);
        }
        cpu.cpu.ix = STATE;
        cpu.cpu.hl = CRAFT;
        cpu.call_sym("fl_init");
        Sim { cpu }
    }
    pub fn state(&self) -> FlState {
        FlState::from_bytes(&(0..48).map(|i| self.cpu.peek(STATE + i)).collect::<Vec<_>>())
    }
    pub fn set24(&mut self, off: u16, v: f64) {
        let n = (v * 256.0).round() as i32;
        for i in 0..3 {
            self.cpu.poke(STATE + off + i, (n >> (8 * i)) as u8);
        }
    }
    pub fn setw(&mut self, off: u16, v: i32) {
        self.cpu.poke(STATE + off, v as u8);
        self.cpu.poke(STATE + off + 1, (v >> 8) as u8);
    }
    /// Airborne at h (m), V (m/s), pitch (deg), throttle; on the ground
    /// when h is 0.
    pub fn fly(&mut self, h: f64, v: f64, the: f64, thr: u8) {
        self.set24(6, h);
        self.setw(9, (v * 256.0) as i32);
        self.setw(17, (the * 65536.0 / 360.0).round() as i32);
        self.cpu.poke(STATE + 25, thr);
        self.cpu.poke(STATE + 31, if h > 0.0 { 0 } else { 1 });
    }
    pub fn controls(&mut self, now: u8, new: u8) {
        self.cpu.cpu.ix = STATE;
        self.cpu.set_a(now);
        self.cpu.cpu.de = new as u16;
        self.cpu.call_sym("fl_controls");
    }
    /// One step (1/25 s): the events.
    pub fn step(&mut self, keys: u8) -> u8 {
        self.controls(keys, 0);
        self.cpu.cpu.ix = STATE;
        self.cpu.call_sym("fl_step");
        self.cpu.a()
    }
    /// fl_run with `el` frames: the events.
    pub fn run(&mut self, el: u8) -> u8 {
        self.cpu.cpu.ix = STATE;
        self.cpu.set_a(el);
        self.cpu.call_sym("fl_run");
        self.cpu.a()
    }
}

/// A recording replayed through the Kit's flight model, from fl_init at
/// (x, y) on the ground: fl_state after every physics step (fl_run a
/// frame at a time: the same flight for any pattern of frames), and the
/// updates' first steps.
pub fn replay(craft: &Craft, rec: &Recording, x: u16, y: u16, max_steps: usize) -> (Vec<FlState>, Vec<usize>) {
    let mut s = Sim::new(craft);
    for (o, m) in [(0u16, x), (3, y)] {
        s.cpu.poke(STATE + o + 1, m as u8);
        s.cpu.poke(STATE + o + 2, (m >> 8) as u8);
    }
    let (mut out, mut starts) = (Vec::new(), Vec::new());
    let mut prev = 0u8;
    for (now, el) in rec.updates() {
        starts.push(out.len());
        s.controls(now, now & !prev);
        prev = now;
        for _ in 0..el {
            let s0 = s.state().steps();
            s.run(1);
            if s.state().steps() != s0 {
                out.push(s.state());
            }
        }
        if out.len() >= max_steps {
            break;
        }
    }
    (out, starts)
}

// ---------------------------------------------------------------------
// The f64 model (the same equations: FLIGHT.md §4.5; tests flight_kit_flight.rs)

pub const RIGHT: u8 = 1;
pub const LEFT: u8 = 2;
pub const DOWN: u8 = 4;
pub const UP: u8 = 8;
pub const FIRE: u8 = 16;
const RAD: f64 = 2.0 * std::f64::consts::PI / 65536.0;

/// What both models report a step.
#[derive(Clone, Copy, Debug, Default)]
pub struct Obs {
    pub v: f64,
    pub gam: f64,
    pub psi: f64,
    pub h: f64,
    pub trip: f64,
    pub ground: bool,
}

impl FlState {
    pub fn obs(&self) -> Obs {
        let t = self.raw[41] as i32 | (self.raw[42] as i32) << 8 | (self.raw[43] as i8 as i32) << 16;
        Obs { v: self.v(), gam: self.gam(), psi: self.psi(), h: self.u24(6), trip: (t as f64 / 256.0).rem_euclid(65536.0), ground: self.flags() & 1 != 0 }
    }
}

/// The f64 model of fl_step's equations.
pub struct Model {
    pub c: [u8; 18],
    pub v: f64,
    pub gam: f64,
    pub psi: f64,
    pub phi: f64,
    pub the: f64,
    pub h: f64,
    pub trip: f64,
    pub thr: f64,
    pub ground: bool,
}

impl Model {
    pub fn new(craft: &Craft, h: f64, v: f64, the: f64, thr: u8) -> Model {
        Model { c: craft.0, v, gam: 0.0, psi: 0.0, phi: 0.0, the: (the * 65536.0 / 360.0).round() * RAD, h, trip: 0.0, thr: thr as f64, ground: h <= 0.0 }
    }
    pub fn alpha_units(&self) -> f64 {
        (self.the - self.gam) / RAD / 256.0
    }
    pub fn step(&mut self, keys: u8) -> u8 {
        let c = self.c;
        let (g, dt) = (9.81, 0.04);
        let sr = (keys & RIGHT != 0) as i32 - (keys & LEFT != 0) as i32;
        let (mut sp, mut brakes) = (0, false);
        if keys & FIRE != 0 {
            if keys & UP != 0 {
                self.thr = (self.thr + 4.0).min(255.0);
            }
            if keys & DOWN != 0 {
                self.thr = (self.thr - 4.0).max(0.0);
            }
            brakes = keys & (UP | DOWN) == 0;
        } else {
            sp = (keys & DOWN != 0) as i32 - (keys & UP != 0) as i32;
        }
        let mut ev = 0;
        let target = if self.ground {
            if sr != 0 && self.v >= 2.0 {
                self.psi += sr as f64 * c[10] as f64 * 2.0 * RAD;
            }
            0.0
        } else {
            sr as f64 * c[11] as f64 * 256.0 * RAD
        };
        let rate = c[10] as f64 * 4.0 * RAD;
        self.phi = if (self.phi - target).abs() <= rate { target } else { self.phi - rate * (self.phi - target).signum() };
        self.the += sp as f64 * c[9] as f64 * 4.0 * RAD;
        let (lo, hi) = if self.ground { (0.0, 2731.0 * RAD) } else { (-5461.0 * RAD, 5461.0 * RAD) };
        self.the = self.the.clamp(lo, hi);
        let alpha = (self.the - self.gam).clamp(-3641.0 * RAD, 5461.0 * RAD);
        let mut au = alpha / RAD / 256.0;
        if au > c[4] as f64 {
            au = 2.0 * c[4] as f64 - au;
        }
        let cl = c[2] as f64 / 256.0 + c[3] as f64 / 256.0 * au;
        self.v = self.v.min(160.0);
        let qk = c[1] as f64 / 256.0 * (self.v / 16.0).powi(2);
        let n = qk * cl;
        let dw = qk * (c[5] as f64 / 256.0 + c[6] as f64 / 256.0 * cl * cl) / 16.0;
        let tw = self.thr / 256.0 * (c[7] as f64 / 256.0 - c[8] as f64 / 256.0 * self.v / 16.0).max(0.0);
        let mu = if self.ground { (if brakes { c[13] } else { c[12] }) as f64 / 256.0 } else { 0.0 };
        self.v = (self.v + g * dt * (tw - dw - self.gam.sin() - mu)).max(0.0);
        let k = g * dt / self.v.max(4.0);
        let (sg, cg) = (self.gam.sin(), self.gam.cos());
        self.gam += k * (n * self.phi.cos() - cg);
        let glo = if self.ground { 0.0 } else { -80f64.to_radians() };
        self.gam = self.gam.clamp(glo, 80f64.to_radians());
        self.psi += k * n * self.phi.sin();
        let dist = self.v * dt;
        self.trip += dist * cg;
        self.h += dist * sg;
        if self.h < 0.0 {
            self.h = 0.0;
            if !self.ground {
                self.ground = true;
                ev |= 1;
            }
            self.gam = self.gam.max(0.0);
        } else if self.ground && self.h > 0.0 {
            self.ground = false;
            ev |= 2;
        }
        ev
    }
    pub fn obs(&self) -> Obs {
        Obs { v: self.v, gam: self.gam.to_degrees(), psi: self.psi.to_degrees().rem_euclid(360.0), h: self.h, trip: self.trip, ground: self.ground }
    }
}

/// One of the tuner's curves: (seconds, value) for the Z80 and the f64
/// model, the figure each gives and what it is.
#[derive(Clone, Debug, Default)]
pub struct Curve {
    pub name: &'static str,
    pub unit: &'static str,
    pub z80: Vec<(f64, f64)>,
    pub f64: Vec<(f64, f64)>,
    pub figure: (f64, f64),
    pub what: &'static str,
}

impl Curve {
    /// The figures' difference, per cent of the f64 model's.
    pub fn error(&self) -> f64 {
        let (a, m) = self.figure;
        if m.abs() < 1e-9 { a.abs() * 100.0 } else { (a - m).abs() * 100.0 / m.abs() }
    }
}

/// The tuner's four checks (spike S3's scenarios): cruise (speed, hands
/// off at throttle 110 from 300 m and 40 m/s), the turn at the bank
/// command, the stall (the nose raised with the throttle closed) and the
/// take-off (full throttle from rest, the nose up from v_rot: the run to
/// 10 m). The Kit's fl_step on a flat Z80 against the f64 model.
pub fn curves(craft: &Craft) -> Vec<Curve> {
    let both = |h: f64, v: f64, the: f64, thr: u8, steps: usize, keys: &dyn Fn(usize, &Obs) -> u8| {
        let mut s = Sim::new(craft);
        s.fly(h, v, the, thr);
        let mut m = Model::new(craft, h, v, the, thr);
        let (mut oa, mut om) = (Vec::new(), Vec::new());
        for k in 0..steps {
            let ka = keys(k, &s.state().obs());
            s.step(ka);
            oa.push(s.state().obs());
            let km = keys(k, &m.obs());
            m.step(km);
            om.push(m.obs());
        }
        (oa, om)
    };
    let t = |k: usize| (k + 1) as f64 / 25.0;
    let mean = |o: &[Obs], f: &dyn Fn(&Obs) -> f64| o.iter().map(f).sum::<f64>() / o.len().max(1) as f64;
    let mut out = Vec::new();
    // cruise
    let (a, m) = both(300.0, 40.0, 3.0, 110, 1000, &|_, _| 0);
    out.push(Curve {
        name: "cruise",
        unit: "m/s",
        z80: a.iter().enumerate().map(|(k, o)| (t(k), o.v)).collect(),
        f64: m.iter().enumerate().map(|(k, o)| (t(k), o.v)).collect(),
        figure: (mean(&a[500..], &|o| o.v), mean(&m[500..], &|o| o.v)),
        what: "speed hands off at throttle 110: the last 20 s's mean",
    });
    // the turn
    let (a, m) = both(300.0, 40.0, 3.0, 110, 600, &|_, _| RIGHT);
    let unwrap = |o: &[Obs]| {
        let mut acc = 0.0;
        let mut last = o[0].psi;
        o.iter()
            .map(|x| {
                let mut d = x.psi - last;
                if d < -180.0 {
                    d += 360.0;
                }
                if d > 180.0 {
                    d -= 360.0;
                }
                acc += d;
                last = x.psi;
                acc
            })
            .collect::<Vec<f64>>()
    };
    let (ua, um) = (unwrap(&a), unwrap(&m));
    out.push(Curve {
        name: "turn",
        unit: "deg/s",
        z80: ua.iter().enumerate().map(|(k, v)| (t(k), *v)).collect(),
        f64: um.iter().enumerate().map(|(k, v)| (t(k), *v)).collect(),
        figure: ((ua[599] - ua[249]) / 14.0, (um[599] - um[249]) / 14.0),
        what: "the heading turned (deg) at the bank command; the figure, the rate once banked",
    });
    // the stall
    let mut s = Sim::new(craft);
    s.fly(500.0, 40.0, 2.0, 0);
    let mut mm = Model::new(craft, 500.0, 40.0, 2.0, 0);
    let (mut za, mut zm) = (Vec::new(), Vec::new());
    let (mut va, mut vm) = (None, None);
    for k in 0..1500 {
        let key = if k % 3 == 0 { DOWN } else { 0 };
        if va.is_none() {
            if s.step(key) & 4 != 0 {
                va = Some(s.state().v());
            }
            za.push((t(k), s.state().v()));
        }
        if vm.is_none() {
            mm.step(key);
            if mm.alpha_units() > craft.0[4] as f64 {
                vm = Some(mm.v);
            }
            zm.push((t(k), mm.v));
        }
        if va.is_some() && vm.is_some() {
            break;
        }
    }
    out.push(Curve { name: "stall", unit: "m/s", z80: za, f64: zm, figure: (va.unwrap_or(0.0), vm.unwrap_or(0.0)), what: "speed as the nose comes up, throttle closed: the speed at the stall" });
    // the take-off
    let vrot = craft.0[14] as f64;
    let (a, m) = both(0.0, 0.0, 0.0, 255, 1500, &|_, o| if o.v >= vrot && o.gam < 4.0 && o.h < 5.0 { DOWN } else { 0 });
    let off = |o: &[Obs]| o.iter().find(|o| o.h >= 10.0).map_or(0.0, |o| o.trip);
    let to_10 = |o: &[Obs]| o.iter().position(|o| o.h >= 10.0).map_or(o.len(), |k| (k + 50).min(o.len()));
    out.push(Curve {
        name: "take-off",
        unit: "m",
        z80: a[..to_10(&a)].iter().enumerate().map(|(k, o)| (t(k), o.h)).collect(),
        f64: m[..to_10(&m)].iter().enumerate().map(|(k, o)| (t(k), o.h)).collect(),
        figure: (off(&a), off(&m)),
        what: "height from the brakes off, full throttle: the run to 10 m (m)",
    });
    out
}
