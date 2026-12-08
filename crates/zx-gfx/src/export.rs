//! Export: raw bytes in the layouts Spectrum sprite routines use, and
//! Ferrite assembler source (`crates/z80-asm` syntax) for the same bytes.
//!
//! The assembler output of every function here assembles to exactly the
//! bytes of the matching `*_bytes` function.

use crate::font::Font;
use crate::screen::Screen;
use crate::sprite::Sprite;
use crate::tiles::{TileMap, TileSet};
use crate::Error;
use std::fmt::Write;

/// Order of a graphic's bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Hash)]
pub enum Order {
    /// Line by line from the top, each line's bytes left to right. The
    /// usual layout for routines that draw a line, then move down.
    #[default]
    RowMajor,
    /// Byte column by byte column (vertical strips 8 pixels wide) from the
    /// left, each top to bottom: for routines that draw a column with
    /// "INC H"-style line steps, then move right.
    ColumnMajor,
    /// 8x8 character cell by cell (8 bytes each, top line first), cells
    /// row by row: the UDG / font / tile order.
    Cells,
    /// Lines in screen-memory order, as if the graphic were at y = 0: within
    /// each 64-line third, line 0 of every character row, then line 1 of
    /// every row, ... (0, 8, 16, ..., 1, 9, ...). A whole-width graphic in
    /// this order can be copied to the screen with one LDIR per third.
    ScreenOrder,
    /// Line by line, even lines left to right, odd lines right to left
    /// (routines that walk the line with INC L, then DEC L back).
    Zigzag,
}

/// Where the mask goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Hash)]
pub enum MaskPlacement {
    /// No mask bytes.
    None,
    /// For each byte position: mask byte, graphic byte ("mask,data"). The
    /// classic masked-sprite layout: `LD A,(DE) : AND (HL) : INC DE : ...`.
    #[default]
    Interleaved,
    /// For each byte position: graphic byte, mask byte.
    InterleavedDataFirst,
    /// All mask bytes, then all graphic bytes (each in `order`).
    MaskFirst,
    /// All graphic bytes, then all mask bytes.
    MaskAfter,
}

/// What a set mask bit means.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Hash)]
pub enum MaskPolarity {
    /// 1 = transparent: draw with `(screen AND mask) OR data`. The usual form.
    #[default]
    And,
    /// 1 = opaque (part of the sprite).
    Opaque,
}

/// A complete byte layout.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Hash)]
pub struct Layout {
    pub order: Order,
    pub mask: MaskPlacement,
    pub polarity: MaskPolarity,
    /// Append the attributes (cells row by row) if the sprite has them.
    pub attrs: bool,
}

impl Layout {
    /// Graphic only, line by line.
    pub const PLAIN: Layout =
        Layout { order: Order::RowMajor, mask: MaskPlacement::None, polarity: MaskPolarity::And, attrs: false };
    /// Mask/graphic pairs, line by line.
    pub const MASKED: Layout =
        Layout { order: Order::RowMajor, mask: MaskPlacement::Interleaved, polarity: MaskPolarity::And, attrs: false };
    /// 8 bytes per character cell (fonts, UDGs, tiles).
    pub const CELLS: Layout =
        Layout { order: Order::Cells, mask: MaskPlacement::None, polarity: MaskPolarity::And, attrs: false };

    /// One line describing the layout, for comments.
    pub fn describe(&self) -> String {
        let order = match self.order {
            Order::RowMajor => "row-major (line by line, left to right)",
            Order::ColumnMajor => "column-major (8-pixel strips, top to bottom)",
            Order::Cells => "8x8 cells (8 bytes each, cells row by row)",
            Order::ScreenOrder => "screen-memory line order",
            Order::Zigzag => "zigzag (odd lines right to left)",
        };
        let mask = match (self.mask, self.polarity) {
            (MaskPlacement::None, _) => String::new(),
            (m, p) => format!(
                ", mask {} ({})",
                match m {
                    MaskPlacement::Interleaved => "interleaved mask,data",
                    MaskPlacement::InterleavedDataFirst => "interleaved data,mask",
                    MaskPlacement::MaskFirst => "first",
                    _ => "after the graphic",
                },
                if p == MaskPolarity::And { "1 = transparent, AND then OR" } else { "1 = opaque" }
            ),
        };
        format!("{order}{mask}{}", if self.attrs { ", then attributes" } else { "" })
    }
}

