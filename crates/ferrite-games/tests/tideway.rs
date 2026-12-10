//! Tideway (games/tideway): Kit's demo, a 2.5D road race in C on the
//! Kit's road (road.asm) and scaled sprites (scale.asm), 128K double
//! buffered. Its generated sources are current in games/tideway/gen; it
//! builds; the pilot's games run at the rate with no overruns; the
//! steering's lag by replay; golden screenshots of play
//! (`FERRITE_UPDATE_SNAPSHOTS=1` rewrites them); the robot playtester;
//! the screenshots (`harness::shots_dir()`).
//! While developing: TIDEWAY_DIR names a copy of the folder (beside a
//! kit folder with road.asm and scale.asm).

use ferrite_games::harness::{loop_costs, png, shots_dir, Game};
use ferrite_games::front_end::{until_scene, FE_PLAY, FE_TITLE};
use ferrite_games::tideway;
use zx::Key;
use zx::{Machine, Model, Options};

fn dir() -> std::path::PathBuf {
    match std::env::var_os("TIDEWAY_DIR") {
        Some(d) => d.into(),
        None => ferrite_games::games_dir().join("tideway"),
    }
}

fn project() -> ferrite_games::Project {
    tideway::project_in(&dir())
}

fn build_full() -> zxc::project::ProjectBuild {
    let p = project();
    let m = p.manifest().unwrap();
    let b = p.build(&m).unwrap_or_else(|e| panic!("{e}"));
    eprintln!("{}\n{}", b.output.report, b.kit.as_ref().unwrap().report());
    // (TIDEWAY_SYMS: the symbols by address, to a file, for the memory map)
    if let Some(f) = std::env::var_os("TIDEWAY_SYMS") {
        let mut v: Vec<(u16, String)> = b.output.symbols.iter().map(|(n, a)| (*a, n.clone())).collect();
        v.sort();
        std::fs::write(f, v.iter().map(|(a, n)| format!("{a:04X} {n}\n")).collect::<String>()).unwrap();
    }
    b
}

fn boot(out: &zx_pack::BuildOutput, model: Model) -> Game {
    let mut m = Machine::new(model);
    m.set_options(Options { tape_sound: false, tape_fast_load: true, ..Default::default() });
    m.load_file("tideway.tap", out.file("tideway.tap").unwrap()).unwrap();
    let mut g = Game { m, symbols: out.symbols.clone(), model };
    let main = g.sym("_main");
    g.m.set_breakpoints(&[main]);
    for _ in 0..4000 {
        if g.m.run_frame().breakpoint {
            break;
        }
    }
    g.m.set_breakpoints(&[]);
    assert_eq!(g.m.cpu().pc, main, "Tideway did not start");
    g
}

fn tap(g: &mut Game, k: Key) {
    g.press(&[k], 12);
    g.run(12);
}

/// From the front end's title: START GAME (key 1); with `soak` the
/// pilot drives the player's game, and game after game.
fn play_start(g: &mut Game, soak: bool) {
    assert!(until_scene(g, FE_TITLE, 2, 3000), "no title");
    if soak {
        g.poke("_soak", 1);
    }
    tap(g, Key::N1);
    assert!(until_scene(g, FE_PLAY, 0, 300), "no game");
}

fn save_shot(g: &Game, name: &str) {
    let d = shots_dir();
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join(format!("{name}.png")), png(&g.m, 2)).unwrap();
}

/// T-states a frame in each routine over `frames` frames, the most first.
fn profile(g: &mut Game, frames: usize) -> Vec<(String, f64)> {
    ferrite_games::harness::profile(&mut g.m, &g.symbols.clone(), frames)
}

#[test]
fn generated_sources_are_current() {
    if std::env::var_os("TIDEWAY_DIR").is_some() {
        tideway::write_gen_in(&dir());
    }
    for (path, data) in tideway::assets() {
        let on_disk = std::fs::read(dir().join(&path)).unwrap_or_default();
        assert!(on_disk == data, "{path} is stale: run ferrite_games::tideway::write_gen");
    }
}

#[test]
fn tideway_soak_rate_and_late_updates() {
    let full = build_full();
    let out = full.output.clone();
    let mut g = boot(&out, Model::Spectrum128k);
    play_start(&mut g, true);
    g.run(50);
    save_shot(&g, "tideway-start");
    let mut report = String::new();
    g.run(400);
    let prof = profile(&mut g, 300);
    let top: Vec<String> = prof.iter().take(30).map(|(n, t)| format!("{n} {t:.0}")).collect();
    let line = format!("  T a frame by routine (300 frames of play): {}\n", top.join(", "));
    eprint!("{line}");
    report += &line;
    let (u0, f0, o0) = (g.word("fr_updates"), g.word("frames"), g.word("overruns"));
    let rate = g.peek("fr_rate").max(1) as u16;
    for n in 0..8 {
        g.run(375);
        save_shot(&g, &format!("tideway-play-{n}"));
    }
    let (u1, f1, o1) = (g.word("fr_updates"), g.word("frames"), g.word("overruns"));
    let (updates, ticks, overruns) = (u1.wrapping_sub(u0), f1.wrapping_sub(f0), o1.wrapping_sub(o0));
    let mut work = loop_costs(&mut g, "fr_update", "fr_update.go", 2000);
    work.sort();
    let pct = |q: usize| work[(work.len() - 1) * q / 100];
    let line = format!(
        "128K: {:.1} fps (rate {rate}): {updates} updates in {ticks} frames, {overruns} overruns; update work median {} T, 90% {} T, most {} T \
         (budget {} T); {} games, {} post boxes, {} bumps, water {}; score {:02X}{:02X}{:02X}\n",
        50.0 / rate as f64,
        pct(50),
        pct(90),
        work[work.len() - 1],
        rate as u32 * Model::Spectrum128k.frame_tstates() as u32,
        g.word("_games"),
        g.word("_total_boxes"),
        g.word("_total_bumps"),
        g.word("road_water") as i16,
        g.m.peek(g.sym("_score")),
        g.m.peek(g.sym("_score") + 1),
        g.m.peek(g.sym("_score") + 2),
    );
    eprint!("{line}");
    report += &line;
    std::fs::create_dir_all(shots_dir()).unwrap();
    std::fs::write(shots_dir().join("tideway-report.txt"), &report).unwrap();
    // (K10's revised target: rate 5, 10 fps, and no update lost in the
    // soak; the detail ladder sheds the far road after a late one. The
    // ground truth is fr_updates against the frames: the Kit's overruns
    // counter undercounts)
    assert!(
        updates as u32 * rate as u32 + rate as u32 >= ticks as u32,
        "{updates} updates in {ticks} frames: {:.2} a second ({overruns} overruns counted)",
        updates as f64 * 50.0 / ticks as f64
    );
    assert!(g.word("_total_boxes") > 0, "no post box reached");
}

fn hash(m: &Machine) -> u64 {
    m.framebuffer().iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &p| (h ^ p as u64).wrapping_mul(0x100_0000_01b3))
}

