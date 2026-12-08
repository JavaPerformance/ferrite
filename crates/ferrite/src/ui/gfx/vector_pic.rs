//! U5.6: 2D vector pictures, drawing commands for adventure pictures (K13)
//! and title screens. A picture is a `vector NAME picture` item of the
//! asset format; its `~` lines are the commands, one a line:
//!
//! ```text
//! vector castle picture
//! ~ # comments
//! ~ ink 5 paper 0 bright 1      the picture's colours (the attributes)
//! ~ line 10 150 60 90 110 150   a polyline: the pen to the first point,
//! ~                             lines to the others (gx_line)
//! ~ poly 60 90 80 70 100 90     a closed polyline
//! ~ fill 60 120                 gx_flood from a point
//! ~ text 64 176 "THE CASTLE"    the ROM font, x to a multiple of 8
//! ```
//!
//! Coordinates are pixels, x 0-255, y 0-191, as the Kit's gx_ routines
//! take them. The compact form ([`encode`]: what the export writes and
//! the Kit's player `vp_draw` reads) is a byte stream: `$01-$3F` n, then
//! n + 1 points (x, y): a polyline; `$41-$7F` n, then the first point
//! and n one-byte steps (dx, dy as signed nibbles, -8..7); `$80 x y`
//! flood; `$81 x y len chars`; `$82 attr`; `$FF` the end. The replay
//! ([`replay`]) draws exactly what the player draws (zx_gfx::raster's
//! gx_line and gx_flood) and counts T-states as measured on the emulated
//! 48K, so the drawing-speed preview shows the picture as the Spectrum
//! builds it.

use std::sync::OnceLock;

use zx_gfx::raster::{self, Mode};

/// A drawing command.
#[derive(Clone, Debug, PartialEq)]
pub enum Cmd {
    Colour { ink: u8, paper: u8, bright: bool },
    Line(Vec<(u8, u8)>),
    Poly(Vec<(u8, u8)>),
    Fill(u8, u8),
    Text(u8, u8, String),
}

/// A picture: its commands (comments kept apart, by command index).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Picture {
    pub cmds: Vec<Cmd>,
}

fn pts(w: &[&str], line: usize) -> Result<Vec<(u8, u8)>, String> {
    if w.len() < 4 || !w.len().is_multiple_of(2) {
        return Err(format!("line {line}: a polyline takes two or more x y points"));
    }
    w.chunks(2)
        .map(|c| {
            let x: u32 = c[0].parse().map_err(|_| format!("line {line}: '{}' is not a number", c[0]))?;
            let y: u32 = c[1].parse().map_err(|_| format!("line {line}: '{}' is not a number", c[1]))?;
            if x > 255 || y > 191 {
                return Err(format!("line {line}: point {x},{y} is off the screen (x 0-255, y 0-191)"));
            }
            Ok((x as u8, y as u8))
        })
        .collect()
}

