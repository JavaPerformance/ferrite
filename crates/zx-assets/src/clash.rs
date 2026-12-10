//! The clash studio's model (stage U5.2): colour clash measured from what
//! the Game Kit's sprite engine really draws, the colour plan the engine
//! reads, the heat map of a recorded session and the optimiser. No UI and
//! no emulator here: callers hand in memory through a `peek` function
//! (the studio's replay, the AI tools, tests).
//!
//! * **What clash is.** A cell clashes when some pixels in it show a
//!   colour other than their own: a sprite's pixels in a cell another
//!   sprite (or the background) coloured, or background pixels in a cell
//!   a sprite coloured. That covers both rules of the spec: two objects
//!   with different INK share a cell, and a cell's final INK belongs to an
//!   object whose pixels do not cover it (the background's pixels there
//!   take that INK). Colours are compared as they look: BRIGHT black is
//!   black. A sprite that never colours (`Own::Never`) wants the cell's
//!   own colours, so it clashes only where another sprite coloured. A
//!   locked cell wants its lock: a sprite colouring it breaks the lock.
//! * **The objects** come from the Kit's sprite table in RAM ([`Probe`]):
//!   each shown animated sprite slot's frame (its unshifted copy's ink), its
//!   hotspot, the view it is clipped to, the cells the engine colours for
//!   it (`X_CC`) and its colour masks (`S_AND`, `S_OR`); the background's
//!   colours (`ATTRBG`) and which cells hold background pixels (the tile
//!   map's glyphs). No hook in the game: the probe reads memory at a
//!   breakpoint just after the engine drew (`spr2_xor_on`), in the
//!   emulator only.
//! * **The colour plan** ([`Plan`]) is a source file of the project
//!   (`colours.asm`) that the game assembles and reads: `CP_*` equates for
//!   the regions (HUD rows, the playfield's PAPER and INK), each sprite
//!   class's INK and ownership (the Kit's `S_AND` masks), and a table of
//!   cell locks. The studio edits that file in place ([`Plan::write`]
//!   keeps every other line), so the editor and the engine read the same
//!   bytes.
//! * **The model** ([`Plan::colour`]) colours a recorded frame under any
//!   plan the way the engine does (the background per region, then each
//!   sprite's cells in the engine's drawing order), so plans can be
//!   scored on recorded frames without running the game again
//!   ([`score`], [`optimise`]).

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::time::{Duration, Instant};

use zx_gfx::palette::COLOUR_NAMES;

/// Attribute cells on the screen (32 x 24).
pub const COLS: usize = 32;
pub const ROWS: usize = 24;
pub const CELLS: usize = COLS * ROWS;

/// A sprite class's INK that means "the game's own choice" (Swarm's
/// divers take their hive row's colour). Also the playfield INK that
/// keeps the game's own inks.
pub const GAME_OWN: u8 = 0xFF;

/// How a sprite colours the cells its image covers: the Kit's attribute
/// AND mask (sprites.asm: `SPR_OWN_INK` $F8, `SPR_OWN_ATTR` 0, `SPR_CELL`
/// $FF with OR 0).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Own {
    /// Its INK and BRIGHT on the cells' own PAPER (`spr_ink`).
    Ink,
    /// The whole attribute (INK and PAPER).
    Whole,
    /// Never colours a cell: it takes the cell's colours.
    Never,
}

impl Own {
    pub const ALL: [Own; 3] = [Own::Ink, Own::Whole, Own::Never];

    /// The Kit's `S_AND` mask.
    pub fn and_mask(self) -> u8 {
        match self {
            Own::Ink => 0xF8,
            Own::Whole => 0x00,
            Own::Never => 0xFF,
        }
    }

    pub fn from_mask(and: u8) -> Own {
        match and {
            0xFF => Own::Never,
            0x00 => Own::Whole,
            _ => Own::Ink,
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            Own::Ink => "ink",
            Own::Whole => "whole",
            Own::Never => "never",
        }
    }

    /// In words, for the plan page.
    pub fn describe(self) -> &'static str {
        match self {
            Own::Ink => "colours its cells' INK on their own PAPER",
            Own::Whole => "colours its cells' INK and PAPER",
            Own::Never => "never colours a cell (takes the cell's colours)",
        }
    }
}

/// The INK you see (0-15: BRIGHT adds 8; BRIGHT black is black).
pub fn ink_seen(a: u8) -> u8 {
    let c = a & 7;
    if c == 0 { 0 } else { c | ((a >> 3) & 8) }
}

/// The PAPER you see (0-15).
pub fn paper_seen(a: u8) -> u8 {
    let c = (a >> 3) & 7;
    if c == 0 { 0 } else { c | ((a >> 3) & 8) }
}

/// A colour's name: "bright yellow", "blue".
pub fn colour_name(seen: u8) -> String {
    let n = COLOUR_NAMES[(seen & 7) as usize];
    if seen & 8 != 0 { format!("bright {n}") } else { n.to_string() }
}

/// An attribute in words: "bright yellow on black".
pub fn attr_name(a: u8) -> String {
    format!("{} on {}", colour_name(ink_seen(a)), colour_name(paper_seen(a)))
}

/// A sprite INK (the Kit's `S_OR` with `Own::Ink`) in words.
pub fn ink_name(ink: u8) -> String {
    if ink == GAME_OWN { "the game's own".into() } else { colour_name(ink_seen(ink)) }
}

// ------------------------------------------------------------- frames

/// One sprite as the engine drew it in a frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Obj {
    /// The Kit's slot.
    pub slot: u8,
    /// Its frame's name: the label without the prefix ("mite_a").
    pub image: String,
    /// The image's top-left on the screen (pixels; may be off the edges).
    pub x: i32,
    pub y: i32,
    pub w: u16,
    pub h: u16,
    /// Ink pixels row by row (w x h), already clipped to the view.
    pub ink: Vec<bool>,
    /// The cells the engine colours for it: column, row, columns, rows
    /// (the Kit's `X_CC`).
    pub cells: [u8; 4],
    /// Its colours in the engine: a cell becomes (its background AND
    /// `and`) OR `or`.
    pub and: u8,
    pub or: u8,
}

impl Obj {
    /// The cells (8 x `cell_h` pixels; index = row * 32 + column) its ink
    /// pixels fall in.
    pub fn ink_cells(&self, cell_h: usize) -> Vec<usize> {
        let rows = 192 / cell_h;
        let mut out = Vec::new();
        for py in 0..self.h as i32 {
            let sy = self.y + py;
            if !(0..192).contains(&sy) {
                continue;
            }
            for px in 0..self.w as i32 {
                let sx = self.x + px;
                if !(0..256).contains(&sx) || !self.ink[(py * self.w as i32 + px) as usize] {
                    continue;
                }
                let c = (sy as usize / cell_h).min(rows - 1) * COLS + sx as usize / 8;
                if !out.contains(&c) {
                    out.push(c);
                }
            }
        }
        out.sort_unstable();
        out
    }

