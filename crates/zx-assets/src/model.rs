//! The asset model: a [`Document`] (one file) and its [`Item`]s.
//!
//! Images are the core 2D asset: one or more pixel layers (layer 0 is the
//! base, what K3's format 1 stores), each with an optional ink colour, a
//! paper colour, an optional explicit attribute plane (8x8, 8x2 or 8x1
//! cells), the Sprites 2 geometry (hotspot, hitbox, pre-shifts, mirror,
//! outline mask) and reference images that are never exported.
//!
//! The source is authored once; [`crate::target`] derives what each
//! machine shows. Names are unique across a document; animations name the
//! images they show.

use zx_gfx::anim::{self, Anim, AnimFile, Geom, Step};
use zx_gfx::{Bitmap, Font, MaskKind, Sprite};

use crate::target::Target;

/// The kinds of item.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    Image,
    Anim,
    Tiles,
    Font,
    Screen,
    /// Stubs for later editors (U5.4 maps, U5.5 isometric rooms, U5.6
    /// vector pictures): kept verbatim.
    Map,
    Iso,
    Vector,
    /// Kit 7's flight records (K7 tools: world, craft, panel, recording;
    /// ferrite_games::flight reads them), a stub.
    Flight,
    /// Kit 10's road courses (K10: the course editor; ferrite_games::
    /// course reads them), a stub.
    Road,
    /// U5.3: motion paths (curves, speed, formations) that compile to K3's
    /// actor path and wave tables (`crate::path` reads the `~` lines).
    Path,
    /// U5.3: cut-out rigs (parts with pivots, poses on keyframes;
    /// `crate::rig` reads the `~` lines).
    Rig,
}

impl Kind {
    pub const ALL: [Kind; 12] = [Kind::Image, Kind::Anim, Kind::Tiles, Kind::Font, Kind::Screen, Kind::Map, Kind::Iso, Kind::Vector, Kind::Flight, Kind::Road, Kind::Path, Kind::Rig];

    /// The word that starts the item in the text format.
    pub fn word(self) -> &'static str {
        match self {
            Kind::Image => "image",
            Kind::Anim => "anim",
            Kind::Tiles => "tiles",
            Kind::Font => "font",
            Kind::Screen => "screen",
            Kind::Map => "map",
            Kind::Iso => "iso",
            Kind::Vector => "vector",
            Kind::Flight => "flight",
            Kind::Road => "road",
            Kind::Path => "path",
            Kind::Rig => "rig",
        }
    }

    pub fn from_word(w: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.word() == w)
    }

    /// For people: "image", "animation", "tile set"...
    pub fn title(self) -> &'static str {
        match self {
            Kind::Image => "image",
            Kind::Anim => "animation",
            Kind::Tiles => "tile set",
            Kind::Font => "font",
            Kind::Screen => "screen",
            Kind::Map => "map",
            Kind::Iso => "isometric room",
            Kind::Vector => "vector picture",
            Kind::Flight => "flight data",
            Kind::Road => "road course",
            Kind::Path => "motion path",
            Kind::Rig => "cut-out rig",
        }
    }

    /// Kept verbatim until its editor exists.
    pub fn is_stub(self) -> bool {
        matches!(self, Kind::Map | Kind::Iso | Kind::Vector | Kind::Flight | Kind::Road | Kind::Path | Kind::Rig)
    }
}

/// A pixel layer of an image: ink and opaque bits (a `Sprite` the size of
/// the image) and the colour its ink is meant to have.
#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    pub name: String,
    pub sprite: Sprite,
    /// Ink colour 0-15 (8-15 bright); None: the image's attributes, or the
    /// default ink.
    pub ink: Option<u8>,
    pub visible: bool,
}

impl Layer {
    /// An empty (all transparent) layer.
    pub fn empty(name: &str, w: usize, h: usize) -> Layer {
        let mut s = Sprite::new(w, h);
        s.mask = Some(vec![0; s.stride() * h]);
        Layer { name: name.to_string(), sprite: s, ink: None, visible: true }
    }
}

/// A picture under the canvas to trace or compare (never exported).
#[derive(Clone, Debug, PartialEq)]
pub struct RefImage {
    /// Project-relative path of a PNG.
    pub path: String,
    /// Where its top-left is, in image pixels.
    pub x: i32,
    pub y: i32,
    /// Percent, 0-100.
    pub opacity: u8,
    pub visible: bool,
}

