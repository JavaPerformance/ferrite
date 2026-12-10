//! The map editor's tests (U5.4): a document with a tiles item and a
//! two-room map built here (as ferrite-games' tests/tile_maps.rs does), edited
//! through the session and the plug-in (paint strokes, undo and redo
//! labels, auto-tiling, merging, rooms, entities), the jump arcs and the
//! reachability, the cost bar's figures, save (the asm and the bank
//! images), Play from here's build (games/rooms), the views drawn
//! headless, and a Harness script through the studio tab.

use std::path::{Path, PathBuf};

use zx_assets::map::{AutoGroup, EntClass, EntType, Entity, Exit, MapItem, Meta, TileAnim, export, tools};
use zx_assets::model::{Document, Item, Tile, TilesItem};
use zx_assets::{Export, Op};

use super::rooms::{self, Mode, Rooms, View};
use super::*;
use crate::config::{TabId, UiMode};
use crate::script::Harness;

/// Tiles with flags (empty, solid, platform, ladder, ladder top, hazard,
/// two slopes, two water frames) and a map of two rooms: `a` on the 48K
/// (with the start, two gems and a bug), `b` to its right, 128K only, in
/// bank 1. Meta 'D' is a copy of '#' (a duplicate to merge); the auto
/// group `ground` paints '#' inside and '=' on top.
pub(super) fn map_doc() -> Document {
    let e = "........";
    let mk = |rows: [&str; 8], flags: &[&str]| Tile { sprite: zx_gfx::Sprite::from_ascii(&rows), flags: flags.iter().map(|s| s.to_string()).collect() };
    let tiles = vec![
        mk([e; 8], &[]),
        mk(["########", "#.#.#.#.", "########", ".#.#.#.#", "########", "#.#.#.#.", "########", ".#.#.#.#"], &["solid"]),
        mk(["########", "#..#..#.", e, e, e, e, e, e], &["platform"]),
        mk(["#......#", "########", "#......#", "#......#", "#......#", "########", "#......#", "#......#"], &["ladder"]),
        mk(["########", "########", "#......#", "#......#", "#......#", "########", "#......#", "#......#"], &["ladder", "platform"]),
        mk([e, e, e, e, "...#...#", "..##..##", ".###.###", "########"], &["hazard"]),
        mk([".......#", "......##", ".....###", "....####", "...#####", "..######", ".#######", "########"], &["slope_r"]),
        mk(["#.......", "##......", "###.....", "####....", "#####...", "######..", "#######.", "########"], &["slope_l"]),
        mk(["#.#.#.#.", e, ".#.#.#.#", e, "#.#.#.#.", e, ".#.#.#.#", e], &[]),
        mk([".#.#.#.#", e, "#.#.#.#.", e, ".#.#.#.#", e, "#.#.#.#.", e], &[]),
    ];
    let mut m = MapItem::new("world", "tiles");
    let meta = |key: char, t: [u16; 4], a: u8| Meta { key, tiles: t, attrs: [a, a, a, a.wrapping_add(1)] };
    m.metas = vec![
        meta('.', [0, 0, 0, 0], 7),
        meta('#', [1, 1, 1, 1], 0x44),
        meta('=', [2, 2, 0, 0], 6),
        meta('H', [3, 3, 3, 3], 5),
        meta('T', [4, 4, 3, 3], 5),
        meta('^', [0, 0, 5, 5], 0x42),
        meta('/', [0, 6, 6, 1], 4),
        meta('\\', [7, 0, 1, 7], 4),
        meta('~', [8, 8, 8, 8], 0x0D),
        meta('D', [1, 1, 1, 1], 0x44),
    ];
    m.anims = vec![TileAnim { tile: 8, period: 3, frames: vec![8, 9] }];
    m.types = vec![
        EntType { name: "start".into(), class: EntClass::Spawn, id: 0 },
        EntType { name: "gem".into(), class: EntClass::Item, id: 5 },
        EntType { name: "bug".into(), class: EntClass::Actor, id: 9 },
    ];
    m.autos = vec![AutoGroup { name: "ground".into(), rules: vec![(0b1010, '='), (0b1110, '='), (0b1111, '#'), (0b1011, '#')] }];
    let rows_a = [
        "################",
        "#..............#",
        "#....====......#",
        "#.......T......#",
        "#.......H...==.#",
        "#==.....H.......",
        "#.......H.......",
        "#.....##~.......",
        "#..../##\\.....##",
        "#.../####\\..^.##",
        "################",
    ];
    let rows_b = [
        "################",
        "#..............#",
        "#..............#",
        "#...===........#",
        "#..............#",
        "...........=====",
        "...............#",
        "...##..........#",
        "##.##..../#....#",
        "##.##.../##....#",
        "####DDDD########",
    ];
    let room = |name: &str, at: (i32, i32), on48: bool, rows: &[&str; 11]| {
        let mut r = zx_assets::map::Room::new(name, 16, 11, '.');
        r.at = at;
        r.on48 = on48;
        r.cells = rows.iter().flat_map(|l| l.chars()).collect();
        r
    };
    let mut a = room("a", (0, 0), true, &rows_a);
    a.border = 1;
    a.title = "The Hall".into();
    a.ents = vec![
        Entity { kind: "start".into(), x: 24, y: 136, param: 0 },
        Entity { kind: "gem".into(), x: 40, y: 60, param: 0 },
        Entity { kind: "bug".into(), x: 100, y: 120, param: 3 },
        Entity { kind: "gem".into(), x: 200, y: 140, param: 0 },
    ];
    let mut b = room("b", (1, 0), false, &rows_b);
    b.exits[1] = Exit::None;
    b.ents = vec![Entity { kind: "gem".into(), x: 60, y: 100, param: 0 }];
    m.rooms = vec![a, b];
    m.start = ("a".into(), 24, 136);
    m.banks = vec![1];
    let mut doc = Document::default();
    doc.format = 2;
    doc.export = Some(Export { path: "gen/map.asm".into(), prefix: "map_".into() });
    doc.items.push(Item::Tiles(TilesItem { name: "tiles".into(), w: 8, h: 8, tiles }));
    doc.items.push(m.to_item());
    doc
}

