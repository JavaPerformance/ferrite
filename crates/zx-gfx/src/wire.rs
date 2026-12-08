//! The reference renderer of the Game Kit's 3D module (games/kit/wire.asm):
//! the same pipeline in the same integer arithmetic, so a frame drawn here
//! equals the Z80's pixel for pixel (tests/wire.rs in ferrite-games).
//!
//! Coordinates: x right, y up, z forward (away from the camera). World
//! positions are i16; orientations are three fx14 vectors (16384 = 1),
//! the object's axes in the world: side (x), up (y), nose (z).
//!
//! Per instance ([`Wire::draw`]):
//!
//! 1. D = position - camera; |D| must be below 16384 on each axis.
//! 2. T = C7 D (camera space): C7 is the camera's rows in s0.7 (128 = 1,
//!    clamped to 127); D splits into D >> 7 and D & 127 so the products
//!    are 8 x 8 bits: T = C7 (D >> 7) + (C7 (D & 127)) >> 7.
//! 3. Culled when |T| >= 16384 on an axis, behind the near plane
//!    (T.z + R <= 128, R = radius << shift), or outside the 90-degree
//!    view cone (|T.x| - T.z >= 2R, the same for y). Far (T.z >> 6 > R):
//!    one dot at T's projection.
//! 4. M = C7 R7 / 128, rounded (camera from object, s0.7).
//! 5. Back faces: T' = T >> a and cam' = -M^T T' >> b (both scaled into
//!    bytes); face f is visible when n . cam' > d << (7 + shift - a - b).
//! 6. An edge is drawn when one of its faces is visible (or it has none).
//!    Its vertices, each once: V = T + (M v) >> (7 - shift); projected
//!    when V.z >= 128 (x * 128 / z, rounded down in size, at most 32512).
//! 7. An edge with one end behind the near plane is cut there in 3D
//!    (rounded); the near point projects to (cx + X, cy - Y).
//! 8. The 2D line: gx_line_clip ([`raster::clip_line`]) against the view.

use crate::model::{ALL_EDGES, Object, PLANET};
use crate::raster::{self, Mode, View};

/// The near plane (camera space z); its projection is 1:1.
pub const NEAR: i32 = 128;
/// The largest projected offset from the centre.
pub const QMAX: u32 = 32512;
/// One (fx14).
pub const ONE: i16 = 16384;
/// Instance flag: not drawn.
pub const HIDE: u8 = 1;
/// Instance flags: the cache slot (bits 3-5) times this; bits 1-2 the
/// update period's log (w3_period).
pub const SLOT: u8 = 8;

/// fx14 to s0.7 (x 128, rounded, within +-127).
pub fn r7(v: i16) -> i8 {
    ((v as i32 + 64) >> 7).clamp(-127, 127) as i8
}

/// An instance: position and orientation (or a camera).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Inst {
    pub pos: [i16; 3],
    /// side, up, nose: the object's axes in the world (fx14).
    pub axes: [[i16; 3]; 3],
    pub flags: u8,
}

impl Inst {
    /// At `pos`, unrotated.
    pub fn at(pos: [i16; 3]) -> Inst {
        Inst { pos, axes: [[ONE, 0, 0], [0, ONE, 0], [0, 0, ONE]], flags: 0 }
    }

    /// The 32 bytes of a `w3_inst`: object pointer, position, side, up,
    /// nose, flags, 5 user bytes.
    pub fn to_bytes(&self, obj: u16) -> [u8; 32] {
        let mut b = [0u8; 32];
        b[0..2].copy_from_slice(&obj.to_le_bytes());
        for k in 0..3 {
            b[2 + 2 * k..4 + 2 * k].copy_from_slice(&self.pos[k].to_le_bytes());
        }
        for a in 0..3 {
            for k in 0..3 {
                let at = 8 + 6 * a + 2 * k;
                b[at..at + 2].copy_from_slice(&self.axes[a][k].to_le_bytes());
            }
        }
        b[26] = self.flags;
        b
    }

    pub fn from_bytes(b: &[u8]) -> Inst {
        let w = |at: usize| i16::from_le_bytes([b[at], b[at + 1]]);
        let mut i = Inst::at([w(2), w(4), w(6)]);
        for a in 0..3 {
            for k in 0..3 {
                i.axes[a][k] = w(8 + 6 * a + 2 * k);
            }
        }
        i.flags = b[26];
        i
    }
}