/// A player's race (no pilot) at speed: Q held from the start for
/// `frames` frames.
fn race(out: &zx_pack::BuildOutput, frames: usize, model: Model) -> Game {
    let mut g = boot(out, model);
    play_start(&mut g, false);
    g.m.key(Key::Q, true);
    g.run(frames);
    g
}

/// ROAD.md §2.1's meter on Tideway: screen changes (new pictures a
/// second over 500 frames from 100 frames into the race, Q held) and the
/// input lag (§2.4: two runs from one state, one also pressing P at frame
/// P; the first frame whose picture differs, in five phases 13 frames
/// apart). The steering shows in the update after the key is read.
#[test]
fn tideway_meter_rate_and_steering_lag() {
    let out = build_full().output;
    let mut report = String::new();
    for model in [Model::Spectrum128k, Model::Spectrum48k] {
        report += &meter(&out, model);
    }
    std::fs::create_dir_all(shots_dir()).unwrap();
    std::fs::write(shots_dir().join("tideway-meter.txt"), &report).unwrap();
}

fn meter(out: &zx_pack::BuildOutput, model: Model) -> String {
    let on48 = model == Model::Spectrum48k;
    let mut g = race(out, 100, model);
    let mut changes = 0;
    let mut last = hash(&g.m);
    for _ in 0..500 {
        g.m.run_frame();
        let h = hash(&g.m);
        if h != last {
            changes += 1;
        }
        last = h;
    }
    let state = g.m.save_state();
    let mut lags = Vec::new();
    for phase in 0..5 {
        let p = 13 * phase;
        let mut a = race(out, 0, model);
        a.m.load_state(&state).unwrap();
        a.m.key(Key::Q, true);
        let mut b = race(out, 0, model);
        b.m.load_state(&state).unwrap();
        b.m.key(Key::Q, true);
        a.run(p);
        b.run(p);
        b.m.key(Key::P, true);
        let mut lag = None;
        for f in 0..60 {
            a.m.run_frame();
            b.m.run_frame();
            if hash(&a.m) != hash(&b.m) {
                lag = Some(f + 1);
                break;
            }
        }
        lags.push(lag.expect("no response to the steering in 60 frames"));
    }
    let line = format!(
        "Tideway {} (the meter): {:.1} screen changes/s (500 frames, Q held{}); steering shows after {lags:?} frames (5 phases)\n",
        if on48 { "48K" } else { "128K" },
        changes as f64 / 10.0,
        if on48 { "; the copy spans two frames, so an update changes the screen's memory in two" } else { "" }
    );
    eprint!("{line}");
    let rate = g.peek("fr_rate") as usize;
    // (revised: at most two updates and a frame: the key read at the next
    // update, its picture shown when that update ends; on the 48K one
    // update more: the picture is copied at the start of the next)
    let most = if on48 { 3 * rate + 2 } else { 2 * rate + 1 };
    assert!(lags.iter().all(|&l| l <= most), "steering lag {lags:?}");
    assert!(changes * rate * 10 >= 500 * if on48 { 7 } else { 8 }, "{changes} new pictures in 500 frames");
    line
}

fn golden(name: &str, shot: &[u8]) {
    let update = std::env::var_os("FERRITE_UPDATE_SNAPSHOTS").is_some();
    let golden = dir().join("tests").join(name);
    if update || !golden.exists() {
        std::fs::create_dir_all(golden.parent().unwrap()).unwrap();
        std::fs::write(&golden, shot).unwrap();
    }
    assert!(std::fs::read(&golden).unwrap() == shot, "the picture differs from {}", golden.display());
}

/// Golden screenshots on the 128K: the title page, the first view and
/// the pilot's race after 30 seconds.
#[test]
fn tideway_goldens() {
    let out = build_full().output;
    let mut g = boot(&out, Model::Spectrum128k);
    assert!(until_scene(&mut g, FE_TITLE, 10, 3000), "no title");
    golden("title-128k.png", &png(&g.m, 1));
    save_shot(&g, "tideway-title");
    play_start(&mut g, true);
    g.run(50);
    golden("start-128k.png", &png(&g.m, 1));
    g.run(1500);
    golden("play-128k.png", &png(&g.m, 1));
    save_shot(&g, "tideway-play-30s");
}

/// The robot playtester (zx-playtest) on the 128K: no crash, hang, stack
/// leak, write into code or frame overrun reported as an error.
#[test]
fn tideway_robot_playtest() {
    use zx_playtest::policy::Policy;
    use zx_playtest::session::{play, Config};
    let b = build_full();
    let tap = b.output.file("tideway.tap").unwrap().to_vec();
    let t = zx_playtest::target::Target::build("Tideway", "tideway.tap", tap, b.output.symbols.clone(), b.build.image());
    let cfg = Config { runs: 2, minutes: 1.0, machines: vec![Model::Spectrum128k], policies: Policy::ALL.to_vec(), seed: 0x7D3E, threads: 4, examples: 1 };
    let out = shots_dir().join("tideway-playtest");
    let s = play(&t, &cfg, &out, &|_| {}, &std::sync::atomic::AtomicBool::new(false)).unwrap();
    let found: Vec<String> = s.groups.iter().map(|g| format!("{} [{}] {} runs {}/{}: {}", g.kind, g.severity, g.key, g.runs, g.of_runs, g.summary)).collect();
    eprintln!("playtest: {} runs; findings: {found:#?}", s.runs.len());
    let bad: Vec<&String> = s.groups.iter().zip(&found).filter(|(g, _)| !g.deliberate && g.severity.eq_ignore_ascii_case("error")).map(|(_, f)| f).collect();
    assert!(bad.is_empty(), "the playtester found: {bad:#?}");
}

