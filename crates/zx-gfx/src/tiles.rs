//! Tile sets and tile maps: cut a picture into tiles and keep the unique ones.

use crate::convert::{convert_bitmap, ConvertOptions};
use crate::image::Image;
use crate::palette::PALETTE;
use crate::resample::Fit;
use crate::screen::{Attr, Bitmap, Screen};
use crate::sprite::Sprite;
use crate::Error;
use std::collections::HashMap;

/// Which mirrored versions of a tile count as the same tile.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Hash)]
pub enum Mirroring {
    #[default]
    None,
    Horizontal,
    Vertical,
    /// Horizontal, vertical and both (= rotated 180°).
    Both,
}

/// Tiles of one size (multiples of 8), each with attributes and no mask.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct TileSet {
    pub tile_width: usize,
    pub tile_height: usize,
    pub tiles: Vec<Sprite>,
}

/// A map cell: a tile, drawn mirrored as flagged.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct TileRef {
    pub index: u16,
    pub flip_h: bool,
    pub flip_v: bool,
}

/// `width` x `height` tiles, row-major.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct TileMap {
    pub width: usize,
    pub height: usize,
    pub cells: Vec<TileRef>,
}

/// The same picture, one canonical encoding: in each 8x8 cell, a cell of one
/// colour has a clear bitmap with that colour as paper (ink = paper, no
/// FLASH, no BRIGHT for black); a two-colour cell has the lower palette
/// index as ink.
fn canonical(t: &Sprite) -> Sprite {
    let mut s = t.clone();
    let Some(attrs) = s.attrs.as_mut() else { return s };
    let stride = s.width / 8;
    for cy in 0..s.height / 8 {
        for cx in 0..stride {
            let a = Attr(attrs[cy * stride + cx]);
            let rows: Vec<usize> = (0..8).map(|y| (cy * 8 + y) * stride + cx).collect();
            let all0 = rows.iter().all(|&i| s.data[i] == 0);
            let all1 = rows.iter().all(|&i| s.data[i] == 0xFF);
            let same = PALETTE[a.ink_index() as usize] == PALETTE[a.paper_index() as usize];
            let solid = if all0 || same {
                Some(a.paper_index())
            } else if all1 {
                Some(a.ink_index())
            } else {
                None
            };
            match solid {
                Some(c) => {
                    let c = if c == 8 { 0 } else { c };
                    attrs[cy * stride + cx] = Attr::new(c & 7, c & 7, c >= 8, false).0;
                    for &i in &rows {
                        s.data[i] = 0;
                    }
                }
                None if a.ink() > a.paper() => {
                    attrs[cy * stride + cx] = Attr::new(a.paper(), a.ink(), a.bright(), a.flash()).0;
                    for &i in &rows {
                        s.data[i] = !s.data[i];
                    }
                }
                None => {}
            }
        }
    }
    s
}

fn key(s: &Sprite) -> Vec<u8> {
    let mut k = s.data.clone();
    if let Some(a) = &s.attrs {
        k.extend_from_slice(a);
    }
    k
}

impl TileSet {
    /// Cut a bitmap (8x8 cells; size a multiple of the tile size) into
    /// tiles, keeping one copy of each. With `visual`, tiles that look the
    /// same are the same whatever their bits (ink/paper swapped, unused
    /// ink colour...) and the stored tiles are in the canonical encoding;
    /// otherwise bits and attributes must match exactly.
    pub fn from_bitmap(
        bm: &Bitmap,
        tile_width: usize,
        tile_height: usize,
        mirroring: Mirroring,
        visual: bool,
    ) -> Result<(TileSet, TileMap), Error> {
        if tile_width == 0 || tile_height == 0 || !tile_width.is_multiple_of(8) || !tile_height.is_multiple_of(8) {
            return Err(Error::Invalid(format!("tile size {tile_width}x{tile_height} is not a multiple of 8")));
        }
        if bm.cell_height != 8 || !bm.width.is_multiple_of(tile_width) || !bm.height.is_multiple_of(tile_height) {
            return Err(Error::Invalid(format!(
                "a {}x{} bitmap (8x{} cells) does not divide into {tile_width}x{tile_height} tiles",
                bm.width, bm.height, bm.cell_height
            )));
        }
        let (mw, mh) = (bm.width / tile_width, bm.height / tile_height);
        let mut set = TileSet { tile_width, tile_height, tiles: vec![] };
        let mut map = TileMap { width: mw, height: mh, cells: Vec::with_capacity(mw * mh) };
        let mut known: HashMap<Vec<u8>, TileRef> = HashMap::new();
        let norm = |s: Sprite| if visual { canonical(&s) } else { s };
        for ty in 0..mh {
            for tx in 0..mw {
                let tile = norm(Sprite::from_bitmap(bm, tx * tile_width, ty * tile_height, tile_width, tile_height)?);
                let k = key(&tile);
                if let Some(r) = known.get(&k) {
                    map.cells.push(*r);
                    continue;
                }
                let index = set.tiles.len() as u16;
                let mut variants = vec![(false, false, tile.clone())];
                if matches!(mirroring, Mirroring::Horizontal | Mirroring::Both) {
                    variants.push((true, false, norm(tile.flip_h())));
                }
                if matches!(mirroring, Mirroring::Vertical | Mirroring::Both) {
                    variants.push((false, true, norm(tile.flip_v())));
                }
                if mirroring == Mirroring::Both {
                    variants.push((true, true, norm(tile.rotate_180())));
                }
                for (flip_h, flip_v, v) in variants {
                    known.entry(key(&v)).or_insert(TileRef { index, flip_h, flip_v });
                }
                map.cells.push(TileRef { index, flip_h: false, flip_v: false });
                set.tiles.push(tile);
            }
        }
        Ok((set, map))
    }

