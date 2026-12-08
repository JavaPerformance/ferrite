//! Glimmerwood 2 (games/glimmerwood2, Kit stage K18): the build, play
//! tests, the replay test shared with the asm original (games/showcase),
//! the frame budget, the 48K beam race and screenshots.

use std::sync::OnceLock;

use ferrite_games::glimmerwood2;
use ferrite_games::harness::{png, shots_dir, Game};
use std::collections::HashMap;

use ferrite_games::kit5::{tap, until_scene, until_update, FE_ATTRACT, FE_PLAY, FE_TITLE};
use ferrite_games::showcase;
use zx::{Key, Machine, Model, Options};

fn build() -> &'static zxc::project::ProjectBuild {
    static OUT: OnceLock<zxc::project::ProjectBuild> = OnceLock::new();
    OUT.get_or_init(|| {
        let p = glimmerwood2::project();
        let m = p.manifest().unwrap();
        let b = p.build(&m).unwrap_or_else(|e| panic!("{e}"));
        let dir = ferrite_games::games_dir().join("glimmerwood2/build");
        std::fs::create_dir_all(dir.join("include")).unwrap();
        for (path, text) in &b.generated {
            let to = ferrite_games::games_dir().join("glimmerwood2").join(path);
            std::fs::create_dir_all(to.parent().unwrap()).unwrap();
            std::fs::write(to, text).unwrap();
        }
        for f in &b.output.files {
            std::fs::write(dir.join(&f.name), &f.data).unwrap();
        }
        std::fs::write(dir.join("report.txt"), b.output.report.to_string()).unwrap();
        std::fs::write(dir.join("build.asm"), &b.build.asm).unwrap();
        let mut syms: Vec<(u16, String)> = b.output.symbols.iter().map(|(n, a)| (*a, n.clone())).collect();
        syms.sort();
        let text: String = syms.iter().map(|(a, n)| format!("{a:04X} {n}\n")).collect();
        std::fs::write(dir.join("symbols.txt"), text).unwrap();
        b
    })
}

#[test]
fn builds() {
    let b = build();
    eprintln!("{}", b.output.report);
}

fn out() -> &'static zx_pack::BuildOutput {
    &build().output
}

/// Load the tape (fast) and run to main.
fn boot(model: Model) -> Game {
    boot_from(out(), model, false)
}

fn boot_from(o: &zx_pack::BuildOutput, model: Model, ulaplus: bool) -> Game {
    let mut m = Machine::new(model);
    m.set_options(Options { tape_sound: false, ulaplus, ..Default::default() });
    m.load_file("glimmer2.tap", o.file("glimmer2.tap").unwrap()).unwrap();
    let mut g = Game { m, symbols: o.symbols.clone(), model };
    let main = g.sym("_main");
    g.m.set_breakpoints(&[main]);
    for _ in 0..6000 {
        if g.m.run_frame().breakpoint {
            break;
        }
    }
    g.m.set_breakpoints(&[]);
    assert_eq!(g.m.cpu().pc, main, "{model:?}: Glimmerwood 2 did not start");
    g
}

/// From the title: ENTER, then run until the garden is in play.
fn new_game(g: &mut Game, level: u8, seed: Option<u16>) {
    assert!(until_scene(g, FE_TITLE, 30, 1500), "{:?}: no title ({})", g.model, g.where_());
    g.poke("_g_levsel", level);
    if let Some(seed) = seed {
        let start = g.sym("_start");
        g.m.set_breakpoints(&[start]);
        g.m.key(Key::Enter, true);
        for _ in 0..200 {
            if g.m.run_frame().breakpoint {
                break;
            }
        }
        g.m.key(Key::Enter, false);
        g.m.set_breakpoints(&[]);
        assert_eq!(g.m.cpu().pc, start, "no start()");
        let a = g.sym("rnd_seed");
        g.m.poke(a, seed as u8);
        g.m.poke(a + 1, (seed >> 8) as u8);
    } else {
        tap(g, Key::Enter);
    }
    assert!(until_update(g, FE_PLAY, 1, 400), "{:?}: no game ({})", g.model, g.where_());
    for _ in 0..60 {
        g.m.run_frame();
    }
    shot(g, "intro");
    for _ in 0..400 {
        if g.peek("_g_state") == 0 {
            break;
        }
        g.m.run_frame();
    }
    assert_eq!(g.peek("_g_state"), 0, "{:?}: the garden did not start", g.model);
}

fn shot(g: &Game, name: &str) -> std::path::PathBuf {
    let dir = shots_dir().join("glimmerwood2");
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(format!("{name}-{}.png", g.model.id()));
    std::fs::write(&p, png(&g.m, 2)).unwrap();
    p
}

#[test]
fn plays_on_the_128k() {
    let mut g = boot(Model::Spectrum128k);
    new_game(&mut g, 0, None);
    let x0 = g.m.peek(g.sym("_ent") + 1);
    g.press(&[Key::P], 40);
    g.press(&[Key::Q], 30);
    let x1 = g.m.peek(g.sym("_ent") + 1);
    eprintln!("Pip x {x0} -> {x1}, glow {}, loops {}", g.peek("_g_glow"), g.word("_g_loops"));
    assert!(x1 > x0 + 20, "Pip did not move right: {x0} -> {x1}");
    shot(&g, "play");
    g.press(&[Key::Space], 6);
    g.run(4);
    assert!(g.peek("_g_flare") != 0, "no flare");
    shot(&g, "flare");
}