/// Attribute cells: `cell_h` lines high (8, 2 or 1), 8 pixels wide.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct AttrPlane {
    pub cell_h: usize,
    pub cols: usize,
    pub rows: usize,
    pub bytes: Vec<u8>,
}

impl AttrPlane {
    /// For a `w` x `h` image, every cell `fill`.
    pub fn new(w: usize, h: usize, cell_h: usize, fill: u8) -> AttrPlane {
        let cell_h = cell_h.max(1);
        let (cols, rows) = (w.div_ceil(8), h.div_ceil(cell_h));
        AttrPlane { cell_h, cols, rows, bytes: vec![fill; cols * rows] }
    }

    /// The attribute of the cell holding pixel (x, y).
    pub fn at(&self, x: usize, y: usize) -> u8 {
        self.bytes[(y / self.cell_h).min(self.rows - 1) * self.cols + (x / 8).min(self.cols - 1)]
    }

    pub fn get(&self, col: usize, row: usize) -> Option<u8> {
        (col < self.cols && row < self.rows).then(|| self.bytes[row * self.cols + col])
    }

    pub fn set(&mut self, col: usize, row: usize, v: u8) {
        if col < self.cols && row < self.rows {
            self.bytes[row * self.cols + col] = v;
        }
    }
}

/// A sprite frame (or any small picture): what the canvas edits.
#[derive(Clone, Debug, PartialEq)]
pub struct ImageItem {
    pub name: String,
    /// At least one; layer 0 is the base. Higher layers draw over lower
    /// ones where they are opaque.
    pub layers: Vec<Layer>,
    /// Hotspot (from the top-left) and hitbox (from the hotspot).
    pub geom: Geom,
    /// Pre-shifted copies the build makes: 8, 4 or 2.
    pub shifts: usize,
    /// Made as the left-right mirror of this image.
    pub mirror_of: Option<String>,
    /// The base layer's mask is made from the ink (a one-pixel border).
    pub outline: bool,
    /// Paper colour 0-7 for previews and derivations (None: the style
    /// sheet's).
    pub paper: Option<u8>,
    /// Explicit attributes (grabbed screens, hand-set colours).
    pub attrs: Option<AttrPlane>,
    pub refs: Vec<RefImage>,
}

/// `Geom::centred` for any size: a screen-sized picture (checked as an
/// image by the critique) keeps the numbers in range.
pub fn centred(w: usize, h: usize) -> Geom {
    Geom::centred(w.min(254), h.min(254))
}

pub const MAX_W: usize = 48;
pub const MAX_H: usize = 255;

impl ImageItem {
    /// A blank `w` x `h` image with an outline mask, centred geometry and
    /// 8 shifts (what K3's "New" makes).
    pub fn new(name: &str, w: usize, h: usize) -> ImageItem {
        let mut s = Sprite::new(w, h);
        s.generate_mask(MaskKind::Outline);
        ImageItem::from_sprite(name, s, true)
    }

    /// An image with one layer (its hotspot in the middle).
    pub fn from_sprite(name: &str, sprite: Sprite, outline: bool) -> ImageItem {
        let (w, h) = (sprite.width, sprite.height);
        ImageItem {
            name: name.to_string(),
            layers: vec![Layer { name: "base".into(), sprite, ink: None, visible: true }],
            geom: centred(w, h),
            shifts: 8,
            mirror_of: None,
            outline,
            paper: None,
            attrs: None,
            refs: Vec::new(),
        }
    }

    pub fn width(&self) -> usize {
        self.layers[0].sprite.width
    }

    pub fn height(&self) -> usize {
        self.layers[0].sprite.height
    }

    pub fn base(&self) -> &Sprite {
        &self.layers[0].sprite
    }

    /// The topmost visible layer that is opaque at (x, y).
    pub fn top_layer_at(&self, x: usize, y: usize) -> Option<usize> {
        (0..self.layers.len()).rev().find(|&i| {
            let l = &self.layers[i];
            l.visible && l.sprite.opaque(x, y)
        })
    }

