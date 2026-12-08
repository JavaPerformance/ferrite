//! Graphics studio tools (zx-assets): list, read, render, critique the
//! project's asset files (`.anim`, `.zxa`), and change them.
//!
//! `gfx_propose` is the one way the AI changes an asset: it is a write
//! like `write_file`, so the designer's approval card shows it first (the
//! file's text diff plus a picture of each changed item before and after,
//! with the cost) and the user accepts or rejects it; the graphics studio
//! takes an accepted change as one undo step "AI: …". Nothing applies
//! silently.

use std::fmt::Write as _;

use serde_json::{Value, json};
use zx_assets::cost::{KitCosts, fmt_bytes, fmt_pct, fmt_thousands, item_cost, zx0_size};
use zx_assets::critique::critique;
use zx_assets::cvd::{self, Vision};
use zx_assets::model::{Document, Item};
use zx_assets::proposal::{ChangeKind, Proposal as ChangeSet};
use zx_assets::render::{self, Look};
use zx_assets::target::{self, Target};
use zx_assets::text::{item_text, parse};
use zx_assets::{StyleSheet, is_asset_path};
use zx_gfx::Image;

use super::{ApprovalRequest, Args, Effect, ProposalPicture, Tool, ToolOutput, object};
use crate::workspace::Workspace;

const TARGETS: [&str; 7] = ["48k", "128k", "plus3", "timex-hicolour", "timex-hires", "ulaplus", "pentagon"];

pub fn tools() -> Vec<Tool> {
    let targets: Vec<Value> = TARGETS.iter().map(|t| json!(t)).collect();
    vec![
        Tool::new(
            "gfx_list",
            "List the project's graphics asset files (.anim, .zxa: sprite frames, animations, tile sets, fonts, \
             screens), the items in each, and the project's style sheet (sizes, outline, light, palette, budgets: \
             follow it).",
            Effect::ReadOnly,
            object(json!({}), &[]),
            gfx_list,
        ),
        Tool::new(
            "gfx_read",
            "Read items of a graphics asset file as text, the format gfx_propose takes. Images: a header line \
             (image NAME W H hot X Y box X Y W H shifts N [outline] [paper P] [ink I]) then one |row| per pixel \
             line: '#' ink, '.' paper (opaque), space transparent; 'outline' makes the mask from the ink with a \
             one-pixel border. 'layer NAME ink C' adds a layer drawn over the base where opaque. 'attrs 8' then \
             ': hex' lines sets attribute cells. Animations: show IMAGE FRAMES (50 a second), event N, loop STEP, \
             stop, hide. Without items, the whole file.",
            Effect::ReadOnly,
            object(
                json!({
                    "file": {"type": "string", "description": "Project-relative .anim or .zxa file."},
                    "items": {"type": "array", "items": {"type": "string"}, "maxItems": 64, "description": "Item names (default: all)."}
                }),
                &["file"],
            ),
            gfx_read,
        ),
        Tool::new(
            "gfx_render",
            "Render an item of a graphics asset file as an image: an image, an animation's frames in order, a \
             tile set, a font, a screen. With a target, the picture is what that machine shows (its colour cells: \
             8x8 on the 48K, 128K, +3, Pentagon and ULAplus, 8x1 on the Timex hi-colour screen, two colours on \
             Timex hi-res). compare renders several machines side by side. vision simulates colour blindness.",
            Effect::ReadOnly,
            object(
                json!({
                    "file": {"type": "string"},
                    "item": {"type": "string"},
                    "target": {"type": "string", "enum": targets.clone()},
                    "compare": {"type": "array", "items": {"type": "string", "enum": targets.clone()}, "maxItems": 7, "description": "Images: machines side by side, left to right."},
                    "scale": {"type": "integer", "minimum": 1, "maximum": 8, "description": "Pixels per Spectrum pixel (default 4)."},
                    "look": {"type": "string", "enum": ["spectrum", "editor"], "description": "spectrum (colours, default) or editor (black ink, grey paper, transparent checkered)."},
                    "vision": {"type": "string", "enum": ["normal", "protanopia", "deuteranopia", "tritanopia", "achromatopsia"]}
                }),
                &["file", "item"],
            ),
            gfx_render,
        ),
        Tool::new(
            "gfx_critique",
            "Check an item of a graphics asset file: colour clash on a machine (cells wanting more than one ink or \
             paper, or both BRIGHT levels), legibility at 1x (lone pixels, ink/paper contrast), silhouette (area, \
             holes, compactness), mask errors (ink where transparent, pinholes, stray mask), frame-to-frame change \
             of an animation (duplicates, jumps, hotspot drift), and the cost: bytes, ZX0-packed size, bank, and \
             T-states to draw from the Game Kit's routine contracts against the frame.",
            Effect::ReadOnly,
            object(
                json!({
                    "file": {"type": "string"},
                    "item": {"type": "string"},
                    "target": {"type": "string", "enum": targets},
                    "max_findings": {"type": "integer", "minimum": 1, "maximum": 200, "description": "Default 40."}
                }),
                &["file", "item"],
            ),
            gfx_critique,
        ),
        Tool::new(
            "gfx_propose",
            "Change a graphics asset file: items as gfx_read text (each replaces the item of its name or is \
             added), renames and removals, applied as one change. The user approves it first, seeing before and \
             after pictures and the cost; the studio's editor takes it as one undo step. Everything is checked \
             first (sizes, names, animations showing images that exist): a mistake comes back as an error and \
             nothing changes. A file that does not exist yet is created. Prefer it to write_file for .anim and \
             .zxa files: other items keep their exact text.",
            Effect::Writes,
            object(
                json!({
                    "file": {"type": "string", "description": "Project-relative .anim or .zxa file."},
                    "summary": {"type": "string", "description": "What it does, in a short line (the undo step's name)."},
                    "items": {"type": "string", "description": "Item blocks as gfx_read shows them."},
                    "rename": {
                        "type": "array", "maxItems": 32,
                        "items": {"type": "object", "properties": {"from": {"type": "string"}, "to": {"type": "string"}}, "required": ["from", "to"], "additionalProperties": false}
                    },
                    "remove": {"type": "array", "items": {"type": "string"}, "maxItems": 64},
                    "preview": {"type": "boolean", "description": "Also return the changed items as a picture. Default false."}
                }),
                &["file", "summary"],
            ),
            gfx_propose,
        )
        .approval(propose_approval),
    ]
}

