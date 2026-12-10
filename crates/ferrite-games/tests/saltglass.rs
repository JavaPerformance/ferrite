//! Saltglass (games/saltglass): a first-person vector tank game in C on
//! the Kit's wireframe module, 48K. Its generated sources are current in
//! games/saltglass/gen (the studio builds from them); it builds; the
//! autopilot's game runs at its rate (an update every 6 frames: 8.3
//! fps) with no overruns; machines are shot and the tank is hit; a
//! staged close encounter; the three kinds of machine; Kit's whole
//! front-end loop; the robot playtester (zx-playtest) finds no
//! crash, hang, stack leak or write into code; golden screenshots of
//! play (`FERRITE_UPDATE_SNAPSHOTS=1` rewrites them); the screenshots
//! (`harness::shots_dir()`, and `SALTGLASS_SHOTS` if set).

use ferrite_games::harness::{loop_costs, png, shots_dir, Game};
use ferrite_games::front_end::{row_text, until_scene, until_update, FE_ATTRACT, FE_NAME, FE_PLAY, FE_SCORES, FE_TITLE};
use zx::Key;
use ferrite_games::saltglass;
use zx::{Machine, Model, Options};

/// The project: games/saltglass with its generated sources (or, while
/// developing, a copy of the folder named by SALTGLASS_DIR, from disk).
fn project() -> ferrite_games::Project {
    match std::env::var_os("SALTGLASS_DIR") {
        Some(d) => ferrite_games::Project::new(std::path::PathBuf::from(d)),
        None => saltglass::project(),
    }
}

fn build_full() -> zxc::project::ProjectBuild {
    let p = project();
    let m = p.manifest().unwrap();
    let b = p.build(&m).unwrap_or_else(|e| panic!("{e}"));
    eprintln!("{}\n{}", b.output.report, b.kit.as_ref().unwrap().report());
    b
}

fn build() -> zx_pack::BuildOutput {
    build_full().output
}

/// T-states a frame by main.c line (the C code's own time, inlined
/// functions included), the most first.
fn line_profile(g: &mut Game, b: &zxc::project::ProjectBuild, frames: usize) -> Vec<(String, f64)> {
    g.m.set_profiling(true);
    g.m.reset_profile();
    g.run(frames);
    let prof = g.m.profile().unwrap().to_vec();
    g.m.set_profiling(false);
    let mut acc: std::collections::HashMap<String, u64> = Default::default();
    for (pc, &t) in prof.iter().enumerate() {
        if t > 0 && pc >= 0x4000 {
            if let Some(d) = b.build.debug.describe(zxc_debug::Addr::flat(pc as u16)) {
                *acc.entry(d).or_default() += t as u64;
            }
        }
    }
    let mut v: Vec<(String, f64)> = acc.into_iter().map(|(n, t)| (n, t as f64 / frames as f64)).collect();
    v.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap());
    v
}

fn boot(out: &zx_pack::BuildOutput) -> Game {
    let model = Model::Spectrum48k;
    let mut m = Machine::new(model);
    m.set_options(Options { tape_sound: false, tape_fast_load: true, ..Default::default() });
    m.load_file("saltglass.tap", out.file("saltglass.tap").unwrap()).unwrap();
    let mut g = Game { m, symbols: out.symbols.clone(), model };
    let main = g.sym("_main");
    g.m.set_breakpoints(&[main]);
    for _ in 0..4000 {
        if g.m.run_frame().breakpoint {
            break;
        }
    }
    g.m.set_breakpoints(&[]);
    assert_eq!(g.m.cpu().pc, main, "Saltglass did not start");
    g
}