fn session() -> Session {
    let mut s = Session::default();
    s.set_doc(map_doc());
    s
}

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("ferrite-map-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("gfx")).unwrap();
    d
}

/// The editor opens on the map; a paint stroke is one undo step named
/// after it; undo and redo are exact; fill, auto-tiling, a merge, rooms,
/// exits and entities are steps of their own.
#[test]
fn map_edits_are_named_undo_steps() {
    let mut s = session();
    assert_eq!(s.selected.as_deref(), Some("world"), "a file with a map opens on it");
    let mut r = Rooms::default();
    let m = r.map(&s).expect("the map reads");
    assert_eq!(m.rooms.len(), 2);
    let before = s.doc.clone();

    // A stroke over three cells: one step.
    r.brush = '#';
    for c in [(3, 1), (4, 1), (5, 1)] {
        let m = r.map(&s).unwrap();
        r.paint(&mut s, &m, &[c], true);
    }
    s.end_stroke();
    assert_eq!(s.undo.done().len(), 1, "one stroke, one step");
    assert_eq!(s.undo.undo_label(), Some("Paint '#' in a"));
    let m = r.map(&s).unwrap();
    assert_eq!(&m.rooms[0].cells[16 + 3..16 + 6], &['#', '#', '#']);
    let after = s.doc.clone();
    s.undo();
    assert_eq!(s.doc, before);
    assert_eq!(s.undo.redo_label(), Some("Paint '#' in a"));
    s.redo();
    assert_eq!(s.doc, after);
    // The text reads back the same (the map's ~ lines).
    assert_eq!(zx_assets::text::parse(&s.doc.to_text()).unwrap(), s.doc);

    // Fill: the touching cells of the same meta-tile.
    r.brush = '~';
    let m = r.map(&s).unwrap();
    r.fill(&mut s, &m, 1, 1);
    assert_eq!(s.undo.undo_label(), Some("Fill '~' in a"));
    let m = r.map(&s).unwrap();
    let rows: Vec<String> = m.rooms[0].cells.chunks(16).map(|r| r.iter().collect()).collect();
    assert!(rows[1].starts_with("#~~###.") && rows[7] == "#~~~~~##~.......", "the region left of the ladder only: {rows:?}");
    s.undo();

    // Auto-tiling: a row of ground on the floor of b, its top '='.
    r.room = 1;
    r.group = 0;
    let m = r.map(&s).unwrap();
    r.auto(&mut s, &m, &[(5, 6), (6, 6), (7, 6)], false);
    assert_eq!(s.undo.undo_label(), Some("Auto-tile ground in b"));
    let m = r.map(&s).unwrap();
    assert!(m.rooms[1].cells[6 * 16 + 5..6 * 16 + 8].iter().all(|c| *c == '=' || *c == '#'), "{:?}", &m.rooms[1].cells[6 * 16..7 * 16]);

    // Merge the duplicate meta-tile 'D' into '#' (Tidy's Merge 'D').
    let dm = tools::duplicate_metas(&m, rooms_tiles(&s.doc));
    assert!(dm.iter().any(|(l, e, _)| *l == 'D' && *e == '#'), "{dm:?}");
    let mut n = m.clone();
    tools::merge_meta(&mut n, 'D', '#');
    assert!(s.apply("Merge meta-tile 'D' into '#'", Op::Put { item: n.to_item(), at: None }));
    let m = r.map(&s).unwrap();
    assert!(m.meta('D').is_none() && !m.rooms[1].cells.contains(&'D'));

    // A room next to b, linked by the grid; its exit and the 48K's.
    let mut n = m.clone();
    let k = rooms::add_room(&mut n, 1);
    assert_eq!(n.rooms[k].at, (2, 0), "the first free place: right of b");
    assert!(s.apply("Add room r2 next to b", Op::Put { item: n.to_item(), at: None }));
    let m = r.map(&s).unwrap();
    assert_eq!(m.exit_target(2, 0, false), Some(1), "its left leads to b (auto: the grid)");
    assert_eq!(m.exit_target(1, 1, false), None, "b's right is a wall (none)");
    let mut n = m.clone();
    rooms::rename_room(&mut n, 2, "cellar").unwrap();
    n.rooms[1].exits[1] = Exit::Auto;
    n.rooms[0].exits[2] = Exit::Room("cellar".into());
    s.apply("Rename and link", Op::Put { item: n.to_item(), at: None });
    let m = r.map(&s).unwrap();
    assert_eq!(m.exit_target(1, 1, false), Some(2), "b's right now leads to cellar");
    assert_eq!(m.exit_target(0, 2, false), Some(2), "a's up leads to cellar");
    assert_eq!(m.exit_target(0, 2, true), None, "not on the 48K: cellar is 128K only");
    let mut n = m.clone();
    rooms::rename_room(&mut n, 2, "vault").unwrap();
    assert_eq!(n.rooms[0].exits[2], Exit::Room("vault".into()), "exits follow a rename");
    rooms::delete_room(&mut n, 2).unwrap();
    assert_eq!(n.rooms[0].exits[2], Exit::Auto, "exits to a deleted room go back to the grid's");
    assert!(n.check(Some(&s.doc)).is_empty(), "{:?}", n.check(Some(&s.doc)));

    // Entities: place, move by a stroke, delete; the start.
    r.room = 0;
    r.ent_type = "gem".into();
    let m = r.map(&s).unwrap();
    r.place(&mut s, &m, 120, 40);
    assert_eq!(s.undo.undo_label(), Some("Place gem in a"));
    let m = r.map(&s).unwrap();
    assert_eq!(m.rooms[0].ents.last(), Some(&Entity { kind: "gem".into(), x: 120, y: 40, param: 0 }));
    assert_eq!(r.ent_sel, Some(m.rooms[0].ents.len() - 1));
    r.delete_entity(&mut s, &m);
    assert_eq!(s.undo.undo_label(), Some("Delete gem from a"));
    let m = r.map(&s).unwrap();
    r.set_start(&mut s, &m, 40, 152);
    let m = r.map(&s).unwrap();
    assert_eq!(m.start, ("a".to_string(), 36, 138), "the body's feet where clicked");
    assert!(s.undo.undo_label().unwrap().starts_with("Start in a"));
    // Everything undoes back to the file as opened.
    while s.undo.can_undo() {
        s.undo();
    }
    assert_eq!(s.doc, before);
}

