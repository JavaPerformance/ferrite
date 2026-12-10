//! The pixel editor's operations (stage U5.1): what its tools do to the
//! asset model, as typed operations ([`Op`]) with exact inverses, for the
//! canvas and for the AI tools alike.
//!
//! * Planes: every item with pixels is edited one plane at a time: an
//!   image's layer, a tile of a tile set, a font's glyph, a screen.
//!   [`plane_image`] gives the plane as an [`ImageItem`] (with its colour
//!   cells) for the canvas; paints go back as `Op::Paint` on that plane.
//! * Shapes and fills: [`line`], [`shape`] (rectangle or ellipse outline),
//!   [`flood`] (optionally kept inside one attribute cell).
//! * Transforms of a region: flips, rotation, shifts with or without
//!   wrap ([`transform`]); attributes per cell ([`AttrPaint`], [`attr_op`]).
//! * Sprites: masks generated or hand-edited ([`mask_op`]), pre-shifted
//!   copies for the Kit's sprite engines and their bytes ([`preshifts`]).
//! * Tile sets: duplicates including flipped copies ([`tile_duplicates`],
//!   [`dedupe_op`]).
//! * Fonts: the exported bytes, proportional widths, sample text.
//! * Screens: SCREEN$ (.scr) in and out, byte for byte; conversion of a
//!   picture with clash-aware dithering ([`convert`]).

use crate::model::*;
use crate::ops::{Op, Px};
use zx_gfx::{MaskKind, Sprite};

// ------------------------------------------------------------ planes

/// How many planes the pixel editor can paint on in this item.
pub fn planes(it: &Item) -> usize {
    match it {
        Item::Image(i) => i.layers.len(),
        Item::Tiles(t) => t.tiles.len(),
        Item::Font(f) => f.font.glyphs.len(),
        Item::Screen(_) => 1,
        _ => 0,
    }
}

/// "layer base", "tile 3", "glyph 'A'", "screen".
pub fn plane_name(it: &Item, i: usize) -> String {
    match it {
        Item::Image(img) => img.layers.get(i).map_or_else(|| format!("layer {i}"), |l| format!("layer {}", l.name)),
        Item::Tiles(_) => format!("tile {i}"),
        Item::Font(f) => {
            let code = f.font.first as usize + i;
            if (32..127).contains(&code) { format!("glyph '{}'", code as u8 as char) } else { format!("glyph {code}") }
        }
        Item::Screen(_) => "screen".into(),
        _ => String::new(),
    }
}

/// A sprite's per-cell attributes (8x8) as an attribute plane.
fn cells_of(s: &Sprite) -> Option<AttrPlane> {
    s.attrs.as_ref().map(|a| AttrPlane { cell_h: 8, cols: s.cell_columns(), rows: s.cell_rows(), bytes: a.clone() })
}

/// One plane of an item as the image the canvas edits: an image itself
/// (all its layers; the plane is the layer), else a one-layer image of
/// the tile, glyph or screen with its colour cells. The name is the
/// item's, so paints address the item.
pub fn plane_image(it: &Item, plane: usize) -> Option<ImageItem> {
    let one = |name: &str, mut s: Sprite, attrs: Option<AttrPlane>| {
        s.attrs = None;
        let mut img = ImageItem::from_sprite(name, s, false);
        img.attrs = attrs;
        img
    };
    match it {
        Item::Image(i) => Some(i.clone()),
        Item::Tiles(t) => t.tiles.get(plane).map(|tile| one(&t.name, tile.sprite.clone(), cells_of(&tile.sprite))),
        Item::Font(f) => f.font.glyphs.get(plane).map(|g| {
            let mut s = Sprite::new(8, 8);
            s.data.copy_from_slice(g);
            one(&f.name, s, None)
        }),
        Item::Screen(sc) => {
            let b = &sc.bitmap;
            let s = Sprite { width: b.width, height: b.height, data: b.bits.clone(), mask: None, attrs: None };
            let attrs = (sc.mode != ScreenMode::HiRes).then(|| AttrPlane { cell_h: b.cell_height, cols: b.stride(), rows: b.cell_rows(), bytes: b.attrs.clone() });
            Some(one(&sc.name, s, attrs))
        }
        _ => None,
    }
}