impl Picture {
    /// Parse the item's `~` lines.
    pub fn parse(lines: &[String]) -> Result<Picture, String> {
        let mut p = Picture::default();
        for (i, l) in lines.iter().enumerate() {
            let n = i + 1;
            let t = l.trim();
            if t.is_empty() || t.starts_with('#') {
                continue;
            }
            let (head, quoted) = match t.find('"') {
                Some(q) => (&t[..q], Some(t[q + 1..].strip_suffix('"').ok_or(format!("line {n}: unclosed \""))?)),
                None => (t, None),
            };
            let w: Vec<&str> = head.split_whitespace().collect();
            let cmd = match w[0] {
                "ink" => {
                    let mut c = Cmd::Colour { ink: 7, paper: 0, bright: false };
                    if let Cmd::Colour { ink, paper, bright } = &mut c {
                        for kv in w.chunks(2) {
                            let v: u8 = kv.get(1).and_then(|v| v.parse().ok()).ok_or(format!("line {n}: ink N paper N [bright 0|1]"))?;
                            match kv[0] {
                                "ink" => *ink = v.min(7),
                                "paper" => *paper = v.min(7),
                                "bright" => *bright = v != 0,
                                k => return Err(format!("line {n}: unknown colour '{k}'")),
                            }
                        }
                    }
                    c
                }
                "line" => Cmd::Line(pts(&w[1..], n)?),
                "poly" => {
                    let p = pts(&w[1..], n)?;
                    if p.len() < 3 {
                        return Err(format!("line {n}: a closed polyline takes three or more points"));
                    }
                    Cmd::Poly(p)
                }
                "fill" => match pts(&[w.get(1).copied().unwrap_or(""), w.get(2).copied().unwrap_or(""), "0", "0"], n)?.as_slice() {
                    [a, _] if w.len() == 3 => Cmd::Fill(a.0, a.1),
                    _ => return Err(format!("line {n}: fill X Y")),
                },
                "text" => {
                    let s = quoted.ok_or(format!("line {n}: text X Y \"WORDS\""))?;
                    let p = pts(&[w.get(1).copied().unwrap_or(""), w.get(2).copied().unwrap_or(""), "0", "0"], n)?;
                    if s.len() > 32 || !s.bytes().all(|b| (32..128).contains(&b)) {
                        return Err(format!("line {n}: text of up to 32 printable ASCII characters"));
                    }
                    Cmd::Text(p[0].0 & !7, p[0].1.min(184), s.to_string())
                }
                k => return Err(format!("line {n}: unknown command '{k}' (ink, line, poly, fill, text)")),
            };
            p.cmds.push(cmd);
        }
        Ok(p)
    }

    /// The `~` lines.
    pub fn to_lines(&self) -> Vec<String> {
        let ps = |p: &[(u8, u8)]| p.iter().map(|(x, y)| format!("{x} {y}")).collect::<Vec<_>>().join(" ");
        self.cmds
            .iter()
            .map(|c| match c {
                Cmd::Colour { ink, paper, bright } => format!("ink {ink} paper {paper} bright {}", *bright as u8),
                Cmd::Line(p) => format!("line {}", ps(p)),
                Cmd::Poly(p) => format!("poly {}", ps(p)),
                Cmd::Fill(x, y) => format!("fill {x} {y}"),
                Cmd::Text(x, y, s) => format!("text {x} {y} \"{s}\""),
            })
            .collect()
    }

    /// The attribute byte (the last colour command's; white on black).
    pub fn attr(&self) -> u8 {
        self.cmds.iter().rev().find_map(|c| if let Cmd::Colour { ink, paper, bright } = c { Some(ink | paper << 3 | (*bright as u8) << 6) } else { None }).unwrap_or(7)
    }
}

/// The ROM font (96 characters from code 32), from the emulator's ROM.
pub fn rom_font() -> &'static [u8] {
    static F: OnceLock<Vec<u8>> = OnceLock::new();
    F.get_or_init(|| {
        let m = zx::Machine::new(zx::Model::Spectrum48k);
        (0x3D00..0x4000u16).map(|a| m.peek(a)).collect()
    })
}

