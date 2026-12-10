//! The Game Kit's 2.5D road (games/kit/road.asm, `road_`) as an exact
//! model: the slot projection with curves, hills, crests and the water
//! line that narrows the road, the ground rows (verge, kerbs, road,
//! centre line) written into a screen-layout buffer, the sky (a
//! panorama band over plain sky) and the view's attributes. Kit,
//! docs/kit/ROAD.md §4.3. The Z80 routines are checked against it byte
//! for byte (crates/ferrite-games/tests/road_render.rs).
//!
//! Units: the course is cut into slots (4 m); lateral positions and
//! widths are in 1/8 m ("units"), heights too. A slot boundary j
//! (0..=[`SLOTS`]) lies `j + D0 - frac/256` slots ahead of the camera;
//! its scale is [`scale`] (8.8 pixels a unit), from a table of
//! [`PHASES`] camera phases.

/// Slot boundaries projected: 0..=SLOTS.
pub const SLOTS: usize = 24;
/// Camera phases of the scale table (the fraction of a slot >> 4).
pub const PHASES: usize = 16;
/// The nearest boundary is D0 - frac slots ahead.
pub const D0: u32 = 2;
/// The view's first and last rows (screen thirds 1 and 2).
pub const TOP: i16 = 64;
pub const BOT: i16 = 175;
/// The ring of slots (a power of two).
pub const RING: usize = 32;

/// Slot flags.
pub const F_TUNNEL: u8 = 1;
pub const F_NOLINE: u8 = 2;
/// A segment record that is a jump (not a segment): to the address in
/// bytes 5-6 (the course's offset in the model), always (byte 2 = 0) or
/// only on the fork's other branch (byte 2 = 1, `Walker::alt`); the
/// walker remembers its state at a conditional one (`road_refork`).
pub const F_JUMP: u8 = 8;
/// A segment's fork: flags bits 4-7 are the change a slot (signed, units
/// of 4) of the other road's offset (`Slot::fork`).
pub fn fork_step(flags: u8) -> i8 {
    (flags as i8) >> 4
}

/// The tunnel's roof above the road, and the top of its mouth's face
/// (units).
pub const ROOF: u8 = 48;
pub const FACE: u8 = 88;

/// Pattern numbers (8 bytes each, by row & 7).
pub const P_SAND: usize = 0; // and 1: the verge's two distance bands
pub const P_ROAD: usize = 2; // and 3
pub const P_KERB: usize = 4;
pub const P_LINE: usize = 5;
pub const P_WATER: usize = 6; // and 7
pub const P_WALL: usize = 8; // and 9
pub const P_FAR: usize = 10; // the ground beyond a crest, under the horizon
pub const P_CEIL: usize = 11; // the tunnel's ceiling and its mouth's face
pub const NPATS: usize = 12;

/// The scale of boundary j at camera phase `phase`: 8.8 pixels a unit
/// (focal length 128 px; a slot is 32 units).
pub fn scale(phase: usize, j: usize) -> u16 {
    let dd = (j as u32 + D0) * 256 - phase as u32 * 16 - 8;
    ((262144 + dd / 2) / dd).min(1023) as u16
}

/// 65536 / n rounded (n 2..=255): the row steps' reciprocals.
pub fn recip(n: u16) -> u16 {
    if n < 2 { 0 } else { ((65536 + n as u32 / 2) / n as u32).min(65535) as u16 }
}

/// floor(v * s / 256).
pub fn mul_s(v: i8, s: u16) -> i16 {
    ((v as i32 * s as i32) >> 8) as i16
}

/// floor(w * s / 256).
pub fn mul_u(w: u8, s: u16) -> u16 {
    ((w as u32 * s as u32) >> 8) as u16
}

fn clamp8(v: i16) -> i8 {
    v.clamp(-128, 127) as i8
}

/// One slot of the course as the ring holds it (8 bytes in the Z80's
/// ring: h lo, h hi, curve, hw, flags, obj, objx, fork).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Slot {
    /// The road's height at the slot's start (units).
    pub h: i16,
    /// The change of the road's sideways slope per slot (1/16 px).
    pub curve: i8,
    /// Half the road's width (units).
    pub hw: u8,
    pub flags: u8,
    /// A roadside object (0: none) and its lateral position (units).
    pub obj: u8,
    pub objx: i8,
    /// At a fork: the other road's centre from this one's (units of 4;
    /// 0: no fork).
    pub fork: i8,
}