    /// Is (x, y) ink in the merged picture?
    pub fn ink_at(&self, x: usize, y: usize) -> bool {
        self.top_layer_at(x, y).is_some_and(|i| self.layers[i].sprite.pixel(x, y))
    }

    /// The colour (0-15) the source wants at (x, y): the ink of the layer
    /// that draws there, else its paper; None where transparent.
    pub fn colour_at(&self, x: usize, y: usize, default_ink: u8, default_paper: u8) -> Option<u8> {
        let i = self.top_layer_at(x, y)?;
        let l = &self.layers[i];
        let attr = self.attrs.as_ref().map(|a| zx_gfx::Attr(a.at(x, y)));
        if l.sprite.pixel(x, y) {
            Some(l.ink.or(attr.map(|a| a.ink_index())).unwrap_or(default_ink))
        } else {
            Some(attr.map(|a| a.paper_index()).or(self.paper).unwrap_or(default_paper))
        }
    }

    /// The layers merged into one sprite (hidden layers left out): what the
    /// build exports. With `outline`, the mask comes from the merged ink.
    pub fn flattened(&self) -> Sprite {
        if self.layers.len() == 1 && self.layers[0].visible {
            return self.layers[0].sprite.clone();
        }
        let (w, h) = (self.width(), self.height());
        let mut s = Sprite::new(w, h);
        s.mask = Some(vec![0; s.stride() * h]);
        for y in 0..h {
            for x in 0..w {
                if let Some(i) = self.top_layer_at(x, y) {
                    s.set_opaque(x, y, true);
                    s.set_pixel(x, y, self.layers[i].sprite.pixel(x, y));
                }
            }
        }
        if self.outline {
            s.generate_mask(MaskKind::Outline);
        }
        s
    }

    /// Remake the base layer's outline mask from the merged ink (after a
    /// change, for `outline` images).
    pub fn fix_outline(&mut self) {
        if !self.outline {
            return;
        }
        if self.layers.len() == 1 {
            self.layers[0].sprite.generate_mask(MaskKind::Outline);
            return;
        }
        let (w, h) = (self.width(), self.height());
        let mut ink = Sprite::new(w, h);
        for y in 0..h {
            for x in 0..w {
                // The base layer's ink counts wherever it is (its own mask
                // is what this makes); other layers' where they are opaque.
                if self.layers.iter().enumerate().any(|(i, l)| l.visible && (i == 0 || l.sprite.opaque(x, y)) && l.sprite.pixel(x, y)) {
                    ink.set_pixel(x, y, true);
                }
            }
        }
        ink.generate_mask(MaskKind::Outline);
        let base = &mut self.layers[0].sprite;
        base.mask = ink.mask;
    }

    /// Only what format 1 can say (one visible base layer, no colours,
    /// no references).
    pub fn fits_format1(&self) -> bool {
        self.layers.len() == 1
            && self.layers[0].visible
            && self.layers[0].ink.is_none()
            && self.layers[0].name == "base"
            && self.paper.is_none()
            && self.attrs.is_none()
            && self.refs.is_empty()
            && self.layers[0].sprite.attrs.is_none()
    }

    /// The Sprites 2 frame the build makes (layers merged).
    pub fn to_anim_image(&self) -> anim::Image {
        anim::Image {
            name: self.name.clone(),
            sprite: self.flattened(),
            geom: self.geom,
            shifts: self.shifts,
            mirror_of: self.mirror_of.clone(),
            outline: self.outline,
        }
    }

    pub fn from_anim_image(i: &anim::Image) -> ImageItem {
        ImageItem {
            name: i.name.clone(),
            layers: vec![Layer { name: "base".into(), sprite: i.sprite.clone(), ink: None, visible: true }],
            geom: i.geom,
            shifts: i.shifts,
            mirror_of: i.mirror_of.clone(),
            outline: i.outline,
            paper: None,
            attrs: None,
            refs: Vec::new(),
        }
    }

