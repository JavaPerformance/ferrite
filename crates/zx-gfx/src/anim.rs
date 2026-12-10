//! Sprite animations for the Game Kit's Sprites (games/kit/sprite_frames.asm):
//! the studio's `.anim` files (the animation editor's format), their
//! frames as animation frames (pre-shifted copies with the 8-byte header:
//! width, height, hotspot, hitbox) and their step lists as assembler.
//!
//! A `.anim` file is text, one item a line (`#` starts a comment):
//!
//! ```text
//! format 1                (the format's version: optional, 1 if absent)
//! image mite_a 16 8 hot 8 4 box -7 -3 14 7 shifts 4
//! | ## ######## ## |
//! |  ############  |
//! ...                     (one `|` line a pixel row: # ink, . paper,
//!                          space transparent; or `outline` after the
//!                          sizes: the mask is made from the ink)
//! anim mite_flap
//! show mite_a 4           (a frame and how many frames it stays, 1-255)
//! show mite_b 4
//! event 16                (the slot's event field = 16)
//! loop 0                  (go on at step 0; or `stop`, `hide`)
//! ```
//!
//! `image hornet_l mirror hornet_r` makes an image the left-right mirror
//! of another (Sprite::flip_h, the hotspot and hitbox mirrored too): the
//! build-time mirrored copies Sprites draws at full speed.
//!
//! Images carry their geometry (the hotspot from the top-left, the
//! hitbox from the hotspot) because an animation frame does: every
//! animation that shows an image shows it with the same hotspot.
//!
//! [`AnimFile`] is the one model of the file (no UI in it): the studio's
//! animation editor edits it and writes it back with [`AnimFile::to_text`],
//! the build turns it into assembler with [`AnimFile::to_asm`]. Later
//! versions of the format can add items beside the step lists (keyframe
//! tracks, say `track <anim> <kind>` blocks) under a higher `format`
//! number; this reader refuses a file of a newer format rather than drop
//! what it does not know, and `to_text` writes the version it read.

use std::fmt::Write;

use crate::export::{sprite_bytes, Layout};
use crate::sprite::{MaskKind, Sprite};

/// A frame's hotspot (from its top-left) and hitbox (from the hotspot).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Geom {
    pub hot_x: u8,
    pub hot_y: u8,
    pub box_x: i8,
    pub box_y: i8,
    pub box_w: u8,
    pub box_h: u8,
}

impl Geom {
    /// The hotspot at the centre of a `w` x `h` image, the hitbox the
    /// whole image.
    pub fn centred(w: usize, h: usize) -> Geom {
        let (hx, hy) = ((w / 2) as u8, (h / 2) as u8);
        Geom { hot_x: hx, hot_y: hy, box_x: -(hx as i8), box_y: -(hy as i8), box_w: w as u8, box_h: h as u8 }
    }

    /// The same frame mirrored left to right, in an image `w` pixels wide
    /// (padded to whole bytes, as the frame is stored).
    pub fn flipped(&self, w: usize) -> Geom {
        let wp = w.div_ceil(8) * 8;
        Geom { hot_x: (wp - 1 - self.hot_x as usize) as u8, box_x: 1 - self.box_x - self.box_w as i8, ..*self }
    }
}

/// One image of an animation file.
#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    pub name: String,
    pub sprite: Sprite,
    pub geom: Geom,
    /// Pre-shifted copies: 8, 4 or 2.
    pub shifts: usize,
    /// Made as the mirror of this image (written back as `mirror`).
    pub mirror_of: Option<String>,
    /// The mask is made from the ink (`outline`: a one-pixel border round
    /// the ink and the paper it encloses), whatever the rows say.
    pub outline: bool,
}

/// One step of an animation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// Show the image (by name) for this many frames (1-255).
    Show(String, u8),
    /// Set the slot's event field.
    Event(u8),
    /// Go on at step n.
    Goto(u8),
    /// Stop on the image shown.
    Stop,
    /// Hide the sprite and stop.
    Hide,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Anim {
    pub name: String,
    pub steps: Vec<Step>,
}