    /// The cells it colours on a grid of `cell_h`-line cells: the engine's
    /// `X_CC` on 8-line cells; on finer cells (8x2 multicolour, Timex 8x1)
    /// the columns of `X_CC` and the lines its image covers.
    pub fn colour_cells(&self, cell_h: usize) -> Vec<usize> {
        let [col, row, cols, rows] = self.cells;
        let (c0, c1) = (col as usize, (col as usize + cols as usize).min(COLS));
        let (l0, l1) = if cell_h == 8 {
            (row as usize * 8, (row as usize + rows as usize).min(ROWS) * 8)
        } else {
            let top = self.y.clamp(0, 192) as usize;
            let bottom = (self.y + self.h as i32).clamp(0, 192) as usize;
            (top.max(row as usize * 8), bottom.min((row as usize + rows as usize) * 8))
        };
        if rows == 0 || cols == 0 || l1 <= l0 {
            return Vec::new();
        }
        let mut out = Vec::new();
        for r in l0 / cell_h..l1.div_ceil(cell_h) {
            for c in c0..c1 {
                out.push(r * COLS + c);
            }
        }
        out
    }
}

/// One frame of a session as the probe saw it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Frame {
    /// The frame's number in the session.
    pub n: u64,
    /// Shown sprites, in the engine's drawing order.
    pub objs: Vec<Obj>,
    /// The background's colours (the Kit's `ATTRBG`, 768).
    pub bg: Vec<u8>,
    /// Cells holding background pixels (the tile map's glyph has ink).
    pub bg_ink: Vec<bool>,
    /// The screen's attributes as the machine shows them (768), when read.
    pub attrs: Vec<u8>,
    /// The engine's owner map (slot address low byte + 1; 0: nobody), when read.
    pub owner: Vec<u8>,
    /// The screen's pixels (6,144 bytes, the screen's own order), when kept.
    pub bitmap: Vec<u8>,
}

impl Frame {
    /// The screen as a SCREEN$ with these attributes (the pixels as
    /// recorded; blank when the bitmap was not kept).
    pub fn screen(&self, attrs: &[u8]) -> zx_gfx::Screen {
        let mut scr = vec![0u8; 6912];
        if self.bitmap.len() == 6144 {
            scr[..6144].copy_from_slice(&self.bitmap);
        }
        scr[6144..].copy_from_slice(&attrs[..CELLS]);
        zx_gfx::Screen::from_scr(&scr).expect("6912 bytes")
    }
}

/// Who gave a cell its colours.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    Background,
    /// An object (index into the frame's objects).
    Obj(usize),
}

/// A frame's colours under a plan (or as the machine showed them).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Coloured {
    pub cell_h: usize,
    /// Per cell of the grid (8 x `cell_h` pixels).
    pub attrs: Vec<u8>,
    pub by: Vec<By>,
    /// The background (with the plan's regions and locks), per 8x8 cell.
    pub bg: Vec<u8>,
    /// Each object's colour masks (and, or) under the plan.
    pub paints: Vec<(u8, u8)>,
}

/// One clashing cell: who shows the wrong colour, and whose colour it shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    pub cell: usize,
    /// (victim, culprit) names: "mite", "background", "lock".
    pub pairs: Vec<(String, String)>,
}

/// Who shows or gave a colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Who {
    Background,
    Lock,
    Obj(usize),
}

/// The clashing cells of a coloured frame, as (cell, (victim, culprit)
/// pairs); `ink[k]` is object k's [`Obj::ink_cells`] on the frame's grid.
/// Only cells holding sprite pixels or coloured by a sprite can clash.
pub fn clash_cells(f: &Frame, c: &Coloured, locks: &[Lock], ink: &[Vec<usize>]) -> Vec<(usize, Vec<(Who, Who)>)> {
    let fine = 8 / c.cell_h.max(1);
    let n = c.attrs.len();
    let mut cells: Vec<usize> = ink.iter().flatten().copied().collect();
    cells.extend((0..n).filter(|i| c.by[*i] != By::Background));
    cells.sort_unstable();
    cells.dedup();
    let mut out = Vec::new();
    for cell in cells {
        let row8 = (cell / COLS) / fine;
        let cell8 = row8 * COLS + cell % COLS;
        let shown = c.attrs[cell];
        let culprit = match c.by[cell] {
            By::Background => Who::Background,
            By::Obj(k) => Who::Obj(k),
        };
        let mut pairs = Vec::new();
        // The background: its pixels (INK and PAPER) or only its PAPER.
        let bg = c.bg[cell8];
        if c.by[cell] != By::Background {
            let lock = locks.iter().find(|l| l.col as usize == cell % COLS && l.row as usize == row8);
            let wrong = if let Some(l) = lock {
                ink_seen(shown) != ink_seen(l.attr) || paper_seen(shown) != paper_seen(l.attr)
            } else if f.bg_ink.get(cell8).copied().unwrap_or(false) {
                ink_seen(shown) != ink_seen(bg) || paper_seen(shown) != paper_seen(bg)
            } else {
                paper_seen(shown) != paper_seen(bg)
            };
            if wrong {
                pairs.push((if lock.is_some() { Who::Lock } else { Who::Background }, culprit));
            }
        }
        for (k, cs) in ink.iter().enumerate() {
            if c.by[cell] == By::Obj(k) || cs.binary_search(&cell).is_err() {
                continue;
            }
            let (and, or) = c.paints[k];
            let want = if and == 0xFF && or == 0 { bg } else { (bg & and) | or };
            if ink_seen(want) != ink_seen(shown) {
                pairs.push((Who::Obj(k), culprit));
            }
        }
        if !pairs.is_empty() {
            out.push((cell, pairs));
        }
    }
    out
}

/// The clashing cells of a coloured frame, named. `name` names an object
/// (its plan class, else its image).
pub fn hits(f: &Frame, c: &Coloured, locks: &[Lock], name: &dyn Fn(&Obj) -> String) -> Vec<Hit> {
    let ink: Vec<Vec<usize>> = f.objs.iter().map(|o| o.ink_cells(c.cell_h)).collect();
    let word = |w: Who| match w {
        Who::Background => "background".to_string(),
        Who::Lock => "lock".to_string(),
        Who::Obj(k) => name(&f.objs[k]),
    };
    clash_cells(f, c, locks, &ink)
        .into_iter()
        .map(|(cell, pairs)| {
            let mut named: Vec<(String, String)> = Vec::new();
            for (v, c) in pairs {
                let p = (word(v), word(c));
                if !named.contains(&p) {
                    named.push(p);
                }
            }
            Hit { cell, pairs: named }
        })
        .collect()
}

/// The frame's colours as the machine showed them (its attributes and the
/// engine's owner map), with the engine's own masks: the heat map of real
/// play.
pub fn observed(f: &Frame) -> Option<Coloured> {
    if f.attrs.len() != CELLS {
        return None;
    }
    let by = (0..CELLS)
        .map(|c| {
            let o = f.owner.get(c).copied().unwrap_or(0);
            if o == 0 {
                return By::Background;
            }
            let slot = (o - 1) / 32;
            f.objs.iter().position(|ob| ob.slot == slot).map_or(By::Background, By::Obj)
        })
        .collect();
    Some(Coloured { cell_h: 8, attrs: f.attrs.clone(), by, bg: f.bg.clone(), paints: f.objs.iter().map(|o| (o.and, o.or)).collect() })
}

