//! The classifier on small synthetic programs (a 48K at the BASIC prompt,
//! a program poked at $8000 and started there), and a smoke test on the
//! repository's own tapes.
//!
//!     cargo test -p zx-sweep --release

use zx::{Machine, Model};
use zx_sweep::classify::{Outcome, classify, classify_trace};
use zx_sweep::run::{Media, Settings, play, run_file};

fn settings() -> Settings {
    Settings { play_s: 30.0, shots_at: vec![5.0, 20.0, 30.0], ..Settings::default() }
}

/// A 48K at the BASIC prompt running `code` from $8000; `text` drawn at
/// row 10 in the ROM font first (and the copyright line cleared).
fn program(code: &[u8], text: &str) -> zx_sweep::classify::Verdict {
    program_as(code, text, false)
}

/// `program`, started as a BASIC line's `RANDOMIZE USR 32768` would be
/// when `from_basic`: the error stack (ERR_SP) points to MAIN-4, so a
/// report is printed (from the editor's own key wait, an error is an
/// editing error: a rasp and no report).
fn program_as(code: &[u8], text: &str, from_basic: bool) -> zx_sweep::classify::Verdict {
    let mut m = Machine::new(Model::Spectrum48k);
    for _ in 0..120 {
        m.run_frame();
    }
    // Clear the bitmap so the boot message does not count.
    for a in 0x4000u16..0x5800 {
        m.poke(a, 0);
    }
    let rom = zx_sweep::image::ROM_48;
    for (col, ch) in text.chars().enumerate() {
        let g = &rom[0x3D00 + (ch as usize - 32) * 8..][..8];
        for (i, &b) in g.iter().enumerate() {
            // Row 10 is in the second third: y = 80 + i.
            let y = 80 + i;
            let off = ((y & 0xC0) << 5) | ((y & 7) << 8) | ((y & 0x38) << 2) | col;
            m.poke(0x4000 + off as u16, b);
        }
    }
    for (i, &b) in code.iter().enumerate() {
        m.poke(0x8000 + i as u16, b);
    }
    if from_basic {
        m.poke(0xFF40, 0x03);
        m.poke(0xFF41, 0x13);
        m.poke(0x5C3D, 0x40);
        m.poke(0x5C3E, 0xFF);
        m.cpu_mut().sp = 0xFF40;
    }
    let c = m.cpu_mut();
    c.pc = 0x8000;
    c.halted = false;
    let tr = play(&mut m, Media::Instant, &settings(), 1234, &mut None);
    let v = classify_trace(&tr);
    eprintln!("{:?}: {} {:?} (text {:?})", v.outcome, v.evidence, v.tags, tr.text);
    v
}

/// 100 frames of "game" (HALT, border colour), then `tail`.
fn after_100_frames(tail: &[u8]) -> Vec<u8> {
    let mut c = vec![0x06, 100, 0xFB, 0x76, 0x78, 0xE6, 0x07, 0xD3, 0xFE, 0x10, 0xF8];
    c.extend_from_slice(tail);
    c
}

#[test]
fn drops_to_basic() {
    // RST 8 with error B: the ROM prints "B Integer out of range, 0:1".
    let v = program_as(&after_100_frames(&[0xCF, 0x0A]), "", true);
    assert_eq!(v.outcome, Outcome::Basic, "{v:?}");
    assert!(v.evidence.contains("B Integer out of range"), "{v:?}");
    assert!(v.first_trouble.is_some_and(|f| (100..200).contains(&f)), "{v:?}");
}

#[test]
fn resets() {
    // DI; JP 0: the ROM starts again and prints its copyright line.
    let v = program(&after_100_frames(&[0xF3, 0xC3, 0x00, 0x00]), "");
    assert_eq!(v.outcome, Outcome::Reset, "{v:?}");
    assert!(v.evidence.contains("Sinclair Research"), "{v:?}");
}

#[test]
fn hangs() {
    // EI; JR $: nothing moves, whatever the bot presses.
    let v = program(&[0xFB, 0x18, 0xFE], "");
    assert_eq!(v.outcome, Outcome::Hang, "{v:?}");
    assert!(v.evidence.contains("running 8001"), "{v:?}");
}