/// The signed fx14 product w3 uses: |a| |b| >> 14 with a's and b's sign
/// (rounded towards zero).
pub fn mul14(a: i16, b: i16) -> i16 {
    let m = ((a as i32).unsigned_abs() * (b as i32).unsigned_abs()) >> 14;
    let m = m as u16 as i16;
    if (a < 0) != (b < 0) { m.wrapping_neg() } else { m }
}

/// w3_turn's product, about a * e / 1024: a's rounded high byte (wrapping
/// as an i8 like the Z80's) times e (mx_mul8s), then >> 2 (rounded down).
pub fn mul_turn(a: i16, e: i8) -> i16 {
    let h = ((a as u16 >> 8) as u8).wrapping_add(((a as u16 >> 7) & 1) as u8) as i8;
    ((h as i32 * e as i32) >> 2) as i16
}

/// The sine table mx_sin14 reads (fx14, the rounded quarter wave).
pub fn sin14(a: u8) -> i16 {
    let q = |k: u32| (16384.0 * (2.0 * std::f64::consts::PI * k as f64 / 256.0).sin()).round() as i16;
    match a {
        0..=64 => q(a as u32),
        65..=128 => q(128 - a as u32),
        129..=192 => -q(a as u32 - 128),
        _ => -q(256 - a as u32),
    }
}

pub fn cos14(a: u8) -> i16 {
    sin14(a.wrapping_add(64))
}

/// The byte sine table mx_sin reads: sin14 in 128ths, rounded, at most
/// 127 in size.
pub fn sin8(a: u8) -> i8 {
    let s = sin14(a) as i32;
    let m = ((s.abs() + 64) >> 7).min(127);
    (if s < 0 { -m } else { m }) as i8
}

/// w3_matrix: the axes for yaw (about y), then pitch (about the side;
/// positive lifts the nose), then roll (about the nose; positive lifts
/// the side), angles in 256ths of a turn: products of byte sines and
/// cosines (128ths), fx14 directly (1 is 127 x 127: within about 1 %).
pub fn matrix(yaw: u8, pitch: u8, roll: u8) -> [[i16; 3]; 3] {
    let s = |a: u8| sin8(a) as i16;
    let c = |a: u8| sin8(a.wrapping_add(64)) as i16;
    let (cy, sy, cp, sp, cr, sr) = (c(yaw), s(yaw), c(pitch), s(pitch), c(roll), s(roll));
    let t1 = r7(sp * sr) as i16;
    let t2 = r7(sp * cr) as i16;
    let side = [cy * cr - sy * t1, cp * sr, -(sy * cr) - cy * t1];
    let up = [-(cy * sr) - sy * t2, cp * cr, sy * sr - cy * t2];
    let nose = [sy * cp, sp * 128, cy * cp];
    [side, up, nose]
}

/// w3_turn: rotate about one of the instance's axes (0 side: pitch,
/// 1 up: yaw, 2 nose: roll) by e / 1024 radians, a shear pair that keeps
/// the vectors nearly orthonormal: first u += v e, then v -= u e (u, v:
/// pitch nose, up; yaw nose, side; roll side, up), the same senses as
/// [`matrix`].
pub fn turn(axes: &mut [[i16; 3]; 3], axis: u8, e: i8) {
    let (u, v) = match axis {
        0 => (2, 1), // pitch: nose towards up
        1 => (2, 0), // yaw: nose towards side
        _ => (0, 1), // roll: side towards up
    };
    #[allow(clippy::needless_range_loop)] // u's new value feeds v's
    for k in 0..3 {
        axes[u][k] = axes[u][k].wrapping_add(mul_turn(axes[v][k], e));
        axes[v][k] = axes[v][k].wrapping_sub(mul_turn(axes[u][k], e));
    }
}

