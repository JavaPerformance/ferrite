//! Rooms (games/rooms), Kit 4's demo, on the emulated 48K and 128K:
//!
//! * the world: 24 rooms on the 128K (12 in RAM bank 1), the 12 rooms of
//!   the 48K's world in main memory; every room and spark reachable with
//!   the game's own physics (the studio's check, `map::reach`);
//! * a soak like Swarm's: the attract mode plays itself (no keys; Kit 5's
//!   front end: the pilot's game, the title, the hi-scores, the replay of
//!   the last game, round), then a tour starts an attract mode game in
//!   every room of the machine's world; no frame over, every room change
//!   within 4 frames on the 48K, and on the 128K a change in play shown
//!   at one flip (the displayed screen goes from the old room to the
//!   whole new one in one step, never a part drawn);
//! * the editor round trip: a room changed in the world document, its
//!   files made as the studio's save makes them, built and run: the
//!   change is on the screen;
//! * screenshots in play (goldens in games/rooms/tests/).
//!
//! `FERRITE_UPDATE_SNAPSHOTS=1` rewrites the golden screenshots; every
//! run writes its pictures to `harness::shots_dir()`.

use std::collections::HashMap;

use ferrite_games::harness::{png, Game};
use ferrite_games::kit5::{tap, until_scene, until_update, FE_ATTRACT, FE_PLAY, FE_TITLE};
use ferrite_games::rooms;
use zx::{Machine, Model, Options};

fn build_with(generated: HashMap<String, Vec<u8>>) -> zx_pack::BuildOutput {
    let mut p = rooms::project();
    p.generated.extend(generated);
    let m = p.manifest().unwrap();
    let b = p.build(&m).unwrap_or_else(|e| panic!("{e:?}"));
    eprintln!("{}\n{}", b.output.report, b.kit.as_ref().unwrap().report());
    b.output
}

fn boot(out: &zx_pack::BuildOutput, model: Model) -> Game {
    let mut m = Machine::new(model);
    m.set_options(Options { tape_sound: false, ..Default::default() });
    m.load_file("rooms.tap", out.file("rooms.tap").unwrap()).unwrap();
    let mut g = Game { m, symbols: out.symbols.clone(), model };
    let main = g.sym("_main");
    g.m.set_breakpoints(&[main]);
    for _ in 0..4000 {
        if g.m.run_frame().breakpoint {
            break;
        }
    }
    g.m.set_breakpoints(&[]);
    assert_eq!(g.m.cpu().pc, main, "{model:?}: Rooms did not start");
    g
}

/// A new game from the front end: the one playing ended at once (over,
/// a score of 0: no hi-score), then the title's START (ENTER).
fn new_game(g: &mut Game) {
    for _ in 0..4 {
        match g.peek("scn_now") {
            FE_TITLE => {
                tap(g, zx::Key::Enter);
                if until_update(g, FE_PLAY, 1, 400) {
                    return;
                }
            }
            FE_PLAY | FE_ATTRACT => {
                g.poke("_score", 0);
                g.poke("_game_over", 1);
                assert!(until_scene(g, FE_TITLE, 1, 2000), "{:?}: the game did not end", g.model);
            }
            _ => {
                tap(g, zx::Key::Space); // (the hi-score page: a key)
                assert!(until_scene(g, FE_TITLE, 1, 2000), "{:?}: no title", g.model);
            }
        }
    }
    panic!("{:?}: no new game (scene {})", g.model, g.peek("scn_now"));
}

/// A new attract mode game (the pilot plays, as the attract mode before
/// Kit 5 did): the one playing ended (over at once), then the title and
/// the hi-scores wait as they do; no recording to replay.
fn attract_game(g: &mut Game) {
    if g.peek("scn_now") == FE_ATTRACT {
        g.poke("_game_over", 1);
        assert!(until_scene(g, FE_TITLE, 0, 2000), "{:?}: the game did not end", g.model);
    }
    g.poke("fe_rec_mode", 0xFF); // (fe_run's "no recording")
    // (its first update: the start has entered the first room)
    assert!(until_update(g, FE_ATTRACT, 1, 3000), "{:?}: no attract mode", g.model);
}

/// The displayed screen's map rows (2-23): bitmap lines and attributes.
fn shown_map(m: &Machine) -> Vec<u8> {
    let s = m.save_screen();
    let mut v = Vec::new();
    for row in 2..24usize {
        for line in 0..8usize {
            let a = ((row & 0x18) << 8) | (line << 8) | ((row & 7) << 5);
            v.extend_from_slice(&s[a..a + 32]);
        }
        v.extend_from_slice(&s[6144 + row * 32..6144 + row * 32 + 32]);
    }
    v
}

/// A write to the world's descriptor (both copies on the 128K: the mirror
/// region is in bank 0 and bank 7).
fn poke_mirror(g: &mut Game, addr: u16, v: u8) {
    if g.model == Model::Spectrum48k || addr < 0xC000 {
        g.m.poke(addr, v);
    } else {
        g.m.poke_ram_bank(0, addr - 0xC000, v);
        g.m.poke_ram_bank(7, addr - 0xC000, v);
    }
}