    /// The same image at a new size, pixels kept from the top-left.
    pub fn resized(&self, w: usize, h: usize) -> ImageItem {
        let mut out = self.clone();
        for l in &mut out.layers {
            let s = &l.sprite;
            let mut n = Sprite::new(w, h);
            if s.mask.is_some() {
                n.mask = Some(vec![0; n.stride() * h]);
            }
            for y in 0..h.min(s.height) {
                for x in 0..w.min(s.width) {
                    n.set_pixel(x, y, s.pixel(x, y));
                    if s.mask.is_some() {
                        n.set_opaque(x, y, s.opaque(x, y));
                    }
                }
            }
            l.sprite = n;
        }
        if let Some(a) = &self.attrs {
            let mut na = AttrPlane::new(w, h, a.cell_h, 0x38);
            for r in 0..na.rows {
                for c in 0..na.cols {
                    if let Some(v) = a.get(c, r) {
                        na.set(c, r, v);
                    }
                }
            }
            out.attrs = Some(na);
        }
        out.fix_outline();
        out
    }

    /// The image mirrored left to right (pixels, colours, geometry).
    pub fn flipped_h(&self) -> ImageItem {
        let mut out = self.clone();
        for l in &mut out.layers {
            l.sprite = l.sprite.flip_h();
        }
        // As K3's mirrors: the geometry as the frame is stored (whole bytes).
        out.geom = self.geom.flipped(self.width());
        if let Some(a) = &self.attrs {
            let mut b = a.clone();
            for r in 0..a.rows {
                for c in 0..a.cols {
                    b.set(c, r, a.get(a.cols - 1 - c, r).unwrap_or(0));
                }
            }
            out.attrs = Some(b);
        }
        out
    }
}

/// A region of a sprite.
pub fn crop(s: &Sprite, x0: usize, y0: usize, w: usize, h: usize) -> Sprite {
    let mut n = Sprite::new(w, h);
    if s.mask.is_some() {
        n.mask = Some(vec![0; n.stride() * h]);
    }
    for y in 0..h {
        for x in 0..w {
            let (sx, sy) = (x0 + x, y0 + y);
            if sx < s.width && sy < s.height {
                n.set_pixel(x, y, s.pixel(sx, sy));
                if s.mask.is_some() {
                    n.set_opaque(x, y, s.opaque(sx, sy));
                }
            }
        }
    }
    n
}

/// How a keyframe's value eases to the next key (the curves are
/// `crate::anim::ease`, U5.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Ease {
    Hold,
    Linear,
    In,
    Out,
    InOut,
    /// A cubic Bezier from (0, 0) to (1, 1) with handles (x1, y1) and
    /// (x2, y2) in hundredths (CSS's cubic-bezier): `cubic 42 0 58 100`.
    Cubic(i16, i16, i16, i16),
}

impl Ease {
    pub const ALL: [Ease; 5] = [Ease::Hold, Ease::Linear, Ease::In, Ease::Out, Ease::InOut];

    pub fn word(self) -> &'static str {
        match self {
            Ease::Hold => "hold",
            Ease::Linear => "linear",
            Ease::In => "in",
            Ease::Out => "out",
            Ease::InOut => "inout",
            Ease::Cubic(..) => "cubic",
        }
    }

    pub fn from_word(w: &str) -> Option<Ease> {
        Ease::ALL.into_iter().find(|e| e.word() == w)
    }

    /// As written in a `key` line: the word, and a cubic's four handles.
    pub fn text(self) -> String {
        match self {
            Ease::Cubic(a, b, c, d) => format!("cubic {a} {b} {c} {d}"),
            e => e.word().to_string(),
        }
    }

    /// For menus: "Ease in (slow start)".
    pub fn title(self) -> &'static str {
        match self {
            Ease::Hold => "Hold (jump at the next key)",
            Ease::Linear => "Linear",
            Ease::In => "Ease in (slow start)",
            Ease::Out => "Ease out (slow end)",
            Ease::InOut => "Ease in and out",
            Ease::Cubic(..) => "Cubic Bezier (handles)",
        }
    }
}

/// A key on a track: at tick `t` (frames at the animation's rate).
#[derive(Clone, Debug, PartialEq)]
pub struct Key {
    pub t: u32,
    /// A number, a colour or an image name: the track's kind says which.
    pub value: String,
    pub ease: Ease,
}

/// A keyframe track (position, path, colour, frame...).
#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    pub name: String,
    /// `x`, `y`, `frame`, `colour`, `path`... (open: later stages add kinds).
    pub kind: String,
    pub keys: Vec<Key>,
}