/// w3_orthonormalise: the nose to length 1, up made square to it and of
/// length 1, side = up x nose.
pub fn orthonormalise(axes: &mut [[i16; 3]; 3]) {
    fn norm(v: &mut [i16; 3]) {
        let l2: u64 = v.iter().map(|c| ((*c as i32).unsigned_abs() as u64).pow(2)).sum();
        let l2 = l2.min(u32::MAX as u64) as u32;
        let len = (l2 as f64).sqrt() as u32;
        let len = (len.saturating_sub(2)..=len + 2).filter(|q| (*q as u64) * (*q as u64) <= l2 as u64).max().unwrap_or(0);
        if len == 0 {
            return;
        }
        for c in v.iter_mut() {
            let m = (((*c as i32).unsigned_abs()) << 14) / len;
            let m = m.min(32767) as i16;
            *c = if *c < 0 { -m } else { m };
        }
    }
    norm(&mut axes[2]);
    let n = axes[2];
    let dot = mul14(axes[1][0], n[0]).wrapping_add(mul14(axes[1][1], n[1])).wrapping_add(mul14(axes[1][2], n[2]));
    for (k, nk) in n.iter().enumerate() {
        axes[1][k] = axes[1][k].wrapping_sub(mul14(dot, *nk));
    }
    norm(&mut axes[1]);
    let u = axes[1];
    axes[0] = [
        mul14(u[1], n[2]).wrapping_sub(mul14(u[2], n[1])),
        mul14(u[2], n[0]).wrapping_sub(mul14(u[0], n[2])),
        mul14(u[0], n[1]).wrapping_sub(mul14(u[1], n[0])),
    ];
}

/// What one w3_draw did (w3_stat, and w3_t).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Drawn {
    /// Camera-space position (unless hidden or more than 16383 from the
    /// camera on an axis): what w3_draw leaves in w3_t.
    pub t: Option<[i16; 3]>,
    /// Not culled (NZ).
    pub drawn: bool,
    /// Drawn as one dot (far away).
    pub dot: bool,
    /// Faces seen (all of them for an ALL_EDGES object), edges drawn,
    /// vertices computed, edges cut at the near plane: w3_stat.
    pub faces: u8,
    pub edges: u8,
    pub verts: u8,
    pub near_cuts: u8,
    /// Pixels drawn (not in w3_stat: for cost estimates).
    pub pixels: u32,
    /// Redrawn from its cache slot, shifted (w3_cached): `edges` is then
    /// the lines redrawn.
    pub cached: bool,
}

/// A cache slot (W3_CACHE): the lines an instance's last full draw gave
/// w3_line, with where and when.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cache {
    /// The instance's and the object's addresses (the Z80's).
    pub owner: (u16, u16),
    /// Lines recorded, 0xFF: none (emptied, or more than the slot holds).
    pub n: u8,
    /// The update (w3_frame) it was recorded in.
    pub when: u8,
    /// The centre on the screen then, and the radius (at most 255).
    pub at: (i16, i16),
    pub r: u8,
    pub lines: Vec<[i16; 4]>,
}

/// The circle's points (W3_PLANETS): for k = 0..15 and 0 again, bits 0-2
/// the offset for cos 16k (of 0, 49, 91, 118, 127), bit 3 its sign, bits
/// 4-6 and 7 the sine's.
const PLANET_PTS: [u8; 17] = [0x04, 0x13, 0x22, 0x31, 0x40, 0x39, 0x2A, 0x1B, 0x0C, 0x9B, 0xAA, 0xB9, 0xC0, 0xB1, 0xA2, 0x93, 0x04];

/// The kernel: C v with 16-bit wrapping sums of exact 8 x 8 products.
fn kern(c: &[[i8; 3]; 3], v: [i8; 3]) -> [i16; 3] {
    let mut s = [0i16; 3];
    for i in 0..3 {
        for j in 0..3 {
            s[i] = s[i].wrapping_add(c[i][j] as i16 * v[j] as i16);
        }
    }
    s
}

/// r7 of an i16 (w3's `.r7`): (v + 64) >> 7 within +-127.
fn r7i(v: i16) -> i8 {
    r7(v)
}

/// The pipeline's state: the view, the camera, the drawing mode, the
/// erase log.
#[derive(Clone, Debug)]
pub struct Wire {
    pub view: View,
    pub cx: u8,
    pub cy: u8,
    pub cam: [i16; 3],
    pub c7: [[i8; 3]; 3],
    pub mode: Mode,
    /// Every line passed to w3_line (and star), as given (REDRAW, XOR).
    pub log: Vec<[i16; 4]>,
    /// W3_LINES in the logged modes: lines beyond it are not drawn.
    pub cap: Option<usize>,
    /// Pixels drawn so far (for cost estimates).
    pub pixels: u64,
    /// W3_CACHES slots (none: no caching), W3_CLINES lines each.
    pub caches: Vec<Cache>,
    pub clines: usize,
    /// Updates (w3_frame: [`Wire::next_update`]) and the lag allowed in
    /// pixels (w3_lag).
    pub frame: u8,
    pub lag: u8,
    /// W3_PLANETS: objects with [`PLANET`] are circles.
    pub planets: bool,
    rec: Option<usize>,
}