/// The 48K: the same tape draws into the shadow ($C000) and road_copy
/// copies the view to the screen behind the beam. The pilot drives
/// 3,000 frames: the rate (RATE48, 6 frames), the late updates, and
/// every frame showing one picture: the view's bytes changed in a frame
/// were all read by the beam before road_copy wrote them (the old
/// picture) or all after (the new). Also a shot of the 48K's play.
#[test]
fn tideway_48k_shadow_whole_pictures_and_rate() {
    let b = build_full();
    let out = &b.output;
    let mut g = boot(out, Model::Spectrum48k);
    play_start(&mut g, true);
    g.run(450);
    save_shot(&g, "tideway-play-48k");
    golden("play-48k.png", &png(&g.m, 1));
    assert_eq!(g.peek("road_shadow"), 0xC0);
    let (copy0, copy1) = (g.sym("road_copy"), g.sym("road_collect"));
    assert!(copy0 >= 0x8000, "road_copy at {copy0:04X} is in contended RAM");
    // road_copy is called just after an interrupt (ROAD_WAIT, set in
    // ferrite-game.toml, counts from there), also after a late update
    let mut at = Vec::new();
    g.m.set_breakpoints(&[copy0]);
    for _ in 0..1500 {
        if g.m.run_frame().breakpoint {
            at.push(g.m.frame_tstate());
        }
    }
    g.m.set_breakpoints(&[]);
    at.sort();
    eprintln!("48K: road_copy entered {} times, {}-{} T after the interrupt", at.len(), at[0], at[at.len() - 1]);
    assert!(at[at.len() - 1] < 3000, "road_copy entered {} T into a frame", at[at.len() - 1]);
    let b5 = g.m.physical_address(0x4000).unwrap();
    let screen: Vec<u32> = (0..6912).map(|o| b5 + o).collect();
    g.m.set_write_watch(&screen);
    let (u0, f0, o0) = (g.word("fr_updates"), g.word("frames"), g.word("overruns"));
    let (mut mixed, mut copies) = (0, 0);
    let frames = 3000;
    for _ in 0..frames {
        let s0: Vec<u8> = (0..6912u16).map(|o| g.m.peek(0x4000 + o)).collect();
        g.m.take_write_hits();
        g.m.run_frame();
        let hits = g.m.take_write_hits();
        let s1: Vec<u8> = (0..6912u16).map(|o| g.m.peek(0x4000 + o)).collect();
        let mut last: std::collections::HashMap<u32, u32> = Default::default();
        for h in hits.iter().filter(|h| (copy0..copy1).contains(&h.pc)) {
            last.insert(h.phys - b5, h.t);
        }
        if last.is_empty() {
            continue;
        }
        copies += 1;
        let (mut old, mut new) = (0, 0);
        let (mut old_l, mut new_l) = ((999u32, 0u32), (999u32, 0u32));
        let t0 = last.values().min().copied().unwrap_or(0);
        let t1 = last.values().max().copied().unwrap_or(0);
        for (&o, &t) in &last {
            if s0[o as usize] == s1[o as usize] {
                continue;
            }
            let c = o % 32;
            let lines: Vec<u32> =
                if o < 6144 { vec![((o >> 8) & 7) | ((o >> 2) & 0x38) | ((o >> 5) & 0xC0)] } else { ((o - 6144) / 32 * 8..(o - 6144) / 32 * 8 + 8).collect() };
            for line in lines {
                if t <= 14336 + 224 * line + 4 * c {
                    new += 1;
                    new_l = (new_l.0.min(line), new_l.1.max(line));
                } else {
                    old += 1;
                    old_l = (old_l.0.min(line), old_l.1.max(line));
                }
            }
        }
        if old > 0 && new > 0 {
            if mixed < 4 {
                eprintln!("48K mixed frame: {old} bytes old (lines {old_l:?}), {new} new (lines {new_l:?}); the copy's writes {t0}..{t1} T");
            }
            mixed += 1;
        }
    }
    g.m.set_write_watch(&[]);
    let (u1, f1, o1) = (g.word("fr_updates"), g.word("frames"), g.word("overruns"));
    let (updates, ticks, overruns) = (u1.wrapping_sub(u0), f1.wrapping_sub(f0), o1.wrapping_sub(o0));
    let rate = g.peek("fr_rate").max(1) as u16;
    let mut work = loop_costs(&mut g, "fr_update", "fr_update.go", 2000);
    work.sort();
    let pct = |q: usize| work[(work.len() - 1) * q / 100];
    let line = format!(
        "48K: {:.1} updates/s (rate {rate}): {updates} updates in {ticks} frames, {overruns} late; {copies} copies, {mixed} frames showing two pictures; \
         update work (with the copy) median {} T, 90% {} T, most {} T (budget {} T)\n",
        updates as f64 * 50.0 / ticks as f64,
        pct(50),
        pct(90),
        work[work.len() - 1],
        rate as u32 * Model::Spectrum48k.frame_tstates() as u32
    );
    eprint!("{line}");
    std::fs::create_dir_all(shots_dir()).unwrap();
    std::fs::write(shots_dir().join("tideway-48k-report.txt"), &line).unwrap();
    assert_eq!(mixed, 0, "48K frames showing two pictures");
    assert!(copies as u32 * 100 >= updates as u32 * 95, "{copies} copies for {updates} updates");
    // (the ground truth, fr_updates against the frames: 8.3 a second at
    // rate 6, at most 2% lost)
    assert!(updates as u32 * rate as u32 * 100 >= ticks as u32 * 98, "{updates} updates in {ticks} frames: {:.2} a second", updates as f64 * 50.0 / ticks as f64);
}

/// The fork and the tunnel (K10's second pass) on the 128K, by the pilot
/// over two laps: shots of the twins opening, the parted roads, the
/// tunnel's mouth ahead and its ceiling from inside (`harness::shots_dir`);
/// the pilot takes both branches (the low sands while the tide is low).
#[test]
fn tideway_fork_and_tunnel() {
    let out = build_full().output;
    let mut g = boot(&out, Model::Spectrum128k);
    play_start(&mut g, true);
    let ring = g.sym("road_ring");
    let style = g.sym("road_style");
    let cam = g.sym("road_cam");
    let (mut shots, mut alts) = (std::collections::BTreeSet::new(), std::collections::BTreeSet::new());
    // (the updates and frames while a fork or a tunnel is in the near view)
    let (mut fu, mut ff, mut tu, mut tf) = (0u32, 0u32, 0u32, 0u32);
    let mut since = 0u32;
    for _ in 0..9000 {
        let u0 = g.word("fr_updates");
        g.m.run_frame();
        let du = g.word("fr_updates").wrapping_sub(u0) as u32;
        let slot = ferrite_games::harness::word(&g.m, cam + 1);
        let near = |_: &Game, d: u16| ring + ((slot.wrapping_add(d) & 31) * 8);
        let fork = g.m.peek(near(&g, 2) + 7) as i8;
        let tun0 = g.m.peek(near(&g, 2) + 4) & 1 != 0;
        let mouth = (4..10).any(|j| g.m.peek(style + j) & 4 != 0) && g.m.peek(style) & 4 == 0;
        since += 1;
        if du > 0 {
            if since > g.peek("fr_rate") as u32 && std::env::var_os("TIDEWAY_FORK_PROFILE").is_some() {
                eprintln!("late: {since} frames, slot {slot}, fork {fork}, tunnel {tun0}, far {}, objs {}", g.peek("road_far"), g.peek("road_nobj"));
            }
            since = 0;
        }
        if fork != 0 {
            fu += du;
            ff += 1;
            if ff == 1 && std::env::var_os("TIDEWAY_FORK_PROFILE").is_some() {
                let prof = profile(&mut g, 100);
                eprintln!("at the fork: {:?}", prof.iter().take(24).map(|(n, t)| format!("{n} {t:.0}")).collect::<Vec<_>>());
            }
        }
        if tun0 || mouth {
            tu += du;
            tf += 1;
        }
        let name = if (12..=24).contains(&fork.unsigned_abs()) {
            Some("tideway-fork-twins")
        } else if fork.unsigned_abs() > 60 {
            alts.insert(g.peek("road_alt"));
            Some(if g.peek("road_alt") == 0 { "tideway-fork-high" } else { "tideway-fork-sands" })
        } else if tun0 {
            Some("tideway-tunnel-in")
        } else if mouth {
            Some("tideway-tunnel-mouth")
        } else {
            None
        };
        if let Some(n) = name {
            if shots.insert(n) {
                save_shot(&g, n);
            }
        }
    }
    let line = format!(
        "128K at the forks: {fu} updates in {ff} frames ({:.1}/s); at the tunnel: {tu} in {tf} ({:.1}/s); shots {shots:?}; branches taken {alts:?}\n",
        fu as f64 * 50.0 / ff.max(1) as f64,
        tu as f64 * 50.0 / tf.max(1) as f64
    );
    eprint!("{line}");
    std::fs::create_dir_all(shots_dir()).unwrap();
    std::fs::write(shots_dir().join("tideway-fork-report.txt"), &line).unwrap();
    assert!(shots.len() >= 5, "views seen: {shots:?}");
    assert_eq!(alts.len(), 2, "the pilot took only {alts:?}");
}