/// An animation: the Kit's step list, plus keyframe tracks.
#[derive(Clone, Debug, PartialEq)]
pub struct AnimItem {
    pub name: String,
    pub steps: Vec<Step>,
    /// The game's update rate for this animation: 50, 25 or 17 (16.7) fps.
    pub fps: u8,
    pub tracks: Vec<Track>,
}

impl AnimItem {
    pub fn new(name: &str, steps: Vec<Step>) -> AnimItem {
        AnimItem { name: name.to_string(), steps, fps: 50, tracks: Vec::new() }
    }

    pub fn as_anim(&self) -> Anim {
        Anim { name: self.name.clone(), steps: self.steps.clone() }
    }

    /// Frames until it repeats or ends.
    pub fn duration(&self) -> u32 {
        self.as_anim().duration()
    }

    /// The image shown `t` frames in.
    pub fn image_at(&self, t: u32) -> Option<String> {
        self.as_anim().image_at(t).map(str::to_string)
    }

    /// Each Show step as (step index, image, first frame, frames).
    pub fn spans(&self) -> Vec<(usize, String, u32, u32)> {
        let mut t = 0;
        let mut out = Vec::new();
        for (i, s) in self.steps.iter().enumerate() {
            if let Step::Show(n, f) = s {
                out.push((i, n.clone(), t, *f as u32));
                t += *f as u32;
            }
        }
        out
    }

    /// The loop range (first frame, end) when the steps end in a loop.
    pub fn loop_range(&self) -> Option<(u32, u32)> {
        let Some(Step::Goto(k)) = self.steps.iter().rev().find(|s| !matches!(s, Step::Event(_))) else { return None };
        let start: u32 = self.steps[..(*k as usize).min(self.steps.len())]
            .iter()
            .map(|s| if let Step::Show(_, n) = s { *n as u32 } else { 0 })
            .sum();
        Some((start, self.duration()))
    }

    /// Milliseconds a tick lasts.
    pub fn tick_ms(&self) -> f32 {
        1000.0 / if self.fps == 17 { 50.0 / 3.0 } else { self.fps.max(1) as f32 }
    }
}

/// A tile of a tile set, with its flags (solid, ladder... for U5.4).
#[derive(Clone, Debug, PartialEq)]
pub struct Tile {
    pub sprite: Sprite,
    pub flags: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TilesItem {
    pub name: String,
    pub w: usize,
    pub h: usize,
    pub tiles: Vec<Tile>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FontItem {
    pub name: String,
    pub font: Font,
}

/// Which display a screen is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ScreenMode {
    /// 256x192, 8x8 attributes.
    Standard,
    /// Timex 8x1 attributes.
    HiColour,
    /// Timex 512x192, two colours.
    HiRes,
    /// Standard layout with a 64-colour ULAplus palette.
    UlaPlus,
}

impl ScreenMode {
    pub fn word(self) -> &'static str {
        match self {
            ScreenMode::Standard => "standard",
            ScreenMode::HiColour => "hicolour",
            ScreenMode::HiRes => "hires",
            ScreenMode::UlaPlus => "ulaplus",
        }
    }

    pub fn from_word(w: &str) -> Option<ScreenMode> {
        [ScreenMode::Standard, ScreenMode::HiColour, ScreenMode::HiRes, ScreenMode::UlaPlus].into_iter().find(|m| m.word() == w)
    }
}

/// A whole screen (loading screens, title pictures).
#[derive(Clone, Debug, PartialEq)]
pub struct ScreenItem {
    pub name: String,
    pub mode: ScreenMode,
    /// 256 (512 for hi-res) x 192; cells of 8 lines (1 for hi-colour).
    pub bitmap: Bitmap,
    pub palette: Option<[u8; 64]>,
    /// Hi-res ink colour (the paper is its complement).
    pub hires_ink: u8,
}

impl ScreenItem {
    pub fn new(name: &str, mode: ScreenMode) -> ScreenItem {
        let (w, cell) = match mode {
            ScreenMode::HiRes => (512, 8),
            ScreenMode::HiColour => (256, 1),
            _ => (256, 8),
        };
        let palette = (mode == ScreenMode::UlaPlus).then(crate::target::default_ulaplus_palette);
        ScreenItem { name: name.to_string(), mode, bitmap: Bitmap::new(w, 192, cell, zx_gfx::Attr(0x38)), palette, hires_ink: 0 }
    }

