//! Typed operations on a [`Document`], each with an exact inverse: what
//! the editors' tools, their transforms and the AI's accepted proposals
//! all do (UX.md §12.15: "anything the AI did is something the user could
//! do by hand").

use crate::model::*;
use crate::target::Target;
use crate::undo::Undoable;

/// One pixel to set: its ink bit and whether it is opaque. A transparent
/// pixel has no ink (the text format cannot say otherwise, and ink there
/// would be ORed onto the background).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Px {
    pub x: u16,
    pub y: u16,
    pub ink: bool,
    pub opaque: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    /// Pixels of a plane of an item: an image's layer, a tile of a tile
    /// set (by index), a font's glyph (by index from `first`), a screen
    /// (plane 0). Opaque bits apply to images and tiles.
    Paint { item: String, plane: usize, pixels: Vec<Px> },
    /// Attribute cells (col, row, byte) of an image's plane, a tile, or a
    /// screen (plane = tile index for tile sets, else 0).
    Attrs { item: String, plane: usize, cells: Vec<(u16, u16, u8)> },
    /// Add an item, or replace the one of the same name. `at`: where a new
    /// item goes (None: after the last of its kind, else at the end).
    Put { item: Item, at: Option<usize> },
    Remove { name: String },
    /// Rename an item (steps, mirrors and frame tracks follow).
    Rename { from: String, to: String },
    /// Document settings.
    Meta { target: Option<Target>, export: Option<Export>, bank: Option<u8> },
    /// Several operations as one step.
    Batch(Vec<Op>),
    /// The whole document, swapped (a reload of a file changed on disk,
    /// such as an accepted AI change): its inverse swaps it back.
    Replace(Box<Document>),
}

impl Op {
    /// The items it changes (for history thumbnails and proposals).
    pub fn items(&self) -> Vec<String> {
        let mut v = Vec::new();
        self.collect(&mut v);
        v.dedup();
        v
    }

    fn collect(&self, v: &mut Vec<String>) {
        match self {
            Op::Paint { item, .. } | Op::Attrs { item, .. } => v.push(item.clone()),
            Op::Put { item, .. } => v.push(item.name().to_string()),
            Op::Remove { name } => v.push(name.clone()),
            Op::Rename { from, to } => {
                v.push(from.clone());
                v.push(to.clone());
            }
            Op::Meta { .. } => {}
            Op::Batch(ops) => ops.iter().for_each(|o| o.collect(v)),
            Op::Replace(d) => v.extend(d.items.iter().map(|i| i.name().to_string())),
        }
    }

    pub fn is_empty(&self) -> bool {
        match self {
            Op::Paint { pixels, .. } => pixels.is_empty(),
            Op::Attrs { cells, .. } => cells.is_empty(),
            Op::Batch(ops) => ops.iter().all(Op::is_empty),
            _ => false,
        }
    }
}

impl Undoable for Document {
    type Op = Op;

    fn apply_op(&mut self, op: &Op) -> Result<Op, String> {
        self.apply(op)
    }
}

impl Document {
    /// Apply an operation; returns its inverse. On error nothing changed.
    /// Mirrored images follow their sources.
    pub fn apply(&mut self, op: &Op) -> Result<Op, String> {
        let inv = self.apply_raw(op)?;
        self.refresh_mirrors();
        Ok(inv)
    }

    fn apply_raw(&mut self, op: &Op) -> Result<Op, String> {
        match op {
            Op::Paint { item, plane, pixels } => self.paint(item, *plane, pixels),
            Op::Attrs { item, plane, cells } => self.attrs(item, *plane, cells),
            Op::Put { item, at } => {
                if !valid_name(item.name()) {
                    return Err(format!("'{}': a name is letters, digits and _, not starting with a digit", item.name()));
                }
                check_item(item)?;
                match self.index_of(item.name()) {
                    Some(i) => {
                        let old = std::mem::replace(&mut self.items[i], item.clone());
                        Ok(Op::Put { item: old, at: None })
                    }
                    None => {
                        // By default after the last item of its kind (images
                        // stay before animations, as format 1 wants).
                        let after_kind = self.items.iter().rposition(|i| i.kind() == item.kind()).map(|i| i + 1);
                        let at = at.or(after_kind).unwrap_or(self.items.len()).min(self.items.len());
                        self.items.insert(at, item.clone());
                        Ok(Op::Remove { name: item.name().to_string() })
                    }
                }
            }
            Op::Remove { name } => {
                let i = self.index_of(name).ok_or_else(|| format!("no item {name}"))?;
                if self.is_used(name) {
                    return Err(format!("{name} is used (an animation shows it, or an image mirrors it): remove those first"));
                }
                let old = self.items.remove(i);
                Ok(Op::Put { item: old, at: Some(i) })
            }
            Op::Rename { from, to } => {
                self.rename(from, to)?;
                Ok(Op::Rename { from: to.clone(), to: from.clone() })
            }
            Op::Meta { target, export, bank } => {
                let inv = Op::Meta { target: self.target, export: self.export.clone(), bank: self.bank };
                self.target = *target;
                self.export = export.clone();
                self.bank = *bank;
                Ok(inv)
            }
            Op::Batch(ops) => {
                let mut inv = Vec::with_capacity(ops.len());
                for o in ops {
                    match self.apply_raw(o) {
                        Ok(i) => inv.push(i),
                        Err(e) => {
                            // Roll back what was applied.
                            for i in inv.iter().rev() {
                                let _ = self.apply_raw(i);
                            }
                            return Err(e);
                        }
                    }
                }
                inv.reverse();
                Ok(Op::Batch(inv))
            }
            Op::Replace(d) => Ok(Op::Replace(Box::new(std::mem::replace(self, (**d).clone())))),
        }
    }