impl Slot {
    pub fn to_bytes(&self) -> [u8; 8] {
        [self.h as u8, (self.h >> 8) as u8, self.curve as u8, self.hw, self.flags, self.obj, self.objx as u8, self.fork as u8]
    }
}

/// The camera (road_cam, 6 bytes: frac, slot lo, slot hi, x, eye, hz).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Cam {
    pub frac: u8,
    pub slot: u16,
    /// Lateral offset from the road's centre (units).
    pub x: i8,
    /// Eye height above the road (units).
    pub eye: u8,
    /// The horizon's row (80..=160).
    pub hz: u8,
}

impl Cam {
    pub fn to_bytes(&self) -> [u8; 6] {
        [self.frac, self.slot as u8, (self.slot >> 8) as u8, self.x as u8, self.eye, self.hz]
    }
}

/// A projected boundary.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Bnd {
    pub y: i16,
    pub cx: i16,
    pub hw: u16,
    pub s: u16,
    /// The other road's centre from cx at a fork (px; 0 without one).
    pub fo: i16,
    /// bit 0: the slot's parity (stripes), 1: wet, 2: tunnel, 3: no line,
    /// 4: a fork.
    pub style: u8,
    /// Rows from here down were drawn by nearer slots (the crest clip
    /// for objects standing at this boundary).
    pub clip: u8,
}

/// The road's state, as road.asm keeps it.
#[derive(Clone, Debug)]
pub struct Road {
    pub ring: [Slot; RING],
    pub cam: Cam,
    /// The water level (units): slots lower than it are narrowed by the
    /// difference and their verges are water.
    pub water: i16,
    /// The panorama's byte offset (0..31).
    pub sky_x: u8,
    pub pats: [[u8; 8]; NPATS],
    /// The skyline band: 16 rows of 64 bytes (512 px), wrapping.
    pub pano: [[u8; 32]; 16],
    pub bnd: [Bnd; SLOTS + 1],
    /// The boundaries drawn (road_far: 1..=SLOTS, the detail ladder).
    pub far: usize,
    /// The first ground row drawn (rows above it are sky).
    pub top: i16,
}

impl Default for Road {
    fn default() -> Road {
        Road {
            ring: [Slot::default(); RING],
            cam: Cam { eye: 35, hz: 100, ..Default::default() },
            water: -32768,
            sky_x: 0,
            pats: [[0; 8]; NPATS],
            pano: [[0; 32]; 16],
            bnd: [Bnd::default(); SLOTS + 1],
            far: SLOTS,
            top: BOT + 1,
        }
    }
}

/// A screen-layout offset of row y, byte column c.
pub fn row_offset(y: i16) -> usize {
    let y = y as usize;
    ((y & 0xC0) << 5) | ((y & 7) << 8) | ((y & 0x38) << 2)
}

/// The horizon row as road.asm uses it (clamped).
pub fn horizon(cam: &Cam) -> i16 {
    (cam.hz as i16).clamp(80, 160)
}

impl Road {
    /// road_project: the boundaries.
    pub fn project(&mut self) {
        let c = self.cam;
        let f = c.frac as i16;
        let ph = (c.frac >> 4) as usize;
        let s0 = c.slot as usize;
        let e0 = self.ring[s0 & (RING - 1)];
        let e1 = self.ring[(s0 + 1) & (RING - 1)];
        let dh = clamp8(e1.h.wrapping_sub(e0.h));
        let hcam = e0.h.wrapping_add((dh as i16 * f) >> 8);
        let refh = hcam.wrapping_add(c.eye as i16);
        let hz = horizon(&c);
        let mut x: i16 = 0;
        let c2 = self.ring[(s0 + 2) & (RING - 1)].curve as i16;
        let mut dx: i16 = -((c2 * f) >> 8);
        for j in 0..=self.far {
            let n = s0 + j + 2;
            let e = self.ring[n & (RING - 1)];
            let s = scale(ph, j);
            let dy = clamp8(refh.wrapping_sub(e.h));
            let y = hz + mul_s(dy, s);
            let cx = 128i16.wrapping_add(x >> 4).wrapping_sub(mul_s(c.x, s));
            let wet = self.water.wrapping_sub(e.h);
            let mut w = e.hw;
            let mut style = (n & 1) as u8;
            if wet > 0 {
                w = w.saturating_sub(wet.min(255) as u8);
                style |= 2;
            }
            if e.flags & F_TUNNEL != 0 {
                style |= 4;
            }
            if e.flags & F_NOLINE != 0 {
                style |= 8;
            }
            let mut fo = 0;
            if e.fork != 0 {
                style |= 16;
                fo = mul_s(e.fork, s).wrapping_mul(4);
            }
            let hw = mul_u(w, s);
            self.bnd[j] = Bnd { y, cx, hw, s, fo, style, clip: 0 };
            x = x.wrapping_add(dx);
            dx = dx.wrapping_add(e.curve as i16);
        }
    }

