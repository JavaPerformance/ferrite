//! Kit on a flat Z80: maps and rooms (map.asm), resources (bankres.asm
//! bk_load), platform physics (plat.asm), each against zx-assets' Rust
//! model of the same thing (the map export's room format, the cells a
//! room gives, `map::phys`, the studio's jump arcs and reachability).

use ferrite_games::kit_support::{Cpu, Rng};
use ferrite_games::tile_maps;
use zx_assets::map::export::{self, room_cells};
use zx_assets::map::phys::{self, Body, Plat};
use zx_assets::map::{EntClass, EntType, Entity, Exit, MapItem, Meta, TileAnim};
use zx_assets::model::{Document, Item, Tile, TilesItem};

/// Tiles: blank, solid, platform, ladder, ladder top (ladder + platform),
/// hazard, slope / and \, an animated tile and its second frame.
fn test_doc() -> (Document, MapItem) {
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
    ];
    m.anims = vec![TileAnim { tile: 8, period: 3, frames: vec![8, 9] }];
    m.types = vec![
        EntType { name: "start".into(), class: EntClass::Spawn, id: 0 },
        EntType { name: "gem".into(), class: EntClass::Item, id: 5 },
        EntType { name: "bug".into(), class: EntClass::Actor, id: 9 },
    ];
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
        "################",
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
    a.tag = 7;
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
    let mut doc = Document::default();
    doc.items.push(Item::Tiles(TilesItem { name: "tiles".into(), w: 8, h: 8, tiles }));
    doc.items.push(m.to_item());
    (doc, m)
}

fn setup() -> (Document, MapItem, export::MapExport, Cpu) {
    let (doc, m) = test_doc();
    let e = export::export(&doc, &m, "map_", &[]).unwrap();
    let mut c = tile_maps::cpu_with_map("", &e.asm);
    c.cpu.hl = c.sym("BK_RES");
    c.call_sym("bk_table");
    c.cpu.hl = c.sym("map_world");
    c.call_sym("map_init");
    (doc, m, e, c)
}

fn load(c: &mut Cpu, room: u8) -> u64 {
    c.set_a(room);
    let t = c.call_sym("room_load");
    assert!(!c.carry(), "room {room} not loaded");
    t
}

#[test]
fn rooms_load_as_the_export_says() {
    let (_, m, e, mut c) = setup();
    let tilemap = c.sym("TILEMAP");
    let attrbg = c.sym("ATTRBG");
    let kv = c.sym("KIT_VARS");
    let glyphs = c.sym("GLYPHS");
    // map_init put the tiles in the glyph planes.
    let lines = export::tile_lines(&zx_gfx::Sprite::from_ascii(&["#......#", "########", "#......#", "#......#", "#......#", "########", "#......#", "#......#"]));
    for (n, l) in lines.iter().enumerate() {
        assert_eq!(c.peek(glyphs + n as u16 * 256 + 128 + 3), *l, "tile 3 line {n}");
    }
    for machine in [1u8, 0] {
        c.poke(kv + 5, machine);
        for r in 0..2u8 {
            let t = load(&mut c, r);
            let (g, a) = room_cells(&m, r as usize);
            for i in m.top_row() * 32..768 {
                let idx = (i / 32 / 8) * 256 + (i / 32 % 8) * 32 + i % 32;
                assert_eq!(c.peek(tilemap + idx as u16), g[i], "room {r} cell {i}");
                assert_eq!(c.peek(attrbg + idx as u16), a[i], "room {r} attr {i}");
            }
            let exits: Vec<u8> = (0..4).map(|d| c.peek(c.sym("room_exits") + d)).collect();
            let want: Vec<u8> = (0..4).map(|d| m.exit_target(r as usize, d, machine == 0).map(|x| x as u8).unwrap_or(0xFF)).collect();
            assert_eq!(exits, want, "room {r} on machine {machine}");
            assert_eq!(c.peek(c.sym("room_cur")), r);
            let raw = &e.rooms[r as usize].raw;
            assert_eq!(c.peek(c.sym("room_border")), raw[8]);
            assert_eq!(c.peek(c.sym("room_tag")), raw[9]);
            let n = c.peek(c.sym("room_nspawn"));
            assert_eq!(n, raw[10]);
            let sp = c.sym("room_spawns");
            assert_eq!((0..n as u16 * 4).map(|i| c.peek(sp + i)).collect::<Vec<u8>>(), raw[11..11 + n as usize * 4]);
            eprintln!("room {r} (machine {machine}): room_load {t} T, {} bytes packed {}", raw.len(), e.rooms[r as usize].stored);
            assert!(t < 90_000, "{t}");
        }
    }
    // The animated meta-tile was noted (room a's '~').
    load(&mut c, 0);
    assert_eq!(c.peek(c.sym("MAP_VARS") + 14), 1, "one animated meta-tile");
}