impl Anim {
    /// Frames until the animation repeats or ends.
    pub fn duration(&self) -> u32 {
        self.steps.iter().map(|s| if let Step::Show(_, n) = s { *n as u32 } else { 0 }).sum()
    }

    /// The image shown `t` frames after the start (None: none yet, or
    /// hidden), following GOTOs; for the editor's preview.
    pub fn image_at(&self, t: u32) -> Option<&str> {
        let mut t = t;
        let (mut i, mut shown, mut guard) = (0usize, None, 0);
        while i < self.steps.len() && guard < 10_000 {
            guard += 1;
            match &self.steps[i] {
                Step::Show(n, f) => {
                    shown = Some(n.as_str());
                    if t < *f as u32 {
                        return shown;
                    }
                    t -= *f as u32;
                    i += 1;
                }
                Step::Event(_) => i += 1,
                Step::Goto(n) => {
                    if self.duration() == 0 {
                        return shown;
                    }
                    i = *n as usize;
                }
                Step::Stop => return shown,
                Step::Hide => return None,
            }
        }
        shown
    }
}

/// The newest `.anim` format this crate reads and writes.
pub const FORMAT: u32 = 1;

/// An animation file: images and animations.
#[derive(Clone, Debug, PartialEq)]
pub struct AnimFile {
    /// The format's version (`format N`; 1 when the file has no line).
    pub format: u32,
    /// The comment lines before the first item (with their `#`), kept
    /// so that a file saved by the editor keeps its heading.
    pub header: Vec<String>,
    pub images: Vec<Image>,
    pub anims: Vec<Anim>,
}

impl Default for AnimFile {
    fn default() -> AnimFile {
        AnimFile { format: FORMAT, header: Vec::new(), images: Vec::new(), anims: Vec::new() }
    }
}

fn num<T: std::str::FromStr>(w: Option<&str>, what: &str, line: usize) -> Result<T, String> {
    let w = w.ok_or_else(|| format!("line {line}: {what} missing"))?;
    w.parse().map_err(|_| format!("line {line}: {what}: '{w}' is not a number in range"))
}

