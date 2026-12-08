//! RGBA previews for the editors: screens with a cell grid and highlighted
//! (clashing / badly converted) cells, sprites, tile sets and maps.

use crate::convert::ErrorReport;
use crate::image::Image;
use crate::palette::{nearest_spectrum, PALETTE};
use crate::screen::{Attr, Screen, HEIGHT, WIDTH};
use crate::sprite::Sprite;
use crate::tiles::{TileMap, TileSet};

/// How to draw a screen preview.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScreenView {
    /// Output pixels per Spectrum pixel.
    pub scale: usize,
    pub flash_phase: bool,
    /// Draw the 8x8 cell grid in this colour (alpha-blended).
    pub grid: Option<[u8; 4]>,
    /// Blend highlighted cells with this colour.
    pub highlight: [u8; 4],
}

impl Default for ScreenView {
    fn default() -> Self {
        ScreenView { scale: 2, flash_phase: false, grid: Some([128, 128, 128, 96]), highlight: [255, 0, 255, 110] }
    }
}

/// Cell grid and highlight overlay on an already rendered picture with
/// `cell_h`-line cells (`highlight`: one flag per cell, row-major).
pub fn overlay(img: &Image, scale: usize, cell_h: usize, grid: Option<[u8; 4]>, highlight: Option<(&[bool], [u8; 4])>) -> Image {
    let s = scale.max(1);
    let mut out = img.scaled(s);
    let cols = img.width.div_ceil(8);
    if let Some((cells, colour)) = highlight {
        for y in 0..out.height {
            for x in 0..out.width {
                let c = (y / s / cell_h) * cols + x / s / 8;
                if cells.get(c).copied().unwrap_or(false) {
                    out.blend(x, y, colour);
                }
            }
        }
    }
    if let Some(g) = grid {
        for y in 0..out.height {
            for x in 0..out.width {
                if (x % (8 * s) == 0) || (y % (8 * s) == 0) {
                    out.blend(x, y, g);
                }
            }
        }
    }
    out
}

/// A screen with grid and highlighted cells (768 flags, or none).
pub fn screen(screen: &Screen, view: &ScreenView, highlight: Option<&[bool]>) -> Image {
    overlay(&screen.render(view.flash_phase), view.scale, 8, view.grid, highlight.map(|h| (h, view.highlight)))
}

/// Attribute clash in a picture meant for the standard screen (256x192, or
/// any multiple of 8): per 8x8 cell, true when its pixels' nearest Spectrum
/// colours cannot be shown with one attribute (more than two colours, or
/// two non-black colours of different brightness).
pub fn clash_cells(img: &Image) -> Vec<bool> {
    let (cols, rows) = (img.width.div_ceil(8), img.height.div_ceil(8));
    let mut out = Vec::with_capacity(cols * rows);
    let mut cache = std::collections::HashMap::new();
    for cy in 0..rows {
        for cx in 0..cols {
            let mut seen = [false; 16];
            for y in cy * 8..(cy * 8 + 8).min(img.height) {
                for x in cx * 8..(cx * 8 + 8).min(img.width) {
                    let c = img.rgb(x, y);
                    let i = *cache.entry(c).or_insert_with(|| nearest_spectrum(c));
                    seen[i as usize] = true;
                }
            }
            let colours: Vec<usize> = (0..16).filter(|&i| seen[i]).collect();
            let normal = colours.iter().any(|&i| i > 0 && i < 8);
            let bright = colours.iter().any(|&i| i > 8);
            out.push(colours.len() > 2 || (normal && bright));
        }
    }
    out
}

/// Cells whose conversion error ([`ErrorReport::cells`]) exceeds `threshold`.
pub fn error_cells(report: &ErrorReport, threshold: f32) -> Vec<bool> {
    report.cells.iter().map(|&e| e > threshold).collect()
}

/// How transparent sprite pixels are shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backdrop {
    /// Grey checkerboard of 4x4-pixel squares (in output pixels x scale).
    Checker,
    Colour([u8; 4]),
}

/// How to draw a sprite, tile or map.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpriteView {
    pub scale: usize,
    /// Colours used when the sprite has no attributes (or `attributes` is off).
    pub ink: [u8; 4],
    pub paper: [u8; 4],
    /// Use the sprite's attributes when it has them.
    pub attributes: bool,
    pub transparent: Backdrop,
    /// Cell grid colour.
    pub grid: Option<[u8; 4]>,
}

impl Default for SpriteView {
    fn default() -> Self {
        SpriteView {
            scale: 4,
            ink: [0, 0, 0, 255],
            paper: [0xD7, 0xD7, 0xD7, 255],
            attributes: true,
            transparent: Backdrop::Checker,
            grid: None,
        }
    }
}