// --------------------------------------------------------------- plan

/// A cell locked to colours ("this cell is always yellow on black").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Lock {
    pub col: u8,
    pub row: u8,
    pub attr: u8,
}

/// One sprite class's colours.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SpritePlan {
    /// Lower case; frames whose name starts with it belong to it.
    pub class: String,
    /// INK and BRIGHT (`S_OR`), or [`GAME_OWN`].
    pub ink: u8,
    pub own: Own,
}

/// The colour plan: regions, each sprite class's colours, locks.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Plan {
    /// Rows 0 to `hud_top - 1` are the top HUD (0: none).
    pub hud_top: u8,
    /// Rows `hud_bottom` to 23 are the bottom HUD (24: none).
    pub hud_bottom: u8,
    /// The HUD's attribute.
    pub hud: u8,
    /// The playfield's PAPER (0-7).
    pub field_paper: u8,
    /// One INK (and BRIGHT) for the whole playfield, or [`GAME_OWN`].
    pub field_ink: u8,
    pub sprites: Vec<SpritePlan>,
    pub locks: Vec<Lock>,
}

impl Default for Plan {
    fn default() -> Plan {
        Plan { hud_top: 0, hud_bottom: 24, hud: 0x07, field_paper: 0, field_ink: GAME_OWN, sprites: Vec::new(), locks: Vec::new() }
    }
}

/// The plan file's name in a project.
pub const PLAN_FILE: &str = "colours.asm";

fn parse_num(s: &str) -> Option<u32> {
    let s = s.trim();
    if let Some(h) = s.strip_prefix('$').or_else(|| s.strip_prefix("0x")).or_else(|| s.strip_prefix("0X")) {
        u32::from_str_radix(h, 16).ok()
    } else if let Some(b) = s.strip_prefix('%').or_else(|| s.strip_prefix("0b")) {
        u32::from_str_radix(b, 2).ok()
    } else if let Some(h) = s.strip_suffix('h').or_else(|| s.strip_suffix('H')) {
        u32::from_str_radix(h, 16).ok()
    } else {
        s.parse().ok()
    }
}

/// `NAME equ VALUE ; comment` split into (name, value, value's byte range).
fn equ_line(line: &str) -> Option<(&str, &str, std::ops::Range<usize>)> {
    let code = line.split(';').next().unwrap_or("");
    let mut it = code.split_whitespace();
    let name = it.next()?.trim_end_matches(':');
    let kw = it.next()?;
    if !kw.eq_ignore_ascii_case("equ") {
        return None;
    }
    let value = it.next()?;
    let kw_at = code.find(kw)? + kw.len();
    let start = kw_at + code[kw_at..].find(value)?;
    Some((name, value, start..start + value.len()))
}

fn db_bytes(line: &str) -> Option<Vec<u32>> {
    let code = line.split(';').next().unwrap_or("").trim();
    let rest = code.strip_prefix("db").or_else(|| code.strip_prefix("DB")).or_else(|| code.strip_prefix("defb"))?;
    rest.split(',').map(parse_num).collect()
}

impl Plan {
    /// Read a plan file. Unknown lines are ignored (and kept by
    /// [`Plan::write`]); a bad value is refused with its line number.
    pub fn parse(text: &str) -> Result<Plan, String> {
        let mut p = Plan::default();
        let mut in_locks = false;
        let mut pending: Vec<(String, Option<u8>, Option<Own>)> = Vec::new();
        for (i, line) in text.lines().enumerate() {
            let no = i + 1;
            let t = line.trim();
            if t.starts_with("cp_locks:") {
                in_locks = true;
                continue;
            }
            if in_locks {
                if t.is_empty() || t.starts_with(';') {
                    continue;
                }
                let Some(b) = db_bytes(t) else {
                    in_locks = false;
                    continue;
                };
                if b.first() == Some(&0xFF) {
                    in_locks = false;
                    continue;
                }
                if b.len() != 3 || b[0] > 31 || b[1] > 23 || b[2] > 255 {
                    return Err(format!("line {no}: a lock is `db column (0-31), row (0-23), attribute`"));
                }
                p.locks.push(Lock { col: b[0] as u8, row: b[1] as u8, attr: b[2] as u8 });
                continue;
            }
            let Some((name, value, _)) = equ_line(line) else { continue };
            let up = name.to_ascii_uppercase();
            if !up.starts_with("CP_") {
                continue;
            }
            let v = parse_num(value).filter(|v| *v <= 255).ok_or_else(|| format!("line {no}: {name}: '{value}' is not a byte"))? as u8;
            match up.as_str() {
                "CP_HUD_TOP" if v <= 24 => p.hud_top = v,
                "CP_HUD_BOTTOM" if v <= 24 => p.hud_bottom = v,
                "CP_HUD" => p.hud = v,
                "CP_FIELD_PAPER" if v <= 7 => p.field_paper = v,
                "CP_FIELD_INK" => p.field_ink = v,
                "CP_HUD_TOP" | "CP_HUD_BOTTOM" => return Err(format!("line {no}: {name}: a row is 0-24")),
                "CP_FIELD_PAPER" => return Err(format!("line {no}: {name}: a PAPER is 0-7")),
                _ => {
                    let (class, ink, own) = if let Some(c) = up.strip_prefix("CP_INK_") {
                        (c, Some(v), None)
                    } else if let Some(c) = up.strip_prefix("CP_OWN_") {
                        if !matches!(v, 0xF8 | 0x00 | 0xFF) {
                            return Err(format!("line {no}: {name}: ownership is $F8 (its ink), $00 (whole cell) or $FF (never)"));
                        }
                        (c, None, Some(Own::from_mask(v)))
                    } else {
                        continue;
                    };
                    let class = class.to_ascii_lowercase();
                    match pending.iter_mut().find(|(c, _, _)| *c == class) {
                        Some(e) => {
                            e.1 = ink.or(e.1);
                            e.2 = own.or(e.2);
                        }
                        None => pending.push((class, ink, own)),
                    }
                }
            }
        }
        if p.hud_top > p.hud_bottom {
            return Err(format!("CP_HUD_TOP ({}) is below CP_HUD_BOTTOM ({})", p.hud_top, p.hud_bottom));
        }
        p.sprites = pending.into_iter().map(|(class, ink, own)| SpritePlan { class, ink: ink.unwrap_or(0x47), own: own.unwrap_or(Own::Ink) }).collect();
        Ok(p)
    }

    /// Is row `r` part of a HUD?
    pub fn is_hud(&self, r: usize) -> bool {
        r < self.hud_top as usize || r >= self.hud_bottom as usize
    }

