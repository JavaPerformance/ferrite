//! U5.3d: cut-out characters. A rig is an asset of parts (small pictures,
//! each with a pivot) on bones (a part, where its pivot sits in its
//! parent's frame, its parent), posed by angles on keyframes. It bakes to
//! ordinary Sprites 2 frames (rotation by nearest neighbour, then a "fix
//! pixels" pass the artist can review), or stays as parts for big sprites
//! (K16: each part drawn at its offset every update), with the byte and
//! T-state cost of each choice.
//!
//! ```text
//! rig bot
//! ~ size 24 24 origin 12 12        the baked frame, the root's place in it
//! ~ part head 8 8                  a part: its rows follow (# ink, . paper,
//! ~ | ..####..                     space transparent)
//! ~ bone torso torso pivot 4 7 at 0 0
//! ~ bone head head pivot 4 7 at 0 -7 parent torso
//! ~ pose 0 head 0 arm_l 30         at tick 0: bone angles, degrees
//! ~ cycle 16                       poses repeat every 16 ticks
//! ```
//!
//! Angles add down the bones (a child turns with its parent) and are
//! eased in and out between poses. Everything is `f64` in a fixed order:
//! the same rig bakes to the same frames.

use zx_gfx::Sprite;
use zx_gfx::anim::{Geom, Step};

use crate::model::{AnimItem, ImageItem, Kind, StubItem};

#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub name: String,
    pub w: usize,
    pub h: usize,
    /// Rows: b'#' ink, b'.' paper, b' ' transparent.
    pub rows: Vec<Vec<u8>>,
}