impl AnimFile {
    /// Read a `.anim` file.
    pub fn parse(text: &str) -> Result<AnimFile, String> {
        let mut f = AnimFile::default();
        let mut seen_format = false;
        // The image being read: header, rows, outline.
        let mut open: Option<(String, usize, usize, Geom, usize, bool, Vec<String>, usize)> = None;
        let close = |f: &mut AnimFile, open: &mut Option<(String, usize, usize, Geom, usize, bool, Vec<String>, usize)>| -> Result<(), String> {
            if let Some((name, w, h, geom, shifts, outline, rows, line)) = open.take() {
                if rows.len() != h {
                    return Err(format!("line {line}: image {name}: {} rows, {h} expected", rows.len()));
                }
                let refs: Vec<&str> = rows.iter().map(|r| r.as_str()).collect();
                let mut s = Sprite::from_ascii(&refs);
                if s.width < w {
                    s = s.padded(0, 0, w - s.width, 0);
                }
                if s.width > w {
                    return Err(format!("line {line}: image {name}: rows are wider than {w}"));
                }
                if outline || s.mask.is_none() {
                    s.generate_mask(MaskKind::Outline);
                }
                f.images.push(Image { name, sprite: s, geom, shifts, mirror_of: None, outline });
            }
            Ok(())
        };
        for (n, raw) in text.lines().enumerate() {
            let line = n + 1;
            if let Some(row) = raw.trim_start().strip_prefix('|') {
                let row = row.strip_suffix('|').unwrap_or(row);
                match &mut open {
                    Some(img) => img.6.push(row.to_string()),
                    None => return Err(format!("line {line}: a pixel row outside an image")),
                }
                continue;
            }
            let t = raw.split('#').next().unwrap_or("").trim();
            if t.is_empty() {
                // The heading: comments (and blank lines between them)
                // before the first item.
                let first = f.images.is_empty() && f.anims.is_empty() && !seen_format;
                if first && (raw.trim_start().starts_with('#') || !f.header.is_empty()) {
                    f.header.push(raw.trim_end().to_string());
                }
                continue;
            }
            let mut w = t.split_whitespace();
            let word = w.next().unwrap();
            match word {
                "format" => {
                    let v: u32 = num(w.next(), "format", line)?;
                    if v == 0 || v > FORMAT {
                        return Err(format!("line {line}: format {v}: this studio reads format 1 to {FORMAT}"));
                    }
                    f.format = v;
                    seen_format = true;
                }
                "image" => {
                    close(&mut f, &mut open)?;
                    let name = w.next().ok_or(format!("line {line}: image: a name"))?.to_string();
                    let mut w = w.peekable();
                    if w.peek() == Some(&"mirror") {
                        w.next();
                        let of = w.next().ok_or(format!("line {line}: image {name} mirror: of which image"))?;
                        let src = f.images.iter().find(|i| i.name == of).ok_or(format!("line {line}: image {name}: no image {of} above"))?;
                        let img = Image {
                            name,
                            sprite: src.sprite.flip_h(),
                            geom: src.geom.flipped(src.sprite.width),
                            shifts: src.shifts,
                            mirror_of: Some(of.to_string()),
                            outline: false,
                        };
                        f.images.push(img);
                        continue;
                    }
                    let iw: usize = num(w.next(), "width", line)?;
                    let ih: usize = num(w.next(), "height", line)?;
                    if !(1..=48).contains(&iw) || !(1..=255).contains(&ih) {
                        return Err(format!("line {line}: image {name}: {iw}x{ih} (1-48 x 1-255)"));
                    }
                    let mut geom = Geom::centred(iw, ih);
                    let (mut shifts, mut outline) = (8, false);
                    while let Some(k) = w.next() {
                        match k {
                            "hot" => {
                                geom.hot_x = num(w.next(), "hot x", line)?;
                                geom.hot_y = num(w.next(), "hot y", line)?;
                            }
                            "box" => {
                                geom.box_x = num(w.next(), "box x", line)?;
                                geom.box_y = num(w.next(), "box y", line)?;
                                geom.box_w = num(w.next(), "box width", line)?;
                                geom.box_h = num(w.next(), "box height", line)?;
                            }
                            "shifts" => {
                                shifts = num(w.next(), "shifts", line)?;
                                if ![2, 4, 8].contains(&shifts) {
                                    return Err(format!("line {line}: shifts {shifts} (2, 4 or 8)"));
                                }
                            }
                            "outline" => outline = true,
                            _ => return Err(format!("line {line}: image: unknown word '{k}'")),
                        }
                    }
                    open = Some((name, iw, ih, geom, shifts, outline, Vec::new(), line));
                }
                "anim" => {
                    close(&mut f, &mut open)?;
                    let name = w.next().ok_or(format!("line {line}: anim: a name"))?.to_string();
                    f.anims.push(Anim { name, steps: Vec::new() });
                }
                "show" | "event" | "loop" | "goto" | "stop" | "hide" => {
                    close(&mut f, &mut open)?;
                    let a = f.anims.last_mut().ok_or(format!("line {line}: {word} outside an anim"))?;
                    let step = match word {
                        "show" => {
                            let img = w.next().ok_or(format!("line {line}: show: an image"))?.to_string();
                            let frames: u8 = num(w.next(), "frames", line)?;
                            if frames == 0 {
                                return Err(format!("line {line}: show {img} 0: at least 1 frame"));
                            }
                            Step::Show(img, frames)
                        }
                        "event" => Step::Event(num(w.next(), "event", line)?),
                        "loop" | "goto" => Step::Goto(num(w.next(), "step", line)?),
                        "stop" => Step::Stop,
                        _ => Step::Hide,
                    };
                    a.steps.push(step);
                }
                _ => return Err(format!("line {line}: unknown word '{word}'")),
            }
        }
        close(&mut f, &mut open)?;
        while f.header.last().is_some_and(|l| l.trim().is_empty()) {
            f.header.pop();
        }
        f.check()?;
        Ok(f)
    }