impl Wire {
    /// w3_init: the projection centre is the view's middle.
    pub fn new(view: View) -> Wire {
        let cx = (view[0] as u16 + view[2] as u16).div_ceil(2) as u8;
        let cy = (view[1] as u16 + view[3] as u16).div_ceil(2) as u8;
        Wire { view, cx, cy, cam: [0; 3], c7: [[0; 3]; 3], mode: Mode::Or, log: Vec::new(), cap: None, pixels: 0, caches: Vec::new(), clines: 0, frame: 0, lag: 2, planets: false, rec: None }
    }

    /// w3_init with W3_CACHES slots of W3_CLINES lines: all empty.
    pub fn with_caches(mut self, slots: usize, clines: usize) -> Wire {
        self.caches = vec![Cache { n: 0xFF, ..Default::default() }; slots];
        self.clines = clines;
        self
    }

    /// w3_begin's count of updates (with caches).
    pub fn next_update(&mut self) {
        self.frame = self.frame.wrapping_add(1);
    }

    /// w3_period: the instance's update period from its apparent turn
    /// (256ths of a radian an update): the longest of 1, 2, 4, 8 updates
    /// for which the turn times its slot's radius on the screen (0
    /// without a record: the next draw records) stays within `lag` pixels.
    pub fn period(&self, inst: &mut Inst, turn: u8) {
        let slot = ((inst.flags >> 3) & 7) as usize;
        let mut per = 0u8;
        if let Some(c) = self.caches.get(slot) {
            let r = if c.n == 0xFF { 0 } else { c.r };
            let mut m = (r as u32 * turn as u32) >> 8;
            loop {
                m *= 2;
                if m > self.lag as u32 {
                    break;
                }
                per += 1;
                if per >= 3 {
                    break;
                }
            }
        }
        inst.flags = (inst.flags & 0xF9) | (per << 1);
    }

    /// w3_camera.
    pub fn camera(&mut self, cam: &Inst) {
        self.cam = cam.pos;
        for i in 0..3 {
            for k in 0..3 {
                self.c7[i][k] = r7(cam.axes[i][k]);
            }
        }
    }

    /// Room in the log (always without a cap); logs the line.
    fn logged(&mut self, l: [i16; 4]) -> bool {
        if self.cap.is_some_and(|c| self.log.len() >= c) {
            return false;
        }
        self.log.push(l);
        true
    }

    /// w3_line: a line between i16 points, clipped to the view.
    pub fn line(&mut self, buf: &mut [u8], p: (i32, i32), q: (i32, i32)) {
        let l = [p.0 as i16, p.1 as i16, q.0 as i16, q.1 as i16];
        if let Some(s) = self.rec {
            let c = &mut self.caches[s];
            if (c.n as usize) < self.clines {
                c.lines.push(l);
                c.n += 1;
            } else {
                c.n = 0xFF;
            }
        }
        if !self.logged(l) {
            return;
        }
        if let Some((a, b)) = raster::clip_line(p, q, self.view) {
            self.pixels += (a.0 - b.0).abs().max((a.1 - b.1).abs()) as u64 + 1;
            raster::draw_line(buf, (a.0 as u8, a.1 as u8), (b.0 as u8, b.1 as u8), self.mode);
        }
    }

    /// A star: one pixel inside the view (logged as a 1-pixel line).
    pub fn dot(&mut self, buf: &mut [u8], x: u8, y: u8) {
        if self.logged([x as i16, y as i16, x as i16, y as i16]) {
            self.pixels += 1;
            raster::put(buf, x, y, self.mode);
        }
    }

    /// The erase for the logged modes: every logged line again (REDRAW in
    /// clear mode, XOR in XOR), the log emptied.
    pub fn erase(&mut self, buf: &mut [u8], mode: Mode) {
        for l in std::mem::take(&mut self.log) {
            raster::draw_line_clip(buf, (l[0] as i32, l[1] as i32), (l[2] as i32, l[3] as i32), self.view, mode);
        }
    }