/// The paint that makes a plane's pixels those of `new` (same size).
pub fn plane_change(doc: &Document, item: &str, plane: usize, new: &Sprite) -> Result<Op, String> {
    let it = doc.get(item).ok_or_else(|| format!("no item {item}"))?;
    let img = plane_image(it, plane).ok_or_else(|| format!("{item} has no plane {plane}"))?;
    let layer = if matches!(it, Item::Image(_)) { plane } else { 0 };
    let cur = &img.layers.get(layer).ok_or_else(|| format!("{item} has no layer {plane}"))?.sprite;
    let mut px = crate::ops::diff_pixels(cur, new);
    if img.outline {
        // Outline images: the ink only (their mask follows it).
        px.retain(|p| cur.pixel(p.x as usize, p.y as usize) != p.ink);
        px.iter_mut().for_each(|p| p.opaque = true);
    }
    Ok(Op::Paint { item: item.to_string(), plane, pixels: px })
}

// ------------------------------------------------------------ shapes

/// Bresenham's line.
pub fn line(a: (i32, i32), b: (i32, i32)) -> Vec<(i32, i32)> {
    let (mut x, mut y) = a;
    let (dx, dy) = ((b.0 - a.0).abs(), -(b.1 - a.1).abs());
    let (sx, sy) = (if a.0 < b.0 { 1 } else { -1 }, if a.1 < b.1 { 1 } else { -1 });
    let mut err = dx + dy;
    let mut v = Vec::new();
    loop {
        v.push((x, y));
        if (x, y) == b {
            return v;
        }
        let e2 = 2 * err;
        if e2 >= dy {
            err += dy;
            x += sx;
        }
        if e2 <= dx {
            err += dx;
            y += sy;
        }
    }
}

/// A rectangle's outline (or the ellipse inside it).
pub fn shape(a: (i32, i32), b: (i32, i32), ellipse: bool) -> Vec<(i32, i32)> {
    let (x0, x1, y0, y1) = (a.0.min(b.0), a.0.max(b.0), a.1.min(b.1), a.1.max(b.1));
    let mut v = Vec::new();
    if !ellipse {
        for x in x0..=x1 {
            v.push((x, y0));
            v.push((x, y1));
        }
        for y in y0..=y1 {
            v.push((x0, y));
            v.push((x1, y));
        }
    } else {
        // Sampled both ways so steep and flat parts have no gaps.
        let (cx, cy) = ((x0 + x1) as f32 / 2.0, (y0 + y1) as f32 / 2.0);
        let (rx, ry) = ((x1 - x0) as f32 / 2.0, (y1 - y0) as f32 / 2.0);
        for x in x0..=x1 {
            let t = if rx > 0.0 { (x as f32 - cx) / rx } else { 0.0 };
            let d = ry * (1.0 - t * t).max(0.0).sqrt();
            v.push((x, (cy - d).round() as i32));
            v.push((x, (cy + d).round() as i32));
        }
        for y in y0..=y1 {
            let t = if ry > 0.0 { (y as f32 - cy) / ry } else { 0.0 };
            let d = rx * (1.0 - t * t).max(0.0).sqrt();
            v.push(((cx - d).round() as i32, y));
            v.push(((cx + d).round() as i32, y));
        }
    }
    v.sort_unstable();
    v.dedup();
    v
}

/// The touching pixels (4 ways) of the same kind (ink and opacity) as
/// (x, y); with `cell_h`, only inside the colour cell (8 x `cell_h`) of
/// (x, y), so a fill never spreads into a cell of other colours.
pub fn flood(s: &Sprite, x: usize, y: usize, cell_h: Option<usize>) -> Vec<(usize, usize)> {
    let (w, h) = (s.width, s.height);
    if x >= w || y >= h {
        return Vec::new();
    }
    let (bx0, by0, bx1, by1) = match cell_h {
        Some(ch) => {
            let ch = ch.max(1);
            (x / 8 * 8, y / ch * ch, (x / 8 * 8 + 8).min(w), (y / ch * ch + ch).min(h))
        }
        None => (0, 0, w, h),
    };
    let kind = |x: usize, y: usize| (s.pixel(x, y), s.opaque(x, y));
    let want = kind(x, y);
    let mut seen = vec![false; w * h];
    let mut stack = vec![(x, y)];
    let mut out = Vec::new();
    while let Some((x, y)) = stack.pop() {
        if x < bx0 || y < by0 || x >= bx1 || y >= by1 || seen[y * w + x] || kind(x, y) != want {
            continue;
        }
        seen[y * w + x] = true;
        out.push((x, y));
        if x > 0 {
            stack.push((x - 1, y));
        }
        if y > 0 {
            stack.push((x, y - 1));
        }
        stack.push((x + 1, y));
        stack.push((x, y + 1));
    }
    out.sort_unstable_by_key(|&(x, y)| (y, x));
    out
}