/// T-states a frame in each routine (asm labels and C functions `_name`)
/// over `frames` frames, the most first.
fn profile(g: &mut Game, frames: usize) -> Vec<(String, f64)> {
    g.m.set_profiling(true);
    g.m.reset_profile();
    g.run(frames);
    let prof = g.m.profile().unwrap().to_vec();
    g.m.set_profiling(false);
    let mut globals: Vec<(u16, &str)> = g
        .symbols
        .iter()
        .filter(|(n, a)| !n.contains('.') && *a >= 0x4000 && n.chars().next().is_some_and(|c| c.is_ascii_lowercase() || c == '_'))
        .map(|(n, a)| (*a, n.as_str()))
        .collect();
    globals.sort();
    let mut acc: std::collections::HashMap<String, u64> = Default::default();
    for (pc, &t) in prof.iter().enumerate() {
        if t > 0 {
            let name = match globals.partition_point(|(a, _)| *a as usize <= pc) {
                _ if pc < 0x4000 => "ROM".to_string(),
                0 => "?".to_string(),
                i => globals[i - 1].1.to_string(),
            };
            *acc.entry(name).or_default() += t as u64;
        }
    }
    let mut v: Vec<(String, f64)> = acc.into_iter().map(|(n, t)| (n, t as f64 / frames as f64)).collect();
    v.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap());
    v
}

/// Like harness::loop_costs, with the game's state at each update: the
/// costliest updates and what was going on (dead, game over, flash,
/// objects drawn).
fn worst_updates(g: &mut Game, frames: usize) -> Vec<(u32, String)> {
    let (top, after) = (g.sym("fr_update"), g.sym("fr_update.go"));
    let frame_len = g.model.frame_tstates() as u64;
    g.m.set_breakpoints(&[top, after]);
    let mut costs = Vec::new();
    let mut start: Option<u64> = None;
    let mut n = 0;
    while n < frames {
        let st = g.m.run_frame();
        if !st.breakpoint {
            n += 1;
            continue;
        }
        let now = g.m.frame_count() * frame_len + g.m.frame_tstate() as u64;
        let pc = g.m.cpu().pc;
        if pc == after {
            start = Some(now);
        } else if pc == top
            && let Some(s) = start.take()
        {
            let what = format!(
                "tick {} dead {} over {} drawn {} chips {}",
                g.word("_ticks"),
                g.peek("_saltglass_dead"),
                g.peek("_game_over"),
                g.peek("_drawn"),
                g.peek("_saltglass_chips")
            );
            if now - s > 419_328 && g.word("_ticks") > 1 {
                g.shot(&format!("saltglass-slow-{}", g.word("_ticks")));
            }
            costs.push(((now - s) as u32, what));
        }
    }
    g.m.set_breakpoints(&[]);
    costs.sort_by(|a, b| b.0.cmp(&a.0));
    costs.truncate(8);
    costs
}

fn save_shot(g: &Game, name: &str) {
    g.shot(name);
    if let Some(d) = std::env::var_os("SALTGLASS_SHOTS") {
        let d = std::path::PathBuf::from(d);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join(format!("{name}.png")), png(&g.m, 2)).unwrap();
    }
}

#[test]
fn generated_sources_are_current() {
    let changed = saltglass::write_gen();
    assert!(changed.is_empty(), "games/saltglass/gen was out of date (now rewritten): {changed:?}");
}

/// The studio's Build & Run builds the folder as it is on the disk (its
/// gen/ copies, no generated files from here): that builds too, to the
/// same tape.
#[test]
fn builds_from_its_files_on_disk() {
    let disk = ferrite_games::Project::new(ferrite_games::games_dir().join("saltglass"));
    let m = disk.manifest().unwrap();
    let b = disk.build(&m).unwrap_or_else(|e| panic!("{e}"));
    assert!(format!("{:?}", m.model).contains("48"), "model {:?}", m.model);
    let tap = b.output.file("saltglass.tap").unwrap().to_vec();
    assert_eq!(Some(&tap[..]), build().file("saltglass.tap"), "the disk's gen/ differs from the models");
}