/// The project's style sheet, if it has one.
pub(crate) fn style_sheet(ws: &Workspace) -> Result<Option<(String, StyleSheet)>, String> {
    for p in zx_assets::style::PATHS {
        if ws.exists(p) {
            let s = StyleSheet::parse(&ws.read_text(p)?).map_err(|e| format!("{p}: {e}"))?;
            return Ok(Some((p.to_string(), s)));
        }
    }
    Ok(None)
}

fn style_or_default(ws: &Workspace) -> StyleSheet {
    style_sheet(ws).ok().flatten().map(|(_, s)| s).unwrap_or_default()
}

fn asset_file(file: &str) -> Result<(), String> {
    if !is_asset_path(file) {
        return Err(format!("'{file}': graphics asset files end in .anim or .zxa"));
    }
    Ok(())
}

pub(crate) fn load_doc(ws: &Workspace, file: &str) -> Result<Document, String> {
    asset_file(file)?;
    load(ws, file)
}

fn load(ws: &Workspace, file: &str) -> Result<Document, String> {
    asset_file(file)?;
    parse(&ws.read_text(file)?).map_err(|e| format!("{file}: {e}"))
}

fn target_arg(a: &Args, doc: &Document, style: &StyleSheet) -> Result<Target, String> {
    match a.str("target") {
        Some(t) => Target::from_word(t).ok_or_else(|| format!("target '{t}': {}", Target::words())),
        None => Ok(doc.target.or(style.target).unwrap_or(Target::Zx48)),
    }
}