    fn verge(&self, style: u8) -> usize {
        let p = (style & 1) as usize;
        if style & 2 != 0 {
            P_WATER + p
        } else if style & 4 != 0 {
            P_WALL + p
        } else {
            P_SAND + p
        }
    }

    /// One ground row: centre cx, half width hw, the slot's style; at a
    /// fork (style bit 4) the other road, centred fo from cx, plain and
    /// cut at this road's outer edge.
    pub fn row(&self, buf: &mut [u8], r: i16, cx: i16, hw: u16, fo: i16, style: u8) {
        let l = (r & 6) as usize; // (the patterns' lines come in pairs)
        let par = (style & 1) as usize;
        let v = self.pats[self.verge(style)][l];
        let rd = self.pats[P_ROAD + par][l];
        let hw = hw as i32;
        let cx = cx as i32;
        let cl = |p: i32| p.clamp(0, 256) as u16;
        let mut runs: Vec<(u16, u8)> = Vec::with_capacity(9);
        let k = if par == 0 && style & 2 == 0 { hw >> 3 } else { 0 };
        let (e1, e6) = (cx - hw - k, cx + hw + k);
        let (a, b) = (cx + fo as i32 - hw, cx + fo as i32 + hw);
        let fork = style & 16 != 0;
        if fork && fo < 0 {
            runs.push((cl(a.min(e1)), v));
            runs.push((cl(b.min(e1)), rd));
        }
        if par == 0 && style & 2 == 0 {
            let k = hw >> 3;
            let m = if style & 8 != 0 { 0 } else { hw >> 5 };
            let kb = self.pats[P_KERB][l];
            let ln = self.pats[P_LINE][l];
            runs.push((cl(cx - hw - k), v));
            runs.push((cl(cx - hw), kb));
            runs.push((cl(cx - m), rd));
            runs.push((cl(cx + m), ln));
            runs.push((cl(cx + hw), rd));
            runs.push((cl(cx + hw + k), kb));
        } else {
            runs.push((cl(cx - hw), v));
            runs.push((cl(cx + hw), rd));
        }
        if fork && fo >= 0 {
            runs.push((cl(a.max(e6)), v));
            runs.push((cl(b.max(e6)), rd));
        }
        runs.push((256, v));
        write_runs(&mut buf[row_offset(r)..row_offset(r) + 32], &runs);
    }