#[test]
fn title_and_attract_pictures() {
    let mut g = boot(Model::Spectrum128k);
    assert!(until_scene(&mut g, FE_TITLE, 60, 1500));
    shot(&g, "title");
    golden("title-128k.png", &png(&g.m, 1));
    assert!(until_scene(&mut g, FE_ATTRACT, 400, 8000), "no attract mode");
    shot(&g, "attract");
    golden("attract-128k.png", &png(&g.m, 1));
}

/// The ULAplus build (`Variant::Ulaplus`): with ULAplus the night
/// garden's palette shows (golden); without it the picture is the plain
/// build's (the Kit's silent fallback).
#[test]
fn ulaplus_build() {
    let p = glimmerwood2::project_variant(glimmerwood2::Variant::Ulaplus);
    let b = p.build(&glimmerwood2::variant_manifest(glimmerwood2::Variant::Ulaplus)).unwrap_or_else(|e| panic!("{e}"));
    for hw in [true, false] {
        let mut g = boot_from(&b.output, Model::Spectrum128k, hw);
        assert!(until_scene(&mut g, FE_TITLE, 60, 1500));
        assert_eq!(g.peek("up_have"), hw as u8, "ULAplus detected");
        assert!(until_scene(&mut g, FE_ATTRACT, 400, 8000), "no attract mode");
        let shot = png(&g.m, 1);
        if hw {
            golden("attract-ulaplus-128k.png", &shot);
            let dir = shots_dir().join("glimmerwood2");
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("attract-ulaplus-128k.png"), png(&g.m, 2)).unwrap();
        } else {
            let plain = std::fs::read(ferrite_games::games_dir().join("glimmerwood2/tests/attract-128k.png")).unwrap();
            assert!(shot == plain, "without ULAplus the variant should look as the plain build");
        }
    }
}

fn golden(name: &str, shot: &[u8]) {
    let update = std::env::var_os("FERRITE_UPDATE_SNAPSHOTS").is_some();
    let golden = ferrite_games::games_dir().join("glimmerwood2/tests").join(name);
    if update || !golden.exists() {
        std::fs::create_dir_all(golden.parent().unwrap()).unwrap();
        std::fs::write(&golden, shot).unwrap();
    }
    assert!(std::fs::read(&golden).unwrap() == shot, "the picture differs from {}", golden.display());
}

/// The robot playtester (crates/zx-playtest) on the 128K: no errors;
/// overruns are reported (the known frame-budget gap), not failed on.
#[test]
fn glimmerwood2_robot_playtest() {
    use zx_playtest::policy::Policy;
    use zx_playtest::session::{play, Config};
    let b = build();
    let tap = b.output.file("glimmer2.tap").unwrap().to_vec();
    let t = zx_playtest::target::Target::build("Glimmerwood 2", "glimmer2.tap", tap, b.output.symbols.clone(), b.build.image());
    let cfg = Config { runs: 2, minutes: 1.0, machines: vec![Model::Spectrum128k], policies: Policy::ALL.to_vec(), seed: 0x6172, threads: 8, examples: 1 };
    let out = shots_dir().join("glimmerwood2-playtest");
    let s = play(&t, &cfg, &out, &|_| {}, &std::sync::atomic::AtomicBool::new(false)).unwrap();
    let found: Vec<String> = s.groups.iter().map(|g| format!("{} [{}] {} runs {}/{}: {}", g.kind, g.severity, g.key, g.runs, g.of_runs, g.summary)).collect();
    eprintln!("playtest: {} runs; findings: {found:#?}", s.runs.len());
    let bad: Vec<&String> = s
        .groups
        .iter()
        .zip(&found)
        .filter(|(g, _)| !g.deliberate && g.severity.eq_ignore_ascii_case("error") && g.kind != "overrun")
        .map(|(_, f)| f)
        .collect();
    assert!(bad.is_empty(), "the playtester found: {bad:#?}");
}

/// What the beam showed in a run of frames (beam48.rs's `Torn`).
#[derive(Default, Debug)]
pub struct Torn {
    pub frames: usize,
    pub torn_frames: usize,
    pub torn_bytes: u64,
    pub changed: u64,
    pub rows: [u64; 24],
    pub writers: HashMap<u16, u64>,
    /// Frames played (g_state = play) and their overruns.
    pub play_frames: usize,
    /// The latest T-state at which an update ended (scn_run's loop).
    pub latest: u32,
    /// Frames that showed the other screen than the frame before (the
    /// double buffer's flips) and the bank shown last.
    pub flips: usize,
    pub last_shown: u8,
    /// Updates (fr_updates) in the frames of play.
    pub updates: usize,
}