    /// Tiles of a screen.
    pub fn from_screen(
        screen: &Screen,
        tile_width: usize,
        tile_height: usize,
        mirroring: Mirroring,
    ) -> Result<(TileSet, TileMap), Error> {
        TileSet::from_bitmap(&screen.to_bitmap(), tile_width, tile_height, mirroring, true)
    }

    /// Tiles of an image at its own size (1 image pixel = 1 Spectrum pixel,
    /// padded with `opts.background` to whole tiles): converted with
    /// `opts` (choose `Dither::None` for pixel art), then cut.
    pub fn from_image(
        img: &Image,
        tile_width: usize,
        tile_height: usize,
        mirroring: Mirroring,
        opts: &ConvertOptions,
    ) -> Result<(TileSet, TileMap), Error> {
        if tile_width == 0 || tile_height == 0 || !tile_width.is_multiple_of(8) || !tile_height.is_multiple_of(8) {
            return Err(Error::Invalid(format!("tile size {tile_width}x{tile_height} is not a multiple of 8")));
        }
        let w = img.width.div_ceil(tile_width) * tile_width;
        let h = img.height.div_ceil(tile_height) * tile_height;
        let o = ConvertOptions { fit: Fit::Region { x: 0.0, y: 0.0, width: w as f32, height: h as f32 }, ..opts.clone() };
        let bm = convert_bitmap(img, w, h, &o).result;
        TileSet::from_bitmap(&bm, tile_width, tile_height, mirroring, true)
    }

    /// The tile a map cell shows (mirrored as flagged).
    pub fn resolve(&self, r: TileRef) -> Option<Sprite> {
        let t = self.tiles.get(r.index as usize)?;
        Some(match (r.flip_h, r.flip_v) {
            (false, false) => t.clone(),
            (true, false) => t.flip_h(),
            (false, true) => t.flip_v(),
            (true, true) => t.rotate_180(),
        })
    }
}

impl TileMap {
    pub fn get(&self, x: usize, y: usize) -> TileRef {
        self.cells[y * self.width + x]
    }

    /// Rebuild the picture from the tiles.
    pub fn to_bitmap(&self, tiles: &TileSet) -> Result<Bitmap, Error> {
        let (tw, th) = (tiles.tile_width, tiles.tile_height);
        let mut bm = Bitmap::new(self.width * tw, self.height * th, 8, Attr(0));
        let stride = bm.stride();
        for ty in 0..self.height {
            for tx in 0..self.width {
                let r = self.get(tx, ty);
                let t = tiles.resolve(r).ok_or_else(|| Error::Invalid(format!("tile {} does not exist", r.index)))?;
                for y in 0..th {
                    for b in 0..tw / 8 {
                        bm.bits[(ty * th + y) * stride + tx * tw / 8 + b] = t.data[y * t.stride() + b];
                    }
                }
                if let Some(a) = &t.attrs {
                    for cy in 0..th / 8 {
                        for cx in 0..tw / 8 {
                            bm.attrs[(ty * th / 8 + cy) * stride + tx * tw / 8 + cx] = a[cy * (tw / 8) + cx];
                        }
                    }
                }
            }
        }
        Ok(bm)
    }

    /// One byte per cell (tile index), row-major, for up to 256 tiles.
    pub fn to_bytes(&self) -> Result<Vec<u8>, Error> {
        self.cells
            .iter()
            .map(|r| {
                if r.index > 255 {
                    Err(Error::Invalid(format!("tile index {} does not fit a byte", r.index)))
                } else {
                    Ok(r.index as u8)
                }
            })
            .collect()
    }

    /// One byte per cell: bits 0-5 tile index (up to 64 tiles), bit 6
    /// horizontal mirror, bit 7 vertical mirror.
    pub fn to_bytes_with_flags(&self) -> Result<Vec<u8>, Error> {
        self.cells
            .iter()
            .map(|r| {
                if r.index > 63 {
                    Err(Error::Invalid(format!("tile index {} does not fit 6 bits", r.index)))
                } else {
                    Ok(r.index as u8 | (r.flip_h as u8) << 6 | (r.flip_v as u8) << 7)
                }
            })
            .collect()
    }
}
