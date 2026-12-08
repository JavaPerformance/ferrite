//! The planted bugs (docs/studio/S5.md, "Proof"): seven small games, each
//! with one bug; a playtest session finds each, and its replay plays
//! back exactly and opens at the moment.

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use zx::Model;
use zx_history::{History, Pos};
use zx_playtest::policy::Policy;
use zx_playtest::run::machine_for;
use zx_playtest::session::{Config, Group, Session, play};
use zx_playtest::target::{Target, World};

fn fixture(name: &str) -> Target {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let src = std::fs::read_to_string(dir.join(format!("{name}.asm"))).unwrap();
    let asm = z80_asm::assemble(&src).unwrap_or_else(|e| panic!("{name}: {e:?}"));
    let tap = asm.to_tap(name);
    Target::build(name, &format!("{name}.tap"), tap, asm.symbols.clone(), asm.chunks.clone())
}

fn out_dir(name: &str) -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("playtest").join(name);
    let _ = std::fs::remove_dir_all(&d);
    d
}

fn session(t: &Target, name: &str, runs: usize, minutes: f64, policies: &[Policy], seed: u64) -> (Session, PathBuf) {
    let cfg = Config {
        runs,
        minutes,
        machines: vec![Model::Spectrum48k],
        policies: policies.to_vec(),
        seed,
        threads: 4,
        examples: 2,
    };
    let out = out_dir(name);
    let s = play(t, &cfg, &out, &|_| {}, &AtomicBool::new(false)).unwrap();
    (s, out)
}

fn group<'a>(s: &'a Session, kind: &str) -> &'a Group {
    s.groups.iter().find(|g| g.kind == kind).unwrap_or_else(|| {
        let found: Vec<String> = s.groups.iter().map(|g| format!("{} {} ({})", g.kind, g.key, g.summary)).collect();
        panic!("no {kind} finding in {}: {found:#?}\nnotes: {:#?}", s.target, s.notes)
    })
}

/// The replay of the group's first example: it plays back without
/// diverging, and its marker sits at the moment. Returns the machine
/// stopped at the moment, and the replay's length in frames.
fn check_replay(t: &Target, out: &PathBuf, g: &Group) -> (zx::Machine, u64) {
    let e = &g.examples[0];
    let path = out.join(e.replay.as_ref().unwrap_or_else(|| panic!("{}: no replay ({:?})", g.kind, e.replay_error)));
    let data = std::fs::read(&path).unwrap();
    let r = zx_history::file::parse(&data).unwrap();
    assert!(
        r.markers.iter().any(|mk| mk.pos.frame == e.replay_at),
        "{}: marker at {} (markers {:?})",
        g.kind,
        e.replay_at,
        r.markers.iter().map(|mk| (mk.pos.frame, mk.label.clone())).collect::<Vec<_>>()
    );
    // It starts a few seconds before (or at the start of play).
    assert!(e.replay_at <= 5 * 50 + 1, "{}: the moment is {} frames in", g.kind, e.replay_at);
    let before = if g.kind == "unreached-room" { 2 * 50 } else { 5 * 50 };
    assert!(e.replay_at >= before.min(e.frame), "{}: only {} frames before the moment", g.kind, e.replay_at);
    let mut m = machine_for(r.model);
    let _ = m.load_file(&t.file_name, &t.data);
    let mut h = History::new(Default::default());
    let (frames, diverged) = h.verify_replay(&mut m, &r).unwrap();
    assert_eq!(diverged, None, "{}: the replay diverged", g.kind);
    // Open at the moment, as the studio does.
    let mut m = machine_for(r.model);
    let _ = m.load_file(&t.file_name, &t.data);
    let mut h = History::new(Default::default());
    h.play_replay(&mut m, &r).unwrap();
    h.seek(&mut m, Pos::frame(e.replay_at)).unwrap();
    (m, frames)
}