    pub fn from_screen(name: &str, s: &zx_gfx::Screen) -> ScreenItem {
        let mut it = ScreenItem::new(name, ScreenMode::Standard);
        it.bitmap = s.to_bitmap();
        it
    }
}

/// An item of a later editor's kind, kept as written.
#[derive(Clone, Debug, PartialEq)]
pub struct StubItem {
    pub kind: Kind,
    pub name: String,
    /// The rest of the item's first line.
    pub args: String,
    /// Its `~` lines, without the `~ `.
    pub lines: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    Image(ImageItem),
    Anim(AnimItem),
    Tiles(TilesItem),
    Font(FontItem),
    Screen(ScreenItem),
    Stub(StubItem),
}

impl Item {
    pub fn name(&self) -> &str {
        match self {
            Item::Image(i) => &i.name,
            Item::Anim(a) => &a.name,
            Item::Tiles(t) => &t.name,
            Item::Font(f) => &f.name,
            Item::Screen(s) => &s.name,
            Item::Stub(s) => &s.name,
        }
    }

    pub fn set_name(&mut self, n: &str) {
        let n = n.to_string();
        match self {
            Item::Image(i) => i.name = n,
            Item::Anim(a) => a.name = n,
            Item::Tiles(t) => t.name = n,
            Item::Font(f) => f.name = n,
            Item::Screen(s) => s.name = n,
            Item::Stub(s) => s.name = n,
        }
    }

    pub fn kind(&self) -> Kind {
        match self {
            Item::Image(_) => Kind::Image,
            Item::Anim(_) => Kind::Anim,
            Item::Tiles(_) => Kind::Tiles,
            Item::Font(_) => Kind::Font,
            Item::Screen(_) => Kind::Screen,
            Item::Stub(s) => s.kind,
        }
    }

    pub fn as_image(&self) -> Option<&ImageItem> {
        if let Item::Image(i) = self { Some(i) } else { None }
    }

    pub fn as_anim(&self) -> Option<&AnimItem> {
        if let Item::Anim(a) = self { Some(a) } else { None }
    }

    /// Its size in pixels ("16×16 px"), where it has one.
    pub fn size_px(&self) -> Option<(usize, usize)> {
        match self {
            Item::Image(i) => Some((i.width(), i.height())),
            Item::Tiles(t) => Some((t.w, t.h)),
            Item::Font(_) => Some((8, 8)),
            Item::Screen(s) => Some((s.bitmap.width, s.bitmap.height)),
            _ => None,
        }
    }
}

/// Where the build and live reload get this document's assembler.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Export {
    /// Project-relative `.asm` path.
    pub path: String,
    /// Label prefix (`gfx_`).
    pub prefix: String,
}

/// One asset file.
#[derive(Clone, Debug, PartialEq)]
pub struct Document {
    /// The version it was read as: 1 (K3's `.anim`) or 2. A format-1
    /// document is written as format 1 while it fits, so K3's build and
    /// its tests read it unchanged.
    pub format: u32,
    /// Comment lines before the first item (kept on save).
    pub header: Vec<String>,
    /// The machine the source is authored for (the editor's switcher
    /// starts there).
    pub target: Option<Target>,
    pub export: Option<Export>,
    /// RAM bank the build puts the data in (128K); None: main memory.
    pub bank: Option<u8>,
    pub items: Vec<Item>,
    /// The text it was read from, so saving writes unchanged parts as they
    /// were (not part of its value: equality ignores it).
    pub sources: crate::text::Sources,
}

impl Default for Document {
    fn default() -> Document {
        Document {
            format: crate::FORMAT,
            header: Vec::new(),
            target: None,
            export: None,
            bank: None,
            items: Vec::new(),
            sources: crate::text::Sources::default(),
        }
    }
}

/// A name the text format and the assembler accept: letters, digits and
/// `_`, not starting with a digit.
pub fn valid_name(n: &str) -> bool {
    !n.is_empty() && n.len() <= 64 && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && !n.starts_with(|c: char| c.is_ascii_digit())
}