/// Pixels at `at` (inside the plane) set to (ink, opaque).
pub fn paint_px(at: &[(i32, i32)], w: usize, h: usize, ink: bool, opaque: bool) -> Vec<Px> {
    at.iter()
        .filter(|&&(x, y)| x >= 0 && y >= 0 && (x as usize) < w && (y as usize) < h)
        .map(|&(x, y)| Px { x: x as u16, y: y as u16, ink, opaque })
        .collect()
}

// ------------------------------------------------------------ transforms

/// A transform of a region of a plane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transform {
    FlipH,
    FlipV,
    /// 90° clockwise (a square region).
    Rotate,
    /// Move by (dx, dy); what leaves the region is lost, what it leaves
    /// behind is cleared.
    Shift(i32, i32),
    /// Scroll by (dx, dy) inside the region: what leaves one side comes
    /// back on the other.
    Wrap(i32, i32),
}

/// A rectangle of pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Region {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
}

impl Region {
    pub fn all(s: &Sprite) -> Region {
        Region { x: 0, y: 0, w: s.width, h: s.height }
    }
}

/// The sprite after a transform of region `r` (None: a rotation of a
/// region that is not square). `clear` is what an emptied pixel becomes
/// (ink, opaque).
pub fn transformed(src: &Sprite, r: Region, t: Transform, clear: (bool, bool)) -> Option<Sprite> {
    let r = Region { x: r.x.min(src.width), y: r.y.min(src.height), w: r.w.min(src.width.saturating_sub(r.x)), h: r.h.min(src.height.saturating_sub(r.y)) };
    let mut out = src.clone();
    let put = |s: &mut Sprite, x: usize, y: usize, (ink, opaque): (bool, bool)| {
        s.set_pixel(x, y, ink && opaque);
        if s.mask.is_some() || !opaque {
            s.set_opaque(x, y, opaque);
        }
    };
    let get = |x: usize, y: usize| (src.pixel(x, y), src.opaque(x, y));
    if r.w == 0 || r.h == 0 {
        return Some(out);
    }
    match t {
        Transform::FlipH | Transform::FlipV | Transform::Rotate => {
            if t == Transform::Rotate && r.w != r.h {
                return None;
            }
            for y in 0..r.h {
                for x in 0..r.w {
                    let (sx, sy) = match t {
                        Transform::FlipH => (r.w - 1 - x, y),
                        Transform::FlipV => (x, r.h - 1 - y),
                        // Clockwise: the new (x, y) comes from (y, n-1-x).
                        _ => (y, r.w - 1 - x),
                    };
                    put(&mut out, r.x + x, r.y + y, get(r.x + sx, r.y + sy));
                }
            }
        }
        Transform::Shift(dx, dy) => {
            for y in r.y..r.y + r.h {
                for x in r.x..r.x + r.w {
                    put(&mut out, x, y, clear);
                }
            }
            for y in r.y..r.y + r.h {
                for x in r.x..r.x + r.w {
                    let (nx, ny) = (x as i32 + dx, y as i32 + dy);
                    if nx >= 0 && ny >= 0 && (nx as usize) < src.width && (ny as usize) < src.height {
                        put(&mut out, nx as usize, ny as usize, get(x, y));
                    }
                }
            }
        }
        Transform::Wrap(dx, dy) => {
            for y in 0..r.h {
                for x in 0..r.w {
                    let nx = (x as i32 + dx).rem_euclid(r.w as i32) as usize;
                    let ny = (y as i32 + dy).rem_euclid(r.h as i32) as usize;
                    put(&mut out, r.x + nx, r.y + ny, get(r.x + x, r.y + y));
                }
            }
        }
    }
    Some(out)
}