#[test]
fn overrun_after_30_seconds() {
    let t = fixture("overrun");
    let (s, out) = session(&t, "overrun", 2, 1.0, &[Policy::Random, Policy::Explorer], 7);
    let g = group(&s, "overrun");
    assert_eq!(g.runs, 2, "{g:?}");
    let e = &g.examples[0];
    let secs = e.frame as f64 / 50.0;
    assert!((20.0..32.0).contains(&secs), "first overrun at {secs} s");
    let (m, _) = check_replay(&t, &out, g);
    // At the moment the counter has just gone up.
    let ov = t.sym("overruns").unwrap();
    assert_eq!(m.peek(ov) as u16 | (m.peek(ov + 1) as u16) << 8, 1);
}

#[test]
fn stack_leak() {
    let t = fixture("stackleak");
    let (s, out) = session(&t, "stackleak", 2, 2.0, &[Policy::Random, Policy::Joystick], 7);
    let g = group(&s, "stack-leak");
    check_replay(&t, &out, g);
    let g = group(&s, "stack-floor");
    let (m, _) = check_replay(&t, &out, g);
    // At the moment SP is down at the floor ($FD00 + 8).
    assert!(m.cpu().sp <= 0xFD10, "SP {:04X}", m.cpu().sp);
    assert!(s.stacks[0].max_depth >= 504, "{:?}", s.stacks);
}

#[test]
fn write_into_code() {
    let t = fixture("codewrite");
    let (s, out) = session(&t, "codewrite", 2, 1.0, &[Policy::Random, Policy::Explorer], 7);
    let g = group(&s, "code-write");
    assert!(!g.deliberate, "{g:?}");
    assert_eq!(g.severity, "error");
    let score = t.sym("score").unwrap();
    let e = &g.examples[0];
    assert_eq!(e.addr, Some(score + 1));
    assert!(g.key.contains("score"), "{}", g.key);
    let w = e.writer.as_ref().expect("who wrote");
    assert!(w.contains("stray") && w.contains("LD (HL),A"), "{w}");
    let (m, _) = check_replay(&t, &out, g);
    assert_eq!(m.peek(score + 1), 5);
}

#[test]
fn unreachable_room() {
    let mut t = fixture("rooms");
    let var = t.sym("room_cur").unwrap();
    let exits = vec![[None, Some(1), None, None], [Some(0), Some(2), None, None], [Some(1), Some(3), None, None], [Some(2), None, None, None]];
    t.world = Some(World::simple(&["Hall", "Corridor", "Gallery", "Vault"], exits, var));
    let (s, out) = session(&t, "rooms", 4, 1.0, &[Policy::Explorer, Policy::Random, Policy::Joystick, Policy::Explorer], 7);
    let g = group(&s, "unreached-room");
    assert_eq!(g.key, "Vault");
    assert_eq!(s.groups.iter().filter(|g| g.kind == "unreached-room").count(), 1, "only the vault");
    assert!(g.summary.contains("Gallery (right)"), "{}", g.summary);
    let c = &s.coverage[0];
    assert_eq!(c.runs[3], 0);
    assert!(c.runs[2] > 0, "{c:?}");
    // The closest attempt: in the gallery, at the vault's door.
    let (m, _) = check_replay(&t, &out, g);
    assert_eq!(m.peek(var), 2);
}

#[test]
fn clash_hotspot() {
    let t = fixture("clash");
    let (s, out) = session(&t, "clash", 2, 1.0, &[Policy::Random, Policy::Explorer], 7);
    let g = group(&s, "clash");
    assert!(g.key == "cell 15,10" || g.key == "cell 16,10", "{}", g.key);
    let keys: Vec<&str> = s.groups.iter().filter(|g| g.kind == "clash").map(|g| g.key.as_str()).collect();
    assert_eq!(keys.len(), 2, "{keys:?}");
    let h = &s.heat[0];
    let hot = h.cells.iter().enumerate().max_by_key(|(_, n)| **n).unwrap().0;
    assert!(hot == 10 * 32 + 15 || hot == 10 * 32 + 16, "hottest cell {hot}");
    let (m, _) = check_replay(&t, &out, g);
    // At the moment the sprite straddles the two colours.
    let sx = m.peek(t.sym("sx").unwrap());
    assert!((121..128).contains(&sx), "sprite at {sx}");
    assert!(out.join("heat-48k.png").is_file());
}