/// (line, byte column) of every byte position in `order`.
fn positions(stride: usize, height: usize, order: Order) -> Vec<(usize, usize)> {
    let mut v = Vec::with_capacity(stride * height);
    match order {
        Order::RowMajor => (0..height).for_each(|y| (0..stride).for_each(|c| v.push((y, c)))),
        Order::ColumnMajor => (0..stride).for_each(|c| (0..height).for_each(|y| v.push((y, c)))),
        Order::Cells => {
            for cy in 0..height.div_ceil(8) {
                for c in 0..stride {
                    for y in cy * 8..(cy * 8 + 8).min(height) {
                        v.push((y, c));
                    }
                }
            }
        }
        Order::ScreenOrder => {
            let mut lines: Vec<usize> = (0..height).collect();
            lines.sort_by_key(|&y| (crate::screen::line_offset(y % 192) + (y / 192) * 0x1800, y));
            lines.iter().for_each(|&y| (0..stride).for_each(|c| v.push((y, c))));
        }
        Order::Zigzag => {
            for y in 0..height {
                if y % 2 == 0 {
                    (0..stride).for_each(|c| v.push((y, c)));
                } else {
                    (0..stride).rev().for_each(|c| v.push((y, c)));
                }
            }
        }
    }
    v
}

fn mask_bytes(s: &Sprite, polarity: MaskPolarity) -> Vec<u8> {
    let stride = s.stride();
    let opaque: Vec<u8> = match &s.mask {
        Some(m) => m.clone(),
        None => {
            // No mask: the whole sprite rectangle is opaque.
            let mut m = vec![0u8; stride * s.height];
            for y in 0..s.height {
                for x in 0..s.width {
                    m[y * stride + x / 8] |= 0x80 >> (x & 7);
                }
            }
            m
        }
    };
    match polarity {
        MaskPolarity::Opaque => opaque,
        MaskPolarity::And => opaque.iter().map(|b| !b).collect(),
    }
}

/// One emitted byte, tagged for comments.
#[derive(Clone, Copy)]
struct Item {
    value: u8,
    line: usize,
    is_mask: bool,
}

fn items(s: &Sprite, l: &Layout) -> Vec<Item> {
    let stride = s.stride();
    let pos = positions(stride, s.height, l.order);
    let mask = mask_bytes(s, l.polarity);
    let d = |&(y, c): &(usize, usize)| Item { value: s.data[y * stride + c], line: y, is_mask: false };
    let m = |&(y, c): &(usize, usize)| Item { value: mask[y * stride + c], line: y, is_mask: true };
    let mut out = Vec::with_capacity(pos.len() * 2);
    match l.mask {
        MaskPlacement::None => out.extend(pos.iter().map(d)),
        MaskPlacement::Interleaved => pos.iter().for_each(|p| out.extend([m(p), d(p)])),
        MaskPlacement::InterleavedDataFirst => pos.iter().for_each(|p| out.extend([d(p), m(p)])),
        MaskPlacement::MaskFirst => {
            out.extend(pos.iter().map(m));
            out.extend(pos.iter().map(d));
        }
        MaskPlacement::MaskAfter => {
            out.extend(pos.iter().map(d));
            out.extend(pos.iter().map(m));
        }
    }
    if let (true, Some(a)) = (l.attrs, &s.attrs) {
        out.extend(a.iter().map(|&v| Item { value: v, line: usize::MAX, is_mask: false }));
    }
    out
}

/// A sprite's bytes in `layout`.
pub fn sprite_bytes(s: &Sprite, layout: &Layout) -> Vec<u8> {
    items(s, layout).iter().map(|i| i.value).collect()
}

/// How numbers are written.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Hash)]
pub enum Radix {
    /// `01011010b`: the picture is visible in the source, and every Z80
    /// assembler reads it (the default).
    #[default]
    BinarySuffix,
    /// `%01011010`. Note: Ferrite's z80-asm currently reads a `%` directly
    /// after `DB` as the modulo operator, so a line's first value fails to
    /// assemble there (`DB 1,%0101` works, `DB %0101` does not); use
    /// `BinarySuffix` until that is fixed.
    Binary,
    /// `$5A`
    Hex,
    /// `90`
    Decimal,
}

impl Radix {
    pub fn format(self, v: u8) -> String {
        match self {
            Radix::BinarySuffix => format!("{v:08b}b"),
            Radix::Binary => format!("%{v:08b}"),
            Radix::Hex => format!("${v:02X}"),
            Radix::Decimal => v.to_string(),
        }
    }
}

/// Assembler output settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AsmOptions {
    /// Label of the data (made a valid name: letters, digits, `_`).
    pub label: String,
    pub layout: Layout,
    pub radix: Radix,
    /// Bytes per `DB` line; 0 = one graphic line per `DB` in line-by-line
    /// orders (with its ASCII art alongside), 8 otherwise.
    pub per_line: usize,
    /// A header comment (size, layout) and an ASCII-art preview.
    pub comments: bool,
}

impl Default for AsmOptions {
    fn default() -> Self {
        AsmOptions {
            label: "sprite".into(),
            layout: Layout::PLAIN,
            radix: Radix::BinarySuffix,
            per_line: 0,
            comments: true,
        }
    }
}

