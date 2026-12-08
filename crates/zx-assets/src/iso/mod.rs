//! Isometric rooms (stage U5.5, the Game Kit's K8, `games/kit/iso.asm`):
//! the Kit's projection, frames in its pre-shifted masked format, the
//! depth rule, a reference renderer that draws a room exactly as the Z80
//! does, and the room asset the studio edits ([`room`]).
//!
//! The world: x runs down to the right on the screen, y down to the left,
//! z up; units are pixels along x and y. A box (x, y, z, w, d, h) covers
//! sx from x - y - d to x - y + w and sy from (x + y) / 2 - z - h to
//! (x + y + w + d) / 2 - z, inside the play area with the origin at
//! ([`CX`], [`CY`]). A box is behind another when it ends before the other
//! begins along x, y or z ([`behind`]).

pub mod art;
pub mod room;

use std::fmt::Write as _;

use zx_gfx::Sprite;

/// The play area (the Kit's defaults: ISO_W bytes, ISO_H lines).
pub const AREA_W: usize = 192;
pub const AREA_H: usize = 160;
pub const CX: i32 = 96;
pub const CY: i32 = 64;
/// Units a cell (ISO_CELL).
pub const CELL: u8 = 12;
/// Objects in one dirty rectangle the Z80 sorts (ISO_LMAX).
pub const LMAX: usize = 16;
/// Objects (ISO_MAX).
pub const MAX: usize = 16;

/// A frame: a masked picture drawn at a box's screen corner plus (ox, oy).
#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    pub sprite: Sprite,
    pub ox: i8,
    pub oy: i8,
    /// Only ever drawn on the grid (sx a multiple of 4): two shifts kept.
    pub grid: bool,
}

impl Frame {
    pub fn new(sprite: Sprite, ox: i8, oy: i8, grid: bool) -> Frame {
        Frame { sprite, ox, oy, grid }
    }

    /// Bytes a line, the shift's extra byte included.
    pub fn bytes(&self) -> usize {
        (self.sprite.width + 6).div_ceil(8)
    }

    /// The x a frame at pixel `px` is really drawn at (even pixels; on the
    /// grid, multiples of 4).
    pub fn snap(&self, px: i32) -> i32 {
        if self.grid { px & !3 } else { px & !1 }
    }

    /// One shift's data: h lines of (mask, ink) pairs.
    pub fn shifted(&self, shift: usize) -> Vec<u8> {
        let (w, h, n) = (self.sprite.width, self.sprite.height, self.bytes());
        let mut out = Vec::with_capacity(h * n * 2);
        for y in 0..h {
            let mut mask = vec![0xFFu8; n];
            let mut ink = vec![0u8; n];
            for x in 0..w {
                if self.sprite.opaque(x, y) {
                    let p = x + shift;
                    mask[p / 8] &= !(0x80 >> (p & 7));
                    if self.sprite.pixel(x, y) {
                        ink[p / 8] |= 0x80 >> (p & 7);
                    }
                }
            }
            for i in 0..n {
                out.push(mask[i]);
                out.push(ink[i]);
            }
        }
        out
    }

    /// Bytes in the Kit's format (header and the shifts kept).
    pub fn size(&self) -> usize {
        12 + self.bytes() * self.sprite.height * 2 * if self.grid { 2 } else { 4 }
    }

    /// The frame as iso.asm reads it, labelled `label`.
    pub fn to_asm(&self, label: &str) -> String {
        let mut s = String::new();
        let shifts: &[usize] = if self.grid { &[0, 4] } else { &[0, 2, 4, 6] };
        let name = |k: usize| format!("{label}_s{k}");
        let ptr = |k: usize| if self.grid { name(k & 4) } else { name(k) };
        let _ = writeln!(s, "{label}:  ; {} x {} px, {} bytes", self.sprite.width, self.sprite.height, self.size());
        let _ = writeln!(s, "        db {},{},{},{}", self.bytes(), self.sprite.height, self.ox, self.oy);
        let _ = writeln!(s, "        dw {},{},{},{}", ptr(0), ptr(2), ptr(4), ptr(6));
        for &k in shifts {
            let _ = writeln!(s, "{}:", name(k));
            for line in self.shifted(k).chunks(self.bytes() * 2) {
                let b: Vec<String> = line.iter().map(|b| format!("${b:02X}")).collect();
                let _ = writeln!(s, "        db {}", b.join(","));
            }
        }
        s
    }
}

/// A box in the world.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Bx {
    pub x: u8,
    pub y: u8,
    pub z: u8,
    pub w: u8,
    pub d: u8,
    pub h: u8,
}