    /// road_draw: the ground rows from the bottom up to the crest or the
    /// far end (the rows above `top` are left alone). Sets each
    /// boundary's `clip` and `top`.
    pub fn draw(&mut self, buf: &mut [u8]) {
        let mut top: i16 = BOT + 1;
        for j in 0..self.far {
            self.bnd[j].clip = top.clamp(0, BOT + 1) as u8;
            let (bn, bf) = (self.bnd[j], self.bnd[j + 1]);
            let (yn, yf) = (bn.y, bf.y);
            if yf >= yn {
                continue;
            }
            // (the nearest pair also fills the rows below its near end)
            let r_hi = if j == 0 { BOT.min(top - 1) } else { yn.min(top - 1).min(BOT) };
            let r_lo = (yf + 1).max(TOP);
            if r_hi < r_lo {
                if yf + 1 < top {
                    top = (yf + 1).max(TOP);
                }
                continue;
            }
            let n = ((yn - yf) as u16).min(255);
            let t0 = (yn - r_hi) as i32;
            let step = |d: i32| -> i32 {
                if n < 2 {
                    return 0;
                }
                let a = (d.unsigned_abs().min(32767) * recip(n) as u32) >> 8;
                let a = a.min(32767) as i32;
                if d < 0 { -a } else { a }
            };
            let sc = step(bf.cx as i32 - bn.cx as i32);
            let sh = step(bf.hw as i32 - bn.hw as i32);
            let mut ac = wrap24((bn.cx as i32) * 256 + 128 + wrap24(sc * t0));
            let mut ah = wrap24((bn.hw as i32) * 256 + 128 + wrap24(sh * t0));
            // (a fork: the other road's offset, stepped likewise; a plain
            // pair when the other road is off the row on the same side at
            // both ends)
            let off = |b: &Bnd| -> u8 {
                let v = b.cx as i32 + b.fo as i32;
                if b.fo >= 0 {
                    (v - b.hw as i32 >= 260) as u8
                } else {
                    2 * ((v + b.hw as i32) < -4) as u8
                }
            };
            let mut style = bn.style;
            if style & 16 != 0 && off(&bn) & off(&bf) != 0 {
                style &= !16;
            }
            let fork = style & 16 != 0;
            let so = if fork { step(bf.fo as i32 - bn.fo as i32) } else { 0 };
            let mut ao = if fork { wrap24((bn.fo as i32) * 256 + 128 + wrap24(so * t0)) } else { 0 };
            let mut r = r_hi;
            while r >= r_lo {
                let hw = ((ah >> 8) as i16).clamp(0, 1023) as u16;
                let cx = ((ac >> 8) as i16).clamp(-4096, 4095);
                let fo = ((ao >> 8) as i16).clamp(-4096, 4095);
                // an odd row and the one above it (one char row) share
                // the odd row's runs
                let pair = r & 1 == 1 && r > r_lo;
                self.row(buf, r, cx, hw, fo, style);
                if pair {
                    self.row(buf, r - 1, cx, hw, fo, style);
                    ac = wrap24(ac + sc);
                    ah = wrap24(ah + sh);
                    ao = wrap24(ao + so);
                    r -= 1;
                }
                ac = wrap24(ac + sc);
                ah = wrap24(ah + sh);
                ao = wrap24(ao + so);
                r -= 1;
            }
            top = r_lo;
        }
        self.bnd[self.far].clip = top.clamp(0, BOT + 1) as u8;
        self.top = top;
    }

    /// The tunnel's ceiling rows [from, to) (unclamped): the nearest run
    /// of tunnel boundaries in view, from its mouth's face (or the view's
    /// top when it begins at boundary 0) down to the roof over the run's
    /// far end.
    pub fn ceiling(&self) -> Option<(i16, i16)> {
        let ja = (0..=self.far).find(|&j| self.bnd[j].style & 4 != 0)?;
        let mut jb = ja;
        while jb < self.far && self.bnd[jb + 1].style & 4 != 0 {
            jb += 1;
        }
        let je = (jb + 1).min(self.far);
        let to = self.bnd[je].y.wrapping_sub(mul_u(ROOF, self.bnd[je].s) as i16);
        let from = if ja == 0 { TOP } else { self.bnd[ja].y.wrapping_sub(mul_u(FACE, self.bnd[ja].s) as i16) };
        Some((from, to))
    }

    /// road_sky: the rows above the ground: plain sky, the skyline band
    /// (its bottom on the horizon), and under the horizon the far ground;
    /// over them a tunnel's ceiling ([`Road::ceiling`]).
    pub fn sky(&self, buf: &mut [u8]) {
        let hz = horizon(&self.cam);
        let (cf, cc) = self.ceiling().unwrap_or((0, 0));
        for r in TOP..self.top.min(BOT + 1) {
            let o = row_offset(r);
            for i in 0..32usize {
                buf[o + i] = if r >= cf && r < cc {
                    self.pats[P_CEIL][(r & 7) as usize]
                } else if r >= hz {
                    self.pats[P_FAR][(r & 7) as usize]
                } else if r >= hz - 16 {
                    self.pano[(r - (hz - 16)) as usize][(self.sky_x as usize + i) & 31]
                } else {
                    0
                };
            }
        }
    }

    /// The view's attributes: char rows 8..=21, the sky's above the
    /// horizon (8c < hz), the ground's below.
    pub fn attrs(&self, attr: &mut [u8], sky: u8, ground: u8) {
        let hz = horizon(&self.cam);
        for c in 8..=BOT / 8 {
            let a = if 8 * c < hz { sky } else { ground };
            for i in 0..32 {
                attr[c as usize * 32 + i] = a;
            }
        }
    }
}