    /// The sprite class an image belongs to (the longest class name its
    /// name starts with).
    pub fn class_of(&self, image: &str) -> Option<&SpritePlan> {
        let image = image.to_ascii_lowercase();
        self.sprites.iter().filter(|s| image.starts_with(&s.class)).max_by_key(|s| s.class.len())
    }

    /// An object's name in reports: its class, else its image.
    pub fn name_of(&self, o: &Obj) -> String {
        self.class_of(&o.image).map_or_else(|| o.image.clone(), |s| s.class.clone())
    }

    /// An object's colour masks under this plan (its engine's own when its
    /// class is not in the plan; the INK it had when the class keeps the
    /// game's own).
    pub fn paint(&self, o: &Obj) -> (u8, u8) {
        match self.class_of(&o.image) {
            None => (o.and, o.or),
            Some(s) => {
                let or = if s.ink == GAME_OWN { o.or } else { s.ink };
                match s.own {
                    Own::Never => (0xFF, 0),
                    Own::Ink => (0xF8, or & 0x47),
                    Own::Whole => (0x00, or),
                }
            }
        }
    }

    pub fn lock_at(&self, col: usize, row: usize) -> Option<&Lock> {
        self.locks.iter().find(|l| l.col as usize == col && l.row as usize == row)
    }

    /// The background's colours under this plan, from a frame recorded
    /// under `base`: the HUD's attribute in HUD rows, the playfield's PAPER
    /// and INK (or the game's own INK as recorded), locks.
    pub fn background(&self, base: &Plan, f: &Frame) -> Vec<u8> {
        (0..CELLS)
            .map(|c| {
                let (col, row) = (c % COLS, c / COLS);
                if let Some(l) = self.lock_at(col, row) {
                    return l.attr;
                }
                if self.is_hud(row) {
                    return self.hud;
                }
                let old = f.bg.get(c).copied().unwrap_or(0);
                let ink = if self.field_ink != GAME_OWN {
                    self.field_ink
                } else if base.field_ink != GAME_OWN && !base.is_hud(row) {
                    base.field_ink
                } else {
                    old
                };
                (ink & 0x47) | ((self.field_paper & 7) << 3) | (old & 0x80)
            })
            .collect()
    }

    /// A recorded frame coloured under this plan (`base`: the plan it was
    /// recorded under), on cells of `cell_h` lines (8; 2 for 8x2
    /// multicolour; 1 for the Timex 8x1): the background, then each
    /// sprite's cells in the engine's drawing order.
    pub fn colour(&self, base: &Plan, f: &Frame, cell_h: usize) -> Coloured {
        let bg = self.background(base, f);
        let fine = 8 / cell_h;
        let n = COLS * 192 / cell_h;
        let mut attrs: Vec<u8> = (0..n).map(|c| bg[(c / COLS / fine) * COLS + c % COLS]).collect();
        let mut by = vec![By::Background; n];
        let paints: Vec<(u8, u8)> = f.objs.iter().map(|o| self.paint(o)).collect();
        for (k, o) in f.objs.iter().enumerate() {
            let (and, or) = paints[k];
            if and == 0xFF && or == 0 {
                continue;
            }
            for c in o.colour_cells(cell_h) {
                let b = bg[(c / COLS / fine) * COLS + c % COLS];
                attrs[c] = (b & and) | or;
                by[c] = By::Obj(k);
            }
        }
        Coloured { cell_h, attrs, by, bg, paints }
    }

    /// The clashing cells of a frame under this plan.
    pub fn hits(&self, base: &Plan, f: &Frame, cell_h: usize) -> Vec<Hit> {
        let c = self.colour(base, f, cell_h);
        hits(f, &c, &self.locks, &|o| self.name_of(o))
    }

    /// Write the plan into its file: every line the plan does not own is
    /// kept as it was (comments, the game's own code), values are changed
    /// in place, new settings and classes are added at the end, and the
    /// lock table is written whole.
    pub fn write(&self, old: &str) -> String {
        let mut out = String::new();
        let mut done: Vec<String> = Vec::new();
        let mut lines = old.lines().peekable();
        let mut wrote_locks = false;
        let value = |up: &str| -> Option<String> {
            Some(match up {
                "CP_HUD_TOP" => self.hud_top.to_string(),
                "CP_HUD_BOTTOM" => self.hud_bottom.to_string(),
                "CP_HUD" => format!("${:02X}", self.hud),
                "CP_FIELD_PAPER" => self.field_paper.to_string(),
                "CP_FIELD_INK" => format!("${:02X}", self.field_ink),
                _ => {
                    if let Some(c) = up.strip_prefix("CP_INK_") {
                        let s = self.sprites.iter().find(|s| s.class.eq_ignore_ascii_case(c))?;
                        format!("${:02X}", s.ink)
                    } else {
                        let c = up.strip_prefix("CP_OWN_")?;
                        let s = self.sprites.iter().find(|s| s.class.eq_ignore_ascii_case(c))?;
                        format!("${:02X}", s.own.and_mask())
                    }
                }
            })
        };
        let removed = |up: &str| -> bool {
            (up.starts_with("CP_INK_") || up.starts_with("CP_OWN_")) && value(up).is_none()
        };
        while let Some(line) = lines.next() {
            let t = line.trim();
            if t.starts_with("cp_locks:") {
                out += line;
                out.push('\n');
                out += &self.lock_lines();
                wrote_locks = true;
                while let Some(l) = lines.peek() {
                    let lt = l.trim();
                    match db_bytes(lt) {
                        Some(b) => {
                            lines.next();
                            if b.first() == Some(&0xFF) {
                                break;
                            }
                        }
                        None => break,
                    }
                }
                continue;
            }
            // `;@ const CP_X` of a class taken out goes with it.
            if let Some(name) = t.strip_prefix(";@ const ") {
                let up = name.trim().to_ascii_uppercase();
                if removed(&up) {
                    continue;
                }
            }
            match equ_line(line) {
                Some((name, _, range)) if name.to_ascii_uppercase().starts_with("CP_") => {
                    let up = name.to_ascii_uppercase();
                    match value(&up) {
                        Some(v) => {
                            out += &line[..range.start];
                            out += &v;
                            out += &line[range.end..];
                            out.push('\n');
                            done.push(up);
                        }
                        None if removed(&up) => {}
                        None => {
                            out += line;
                            out.push('\n');
                        }
                    }
                }
                _ => {
                    out += line;
                    out.push('\n');
                }
            }
        }
        // Settings the file did not have yet.
        let add = |out: &mut String, name: String, comment: String| {
            if !done.contains(&name) {
                let v = value(&name).unwrap_or_default();
                let _ = writeln!(out, ";@ const {name}\n{name:<16} equ {v:<6} ; {comment}");
            }
        };
        add(&mut out, "CP_HUD_TOP".into(), "rows 0 to CP_HUD_TOP-1 are the top HUD (0: none)".into());
        add(&mut out, "CP_HUD_BOTTOM".into(), "rows CP_HUD_BOTTOM to 23 are the bottom HUD (24: none)".into());
        add(&mut out, "CP_HUD".into(), "the HUD's attribute".into());
        add(&mut out, "CP_FIELD_PAPER".into(), "the playfield's PAPER (0-7)".into());
        add(&mut out, "CP_FIELD_INK".into(), "one INK (+64 BRIGHT) for the whole playfield; $FF: the game's own".into());
        for s in &self.sprites {
            let c = s.class.to_ascii_uppercase();
            add(&mut out, format!("CP_INK_{c}"), format!("sprite {}: INK (+64 BRIGHT); $FF: the game's own", s.class));
            add(&mut out, format!("CP_OWN_{c}"), format!("sprite {}: $F8 colours its INK, $00 the whole cell, $FF never", s.class));
        }
        if !wrote_locks {
            out += ";@ var cp_locks:u8[] readonly\n";
            out += &self.locks_block();
        }
        out
    }