/// A transform of a region of an item's plane as one operation.
pub fn transform(doc: &Document, item: &str, plane: usize, r: Option<Region>, t: Transform) -> Result<Op, String> {
    let it = doc.get(item).ok_or_else(|| format!("no item {item}"))?;
    let img = plane_image(it, plane).ok_or_else(|| format!("{item} has no plane {plane}"))?;
    let layer = if matches!(it, Item::Image(_)) { plane } else { 0 };
    let src = &img.layers.get(layer).ok_or_else(|| format!("{item} has no layer {plane}"))?.sprite;
    let clear = if src.mask.is_some() && !img.outline { (false, false) } else { (false, true) };
    let new = transformed(src, r.unwrap_or(Region::all(src)), t, clear).ok_or("a rotation needs a square region")?;
    plane_change(doc, item, plane, &new)
}

// ------------------------------------------------------------ attributes

/// What a colour stroke sets in each cell: None keeps the cell's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct AttrPaint {
    pub ink: Option<u8>,
    pub paper: Option<u8>,
    pub bright: Option<bool>,
    pub flash: Option<bool>,
}

impl Default for AttrPaint {
    fn default() -> AttrPaint {
        AttrPaint { ink: Some(2), paper: None, bright: None, flash: None }
    }
}

impl AttrPaint {
    /// The attribute byte after the paint.
    pub fn apply(&self, a: u8) -> u8 {
        let mut v = a;
        if let Some(i) = self.ink {
            v = (v & !0x07) | (i & 7);
        }
        if let Some(p) = self.paper {
            v = (v & !0x38) | ((p & 7) << 3);
        }
        if let Some(b) = self.bright {
            v = if b { v | 0x40 } else { v & !0x40 };
        }
        if let Some(f) = self.flash {
            v = if f { v | 0x80 } else { v & !0x80 };
        }
        v
    }

    /// "ink 2, paper 7, bright".
    pub fn describe(&self) -> String {
        let names = zx_gfx::palette::COLOUR_NAMES;
        let mut v = Vec::new();
        if let Some(i) = self.ink {
            v.push(format!("ink {}", names[(i & 7) as usize]));
        }
        if let Some(p) = self.paper {
            v.push(format!("paper {}", names[(p & 7) as usize]));
        }
        if let Some(b) = self.bright {
            v.push(if b { "bright".into() } else { "not bright".into() });
        }
        if let Some(f) = self.flash {
            v.push(if f { "flash".into() } else { "no flash".into() });
        }
        if v.is_empty() { "nothing".into() } else { v.join(", ") }
    }
}

/// The colour cells (col, row) of a plane painted: `Op::Attrs`, or for an
/// image without colours yet, its colour cells added first (8 x the
/// target's cell height, every cell `fill`) as one batch.
pub fn attr_op(doc: &Document, item: &str, plane: usize, cells: &[(usize, usize)], paint: AttrPaint, cell_h: usize, fill: u8) -> Result<Op, String> {
    let it = doc.get(item).ok_or_else(|| format!("no item {item}"))?;
    let mut pre = None;
    let plane_attrs: AttrPlane = match it {
        Item::Image(img) => match &img.attrs {
            Some(a) => a.clone(),
            None => {
                let a = AttrPlane::new(img.width(), img.height(), cell_h, fill);
                let mut with = img.clone();
                with.attrs = Some(a.clone());
                pre = Some(Op::Put { item: Item::Image(with), at: None });
                a
            }
        },
        Item::Font(_) => return Err(format!("{item}: a font has no colours (the program prints it in its own)")),
        Item::Screen(s) if s.mode == ScreenMode::HiRes => return Err(format!("{item}: a hi-res screen has two colours for the whole screen")),
        _ => plane_image(it, plane).and_then(|i| i.attrs).unwrap_or_else(|| {
            let i = plane_image(it, plane);
            let (w, h) = i.map_or((8, 8), |i| (i.width(), i.height()));
            AttrPlane::new(w, h, 8, 0x38)
        }),
    };
    let mut out = Vec::new();
    for &(c, r) in cells {
        if let Some(old) = plane_attrs.get(c, r) {
            let new = paint.apply(old);
            if new != old && !out.iter().any(|&(x, y, _)| (x, y) == (c as u16, r as u16)) {
                out.push((c as u16, r as u16, new));
            }
        }
    }
    let a = Op::Attrs { item: item.to_string(), plane: if matches!(it, Item::Tiles(_)) { plane } else { 0 }, cells: out };
    Ok(match pre {
        Some(p) => Op::Batch(vec![p, a]),
        None => a,
    })
}