    /// Every shown image exists, every GOTO lands on a step, every loop
    /// shows a frame.
    pub fn check(&self) -> Result<(), String> {
        for a in &self.anims {
            if a.steps.is_empty() {
                return Err(format!("anim {}: no steps", a.name));
            }
            for s in &a.steps {
                match s {
                    Step::Show(n, _) if !self.images.iter().any(|i| &i.name == n) => {
                        return Err(format!("anim {}: no image {n}", a.name));
                    }
                    Step::Goto(n) if *n as usize >= a.steps.len() => {
                        return Err(format!("anim {}: loop {n}: there are {} steps", a.name, a.steps.len()));
                    }
                    Step::Goto(_) if a.duration() == 0 => {
                        return Err(format!("anim {}: loops without showing a frame", a.name));
                    }
                    _ => {}
                }
            }
        }
        Ok(())
    }

    /// Remake every mirrored image from its source, as `parse` makes
    /// them (after the editor changed a source image).
    pub fn refresh_mirrors(&mut self) {
        for i in 0..self.images.len() {
            let Some(of) = self.images[i].mirror_of.clone() else { continue };
            if let Some(src) = self.images.iter().find(|s| s.name == of && s.mirror_of.is_none()).cloned() {
                let m = &mut self.images[i];
                m.sprite = src.sprite.flip_h();
                m.geom = src.geom.flipped(src.sprite.width);
                m.shifts = src.shifts;
            }
        }
    }

    /// The bytes every image's frame takes (the memory meter).
    pub fn frame_bytes(&self) -> usize {
        self.images.iter().map(|i| frame_bytes(&i.sprite, i.shifts)).sum()
    }

    /// The file as text (what `parse` reads back): the heading, the
    /// format, the images, the animations. Text written by `to_text` and
    /// read back is written the same, so saving an unchanged file
    /// changes nothing.
    pub fn to_text(&self) -> String {
        let mut out = String::new();
        for l in &self.header {
            let _ = writeln!(out, "{l}");
        }
        if !self.header.is_empty() {
            out.push('\n');
        }
        let _ = writeln!(out, "format {}", self.format);
        for i in &self.images {
            if let Some(of) = &i.mirror_of {
                let _ = writeln!(out, "image {} mirror {of}", i.name);
                continue;
            }
            let g = i.geom;
            let _ = writeln!(
                out,
                "image {} {} {} hot {} {} box {} {} {} {} shifts {}{}",
                i.name,
                i.sprite.width,
                i.sprite.height,
                g.hot_x,
                g.hot_y,
                g.box_x,
                g.box_y,
                g.box_w,
                g.box_h,
                i.shifts,
                if i.outline { " outline" } else { "" }
            );
            for r in i.sprite.to_ascii() {
                let _ = writeln!(out, "|{r}|");
            }
        }
        for a in &self.anims {
            let _ = writeln!(out, "anim {}", a.name);
            for s in &a.steps {
                let _ = match s {
                    Step::Show(n, f) => writeln!(out, "show {n} {f}"),
                    Step::Event(e) => writeln!(out, "event {e}"),
                    Step::Goto(n) => writeln!(out, "loop {n}"),
                    Step::Stop => writeln!(out, "stop"),
                    Step::Hide => writeln!(out, "hide"),
                };
            }
        }
        out
    }