/// The compact form: the bytes the export writes and vp_draw reads.
pub fn encode(p: &Picture) -> Vec<u8> {
    let mut b = Vec::new();
    let stroke = |b: &mut Vec<u8>, pts: &[(u8, u8)]| {
        for chunk_start in (0..pts.len().saturating_sub(1)).step_by(63) {
            let seg = &pts[chunk_start..(chunk_start + 64).min(pts.len())];
            let n = seg.len() - 1;
            let short = seg.windows(2).all(|w| (-8..=7).contains(&(w[1].0 as i32 - w[0].0 as i32)) && (-8..=7).contains(&(w[1].1 as i32 - w[0].1 as i32)));
            if short {
                b.push(0x40 | n as u8);
                b.extend([seg[0].0, seg[0].1]);
                for w in seg.windows(2) {
                    let dx = (w[1].0 as i32 - w[0].0 as i32) as u8 & 15;
                    let dy = (w[1].1 as i32 - w[0].1 as i32) as u8 & 15;
                    b.push(dx << 4 | dy);
                }
            } else {
                b.push(n as u8);
                for (x, y) in seg {
                    b.extend([*x, *y]);
                }
            }
        }
    };
    for c in &p.cmds {
        match c {
            Cmd::Colour { .. } => b.extend([0x82, p.attr()]),
            Cmd::Line(pts) => stroke(&mut b, pts),
            Cmd::Poly(pts) => {
                let mut v = pts.clone();
                v.push(pts[0]);
                stroke(&mut b, &v);
            }
            Cmd::Fill(x, y) => b.extend([0x80, *x, *y]),
            Cmd::Text(x, y, s) => {
                b.extend([0x81, *x, *y, s.len() as u8]);
                b.extend(s.bytes());
            }
        }
    }
    b.push(0xFF);
    b
}

/// What the player does, step by step: a line, a fill, a glyph, the
/// colours.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    Line((u8, u8), (u8, u8)),
    Fill(u8, u8),
    Glyph(u8, u8, u8),
    Attr(u8),
}

/// The bytes back to the player's steps (as vp_draw walks them).
pub fn decode(b: &[u8]) -> Result<Vec<Step>, String> {
    let mut out = Vec::new();
    let mut i = 0;
    let get = |i: usize| b.get(i).copied().ok_or_else(|| format!("the picture ends inside a command at byte {i}"));
    loop {
        let op = get(i)?;
        i += 1;
        match op {
            0xFF => return Ok(out),
            0x80 => {
                out.push(Step::Fill(get(i)?, get(i + 1)?));
                i += 2;
            }
            0x81 => {
                let (mut x, y, n) = (get(i)?, get(i + 1)?, get(i + 2)? as usize);
                i += 3;
                for _ in 0..n {
                    out.push(Step::Glyph(x, y, get(i)?));
                    x = x.wrapping_add(8);
                    i += 1;
                }
            }
            0x82 => {
                out.push(Step::Attr(get(i)?));
                i += 1;
            }
            0x01..=0x3F => {
                let mut at = (get(i)?, get(i + 1)?);
                i += 2;
                for _ in 0..op {
                    let q = (get(i)?, get(i + 1)?);
                    i += 2;
                    out.push(Step::Line(at, q));
                    at = q;
                }
            }
            0x41..=0x7F => {
                let mut at = (get(i)?, get(i + 1)?);
                i += 2;
                for _ in 0..op & 0x3F {
                    let s = get(i)?;
                    i += 1;
                    let sx = ((s as i8) >> 4) as i32;
                    let sy = (((s << 4) as i8) >> 4) as i32;
                    let q = ((at.0 as i32 + sx) as u8, (at.1 as i32 + sy) as u8);
                    out.push(Step::Line(at, q));
                    at = q;
                }
            }
            _ => return Err(format!("unknown command ${op:02X} at byte {}", i - 1)),
        }
    }
}

/// T-states of a step as vp_draw takes them on the 48K, calibrated on
/// the emulated Spectrum (vector_engine::run_player, contention
/// included): a line 500 + 95 a pixel (gx_line's 250..400 + 74..110 a
/// pixel and the player's work), a fill 2,000 + 615 a pixel filled
/// (gx_flood tests each pixel several times), a glyph 1,800 (eight
/// gx_addr calls), the colours 24,000 (768 attributes).
pub fn step_cost(s: &Step, pixels: usize) -> u32 {
    match s {
        Step::Line(..) => 500 + 95 * pixels as u32,
        Step::Fill(..) => 2_000 + 615 * pixels as u32,
        Step::Glyph(..) => 1_800,
        Step::Attr(_) => 24_000,
    }
}