/// The screen banks' physical bases: bank 5 (and bank 7 on a 128K).
fn screen_bases(g: &Game) -> Vec<(u8, u32)> {
    let b5 = g.m.physical_address(0x4000).unwrap();
    if g.model.is_48k_class() {
        return vec![(5, b5)];
    }
    let b7 = b5 + 2 * 0x4000;
    assert!((0..64u32).all(|o| g.m.ram_byte(b7 + o) == Some(g.m.ram_bank(7)[o as usize])), "bank 7's physical base");
    vec![(5, b5), (7, b7)]
}

/// The bank shown now (5 or 7): the Kit flips in the top border, so this
/// is the one the beam read in the frame just run.
fn shown_bank(g: &Game) -> u8 {
    if g.model.is_48k_class() || !g.m.paging_description().contains("screen 7") { 5 } else { 7 }
}

/// beam48.rs's `tear_scan` (one frame), for the 48K and the 128K: the
/// beam reads line L at 14,336 + 224 L (48K) or 14,362 + 228 L (128K),
/// 4 T a byte, from the bank shown; a byte read as neither the frame's
/// first nor its last value is torn. Also the T-state at which each
/// update ends.
fn tear_frame(g: &mut Game, r: &mut Torn, bases: &[(u8, u32)]) {
    let (first, line_t) = if g.model.is_48k_class() { (14336, 224) } else { (14362, 228) };
    let snap = |g: &Game, base: u32| -> Vec<u8> { (0..6912u32).map(|o| g.m.ram_byte(base + o).unwrap()).collect() };
    let s0: Vec<Vec<u8>> = bases.iter().map(|&(_, b)| snap(g, b)).collect();
    g.m.take_write_hits();
    let top = g.symbols.iter().find(|(n, _)| n == "scn_run.loop").unwrap().1;
    g.m.set_breakpoints(&[top]);
    while g.m.run_frame().breakpoint {
        r.latest = r.latest.max(g.m.frame_tstate());
    }
    let hits = g.m.take_write_hits();
    let shown = shown_bank(g);
    if shown != r.last_shown {
        r.flips += 1;
        r.last_shown = shown;
    }
    let k = bases.iter().position(|&(b, _)| b == shown).unwrap();
    let (s0, b5) = (&s0[k], bases[k].1);
    let s1 = snap(g, b5);
    r.frames += 1;
    r.changed += s0.iter().zip(&s1).filter(|(a, b)| a != b).count() as u64;
    let mut by: HashMap<u32, Vec<(u32, u8, u16)>> = HashMap::new();
    for h in &hits {
        if h.phys >= b5 && h.phys < b5 + 6912 {
            by.entry(h.phys - b5).or_default().push((h.t, h.new, h.pc));
        }
    }
    let mut torn = 0;
    for (&o, ws) in &by {
        let c = o % 32;
        let lines: Vec<u32> = if o < 6144 {
            vec![((o >> 8) & 7) | ((o >> 2) & 0x38) | ((o >> 5) & 0xC0)]
        } else {
            let row = (o - 6144) / 32;
            (row * 8..row * 8 + 8).collect()
        };
        for line in lines {
            let read = first + line_t * line + 4 * c;
            let mut v = s0[o as usize];
            let mut who = None;
            for &(t, new, pc) in ws {
                if t <= read {
                    v = new;
                    who = Some(pc);
                }
            }
            if v != s0[o as usize] && v != s1[o as usize] {
                torn += 1;
                r.rows[(line / 8) as usize] += 1;
                *r.writers.entry(who.unwrap_or(0)).or_default() += 1;
            }
        }
    }
    if torn > 0 {
        r.torn_frames += 1;
        r.torn_bytes += torn;
    }
}

/// The attract mode (the pilot plays) for `frames` frames of play: the
/// beam race on the one screen, the overruns, the latest update.
fn soak(model: Model, frames: usize) -> (Torn, u16) {
    let mut g = boot(model);
    let bases = screen_bases(&g);
    let phys: Vec<u32> = bases.iter().flat_map(|&(_, b)| (0..6912).map(move |o| b + o)).collect();
    let mut r = Torn::default();
    let mut overruns = 0u16;
    while r.play_frames < frames {
        assert!(until_scene(&mut g, FE_ATTRACT, 0, 6000), "{model:?}: no attract mode");
        // (past the intro: the garden in play)
        for _ in 0..400 {
            if g.peek("_g_state") == 0 {
                break;
            }
            g.m.run_frame();
        }
        g.m.set_write_watch(&phys);
        while g.peek("scn_now") == FE_ATTRACT && g.peek("_g_state") == 0 && r.play_frames < frames {
            let (o0, u0) = (g.word("overruns"), g.word("fr_updates"));
            tear_frame(&mut g, &mut r, &bases);
            overruns += g.word("overruns").wrapping_sub(o0);
            r.updates += g.word("fr_updates").wrapping_sub(u0) as usize;
            r.play_frames += 1;
        }
        g.m.set_write_watch(&[]);
        g.m.set_breakpoints(&[]);
    }
    (r, overruns)
}

