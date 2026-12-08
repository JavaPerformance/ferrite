//! The common canvas (UX.md §12.15): an image drawn big on its pixel
//! grid, with integer zoom round the pointer, pan, the grid cycle (colour
//! cells that follow the machine target: 8×8, 8×2, 8×1; pixels; tiles),
//! reference images, the onion skin (sky before, orange after), the
//! hotspot and hitbox, the hatched clash overlay with its count badge, and
//! a status line. Its tools follow Aseprite's keys: pencil B, eraser E,
//! fill G, line L, rectangle U (Shift: ellipse), eyedropper I (or Alt,
//! or a middle click), marquee M, move V, hand H (or Space or the middle
//! button). Every change goes through `Session` as typed operations: a
//! stroke, a drag or a transform is one undo step.
//!
//! Generalised from K3's animation canvas (`anim_canvas.rs`, whose
//! colours it keeps: ink black, paper light grey, transparent a dark
//! checkerboard).

use egui::{Color32, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2, pos2, vec2};
use zx_assets::critique::{Finding, Place};
use zx_assets::model::{ImageItem, Item};
use zx_assets::ops::diff_pixels;
use zx_assets::render::{self, Look};
use zx_assets::pixel::AttrPaint;
use zx_assets::{Op, Px, Target};
use zx_gfx::Sprite;

use super::Session;
use crate::ui::studio::{CachedTexture, hash_of};
use crate::ui::theme::{self, Status};

/// Zoom steps (screen points a Spectrum pixel): integers only.
pub const ZOOMS: [f32; 10] = [1.0, 2.0, 3.0, 4.0, 6.0, 8.0, 12.0, 16.0, 24.0, 32.0];
/// Spectrum pixels of room round the image (a hitbox or hotspot outside
/// it still shows).
/// Fit leaves this much room (points) round the image.
const FIT_MARGIN: f32 = 24.0;

const HOT: Color32 = Color32::from_rgb(235, 50, 50);
const BOX: Color32 = Color32::from_rgb(40, 200, 90);

/// The grid cycle: off → colour cells → pixels and colour cells → tiles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grid {
    Off,
    Cells,
    PixelsCells,
    Tiles,
}

impl Grid {
    pub fn next(self) -> Grid {
        match self {
            Grid::Off => Grid::Cells,
            Grid::Cells => Grid::PixelsCells,
            Grid::PixelsCells => Grid::Tiles,
            Grid::Tiles => Grid::Off,
        }
    }

    pub fn label(self, target: Target) -> String {
        let cell = format!("8×{}", target.cell_h().unwrap_or(8));
        match self {
            Grid::Off => "Grid off".into(),
            Grid::Cells => format!("Cells {cell}"),
            Grid::PixelsCells => format!("Pixels + cells {cell}"),
            Grid::Tiles => "Tiles".into(),
        }
    }
}

/// The drawing tools.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Pencil,
    Eraser,
    Fill,
    Line,
    Rect,
    Pick,
    Select,
    Move,
    Hand,
    /// INK, PAPER, BRIGHT and FLASH of the colour cells it touches.
    Colour,
}

impl Tool {
    pub const ALL: [Tool; 10] = [Tool::Pencil, Tool::Eraser, Tool::Fill, Tool::Line, Tool::Rect, Tool::Pick, Tool::Select, Tool::Move, Tool::Hand, Tool::Colour];

    pub fn key(self) -> egui::Key {
        use egui::Key as K;
        match self {
            Tool::Pencil => K::B,
            Tool::Eraser => K::E,
            Tool::Fill => K::G,
            Tool::Line => K::L,
            Tool::Rect => K::U,
            Tool::Pick => K::I,
            Tool::Select => K::M,
            Tool::Move => K::V,
            Tool::Hand => K::H,
            Tool::Colour => K::A,
        }
    }

    /// The strip's label (one or two glyphs the default fonts have).
    pub fn icon(self) -> &'static str {
        match self {
            Tool::Pencil => "✏",
            Tool::Eraser => "🔳",
            Tool::Fill => "▓",
            Tool::Line => "∕",
            Tool::Rect => "☐",
            Tool::Pick => "💧",
            Tool::Select => "⛶",
            Tool::Move => "✚",
            Tool::Hand => "✋",
            Tool::Colour => "🎨",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Tool::Pencil => "Pencil: left draws, right erases (B)",
            Tool::Eraser => "Eraser: makes pixels transparent (E)",
            Tool::Fill => "Fill: the touching pixels of the same kind (G)",
            Tool::Line => "Line (L)",
            Tool::Rect => "Rectangle; hold Shift for an ellipse (U)",
            Tool::Pick => "Eyedropper: take ink, paper or transparent from a pixel (I, or hold Alt, or middle-click)",
            Tool::Select => "Marquee: select a rectangle (M); C snaps it to colour cells",
            Tool::Move => "Move the selection (V; arrows 1 px, Shift+arrows 8 px)",
            Tool::Hand => "Hand: pan (H, or hold Space, or drag with the middle button)",
            Tool::Colour => "Colour: paint INK, PAPER, BRIGHT and FLASH into the colour cells you touch (A); the right button takes a cell's colours",
        }
    }
}

/// What the left button paints (the right button paints the other end:
/// transparent on images with a mask, else paper).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Paint {
    Ink,
    Paper,
    Clear,
}

impl Paint {
    pub fn label(self) -> &'static str {
        match self {
            Paint::Ink => "■ Ink",
            Paint::Paper => "⬜ Paper",
            Paint::Clear => "○ Transparent",
        }
    }
}

/// How the canvas is shown.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub zoom: f32,
    pub pan: Vec2,
    pub grid: Grid,
    pub onion: bool,
    /// Frames each side (1-3).
    pub onion_depth: u8,
    pub onion_opacity: f32,
    /// The hotspot and the hitbox.
    pub geometry: bool,
    /// The clash overlay (K).
    pub clash: bool,
    /// Colours as the target machine shows them (else the editor's ink
    /// and paper).
    pub colours: bool,
    pub refs: bool,
    /// Selections snap to colour cells (C).
    pub snap: bool,
}

impl Default for View {
    fn default() -> View {
        View {
            zoom: 12.0,
            pan: Vec2::ZERO,
            grid: Grid::PixelsCells,
            onion: true,
            onion_depth: 1,
            onion_opacity: 0.6,
            geometry: true,
            clash: false,
            colours: false,
            refs: true,
            snap: false,
        }
    }
}

/// A rectangle of image pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sel {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
}

impl Sel {
    fn from_corners(a: (i32, i32), b: (i32, i32), w: usize, h: usize) -> Option<Sel> {
        let x0 = a.0.min(b.0).max(0);
        let y0 = a.1.min(b.1).max(0);
        let x1 = a.0.max(b.0).min(w as i32 - 1);
        let y1 = a.1.max(b.1).min(h as i32 - 1);
        (x1 >= x0 && y1 >= y0).then(|| Sel { x: x0 as usize, y: y0 as usize, w: (x1 - x0 + 1) as usize, h: (y1 - y0 + 1) as usize })
    }

    fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x as i32 && y >= self.y as i32 && x < (self.x + self.w) as i32 && y < (self.y + self.h) as i32
    }

    /// Snapped outwards to colour cells (8 wide, `cell_h` high).
    fn snapped(self, cell_h: usize, w: usize, h: usize) -> Sel {
        let (x0, y0) = (self.x / 8 * 8, self.y / cell_h * cell_h);
        let x1 = ((self.x + self.w).div_ceil(8) * 8).min(w);
        let y1 = ((self.y + self.h).div_ceil(cell_h) * cell_h).min(h);
        Sel { x: x0, y: y0, w: x1 - x0, h: y1 - y0 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Drag {
    Line { from: (i32, i32), to: (i32, i32), primary: bool },
    Shape { from: (i32, i32), to: (i32, i32), primary: bool, ellipse: bool },
    Select { from: (i32, i32), to: (i32, i32) },
    Move { from: (i32, i32), to: (i32, i32) },
}

/// The canvas's state (the host keeps it across files).
pub struct CanvasState {
    pub view: View,
    pub tool: Tool,
    pub paint: Paint,
    pub selection: Option<Sel>,
    /// The canvas has the keys (focused, or hovered with nothing else
    /// focused).
    pub focused: bool,
    /// The pixel under the pointer.
    pub hover: Option<(i32, i32)>,
    /// Fit the zoom to the next image drawn.
    pub fit_pending: bool,
    /// The image size the zoom was fitted to.
    fitted: (usize, usize),
    /// Where the canvas was drawn last (scripts click in it).
    pub rect: Rect,
    drag: Option<Drag>,
    /// The pencil stroke's (ink, opaque), fixed when it starts.
    stroke: Option<(bool, bool)>,
    last_px: Option<(i32, i32)>,
    tex: CachedTexture,
    clash: (u64, Vec<Finding>, usize),
    refs: std::collections::HashMap<std::path::PathBuf, Option<egui::TextureHandle>>,
    clipboard: Option<Sprite>,
    /// What the colour tool paints.
    pub attr: AttrPaint,
    /// Fill stays inside the colour cell it starts in.
    pub fill_in_cell: bool,
    last_cell: Option<(usize, usize)>,
}

impl Default for CanvasState {
    fn default() -> CanvasState {
        CanvasState {
            view: View::default(),
            tool: Tool::Pencil,
            paint: Paint::Ink,
            selection: None,
            focused: false,
            hover: None,
            fit_pending: true,
            fitted: (0, 0),
            rect: Rect::NOTHING,
            drag: None,
            stroke: None,
            last_px: None,
            tex: CachedTexture::default(),
            clash: (u64::MAX, Vec::new(), 0),
            refs: Default::default(),
            clipboard: None,
            attr: AttrPaint { ink: Some(2), paper: Some(7), bright: None, flash: None },
            fill_in_cell: false,
            last_cell: None,
        }
    }
}

impl CanvasState {
    pub fn reset_selection(&mut self) {
        self.selection = None;
        self.drag = None;
        self.fit_pending = true;
    }

    pub fn zoom_step(&mut self, by: i32) {
        let i = ZOOMS.iter().position(|&z| z >= self.view.zoom).unwrap_or(ZOOMS.len() - 1) as i32;
        self.view.zoom = ZOOMS[(i + by).clamp(0, ZOOMS.len() as i32 - 1) as usize];
    }
}

/// The plane the canvas edits for the selected item: the picture (an
/// image itself, or a one-layer image of a tile, glyph or screen with its
/// colour cells), the layer of it to paint, and the plane operations
/// address (the image's layer, the tile, the glyph; 0 for a screen).
pub fn view(s: &Session) -> Option<(ImageItem, usize, usize)> {
    let it = s.selected_item()?;
    match it {
        Item::Image(img) => {
            let l = s.layer.min(img.layers.len() - 1);
            Some((img.clone(), l, l))
        }
        _ => {
            let p = s.layer.min(zx_assets::pixel::planes(it).max(1) - 1);
            zx_assets::pixel::plane_image(it, p).map(|i| (i, 0, p))
        }
    }
}

/// (ink, opaque) of a layer's pixel.
fn state_at(img: &ImageItem, layer: usize, x: usize, y: usize) -> (bool, bool) {
    let s = &img.layers[layer].sprite;
    (s.pixel(x, y), s.opaque(x, y))
}

/// What a paint choice writes on this image: outline images only have
/// ink (their mask follows it); others ink, paper or transparent.
pub fn value_of(img: &ImageItem, paint: Paint) -> (bool, bool) {
    if img.outline {
        return (paint == Paint::Ink, true);
    }
    match paint {
        Paint::Ink => (true, true),
        Paint::Paper => (false, true),
        Paint::Clear => (false, false),
    }
}

/// The right button's paint: transparent where the image has a mask (or
/// is an outline image: ink off), else paper.
pub fn secondary(img: &ImageItem, layer: usize) -> Paint {
    if img.outline || img.layers[layer].sprite.mask.is_some() || layer > 0 { Paint::Clear } else { Paint::Paper }
}

/// The pixels that turn a layer into `new`, as a paint (outline images:
/// ink only; their mask follows).
pub fn layer_change(img: &ImageItem, layer: usize, new: &Sprite) -> Vec<Px> {
    let mut v = diff_pixels(&img.layers[layer].sprite, new);
    if img.outline {
        v.retain(|p| img.layers[layer].sprite.pixel(p.x as usize, p.y as usize) != p.ink);
        for p in &mut v {
            p.opaque = true;
        }
    }
    v
}

pub use zx_assets::pixel::{line, shape};

/// The touching pixels (4 ways) of the same kind as (x, y).
pub fn flood(img: &ImageItem, layer: usize, x: usize, y: usize) -> Vec<(usize, usize)> {
    let (w, h) = (img.width(), img.height());
    let want = if img.outline { (img.layers[layer].sprite.pixel(x, y), true) } else { state_at(img, layer, x, y) };
    let same = |x: usize, y: usize| if img.outline { (img.layers[layer].sprite.pixel(x, y), true) == want } else { state_at(img, layer, x, y) == want };
    let mut seen = vec![false; w * h];
    let mut stack = vec![(x, y)];
    let mut out = Vec::new();
    while let Some((x, y)) = stack.pop() {
        if seen[y * w + x] || !same(x, y) {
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
        if x + 1 < w {
            stack.push((x + 1, y));
        }
        if y + 1 < h {
            stack.push((x, y + 1));
        }
    }
    out
}

/// Px for pixels inside the image (others dropped), skipping those that
/// already have the value.
fn pixels(img: &ImageItem, layer: usize, at: &[(i32, i32)], (ink, opaque): (bool, bool)) -> Vec<Px> {
    let (w, h) = (img.width() as i32, img.height() as i32);
    at.iter()
        .filter(|&&(x, y)| x >= 0 && y >= 0 && x < w && y < h)
        .filter(|&&(x, y)| {
            let (i, o) = state_at(img, layer, x as usize, y as usize);
            if img.outline { i != ink } else { (i && o, o) != (ink && opaque, opaque) }
        })
        .map(|&(x, y)| Px { x: x as u16, y: y as u16, ink, opaque })
        .collect()
}

/// The transforms of the selection (or the whole layer without one).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transform {
    FlipH,
    FlipV,
    Rotate,
    Clear,
    /// Move by (dx, dy).
    Shift(i32, i32),
    /// Scroll by (dx, dy) with wrap: what leaves one side comes back on
    /// the other.
    Wrap(i32, i32),
}

impl Transform {
    pub fn label(self) -> &'static str {
        match self {
            Transform::FlipH => "Flip horizontally",
            Transform::FlipV => "Flip vertically",
            Transform::Rotate => "Rotate 90°",
            Transform::Clear => "Delete the selection",
            Transform::Shift(..) => "Move the selection",
            Transform::Wrap(..) => "Shift with wrap",
        }
    }
}

/// The layer after a transform of region `r`; None when it cannot (a
/// rotation of a region that is not square).
pub fn transformed(img: &ImageItem, layer: usize, r: Sel, t: Transform) -> Option<Sprite> {
    let src = &img.layers[layer].sprite;
    let mut out = src.clone();
    let clear = value_of(img, secondary(img, layer));
    let put = |s: &mut Sprite, x: usize, y: usize, (ink, opaque): (bool, bool)| {
        s.set_pixel(x, y, ink && opaque);
        if s.mask.is_some() || !opaque {
            s.set_opaque(x, y, opaque);
        }
    };
    let get = |x: usize, y: usize| (src.pixel(x, y), src.opaque(x, y));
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
        Transform::Clear => {
            for y in r.y..r.y + r.h {
                for x in r.x..r.x + r.w {
                    put(&mut out, x, y, clear);
                }
            }
        }
        Transform::Wrap(dx, dy) => {
            let reg = zx_assets::pixel::Region { x: r.x, y: r.y, w: r.w, h: r.h };
            return zx_assets::pixel::transformed(src, reg, zx_assets::pixel::Transform::Wrap(dx, dy), clear);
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
    }
    Some(out)
}

/// Apply a transform to the selected image as one undo step (the
/// selection moves with a shift).
pub fn transform(st: &mut CanvasState, s: &mut Session, t: Transform) {
    let Some((img, layer, plane)) = view(s) else { return };
    if img.mirror_of.is_some() {
        s.note(Status::Warn, format!("{} is a mirror: edit {}", img.name, img.mirror_of.as_deref().unwrap_or("its source")));
        return;
    }
    let r = st.selection.unwrap_or(Sel { x: 0, y: 0, w: img.width(), h: img.height() });
    let Some(new) = transformed(&img, layer, r, t) else {
        s.note(Status::Warn, "Rotate needs a square selection (or a square image)");
        return;
    };
    let px = layer_change(&img, layer, &new);
    if !px.is_empty() {
        s.apply(t.label(), Op::Paint { item: img.name.clone(), plane, pixels: px });
    }
    if let (Transform::Shift(dx, dy), Some(sel)) = (t, st.selection) {
        let x = (sel.x as i32 + dx).clamp(0, img.width() as i32 - 1) as usize;
        let y = (sel.y as i32 + dy).clamp(0, img.height() as i32 - 1) as usize;
        st.selection = Some(Sel { x, y, w: sel.w.min(img.width() - x), h: sel.h.min(img.height() - y) });
    }
}

/// Copy the selection (or the whole layer) to the canvas's clipboard.
fn copy(st: &mut CanvasState, s: &Session) -> bool {
    let Some((img, layer, _)) = view(s) else { return false };
    let r = st.selection.unwrap_or(Sel { x: 0, y: 0, w: img.width(), h: img.height() });
    st.clipboard = Some(zx_assets::model::crop(&img.layers[layer].sprite, r.x, r.y, r.w, r.h));
    true
}

/// Paste the clipboard at the selection's corner (or the top left), as
/// one step; the pasted pixels become the selection.
fn paste(st: &mut CanvasState, s: &mut Session) {
    let (Some(clip), Some((img, layer, plane))) = (st.clipboard.clone(), view(s)) else { return };
    if img.mirror_of.is_some() {
        return;
    }
    let (ox, oy) = st.selection.map_or((0, 0), |r| (r.x, r.y));
    let mut new = img.layers[layer].sprite.clone();
    for y in 0..clip.height {
        for x in 0..clip.width {
            let (nx, ny) = (ox + x, oy + y);
            if nx < new.width && ny < new.height {
                let (ink, opaque) = (clip.pixel(x, y), clip.opaque(x, y));
                new.set_pixel(nx, ny, ink && opaque);
                if new.mask.is_some() || !opaque {
                    new.set_opaque(nx, ny, opaque);
                }
            }
        }
    }
    let px = layer_change(&img, layer, &new);
    s.apply("Paste", Op::Paint { item: img.name.clone(), plane, pixels: px });
    st.selection = Some(Sel { x: ox, y: oy, w: clip.width.min(img.width() - ox), h: clip.height.min(img.height() - oy) });
}

/// The graphics editors' keys for the Keys tab (UX.md §12.11: single
/// letters act only in the canvas). Keep in step with [`keys`], the
/// host's (`Host::toolbar`) and the Animation editor's.
pub const KEYS: &[(&str, &str)] = &[
    ("B E G L U I M V H A", "Pencil, eraser, fill, line, rectangle, pick colour, select, move, hand, cell colours"),
    ("X", "Swap ink and paper"),
    ("Right button", "Paint with the other colour; middle click or Alt+click picks"),
    ("Space + drag, middle drag", "Pan"),
    ("Wheel, + / −", "Zoom round the pointer"),
    ("K", "Clash overlay on / off"),
    ("C", "Snap to colour cells on / off"),
    ("T / Shift+T", "Next machine target / compare machines side by side"),
    ("Ctrl+'", "Next grid (cells, pixels and cells, tiles, off)"),
    ("Shift+O", "Onion skin on / off"),
    ("Shift+H / Shift+V", "Mirror the selection (or the image) left-right / top-bottom"),
    ("Arrows / Shift+arrows", "Move the selection a pixel / a cell"),
    ("Ctrl+arrows", "Shift the selection (or the image) a pixel with wrap"),
    ("A", "Colour tool: INK, PAPER, BRIGHT, FLASH per colour cell"),
    ("Ctrl+A / Ctrl+D", "Select all / none"),
    ("Ctrl+C / X / V", "Copy, cut, paste (at the selection's corner; the pasted pixels become the selection)"),
    ("Delete", "Clear the selection"),
    ("Ctrl+Z / Ctrl+Y, Ctrl+Shift+Z", "Undo / redo (named steps; the History lists them)"),
    ("Ctrl+S", "Save the file (and its assembler export)"),
    (", / .", "Animation: previous / next frame"),
    ("Enter", "Animation: play / pause"),
    ("Insert / Shift+N", "Animation: a new frame after this one (a copy, shown next)"),
];

/// The canvas's keys, while it has them (call before drawing).
pub fn keys(ctx: &egui::Context, st: &mut CanvasState, s: &mut Session) {
    if !has_keys(ctx, st) {
        return;
    }
    use egui::{Key as K, Modifiers as M};
    let target = s.target;
    let pressed = |m: M, k: K| ctx.input_mut(|i| i.consume_key(m, k));
    // The most specific first: egui ignores extra Shift and Alt.
    if pressed(M::SHIFT, K::H) {
        transform(st, s, Transform::FlipH);
    }
    if pressed(M::SHIFT, K::V) {
        transform(st, s, Transform::FlipV);
    }
    if pressed(M::SHIFT, K::O) {
        st.view.onion = !st.view.onion;
    }
    for (k, dx, dy) in [(K::ArrowLeft, -1, 0), (K::ArrowRight, 1, 0), (K::ArrowUp, 0, -1), (K::ArrowDown, 0, 1)] {
        if pressed(M::COMMAND, k) {
            transform(st, s, Transform::Wrap(dx, dy));
        }
    }
    if st.selection.is_some() {
        for (k, dx, dy) in [(K::ArrowLeft, -1, 0), (K::ArrowRight, 1, 0), (K::ArrowUp, 0, -1), (K::ArrowDown, 0, 1)] {
            if pressed(M::SHIFT, k) {
                transform(st, s, Transform::Shift(dx * 8, dy * 8));
            }
            if pressed(M::NONE, k) {
                transform(st, s, Transform::Shift(dx, dy));
            }
        }
    }
    if pressed(M::COMMAND, K::Quote) {
        st.view.grid = st.view.grid.next();
    }
    if pressed(M::COMMAND, K::A) {
        st.selection = view(s).map(|(i, ..)| Sel { x: 0, y: 0, w: i.width(), h: i.height() });
    }
    if pressed(M::COMMAND, K::D) {
        st.selection = None;
    }
    for t in Tool::ALL {
        if pressed(M::NONE, t.key()) {
            st.tool = t;
        }
    }
    if pressed(M::NONE, K::X) {
        st.paint = match st.paint {
            Paint::Ink => Paint::Paper,
            Paint::Paper => Paint::Ink,
            Paint::Clear => Paint::Ink,
        };
    }
    if pressed(M::NONE, K::K) {
        st.view.clash = !st.view.clash;
    }
    if pressed(M::NONE, K::C) {
        st.view.snap = !st.view.snap;
    }
    if pressed(M::NONE, K::T) {
        let i = Target::ALL.iter().position(|&t| t == target).unwrap_or(0);
        s.target = Target::ALL[(i + 1) % Target::ALL.len()];
        s.note(Status::Info, format!("Target: {}", s.target.label()));
    }
    if pressed(M::NONE, K::Plus) || pressed(M::NONE, K::Equals) {
        st.zoom_step(1);
    }
    if pressed(M::NONE, K::Minus) {
        st.zoom_step(-1);
    }
    if st.selection.is_some() && (pressed(M::NONE, K::Delete) || pressed(M::NONE, K::Backspace)) {
        transform(st, s, Transform::Clear);
    }
    // Copy, cut and paste: egui turns the keys into events.
    let (mut c, mut x, mut v) = (false, false, false);
    ctx.input_mut(|i| {
        i.events.retain(|e| match e {
            egui::Event::Copy => {
                c = true;
                false
            }
            egui::Event::Cut => {
                x = true;
                false
            }
            egui::Event::Paste(_) => {
                v = true;
                false
            }
            _ => true,
        })
    });
    c |= pressed(M::COMMAND, K::C);
    x |= pressed(M::COMMAND, K::X);
    v |= pressed(M::COMMAND, K::V);
    if c && copy(st, s) {
        s.note(Status::Info, "Copied");
    }
    if x && copy(st, s) {
        transform(st, s, Transform::Clear);
    }
    if v {
        paste(st, s);
    }
}

/// The canvas's id (one canvas at a time).
pub fn canvas_id() -> egui::Id {
    egui::Id::unique("gfx-canvas")
}

/// The canvas has the keys: focused, or hovered while no other widget
/// (a text field) is.
pub fn has_keys(ctx: &egui::Context, st: &CanvasState) -> bool {
    st.focused && !ctx.memory(|m| m.focused().is_some_and(|f| f != canvas_id()))
}

/// The view controls in the host's toolbar: zoom, fit, 1:1, grid, onion
/// skin, clash overlay, colours, hotspot.
pub fn view_controls(ui: &mut egui::Ui, st: &mut CanvasState, target: Target) {
    let v = &mut st.view;
    egui::ComboBox::from_id_salt("gfx-zoom").selected_text(format!("×{}", v.zoom as u32)).width(54.0).show_ui(ui, |ui| {
        for z in ZOOMS {
            ui.selectable_value(&mut v.zoom, z, format!("×{}", z as u32));
        }
    })
    .response
    .on_hover_text("Zoom (integer steps; the wheel zooms round the pointer, + and −)");
    if ui.button("Fit").on_hover_text("The largest zoom that shows the whole image").clicked() {
        st.fit_pending = true;
    }
    if ui.button("1:1").on_hover_text("One screen pixel a Spectrum pixel").clicked() {
        st.view.zoom = 1.0;
        st.view.pan = Vec2::ZERO;
    }
    let v = &mut st.view;
    if ui.button(v.grid.label(target)).on_hover_text("The grid cycle: off, colour cells, pixels and cells, tiles (Ctrl+')").clicked() {
        v.grid = v.grid.next();
    }
    ui.toggle_value(&mut v.onion, "Onion").on_hover_text("The frames before (sky) and after (orange), lined up by the hotspot (Shift+O)");
    if v.onion {
        ui.add(egui::DragValue::new(&mut v.onion_depth).range(1..=3).suffix(" deep")).on_hover_text("Frames each side");
        ui.add(egui::Slider::new(&mut v.onion_opacity, 0.15..=1.0).show_value(false)).on_hover_text("The onion skin's opacity");
    }
    ui.toggle_value(&mut v.clash, "▣ Clash").on_hover_text("Hatch every colour cell that needs more colours than the target allows (K)");
    ui.toggle_value(&mut v.colours, "Colours").on_hover_text("As the target machine shows it (else black ink on grey paper, transparent checkered)");
    ui.toggle_value(&mut v.geometry, "Hot/box").on_hover_text("The hotspot (red cross) and the hitbox (green)");
}

/// The tool strip: tools, paint, transforms.
/// The tool strip's width: two columns of buttons.
pub const TOOL_STRIP_W: f32 = 64.0;

pub fn tool_strip(ui: &mut egui::Ui, st: &mut CanvasState, s: &mut Session) {
    ui.spacing_mut().item_spacing = vec2(3.0, 3.0);
    let cell = vec2(((ui.available_width() - 3.0) / 2.0).floor(), 24.0);
    for pair in Tool::ALL.chunks(2) {
        ui.horizontal(|ui| {
            for &t in pair {
                let r = ui.add_sized(cell, egui::Button::selectable(st.tool == t, t.icon())).on_hover_text(t.name());
                if r.clicked() {
                    st.tool = t;
                }
            }
        });
    }
    ui.separator();
    // Transparent paint: images without an outline mask, masked tiles.
    let is_image = matches!(s.selected_item(), Some(Item::Image(_)));
    let has_mask = view(s).is_some_and(|(i, layer, _)| !i.outline && (is_image || i.layers[layer].sprite.mask.is_some()));
    let paints: Vec<Paint> = [Paint::Ink, Paint::Paper, Paint::Clear].into_iter().filter(|&p| p != Paint::Clear || has_mask).collect();
    for pair in paints.chunks(2) {
        ui.horizontal(|ui| {
            for &p in pair {
                let glyph = &p.label()[..p.label().find(' ').unwrap_or(1)];
                let tip = match p {
                    Paint::Ink => "The left button paints ink (X swaps with paper)",
                    Paint::Paper => "The left button paints paper (opaque, no ink)",
                    Paint::Clear => "The left button makes pixels transparent",
                };
                if ui.add_sized(cell, egui::Button::selectable(st.paint == p, glyph)).on_hover_text(tip).clicked() {
                    st.paint = p;
                }
            }
        });
    }
    ui.separator();
    let sel = if st.selection.is_some() { "the selection" } else { "the image" };
    let transforms = [(Transform::FlipH, "⬌", "Shift+H"), (Transform::FlipV, "⬍", "Shift+V"), (Transform::Rotate, "↻", "")];
    for pair in transforms.chunks(2) {
        ui.horizontal(|ui| {
            for &(t, icon, key) in pair {
                let tip = if key.is_empty() { format!("{} {sel}", t.label()) } else { format!("{} {sel} ({key})", t.label()) };
                if ui.add_sized(cell, egui::Button::new(icon)).on_hover_text(tip).clicked() {
                    transform(st, s, t);
                }
            }
        });
    }
    // Shift with wrap, a pixel each way.
    let wraps = [(Transform::Wrap(-1, 0), "←"), (Transform::Wrap(1, 0), "→"), (Transform::Wrap(0, -1), "↑"), (Transform::Wrap(0, 1), "↓")];
    for pair in wraps.chunks(2) {
        ui.horizontal(|ui| {
            for &(t, icon) in pair {
                if ui.add_sized(cell, egui::Button::new(icon)).on_hover_text(format!("Shift {sel} a pixel with wrap: what leaves one side comes back on the other (Ctrl+arrows)")).clicked() {
                    transform(st, s, t);
                }
            }
        });
    }
    if st.tool == Tool::Fill {
        ui.separator();
        ui.toggle_value(&mut st.fill_in_cell, "In cell").on_hover_text("The fill stays inside the colour cell it starts in (8×8, or the target's 8×2 / 8×1)");
    }
    if st.tool == Tool::Colour {
        ui.separator();
        colour_controls(ui, &mut st.attr);
    }
}

/// The colour tool's INK, PAPER, BRIGHT and FLASH (each can be kept as
/// the cell has it): two columns of swatches.
pub fn colour_controls(ui: &mut egui::Ui, a: &mut AttrPaint) {
    let w = ((ui.available_width() - 3.0) / 2.0).floor();
    for (label, v) in [("INK", &mut a.ink), ("PAPER", &mut a.paper)] {
        ui.label(egui::RichText::new(label).small());
        for pair in [[0u8, 1], [2, 3], [4, 5], [6, 7]] {
            ui.horizontal(|ui| {
                for c in pair {
                    let (r, p) = ui.allocate_painter(vec2(w, 14.0), Sense::click());
                    p.rect_filled(r.rect.shrink(1.0), 2.0, crate::ui::studio::zx_colour(c));
                    if *v == Some(c) {
                        p.rect_stroke(r.rect, 2.0, Stroke::new(2.0, theme::ACCENT_TEXT), StrokeKind::Inside);
                    }
                    let name = zx_gfx::palette::COLOUR_NAMES[c as usize];
                    let r = r.on_hover_text(format!("{label} {name} (click again: keep each cell's own)"));
                    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{label} {name}")));
                    if r.clicked() {
                        *v = if *v == Some(c) { None } else { Some(c) };
                    }
                }
            });
        }
        if v.is_none() {
            ui.label(egui::RichText::new("kept").small().color(theme::TEXT_WEAK));
        }
    }
    for (label, v) in [("BRIGHT", &mut a.bright), ("FLASH", &mut a.flash)] {
        let text = match v {
            Some(true) => format!("{label} on"),
            Some(false) => format!("{label} off"),
            None => format!("{label} kept"),
        };
        if ui.add_sized(vec2(ui.available_width(), 20.0), egui::Button::new(egui::RichText::new(text).small())).on_hover_text("Click: on, off, or kept as each cell has it").clicked() {
            *v = match v {
                None => Some(true),
                Some(true) => Some(false),
                Some(false) => None,
            };
        }
    }
}

/// The image's texture key and picture.
fn picture(s: &Session, img: &ImageItem, colours: bool) -> (u64, zx_gfx::Image, f32) {
    let (ink, paper) = (s.style.ink_or_default(), s.style.paper_or_default());
    // The layer too: a tile or glyph is a plane of its item (same name).
    let key = hash_of(&(s.version, &img.name, s.layer, colours, s.target.word(), s.vision.word(), ink, paper));
    let (pic, xscale) = if colours {
        let d = zx_assets::target::derive(img, s.target, ink, paper, 0);
        let hires = d.hires_ink.is_some();
        (d.render(), if hires { 0.5 } else { 1.0 })
    } else {
        (render::image(img, Look::editor(1)), 1.0)
    };
    let pic = if s.vision == zx_assets::cvd::Vision::Normal { pic } else { zx_assets::cvd::simulate(&pic, s.vision) };
    (key, pic, xscale)
}

/// Pixel rectangle on screen.
fn px_rect(origin: Pos2, z: f32, x: f32, y: f32) -> Rect {
    Rect::from_min_size(pos2(origin.x + x * z, origin.y + y * z), vec2(z, z))
}

/// Diagonal hatching inside a rectangle (never colour alone: the clash
/// overlay and compare views).
pub fn hatch(p: &egui::Painter, r: Rect, colour: Color32, gap: f32) {
    let p = p.with_clip_rect(r.intersect(p.clip_rect()));
    let stroke = Stroke::new(1.5, colour);
    let mut d = -r.height();
    while d < r.width() {
        p.line_segment([pos2(r.left() + d, r.bottom()), pos2(r.left() + d + r.height(), r.top())], stroke);
        d += gap;
    }
    p.rect_stroke(r, 0.0, Stroke::new(2.0, colour), StrokeKind::Inside);
}

/// The canvas for the selected item; `before` / `after`: onion skin
/// images, nearest first.
pub fn canvas(ui: &mut egui::Ui, st: &mut CanvasState, s: &mut Session, before: &[String], after: &[String]) {
    let Some(item) = s.selected_item().cloned() else {
        ui.centered_and_justified(|ui| ui.label("Nothing selected: pick an item in Properties"));
        return;
    };
    let Some((img, layer, plane)) = view(s) else {
        preview_item(ui, st, s, &item);
        return;
    };
    let status_h = ui.text_style_height(&egui::TextStyle::Small) + 8.0;
    let avail = ui.available_size() - vec2(0.0, status_h);
    let size = vec2(avail.x.max(120.0), avail.y.max(120.0));
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let resp = ui.interact(rect, canvas_id(), Sense::click_and_drag());
    st.rect = rect;
    let (w, h) = (img.width(), img.height());
    // Fit once the canvas has its size (not while the dock opens), and
    // again for an image of another size.
    if st.fitted != (w, h) {
        st.fit_pending = true;
    }
    if st.fit_pending && rect.height() > 140.0 {
        st.fit_pending = false;
        st.fitted = (w, h);
        let room = rect.size() - vec2(2.0, 2.0) * FIT_MARGIN;
        let fit = ZOOMS.iter().rev().find(|&&z| w as f32 * z <= room.x && h as f32 * z <= room.y).copied().unwrap_or(1.0);
        st.view.zoom = fit;
        st.view.pan = Vec2::ZERO;
    }
    let z = st.view.zoom;
    let origin_of = |pan: Vec2, z: f32| (rect.center() - vec2(w as f32 * z, h as f32 * z) / 2.0 + pan).round();
    let mut origin = origin_of(st.view.pan, z);

    // Focus: clicking gives the canvas the keys; arrows stay in it.
    if resp.clicked() || resp.drag_started() || resp.secondary_clicked() {
        resp.request_focus();
    }
    if resp.has_focus() {
        ui.memory_mut(|m| m.set_focus_lock_filter(resp.id, egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, ..Default::default() }));
    }
    st.focused = resp.has_focus() || (resp.hovered() && ui.memory(|m| m.focused().is_none()));

    // Zoom round the pointer with the wheel.
    if resp.hovered() {
        let wheel = ui.input(|i| i.events.iter().map(|e| if let egui::Event::MouseWheel { delta, .. } = e { delta.y } else { 0.0 }).sum::<f32>());
        if wheel != 0.0
            && let Some(p) = resp.hover_pos()
        {
            let before = st.view.zoom;
            st.zoom_step(if wheel > 0.0 { 1 } else { -1 });
            let after = st.view.zoom;
            if after != before {
                let o_new = p - (p - origin) * (after / before);
                st.view.pan = o_new - (rect.center() - vec2(w as f32 * after, h as f32 * after) / 2.0);
                origin = origin_of(st.view.pan, after);
            }
        }
    }
    let z = st.view.zoom;
    let to_px = |p: Pos2| (((p.x - origin.x) / z).floor() as i32, ((p.y - origin.y) / z).floor() as i32);
    st.hover = resp.hover_pos().map(to_px);

    // Input.
    let (primary, secondary, middle, alt, shift, space) = ui.input(|i| {
        (i.pointer.primary_down(), i.pointer.secondary_down(), i.pointer.middle_down(), i.modifiers.alt, i.modifiers.shift, i.key_down(egui::Key::Space))
    });
    let pos = ui.input(|i| i.pointer.interact_pos()).map(to_px);
    let editable = img.mirror_of.is_none();
    let panning = st.tool == Tool::Hand || middle || (space && st.focused);
    if panning && resp.dragged() {
        st.view.pan += resp.drag_delta();
    } else if resp.clicked_by(egui::PointerButton::Middle) || (alt && resp.clicked()) {
        pick(st, &img, layer, pos);
    } else if editable {
        tool_input(st, s, &img, (layer, plane), &resp, (primary, secondary, shift), pos);
    }
    if !primary && !secondary {
        if st.stroke.take().is_some() {
            s.end_stroke();
        }
        st.last_px = None;
        st.last_cell = None;
    }

    // The picture: what the session holds now (the tools above may have
    // changed it).
    let img = view(s).map(|v| v.0).unwrap_or(img);
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 0.0, theme::BG_FIELD);
    let colours = st.view.colours;
    let (key, pic, xscale) = picture(s, &img, colours);
    let tex = st.tex.get(ui.ctx(), "gfx-canvas", key, || pic.clone());
    let pic_rect = Rect::from_min_size(origin, vec2(pic.width as f32 * z * xscale, pic.height as f32 * z));
    p.image(tex.id(), pic_rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
    let img_rect = Rect::from_min_size(origin, vec2(w as f32 * z, h as f32 * z));
    p.rect_stroke(img_rect.expand(1.0), 0.0, Stroke::new(1.0, theme::LINE), StrokeKind::Outside);

    // Reference images over it, at their opacity.
    if st.view.refs {
        for r in img.refs.iter().filter(|r| r.visible) {
            let Some(dir) = s.project() else { break };
            let path = dir.join(&r.path);
            let tex = st
                .refs
                .entry(path.clone())
                .or_insert_with(|| {
                    std::fs::read(&path).ok().and_then(|b| crate::imageio::decode(&b).ok()).map(|i| {
                        ui.ctx().load_texture(format!("gfx-ref-{}", r.path), crate::imageio::to_egui(&i), egui::TextureOptions::NEAREST)
                    })
                })
                .clone();
            if let Some(t) = tex {
                let rr = Rect::from_min_size(pos2(origin.x + r.x as f32 * z, origin.y + r.y as f32 * z), t.size_vec2() * z);
                p.image(t.id(), rr, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::from_white_alpha((r.opacity.min(100) as u32 * 255 / 100) as u8));
            }
        }
    }

    // The onion skin: sky before, orange after, fading with distance;
    // marked only where this frame has no ink, so it shows the movement.
    if st.view.onion {
        let depth = st.view.onion_depth.clamp(1, 3) as usize;
        let cur = img.flattened();
        let inked = |x: i32, y: i32| x >= 0 && y >= 0 && (x as usize) < cur.width && (y as usize) < cur.height && cur.pixel(x as usize, y as usize);
        for (names, tint) in [(before, theme::SKY), (after, theme::ORANGE)] {
            for (k, n) in names.iter().take(depth).enumerate() {
                let Some(o) = s.doc.image(n) else { continue };
                if o.name == img.name {
                    continue;
                }
                let a = st.view.onion_opacity * (1.0 - 0.3 * k as f32);
                let c = tint.gamma_multiply(a);
                let dx = img.geom.hot_x as i32 - o.geom.hot_x as i32;
                let dy = img.geom.hot_y as i32 - o.geom.hot_y as i32;
                let f = o.flattened();
                for y in 0..f.height {
                    for x in 0..f.width {
                        if f.pixel(x, y) && f.opaque(x, y) && !inked(x as i32 + dx, y as i32 + dy) {
                            let r = px_rect(origin, z, (x as i32 + dx) as f32, (y as i32 + dy) as f32).shrink(z * 0.22);
                            p.rect_filled(r, 0.0, c);
                        }
                    }
                }
            }
        }
    }

    grid(&p, st, s, origin, z, w, h);
    // Hotspot and hitbox: sprites only (not tiles, glyphs or screens).
    if st.view.geometry && matches!(item, Item::Image(_)) {
        geometry(&p, img.geom, origin, z);
    }

    // Clash overlay: hatched outlines, a count badge.
    if st.view.clash {
        let (ink, paper) = (s.style.ink_or_default(), s.style.paper_or_default());
        let key = hash_of(&(s.version, &img.name, s.layer, s.target.word(), ink, paper));
        if st.clash.0 != key {
            let (f, cells) = zx_assets::critique::clash(&img, s.target, ink, paper, 0);
            st.clash = (key, f, cells);
        }
        let mut hovered = None;
        for f in &st.clash.1 {
            if let Place::Cell { col, row, cell_h } = f.place {
                let r = Rect::from_min_size(pos2(origin.x + (col * 8) as f32 * z, origin.y + (row * cell_h) as f32 * z), vec2(8.0 * z, cell_h as f32 * z));
                hatch(&p, r, theme::ERROR, (z * 2.0).max(5.0));
                if resp.hover_pos().is_some_and(|q| r.contains(q)) {
                    hovered = Some(f.message.clone());
                }
            }
        }
        let n = st.clash.1.len();
        let badge = if n == 0 { format!("✔ no clash ({})", s.target.label()) } else { format!("▣ {n} clash cell{}", if n == 1 { "" } else { "s" }) };
        let colour = if n == 0 { theme::OK } else { theme::ERROR };
        let g = p.layout_no_wrap(badge, egui::FontId::proportional(12.0), colour);
        let br = Rect::from_min_size(rect.right_top() + vec2(-g.size().x - 14.0, 6.0), g.size() + vec2(8.0, 4.0));
        p.rect_filled(br, 4.0, theme::BG_STRIP);
        p.galley(br.min + vec2(4.0, 2.0), g, colour);
        if let Some(m) = hovered {
            resp.clone().on_hover_text_at_pointer(m);
        }
    }

    // What the checks panel points at.
    if let Some(place) = &s.highlight {
        let r = match *place {
            Place::Cell { col, row, cell_h } => Some(Rect::from_min_size(pos2(origin.x + (col * 8) as f32 * z, origin.y + (row * cell_h) as f32 * z), vec2(8.0 * z, cell_h as f32 * z))),
            Place::Pixel { x, y } => Some(px_rect(origin, z, x as f32, y as f32)),
            _ => None,
        };
        if let Some(r) = r {
            p.rect_stroke(r.expand(2.0), 2.0, Stroke::new(2.5, theme::YELLOW), StrokeKind::Outside);
        }
    }

    // The drag in progress, and the selection.
    let preview = |cells: &[(i32, i32)], c: Color32| {
        for &(x, y) in cells {
            if x >= 0 && y >= 0 && (x as usize) < w && (y as usize) < h {
                p.rect_filled(px_rect(origin, z, x as f32, y as f32).shrink(z * 0.15), 0.0, c);
            }
        }
    };
    match st.drag {
        Some(Drag::Line { from, to, .. }) => preview(&line(from, to), theme::ACCENT_TEXT.gamma_multiply(0.8)),
        Some(Drag::Shape { from, to, ellipse, .. }) => preview(&shape(from, to, ellipse), theme::ACCENT_TEXT.gamma_multiply(0.8)),
        Some(Drag::Move { from, to }) => {
            if let Some(sel) = st.selection {
                let (dx, dy) = (to.0 - from.0, to.1 - from.1);
                let src = &img.layers[layer].sprite;
                let mut moved = Vec::new();
                for y in sel.y..sel.y + sel.h {
                    for x in sel.x..sel.x + sel.w {
                        if src.pixel(x, y) && src.opaque(x, y) {
                            moved.push((x as i32 + dx, y as i32 + dy));
                        }
                    }
                }
                preview(&moved, theme::ACCENT_TEXT.gamma_multiply(0.8));
                let r = Rect::from_min_size(pos2(origin.x + (sel.x as i32 + dx) as f32 * z, origin.y + (sel.y as i32 + dy) as f32 * z), vec2(sel.w as f32 * z, sel.h as f32 * z));
                p.rect_stroke(r, 0.0, Stroke::new(1.5, theme::ACCENT_TEXT), StrokeKind::Outside);
            }
        }
        _ => {}
    }
    let shown_sel = match st.drag {
        Some(Drag::Select { from, to }) => Sel::from_corners(from, to, w, h).map(|r| if st.view.snap { r.snapped(s.target.cell_h().unwrap_or(8), w, h) } else { r }),
        _ => st.selection,
    };
    if let Some(r) = shown_sel {
        let rr = Rect::from_min_size(pos2(origin.x + r.x as f32 * z, origin.y + r.y as f32 * z), vec2(r.w as f32 * z, r.h as f32 * z));
        p.rect_stroke(rr, 0.0, Stroke::new(1.0, Color32::BLACK), StrokeKind::Outside);
        dashed(&p, rr, Color32::WHITE);
    }
    if st.focused {
        p.rect_stroke(rect, 0.0, Stroke::new(1.5, theme::ACCENT_TEXT.gamma_multiply(0.7)), StrokeKind::Inside);
    }
    if !editable {
        let g = p.layout_no_wrap(format!("Mirror of {}: edit {} (read-only here)", img.mirror_of.as_deref().unwrap_or("?"), img.mirror_of.as_deref().unwrap_or("?")), egui::FontId::proportional(12.0), theme::WARN);
        p.galley(rect.left_top() + vec2(8.0, 6.0), g, theme::WARN);
    }

    let label = format!("Canvas: {} {}×{} px, zoom ×{}, tool {}", img.name, w, h, z as u32, st.tool.name());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Canvas, editable, &label));
    status_line(ui, st, s, &img, shown_sel);
}