#[test]
fn saltglass_plays_at_its_rate_with_no_overruns() {
    let full = build_full();
    let out = full.output.clone();
    let mut g = boot(&out);
    play_start(&mut g, true);
    g.run(50);
    let mut report = String::new();
    // Where the time goes in play (the autopilot's first minute).
    g.run(800);
    let prof = profile(&mut g, 300);
    let top: Vec<String> = prof.iter().take(30).map(|(n, t)| format!("{n} {t:.0}")).collect();
    let line = format!("  T a frame by routine (300 frames of play): {}\n", top.join(", "));
    eprint!("{line}");
    report += &line;
    let lines = line_profile(&mut g, &full, 300);
    let top: Vec<String> = lines.iter().take(40).map(|(n, t)| format!("{n} {t:.0}")).collect();
    let mut files: std::collections::BTreeMap<String, f64> = Default::default();
    for (n, t) in &lines {
        *files.entry(n.split(':').next().unwrap_or("").to_string()).or_default() += t;
    }
    let files: Vec<String> = files.iter().map(|(n, t)| format!("{n} {t:.0}")).collect();
    let line = format!("  T a frame by file: {}\n  T a frame by line (300 frames of play): {}\n", files.join(", "), top.join(", "));
    eprint!("{line}");
    report += &line;
    let (u0, f0, o0) = (g.word("fr_updates"), g.word("frames"), g.word("overruns"));
    let rate = g.peek("fr_rate").max(1) as u16;
    let frames = 6000;
    let mut worst = Vec::new();
    for n in 0..frames / 500 {
        worst.extend(worst_updates(&mut g, 500));
        save_shot(&g, &format!("saltglass-play-{:05}", n * 500));
    }
    worst.sort_by(|a, b| b.0.cmp(&a.0));
    worst.truncate(8);
    let line = format!("  the costliest updates: {worst:?}\n");
    eprint!("{line}");
    report += &line;
    let (u1, f1, o1) = (g.word("fr_updates"), g.word("frames"), g.word("overruns"));
    let (updates, ticks, overruns) = (u1.wrapping_sub(u0), f1.wrapping_sub(f0), o1.wrapping_sub(o0));
    let mut work = loop_costs(&mut g, "fr_update", "fr_update.go", 3000);
    work.sort();
    let pct = |q: usize| work[(work.len() - 1) * q / 100];
    let line = format!(
        "48K: {:.1} fps (rate {rate}): {updates} updates in {ticks} frames, {overruns} overruns; update work median {} T, 90% {} T, most {} T \
         (budget {} T); {} games, {} kills, {} hits taken, most objects drawn at once {}; score {:02X}{:02X}{:02X}\n",
        50.0 / rate as f64,
        pct(50),
        pct(90),
        work[work.len() - 1],
        rate as u32 * Model::Spectrum48k.frame_tstates() as u32,
        g.word("_games"),
        g.word("_total_kills"),
        g.word("_total_hits"),
        g.peek("_most_drawn"),
        g.m.peek(g.sym("_score")),
        g.m.peek(g.sym("_score") + 1),
        g.m.peek(g.sym("_score") + 2),
    );
    eprint!("{line}");
    report += &line;
    std::fs::create_dir_all(shots_dir()).unwrap();
    std::fs::write(shots_dir().join("saltglass-report.txt"), &report).unwrap();
    assert_eq!(overruns, 0, "overruns");
    // (a new game's first update draws the panel and restarts the frame
    // clock, as a scene's start does: a few frames without an update)
    assert!(updates as u32 * rate as u32 * 100 >= ticks as u32 * 97, "{updates} updates in {ticks} frames");
    assert!(g.word("_total_kills") > 0, "no machine shot");
    assert!(g.word("_total_hits") > 0, "the tank was never hit");
}