    fn locks_block(&self) -> String {
        String::from("cp_locks:               ; locked cells: column, row, attribute; $FF ends\n") + &self.lock_lines()
    }

    fn lock_lines(&self) -> String {
        let mut s = String::new();
        for l in &self.locks {
            let _ = writeln!(s, "        db {},{},${:02X}", l.col, l.row, l.attr);
        }
        s += "        db $FF\n";
        s
    }

    /// A new plan file for a project: a header saying what it is, then
    /// every setting.
    pub fn new_file(&self, game: &str) -> String {
        let head = format!(
            "; {PLAN_FILE}: {game}'s colour plan (Ferrite's clash studio, U5.2).\n\
             ; The game assembles this file and reads these names; the clash\n\
             ; studio's plan page edits the values in place (other lines are kept).\n\
             ; Sprites: kit_spr_paint(slot, CP_OWN_x, CP_INK_x) (asm: spr_paint\n\
             ; with D = CP_OWN_x, E = CP_INK_x); $FF as an INK keeps the game's own.\n"
        );
        self.write(&head)
    }

    /// What changes from `base` to this plan, in words.
    pub fn changes_from(&self, base: &Plan) -> Vec<String> {
        let mut out = Vec::new();
        if self.hud_top != base.hud_top || self.hud_bottom != base.hud_bottom {
            let rows = |a: u8, b: u8| if a == b { format!("row {a}") } else { format!("rows {a}-{b}") };
            let span = |p: &Plan| {
                let mut v = Vec::new();
                if p.hud_top > 0 {
                    v.push(rows(0, p.hud_top - 1));
                }
                if p.hud_bottom < 24 {
                    v.push(rows(p.hud_bottom, 23));
                }
                if v.is_empty() { "none".to_string() } else { v.join(" and ") }
            };
            if self.hud_top == base.hud_top && self.hud_bottom < base.hud_bottom {
                out.push(format!("split the HUD at row {}: {} join the HUD", self.hud_bottom, rows(self.hud_bottom, base.hud_bottom - 1)));
            } else {
                out.push(format!("the HUD: {} → {}", span(base), span(self)));
            }
        }
        if self.hud != base.hud {
            out.push(format!("HUD colours {} → {}", attr_name(base.hud), attr_name(self.hud)));
        }
        if self.field_paper != base.field_paper {
            out.push(format!("playfield PAPER {} → {}", COLOUR_NAMES[base.field_paper as usize & 7], COLOUR_NAMES[self.field_paper as usize & 7]));
        }
        if self.field_ink != base.field_ink {
            if self.field_ink == GAME_OWN {
                out.push("playfield INK: the game's own again".into());
            } else {
                out.push(format!("monochrome playfield: {} INK", colour_name(ink_seen(self.field_ink))));
            }
        }
        for s in &self.sprites {
            let Some(b) = base.sprites.iter().find(|b| b.class == s.class) else {
                out.push(format!("{}: {} ({})", s.class, ink_name(s.ink), s.own.describe()));
                continue;
            };
            if s.ink != b.ink && s.own != Own::Never {
                out.push(format!("re-colour the {}: {} → {}", s.class, ink_name(b.ink), ink_name(s.ink)));
            }
            if s.own != b.own {
                out.push(format!("the {} {}", s.class, s.own.describe()));
            }
        }
        let added: Vec<&Lock> = self.locks.iter().filter(|l| !base.locks.contains(l)).collect();
        let gone: Vec<&Lock> = base.locks.iter().filter(|l| !self.locks.contains(l)).collect();
        for l in added {
            out.push(format!("lock cell {},{} to {}", l.col, l.row, attr_name(l.attr)));
        }
        for l in gone {
            out.push(format!("unlock cell {},{}", l.col, l.row));
        }
        out
    }
}

// ------------------------------------------------------------- scores

/// A plan's clash score on recorded frames: clashing cells summed over the
/// frames (`base`: the plan they were recorded under).
pub fn score(plan: &Plan, base: &Plan, frames: &[Frame]) -> u64 {
    Scorer::new(base, frames).score(plan)
}

/// Scores plans on recorded frames, the sprites' ink cells found once.
pub struct Scorer<'a> {
    base: &'a Plan,
    frames: &'a [Frame],
    ink: Vec<Vec<Vec<usize>>>,
}

impl<'a> Scorer<'a> {
    pub fn new(base: &'a Plan, frames: &'a [Frame]) -> Scorer<'a> {
        let ink = frames.iter().map(|f| f.objs.iter().map(|o| o.ink_cells(8)).collect()).collect();
        Scorer { base, frames, ink }
    }

    pub fn score(&self, plan: &Plan) -> u64 {
        self.frames
            .iter()
            .zip(&self.ink)
            .map(|(f, ink)| clash_cells(f, &plan.colour(self.base, f, 8), &plan.locks, ink).len() as u64)
            .sum()
    }
}

/// The clash heat map of a session: where, how often and who.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Heat {
    pub frames: u64,
    /// Frames with any clash.
    pub clash_frames: u64,
    /// Per cell: frames it clashed in.
    pub cells: Vec<u32>,
    /// Per cell: the first frame it clashed in (`u64::MAX`: never).
    pub first: Vec<u64>,
    /// Per cell: the frame of its most clashing moment (the frame with the
    /// most clash cells among those it clashed in), for the jump.
    pub best: Vec<(u64, u16)>,
    /// (victim, culprit) → clashing cell-frames.
    pub pairs: BTreeMap<(String, String), u64>,
    /// Each frame: (its number, clashing cells).
    pub per_frame: Vec<(u64, u16)>,
    /// Clashing cell-frames in all (the score).
    pub total: u64,
}

impl Default for Heat {
    fn default() -> Heat {
        Heat {
            frames: 0,
            clash_frames: 0,
            cells: vec![0; CELLS],
            first: vec![u64::MAX; CELLS],
            best: vec![(u64::MAX, 0); CELLS],
            pairs: BTreeMap::new(),
            per_frame: Vec::new(),
            total: 0,
        }
    }
}