#[test]
fn crash_on_a_key_combination() {
    let t = fixture("crash");
    let (s, out) = session(&t, "crash", 4, 1.0, &[Policy::Joystick, Policy::Random, Policy::Joystick, Policy::Explorer], 7);
    let crash = |k: &str| matches!(k, "crash" | "reset" | "basic" | "hang" | "di-halt" | "screen-exec");
    let g = s.groups.iter().find(|g| crash(&g.kind)).unwrap_or_else(|| {
        panic!("no crash: {:#?} {:#?}", s.groups.iter().map(|g| (&g.kind, &g.key, &g.summary)).collect::<Vec<_>>(), s.runs)
    });
    assert_eq!(g.severity, "error");
    // One sign of the crash per run: what follows from it is not listed.
    assert!(s.groups.iter().filter(|g| crash(&g.kind)).map(|g| g.runs).sum::<usize>() <= s.runs.len());
    assert!(s.groups.iter().all(|g| g.kind != "late-frame"), "consequences of the crash listed");
    assert!(s.groups.iter().all(|g| g.kind != "uninit-read"), "consequences of the crash listed");
    let e = &g.examples[0];
    assert!(e.evidence.contains("down") && e.evidence.contains("fire"), "{}", e.evidence);
    let (m, _) = check_replay(&t, &out, g);
    // At the moment the game has left its loop for the ROM's empty space
    // and what it ran into.
    let pc = m.cpu().pc;
    assert!(!(0x8000..0x8100).contains(&pc), "PC {pc:04X}");
}

#[test]
fn beam_race_on_the_shown_screen() {
    let t = fixture("race");
    assert!(t.claims.double_buffer);
    let cfg = Config {
        runs: 2,
        minutes: 0.5,
        machines: vec![Model::Spectrum128k],
        policies: vec![Policy::Random, Policy::Joystick],
        seed: 7,
        threads: 2,
        examples: 2,
    };
    let out = out_dir("race");
    let s = play(&t, &cfg, &out, &|_| {}, &AtomicBool::new(false)).unwrap();
    let races: Vec<&Group> = s.groups.iter().filter(|g| g.kind == "beam-race").collect();
    // The game loop that flips is reported; the menu that never flips
    // (it draws on the shown screen by design) is not.
    assert_eq!(races.len(), 1, "{:?} {:#?}", s.groups.iter().map(|g| (&g.kind, &g.key, &g.summary)).collect::<Vec<_>>(), s.runs);
    let g = races[0];
    assert_eq!(g.key, "the shown screen, in game");
    assert_eq!(g.runs, 2);
    assert!(g.summary.contains("character row 12"), "{}", g.summary);
    // Who wrote: the store in draw.
    let w = g.examples[0].writer.as_ref().expect("who wrote");
    assert!(w.contains("LD (HL),A") && w.contains("draw"), "{w}");
    let (m, _) = check_replay(&t, &out, g);
    // At the moment the game loop runs (the menu's 500 frames are over).
    let ticks = t.sym("ticks").unwrap();
    assert!(m.peek(ticks) as u16 | (m.peek(ticks + 1) as u16) << 8 >= 500);
}

#[test]
fn same_seed_same_findings() {
    let t = fixture("clash");
    let pol = [Policy::Random, Policy::Joystick, Policy::Explorer];
    let (a, _) = session(&t, "det-a", 3, 0.5, &pol, 99);
    let (b, _) = session(&t, "det-b", 3, 0.5, &pol, 99);
    let sig = |s: &Session| {
        s.groups
            .iter()
            .map(|g| (g.kind.clone(), g.key.clone(), g.runs, g.count, g.examples.iter().map(|e| (e.run, e.frame)).collect::<Vec<_>>()))
            .collect::<Vec<_>>()
    };
    assert_eq!(sig(&a), sig(&b));
    let rows = |s: &Session| s.runs.iter().map(|r| (r.frames, r.presses, r.outcome.clone(), r.findings)).collect::<Vec<_>>();
    assert_eq!(rows(&a), rows(&b));
    assert_eq!(a.heat[0].cells, b.heat[0].cells);
    assert!(a.notes.iter().any(|n| n.starts_with("Determinism:")), "{:?}", a.notes);
}