    /// Project a camera-space point in front of the near plane: the centre
    /// + c * 128 / z towards zero (at most 32512), y up.
    pub fn project(&self, v: [i32; 3]) -> (i32, i32) {
        let q = |c: i32| ((c.unsigned_abs() * 128) / v[2] as u32).min(QMAX) as i32;
        let (qx, qy) = (q(v[0]), q(v[1]));
        (self.cx as i32 + if v[0] < 0 { -qx } else { qx }, self.cy as i32 - if v[1] < 0 { -qy } else { qy })
    }

    /// The camera-space position of a world point (w3_t), unless more than
    /// 16383 from the camera on an axis, before or after the rotation.
    pub fn to_camera(&self, p: [i16; 3]) -> Option<[i16; 3]> {
        let (mut dh, mut dl) = ([0i8; 3], [0i8; 3]);
        for k in 0..3 {
            let d = p[k] as i32 - self.cam[k] as i32;
            if !(-16384..=16383).contains(&d) {
                return None;
            }
            dh[k] = (d >> 7) as i8;
            dl[k] = (d & 127) as i8;
        }
        let lo = kern(&self.c7, dl);
        let hi = kern(&self.c7, dh);
        let t = [0, 1, 2].map(|i| hi[i].wrapping_add(lo[i] >> 7));
        t.iter().all(|c| (-16383..=16383).contains(c)).then_some(t)
    }

    /// w3_project: a world point on the screen when it is in front of the
    /// near plane and inside the view; also its camera-space position.
    pub fn project_world(&self, p: [i16; 3]) -> (Option<[i16; 3]>, Option<(u8, u8)>) {
        let Some(t) = self.to_camera(p) else { return (None, None) };
        if (t[2] as i32) < NEAR {
            return (Some(t), None);
        }
        let (x, y) = self.project([t[0] as i32, t[1] as i32, t[2] as i32]);
        (Some(t), (raster::outcode((x, y), self.view) == 0).then_some((x as u8, y as u8)))
    }

    /// The point where the edge from `p` (in front) to `q` (behind) meets
    /// the near plane, on the screen: rounded, within +-32512 of the centre.
    fn near_point(&self, p: [i32; 3], q: [i32; 3]) -> (i32, i32) {
        let den = (p[2] - q[2]) as u64;
        let num = (p[2] - NEAR) as u64;
        let at = |k: usize| {
            let d = q[k] - p[k];
            let m = ((d.unsigned_abs() as u64 * num + den / 2) / den) as i32;
            (p[k] + if d < 0 { -m } else { m }).clamp(-(QMAX as i32), QMAX as i32)
        };
        (self.cx as i32 + at(0), self.cy as i32 - at(1))
    }

    /// w3_draw: one instance into `buf`.
    pub fn draw(&mut self, obj: &Object, inst: &Inst, buf: &mut [u8]) -> Drawn {
        self.draw_at(obj, inst, buf, (0, 0))
    }

    /// w3_draw of the instance and object at these (Z80) addresses: the
    /// cache slots' owners.
    pub fn draw_at(&mut self, obj: &Object, inst: &Inst, buf: &mut [u8], owner: (u16, u16)) -> Drawn {
        let before = self.pixels;
        self.rec = None;
        let mut out = self.draw_(obj, inst, buf, owner);
        self.rec = None;
        out.pixels = (self.pixels - before) as u32;
        out
    }

