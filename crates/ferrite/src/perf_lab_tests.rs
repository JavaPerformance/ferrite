//! S1 phases 2-3's acceptance tests (docs/PART-B-STAGES.md): replay
//! determinism, a forced overrun caught and replayed to the same cost, A/B
//! on a known change, the game loop of a non-Kit program and of Swarm,
//! the model matrix on Glimmerwood.

use std::sync::Arc;

use zx_history::{History, Media, Origin, Replay};

use super::*;
use crate::perf::{CycleKind, PerfTracker, Telemetry};
use crate::perf_loop::{WaitKind, copy_machine, find_loop};

/// A program without the Kit: a HALT main loop whose update draws a line
/// and, every 8th update, does more than a frame's work (an overrun on
/// purpose). `extra`: a routine of known cost called every update (the B
/// of an A/B).
fn program(extra: bool) -> zxc::Build {
    let call_extra = if extra { "        call extra\n" } else { "" };
    let src = format!(
        "        org $8000
start:  ei
main:
wait:   halt
        call update
        jr main

update: ld hl,count
        inc (hl)
        ld a,(hl)
        and 7
        jr nz,light
        call heavy
light:  call draw
{call_extra}        ret

draw:   ld hl,$4000
        ld a,(count)
        ld b,64
d1:     ld (hl),a
        inc hl
        djnz d1
        ret

heavy:  ld bc,3000
h1:     dec bc
        ld a,b
        or c
        jr nz,h1
        ret

extra:  ld b,200
e1:     djnz e1
        ret

count:  db 0
        end start
"
    );
    zxc::build_asm(&[zxc::SourceFile::new("main.asm", &src)], &zxc::Options::default()).unwrap()
}

const LABELS: [&str; 9] = ["start", "main", "wait", "update", "light", "draw", "heavy", "extra", "count"];

fn symbols_of(b: &zxc::Build) -> Symbols {
    let mut s = Symbols::default();
    s.set_source("test", LABELS.iter().filter_map(|n| b.symbol(n).map(|a| (n.to_string(), a))));
    s
}

fn media(name: &str, data: Vec<u8>) -> Media {
    Media { name: name.into(), data: Arc::new(data) }
}

/// Record a session: the tape loaded on `model`, `frames` frames, keys
/// pressed now and then (the history records them); `each` sees every
/// frame.
fn record(
    model: zx::Model,
    m0: &Media,
    frames: u64,
    mut each: impl FnMut(&mut zx::Machine, &mut History, u64),
) -> (zx::Machine, History) {
    let mut m = zx::Machine::new(model);
    m.set_options(zx::Options { tape_sound: false, ..Default::default() });
    m.load_file(&m0.name, &m0.data).unwrap();
    let mut h = History::new(zx_history::Settings::default());
    h.begin(&m, Origin::load(m0.name.clone(), Some(m0.clone())));
    let keys = [zx::Key::O, zx::Key::P, zx::Key::Space];
    let mut audio = Vec::new();
    for f in 0..frames {
        if f >= 400 && f % 97 == 0 {
            m.key(keys[(f / 97) as usize % keys.len()], true);
        }
        if f >= 400 && f % 97 == 9 {
            m.release_all_keys();
        }
        h.before_frame(&mut m);
        while m.run_frame().breakpoint {}
        h.after_run(&m);
        audio.clear();
        m.take_audio(&mut audio);
        each(&mut m, &mut h, f);
    }
    (m, h)
}

fn replay_of(m: &zx::Machine, h: &mut History) -> Replay {
    zx_history::file::parse(&h.save_replay(m, "test").unwrap()).unwrap()
}

/// The test program's loop, as the finder reports it (HALT at `wait`).
fn tel_of(b: &zxc::Build) -> Telemetry {
    let w = b.symbol("wait").unwrap();
    Telemetry { update_end: Some(w), update_start: Some(w + 1), detected: true, ..Default::default() }
}