/// The 1983 game this one's genre comes from, measured the same way
/// (`cargo test --test saltglass -- --ignored --nocapture
/// measure_the_1983_game`; the user's own copy, read only, if present):
/// how often its screen changes while it plays, turning. Not part of the
/// suite (the file is not in the repository).
#[test]
#[ignore]
fn measure_the_1983_game() {
    let path = std::path::Path::new("/root/Downloads/Games/Games/3D Combat Zone/3D Combat Zone (1983)(Artic Computing).z80");
    let Ok(data) = std::fs::read(path) else {
        eprintln!("not here: {}", path.display());
        return;
    };
    let mut m = Machine::new(Model::Spectrum48k);
    m.set_options(Options { tape_sound: false, ..Default::default() });
    m.load_file("cz.z80", &data).unwrap();
    for _ in 0..200 {
        m.run_frame();
    }
    // Any key but 1 and 2 starts a game (its menu says so).
    for (k, n) in [(zx::Key::N3, 4), (zx::Key::N3, 0)] {
        m.key(k, true);
        for _ in 0..n.max(1) {
            m.run_frame();
        }
        m.key(k, false);
        for _ in 0..100 {
            m.run_frame();
        }
    }
    for keys in [vec![], vec![zx::Key::N5], vec![zx::Key::Z], vec![zx::Key::O], vec![zx::Key::N8], vec![zx::Key::X]] {
        for &k in &keys {
            m.key(k, true);
        }
        let mut last = m.save_screen()[..6144].to_vec();
        let (mut changed, mut bursts, mut in_burst) = (0, 0, false);
        let frames = 1500;
        for _ in 0..frames {
            m.run_frame();
            let s = m.save_screen()[..6144].to_vec();
            if s != last {
                changed += 1;
                if !in_burst {
                    bursts += 1;
                }
                in_burst = true;
            } else {
                in_burst = false;
            }
            last = s;
        }
        for &k in &keys {
            m.key(k, false);
        }
        eprintln!(
            "keys {keys:?}: the screen changed in {changed} of {frames} frames ({:.1} a second), {bursts} bursts of change ({:.1} a second)",
            changed as f64 * 50.0 / frames as f64,
            bursts as f64 * 50.0 / frames as f64
        );
        std::fs::write(shots_dir().join(format!("cz-{:?}.png", keys.first())), png(&m, 2)).unwrap();
    }
}

/// A close encounter, staged in a player's game: the tank (its last)
/// put 520 units in front of the first machine (facing it, no
/// controls), which comes on to its range and fires. The close-up, the
/// hit and GAME OVER go to the screenshots; the machine fills a good
/// part of the view.
#[test]
fn saltglass_close_encounter() {
    let out = build();
    let mut g = boot(&out);
    play_start(&mut g, false);
    let en = g.sym("_en");
    let mut i = None;
    for _ in 0..600 {
        g.run(1);
        if let Some(k) = (0..3u16).find(|k| g.m.peek(en + 11 * k + 5) == 1) {
            i = Some(k);
            break;
        }
    }
    let i = i.expect("no machine came");
    let (ex, ez) = (g.m.peek(en + 11 * i) as u16 | (g.m.peek(en + 11 * i + 1) as u16) << 8, g.m.peek(en + 11 * i + 2) as u16 | (g.m.peek(en + 11 * i + 3) as u16) << 8);
    let pz = ez.wrapping_sub(520) & 8191;
    for (n, v) in [("sg_px", ex), ("sg_pz", pz), ("_yaw16", 0)] {
        let a = g.sym(n);
        g.m.poke(a, v as u8);
        g.m.poke(a + 1, (v >> 8) as u8);
    }
    let h0 = g.word("_hits_taken");
    g.poke("_lives", 1); // (the last tank: the hit ends the game)
    let (mut lit_most, mut close, mut hit) = (0usize, false, false);
    for f in 0..900 {
        g.run(1);
        // the view's lit pixels (rows 8-103)
        let lit: usize = (8..104u16)
            .map(|y| {
                let a = 0x4000 | ((y & 0xC0) << 5) | ((y & 7) << 8) | ((y & 0x38) << 2);
                (0..32).map(|x| g.m.peek(a + x).count_ones() as usize).sum::<usize>()
            })
            .sum();
        if lit > lit_most {
            lit_most = lit;
        }
        if !close && f > 60 && lit > 500 {
            save_shot(&g, "saltglass-close");
            close = true;
        }
        if !hit && g.word("_hits_taken") != h0 {
            g.run(2);
            save_shot(&g, "saltglass-hit");
            hit = true;
        }
        if close && hit {
            break;
        }
    }
    eprintln!("close encounter: machine {i} at ({ex}, {ez}); most lit pixels in the view {lit_most}; close-up {close}, hit {hit}");
    assert!(close, "no close-up: the most lit pixels {lit_most}");
    assert!(hit, "the machine did not hit the tank");
    g.run(40);
    assert_eq!(g.peek("_game_over"), 1, "the last tank lost: the game over");
    assert!(shows(&g, "GAME OVER"), "{:#?}", rows(&g));
    save_shot(&g, "saltglass-gameover");
}