/// A valid assembler label from any text.
pub fn label(name: &str) -> String {
    let mut s: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' }).collect();
    if s.is_empty() || s.starts_with(|c: char| c.is_ascii_digit()) {
        s.insert(0, '_');
    }
    s
}

fn db_line(out: &mut String, values: &[u8], radix: Radix, comment: Option<&str>) {
    let list: Vec<String> = values.iter().map(|&v| radix.format(v)).collect();
    let _ = write!(out, "        DB {}", list.join(","));
    if let Some(c) = comment {
        let _ = write!(out, " ; {c}");
    }
    out.push('\n');
}

/// Raw bytes as labelled `DB` lines.
pub fn bytes_asm(label_name: &str, bytes: &[u8], radix: Radix, per_line: usize, comment: Option<&str>) -> String {
    let mut out = String::new();
    if let Some(c) = comment {
        for l in c.lines() {
            let _ = writeln!(out, "; {l}");
        }
    }
    let _ = writeln!(out, "{}:", label(label_name));
    for chunk in bytes.chunks(per_line.max(1)) {
        db_line(&mut out, chunk, radix, None);
    }
    out
}

/// A sprite as assembler source. With `comments`, a header gives the size
/// and layout and the ASCII art (`#` ink, `.` paper, space transparent) is
/// shown next to each line's bytes, or above the data for column/cell
/// orders.
pub fn sprite_asm(s: &Sprite, o: &AsmOptions) -> String {
    let mut out = String::new();
    let art = s.to_ascii();
    let l = &o.layout;
    let has_mask = l.mask != MaskPlacement::None;
    if o.comments {
        let _ = writeln!(
            out,
            "; {} x {} pixels ({} bytes x {} lines){}",
            s.width,
            s.height,
            s.stride(),
            s.height,
            if s.mask.is_some() { ", masked" } else { "" }
        );
        let _ = writeln!(out, "; {}", l.describe());
    }
    let its = items(s, l);
    let line_orders = matches!(l.order, Order::RowMajor | Order::ScreenOrder | Order::Zigzag);
    let inline = o.per_line == 0 && line_orders && !matches!(l.mask, MaskPlacement::MaskFirst | MaskPlacement::MaskAfter);
    if o.comments && !inline {
        for a in &art {
            let _ = writeln!(out, "; |{a}|");
        }
    }
    let _ = writeln!(out, "{}:", label(&o.label));
    let per_graphic_line = s.stride() * if has_mask && inline { 2 } else { 1 };
    let per = if o.per_line > 0 {
        o.per_line
    } else if line_orders {
        per_graphic_line.max(1)
    } else {
        8
    };
    let graphic: Vec<&Item> = its.iter().filter(|i| i.line != usize::MAX).collect();
    let attrs: Vec<u8> = its.iter().filter(|i| i.line == usize::MAX).map(|i| i.value).collect();
    let mut start = 0;
    // In MaskFirst/MaskAfter with line orders, lines of one kind stay together.
    while start < graphic.len() {
        let end = (start + per).min(graphic.len());
        let chunk: Vec<u8> = graphic[start..end].iter().map(|i| i.value).collect();
        let comment = if o.comments && inline {
            let first = graphic[start];
            Some(format!("|{}|", art[first.line]))
        } else if o.comments && line_orders && o.per_line == 0 {
            let first = graphic[start];
            Some(format!("{} line {}", if first.is_mask { "mask" } else { "data" }, first.line))
        } else {
            None
        };
        db_line(&mut out, &chunk, o.radix, comment.as_deref());
        start = end;
    }
    if !attrs.is_empty() {
        if o.comments {
            let _ = writeln!(out, "; attributes, {} x {} cells", s.cell_columns(), s.cell_rows());
        }
        let _ = writeln!(out, "{}_attr:", label(&o.label));
        for row in attrs.chunks(s.cell_columns().max(1)) {
            db_line(&mut out, row, Radix::Hex, None);
        }
    }
    out
}

/// Pre-shifted copies (see [`Sprite::preshifts`]) as `label_0`... plus a
/// table `label` of their addresses (`DW`), in shift order.
pub fn preshifted_asm(s: &Sprite, count: usize, o: &AsmOptions) -> String {
    let copies = s.preshifts(count);
    let base = label(&o.label);
    let mut out = String::new();
    if o.comments {
        let _ = writeln!(out, "; {} pre-shifted copies of a {}x{} sprite, {} bytes wide", copies.len(), s.width, s.height, s.stride() + 1);
    }
    let names: Vec<String> = (0..copies.len()).map(|i| format!("{base}_{}", i * 8 / copies.len())).collect();
    let _ = writeln!(out, "{base}:");
    let _ = writeln!(out, "        DW {}", names.join(","));
    for (c, name) in copies.iter().zip(&names) {
        out.push_str(&sprite_asm(c, &AsmOptions { label: name.clone(), ..o.clone() }));
    }
    out
}