fn describe_item(it: &Item) -> String {
    match it {
        Item::Image(i) => match &i.mirror_of {
            Some(of) => format!("image {} (mirror of {of})", i.name),
            None => format!(
                "image {} {}x{}{}{}",
                i.name,
                i.width(),
                i.height(),
                if i.layers.len() > 1 { format!(", {} layers", i.layers.len()) } else { String::new() },
                if i.attrs.is_some() { ", attributes" } else { "" }
            ),
        },
        Item::Anim(a) => format!("anim {} ({} steps, {} frames at {} fps)", a.name, a.steps.len(), a.duration(), a.fps),
        Item::Tiles(t) => format!("tiles {} ({} of {}x{})", t.name, t.tiles.len(), t.w, t.h),
        Item::Font(f) => format!("font {} ({} characters from {})", f.name, f.font.glyphs.len(), f.font.first),
        Item::Screen(s) => format!("screen {} ({})", s.name, s.mode.word()),
        Item::Stub(s) if s.kind == zx_assets::model::Kind::Map => match zx_assets::map::MapItem::from_stub(s) {
            Ok(m) => format!(
                "map {} ({}, {} rooms of {}x{} meta-tiles, {} on the 48K, tiles {}; the map editor edits it, make_map adds rooms)",
                m.name,
                m.kind.word(),
                m.rooms.len(),
                m.size.0,
                m.size.1,
                m.rooms.iter().filter(|r| r.on48).count(),
                m.tiles
            ),
            Err(e) => format!("map {} (does not read: {e})", s.name),
        },
        Item::Stub(s) => format!("{} {} (not editable yet)", s.kind.word(), s.name),
    }
}

fn gfx_list(ws: &mut Workspace, _: &Args) -> Result<ToolOutput, String> {
    let mut files = Vec::new();
    super::files::walk(ws, ws.root(), true, &mut files, 0);
    let mut out = String::new();
    let mut n = 0;
    for (f, _) in files.iter().filter(|(f, _)| is_asset_path(f)) {
        n += 1;
        match load(ws, f) {
            Ok(d) => {
                let _ = writeln!(
                    out,
                    "{f}: format {}{}{}",
                    d.written_format(),
                    d.target.map(|t| format!(", target {}", t.word())).unwrap_or_default(),
                    d.bank.map(|b| format!(", bank {b}")).unwrap_or_default()
                );
                for it in &d.items {
                    let _ = writeln!(out, "  {}", describe_item(it));
                }
            }
            Err(e) => {
                let _ = writeln!(out, "{f}: cannot be read: {e}");
            }
        }
    }
    if n == 0 {
        out += "No graphics asset files (.anim, .zxa) yet: gfx_propose with a new file name creates one.\n";
    }
    match style_sheet(ws) {
        Ok(Some((p, s))) => {
            let _ = writeln!(out, "\nStyle sheet {p}: {}", s.describe());
        }
        Ok(None) => out += "\nNo style sheet (gfx/style.txt).\n",
        Err(e) => {
            let _ = writeln!(out, "\nStyle sheet: {e}");
        }
    }
    Ok(ToolOutput::text(out))
}

fn gfx_read(ws: &mut Workspace, a: &Args) -> Result<ToolOutput, String> {
    let file = a.req_str("file")?;
    let doc = load(ws, file)?;
    let names = a.strings("items");
    if names.is_empty() {
        return Ok(ToolOutput::text(doc.to_text()));
    }
    let mut out = String::new();
    for n in &names {
        let it = doc.get(n).ok_or_else(|| format!("{file} has no item {n} (it has: {})", doc.items.iter().map(|i| i.name()).collect::<Vec<_>>().join(", ")))?;
        out += &item_text(it);
        out.push('\n');
    }
    Ok(ToolOutput::text(out))
}

/// Nearest-neighbour scaling by separate factors.
fn scale_xy(img: &Image, sx: usize, sy: usize) -> Image {
    let (sx, sy) = (sx.max(1), sy.max(1));
    let mut out = Image::new(img.width * sx, img.height * sy);
    for y in 0..img.height {
        for x in 0..img.width {
            out.fill_rect(x * sx, y * sy, sx, sy, img.get(x, y));
        }
    }
    out
}

/// An image as a machine shows it, at `scale` (hi-res pixels are half as
/// wide, so the picture keeps its shape).
pub(crate) fn machine_picture(img: &zx_assets::ImageItem, t: Target, style: &StyleSheet, scale: usize) -> Image {
    let d = target::derive(img, t, style.ink_or_default(), style.paper_or_default(), 0);
    let r = d.render();
    if d.hires_ink.is_some() {
        let sx = scale.div_ceil(2);
        scale_xy(&r, sx, 2 * sx)
    } else {
        r.scaled(scale)
    }
}

