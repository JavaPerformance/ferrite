//! The pixel editor's operations (U5.1) for the AI: `gfx_pixel_info`
//! reads what the editor shows (masks and pre-shift costs per engine,
//! tile duplicates and flips, font widths and bytes, a screen's SCREEN$
//! size, clash and loading time); `gfx_edit` makes one editor operation
//! (flip, rotate, shift with wrap, mask, colours per cell, remove
//! duplicate tiles, convert a picture, read a SCREEN$) and goes through
//! `gfx_propose`'s path: the same approval card with pictures before and
//! after, the same single undo step in the studio. Nothing applies
//! silently.

use std::fmt::Write as _;

use serde_json::{Map, Value, json};
use zx_assets::model::{Document, Item, ScreenMode};
use zx_assets::pixel::{self, AttrPaint, Mask, Region, Transform};
use zx_assets::text::item_text;

use super::{ApprovalRequest, Args, Effect, Tool, ToolOutput, object};
use crate::workspace::Workspace;

const OPS: [&str; 11] = ["flip_h", "flip_v", "rotate", "shift", "wrap", "mask", "colour", "dedupe_tiles", "cut_tiles", "convert_picture", "read_screen"];

pub fn tools() -> Vec<Tool> {
    let ops: Vec<Value> = OPS.iter().map(|o| json!(o)).collect();
    let rect = json!({"type": "object", "properties": {"x": {"type": "integer", "minimum": 0}, "y": {"type": "integer", "minimum": 0}, "w": {"type": "integer", "minimum": 1}, "h": {"type": "integer", "minimum": 1}}, "required": ["x", "y", "w", "h"], "additionalProperties": false});
    vec![
        Tool::new(
            "gfx_pixel_info",
            "What the pixel editor shows about an item of a graphics asset file. An image: its mask kind and the \
             pre-shifted copies with their bytes in each Game Kit sprite engine. A tile set: duplicate tiles, \
             the same or flipped (left-right, top-bottom, both), and its bytes. A font: its bytes (8 a \
             character, the ROM's layout) and each character's proportional width. A screen: its mode, the \
             SCREEN$ size, its clash cells and how long it takes to load from tape at the ROM's speed.",
            Effect::ReadOnly,
            object(json!({"file": {"type": "string"}, "item": {"type": "string"}}), &["file", "item"]),
            gfx_pixel_info,
        ),
        Tool::new(
            "gfx_edit",
            "One pixel-editor operation on an item of a graphics asset file, applied like gfx_propose: the user \
             approves it first, seeing before and after; the studio takes it as one undo step. op: flip_h, \
             flip_v, rotate (90° clockwise, a square region), shift (dx, dy: what leaves is lost) or wrap (what \
             leaves one side comes back on the other), mask (mask: none, ink, filled, outline, auto_outline), \
             colour (ink, paper 0-7, bright, flash, on cells {x, y, w, h} in 8-pixel columns and colour-cell \
             rows, default all), dedupe_tiles (removes tiles that repeat another; flips counts mirrored ones, \
             default true), cut_tiles (from: a screen item of the file, into a new tile set named item, one copy \
             of each tile: size 8 or 16, flips default true), convert_picture (from: a PNG in the project, to a new screen named item: mode \
             standard, timex (8x1 colour cells) or ulaplus; dither auto (chosen per cell, default), none, \
             ordered or diffusion; brightness -1..1, contrast 0.2..3; black_paper), read_screen (from: a .scr \
             file, 6912 bytes, 6976 with a ULAplus palette or 12288 Timex hi-colour, to a screen named item). \
             plane picks a tile of a set (from 0) or a font's character (its code); region {x, y, w, h} in \
             pixels limits flips, rotate, shift and wrap.",
            Effect::Writes,
            object(
                json!({
                    "file": {"type": "string", "description": "Project-relative .anim or .zxa file."},
                    "item": {"type": "string"},
                    "op": {"type": "string", "enum": ops},
                    "plane": {"type": "integer", "minimum": 0, "description": "A tile's index, or a font character's code."},
                    "region": rect.clone(),
                    "dx": {"type": "integer"},
                    "dy": {"type": "integer"},
                    "mask": {"type": "string", "enum": ["none", "ink", "filled", "outline", "auto_outline"]},
                    "cells": rect,
                    "ink": {"type": "integer", "minimum": 0, "maximum": 7},
                    "paper": {"type": "integer", "minimum": 0, "maximum": 7},
                    "bright": {"type": "boolean"},
                    "flash": {"type": "boolean"},
                    "flips": {"type": "boolean"},
                    "from": {"type": "string", "description": "convert_picture: a project PNG; read_screen: a .scr file; cut_tiles: a screen item."},
                    "size": {"type": "integer", "enum": [8, 16], "description": "cut_tiles: the tile size (default 8)."},
                    "mode": {"type": "string", "enum": ["standard", "timex", "ulaplus"]},
                    "dither": {"type": "string", "enum": ["auto", "none", "ordered", "diffusion"]},
                    "brightness": {"type": "number", "minimum": -1, "maximum": 1},
                    "contrast": {"type": "number", "minimum": 0.2, "maximum": 3},
                    "black_paper": {"type": "boolean"},
                    "summary": {"type": "string", "description": "The undo step's name (default: the operation)."}
                }),
                &["file", "item", "op"],
            ),
            gfx_edit,
        )
        .approval(edit_approval),
    ]
}