/// The robot playtester (crates/zx-playtest, the studio's Playtest):
/// every policy, two runs of a minute each on the 48K. No error
/// (crash, reset, BASIC, hang, a stop-the-tape prompt, HALT with
/// interrupts off, code in the screen, a write into code, the stack at
/// its floor or growing), no frame overrun.
#[test]
fn saltglass_robot_playtest() {
    use zx_playtest::policy::Policy;
    use zx_playtest::session::{play, Config};
    let b = build_full();
    let tap = b.output.file("saltglass.tap").unwrap().to_vec();
    let t = zx_playtest::target::Target::build("Saltglass", "saltglass.tap", tap, b.output.symbols.clone(), b.build.image());
    let cfg = Config { runs: 2, minutes: 1.0, machines: vec![Model::Spectrum48k], policies: Policy::ALL.to_vec(), seed: 0x5A17, threads: 8, examples: 1 };
    let out = shots_dir().join("saltglass-playtest");
    let s = play(&t, &cfg, &out, &|_| {}, &std::sync::atomic::AtomicBool::new(false)).unwrap();
    let found: Vec<String> = s.groups.iter().map(|g| format!("{} [{}] {} runs {}/{}: {}", g.kind, g.severity, g.key, g.runs, g.of_runs, g.summary)).collect();
    eprintln!("playtest: {} runs; findings: {found:#?}", s.runs.len());
    let bad: Vec<&String> = s
        .groups
        .iter()
        .zip(&found)
        .filter(|(g, _)| !g.deliberate && (g.severity.eq_ignore_ascii_case("error") || g.kind == "overrun"))
        .map(|(_, f)| f)
        .collect();
    assert!(bad.is_empty(), "the playtester found: {bad:#?}");
}

fn golden(name: &str, shot: &[u8]) {
    let update = std::env::var_os("FERRITE_UPDATE_SNAPSHOTS").is_some();
    let golden = ferrite_games::games_dir().join("saltglass/tests").join(name);
    if update || !golden.exists() {
        std::fs::create_dir_all(golden.parent().unwrap()).unwrap();
        std::fs::write(&golden, shot).unwrap();
    }
    assert!(std::fs::read(&golden).unwrap() == shot, "the picture differs from {}", golden.display());
}

/// Golden screenshots on the 48K: the title page, the first view (the
/// panel, the radar, the horizon) and play after 30 seconds of the
/// autopilot.
#[test]
fn saltglass_goldens() {
    let out = build();
    let mut g = boot(&out);
    assert!(until_scene(&mut g, FE_TITLE, 10, 3000), "no title");
    golden("title-48k.png", &png(&g.m, 1));
    save_shot(&g, "saltglass-title");
    play_start(&mut g, true);
    g.run(50);
    golden("start-48k.png", &png(&g.m, 1));
    g.run(1500);
    golden("play-48k.png", &png(&g.m, 1));
}

/// From the front end's title: START GAME (key 1); with `soak` the
/// autopilot drives the player's game, and game after game.
fn play_start(g: &mut Game, soak: bool) {
    assert!(until_scene(g, FE_TITLE, 2, 3000), "no title");
    if soak {
        g.poke("_soak", 1);
    }
    tap(g, Key::N1);
    assert!(until_scene(g, FE_PLAY, 0, 300), "no game");
}

fn rows(g: &Game) -> Vec<String> {
    (0..24).map(|r| row_text(g, r)).collect()
}

fn shows(g: &Game, s: &str) -> bool {
    rows(g).iter().any(|l| l.contains(s))
}