/// A dashed rectangle (the marquee).
fn dashed(p: &egui::Painter, r: Rect, c: Color32) {
    let corners = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()];
    for w in corners.windows(2) {
        let (a, b) = (w[0], w[1]);
        let len = (b - a).length();
        let dir = (b - a) / len.max(1.0);
        let mut t = 0.0;
        while t < len {
            p.line_segment([a + dir * t, a + dir * (t + 4.0).min(len)], Stroke::new(1.0, c));
            t += 8.0;
        }
    }
}

/// The eyedropper: what the pixel is becomes the left button's paint.
fn pick(st: &mut CanvasState, img: &ImageItem, layer: usize, pos: Option<(i32, i32)>) {
    let Some((x, y)) = pos else { return };
    if x < 0 || y < 0 || x as usize >= img.width() || y as usize >= img.height() {
        return;
    }
    let (ink, opaque) = state_at(img, layer, x as usize, y as usize);
    st.paint = if ink && opaque {
        Paint::Ink
    } else if opaque || img.outline {
        Paint::Paper
    } else {
        Paint::Clear
    };
}

/// The tools' mouse handling.
fn tool_input(st: &mut CanvasState, s: &mut Session, img: &ImageItem, (layer, plane): (usize, usize), resp: &egui::Response, (primary, right, shift): (bool, bool, bool), pos: Option<(i32, i32)>) {
    let (w, h) = (img.width() as i32, img.height() as i32);
    let inside = |(x, y): (i32, i32)| x >= 0 && y >= 0 && x < w && y < h;
    let value = |primary: bool| {
        let paint = if primary { st.paint } else { secondary(img, layer) };
        value_of(img, paint)
    };
    match st.tool {
        Tool::Pencil | Tool::Eraser => {
            if !resp.is_pointer_button_down_on() || !(primary || right) {
                return;
            }
            let Some(at) = pos else { return };
            if st.stroke.is_none() {
                if !inside(at) {
                    return;
                }
                let mut v = if st.tool == Tool::Eraser { value_of(img, secondary(img, layer)) } else { value(primary) };
                // K3's outline images: a stroke that starts on ink takes it off.
                if st.tool == Tool::Pencil && primary && img.outline && st.paint == Paint::Ink && img.layers[layer].sprite.pixel(at.0 as usize, at.1 as usize) {
                    v = (false, true);
                }
                st.stroke = Some(v);
            }
            let v = st.stroke.expect("stroke");
            let path = match st.last_px {
                Some(last) => line(last, at),
                None => vec![at],
            };
            st.last_px = Some(at);
            let cur = view(s).map(|v| v.0).unwrap_or_else(|| img.clone());
            let px = pixels(&cur, layer, &path, v);
            if !px.is_empty() {
                let label = if st.tool == Tool::Eraser { "Erase" } else { "Draw" };
                s.stroke(label, Op::Paint { item: img.name.clone(), plane, pixels: px });
            }
        }
        Tool::Fill => {
            let (clicked, prim) = (resp.clicked() || resp.secondary_clicked(), !resp.secondary_clicked());
            if clicked
                && let Some(at) = pos.filter(|&p| inside(p))
            {
                let v = value(prim);
                let cell_h = img.attrs.as_ref().map_or(s.target.cell_h().unwrap_or(8), |a| a.cell_h);
                let (cx, cy) = (at.0 / 8, at.1 / cell_h as i32);
                let region: Vec<(i32, i32)> = flood(img, layer, at.0 as usize, at.1 as usize)
                    .into_iter()
                    .map(|(x, y)| (x as i32, y as i32))
                    .filter(|&(x, y)| !st.fill_in_cell || (x / 8, y / cell_h as i32) == (cx, cy))
                    .collect();
                // In-cell fills keep to the pixels the start reaches inside it.
                let region = if st.fill_in_cell { connected(&region, at) } else { region };
                let px = pixels(img, layer, &region, v);
                if !px.is_empty() {
                    s.apply(if st.fill_in_cell { "Fill in the cell" } else { "Fill" }, Op::Paint { item: img.name.clone(), plane, pixels: px });
                }
            }
        }
        Tool::Pick => {
            if resp.clicked() {
                pick(st, img, layer, pos);
                st.tool = Tool::Pencil;
            }
        }
        Tool::Line | Tool::Rect | Tool::Select | Tool::Move => {
            let Some(at) = pos else { return };
            if resp.drag_started() {
                st.drag = Some(match st.tool {
                    Tool::Line => Drag::Line { from: at, to: at, primary },
                    Tool::Rect => Drag::Shape { from: at, to: at, primary, ellipse: shift },
                    Tool::Select => Drag::Select { from: at, to: at },
                    _ => {
                        if st.selection.is_none_or(|r| !r.contains(at.0, at.1)) {
                            // Without a selection, Move moves the whole image.
                            st.selection = Some(Sel { x: 0, y: 0, w: w as usize, h: h as usize });
                        }
                        Drag::Move { from: at, to: at }
                    }
                });
            }
            if let Some(d) = &mut st.drag {
                match d {
                    Drag::Line { to, .. } | Drag::Select { to, .. } | Drag::Move { to, .. } => *to = at,
                    Drag::Shape { to, ellipse, .. } => {
                        *to = at;
                        *ellipse = shift;
                    }
                }
            }
            if resp.drag_stopped()
                && let Some(d) = st.drag.take()
            {
                match d {
                    Drag::Line { from, to, primary } => {
                        let px = pixels(img, layer, &line(from, to), value(primary));
                        if !px.is_empty() {
                            s.apply("Line", Op::Paint { item: img.name.clone(), plane, pixels: px });
                        }
                    }
                    Drag::Shape { from, to, primary, ellipse } => {
                        let px = pixels(img, layer, &shape(from, to, ellipse), value(primary));
                        if !px.is_empty() {
                            s.apply(if ellipse { "Ellipse" } else { "Rectangle" }, Op::Paint { item: img.name.clone(), plane, pixels: px });
                        }
                    }
                    Drag::Select { from, to } => {
                        st.selection = Sel::from_corners(from, to, w as usize, h as usize).map(|r| if st.view.snap { r.snapped(s.target.cell_h().unwrap_or(8), w as usize, h as usize) } else { r });
                    }
                    Drag::Move { from, to } => {
                        let (dx, dy) = (to.0 - from.0, to.1 - from.1);
                        if (dx, dy) != (0, 0) {
                            transform(st, s, Transform::Shift(dx, dy));
                        }
                    }
                }
            } else if resp.clicked() && st.tool == Tool::Select {
                st.selection = None;
            }
        }
        Tool::Hand => {}
        Tool::Colour => {
            if !resp.is_pointer_button_down_on() || !(primary || right) {
                return;
            }
            let Some(at) = pos.filter(|&p| inside(p)) else { return };
            let cell_h = img.attrs.as_ref().map_or(s.target.cell_h().unwrap_or(8), |a| a.cell_h);
            let cell = (at.0 as usize / 8, at.1 as usize / cell_h);
            if right {
                // The right button takes the cell's colours.
                if let Some(v) = img.attrs.as_ref().and_then(|a| a.get(cell.0, cell.1)) {
                    st.attr = AttrPaint { ink: Some(v & 7), paper: Some((v >> 3) & 7), bright: Some(v & 0x40 != 0), flash: Some(v & 0x80 != 0) };
                }
                return;
            }
            if st.last_cell == Some(cell) {
                return;
            }
            st.last_cell = Some(cell);
            let fill = (s.style.paper_or_default() & 7) << 3 | (s.style.ink_or_default() & 7);
            match zx_assets::pixel::attr_op(&s.doc, &img.name, plane, &[cell], st.attr, cell_h, fill) {
                Ok(op) if op.is_empty() => {}
                Ok(op @ Op::Batch(_)) => {
                    s.apply("Add colour cells and colour", op);
                }
                Ok(op) => s.stroke("Colour", op),
                Err(e) => s.note(Status::Warn, e),
            }
        }
    }
}