#[test]
fn crashes_with_halt_and_interrupts_off() {
    let v = program(&after_100_frames(&[0xF3, 0x76]), "");
    assert_eq!(v.outcome, Outcome::Crash, "{v:?}");
    assert!(v.evidence.contains("HALT with interrupts off at 800C"), "{v:?}");
}

#[test]
fn runs() {
    // Each frame, the next screen byte changes.
    let code = [0x21, 0x00, 0x40, 0xFB, 0x76, 0x34, 0x23, 0x7C, 0xFE, 0x58, 0x20, 0xF8, 0x18, 0xF2];
    let v = program(&code, "");
    assert_eq!(v.outcome, Outcome::Ok, "{v:?}");
    assert_eq!(v.first_trouble, None);
}

#[test]
fn stop_the_tape_and_no_further() {
    let v = program(&[0xFB, 0x18, 0xFE], "STOP THE TAPE, PRESS ANY KEY");
    assert_eq!(v.outcome, Outcome::NeedsKey, "{v:?}");
}

#[test]
fn answers_to_keys_count_as_running() {
    // Waits for any key (port $FE, all half-rows), then changes the
    // border, forever: a title page the bot gets past.
    // 8000: XOR A; IN A,($FE); CPL; AND $1F; JR Z,8000
    // 8008: EI; INC A; AND 7; OUT ($FE),A; HALT; JR 8009
    let code = [0xAF, 0xDB, 0xFE, 0x2F, 0xE6, 0x1F, 0x28, 0xF8, 0xFB, 0x3C, 0xE6, 0x07, 0xD3, 0xFE, 0x76, 0x18, 0xF8];
    let v = program(&code, "PRESS ANY KEY");
    assert_eq!(v.outcome, Outcome::Ok, "{v:?}");
}

fn repo_file(rel: &str) -> Option<Vec<u8>> {
    std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(rel)).ok()
}

#[test]
fn smoke_glimmerwood() {
    let Some(data) = repo_file("games/showcase/glimmerwood.tap") else {
        eprintln!("skipped: no games/showcase/glimmerwood.tap");
        return;
    };
    let run = run_file("glimmerwood.tap", &data, &Settings::default(), &mut None);
    let v = classify(&run);
    let tr = run.trace.as_ref().unwrap();
    eprintln!("{v:?} machine {:?} load {:?}", tr.model, tr.load_end);
    assert_eq!(v.outcome, Outcome::Ok, "{v:?}");
    assert_eq!(tr.tape_block_end, tr.tape_blocks, "the whole tape loaded");
    assert_eq!(tr.shots.len(), 3);
    // Deterministic: the same run twice gives the same pictures.
    let again = run_file("glimmerwood.tap", &data, &Settings::default(), &mut None);
    assert_eq!(again.trace.unwrap().shots, tr.shots);
}

#[test]
fn smoke_hwtest() {
    let Some(data) = repo_file("games/hwtest/hwtest.tap") else {
        eprintln!("skipped: no games/hwtest/hwtest.tap");
        return;
    };
    let run = run_file("hwtest.tap", &data, &Settings::default(), &mut None);
    let v = classify(&run);
    let tr = run.trace.as_ref().unwrap();
    eprintln!("{v:?} text {:?}", tr.text);
    // The test ends on its result page (no input read): a still screen, not
    // a failure to load or a crash.
    assert!(matches!(v.outcome, Outcome::Hang | Outcome::Ok), "{v:?}");
    let code = tr.text.iter().find(|l| l.starts_with("CODE ")).expect("the result code is on screen");
    // On the machine machine choice picked, the code Ferrite's goldens give.
    let want = match tr.model {
        Model::Spectrum48k => "CODE 48K-PPPPPPS-93C4",
        Model::Spectrum128k => "CODE 128-PPPPPPP-E8D7",
        other => panic!("hwtest chose {other:?}"),
    };
    assert_eq!(code, want);
}

#[test]
fn smoke_hwtest_tzx_and_glimmerwood_tzx() {
    for rel in ["games/hwtest/hwtest.tzx", "games/showcase/glimmerwood.tzx"] {
        let Some(data) = repo_file(rel) else { continue };
        let name = rel.rsplit('/').next().unwrap();
        let v = classify(&run_file(name, &data, &Settings::default(), &mut None));
        eprintln!("{rel}: {v:?}");
        assert!(matches!(v.outcome, Outcome::Hang | Outcome::Ok), "{rel}: {v:?}");
    }
}
