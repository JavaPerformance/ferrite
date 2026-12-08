//! Tideway (games/tideway): Kit 10's demo, a 2.5D road race in C on the
//! Kit's road (road.asm) and scaled sprites (scale.asm), 128K double
//! buffered. Its generated sources are current in games/tideway/gen; it
//! builds; the pilot's games run at the rate with no overruns; the
//! steering's lag by replay; golden screenshots of play
//! (`FERRITE_UPDATE_SNAPSHOTS=1` rewrites them); the robot playtester;
//! the screenshots (`harness::shots_dir()`).
//! While developing: TIDEWAY_DIR names a copy of the folder (beside a
//! kit folder with road.asm and scale.asm).

use ferrite_games::harness::{loop_costs, png, shots_dir, Game};
use ferrite_games::kit5::{until_scene, FE_PLAY, FE_TITLE};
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
    let mut since = 0;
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
            if since > 5 && std::env::var_os("TIDEWAY_FORK_PROFILE").is_some() {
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
/// engine's note (AY channel A) rises with the speed and the effects
/// (skid, bump, chime, swamping: the mixer and the envelope) sound; on
/// the 48K the beeper is silent but for the events' blips (no drone).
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
        r[0] as u16 | (r[1] as u16 & 15) << 8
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
    assert!(p1 + 400 < p0, "the engine's note: period {p0} then {p1}");
    assert!(e128 > 0.01, "the 128K is silent");
    assert!(mixers.contains(&0x3E) && mixers.len() >= 3, "the effects: mixers {mixers:?}");
    assert!(loud > 0 && loud * 20 < frames, "48K beeper: {loud} loud frames of {frames}");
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