/// The pixels of `region` 4-connected to `start`.
fn connected(region: &[(i32, i32)], start: (i32, i32)) -> Vec<(i32, i32)> {
    let set: std::collections::HashSet<(i32, i32)> = region.iter().copied().collect();
    let mut seen = std::collections::HashSet::new();
    let mut stack = vec![start];
    while let Some(p) = stack.pop() {
        if !set.contains(&p) || !seen.insert(p) {
            continue;
        }
        stack.extend([(p.0 - 1, p.1), (p.0 + 1, p.1), (p.0, p.1 - 1), (p.0, p.1 + 1)]);
    }
    let mut v: Vec<(i32, i32)> = seen.into_iter().collect();
    v.sort_unstable();
    v
}

/// Grid lines: colour cells (the target's cell height), pixels from ×6,
/// tiles.
fn grid(p: &egui::Painter, st: &CanvasState, s: &Session, origin: Pos2, z: f32, w: usize, h: usize) {
    let g = st.view.grid;
    if g == Grid::Off {
        return;
    }
    let at = |x: f32, y: f32| pos2(origin.x + x * z, origin.y + y * z);
    let pixel = Stroke::new(1.0, Color32::from_white_alpha(38));
    let cell = Stroke::new(1.0, theme::ACCENT_TEXT.gamma_multiply(0.5));
    let tile = Stroke::new(2.0, theme::YELLOW.gamma_multiply(0.7));
    if g == Grid::PixelsCells && z >= 6.0 {
        for x in 0..=w {
            p.line_segment([at(x as f32, 0.0), at(x as f32, h as f32)], pixel);
        }
        for y in 0..=h {
            p.line_segment([at(0.0, y as f32), at(w as f32, y as f32)], pixel);
        }
    }
    let (cw, ch) = match g {
        Grid::Tiles => s.style.tile.unwrap_or((16, 16)),
        _ => (8, s.target.cell_h().unwrap_or(8)),
    };
    let stroke = if g == Grid::Tiles { tile } else { cell };
    for x in (0..=w).step_by(cw.max(1)) {
        p.line_segment([at(x as f32, 0.0), at(x as f32, h as f32)], stroke);
    }
    for y in (0..=h).step_by(ch.max(1)) {
        p.line_segment([at(0.0, y as f32), at(w as f32, y as f32)], stroke);
    }
}