fn show(g_syms: &[(String, u16)], r: &Torn) -> String {
    let mut w: Vec<_> = r.writers.iter().collect();
    w.sort_by(|a, b| b.1.cmp(a.1));
    let w: Vec<String> = w.iter().take(6).map(|(pc, n)| format!("{} x{n}", ferrite_games::project::symbolize(g_syms, **pc))).collect();
    format!(
        "{} frames, {} flips: {} torn ({:.1} %), {} torn bytes, rows {:?}, writers {:?}; latest update end {} T",
        r.frames,
        r.flips,
        r.torn_frames,
        100.0 * r.torn_frames as f64 / r.frames.max(1) as f64,
        r.torn_bytes,
        r.rows,
        w,
        r.latest
    )
}

/// The attract mode on the 128K, 3,000 frames of play: the double buffer
/// never tears; the rate is measured and held to today's (about 2,260
/// updates, 37.7 a second; the Kit's `overruns` counts only the updates
/// that began two frames after the last). The 50 fps target is
/// `fifty_fps_on_the_128k`, ignored until it holds (docs/kit2/PROGRESS.md
/// K18).
#[test]
fn soak_and_beam_on_the_128k() {
    let (r, overruns) = soak(Model::Spectrum128k, 3000);
    eprintln!("128K: {} updates ({:.1} a second) and {overruns} overruns in {} frames of play; {}", r.updates, 50.0 * r.updates as f64 / r.play_frames as f64, r.play_frames, show(&out().symbols, &r));
    assert_eq!(r.torn_frames, 0, "128K: torn frames");
    assert!(r.flips > 2000, "128K: {} flips: not double buffered", r.flips);
    assert!(overruns <= 760, "128K: {overruns} overruns (more than measured at K18)");
    assert!(r.updates >= 2200, "128K: {} updates in {} frames (fewer than measured at K18)", r.updates, r.play_frames);
}

/// The target: 50 fps in the soak, an update every frame and no overruns
/// (fails today: about 2,260 updates in 3,000 frames of play, 710
/// overruns; docs/kit2/PROGRESS.md K18).
#[test]
#[ignore]
fn fifty_fps_on_the_128k() {
    let (r, overruns) = soak(Model::Spectrum128k, 3000);
    assert_eq!(overruns, 0, "128K: frames over");
    assert!(r.updates + 2 >= r.play_frames, "128K: {} updates in {} frames", r.updates, r.play_frames);
}

/// Where a play frame's T-states go (the attract mode, 128K): per routine
/// (development aid for the frame budget).
#[test]
#[ignore]
fn profile_play() {
    let mut g = boot(Model::Spectrum128k);
    assert!(until_scene(&mut g, FE_ATTRACT, 0, 6000));
    for _ in 0..400 {
        if g.peek("_g_state") == 0 {
            break;
        }
        g.m.run_frame();
    }
    g.run(100);
    let main: Vec<(String, u16)> = g.symbols.iter().filter(|(n, a)| !n.contains('.') && (*a < 0xC000 || n.ends_with("__b"))).cloned().collect();
    let mut sorted: Vec<(u16, String)> = main.iter().map(|(n, a)| (*a, n.clone())).collect();
    sorted.sort();
    let name = |pc: u16| -> String {
        match sorted.binary_search_by(|(a, _)| a.cmp(&pc)) {
            Ok(i) => sorted[i].1.clone(),
            Err(0) => "?".into(),
            Err(i) => sorted[i - 1].1.clone(),
        }
    };
    g.m.set_perf(Some(zx::PerfConfig { profile: true, ..Default::default() }));
    let mut by: HashMap<String, u64> = HashMap::new();
    let mut at: HashMap<u16, u64> = HashMap::new();
    let mut total = 0u64;
    let n = 300;
    let mut busy = Vec::new();
    for _ in 0..n {
        g.m.run_frame();
        for f in g.m.take_perf_frames() {
            busy.push(f.busy);
            for c in &f.profile {
                *by.entry(name(c.pc)).or_default() += c.t as u64;
                if c.pc >= 0xC000 {
                    *at.entry(c.pc).or_default() += c.t as u64;
                }
                total += c.t as u64;
            }
        }
    }
    g.m.set_perf(None);
    let mut v: Vec<_> = by.into_iter().collect();
    v.sort_by(|a, b| b.1.cmp(&a.1));
    busy.sort();
    eprintln!("{n} frames, busy median {} max {}", busy[busy.len() / 2], busy[busy.len() - 1]);
    for (k, t) in v.iter().take(40) {
        eprintln!("{:>8} T/frame {:5.1} %  {k}", t / n as u64, 100.0 * *t as f64 / total as f64);
    }
    // bank 1's hottest stretches of 16 bytes
    let mut runs: HashMap<u16, u64> = HashMap::new();
    for (pc, t) in &at {
        *runs.entry(pc & !15).or_default() += t;
    }
    let mut r: Vec<_> = runs.into_iter().collect();
    r.sort_by(|a, b| b.1.cmp(&a.1));
    for (pc, t) in r.iter().take(25) {
        eprintln!("bank 1 {pc:04X} {:>6} T/frame  {}", t / n as u64, name(*pc));
    }
}