/// Sound in the emulator's audio capture (never played): on the 128K the
/// engine's note (AY channel A on the envelope: its period, R11-R12)
/// rises with the speed and the effects and the screech sound (the
/// mixers seen); on the 48K the beeper is silent but for the events'
/// blips (no drone). (Before 2026-12-09's sound: channel A's tone period,
/// 2015 at the start, and the mixer $3E among them.)
#[test]
fn tideway_sound_in_the_audio_capture() {
    let out = build_full().output;
    let energy = |buf: &[f32]| -> f32 {
        let m = buf.iter().sum::<f32>() / buf.len().max(1) as f32;
        (buf.iter().map(|s| (s - m) * (s - m)).sum::<f32>() / buf.len().max(1) as f32).sqrt()
    };
    // 128K: a player's race, Q held: the period falls as the van speeds up
    let mut g = race(&out, 30, Model::Spectrum128k);
    let mut buf = Vec::new();
    g.m.take_audio(&mut buf);
    let period = |g: &Game| {
        let r = g.m.ay_registers().unwrap();
        r[11] as u16 | (r[12] as u16) << 8
    };
    let p0 = period(&g);
    g.run(250);
    let p1 = period(&g);
    buf.clear();
    g.m.take_audio(&mut buf);
    let e128 = energy(&buf);
    // the effects, by the pilot over a minute: the mixers seen
    let mut g = boot(&out, Model::Spectrum128k);
    play_start(&mut g, true);
    let mut mixers = std::collections::BTreeSet::new();
    for _ in 0..3000 {
        g.m.run_frame();
        mixers.insert(g.m.ay_registers().unwrap()[7] & 0x3F);
    }
    buf.clear();
    g.m.take_audio(&mut buf);
    // 48K: the pilot; the frames with the beeper sounding
    let mut g = boot(&out, Model::Spectrum48k);
    play_start(&mut g, true);
    g.m.take_audio(&mut Vec::new());
    let (mut loud, mut frames) = (0, 0);
    for _ in 0..3000 {
        g.m.run_frame();
        buf.clear();
        g.m.take_audio(&mut buf);
        frames += 1;
        if energy(&buf) > 0.01 {
            loud += 1;
        }
    }
    let line = format!(
        "sound: 128K engine period {p0} at the start, {p1} at speed; audio rms {e128:.3}; mixers seen {:?}; 48K: the beeper sounds in {loud} of {frames} frames\n",
        mixers.iter().map(|m| format!("{m:02X}")).collect::<Vec<_>>()
    );
    eprint!("{line}");
    std::fs::create_dir_all(shots_dir()).unwrap();
    std::fs::write(shots_dir().join("tideway-sound.txt"), &line).unwrap();
    assert!(p1 * 2 < p0, "the engine's note: period {p0} then {p1}");
    assert!(e128 > 0.01, "the 128K is silent");
    assert!(mixers.contains(&0x3D) && mixers.len() >= 3, "the effects: mixers {mixers:?}");
    assert!(loud > 0 && loud * 20 < frames, "48K beeper: {loud} loud frames of {frames}");
}

/// One scripted run on the 128K for the sound (never played): each
/// frame's AY registers, the van's speed, the nearest other car's place
/// (1/256 slot from the van, by distance along the road) and the audio.
struct SoundLog {
    regs: Vec<[u8; 16]>,
    spd: Vec<u16>,
    near: Vec<i16>,
    /// frames since the update began (0 at the frame fr_updates moved)
    phase: Vec<u8>,
    audio: Vec<f32>,
}

#[derive(Clone, Copy, PartialEq)]
enum Drive {
    /// Q held from the start, steering for the middle of the road: up
    /// through the gears, and into the bends
    Steer,
    /// the same, then A held (no Q, no steering) from frame 420
    Brake,
    /// the pilot (the soak): it swerves round the cars it passes
    Pilot,
}

fn sound_run(out: &zx_pack::BuildOutput, drive: Drive, frames: usize) -> SoundLog {
    sound_run_on(out, drive, frames, Model::Spectrum128k)
}

fn sound_run_on(out: &zx_pack::BuildOutput, drive: Drive, frames: usize, model: Model) -> SoundLog {
    let mut g = boot(out, model);
    play_start(&mut g, drive == Drive::Pilot);
    g.m.take_audio(&mut Vec::new());
    let mut log = SoundLog { regs: Vec::new(), spd: Vec::new(), near: Vec::new(), phase: Vec::new(), audio: Vec::new() };
    let mut ph = 0u8;
    let (rel, px) = (g.sym("_c_rel"), g.sym("_px"));
    let mut keys = (false, false, false, false);
    for f in 0..frames {
        let x = ferrite_games::harness::word(&g.m, px) as i16;
        let want = match drive {
            Drive::Steer => (true, false, x > 2, x < -2),
            Drive::Brake => (f < 420, f >= 420, f < 420 && x > 2, f < 420 && x < -2),
            Drive::Pilot => (false, false, false, false),
        };
        for (k, was, now) in [(Key::Q, keys.0, want.0), (Key::A, keys.1, want.1), (Key::O, keys.2, want.2), (Key::P, keys.3, want.3)] {
            if was != now {
                g.m.key(k, now);
            }
        }
        keys = want;
        let u0 = g.word("fr_updates");
        g.m.run_frame();
        ph = if g.word("fr_updates") != u0 { 0 } else { ph.saturating_add(1) };
        log.phase.push(ph);
        log.regs.push(g.m.ay_registers().unwrap_or([0; 16]));
        log.spd.push(g.word("_spd"));
        let near = (0..5).map(|i| ferrite_games::harness::word(&g.m, rel + 2 * i) as i16 - 410).min_by_key(|d| d.unsigned_abs()).unwrap();
        log.near.push(near);
        g.m.take_audio(&mut log.audio);
    }
    log
}

