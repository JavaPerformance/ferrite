//! U5.3c: motion paths. A path item is a curve on the playfield (cubic
//! Bezier segments through nodes, each node with in and out handles), a
//! speed along it, the error tolerance of its export and an optional
//! formation. It compiles to what K3's actors read (`games/kit/actor.asm`):
//!
//! * a **path table** of 4-byte steps (`cmd, a, b, n`): the curve is
//!   sampled once a game update at its speed and fitted with `PATH_VEL`
//!   segments, each checked frame by frame on a model of `act_update`'s
//!   own fixed-point arithmetic ([`Engine`]: 1/256 pixel positions,
//!   velocities of 1/16 pixel a frame), so the table replays within the
//!   tolerance; then the path's end (`PATH_HOME` to the actor's home, or
//!   stop) and `PATH_END`;
//! * a **wave table** of 8-byte steps (`delay, type, path, x, y`): N
//!   actors on the same path, `spacing` updates apart (their offset along
//!   it), each start moved by (dx, dy), every other one on the mirrored
//!   path when `mirror` is set.
//!
//! The text (a stub item, its `~` lines):
//!
//! ```text
//! path swoop
//! ~ node -12 24 out 60 0            x y [in DX DY] [out DX DY]
//! ~ node 120 100 in -40 -30 out 40 30
//! ~ speed 0 2.5                     percent of the length, pixels an update
//! ~ speed 100 1.5
//! ~ tolerance 0.2                   pixels, each axis, before rounding
//! ~ end home 56                     stop | home SPEED
//! ~ formation 8 spacing 6 dx 0 dy 0 mirror type 1
//! ```
//!
//! The displayed position is the actor's whole pixel (`A_X`), so the fit
//! aims half a pixel high: the engine's truncation then rounds, and the
//! drawn pixel is within 0.5 + tolerance of the curve on each axis.

use std::fmt::Write as _;

use crate::model::{Kind, StubItem};

pub const PATH_END: u8 = 0;
pub const PATH_VEL: u8 = 1;
pub const PATH_TURN: u8 = 2;
pub const PATH_HOME: u8 = 3;
pub const PATH_AIM: u8 = 4;
pub const PATH_WAIT: u8 = 5;
pub const PATH_EVENT: u8 = 6;
pub const PATH_GOTO: u8 = 7;

/// The most updates a path is sampled for (a table stops there).
pub const MAX_FRAMES: usize = 3000;

/// A node of the curve: a point and its handles (relative to it).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Node {
    pub x: f64,
    pub y: f64,
    pub hin: (f64, f64),
    pub hout: (f64, f64),
}

impl Node {
    pub fn at(x: f64, y: f64) -> Node {
        Node { x, y, hin: (0.0, 0.0), hout: (0.0, 0.0) }
    }
}

/// What the actor does after the curve.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum End {
    /// `PATH_END` at the curve's end (the handler gets ACT_EV_END).
    Stop,
    /// `PATH_HOME speed`: fly to the actor's home (the handler sets it on
    /// ACT_EV_SPAWN), then ACT_EV_HOME.
    Home(u8),
}

/// N actors on one path.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Formation {
    pub n: u8,
    /// Updates between one actor's start and the next's (its offset along
    /// the path).
    pub spacing: u8,
    /// Each actor's start moved by this from the previous one's.
    pub dx: i16,
    pub dy: i16,
    /// Every other actor on the left-right mirror (about x = 128).
    pub mirror: bool,
    /// The actor type the wave spawns (1-255).
    pub ty: u8,
}