/// The updates' work in the attract mode (128K): from fr_update's
/// return to its next call (rec_step, the draw, the step), from probe
/// events; the distribution and the parts of the worst (development aid
/// for the frame budget).
#[test]
#[ignore]
fn update_costs() {
    let mut g = boot(Model::Spectrum128k);
    let probes: Vec<(&str, u16)> = ["fr_update.go", "fr_update", "_draw", "_step", "_frame", "db_end", "db_begin", "spr_frame"].iter().map(|n| (*n, g.sym(n))).collect();
    let flen = g.model.frame_tstates() as u64;
    let mut ups: Vec<Vec<(usize, u64)>> = Vec::new();
    let mut cur: Vec<(usize, u64)> = Vec::new();
    let mut played = 0;
    let mut descs: Vec<String> = Vec::new();
    while played < 3000 {
        assert!(until_scene(&mut g, FE_ATTRACT, 0, 6000));
        for _ in 0..400 {
            if g.peek("_g_state") == 0 {
                break;
            }
            g.m.run_frame();
        }
        g.m.set_perf(Some(zx::PerfConfig { probes: probes.iter().map(|p| p.1).collect(), ..Default::default() }));
        while g.peek("scn_now") == FE_ATTRACT && g.peek("_g_state") == 0 && played < 3000 {
            let a = g.sym("_ent");
            let live = (1..6u16).filter(|n| g.m.peek(a + n * 16 + 6) != 0 && g.m.peek(a + n * 16 + 7) < 3).count();
            let d = format!("level {} live {live} job {}", g.peek("_g_level"), g.peek("_g_jobl") != 255);
            g.m.run_frame();
            played += 1;
            for f in g.m.take_perf_frames() {
                for e in f.events.iter().filter(|e| e.kind == zx::PerfKind::Probe) {
                    let k = probes.iter().position(|p| p.1 == e.a).unwrap();
                    let now = f.frame * flen + e.t as u64;
                    if k == 0 && !cur.is_empty() {
                        ups.push(std::mem::take(&mut cur));
                        descs.push(d.clone());
                    }
                    cur.push((k, now));
                }
            }
        }
        g.m.set_perf(None);
        cur.clear();
    }
    let mut work: Vec<(u64, usize)> = ups
        .iter()
        .enumerate()
        .filter_map(|(i, u)| {
            let s = u.iter().find(|x| x.0 == 0)?.1;
            let e = u.iter().filter(|x| x.0 == 1).map(|x| x.1).next()?;
            Some((e - s, i))
        })
        .collect();
    let mut w: Vec<u64> = work.iter().map(|x| x.0).collect();
    w.sort();
    let pct = |p: usize| w[(w.len() - 1) * p / 100];
    eprintln!("{} updates: min {} median {} p75 {} p90 {} p99 {} max {}; over 68,000: {}", w.len(), w[0], pct(50), pct(75), pct(90), pct(99), w[w.len() - 1], w.iter().filter(|&&x| x > 68_000).count());
    // the parts: wait for the flip (draw .. db_begin), the render
    // (db_begin .. db_end), the step (db_end .. the next fr_update)
    let part = |a: usize, b: usize| -> Vec<u64> {
        let mut v: Vec<u64> = ups.iter().filter_map(|u| Some(u.iter().find(|x| x.0 == b)?.1 - u.iter().find(|x| x.0 == a)?.1)).collect();
        v.sort();
        v
    };
    for (name, a, b) in [("wait for the flip", 2, 6), ("render", 6, 5), ("step", 5, 1), ("before the draw", 0, 2)] {
        let v = part(a, b);
        eprintln!("{name}: median {} p90 {} max {}", v[v.len() / 2], v[v.len() * 9 / 10], v[v.len() - 1]);
    }
    work.sort_by(|a, b| b.0.cmp(&a.0));
    for (t, i) in work.iter().take(12) {
        let u = &ups[*i];
        let at = |k: usize| u.iter().find(|x| x.0 == k).map(|x| x.1 as i64 - u[0].1 as i64);
        eprintln!("{t:6} {}: draw at {:?}, db_begin {:?}, spr_frame {:?}, db_end {:?}, step {:?}", descs[*i], at(2), at(6), at(7), at(5), at(3));
    }
}

// ---- the replay test shared with the asm original ----------------------

fn original() -> &'static zx_pack::BuildOutput {
    static OUT: OnceLock<zx_pack::BuildOutput> = OnceLock::new();
    OUT.get_or_init(|| {
        let p = showcase::project();
        let m = p.manifest().unwrap();
        p.build(&m).unwrap_or_else(|e| panic!("{e}")).output
    })
}

/// The shared script: the keys held in play step k (bits: 1 right, 2
/// left, 4 down, 8 up, 16 fire), a seeded walk: four steps of nothing,
/// then runs of 6-40 steps in one of the eight directions or still, a
/// flare now and then.
fn script(steps: usize, seed: u32) -> Vec<u8> {
    let mut r = seed;
    let mut next = || {
        r = r.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (r >> 16) & 0x7FFF
    };
    let dirs = [0u8, 1, 2, 4, 8, 5, 9, 6, 10];
    let mut v = vec![0u8; 4];
    while v.len() < steps {
        let d = dirs[(next() % 9) as usize];
        let n = 6 + (next() % 35) as usize;
        let fire = next() % 4 == 0;
        for i in 0..n {
            v.push(d | if fire && i < 2 { 16 } else { 0 });
        }
    }
    v.truncate(steps);
    v
}

