//! K7's tools' records (ferrite_games::flight, the studio's world editor,
//! aircraft tuner, flight recorder view and panel layout tool): each goes
//! from the bytes the game assembles to the editor's model, its text
//! (the studio item's lines) and back, byte for byte; the tuner's curves
//! (the Kit's fl_step against the f64 model); the recorder's replay.

use ferrite_games::flight::{self, Craft, FlState, Inst, Panel, Recording, World};
use ferrite_games::skerry;
use zx_assets::model::{Document, Item, Kind, StubItem};

/// gen/world.asm (as ferrite_games::skerry makes it), assembled alone:
/// its bytes and labels.
fn world_bytes() -> (Vec<u8>, u16, Vec<(String, u16)>) {
    let text = format!("        org $8000\n{}world_end:\n", skerry::world_asm());
    let a = z80_asm::assemble(&text).unwrap();
    let mut mem = vec![0u8; 65536];
    for (at, b) in &a.chunks {
        mem[*at as usize..*at as usize + b.len()].copy_from_slice(b);
    }
    let end = a.symbols.iter().find(|(n, _)| n == "world_end").unwrap().1;
    (mem[0x8000..end as usize].to_vec(), end, a.symbols.clone())
}

fn data_vars() -> Vec<(String, String, usize)> {
    flight::var_lines(&std::fs::read_to_string(ferrite_games::games_dir().join("skerry/data.asm")).unwrap())
}

fn skerry_world() -> World {
    let (bytes, _, syms) = world_bytes();
    World::from_memory(&data_vars(), &syms, &|a| bytes[(a - 0x8000) as usize]).unwrap()
}

/// A stub item through the asset text format and back.
fn through_text(name: &str, args: &str, lines: Vec<String>) -> Vec<String> {
    let doc = Document { items: vec![Item::Stub(StubItem { kind: Kind::Flight, name: name.into(), args: args.into(), lines })], ..Default::default() };
    let text = doc.to_text();
    let back = zx_assets::text::parse(&text).unwrap();
    assert_eq!(flight::items(&back), vec![(name.to_string(), flight::What::from_word(args).unwrap())]);
    flight::stub(&back, name).unwrap().lines.clone()
}

#[test]
fn world_records_round_trip_byte_exact() {
    let (bytes, _, syms) = world_bytes();
    let w = skerry_world();
    let names: Vec<&str> = w.groups.iter().map(|g| g.name.as_str()).collect();
    assert_eq!(names, ["isles", "shapes", "strips", "bars", "posts", "post_isle", "runways"]);
    // each group's bytes are the assembled bytes at its label
    for g in &w.groups {
        let at = syms.iter().find(|(n, _)| n == &g.name).unwrap().1 as usize - 0x8000;
        let b = g.recs.to_bytes();
        assert_eq!(b, bytes[at..at + b.len()], "{}", g.name);
    }
    assert_eq!(w.to_bytes(), bytes, "the whole world, in order");
    // the editor's text and back
    let lines = through_text("skerry", "world", w.to_lines());
    assert_eq!(World::from_lines(&lines).unwrap(), w);
    // its asm export assembles to the same bytes
    let a = z80_asm::assemble(&format!("        org $8000\n{}", w.to_asm())).unwrap();
    let out: Vec<u8> = a.chunks.iter().flat_map(|(_, b)| b.clone()).collect();
    assert_eq!(out, bytes, "the export's bytes");
    assert!(w.checks().is_empty(), "{:?}", w.checks());
    // an edit (a vertex moved, the circle fitted) shows in the bytes only there
    let mut w2 = w.clone();
    if let flight::Recs::Poly(v) = &mut w2.groups[0].recs {
        v[1].xy[0].0 += 40;
    }
    let (a, b) = (w.to_bytes(), w2.to_bytes());
    let diff: Vec<usize> = (0..a.len()).filter(|&i| a[i] != b[i]).collect();
    assert_eq!(diff, [32 + 8], "only the vertex's low byte");
}

#[test]
fn craft_record_round_trips_and_its_curves_match_the_f64_model() {
    // the Tern as data.asm has it
    let text = std::fs::read_to_string(ferrite_games::games_dir().join("skerry/data.asm")).unwrap();
    let line = text.lines().find(|l| l.starts_with("tern:")).unwrap();
    let a = z80_asm::assemble(&format!("        org $8000\n{line}\n")).unwrap();
    let bytes = a.chunks[0].1.clone();
    assert_eq!(bytes.len(), 18);
    let c = Craft(bytes.clone().try_into().unwrap());
    let lines = through_text("tern", "craft", c.to_lines());
    let back = Craft::from_lines(&lines).unwrap();
    assert_eq!(back.0.to_vec(), bytes);
    let a2 = z80_asm::assemble(&format!("        org $8000\n{}", c.to_asm("tern"))).unwrap();
    assert_eq!(a2.chunks[0].1, bytes, "the export");
    // the tuner: the Kit's fl_step against the f64 model
    let curves = flight::curves(&c);
    let mut report = String::new();
    for cv in &curves {
        report += &format!("{}: Z80 {:.2}, f64 {:.2} {} ({:.2} %): {}\n", cv.name, cv.figure.0, cv.figure.1, cv.unit, cv.error(), cv.what);
        assert!(!cv.z80.is_empty() && !cv.f64.is_empty(), "{}", cv.name);
    }
    eprint!("{report}");
    for cv in &curves {
        assert!(cv.error() <= 5.0, "{}: {:.2} % apart\n{report}", cv.name, cv.error());
    }
}