impl Bx {
    pub fn new(x: u8, y: u8, z: u8, w: u8, d: u8, h: u8) -> Bx {
        Bx { x, y, z, w, d, h }
    }
    /// The screen corner a frame is drawn from (before its offset).
    pub fn corner(&self) -> (i32, i32) {
        let (x, y, z) = (self.x as i32, self.y as i32, self.z as i32);
        (x - y - self.d as i32 + CX, (x + y) / 2 - z - self.h as i32 + CY)
    }
    pub fn overlaps(&self, o: &Bx) -> bool {
        let r = |a: u8, aw: u8, b: u8, bw: u8| (a as u16) < b as u16 + bw as u16 && (b as u16) < a as u16 + aw as u16;
        r(self.x, self.w, o.x, o.w) && r(self.y, self.d, o.y, o.d) && r(self.z, self.h, o.z, o.h)
    }
}

/// Is `a` behind `b` (drawn first)? It ends before `b` begins along x, y
/// or z. For boxes whose pictures overlap this is a consistent order.
pub fn behind(a: &Bx, b: &Bx) -> bool {
    (a.x as u16 + a.w as u16) <= b.x as u16 || (a.y as u16 + a.d as u16) <= b.y as u16 || (a.z as u16 + a.h as u16) <= b.z as u16
}

/// A rectangle in byte columns and lines.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub col: u8,
    pub cols: u8,
    pub top: u8,
    pub lines: u8,
}

impl Rect {
    pub fn meets(&self, o: &Rect) -> bool {
        self.cols > 0
            && o.cols > 0
            && (self.col as u16) < o.col as u16 + o.cols as u16
            && (o.col as u16) < self.col as u16 + self.cols as u16
            && (self.top as u16) < o.top as u16 + o.lines as u16
            && (o.top as u16) < self.top as u16 + self.lines as u16
    }
}

/// Where a frame drawn for box `b` lands (as iso2_rect works it out):
/// the rectangle (empty when off the area) and the snapped pixel x.
pub fn place(b: &Bx, f: &Frame) -> (Rect, i32, i32) {
    let (cx, cy) = b.corner();
    let px = (cx + f.ox as i32) & 255;
    let py = cy + f.oy as i32;
    let col = (px >> 3) as u8;
    let mut r = Rect { col, cols: 0, top: 0, lines: 0 };
    let h = f.sprite.height as i32;
    let (mut top, mut lines) = (py, h);
    if top < 0 {
        if -top >= h {
            return (r, px, py);
        }
        lines += top;
        top = 0;
    }
    if top >= AREA_H as i32 || col as usize >= AREA_W / 8 {
        return (r, px, py);
    }
    lines = lines.min(AREA_H as i32 - top);
    r.top = top as u8;
    r.lines = lines as u8;
    r.cols = (f.bytes() as u8).min((AREA_W / 8) as u8 - col);
    (r, f.snap(px), py)
}

/// A 1-bit picture of the play area (AREA_W x AREA_H, 1 = ink).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    pub bits: Vec<bool>,
}

impl Default for Picture {
    fn default() -> Self {
        Picture { bits: vec![false; AREA_W * AREA_H] }
    }
}

impl Picture {
    pub fn get(&self, x: usize, y: usize) -> bool {
        self.bits[y * AREA_W + x]
    }
    /// A frame drawn with its top left at pixel (px, py), masked, clipped
    /// to the area (lines) and to its bytes (columns), as iso2_blit does.
    pub fn draw(&mut self, f: &Frame, px: i32, py: i32) {
        for y in 0..f.sprite.height {
            let sy = py + y as i32;
            if !(0..AREA_H as i32).contains(&sy) {
                continue;
            }
            for x in 0..f.sprite.width {
                let sx = px + x as i32;
                if (0..AREA_W as i32).contains(&sx) && f.sprite.opaque(x, y) {
                    self.bits[sy as usize * AREA_W + sx as usize] = f.sprite.pixel(x, y);
                }
            }
        }
    }
    /// Line `y`'s bytes (AREA_W / 8), as the screen holds them.
    pub fn line_bytes(&self, y: usize) -> Vec<u8> {
        (0..AREA_W / 8).map(|c| (0..8).fold(0u8, |b, i| b | if self.get(c * 8 + i, y) { 0x80 >> i } else { 0 })).collect()
    }
}

