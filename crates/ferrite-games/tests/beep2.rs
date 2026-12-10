//! Kit module beep2 (`b2_`, games/kit/beep2.asm): two-voice beeper music
//! for the 48K, songs from zx-music's AY-to-beeper converter.
//!
//! * Contracts: every routine has one, they parse and the static checker
//!   (`zxc_contract::check_with`) agrees with them (registers, stack; the
//!   hook through its `;@ callback` shape).
//! * Costs: the declared costs measured on a flat Z80 (uncontended).
//! * Runs: the hook stops the music (b2_play returns its answer, the
//!   interrupts are on again), b2_cont plays the stopped tick and goes
//!   on, a song without a loop ends with 0.
//! * From C and BASIC: a project selecting the module plays a converted
//!   song through `kit_b2_play` with a hook written in the language, on
//!   an emulated 48K.
//!
//! The engine's tick timing (B2_TICK_T, B2_EVENT_T, the drums) and its
//! voices against the converter are tested in zx-music
//! (tests/beeper_music.rs).

use std::collections::BTreeMap;

use ferrite_games::kit_support::{self, Cpu};
use ferrite_games::{demo, games_dir};
use zx_music::beeper_music::{BeeperOptions, BeeperSong, to_beeper};
use zxc_contract::{CheckOptions, Contract};

fn source() -> String {
    std::fs::read_to_string(games_dir().join("kit").join("beep2.asm")).unwrap()
}

/// The demo song, as the beeper plays it.
fn demo_song(looping: bool) -> BeeperSong {
    to_beeper(&zx_music::demo_song(), &BeeperOptions { looping, ..BeeperOptions::default() }).unwrap()
}

/// A flat program: a test hook (counts its calls; stops with A = 7 when
/// b2_ticks reaches `stop_at`), the module and a song.
fn program(song: &BeeperSong) -> z80_asm::Assembly {
    kit_support::assemble(&format!(
        " org $8000\nstart:  ret\n\
         hook:   ld hl,hook_n\n        inc (hl)\n        ld hl,(b2_ticks)\n        ld a,(stop_at)\n        cp l\n        ld a,0\n        ret nz\n        ld a,7\n        ret\n\
         never:  xor a\n        ret\nstop_at: db 255\nhook_n: db 0\n include \"beep2.asm\"\n{}",
        song.to_asm("song")
    ))
}

// ------------------------------------------------------------ contracts

fn contracts() -> BTreeMap<String, Contract> {
    let d = zxc_contract::parse_source(&source());
    assert!(d.errors.is_empty(), "{:?}", d.errors);
    d.contracts.into_iter().map(|c| (c.name.clone(), c)).collect()
}

#[test]
fn every_routine_has_a_contract() {
    let a = program(&demo_song(true));
    let all = contracts();
    let text = source();
    let rs = zx_unit::routines::parse(&text);
    let missing: Vec<String> = rs.iter().filter(|r| r.contract.is_none()).map(|r| r.name.clone()).collect();
    assert!(missing.is_empty(), "routines without a ;@ contract: {missing:?}");
    for r in &rs {
        assert!(r.comment.iter().all(|c| !c.starts_with('@')), "{}: a ;@ line in the prose", r.name);
    }
    let d = zx_unit::routines::declarations(&text);
    for v in &d.vars {
        assert!(a.symbol(&v.name).is_some(), "var {} is no symbol", v.name);
    }
    for c in &d.consts {
        assert!(a.symbol(&c.name).is_some(), "const {} is no symbol", c.name);
    }
    for name in all.keys() {
        assert!(a.symbol(name).is_some(), "contract for {name}, no such symbol");
    }
    eprintln!("beep2: {} routines, {} contracts, {} vars, {} consts", rs.len(), all.len(), d.vars.len(), d.consts.len());
}