    fn paint(&mut self, name: &str, plane: usize, pixels: &[Px]) -> Result<Op, String> {
        let it = self.get_mut(name).ok_or_else(|| format!("no item {name}"))?;
        // A plane without a mask that gets transparent pixels gains one:
        // its undo puts the whole item back (exactly as it was).
        let gains_mask = pixels.iter().any(|p| !p.opaque)
            && match &*it {
                Item::Image(img) => img.layers.get(plane).is_some_and(|l| l.sprite.mask.is_none()),
                Item::Tiles(t) => t.tiles.get(plane).is_some_and(|x| x.sprite.mask.is_none()),
                _ => false,
            };
        let snapshot = gains_mask.then(|| it.clone());
        let mut old = Vec::with_capacity(pixels.len());
        match it {
            Item::Image(img) => {
                if img.mirror_of.is_some() {
                    return Err(format!("{name} is a mirror: edit {}", img.mirror_of.as_deref().unwrap_or("its source")));
                }
                let (w, h) = (img.width(), img.height());
                let l = img.layers.get_mut(plane).ok_or_else(|| format!("{name} has no layer {plane}"))?;
                if let Some(p) = pixels.iter().find(|p| p.x as usize >= w || p.y as usize >= h) {
                    return Err(format!("{name}: pixel ({}, {}) is outside {w}x{h}", p.x, p.y));
                }
                for p in pixels {
                    let (x, y) = (p.x as usize, p.y as usize);
                    old.push(Px { x: p.x, y: p.y, ink: l.sprite.pixel(x, y), opaque: l.sprite.opaque(x, y) });
                    l.sprite.set_pixel(x, y, p.ink && p.opaque);
                    if l.sprite.mask.is_some() || !p.opaque {
                        l.sprite.set_opaque(x, y, p.opaque);
                    }
                }
                img.fix_outline();
            }
            Item::Tiles(t) => {
                let (w, h) = (t.w, t.h);
                let tile = t.tiles.get_mut(plane).ok_or_else(|| format!("{name} has no tile {plane}"))?;
                if let Some(p) = pixels.iter().find(|p| p.x as usize >= w || p.y as usize >= h) {
                    return Err(format!("{name}: pixel ({}, {}) is outside {w}x{h}", p.x, p.y));
                }
                for p in pixels {
                    let (x, y) = (p.x as usize, p.y as usize);
                    old.push(Px { x: p.x, y: p.y, ink: tile.sprite.pixel(x, y), opaque: tile.sprite.opaque(x, y) });
                    tile.sprite.set_pixel(x, y, p.ink && p.opaque);
                    if tile.sprite.mask.is_some() || !p.opaque {
                        tile.sprite.set_opaque(x, y, p.opaque);
                    }
                }
            }
            Item::Font(f) => {
                let g = f.font.glyphs.get_mut(plane).ok_or_else(|| format!("{name} has no glyph {plane}"))?;
                if let Some(p) = pixels.iter().find(|p| p.x >= 8 || p.y >= 8) {
                    return Err(format!("{name}: pixel ({}, {}) is outside 8x8", p.x, p.y));
                }
                for p in pixels {
                    let bit = 0x80 >> p.x;
                    let row = &mut g[p.y as usize];
                    old.push(Px { x: p.x, y: p.y, ink: *row & bit != 0, opaque: true });
                    if p.ink {
                        *row |= bit;
                    } else {
                        *row &= !bit;
                    }
                }
            }
            Item::Screen(s) => {
                let (w, h) = (s.bitmap.width, s.bitmap.height);
                if let Some(p) = pixels.iter().find(|p| p.x as usize >= w || p.y as usize >= h) {
                    return Err(format!("{name}: pixel ({}, {}) is outside {w}x{h}", p.x, p.y));
                }
                for p in pixels {
                    let (x, y) = (p.x as usize, p.y as usize);
                    old.push(Px { x: p.x, y: p.y, ink: s.bitmap.pixel(x, y), opaque: true });
                    s.bitmap.set_pixel(x, y, p.ink);
                }
            }
            _ => return Err(format!("{name}: a {} has no pixels to paint", it.kind().title())),
        }
        if let Some(before) = snapshot {
            return Ok(Op::Put { item: before, at: None });
        }
        // Undo restores in reverse order (a pixel painted twice).
        old.reverse();
        Ok(Op::Paint { item: name.to_string(), plane, pixels: old })
    }

