//! The map tool (make_map) on a project, as a model would call it: no
//! model involved (the calls are scripted), no network.

use std::path::PathBuf;

use ferrite_ai::Workspace;
use ferrite_ai::tools::{ApprovalKind, Effect, Registry};
use serde_json::{Value, json};
use zx_assets::map::MapItem;
use zx_assets::model::{Document, Item, Tile, TilesItem};

fn tmp(name: &str) -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("ferrite-ai-maps-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("gfx")).unwrap();
    d
}

/// A .zxa with a tiles item whose tiles have the map's flags (blank,
/// solid, platform, ladder, hazard, two slopes).
fn tiles_doc() -> Document {
    let e = "........";
    let mk = |rows: [&str; 8], flags: &[&str]| Tile { sprite: zx_gfx::Sprite::from_ascii(&rows), flags: flags.iter().map(|s| s.to_string()).collect() };
    let tiles = vec![
        mk([e; 8], &[]),
        mk(["########", "#.#.#.#.", "########", ".#.#.#.#", "########", "#.#.#.#.", "########", ".#.#.#.#"], &["solid"]),
        mk(["########", "#..#..#.", e, e, e, e, e, e], &["platform"]),
        mk(["#......#", "########", "#......#", "#......#", "#......#", "########", "#......#", "#......#"], &["ladder"]),
        mk([e, e, e, e, "...#...#", "..##..##", ".###.###", "########"], &["hazard"]),
        mk([".......#", "......##", ".....###", "....####", "...#####", "..######", ".#######", "########"], &["slope_r"]),
        mk(["#.......", "##......", "###.....", "####....", "#####...", "######..", "#######.", "########"], &["slope_l"]),
    ];
    let mut doc = Document::default();
    doc.format = 2;
    doc.items.push(Item::Tiles(TilesItem { name: "tiles".into(), w: 8, h: 8, tiles }));
    doc
}

fn project(name: &str) -> (PathBuf, Workspace) {
    let dir = tmp(name);
    std::fs::write(dir.join("gfx/world.zxa"), tiles_doc().to_text()).unwrap();
    std::fs::write(dir.join("gfx/style.txt"), "format 1\ntarget 48k\npaper 0\nink 7\n").unwrap();
    let ws = Workspace::new(&dir).unwrap();
    (dir, ws)
}

fn call(r: &Registry, ws: &mut Workspace, name: &str, input: Value) -> ferrite_ai::ToolOutput {
    let out = r.call(ws, name, &input);
    eprintln!("--- {name} {input}\n{}", out.text_content());
    out
}

fn read_map(dir: &std::path::Path, name: &str) -> (Document, MapItem) {
    let doc = zx_assets::text::parse(&std::fs::read_to_string(dir.join("gfx/world.zxa")).unwrap()).unwrap();
    let m = MapItem::find(&doc, name).unwrap();
    (doc, m)
}

#[test]
fn make_map_is_a_write_with_a_schema() {
    let r = Registry::new();
    let t = r.get("make_map").expect("make_map registered");
    assert_eq!(t.effect, Effect::Writes);
    assert_eq!(t.schema.get("additionalProperties"), Some(&json!(false)));
    assert!(r.validate("make_map", &json!({"file": "gfx/world.zxa", "map": "world", "description": "4 rooms", "rooms": 4, "rooms48": 2, "seed": 3})).is_ok());
    assert!(r.validate("make_map", &json!({"file": "gfx/world.zxa", "map": "world"})).is_err(), "a description is required");
    assert!(r.validate("make_map", &json!({"file": "gfx/world.zxa", "map": "world", "description": "x", "rooms": 99})).is_err());
}