fn status(g: &Game) -> String {
    row_text(g, 22).trim().to_string()
}

fn until_shows(g: &mut Game, text: &str, max: usize) -> bool {
    for _ in 0..max {
        if shows(g, text) {
            return true;
        }
        g.m.run_frame();
    }
    false
}

fn while_status(g: &mut Game, text: &str, max: usize) -> usize {
    for n in 0..max {
        if status(g) != text {
            return n;
        }
        g.m.run_frame();
    }
    max
}

/// The game's own state, for the replay's comparison: the machines,
/// the shells, the tank, the score, lives, wave, the update count. (Not
/// the screen: each update draws to a time budget, so a replay, its
/// timing a little different, may leave a far object out of a
/// different update; what is played is the same.)
fn logic(g: &Game) -> Vec<(String, Vec<u8>)> {
    let mut v = Vec::new();
    for (n, len) in [("_en", 33u16), ("_score", 3), ("sg_px", 2), ("sg_pz", 2), ("_yaw16", 2), ("_lives", 1), ("_wave", 1), ("_ticks", 2), ("_left_in_wave", 1), ("_my_shot", 7), ("_bombs", 21), ("_reload", 1), ("_saltglass_dead", 1), ("rnd_seed", 2)] {
        if let Some(a) = g.symbols.iter().find(|(s, _)| s == n).map(|(_, a)| *a) {
            v.push((n.to_string(), (0..len).map(|i| g.m.peek(a + i)).collect()));
        }
    }
    v
}

/// The script's controls at tick n: in_now's bits (right 1, left 2,
/// down 4, up 8, fire 16).
fn script(n: usize) -> u8 {
    match n {
        0..=19 => 1,
        20..=24 => 16,
        25..=59 => 8 | if n % 10 < 3 { 16 } else { 0 },
        60..=99 => 2 | 8,
        100..=139 => 1 | if n % 8 < 2 { 16 } else { 0 },
        140..=179 => 4,
        _ => 8 | if n % 12 < 3 { 16 } else { 0 },
    }
}

/// The redefined keys: right, left, down, up, fire (ui_redefine's order).
const KEYS: [Key; 5] = [Key::L, Key::K, Key::J, Key::I, Key::M];

fn hold(g: &mut Game, bits: u8, held: &mut u8) {
    for (k, key) in KEYS.iter().enumerate() {
        if (bits ^ *held) & (1 << k) != 0 {
            g.m.key(*key, bits & (1 << k) != 0);
        }
    }
    *held = bits;
}

