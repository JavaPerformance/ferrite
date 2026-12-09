//! Aseprite's JSON array and JSON hash atlas exports. A hash's source order
//! matters: tag indices refer to the order written by Aseprite.
use serde::{
    Deserialize, Deserializer,
    de::{MapAccess, SeqAccess, Visitor},
};
use std::fmt;
use zx_assets::model::{AnimItem, Document, ImageItem, Item, MAX_H, MAX_W};
use zx_gfx::{Image, MaskKind, PixelClass, PixelRules, Sprite, anim::Step};

use super::{Imported, Names};

#[derive(Deserialize)]
pub(super) struct Atlas {
    #[serde(deserialize_with = "ordered_frames")]
    frames: Vec<Frame>,
    meta: Metadata,
}

#[derive(Deserialize)]
struct Metadata {
    image: String,
    #[serde(default, rename = "frameTags")]
    tags: Vec<Tag>,
    #[serde(default)]
    slices: Vec<Slice>,
}

#[derive(Deserialize)]
struct Tag {
    name: String,
    from: usize,
    to: usize,
    direction: String,
    #[serde(default)]
    repeat: Option<serde_json::Value>,
}
#[derive(Deserialize)]
struct Slice {
    name: String,
    keys: Vec<SliceKey>,
}
#[derive(Deserialize)]
struct SliceKey {
    frame: usize,
    bounds: Rect,
    pivot: Option<Point>,
}
#[derive(Deserialize)]
struct Point {
    x: i32,
    y: i32,
}
#[derive(Deserialize)]
struct Rect {
    x: usize,
    y: usize,
    w: usize,
    h: usize,
}
#[derive(Deserialize)]
struct Size {
    w: usize,
    h: usize,
}
#[derive(Deserialize)]
struct Frame {
    frame: Rect,
    #[serde(default)]
    rotated: bool,
    #[serde(rename = "spriteSourceSize")]
    crop: Rect,
    #[serde(rename = "sourceSize")]
    source: Size,
    duration: u32,
}

fn ordered_frames<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Frame>, D::Error> {
    struct Frames;
    impl<'de> Visitor<'de> for Frames {
        type Value = Vec<Frame>;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("an array or object of atlas frames")
        }
        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            let mut out = vec![];
            while let Some(frame) = seq.next_element()? {
                out.push(frame);
            }
            Ok(out)
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut out = vec![];
            while let Some((_, frame)) = map.next_entry::<String, Frame>()? {
                out.push(frame);
            }
            Ok(out)
        }
    }
    d.deserialize_any(Frames)
}

impl Rect {
    fn fits(&self, w: usize, h: usize) -> bool {
        self.x <= w && self.w <= w - self.x && self.y <= h && self.h <= h - self.y
    }
}

impl Atlas {
    pub fn image(&self) -> &str {
        &self.meta.image
    }
    pub fn pivots(&self) -> Vec<&str> {
        self.meta.slices.iter().filter(|s| s.keys.iter().any(|k| k.pivot.is_some())).map(|s| s.name.as_str()).collect()
    }