#[test]
fn items_stay_taken() {
    let (_, _, e, mut c) = setup();
    let bits = &e.item_bits[0];
    assert_eq!(bits.iter().flatten().count(), 2);
    load(&mut c, 0);
    assert_eq!(c.peek(c.sym("room_nspawn")), 4);
    c.set_a(bits[1].unwrap());
    c.call_sym("map_take");
    c.set_a(bits[1].unwrap());
    c.call_sym("map_has");
    assert!(!c.zero());
    load(&mut c, 0);
    assert_eq!(c.peek(c.sym("room_nspawn")), 3, "the taken gem is left out");
    let sp = c.sym("room_spawns");
    let types: Vec<u8> = (0..3).map(|i| c.peek(sp + i * 4)).collect();
    assert_eq!(types, [0, 9, 5 | 0x80]);
    c.call_sym("map_clear");
    load(&mut c, 0);
    assert_eq!(c.peek(c.sym("room_nspawn")), 4);
}

/// room_show on one screen: the room's glyphs and colours on the screen,
/// and the T-states it takes (the 48K's room change: at most 4 frames).
#[test]
fn room_show_draws_the_room() {
    let (doc, m, _, mut c) = setup();
    let glyphs = c.sym("GLYPHS");
    let tiles = m.tiles_item(&doc).unwrap().clone();
    for r in 0..2u8 {
        let t_load = load(&mut c, r);
        // The old screen: noise.
        for a in 0x4000..0x5B00u16 {
            c.poke(a, (a as u8).wrapping_mul(37));
        }
        let t_show = c.call_sym("room_show");
        let (g, a) = room_cells(&m, r as usize);
        for cy in m.top_row()..24 {
            for cx in 0..32 {
                let glyph = g[cy * 32 + cx];
                for n in 0..8 {
                    let addr = 0x4000 + ((cy & 0x18) << 8) + (n << 8) + ((cy & 7) << 5) + cx;
                    let want = c.peek(glyphs + n as u16 * 256 + glyph as u16);
                    assert_eq!(c.peek(addr as u16), want, "room {r} cell {cx},{cy} line {n}");
                }
                assert_eq!(c.peek(0x5800 + (cy * 32 + cx) as u16), a[cy * 32 + cx]);
            }
        }
        let _ = &tiles;
        let total = t_load + t_show;
        eprintln!("room {r}: room_load {t_load} T + room_show {t_show} T = {total} T = {:.2} frames (uncontended)", total as f64 / 69888.0);
        assert!(total < 4 * 69888 - 20_000, "a room change in under 4 frames with room to spare");
    }
}

#[test]
fn map_at_is_the_models() {
    let (doc, m, _, mut c) = setup();
    let tf = export::tile_flags(&doc, &m).unwrap();
    let mut rng = Rng(12345);
    for r in 0..2u8 {
        load(&mut c, r);
        let w = export::room_world(&m, r as usize, &tf);
        for _ in 0..3000 {
            let x = (rng.u16() % 300) as i16 - 22;
            let y = (rng.u16() % 260) as i16 - 30;
            c.cpu.hl = x as u16;
            c.cpu.de = y as u16;
            c.call_sym("map_at");
            assert_eq!(c.a(), phys::World::at(&w, x, y), "room {r} at {x},{y}");
        }
    }
}