fn rooms_tiles(doc: &Document) -> Option<&TilesItem> {
    doc.items.iter().find_map(|i| if let Item::Tiles(t) = i { Some(t) } else { None })
}

/// Jump arcs with the map's physics from a standing place, and the
/// reachability on both machines (the worker), with an item out of reach
/// named.
#[test]
fn arcs_and_reachability() {
    let mut s = session();
    let mut r = Rooms::default();
    let m = r.map(&s).unwrap();
    // Click above the floor of a: the body falls to it.
    assert!(r.arcs_at(&mut s, &m, 40, 100));
    let (room, _x, y) = r.arcs_from.unwrap();
    assert_eq!(room, 0);
    assert_eq!(y + m.physics.body_h as i16, 176, "standing on the floor (the map's row 10, from y 16)");
    // From the start (Entities and start: "Arcs from it"): it stands on a's floor.
    let (fx, fy) = (m.start.1 as i32 + m.physics.body_w as i32 / 2, m.start.2 as i32 + m.physics.body_h as i32);
    assert!(r.arcs_at(&mut s, &m, fx, fy));
    assert_eq!(r.arcs_from.map(|a| a.0), Some(0));
    assert!(r.arcs_at(&mut s, &m, 40, 100));
    let traces = r.arcs(&s, &m);
    assert_eq!(traces.len(), 10, "held and tapped, standstill and run-up, each way and up");
    let heights: Vec<i16> = traces.iter().map(|t| t.frames.iter().map(|(_, b)| b.y).min().unwrap_or(0)).collect();
    assert!(heights[0] < heights[2], "a held jump goes higher than a tap: {heights:?}");
    // No floor: refused.
    let mut hole = m.clone();
    hole.rooms[0].cells.iter_mut().for_each(|c| *c = '.');
    s.apply("Empty a", Op::Put { item: hole.to_item(), at: None });
    let mh = r.map(&s).unwrap();
    assert!(!r.arcs_at(&mut s, &mh, 40, 100) || r.arcs_from.is_some_and(|a| a.0 != 0), "nothing to stand on in a");
    s.undo();

    // Reachability, on the worker.
    let m = r.map(&s).unwrap();
    r.ask_reach(&s, &m);
    r.settle();
    let c = r.reached(&s, &m).expect("searched").clone().expect("searches");
    assert!(c.summary128.starts_with("128K: 2 of 2 rooms reached"), "{}", c.summary128);
    let s48 = c.summary48.clone().expect("a has the 48K");
    assert!(s48.starts_with("48K: 1 of 1 rooms reached"), "{s48}");
    // A gem high above everything is out of reach, and said so.
    let mut n = m.clone();
    n.rooms[0].ents.push(Entity { kind: "gem".into(), x: 120, y: 26, param: 0 });
    n.rooms[0].cells[16..32].iter_mut().for_each(|c| *c = '#');
    s.apply("A gem out of reach", Op::Put { item: n.to_item(), at: None });
    let m = r.map(&s).unwrap();
    let c = rooms::check_reach(&s.doc, &m).unwrap();
    assert!(!c.ok128 && c.summary128.contains("gem at 120,26 in a out of reach"), "{}", c.summary128);
}