#[test]
fn contracts_hold_statically() {
    let a = program(&demo_song(true));
    let mut mem = vec![0u8; 65536];
    for (at, bytes) in &a.chunks {
        mem[*at as usize..*at as usize + bytes.len()].copy_from_slice(bytes);
    }
    let sym = |n: &str| a.symbol(n).unwrap_or_else(|| panic!("no symbol {n}"));
    let d = zxc_contract::parse_source(&source());
    let mut patches = Vec::new();
    let mut shapes = Vec::new();
    for p in &d.patches {
        match d.callbacks.iter().find(|cb| p.targets == [cb.name.clone()]) {
            Some(cb) => shapes.push((sym(&p.site), cb.clone())),
            None => patches.push((sym(&p.site), p.targets.iter().map(|t| sym(t)).collect::<Vec<u16>>())),
        }
    }
    assert_eq!(shapes.len(), 1, "the hook's call site");
    let all = contracts();
    let by_addr: Vec<(u16, &Contract)> = all.values().map(|c| (sym(&c.name), c)).collect();
    let mut bad = Vec::new();
    for (name, c) in &all {
        let callee = |at: u16| by_addr.iter().find(|(x, cc)| *x == at && cc.name != *name).map(|(_, cc)| (*cc).clone());
        let r = zxc_contract::check_with(c, sym(name), &|x| mem[x as usize], &CheckOptions { callee: &callee, patches: &patches, shapes: &shapes });
        eprintln!("{name:<12} changes {:<26} stack {:>2}{}  {}", r.changed.to_string(), r.max_stack, if r.stack_more { "+" } else { " " }, c.to_line());
        if let Some(why) = &r.not_checkable {
            bad.push(format!("{name}: not checkable: {why}"));
            continue;
        }
        if !r.undeclared.is_empty() {
            bad.push(format!("{name}: changes {} (not declared)", r.undeclared));
        }
        let over = c.changed() - r.changed;
        if !over.is_empty() {
            bad.push(format!("{name}: declares {over}, which no path changes"));
        }
        if c.stack.unwrap_or(0) != r.max_stack || c.stack_more != r.stack_more {
            bad.push(format!("{name}: stack {}{} (declared {:?}{})", r.max_stack, if r.stack_more { "+" } else { "" }, c.stack, if c.stack_more { "+" } else { "" }));
        }
        bad.extend(r.problems.iter().map(|p| format!("{name}: {p}")));
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

// ------------------------------------------------------------ costs

/// A flat Z80 with the program, after b2_play has run 3 ticks (so the
/// song's state is set up for the internal routines).
fn started(song: &BeeperSong) -> Cpu {
    let a = program(song);
    let mut c = Cpu::new(&a);
    let stop = c.sym("stop_at");
    c.poke(stop, 3);
    c.cpu.hl = c.sym("song");
    c.cpu.de = c.sym("hook");
    c.cpu.bc = 52;
    c.call_sym("b2_play");
    assert_eq!(c.a(), 7);
    c
}

#[test]
fn declared_costs_hold() {
    let all = contracts();
    let mut c = started(&demo_song(true));
    let mut measured = Vec::new();
    let mut check = |name: &str, what: String, t: u64, count: &dyn Fn(&str) -> u64| {
        let cost = all[name].cost.clone().unwrap_or_else(|| panic!("{name}: no cost"));
        eprintln!("{name:<11} {what:<16} {t:>6} T  (cost {cost})");
        assert!(cost.holds(t, count), "{name} {what}: {t} T, declared {cost}");
        measured.push(name.to_string());
    };
    let t = c.call_sym("b2_anykey");
    check("b2_anykey", "no key".into(), t, &|_| 0);
    let va = c.sym("b2_va_note");
    c.cpu.hl = va;
    let t = c.call_sym("b2_start");
    check("b2_start", "voice A".into(), t, &|_| 0);
    let t = c.call_sym("b2_voices");
    check("b2_voices", "".into(), t, &|_| 0);
    for loops in [1u64, 2, 255, 256, 257, 512, 513, 546, 1000, 4097] {
        c.cpu.hl = loops as u16;
        let t = c.call_sym("b2_sound");
        let wraps = (loops - 1) / 256;
        check("b2_sound", format!("{loops} loops"), t, &|p| if p == "wrap" { wraps } else { loops });
    }
    for (d, name) in [(1, "kick"), (2, "snare"), (3, "hat")] {
        c.set_a(d);
        let t = c.call_sym("b2_drums");
        check("b2_drums", name.into(), t, &|_| 0);
    }
    for (name, k) in &all {
        if k.cost.is_some() && !measured.contains(name) {
            panic!("{name}: cost {} declared but not measured here", k.cost.as_ref().unwrap());
        }
    }
}

// ------------------------------------------------------------ runs

#[test]
fn the_hook_stops_the_music_and_b2_cont_goes_on() {
    let song = demo_song(true);
    let want = song.ticks();
    for ints in [false, true] {
        let a = program(&song);
        let mut c = Cpu::new(&a);
        let (stop, hook_n, ticks, events) = (c.sym("stop_at"), c.sym("hook_n"), c.sym("b2_ticks"), c.sym("b2_events"));
        c.poke(stop, 10);
        (c.cpu.iff1, c.cpu.iff2) = (ints, ints);
        c.cpu.hl = c.sym("song");
        c.cpu.de = c.sym("hook");
        c.cpu.bc = 52;
        (c.cpu.ix, c.cpu.iy) = (0x1234, 0x5678);
        let t = c.call_limit(c.sym("b2_play"), 5_000_000);
        assert_eq!(c.a(), 7, "b2_play returns the hook's answer");
        assert_eq!((c.word(ticks), c.peek(hook_n)), (10, 10));
        assert_eq!((c.cpu.iff1, c.cpu.iff2), (true, true), "interrupts on again");
        assert_eq!((c.cpu.ix, c.cpu.iy), (0x1234, 0x5678));
        // 9 ticks played (the hook stopped the tenth before its sound)
        let ideal = song.tick_loops as f64 / 256.0 * 128.0;
        assert!((t as f64 - 9.0 * ideal).abs() < 2500.0, "{t} T for 9 ticks");
        // events read: those starting in ticks 0-9
        let starts = song.events.iter().filter(|e| e.tick < 10).count();
        assert_eq!(c.word(events) as usize, starts);
        // b2_cont: the tenth tick plays without a hook call, then 11-20
        c.poke(stop, 20);
        c.cpu.de = c.sym("hook");
        c.cpu.bc = 52;
        let t = c.call_limit(c.sym("b2_cont"), 5_000_000);
        assert_eq!(c.a(), 7);
        assert_eq!((c.word(ticks), c.peek(hook_n)), (20, 20));
        assert!((t as f64 - 10.0 * ideal).abs() < 2500.0, "{t} T for 10 ticks");
        assert_eq!((c.cpu.iff1, c.cpu.iff2), (true, true));
        let starts = song.events.iter().filter(|e| e.tick < 20).count();
        assert_eq!(c.word(events) as usize, starts);
        // the voices are where the converter says tick 19 is
        let w = want[19];
        assert_eq!(c.peek(c.sym("b2_sound.dutya") + 1), w.a.width);
        assert_eq!(c.peek(c.sym("b2_sound.wb") + 1), w.b.width);
    }
}

#[test]
fn a_song_without_a_loop_ends_with_0() {
    let song = demo_song(false);
    let a = program(&song);
    let mut c = Cpu::new(&a);
    c.cpu.hl = c.sym("song");
    c.cpu.de = c.sym("never");
    c.cpu.bc = 14;
    c.call_limit(c.sym("b2_play"), 100_000_000);
    assert_eq!(c.a(), 0);
    assert_eq!(c.word(c.sym("b2_ticks")) as u32, song.ticks);
    assert_eq!(c.word(c.sym("b2_events")) as usize, song.events.len());
    // and again: it returns at once
    c.cpu.de = c.sym("never");
    let t = c.call_sym("b2_cont");
    assert_eq!(c.a(), 0);
    assert!(t < 1000, "{t}");
}

// ------------------------------------------------------------ C, BASIC

/// Run a built project on a 48K until `_done` is set; frames taken and
/// the machine.
fn run_48k(b: &zxc::project::ProjectBuild, done: &str) -> (usize, zx::Machine) {
    let sym = |n: &str| b.build.symbol(n).unwrap_or_else(|| panic!("no symbol {n}"));
    let mut mc = zx::Machine::new(zx::Model::Spectrum48k);
    for _ in 0..100 {
        mc.run_frame();
    }
    for (at, bytes) in b.build.image() {
        for (i, x) in bytes.iter().enumerate() {
            mc.poke(at.wrapping_add(i as u16), *x);
        }
    }
    mc.cpu_mut().pc = b.build.entry;
    let mut audio = Vec::new();
    mc.take_audio(&mut audio);
    let mut frames = 0;
    while mc.peek(sym(done)) == 0 && frames < 400 {
        mc.run_frame();
        frames += 1;
    }
    (frames, mc)
}

/// The sound of a run: not silence, and no long gap in it.
fn heard(mc: &mut zx::Machine) {
    let mut audio = Vec::new();
    mc.take_audio(&mut audio);
    let mean = audio.iter().sum::<f32>() / audio.len() as f32;
    let var = audio.iter().map(|x| (x - mean) * (x - mean)).sum::<f32>() / audio.len() as f32;
    assert!(var > 1e-4, "silence ({} samples, variance {var})", audio.len());
}

fn check_run(lang: &str, b: &zxc::project::ProjectBuild) {
    let sym = |n: &str| b.build.symbol(n).unwrap_or_else(|| panic!("no symbol {n}"));
    let (frames, mut mc) = run_48k(b, "_done");
    let rd16 = |mc: &zx::Machine, n: &str| mc.peek(sym(n)) as u16 | (mc.peek(sym(n) + 1) as u16) << 8;
    eprintln!("{lang}: {frames} frames, why {}, ticks {}", mc.peek(sym("_why")), rd16(&mc, "_ticks"));
    assert_eq!(mc.peek(sym("_done")), 1, "{lang}: did not finish");
    assert_eq!(mc.peek(sym("_why")), 9, "{lang}: the hook's answer");
    assert_eq!(rd16(&mc, "_ticks"), 100, "{lang}");
    // 99 ticks of 19.99 ms (an AY frame), 48K frames of 19.97 ms
    assert!((98..=102).contains(&frames), "{lang}: {frames} frames");
    assert_eq!(mc.cpu().iff1, true, "{lang}: interrupts back on");
    heard(&mut mc);
}

#[test]
fn from_c() {
    let song = demo_song(true);
    let main_c = format!(
        "#include <stdint.h>\n#include \"kit.h\"\n\n{}\n\
         uint8_t done;\nuint8_t why;\nuint16_t ticks;\n\n\
         uint8_t hook(void)\n{{\n    return kit_b2_ticks >= 100 ? 9 : 0;\n}}\n\n\
         int main(void)\n{{\n    kit_b2_border = 1;\n    why = kit_b2_play(song, hook, 200);\n    ticks = kit_b2_ticks;\n    done = 1;\n    for (;;) {{}}\n}}\n",
        song.to_c("song")
    );
    let mut p = demo::project_c();
    let mut m = p.manifest().unwrap();
    m.sources.clear();
    m.compile.org = Some(0x8000);
    let k = m.kit.as_mut().unwrap();
    k.modules = Some(vec!["beep2".into()]);
    k.config.clear();
    p.generated.insert("main.c".into(), main_c.into_bytes());
    let b = p.build(&m).unwrap_or_else(|e| panic!("{e}"));
    let kh = &b.generated.iter().find(|(p, _)| p == "build/include/kit.h").unwrap().1;
    assert!(kh.contains("typedef uint8_t (*kit_b2_hook_fn)(void);"), "{kh}");
    assert!(kh.contains("uint8_t kit_b2_play(const uint8_t *song, kit_b2_hook_fn hook, uint16_t hook_t)"), "{kh}");
    check_run("C", &b);
}

#[test]
fn from_basic() {
    let song = demo_song(true);
    let main_bas = format!(
        "#include \"kit.bas\"\n\nDIM done, why AS UByte\nDIM ticks AS UInteger\n{}\n\
         FUNCTION hook() AS UByte\n    IF kit_b2_ticks >= 100 THEN RETURN 9\n    RETURN 0\nEND FUNCTION\n\n\
         kit_b2_border = 1\nwhy = kit_b2_play(@song(0), @hook, 300)\nticks = kit_b2_ticks\ndone = 1\nDO\nLOOP\n",
        song.to_basic("song")
    );
    let mut p = demo::project_bas();
    let mut m = p.manifest().unwrap();
    m.sources.clear();
    m.compile.org = Some(0x8000);
    let k = m.kit.as_mut().unwrap();
    k.modules = Some(vec!["beep2".into()]);
    k.config.clear();
    p.generated.insert("main.bas".into(), main_bas.into_bytes());
    let b = p.build(&m).unwrap_or_else(|e| panic!("{e}"));
    let kb = &b.generated.iter().find(|(p, _)| p == "build/include/kit.bas").unwrap().1;
    assert!(kb.contains("DECLARE FUNCTION kit_b2_play("), "{kb}");
    check_run("BASIC", &b);
}