impl Heat {
    /// Add one frame's clashing cells.
    pub fn add(&mut self, frame: u64, hits: &[Hit]) {
        self.frames += 1;
        let n = hits.len() as u16;
        self.per_frame.push((frame, n));
        if n > 0 {
            self.clash_frames += 1;
        }
        self.total += n as u64;
        for h in hits {
            let c = h.cell.min(CELLS - 1);
            self.cells[c] += 1;
            if self.first[c] == u64::MAX {
                self.first[c] = frame;
            }
            if self.best[c].0 == u64::MAX || n > self.best[c].1 {
                self.best[c] = (frame, n);
            }
            for p in &h.pairs {
                *self.pairs.entry(p.clone()).or_default() += 1;
            }
        }
    }

    /// The heat map of real play: each frame as the machine showed it.
    pub fn of_session(frames: &[Frame], names: &Plan) -> Heat {
        let mut h = Heat::default();
        for f in frames {
            let hits = match observed(f) {
                Some(c) => hits(f, &c, &names.locks, &|o| names.name_of(o)),
                None => names.hits(names, f, 8),
            };
            h.add(f.n, &hits);
        }
        h
    }

    /// The heat map of a plan on recorded frames (the model).
    pub fn of_plan(plan: &Plan, base: &Plan, frames: &[Frame]) -> Heat {
        let mut h = Heat::default();
        for f in frames {
            h.add(f.n, &plan.hits(base, f, 8));
        }
        h
    }

    /// The hottest cells: (cell, frames), most first.
    pub fn hottest(&self, n: usize) -> Vec<(usize, u32)> {
        let mut v: Vec<(usize, u32)> = self.cells.iter().enumerate().filter(|(_, n)| **n > 0).map(|(c, n)| (c, *n)).collect();
        v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        v.truncate(n);
        v
    }

    /// The pairs, most first.
    pub fn top_pairs(&self, n: usize) -> Vec<(&(String, String), u64)> {
        let mut v: Vec<(&(String, String), u64)> = self.pairs.iter().map(|(k, v)| (k, *v)).collect();
        v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
        v.truncate(n);
        v
    }

    /// The frame with the most clash.
    pub fn worst_frame(&self) -> Option<(u64, u16)> {
        self.per_frame.iter().copied().filter(|f| f.1 > 0).max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(&a.0)))
    }

    /// The map as text (the AI tool's answer).
    pub fn report(&self, hz: f64) -> String {
        let mut s = String::new();
        let pct = if self.frames > 0 { 100.0 * self.clash_frames as f64 / self.frames as f64 } else { 0.0 };
        let _ = writeln!(s, "Clash in {} of {} frames ({pct:.1} %); score {} clashing cell-frames.", self.clash_frames, self.frames, self.total);
        if let Some((f, n)) = self.worst_frame() {
            let _ = writeln!(s, "Worst frame: {f} ({:.2} s), {n} cells.", f as f64 / hz);
        }
        let hot = self.hottest(10);
        if !hot.is_empty() {
            let _ = writeln!(s, "Hottest cells (column,row: frames, first at frame):");
            for (c, n) in hot {
                let _ = writeln!(s, "  {},{}: {n}, first at {}", c % COLS, c / COLS, self.first[c]);
            }
        }
        let pairs = self.top_pairs(10);
        if !pairs.is_empty() {
            let _ = writeln!(s, "Who clashed (victim shows culprit's colour: cell-frames):");
            for ((v, c), n) in pairs {
                let _ = writeln!(s, "  {v} in {c}'s colour: {n}");
            }
        }
        s
    }
}

// ----------------------------------------------------------- the probe

/// Reads the Kit's sprite table, background and owner map from memory
/// (the build's symbols say where).
#[derive(Clone, Debug)]
pub struct Probe {
    tab: u16,
    xtab: u16,
    attrbg: u16,
    tilemap: Option<u16>,
    glyphs: Option<u16>,
    own0: Option<u16>,
    order: Option<u16>,
    clip: Option<u16>,
    slots: u8,
    /// Frame labels: address → name without the prefix.
    frames: Vec<(u16, String)>,
    /// Where to stop and look: just after the engine drew (`spr2_xor_on`).
    pub at: Option<u16>,
}

impl Probe {
    /// From a build's symbols; `prefix` is the frames' label prefix
    /// ("gfx_"). Refused when the program has no Sprites.
    pub fn new(symbols: &[(String, u16)], prefix: &str) -> Result<Probe, String> {
        let get = |n: &str| symbols.iter().find(|(s, _)| s == n).map(|(_, a)| *a);
        let tab = get("SPR_TAB").ok_or("the program has no Kit sprites (no SPR_TAB symbol)")?;
        let xtab = get("SPR_XTAB").ok_or("the program does not use Sprites (no SPR_XTAB symbol)")?;
        let attrbg = get("ATTRBG").ok_or("the program has no Kit background (no ATTRBG symbol)")?;
        let mut frames: Vec<(u16, String)> = symbols
            .iter()
            .filter(|(n, _)| {
                n.starts_with(prefix) && !n.contains('.') && !n.rsplit('_').next().is_some_and(|t| t.chars().all(|c| c.is_ascii_digit()))
            })
            .map(|(n, a)| (*a, n[prefix.len()..].to_string()))
            .collect();
        frames.sort();
        Ok(Probe {
            tab,
            xtab,
            attrbg,
            tilemap: get("TILEMAP"),
            glyphs: get("GLYPHS"),
            own0: get("SPR_OWN0"),
            order: get("spr_order"),
            clip: get("spr_clip"),
            slots: get("SPR_SLOTS").map_or(8, |s| s.clamp(1, 8) as u8),
            frames,
            at: get("spr2_xor_on"),
        })
    }

    /// The frames' names, sorted.
    pub fn images(&self) -> Vec<String> {
        let mut v: Vec<String> = self.frames.iter().map(|f| f.1.clone()).collect();
        v.sort();
        v.dedup();
        v
    }

