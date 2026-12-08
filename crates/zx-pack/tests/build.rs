//! `build` on the sample project in tests/fixtures/bounce: manifest ->
//! tapes, run on the emulated Spectrum.

mod common;

use std::path::{Path, PathBuf};

use zx::{Machine, Model, Options};
use zx_pack::{BuildError, BuildOutput, Manifest, Packing, Target, build};

fn dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/bounce")
}

fn manifest() -> Manifest {
    Manifest::parse(&std::fs::read_to_string(dir().join("ferrite-game.toml")).unwrap()).unwrap()
}

fn build_it(m: &Manifest) -> BuildOutput {
    let d = dir();
    build(m, &|p| std::fs::read(d.join(p))).unwrap_or_else(|e| panic!("{e}"))
}

fn sym(out: &BuildOutput, name: &str) -> u16 {
    out.symbols.iter().find(|(n, _)| n == name).unwrap_or_else(|| panic!("no symbol {name}")).1
}

/// Load a tape and check: the loading screen is intact while loading, then
/// the game animates (frame counter, ball position, floor colours).
fn play(model: Model, out: &BuildOutput, file: &str, fast: bool, max_frames: usize) {
    let what = format!("{model:?} {file} fast={fast}");
    let scr = std::fs::read(dir().join("loading.scr")).unwrap();
    let level = std::fs::read(dir().join("level.bin")).unwrap();
    let mut m = Machine::new(model);
    m.set_frame_skip(true);
    m.set_options(Options { tape_fast_load: fast, tape_sound: false, ..Default::default() });
    m.load_file(file, out.file(file).unwrap()).unwrap();
    let ticks = sym(out, "ticks");
    let (x, y) = (sym(out, "x"), sym(out, "y"));
    let word = |m: &Machine, a: u16| m.peek(a) as u16 | (m.peek(a + 1) as u16) << 8;
    let mut shown = None;
    let mut started = None;
    for f in 0..max_frames {
        m.run_frame();
        if shown.is_none() && m.save_screen() == scr {
            shown = Some(f);
        }
        if word(&m, ticks) > 0 && m.cpu().pc >= 0x8000 && m.cpu().pc < 0xC000 {
            started = Some(f);
            break;
        }
    }
    let text = common::screen_text(&m).join("\n");
    let started = started.unwrap_or_else(|| panic!("{what}: the game did not start; screen:\n{text}"));
    let shown = shown.unwrap_or_else(|| panic!("{what}: loading screen never seen intact"));
    assert!(shown < started, "{what}");
    // The level map is in memory (bank 0 on the 128K).
    let lv = |a: usize| if model.is_48k_class() { m.peek(0xC000 + a as u16) } else { m.ram_bank(0)[a] };
    assert!((0..level.len()).all(|i| lv(i) == level[i]), "{what}: level block differs");
    // It animates.
    let (t0, x0, y0) = (word(&m, ticks), m.peek(x), m.peek(y));
    let floor0: Vec<u8> = (0..64).map(|i| m.peek(0x5800 + 22 * 32 + i)).collect();
    for _ in 0..7 {
        m.run_frame();
    }
    let (t1, x1, y1) = (word(&m, ticks), m.peek(x), m.peek(y));
    let floor1: Vec<u8> = (0..64).map(|i| m.peek(0x5800 + 22 * 32 + i)).collect();
    assert!(t1 >= t0 + 6, "{what}: ticks {t0} -> {t1}");
    assert!(x1 != x0 && y1 != y0, "{what}: ball did not move ({x0},{y0}) -> ({x1},{y1})");
    assert_ne!(floor0, floor1, "{what}: floor colours do not scroll");
    // The ball is drawn where the game thinks it is.
    let attr = m.peek(0x5800 + y1 as u16 * 32 + x1 as u16);
    assert_eq!(attr, 0x42, "{what}: ball attribute");
    eprintln!("{what}: screen intact at frame {shown}, game running at frame {started}");
}

#[test]
fn sample_game_builds_and_runs() {
    let m = manifest();
    assert_eq!(m.name, "bounce");
    let out = build_it(&m);
    eprintln!("{}", out.report);
    let names: Vec<&str> = out.files.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["bounce.tap", "bounce.tzx"]);
    assert_eq!(out.entry, Some(sym(&out, "start")));
    assert!(out.symbols.iter().any(|(n, _)| n == "main"));
    let r = &out.report;
    assert_eq!(r.blocks.len(), 2);
    assert_eq!((r.blocks[0].name.as_str(), r.blocks[1].name.as_str()), ("bounce", "level"));
    assert_eq!(r.blocks[1].packing, Packing::Zx0);
    assert!(r.blocks[1].stored < r.blocks[1].len / 3, "level map compresses well");
    assert!(r.turbo_boot.is_some() && r.tzx_seconds.unwrap() < r.tap_seconds.unwrap());
    let report = r.to_string();
    assert!(report.contains("RANDOMIZE USR") && report.contains("zx0"), "{report}");

    let tape = zx_tape::Tape::from_bytes(out.file("bounce.tzx").unwrap(), "bounce.tzx").unwrap();
    assert_eq!(tape.archive_info().title.as_deref(), Some("Bounce"));
    assert_eq!(tape.archive_info().year.as_deref(), Some("2026"));
    assert!(tape.blocks().iter().filter(|b| b.kind == "Turbo").count() == 2);

    for model in [Model::Spectrum48k, Model::Spectrum128k] {
        play(model, &out, "bounce.tap", true, 1000);
        play(model, &out, "bounce.tzx", true, 3000);
    }
    play(Model::Spectrum48k, &out, "bounce.tap", false, 8000);
    play(Model::Spectrum128k, &out, "bounce.tzx", false, 8000);
}

#[test]
fn variants_of_the_manifest() {
    // 128K target, no turbo, no compression, only a .tap.
    let mut m = manifest();
    m.model = Target::Spectrum128k;
    m.turbo = None;
    m.compress = false;
    m.blocks[1].compress = Some(false);
    m.formats = vec![zx_pack::Format::Tap];
    m.output = Some("plain".into());
    let out = build_it(&m);
    assert_eq!(out.files.len(), 1);
    assert!(out.report.blocks.iter().all(|b| b.packing == Packing::Stored));
    assert!(out.report.boot.is_none());
    play(Model::Spectrum128k, &out, "plain.tap", true, 1000);
}

#[test]
fn build_errors() {
    let d = dir();
    let read = |p: &str| std::fs::read(d.join(p));
    let mut m = manifest();
    m.source = "missing.asm".into();
    assert!(matches!(build(&m, &read), Err(BuildError::Io { .. })));

    let bad = |src: &'static str| move |p: &str| if p == "game.asm" { Ok(src.as_bytes().to_vec()) } else { std::fs::read(dir().join(p)) };
    let m = manifest();
    let e = build(&m, &bad(" org $8000\n ld a,(\n")).unwrap_err();
    assert!(matches!(e, BuildError::Asm { .. }), "{e}");
    assert!(e.to_string().contains("game.asm:2:"), "{e}");

    let e = build(&m, &bad(" org $8000\nmain: ret\n")).unwrap_err();
    assert!(e.to_string().contains("'start'"), "unknown 'at' label: {e}");

    let mut m = manifest();
    m.entry = Some("nowhere".into());
    assert!(build(&m, &read).unwrap_err().to_string().contains("nowhere"));

    let mut m = manifest();
    m.screen = Some("level.bin".into());
    assert!(build(&m, &read).unwrap_err().to_string().contains("6912"));
}