// ------------------------------------------------------------ sprites

/// How a sprite's mask is made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mask {
    /// No mask: drawn as it is (XOR or OR routines).
    None,
    /// Opaque where the ink is.
    Ink,
    /// The ink and the paper it encloses.
    Filled,
    /// Filled grown by a pixel: a paper outline round the sprite.
    Outline,
    /// The outline mask kept in step with the ink as you draw (K3's
    /// `outline` images).
    AutoOutline,
}

impl Mask {
    pub const ALL: [Mask; 5] = [Mask::None, Mask::Ink, Mask::Filled, Mask::Outline, Mask::AutoOutline];

    pub fn label(self) -> &'static str {
        match self {
            Mask::None => "No mask",
            Mask::Ink => "Ink only",
            Mask::Filled => "Filled",
            Mask::Outline => "Outline",
            Mask::AutoOutline => "Outline, kept as you draw",
        }
    }
}

/// An image with its base layer's mask made as `m` (one operation; after
/// it the mask can be edited by hand: paint transparent or paper).
pub fn mask_op(img: &ImageItem, m: Mask) -> Op {
    let mut n = img.clone();
    let s = &mut n.layers[0].sprite;
    n.outline = m == Mask::AutoOutline;
    match m {
        Mask::None => {
            // Transparent pixels keep no ink (they become paper).
            s.mask = None;
        }
        Mask::Ink => s.generate_mask(MaskKind::Ink),
        Mask::Filled => s.generate_mask(MaskKind::Filled),
        Mask::Outline | Mask::AutoOutline => s.generate_mask(MaskKind::Outline),
    }
    n.fix_outline();
    Op::Put { item: Item::Image(n), at: None }
}

/// A sprite engine of the Game Kit and the bytes a frame takes in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EngineCost {
    pub engine: &'static str,
    /// None: the engine cannot draw this size.
    pub bytes: Option<usize>,
    pub note: String,
}

/// The pre-shifted copies the build makes for an image (its `shifts`:
/// 8, 4 or 2), each one byte wider, as (mask, data) pairs line by line.
pub fn preshifts(img: &ImageItem) -> Vec<Sprite> {
    let s = img.flattened();
    let s = if s.mask.is_some() {
        s
    } else {
        let mut m = s.clone();
        m.mask = Some(vec![0xFF; m.stride() * m.height]);
        // Without a mask every pixel is opaque (bits past the width too).
        for y in 0..m.height {
            for x in m.width..m.stride() * 8 {
                let i = y * m.stride() + x / 8;
                m.mask.as_mut().expect("mask")[i] &= !(0x80 >> (x % 8));
            }
        }
        m
    };
    s.preshifts(img.shifts)
}

/// The bytes of one pre-shifted copy as the Kit stores it: each line's
/// (mask, data) pairs, mask 1 = transparent.
pub fn copy_bytes(s: &Sprite) -> Vec<u8> {
    zx_gfx::export::sprite_bytes(s, &zx_gfx::export::Layout::MASKED)
}

/// What one frame costs in each of the Kit's sprite engines.
pub fn engine_costs(img: &ImageItem) -> Vec<EngineCost> {
    let (w, h) = (img.width(), img.height());
    let n = img.shifts.clamp(1, 8);
    let s1 = if w == 16 && h == 16 {
        // Fixed 16×16 sprites (sprites.asm): 8 words, then each distinct copy of
        // 16 lines of 3 (mask, data) pairs.
        Some(16 + n * 16 * 3 * 2)
    } else {
        None
    };
    let s2 = zx_gfx::anim::frame_bytes(&img.flattened(), n);
    vec![
        EngineCost { engine: "Fixed 16×16 sprites (sprites.asm)", bytes: s1, note: if s1.is_some() { format!("{n} copies of 96 bytes + the table") } else { "16×16 only".into() } },
        EngineCost { engine: "Animated sprites (sprite_frames.asm)", bytes: Some(s2), note: format!("{n} copies, (mask, data) pairs, 8-byte header and table") },
    ]
}