/// A 24-bit two's complement value (the Z80's accumulators).
pub fn wrap24(v: i32) -> i32 {
    (v << 8) >> 8
}

/// A row of 32 bytes from runs (end pixel, pattern), ends rising, the
/// last 256; pixel 0 is the first byte's top bit.
pub fn write_runs(row: &mut [u8], runs: &[(u16, u8)]) {
    let mut x = 0u16;
    for &(end, p) in runs {
        while x < end {
            let bit = 7 - (x & 7);
            let i = (x >> 3) as usize;
            let m = 1u8 << bit;
            row[i] = (row[i] & !m) | (p & m);
            x += 1;
        }
    }
}

/// The course walker (road.asm's road_init, road_move): segments of 8
/// bytes (len, curve, slope, hw, flags, obj, objx, gap; len 0 starts
/// the course again) into the ring, ROAD_SLOTS + 3 slots ahead of the
/// camera.
#[derive(Clone, Debug, Default)]
pub struct Walker {
    pub course: Vec<u8>,
    pub seg: usize,
    pub left: u8,
    pub objn: u8,
    pub fill: u16,
    pub h: i16,
    pub dh: i16,
    /// The fork's offset now (`Slot::fork`).
    pub fs: i8,
    /// The fork's branch taken (0: the first, 1: the jump's).
    pub alt: u8,
    /// The course's address (the jumps' targets are addresses).
    pub base: u16,
    /// The state at the last conditional jump (road_refork's).
    pub saved: Option<Box<Walker>>,
}

impl Walker {
    pub fn new(course: &[u8]) -> Walker {
        Walker { course: course.to_vec(), ..Default::default() }
    }

    /// A course with jumps: their addresses count from `base`.
    pub fn at(course: &[u8], base: u16) -> Walker {
        Walker { course: course.to_vec(), base, ..Default::default() }
    }

    /// The jump record's target: bytes 5-6 are an address; the model's
    /// course is at `base` in the Z80's memory.
    fn target(&self, base: u16) -> usize {
        let g = &self.course[self.seg..self.seg + 8];
        (u16::from_le_bytes([g[5], g[6]]).wrapping_sub(base)) as usize
    }

    fn slot(&mut self, ring: &mut [Slot; RING]) {
        if self.left == 0 {
            loop {
                if self.course[self.seg] == 0 {
                    self.seg = 0;
                }
                if self.course[self.seg + 4] & F_JUMP == 0 {
                    break;
                }
                if self.course[self.seg + 2] == 0 {
                    self.seg = self.target(self.base);
                } else {
                    let mut keep = self.clone();
                    keep.saved = None;
                    self.saved = Some(Box::new(keep));
                    if self.alt != 0 {
                        self.seg = self.target(self.base);
                    } else {
                        self.seg += 8;
                    }
                }
            }
            self.left = self.course[self.seg];
            self.seg += 8;
            self.objn = 0;
        }
        let g = &self.course[self.seg - 8..self.seg];
        self.fs = self.fs.wrapping_add(fork_step(g[4]));
        let mut s = Slot { h: self.h, curve: g[1] as i8, hw: g[3], flags: g[4], obj: 0, objx: 0, fork: self.fs };
        if g[7] != 0 {
            let mut a = self.objn;
            if a == 0 {
                s.obj = g[5];
                s.objx = g[6] as i8;
                a = g[7];
            }
            self.objn = a - 1;
        }
        ring[self.fill as usize & (RING - 1)] = s;
        self.dh = self.dh.wrapping_add(g[2] as i8 as i16);
        self.h = self.h.wrapping_add(self.dh);
        self.left -= 1;
        self.fill = self.fill.wrapping_add(1);
    }

    /// road_refork: the other branch (`alt`) from the last conditional
    /// jump, the ring walked again from there.
    pub fn refork(&mut self, cam: &Cam, ring: &mut [Slot; RING], alt: u8) {
        if let Some(sv) = self.saved.take() {
            let course = std::mem::take(&mut self.course);
            *self = *sv;
            self.course = course;
        }
        self.alt = alt;
        self.fill_ring(cam, ring);
    }