/// An object in a scene.
#[derive(Clone, Debug, PartialEq)]
pub struct Obj {
    pub bx: Bx,
    /// Index into the scene's frames (None: invisible).
    pub frame: Option<usize>,
    /// Part of the room's picture (a block).
    pub fixed: bool,
}

/// A room with its objects: drawn as the Kit draws it.
#[derive(Clone, Debug, Default)]
pub struct Scene {
    pub frames: Vec<Frame>,
    /// The floor's and the walls' frames (indices).
    pub floor: Option<usize>,
    pub wall_x: Option<usize>,
    pub wall_y: Option<usize>,
    pub nx: u8,
    pub ny: u8,
    pub doors_x: u8,
    pub doors_y: u8,
    /// In the Kit's slot order (statics from the top slot down).
    pub objs: Vec<Obj>,
}

impl Scene {
    /// The background: floor, walls, then the blocks in x + y + z order
    /// (ties: the lowest slot first, as iso2_bg_blocks finds them).
    pub fn background(&self) -> Picture {
        let mut p = Picture::default();
        let put = |p: &mut Picture, b: Bx, f: usize| {
            let fr = &self.frames[f];
            let (r, px, py) = place(&b, fr);
            if r.cols > 0 {
                p.draw(fr, px, py);
            }
        };
        if let Some(f) = self.floor {
            for j in 0..self.ny {
                for i in 0..self.nx {
                    put(&mut p, Bx::new(i * CELL, j * CELL, 0, CELL, CELL, 0), f);
                }
            }
        }
        if let Some(f) = self.wall_x {
            for i in 0..self.nx {
                if self.doors_x & (1 << i) == 0 {
                    put(&mut p, Bx::new(i * CELL, 0, 0, CELL, 0, 0), f);
                }
            }
        }
        if let Some(f) = self.wall_y {
            for j in 0..self.ny {
                if self.doors_y & (1 << j) == 0 {
                    put(&mut p, Bx::new(0, j * CELL, 0, 0, CELL, 0), f);
                }
            }
        }
        let key = |b: &Bx| (((b.x as u16 + b.y as u16) >> 1) as u8).wrapping_add(b.z >> 1);
        let mut fixed: Vec<usize> = (0..self.objs.len()).filter(|&i| self.objs[i].fixed && self.objs[i].frame.is_some()).collect();
        fixed.sort_by_key(|&i| (key(&self.objs[i].bx), i));
        for i in fixed {
            put(&mut p, self.objs[i].bx, self.objs[i].frame.unwrap());
        }
        p
    }

    /// The whole room as iso_frame leaves it: the background, then every
    /// object back to front.
    pub fn render(&self) -> Picture {
        let mut p = self.background();
        let shown: Vec<usize> = (0..self.objs.len()).filter(|&i| self.objs[i].frame.is_some()).collect();
        for i in self.order(&shown) {
            let o = &self.objs[i];
            let fr = &self.frames[o.frame.unwrap()];
            let (r, px, py) = place(&o.bx, fr);
            if r.cols > 0 {
                p.draw(fr, px, py);
            }
        }
        p
    }

    pub fn rect(&self, i: usize) -> Rect {
        match self.objs[i].frame {
            Some(f) => place(&self.objs[i].bx, &self.frames[f]).0,
            None => Rect::default(),
        }
    }

    /// The drawing order of `list` (indices): first those with nothing
    /// left behind them, a cycle broken by the smallest x + y + z.
    pub fn order(&self, list: &[usize]) -> Vec<usize> {
        let n = list.len();
        let rects: Vec<Rect> = list.iter().map(|&i| self.rect(i)).collect();
        let mut bef = vec![Vec::new(); n];
        for i in 0..n {
            for j in i + 1..n {
                if rects[i].meets(&rects[j]) {
                    let (a, b) = (&self.objs[list[i]].bx, &self.objs[list[j]].bx);
                    if behind(b, a) {
                        bef[i].push(j);
                    } else if behind(a, b) {
                        bef[j].push(i);
                    }
                }
            }
        }
        let mut left = vec![true; n];
        let mut out = Vec::with_capacity(n);
        for _ in 0..n {
            let pick = (0..n).find(|&i| left[i] && bef[i].iter().all(|&j| !left[j])).unwrap_or_else(|| {
                let key = |b: &Bx| (((b.x as u16 + b.y as u16) >> 1) as u8).wrapping_add(b.z >> 1);
                (0..n).filter(|&i| left[i]).min_by_key(|&i| (key(&self.objs[list[i]].bx), i)).unwrap()
            });
            left[pick] = false;
            out.push(list[pick]);
        }
        out
    }