#[test]
fn tile_animation_writes_the_glyph_and_queues_its_cells() {
    let (_, m, _, mut c) = setup();
    load(&mut c, 0);
    c.call_sym("room_show");
    let glyphs = c.sym("GLYPHS");
    let g = 128 + 8;
    let line0 = |c: &Cpu| c.peek(glyphs + g);
    assert_eq!(line0(&c), 0b1010_1010);
    let kv = c.sym("KIT_VARS");
    // Period 3: elapsed 2 waits, then 1 more steps it.
    c.set_a(2);
    c.call_sym("map_anim");
    assert_eq!(line0(&c), 0b1010_1010);
    assert_eq!(c.peek(kv + 34), 0, "nothing queued");
    c.set_a(1);
    let t = c.call_sym("map_anim");
    assert_eq!(line0(&c), 0b0101_0101, "frame 2");
    assert_eq!(c.peek(kv + 34), 4, "the 4 cells of its meta-tile queued");
    // Queued with bit 7: the glyph is redrawn, not only its colour.
    let q = c.sym("BGQ");
    for k in 0..4u16 {
        assert_eq!(c.peek(q + 2 * k + 1) & 0x80, 0x80, "entry {k}");
    }
    eprintln!("map_anim step: {t} T");
    c.set_a(3);
    c.call_sym("map_anim");
    assert_eq!(line0(&c), 0b1010_1010, "back to frame 1");
    let _ = m;
}

/// The physics: pf_step against zx_assets::map::phys::step, every byte of
/// the body after every frame, random inputs held for a while, in both
/// rooms, with two moving platforms.
#[test]
fn pf_step_is_the_model() {
    let (doc, m, _, mut c) = setup();
    let tf = export::tile_flags(&doc, &m).unwrap();
    let p = m.physics;
    c.cpu.hl = c.sym("map_world_phys");
    c.call_sym("pf_init");
    let body_at = 0xB800u16; // free test memory
    let plat_at = c.sym("PF_PLAT");
    let nplat = c.sym("PF_VARS") + 12;
    let mut rng = Rng(99);
    let mut frames = 0;
    let mut stats = [0usize; 8];
    let mut max_t = 0u64;
    for r in 0..2u8 {
        load(&mut c, r);
        let w = export::room_world(&m, r as usize, &tf);
        let mut plats = vec![
            Plat { x: 112, y: 120, w: 24, dx: 1, dy: 0, lo: 100, hi: 150, rate: 2, time: 1, moved: 0 },
            Plat { x: 30, y: 100, w: 16, dx: 0, dy: -1, lo: 60, hi: 140, rate: 1, time: 1, moved: 0 },
        ];
        c.poke(nplat, plats.len() as u8);
        for (i, pl) in plats.iter().enumerate() {
            for (k, v) in pl.bytes().iter().enumerate() {
                c.poke(plat_at + (i * 10 + k) as u16, *v);
            }
        }
        for run in 0..60 {
            let mut b = Body::new(16 + (rng.u8() % 200) as i16, 20 + (rng.u8() % 150) as i16, 8, 14);
            if run % 3 == 0 {
                b = Body::new(24, 136, 8, 14);
            }
            for (k, v) in b.bytes().iter().enumerate() {
                c.poke(body_at + k as u16, *v);
            }
            let mut input = 0u8;
            for f in 0..400 {
                if f % (4 + rng.u8() as usize % 20) == 0 {
                    input = rng.u8() & 0x1F;
                    if rng.u8() < 80 {
                        input &= !phys::JUMP;
                    }
                }
                phys::plats_move(&mut plats);
                c.call_sym("pf_plats_move");
                c.cpu.ix = body_at;
                c.set_a(input);
                let t = c.call_sym("pf_step");
                max_t = max_t.max(t);
                phys::step(&mut b, input, &p, &w, &plats);
                let asm = Body::from_bytes(&(0..16).map(|k| c.peek(body_at + k)).collect::<Vec<u8>>());
                assert_eq!(asm, b, "room {r} run {run} frame {f} input {input:02X}");
                for (i, pl) in plats.iter().enumerate() {
                    let ap = Plat::from_bytes(&(0..10).map(|k| c.peek(plat_at + (i * 10) as u16 + k)).collect::<Vec<u8>>());
                    assert_eq!(&ap, pl);
                }
                for (bit, s) in stats.iter_mut().enumerate() {
                    if b.flags & (1 << bit) != 0 {
                        *s += 1;
                    }
                }
                frames += 1;
                if !(-40..300).contains(&b.x) || !(-40..260).contains(&b.y) {
                    break;
                }
            }
        }
    }
    eprintln!(
        "{frames} frames the same; ground {} climb {} wall {} head {} jumped {} landed {}; pf_step at most {max_t} T",
        stats[0], stats[1], stats[3], stats[4], stats[5], stats[6]
    );
    // Every path was taken.
    for (bit, name) in [(0, "ground"), (1, "climb"), (3, "wall"), (4, "head"), (5, "jumped"), (6, "landed")] {
        assert!(stats[bit] > 20, "{name} only {} times", stats[bit]);
    }
    assert!(max_t < 9800, "{max_t}: pf_step's cost line says at most 9,800 T");
}