    /// Fill the ring up to the camera's slot + ROAD_SLOTS + 3.
    pub fn fill_ring(&mut self, cam: &Cam, ring: &mut [Slot; RING]) {
        let last = cam.slot.wrapping_add(SLOTS as u16 + 3);
        while self.fill <= last {
            self.slot(ring);
        }
    }

    /// road_move: the camera dz (1/256 slot) on; the slots crossed.
    pub fn advance(&mut self, cam: &mut Cam, ring: &mut [Slot; RING], dz: u16) -> u8 {
        let f = cam.frac as u16 + (dz & 255);
        cam.frac = f as u8;
        let slots = (dz >> 8) as u8 + (f >> 8) as u8;
        cam.slot = cam.slot.wrapping_add(slots as u16);
        self.fill_ring(cam, ring);
        slots
    }
}

/// One size of a scaled object: its least scale (8.8 px a unit), and
/// its frame: bytes a row (with the shift byte), rows, the anchor's x
/// (px from the left: the base's centre), and 4 shifts (0, 2, 4, 6 px)
/// of rows x bytes x (mask, data); mask 1 keeps the screen.
#[derive(Clone, Debug, PartialEq)]
pub struct Size {
    pub smin: u16,
    pub wb: u8,
    pub h: u8,
    pub ax: u8,
    pub data: Vec<u8>,
}

/// A scaled object (scale.asm's rsp_obj), largest size first.
#[derive(Clone, Debug, PartialEq)]
pub struct Scaled {
    pub sizes: Vec<Size>,
}

/// What make_scaled reports.
#[derive(Clone, Debug, PartialEq)]
pub struct ScaledReport {
    pub bytes: usize,
    pub sizes: Vec<(u8, u8)>,
}

/// make_scaled: a master image (rows of '.' clear, '#' ink, '-' paper
/// that hides the ground) drawn for scale `s0` (8.8 px a unit) into
/// `n` sizes, each `ratio` smaller (area-averaged, ink where at least
/// half the covered opaque pixels are ink, opaque where at least
/// `cover` of the box is), the mask dilated by one pixel (a paper
/// halo), pre-shifted 4 times. Size i is used from s0 * ratio^-(i+0.5).
pub fn make_scaled(master: &[&str], s0: u16, n: usize, ratio: f64) -> (Scaled, ScaledReport) {
    let h0 = master.len();
    let w0 = master.iter().map(|r| r.len()).max().unwrap_or(0);
    let px = |x: usize, y: usize| -> u8 {
        match master[y].as_bytes().get(x) {
            Some(b'#') => 2,
            Some(b'-') => 1,
            _ => 0,
        }
    };
    let mut sizes = Vec::new();
    let mut rep = ScaledReport { bytes: 1, sizes: Vec::new() };
    for i in 0..n {
        let f = ratio.powi(-(i as i32));
        let w = ((w0 as f64 * f).round() as usize).max(1);
        let h = ((h0 as f64 * f).round() as usize).max(1);
        // area averaging: each target pixel's box in the master
        let mut ink = vec![vec![false; w + 2]; h + 2];
        let mut opq = vec![vec![false; w + 2]; h + 2];
        for ty in 0..h {
            for tx in 0..w {
                let (x0, x1) = (tx as f64 * w0 as f64 / w as f64, (tx + 1) as f64 * w0 as f64 / w as f64);
                let (y0, y1) = (ty as f64 * h0 as f64 / h as f64, (ty + 1) as f64 * h0 as f64 / h as f64);
                let (mut a_all, mut a_op, mut a_ink) = (0.0, 0.0, 0.0);
                let mut yy = y0.floor() as usize;
                while (yy as f64) < y1 && yy < h0 {
                    let oy = (y1.min(yy as f64 + 1.0) - y0.max(yy as f64)).max(0.0);
                    let mut xx = x0.floor() as usize;
                    while (xx as f64) < x1 && xx < w0 {
                        let ox = (x1.min(xx as f64 + 1.0) - x0.max(xx as f64)).max(0.0);
                        let a = ox * oy;
                        a_all += a;
                        match px(xx, yy) {
                            2 => {
                                a_op += a;
                                a_ink += a;
                            }
                            1 => a_op += a,
                            _ => {}
                        }
                        xx += 1;
                    }
                    yy += 1;
                }
                let o = a_op >= 0.4 * a_all && a_op > 0.0;
                opq[ty + 1][tx + 1] = o;
                ink[ty + 1][tx + 1] = o && a_ink >= 0.5 * a_op;
            }
        }
        // the halo: the mask dilated by one pixel (in a frame 2 px larger)
        let (fw, fh) = (w + 2, h + 2);
        let mut m = vec![vec![false; fw]; fh];
        for y in 0..fh {
            for x in 0..fw {
                let mut any = false;
                for dy in -1i32..=1 {
                    for dx in -1i32..=1 {
                        let (yy, xx) = (y as i32 + dy, x as i32 + dx);
                        if yy >= 0 && xx >= 0 && (yy as usize) < fh && (xx as usize) < fw && opq[yy as usize][xx as usize] {
                            any = true;
                        }
                    }
                }
                m[y][x] = any;
            }
        }
        let wb = (fw + 6).div_ceil(8) as u8;
        let mut data = Vec::new();
        for sh in 0..4usize {
            for y in 0..fh {
                for b in 0..wb as usize {
                    let (mut mk, mut dt) = (0xFFu8, 0u8);
                    for bit in 0..8 {
                        let x = (b * 8 + bit) as i32 - (sh * 2) as i32;
                        if x >= 0 && (x as usize) < fw {
                            let (xx, yy) = (x as usize, y);
                            if m[yy][xx] {
                                mk &= !(0x80 >> bit);
                                if ink[yy][xx] {
                                    dt |= 0x80 >> bit;
                                }
                            }
                        }
                    }
                    data.push(mk);
                    data.push(dt);
                }
            }
        }
        let smin = (s0 as f64 * f / ratio.sqrt()).round() as u16;
        rep.bytes += 4 + 4 + data.len();
        rep.sizes.push((fw as u8, fh as u8));
        sizes.push(Size { smin, wb, h: fh as u8, ax: (fw / 2) as u8, data });
    }
    (Scaled { sizes }, rep)
}