impl Default for Formation {
    fn default() -> Formation {
        Formation { n: 1, spacing: 8, dx: 0, dy: 0, mirror: false, ty: 1 }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PathItem {
    pub name: String,
    pub nodes: Vec<Node>,
    /// (percent of the length, pixels an update), in order.
    pub speed: Vec<(f64, f64)>,
    pub tolerance: f64,
    pub end: End,
    pub formation: Formation,
}

/// Numbers as the text writes them: whole numbers bare, else up to three
/// decimals.
pub fn fmt_num(v: f64) -> String {
    if (v - v.round()).abs() < 1e-9 {
        format!("{}", v.round() as i64)
    } else {
        let s = format!("{v:.3}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

impl PathItem {
    pub fn new(name: &str, nodes: Vec<Node>) -> PathItem {
        PathItem { name: name.to_string(), nodes, speed: vec![(0.0, 2.0)], tolerance: 0.2, end: End::Stop, formation: Formation::default() }
    }

    pub fn from_stub(s: &StubItem) -> Result<PathItem, String> {
        PathItem::from_lines(&s.name, &s.lines)
    }

    pub fn to_stub(&self) -> StubItem {
        StubItem { kind: Kind::Path, name: self.name.clone(), args: String::new(), lines: self.to_lines() }
    }

    pub fn from_lines(name: &str, lines: &[String]) -> Result<PathItem, String> {
        let mut p = PathItem::new(name, Vec::new());
        p.speed.clear();
        for (i, l) in lines.iter().enumerate() {
            let w: Vec<&str> = l.split_whitespace().collect();
            let num = |k: usize, what: &str| -> Result<f64, String> {
                w.get(k).ok_or(format!("path {name}, line {}: {what} missing", i + 1))?.parse::<f64>().map_err(|_| format!("path {name}, line {}: {what}: not a number", i + 1))
            };
            let after = |word: &str| w.iter().position(|x| *x == word);
            match w.first().copied() {
                Some("node") => {
                    let mut n = Node::at(num(1, "x")?, num(2, "y")?);
                    if let Some(k) = after("in") {
                        n.hin = (num(k + 1, "in x")?, num(k + 2, "in y")?);
                    }
                    if let Some(k) = after("out") {
                        n.hout = (num(k + 1, "out x")?, num(k + 2, "out y")?);
                    }
                    p.nodes.push(n);
                }
                Some("speed") => p.speed.push((num(1, "percent")?.clamp(0.0, 100.0), num(2, "pixels an update")?)),
                Some("tolerance") => p.tolerance = num(1, "tolerance")?.clamp(0.05, 2.0),
                Some("end") => {
                    p.end = match w.get(1).copied() {
                        Some("home") => End::Home(num(2, "home speed")?.clamp(1.0, 127.0) as u8),
                        _ => End::Stop,
                    }
                }
                Some("formation") => {
                    let mut f = Formation { n: num(1, "actors")?.clamp(1.0, 64.0) as u8, ..Formation::default() };
                    if let Some(k) = after("spacing") {
                        f.spacing = num(k + 1, "spacing")?.clamp(1.0, 254.0) as u8;
                    }
                    if let Some(k) = after("dx") {
                        f.dx = num(k + 1, "dx")? as i16;
                    }
                    if let Some(k) = after("dy") {
                        f.dy = num(k + 1, "dy")? as i16;
                    }
                    if let Some(k) = after("type") {
                        f.ty = num(k + 1, "type")?.clamp(1.0, 255.0) as u8;
                    }
                    f.mirror = after("mirror").is_some();
                    p.formation = f;
                }
                None => {}
                Some(o) => return Err(format!("path {name}, line {}: '{o}': node, speed, tolerance, end or formation", i + 1)),
            }
        }
        if p.speed.is_empty() {
            p.speed.push((0.0, 2.0));
        }
        p.speed.sort_by(|a, b| a.0.total_cmp(&b.0));
        Ok(p)
    }

    pub fn to_lines(&self) -> Vec<String> {
        let mut out = Vec::new();
        for n in &self.nodes {
            let mut l = format!("node {} {}", fmt_num(n.x), fmt_num(n.y));
            if n.hin != (0.0, 0.0) {
                let _ = write!(l, " in {} {}", fmt_num(n.hin.0), fmt_num(n.hin.1));
            }
            if n.hout != (0.0, 0.0) {
                let _ = write!(l, " out {} {}", fmt_num(n.hout.0), fmt_num(n.hout.1));
            }
            out.push(l);
        }
        for (p, s) in &self.speed {
            out.push(format!("speed {} {}", fmt_num(*p), fmt_num(*s)));
        }
        out.push(format!("tolerance {}", fmt_num(self.tolerance)));
        out.push(match self.end {
            End::Stop => "end stop".into(),
            End::Home(s) => format!("end home {s}"),
        });
        let f = &self.formation;
        let mut l = format!("formation {} spacing {}", f.n, f.spacing);
        if f.dx != 0 {
            let _ = write!(l, " dx {}", f.dx);
        }
        if f.dy != 0 {
            let _ = write!(l, " dy {}", f.dy);
        }
        if f.mirror {
            l.push_str(" mirror");
        }
        let _ = write!(l, " type {}", f.ty);
        out.push(l);
        out
    }

    /// The left-right mirror about x = 128 (the screen's middle).
    pub fn mirrored(&self) -> PathItem {
        let mut p = self.clone();
        for n in &mut p.nodes {
            n.x = 256.0 - n.x;
            n.hin.0 = -n.hin.0;
            n.hout.0 = -n.hout.0;
        }
        p
    }

    /// The curve as a fine polyline (64 pieces a segment).
    pub fn flatten(&self) -> Polyline {
        let mut pts = Vec::new();
        if let Some(n) = self.nodes.first() {
            pts.push((n.x, n.y));
        }
        for w in self.nodes.windows(2) {
            let (a, b) = (w[0], w[1]);
            let p0 = (a.x, a.y);
            let p1 = (a.x + a.hout.0, a.y + a.hout.1);
            let p2 = (b.x + b.hin.0, b.y + b.hin.1);
            let p3 = (b.x, b.y);
            for k in 1..=64 {
                let s = k as f64 / 64.0;
                pts.push(bezier(p0, p1, p2, p3, s));
            }
        }
        Polyline::new(pts)
    }

    /// The speed at distance `d` along a curve `len` long.
    pub fn speed_at(&self, d: f64, len: f64) -> f64 {
        let pc = if len > 0.0 { 100.0 * d / len } else { 0.0 };
        let sp = &self.speed;
        if sp.is_empty() {
            return 2.0;
        }
        if pc <= sp[0].0 {
            return sp[0].1;
        }
        for w in sp.windows(2) {
            if pc < w[1].0 {
                let u = (pc - w[0].0) / (w[1].0 - w[0].0).max(1e-9);
                return w[0].1 + (w[1].1 - w[0].1) * u;
            }
        }
        sp[sp.len() - 1].1
    }

    /// The curve sampled once an update at its speed: index k is where the
    /// actor should be after k updates (0: the start). The start is moved
    /// to a whole pixel (the wave gives whole pixels).
    pub fn samples(&self) -> Vec<(f64, f64)> {
        let curve = self.flatten();
        let len = curve.length();
        let mut out = vec![curve.at(0.0)];
        if len <= 0.0 {
            return out;
        }
        let mut d = 0.0;
        while out.len() < MAX_FRAMES {
            let s = self.speed_at(d, len).max(0.05);
            d += s;
            if d >= len {
                out.push(curve.at(len));
                break;
            }
            out.push(curve.at(d));
        }
        out
    }
}

/// A point of a cubic Bezier.
pub fn bezier(p0: (f64, f64), p1: (f64, f64), p2: (f64, f64), p3: (f64, f64), s: f64) -> (f64, f64) {
    let r = 1.0 - s;
    let (a, b, c, d) = (r * r * r, 3.0 * r * r * s, 3.0 * r * s * s, s * s * s);
    (a * p0.0 + b * p1.0 + c * p2.0 + d * p3.0, a * p0.1 + b * p1.1 + c * p2.1 + d * p3.1)
}

/// A polyline with its cumulative lengths.
#[derive(Clone, Debug)]
pub struct Polyline {
    pub pts: Vec<(f64, f64)>,
    acc: Vec<f64>,
}

impl Polyline {
    pub fn new(pts: Vec<(f64, f64)>) -> Polyline {
        let mut acc = vec![0.0];
        for w in pts.windows(2) {
            let l = ((w[1].0 - w[0].0).powi(2) + (w[1].1 - w[0].1).powi(2)).sqrt();
            acc.push(acc.last().unwrap() + l);
        }
        Polyline { pts, acc }
    }

    pub fn length(&self) -> f64 {
        *self.acc.last().unwrap_or(&0.0)
    }

    /// The point `d` pixels along.
    pub fn at(&self, d: f64) -> (f64, f64) {
        if self.pts.is_empty() {
            return (0.0, 0.0);
        }
        if d <= 0.0 || self.pts.len() == 1 {
            return self.pts[0];
        }
        let i = self.acc.partition_point(|&a| a < d);
        if i >= self.pts.len() {
            return *self.pts.last().unwrap();
        }
        let (a0, a1) = (self.acc[i - 1], self.acc[i]);
        let u = if a1 > a0 { (d - a0) / (a1 - a0) } else { 0.0 };
        let (p, q) = (self.pts[i - 1], self.pts[i]);
        (p.0 + (q.0 - p.0) * u, p.1 + (q.1 - p.1) * u)
    }
}

/// One step of a K3 path table (`struct path_step`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PathStep {
    pub cmd: u8,
    pub a: i8,
    pub b: i8,
    pub n: u8,
}

impl PathStep {
    pub fn vel(a: i8, b: i8, n: u8) -> PathStep {
        PathStep { cmd: PATH_VEL, a, b, n }
    }

    pub fn bytes(&self) -> [u8; 4] {
        [self.cmd, self.a as u8, self.b as u8, self.n]
    }

    fn cmd_name(&self) -> &'static str {
        match self.cmd {
            PATH_END => "PATH_END",
            PATH_VEL => "PATH_VEL",
            PATH_TURN => "PATH_TURN",
            PATH_HOME => "PATH_HOME",
            PATH_AIM => "PATH_AIM",
            PATH_WAIT => "PATH_WAIT",
            PATH_EVENT => "PATH_EVENT",
            _ => "PATH_GOTO",
        }
    }
}

// --------------------------------------------------------- the engine

fn x16(v: i8) -> i16 {
    v as i16 * 16
}

/// act2_mul: v x k / 256, the magnitude rounded to nearest.
fn mul(v: i16, k: i8) -> i16 {
    let neg = (v < 0) != (k < 0);
    let m = ((v.unsigned_abs() as u32 * k.unsigned_abs() as u32 + 128) >> 8) as i16;
    if neg { m.wrapping_neg() } else { m }
}

/// One actor as `act_update` moves it (actor.asm; the same model as
/// ferrite-games tests/sprite_actors.rs `World`): x and y in 1/256 pixels,
/// velocities in 1/256 pixel a frame.
#[derive(Clone, Debug, PartialEq)]
pub struct Engine {
    pub x: i32,
    pub y: i32,
    pub vx: i16,
    pub vy: i16,
    pub home: (i16, i16),
    step: usize,
    time: u8,
    cmd: u8,
    arg: i8,
    pub ended: bool,
    pub homed: bool,
}

impl Engine {
    /// An actor spawned by a wave step at (x, y) on a path.
    pub fn spawn(x: i16, y: i16) -> Engine {
        Engine { x: (x as i32) << 8, y: (y as i32) << 8, vx: 0, vy: 0, home: (0, 0), step: 0, time: 0, cmd: PATH_VEL, arg: 0, ended: false, homed: false }
    }

    /// The whole pixel the sprite is drawn at (`A_X`, `A_Y`).
    pub fn pixel(&self) -> (i32, i32) {
        (self.x >> 8, self.y >> 8)
    }

    /// The exact position in pixels.
    pub fn pos(&self) -> (f64, f64) {
        (self.x as f64 / 256.0, self.y as f64 / 256.0)
    }

    /// The step running (its index) and the frames it has left.
    pub fn at(&self) -> (usize, u8) {
        (self.step.saturating_sub(1), self.time)
    }

    /// One update (act2_step).
    pub fn update(&mut self, steps: &[PathStep]) {
        if self.cmd == PATH_END || self.homed {
            return;
        }
        if self.time == 0 {
            let mut ran = false;
            for _ in 0..8 {
                self.next(steps);
                if self.cmd == PATH_END || self.homed {
                    return;
                }
                if self.time != 0 {
                    ran = true;
                    break;
                }
            }
            if !ran {
                return;
            }
        }
        if self.cmd == PATH_TURN {
            self.vx = self.vx.wrapping_sub(mul(self.vy, self.arg));
            self.vy = self.vy.wrapping_add(mul(self.vx, self.arg));
        }
        if self.cmd == PATH_HOME {
            return self.home_step();
        }
        self.mv();
        self.time = self.time.wrapping_sub(1);
    }

    fn mv(&mut self) {
        self.x += self.vx as i32;
        self.y += self.vy as i32;
    }

    fn next(&mut self, steps: &[PathStep]) {
        let s = steps.get(self.step).copied().unwrap_or(PathStep { cmd: PATH_END, a: 0, b: 0, n: 0 });
        self.step += 1;
        self.cmd = s.cmd;
        self.time = s.n;
        self.arg = s.a;
        match s.cmd {
            PATH_END => {
                self.vx = 0;
                self.vy = 0;
                self.ended = true;
            }
            PATH_VEL => {
                self.vx = x16(s.a);
                self.vy = x16(s.b);
            }
            PATH_TURN => {}
            PATH_HOME => {
                if s.n == 0 {
                    self.time = 255;
                }
            }
            PATH_WAIT => {
                self.vx = 0;
                self.vy = 0;
            }
            PATH_GOTO => {
                self.time = 0;
                self.step = (self.step as isize - 1 + s.a as isize).max(0) as usize;
            }
            _ => self.time = 0,
        }
    }

    fn home_step(&mut self) {
        let reach = ((self.arg as u8 >> 4) & 15).max(1) as i32;
        let v = x16(self.arg);
        let mut there = 0;
        let (px, py) = self.pixel();
        let dx = self.home.0 as i32 - px;
        if (0..=reach).contains(&dx) || (dx < 0 && -dx <= reach) {
            self.vx = 0;
            self.x = (self.home.0 as i32) << 8;
            there += 1;
        } else {
            self.vx = if dx > 0 { v } else { -v };
        }
        let dy = self.home.1 as i32 - py;
        if (0..=reach).contains(&dy) || (dy < 0 && -dy <= reach) {
            self.vy = 0;
            self.y = (self.home.1 as i32) << 8;
            there += 1;
        } else {
            self.vy = if dy > 0 { v } else { -v };
        }
        self.mv();
        if there == 2 {
            self.homed = true;
            self.time = 0;
        } else {
            self.time = self.time.wrapping_sub(1);
            if self.time == 0 {
                self.homed = true;
            }
        }
    }
}

/// The positions of an actor on `steps` from (x, y): index k after k
/// updates, while the path runs (to its end or `frames`).
pub fn replay(x: i16, y: i16, steps: &[PathStep], frames: usize) -> Vec<Engine> {
    let mut e = Engine::spawn(x, y);
    let mut out = vec![e.clone()];
    for _ in 0..frames {
        e.update(steps);
        if e.ended || e.cmd == PATH_HOME {
            break;
        }
        out.push(e.clone());
    }
    out
}

// ------------------------------------------------------------ fitting

/// A fitted path table and how well it replays.
#[derive(Clone, Debug, PartialEq)]
pub struct Fit {
    /// The curve's steps (PATH_VEL and PATH_TURN), before the end steps.
    pub curve: Vec<PathStep>,
    /// The whole table: the curve, the end, PATH_END.
    pub steps: Vec<PathStep>,
    /// Where the wave spawns the actor (whole pixels).
    pub start: (i16, i16),
    /// Updates the curve takes.
    pub frames: usize,
    /// The drawn pixel against the curve, Euclidean: the largest and the
    /// mean over every update (pixels).
    pub max_err: f64,
    pub mean_err: f64,
    /// Updates where the curve was faster than the engine's top speed
    /// (127/16 pixels an update): the fit is off there.
    pub too_fast: usize,
}

impl Fit {
    pub fn bytes(&self) -> usize {
        4 * self.steps.len()
    }
}

/// The longest `PATH_TURN` from position (px, py) at velocity (vx, vy)
/// over samples k.. whose every frame stays within `tol` of `target` on
/// each axis: (frames, rate, the end position and velocity).
#[allow(clippy::too_many_arguments)]
fn best_turn(px: i32, py: i32, vx: i16, vy: i16, k: usize, last: usize, tol: f64, target: &dyn Fn(usize) -> (f64, f64)) -> Option<(usize, i8, i32, i32, i16, i16)> {
    if (vx, vy) == (0, 0) || k >= last {
        return None;
    }
    let mut turn: Option<(usize, i8, i32, i32, i16, i16)> = None;
    for rate in -64i8..=64 {
        let (mut x, mut y, mut wx, mut wy) = (px, py, vx, vy);
        let mut got = None;
        for j in 1..=(last - k).min(255) {
            wx = wx.wrapping_sub(mul(wy, rate));
            wy = wy.wrapping_add(mul(wx, rate));
            x += wx as i32;
            y += wy as i32;
            let (tx, ty) = target(k + j);
            if (x as f64 / 256.0 - tx).abs() > tol || (y as f64 / 256.0 - ty).abs() > tol {
                break;
            }
            got = Some((j, rate, x, y, wx, wy));
        }
        if let Some(g) = got
            && turn.is_none_or(|t| g.0 > t.0)
        {
            turn = Some(g);
        }
    }
    turn
}

/// Fit `PATH_VEL` and `PATH_TURN` steps to positions sampled once an update (index 0:
/// the start), each segment as long as every frame of it stays within
/// `tol` of the curve (each axis, half a pixel up: see the module
/// comment), checked on the engine's arithmetic. Then `end`.
pub fn fit(samples: &[(f64, f64)], tol: f64, end: End) -> Fit {
    let s0 = samples.first().copied().unwrap_or((0.0, 0.0));
    let start = (s0.0.round() as i16, s0.1.round() as i16);
    let target = |k: usize| (samples[k].0 + 0.5, samples[k].1 + 0.5);
    let last = samples.len().saturating_sub(1);
    let (mut px, mut py) = ((start.0 as i32) << 8, (start.1 as i32) << 8);
    // The velocity the last step left (a TURN rotates it).
    let (mut vx, mut vy): (i16, i16) = (0, 0);
    let mut k = 0;
    let mut curve: Vec<PathStep> = Vec::new();
    let mut too_fast = 0;
    while k < last {
        let mut best: Option<(usize, i8, i8)> = None;
        let mut fails = 0;
        for n in 1..=(last - k).min(255) {
            // Each axis on its own: a velocity (1/16 pixel an update) whose
            // n frames all stay within the tolerance; of those, the one
            // ending nearest its target (the next segment starts there).
            let axis = |p0: i32, t: &dyn Fn(usize) -> f64| -> Option<i8> {
                let end = ((t(k + n) * 256.0 - p0 as f64) / (16.0 * n as f64)).round();
                let (mut num, mut den) = (0.0, 0.0);
                for j in 1..=n {
                    num += j as f64 * (t(k + j) * 256.0 - p0 as f64);
                    den += (j * j) as f64;
                }
                let ls = (num / den / 16.0).round();
                let mut best: Option<(f64, i8)> = None;
                for c in [end, ls, end - 1.0, end + 1.0, ls - 1.0, ls + 1.0] {
                    let a = c.clamp(-128.0, 127.0) as i8;
                    let ok = (1..=n).all(|j| ((p0 + j as i32 * 16 * a as i32) as f64 / 256.0 - t(k + j)).abs() <= tol);
                    if ok {
                        let e = ((p0 + n as i32 * 16 * a as i32) as f64 / 256.0 - t(k + n)).abs();
                        if best.is_none_or(|(b, _)| e < b) {
                            best = Some((e, a));
                        }
                    }
                }
                best.map(|(_, a)| a)
            };
            let ax = axis(px, &|i| target(i).0);
            let ay = if ax.is_some() { axis(py, &|i| target(i).1) } else { None };
            if let (Some(a), Some(b)) = (ax, ay) {
                best = Some((n, a, b));
                fails = 0;
            } else {
                fails += 1;
                if fails > 24 {
                    break;
                }
            }
        }
        // A PATH_TURN instead: the velocity the last step left, turned
        // rate/256 radian a frame (act2_turn's arithmetic), for as long as
        // every frame stays within the tolerance. It wins when it covers
        // more frames than the best VEL (an arc in one step).
        let turn = best_turn(px, py, vx, vy, k, last, tol, &target);
        let n_vel = best.map_or(0, |b| b.0);
        if let Some((n, rate, x, y, wx, wy)) = turn.filter(|t| t.0 > n_vel) {
            (px, py, vx, vy) = (x, y, wx, wy);
            k += n;
            match curve.last_mut() {
                Some(l) if l.cmd == PATH_TURN && l.a == rate && l.n as usize + n <= 255 => l.n += n as u8,
                _ => curve.push(PathStep { cmd: PATH_TURN, a: rate, b: 0, n: n as u8 }),
            }
            continue;
        }
        let (n, a, b) = best.unwrap_or_else(|| {
            let (tx, ty) = target(k + 1);
            let ra = ((tx * 256.0 - px as f64) / 16.0).round();
            let rb = ((ty * 256.0 - py as f64) / 16.0).round();
            too_fast += 1;
            (1, ra.clamp(-128.0, 127.0) as i8, rb.clamp(-128.0, 127.0) as i8)
        });
        px += n as i32 * 16 * a as i32;
        py += n as i32 * 16 * b as i32;
        (vx, vy) = (x16(a), x16(b));
        k += n;
        match curve.last_mut() {
            Some(l) if l.cmd == PATH_VEL && l.a == a && l.b == b && l.n as usize + n <= 255 => l.n += n as u8,
            _ => curve.push(PathStep::vel(a, b, n as u8)),
        }
    }
    let mut steps = curve.clone();
    if let End::Home(s) = end {
        steps.push(PathStep { cmd: PATH_HOME, a: s.min(127) as i8, b: 0, n: 0 });
    }
    steps.push(PathStep { cmd: PATH_END, a: 0, b: 0, n: 0 });
    let mut f = Fit { curve, steps, start, frames: last, max_err: 0.0, mean_err: 0.0, too_fast };
    let (max, mean) = error(samples, f.start, &f.steps);
    f.max_err = max;
    f.mean_err = mean;
    f
}

/// The drawn pixel of an actor replaying `steps` from `start` against the
/// samples (Euclidean, pixels): the largest and the mean.
pub fn error(samples: &[(f64, f64)], start: (i16, i16), steps: &[PathStep]) -> (f64, f64) {
    let r = replay(start.0, start.1, steps, samples.len().saturating_sub(1));
    let mut max: f64 = 0.0;
    let mut sum = 0.0;
    for (k, e) in r.iter().enumerate().take(samples.len()) {
        let (x, y) = e.pixel();
        let d = ((x as f64 - samples[k].0).powi(2) + (y as f64 - samples[k].1).powi(2)).sqrt();
        max = max.max(d);
        sum += d;
    }
    (max, sum / r.len().max(1) as f64)
}

// ------------------------------------------------------------- export

/// One step of a K3 wave (`struct wave_step`).
#[derive(Clone, Debug, PartialEq)]
pub struct WaveStep {
    pub delay: u8,
    pub ty: u8,
    /// The path's label.
    pub path: String,
    pub x: i16,
    pub y: i16,
}

/// What the export writes, and its numbers.
#[derive(Clone, Debug, PartialEq)]
pub struct Export {
    pub fit: Fit,
    /// The mirrored path's own fit (when the formation mirrors).
    pub mirror: Option<Fit>,
    pub wave: Vec<WaveStep>,
    /// C arrays (`kit_path_step`, `kit_wave_step`).
    pub c: String,
    /// Assembler (`db` / `dw`), as the Kit's own tables.
    pub asm: String,
    /// Bytes of the path tables, and of the wave (as assembled: 8 a step
    /// and the end byte).
    pub path_bytes: usize,
    pub wave_bytes: usize,
}

/// The label the export gives a path ("swoop"; its mirror "swoop_m").
pub fn label(name: &str) -> String {
    name.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect()
}

/// Compile a path: fit it (and its mirror), lay out the formation's wave,
/// write both as C and as assembler.
pub fn export(p: &PathItem) -> Export {
    let fit = self::fit(&p.samples(), p.tolerance, p.end);
    let f = p.formation;
    let mirror = f.mirror.then(|| {
        let m = p.mirrored();
        self::fit(&m.samples(), p.tolerance, p.end)
    });
    let name = label(&p.name);
    let mname = format!("{name}_m");
    let mut wave = Vec::new();
    for i in 0..f.n as i16 {
        let mirrored = f.mirror && i % 2 == 1;
        let (fx, path) = match (&mirror, mirrored) {
            (Some(m), true) => (m, mname.clone()),
            _ => (&fit, name.clone()),
        };
        let k = if f.mirror { i / 2 } else { i };
        let dx = if mirrored { -f.dx } else { f.dx };
        wave.push(WaveStep { delay: f.spacing.max(1), ty: f.ty, path, x: fx.start.0 + k * dx, y: fx.start.1 + k * f.dy });
    }
    let mut c = String::new();
    let mut asm = String::new();
    let mut tables = vec![(name.clone(), &fit)];
    if let Some(m) = &mirror {
        tables.push((mname.clone(), m));
    }
    for (lab, fx) in &tables {
        let _ = writeln!(c, "/* path {lab}: {} steps, {} bytes, {} updates; drawn within {:.2} px of the curve (tolerance {}) */", fx.steps.len(), fx.bytes(), fx.frames, fx.max_err, fmt_num(p.tolerance));
        let _ = writeln!(c, "static kit_path_step {lab}[] = {{");
        let _ = writeln!(asm, "; path {lab}: {} steps, {} bytes, {} updates; drawn within {:.2} px of the curve", fx.steps.len(), fx.bytes(), fx.frames, fx.max_err);
        let _ = writeln!(asm, "{lab}:");
        for s in &fx.steps {
            let _ = writeln!(c, "    {{ KIT_{}, {}, {}, {} }},", s.cmd_name(), s.a, s.b, s.n);
            let _ = writeln!(asm, "        db {},{},{},{}", s.cmd_name(), s.a, s.b, s.n);
        }
        let _ = writeln!(c, "}};");
    }
    let _ = writeln!(c, "/* wave {name}_wave: {} actors, {} updates apart */", wave.len(), f.spacing);
    let _ = writeln!(c, "static kit_wave_step {name}_wave[] = {{");
    let _ = writeln!(asm, "; wave {name}_wave: {} actors, {} updates apart", wave.len(), f.spacing);
    let _ = writeln!(asm, "{name}_wave:");
    for w in &wave {
        let _ = writeln!(c, "    {{ {}, {}, {}, {}, {} }},", w.delay, w.ty, w.path, w.x, w.y);
        let _ = writeln!(asm, "        db {},{}\n        dw {},{},{}", w.delay, w.ty, w.path, w.x, w.y);
    }
    let _ = writeln!(c, "    {{ KIT_WAVE_END, 0, 0, 0, 0 }},\n}};");
    let _ = writeln!(asm, "        db WAVE_END");
    let path_bytes = tables.iter().map(|(_, f)| f.bytes()).sum();
    let wave_bytes = 8 * wave.len() + 1;
    Export { fit, mirror, wave, c, asm, path_bytes, wave_bytes }
}

/// The path tables' and wave's bytes as the engine reads them (the path
/// labels laid out from `base`, in the export's order), for checks.
pub fn table_bytes(e: &Export, base: u16) -> Vec<u8> {
    let mut out = Vec::new();
    let mut addr = vec![base];
    for s in &e.fit.steps {
        out.extend(s.bytes());
    }
    if let Some(m) = &e.mirror {
        addr.push(base + out.len() as u16);
        for s in &m.steps {
            out.extend(s.bytes());
        }
    }
    for w in &e.wave {
        let a = if w.path.ends_with("_m") && addr.len() > 1 { addr[1] } else { addr[0] };
        out.extend([w.delay, w.ty, a as u8, (a >> 8) as u8, w.x as u8, (w.x >> 8) as u8, w.y as u8, (w.y >> 8) as u8]);
    }
    out.push(0xFF);
    out
}

/// Smoothing for a jerky path (the AI's `smooth_path`): each inner node's
/// handles become Catmull-Rom tangents (a third of the way to the
/// neighbours), the ends' point at their neighbour; `strength` 0-1 blends
/// from the old handles. Nodes stay where they are.
pub fn smooth(p: &PathItem, strength: f64) -> PathItem {
    let mut out = p.clone();
    let n = p.nodes.len();
    let k = strength.clamp(0.0, 1.0);
    for i in 0..n {
        let prev = if i > 0 { p.nodes[i - 1] } else { p.nodes[i] };
        let next = if i + 1 < n { p.nodes[i + 1] } else { p.nodes[i] };
        let t = ((next.x - prev.x) / 6.0, (next.y - prev.y) / 6.0);
        let (t_in, t_out) = if i == 0 || i + 1 == n { ((t.0 * 2.0, t.1 * 2.0), (t.0 * 2.0, t.1 * 2.0)) } else { (t, t) };
        let o = &mut out.nodes[i];
        o.hout = (o.hout.0 + (t_out.0 - o.hout.0) * k, o.hout.1 + (t_out.1 - o.hout.1) * k);
        o.hin = (o.hin.0 + (-t_in.0 - o.hin.0) * k, o.hin.1 + (-t_in.1 - o.hin.1) * k);
        o.hout = (round3(o.hout.0), round3(o.hout.1));
        o.hin = (round3(o.hin.0), round3(o.hin.1));
    }
    out
}

fn round3(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

/// How jerky a path is: the largest turn between neighbouring pieces of
/// its polyline, degrees (a smooth curve is a few degrees a piece).
pub fn jerk(p: &PathItem) -> f64 {
    let c = p.flatten();
    let mut worst: f64 = 0.0;
    for w in c.pts.windows(3) {
        let a = (w[1].0 - w[0].0, w[1].1 - w[0].1);
        let b = (w[2].0 - w[1].0, w[2].1 - w[1].1);
        let (la, lb) = ((a.0 * a.0 + a.1 * a.1).sqrt(), (b.0 * b.0 + b.1 * b.1).sqrt());
        if la < 1e-6 || lb < 1e-6 {
            continue;
        }
        let cos = ((a.0 * b.0 + a.1 * b.1) / (la * lb)).clamp(-1.0, 1.0);
        worst = worst.max(cos.acos().to_degrees());
    }
    worst
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_round_trips() {
        let lines: Vec<String> = ["node -12 24 out 60 0", "node 120 100 in -40 -30 out 40 30", "speed 0 2.5", "speed 100 1.5", "tolerance 0.2", "end home 56", "formation 8 spacing 6 mirror type 1"].iter().map(|s| s.to_string()).collect();
        let p = PathItem::from_lines("swoop", &lines).unwrap();
        assert_eq!(p.to_lines(), lines);
        assert_eq!(p.end, End::Home(56));
        assert!(PathItem::from_lines("x", &["wiggle 1".into()]).is_err());
    }

    #[test]
    fn a_straight_line_is_one_step() {
        let p = PathItem::new("line", vec![Node::at(0.0, 0.0), Node::at(100.0, 0.0)]);
        let f = fit(&p.samples(), 0.2, End::Stop);
        // One update to aim half a pixel up (the drawn pixel then rounds),
        // then the line.
        assert_eq!(f.curve.len(), 2, "{:?}", f.curve);
        assert_eq!(f.curve[1], PathStep::vel(32, 0, 48));
        assert_eq!(f.steps.len(), 3);
        assert!(f.max_err <= 0.5);
    }
}