impl Document {
    pub fn get(&self, name: &str) -> Option<&Item> {
        self.items.iter().find(|i| i.name() == name)
    }

    pub fn get_mut(&mut self, name: &str) -> Option<&mut Item> {
        self.items.iter_mut().find(|i| i.name() == name)
    }

    pub fn index_of(&self, name: &str) -> Option<usize> {
        self.items.iter().position(|i| i.name() == name)
    }

    pub fn image(&self, name: &str) -> Option<&ImageItem> {
        self.get(name).and_then(Item::as_image)
    }

    pub fn image_mut(&mut self, name: &str) -> Option<&mut ImageItem> {
        match self.get_mut(name) {
            Some(Item::Image(i)) => Some(i),
            _ => None,
        }
    }

    pub fn anim(&self, name: &str) -> Option<&AnimItem> {
        self.get(name).and_then(Item::as_anim)
    }

    pub fn images(&self) -> impl Iterator<Item = &ImageItem> {
        self.items.iter().filter_map(Item::as_image)
    }

    pub fn anims(&self) -> impl Iterator<Item = &AnimItem> {
        self.items.iter().filter_map(Item::as_anim)
    }

    /// Names of items of a kind, in order.
    pub fn names(&self, kind: Kind) -> Vec<String> {
        self.items.iter().filter(|i| i.kind() == kind).map(|i| i.name().to_string()).collect()
    }

    /// `base`, else `base2`, `base3`...
    pub fn unique_name(&self, base: &str) -> String {
        let base = if valid_name(base) { base.to_string() } else { "item".to_string() };
        if self.get(&base).is_none() {
            return base;
        }
        (2..).map(|k| format!("{base}{k}")).find(|n| self.get(n).is_none()).expect("a free name")
    }

    /// Remake every mirrored image from its source.
    pub fn refresh_mirrors(&mut self) {
        for i in 0..self.items.len() {
            let Item::Image(img) = &self.items[i] else { continue };
            let Some(of) = img.mirror_of.clone() else { continue };
            let Some(src) = self.image(&of).filter(|s| s.mirror_of.is_none()).cloned() else { continue };
            let flipped = src.flipped_h();
            if let Item::Image(m) = &mut self.items[i] {
                m.layers = flipped.layers;
                m.geom = flipped.geom;
                m.shifts = src.shifts;
                m.attrs = flipped.attrs;
                m.paper = src.paper;
                // A mirror's mask is its source's, flipped (as format 1).
                m.outline = false;
            }
        }
    }