    /// Every image as an animation frame (labels `prefix` + name) and every
    /// animation as its step list (labels `prefix` + name), for a game's
    /// generated sources; the bytes they take.
    pub fn to_asm(&self, prefix: &str) -> (String, usize) {
        let mut out = String::new();
        let mut bytes = 0;
        for i in &self.images {
            out += &frame_asm(&format!("{prefix}{}", i.name), &i.sprite, i.geom, i.shifts);
            bytes += frame_bytes(&i.sprite, i.shifts);
        }
        for a in &self.anims {
            out += &steps_asm(&format!("{prefix}{}", a.name), a, &|n| format!("{prefix}{n}"));
            bytes += 3 * a.steps.len();
        }
        (out, bytes)
    }
}

/// An animation's steps as assembler: `dw frame : db frames`, the
/// commands as `dw ANIM_* : db arg` (sprite_frames.asm's constants).
pub fn steps_asm(label: &str, a: &Anim, frame_label: &dyn Fn(&str) -> String) -> String {
    let mut out = format!("{label}:\n");
    for s in &a.steps {
        let _ = match s {
            Step::Show(n, f) => writeln!(out, "        dw {}\n        db {f}", frame_label(n)),
            Step::Event(e) => writeln!(out, "        dw ANIM_EVENT\n        db {e}"),
            Step::Goto(n) => writeln!(out, "        dw ANIM_GOTO\n        db {n}"),
            Step::Stop => writeln!(out, "        dw ANIM_END\n        db 0"),
            Step::Hide => writeln!(out, "        dw ANIM_HIDE\n        db 0"),
        };
    }
    out
}

/// The bytes an animation frame takes (table, header and copies).
pub fn frame_bytes(s: &Sprite, shifts: usize) -> usize {
    let wb = s.width.div_ceil(8);
    let n = shifts.clamp(1, 8);
    16 + 8 + s.height * 2 * (wb + (n - 1) * (wb + 1))
}