impl Scaled {
    /// The object as Ferrite assembler (`label:` then the size table and
    /// the frames).
    pub fn to_asm(&self, label: &str, note: &str) -> String {
        let mut s = format!("; {note}\n{label}:\n        db {}\n", self.sizes.len());
        for (i, z) in self.sizes.iter().enumerate() {
            s += &format!("        dw {}, {label}_{i}\n", z.smin);
        }
        for (i, z) in self.sizes.iter().enumerate() {
            s += &format!("{label}_{i}:\n        db {}, {}, {}, 0\n", z.wb, z.h, z.ax);
            for c in z.data.chunks(16) {
                s += &format!("        db {}\n", c.iter().map(|b| format!("${b:02X}")).collect::<Vec<_>>().join(","));
            }
        }
        s
    }
}

/// rsp_draw: the size for the record's scale, drawn masked; returns the
/// size drawn (None: too small or out of view).
pub fn draw_scaled(buf: &mut [u8], obj: &Scaled, x: i16, y: i16, s: u16, clip: u8) -> Option<usize> {
    let i = obj.sizes.iter().position(|z| s >= z.smin)?;
    let z = &obj.sizes[i];
    let x0 = x.wrapping_sub(z.ax as i16);
    let top = y.wrapping_sub(z.h as i16).wrapping_add(1);
    if y < 0 || clip == 0 {
        return None;
    }
    let last = (y.min(BOT) as i32).min(clip as i32 - 1);
    let first = (top as i32).max(64);
    if top > 255 || last < first {
        return None;
    }
    let col = (x0 >> 3) as i32;
    let sh = ((x0 & 6) >> 1) as usize;
    let wb = z.wb as i32;
    let (skip, c0) = if col < 0 {
        if col < -255 || -col >= wb {
            return None;
        }
        (-col, 0)
    } else {
        if col >= 32 {
            return None;
        }
        (0, col as i32)
    };
    let n = (wb - skip).min(32 - c0);
    for r in first..=last {
        let src = sh * z.h as usize * wb as usize * 2 + (r - top as i32) as usize * wb as usize * 2 + skip as usize * 2;
        let o = row_offset(r as i16) + c0 as usize;
        for b in 0..n as usize {
            buf[o + b] = (buf[o + b] & z.data[src + 2 * b]) | z.data[src + 2 * b + 1];
        }
    }
    Some(i)
}