/// A new map from the file's tiles: the approval card shows the world
/// and each room, the write adds the map item and nothing else changes,
/// every room and item is reachable, and gfx_list describes it.
#[test]
fn a_new_map_from_a_description() {
    let (dir, mut ws) = project("new");
    let r = Registry::new();
    let before = std::fs::read_to_string(dir.join("gfx/world.zxa")).unwrap();
    let input = json!({"file": "gfx/world.zxa", "map": "world", "description": "4 rooms with ladders and spikes", "rooms48": 2, "seed": 7, "preview": true});
    let reqs = r.approvals(&ws, "make_map", &input);
    assert_eq!(reqs.len(), 1, "{reqs:?}");
    let q = &reqs[0];
    assert_eq!(q.kind, ApprovalKind::OverwriteFile { path: "gfx/world.zxa".into() });
    assert!(q.summary.contains("Make 4 rooms on map world") && q.summary.contains("rooms reached"), "{}", q.summary);
    let p = q.proposal.as_ref().expect("the change up front");
    assert_eq!(p.before.as_deref(), Some(before.as_bytes()));
    assert_eq!(p.pictures.len(), 5, "the world and each room");
    assert!(p.pictures[0].before.is_none() && p.pictures[0].after.is_some() && p.pictures[0].label == "world (added)");
    assert!(p.pictures[1..].iter().all(|x| x.label.starts_with("room ") && x.after.is_some()));
    assert!(p.pictures[1].note.contains("on the 48K"), "{}", p.pictures[1].note);
    let out = call(&r, &mut ws, "make_map", input);
    assert!(!out.is_error, "{}", out.text_content());
    let text = out.text_content();
    assert!(text.contains("Changed gfx/world.zxa") && text.contains("New map world on tiles tiles") && text.contains("Reachability: 128K: 4 of 4 rooms reached"), "{text}");
    assert!(text.contains("every room and item reached"), "{text}");
    assert_eq!(out.images().count(), 1);
    // What was approved is what was written.
    assert_eq!(std::fs::read(dir.join("gfx/world.zxa")).unwrap(), p.after);
    let (doc, m) = read_map(&dir, "world");
    assert_eq!(doc.items.len(), 2);
    assert_eq!(doc.items[0], tiles_doc().items[0], "the tiles are untouched");
    assert_eq!(m.rooms.len(), 4);
    assert_eq!(m.rooms.iter().filter(|r| r.on48).count(), 2);
    assert!(m.room(&m.start.0).is_some());
    assert!(m.check(Some(&doc)).is_empty(), "{:?}", m.check(Some(&doc)));
    let list = call(&r, &mut ws, "gfx_list", json!({})).text_content();
    assert!(list.contains("map world (flick, 4 rooms of 16x11 meta-tiles, 2 on the 48K, tiles tiles"), "{list}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// More rooms for a map that has some: the old rooms stay as they were,
/// the new ones go to their right, the card shows the world before and
/// after; the same seed makes the same rooms.
#[test]
fn more_rooms_for_a_map() {
    let (dir, mut ws) = project("more");
    let r = Registry::new();
    assert!(!call(&r, &mut ws, "make_map", json!({"file": "gfx/world.zxa", "map": "world", "description": "2 rooms", "seed": 1})).is_error);
    let (_, first) = read_map(&dir, "world");
    let input = json!({"file": "gfx/world.zxa", "map": "world", "description": "a corridor with slopes", "rooms": 3, "seed": 5});
    let q = r.approvals(&ws, "make_map", &input).remove(0);
    let p = q.proposal.unwrap();
    assert_eq!(p.pictures[0].label, "world (changed)");
    assert!(p.pictures[0].before.is_some() && p.pictures[0].after.is_some());
    assert_eq!(r.approvals(&ws, "make_map", &input)[0].proposal.as_ref().unwrap().after, p.after, "deterministic");
    let out = call(&r, &mut ws, "make_map", input);
    assert!(!out.is_error);
    let (_, m) = read_map(&dir, "world");
    assert_eq!(m.rooms.len(), 5);
    assert_eq!(&m.rooms[..2], &first.rooms[..], "the rooms there are kept");
    let right = first.rooms.iter().map(|r| r.at.0).max().unwrap();
    assert!(m.rooms[2..].iter().all(|r| r.at.0 > right), "{:?}", m.rooms.iter().map(|r| r.at).collect::<Vec<_>>());
    assert!(m.rooms[2..].iter().all(|r| r.name.starts_with("world_")));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Calls that cannot work fail, say why and ask no approval.
#[test]
fn make_map_refuses_what_it_cannot_do() {
    let (dir, mut ws) = project("bad");
    let r = Registry::new();
    std::fs::write(dir.join("gfx/empty.zxa"), "format 2\n").unwrap();
    for (input, why) in [
        (json!({"file": "gfx/world.anim", "map": "w", "description": "x"}), ".zxa"),
        (json!({"file": "gfx/world.zxa", "map": "tiles", "description": "x"}), "not a map"),
        (json!({"file": "gfx/empty.zxa", "map": "w", "description": "x"}), "gfx_propose"),
        (json!({"file": "gfx/world.zxa", "map": "w", "description": "x", "tiles": "nope"}), "no tiles item nope"),
        (json!({"file": "gfx/world.zxa", "map": "bad name", "description": "x"}), "letters, digits"),
        (json!({"file": "../out.zxa", "map": "w", "description": "x"}), ""),
    ] {
        assert!(r.approvals(&ws, "make_map", &input).is_empty(), "{input}");
        let out = call(&r, &mut ws, "make_map", input.clone());
        assert!(out.is_error && out.text_content().contains(why), "{input}: {}", out.text_content());
    }
    assert_eq!(std::fs::read_to_string(dir.join("gfx/world.zxa")).unwrap(), tiles_doc().to_text(), "nothing written");
    let _ = std::fs::remove_dir_all(&dir);
}
