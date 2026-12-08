//! The map tool (U5.4): `make_map` makes rooms for a map of a graphics
//! asset file from a description, with `zx_assets::map::make` (the map
//! studio's "New rooms from a description"): the map's own meta-tiles,
//! kept only when the reachability check with the map's physics reaches
//! every room and item. Like `gfx_propose` it is a write the person
//! approves first, seeing each new room and the world before and after;
//! the graphics studio takes it as one undo step "AI: …".

use std::fmt::Write as _;

use serde_json::json;
use zx_assets::StyleSheet;
use zx_assets::map::make::{GenSpec, Generated, generate};
use zx_assets::map::{MapItem, export};
use zx_assets::model::{Document, Item, Kind, TilesItem};
use zx_assets::text::parse;
use zx_assets::{is_asset_path, render};
use zx_gfx::Image;

use super::{ApprovalRequest, Args, Effect, ProposalPicture, Tool, ToolOutput, object};
use crate::workspace::Workspace;

pub fn tools() -> Vec<Tool> {
    vec![
        Tool::new(
            "make_map",
            "Make rooms for a flick-screen map (a `map` item of a .zxa file: the Game Kit's maps, edited in the \
             graphics studio's map editor) from a description: how many rooms, ladders, slopes, spikes or lava, a \
             tower or a corridor. The rooms are built with the map's own meta-tiles (made from the tiles item's \
             flagged tiles when missing), laid out to the right of the map's rooms (below them for a tower), linked \
             by the grid, with items to collect, and kept only when the reachability check (the Kit's platform \
             physics: walks, jumps, climbs) reaches every room and item. A map that does not exist yet is created \
             from a tiles item of the file (tiles with flags solid, platform, ladder...), its start in the first \
             room. The user approves the change first, seeing each new room and the world before and after; \
             nothing else of the file changes. Same inputs, same rooms: change the seed for others.",
            Effect::Writes,
            object(
                json!({
                    "file": {"type": "string", "description": "Project-relative .zxa file holding the map (and its tiles item)."},
                    "map": {"type": "string", "description": "The map item's name; a new map when the file has none of that name."},
                    "description": {"type": "string", "description": "A few words: \"6 rooms, a tower with ladders and spikes\"."},
                    "rooms": {"type": "integer", "minimum": 1, "maximum": 32, "description": "Rooms to add (default: the number in the description, else 4)."},
                    "rooms48": {"type": "integer", "minimum": 0, "maximum": 32, "description": "How many of them (the first) are on the 48K too; the others are 128K only. Default 0."},
                    "seed": {"type": "integer", "minimum": 0, "maximum": 1000000, "description": "Default 1."},
                    "tiles": {"type": "string", "description": "A new map's tiles item (default: the file's first tiles item)."},
                    "style": {"type": "string", "description": "Project-relative style sheet for the colours of meta-tiles it has to make (default: the project's, gfx/style.txt)."},
                    "preview": {"type": "boolean", "description": "Also return the world after as a picture. Default false."}
                }),
                &["file", "map", "description"],
            ),
            make_map,
        )
        .approval(make_map_approval),
    ]
}

/// Spectrum colours (bright is index + 8).
fn rgba(c: u8) -> [u8; 4] {
    let [r, g, b] = zx_gfx::palette::PALETTE[(c & 15) as usize];
    [r, g, b, 255]
}

/// The map rows of room `r` as the Kit shows them: 16 px meta-tiles in
/// their attributes (the HUD rows above left out).
pub fn room_picture(map: &MapItem, tiles: Option<&TilesItem>, r: usize) -> Image {
    let (w, h) = (map.size.0 * 16, map.size.1 * 16);
    let mut img = Image::filled(w, h, [34, 36, 44, 255]);
    if r >= map.rooms.len() {
        return img;
    }
    let lines: Vec<[u8; 8]> = tiles.map(|t| t.tiles.iter().map(|x| export::tile_lines(&x.sprite)).collect()).unwrap_or_default();
    let (g, a) = export::room_cells(map, r);
    let top = map.top_row();
    for cy in top..24 {
        for cx in 0..32 {
            let i = cy * 32 + cx;
            let gl = lines.get(g[i].wrapping_sub(map.glyph0) as usize).copied().unwrap_or([0; 8]);
            let at = a[i];
            let bright = (at >> 6) & 1;
            let (ink, paper) = (rgba((at & 7) | bright << 3), rgba(((at >> 3) & 7) | bright << 3));
            for (yy, l) in gl.iter().enumerate() {
                for xx in 0..8 {
                    let (x, y) = (cx * 8 + xx, (cy - top) * 8 + yy);
                    if x < w && y < h {
                        img.set(x, y, if l & (0x80 >> xx) != 0 { ink } else { paper });
                    }
                }
            }
        }
    }
    img
}