/// Two runs of the same recording give the same numbers; the recording
/// plays exactly with the profiler on (no divergence).
#[test]
fn replay_profiling_is_deterministic() {
    let b = program(false);
    let tape = media("test.tap", b.tap("test"));
    let (m, mut h) = record(zx::Model::Spectrum48k, &tape, 900, |_, _, _| {});
    let r = replay_of(&m, &mut h);
    let syms = symbols_of(&b);
    let o = RunOpts { label: "A".into(), tel: Some(tel_of(&b)), ..Default::default() };
    let one = profile_replay(&r, &o, &syms).unwrap();
    let two = profile_replay(&r, &o, &syms).unwrap();
    assert_eq!(one.diverged, None, "the recording plays exactly with the profiler on");
    assert_eq!(one.frames, r.end.frame);
    assert_eq!(one.numbers(), two.numbers());
    let c = one.status.cadence.clone().unwrap();
    assert_eq!(c.kind, CycleKind::Updates);
    // Every 8th update takes 2 frames.
    assert_eq!(c.typical, 1);
    assert!(c.hist[1] > 0 && c.hist[1] * 8 <= c.cycles as u32 + 8, "{:?}", c.hist);
    assert!(one.routines.iter().any(|x| x.name == "heavy" && x.calls > 0), "{:?}", one.routines);
    let fps = one.frames as f64 / one.elapsed.as_secs_f64();
    eprintln!("replay profiling: {} frames in {:.2} s ({fps:.0} frames/s)", one.frames, one.elapsed.as_secs_f64());
}

/// Slow-update capture: the overrun is caught live (with a rewind point)
/// and replays from the history to the same cost, the heavy routine in
/// its detail; the machine is put back where it was.
#[test]
fn a_forced_overrun_is_caught_and_replays_to_the_same_cost() {
    let b = program(false);
    let tape = media("test.tap", b.tap("test"));
    let tel = tel_of(&b);
    let mut t = PerfTracker::new();
    t.set_telemetry(Some(tel.clone()));
    let mut on = false;
    let (mut m, mut h) = record(zx::Model::Spectrum48k, &tape, 700, |m, _, f| {
        if f == 300 {
            m.set_perf(Some(t.config()));
            on = true;
        } else if on {
            t.after_frame(m);
        }
    });
    let s = t.status();
    assert!(s.detected && s.updates_per_s.is_some(), "{:?}", s.cadence);
    assert!(!s.slow.is_empty(), "no slow update caught");
    let slow = s.slow[1];
    assert_eq!((slow.kind, slow.frames, slow.target), (CycleKind::Updates, 2, 1), "{slow:?}");
    assert!(slow.work > 69_888, "{slow:?}");
    assert_eq!(s.worst[0].work, s.slow.iter().map(|c| c.work).max().unwrap());
    m.set_perf(None);
    let before = (m.frame_count(), zx_history::codec::hash64(&m.save_state()));
    let d = replay_slow(&mut h, &mut m, &slow, Some(tel), &symbols_of(&b)).unwrap();
    assert!(d.same(), "live {:?}, replayed {:?}", d.cycle, d.replayed);
    assert_eq!(d.routines.first().map(|r| r.name.as_str()), Some("heavy"), "{:?}", d.routines);
    assert_eq!(before, (m.frame_count(), zx_history::codec::hash64(&m.save_state())), "put back");
    eprintln!("slow update: {slow:?}; replayed {:?}; top {:?}", d.replayed, &d.routines[..3.min(d.routines.len())]);
}

/// A/B: the same recording run on the program and on a build that calls
/// a routine of known cost every update: the comparison shows it.
#[test]
fn ab_compare_shows_a_known_change() {
    let a = program(false);
    let bb = program(true);
    let tape = media("test.tap", a.tap("test"));
    let (m, mut h) = record(zx::Model::Spectrum48k, &tape, 800, |_, _, _| {});
    let r = replay_of(&m, &mut h);
    let syms = symbols_of(&bb);
    let o = RunOpts { label: "before".into(), tel: Some(tel_of(&a)), ..Default::default() };
    let ra = profile_replay(&r, &o, &symbols_of(&a)).unwrap();
    // (The labels moved by the new CALL: the B build's own.)
    let ob = RunOpts {
        label: "after".into(),
        tel: Some(tel_of(&bb)),
        media: Some(media("test.tap", bb.tap("test"))),
        ..Default::default()
    };
    let rb = profile_replay(&r, &ob, &syms).unwrap();
    let c = compare(&ra, &rb);
    eprintln!("{}\n{:?}", c.summary, &c.routines[..3.min(c.routines.len())]);
    assert_eq!(c.helped, Some(false), "{}", c.summary);
    // `extra`: LD B,200 (7) + 199 DJNZ taken (13) + 1 not (8) + RET (10),
    // the CALL (17): 2,629 T an update, an update a frame mostly.
    let work = &c.metrics[1];
    assert!((2_200.0..3_000.0).contains(&work.delta()), "{:?}", work);
    // (`main` is the wait: its HALT's own T-states, a few fewer.)
    let top = c.routines.iter().find(|r| r.name != "main").unwrap();
    assert_eq!(top.name, "extra", "{:?}", c.routines);
    assert!(c.summary.contains("the biggest change: extra +"), "{}", c.summary);
    assert!(top.a == 0.0 && top.b > 1_000.0, "{top:?}");
    // Its own instructions: exactly the 2,612 T a call it costs, plus the
    // contention counted apart.
    let x = rb.routines.iter().find(|r| r.name == "extra").unwrap();
    assert_eq!(x.t - x.contention, 2_612 * x.calls, "{x:?}");
    // The same build again: no change.
    let same = compare(&ra, &profile_replay(&r, &o, &symbols_of(&a)).unwrap());
    assert_eq!(same.helped, None, "{}", same.summary);
    assert!(same.summary.starts_with("No measurable change"), "{}", same.summary);
}