fn png(out: ToolOutput, img: &Image) -> ToolOutput {
    out.with_image(img.encode_png(), img.width as u32, img.height as u32)
}

fn gfx_render(ws: &mut Workspace, a: &Args) -> Result<ToolOutput, String> {
    let file = a.req_str("file")?;
    let name = a.req_str("item")?;
    let doc = load(ws, file)?;
    let style = style_or_default(ws);
    let it = doc.get(name).ok_or_else(|| format!("{file} has no item {name}"))?;
    let scale = a.u64_or("scale", 4).clamp(1, 8) as usize;
    let vision = a.str("vision").and_then(Vision::from_word).unwrap_or(Vision::Normal);
    let compare: Vec<Target> = a.strings("compare").iter().filter_map(|w| Target::from_word(w)).collect();
    let mut text;
    let img = if let (Item::Image(i), false) = (it, compare.is_empty() && a.str("target").is_none()) {
        let ts = if compare.is_empty() { vec![target_arg(a, &doc, &style)?] } else { compare };
        let parts: Vec<Image> = ts.iter().map(|&t| machine_picture(i, t, &style, scale)).collect();
        text = format!("{name} as {} shows it", ts.iter().map(|t| t.name()).collect::<Vec<_>>().join(", then "));
        render::sheet(&parts, 4 * scale)
    } else {
        let look = match a.str("look") {
            Some("editor") => Look::editor(scale),
            _ => Look::spectrum(scale, style.ink_or_default(), style.paper_or_default()),
        };
        text = format!("{} at {scale}x", describe_item(it));
        if let Item::Anim(an) = it {
            let frames: Vec<String> = an.spans().iter().map(|s| format!("{} ({} frames)", s.1, s.3)).collect();
            let _ = write!(text, "; frames left to right: {}", frames.join(", "));
        }
        render::item(&doc, it, look)
    };
    let img = cvd::simulate(&img, vision);
    if vision != Vision::Normal {
        let _ = write!(text, "; as seen with {}", vision.label());
    }
    Ok(png(ToolOutput::text(text), &img))
}

fn gfx_critique(ws: &mut Workspace, a: &Args) -> Result<ToolOutput, String> {
    let file = a.req_str("file")?;
    let name = a.req_str("item")?;
    let doc = load(ws, file)?;
    let style = style_or_default(ws);
    let t = target_arg(a, &doc, &style)?;
    let c = critique(&doc, name, t, &style)?;
    let max = a.u64_or("max_findings", 40) as usize;
    let mut out = format!("{name} on {}: {} errors, {} warnings\n", t.name(), c.errors(), c.warnings());
    out += &c.to_text(max);
    let it = doc.get(name).ok_or_else(|| format!("no item {name}"))?;
    let r = item_cost(&doc, it, t, &style, KitCosts::builtin());
    let _ = writeln!(out, "cost: {} ({}), ZX0 {}, {}", fmt_bytes(r.bytes), r.bytes, fmt_bytes(zx0_size(&r.data)), r.bank);
    if let Some(d) = &r.draw {
        let _ = writeln!(
            out,
            "draw: {}{} T {} ({} of a {} T frame); {}",
            fmt_thousands(d.lo as u64),
            if d.hi != d.lo { format!("-{}", fmt_thousands(d.hi as u64)) } else { String::new() },
            d.per,
            fmt_pct(r.draw_pct().unwrap_or(0.0)),
            fmt_thousands(r.frame_t as u64),
            d.source
        );
    }
    if let zx_assets::cost::Budget::Over { bytes, draw_pct } = r.budget {
        let _ = writeln!(out, "over the style sheet's budget: {bytes} bytes, {draw_pct:.1} points of a frame");
    }
    Ok(ToolOutput::text(out))
}

/// What a proposal would do: the file's new text, a picture of the items
/// before and after, and a line on each change.
struct Plan {
    after: String,
    pictures: Vec<ProposalPicture>,
    lines: Vec<String>,
}