/// Kit's whole loop in Saltglass on the 48K, as tests/front_end_demos.rs
/// does it for the demos: the title (the game's picture, the menu, the
/// controls, the ticker); REDEFINE KEYS (five new keys, which then
/// drive the tank); CONTROLS round all seven methods; START GAME, a
/// player's game recorded and steered by a script; a score above the
/// table's best, the initials typed, the hi-score page; SAVE SCORES to
/// tape (the Kit's block) and LOAD SCORES back; the attract mode
/// replaying the player's game, its state (logic) the same at each
/// tick compared; no overrun in all of it.
#[test]
fn saltglass_front_end_full_loop() {
    const AT: [u16; 5] = [20, 60, 100, 140, 180];
    let out = build();
    let mut g = boot(&out);
    let mut log = String::new();

    assert!(until_scene(&mut g, FE_TITLE, 40, 3000), "no title");
    let o0 = g.word("overruns");
    assert!(shows(&g, "START GAME") && shows(&g, "REDEFINE KEYS") && shows(&g, "LOAD SCORES"), "the menu: {:#?}", rows(&g));
    assert!(shows(&g, "S A L T G L A S S"), "the name: {:#?}", rows(&g));
    assert_eq!(status(&g), "KEYBOARD", "the controls shown");
    save_shot(&g, "saltglass-k5-title");

    tap(&mut g, Key::N3);
    assert!(until_shows(&mut g, "PRESS A KEY FOR EACH", 100), "the redefine page: {:#?}", rows(&g));
    tap(&mut g, KEYS[0]);
    tap(&mut g, KEYS[1]);
    save_shot(&g, "saltglass-k5-redefine");
    for k in &KEYS[2..] {
        tap(&mut g, *k);
    }
    assert!(until_scene(&mut g, FE_TITLE, 2, 300), "back to the title");

    let mut seen = Vec::new();
    for _ in 0..7 {
        tap(&mut g, Key::N2);
        g.run(8);
        seen.push(status(&g));
    }
    assert_eq!(seen, ["KEMPSTON", "SINCLAIR 1", "SINCLAIR 2", "CURSOR", "FULLER", "MOUSE", "KEYBOARD"], "the methods");
    log += "title, redefine keys, controls round all seven ";

    tap(&mut g, Key::N1);
    assert!(until_scene(&mut g, FE_PLAY, 0, 300), "no game");
    assert_eq!(g.peek("rec_state"), 1, "the game recorded");
    let mut played = Vec::new();
    let mut held = 0u8;
    let mut n = 0usize;
    let (x0, z0) = (g.word("sg_px"), g.word("sg_pz"));
    for &t in &AT {
        loop {
            let tick = g.word("scn_ticks") as usize;
            hold(&mut g, script(tick), &mut held);
            if until_update(&mut g, FE_PLAY, t, 1) {
                break;
            }
            n += 1;
            assert!(n < 4000, "tick {t} not reached");
        }
        played.push(logic(&g));
        if t == 100 {
            save_shot(&g, "saltglass-k5-play");
        }
    }
    hold(&mut g, 0, &mut held);
    assert!((g.word("sg_px"), g.word("sg_pz")) != (x0, z0), "the redefined keys drive the tank");
    let score = g.sym("_score");
    for (i, b) in [0x00u8, 0x60, 0x00].iter().enumerate() {
        g.m.poke(score + i as u16, *b);
    }
    g.poke("_game_over", 1);
    assert!(until_scene(&mut g, FE_NAME, 0, 1000), "no hi-score entry (scene {})", g.peek("scn_now"));
    let high: Vec<u8> = (0..3).map(|i| g.m.peek(score + i)).collect();
    assert!(until_shows(&mut g, "ENTER YOUR INITIALS", 100), "the entry page: {:#?}", rows(&g));
    g.run(10);
    save_shot(&g, "saltglass-k5-name");
    for k in [Key::F, Key::E, Key::R] {
        tap(&mut g, k);
    }
    assert!(until_scene(&mut g, FE_SCORES, 2, 300), "no hi-score page: {:#?}", rows(&g));
    let tab = g.sym("HS_TAB");
    let entry: Vec<u8> = (0..6).map(|i| g.m.peek(tab + i)).collect();
    assert_eq!(&entry[..3], &high[..], "the new best score first");
    assert_eq!(&entry[3..], b"FER", "its initials");
    g.run(20);
    save_shot(&g, "saltglass-k5-hiscores");
    assert!(shows(&g, "FER"), "the page shows FER: {:#?}", rows(&g));
    log += "| played (script to tick 180), hi-score FER ";

    tap(&mut g, Key::Space);
    assert!(until_scene(&mut g, FE_TITLE, 2, 300), "no title");
    let size = g.sym("HS_N") * (g.sym("HS_BYTES") + g.sym("HS_NAME"));
    let table: Vec<u8> = (0..size).map(|i| g.m.peek(tab + i)).collect();
    tap(&mut g, Key::N5);
    assert_eq!(status(&g), "TAPE READY? PRESS A KEY");
    ferrite_games::front_end::tap(&mut g, Key::Space);
    let f = while_status(&mut g, "SAVING...", 1500);
    assert_eq!(status(&g), "SAVED", "saved");
    let tape = g.m.take_saved_tape().expect("a tape saved");
    assert!(tape.windows(8).any(|w| w == b"SALTGLAS"), "the file name");
    for i in 0..size {
        g.m.poke(tab + i, 0);
    }
    // (the tape in first: the prompt waits frame by frame, and may take
    // the menu's key, still down, as its key)
    g.m.load_file("scores.tap", &tape).unwrap();
    tap(&mut g, Key::N6);
    if status(&g) == "TAPE READY? PRESS A KEY" {
        ferrite_games::front_end::tap(&mut g, Key::Space);
    }
    let mut f2 = 0;
    while status(&g) != "LOADED" && f2 < 3000 {
        g.m.run_frame();
        f2 += 1;
    }
    assert_eq!(status(&g), "LOADED", "loaded ({f2} frames): {:#?}", rows(&g));
    g.m.tape_eject();
    let back: Vec<u8> = (0..size).map(|i| g.m.peek(tab + i)).collect();
    assert_eq!(back, table, "the table loaded back");
    log += &format!("| scores saved to tape ({} bytes, {f} frames) and loaded back ({f2} frames) ", tape.len());

    for (k, &t) in AT.iter().enumerate() {
        assert!(until_update(&mut g, FE_ATTRACT, t, 20000), "no replay at tick {t} (scene {})", g.peek("scn_now"));
        if t == AT[0] {
            assert_eq!(g.peek("rec_state"), 2, "a replay");
            assert_eq!(g.peek("fe_mode"), 0, "of the player's game");
        }
        let now = logic(&g);
        let d: Vec<String> = played[k].iter().zip(&now).filter(|(a, b)| a != b).map(|(a, b)| format!("{}: {:02X?} -> {:02X?}", a.0, a.1, b.1)).collect();
        assert!(d.is_empty(), "the replay differs at tick {t}: {d:#?}");
        if t == 100 {
            save_shot(&g, "saltglass-k5-attract");
        }
    }
    let overruns = g.word("overruns").wrapping_sub(o0);
    assert_eq!(overruns, 0, "frames over");
    log += &format!("| attract mode: the replay's game the same at ticks {AT:?}; {overruns} overruns\n");
    eprint!("{log}");
    std::fs::create_dir_all(shots_dir()).unwrap();
    std::fs::write(shots_dir().join("saltglass-k5-report.txt"), log).unwrap();
}