    /// Look at memory now: the shown sprites in drawing order, the
    /// background, the screen's attributes and the owner map (and the
    /// pixels, with `bitmap`).
    pub fn observe(&self, peek: &dyn Fn(u16) -> u8, n: u64, bitmap: bool) -> Frame {
        let word = |a: u16| peek(a) as u16 | (peek(a.wrapping_add(1)) as u16) << 8;
        let order: Vec<u8> = match self.order {
            Some(o) => {
                let mut v: Vec<u8> = (0..self.slots).map(|i| peek(o + i as u16) / 32).filter(|s| *s < self.slots).collect();
                let mut seen = Vec::new();
                v.retain(|s| {
                    let new = !seen.contains(s);
                    seen.push(*s);
                    new
                });
                for s in 0..self.slots {
                    if !v.contains(&s) {
                        v.push(s);
                    }
                }
                v
            }
            None => (0..self.slots).collect(),
        };
        let (cl, cr, ct, cb) = match self.clip {
            Some(c) => (peek(c) as i32 * 8, peek(c + 1) as i32 * 8, peek(c + 2) as i32, peek(c + 3) as i32),
            None => (0, 256, 0, 192),
        };
        let mut objs = Vec::new();
        for slot in order {
            let s = self.tab + 32 * slot as u16;
            let flags = peek(s);
            if flags & 0x21 != 0x21 {
                continue;
            }
            let gfx = word(s + 3);
            let wraw = peek(gfx + 16);
            let wb = (wraw & 0x7F) as usize;
            let h = peek(gfx + 17) as usize;
            if !(2..=7).contains(&wb) || h == 0 {
                continue;
            }
            let bpl = if wraw & 0x80 != 0 { wb - 1 } else { wb };
            let w = (wb - 1) * 8;
            let (hx, hy) = (peek(gfx + 18) as i32, peek(gfx + 19) as i32);
            let x = word(self.xtab + 32 * slot as u16) as i16 as i32 - hx;
            let y = word(self.xtab + 32 * slot as u16 + 2) as i16 as i32 - hy;
            let copy0 = word(gfx);
            let mut ink = vec![false; w * h];
            for line in 0..h {
                for b in 0..bpl.min(wb - 1) {
                    let data = peek(copy0.wrapping_add(((line * bpl + b) * 2 + 1) as u16));
                    for bit in 0..8 {
                        let px = b * 8 + bit;
                        if px < w {
                            ink[line * w + px] = data & (0x80 >> bit) != 0;
                        }
                    }
                }
                if flags & 0x80 != 0 {
                    ink[line * w..(line + 1) * w].reverse();
                }
            }
            // Clipped to the view.
            for py in 0..h {
                for px in 0..w {
                    let (sx, sy) = (x + px as i32, y + py as i32);
                    if sx < cl || sx >= cr || sy < ct || sy >= cb {
                        ink[py * w + px] = false;
                    }
                }
            }
            let cc = self.xtab + 32 * slot as u16 + 27;
            let name = match self.frames.binary_search_by_key(&gfx, |f| f.0) {
                Ok(i) => self.frames[i].1.clone(),
                Err(_) => format!("slot{slot}"),
            };
            objs.push(Obj {
                slot,
                image: name,
                x,
                y,
                w: w as u16,
                h: h as u16,
                ink,
                cells: [peek(cc), peek(cc + 1), peek(cc + 2), peek(cc + 3)],
                and: peek(s + 5),
                or: peek(s + 6),
            });
        }
        let bg: Vec<u8> = (0..CELLS as u16).map(|c| peek(self.attrbg + c)).collect();
        let bg_ink: Vec<bool> = match (self.tilemap, self.glyphs) {
            (Some(t), Some(g)) => (0..CELLS as u16)
                .map(|c| {
                    let glyph = peek(t + c) as u16;
                    (0..8u16).any(|l| peek(g.wrapping_add(l * 256 + glyph)) != 0)
                })
                .collect(),
            _ => vec![false; CELLS],
        };
        Frame {
            n,
            objs,
            bg,
            bg_ink,
            attrs: (0..CELLS as u16).map(|c| peek(0x5800 + c)).collect(),
            owner: self.own0.map(|o| (0..CELLS as u16).map(|c| peek(o + c)).collect()).unwrap_or_default(),
            bitmap: if bitmap { (0..6144u16).map(|a| peek(0x4000 + a)).collect() } else { Vec::new() },
        }
    }
}

// ---------------------------------------------------------- optimiser

/// One proposed plan.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub title: String,
    pub plan: Plan,
    pub score: u64,
    /// What changes from the current plan, in words.
    pub changes: Vec<String>,
}

/// The optimiser's answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Optimised {
    pub current: u64,
    /// Up to three plans, best first, none worse than the current.
    pub plans: Vec<Candidate>,
    /// Plans scored.
    pub tried: usize,
    pub millis: u64,
}

impl Optimised {
    /// The same answer with another run time (to compare two runs).
    pub fn with_millis(mut self, millis: u64) -> Optimised {
        self.millis = millis;
        self
    }
}

/// INKs a sprite class may take: the game's own (when it had it), then
/// each colour 1-7, bright and not.
fn ink_options(base: &SpritePlan) -> Vec<u8> {
    let mut v = Vec::new();
    if base.ink == GAME_OWN {
        v.push(GAME_OWN);
    }
    for c in 1..8u8 {
        v.push(c | 0x40);
        v.push(c);
    }
    v
}

struct Search<'a> {
    base: &'a Plan,
    scorer: Scorer<'a>,
    tried: usize,
    deadline: Instant,
    cache: std::collections::HashMap<Plan, u64>,
}

impl Search<'_> {
    fn score(&mut self, p: &Plan) -> u64 {
        if let Some(s) = self.cache.get(p) {
            return *s;
        }
        self.tried += 1;
        let s = self.scorer.score(p);
        self.cache.insert(p.clone(), s);
        s
    }

    fn out_of_time(&self) -> bool {
        Instant::now() >= self.deadline
    }

    /// Coordinate descent from `start` over the variables `vars` lists:
    /// each variable's values tried in turn, the best kept (ties keep the
    /// current value, so plans change no more than they must), until a
    /// round improves nothing. With `keep_colour`, some sprite class
    /// always keeps colouring its cells.
    fn descend(&mut self, start: Plan, vars: &[Var], keep_colour: bool) -> (Plan, u64) {
        let mut cur = start;
        let mut best = self.score(&cur);
        loop {
            let before = best;
            for v in vars {
                for cand in v.values(&cur, self.base) {
                    if keep_colour && !cand.sprites.is_empty() && cand.sprites.iter().all(|s| s.own == Own::Never) {
                        continue;
                    }
                    if self.out_of_time() {
                        return (cur, best);
                    }
                    let s = self.score(&cand);
                    if s < best {
                        best = s;
                        cur = cand;
                    }
                }
            }
            if best >= before {
                return (cur, best);
            }
        }
    }
}

#[derive(Clone, Copy)]
enum Var {
    Ink(usize),
    Own(usize),
    Paper,
    FieldInk,
    HudTop,
    HudBottom,
}

impl Var {
    fn values(self, cur: &Plan, base: &Plan) -> Vec<Plan> {
        let mut out = Vec::new();
        let mut with = |f: &dyn Fn(&mut Plan)| {
            let mut p = cur.clone();
            f(&mut p);
            if p != *cur {
                out.push(p);
            }
        };
        match self {
            Var::Ink(i) => {
                for ink in ink_options(&base.sprites[i]) {
                    with(&|p: &mut Plan| p.sprites[i].ink = ink);
                }
            }
            Var::Own(i) => {
                for own in Own::ALL {
                    with(&|p: &mut Plan| p.sprites[i].own = own);
                }
            }
            Var::Paper => {
                for paper in 0..8u8 {
                    with(&|p: &mut Plan| p.field_paper = paper);
                }
            }
            Var::FieldInk => {
                for ink in [GAME_OWN, 0x47, 0x07, 0x45, 0x46, 0x44] {
                    with(&|p: &mut Plan| p.field_ink = ink);
                }
            }
            Var::HudTop => {
                for r in 0..=4u8 {
                    with(&|p: &mut Plan| p.hud_top = r.min(p.hud_bottom));
                }
            }
            Var::HudBottom => {
                for r in [24u8, 23, 22, 21, 20] {
                    with(&|p: &mut Plan| p.hud_bottom = r.max(p.hud_top));
                }
            }
        }
        out
    }
}