fn set_keys(g: &mut Game, bits: u8) {
    for (b, k) in [(1, Key::P), (2, Key::O), (4, Key::A), (8, Key::Q), (16, Key::Space)] {
        g.m.key(k, bits & b != 0);
    }
}

/// What the game's rules decide, after a step: Pip and the creatures
/// (position with fractions, velocity, type, state, timer, animation),
/// the lanterns, glow, score, lives, state, timer, flare.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Snap {
    ents: Vec<[u8; 10]>,
    lants: Vec<[u8; 3]>,
    glob: [u8; 11],
    /// The tile map and the light map (32 x 24 each).
    map: Vec<u8>,
    light: Vec<u8>,
}

/// The asm original: entities in the Kit's slots (32 bytes, S_X 1, S_Y 2,
/// E_TYPE 16 ...), lanterns at LANT (8 bytes).
fn snap_asm(g: &Game) -> Snap {
    let ent = g.sym("SPR_TAB");
    let lant = g.sym("LANT");
    let p = |a: u16| g.m.peek(a);
    let ents = (0..6u16)
        .map(|n| {
            let b = ent + 32 * n;
            [p(b + 18), p(b + 1), p(b + 19), p(b + 2), p(b + 20), p(b + 21), p(b + 16), p(b + 17), p(b + 22), p(b + 23)]
        })
        .collect();
    let n = g.peek("g_nlant") as u16;
    let lants = (0..n).map(|i| [p(lant + 8 * i + 2), p(lant + 8 * i + 3), p(lant + 8 * i + 4)]).collect();
    let sc = g.sym("g_score");
    let glob = [g.peek("g_glow"), p(sc), p(sc + 1), p(sc + 2), g.peek("g_lives"), g.peek("g_state"), g.peek("g_timer"), g.peek("g_flare"), g.peek("g_level"), g.peek("in_now"), g.peek("in_new")];
    let (tm, lm) = (g.sym("TILEMAP"), g.sym("LIGHT"));
    Snap { ents, lants, glob, map: (0..768).map(|i| p(tm + i)).collect(), light: (0..768).map(|i| p(lm + i)).collect() }
}

/// Glimmerwood 2: ent[6] of 16 bytes (xf x yf y vx vy type st t a ...),
/// lant[6] of 8 (col row str tgt snuff ...).
fn snap_c(g: &Game) -> Snap {
    let ent = g.sym("_ent");
    let lant = g.sym("_lant");
    let p = |a: u16| g.m.peek(a);
    let ents = (0..6u16)
        .map(|n| {
            let b = ent + 16 * n;
            [p(b), p(b + 1), p(b + 2), p(b + 3), p(b + 4), p(b + 5), p(b + 6), p(b + 7), p(b + 8), p(b + 9)]
        })
        .collect();
    let n = g.peek("_g_nlant") as u16;
    let lants = (0..n).map(|i| [p(lant + 8 * i + 2), p(lant + 8 * i + 3), p(lant + 8 * i + 4)]).collect();
    let sc = g.sym("_g_score");
    let glob = [g.peek("_g_glow"), p(sc), p(sc + 1), p(sc + 2), g.peek("_g_lives"), g.peek("_g_state"), g.peek("_g_timer"), g.peek("_g_flare"), g.peek("_g_level"), g.peek("in_now"), g.peek("in_new")];
    let (tm, lm) = (g.sym("TILEMAP"), g.sym("light"));
    Snap { ents, lants, glob, map: (0..768).map(|i| p(tm + i)).collect(), light: (0..768).map(|i| p(lm + i)).collect() }
}

/// Run a game to `keys.len()` play steps: at each read of the controls in
/// play, the snapshot (the steps so far) and then the keys of the next.
/// `index` says which step a read in play is for (None: not in play).
fn replay(g: &mut Game, keys: &[u8], index: &dyn Fn(&Game) -> Option<usize>, snap: &dyn Fn(&Game) -> Snap) -> Vec<Snap> {
    let ri = g.sym("read_input");
    g.m.set_breakpoints(&[ri]);
    let mut out: Vec<Snap> = Vec::new();
    let mut frames = 0;
    while out.len() < keys.len() && frames < keys.len() * 3 + 2000 {
        if !g.m.run_frame().breakpoint {
            frames += 1;
            continue;
        }
        match index(g) {
            Some(k) if k == out.len() => {
                out.push(snap(g));
                set_keys(g, keys[k]);
            }
            Some(k) if k < out.len() => {} // (a second read in the same step)
            Some(k) => panic!("{:?}: step {k} read, {} recorded", g.model, out.len()),
            None => {} // (not in play: the keys stay as they were)
        }
        // step over the breakpoint
        g.m.set_breakpoints(&[]);
        g.m.step_instruction();
        g.m.set_breakpoints(&[ri]);
    }
    g.m.set_breakpoints(&[]);
    out
}