/// A held jump goes higher than a tap (the variable jump), and coyote
/// time allows a jump just after walking off an edge, not later.
#[test]
fn variable_jump_and_coyote_time() {
    let (doc, m, _, _) = setup();
    let tf = export::tile_flags(&doc, &m).unwrap();
    let w = export::room_world(&m, 0, &tf);
    let p = m.physics;
    let stand = |x: i16| {
        let mut b = Body::new(x, 136, 8, 14);
        for _ in 0..200 {
            phys::step(&mut b, 0, &p, &w, &[]);
            if b.on_ground() {
                break;
            }
        }
        assert!(b.on_ground());
        b
    };
    let peak = |hold: usize| {
        let mut b = stand(24);
        let y0 = b.y;
        let mut top = y0;
        for f in 0..60 {
            phys::step(&mut b, if f < hold { phys::JUMP } else { 0 }, &p, &w, &[]);
            top = top.min(b.y);
        }
        y0 - top
    };
    let (tap, held) = (peak(1), peak(60));
    let (h, t) = phys::jump_heights(&p);
    eprintln!("tap {tap} px, held {held} px (model: {t}, {h})");
    assert!(held > tap + 15, "held {held} tap {tap}");
    assert!((held - h as i16).abs() <= 1 && (tap - t as i16).abs() <= 1);
    // Off the right edge of room b's ledge at x 28-39 (meta 1, 2 rows 7-9 '##.##')
    let wb = export::room_world(&m, 1, &tf);
    let off_edge = |late: usize| {
        let mut b = Body::new(20, 110, 8, 14);
        for _ in 0..200 {
            phys::step(&mut b, 0, &p, &wb, &[]);
            if b.on_ground() {
                break;
            }
        }
        assert!(b.on_ground(), "{b:?}");
        // Walk right until the ground is gone.
        let mut f = 0;
        while b.on_ground() && f < 100 {
            phys::step(&mut b, phys::RIGHT, &p, &wb, &[]);
            f += 1;
        }
        for _ in 0..late {
            phys::step(&mut b, phys::RIGHT, &p, &wb, &[]);
        }
        phys::step(&mut b, phys::RIGHT | phys::JUMP, &p, &wb, &[]);
        b.flags & phys::JUMPED != 0
    };
    assert!(off_edge(0) && off_edge(p.coyote as usize - 2), "jump allowed in the coyote frames");
    assert!(!off_edge(p.coyote as usize + 1), "not after them");
}