// ------------------------------------------------------------ tile sets

/// How a tile repeats another.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Flip {
    Same,
    H,
    V,
    /// Both ways (a half turn).
    HV,
}

impl Flip {
    pub fn word(self) -> &'static str {
        match self {
            Flip::Same => "the same",
            Flip::H => "mirrored left-right",
            Flip::V => "mirrored top-bottom",
            Flip::HV => "turned half round",
        }
    }
}

/// A tile that repeats an earlier one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Duplicate {
    pub tile: usize,
    pub of: usize,
    pub flip: Flip,
}

/// Pixels, mask and colours compared: is `b` the tile `a` as `flip` makes it?
fn same_tile(a: &Sprite, b: &Sprite) -> bool {
    a.width == b.width && a.height == b.height && a.data == b.data && a.mask == b.mask && a.attrs == b.attrs
}

/// Tiles that repeat an earlier tile, as it is or flipped (pixels, mask
/// and attribute cells all have to match). With `flips` false only exact
/// copies count (for engines that cannot flip).
pub fn tile_duplicates(t: &TilesItem, flips: bool) -> Vec<Duplicate> {
    let mut out = Vec::new();
    for j in 1..t.tiles.len() {
        let b = &t.tiles[j].sprite;
        'earlier: for i in 0..j {
            if out.iter().any(|d: &Duplicate| d.tile == i) {
                continue;
            }
            let a = &t.tiles[i].sprite;
            let tries: &[Flip] = if flips { &[Flip::Same, Flip::H, Flip::V, Flip::HV] } else { &[Flip::Same] };
            for &f in tries {
                let v = match f {
                    Flip::Same => a.clone(),
                    Flip::H => a.flip_h(),
                    Flip::V => a.flip_v(),
                    Flip::HV => a.rotate_180(),
                };
                if same_tile(&v, b) {
                    out.push(Duplicate { tile: j, of: i, flip: f });
                    break 'earlier;
                }
            }
        }
    }
    out
}

/// The tile set without its duplicates; `remap[old]` is (new index, flip)
/// for a map that used the old indices.
pub fn dedupe_op(t: &TilesItem, flips: bool) -> (Op, Vec<(usize, Flip)>) {
    let dups = tile_duplicates(t, flips);
    let mut n = t.clone();
    n.tiles.clear();
    let mut remap = vec![(0, Flip::Same); t.tiles.len()];
    for (i, tile) in t.tiles.iter().enumerate() {
        if let Some(d) = dups.iter().find(|d| d.tile == i) {
            remap[i] = (remap[d.of].0, d.flip);
        } else {
            remap[i] = (n.tiles.len(), Flip::Same);
            n.tiles.push(tile.clone());
        }
    }
    (Op::Put { item: Item::Tiles(n), at: None }, remap)
}

/// A screen cut into `size`x`size` tiles, one copy of each (tiles that
/// look the same are one tile; with `flips`, mirrored ones too), and the
/// map of the screen in those tiles. The old Tiles tab's cutter.
pub fn tiles_from_screen(name: &str, s: &ScreenItem, size: usize, flips: bool) -> Result<(TilesItem, zx_gfx::TileMap), String> {
    if s.mode != ScreenMode::Standard && s.mode != ScreenMode::UlaPlus {
        return Err("tiles are cut from screens with 8x8 colour cells".into());
    }
    let m = if flips { zx_gfx::Mirroring::Both } else { zx_gfx::Mirroring::None };
    let (set, map) = zx_gfx::TileSet::from_bitmap(&s.bitmap, size, size, m, true).map_err(|e| e.to_string())?;
    let tiles = set.tiles.into_iter().map(|sprite| Tile { sprite, flags: Vec::new() }).collect();
    Ok((TilesItem { name: name.to_string(), w: size, h: size, tiles }, map))
}

/// A blank tile of the set's size (colours 0x38 when the set has colours).
pub fn blank_tile(t: &TilesItem) -> Tile {
    let mut s = Sprite::new(t.w, t.h);
    if t.tiles.first().is_some_and(|x| x.sprite.attrs.is_some()) {
        s.attrs = Some(vec![0x38; s.cell_columns() * s.cell_rows()]);
    }
    if t.tiles.first().is_some_and(|x| x.sprite.mask.is_some()) {
        s.mask = Some(vec![0; s.stride() * s.height]);
    }
    Tile { sprite: s, flags: Vec::new() }
}

