//! Graphics tools (zx-gfx): picture -> Spectrum screen conversion, and
//! sprites / tiles / UDGs / fonts / kit glyph planes from ASCII art,
//! written as assembler source for the game.

use std::fmt::Write as _;

use serde_json::{Value, json};
use zx_gfx::export::{self, AsmOptions, Layout, MaskPlacement, Order, Radix};
use zx_gfx::preview::{self, Backdrop, ScreenView, SpriteView};
use zx_gfx::{BrightMode, ConvertOptions, Dither, Fit, Font, Image, MaskKind, Sprite};

use super::{Args, Effect, Tool, ToolOutput, object};
use crate::workspace::Workspace;

pub fn tools() -> Vec<Tool> {
    vec![
        Tool::new(
            "convert_image",
            "Convert a PNG in the project to a Spectrum screen (.scr, 6912 bytes: 256x192 with one ink/paper pair per \
             8x8 cell), choosing attributes to minimise the visible error. Use for loading screens and title pictures \
             (set the manifest's `screen` to the .scr for a loading screen). Returns the perceived error (mean ΔE x100, \
             lower is better) and, with preview=true, the result as an image.",
            Effect::Writes,
            object(
                json!({
                    "source": {"type": "string", "description": "Project-relative PNG file."},
                    "output": {"type": "string", "description": "Project-relative .scr to write."},
                    "asm_output": {"type": "string", "description": "Also write the screen as assembler DB source (label from the file name)."},
                    "fit": {"type": "string", "enum": ["contain", "cover", "stretch", "original"], "description": "Default contain (letterbox)."},
                    "dither": {"type": "string", "enum": ["none", "bayer2", "bayer4", "bayer8", "floyd-steinberg", "atkinson"], "description": "Default none; floyd-steinberg or bayer4 for photos."},
                    "bright": {"type": "string", "enum": ["auto", "never", "always"]},
                    "ink": {"type": "integer", "minimum": 0, "maximum": 7, "description": "Force this ink in every cell."},
                    "paper": {"type": "integer", "minimum": 0, "maximum": 7, "description": "Force this paper in every cell (0 = black backgrounds)."},
                    "monochrome": {"type": "boolean", "description": "One ink/paper pair for the whole screen (no clash)."},
                    "preview": {"type": "boolean", "description": "Return the converted screen as an image. Default false."}
                }),
                &["source", "output"],
            ),
            convert_image,
        )
        .approval(|ws, a| {
            let mut v = super::files::write_approval(ws, "convert_image", a.str("output").unwrap_or(""));
            if let Some(p) = a.str("asm_output") {
                v.extend(super::files::write_approval(ws, "convert_image", p));
            }
            v
        }),
        Tool::new(
            "make_graphics",
            "Turn ASCII-art graphics into assembler data (DB lines with the picture in comments) in one .asm file \
             to include in the game. Art: '#' (or X, 1, *) = ink pixel, '.' (or 0) = paper, space = transparent \
             (makes a mask). Kinds: sprite (any size; masked sprites use mask,data byte pairs line by line, \
             1 = transparent, drawn as (screen AND mask) OR data; preshift 8 gives a DW table of 8 shifted copies. \
             Game Kit sprites: 16 rows of 16 pixels, masked (spaces, or mask=outline), preshift=8; the label is the \
             frame table spr_set takes), tile/udg (8x8 cells, 8 bytes each), font (glyphs \
             overriding the ROM font, 768 bytes for CHARS), kit_glyphs (the Game Kit's 2 KB glyph planes: the ROM \
             font as codes 32-127 plus your tiles from code 128; replaces gfx/font.asm). Returns sizes and labels; \
             preview=true returns a sheet image.",
            Effect::Writes,
            object(
                json!({
                    "output": {"type": "string", "description": "Project-relative .asm file to write (e.g. gfx/sprites.asm)."},
                    "items": {
                        "type": "array", "minItems": 1, "maxItems": 64,
                        "items": {
                            "type": "object",
                            "properties": {
                                "name": {"type": "string", "description": "Label (made a valid assembler name)."},
                                "kind": {"type": "string", "enum": ["sprite", "tile", "udg", "font", "kit_glyphs"]},
                                "rows": {"type": "array", "items": {"type": "string"}, "maxItems": 192, "description": "The picture, one string per pixel line (sprite, tile, udg)."},
                                "tiles": {"type": "array", "maxItems": 128, "items": {"type": "array", "items": {"type": "string"}, "maxItems": 8}, "description": "kit_glyphs: tiles of 8 rows x 8 pixels, codes 128, 129..."},
                                "glyphs": {
                                    "type": "array", "maxItems": 96,
                                    "items": {
                                        "type": "object",
                                        "properties": {"char": {"type": "string"}, "rows": {"type": "array", "items": {"type": "string"}, "maxItems": 8}},
                                        "required": ["char", "rows"],
                                        "additionalProperties": false
                                    },
                                    "description": "font: characters to redraw (8 rows of 8 pixels each)."
                                },
                                "mask": {"type": "string", "enum": ["art", "none", "ink", "outline", "filled"], "description": "sprite mask: from the art's spaces (default), none, or generated from the ink (ink = exactly the ink, filled = ink plus enclosed paper, outline = filled plus a 1-pixel border)."},
                                "preshift": {"type": "integer", "enum": [0, 2, 4, 8], "description": "sprite: pre-shifted copies (each 1 byte wider). Default 0."},
                                "order": {"type": "string", "enum": ["rows", "columns", "cells", "screen", "zigzag"], "description": "sprite byte order. Default rows (line by line)."},
                                "attr": {"type": "integer", "minimum": 0, "maximum": 255, "description": "Attribute byte appended per 8x8 cell (ink + 8*paper + 64 bright)."}
                            },
                            "required": ["name", "kind"],
                            "additionalProperties": false
                        }
                    },
                    "preview": {"type": "boolean", "description": "Return a preview sheet image. Default false."}
                }),
                &["output", "items"],
            ),
            make_graphics,
        )
        .approval(|ws, a| super::files::write_approval(ws, "make_graphics", a.str("output").unwrap_or(""))),
    ]
}