#[test]
fn reachability_on_the_test_map() {
    let (doc, m, _, _) = setup();
    let r = zx_assets::map::reach::reach(&doc, &m, false).unwrap();
    eprintln!("{}", r.summary(&m, false));
    assert!(r.rooms[0] && r.rooms[1]);
    let r48 = zx_assets::map::reach::reach(&doc, &m, true).unwrap();
    assert!(r48.rooms[0] && !r48.rooms[1], "the 48K's world is room a");
}

/// spr2_blit's `;@ cost` line (K4 adds it; the cost bar reads it):
/// measured unclipped on the flat Z80 for several sizes, every one within
/// the contract's bounds, and the line's per-byte and per-line terms are
/// the measured ones.
#[test]
fn spr2_blit_cost_line_is_measured() {
    use ferrite_games::assets::{sprite2_frame_asm, FrameGeom};
    let sizes = [(8usize, 8usize), (16, 16), (16, 24), (24, 16), (24, 24), (8, 32)];
    let mut frames = String::new();
    let mut setup = String::new();
    for (i, (w, h)) in sizes.iter().enumerate() {
        let rows: Vec<String> = (0..*h).map(|y| (0..*w).map(|x| if (x + y) % 3 == 0 { '#' } else { ' ' }).collect()).collect();
        let refs: Vec<&str> = rows.iter().map(|s| s.as_str()).collect();
        let mut s = zx_gfx::Sprite::from_ascii(&refs);
        s.generate_mask(zx_gfx::MaskKind::Outline);
        frames += &sprite2_frame_asm(&format!("f{i}"), &s, FrameGeom::centred(*w, *h), 2);
        setup += &format!(
            "        ld a,{i}\n        ld de,f{i}\n        call spr_image\n        ld a,{i}\n        ld de,{}\n        ld bc,{}\n        call spr_move\n        ld ix,SPR_TAB+{}\n        call spr2_place\n",
            40 + i * 24,
            90,
            i * 32
        );
    }
    let code = format!("start:  call kit_init\n        call spr_clear\n{setup}        ret\n{frames}");
    let a = ferrite_games::kit_support::assemble(&ferrite_games::kit_support::sprite_actors_program("", &code));
    let mut c = Cpu::new(&a);
    c.call_sym("start");
    let kit = zx_assets::cost::KitCosts::builtin();
    let (contract, _) = kit.get("spr2_blit").expect("spr2_blit has a cost line");
    let mut report = Vec::new();
    for (i, (w, h)) in sizes.iter().enumerate() {
        c.cpu.ix = c.sym("SPR_TAB") + 32 * i as u16;
        let t = c.call_sym("spr2_blit");
        // The bytes drawn: (w/8 + 1) a line at a shifted position (the
        // cost bar's figure), w/8 on a byte boundary (FrameGeom::centred:
        // x is the middle).
        let left = 40 + i * 24 - w / 2;
        let bytes = ((w.div_ceil(8) + (left % 8 != 0) as usize) * h) as u64;
        let (lo, hi) = contract.bounds(&|item| if item == "line" { *h as u64 } else { bytes });
        let ok = lo <= t as f64 && t as f64 <= hi;
        report.push(format!("{w}x{h}: {t} T (contract {lo:.0}..{hi:.0}){}", if ok { "" } else { " OUTSIDE" }));
    }
    eprintln!("{}", report.join("\n"));
    assert!(!report.iter().any(|r| r.ends_with("OUTSIDE")), "{report:?}");
}