/// The finder on the test program (no Kit): its HALT, an update a frame
/// mostly (every 8th takes 2).
#[test]
fn the_loop_of_a_non_kit_program_is_found() {
    let b = program(false);
    let tape = media("test.tap", b.tap("test"));
    let (m, _) = record(zx::Model::Spectrum48k, &tape, 400, |_, _, _| {});
    let mut c = copy_machine(&m).unwrap();
    let g = find_loop(&mut c, 150).unwrap();
    eprintln!("{g:?}");
    assert_eq!((g.kind, g.wait_at, g.exit), (WaitKind::Halt, b.symbol("wait").unwrap(), b.symbol("wait").unwrap() + 1));
    assert_eq!(g.typical(), 1);
    // 8 updates in 9 frames.
    assert!((g.per_s - 50.08 * 8.0 / 9.0).abs() < 2.5, "{g:?}");
    assert!(g.confidence > 0.8, "{g:?}");
}

/// The finder on Swarm (the Kit's C shooter): its wait is fr_update's,
/// and its rate is the Kit's own count.
#[test]
fn the_loop_of_swarm_is_found() {
    let p = ferrite_games::swarm::project();
    let pb = p.build(&p.manifest().unwrap()).unwrap();
    let tap = pb.output.files.iter().find(|f| f.name.ends_with(".tap")).unwrap().data.clone();
    let tel = Telemetry::resolve(&|n| pb.build.symbol(n), Some(&pb.build.debug)).unwrap();
    let (m, _) = record(zx::Model::Spectrum48k, &media("swarm.tap", tap), 600, |_, _, _| {});
    let mut c = copy_machine(&m).unwrap();
    let g = find_loop(&mut c, 150).unwrap();
    let (from, to) = (pb.build.symbol("fr_update").unwrap(), pb.build.symbol("fr_update.go").unwrap());
    eprintln!("{g:?} (fr_update ${from:04X}..${to:04X})");
    assert!(g.exit > from && g.exit <= to, "exit ${:04X} outside fr_update", g.exit);
    assert!(g.wait_at >= from && g.wait_at < to, "{g:?}");
    // The Kit's own telemetry on the same copy agrees on the rate.
    let mut c = copy_machine(&m).unwrap();
    let mut t = PerfTracker::new();
    t.set_telemetry(Some(tel));
    c.set_perf(Some(t.config()));
    for _ in 0..300 {
        c.run_frame();
        t.after_frame(&mut c);
    }
    let kit = t.status().updates_per_s.unwrap();
    assert!((g.per_s - kit).abs() <= kit * 0.1 + 0.5, "found {} updates/s, the Kit counts {kit}", g.per_s);
    assert!(g.confidence > 0.7, "{g:?}");
}

/// The model matrix: one Glimmerwood recording on the 48K, 128K, +2A and
/// Pentagon.
#[test]
fn model_matrix_on_glimmerwood() {
    // (The .tap: the ROM's loader, so it loads at once; the .tzx's
    // loader takes 100 s.)
    let path = ferrite_games::games_dir().join("showcase/glimmerwood.tap");
    let tape = media("glimmerwood.tap", std::fs::read(path).unwrap());
    let (m, mut h) = record(crate::demo::MODEL, &tape, 1500, |_, _, _| {});
    let r = replay_of(&m, &mut h);
    // Its loop, found on the recording's machine.
    let mut c = copy_machine(&m).unwrap();
    let g = find_loop(&mut c, 150).ok();
    eprintln!("Glimmerwood's loop: {g:?}");
    let o = RunOpts { label: "Glimmerwood".into(), tel: g.as_ref().map(|g| g.telemetry()), ..Default::default() };
    let rows = model_matrix(&r, &MATRIX_MODELS, &o, &Symbols::default()).unwrap();
    eprintln!("{}", matrix_table(&rows));
    assert_eq!(rows.len(), 4);
    for row in &rows {
        assert_eq!(row.error, None, "{row:?}");
        assert_eq!(row.frames, r.end.frame, "{row:?}");
        assert!(row.per_s > 0.0 && row.isr_depth > 0, "{row:?}");
    }
}