fn convert_image(ws: &mut Workspace, a: &Args) -> Result<ToolOutput, String> {
    let source = a.req_str("source")?;
    let output = a.req_str("output")?;
    let img = Image::decode_png(&ws.read(source)?).map_err(|e| format!("{source}: {e}"))?;
    let mut o = ConvertOptions {
        fit: match a.str("fit") {
            Some("cover") => Fit::Cover,
            Some("stretch") => Fit::Stretch,
            Some("original") => Fit::Original,
            _ => Fit::Contain,
        },
        dither: match a.str("dither") {
            Some("bayer2") => Dither::Bayer2,
            Some("bayer4") => Dither::Bayer4,
            Some("bayer8") => Dither::Bayer8,
            Some("floyd-steinberg") => Dither::FloydSteinberg,
            Some("atkinson") => Dither::Atkinson,
            _ => Dither::None,
        },
        bright: match a.str("bright") {
            Some("never") => BrightMode::Never,
            Some("always") => BrightMode::Always,
            _ => BrightMode::PerCell,
        },
        ink: a.int("ink").map(|v| v as u8),
        paper: a.int("paper").map(|v| v as u8),
        ..Default::default()
    };
    if a.bool_or("monochrome", false) {
        o.attributes = zx_gfx::Attributes::Global(None);
    }
    let c = zx_gfx::convert(&img, &o);
    let scr = c.result.to_scr();
    ws.write(output, &scr)?;
    let mut s = format!(
        "converted {source} ({}x{}) -> {output} (6912 bytes); perceived error {:.1} (pixel {:.1}), {:.0} ms",
        img.width,
        img.height,
        c.error.perceived,
        c.error.pixel,
        c.timings.total().as_secs_f64() * 1000.0
    );
    if let Some(asm) = a.str("asm_output") {
        let label = asm.rsplit('/').next().unwrap_or(asm).split('.').next().unwrap_or("screen");
        ws.write(asm, export::screen_asm(&c.result, label).as_bytes())?;
        let _ = write!(s, "; wrote {asm} (label {})", export::label(label));
    }
    let mut out = ToolOutput::text(s);
    if a.bool_or("preview", false) {
        let view = ScreenView { scale: 2, grid: None, ..Default::default() };
        let p = preview::screen(&c.result, &view, None);
        out = out.with_image(p.encode_png(), p.width as u32, p.height as u32);
    }
    Ok(out)
}

fn rows_of(v: &Value, what: &str) -> Result<Vec<String>, String> {
    let rows: Vec<String> = v.as_array().map(|a| a.iter().filter_map(|r| r.as_str().map(str::to_string)).collect()).unwrap_or_default();
    if rows.is_empty() {
        return Err(format!("{what}: no rows"));
    }
    Ok(rows)
}

/// An 8x8 cell's 8 bytes from ASCII art.
fn cell_bytes(rows: &[String], what: &str) -> Result<[u8; 8], String> {
    if rows.len() > 8 || rows.iter().any(|r| r.chars().count() > 8) {
        return Err(format!("{what}: a cell is at most 8 rows of 8 pixels"));
    }
    let refs: Vec<&str> = rows.iter().map(String::as_str).collect();
    let s = Sprite::from_ascii(&refs);
    let mut out = [0u8; 8];
    for (y, b) in out.iter_mut().enumerate().take(s.height) {
        *b = s.data[y * s.stride()];
    }
    Ok(out)
}