/// Type a key: down 8 frames, up 8 (the front end reads a key once an
/// update, a new press only, and an update here is 6 frames).
fn tap(g: &mut Game, k: Key) {
    g.press(&[k], 8);
    g.run(8);
}

/// The three kinds of machine in wave 3: the crawler, the dart (fast,
/// one hit) and the manta (hovering, three hits), each staged in front
/// of the tank for a screenshot.
#[test]
fn saltglass_machine_kinds() {
    let out = build();
    let mut g = boot(&out);
    play_start(&mut g, false);
    g.run(60);
    let en = g.sym("_en");
    g.poke("_wave", 3);
    g.poke("_left_in_wave", 9);
    for i in 0..3u16 {
        g.m.poke(en + 11 * i + 5, 0); // (waiting)
        g.m.poke(en + 11 * i + 8, 1); // (a frame to go)
    }
    g.run(30);
    let kinds: Vec<(u8, u8, u8)> = (0..3u16).map(|i| (g.m.peek(en + 11 * i + 5), g.m.peek(en + 11 * i + 9), g.m.peek(en + 11 * i + 6))).collect();
    assert_eq!(kinds, [(1, 0, 1), (1, 2, 3), (1, 1, 1)], "(alive, kind, hits) of each machine in wave 3");
    for (i, name, at) in [(2u16, "saltglass-dart", 430u16), (1, "saltglass-manta", 1000)] {
        let (ex, ez) = (g.m.peek(en + 11 * i) as u16 | (g.m.peek(en + 11 * i + 1) as u16) << 8, g.m.peek(en + 11 * i + 2) as u16 | (g.m.peek(en + 11 * i + 3) as u16) << 8);
        for (n, v) in [("sg_px", ex), ("sg_pz", ez.wrapping_sub(at) & 8191), ("_yaw16", 0)] {
            let a = g.sym(n);
            g.m.poke(a, v as u8);
            g.m.poke(a + 1, (v >> 8) as u8);
        }
        g.run(13);
        save_shot(&g, name);
    }
}