/// The picture as the player draws it: the screen after each step, by
/// T-state. Returns (screen bytes, attribute, per step: T-states at its
/// end).
pub struct Replay {
    pub steps: Vec<Step>,
    /// The T-state at which each step ends.
    pub ends: Vec<u32>,
    pub attr: u8,
}

pub fn replay(p: &Picture) -> Result<Replay, String> {
    let steps = decode(&encode(p))?;
    let mut buf = vec![0u8; 6144];
    let mut t = 0u32;
    let mut ends = Vec::with_capacity(steps.len());
    for s in &steps {
        let px = draw_step(&mut buf, s);
        t += step_cost(s, px);
        ends.push(t);
    }
    Ok(Replay { steps, ends, attr: p.attr() })
}

impl Replay {
    pub fn total(&self) -> u32 {
        self.ends.last().copied().unwrap_or(0)
    }
    /// The screen after the steps done by T-state `t`.
    pub fn screen_at(&self, t: u32) -> Vec<u8> {
        let mut buf = vec![0u8; 6144];
        for (s, e) in self.steps.iter().zip(&self.ends) {
            if *e > t {
                break;
            }
            draw_step(&mut buf, s);
        }
        buf
    }
}

/// Draw one step; the pixels it drew (a fill: the pixels it set).
pub fn draw_step(buf: &mut [u8], s: &Step) -> usize {
    match s {
        Step::Line(p, q) => {
            let px = raster::line(p.0, p.1.min(191), q.0, q.1.min(191));
            for (x, y) in &px {
                raster::put(buf, *x, *y, Mode::Or);
            }
            px.len()
        }
        Step::Fill(x, y) => {
            let before = buf.iter().map(|b| b.count_ones() as usize).sum::<usize>();
            raster::flood(buf, [0, 0, 255, 191], *x, (*y).min(191), 64);
            let after = buf.iter().map(|b| b.count_ones() as usize).sum::<usize>();
            after - before
        }
        Step::Glyph(x, y, c) => {
            let f = rom_font();
            let g = (*c as usize).saturating_sub(32) * 8;
            for r in 0..8u8 {
                let yy = y.saturating_add(r);
                if yy < 192 {
                    let a = raster::addr(*x, yy);
                    buf[a] |= f.get(g + r as usize).copied().unwrap_or(0);
                }
            }
            8
        }
        Step::Attr(_) => 0,
    }
}

/// The asm the export writes: the label and the bytes, commented.
pub fn to_asm(label: &str, p: &Picture) -> String {
    let b = encode(p);
    let mut s = format!("; {label}: a vector picture for vp_draw ({} bytes; generated by the vector studio)\n{label}:\n", b.len());
    for ch in b.chunks(16) {
        s += &format!("        db {}\n", ch.iter().map(|x| format!("${x:02X}")).collect::<Vec<_>>().join(","));
    }
    s
}

/// The prompt for tracing an image with a model (the AI hook: the model
/// answers in the command grammar; Ferrite calls none).
pub fn trace_prompt(image: &str, detail: &str) -> String {
    format!(
        "Trace the picture {image} as ZX Spectrum vector drawing commands for the Game Kit's vp_draw, one a line:\n\
         ink N paper N bright 0|1   (colours 0-7)\n\
         line X Y X Y ...           a polyline (x 0-255, y 0-191, y down)\n\
         poly X Y X Y X Y ...       a closed polyline\n\
         fill X Y                   flood-fill the closed region round a point\n\
         text X Y \"WORDS\"           the ROM font, x a multiple of 8\n\
         Keep it small: few points, long straight lines, fills only inside closed shapes. {detail}\n\
         Answer with the commands only."
    )
}

/// A model's reply as a picture: fences and prose lines dropped, every
/// command checked (with its line).
pub fn picture_from_reply(reply: &str) -> Result<Picture, String> {
    let lines: Vec<String> = reply
        .lines()
        .map(str::trim)
        .filter(|l| !l.starts_with("```"))
        .filter(|l| l.split_whitespace().next().is_some_and(|w| ["ink", "line", "poly", "fill", "text", "#"].contains(&w)) || l.is_empty())
        .map(str::to_string)
        .collect();
    let p = Picture::parse(&lines)?;
    if p.cmds.is_empty() {
        return Err("the reply has no drawing commands".into());
    }
    Ok(p)
}