/// The cost bar's figures: main RAM, bank 1's fill, the rooms, and a room
/// change from map.asm's contracts in frames.
#[test]
fn budgets() {
    let s = session();
    let mut r = Rooms::default();
    let m = r.map(&s).unwrap();
    let e = r.exported(&s, &m);
    let e = e.as_ref().as_ref().expect("exports");
    assert_eq!(e.rooms[0].bank, None, "a is on the 48K: main RAM");
    assert_eq!(e.rooms[1].bank, Some(1));
    assert_eq!(e.banks.len(), 1);
    let stored: usize = e.rooms.iter().filter(|x| x.bank == Some(1)).map(|x| x.stored).sum();
    assert!(!e.banks[0].1.is_empty() && e.banks[0].1.len() <= rooms::BANK_BYTES && stored <= e.banks[0].1.len(), "{} {stored}", e.banks[0].1.len());
    assert!(e.main_bytes > 576 + 256, "{}", e.main_bytes);
    let (lo, hi, src) = rooms::room_change_cost().expect("map.asm's contracts");
    assert!(lo >= 100_000 && hi > lo, "{lo}..{hi}");
    assert!(src.contains("room_load") && src.contains("room_show") && src.contains("map.asm"), "{src}");
    assert!((lo as f64 / rooms::FRAME_48K) > 1.0);
    // Drawn: the bar's words.
    let ctx = egui::Context::default();
    crate::ui::style(&ctx);
    let mut out_text = String::new();
    let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1600.0, 200.0))), ..Default::default() };
    let s2 = &s;
    let mut out = ctx.run_ui(raw, |ui| {
        egui::CentralPanel::default().show(ui, |ui| assert!(r.cost_bar(ui, s2)));
    });
    for t in crate::script::texts(&out.shapes) {
        out_text += &t.text;
        out_text.push('\n');
    }
    out.textures_delta.clear();
    for want in ["main RAM", "bank 1", "of 16 KB", "rooms: 1 on the 48K, 2 on the 128K (1 in banks)", "room change", "frames"] {
        assert!(out_text.contains(want), "{want} not in:\n{out_text}");
    }
}