/// One animation frame: the table of 8 copy pointers, the 8-byte header
/// (W | FH_NARROW, H, hotspot, hitbox) and `shifts` (8, 4 or 2)
/// pre-shifted copies, line by line (mask, data) pairs, copy 0 one byte
/// narrower. The image is padded on the right to whole bytes. Up to 48
/// pixels wide and 255 lines (the blit's limits; the Kit's frames are
/// 8x8 to 32x32).
pub fn frame_asm(label: &str, s: &Sprite, geom: Geom, shifts: usize) -> String {
    assert!((1..=48).contains(&s.width) && (1..=255).contains(&s.height), "{label}: {}x{} is outside the blit's 48 x 255", s.width, s.height);
    let s = s.padded(0, 0, s.width.div_ceil(8) * 8 - s.width, 0);
    let wb = s.stride();
    let n = shifts.clamp(1, 8);
    let mut out = String::new();
    let names: Vec<String> = (0..8).map(|x| format!("{label}_{}", (x * n / 8) * 8 / n)).collect();
    let _ = writeln!(out, "{label}:\n        dw {}", names.join(","));
    let _ = writeln!(
        out,
        "        db {}+128,{},{},{},{},{},{},{}  ; W | FH_NARROW, H, hotspot, hitbox",
        wb + 1,
        s.height,
        geom.hot_x,
        geom.hot_y,
        geom.box_x as u8,
        geom.box_y as u8,
        geom.box_w,
        geom.box_h
    );
    for i in 0..n {
        let shift = i * 8 / n;
        let mut bytes = sprite_bytes(&s.preshift(shift), &Layout::MASKED);
        if shift == 0 {
            // The unshifted copy's last byte is empty: dropped.
            let line = 2 * (wb + 1);
            bytes = bytes.chunks(line).flat_map(|l| l[..line - 2].to_vec()).collect();
        }
        let _ = writeln!(out, "{label}_{shift}:");
        let per = if shift == 0 { 2 * wb } else { 2 * (wb + 1) };
        for row in bytes.chunks(per) {
            let b: Vec<String> = row.iter().map(|v| format!("${v:02X}")).collect();
            let _ = writeln!(out, "        db {}", b.join(","));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "\
# a test
image a 8 4 hot 3 2 box -2 -1 6 3 shifts 4
|  ##    |
| #### . |
|######  |
|  ##    |
image b 8 4 outline
|   ##   |
|  ####  |
| ###### |
|   ##   |
image c mirror a
anim spin
show a 3
show b 2
event 7
loop 0
anim once
show b 1
hide
";

    #[test]
    fn reads_back_what_it_writes() {
        let f = AnimFile::parse(FILE).unwrap();
        assert_eq!(f.images.len(), 3);
        assert_eq!(f.images[2].geom, f.images[0].geom.flipped(8));
        assert_eq!(f.images[2].sprite, f.images[0].sprite.flip_h());
        assert_eq!(f.images[0].geom, Geom { hot_x: 3, hot_y: 2, box_x: -2, box_y: -1, box_w: 6, box_h: 3 });
        assert_eq!(f.images[0].shifts, 4);
        assert_eq!(f.anims[0].steps, vec![Step::Show("a".into(), 3), Step::Show("b".into(), 2), Step::Event(7), Step::Goto(0)]);
        let again = AnimFile::parse(&f.to_text()).unwrap();
        assert_eq!(again.anims, f.anims);
        assert_eq!(again.images.iter().map(|i| (&i.name, i.geom, i.shifts)).collect::<Vec<_>>(), f.images.iter().map(|i| (&i.name, i.geom, i.shifts)).collect::<Vec<_>>());
        assert_eq!(f.anims[0].duration(), 5);
        assert_eq!(f.anims[0].image_at(0), Some("a"));
        assert_eq!(f.anims[0].image_at(3), Some("b"));
        assert_eq!(f.anims[0].image_at(5), Some("a"));
        assert_eq!(f.anims[1].image_at(1), None);
    }

    /// What the editor saves reads back as the same model, and saving it
    /// again writes the same text (the heading and `outline` kept).
    #[test]
    fn saves_are_stable() {
        let f = AnimFile::parse(FILE).unwrap();
        assert_eq!(f.header, vec!["# a test".to_string()]);
        assert!(f.images[1].outline && !f.images[0].outline);
        let text = f.to_text();
        let back = AnimFile::parse(&text).unwrap();
        assert_eq!(back, f);
        assert_eq!(back.to_text(), text);
        // A changed source image: its mirror follows.
        let mut g = back.clone();
        g.images[0].sprite.set_pixel(0, 0, true);
        g.images[0].sprite.set_opaque(0, 0, true);
        g.images[0].geom.hot_x = 2;
        g.refresh_mirrors();
        assert_eq!(g.images[2].sprite, g.images[0].sprite.flip_h());
        assert_eq!(g.images[2].geom, g.images[0].geom.flipped(8));
        assert_eq!(AnimFile::parse(&g.to_text()).unwrap(), g);
        assert_eq!(f.frame_bytes(), f.images.iter().map(|i| frame_bytes(&i.sprite, i.shifts)).sum::<usize>());
    }

    #[test]
    fn rejects_what_the_kit_cannot_play() {
        for bad in ["anim x\nloop 0\n", "anim x\nshow nope 2\n", "image a 8 1\n|#|\nanim x\nshow a 1\nloop 5\n", "image a 8 2\n|#|\n", "show a 1\n", "format 2\n", "format 0\n"] {
            assert!(AnimFile::parse(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn mirrored_geometry() {
        let g = Geom { hot_x: 3, hot_y: 2, box_x: -2, box_y: -1, box_w: 6, box_h: 3 };
        // A 12-pixel image is stored 16 wide: pixel p -> 15 - p.
        let m = g.flipped(12);
        assert_eq!(m.hot_x, 12);
        // The box covered x 1..6, mirrored 9..14: from the hotspot 12, -3.
        assert_eq!((m.box_x, m.box_w), (-3, 6));
    }
}