    /// The slot's lines shifted (true), or a full draw to record (rec).
    fn cache(&mut self, inst: &Inst, t: [i32; 3], rw: i32, owner: (u16, u16), buf: &mut [u8], out: &mut Drawn) -> bool {
        let per = (inst.flags >> 1) & 3;
        let slot = ((inst.flags >> 3) & 7) as usize;
        if per == 0 || slot >= self.caches.len() {
            return false;
        }
        let mask = (1u8 << per) - 1;
        let due = self.frame.wrapping_add(slot as u8) & mask == 0;
        if t[2] < NEAR {
            self.caches[slot].n = 0xFF;
            return false;
        }
        let (sx, sy) = self.project(t);
        let (sx, sy) = (sx as i16, sy as i16);
        let q = ((rw as u32 * 128) / t[2] as u32).min(QMAX);
        let r = q.min(255) as u8;
        let frame = self.frame;
        let c = &mut self.caches[slot];
        let ok = !due && c.owner == owner && c.n != 0xFF && frame.wrapping_sub(c.when) <= mask && r.abs_diff(c.r) <= self.lag;
        if ok {
            out.cached = true;
            out.edges = c.n;
            let (dx, dy) = (sx.wrapping_sub(c.at.0), sy.wrapping_sub(c.at.1));
            for l in c.lines.clone() {
                let p = (l[0].wrapping_add(dx) as i32, l[1].wrapping_add(dy) as i32);
                let q = (l[2].wrapping_add(dx) as i32, l[3].wrapping_add(dy) as i32);
                self.line(buf, p, q);
            }
            return true;
        }
        *c = Cache { owner, n: 0, when: frame, at: (sx, sy), r, lines: Vec::new() };
        self.rec = Some(slot);
        false
    }

    /// A planet: 16 lines around the centre's projection, the radius on
    /// the screen q = rw * 128 / z, offsets (q m) >> 7 (i16, wrapping).
    fn planet(&mut self, t: [i32; 3], rw: i32, buf: &mut [u8]) {
        if t[2] < NEAR {
            return;
        }
        let (sx, sy) = self.project(t);
        let q = ((rw as u32 * 128) / t[2] as u32).min(QMAX);
        let u = [0u32, 49, 91, 118, 127].map(|m| ((q * m) >> 7) as i16);
        let pt = |b: u8| {
            let c = u[(b & 7) as usize];
            let s = u[((b >> 4) & 7) as usize];
            let x = (sx as i16).wrapping_add(if b & 8 != 0 { c.wrapping_neg() } else { c });
            let y = (sy as i16).wrapping_add(if b & 0x80 == 0 { s.wrapping_neg() } else { s });
            (x as i32, y as i32)
        };
        let mut prev = pt(PLANET_PTS[0]);
        for &b in &PLANET_PTS[1..] {
            let p = pt(b);
            self.line(buf, prev, p);
            prev = p;
        }
    }

    fn draw_(&mut self, obj: &Object, inst: &Inst, buf: &mut [u8], owner: (u16, u16)) -> Drawn {
        let mut out = Drawn::default();
        if inst.flags & HIDE != 0 {
            return out;
        }
        let Some(t16) = self.to_camera(inst.pos) else { return out };
        out.t = Some(t16);
        let t = t16.map(|c| c as i32);
        let rw = (obj.radius as i32) << obj.shift;
        if t[2] + rw <= NEAR || t[0].abs() - t[2] >= 2 * rw || t[1].abs() - t[2] >= 2 * rw {
            return out;
        }
        out.drawn = true;
        if (t[2] >> 6) > rw {
            out.dot = true;
            let p = self.project(t);
            self.line(buf, p, p);
            return out;
        }
        if !self.caches.is_empty() && self.cache(inst, t, rw, owner, buf, &mut out) {
            return out;
        }
        if self.planets && obj.flags & PLANET != 0 {
            self.planet(t, rw, buf);
            return out;
        }
        // M = C7 R7 / 128 (rounded, s0.7).
        let a7 = inst.axes.map(|ax| ax.map(r7));
        let mut m = [[0i8; 3]; 3];
        for j in 0..3 {
            let s = kern(&self.c7, a7[j]);
            for i in 0..3 {
                m[i][j] = r7i(s[i]);
            }
        }
        let all = obj.flags & ALL_EDGES != 0;
        let mut vis = vec![true; obj.faces.len()];
        if all {
            out.faces = obj.faces.len() as u8;
        } else {
            // The camera in object space, in bytes: cam = -(M^T (T >> a)) >> b.
            let big = t16.iter().fold(0u16, |o, c| o | c.unsigned_abs());
            let a = (0..16).find(|a| big >> a <= 127).unwrap();
            let tp = t16.map(|c| (c >> a) as i8);
            let mt = [0, 1, 2].map(|j| [0, 1, 2].map(|i| m[i][j]));
            let cam = kern(&mt, tp).map(|c| c.wrapping_neg());
            let big = cam.iter().fold(0u16, |o, c| o | c.unsigned_abs());
            let b = (0..16).find(|b| big >> b <= 127).unwrap();
            let cc = cam.map(|c| (c >> b) as i8);
            let e = 7 + obj.shift as i32 - a - b;
            for (f, v) in obj.faces.iter().zip(vis.iter_mut()) {
                let lhs = kern(&[cc, [0; 3], [0; 3]], f.n)[0];
                *v = if e >= 0 { (lhs.wrapping_sub(1) >> e) >= f.d } else { lhs > (f.d >> -e) };
                out.faces += *v as u8;
            }
        }
        // Vertices, on demand: V = T + (M v) >> (7 - shift).
        let mut cache: Vec<Option<([i32; 3], bool)>> = vec![None; obj.verts.len()];
        let mut vertex = |v: usize, out: &mut Drawn| -> ([i32; 3], bool) {
            if let Some(c) = cache[v] {
                return c;
            }
            out.verts += 1;
            let s = kern(&m, obj.verts[v]);
            let c = [0, 1, 2].map(|i| t16[i].wrapping_add(s[i] >> (7 - obj.shift)) as i32);
            let r = (c, c[2] >= NEAR);
            cache[v] = Some(r);
            r
        };
        for e in &obj.edges {
            let f = |x: u8| x != 0xFF && vis[x as usize];
            if !(all || e[2] == 0xFF || f(e[2]) || f(e[3])) {
                continue;
            }
            out.edges += 1;
            let (p, pf) = vertex(e[0] as usize, &mut out);
            let (q, qf) = vertex(e[1] as usize, &mut out);
            match (pf, qf) {
                (true, true) => {
                    let (a, b) = (self.project(p), self.project(q));
                    self.line(buf, a, b);
                }
                (true, false) => {
                    out.near_cuts += 1;
                    let (a, b) = (self.project(p), self.near_point(p, q));
                    self.line(buf, a, b);
                }
                (false, true) => {
                    out.near_cuts += 1;
                    let (a, b) = (self.near_point(q, p), self.project(q));
                    self.line(buf, a, b);
                }
                (false, false) => {}
            }
        }
        out
    }
}