    fn attrs(&mut self, name: &str, plane: usize, cells: &[(u16, u16, u8)]) -> Result<Op, String> {
        let it = self.get_mut(name).ok_or_else(|| format!("no item {name}"))?;
        let snapshot = matches!(&*it, Item::Tiles(t) if t.tiles.get(plane).is_some_and(|x| x.sprite.attrs.is_none())).then(|| it.clone());
        let mut old = Vec::with_capacity(cells.len());
        let (bytes, cols, rows): (&mut Vec<u8>, usize, usize) = match it {
            Item::Image(img) => {
                let a = img.attrs.as_mut().ok_or_else(|| format!("{name} has no attributes (add them first)"))?;
                (&mut a.bytes, a.cols, a.rows)
            }
            Item::Tiles(t) => {
                let tile = t.tiles.get_mut(plane).ok_or_else(|| format!("{name} has no tile {plane}"))?;
                let (c, r) = (tile.sprite.cell_columns(), tile.sprite.cell_rows());
                let a = tile.sprite.attrs.get_or_insert_with(|| vec![0x38; c * r]);
                (a, c, r)
            }
            Item::Screen(s) => {
                let (c, r) = (s.bitmap.stride(), s.bitmap.cell_rows());
                (&mut s.bitmap.attrs, c, r)
            }
            _ => return Err(format!("{name}: a {} has no attributes", it.kind().title())),
        };
        if let Some(c) = cells.iter().find(|c| c.0 as usize >= cols || c.1 as usize >= rows) {
            return Err(format!("{name}: cell ({}, {}) is outside {cols}x{rows}", c.0, c.1));
        }
        for &(c, r, v) in cells {
            let i = r as usize * cols + c as usize;
            old.push((c, r, bytes[i]));
            bytes[i] = v;
        }
        if let Some(before) = snapshot {
            return Ok(Op::Put { item: before, at: None });
        }
        old.reverse();
        Ok(Op::Attrs { item: name.to_string(), plane, cells: old })
    }
}

/// An item is well formed by itself (sizes, layers).
fn check_item(it: &Item) -> Result<(), String> {
    match it {
        Item::Image(i) => {
            if i.layers.is_empty() {
                return Err(format!("image {}: no layers", i.name));
            }
            if !(1..=MAX_W).contains(&i.width()) || !(1..=MAX_H).contains(&i.height()) {
                return Err(format!("image {}: {}x{} (1-{MAX_W} x 1-{MAX_H})", i.name, i.width(), i.height()));
            }
            if i.layers.iter().any(|l| l.sprite.width != i.width() || l.sprite.height != i.height()) {
                return Err(format!("image {}: layers of different sizes", i.name));
            }
            if ![2, 4, 8].contains(&i.shifts) {
                return Err(format!("image {}: shifts {} (2, 4 or 8)", i.name, i.shifts));
            }
        }
        Item::Anim(a) if ![50, 25, 17].contains(&a.fps) => {
            return Err(format!("anim {}: fps {} (50, 25 or 17)", a.name, a.fps));
        }
        _ => {}
    }
    Ok(())
}

/// Pixels that differ between two sprites of the same size (ink or
/// opaque), as the paint that turns `a` into `b`.
pub fn diff_pixels(a: &zx_gfx::Sprite, b: &zx_gfx::Sprite) -> Vec<Px> {
    let mut v = Vec::new();
    if a.width != b.width || a.height != b.height {
        return v;
    }
    for y in 0..a.height {
        for x in 0..a.width {
            let (ia, oa, ib, ob) = (a.pixel(x, y), a.opaque(x, y), b.pixel(x, y), b.opaque(x, y));
            if ia != ib || oa != ob {
                v.push(Px { x: x as u16, y: y as u16, ink: ib, opaque: ob });
            }
        }
    }
    v
}