// ------------------------------------------------------------ fonts

/// The font's bytes as exported (8 a glyph, top line first: the ROM's
/// layout, what `font_asm` writes as DB lines).
pub fn font_bytes(f: &FontItem) -> Vec<u8> {
    f.font.to_bytes()
}

/// Each glyph's width for proportional printing: its rightmost ink column
/// plus one, plus one column of space (a space is 4 wide). The Kit prints
/// fixed 8-pixel cells (`print_glyph`); widths are for a proportional
/// printer or the preview.
pub fn glyph_widths(f: &FontItem) -> Vec<u8> {
    f.font
        .glyphs
        .iter()
        .map(|g| {
            let used = g.iter().fold(0u8, |a, &b| a | b);
            if used == 0 { 4 } else { (8 - used.trailing_zeros() as u8) + 1 }
        })
        .collect()
}

/// A sample text drawn with the font: fixed 8-pixel cells as the Kit
/// prints, or proportional. Characters the font lacks are skipped.
pub fn sample(f: &FontItem, text: &str, proportional: bool) -> Sprite {
    let widths = glyph_widths(f);
    let first = f.font.first as usize;
    let codes: Vec<usize> = text.bytes().map(|b| b as usize).filter(|&c| c >= first && c - first < f.font.glyphs.len()).collect();
    let w: usize = codes.iter().map(|&c| if proportional { widths[c - first] as usize } else { 8 }).sum::<usize>().max(1);
    let mut s = Sprite::new(w, 8);
    let mut x0 = 0;
    for c in codes {
        let g = &f.font.glyphs[c - first];
        for (y, &row) in g.iter().enumerate() {
            for x in 0..8 {
                if row & (0x80 >> x) != 0 && x0 + x < w {
                    s.set_pixel(x0 + x, y, true);
                }
            }
        }
        x0 += if proportional { widths[c - first] as usize } else { 8 };
    }
    s
}

// ------------------------------------------------------------ screens

/// A screen item from a file's bytes: 6912 (a SCREEN$), 6976 (ULAplus:
/// the screen and its 64-colour palette) or 12288 (Timex hi-colour).
pub fn screen_from_bytes(name: &str, bytes: &[u8]) -> Result<ScreenItem, String> {
    match bytes.len() {
        zx_gfx::SCR_SIZE => {
            let s = zx_gfx::Screen::from_scr(bytes).map_err(|e| e.to_string())?;
            Ok(ScreenItem::from_screen(name, &s))
        }
        zx_gfx::UlaPlusScreen::FILE_SIZE => {
            let u = zx_gfx::UlaPlusScreen::from_bytes(bytes).map_err(|e| e.to_string())?;
            let mut it = ScreenItem::new(name, ScreenMode::UlaPlus);
            it.bitmap = u.screen.to_bitmap();
            it.palette = Some(u.palette);
            Ok(it)
        }
        zx_gfx::HiColourScreen::FILE_SIZE => {
            let h = zx_gfx::HiColourScreen::from_bytes(bytes).map_err(|e| e.to_string())?;
            let mut it = ScreenItem::new(name, ScreenMode::HiColour);
            it.bitmap = h.to_bitmap();
            Ok(it)
        }
        n => Err(format!("{n} bytes: a SCREEN$ is 6,912 (6,976 with a ULAplus palette, 12,288 Timex hi-colour)")),
    }
}

/// The screen's bytes as a file: the SCREEN$ (memory 0x4000-0x5AFF) for
/// standard screens, with the palette for ULAplus, the Timex layout for
/// hi-colour. Hi-res screens are not SCREEN$ files.
pub fn screen_to_bytes(s: &ScreenItem) -> Result<Vec<u8>, String> {
    match s.mode {
        ScreenMode::Standard => Ok(zx_gfx::Screen::from_bitmap(&s.bitmap).map_err(|e| e.to_string())?.to_scr()),
        ScreenMode::UlaPlus => {
            let screen = zx_gfx::Screen::from_bitmap(&s.bitmap).map_err(|e| e.to_string())?;
            let palette = s.palette.unwrap_or_else(crate::target::default_ulaplus_palette);
            Ok(zx_gfx::UlaPlusScreen { screen, palette }.to_bytes())
        }
        ScreenMode::HiColour => Ok(zx_gfx::HiColourScreen::from_bitmap(&s.bitmap).map_err(|e| e.to_string())?.to_bytes()),
        ScreenMode::HiRes => Err("a hi-res screen is saved with the document (no SCREEN$ file)".into()),
    }
}