/// A new picture to start from.
pub fn sample() -> Picture {
    Picture::parse(
        &["ink 5 paper 0 bright 1", "poly 40 150 128 40 216 150", "line 40 150 216 150", "poly 100 150 100 110 156 110 156 150", "fill 128 80", "text 80 168 \"A NEW PICTURE\""]
            .map(String::from),
    )
    .unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_format_round_trips_and_encodes_compactly() {
        let p = sample();
        assert_eq!(Picture::parse(&p.to_lines()).unwrap(), p);
        let b = encode(&p);
        assert_eq!(*b.last().unwrap(), 0xFF);
        // Small next to a bitmap screen (6,912 bytes).
        assert!(b.len() < 80, "{} bytes", b.len());
        // Short steps pack into a byte each.
        let s = Picture::parse(&["line 10 10 13 12 20 12 27 5".into()]).unwrap();
        assert_eq!(encode(&s), vec![0x43, 10, 10, 0x32, 0x70, 0x79, 0xFF]);
        let back = decode(&encode(&s)).unwrap();
        assert_eq!(back, vec![Step::Line((10, 10), (13, 12)), Step::Line((13, 12), (20, 12)), Step::Line((20, 12), (27, 5))]);
        // A long polyline splits into commands of 63 steps.
        let long: Vec<String> = vec![format!("line {}", (0..100).map(|i| format!("{} {}", i * 2, (i * 37) % 190)).collect::<Vec<_>>().join(" "))];
        let lp = Picture::parse(&long).unwrap();
        assert_eq!(decode(&encode(&lp)).unwrap().len(), 99);
        // Errors carry their line.
        assert!(Picture::parse(&["line 10 10".into()]).unwrap_err().starts_with("line 1"));
        assert!(Picture::parse(&["# x".into(), "fill 300 2".into()]).unwrap_err().contains("line 2"));
        assert!(Picture::parse(&["circle 3 4 5".into()]).unwrap_err().contains("unknown command"));
    }

    #[test]
    fn the_replay_builds_the_picture_at_spectrum_speed() {
        let r = replay(&sample()).unwrap();
        let full = r.screen_at(u32::MAX);
        assert!(full.iter().any(|b| *b != 0));
        // Halfway there is less of it; at 0 nothing.
        let half = r.screen_at(r.total() / 2);
        let ones = |b: &[u8]| b.iter().map(|x| x.count_ones()).sum::<u32>();
        assert!(ones(&half) < ones(&full));
        assert_eq!(ones(&r.screen_at(0)), 0);
        // The fill dominates: the roof's inside is set.
        assert!(raster::get(&full, 128, 80));
        assert!(r.total() > 10_000 && r.total() < 10_000_000, "{}", r.total());
        // The glyphs are the ROM's ("A" has its crossbar).
        assert_eq!(rom_font()[(b'A' - 32) as usize * 8 + 4], 0b0111_1110);
    }

    #[test]
    fn a_traced_reply_is_checked_before_it_is_used() {
        // A canned reply, as a model would give it (no model is called).
        let reply = "Here is the trace:\n```\nink 6 paper 1 bright 0\npoly 20 100 60 60 100 100\nfill 60 90\ntext 16 120 \"HUT\"\n```\n";
        let p = picture_from_reply(reply).unwrap();
        assert_eq!(p.cmds.len(), 4);
        assert_eq!(p.attr(), 6 | 1 << 3);
        assert!(picture_from_reply("I cannot see the image.").is_err());
        assert!(picture_from_reply("line 1 2 999 4").unwrap_err().contains("off the screen"));
        assert!(trace_prompt("hut.png", "").contains("poly X Y"));
    }
}