/// The `;@ cost` lines the studio's cost bar reads for maps (room_load,
/// room_show, map_init, bk_load, ...) hold: every call measured here is
/// within its contract's bounds.
#[test]
fn costs_within_the_contracts() {
    let read = |f: &str| std::fs::read_to_string(ferrite_games::games_dir().join("kit").join(f)).unwrap();
    let srcs = [("map.asm", read("map.asm")), ("plat.asm", read("plat.asm")), ("bankres.asm", read("bankres.asm"))];
    let refs: Vec<(&str, &str)> = srcs.iter().map(|(f, s)| (*f, s.as_str())).collect();
    let kit = zx_assets::cost::KitCosts::from_sources(&refs);
    let mut bad = Vec::new();
    let mut seen: std::collections::BTreeMap<&str, (u64, u64)> = Default::default();
    let mut check = |name: &'static str, t: u64, count: &dyn Fn(&str) -> u64| {
        let (c, _) = kit.get(name).unwrap_or_else(|| panic!("{name}: no cost line"));
        let (lo, hi) = c.bounds(count);
        if (t as f64) < lo || (t as f64) > hi {
            bad.push(format!("{name}: {t} T, the contract says {lo}..{hi}"));
        }
        let e = seen.entry(name).or_insert((u64::MAX, 0));
        *e = (e.0.min(t), e.1.max(t));
    };
    let (_doc, _m, e, mut c) = setup();
    // map_init again, measured (10 tiles, 1 animation).
    c.cpu.hl = c.sym("map_world");
    let t = c.call_sym("map_init");
    check("map_init", t, &|i| if i == "tile" { 10 } else { 1 });
    let t = c.call_sym("map_clear");
    check("map_clear", t, &|_| 32);
    let mut rng = Rng(7);
    for _ in 0..200 {
        let bit = rng.u8() % 64;
        c.set_a(bit);
        let t = c.call_sym("map_take");
        check("map_take", t, &|_| 1);
        c.set_a(bit ^ 1);
        let t = c.call_sym("map_has");
        check("map_has", t, &|_| 1);
    }
    c.call_sym("map_clear");
    let kv = c.sym("KIT_VARS");
    for machine in [0u8, 1] {
        c.poke(kv + 5, machine);
        for r in 0..2u8 {
            let raw = e.rooms[r as usize].raw.len() as u64;
            c.set_a(r);
            c.cpu.de = c.sym("ROOM_BUF");
            let t = c.call_sym("bk_load");
            check("bk_load", t, &|_| raw);
            let t = load(&mut c, r);
            check("room_load", t, &|_| 1);
            if machine == 0 {
                let t = c.call_sym("room_show");
                check("room_show", t, &|_| 1);
            }
            for _ in 0..500 {
                c.cpu.hl = ((rng.u16() % 320) as i16 - 32) as u16;
                c.cpu.de = ((rng.u16() % 280) as i16 - 40) as u16;
                let t = c.call_sym("map_at");
                check("map_at", t, &|_| 1);
            }
            for row in 0..24u8 {
                c.cpu.bc = (rng.u8() as u16 % 32) << 8 | row as u16;
                let t = c.call_sym("map_flags");
                check("map_flags", t, &|_| 1);
            }
        }
    }
    for el in [1u8, 2, 3, 1, 1, 5] {
        c.set_a(el);
        let t = c.call_sym("map_anim");
        check("map_anim", t, &|_| 1);
    }
    c.cpu.hl = c.sym("map_world_phys");
    let t = c.call_sym("pf_init");
    check("pf_init", t, &|_| 1);
    let plat_at = c.sym("PF_PLAT");
    c.poke(c.sym("PF_VARS") + 12, 2);
    for (i, pl) in [Plat { x: 112, y: 120, w: 24, dx: 1, dy: 0, lo: 100, hi: 150, rate: 2, time: 1, moved: 0 }, Plat { x: 30, y: 100, w: 16, dx: 0, dy: -1, lo: 60, hi: 140, rate: 1, time: 1, moved: 0 }].iter().enumerate() {
        for (k, v) in pl.bytes().iter().enumerate() {
            c.poke(plat_at + (i * 10 + k) as u16, *v);
        }
    }
    for _ in 0..100 {
        let t = c.call_sym("pf_plats_move");
        check("pf_plats_move", t, &|_| 2);
    }
    c.cpu.hl = c.sym("BK_RES");
    let t = c.call_sym("bk_table");
    check("bk_table", t, &|_| 1);
    for (n, (lo, hi)) in &seen {
        eprintln!("{n}: {lo}..{hi} T measured");
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}