/// The starfield (w3_stars): screen-space stars. A star is an offset from
/// the centre in 64ths of a pixel (x right, y down) and an expansion
/// shift n: a frame at speed s moves it out by s/2^n of its offset, and
/// n falls by one (to 1) each time its age passes a multiple of 16 (age
/// grows by s). Roll turns the stars about the centre by roll/64 radian
/// (one shear pair), pitch moves them 2 pixels a step. A star that
/// leaves the view comes back near the centre.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stars {
    /// x, y (i16, 64ths of a pixel), n, age.
    pub stars: Vec<(i16, i16, u8, u8)>,
    pub seed: u16,
}

fn inside(v: i16) -> bool {
    (-16384..=16383).contains(&v)
}

impl Stars {
    /// The generator (a 16-bit xorshift, 7, 9, 8).
    pub fn rnd(&mut self) -> u16 {
        let mut s = self.seed;
        s ^= s << 7;
        s ^= s >> 9;
        s ^= s << 8;
        self.seed = s;
        s
    }

    /// A new star within +-16 pixels of the centre.
    pub fn respawn(&mut self, i: usize) {
        let r = self.rnd();
        let x = ((r & 0x07FF) as i16 - 0x400) | 1;
        let r2 = self.rnd();
        let y = (r2 & 0x07FF) as i16 - 0x400;
        self.stars[i] = (x, y, 6, (r >> 12) as u8);
    }

    /// w3_stars_init: `n` stars spread over +-128 x +-64 pixels.
    pub fn new(n: usize, seed: u16) -> Stars {
        let mut s = Stars { stars: Vec::with_capacity(n), seed: if seed == 0 { 1 } else { seed } };
        for _ in 0..n {
            let r = s.rnd();
            let r2 = s.rnd();
            s.stars.push(((r & 0x3FFF) as i16 - 0x2000, (r2 & 0x1FFF) as i16 - 0x1000, 4, (r2 >> 12) as u8));
        }
        s
    }