fn rgba(c: [u8; 3]) -> [u8; 4] {
    [c[0], c[1], c[2], 255]
}

/// A sprite at 1:1 (no scale, no grid).
fn sprite_pixels(s: &Sprite, v: &SpriteView) -> Image {
    let mut img = Image::new(s.width, s.height);
    for y in 0..s.height {
        for x in 0..s.width {
            let c = if !s.opaque(x, y) {
                match v.transparent {
                    Backdrop::Colour(c) => c,
                    Backdrop::Checker => [0, 0, 0, 0],
                }
            } else {
                let (ink, paper) = match (v.attributes, s.attr_at(x, y)) {
                    (true, Some(a)) => {
                        let a = Attr(a);
                        (rgba(PALETTE[a.ink_index() as usize]), rgba(PALETTE[a.paper_index() as usize]))
                    }
                    _ => (v.ink, v.paper),
                };
                if s.pixel(x, y) { ink } else { paper }
            };
            img.set(x, y, c);
        }
    }
    img
}

fn finish(img: &Image, v: &SpriteView) -> Image {
    let s = v.scale.max(1);
    let mut out = img.scaled(s);
    if v.transparent == Backdrop::Checker {
        for y in 0..out.height {
            for x in 0..out.width {
                if out.get(x, y)[3] == 0 {
                    let light = ((x / (4 * s)) + (y / (4 * s))).is_multiple_of(2);
                    out.set(x, y, if light { [200, 200, 200, 255] } else { [150, 150, 150, 255] });
                }
            }
        }
    }
    if let Some(g) = v.grid {
        for y in 0..out.height {
            for x in 0..out.width {
                if x % (8 * s) == 0 || y % (8 * s) == 0 {
                    out.blend(x, y, g);
                }
            }
        }
    }
    out
}

/// A sprite (mask shown with the backdrop).
pub fn sprite(s: &Sprite, v: &SpriteView) -> Image {
    finish(&sprite_pixels(s, v), v)
}

/// Every tile in a grid `columns` wide with `spacing` pixels between tiles
/// (spacing shown with the backdrop colour or transparent).
pub fn tileset(t: &TileSet, columns: usize, spacing: usize, v: &SpriteView) -> Image {
    let cols = columns.max(1).min(t.tiles.len().max(1));
    let rows = t.tiles.len().div_ceil(cols).max(1);
    let (tw, th) = (t.tile_width + spacing, t.tile_height + spacing);
    let mut img = Image::new(cols * tw - spacing.min(cols * tw), rows * th - spacing.min(rows * th));
    for (i, tile) in t.tiles.iter().enumerate() {
        img.blit(&sprite_pixels(tile, v), (i % cols) * tw, (i / cols) * th);
    }
    let s = v.scale.max(1);
    let mut out = finish(&img, &SpriteView { grid: None, ..*v });
    if let Some(g) = v.grid {
        for (i, _) in t.tiles.iter().enumerate() {
            let (x0, y0) = ((i % cols) * tw * s, (i / cols) * th * s);
            for y in 0..t.tile_height * s {
                for x in 0..t.tile_width * s {
                    if x % (8 * s) == 0 || y % (8 * s) == 0 {
                        out.blend(x0 + x, y0 + y, g);
                    }
                }
            }
        }
    }
    out
}

/// A tile map drawn with its tiles; `grid` outlines tiles (not cells).
pub fn tilemap(m: &TileMap, t: &TileSet, v: &SpriteView) -> Image {
    let mut img = Image::new(m.width * t.tile_width, m.height * t.tile_height);
    for ty in 0..m.height {
        for tx in 0..m.width {
            if let Some(tile) = t.resolve(m.get(tx, ty)) {
                img.blit(&sprite_pixels(&tile, v), tx * t.tile_width, ty * t.tile_height);
            }
        }
    }
    let s = v.scale.max(1);
    let mut out = finish(&img, &SpriteView { grid: None, ..*v });
    if let Some(g) = v.grid {
        for y in 0..out.height {
            for x in 0..out.width {
                if x % (t.tile_width * s) == 0 || y % (t.tile_height * s) == 0 {
                    out.blend(x, y, g);
                }
            }
        }
    }
    out
}

/// Side by side: source (resampled to 256x192 by the caller) and result.
pub fn compare(a: &Image, b: &Image, scale: usize) -> Image {
    let s = scale.max(1);
    let mut out = Image::filled((WIDTH * 2 + 8) * s, HEIGHT * s, [40, 40, 40, 255]);
    out.blit(&a.scaled(s), 0, 0);
    out.blit(&b.scaled(s), (WIDTH + 8) * s, 0);
    out
}