fn load(ws: &Workspace, file: &str) -> Result<Document, String> {
    super::assets::load_doc(ws, file)
}

fn item<'d>(doc: &'d Document, name: &str) -> Result<&'d Item, String> {
    doc.get(name).ok_or_else(|| format!("no item {name:?}"))
}

fn gfx_pixel_info(ws: &mut Workspace, a: &Args) -> Result<ToolOutput, String> {
    let file = a.req_str("file")?;
    let doc = load(ws, file)?;
    let name = a.req_str("item")?;
    let mut out = String::new();
    match item(&doc, name)? {
        Item::Image(img) => {
            let flat = img.flattened();
            let mask = match (&flat.mask, img.outline) {
                (_, true) => "outline, kept as drawn",
                (None, _) => "none",
                (Some(_), _) => "drawn by hand or generated",
            };
            let _ = writeln!(out, "image {name} {}x{}: mask {mask}; {} pre-shifted copies", img.width(), img.height(), pixel::preshifts(img).len());
            for c in pixel::engine_costs(img) {
                let _ = writeln!(out, "  {}: {} ({})", c.engine, c.bytes.map_or("cannot draw this size".into(), |b| format!("{b} bytes")), c.note);
            }
        }
        Item::Tiles(t) => {
            let dups = pixel::tile_duplicates(t, true);
            let _ = writeln!(out, "tile set {name}: {} tiles of {}x{}, {} duplicates (flips counted)", t.tiles.len(), t.w, t.h, dups.len());
            for d in dups {
                let _ = writeln!(out, "  tile {} is tile {} {}", d.tile, d.of, d.flip.word());
            }
        }
        Item::Font(f) => {
            let w = pixel::glyph_widths(f);
            let _ = writeln!(out, "font {name}: {} characters from code {}, {} bytes", f.font.glyphs.len(), f.font.first, pixel::font_bytes(f).len());
            let widths: Vec<String> = w.iter().enumerate().map(|(i, w)| format!("{}:{w}", f.font.first as usize + i)).collect();
            let _ = writeln!(out, "  proportional widths (code:pixels): {}", widths.join(" "));
        }
        Item::Screen(s) => {
            let bytes = pixel::screen_to_bytes(s)?;
            let load = zx_gfx::loading::Loading::new(name, &bytes[..6912.min(bytes.len())]);
            let _ = writeln!(
                out,
                "screen {name}: {:?}, {} bytes as a file, {} clash cells on the 48K; loads from tape in {:.1} s (the picture from {:.1} s)",
                s.mode,
                bytes.len(),
                pixel::clash_cells(s, zx_assets::Target::Zx48),
                load.total_t() as f64 / 3_500_000.0,
                load.data_start_t() as f64 / 3_500_000.0
            );
        }
        other => {
            let _ = writeln!(out, "{name}: {} (not a pixel-editor kind)", other.kind().word());
        }
    }
    Ok(ToolOutput::text(out))
}