#[derive(Default, Debug)]
struct Soak {
    frames: u32,
    updates: u32,
    changes: u32,
    worst_change: u8,
    /// Room changes on the 128K and the displayed screen's steps in each.
    flips: Vec<usize>,
    rooms: std::collections::BTreeSet<u8>,
}

/// Run `frames` frames: count the updates, room changes and how long
/// they took, and (128K) the displayed screen's steps during each.
fn run(g: &mut Game, frames: u32, s: &mut Soak) {
    let mut changes = g.word("_room_changes");
    let mut updates = g.word("fr_updates");
    // The displayed map rows at the end of each frame without an update
    // (a room change's window; the game's last frame is shown at the
    // first one's interrupt, so that one is the old room as it was left).
    let mut window: Vec<Vec<u8>> = Vec::new();
    let mut changed_in_window = false;
    for _ in 0..frames {
        g.m.run_frame();
        s.frames += 1;
        let u = g.word("fr_updates");
        let c = g.word("_room_changes");
        if c != changes {
            let n = c.wrapping_sub(changes) as u32;
            s.changes += n;
            s.worst_change = s.worst_change.max(g.peek("_last_change"));
            changes = c;
            // (not a new game's first room, drawn by its scene's start,
            // scn_ticks 0, behind a page's wipe: not a change in play)
            changed_in_window |= g.word("scn_ticks") != 0;
        }
        // (MAP_NONE, $FF: a new game's start, between map_init and its
        // first room)
        if g.peek("room_cur") != 0xFF {
            s.rooms.insert(g.peek("room_cur"));
        }
        if u == updates {
            window.push(shown_map(&g.m));
        } else {
            s.updates += u.wrapping_sub(updates) as u32;
            updates = u;
            if changed_in_window && window.len() > 1 {
                let steps = window.windows(2).filter(|w| w[0] != w[1]).count();
                s.flips.push(steps);
            }
            window.clear();
            changed_in_window = false;
        }
    }
}

/// A standing place in each room (the reachability search's first).
fn places(on48: bool) -> HashMap<usize, (i16, i16)> {
    let doc = rooms::world();
    let map = rooms::map();
    let r = zx_assets::map::reach::reach(&doc, &map, on48).unwrap();
    let mut p = HashMap::new();
    for (room, x, y) in r.places {
        p.entry(room).or_insert((x, y));
    }
    p
}

#[test]
fn rooms_world_is_reachable() {
    let doc = rooms::world();
    let map = rooms::map();
    assert_eq!(map.rooms.len(), 24);
    assert_eq!(map.rooms.iter().filter(|r| r.on48).count(), 12);
    let e = zx_assets::map::export::export(&doc, &map, "map_", &map.banks).unwrap();
    assert_eq!(e.items, (48, 24));
    assert!(e.rooms.iter().all(|r| r.bank.is_some() != map.rooms[map.room_index(&r.name).unwrap()].on48), "the 128K's rooms in a bank, the 48K's in main memory");
    let packed: usize = e.rooms.iter().map(|r| r.stored).sum();
    let raw: usize = e.rooms.iter().map(|r| r.raw.len()).sum();
    eprintln!("rooms: {raw} bytes, {packed} packed (ZX0); main memory {} bytes; banks {:?}", e.main_bytes, e.banks.iter().map(|(b, d)| (b, d.len())).collect::<Vec<_>>());
    for on48 in [false, true] {
        let r = zx_assets::map::reach::reach(&doc, &map, on48).unwrap();
        eprintln!("{}", r.summary(&map, on48));
        assert!(r.all_rooms(&map, on48), "{}", r.summary(&map, on48));
        assert!(r.missed_items().iter().all(|(room, _)| on48 && !map.rooms[*room].on48), "{}", r.summary(&map, on48));
    }
}