/// The bytes of [`preshifted_asm`] after its address table.
pub fn preshifted_bytes(s: &Sprite, count: usize, layout: &Layout) -> Vec<u8> {
    s.preshifts(count).iter().flat_map(|c| sprite_bytes(c, layout)).collect()
}

/// A font: 8 bytes per character, one `DB` line each with the character
/// in the comment; the art as a block above each glyph if `comments`.
pub fn font_asm(f: &Font, o: &AsmOptions) -> String {
    let mut out = String::new();
    if o.comments {
        let _ = writeln!(out, "; font: {} characters from code {}, 8 bytes each", f.glyphs.len(), f.first);
    }
    let _ = writeln!(out, "{}:", label(&o.label));
    for (i, g) in f.glyphs.iter().enumerate() {
        let code = f.first as usize + i;
        let name = match code {
            32 => "space".to_string(),
            33..=126 => format!("'{}'", code as u8 as char),
            127 => "(c)".to_string(),
            144..=164 => format!("UDG {}", (b'A' + (code - 144) as u8) as char),
            _ => format!("code {code}"),
        };
        if o.comments && !matches!(o.radix, Radix::Binary | Radix::BinarySuffix) {
            for row in g {
                let art: String = (0..8).map(|x| if row & (0x80 >> x) != 0 { '#' } else { '.' }).collect();
                let _ = writeln!(out, "; |{art}|");
            }
        }
        db_line(&mut out, g, o.radix, o.comments.then_some(name.as_str()));
    }
    out
}

/// A tile set's bytes: tile after tile in `layout` (usually
/// [`Layout::CELLS`]; masks are never written), then, if `layout.attrs`,
/// every tile's attributes.
pub fn tileset_bytes(t: &TileSet, layout: &Layout) -> Vec<u8> {
    let plain = Layout { attrs: false, mask: MaskPlacement::None, ..*layout };
    let mut v: Vec<u8> = t.tiles.iter().flat_map(|s| sprite_bytes(s, &plain)).collect();
    if layout.attrs {
        for s in &t.tiles {
            v.extend(s.attrs.iter().flatten());
        }
    }
    v
}

/// A tile set as source: `label` (= the first tile), each tile labelled
/// `label_N`, then `label_attr` with the attributes if `o.layout.attrs`.
/// Assembles to [`tileset_bytes`].
pub fn tileset_asm(t: &TileSet, o: &AsmOptions) -> String {
    let base = label(&o.label);
    let plain = Layout { attrs: false, mask: MaskPlacement::None, ..o.layout };
    let mut out = String::new();
    if o.comments {
        let _ = writeln!(out, "; {} tiles of {}x{}, {}", t.tiles.len(), t.tile_width, t.tile_height, plain.describe());
    }
    let _ = writeln!(out, "{base}:");
    for (i, s) in t.tiles.iter().enumerate() {
        let body = sprite_asm(s, &AsmOptions { label: format!("{base}_{i}"), layout: plain, ..o.clone() });
        out.push_str(&body);
    }
    if o.layout.attrs {
        let _ = writeln!(out, "{base}_attr:");
        for s in &t.tiles {
            if let Some(a) = &s.attrs {
                db_line(&mut out, a, Radix::Hex, None);
            }
        }
    }
    out
}

/// A tile map, one byte per cell, row-major: the tile index, or with
/// `flags` index (bits 0-5) + mirror flags (bit 6 left-right, bit 7
/// top-bottom).
pub fn tilemap_bytes(m: &TileMap, flags: bool) -> Result<Vec<u8>, Error> {
    if flags { m.to_bytes_with_flags() } else { m.to_bytes() }
}

/// [`tilemap_bytes`] as source, one `DB` line per map row.
pub fn tilemap_asm(m: &TileMap, label_name: &str, radix: Radix, flags: bool) -> Result<String, Error> {
    let bytes = tilemap_bytes(m, flags)?;
    let comment = format!(
        "tile map {} x {}{}",
        m.width,
        m.height,
        if flags { ", bits 0-5 tile, bit 6 mirror left-right, bit 7 mirror top-bottom" } else { "" }
    );
    Ok(bytes_asm(label_name, &bytes, radix, m.width.max(1), Some(&comment)))
}

/// A whole screen (6912 bytes, ready for `ORG $4000`), 32 bytes per line.
pub fn screen_asm(s: &Screen, label_name: &str) -> String {
    bytes_asm(label_name, &s.to_scr(), Radix::Hex, 32, Some("screen: 6144 bytes bitmap (screen order), 768 attributes"))
}