/// The sound's renders: a WAV (16-bit stereo, 48 kHz) and each frame's
/// registers (CSV) for each run, into TIDEWAY_SOUND_OUT.
fn save_sound(name: &str, log: &SoundLog) {
    let Some(dir) = std::env::var_os("TIDEWAY_SOUND_OUT") else { return };
    let dir = std::path::PathBuf::from(dir);
    std::fs::create_dir_all(&dir).unwrap();
    let pcm: Vec<u8> = log.audio.iter().flat_map(|&s| (((s.clamp(-1.0, 1.0)) * 32767.0) as i16).to_le_bytes()).collect();
    let mut w = Vec::new();
    w.extend(b"RIFF");
    w.extend((36 + pcm.len() as u32).to_le_bytes());
    w.extend(b"WAVEfmt ");
    w.extend(16u32.to_le_bytes());
    w.extend(1u16.to_le_bytes());
    w.extend(2u16.to_le_bytes());
    w.extend(48000u32.to_le_bytes());
    w.extend((48000u32 * 4).to_le_bytes());
    w.extend(4u16.to_le_bytes());
    w.extend(16u16.to_le_bytes());
    w.extend(b"data");
    w.extend((pcm.len() as u32).to_le_bytes());
    w.extend(pcm);
    std::fs::write(dir.join(format!("{name}.wav")), w).unwrap();
    let mut csv = String::from("frame,spd,near");
    for r in 0..14 {
        csv += &format!(",r{r}");
    }
    csv += "\n";
    for (f, r) in log.regs.iter().enumerate() {
        csv += &format!("{f},{},{}", log.spd[f], log.near[f]);
        for v in &r[..14] {
            csv += &format!(",{v}");
        }
        csv += "\n";
    }
    std::fs::write(dir.join(format!("{name}.csv")), csv).unwrap();
}

/// The engine's note (Hz) from the envelope's period: a sawtooth of 16
/// steps of 16 x period clocks (1.7734 MHz).
fn engine_hz(r: &[u8; 16]) -> f64 {
    let p = (r[11] as u32 | (r[12] as u32) << 8).max(1) as f64;
    1_773_400.0 / (256.0 * p)
}

/// RMS of the difference between neighbouring samples on the right (C's
/// side of the ABC stereo): high for noise, low for the engine's low
/// notes (on the left).
fn hiss(buf: &[f32]) -> f64 {
    let r: Vec<f32> = buf.iter().skip(1).step_by(2).copied().collect();
    (r.windows(2).map(|w| ((w[1] - w[0]) as f64).powi(2)).sum::<f64>() / r.len().max(2) as f64).sqrt()
}

/// The 128K's sound (README.md "Sound"), from the AY's registers each
/// frame and the audio (never played): the engine's note glides every
/// frame, climbs through each gear and falls at the changes; the nearest
/// car's note falls as the van passes it (doppler); the tyres screech
/// (C's noise, its volume how hard) while braking hard and in a hard
/// bend, and stop after. TIDEWAY_SOUND_OUT=dir writes the WAVs and the
/// registers.
#[test]
fn tideway_sound_engine_doppler_screech() {
    let out = build_full().output;
    let mut report = String::new();
    // the gears: the note climbs through each gear and falls at least 3
    // times by over 15 % (the changes up); it glides: the register moves
    // in the frames between updates too, not only as one begins
    let gears = sound_run(&out, Drive::Steer, 800);
    save_sound("tideway-gears-and-bends", &gears);
    let hz: Vec<f64> = gears.regs.iter().map(engine_hz).collect();
    let on = gears.regs.iter().position(|r| r[8] == 16).expect("the engine never sounds");
    let mut by_phase = [0usize; 8];
    for f in on + 1..hz.len() {
        if gears.regs[f][11] != gears.regs[f - 1][11] {
            by_phase[gears.phase[f].min(7) as usize] += 1;
        }
    }
    let between: usize = by_phase[1..].iter().sum();
    let mut drops = Vec::new();
    let mut f = on + 5;
    while f + 8 < hz.len() {
        if hz[f + 8] < hz[f] * 0.85 && hz[f] > 150.0 {
            drops.push((f, hz[f].round(), hz[(f + 8..f + 30).min_by(|&a, &b| hz[a].total_cmp(&hz[b])).unwrap()].round()));
            f += 30;
        } else {
            f += 1;
        }
    }
    let line = format!(
        "sound, the gears (Q held {} frames, steering): the engine's note {:.0} Hz at idle, {:.0} Hz at the end ({} km/h); its period changed at \
         these frames of an update (0 = the update's first): {by_phase:?}; the changes up (frame, Hz before, Hz after): {drops:?}\n",
        hz.len(),
        hz[on],
        hz[hz.len() - 1],
        ((gears.spd[gears.spd.len() - 1] >> 8) as u32 * 45) >> 4
    );
    eprint!("{line}");
    report += &line;
    assert!(between > by_phase[0] * 2, "the engine's note moves only as an update begins: {by_phase:?}");
    assert!(drops.len() >= 3, "gear changes: {drops:?}");
    assert!(hz[on] < 60.0 && hz[hz.len() - 1] > 120.0, "the engine: {:.0} Hz then {:.0} Hz", hz[on], hz[hz.len() - 1]);
    // braking hard: C's noise and a volume while the van is fast, and
    // quiet once it has slowed
    let brake = sound_run(&out, Drive::Brake, 600);
    save_sound("tideway-brake", &brake);
    let screech = |r: &[u8; 16]| r[7] & 0x20 == 0 && r[10] & 15 > 0;
    let during = (425..450).filter(|&f| screech(&brake.regs[f])).count();
    let stop = (425..600).find(|&f| brake.spd[f] < 4000).unwrap_or(600);
    let after = (stop + 10..600).filter(|&f| screech(&brake.regs[f])).count();
    let vols: Vec<u8> = (430..stop.min(600)).step_by(10).map(|f| brake.regs[f][10] & 15).collect();
    let fpf = 48000 * 2 / 50;
    let block = |log: &SoundLog, f: usize| hiss(&log.audio[(f * fpf).min(log.audio.len())..((f + 1) * fpf).min(log.audio.len())]);
    let hiss_on = (425..440).map(|f| block(&brake, f)).sum::<f64>() / 15.0;
    let hiss_off = (560..575).map(|f| block(&brake, f)).sum::<f64>() / 15.0;
    let line = format!(
        "sound, braking hard (from frame 420 at {} km/h): screeching in {during} of 25 frames, C's volume {vols:?} as it slows; slow by frame {stop}; \
         screeching after: {after} frames; the hiss (sample-to-sample RMS) {hiss_on:.4} braking, {hiss_off:.4} stopped\n",
        ((brake.spd[419] >> 8) as u32 * 45) >> 4
    );
    eprint!("{line}");
    report += &line;
    assert!(during >= 20 && after == 0, "the braking screech: {during} frames during, {after} after");
    assert!(vols.first() > vols.last(), "the screech's volume does not follow the speed: {vols:?}");
    assert!(hiss_on > hiss_off * 2.0, "no noise in the audio while braking: {hiss_on} against {hiss_off}");
    // the bends at speed (the same run as the gears): the screech in the
    // bends, not on the straights
    let corner = &gears;
    let on: Vec<usize> = (0..corner.regs.len()).filter(|&f| screech(&corner.regs[f])).collect();
    let line = format!(
        "sound, the bends (Q held, steering): screeching in {} of 800 frames, first at {:?}, last at {:?}, the most volume {}\n",
        on.len(),
        on.first(),
        on.last(),
        corner.regs.iter().filter(|r| screech(r)).map(|r| r[10] & 15).max().unwrap_or(0)
    );
    eprint!("{line}");
    report += &line;
    assert!(on.len() >= 20 && on.len() < 700, "the bends' screech: {} frames", on.len());
    // passing cars (the pilot): B's note as a car goes by (the nearest
    // car's place from ahead to behind): lower (a longer period) after
    let pilot = sound_run(&out, Drive::Pilot, 3000);
    save_sound("tideway-pilot", &pilot);
    let tp = |r: &[u8; 16]| (r[2] as u32 | (r[3] as u32 & 15) << 8) as f64;
    let mut passes = Vec::new();
    for f in 20..pilot.regs.len() - 20 {
        if pilot.near[f - 1] > 0 && pilot.near[f] <= 0 && pilot.near[f - 10] > 100 && pilot.near[f + 10] < -100 {
            let (a, b) = (&pilot.regs[f - 10], &pilot.regs[f + 15]);
            if a[9] & 15 > 4 && b[9] & 15 > 4 && a[7] & 2 == 0 && b[7] & 2 == 0 {
                passes.push((f, (1_773_400.0 / 16.0 / tp(a)).round(), (1_773_400.0 / 16.0 / tp(b)).round()));
            }
        }
    }
    let line = format!("sound, passing cars (the pilot, 3000 frames): (frame, the car's note 10 frames before, 15 after, Hz): {passes:?}\n");
    eprint!("{line}");
    report += &line;
    assert!(!passes.is_empty() && passes.iter().all(|p| p.2 < p.1 * 0.97), "the doppler drop: {passes:?}");
    // the effects keep their places: the swamping's record (main.c's
    // sfx + 20) put into the sounding effect's state between frames: B
    // and C take the noise, the volume falls, then the car and the
    // screech come back
    let mut g = race(&out, 300, Model::Spectrum128k);
    let (sfx, rec, t) = (g.sym("_sfx"), g.sym("fx_rec"), g.sym("fx_t"));
    for k in 0..10 {
        let b = g.m.peek(sfx + 20 + k);
        g.m.poke(rec + k, b);
    }
    let frames = g.m.peek(rec + 1);
    g.m.poke(t, frames);
    let mut fx = Vec::new();
    for _ in 0..frames as usize + 10 {
        g.m.run_frame();
        let r = g.m.ay_registers().unwrap();
        fx.push((r[7] & 0x3F, r[9] & 15, r[10] & 15));
    }
    let line = format!("sound, the swamping (mixer, B's volume, C's) at frames 1, 50, 99, 105: {:?} {:?} {:?} {:?}\n", fx[0], fx[49], fx[98], fx[104]);
    eprint!("{line}");
    report += &line;
    assert!(fx[0].0 == 0x0F && fx[0].1 >= 14 && fx[0].2 == fx[0].1, "the swamping: {:?}", fx[0]);
    assert!(fx[98].1 < fx[49].1 && fx[49].1 < fx[0].1 && fx[104].0 & 0x24 != 0x04, "the swamping's fall: {fx:?}");
    // the 48K: no engine, a chirp now and then while braking hard
    let b48 = sound_run_on(&out, Drive::Brake, 520, Model::Spectrum48k);
    save_sound("tideway-brake-48k", &b48);
    let loud = |f: usize| {
        let s = &b48.audio[(f * fpf).min(b48.audio.len())..((f + 1) * fpf).min(b48.audio.len())];
        let m = s.iter().sum::<f32>() / s.len().max(1) as f32;
        s.iter().map(|x| (x - m) * (x - m)).sum::<f32>() / (s.len().max(1) as f32) > 1e-4
    };
    let chirps = (425..470).filter(|&f| loud(f)).count();
    let before = (300..415).filter(|&f| loud(f)).count();
    let line = format!("sound, the 48K braking hard: the beeper sounds in {chirps} of 45 frames braking, {before} of 115 before (no drone)\n");
    eprint!("{line}");
    report += &line;
    assert!(chirps >= 2 && before * 10 < 115, "the 48K's screech: {chirps} braking, {before} before");
    std::fs::create_dir_all(shots_dir()).unwrap();
    std::fs::write(shots_dir().join("tideway-sound-model.txt"), &report).unwrap();
}