    /// Pairs of objects whose boxes interpenetrate (no order between them).
    pub fn tangles(&self) -> Vec<(usize, usize)> {
        let mut v = Vec::new();
        for i in 0..self.objs.len() {
            for j in i + 1..self.objs.len() {
                if self.objs[i].bx.overlaps(&self.objs[j].bx) {
                    v.push((i, j));
                }
            }
        }
        v
    }
}

/// Measured drawing costs (T-states, uncontended; the K8 spike on the
/// 48K: docs/kit2/PROGRESS.md "K8"; ROOM and FRAME set by kit8.toml's
/// iso_room and iso_frame on Cogwhistle). Estimates from them, for the
/// studio's cost bar.
pub mod cost {
    /// iso_frame's fixed part and per object looked at.
    pub const FRAME: u32 = 600;
    pub const PER_OBJECT: u32 = 40;
    /// A rectangle: set-up, a line restored and copied, a byte of both.
    pub const RECT: u32 = 1200;
    pub const RECT_LINE: u32 = 180;
    pub const RECT_BYTE: u32 = 42;
    /// An object drawn: set-up, a line, a byte.
    pub const DRAW: u32 = 600;
    pub const DRAW_LINE: u32 = 45;
    pub const DRAW_BYTE: u32 = 46;
    /// Sorting: a pair compared.
    pub const PAIR: u32 = 400;
    /// iso_room: the fixed part (clear, attributes, the picture copied twice).
    pub const ROOM: u32 = 400_000;
    /// iso_move: a move's fixed part, an axis, an object looked at (the
    /// contract's mid-range; the collision candidates are a few).
    pub const MOVE: u32 = 200;
    pub const MOVE_AXIS: u32 = 1_400;
    pub const MOVE_OBJECT: u32 = 180;
}

/// T-states iso_room takes to draw `s`'s background (an estimate).
pub fn room_cost(s: &Scene) -> u32 {
    let mut t = cost::ROOM;
    let mut add = |f: usize| {
        let fr = &s.frames[f];
        t += cost::DRAW + fr.sprite.height as u32 * (cost::DRAW_LINE + cost::DRAW_BYTE * fr.bytes() as u32);
    };
    if let Some(f) = s.floor {
        for _ in 0..s.nx as usize * s.ny as usize {
            add(f);
        }
    }
    for (f, n, doors) in [(s.wall_x, s.nx, s.doors_x), (s.wall_y, s.ny, s.doors_y)] {
        if let Some(f) = f {
            for i in 0..n {
                if doors & (1 << i) == 0 {
                    add(f);
                }
            }
        }
    }
    for o in s.objs.iter().filter(|o| o.fixed) {
        if let Some(f) = o.frame {
            add(f);
        }
    }
    t
}

/// T-states one iso_frame takes when every object that is not fixed
/// moves by (dx, dy) pixels on the screen (an estimate: its rectangle,
/// the objects drawn in it, the sort), with each one's iso_move.
pub fn update_cost(s: &Scene, dx: i32, dy: i32) -> u32 {
    let mut t = cost::FRAME + cost::PER_OBJECT * s.objs.len() as u32;
    for i in 0..s.objs.len() {
        if s.objs[i].fixed || s.objs[i].frame.is_none() {
            continue;
        }
        t += cost::MOVE + 2 * cost::MOVE_AXIS + cost::MOVE_OBJECT * s.objs.len() as u32;
        let r = s.rect(i);
        if r.cols == 0 {
            continue;
        }
        let cols = r.cols as u32 + (dx.unsigned_abs() + 7) / 8;
        let lines = r.lines as u32 + dy.unsigned_abs();
        t += cost::RECT + lines * (cost::RECT_LINE + cost::RECT_BYTE * cols);
        let grown = Rect { col: r.col.saturating_sub(1), cols: cols as u8 + 1, top: r.top.saturating_sub(dy.unsigned_abs() as u8), lines: lines as u8 };
        let mut n = 0u32;
        for j in 0..s.objs.len() {
            let rj = s.rect(j);
            if rj.meets(&grown) && (!s.objs[j].fixed || behind(&s.objs[i].bx, &s.objs[j].bx)) {
                let fr = &s.frames[s.objs[j].frame.unwrap()];
                let ln = (rj.lines as u32).min(lines);
                t += cost::DRAW + ln * (cost::DRAW_LINE + cost::DRAW_BYTE * fr.bytes() as u32);
                n += 1;
            }
        }
        t += cost::PAIR * n * n.saturating_sub(1) / 2;
    }
    t
}