// ------------------------------------------------------------ converter

/// The image converter's settings (the picture's machine, the dithering
/// and the tone pre-step).
#[derive(Clone, Debug, PartialEq)]
pub struct Convert {
    pub mode: ScreenMode,
    /// None: chosen per cell (plain, ordered or error diffusion, whichever
    /// is closest), else one method for the picture.
    pub dither: Option<zx_gfx::Dither>,
    /// -1..1 (0 unchanged) and 0.2..3 (1 unchanged).
    pub brightness: f32,
    pub contrast: f32,
    pub fit: zx_gfx::Fit,
    /// Force a paper colour (black for game screens).
    pub paper: Option<u8>,
}

impl Default for Convert {
    fn default() -> Convert {
        Convert { mode: ScreenMode::Standard, dither: None, brightness: 0.0, contrast: 1.0, fit: zx_gfx::Fit::Contain, paper: None }
    }
}

/// The largest side a picture is reduced to before converting (a huge
/// photo converts in bounded time).
pub const CONVERT_MAX_SIDE: usize = 1024;

/// The result of a conversion: the screen item, the method chosen for
/// each cell (auto dithering) and the error as seen from a distance.
#[derive(Clone, Debug)]
pub struct Converted {
    pub screen: ScreenItem,
    pub methods: Vec<zx_gfx::Dither>,
    pub error: f32,
}

/// A picture to a screen with clash-aware dithering: every colour cell
/// has the two colours the machine allows (8x8 on the 48K, 8x1 on the
/// Timex hi-colour screen; a 64-colour palette chosen for the picture on
/// ULAplus).
pub fn convert(name: &str, img: &zx_gfx::Image, c: &Convert) -> Converted {
    let img = img.reduced(CONVERT_MAX_SIDE);
    let opts = zx_gfx::ConvertOptions {
        fit: c.fit,
        adjust: zx_gfx::Adjust { brightness: c.brightness.clamp(-1.0, 1.0), contrast: c.contrast.clamp(0.0, 4.0), ..Default::default() },
        paper: c.paper,
        dither: c.dither.unwrap_or(zx_gfx::Dither::None),
        ..Default::default()
    };
    let p = zx_gfx::Prepared::screen(&img, &opts);
    let mut screen = ScreenItem::new(name, if c.mode == ScreenMode::HiRes { ScreenMode::Standard } else { c.mode });
    match c.mode {
        ScreenMode::UlaPlus => {
            let r = p.to_ulaplus(&opts);
            screen.bitmap = r.result.screen.to_bitmap();
            screen.palette = Some(r.result.palette);
            Converted { screen, methods: Vec::new(), error: r.error.perceived }
        }
        _ => {
            let cell_h = if c.mode == ScreenMode::HiColour { 1 } else { 8 };
            let (r, methods) = match c.dither {
                None => p.to_bitmap_auto(&opts, cell_h),
                Some(_) => {
                    let r = if cell_h == 1 {
                        let h = p.to_hicolour(&opts);
                        zx_gfx::Conversion { result: h.result.to_bitmap(), error: h.error, timings: h.timings }
                    } else {
                        p.to_bitmap(&opts)
                    };
                    let n = r.result.attrs.len();
                    (r, vec![opts.dither; n])
                }
            };
            screen.bitmap = r.result;
            Converted { screen, methods, error: r.error.perceived }
        }
    }
}

/// Cells whose pixels need more than the two colours the target allows
/// (0 for anything [`convert`] makes).
pub fn clash_cells(s: &ScreenItem, target: crate::Target) -> usize {
    let Some(img) = plane_image(&Item::Screen(s.clone()), 0) else { return 0 };
    crate::critique::clash(&img, target, 0, 7, 0).0.len()
}