fn diff(a: &Snap, b: &Snap) -> String {
    let mut d = Vec::new();
    for (n, (x, y)) in a.ents.iter().zip(&b.ents).enumerate() {
        if x != y {
            d.push(format!("ent {n}: asm {x:?} C {y:?} (xf x yf y vx vy type st t a)"));
        }
    }
    if a.lants != b.lants {
        d.push(format!("lanterns (str tgt snuff): asm {:?} C {:?}", a.lants, b.lants));
    }
    for (what, x, y) in [("tile map", &a.map, &b.map), ("light map", &a.light, &b.light)] {
        let cells: Vec<String> = (0..768).filter(|&i| x[i] != y[i]).take(8).map(|i| format!("col {} row {}: asm {} C {}", i % 32, i / 32, x[i], y[i])).collect();
        if !cells.is_empty() {
            d.push(format!("{what}: {}", cells.join(", ")));
        }
    }
    if a.glob != b.glob {
        d.push(format!("glow score*3 lives state timer flare level in_now in_new: asm {:?} C {:?}", a.glob, b.glob));
    }
    d.join("\n")
}

/// The rules, step for step: the asm original and Glimmerwood 2 play the
/// same script from the same seed on garden `level`; every step's
/// snapshot must be equal.
fn parity(model: Model, level: u8, seed: u16, steps: usize, script_seed: u32) -> usize {
    let keys = script(steps, script_seed);
    // the original
    let mut a = Game::boot(model, original(), "glimmerwood.tap");
    a.poke("g_levsel", level);
    let ls = a.sym("level_start");
    a.m.set_breakpoints(&[ls]);
    a.m.key(Key::Enter, true);
    for i in 0..300 {
        if i == 3 {
            a.m.key(Key::Enter, false);
        }
        if a.m.run_frame().breakpoint {
            break;
        }
    }
    a.m.key(Key::Enter, false);
    a.m.set_breakpoints(&[]);
    assert_eq!(a.m.cpu().pc, ls, "the original did not start");
    let rs = a.sym("rnd_seed");
    a.m.poke(rs, seed as u8);
    a.m.poke(rs + 1, (seed >> 8) as u8);
    let sa = replay(&mut a, &keys, &|g| {
        let l = g.word("g_dbg_loops") as usize;
        (g.peek("g_scene") == 1 && l >= 1).then(|| l - 1)
    }, &snap_asm);
    // Glimmerwood 2
    let mut c = boot(model);
    assert!(until_scene(&mut c, FE_TITLE, 30, 1500));
    c.poke("_g_levsel", level);
    let ls = c.sym("_level_setup");
    c.m.set_breakpoints(&[ls]);
    c.m.key(Key::Enter, true);
    for _ in 0..300 {
        if c.m.run_frame().breakpoint {
            break;
        }
    }
    c.m.key(Key::Enter, false);
    c.m.set_breakpoints(&[]);
    assert_eq!(c.m.cpu().pc, ls, "Glimmerwood 2 did not start");
    let rs = c.sym("rnd_seed");
    c.m.poke(rs, seed as u8);
    c.m.poke(rs + 1, (seed >> 8) as u8);
    let sc = replay(&mut c, &keys, &|g| (g.peek("scn_now") == FE_PLAY && g.peek("_g_state") < 3).then(|| g.word("_g_loops") as usize), &snap_c);
    let n = sa.len().min(sc.len());
    let keys = &keys;
    for k in 0..n {
        if sa[k] != sc[k] {
            for j in k.saturating_sub(3)..k {
                eprintln!("step {j}: keys {:02X} asm {:?} C {:?}", keys[j], sa[j].glob, sc[j].glob);
            }
        }
        assert!(sa[k] == sc[k], "{model:?} garden {level} seed {seed:04X}: step {k} differs:\n{}", diff(&sa[k], &sc[k]));
    }
    assert_eq!(sa.len(), sc.len(), "{model:?}: steps recorded");
    let w = |f: &dyn Fn(&Snap, &Snap) -> bool| sa.windows(2).filter(|p| f(&p[0], &p[1])).count();
    eprintln!(
        "  (flares {}, lives lost {}, gardens lit {}, kills or lanterns scored {}, final score {:02X}{:02X}{:02X})",
        w(&|a, b| a.glob[7] == 0 && b.glob[7] != 0),
        w(&|a, b| b.glob[4] < a.glob[4]),
        w(&|a, b| b.glob[8] != a.glob[8]),
        w(&|a, b| b.glob[1..4] != a.glob[1..4]),
        sa[n - 1].glob[1],
        sa[n - 1].glob[2],
        sa[n - 1].glob[3]
    );
    n
}

#[test]
fn replay_matches_the_original() {
    for (level, seed, sseed) in [(0u8, 0x1234u16, 1u32), (1, 0xBEEF, 2), (2, 0x5A5A, 4), (3, 0x0F0F, 3), (5, 0x2468, 5), (6, 0x7777, 6), (7, 0x1357, 7)] {
        let n = parity(Model::Spectrum128k, level, seed, 1500, sseed);
        eprintln!("garden {level}, seed {seed:04X}: {n} steps equal");
    }
}