    /// Everything the build relies on: unique valid names, shown images
    /// exist, loops land on a step and show a frame, mirrors exist, sizes
    /// in range.
    pub fn check(&self) -> Result<(), String> {
        let mut seen = std::collections::HashSet::new();
        for it in &self.items {
            let n = it.name();
            if !valid_name(n) {
                return Err(format!("{} '{n}': a name is letters, digits and _, not starting with a digit", it.kind().title()));
            }
            if !seen.insert(n) {
                return Err(format!("two items are called {n}"));
            }
        }
        for it in &self.items {
            match it {
                Item::Image(i) => {
                    if !(1..=MAX_W).contains(&i.width()) || !(1..=MAX_H).contains(&i.height()) {
                        return Err(format!("image {}: {}x{} (1-{MAX_W} x 1-{MAX_H})", i.name, i.width(), i.height()));
                    }
                    if ![2, 4, 8].contains(&i.shifts) {
                        return Err(format!("image {}: shifts {} (2, 4 or 8)", i.name, i.shifts));
                    }
                    if let Some(of) = &i.mirror_of {
                        match self.image(of) {
                            Some(s) if s.mirror_of.is_none() => {}
                            Some(_) => return Err(format!("image {}: mirrors {of}, itself a mirror", i.name)),
                            None => return Err(format!("image {}: no image {of} to mirror", i.name)),
                        }
                    }
                    if i.layers.iter().any(|l| l.sprite.width != i.width() || l.sprite.height != i.height()) {
                        return Err(format!("image {}: layers of different sizes", i.name));
                    }
                }
                Item::Anim(a) => {
                    let anim = a.as_anim();
                    if a.steps.is_empty() {
                        return Err(format!("anim {}: no steps", a.name));
                    }
                    for s in &a.steps {
                        match s {
                            Step::Show(n, _) if self.image(n).is_none() => return Err(format!("anim {}: no image {n}", a.name)),
                            Step::Goto(n) if *n as usize >= a.steps.len() => {
                                return Err(format!("anim {}: loop {n}: there are {} steps", a.name, a.steps.len()));
                            }
                            Step::Goto(_) if anim.duration() == 0 => {
                                return Err(format!("anim {}: loops without showing a frame", a.name));
                            }
                            _ => {}
                        }
                    }
                    if ![50, 25, 17].contains(&a.fps) {
                        return Err(format!("anim {}: fps {} (50, 25 or 17)", a.name, a.fps));
                    }
                }
                Item::Tiles(t) if t.tiles.iter().any(|x| x.sprite.width != t.w || x.sprite.height != t.h) => {
                    return Err(format!("tiles {}: a tile is not {}x{}", t.name, t.w, t.h));
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// Only format-1 content: images that fit and animations without
    /// tracks at 50 fps, no other kinds, no document settings.
    pub fn fits_format1(&self) -> bool {
        self.target.is_none()
            && self.export.is_none()
            && self.bank.is_none()
            && self.items.iter().all(|i| match i {
                Item::Image(img) => img.fits_format1(),
                Item::Anim(a) => a.tracks.is_empty() && a.fps == 50,
                _ => false,
            })
            // Format 1 writes images before animations.
            && {
                let first_anim = self.items.iter().position(|i| i.kind() == Kind::Anim).unwrap_or(self.items.len());
                self.items[first_anim..].iter().all(|i| i.kind() == Kind::Anim)
            }
    }

    /// A K3 `.anim` file read into the model.
    pub fn from_anim_file(f: &AnimFile) -> Document {
        let mut d = Document { format: f.format, header: f.header.clone(), ..Document::default() };
        d.items.extend(f.images.iter().map(|i| Item::Image(ImageItem::from_anim_image(i))));
        d.items.extend(f.anims.iter().map(|a| Item::Anim(AnimItem::new(&a.name, a.steps.clone()))));
        d
    }

    /// What the Kit's Sprites 2 build takes: every image (layers merged,
    /// editor-only data dropped) and every animation's steps. This is how
    /// format-2 documents reach the K3 build (`AnimFile::to_asm`).
    pub fn to_anim_file(&self) -> AnimFile {
        AnimFile {
            format: 1,
            header: self.header.clone(),
            images: self.images().map(ImageItem::to_anim_image).collect(),
            anims: self.anims().map(AnimItem::as_anim).collect(),
        }
    }

    /// Bytes of every image's Sprites 2 frame (K3's memory meter).
    pub fn frame_bytes(&self) -> usize {
        self.images().map(|i| anim::frame_bytes(i.base(), i.shifts)).sum()
    }

    /// Rename an item; animations' steps, tracks of kind `frame` and
    /// mirrors that name it follow.
    pub fn rename(&mut self, from: &str, to: &str) -> Result<(), String> {
        if !valid_name(to) {
            return Err(format!("'{to}': a name is letters, digits and _, not starting with a digit"));
        }
        if from == to {
            return Ok(());
        }
        if self.get(to).is_some() {
            return Err(format!("there is already an item called {to}"));
        }
        let it = self.get_mut(from).ok_or_else(|| format!("no item {from}"))?;
        it.set_name(to);
        for it in &mut self.items {
            match it {
                Item::Image(i) if i.mirror_of.as_deref() == Some(from) => i.mirror_of = Some(to.to_string()),
                Item::Anim(a) => {
                    for s in &mut a.steps {
                        if let Step::Show(n, _) = s
                            && n == from
                        {
                            *n = to.to_string();
                        }
                    }
                    for t in &mut a.tracks {
                        if t.kind == "frame" {
                            for k in &mut t.keys {
                                if k.value == from {
                                    k.value = to.to_string();
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// Is this item named by another (shown, mirrored)?
    pub fn is_used(&self, name: &str) -> bool {
        self.items.iter().any(|it| match it {
            Item::Image(i) => i.mirror_of.as_deref() == Some(name),
            Item::Anim(a) => a.steps.iter().any(|s| matches!(s, Step::Show(n, _) if n == name)),
            _ => false,
        })
    }
}