    /// w3_stars: `speed` out, `roll` and `pitch`, then each star plotted.
    pub fn step(&mut self, w: &mut Wire, buf: &mut [u8], speed: u8, roll: i8, pitch: i8) {
        for i in 0..self.stars.len() {
            let (mut x, mut y, mut n, mut age) = self.stars[i];
            if speed > 0 && inside(x) && inside(y) {
                x = x.wrapping_add((x >> n).wrapping_mul(speed as i16));
                y = y.wrapping_add((y >> n).wrapping_mul(speed as i16));
                let old = age;
                age = age.wrapping_add(speed);
                if (old ^ age) & 0xF0 != 0 && n > 1 {
                    n -= 1;
                }
            }
            if roll != 0 {
                x = x.wrapping_sub((y >> 6).wrapping_mul(roll as i16));
                y = y.wrapping_add((x >> 6).wrapping_mul(roll as i16));
            }
            y = y.wrapping_add((pitch as i16).wrapping_mul(128));
            self.stars[i] = (x, y, n, age);
            if !inside(x) || !inside(y) {
                self.respawn(i);
                continue;
            }
            let (sx, sy) = (w.cx as i32 + (x as i32 >> 6), w.cy as i32 + (y as i32 >> 6));
            if raster::outcode((sx, sy), w.view) != 0 {
                self.respawn(i);
                continue;
            }
            w.dot(buf, sx as u8, sy as u8);
        }
    }
}

/// A frame drawn from scratch (CLEAR): every instance, then nothing else.
pub fn render(w: &mut Wire, objects: &[(&Object, Inst)]) -> (Vec<u8>, Vec<Drawn>) {
    let mut buf = vec![0u8; 6144];
    w.mode = Mode::Or;
    w.log.clear();
    let d = objects.iter().map(|(o, i)| w.draw(o, i, &mut buf)).collect();
    (buf, d)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{make_model, parse_model};

    fn cube() -> Object {
        let m = parse_model(
            "shift = 2\nvertices = [[-30,-30,-30],[30,-30,-30],[30,30,-30],[-30,30,-30],[-30,-30,30],[30,-30,30],[30,30,30],[-30,30,30]]\n\
             faces = [[0,1,2,3],[4,5,6,7],[0,1,5,4],[2,3,7,6],[1,2,6,5],[0,3,7,4]]",
        )
        .unwrap();
        make_model(&m).unwrap().0
    }

    #[test]
    fn a_cube_ahead_shows_its_front_face() {
        let mut w = Wire::new([0, 0, 255, 191]);
        w.camera(&Inst::at([0, 0, 0]));
        let mut buf = vec![0u8; 6144];
        let d = w.draw(&cube(), &Inst::at([0, 0, 1000]), &mut buf);
        assert!(d.drawn && !d.dot);
        assert_eq!(d.faces, 1, "only the face towards the camera");
        assert_eq!(d.edges, 4);
        // The front face: z = -120 world, 880 away: 120 * 128 / 880 = 17.
        assert!(raster::get(&buf, 128 - 17, 96 - 17) || raster::get(&buf, 128 - 18, 96 - 18));
        // Behind the camera: culled; far: a dot.
        assert!(!w.draw(&cube(), &Inst::at([0, 0, -1000]), &mut buf).drawn);
        assert!(w.draw(&cube(), &Inst::at([0, 0, 16000]), &mut buf).dot);
        // Beside: three faces from a corner view.
        let d = w.draw(&cube(), &Inst::at([400, 400, 600]), &mut buf);
        assert_eq!(d.faces, 3);
    }

    #[test]
    fn matrices_turn_and_stay_square() {
        let mut a = matrix(10, 20, 30);
        let dot = |u: [i16; 3], v: [i16; 3]| (0..3).map(|k| u[k] as f64 * v[k] as f64).sum::<f64>() / (16384.0 * 16384.0);
        for _ in 0..200 {
            turn(&mut a, 0, 23);
            turn(&mut a, 1, -17);
            turn(&mut a, 2, 40);
        }
        orthonormalise(&mut a);
        for i in 0..3 {
            assert!((dot(a[i], a[i]) - 1.0).abs() < 0.002, "{a:?}");
            for j in 0..i {
                assert!(dot(a[i], a[j]).abs() < 0.002, "{a:?}");
            }
        }
        // Yaw a quarter turn: the nose points along +x (1 is 127 x 127 in
        // w3_matrix's byte products).
        let q = matrix(64, 0, 0);
        assert_eq!(q[2], [16129, 0, 0]);
        // Pitch up: the nose rises.
        assert!(matrix(0, 10, 0)[2][1] > 0);
    }
}