fn sheet(parts: &[Image]) -> Image {
    let gap = 8;
    let w = parts.iter().map(|p| p.width + gap).sum::<usize>().max(1);
    let h = parts.iter().map(|p| p.height).max().unwrap_or(1);
    let mut img = Image::filled(w, h, [40, 40, 48, 255]);
    let mut x = 0;
    for p in parts {
        img.blit(p, x, 0);
        x += p.width + gap;
    }
    img
}

fn make_graphics(ws: &mut Workspace, a: &Args) -> Result<ToolOutput, String> {
    let output = a.req_str("output")?;
    let mut src = format!("; Generated by the Ferrite designer's make_graphics into {output}.\n; Edit the art and regenerate rather than editing the bytes.\n\n");
    let mut report = Vec::new();
    let mut previews: Vec<Image> = Vec::new();
    let view = SpriteView { scale: 4, transparent: Backdrop::Checker, ..Default::default() };
    for (i, item) in a.array("items").iter().enumerate() {
        let it = Args(item.as_object().ok_or("items: each item is an object")?);
        let name = export::label(it.req_str("name")?);
        let kind = it.req_str("kind")?;
        let what = format!("items[{i}] ({name})");
        match kind {
            "sprite" => {
                let rows = rows_of(it.value("rows").unwrap_or(&Value::Null), &what)?;
                let refs: Vec<&str> = rows.iter().map(String::as_str).collect();
                let mut s = Sprite::from_ascii(&refs);
                match it.str("mask").unwrap_or("art") {
                    "none" => s.mask = None,
                    "ink" => s.generate_mask(MaskKind::Ink),
                    "filled" => s.generate_mask(MaskKind::Filled),
                    "outline" => s.generate_mask(MaskKind::Outline),
                    _ => {}
                }
                if let Some(attr) = it.int("attr") {
                    s.attrs = Some(vec![attr as u8; s.cell_columns() * s.cell_rows()]);
                }
                let order = match it.str("order") {
                    Some("columns") => Order::ColumnMajor,
                    Some("cells") => Order::Cells,
                    Some("screen") => Order::ScreenOrder,
                    Some("zigzag") => Order::Zigzag,
                    _ => Order::RowMajor,
                };
                let layout = Layout {
                    order,
                    mask: if s.mask.is_some() { MaskPlacement::Interleaved } else { MaskPlacement::None },
                    attrs: s.attrs.is_some(),
                    ..Layout::PLAIN
                };
                let o = AsmOptions { label: name.clone(), layout, radix: Radix::BinarySuffix, per_line: 0, comments: true };
                let shifts = it.u64_or("preshift", 0) as usize;
                let (code, bytes) = if shifts > 0 {
                    (export::preshifted_asm(&s, shifts, &o), export::preshifted_bytes(&s, shifts, &layout).len() + 2 * shifts)
                } else {
                    (export::sprite_asm(&s, &o), export::sprite_bytes(&s, &layout).len())
                };
                src.push_str(&code);
                src.push('\n');
                report.push(format!(
                    "{name}: sprite {}x{}, {}{}, {bytes} bytes ({})",
                    s.width,
                    s.height,
                    if s.mask.is_some() { "masked" } else { "no mask" },
                    if shifts > 0 { format!(", {shifts} pre-shifted copies + DW table") } else { String::new() },
                    layout.describe()
                ));
                previews.push(preview::sprite(&s, &view));
            }
            "tile" | "udg" => {
                let rows = rows_of(it.value("rows").unwrap_or(&Value::Null), &what)?;
                let refs: Vec<&str> = rows.iter().map(String::as_str).collect();
                let mut s = Sprite::from_ascii(&refs);
                s.mask = None;
                if let Some(attr) = it.int("attr") {
                    s.attrs = Some(vec![attr as u8; s.cell_columns() * s.cell_rows()]);
                }
                let layout = Layout { attrs: s.attrs.is_some(), ..Layout::CELLS };
                let o = AsmOptions { label: name.clone(), layout, radix: Radix::BinarySuffix, per_line: 0, comments: true };
                src.push_str(&export::sprite_asm(&s, &o));
                src.push('\n');
                let bytes = export::sprite_bytes(&s, &layout).len();
                report.push(format!("{name}: {kind} {}x{} ({} cells), {bytes} bytes, 8 bytes per cell", s.width, s.height, s.cell_columns() * s.cell_rows()));
                previews.push(preview::sprite(&s, &view));
            }
            "font" => {
                let mut font = Font::from_rom(&rom_image()).map_err(|e| e.to_string())?;
                let mut changed = Vec::new();
                for g in it.array("glyphs") {
                    let g = Args(g.as_object().ok_or("glyphs: objects")?);
                    let ch = g.req_str("char")?;
                    let code = ch.chars().next().ok_or("empty char")? as u32;
                    if !(32..128).contains(&code) || ch.chars().count() != 1 {
                        return Err(format!("{what}: '{ch}' is not one character from 32 to 127"));
                    }
                    let bytes = cell_bytes(&rows_of(g.value("rows").unwrap_or(&Value::Null), &what)?, &what)?;
                    if let Some(slot) = font.glyph_mut(code as u8) {
                        *slot = bytes;
                    }
                    changed.push(ch.to_string());
                }
                let o = AsmOptions { label: name.clone(), layout: Layout::CELLS, radix: Radix::BinarySuffix, per_line: 0, comments: true };
                src.push_str(&export::font_asm(&font, &o));
                src.push('\n');
                report.push(format!(
                    "{name}: font, 96 characters from 32 (768 bytes; POKE 23606/7 with {name}-256 to print with it); redrawn: {}",
                    if changed.is_empty() { "none".into() } else { changed.join(" ") }
                ));
                let layout = zx_gfx::FontLayout { x: 0, y: 0, columns: 16, count: 96, first: 32, gap_x: 0, gap_y: 0 };
                previews.push(font.render_sheet(&layout, 2, [255, 255, 255, 255], [0, 0, 0, 255]));
            }
            "kit_glyphs" => {
                let tiles = it.array("tiles");
                if tiles.len() > 128 {
                    return Err(format!("{what}: at most 128 tiles (codes 128-255)"));
                }
                let mut planes = vec![[0u8; 256]; 8];
                let font = crate::ocr::rom_font();
                for code in 32..128usize {
                    for (line, plane) in planes.iter_mut().enumerate() {
                        plane[code] = font[(code - 32) * 8 + line];
                    }
                }
                let mut tile_imgs = Vec::new();
                for (t, tile) in tiles.iter().enumerate() {
                    let rows = rows_of(tile, &format!("{what} tile {t}"))?;
                    let bytes = cell_bytes(&rows, &format!("{what} tile {t}"))?;
                    for (line, plane) in planes.iter_mut().enumerate() {
                        plane[128 + t] = bytes[line];
                    }
                    let refs: Vec<&str> = rows.iter().map(String::as_str).collect();
                    tile_imgs.push(preview::sprite(&Sprite::from_ascii(&refs), &view));
                }
                let _ = writeln!(src, "; Game Kit glyph planes: line n of glyph g at {name} + n*256 + g.");
                let _ = writeln!(src, "; Codes 32-127: the ROM font; 128-{}: the tiles. Put it at GLYPHS (page aligned).", 127 + tiles.len().max(1));
                let _ = writeln!(src, "{name}:");
                for (line, plane) in planes.iter().enumerate() {
                    let _ = writeln!(src, "; plane {line}");
                    for chunk in plane.chunks(16) {
                        let v: Vec<String> = chunk.iter().map(|b| format!("${b:02X}")).collect();
                        let _ = writeln!(src, "        db {}", v.join(","));
                    }
                }
                src.push('\n');
                report.push(format!("{name}: kit glyph planes, 2048 bytes; ROM font 32-127, {} tiles as codes 128-{}", tiles.len(), 127 + tiles.len().max(1)));
                if !tile_imgs.is_empty() {
                    previews.push(sheet(&tile_imgs));
                }
            }
            _ => return Err(format!("{what}: unknown kind '{kind}'")),
        }
    }
    // The generated source must assemble (cheap insurance against bad art).
    if let Err(errors) = z80_asm::assemble(&src) {
        return Err(format!("internal: generated source does not assemble: {}", errors[0]));
    }
    let replaced = ws.write(output, src.as_bytes())?;
    let mut out = ToolOutput::text(format!(
        "{} {output} ({} lines). Include it with: include \"{}\"\n{}",
        if replaced { "replaced" } else { "wrote" },
        src.lines().count(),
        output,
        report.join("\n")
    ));
    if a.bool_or("preview", false) && !previews.is_empty() {
        let img = sheet(&previews);
        out = out.with_image(img.encode_png(), img.width as u32, img.height as u32);
    }
    Ok(out)
}

/// A 16 KB image with the ROM font at 0x3D00 (what `Font::from_rom` reads).
fn rom_image() -> Vec<u8> {
    let mut rom = vec![0u8; 0x4000];
    rom[0x3D00..0x4000].copy_from_slice(crate::ocr::rom_font());
    rom
}