/// Save writes the file, the export (the map's asm after the other items)
/// and the bank image next to it; a document without maps writes what
/// it did before (to_asm's text).
#[test]
fn save_writes_the_map_and_its_banks() {
    let dir = tmp("save");
    let path = dir.join("gfx/map.zxa");
    std::fs::write(&path, map_doc().to_text()).unwrap();
    let mut s = Session::default();
    s.set_project(Some(&dir));
    s.open(&path).unwrap();
    let mut r = Rooms::default();
    let m = r.map(&s).unwrap();
    r.brush = '#';
    r.paint(&mut s, &m, &[(1, 1)], false);
    assert!(s.dirty());
    s.save().unwrap();
    assert!(!s.dirty());
    let asm = std::fs::read_to_string(dir.join("gen/map.asm")).unwrap();
    assert!(asm.contains("map_world:") && asm.contains("map_world_phys:") && asm.contains("BK_RES"), "{}", &asm[..300.min(asm.len())]);
    let bank = std::fs::read(dir.join("gen/map-bank1.bin")).unwrap();
    assert!(!bank.is_empty() && bank.len() <= rooms::BANK_BYTES);
    let (want, files) = export::doc_asm(&s.doc, "map_", "gen/map.asm").unwrap();
    assert_eq!(asm, want);
    assert_eq!(files, vec![("gen/map-bank1.bin".to_string(), bank)]);
    assert!(s.status.as_ref().is_some_and(|(st, t)| *st == Status::Ok && t.contains("gen/map.asm") && t.contains("1 bank image")), "{:?}", s.status);
    // The file reads back as saved.
    let back = zx_assets::text::parse(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(MapItem::find(&back, "world").unwrap(), r.map(&s).unwrap());
    // A map the export refuses: the file is saved, the export is not, and
    // the status says why.
    let mut bad = r.map(&s).unwrap();
    bad.start.0 = "nowhere".into();
    s.apply("Break the start", Op::Put { item: bad.to_item(), at: None });
    s.save().unwrap();
    assert!(!s.dirty());
    assert!(s.status.as_ref().is_some_and(|(st, t)| *st == Status::Warn && t.contains("not its export") && t.contains("nowhere")), "{:?}", s.status);
    // Without maps: to_asm's text, no bank files.
    let mut d = Document::default();
    d.format = 2;
    d.items.push(Item::Image(zx_assets::ImageItem::new("dot", 8, 8)));
    assert_eq!(export::doc_asm(&d, "gfx_", "x.asm").unwrap(), (zx_assets::export::to_asm(&d, "gfx_").0, Vec::new()));
    let _ = std::fs::remove_dir_all(&dir);
}

/// A copy of games/rooms (the Kit beside it) with its generated files, as
/// the studio has it after opening the project.
fn rooms_project(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("ferrite-map-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let games = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games");
    let dir = root.join("rooms");
    std::fs::create_dir_all(dir.join("gfx")).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(games.join("kit").canonicalize().unwrap(), root.join("kit")).unwrap();
    for f in ["ferrite-game.toml", "main.c", "mirror.asm", "cold.asm", "gfx/world.zxa", "gfx/sprites.anim"] {
        std::fs::copy(games.join("rooms").join(f), dir.join(f)).unwrap();
    }
    assert!(crate::project::ensure_generated(&dir, "rooms").unwrap() > 0);
    dir
}

/// Play from here's build: games/rooms built with the document as edited
/// (nothing written), starting in the room and place asked; its tape
/// differs from the saved build's only by that.
#[cfg(unix)]
#[test]
fn play_from_here_builds_the_game_as_edited() {
    let dir = rooms_project("play");
    let path = dir.join("gfx/world.zxa");
    let mut s = Session::default();
    s.set_project(Some(&dir));
    s.open(&path).unwrap();
    assert_eq!(s.selected.as_deref(), Some("world"));
    let mut r = Rooms::default();
    let m = r.map(&s).unwrap();
    let saved = crate::project::Project::open(&dir).unwrap().build().unwrap_or_else(|f| panic!("{}", f.message));
    let saved_tape = saved.project.output.files.iter().find(|f| f.name.ends_with(".tap")).unwrap().data.clone();
    let gen_before = std::fs::read(dir.join("gen/world.asm")).unwrap();
    // A room of the 48K: the manifest's machine; at its start: the same
    // tape as the saved build.
    let start = m.room_index(&m.start.0).unwrap();
    let (name, tape, model, note) = rooms::play_build(&dir, &s.doc, &m, start, (m.start.1, m.start.2)).unwrap();
    assert!(name.ends_with(".tap") && note.is_none(), "{name} {note:?}");
    assert_eq!(tape, saved_tape, "the document as saved builds the saved game");
    assert_eq!(model, if m.rooms[start].on48 { zx::Model::Spectrum48k } else { zx::Model::Spectrum128k });
    // Another room, 128K only: the 128K, another start in the tape.
    let other = m.rooms.iter().position(|x| !x.on48).expect("a 128K room");
    r.room = other;
    let (rr, x, y) = r.here(&m);
    let (_, tape2, model2, _) = rooms::play_build(&dir, &s.doc, &m, rr, (x, y)).unwrap();
    assert_eq!(model2, zx::Model::Spectrum128k);
    assert_ne!(tape2, saved_tape);
    assert_eq!(std::fs::read(dir.join("gen/world.asm")).unwrap(), gen_before, "nothing written");
    // Through the editor: the tape is handed to the studio to run.
    assert!(r.play(&mut s, &m));
    let (n, t, mo) = s.play.take().expect("a tape to run");
    assert!(n.ends_with(".tap") && !t.is_empty() && mo == zx::Model::Spectrum128k);
    // Without a project: says what to do.
    let mut lone = Session::default();
    lone.set_doc(s.doc.clone());
    assert!(!r.play(&mut lone, &m));
    assert!(lone.status.as_ref().is_some_and(|(_, t)| t.contains("open it first")));
    let _ = std::fs::remove_dir_all(dir.parent().unwrap());
}

/// The views draw headless (room with every overlay, world, a scroll map
/// with its note, an unreadable map) and the icons are in the fonts.
#[test]
fn the_map_views_draw() {
    let dir = tmp("draws");
    std::fs::write(dir.join("gfx/map.zxa"), map_doc().to_text()).unwrap();
    let mut host = Host::default();
    host.session.set_project(Some(&dir));
    host.open(&dir.join("gfx/map.zxa"));
    let ctx = egui::Context::default();
    crate::ui::style(&ctx);
    let env = Env { project: Some(&dir), snapshot: None, live_reads: &|_| false };
    let frame = |host: &mut Host, w: f32| -> String {
        let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w, 900.0))), ..Default::default() };
        let mut out = ctx.run_ui(raw, |ui| {
            host.update(ui.ctx());
            egui::CentralPanel::default().show(ui, |ui| host.ui(ui, &env));
        });
        out.textures_delta.clear();
        crate::script::texts(&out.shapes).into_iter().map(|t| t.text).collect::<Vec<_>>().join("\n")
    };
    for _ in 0..3 {
        frame(&mut host, 1600.0);
    }
    let t = frame(&mut host, 1600.0);
    for want in ["Map editor", "Room", "World", "Exits", "Meta-tiles", "⏵ b", "HUD", "Play from here", "room change", "Map checks"] {
        assert!(t.contains(want), "{want} not drawn:\n{t}");
    }
    assert!(host.canvas.rect.width() > 300.0, "the room view: {:?}", host.canvas.rect);
    assert!(!t.contains("Tool:"), "no pixel tool strip");
    // Narrow, and the world view.
    frame(&mut host, 700.0);
    let mut m = MapItem::find(&host.session.doc, "world").unwrap();
    m.kind = zx_assets::map::MapKind::Scroll;
    host.session.apply("Scroll", Op::Put { item: m.to_item(), at: None });
    let t = frame(&mut host, 1600.0);
    assert!(t.contains("scroll map: a world 512 px wide") && !t.contains("K6") && !t.contains("Play from here"), "the scroll map's note, no physics:\n{t}");
    host.session.undo();
    // A map whose text does not read: says so, edits nothing.
    let mut doc = host.session.doc.clone();
    if let Some(Item::Stub(st)) = doc.items.iter_mut().find(|i| i.name() == "world") {
        st.lines.push("|short|".into());
    }
    host.session.apply("Break", Op::Replace(Box::new(doc)));
    let t = frame(&mut host, 1600.0);
    assert!(t.contains("does not read"), "{t}");
    host.session.undo();
    let mut icons: String = Mode::ALL.iter().map(|m| m.icon()).collect();
    icons += "⏴⏵⏶⏷·✖✔⚠▶–";
    let missing: String = ctx.fonts_mut(|f| icons.chars().filter(|&c| !f.has_glyph(&egui::FontId::proportional(13.5), c)).collect());
    assert!(missing.is_empty(), "not in the fonts: {missing}");
    let _ = View::World;
    let _ = std::fs::remove_dir_all(&dir);
}