    pub fn convert(
        &self,
        doc: &Document,
        base: &str,
        png: &Image,
        pivot: Option<&str>,
        outline: bool,
    ) -> Result<Imported, String> {
        if self.frames.is_empty() || self.frames.len() > 4096 {
            return Err("An atlas must have 1–4096 frames".into());
        }
        let pivot_slice = pivot
            .map(|n| self.meta.slices.iter().find(|s| s.name == n).ok_or_else(|| format!("No pivot slice named {n}")))
            .transpose()?;
        let mut names = Names::new(doc);
        let mut items = vec![];
        let mut frames = vec![];
        let mut rounded = 0;
        for (i, f) in self.frames.iter().enumerate() {
            let (w, h) = (f.source.w, f.source.h);
            let r = &f.frame;
            if f.rotated {
                return Err(format!("Frame {i} is rotated. Export the atlas with rotation disabled."));
            }
            if !(1..=MAX_W).contains(&w) || !(1..=MAX_H).contains(&h) {
                return Err(format!("Frame {i} needs a {w}×{h} canvas. Kit sprites allow up to {MAX_W}×{MAX_H}."));
            }
            if !r.fits(png.width, png.height) || !f.crop.fits(w, h) || (r.w, r.h) != (f.crop.w, f.crop.h) {
                return Err(format!("Frame {i} lies outside its sheet or untrimmed canvas"));
            }
            let hold = (u64::from(f.duration) + 10) / 20;
            if hold > 255 || f.duration == 0 {
                return Err(format!("Frame {i} duration {} ms is outside the Kit's 1–255 tick hold", f.duration));
            }
            let hold = hold.max(1) as u8;
            rounded += usize::from(u32::from(hold) * 20 != f.duration);
            let mut source = Image::new(w, h);
            for y in 0..r.h {
                for x in 0..r.w {
                    source.set(f.crop.x + x, f.crop.y + y, png.get(r.x + x, r.y + y));
                }
            }
            // Use one stable ink/paper mapping across frames so changing a
            // character's silhouette cannot invert its colours mid-animation.
            let rules = PixelRules::default().paper([0, 0, 0]).other(PixelClass::Ink);
            let mut sp = Sprite::from_image(&source, 0, 0, w, h, &rules);
            if outline {
                sp.generate_mask(MaskKind::Outline);
            }
            let name = names.take(&format!("{base}_{i}"));
            let mut img = ImageItem::from_sprite(&name, sp, outline);
            if let Some(key) = pivot_slice.and_then(|s| s.keys.iter().filter(|k| k.frame <= i).max_by_key(|k| k.frame))
                && let Some(p) = &key.pivot
            {
                let x = i64::try_from(key.bounds.x).ok().and_then(|x| x.checked_add(p.x.into()));
                let y = i64::try_from(key.bounds.y).ok().and_then(|y| y.checked_add(p.y.into()));
                let (Some(x), Some(y)) = (x, y) else { return Err(format!("Frame {i} pivot is outside its canvas")) };
                if !(0..w as i64).contains(&x) || !(0..h as i64).contains(&y) {
                    return Err(format!("Frame {i} pivot ({x}, {y}) lies outside the Kit frame. Choose Centre."));
                }
                img.geom.hot_x = x as u8;
                img.geom.hot_y = y as u8;
                img.geom.box_x = -(x as i8);
                img.geom.box_y =
                    i8::try_from(-y).map_err(|_| format!("Frame {i} pivot exceeds the signed Kit hitbox offset"))?;
            }
            frames.push((name, hold));
            items.push(Item::Image(img));
        }
        let default =
            Tag { name: base.to_owned(), from: 0, to: frames.len() - 1, direction: "forward".into(), repeat: None };
        let tags = if self.meta.tags.is_empty() { std::slice::from_ref(&default) } else { &self.meta.tags };
        let mut sequences = vec![];
        for t in tags {
            if t.from > t.to || t.to >= frames.len() {
                return Err(format!("Animation {} refers to missing frames", t.name));
            }
            let mut order: Vec<_> = (t.from..=t.to).collect();
            match t.direction.as_str() {
                "forward" => {}
                "reverse" => order.reverse(),
                "pingpong" => order.extend((t.from + 1..t.to).rev()),
                "pingpong_reverse" => {
                    order.reverse();
                    order.extend(t.from + 1..t.to);
                }
                d => return Err(format!("Animation {} uses unsupported direction {d}", t.name)),
            }
            let repeat = match &t.repeat {
                None => 0,
                Some(v) => v
                    .as_u64()
                    .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
                    .ok_or(format!("Invalid repeat count in {}", t.name))?,
            };
            if order.len() as u64 * u64::min(repeat.max(1), 65536) > 4096 {
                return Err(format!("Animation {} exceeds 4096 steps", t.name));
            }
            let name = names.take(&t.name);
            let mut steps = vec![];
            for _ in 0..repeat.max(1) {
                for &i in &order {
                    steps.push(Step::Show(frames[i].0.clone(), frames[i].1));
                }
            }
            steps.push(if repeat == 0 { Step::Goto(0) } else { Step::Stop });
            items.push(Item::Anim(AnimItem::new(&name, steps)));
            sequences.push(name);
        }
        Ok(Imported {
            selection: sequences[0].clone(),
            summary: format!(
                "{} frames · {} · {rounded} frame durations rounded to 20 ms ticks",
                frames.len(),
                sequences.join(", ")
            ),
            items,
        })
    }
}