/// K10's course editor's records (ferrite_games::course, the studio's
/// `road` items): data.asm's course from its assembled bytes to the
/// editor's model, its lines (through the asset text format) and back,
/// and its asm export, byte for byte; the bytes the built game holds at
/// `course`; the two branches' laps; the preview by the Kit's road_.
#[test]
fn tideway_course_round_trips_byte_exact() {
    use ferrite_games::course::{self, Course, Rec};
    let text = std::fs::read_to_string(ferrite_games::games_dir().join("tideway/data.asm")).unwrap();
    let (bytes, syms) = course::assemble_data(&text).unwrap();
    let at = syms.iter().find(|(n, _)| n == "course").unwrap().1;
    let c = course::tideway().unwrap();
    let mine = c.to_bytes(at).unwrap();
    let off = (at - 0x8000) as usize;
    assert_eq!(mine, bytes[off..off + mine.len()], "the course's bytes");
    let next = syms.iter().find(|(n, _)| n == "isle_names").unwrap().1 as usize - 0x8000;
    assert_eq!(off + mine.len(), next, "the course ends where data.asm's next label starts");
    // the lines, through the asset text format, and back
    let doc = zx_assets::text::parse(&course::tideway_zxa().unwrap()).unwrap();
    let items = course::items(&doc);
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].1.as_ref().unwrap(), &c);
    // the export assembles to the same bytes
    let (eb, esyms) = course::assemble_data(&c.to_asm("course")).unwrap();
    let eat = esyms.iter().find(|(n, _)| n == "course").unwrap().1;
    assert_eq!(c.to_bytes(eat).unwrap(), eb[(eat - 0x8000) as usize..], "the export's bytes");
    // an edit changes the bytes it should
    let mut d = c.clone();
    let k = d.recs.iter().position(|r| matches!(r, Rec::Seg(_))).unwrap();
    if let Rec::Seg(s) = &mut d.recs[k] {
        s.curve = -7;
        s.set_flag(1, true);
    }
    let db = d.to_bytes(at).unwrap();
    let diff: Vec<usize> = (0..db.len()).filter(|&i| db[i] != mine[i]).collect();
    assert_eq!(diff, [1, 4], "a curve and the tunnel flag: bytes 1 and 4 of the first record");
    assert_eq!(Course::from_lines(&d.to_lines()).unwrap(), d);
    // the built game holds the same bytes at its `course`
    let out = build_full().output;
    let g = boot(&out, Model::Spectrum128k);
    let gat = out.symbols.iter().find(|(n, _)| n == "course").unwrap().1;
    let held: Vec<u8> = (0..mine.len() as u16).map(|i| g.m.peek(gat + i)).collect();
    assert_eq!(c.to_bytes(gat).unwrap(), held, "the game's course");
    // the laps: the high road and the low sands
    let (w0, w1) = (c.walk(0), c.walk(1));
    let hi = w0.iter().map(|s| s.slot.h).max().unwrap();
    let lo = w1.iter().map(|s| s.slot.h).min().unwrap();
    let forks = w0.iter().filter(|s| s.slot.fork != 0).count();
    // the preview: the Kit's road_ on a flat Z80, before the fork and on
    // each branch
    let fork_at = w0.iter().position(|s| s.slot.fork != 0).unwrap() as u16;
    let (p0, t0) = course::preview(&c, 0, fork_at + 30, 0, -100, 16).unwrap();
    let (p1, t1) = course::preview(&c, 1, fork_at + 30, 0, -100, 16).unwrap();
    let (pt, _) = course::preview(&c, 0, 60, 0, -100, 16).unwrap();
    assert_ne!(p0, p1, "the two branches' views");
    let line = format!(
        "course: {} records, {} bytes; lap {} slots on the high road (highest {hi}), {} on the low sands (lowest {lo}); {forks} slots with the other road beside; the preview {t0} T / {t1} T (project, draw, sky)\n",
        c.recs.len(),
        mine.len(),
        w0.len(),
        w1.len()
    );
    eprint!("{line}");
    std::fs::create_dir_all(shots_dir()).unwrap();
    std::fs::write(shots_dir().join("tideway-course.txt"), &line).unwrap();
    for (n, scr) in [("tideway-course-preview-high", &p0), ("tideway-course-preview-sands", &p1), ("tideway-course-preview-60", &pt)] {
        let col = |c: u8, br: bool| -> u32 {
            let v = if br { 0xFF } else { 0xCD };
            0xFF00_0000 | if c & 2 != 0 { v << 16 } else { 0 } | if c & 4 != 0 { v << 8 } else { 0 } | if c & 1 != 0 { v } else { 0 }
        };
        let mut px = vec![0u32; 256 * 192];
        for y in 0..192usize {
            for x in 0..256usize {
                let b = scr[(y & 0xC0) << 5 | (y & 7) << 8 | (y & 0x38) << 2 | x >> 3];
                let a = scr[6144 + (y >> 3) * 32 + (x >> 3)];
                let on = b & (0x80 >> (x & 7)) != 0;
                px[y * 256 + x] = col(if on { a & 7 } else { a >> 3 & 7 }, a & 0x40 != 0);
            }
        }
        std::fs::write(shots_dir().join(format!("{n}.png")), zx_gfx::Image::from_argb(256, 192, &px).scaled(2).encode_png()).unwrap();
    }
    assert!(hi > 60 && lo < -60 && w0.len() != w1.len(), "the branches: {line}");
    assert!(c.checks().is_empty(), "{:?}", c.checks());
}