#[test]
fn panel_records_round_trip_byte_exact() {
    // Skerry's six instruments, as main.c initialises them, read from the
    // built game
    let p = skerry::project();
    let b = p.build(&p.manifest().unwrap()).unwrap();
    let mut mem = vec![0u8; 65536];
    for (at, d) in b.build.image() {
        mem[at as usize..at as usize + d.len()].copy_from_slice(&d);
    }
    let sym = |n: &str| b.output.symbols.iter().find(|(s, _)| s == n).unwrap_or_else(|| panic!("{n}")).1 as usize;
    let shows = [("spd", "digits"), ("alt", "digits"), ("hdg", "digits"), ("tape", "tape"), ("thr", "bar"), ("stall", "light")];
    let panel = Panel { insts: shows.iter().map(|(n, s)| Inst::from_bytes(n, s, &mem[sym(&format!("_p_{n}"))..])).collect() };
    for (i, (n, _)) in shows.iter().enumerate() {
        let at = sym(&format!("_p_{n}"));
        assert_eq!(panel.insts[i].to_bytes(), mem[at..at + flight::INST_SIZE], "{n}");
    }
    assert_eq!(panel.insts[0].col, 4);
    assert_eq!(panel.insts[4].width, 8);
    let lines = through_text("skerry_panel", "panel", panel.to_lines());
    assert_eq!(Panel::from_lines(&lines).unwrap(), panel);
    let a = z80_asm::assemble(&format!("        org $8000\n{}", panel.to_asm())).unwrap();
    assert_eq!(a.chunks.iter().flat_map(|(_, b)| b.clone()).collect::<Vec<u8>>(), panel.to_bytes(), "the export");
    assert!(panel.checks().is_empty(), "{:?}", panel.checks());
    let (changed, still) = panel.cost();
    eprintln!("Skerry's panel: {changed} T an update with every instrument changed, {still} T with none");
}

#[test]
fn recording_and_fl_state_round_trip_and_replay() {
    // a recording as the Kit's rec_ writes it: the seed, runs, 0
    let ups: Vec<(u8, u8)> = [(40, (24u8, 4u8)), (90, (0, 4)), (30, (4, 4)), (100, (0, 5))].iter().flat_map(|&(n, u)| std::iter::repeat_n(u, n)).collect();
    let r = Recording::from_updates(0x1234, &ups);
    let bytes = r.to_bytes();
    assert_eq!(bytes[..2], [0x34, 0x12]);
    assert_eq!(*bytes.last().unwrap(), 0);
    assert_eq!(Recording::from_bytes(&bytes).unwrap(), r);
    assert_eq!(r.updates(), ups);
    let lines = through_text("takeoff", "rec", r.to_lines());
    assert_eq!(Recording::from_lines(&lines).unwrap().to_bytes(), bytes);
    // replayed through the Kit's flight model with the Tern from Ness
    let tern = Craft([0, 65, 77, 36, 9, 123, 205, 180, 32, 20, 60, 21, 8, 77, 22, 40, 7, 2]);
    let (steps, starts) = flight::replay(&tern, &r, 8000, 7760, 10_000);
    assert_eq!(starts.len(), ups.len());
    let frames: u32 = ups.iter().map(|u| u.1 as u32).sum();
    assert_eq!(steps.len() as u32, frames / 2, "a step every 2 frames");
    let top = steps.iter().map(|s| s.h()).fold(0.0, f64::max);
    assert!(top > 10.0, "the recording takes off: {top} m");
    for s in &steps {
        assert_eq!(FlState::from_bytes(&s.to_bytes()), *s);
    }
    assert_eq!(steps[steps.len() - 1].steps() as usize, steps.len());
}

/// games/skerry/gfx/skerry.zxa (the studio's flight editors open it) is
/// what ferrite_games::skerry::flight_zxa makes (SKERRY_GEN=1 writes it);
/// it parses, and its records are the game's.
#[test]
fn skerry_flight_file_is_current() {
    let path = ferrite_games::games_dir().join("skerry/gfx/skerry.zxa");
    let made = skerry::flight_zxa();
    if std::env::var_os("SKERRY_GEN").is_some() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, &made).unwrap();
    }
    assert_eq!(std::fs::read_to_string(&path).unwrap_or_default(), made, "games/skerry/gfx/skerry.zxa is stale: run with SKERRY_GEN=1");
    let doc = zx_assets::text::parse(&made).unwrap();
    assert_eq!(doc.to_text(), made, "the asset text format keeps it as it is");
    let w = World::from_lines(&flight::stub(&doc, "skerry").unwrap().lines).unwrap();
    assert_eq!(w, skerry_world());
    let r = Recording::from_lines(&flight::stub(&doc, "pilot").unwrap().lines).unwrap();
    let c = Craft::from_lines(&flight::stub(&doc, "tern").unwrap().lines).unwrap();
    let (steps, _) = flight::replay(&c, &r, 8000, 7760, 100_000);
    let top = steps.iter().map(|s| s.h()).fold(0.0, f64::max);
    let touch = steps.iter().filter(|s| s.events() & 1 != 0).count();
    eprintln!("the pilot's recording: {} bytes, {} steps, highest {top:.0} m, {touch} touchdowns", r.to_bytes().len(), steps.len());
    assert!(top > 100.0 && touch >= 1, "the recording climbs and comes down: {top} m, {touch} touchdowns");
}