#[test]
fn rooms_soak_and_room_changes() {
    let out = build_with(HashMap::new());
    let update = std::env::var_os("FERRITE_UPDATE_SNAPSHOTS").is_some();
    let map = rooms::map();
    let mut report = String::new();
    for model in [Model::Spectrum48k, Model::Spectrum128k] {
        let on48 = model == Model::Spectrum48k;
        let mut g = boot(&out, model);
        assert!(until_scene(&mut g, FE_ATTRACT, 0, 3000), "{model:?}: no attract mode");
        g.run(50); // (set up, the first room drawn)
        assert_eq!(g.peek("machine"), !on48 as u8);
        assert_eq!(g.peek("db_on"), !on48 as u8, "{model:?}: double buffering");
        let o0 = g.word("overruns");
        let mut s = Soak::default();
        // The attract mode.
        run(&mut g, 6000, &mut s);
        // (the picture: the next attract mode, 400 updates in)
        assert!(until_update(&mut g, FE_ATTRACT, 400, 4000), "{model:?}: no attract mode");
        g.shot(&format!("rooms-attract-{}", model.id()));
        let golden = ferrite_games::games_dir().join("rooms/tests").join(format!("golden-{}.png", model.id()));
        let shot = png(&g.m, 2);
        if update || !golden.exists() {
            std::fs::create_dir_all(golden.parent().unwrap()).unwrap();
            std::fs::write(&golden, &shot).unwrap();
        }
        assert!(std::fs::read(&golden).unwrap() == shot, "{model:?}: the picture differs from {}", golden.display());
        // The tour: a game started in every room of this machine's world.
        let desc = g.sym("map_world");
        let place = places(on48);
        for (r, room) in map.rooms.iter().enumerate() {
            if on48 && !room.on48 {
                continue;
            }
            let (x, y) = place[&r];
            poke_mirror(&mut g, desc + 8, r as u8);
            poke_mirror(&mut g, desc + 9, x as u8);
            poke_mirror(&mut g, desc + 10, y as u8);
            attract_game(&mut g);
            // (the new game's first room, drawn by the scene's start on
            // a page wiped to black: a room change counted, its time
            // too, but no flip: not one in play)
            s.changes += 1;
            s.worst_change = s.worst_change.max(g.peek("_last_change"));
            s.rooms.insert(g.peek("room_cur"));
            run(&mut g, 300, &mut s);
            assert!(s.rooms.contains(&(r as u8)), "{model:?}: room {} not entered", room.name);
            if ["clock", "garden", "pond", "domes"].contains(&room.name.as_str()) {
                g.shot(&format!("rooms-{}-{}", room.name, model.id()));
            }
        }
        let overruns = g.word("overruns").wrapping_sub(o0);
        let paused = s.frames - s.updates;
        let line = format!(
            "{model:?}: {} frames, {} updates, {} overruns; {} room changes, the longest {} frames (paused {} frames in all); rooms entered {}; steps of the shown map in a room change {:?}",
            s.frames,
            s.updates,
            overruns,
            s.changes,
            s.worst_change,
            paused,
            s.rooms.len(),
            {
                let mut f = s.flips.clone();
                f.sort();
                f.dedup();
                f
            }
        );
        eprintln!("{line}");
        report += &line;
        report.push('\n');
        assert_eq!(overruns, 0, "{model:?}: frames over");
        assert!(s.changes >= if on48 { 20 } else { 30 }, "{model:?}: {} room changes", s.changes);
        let entered: Vec<u8> = s.rooms.iter().copied().filter(|&r| (r as usize) < map.rooms.len()).collect();
        assert_eq!(entered.len(), if on48 { 12 } else { 24 }, "{model:?}: rooms {entered:?}");
        if on48 {
            assert!(s.worst_change <= 4, "48K: a room change took {} frames", s.worst_change);
        } else {
            assert!(!s.flips.is_empty());
            assert!(s.flips.iter().all(|&n| n == 1), "128K: the displayed map changed {:?} times in a room change", s.flips);
        }
    }
    std::fs::write(ferrite_games::harness::shots_dir().join("rooms-report.txt"), report).unwrap();
}

/// The map editor's round trip without the window: a room of the world
/// document changed (as the studio's map editor changes it), its files
/// made the way the studio's save makes them, built, run: the change is
/// on the screen.
#[test]
fn rooms_editor_round_trip() {
    let mut doc = rooms::world();
    let mut map = rooms::map();
    let hall = map.room_index("hall").unwrap();
    // A crate in the start room's empty middle (meta row 3, column 8).
    let (w, _) = map.size;
    assert_eq!(map.rooms[hall].cells[3 * w + 8], '.');
    map.rooms[hall].cells[3 * w + 8] = 'c';
    let i = doc.items.iter().position(|it| it.name() == "world").unwrap();
    doc.items[i] = map.to_item();
    let files = rooms::world_files(&doc).unwrap();
    assert!(files.contains_key("gen/world.asm") && files.contains_key("gen/world-bank1.bin"));
    let before = build_with(HashMap::new());
    let after = build_with(files);
    for model in [Model::Spectrum48k, Model::Spectrum128k] {
        let mut a = boot(&before, model);
        let mut b = boot(&after, model);
        for g in [&mut a, &mut b] {
            assert!(until_scene(g, FE_TITLE, 1, 3000), "{model:?}: no title");
            new_game(g);
            g.run(25);
        }
        // The crate's 2x2 cells: screen row 2 + 2*3 = 8, column 16.
        let (row, col) = (map.top_row() + 2 * 3, 16usize);
        let cells = |g: &Game| -> Vec<u8> {
            let s = g.m.save_screen();
            let mut v = Vec::new();
            for r in row..row + 2 {
                for line in 0..8 {
                    let at = ((r & 0x18) << 8) | (line << 8) | ((r & 7) << 5) | col;
                    v.extend_from_slice(&s[at..at + 2]);
                }
                v.extend_from_slice(&s[6144 + r * 32 + col..6144 + r * 32 + col + 2]);
            }
            v
        };
        let (ca, cb) = (cells(&a), cells(&b));
        assert_ne!(ca, cb, "{model:?}: the change is not on the screen");
        assert!(ca[..16].iter().all(|&x| x == 0), "{model:?}: empty before");
        assert_eq!(&cb[16..18], &[6, 6], "{model:?}: the crate's colours");
        b.shot(&format!("rooms-round-trip-{}", model.id()));
    }
}