/// Replay profiling of an RZX (the machine's own recorder makes it): the
/// same file gives the same numbers, the updates timed and the heavy one
/// caught, as from the session format.
#[test]
fn an_rzx_recording_profiles_deterministically() {
    let b = program(false);
    let mut m = zx::Machine::new(zx::Model::Spectrum48k);
    m.set_options(zx::Options { tape_sound: false, ..Default::default() });
    m.load_file("test.tap", &b.tap("test")).unwrap();
    for _ in 0..300 {
        while m.run_frame().breakpoint {}
    }
    m.rzx_start_recording().unwrap();
    let mut audio = Vec::new();
    for f in 0..400u64 {
        if f % 50 == 0 {
            m.key(zx::Key::P, true);
        }
        if f % 50 == 7 {
            m.release_all_keys();
        }
        while m.run_frame().breakpoint {}
        audio.clear();
        m.take_audio(&mut audio);
    }
    let rzx = m.rzx_stop_recording().unwrap();
    // Recording changes nothing: the RZX played with it off and on ends in
    // the same state.
    let end_state = |perf: bool| {
        let mut m = zx::Machine::new(zx::Model::Spectrum48k);
        m.load_file("t.rzx", &rzx).unwrap();
        if perf {
            m.set_perf(Some(zx::PerfConfig { profile: true, ..PerfTracker::new().config() }));
        }
        let mut audio = Vec::new();
        while m.rzx_status().is_some_and(|s| s.playing) {
            while m.run_frame().breakpoint {}
            audio.clear();
            m.take_audio(&mut audio);
            let _ = m.take_perf_frames();
        }
        assert_eq!(m.rzx_status().map_or(0, |s| s.desyncs), 0);
        (m.frame_count(), m.save_state())
    };
    assert!(end_state(false) == end_state(true), "the same state with recording on");
    let syms = symbols_of(&b);
    let o = RunOpts { label: "rzx".into(), tel: Some(tel_of(&b)), ..Default::default() };
    let one = profile_recording("t.rzx", &rzx, &o, &syms).unwrap();
    let two = profile_recording("t.rzx", &rzx, &o, &syms).unwrap();
    assert_eq!(one.diverged, None, "no desyncs");
    assert_eq!(one.frames, 400);
    assert_eq!(one.numbers(), two.numbers());
    let c = one.status.cadence.clone().unwrap();
    assert_eq!(c.kind, CycleKind::Updates);
    assert!(c.hist[0] > 0 && c.hist[1] > 0, "{:?}", c.hist);
    assert!(one.routines.iter().any(|x| x.name == "heavy" && x.calls > 0), "{:?}", one.routines);
    // The loop is found halfway through it, as `--perf-replay` does.
    let mut at = machine_at("t.rzx", &rzx, 200).unwrap();
    let g = crate::perf_loop::find_loop(&mut at, 150).unwrap();
    assert_eq!(Some(g.wait_at), b.symbol("wait"), "{g:?}");
    // `ferrite --perf-replay t.rzx --perf-report DIR`.
    let dir = std::env::temp_dir().join(format!("ferrite-perf-cli-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("t.rzx"), &rzx).unwrap();
    assert_eq!(run_cli(&dir.join("t.rzx"), Some(&dir.join("report"))), std::process::ExitCode::SUCCESS);
    let md = std::fs::read_to_string(dir.join("report/report.md")).unwrap();
    assert!(md.contains("## Cadence") && md.contains("updates") && dir.join("report/cadence.png").exists(), "{md}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Contended memory named by the `.fdbg`'s variables (a C build): the
/// variable at a block, with the offset into it; none where there is none.
#[test]
fn data_named_by_the_debug_info() {
    let c = "unsigned char score;\nint table[4];\nvoid main(void) { score = 1; table[2] = 5; for (;;) {} }\n";
    let b = zxc::build_c(&[zxc::SourceFile::new("main.c", c)], &[], &|_, _| None, &zxc::Options::default()).unwrap();
    let at = |name: &str| {
        let v = b.debug.variables.iter().find(|v| v.name == name).unwrap();
        v.locs
            .iter()
            .find_map(|l| match l.loc {
                zxc_debug::Location::Static(a) => Some(a.addr),
                _ => None,
            })
            .unwrap()
    };
    let (score, table) = (at("score"), at("table"));
    assert_eq!(data_name(&b.debug, score, 1).as_deref(), Some("score"));
    assert_eq!(data_name(&b.debug, table + 4, 2).as_deref(), Some("table+4"));
    assert_eq!(data_name(&b.debug, table, 8).as_deref(), Some("table"));
    assert_eq!(data_name(&b.debug, 0x4000, 8), None);
}