/// The hitbox (from the hotspot) and the hotspot's cross.
pub fn geometry(p: &egui::Painter, g: zx_gfx::anim::Geom, origin: Pos2, z: f32) {
    let at = |x: f32, y: f32| pos2(origin.x + x * z, origin.y + y * z);
    let (hx, hy) = (g.hot_x as f32, g.hot_y as f32);
    let b0 = at(hx + g.box_x as f32, hy + g.box_y as f32);
    let b1 = at(hx + g.box_x as f32 + g.box_w as f32, hy + g.box_y as f32 + g.box_h as f32);
    p.rect_stroke(Rect::from_two_pos(b0, b1), 0.0, Stroke::new(2.0, BOX), StrokeKind::Inside);
    let c = at(hx + 0.5, hy + 0.5);
    let r = (z * 0.9).max(5.0);
    let s = Stroke::new(2.0, HOT);
    p.line_segment([pos2(c.x - r, c.y), pos2(c.x + r, c.y)], s);
    p.line_segment([pos2(c.x, c.y - r), pos2(c.x, c.y + r)], s);
    p.circle_stroke(c, r * 0.55, s);
}

/// "x 37 y 12 · cell 4,1 · hot +3,−2 · ink 2 paper 7 bright · 16×16 px".
fn status_line(ui: &mut egui::Ui, st: &CanvasState, s: &Session, img: &ImageItem, sel: Option<Sel>) {
    let mut parts = Vec::new();
    let cell_h = s.target.cell_h().unwrap_or(8);
    if let Some((x, y)) = st.hover.filter(|&(x, y)| x >= 0 && y >= 0 && (x as usize) < img.width() && (y as usize) < img.height()) {
        parts.push(format!("x {x} y {y}"));
        parts.push(format!("cell {},{}", x / 8, y / cell_h as i32));
        let (rx, ry) = (x - img.geom.hot_x as i32, y - img.geom.hot_y as i32);
        parts.push(format!("hot {rx:+},{ry:+}"));
        if let Some(a) = &img.attrs {
            let v = a.at(x as usize, y as usize);
            parts.push(format!("ink {} paper {}{}", v & 7, (v >> 3) & 7, if v & 64 != 0 { " bright" } else { "" }));
        }
        let layer = s.layer.min(img.layers.len() - 1);
        let (ink, opaque) = state_at(img, layer, x as usize, y as usize);
        parts.push(if ink && opaque { "ink" } else if opaque { "paper" } else { "transparent" }.to_string());
    }
    parts.push(format!("{}×{} px", img.width(), img.height()));
    if let Some(r) = sel {
        parts.push(format!("selection {}×{} px ({}×{} cells{})", r.w, r.h, r.w.div_ceil(8), r.h.div_ceil(cell_h), if st.view.snap { ", snapped" } else { "" }));
    }
    if img.layers.len() > 1 {
        parts.push(format!("layer {}", img.layers[s.layer.min(img.layers.len() - 1)].name));
    }
    parts.push(format!("×{}", st.view.zoom as u32));
    ui.label(egui::RichText::new(parts.join(" · ")).small().color(theme::TEXT_WEAK));
}

/// Items without an editor yet (tile sets, fonts, screens): a read-only
/// picture.
fn preview_item(ui: &mut egui::Ui, st: &mut CanvasState, s: &Session, it: &Item) {
    let look = if st.view.colours { Look::spectrum(1, s.style.ink_or_default(), s.style.paper_or_default()) } else { Look::editor(1) };
    let key = hash_of(&(s.version, it.name(), st.view.colours, s.vision.word()));
    let tex = st.tex.get(ui.ctx(), "gfx-canvas", key, || {
        let pic = render::item(&s.doc, it, look);
        if s.vision == zx_assets::cvd::Vision::Normal { pic } else { zx_assets::cvd::simulate(&pic, s.vision) }
    });
    ui.label(theme::status_text(Status::Info, format!("{} {}: shown read-only (this kind has no pixels to paint)", it.kind().title(), it.name())));
    let z = st.view.zoom.min(8.0);
    egui::ScrollArea::both().id_salt("gfx-preview").show(ui, |ui| {
        ui.add(egui::Image::new((tex.id(), tex.size_vec2() * z)));
    });
}