/// games/tideway/gfx/tideway.zxa is made from data.asm (TIDEWAY_GEN=1
/// writes it).
#[test]
fn tideway_course_file_is_current() {
    let path = ferrite_games::games_dir().join("tideway/gfx/tideway.zxa");
    let made = ferrite_games::course::tideway_zxa().unwrap();
    if std::env::var_os("TIDEWAY_GEN").is_some() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, &made).unwrap();
    }
    assert_eq!(std::fs::read_to_string(&path).unwrap_or_default(), made, "games/tideway/gfx/tideway.zxa is stale: run with TIDEWAY_GEN=1");
    let doc = zx_assets::text::parse(&made).unwrap();
    assert_eq!(doc.to_text(), made, "the asset text format keeps it as it is");
}

/// The parts of an update (development aid; `cargo test -- --ignored
/// tideway_update_profile`): the pilot's race on the 128K and the 48K,
/// timed by probes at each part's entry in `frame()` (the moves before
/// fr_begin; road_project, road_draw, road_sky, road_attrs; the objects
/// from road_collect to the van's rsp_draw; the van; the panel to
/// db_end), and the helpers' own times by the perf recorder's routine
/// timing (entry to return). kT an update, median and 90th percentile.
#[test]
#[ignore]
fn tideway_update_profile() {
    let full = build_full();
    let out = full.output.clone();
    let mut report = String::new();
    for model in [Model::Spectrum128k, Model::Spectrum48k] {
        report += &update_profile(&out, model);
    }
    eprint!("{report}");
    std::fs::create_dir_all(shots_dir()).unwrap();
    std::fs::write(shots_dir().join("tideway-profile.txt"), &report).unwrap();
}