/// Minimise clash for the plan `base` on frames recorded under it: up to
/// three plans, best first, each scored on the frames, none worse than
/// `base`, within `budget`:
/// * **who colours**: each sprite class's ownership and INK, some class
///   still colouring its cells;
/// * **colours and regions**: each class's INK (ownership as it is), the
///   playfield's PAPER and INK, the HUD's rows;
/// * **monochrome playfield with a colour HUD**: no sprite colours a
///   cell, the playfield one INK.
///
/// Locks are kept.
pub fn optimise(base: &Plan, frames: &[Frame], budget: Duration) -> Optimised {
    let t0 = Instant::now();
    let mut s = Search { base, scorer: Scorer::new(base, frames), tried: 0, deadline: t0 + budget, cache: Default::default() };
    let current = s.score(base);
    let n = base.sprites.len();
    let mut found: Vec<Candidate> = Vec::new();
    let mut add = |title: &str, (p, sc): (Plan, u64)| found.push(Candidate { title: title.into(), changes: p.changes_from(base), plan: p, score: sc });
    // Who colours shared cells.
    let own: Vec<Var> = (0..n).flat_map(|i| [Var::Own(i), Var::Ink(i)]).collect();
    add("Who colours: ownership and INK", s.descend(base.clone(), &own, true));
    // Colours and regions.
    let mut regions: Vec<Var> = (0..n).map(Var::Ink).collect();
    regions.extend([Var::Paper, Var::FieldInk, Var::HudTop, Var::HudBottom]);
    add("Colours and regions", s.descend(base.clone(), &regions, false));
    // Monochrome playfield, colour HUD.
    let mut mono = base.clone();
    for sp in &mut mono.sprites {
        sp.own = Own::Never;
    }
    let mut best_mono: Option<(Plan, u64)> = None;
    for ink in [0x47u8, 0x07, 0x45, 0x46] {
        let mut p = mono.clone();
        p.field_ink = ink;
        let sc = s.score(&p);
        if best_mono.as_ref().is_none_or(|b| sc < b.1) {
            best_mono = Some((p, sc));
        }
    }
    if let Some(m) = best_mono {
        add("Monochrome playfield, colour HUD", m);
    }
    // Distinct, changed, no worse than now; best first.
    let mut plans: Vec<Candidate> = Vec::new();
    for c in found {
        if c.score <= current && c.plan != *base && !plans.iter().any(|p| p.plan == c.plan) {
            plans.push(c);
        }
    }
    plans.sort_by_key(|c| c.score);
    plans.truncate(3);
    Optimised { current, plans, tried: s.tried, millis: t0.elapsed().as_millis() as u64 }
}

// ---------------------------------------------------- per-model upgrades

/// One machine's version of a frame: its clash and what it costs.
#[derive(Clone, Debug, PartialEq)]
pub struct Upgrade {
    pub name: &'static str,
    /// Lines a colour cell has (8, 2, 1).
    pub cell_h: usize,
    /// Clash in 8x8 cells' worth (finer cells count their share; on
    /// GigaScreen each clash shows half the time).
    pub clash: f32,
    /// Extra bytes over the 48K's screen, with how.
    pub bytes: u32,
    pub bytes_note: &'static str,
    /// Extra T-states a frame, with how.
    pub tstates: u32,
    pub t_note: &'static str,
    pub warning: Option<&'static str>,
}

/// The same frame on each machine's colour hardware, from one source: the
/// 48K (8x8 cells), 8x2 multicolour (the Kit's K9/K18 beam racing), the
/// Timex 8x1 hi-colour, ULAplus (palettes: the same cells, 64 colours)
/// and GigaScreen (two frames alternating). Clash is the model's on the
/// finer cells.
pub fn upgrades(plan: &Plan, base: &Plan, f: &Frame) -> Vec<Upgrade> {
    let clash = |h: usize| (plan.hits(base, f, h).len() * h) as f32 / 8.0;
    let c8 = clash(8);
    let rows: u32 = f.objs.iter().map(|o| o.cells[3] as u32).sum::<u32>().max(1);
    vec![
        Upgrade { name: "48K", cell_h: 8, clash: c8, bytes: 0, bytes_note: "the screen's 768 attributes", tstates: 0, t_note: "the Kit's colouring as it is", warning: None },
        Upgrade {
            name: "8x2 multicolour",
            cell_h: 2,
            clash: clash(2),
            bytes: 3072,
            bytes_note: "a 3,072-byte colour buffer (4 attribute rows a character row)",
            tstates: 24 * 4 * 32 * 21,
            t_note: "beam racing: 32 attributes written 4 times a character row, about 21 T each (multi.asm's rows)",
            warning: Some("Needs exact 48K/128K timing (no turbo); the CPU is busy for most of the screen"),
        },
        Upgrade {
            name: "Timex 8x1 hi-colour",
            cell_h: 1,
            clash: clash(1),
            bytes: 6144,
            bytes_note: "the second screen: 6,144 colour bytes at $6000",
            tstates: rows * 8 * 32 * 13 / 4,
            t_note: "each sprite's colour cells written 8 lines instead of 1",
            warning: Some("Timex TC2048/TS2068 only"),
        },
        Upgrade {
            name: "ULAplus",
            cell_h: 8,
            clash: c8,
            bytes: 64,
            bytes_note: "a 64-entry palette (up_load)",
            tstates: 64 * 78,
            t_note: "up_load once (78 T an entry); up_frame 33 T a frame after",
            warning: Some("The same cells: more colours, not less clash; without ULAplus the standard colours show"),
        },
        Upgrade {
            name: "GigaScreen",
            cell_h: 8,
            clash: c8 / 2.0,
            bytes: 6912,
            bytes_note: "a second 6,912-byte screen (128K: bank 7)",
            tstates: 69_888 / 4,
            t_note: "every sprite drawn on both screens",
            warning: Some("Two frames alternate at 25 Hz: visible flicker on LCDs and in recordings"),
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn equ_lines_and_numbers() {
        assert_eq!(parse_num("$4F"), Some(0x4F));
        assert_eq!(parse_num("%101"), Some(5));
        assert_eq!(parse_num("12"), Some(12));
        let (n, v, r) = equ_line("CP_HUD     equ $47   ; the HUD").unwrap();
        assert_eq!((n, v), ("CP_HUD", "$47"));
        assert_eq!(&"CP_HUD     equ $47   ; the HUD"[r], "$47");
        assert!(equ_line("; CP_HUD equ 1").is_none());
    }

    #[test]
    fn seen_colours() {
        assert_eq!(ink_seen(0x40), 0); // bright black is black
        assert_eq!(ink_seen(0x46), 14);
        assert_eq!(paper_seen(0x08 | 0x40), 9);
        assert_eq!(attr_name(0x46), "bright yellow on black");
    }
}