/// The studio tab in the harness: open the map, paint with a click,
/// Ctrl+Z, add a room with + Room, merge a duplicate meta-tile, place an
/// entity in Entities mode, see the reachability and the cost bar.
#[test]
fn scripted_map_editing() {
    let dir = tmp("script");
    std::fs::write(dir.join("gfx/map.zxa"), map_doc().to_text()).unwrap();
    let mut h = Harness::new(UiMode::Studio);
    h.ui.studio.open_asset(&dir.join("gfx/map.zxa"));
    h.ui.open_tab(TabId::Studio);
    h.cfg.ui.layout.left.expanded = false;
    h.cfg.ui.layout.bottom.size = 1500.0;
    h.size = (1600.0, 1800.0);
    let failures = h.run("wait 5\nexpect text \"Map editor\"\nexpect text \"Exits\"\nexpect text \"room change\"\nexpect text \"bank 1\"\n", 100);
    assert!(failures.is_empty(), "{failures:?}");
    let before = h.ui.studio.gfx.session.doc.clone();
    // The wall at meta-tile (0, 1) of a: paint the brush ('.') there.
    let (rect, z) = (h.ui.studio.gfx.canvas.rect, h.ui.studio.gfx.canvas.view.zoom);
    let origin = (rect.center() - egui::vec2(256.0 * z, 192.0 * z) / 2.0).round();
    let at = |x: f32, y: f32| (origin.x + (x + 0.5) * z, origin.y + (y + 0.5) * z);
    let top = 16.0;
    let (cx, cy) = at(8.0, top + 16.0 + 8.0);
    let failures = h.run(&format!("click {},{}\nwait 3\n", cx as i32, cy as i32), 50);
    assert!(failures.is_empty(), "{failures:?}");
    let s = &h.ui.studio.gfx.session;
    assert_eq!(s.undo.undo_label(), Some("Paint '.' in a"), "{:?}", s.status);
    assert_eq!(MapItem::find(&s.doc, "world").unwrap().rooms[0].cells[16], '.');
    let failures = h.run("key Ctrl+Z\nwait 2\nexpect text \"Undid: Paint\"\n", 50);
    assert!(failures.is_empty(), "{failures:?}");
    assert_eq!(h.ui.studio.gfx.session.doc, before);
    // + Room, then the duplicate meta-tile merged.
    let failures = h.run(
        "wait 2\nclick \"+ Room\"\nwait 3\nclick \"Meta-tiles\"\nwait 12\nclick \"Tidy: duplicates and unused\"\nwait 12\nexpect text \"'D' is the same as '#'\"\nclick \"Merge 'D'\"\nwait 3\n",
        100,
    );
    assert!(failures.is_empty(), "{failures:?}");
    let s = &h.ui.studio.gfx.session;
    let labels: Vec<&str> = s.undo.done().iter().map(|st| st.label.as_str()).collect();
    assert_eq!(labels, vec!["Add room r2 next to a", "Merge meta-tile 'D' into '#'"]);
    let m = MapItem::find(&s.doc, "world").unwrap();
    assert_eq!(m.rooms.len(), 3);
    assert_eq!(m.rooms[2].at, (0, 1), "right of a is b: below it");
    assert!(m.meta('D').is_none());
    // Entities mode (N): a click places the chosen type (an item: gem).
    let (ex, ey) = at(120.0, 60.0);
    let failures = h.run(&format!("click {},{}\nkey N\nclick {},{}\nwait 3\n", ex as i32, ey as i32, ex as i32, ey as i32), 50);
    assert!(failures.is_empty(), "{failures:?}");
    let s = &h.ui.studio.gfx.session;
    assert!(s.undo.undo_label().is_some_and(|l| l.starts_with("Place gem in")), "{:?} {:?}", s.undo.undo_label(), s.status);
    // The reachability comes in from the worker.
    let failures = h.run("wait 2\nclick \"Reach\"\nwait-until \"rooms reached\" 600\nexpect text \"128K:\"\nexpect text \"48K:\"\n", 700);
    assert!(failures.is_empty(), "{failures:?}");
    let _ = std::fs::remove_dir_all(&dir);
}