impl Part {
    fn at(&self, x: i32, y: i32) -> u8 {
        if x < 0 || y < 0 || x as usize >= self.w || y as usize >= self.h {
            return b' ';
        }
        self.rows[y as usize].get(x as usize).copied().unwrap_or(b' ')
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Bone {
    pub name: String,
    pub part: String,
    pub pivot: (f64, f64),
    /// Where the pivot sits: from the parent's pivot (in its frame), or
    /// from the origin for a root.
    pub at: (f64, f64),
    pub parent: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pose {
    pub t: u32,
    /// (bone, degrees).
    pub angles: Vec<(String, f64)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Rig {
    pub name: String,
    pub w: usize,
    pub h: usize,
    pub origin: (f64, f64),
    pub parts: Vec<Part>,
    pub bones: Vec<Bone>,
    pub poses: Vec<Pose>,
    pub cycle: u32,
}

fn num(w: &[&str], k: usize, what: &str, line: usize) -> Result<f64, String> {
    w.get(k).ok_or(format!("rig line {line}: {what} missing"))?.parse::<f64>().map_err(|_| format!("rig line {line}: {what}: not a number"))
}

fn fmt(v: f64) -> String {
    crate::path::fmt_num(v)
}

impl Rig {
    pub fn from_stub(s: &StubItem) -> Result<Rig, String> {
        Rig::from_lines(&s.name, &s.lines)
    }

    pub fn to_stub(&self) -> StubItem {
        StubItem { kind: Kind::Rig, name: self.name.clone(), args: String::new(), lines: self.to_lines() }
    }

    pub fn from_lines(name: &str, lines: &[String]) -> Result<Rig, String> {
        let mut r = Rig { name: name.to_string(), w: 24, h: 24, origin: (12.0, 12.0), parts: Vec::new(), bones: Vec::new(), poses: Vec::new(), cycle: 0 };
        for (i, l) in lines.iter().enumerate() {
            let line = i + 1;
            if let Some(row) = l.strip_prefix("| ") {
                let p = r.parts.last_mut().ok_or(format!("rig {name} line {line}: a row before any part"))?;
                let mut v: Vec<u8> = row.bytes().collect();
                v.resize(p.w, b' ');
                p.rows.push(v);
                continue;
            }
            let w: Vec<&str> = l.split_whitespace().collect();
            match w.first().copied() {
                Some("size") => {
                    r.w = num(&w, 1, "width", line)?.clamp(1.0, 48.0) as usize;
                    r.h = num(&w, 2, "height", line)?.clamp(1.0, 64.0) as usize;
                    if let Some(k) = w.iter().position(|x| *x == "origin") {
                        r.origin = (num(&w, k + 1, "origin x", line)?, num(&w, k + 2, "origin y", line)?);
                    }
                }
                Some("part") => {
                    let pn = w.get(1).ok_or(format!("rig line {line}: part: a name"))?.to_string();
                    r.parts.push(Part { name: pn, w: num(&w, 2, "part width", line)? as usize, h: num(&w, 3, "part height", line)? as usize, rows: Vec::new() });
                }
                Some("bone") => {
                    let bn = w.get(1).ok_or(format!("rig line {line}: bone: a name"))?.to_string();
                    let part = w.get(2).ok_or(format!("rig line {line}: bone {bn}: its part"))?.to_string();
                    let k = w.iter().position(|x| *x == "pivot").ok_or(format!("rig line {line}: bone {bn}: pivot X Y"))?;
                    let pivot = (num(&w, k + 1, "pivot x", line)?, num(&w, k + 2, "pivot y", line)?);
                    let k = w.iter().position(|x| *x == "at").ok_or(format!("rig line {line}: bone {bn}: at X Y"))?;
                    let at = (num(&w, k + 1, "at x", line)?, num(&w, k + 2, "at y", line)?);
                    let parent = w.iter().position(|x| *x == "parent").and_then(|k| w.get(k + 1)).map(|s| s.to_string());
                    r.bones.push(Bone { name: bn, part, pivot, at, parent });
                }
                Some("pose") => {
                    let t = num(&w, 1, "pose tick", line)? as u32;
                    let mut angles = Vec::new();
                    let mut k = 2;
                    while k + 1 < w.len() {
                        angles.push((w[k].to_string(), num(&w, k + 1, "angle", line)?));
                        k += 2;
                    }
                    r.poses.push(Pose { t, angles });
                }
                Some("cycle") => r.cycle = num(&w, 1, "cycle", line)? as u32,
                None => {}
                Some(o) => return Err(format!("rig {name} line {line}: '{o}': size, part, bone, pose or cycle")),
            }
        }
        for p in &mut r.parts {
            p.rows.resize(p.h, vec![b' '; p.w]);
        }
        for b in &r.bones {
            if !r.parts.iter().any(|p| p.name == b.part) {
                return Err(format!("rig {name}: bone {} uses part {}, which is not there", b.name, b.part));
            }
            if let Some(pa) = &b.parent
                && !r.bones.iter().take_while(|x| x.name != b.name).any(|x| x.name == *pa)
            {
                return Err(format!("rig {name}: bone {}'s parent {pa} must come before it", b.name));
            }
        }
        r.poses.sort_by_key(|p| p.t);
        Ok(r)
    }

    pub fn to_lines(&self) -> Vec<String> {
        let mut out = vec![format!("size {} {} origin {} {}", self.w, self.h, fmt(self.origin.0), fmt(self.origin.1))];
        for p in &self.parts {
            out.push(format!("part {} {} {}", p.name, p.w, p.h));
            for r in &p.rows {
                out.push(format!("| {}", String::from_utf8_lossy(r).trim_end()));
            }
        }
        for b in &self.bones {
            let mut l = format!("bone {} {} pivot {} {} at {} {}", b.name, b.part, fmt(b.pivot.0), fmt(b.pivot.1), fmt(b.at.0), fmt(b.at.1));
            if let Some(p) = &b.parent {
                l += &format!(" parent {p}");
            }
            out.push(l);
        }
        for p in &self.poses {
            let mut l = format!("pose {}", p.t);
            for (b, a) in &p.angles {
                l += &format!(" {b} {}", fmt(*a));
            }
            out.push(l);
        }
        if self.cycle > 0 {
            out.push(format!("cycle {}", self.cycle));
        }
        out
    }

    /// The poses' span: the cycle, else the last pose's tick + 1.
    pub fn length(&self) -> u32 {
        if self.cycle > 0 { self.cycle } else { self.poses.last().map_or(1, |p| p.t + 1) }
    }

    /// Each bone's angle at tick `t` (degrees), eased in and out between
    /// poses (round the cycle when there is one).
    pub fn angles_at(&self, t: f64) -> Vec<f64> {
        let ps = &self.poses;
        let angle = |p: &Pose, b: &str| p.angles.iter().find(|(n, _)| n == b).map_or(0.0, |x| x.1);
        self.bones
            .iter()
            .map(|b| {
                if ps.is_empty() {
                    return 0.0;
                }
                let len = self.length() as f64;
                let t = if self.cycle > 0 { t.rem_euclid(len) } else { t };
                let (a, b2, u) = match ps.iter().rposition(|p| p.t as f64 <= t) {
                    None => (ps.last().unwrap(), &ps[0], if self.cycle > 0 { (t + len - ps.last().unwrap().t as f64) / (ps[0].t as f64 + len - ps.last().unwrap().t as f64).max(1e-9) } else { 1.0 }),
                    Some(i) if i + 1 < ps.len() => (&ps[i], &ps[i + 1], (t - ps[i].t as f64) / (ps[i + 1].t as f64 - ps[i].t as f64)),
                    Some(i) if self.cycle > 0 => (&ps[i], &ps[0], (t - ps[i].t as f64) / (ps[0].t as f64 + len - ps[i].t as f64).max(1e-9)),
                    Some(i) => (&ps[i], &ps[i], 0.0),
                };
                let e = crate::anim::ease(crate::model::Ease::InOut, u);
                let (x, y) = (angle(a, &b.name), angle(b2, &b.name));
                x + (y - x) * e
            })
            .collect()
    }

    /// Where each bone's pivot is and its total angle (radians), for the
    /// angles given.
    pub fn layout(&self, angles: &[f64]) -> Vec<((f64, f64), f64)> {
        let mut out: Vec<((f64, f64), f64)> = Vec::new();
        for (i, b) in self.bones.iter().enumerate() {
            let own = angles.get(i).copied().unwrap_or(0.0).to_radians();
            let (pos, total) = match b.parent.as_ref().and_then(|p| self.bones.iter().position(|x| x.name == *p)) {
                Some(j) if j < out.len() => {
                    let ((px, py), pa) = out[j];
                    let (s, c) = pa.sin_cos();
                    ((px + b.at.0 * c - b.at.1 * s, py + b.at.0 * s + b.at.1 * c), pa + own)
                }
                _ => ((self.origin.0 + b.at.0, self.origin.1 + b.at.1), own),
            };
            out.push((pos, total));
        }
        out
    }

    /// The rig drawn at tick `t`: rotation by nearest neighbour (each
    /// pixel of the frame takes the part's pixel it comes from), bones in
    /// order (later ones over earlier ones).
    pub fn draw(&self, t: f64) -> Sprite {
        let angles = self.angles_at(t);
        self.draw_angles(&angles)
    }

    pub fn draw_angles(&self, angles: &[f64]) -> Sprite {
        let mut s = Sprite::new(self.w, self.h);
        s.mask = Some(vec![0; s.stride() * self.h]);
        for (b, ((jx, jy), a)) in self.bones.iter().zip(self.layout(angles)) {
            let Some(p) = self.parts.iter().find(|p| p.name == b.part) else { continue };
            let (sn, cs) = a.sin_cos();
            for y in 0..self.h {
                for x in 0..self.w {
                    // The frame pixel's centre back into the part.
                    let (dx, dy) = (x as f64 + 0.5 - jx, y as f64 + 0.5 - jy);
                    let (ux, uy) = (dx * cs + dy * sn, -dx * sn + dy * cs);
                    let (px, py) = ((ux + b.pivot.0).floor() as i32, (uy + b.pivot.1).floor() as i32);
                    match p.at(px, py) {
                        b'#' => {
                            s.set_opaque(x, y, true);
                            s.set_pixel(x, y, true);
                        }
                        b'.' => {
                            s.set_opaque(x, y, true);
                            s.set_pixel(x, y, false);
                        }
                        _ => {}
                    }
                }
            }
        }
        s
    }
}

/// "Fix pixels": a lone ink pixel (no ink among its eight neighbours)
/// becomes paper, and a pixel enclosed by ink on all four sides becomes
/// ink. Returns how many changed (the artist reviews them).
pub fn fix_pixels(s: &mut Sprite) -> usize {
    let (w, h) = (s.width as i32, s.height as i32);
    let ink = |s: &Sprite, x: i32, y: i32| x >= 0 && y >= 0 && x < w && y < h && s.opaque(x as usize, y as usize) && s.pixel(x as usize, y as usize);
    let src = s.clone();
    let mut n = 0;
    for y in 0..h {
        for x in 0..w {
            let here = ink(&src, x, y);
            let around8 = (-1..=1).flat_map(|dy| (-1..=1).map(move |dx| (dx, dy))).filter(|&(dx, dy)| (dx, dy) != (0, 0) && ink(&src, x + dx, y + dy)).count();
            let around4 = [(1, 0), (-1, 0), (0, 1), (0, -1)].iter().filter(|(dx, dy)| ink(&src, x + dx, y + dy)).count();
            if here && around8 == 0 {
                s.set_pixel(x as usize, y as usize, false);
                n += 1;
            } else if !here && around4 == 4 {
                s.set_opaque(x as usize, y as usize, true);
                s.set_pixel(x as usize, y as usize, true);
                n += 1;
            }
        }
    }
    n
}

/// A baked frame as an image: hotspot at the rig's origin, the hit box
/// round its pixels.
pub fn frame_image(name: &str, rig: &Rig, s: Sprite) -> ImageItem {
    let mut img = ImageItem::from_sprite(name, s, false);
    let (ox, oy) = (rig.origin.0.round() as u8, rig.origin.1.round() as u8);
    img.geom = Geom { hot_x: ox, hot_y: oy, ..img.geom };
    if let Some(((x0, y0, x1, y1), _)) = crate::anim::ink_box(&img) {
        img.geom.box_x = x0 as i8;
        img.geom.box_y = y0 as i8;
        img.geom.box_w = (x1 - x0) as u8;
        img.geom.box_h = (y1 - y0) as u8;
    }
    img
}

/// Bake `n` frames over the rig's length: images `PREFIX_0`.. and a
/// looping sequence `PREFIX` showing each for an equal share of ticks.
/// Also the "fix pixels" count of each frame.
pub fn bake(rig: &Rig, prefix: &str, n: usize, fix: bool) -> (Vec<ImageItem>, AnimItem, Vec<usize>) {
    let n = n.max(1);
    let len = rig.length().max(1) as f64;
    let mut images = Vec::new();
    let mut fixed = Vec::new();
    for k in 0..n {
        let mut s = rig.draw(k as f64 * len / n as f64);
        fixed.push(if fix { fix_pixels(&mut s) } else { 0 });
        images.push(frame_image(&format!("{prefix}_{k}"), rig, s));
    }
    let hold = ((len / n as f64).round() as u8).max(1);
    let mut steps: Vec<Step> = images.iter().map(|i| Step::Show(i.name.clone(), hold)).collect();
    if rig.cycle > 0 {
        steps.push(Step::Goto(0));
    } else {
        steps.push(Step::Stop);
    }
    let mut a = AnimItem::new(prefix, steps);
    a.fps = 25;
    (images, a, fixed)
}

/// In-between poses: `count` evenly between the poses at ticks `from` and
/// `to` (the AI's make_inbetweens on a rig), as new poses.
pub fn inbetweens(rig: &Rig, from: u32, to: u32, count: usize) -> Rig {
    let mut r = rig.clone();
    let a = rig.angles_at(from as f64);
    let b = rig.angles_at(to as f64);
    for k in 1..=count {
        let u = k as f64 / (count + 1) as f64;
        let t = from + ((to - from) as f64 * u).round() as u32;
        if r.poses.iter().any(|p| p.t == t) {
            continue;
        }
        let angles = rig.bones.iter().enumerate().map(|(i, bn)| (bn.name.clone(), ((a[i] + (b[i] - a[i]) * u) * 10.0).round() / 10.0)).collect();
        r.poses.push(Pose { t, angles });
    }
    r.poses.sort_by_key(|p| p.t);
    r
}

/// The cycles the AI's make_cycle writes: poses for bones named head,
/// torso, arm_l, arm_r, leg_l, leg_r (others stay at 0).
pub const CYCLES: [&str; 4] = ["walk", "run", "jump", "attack"];

pub fn cycle(rig: &Rig, kind: &str) -> Result<Rig, String> {
    let mut r = rig.clone();
    let p = |t: u32, a: &[(&str, f64)]| Pose { t, angles: a.iter().filter(|(b, _)| rig.bones.iter().any(|x| x.name == *b)).map(|(b, v)| (b.to_string(), *v)).collect() };
    r.poses = match kind {
        "walk" => vec![
            p(0, &[("arm_l", 30.0), ("arm_r", -30.0), ("leg_l", -25.0), ("leg_r", 25.0), ("head", 0.0)]),
            p(4, &[("arm_l", 0.0), ("arm_r", 0.0), ("leg_l", 0.0), ("leg_r", 0.0), ("head", 5.0)]),
            p(8, &[("arm_l", -30.0), ("arm_r", 30.0), ("leg_l", 25.0), ("leg_r", -25.0), ("head", 0.0)]),
            p(12, &[("arm_l", 0.0), ("arm_r", 0.0), ("leg_l", 0.0), ("leg_r", 0.0), ("head", -5.0)]),
        ],
        "run" => vec![
            p(0, &[("torso", 10.0), ("arm_l", 55.0), ("arm_r", -55.0), ("leg_l", -45.0), ("leg_r", 45.0)]),
            p(3, &[("torso", 10.0), ("arm_l", 0.0), ("arm_r", 0.0), ("leg_l", 0.0), ("leg_r", 0.0)]),
            p(6, &[("torso", 10.0), ("arm_l", -55.0), ("arm_r", 55.0), ("leg_l", 45.0), ("leg_r", -45.0)]),
            p(9, &[("torso", 10.0), ("arm_l", 0.0), ("arm_r", 0.0), ("leg_l", 0.0), ("leg_r", 0.0)]),
        ],
        "jump" => vec![
            p(0, &[("leg_l", 40.0), ("leg_r", -40.0), ("arm_l", -20.0), ("arm_r", 20.0)]),
            p(4, &[("leg_l", 0.0), ("leg_r", 0.0), ("arm_l", 150.0), ("arm_r", -150.0), ("head", -10.0)]),
            p(10, &[("leg_l", -30.0), ("leg_r", 30.0), ("arm_l", 90.0), ("arm_r", -90.0)]),
            p(14, &[("leg_l", 40.0), ("leg_r", -40.0), ("arm_l", -20.0), ("arm_r", 20.0)]),
        ],
        "attack" => vec![
            p(0, &[("arm_r", 0.0), ("torso", 0.0)]),
            p(3, &[("arm_r", -150.0), ("torso", -10.0)]),
            p(5, &[("arm_r", -90.0), ("torso", 15.0)]),
            p(9, &[("arm_r", 0.0), ("torso", 0.0)]),
        ],
        k => return Err(format!("make_cycle: kind {k:?}: walk, run, jump or attack")),
    };
    r.cycle = match kind {
        "walk" => 16,
        "run" => 12,
        _ => 0,
    };
    Ok(r)
}

/// Baked frames against parts kept apart (K16's big sprites), in bytes
/// and T-states an update.
#[derive(Clone, Debug, PartialEq)]
pub struct RigCost {
    pub frames: usize,
    pub baked_bytes: usize,
    pub baked_t: u32,
    /// Parts: each part's distinct angles (to 15°) pre-rotated, plus a
    /// pose table (3 bytes a bone a frame: dx, dy, picture).
    pub part_pictures: usize,
    pub parts_bytes: usize,
    pub parts_t: u32,
}

/// The cost of `n` baked frames against the parts.
pub fn cost(rig: &Rig, n: usize, style: &crate::StyleSheet) -> RigCost {
    let kit = crate::cost::KitCosts::builtin();
    let len = rig.length().max(1) as f64;
    let shifts = 8;
    let frame = zx_gfx::anim::frame_bytes(&Sprite::new(rig.w, rig.h), shifts);
    let draw = |w: usize, h: usize| crate::cost::image_draw(&ImageItem::new("x", w.max(1), h.max(1)), style, kit).map_or(0, |d| d.hi);
    let baked_t = draw(rig.w, rig.h);
    let mut pictures = 0;
    let mut bytes = 0;
    let mut t = 0;
    for (i, b) in rig.bones.iter().enumerate() {
        let Some(p) = rig.parts.iter().find(|p| p.name == b.part) else { continue };
        let mut seen: Vec<i64> = Vec::new();
        for k in 0..n {
            let a = rig.layout(&rig.angles_at(k as f64 * len / n as f64))[i].1.to_degrees();
            let q = (a / 15.0).round() as i64;
            if !seen.contains(&q) {
                seen.push(q);
            }
        }
        // A rotated part's box: up to its diagonal.
        let d = ((p.w * p.w + p.h * p.h) as f64).sqrt().ceil() as usize;
        pictures += seen.len();
        bytes += seen.len() * zx_gfx::anim::frame_bytes(&Sprite::new(d, d), shifts);
        t += draw(d, d);
    }
    bytes += 3 * rig.bones.len() * n;
    RigCost { frames: n, baked_bytes: n * frame, baked_t, part_pictures: pictures, parts_bytes: bytes, parts_t: t }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bot() -> Rig {
        let lines: Vec<String> = [
            "size 16 16 origin 8 8",
            "part body 4 6",
            "| ####",
            "| #..#",
            "| #..#",
            "| #..#",
            "| #..#",
            "| ####",
            "part arm 2 5",
            "| ##",
            "| ##",
            "| ##",
            "| ##",
            "| ##",
            "bone body body pivot 2 3 at 0 0",
            "bone arm_r arm pivot 1 0 at 2 -2 parent body",
            "pose 0 arm_r 0",
            "pose 8 arm_r 90",
            "cycle 16",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        Rig::from_lines("bot", &lines).unwrap()
    }

    #[test]
    fn rigs_round_trip_and_pose() {
        let r = bot();
        assert_eq!(Rig::from_lines("bot", &r.to_lines()).unwrap(), r);
        assert_eq!(r.angles_at(0.0), [0.0, 0.0]);
        assert_eq!(r.angles_at(8.0), [0.0, 90.0]);
        assert_eq!(r.angles_at(4.0)[1], 45.0);
        assert_eq!(r.angles_at(16.0), r.angles_at(0.0));
        assert!(Rig::from_lines("x", &["bone a nopart pivot 0 0 at 0 0".into()]).is_err());
    }

    #[test]
    fn a_quarter_turn_moves_the_arm() {
        let r = bot();
        let s0 = r.draw(0.0);
        let s8 = r.draw(8.0);
        assert_ne!(s0, s8);
        assert_eq!(r.draw(8.0), s8, "deterministic");
    }
}