/// The edit as a gfx_propose input: the changed or added item's text.
fn as_proposal(ws: &Workspace, a: &Args) -> Result<Map<String, Value>, String> {
    let file = a.req_str("file")?;
    let name = a.req_str("item")?;
    let op = a.req_str("op")?;
    let doc = if ws.exists(file) { load(ws, file)? } else { Document::default() };
    let region = a.value("region").map(|r| {
        let n = |k: &str| r.get(k).and_then(Value::as_u64).unwrap_or(0) as usize;
        Region { x: n("x"), y: n("y"), w: n("w"), h: n("h") }
    });
    let plane = |it: &Item| -> Result<usize, String> {
        let p = a.int("plane").unwrap_or(0).max(0) as usize;
        Ok(match it {
            Item::Font(f) if a.has("plane") => p.checked_sub(f.font.first as usize).ok_or_else(|| format!("plane: the font starts at code {}", f.font.first))?,
            _ => p,
        })
    };
    let dx = a.int("dx").unwrap_or(0) as i32;
    let dy = a.int("dy").unwrap_or(0) as i32;
    let mut after = doc.clone();
    let (new_item, what) = match op {
        "flip_h" | "flip_v" | "rotate" | "shift" | "wrap" => {
            let it = item(&doc, name)?;
            let t = match op {
                "flip_h" => Transform::FlipH,
                "flip_v" => Transform::FlipV,
                "rotate" => Transform::Rotate,
                "shift" => Transform::Shift(dx, dy),
                _ => Transform::Wrap(dx, dy),
            };
            let p = plane(it)?;
            after.apply(&pixel::transform(&doc, name, p, region, t)?)?;
            (name.to_string(), format!("{op} {}", pixel::plane_name(it, p)))
        }
        "mask" => {
            let Item::Image(img) = item(&doc, name)? else { return Err(format!("{name}: masks are for images")) };
            let m = match a.str("mask").unwrap_or("outline") {
                "none" => Mask::None,
                "ink" => Mask::Ink,
                "filled" => Mask::Filled,
                "outline" => Mask::Outline,
                "auto_outline" => Mask::AutoOutline,
                m => return Err(format!("mask: unknown kind {m:?}")),
            };
            after.apply(&pixel::mask_op(img, m))?;
            (name.to_string(), format!("mask {}", m.label()))
        }
        "colour" => {
            let it = item(&doc, name)?;
            let p = plane(it)?;
            let img = pixel::plane_image(it, p).ok_or_else(|| format!("{name}: no picture {p}"))?;
            let cell_h = img.attrs.as_ref().map_or(8, |at| at.cell_h);
            let (cols, rows) = (img.width().div_ceil(8), img.height().div_ceil(cell_h));
            let c = a.value("cells");
            let n = |k: &str, d: usize| c.and_then(|c| c.get(k)).and_then(Value::as_u64).map_or(d, |v| v as usize);
            let (x0, y0) = (n("x", 0), n("y", 0));
            let (w, h) = (n("w", cols), n("h", rows));
            let cells: Vec<(usize, usize)> = (y0..(y0 + h).min(rows)).flat_map(|y| (x0..(x0 + w).min(cols)).map(move |x| (x, y))).collect();
            if cells.is_empty() {
                return Err(format!("cells: outside the item's {cols}x{rows} colour cells"));
            }
            let paint = AttrPaint { ink: a.int("ink").map(|v| v as u8), paper: a.int("paper").map(|v| v as u8), bright: a.value("bright").and_then(Value::as_bool), flash: a.value("flash").and_then(Value::as_bool) };
            if paint.ink.is_none() && paint.paper.is_none() && paint.bright.is_none() && paint.flash.is_none() {
                return Err("colour: give ink, paper, bright or flash".into());
            }
            after.apply(&pixel::attr_op(&doc, name, p, &cells, paint, cell_h, 0x38)?)?;
            (name.to_string(), format!("colour {} of {} cells", paint.describe(), cells.len()))
        }
        "dedupe_tiles" => {
            let Item::Tiles(t) = item(&doc, name)? else { return Err(format!("{name}: not a tile set")) };
            let gone = pixel::tile_duplicates(t, a.bool_or("flips", true));
            if gone.is_empty() {
                return Err(format!("{name}: no duplicate tiles"));
            }
            // Note: a map using the old tile numbers is not renumbered here.
            let (op, _remap) = pixel::dedupe_op(t, a.bool_or("flips", true));
            after.apply(&op)?;
            (name.to_string(), format!("remove {} duplicate tiles", gone.len()))
        }
        "cut_tiles" => {
            if doc.get(name).is_some() {
                return Err(format!("{name} exists: pick a new name"));
            }
            let from = a.req_str("from")?;
            let Item::Screen(sc) = item(&doc, from)? else { return Err(format!("{from}: not a screen")) };
            let (t, map) = pixel::tiles_from_screen(name, sc, a.int("size").unwrap_or(8) as usize, a.bool_or("flips", true))?;
            let n = t.tiles.len();
            after.apply(&zx_assets::Op::Put { item: Item::Tiles(t), at: None })?;
            (name.to_string(), format!("{n} tiles cut from {from} ({} map cells)", map.cells.len()))
        }
        "convert_picture" | "read_screen" => {
            if doc.get(name).is_some() {
                return Err(format!("{name} exists: pick a new name"));
            }
            let from = a.req_str("from")?;
            let bytes = ws.read(from)?;
            let screen = if op == "read_screen" {
                pixel::screen_from_bytes(name, &bytes)?
            } else {
                let img = zx_gfx::Image::decode_png(&bytes).map_err(|e| format!("{from}: {e} (PNG pictures here; the studio's converter also reads GIF and JPEG)"))?;
                let c = pixel::Convert {
                    mode: match a.str("mode").unwrap_or("standard") {
                        "timex" => ScreenMode::HiColour,
                        "ulaplus" => ScreenMode::UlaPlus,
                        _ => ScreenMode::Standard,
                    },
                    dither: match a.str("dither").unwrap_or("auto") {
                        "none" => Some(zx_gfx::Dither::None),
                        "ordered" => Some(zx_gfx::Dither::Bayer4),
                        "diffusion" => Some(zx_gfx::Dither::FloydSteinberg),
                        _ => None,
                    },
                    brightness: a.value("brightness").and_then(Value::as_f64).unwrap_or(0.0) as f32,
                    contrast: a.value("contrast").and_then(Value::as_f64).unwrap_or(1.0) as f32,
                    paper: a.bool_or("black_paper", false).then_some(0),
                    ..Default::default()
                };
                pixel::convert(name, &img.reduced(pixel::CONVERT_MAX_SIDE), &c).screen
            };
            after.apply(&zx_assets::Op::Put { item: Item::Screen(screen), at: None })?;
            (name.to_string(), format!("{op} {from}"))
        }
        o => return Err(format!("op: unknown {o:?} (one of {})", OPS.join(", "))),
    };
    let text = item_text(after.get(&new_item).ok_or("the edit lost the item")?);
    let mut m = Map::new();
    m.insert("file".into(), json!(file));
    m.insert("summary".into(), json!(a.str("summary").map(str::trim).filter(|s| !s.is_empty()).map_or(format!("{name}: {what}"), str::to_string)));
    m.insert("items".into(), json!(text));
    if a.has("preview") {
        m.insert("preview".into(), json!(true));
    }
    Ok(m)
}

fn edit_approval(ws: &Workspace, a: &Args) -> Vec<ApprovalRequest> {
    match as_proposal(ws, a) {
        Ok(m) => super::assets::propose_approval_for(ws, &Args(&m), "gfx_edit"),
        Err(_) => Vec::new(),
    }
}

fn gfx_edit(ws: &mut Workspace, a: &Args) -> Result<ToolOutput, String> {
    let m = as_proposal(ws, a)?;
    super::assets::propose(ws, &Args(&m))
}