/// Every room at its grid place, `scale` 1 or a half (`half`), 4 px apart;
/// `mark` rooms framed in white.
pub fn world_picture(map: &MapItem, tiles: Option<&TilesItem>, mark: &[String], half: bool) -> Image {
    if map.rooms.is_empty() {
        return Image::filled(64, 44, [20, 21, 25, 255]);
    }
    let x0 = map.rooms.iter().map(|r| r.at.0).min().unwrap_or(0);
    let y0 = map.rooms.iter().map(|r| r.at.1).min().unwrap_or(0);
    let cols = (map.rooms.iter().map(|r| r.at.0).max().unwrap_or(0) - x0 + 1) as usize;
    let rows = (map.rooms.iter().map(|r| r.at.1).max().unwrap_or(0) - y0 + 1) as usize;
    let f = if half { 2 } else { 1 };
    let (rw, rh) = (map.size.0 * 16 / f, map.size.1 * 16 / f);
    let gap = 4;
    let mut img = Image::filled(cols * (rw + gap) + gap, rows * (rh + gap) + gap, [20, 21, 25, 255]);
    for (i, r) in map.rooms.iter().enumerate() {
        let pic = room_picture(map, tiles, i);
        let (ox, oy) = (gap + (r.at.0 - x0) as usize * (rw + gap), gap + (r.at.1 - y0) as usize * (rh + gap));
        for y in 0..rh {
            for x in 0..rw {
                img.set(ox + x, oy + y, pic.get(x * f, y * f));
            }
        }
        if mark.contains(&r.name) {
            let white = [255, 255, 255, 255];
            for x in 0..rw + 2 {
                img.set(ox + x - 1, oy - 1, white);
                img.set(ox + x - 1, oy + rh, white);
            }
            for y in 0..rh + 2 {
                img.set(ox - 1, oy + y - 1, white);
                img.set(ox + rw, oy + y - 1, white);
            }
        }
    }
    img
}

/// What the call would do.
struct Plan {
    file: String,
    after: String,
    made: Generated,
    created_map: bool,
    pictures: Vec<ProposalPicture>,
    summary: String,
}

fn style_arg(ws: &Workspace, a: &Args) -> Result<Option<StyleSheet>, String> {
    match a.str("style") {
        Some(p) => StyleSheet::parse(&ws.read_text(p)?).map(Some).map_err(|e| format!("{p}: {e}")),
        None => Ok(super::assets::style_sheet(ws)?.map(|(_, s)| s)),
    }
}

fn plan(ws: &Workspace, a: &Args) -> Result<Plan, String> {
    let file = a.req_str("file")?.to_string();
    if !is_asset_path(&file) || !file.ends_with(".zxa") {
        return Err(format!("'{file}': maps live in .zxa files"));
    }
    ws.resolve(&file)?;
    let mut doc = if ws.exists(&file) { parse(&ws.read_text(&file)?).map_err(|e| format!("{file}: {e}"))? } else { Document::default() };
    let name = a.req_str("map")?.trim().to_string();
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Err(format!("map '{name}': a name is letters, digits and _"));
    }
    let description = a.req_str("description")?.trim().to_string();
    let (base, created_map) = match doc.get(&name) {
        Some(it) if it.kind() == Kind::Map => (MapItem::find(&doc, &name)?, false),
        Some(it) => return Err(format!("{file}: {name} is {} {}, not a map", it.kind().word(), name)),
        None => {
            let tiles = match a.str("tiles") {
                Some(t) => t.to_string(),
                None => doc
                    .items
                    .iter()
                    .find_map(|i| if let Item::Tiles(t) = i { Some(t.name.clone()) } else { None })
                    .ok_or_else(|| format!("{file} has no tiles item for a new map: make one first with gfx_propose (tiles with flags solid, platform, ladder, hazard)"))?,
            };
            if !matches!(doc.get(&tiles), Some(Item::Tiles(_))) {
                return Err(format!("{file} has no tiles item {tiles}"));
            }
            // MapItem::new has a blank room r0: the generator lays out a
            // fresh map (and its start) when it has none.
            let mut m = MapItem::new(&name, &tiles);
            m.rooms.clear();
            (m, true)
        }
    };
    if doc.format < 2 {
        doc.format = 2;
    }
    let style = style_arg(ws, a)?;
    let rooms = a.int("rooms").map_or(0, |n| n.max(0) as usize);
    let spec = GenSpec {
        description: description.clone(),
        rooms,
        rooms48: Some(a.int("rooms48").map_or(0, |n| n.max(0) as usize)),
        seed: a.u64_or("seed", 1),
        prefix: if created_map { "room".into() } else { format!("{name}_") },
    };
    let made = generate(&doc, &base, &spec, style.as_ref())?;
    let mut after = doc.clone();
    match after.items.iter().position(|i| i.name() == name) {
        Some(i) => after.items[i] = made.map.to_item(),
        None => after.items.push(made.map.to_item()),
    }
    let tiles = after.items.iter().find_map(|i| if let Item::Tiles(t) = i { (t.name == made.map.tiles).then_some(t) } else { None });
    let mut pictures = Vec::new();
    let half = made.map.rooms.len() > 12;
    pictures.push(ProposalPicture {
        label: format!("{name} ({})", if created_map { "added" } else { "changed" }),
        before: (!created_map).then(|| world_picture(&base, tiles, &[], half).encode_png()),
        after: Some(world_picture(&made.map, tiles, &made.new_rooms, half).encode_png()),
        note: format!("{} new rooms (framed); {}", made.new_rooms.len(), made.summary),
    });
    for n in made.new_rooms.iter().take(12) {
        let Some(i) = made.map.room_index(n) else { continue };
        let r = &made.map.rooms[i];
        pictures.push(ProposalPicture {
            label: format!("room {n} (added)"),
            before: None,
            after: Some(room_picture(&made.map, tiles, i).scaled(2).encode_png()),
            note: format!("at {},{}{}; {} entities", r.at.0, r.at.1, if r.on48 { ", on the 48K" } else { ", 128K only" }, r.ents.len()),
        });
    }
    let summary = format!("Make {} rooms on map {name}: {}", made.new_rooms.len(), description.lines().next().unwrap_or("").chars().take(60).collect::<String>());
    Ok(Plan { file, after: after.to_text(), made, created_map, pictures, summary })
}