fn update_profile(out: &zx_pack::BuildOutput, model: Model) -> String {
    let mut g = boot(out, model);
    play_start(&mut g, true);
    g.run(450);
    let rsp = g.sym("rsp_draw");
    // the van's rsp_draw: the last CALL rsp_draw in frame() (or in
    // draw_objects, when the compiler keeps it a function)
    let (f0, f1) = (g.sym("_frame"), g.sym("_title"));
    let calls: Vec<u16> = (g.sym("__zxc_start")..f1 - 2).filter(|&a| g.m.peek(a) == 0xCD && g.m.peek(a + 1) == rsp as u8 && g.m.peek(a + 2) == (rsp >> 8) as u8).collect();
    // (the van's: LD DE,_me just before it)
    let me = g.sym("_me");
    let van = *calls.iter().find(|&&a| (a - 8..a).any(|b| g.m.peek(b) == 0x11 && g.m.peek(b + 1) == me as u8 && g.m.peek(b + 2) == (me >> 8) as u8)).expect("no call rsp_draw for the van in frame()");
    if std::env::var_os("TIDEWAY_DIS").is_some() {
        let mut a = calls[0] - 0x60;
        while a < van + 0x60 {
            let (t, n) = g.m.disassemble(a);
            eprintln!("{a:04X} {t}");
            a += n.max(1);
        }
    }
    let on48 = model == Model::Spectrum48k;
    // (the probes in the order an update reaches them: each names the
    // time from it to the next; the last, fr_update, ends the work)
    let mut parts: Vec<(&str, u16)> = Vec::new();
    if on48 {
        let rc = g.sym("road_copy");
        let call = (f0..f1 - 2).find(|&a| g.m.peek(a) == 0xCD && g.m.peek(a + 1) == rc as u8 && g.m.peek(a + 2) == (rc >> 8) as u8).expect("no call road_copy");
        parts.push(("frame() to road_copy (the wait for the beam)", f0));
        parts.push(("road_copy", call));
        parts.push(("moves (controls, van, tide, cars, sound)", call + 3));
    } else {
        parts.push(("moves (controls, van, tide, cars, sound)", f0));
    }
    parts.extend([
        ("fr_begin", g.sym("fr_begin")),
        ("road_project", g.sym("road_project")),
        ("road_draw", g.sym("road_draw")),
        ("road_sky", g.sym("road_sky")),
        ("road_attrs", g.sym("road_attrs")),
        ("objects (collect, place, draws)", g.sym("road_collect")),
        ("rsp_draw (the van)", van),
        ("panel", van + 3),
        ("db_end, the loop", g.sym("db_end")),
        ("", g.sym("fr_update")),
    ]);
    let names: Vec<&str> = parts[..parts.len() - 1].iter().map(|p| p.0).collect();
    let helpers = ["road_collect", "road_place", "rsp_draw", "road_move", "road_refork", "tw_fx", "tw_beep", "mx_mul16x8u", "mx_mul8u", "mx_mul16", "print_u8", "print_bcd", "print_str", "print_glyph", "rand", "bcd_add", "rd_slot"];
    let hs: Vec<u16> = helpers.iter().map(|n| g.sym(n)).collect();
    let probes: Vec<u16> = parts.iter().map(|p| p.1).collect();
    let hot = std::env::var_os("TIDEWAY_HOT").is_some();
    g.m.set_perf(Some(zx::PerfConfig { probes: probes.clone(), routines: hs.clone(), profile: hot, ..Default::default() }));
    let mut by_label: std::collections::HashMap<u16, u64> = Default::default();
    let mut execs: std::collections::HashMap<u16, u64> = Default::default();
    let mut labels: Vec<(u16, String)> = g.symbols.iter().filter(|(n, a)| *a >= 0x7600 && n.chars().next().is_some_and(|c| c.is_ascii_lowercase() || c == '_')).map(|(n, a)| (*a, n.clone())).collect();
    labels.sort();
    let flen = model.frame_tstates() as u64;
    let frames = 3000;
    let (u0, fr0) = (g.word("fr_updates"), g.word("frames"));
    let mut ups: Vec<Vec<u64>> = Vec::new();
    let mut cur: Vec<Option<u64>> = vec![None; probes.len()];
    let mut htot = vec![(0u64, 0u32); hs.len()];
    let mut hits = vec![0u32; probes.len()];
    let mut fars = [0u32; 25];
    let mut last_up = g.word("fr_updates");
    for _ in 0..frames {
        g.m.run_frame();
        if g.word("fr_updates") != last_up {
            last_up = g.word("fr_updates");
            fars[(g.peek("road_far") as usize).min(24)] += 1;
        }
        for f in g.m.take_perf_frames() {
            for c in &f.profile {
                let i = labels.partition_point(|(a, _)| *a <= c.pc);
                if i > 0 {
                    *by_label.entry(labels[i - 1].0).or_default() += c.t as u64;
                    if labels[i - 1].0 == c.pc {
                        *execs.entry(c.pc).or_default() += c.count as u64;
                    }
                }
            }
            for r in &f.routines {
                let k = hs.iter().position(|&h| h == r.entry).unwrap();
                htot[k].0 += r.total;
                htot[k].1 += r.calls;
            }
            for e in f.events.iter().filter(|e| e.kind == zx::PerfKind::Probe) {
                let now = f.frame * flen + e.t as u64;
                for (k, &p) in probes.iter().enumerate() {
                    if p != e.a {
                        continue;
                    }
                    if k == 0 {
                        if cur.iter().all(|c| c.is_some()) {
                            ups.push((0..probes.len() - 1).map(|i| cur[i + 1].unwrap() - cur[i].unwrap()).collect());
                        }
                        cur = vec![None; probes.len()];
                    }
                    hits[k] += 1;
                    if cur[k].is_none() {
                        cur[k] = Some(now);
                    }
                }
            }
        }
    }
    g.m.set_perf(None);
    let (updates, ticks) = (g.word("fr_updates").wrapping_sub(u0), g.word("frames").wrapping_sub(fr0));
    let n = ups.len().max(1);
    let col = |i: usize| -> (f64, u64, u64) {
        let mut v: Vec<u64> = ups.iter().map(|s| s[i]).collect();
        v.sort();
        (v.iter().sum::<u64>() as f64 / n as f64, v[(v.len() - 1) / 2], v[(v.len() - 1) * 9 / 10])
    };
    let range = |i: usize| -> (u64, u64) { (ups.iter().map(|s| s[i]).min().unwrap_or(0), ups.iter().map(|s| s[i]).max().unwrap_or(0)) };
    let mut s = format!(
        "Tideway {} update profile: {} updates in {ticks} frames ({:.2}/s, {} timed), the pilot's race; kT an update (mean, median, 90%)\n",
        if on48 { "48K" } else { "128K" },
        updates,
        updates as f64 * 50.0 / ticks as f64,
        ups.len()
    );
    s += &format!("  (probe hits {hits:?})\n  road_far at the updates: {}\n", (0..25).filter(|&i| fars[i] > 0).map(|i| format!("{i}: {}", fars[i])).collect::<Vec<_>>().join(", "));
    let mut sum = (0.0, 0u64, 0u64);
    for (i, name) in names.iter().enumerate() {
        let (m, md, p9) = col(i);
        sum.0 += m;
        let (lo, hi) = range(i);
        s += &format!("  | {name:<42} | {:>6.1} | {:>6.1} | {:>6.1} | {:>6.1}-{:.1} |\n", m / 1000.0, md as f64 / 1000.0, p9 as f64 / 1000.0, lo as f64 / 1000.0, hi as f64 / 1000.0);
    }
    let mut tot: Vec<u64> = ups.iter().map(|u| u.iter().sum::<u64>()).collect();
    tot.sort();
    s += &format!("  | {:<42} | {:>6.1} | {:>6.1} | {:>6.1} |\n", "the whole update (frame() to fr_update)", sum.0 / 1000.0, tot[(tot.len() - 1) / 2] as f64 / 1000.0, tot[(tot.len() - 1) * 9 / 10] as f64 / 1000.0);
    s += "  helpers (entry to return, no interrupts), kT an update and calls an update:\n";
    for (k, h) in helpers.iter().enumerate() {
        if htot[k].1 > 0 {
            s += &format!("    {h} {:.1} kT, {:.1} calls;", htot[k].0 as f64 / updates as f64 / 1000.0, htot[k].1 as f64 / updates as f64);
        }
    }
    s += "\n";
    if hot {
        let mut v: Vec<(u64, u16)> = by_label.iter().map(|(a, t)| (*t, *a)).collect();
        v.sort_by(|a, b| b.cmp(a));
        s += "  the hottest labels (flat), T an update:";
        for (t, a) in v.iter().take(if std::env::var_os("TIDEWAY_HOT_ALL").is_some() { 400 } else { 60 }) {
            let n = &labels[labels.partition_point(|(x, _)| x < a)].1;
            s += &format!(" {n} {:.0};", *t as f64 / updates as f64);
        }
        s += "\n  label entries an update:";
        let mut v: Vec<(u64, u16)> = execs.iter().map(|(a, t)| (*t, *a)).collect();
        v.sort_by(|a, b| b.cmp(a));
        for (t, a) in v.iter().take(70) {
            let n = &labels[labels.partition_point(|(x, _)| x < a)].1;
            s += &format!(" {n} {:.1};", *t as f64 / updates as f64);
        }
        s += "\n";
    }
    s
}

/// The release tape (`zxc build games/tideway` writes build/tideway.tap;
/// ignored: run it after that build): the same bytes as the tests'
/// build, and it starts on the 48K and the 128K (the front end's title,
/// then a game).
#[test]
#[ignore]
fn tideway_release_tape_starts() {
    let out = build_full().output;
    let tape = std::fs::read(dir().join("build/tideway.tap")).expect("no build/tideway.tap: run zxc build games/tideway");
    assert!(tape == out.file("tideway.tap").unwrap(), "build/tideway.tap differs from the tests' build");
    for model in [Model::Spectrum48k, Model::Spectrum128k] {
        let mut g = boot(&out, model);
        play_start(&mut g, false);
        g.run(100);
        save_shot(&g, &format!("tideway-release-{}", if model == Model::Spectrum48k { "48k" } else { "128k" }));
        eprintln!("{model:?}: the release tape ({} bytes) starts: title, then a game", tape.len());
    }
}