fn plan(ws: &Workspace, a: &Args) -> Result<Plan, String> {
    let file = a.req_str("file")?;
    asset_file(file)?;
    ws.resolve(file)?;
    let doc = if ws.exists(file) { load(ws, file)? } else { Document::default() };
    let summary = a.req_str("summary")?.trim();
    if summary.is_empty() {
        return Err("summary: say what the change does".into());
    }
    let mut p = ChangeSet::new("ai", file, summary);
    p.items = a.str("items").unwrap_or("").to_string();
    for r in a.array("rename") {
        let (Some(f), Some(t)) = (r.get("from").and_then(Value::as_str), r.get("to").and_then(Value::as_str)) else { continue };
        p.renames.push((f.to_string(), t.to_string()));
    }
    p.removes = a.strings("remove");
    let style = style_or_default(ws);
    let t = doc.target.or(style.target).unwrap_or(Target::Zx48);
    let pv = p.preview(&doc, t, &style, 4)?;
    let mut lines = Vec::new();
    for c in &pv.changes {
        lines.push(format!(
            "{} {}{}{}",
            c.kind.word(),
            c.name,
            if c.changed_px > 0 { format!(": {} pixels", c.changed_px) } else { String::new() },
            if c.cost.is_empty() { String::new() } else { format!("; {}", c.cost) }
        ));
    }
    let pictures = pv
        .changes
        .iter()
        .filter(|c| c.kind != ChangeKind::Renamed)
        .take(16)
        .map(|c| ProposalPicture {
            label: format!("{} ({})", c.name, c.kind.word()),
            before: c.before.as_ref().map(Image::encode_png),
            after: c.after.as_ref().map(Image::encode_png),
            note: format!("{}{}", if c.changed_px > 0 { format!("{} pixels; ", c.changed_px) } else { String::new() }, c.cost),
        })
        .collect();
    Ok(Plan { after: pv.after.to_text(), pictures, lines })
}

/// The designer's approval card for a proposal: the file's text diff, the
/// pictures before and after, and what changes in the summary line.
fn propose_approval(ws: &Workspace, a: &Args) -> Vec<ApprovalRequest> {
    propose_approval_for(ws, a, "gfx_propose")
}

/// gfx_propose's approval card, for it and gfx_edit (U5.1), which makes
/// its input.
pub(crate) fn propose_approval_for(ws: &Workspace, a: &Args, tool: &str) -> Vec<ApprovalRequest> {
    let file = a.str("file").unwrap_or("");
    // An invalid proposal asks nothing: the tool fails and says why.
    let Ok(p) = plan(ws, a) else { return Vec::new() };
    let mut v = super::files::write_approval_with(ws, tool, file, Some(p.after.into_bytes()));
    for r in &mut v {
        r.summary = format!("{}: {} ({})", r.summary, a.str("summary").unwrap_or("").trim(), p.lines.join("; "));
        if let Some(prop) = &mut r.proposal {
            prop.pictures = p.pictures.clone();
        }
    }
    v
}

fn gfx_propose(ws: &mut Workspace, a: &Args) -> Result<ToolOutput, String> {
    propose(ws, a)
}

/// gfx_propose's write, for it and gfx_edit.
pub(crate) fn propose(ws: &mut Workspace, a: &Args) -> Result<ToolOutput, String> {
    let file = a.req_str("file")?;
    let p = plan(ws, a)?;
    let existed = ws.write(file, p.after.as_bytes())?;
    // The graphics studio names the undo step after it ("AI: …").
    let _ = ws.write_internal(zx_assets::proposal::LAST_CHANGE, format!("{file}\n{}\n", a.req_str("summary")?.trim()).as_bytes());
    let mut out = format!("{} {file}: {}\n", if existed { "Changed" } else { "Created" }, a.req_str("summary")?.trim());
    for l in &p.lines {
        let _ = writeln!(out, "  {l}");
    }
    let mut res = ToolOutput::text(out);
    if a.bool_or("preview", false) {
        let parts: Vec<Image> = p.pictures.iter().filter_map(|x| x.after.as_ref()).filter_map(|b| Image::decode_png(b).ok()).collect();
        if !parts.is_empty() {
            res = png(res, &render::sheet(&parts, 16));
        }
    }
    Ok(res)
}