/// The approval card: the file's text diff, the world before and after,
/// each new room, and the reachability in the summary line.
fn make_map_approval(ws: &Workspace, a: &Args) -> Vec<ApprovalRequest> {
    let file = a.str("file").unwrap_or("");
    // A call that cannot work asks nothing: the tool fails and says why.
    let Ok(p) = plan(ws, a) else { return Vec::new() };
    let mut v = super::files::write_approval_with(ws, "make_map", file, Some(p.after.into_bytes()));
    for r in &mut v {
        r.summary = format!("{}: {} ({}{})", r.summary, p.summary, if p.made.reachable { "" } else { "NOT ALL REACHABLE: " }, p.made.summary);
        if let Some(prop) = &mut r.proposal {
            prop.pictures = p.pictures.clone();
        }
    }
    v
}

fn make_map(ws: &mut Workspace, a: &Args) -> Result<ToolOutput, String> {
    let p = plan(ws, a)?;
    let existed = ws.write(&p.file, p.after.as_bytes())?;
    // The graphics studio names the undo step after it ("AI: …").
    let _ = ws.write_internal(zx_assets::proposal::LAST_CHANGE, format!("{}\n{}\n", p.file, p.summary).as_bytes());
    let m = &p.made.map;
    let mut out = format!("{} {}: {}\n", if existed { "Changed" } else { "Created" }, p.file, p.summary);
    if p.created_map {
        let _ = writeln!(out, "New map {} on tiles {}; start in {} at {},{}", m.name, m.tiles, m.start.0, m.start.1, m.start.2);
    }
    let _ = writeln!(out, "New rooms: {}", p.made.new_rooms.iter().map(|n| m.room(n).map_or(n.clone(), |r| format!("{n} at {},{}{}", r.at.0, r.at.1, if r.on48 { " (48K)" } else { "" }))).collect::<Vec<_>>().join(", "));
    let _ = writeln!(out, "Reachability: {} ({})", p.made.summary, if p.made.reachable { "every room and item reached" } else { "not everything is reachable: try another seed or fix it in the map editor" });
    for n in &p.made.notes {
        let _ = writeln!(out, "  {n}");
    }
    let problems = m.check(None);
    if !problems.is_empty() {
        let _ = writeln!(out, "The map's checks: {}", problems.join("; "));
    }
    let _ = writeln!(out, "{} rooms in all ({} on the 48K). Read it with gfx_read, see it with gfx_render (the tiles) or in the map editor.", m.rooms.len(), m.rooms.iter().filter(|r| r.on48).count());
    let mut res = ToolOutput::text(out);
    if a.bool_or("preview", false)
        && let Some(png) = p.pictures.first().and_then(|x| x.after.clone())
        && let Ok(img) = Image::decode_png(&png)
    {
        let img = render::sheet(&[img], 4);
        res = res.with_image(img.encode_png(), img.width as u32, img.height as u32);
    }
    Ok(res)
}