/// The 48K fit, measured: the C program unbanked (the `__bank(1)`s taken
/// out) for a 48K, with each of zxc's size levers; prints how far past
/// main memory's end each variant reaches, and the largest functions.
#[test]
#[ignore]
fn fit_48k() {
    let dir = ferrite_games::games_dir().join("glimmerwood2");
    let main_c = std::fs::read_to_string(dir.join("main.c")).unwrap().replace(" __bank(1)", "");
    let toml = std::fs::read_to_string(dir.join("ferrite-game.toml")).unwrap();
    let noinline = {
        let re_fn = |l: &str| l.starts_with("static ") && l.ends_with(')') && l.contains('(') && !l.contains('=') && !l.contains(';');
        main_c.lines().map(|l| if re_fn(l) { format!("__noinline {l}") } else { l.to_string() }).collect::<Vec<_>>().join("\n")
    };
    let variants: [(&str, &str, &str, bool); 6] = [
        ("speed, next off", "opt = \"speed\"", "next = false", false),
        ("speed, next on", "opt = \"speed\"", "next = true", false),
        ("size, next off", "opt = \"size\"", "next = false", false),
        ("size, next on", "opt = \"size\"", "next = true", false),
        ("speed, next on, __noinline statics", "opt = \"speed\"", "next = true", true),
        ("size, next on, __noinline statics", "opt = \"size\"", "next = true", true),
    ];
    for (name, opt, next, ni) in variants {
        let mut p = glimmerwood2::project();
        let levels = String::from_utf8(p.generated["gen/levels.h"].clone()).unwrap().replace(" __bank(1)", "");
        p.generated.insert("gen/levels.h".into(), levels.into_bytes());
        p.generated.insert("main.c".into(), if ni { noinline.clone() } else { main_c.clone() }.into_bytes());
        let text = toml
            .replace("model    = \"128k\"", "model    = \"48k\"")
            .replace("models   = [\"128k\"]", "models   = [\"48k\"]")
            .replace("best     = \"128k\"", "best     = \"48k\"")
            .replace("opt = \"speed\"", opt)
            .replace("next = true", next);
        let m = zx_pack::Manifest::parse(&text).unwrap();
        match p.build(&m) {
            Ok(b) => eprintln!("{name}: fits ({})", b.output.report.blocks.len()),
            Err(e) => {
                let e = e.to_string();
                let line = e.lines().find(|l| l.contains("past")).unwrap_or(&e).to_string();
                eprintln!("{name}: {line}");
            }
        }
    }
    // The largest functions (the 128K build, speed, next on): from the
    // symbols, main memory and bank 1.
    let b = build();
    // (bank 1's symbols apart from bank 0's at the same addresses)
    let mut sizes: Vec<(u16, String)> = Vec::new();
    for bank1 in [false, true] {
        let mut syms: Vec<(u16, String)> = b
            .output
            .symbols
            .iter()
            .filter(|(n, a)| !n.contains('.') && if bank1 { n.ends_with("__b") || n.starts_with("_level") || n == "__zxc_bank1_end" } else { *a < 0xC000 })
            .map(|(n, a)| (*a, n.clone()))
            .collect();
        syms.sort();
        sizes.extend(syms.windows(2).filter(|w| w[0].1.starts_with('_') && !w[0].1.starts_with("__") && w[1].0 > w[0].0).map(|w| (w[1].0 - w[0].0, w[0].1.clone())));
    }
    sizes.retain(|s| s.0 < 4000); // (not the far stubs' run to the next block)
    sizes.sort_by(|a, b| b.0.cmp(&a.0));
    // Against the asm original: its creatures (enemies.asm without the
    // autopilot) and light (light.asm) against the same C functions.
    let o = original();
    let os = |n: &str| o.symbols.iter().find(|(s, _)| s == n).unwrap_or_else(|| panic!("{n}")).1;
    let c = |names: &[&str]| -> u32 { names.iter().map(|n| sizes.iter().find(|s| s.1 == format!("_{n}__b")).map_or(0, |s| s.0 as u32)).sum() };
    eprintln!(
        "creatures: asm {} bytes (enemy_spawn..autopilot), C {} bytes; light: asm {} bytes (light_update..flare_start), C {} bytes",
        os("autopilot") - os("enemy_spawn"),
        c(&["enemy_spawn", "enemies_reset", "enemies_vanish", "enemy_flared", "moth_shoo", "damp", "clamp_e", "steer", "move_ent", "move_ent_bounce", "nearest_lit", "enemies_update"]),
        os("flare_start") - os("light_update"),
        c(&["lamp_glyphs", "stamp_row", "light_update", "cell_relight_e", "cell_relight"])
    );
    let total: u32 = sizes.iter().map(|s| s.0 as u32).sum();
    eprintln!("C symbols {total} bytes; the largest:");
    for (n, s) in sizes.iter().take(24) {
        eprintln!("{n:6} {s}");
    }
}
