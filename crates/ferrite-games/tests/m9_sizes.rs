//! M9 (compiler: C code quality on game code): per-function size tables
//! for Glimmerwood 2 (128K build: main memory and bank 1), its asm
//! original (games/showcase) and Saltglass. Development aid:
//! `cargo test -p ferrite-games --test m9_sizes -- --ignored --nocapture`
//! (M9_OUT=dir also writes the tables there).

use ferrite_games::{glimmerwood2, saltglass, showcase};

/// (bytes, name) of every global symbol up to the next global symbol,
/// for the symbols `keep` selects (bank 1's `__b` names are a range of
/// their own).
fn sizes(symbols: &[(String, u16)], keep: &dyn Fn(&str) -> bool) -> Vec<(u16, String)> {
    let mut out = Vec::new();
    for bank1 in [false, true] {
        let mut syms: Vec<(u16, String)> = symbols
            .iter()
            .filter(|(n, a)| !n.contains('.') && if bank1 { n.ends_with("__b") || n.starts_with("_level") || n == "__zxc_bank1_end" } else { *a < 0xC000 && *a >= 0x4000 })
            .map(|(n, a)| (*a, n.clone()))
            .collect();
        syms.sort();
        syms.dedup_by(|a, b| a.0 == b.0 && { b.1 = if b.1.starts_with('_') { b.1.clone() } else { a.1.clone() }; true });
        out.extend(syms.windows(2).filter(|w| keep(&w[0].1) && w[1].0 > w[0].0).map(|w| (w[1].0 - w[0].0, w[0].1.clone())));
    }
    out.retain(|s| s.0 < 4000);
    out.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    out
}

fn table(title: &str, v: &[(u16, String)]) -> String {
    let total: u32 = v.iter().map(|s| s.0 as u32).sum();
    let mut s = format!("== {title}: {} functions, {total} bytes\n", v.len());
    for (n, name) in v {
        s += &format!("{n:6} {name}\n");
    }
    s
}

fn write(name: &str, text: &str) {
    eprint!("{text}");
    if let Some(d) = std::env::var_os("M9_OUT") {
        let d = std::path::PathBuf::from(d);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join(name), text).unwrap();
    }
}

#[test]
#[ignore]
fn m9_size_tables() {
    // Glimmerwood 2: the compiled C functions (backend symbols)
    let p = glimmerwood2::project();
    let m = p.manifest().unwrap();
    let b = p.build(&m).unwrap_or_else(|e| panic!("{e}"));
    let funcs: std::collections::HashSet<String> = b.build.backend.funcs.iter().map(|f| f.symbol.clone()).collect();
    let all = sizes(&b.output.symbols, &|n| funcs.contains(n) || n.strip_suffix("__b").is_some_and(|f| funcs.contains(f)));
    let banked: std::collections::HashSet<String> = all.iter().filter_map(|s| s.1.strip_suffix("__b").map(String::from)).collect();
    let all: Vec<_> = all.into_iter().filter(|s| !banked.contains(&s.1)).collect();
    let bank1: Vec<_> = all.iter().filter(|s| s.1.ends_with("__b")).cloned().collect();
    let main: Vec<_> = all.iter().filter(|s| !s.1.ends_with("__b")).cloned().collect();
    let mut text = table("Glimmerwood 2 C, bank 1 (play logic)", &bank1);
    text += &table("Glimmerwood 2 C, main memory", &main);
    if let Some(map) = &b.build.bank_map {
        text += &format!("{map}");
    }
    text += &format!("{}\n", b.output.report);
    write("glimmerwood2.txt", &text);
    std::fs::write(std::env::var("M9_OUT").map(|d| format!("{d}/glimmerwood2.asm")).unwrap_or("/dev/null".into()), &b.build.asm).unwrap();

    // The asm original: its routines
    let p = showcase::project();
    let m = p.manifest().unwrap();
    let o = p.build(&m).unwrap_or_else(|e| panic!("{e}")).output;
    let routines = sizes(&o.symbols, &|n| n.chars().next().is_some_and(|c| c.is_ascii_lowercase()));
    write("showcase.txt", &table("Glimmerwood (asm original), routines and data", &routines));

    // Saltglass
    let p = saltglass::project();
    let m = p.manifest().unwrap();
    let b = p.build(&m).unwrap_or_else(|e| panic!("{e}"));
    let funcs: std::collections::HashSet<String> = b.build.backend.funcs.iter().map(|f| f.symbol.clone()).collect();
    let all = sizes(&b.output.symbols, &|n| funcs.contains(n));
    let mut text = table("Saltglass C", &all);
    text += &format!("{}\n", b.output.report);
    write("saltglass.txt", &text);
    std::fs::write(std::env::var("M9_OUT").map(|d| format!("{d}/saltglass.asm")).unwrap_or("/dev/null".into()), &b.build.asm).unwrap();
}

/// The C globals of a build (data and bss, by name: two builds place them
/// differently) with their sizes, from the symbol table.
fn c_vars(b: &zxc::project::ProjectBuild) -> Vec<(String, u16, u16)> {
    let labels: std::collections::HashSet<String> = b
        .build
        .backend
        .bss
        .iter()
        .chain(&b.build.backend.data)
        .filter_map(|l| {
            let t = l.text();
            let n = t.trim().strip_suffix(':')?;
            (n.starts_with('_') && !n.starts_with("__") && !n.contains(' ')).then(|| n.to_string())
        })
        .collect();
    let mut syms: Vec<(u16, String)> = b.output.symbols.iter().filter(|(n, _)| !n.contains('.')).map(|(n, a)| (*a, n.clone())).collect();
    syms.sort();
    syms.windows(2).filter(|w| labels.contains(&w[0].1) && w[1].0 > w[0].0).map(|w| (w[0].1.clone(), w[0].0, (w[1].0 - w[0].0).min(2048))).collect()
}

/// The C globals at each of the next `n` updates (`fr_update`'s entry),
/// and the frame of the first.
fn states(g: &mut ferrite_games::harness::Game, vars: &[(String, u16, u16)], n: usize) -> (u64, Vec<Vec<u8>>) {
    let top = g.sym("fr_update");
    g.m.set_breakpoints(&[top]);
    let mut out = Vec::new();
    let mut first = 0;
    let mut frames = 0;
    while out.len() < n && frames < 20_000 {
        let st = g.m.run_frame();
        if !st.breakpoint {
            frames += 1;
            continue;
        }
        if out.is_empty() {
            first = g.m.frame_count();
        }
        let mut snap: Vec<u8> = vars.iter().flat_map(|(_, a, s)| (0..*s).map(|k| g.m.peek(a + k)).collect::<Vec<u8>>()).collect();
        // (last: the Kit's fr_last, the frame the last update began: the
        // elapsed frames each update was given)
        snap.extend([g.peek("fr_last"), 0]);
        out.push(snap);
    }
    g.m.set_breakpoints(&[]);
    (first, out)
}

fn build_with(p: &ferrite_games::Project, next: &str) -> zxc::project::ProjectBuild {
    // ([compile] next; ZXC_NEXT, if set, would override it)
    assert!(std::env::var_os("ZXC_NEXT").is_none(), "run without ZXC_NEXT");
    let mut m = p.manifest().unwrap();
    m.compile.next = Some(next == "1");
    p.build(&m).unwrap_or_else(|e| panic!("{e}"))
}

/// `--next` on and off: the same game state at every update, only the
/// timing may differ (the check before the goldens that move are
/// re-blessed): Saltglass's autopilot game (48K) and Low Orbit's attract
/// mode (48K and 128K).
#[test]
#[ignore]
fn m9_next_changes_timing_only() {
    use ferrite_games::front_end::{FE_ATTRACT, FE_PLAY, FE_TITLE, until_scene};
    let sg: Start = |g| {
        assert!(until_scene(g, FE_TITLE, 2, 3000), "no title");
        g.poke("_soak", 1);
        g.press(&[zx::Key::N1], 8); // (an update every 6 frames)
        g.run(8);
        assert!(until_scene(g, FE_PLAY, 0, 300), "no game");
    };
    let lo: Start = |g| {
        assert!(until_scene(g, FE_ATTRACT, 0, 3000), "no attract mode");
    };
    let cases: Vec<(&str, ferrite_games::Project, &str, zx::Model, Start, usize)> = vec![
        ("saltglass", saltglass::project(), "saltglass.tap", zx::Model::Spectrum48k, sg, 600),
        ("loworbit 48k", ferrite_games::loworbit::project(), "loworbit.tap", zx::Model::Spectrum48k, lo, 1500),
        ("loworbit 128k", ferrite_games::loworbit::project(), "loworbit.tap", zx::Model::Spectrum128k, lo, 1500),
    ];
    let report = timing_only(cases, &|p, k| build_with(p, if k == 0 { "0" } else { "1" }), ["next off", "next on"]);
    write("next_timing_only.txt", &report);
}

type Start = fn(&mut ferrite_games::harness::Game);

/// Two builds of each game (`build(p, 0)`, `build(p, 1)`): the same game
/// state (every C variable, or the listed ones) at each update while the
/// elapsed frames are the same; the report's lines.
fn timing_only(cases: Vec<(&str, ferrite_games::Project, &str, zx::Model, Start, usize)>, build: &dyn Fn(&ferrite_games::Project, usize) -> zxc::project::ProjectBuild, labels: [&str; 2]) -> String {
    let mut report = String::new();
    for (name, p, file, model, start, n) in cases {
        let mut runs = Vec::new();
        for k in 0..2 {
            let b = build(&p, k);
            let mut vars = c_vars(&b);
            if name.starts_with("glimmerwood2") {
                // (bank 1's level tables move with the code before them
                // and are read-only: the game state is in main memory)
                vars.retain(|v| v.1 < 0xC000);
            }
            // (the front end's constant table of a game's routines: far
            // stubs and handlers, which move with the code)
            vars.retain(|v| !v.0.ends_with("_game"));
            if name.starts_with("tideway") {
                // (kit_frames stamps, the clock: when the last update
                // began and ended, main.c)
                vars.retain(|v| v.0 != "_done_at" && v.0 != "_began");
            }
            if name == "saltglass" {
                // What is played (tests/saltglass.rs `logic`): the draw is
                // timed (a far object may be left out of an update).
                let want = [("_en", 33u16), ("_score", 3), ("sg_px", 2), ("sg_pz", 2), ("_yaw16", 2), ("_lives", 1), ("_wave", 1), ("_ticks", 2), ("_left_in_wave", 1), ("_my_shot", 7), ("_bombs", 21), ("_reload", 1), ("_saltglass_dead", 1), ("rnd_seed", 2)];
                vars = want.iter().filter_map(|(n, l)| b.output.symbols.iter().find(|(s, _)| s == n).map(|(_, a)| (n.to_string(), *a, *l))).collect();
            }
            let mut m = zx::Machine::new(model);
            m.set_options(zx::Options { tape_sound: false, tape_fast_load: true, ..Default::default() });
            m.load_file(file, b.output.file(file).unwrap()).unwrap();
            let mut g = ferrite_games::harness::Game { m, symbols: b.output.symbols.clone(), model };
            let main = g.sym("_main");
            g.m.set_breakpoints(&[main]);
            for _ in 0..4000 {
                if g.m.run_frame().breakpoint {
                    break;
                }
            }
            g.m.set_breakpoints(&[]);
            assert_eq!(g.m.cpu().pc, main, "{name}: did not start");
            start(&mut g);
            let (first, s) = states(&mut g, &vars, n);
            let mut syms: Vec<(u16, String)> = b.output.symbols.iter().filter(|(n, a)| !n.contains('.') && *a >= 0x4000).map(|(n, a)| (*a, n.clone())).collect();
            syms.sort();
            runs.push((first, s, vars, syms));
        }
        // A variable holding addresses (function pointers, string tables)
        // is equal when each word names the same symbol and offset.
        let named = |syms: &[(u16, String)], w: u16| -> Option<(String, u16)> {
            // ($C000 up: bank 1's names when the game has banked code;
            // bank 0's are at the same addresses)
            let banked = |n: &str| n.ends_with("__b") || n.starts_with("_level");
            let syms: Vec<&(u16, String)> = syms.iter().filter(|(a, n)| w < 0xC000 || *a < 0xC000 || banked(n) || !syms.iter().any(|(_, n)| banked(n))).collect();
            let i = syms.partition_point(|(a, _)| *a <= w);
            (i > 0).then(|| (syms[i - 1].1.clone(), w - syms[i - 1].0))
        };
        let same_state = |x: &[u8], y: &[u8]| -> bool {
            let mut off = 0usize;
            for (_, _, s) in &runs[0].2 {
                let s = *s as usize;
                let (u, v) = (&x[off..off + s], &y[off..off + s]);
                off += s;
                if u == v {
                    continue;
                }
                if s % 2 != 0 {
                    return false;
                }
                for k in (0..s).step_by(2) {
                    let (wu, wv) = (u16::from_le_bytes([u[k], u[k + 1]]), u16::from_le_bytes([v[k], v[k + 1]]));
                    if wu != wv && (wu < 0x4000 || named(&runs[0].3, wu) != named(&runs[1].3, wv)) {
                        return false;
                    }
                }
            }
            true
        };
        let (a, b) = (&runs[0], &runs[1]);
        assert_eq!(a.2.iter().map(|v| (&v.0, v.2)).collect::<Vec<_>>(), b.2.iter().map(|v| (&v.0, v.2)).collect::<Vec<_>>(), "{name}: the variables");
        let same = a.1.iter().zip(&b.1).take_while(|(x, y)| same_state(&x[..x.len() - 2], &y[..y.len() - 2])).count();
        // The elapsed frames each update was given (frames between two
        // updates): where they first differ, the timing changed the game.
        let el = |v: &Vec<Vec<u8>>| -> Vec<u16> {
            v.windows(2).map(|w| w[1][w[1].len() - 2].wrapping_sub(w[0][w[0].len() - 2]) as u16).collect()
        };
        let (ea, eb) = (el(&a.1), el(&b.1));
        let el_same = ea.iter().zip(&eb).take_while(|(x, y)| x == y).count();
        let el_note = if el_same < ea.len().min(eb.len()) {
            format!("; the elapsed frames first differ at update {}: {} ({}) vs {} ({})", el_same + 1, ea[el_same], labels[0], eb[el_same], labels[1])
        } else {
            String::from("; the elapsed frames are the same throughout")
        };
        let line = format!(
            "{name}: {} and {} updates; the first at frame {} ({}) and {} ({}); state equal for the first {same}{el_note}\n",
            a.1.len(),
            b.1.len(),
            a.0,
            labels[0],
            b.0,
            labels[1]
        );
        eprint!("{line}");
        report += &line;
        if same < a.1.len().min(b.1.len()) {
            // which variables differ first
            let (x, y) = (&a.1[same], &b.1[same]);
            let mut off = 0usize;
            for (v, _, s) in &a.2 {
                let s = *s as usize;
                if x[off..off + s] != y[off..off + s] && !(s % 2 == 0 && (0..s).step_by(2).all(|k| named(&a.3, u16::from_le_bytes([x[off + k], x[off + k + 1]])) == named(&b.3, u16::from_le_bytes([y[off + k], y[off + k + 1]])))) {
                    eprintln!("  {v}: {:02X?} vs {:02X?}", &x[off..off + s.min(16)], &y[off..off + s.min(16)]);
                }
                off += s;
            }
        }
        // Equal state up to where the elapsed frames differ (a game on
        // true-time physics then plays differently, as it would on a
        // slower machine).
        assert!(same >= a.1.len().min(b.1.len()) || same >= el_same, "{name}: the game state differs at update {same} with the same timing");
    }
    report
}

/// Every game's build (tapes, build.asm and the generated files) written
/// under M9_OUT/builds, to compare two compilers with `diff -r`.
#[test]
#[ignore]
fn m9_dump_builds() {
    use ferrite_games::*;
    let Some(out) = std::env::var_os("M9_OUT") else { return };
    let out = std::path::PathBuf::from(out).join("builds");
    let dir = |d: &str| Project::new(games_dir().join(d));
    let games: Vec<(&str, Project)> = vec![
        ("demo", demo::project()),
        ("dodge", dir("dodge")),
        ("demo-c", dir("kit/demo-c")),
        ("demo-bas", dir("kit/demo-bas")),
        ("loworbit", loworbit::project()),
        ("cogwhistle", cogwhistle::project()),
        ("vector", vector::project()),
        ("tideway", tideway::project()),
        ("swarm", swarm::project()),
        ("glimmerwood2", glimmerwood2::project()),
        ("gauges", gauges::project()),
        ("tricks", tricks::project()),
        ("hwtest", hwtest::project()),
        ("skerry", skerry::project()),
        ("skerry-bas", skerry::project_bas()),
        ("saltglass", saltglass::project()),
        ("showcase", showcase::project()),
        ("rooms", rooms::project()),
    ];
    for (name, p) in games {
        let d = out.join(name);
        std::fs::create_dir_all(&d).unwrap();
        let m = match p.manifest() {
            Ok(m) => m,
            Err(e) => {
                std::fs::write(d.join("error.txt"), format!("{e:?}")).unwrap();
                continue;
            }
        };
        match p.build(&m) {
            Ok(b) => {
                for f in &b.output.files {
                    std::fs::write(d.join(&f.name), &f.data).unwrap();
                }
                std::fs::write(d.join("build.asm"), &b.build.asm).unwrap();
                for (path, text) in &b.generated {
                    let to = d.join("gen-out").join(path);
                    std::fs::create_dir_all(to.parent().unwrap()).unwrap();
                    std::fs::write(to, text).unwrap();
                }
            }
            Err(e) => std::fs::write(d.join("error.txt"), format!("{e}")).unwrap(),
        }
    }
}

/// Glimmerwood 2's attract-mode play, profiled: T-states at each address
/// of bank 1 ($C000-$FFFF, as paged at the end) and the bytes there,
/// written to M9_OUT/gw2_profile.txt (`addr t byte` lines), for counting
/// how often given instructions run.
#[test]
#[ignore]
fn m9_profile_gw2() {
    use ferrite_games::front_end::{until_scene, FE_ATTRACT};
    let Some(out) = std::env::var_os("M9_OUT") else { return };
    let p = glimmerwood2::project();
    let b = p.build(&p.manifest().unwrap()).unwrap_or_else(|e| panic!("{e}"));
    let model = zx::Model::Spectrum128k;
    let mut m = zx::Machine::new(model);
    m.set_options(zx::Options { tape_sound: false, ..Default::default() });
    m.load_file("glimmer2.tap", b.output.file("glimmer2.tap").unwrap()).unwrap();
    let mut g = ferrite_games::harness::Game { m, symbols: b.output.symbols.clone(), model };
    let main = g.sym("_main");
    g.m.set_breakpoints(&[main]);
    for _ in 0..6000 {
        if g.m.run_frame().breakpoint {
            break;
        }
    }
    g.m.set_breakpoints(&[]);
    assert!(until_scene(&mut g, FE_ATTRACT, 0, 6000));
    for _ in 0..400 {
        if g.peek("_g_state") == 0 {
            break;
        }
        g.m.run_frame();
    }
    g.run(100);
    let frames = 300;
    g.m.set_profiling(true);
    for _ in 0..frames {
        g.m.run_frame();
    }
    let prof = g.m.profile().unwrap().to_vec();
    let mut s = format!("frames {frames} updates {}\n", frames / 2);
    for a in 0xC000u32..0x10000 {
        let a = a as u16;
        s += &format!("{a:04X} {} {:02X}\n", prof[a as usize], g.m.ram_bank(1)[a as usize - 0xC000]);
    }
    for (n, a) in &b.output.symbols {
        if n.ends_with("__b") {
            s += &format!("sym {n} {a:04X}\n");
        } else if *a >= 0xC000 && n.split('.').next().is_some_and(|g| g.ends_with("__b")) {
            // (local labels too: M9 round 2's per-instruction counts)
            s += &format!("lab {n} {a:04X}\n");
        }
    }
    std::fs::write(std::path::PathBuf::from(out).join("gw2_profile.txt"), s).unwrap();
}

/// M9 round 2: Glimmerwood 2's update work (as tests/glimmerwood2.rs
/// `update_costs`: fr_update's return to its next call, and the step,
/// db_end to the next fr_update) over 3,000 frames of attract-mode play
/// on the 128K, without writing into games/. `M9R2_BANK=n` builds main.c
/// with `__bank(n)` for `__bank(1)` (in memory only: where the play logic
/// sits, contended or not).
#[test]
#[ignore]
fn m9r2_update_costs() {
    use ferrite_games::front_end::{until_scene, FE_ATTRACT};
    let mut p = glimmerwood2::project();
    if let Ok(bank) = std::env::var("M9R2_BANK") {
        let src = String::from_utf8(p.read("main.c").unwrap()).unwrap();
        p.generated.insert("main.c".into(), src.replace("__bank(1)", &format!("__bank({bank})")).into_bytes());
        let lv = String::from_utf8(p.read("gen/levels.h").unwrap()).unwrap();
        p.generated.insert("gen/levels.h".into(), lv.replace("__bank(1)", &format!("__bank({bank})")).into_bytes());
    }
    let b = p.build(&p.manifest().unwrap()).unwrap_or_else(|e| panic!("{e}"));
    let model = zx::Model::Spectrum128k;
    let mut m = zx::Machine::new(model);
    m.set_options(zx::Options { tape_sound: false, ..Default::default() });
    m.load_file("glimmer2.tap", b.output.file("glimmer2.tap").unwrap()).unwrap();
    let mut g = ferrite_games::harness::Game { m, symbols: b.output.symbols.clone(), model };
    let main = g.sym("_main");
    g.m.set_breakpoints(&[main]);
    for _ in 0..6000 {
        if g.m.run_frame().breakpoint {
            break;
        }
    }
    g.m.set_breakpoints(&[]);
    let probes: Vec<u16> = ["fr_update.go", "fr_update", "db_end"].iter().map(|n| g.sym(n)).collect();
    let flen = g.model.frame_tstates() as u64;
    let (mut work, mut step) = (Vec::new(), Vec::new());
    let mut played = 0;
    while played < 3000 {
        assert!(until_scene(&mut g, FE_ATTRACT, 0, 6000));
        for _ in 0..400 {
            if g.peek("_g_state") == 0 {
                break;
            }
            g.m.run_frame();
        }
        g.m.set_perf(Some(zx::PerfConfig { probes: probes.clone(), ..Default::default() }));
        let (mut go, mut end): (Option<u64>, Option<u64>) = (None, None);
        while g.peek("scn_now") == FE_ATTRACT && g.peek("_g_state") == 0 && played < 3000 {
            g.m.run_frame();
            played += 1;
            for f in g.m.take_perf_frames() {
                for e in f.events.iter().filter(|e| e.kind == zx::PerfKind::Probe) {
                    let now = f.frame * flen + e.t as u64;
                    match probes.iter().position(|p| *p == e.a) {
                        Some(0) => go = Some(now),
                        Some(1) => {
                            if let Some(s) = go.take() {
                                work.push(now - s);
                            }
                            if let Some(s) = end.take() {
                                step.push(now - s);
                            }
                        }
                        _ => end = Some(now),
                    }
                }
            }
        }
        g.m.set_perf(None);
    }
    work.sort();
    step.sort();
    let bank1: u32 = {
        let funcs: std::collections::HashSet<String> = b.build.backend.funcs.iter().map(|f| f.symbol.clone()).collect();
        sizes(&b.output.symbols, &|n| n.strip_suffix("__b").is_some_and(|f| funcs.contains(f))).iter().map(|s| s.0 as u32).sum()
    };
    let line = format!(
        "bank {}: banked C {bank1} bytes; {} updates, work median {} p90 {}; step median {} p90 {}\n",
        std::env::var("M9R2_BANK").unwrap_or("1".into()),
        work.len(),
        work[work.len() / 2],
        work[work.len() * 9 / 10],
        step[step.len() / 2],
        step[step.len() * 9 / 10]
    );
    write("m9r2_update_costs.txt", &line);
}

/// M9 round 2: where Glimmerwood 2's update goes (300 frames of attract
/// play, 128K): the parts of the update (before the draw, the wait for
/// the flip, the render, the step), the step's time by routine from the
/// call tree (bank 1's C apart from the Kit routines it calls), and the
/// executions and T-states at each address of $C000-$FFFF written to
/// M9_OUT/gw2_counts.txt (`addr t count`, with `lab` lines for bank 1's
/// labels). `M9R2_BANK` as in `m9r2_update_costs`.
#[test]
#[ignore]
fn m9r2_where() {
    use ferrite_games::front_end::{until_scene, FE_ATTRACT};
    let Some(out) = std::env::var_os("M9_OUT") else { return };
    let mut p = glimmerwood2::project();
    if let Ok(bank) = std::env::var("M9R2_BANK") {
        for f in ["main.c", "gen/levels.h"] {
            let src = String::from_utf8(p.read(f).unwrap()).unwrap();
            p.generated.insert(f.into(), src.replace("__bank(1)", &format!("__bank({bank})")).into_bytes());
        }
    }
    let b = p.build(&p.manifest().unwrap()).unwrap_or_else(|e| panic!("{e}"));
    let model = zx::Model::Spectrum128k;
    let mut m = zx::Machine::new(model);
    m.set_options(zx::Options { tape_sound: false, ..Default::default() });
    m.load_file("glimmer2.tap", b.output.file("glimmer2.tap").unwrap()).unwrap();
    let mut g = ferrite_games::harness::Game { m, symbols: b.output.symbols.clone(), model };
    let main = g.sym("_main");
    g.m.set_breakpoints(&[main]);
    for _ in 0..6000 {
        if g.m.run_frame().breakpoint {
            break;
        }
    }
    g.m.set_breakpoints(&[]);
    assert!(until_scene(&mut g, FE_ATTRACT, 0, 6000));
    for _ in 0..400 {
        if g.peek("_g_state") == 0 {
            break;
        }
        g.m.run_frame();
    }
    g.run(100);
    let mut syms: Vec<(u16, String)> = b.output.symbols.iter().filter(|(n, _)| !n.contains('.')).map(|(n, a)| (*a, n.clone())).collect();
    syms.sort();
    let name = |pc: u16| -> String {
        match syms.binary_search_by(|(a, _)| a.cmp(&pc)) {
            Ok(i) => syms[i].1.clone(),
            Err(0) => "?".into(),
            Err(i) => syms[i - 1].1.clone(),
        }
    };
    let step_b = g.sym("_step__b");
    let names = ["fr_update.go", "_draw", "db_begin", "db_end", "fr_update"];
    let probes: Vec<u16> = names.iter().map(|n| g.sym(n)).collect();
    let entries: Vec<u16> = b.output.symbols.iter().filter(|(n, _)| !n.contains('.')).map(|(_, a)| *a).collect();
    g.m.set_perf(Some(zx::PerfConfig { probes: probes.clone(), profile: true, entries, ..Default::default() }));
    let flen = g.model.frame_tstates() as u64;
    let frames = 300;
    let mut at: std::collections::HashMap<u16, (u64, u64)> = Default::default();
    let mut in_step: std::collections::HashMap<String, u64> = Default::default();
    let mut steps = 0u64;
    let mut parts: Vec<Vec<u64>> = vec![Vec::new(); 4];
    let mut last: Vec<Option<u64>> = vec![None; 5];
    for _ in 0..frames {
        g.m.run_frame();
        for f in g.m.take_perf_frames() {
            for c in &f.profile {
                if c.pc >= 0xC000 {
                    let e = at.entry(c.pc).or_default();
                    e.0 += c.t as u64;
                    e.1 += c.count as u64;
                }
            }
            // the step's subtree: self T by routine
            let n = f.calls.len();
            let mut under = vec![false; n];
            for i in 0..n {
                let nd = &f.calls[i];
                if nd.entry == step_b && nd.kind == zx::CallKind::Call {
                    under[i] = true;
                    steps += nd.calls as u64;
                } else if i > 0 && (nd.parent as usize) < i && under[nd.parent as usize] && nd.kind == zx::CallKind::Call {
                    under[i] = true;
                }
                if under[i] {
                    *in_step.entry(name(nd.entry)).or_default() += nd.self_t as u64;
                }
            }
            for e in f.events.iter().filter(|e| e.kind == zx::PerfKind::Probe) {
                let now = f.frame * flen + e.t as u64;
                let k = probes.iter().position(|p| *p == e.a).unwrap();
                if k > 0 && let Some(s) = last[k - 1] {
                    parts[k - 1].push(now - s);
                }
                last[k] = Some(now);
                if k == 0 {
                    for l in last.iter_mut().skip(1) {
                        *l = None;
                    }
                }
            }
        }
    }
    g.m.set_perf(None);
    let mut s = String::new();
    for (k, v) in parts.iter_mut().enumerate() {
        v.sort();
        if !v.is_empty() {
            s += &format!("{} .. {}: {} times, median {}\n", names[k], names[k + 1], v.len(), v[v.len() / 2]);
        }
    }
    let total: u64 = in_step.values().sum();
    s += &format!("the step ({steps} calls): {} T a call\n", total / steps.max(1));
    let mut v: Vec<_> = in_step.into_iter().collect();
    v.sort_by(|a, b| b.1.cmp(&a.1));
    for (n, t) in v.iter().take(30) {
        s += &format!("{:>8} T a step {:5.1} %  {n}\n", t / steps.max(1), 100.0 * *t as f64 / total as f64);
    }
    write("m9r2_where.txt", &s);
    let mut c = format!("frames {frames} steps {steps}\n");
    for a in 0xC000u32..0x10000 {
        let (t, n) = at.get(&(a as u16)).copied().unwrap_or_default();
        c += &format!("{a:04X} {t} {n}\n");
    }
    for (n, a) in &b.output.symbols {
        if *a >= 0xC000 && n.split('.').next().is_some_and(|g| g.ends_with("__b")) {
            c += &format!("{} {n} {a:04X}\n", if n.contains('.') { "lab" } else { "sym" });
        }
    }
    std::fs::write(std::path::PathBuf::from(out).join("gw2_counts.txt"), c).unwrap();
}

/// M9 round 2: `loop-iy` (the loop pointer in IY, in `--next`; built
/// without it by `ZXC_NEXT_EXTRA=no-loop-iy`) changes only timing in the
/// games whose output it changes (`m9_dump_builds`: Glimmerwood 2, Low
/// Orbit, Saltglass, Tideway). Run alone (it sets ZXC_NEXT_EXTRA between
/// the two builds):
/// `cargo test --release -p ferrite-games --test m9_sizes -- --ignored
/// m9r2_loop_iy_changes_timing_only --test-threads 1`.
#[test]
#[ignore]
fn m9r2_loop_iy_changes_timing_only() {
    use ferrite_games::front_end::{FE_ATTRACT, FE_PLAY, FE_TITLE, until_scene};
    assert!(std::env::var_os("ZXC_NEXT_EXTRA").is_none(), "run without ZXC_NEXT_EXTRA");
    let sg: Start = |g| {
        assert!(until_scene(g, FE_TITLE, 2, 3000), "no title");
        g.poke("_soak", 1);
        g.press(&[zx::Key::N1], 8);
        g.run(8);
        assert!(until_scene(g, FE_PLAY, 0, 300), "no game");
    };
    let attract: Start = |g| {
        assert!(until_scene(g, FE_ATTRACT, 0, 6000), "no attract mode");
    };
    // (from main: the same game update first in both builds; a fixed
    // frame would pick the next update, a different one when the boot's
    // frame alignment moved with the code)
    let from_main: Start = |_| {};
    let cases: Vec<(&str, ferrite_games::Project, &str, zx::Model, Start, usize)> = vec![
        ("saltglass", saltglass::project(), "saltglass.tap", zx::Model::Spectrum48k, sg, 600),
        ("loworbit 48k", ferrite_games::loworbit::project(), "loworbit.tap", zx::Model::Spectrum48k, attract, 1500),
        ("loworbit 128k", ferrite_games::loworbit::project(), "loworbit.tap", zx::Model::Spectrum128k, attract, 1500),
        ("glimmerwood2 128k", glimmerwood2::project(), "glimmer2.tap", zx::Model::Spectrum128k, attract, 1500),
        ("tideway 128k", ferrite_games::tideway::project(), "tideway.tap", zx::Model::Spectrum128k, from_main, 1200),
    ];
    let build = |p: &ferrite_games::Project, k: usize| {
        // (the switch is read when the program is compiled)
        if k == 0 {
            unsafe { std::env::set_var("ZXC_NEXT_EXTRA", "no-loop-iy") };
        }
        let b = p.build(&p.manifest().unwrap()).unwrap_or_else(|e| panic!("{e}"));
        unsafe { std::env::remove_var("ZXC_NEXT_EXTRA") };
        b
    };
    let report = timing_only(cases, &build, ["no-loop-iy", "loop-iy"]);
    write("m9r2_loop_iy_timing_only.txt", &report);
}

/// M10a: `djnz` (counted loops down to zero, DJNZ; in `--next`, built
/// without it by `ZXC_NEXT_EXTRA=no-djnz`) changes only timing in the
/// games whose output it changes (`m9_dump_builds`). `M10A_OFF` names
/// the switches of the "before" build (default `no-djnz`). Run alone:
/// `cargo test --release -p ferrite-games --test m9_sizes -- --ignored
/// m10a_changes_timing_only --test-threads 1`.
#[test]
#[ignore]
fn m10a_changes_timing_only() {
    use ferrite_games::front_end::{FE_ATTRACT, FE_PLAY, FE_TITLE, until_scene};
    assert!(std::env::var_os("ZXC_NEXT_EXTRA").is_none(), "run without ZXC_NEXT_EXTRA");
    let off = std::env::var("M10A_OFF").unwrap_or("no-djnz".into());
    let sg: Start = |g| {
        assert!(until_scene(g, FE_TITLE, 2, 3000), "no title");
        g.poke("_soak", 1);
        g.press(&[zx::Key::N1], 8);
        g.run(8);
        assert!(until_scene(g, FE_PLAY, 0, 300), "no game");
    };
    let attract: Start = |g| {
        assert!(until_scene(g, FE_ATTRACT, 0, 6000), "no attract mode");
    };
    let from_main: Start = |_| {};
    let cases: Vec<(&str, ferrite_games::Project, &str, zx::Model, Start, usize)> = vec![
        ("saltglass", saltglass::project(), "saltglass.tap", zx::Model::Spectrum48k, sg, 600),
        ("loworbit 48k", ferrite_games::loworbit::project(), "loworbit.tap", zx::Model::Spectrum48k, attract, 1500),
        ("loworbit 128k", ferrite_games::loworbit::project(), "loworbit.tap", zx::Model::Spectrum128k, attract, 1500),
        ("glimmerwood2 128k", glimmerwood2::project(), "glimmer2.tap", zx::Model::Spectrum128k, attract, 1500),
        ("tideway 128k", ferrite_games::tideway::project(), "tideway.tap", zx::Model::Spectrum128k, from_main, 1200),
        // (the other changed game on the Kit's frame loop; the Kit's C
        // demo, cogwhistle, skerry, skerry-bas and swarm: their own tests)
        ("rooms", ferrite_games::rooms::project(), "rooms.tap", zx::Model::Spectrum48k, from_main, 600),
    ];
    let build = |p: &ferrite_games::Project, k: usize| {
        // (the switch is read when the program is compiled)
        if k == 0 {
            unsafe { std::env::set_var("ZXC_NEXT_EXTRA", &off) };
        }
        let b = p.build(&p.manifest().unwrap()).unwrap_or_else(|e| panic!("{e}"));
        unsafe { std::env::remove_var("ZXC_NEXT_EXTRA") };
        b
    };
    let report = timing_only(cases, &build, ["before M10a", "M10a"]);
    write("m10a_timing_only.txt", &report);
}

/// M9 round 2 dev aid: Tideway on the 128K, without and with `loop-iy`: each
/// update's frame, scene and work T (fr_update.go to fr_update), and the
/// T by routine (call-tree self T) over updates `M9R2_FROM..M9R2_TO`, to
/// M9_OUT/tideway_updates.txt. Run alone, without ZXC_NEXT_EXTRA.
#[test]
#[ignore]
fn m9r2_tideway_updates() {
    assert!(std::env::var_os("ZXC_NEXT_EXTRA").is_none(), "run without ZXC_NEXT_EXTRA");
    let from: usize = std::env::var("M9R2_FROM").ok().and_then(|s| s.parse().ok()).unwrap_or(430);
    let to: usize = std::env::var("M9R2_TO").ok().and_then(|s| s.parse().ok()).unwrap_or(450);
    let p = ferrite_games::tideway::project();
    let mut report = String::new();
    let mut series = Vec::new();
    for k in 0..2 {
        if k == 0 {
            unsafe { std::env::set_var("ZXC_NEXT_EXTRA", "no-loop-iy") };
        }
        let b = p.build(&p.manifest().unwrap()).unwrap_or_else(|e| panic!("{e}"));
        unsafe { std::env::remove_var("ZXC_NEXT_EXTRA") };
        let model = zx::Model::Spectrum128k;
        let mut m = zx::Machine::new(model);
        m.set_options(zx::Options { tape_sound: false, tape_fast_load: true, ..Default::default() });
        m.load_file("tideway.tap", b.output.file("tideway.tap").unwrap()).unwrap();
        let mut g = ferrite_games::harness::Game { m, symbols: b.output.symbols.clone(), model };
        // (as m9r2_loop_iy_changes_timing_only: from main, 300 frames)
        let main = g.sym("_main");
        g.m.set_breakpoints(&[main]);
        for _ in 0..4000 {
            if g.m.run_frame().breakpoint {
                break;
            }
        }
        g.m.set_breakpoints(&[]);
        report += &format!("build {k}: main at frame {}\n", g.m.frame_count());
        if std::env::var_os("M9R2_FROM_MAIN").is_none() {
            g.run(300);
        }
        let probes: Vec<u16> = ["fr_update.go", "fr_update"].iter().map(|n| g.sym(n)).collect();
        let flen = g.model.frame_tstates() as u64;
        g.m.set_perf(Some(zx::PerfConfig { probes: probes.clone(), ..Default::default() }));
        let mut go: Option<u64> = None;
        let mut ups: Vec<(u64, u8, u64)> = Vec::new();
        let mut frames = 0;
        let mut by: std::collections::HashMap<u16, u64> = std::collections::HashMap::new();
        g.m.set_perf(Some(zx::PerfConfig { probes: probes.clone(), profile: true, ..Default::default() }));
        while ups.len() < to + 2 && frames < 20_000 {
            g.m.run_frame();
            frames += 1;
            let inside = ups.len() >= from && ups.len() < to;
            for f in g.m.take_perf_frames() {
                if inside {
                    for c in &f.profile {
                        *by.entry(c.pc).or_default() += c.t as u64;
                    }
                }
                for e in f.events.iter().filter(|e| e.kind == zx::PerfKind::Probe) {
                    let now = f.frame * flen + e.t as u64;
                    if e.a == probes[0] {
                        go = Some(now);
                    } else if let Some(s) = go.take() {
                        ups.push((f.frame, g.peek("scn_now"), now - s));
                    }
                }
            }
        }
        let mut syms: Vec<(u16, String)> = b.output.symbols.iter().filter(|(n, _)| !n.contains('.')).map(|(n, a)| (*a, n.clone())).collect();
        syms.sort();
        let mut named: std::collections::HashMap<String, u64> = std::collections::HashMap::new();
        for (pc, t) in &by {
            let i = syms.partition_point(|(a, _)| *a <= *pc);
            let n = if i > 0 { format!("{} ({:04X})", syms[i - 1].1, syms[i - 1].0) } else { "?".into() };
            *named.entry(n).or_default() += t;
        }
        let mut v: Vec<_> = named.into_iter().collect();
        v.sort_by(|a, b| b.1.cmp(&a.1));
        report += &format!("build {k}: T by routine over updates {from}..{to} (whole frames):\n");
        for (n, t) in v.iter().take(80) {
            report += &format!("  {n} {t}\n");
        }
        g.m.set_perf(None);
        series.push(ups);
    }
    report += "update: frame scene work (no-loop-iy) | frame scene work (loop-iy)\n";
    for i in 0..series[0].len().min(series[1].len()) {
        let (a, b) = (series[0][i], series[1][i]);
        if i + 15 >= from && i <= to + 1 || (a.2 as i64 - b.2 as i64).abs() > 2000 {
            report += &format!("{i}: {} {} {} | {} {} {}\n", a.0, a.1, a.2, b.0, b.1, b.2);
        }
    }
    write("tideway_updates.txt", &report);
}

/// M11: compact code (`ZXC_NEXT_EXTRA=outline`, every function: the
/// strongest form) changes only timing: the default build against the
/// outlined one in the games M9 round 2 checked. Run alone, without
/// ZXC_NEXT_EXTRA.
#[test]
#[ignore]
fn m11_outline_changes_timing_only() {
    use ferrite_games::front_end::{FE_ATTRACT, FE_PLAY, FE_TITLE, until_scene};
    assert!(std::env::var_os("ZXC_NEXT_EXTRA").is_none(), "run without ZXC_NEXT_EXTRA");
    let sg: Start = |g| {
        assert!(until_scene(g, FE_TITLE, 2, 3000), "no title");
        g.poke("_soak", 1);
        g.press(&[zx::Key::N1], 8);
        g.run(8);
        assert!(until_scene(g, FE_PLAY, 0, 300), "no game");
    };
    let attract: Start = |g| {
        assert!(until_scene(g, FE_ATTRACT, 0, 6000), "no attract mode");
    };
    let from_main: Start = |_| {};
    let cases: Vec<(&str, ferrite_games::Project, &str, zx::Model, Start, usize)> = vec![
        ("saltglass", saltglass::project(), "saltglass.tap", zx::Model::Spectrum48k, sg, 600),
        ("loworbit 48k", ferrite_games::loworbit::project(), "loworbit.tap", zx::Model::Spectrum48k, attract, 1500),
        ("loworbit 128k", ferrite_games::loworbit::project(), "loworbit.tap", zx::Model::Spectrum128k, attract, 1500),
        ("glimmerwood2 128k", glimmerwood2::project(), "glimmer2.tap", zx::Model::Spectrum128k, attract, 1500),
        ("tideway 128k", ferrite_games::tideway::project(), "tideway.tap", zx::Model::Spectrum128k, from_main, 1200),
    ];
    let build = |p: &ferrite_games::Project, k: usize| {
        if k == 1 {
            unsafe { std::env::set_var("ZXC_NEXT_EXTRA", "outline") };
        }
        let b = p.build(&p.manifest().unwrap()).unwrap_or_else(|e| panic!("{e}"));
        unsafe { std::env::remove_var("ZXC_NEXT_EXTRA") };
        b
    };
    let report = timing_only(cases, &build, ["default", "outline"]);
    write("m11_outline_timing_only.txt", &report);
}

/// M12a (the runtime linked by routine, unreferenced compiled functions
/// left out): before (`ZXC_OFF=rt-strip,dead-fns`) and after, the same
/// game state at every update of each game whose build changed (on the
/// Kit's frame loop); Dodge and the Kit's BASIC demo, which have no
/// frame loop, compared every 10 frames from `main` instead. Writes
/// M9_OUT/m12a_timing_only.txt.
#[test]
#[ignore]
fn m12a_changes_timing_only() {
    use ferrite_games::front_end::{FE_ATTRACT, FE_PLAY, FE_TITLE, until_scene};
    assert!(std::env::var_os("ZXC_OFF").is_none(), "run without ZXC_OFF");
    let sg: Start = |g| {
        assert!(until_scene(g, FE_TITLE, 2, 3000), "no title");
        g.poke("_soak", 1);
        g.press(&[zx::Key::N1], 8);
        g.run(8);
        assert!(until_scene(g, FE_PLAY, 0, 300), "no game");
    };
    let attract: Start = |g| {
        assert!(until_scene(g, FE_ATTRACT, 0, 6000), "no attract mode");
    };
    let from_main: Start = |_| {};
    let cases: Vec<(&str, ferrite_games::Project, &str, zx::Model, Start, usize)> = vec![
        ("saltglass", saltglass::project(), "saltglass.tap", zx::Model::Spectrum48k, sg, 600),
        ("loworbit 48k", ferrite_games::loworbit::project(), "loworbit.tap", zx::Model::Spectrum48k, attract, 1500),
        ("loworbit 128k", ferrite_games::loworbit::project(), "loworbit.tap", zx::Model::Spectrum128k, attract, 1500),
        ("tideway 128k", ferrite_games::tideway::project(), "tideway.tap", zx::Model::Spectrum128k, from_main, 1200),
        ("cogwhistle", ferrite_games::cogwhistle::project(), "cogwhistle.tap", zx::Model::Spectrum48k, from_main, 1200),
        ("skerry 128k", ferrite_games::skerry::project(), "skerry.tap", zx::Model::Spectrum128k, attract, 1500),
        ("skerry-bas 128k", ferrite_games::skerry::project_bas(), "skerryb.tap", zx::Model::Spectrum128k, attract, 1500),
        ("swarm", ferrite_games::swarm::project(), "swarm.tap", zx::Model::Spectrum48k, attract, 1500),
    ];
    let build = |p: &ferrite_games::Project, k: usize| {
        // (the switches are read when the program is compiled)
        if k == 0 {
            unsafe { std::env::set_var("ZXC_OFF", "rt-strip,dead-fns") };
        }
        let b = p.build(&p.manifest().unwrap()).unwrap_or_else(|e| panic!("{e}"));
        unsafe { std::env::remove_var("ZXC_OFF") };
        b
    };
    let mut report = timing_only(cases, &build, ["before M12a", "M12a"]);
    // No frame loop: the state at each call of a routine the main loop
    // calls once a pass (Dodge's waitFrame, the demo's moveBalls), 300
    // passes from main.
    let dir = |d: &str| ferrite_games::Project::new(ferrite_games::games_dir().join(d));
    for (name, p, file, each) in [("dodge", dir("dodge"), "dodge.tap", "_waitFrame"), ("demo-bas", dir("kit/demo-bas"), "kitdemob.tap", "_moveBalls")] {
        let mut runs = Vec::new();
        for k in 0..2 {
            let b = build(&p, k);
            let vars = c_vars(&b);
            let mut m = zx::Machine::new(zx::Model::Spectrum48k);
            m.set_options(zx::Options { tape_sound: false, tape_fast_load: true, ..Default::default() });
            m.load_file(file, b.output.file(file).unwrap()).unwrap();
            let mut g = ferrite_games::harness::Game { m, symbols: b.output.symbols.clone(), model: zx::Model::Spectrum48k };
            let main = g.sym("_main");
            g.m.set_breakpoints(&[main]);
            for _ in 0..4000 {
                if g.m.run_frame().breakpoint {
                    break;
                }
            }
            assert_eq!(g.m.cpu().pc, main, "{name}: did not start");
            g.m.set_breakpoints(&[g.sym(each)]);
            let mut snaps = Vec::new();
            let mut frames = 0;
            while snaps.len() < 300 && frames < 20_000 {
                if !g.m.run_frame().breakpoint {
                    frames += 1;
                    continue;
                }
                snaps.push(vars.iter().map(|(n, a, s)| (n.clone(), (0..*s).map(|i| g.m.peek(a + i)).collect::<Vec<u8>>())).collect::<Vec<_>>());
            }
            g.m.set_breakpoints(&[]);
            runs.push((snaps, g.m.frame_count()));
        }
        let same = runs[0].0.iter().zip(&runs[1].0).take_while(|(x, y)| x == y).count();
        let line = format!(
            "{name}: {} and {} calls of {each} from main (at frame {} and {} after the last); state equal for the first {same}\n",
            runs[0].0.len(),
            runs[1].0.len(),
            runs[0].1,
            runs[1].1
        );
        eprint!("{line}");
        report += &line;
        if same < runs[0].0.len() {
            for ((n, x), (_, y)) in runs[0].0[same].iter().zip(&runs[1].0[same]) {
                if x != y {
                    eprintln!("  {n}: {:02X?} vs {:02X?}", &x[..x.len().min(16)], &y[..y.len().min(16)]);
                }
            }
        }
        assert_eq!(same, runs[0].0.len(), "{name}: the state differs");
    }
    write("m12a_timing_only.txt", &report);
}

/// M12b step 1 (`call-save`, `stack-args`; in `--next`): before
/// (`M12B_BEFORE`, default `no-call-save,no-stack-args`) and after
/// (`M12B_AFTER`, default the compiler's own), the same game state at
/// every update of the games on the Kit's frame loop whose builds
/// change. Run alone, without ZXC_NEXT_EXTRA. Writes
/// M9_OUT/m12b_timing_only.txt.
#[test]
#[ignore]
fn m12b_changes_timing_only() {
    use ferrite_games::front_end::{FE_ATTRACT, FE_PLAY, FE_TITLE, until_scene};
    assert!(std::env::var_os("ZXC_NEXT_EXTRA").is_none(), "run without ZXC_NEXT_EXTRA");
    let before = std::env::var("M12B_BEFORE").unwrap_or("no-call-save,no-stack-args".into());
    let after = std::env::var("M12B_AFTER").unwrap_or_default();
    let sg: Start = |g| {
        assert!(until_scene(g, FE_TITLE, 2, 3000), "no title");
        g.poke("_soak", 1);
        g.press(&[zx::Key::N1], 8);
        g.run(8);
        assert!(until_scene(g, FE_PLAY, 0, 300), "no game");
    };
    let attract: Start = |g| {
        assert!(until_scene(g, FE_ATTRACT, 0, 6000), "no attract mode");
    };
    let from_main: Start = |_| {};
    let cases: Vec<(&str, ferrite_games::Project, &str, zx::Model, Start, usize)> = vec![
        ("saltglass", saltglass::project(), "saltglass.tap", zx::Model::Spectrum48k, sg, 600),
        ("glimmerwood2 128k", glimmerwood2::project(), "glimmer2.tap", zx::Model::Spectrum128k, attract, 1500),
        ("loworbit 48k", ferrite_games::loworbit::project(), "loworbit.tap", zx::Model::Spectrum48k, attract, 1500),
        ("loworbit 128k", ferrite_games::loworbit::project(), "loworbit.tap", zx::Model::Spectrum128k, attract, 1500),
        ("tideway 128k", ferrite_games::tideway::project(), "tideway.tap", zx::Model::Spectrum128k, from_main, 1200),
        ("cogwhistle", ferrite_games::cogwhistle::project(), "cogwhistle.tap", zx::Model::Spectrum48k, from_main, 1200),
        ("skerry 128k", ferrite_games::skerry::project(), "skerry.tap", zx::Model::Spectrum128k, attract, 1500),
        ("swarm", ferrite_games::swarm::project(), "swarm.tap", zx::Model::Spectrum48k, attract, 1500),
        ("rooms", ferrite_games::rooms::project(), "rooms.tap", zx::Model::Spectrum48k, from_main, 600),
    ];
    let build = |p: &ferrite_games::Project, k: usize| {
        // (the switches are read when the program is compiled)
        unsafe { std::env::set_var("ZXC_NEXT_EXTRA", if k == 0 { &before } else { &after }) };
        let b = p.build(&p.manifest().unwrap()).unwrap_or_else(|e| panic!("{e}"));
        unsafe { std::env::remove_var("ZXC_NEXT_EXTRA") };
        b
    };
    let report = timing_only(cases, &build, ["before M12b", "M12b"]);
    write("m12b_timing_only.txt", &report);
}

/// M12b: Glimmerwood 2's play logic over a fixed replay (the script and
/// seeds of tests/glimmerwood2.rs `replay_matches_the_original`, 1,000
/// steps on each of three gardens, 128K): the T-states inside `step` and
/// inside `enemies_update` (call to return, callees included) and of the
/// whole update (`fr_update.go` to `fr_update`), summed over the steps,
/// the interrupt's time left out.
/// The same steps in every build whose changes are timing only, so two
/// compilers compare step for step (`M9R2_BANK=4` takes the contention
/// out). Writes M9_OUT/m12b_replay.txt.
#[test]
#[ignore]
fn m12b_replay_costs() {
    use ferrite_games::front_end::{FE_PLAY, FE_TITLE, until_scene};
    let mut p = glimmerwood2::project();
    // `M9R2_BANK=4`: the play logic in a bank the 128K does not contend,
    // so the code's own T-states are counted, not where the beam was
    if let Ok(bank) = std::env::var("M9R2_BANK") {
        for f in ["main.c", "gen/levels.h"] {
            let src = String::from_utf8(p.read(f).unwrap()).unwrap();
            p.generated.insert(f.into(), src.replace("__bank(1)", &format!("__bank({bank})")).into_bytes());
        }
    }
    let b = p.build(&p.manifest().unwrap()).unwrap_or_else(|e| panic!("{e}"));
    let code_bank: u8 = std::env::var("M9R2_BANK").ok().and_then(|x| x.parse().ok()).unwrap_or(1);
    let model = zx::Model::Spectrum128k;
    let flen = model.frame_tstates() as u64;
    let script = |steps: usize, seed: u32| -> Vec<u8> {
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
    };
    let mut report = format!("banked C {} bytes\n", {
        let funcs: std::collections::HashSet<String> = b.build.backend.funcs.iter().map(|f| f.symbol.clone()).collect();
        sizes(&b.output.symbols, &|n| n.strip_suffix("__b").is_some_and(|f| funcs.contains(f))).iter().map(|s| s.0 as u32).sum::<u32>()
    });
    let (mut all_step, mut all_en, mut all_upd, mut all_n) = (0u64, 0u64, 0u64, 0u64);
    for (level, seed, sseed) in [(0u8, 0x1234u16, 1u32), (2, 0x5A5A, 4), (5, 0x2468, 5)] {
        let keys = script(1000, sseed);
        let mut m = zx::Machine::new(model);
        m.set_options(zx::Options { tape_sound: false, ..Default::default() });
        m.load_file("glimmer2.tap", b.output.file("glimmer2.tap").unwrap()).unwrap();
        let mut g = ferrite_games::harness::Game { m, symbols: b.output.symbols.clone(), model };
        let main = g.sym("_main");
        g.m.set_breakpoints(&[main]);
        for _ in 0..6000 {
            if g.m.run_frame().breakpoint {
                break;
            }
        }
        assert_eq!(g.m.cpu().pc, main, "did not start");
        g.m.set_breakpoints(&[]);
        assert!(until_scene(&mut g, FE_TITLE, 30, 1500));
        g.poke("_g_levsel", level);
        let ls = g.sym("_level_setup");
        g.m.set_breakpoints(&[ls]);
        g.m.key(zx::Key::Enter, true);
        for _ in 0..300 {
            if g.m.run_frame().breakpoint {
                break;
            }
        }
        g.m.key(zx::Key::Enter, false);
        assert_eq!(g.m.cpu().pc, ls, "did not start a garden");
        let rs = g.sym("rnd_seed");
        g.m.poke(rs, seed as u8);
        g.m.poke(rs + 1, (seed >> 8) as u8);
        let (ri, st, en, go, fu, isr) = (g.sym("read_input"), g.sym("_step__b"), g.sym("_enemies_update__b"), g.sym("fr_update.go"), g.sym("fr_update"), g.sym("kit_isr"));
        let now = |g: &ferrite_games::harness::Game| g.m.frame_count() * flen + g.m.frame_tstate() as u64;
        // (return address, SP after the return, start, which) of a timed
        // call (0 step, 1 enemies_update, 2 the interrupt); the
        // interrupt's time (`kit_isr` to its return) is left out of the
        // others', so the frame's phase does not count
        let mut open: Vec<(u16, u16, u64, usize)> = Vec::new();
        let mut isr_t = 0u64;
        let mut isr_at: Vec<u64> = Vec::new();
        let (mut t_step, mut t_en, mut t_upd, mut n_step, mut n_upd) = (0u64, 0u64, 0u64, 0u64, 0u64);
        let mut upd_start: Option<(u64, u64)> = None;
        let mut per_upd: Vec<String> = Vec::new();
        let mut done = 0usize;
        let mut frames = 0;
        let bps = |open: &Vec<(u16, u16, u64, usize)>| -> Vec<u16> {
            let mut v = vec![ri, st, en, go, fu, isr];
            v.extend(open.iter().map(|o| o.0));
            v
        };
        g.m.set_breakpoints(&bps(&open));
        while done < keys.len() && frames < keys.len() * 3 + 2000 {
            if !g.m.run_frame().breakpoint {
                frames += 1;
                continue;
            }
            let (pc, sp, t) = (g.m.cpu().pc, g.m.cpu().sp, now(&g));
            if pc == ri && g.peek("scn_now") == FE_PLAY && g.peek("_g_state") < 3 {
                let k = g.word("_g_loops") as usize;
                if k == done && k < keys.len() {
                    for (b, key) in [(1, zx::Key::P), (2, zx::Key::O), (4, zx::Key::A), (8, zx::Key::Q), (16, zx::Key::Space)] {
                        g.m.key(key, keys[k] & b != 0);
                    }
                    done += 1;
                }
            }
            if let Some(i) = open.iter().position(|o| o.0 == pc && o.1 == sp) {
                let o = open.remove(i);
                match o.3 {
                    0 => {
                        t_step += t - o.2 - (isr_t - isr_at.remove(i));
                        n_step += 1;
                    }
                    1 => t_en += t - o.2 - (isr_t - isr_at.remove(i)),
                    _ => {
                        isr_t += t - o.2;
                        isr_at.remove(i);
                    }
                }
            }
            // (bank 1's addresses are other banks' too: the routine's own
            // bytes must be paged in)
            let paged = |a: u16| a < 0xC000 || (0..4u16).all(|k| g.m.peek(a + k) == g.m.ram_bank(code_bank)[(a - 0xC000 + k) as usize]);
            if (pc == st || pc == en) && paged(pc) || pc == isr {
                let ret = g.m.peek(sp) as u16 | (g.m.peek(sp.wrapping_add(1)) as u16) << 8;
                // (a call that never returned, left by a scene change: the
                // same return slot taken again)
                if let Some(i) = open.iter().position(|o| o.0 == ret && o.1 == sp.wrapping_add(2)) {
                    open.remove(i);
                    isr_at.remove(i);
                }
                open.push((ret, sp.wrapping_add(2), t, if pc == st { 0 } else if pc == en { 1 } else { 2 }));
                isr_at.push(isr_t);
            }
            if pc == go {
                upd_start = Some((t, isr_t));
            } else if pc == fu
                && let Some((s, i0)) = upd_start.take()
            {
                t_upd += t - s - (isr_t - i0);
                n_upd += 1;
                per_upd.push(format!("{} {} {}", g.word("_g_loops"), g.peek("_g_state"), t - s - (isr_t - i0)));
            }
            g.m.set_breakpoints(&[]);
            g.m.step_instruction();
            g.m.set_breakpoints(&bps(&open));
        }
        g.m.set_breakpoints(&[]);
        assert_eq!(done, keys.len(), "garden {level}: {done} steps played");
        // (each update's step count, state and work T, for comparing two builds)
        if let Some(d) = std::env::var_os("M9_OUT") {
            std::fs::write(std::path::Path::new(&d).join(format!("m12b_updates_{level}.txt")), per_upd.join("\n")).unwrap();
        }
        report += &format!("garden {level} seed {seed:04X}: {done} steps; step {t_step} T ({n_step} calls), enemies_update {t_en} T, updates {t_upd} T ({n_upd})\n");
        all_step += t_step;
        all_en += t_en;
        all_upd += t_upd;
        all_n += n_step;
    }
    report += &format!("all: step {all_step} T ({all_n} calls, {} a call), enemies_update {all_en} T, updates {all_upd} T\n", all_step / all_n.max(1));
    write("m12b_replay.txt", &report);
}

/// Register allocation round 2: every C game's compiled C bytes (the
/// compiler's functions by their symbols, bank 1 included), uncompressed,
/// to compare two compilers (`ZXC_NEXT_EXTRA=no-ra2` against the default).
/// Writes M9_OUT/ra2_c_sizes.txt.
#[test]
#[ignore]
fn ra2_c_sizes() {
    use ferrite_games::*;
    let dir = |d: &str| Project::new(games_dir().join(d));
    let games: Vec<(&str, Project)> = vec![
        ("demo-c", dir("kit/demo-c")),
        ("demo-bas", dir("kit/demo-bas")),
        ("dodge", dir("dodge")),
        ("loworbit", loworbit::project()),
        ("cogwhistle", cogwhistle::project()),
        ("tideway", tideway::project()),
        ("swarm", swarm::project()),
        ("glimmerwood2", glimmerwood2::project()),
        ("skerry", skerry::project()),
        ("skerry-bas", skerry::project_bas()),
        ("saltglass", saltglass::project()),
        ("rooms", rooms::project()),
    ];
    let mut report = String::new();
    for (name, p) in games {
        let Ok(m) = p.manifest() else { continue };
        let Ok(b) = p.build(&m) else {
            report += &format!("{name}: build failed\n");
            continue;
        };
        let funcs: std::collections::HashSet<String> = b.build.backend.funcs.iter().map(|f| f.symbol.clone()).collect();
        let total: u32 = sizes(&b.output.symbols, &|n| funcs.contains(n) || n.strip_suffix("__b").is_some_and(|f| funcs.contains(f))).iter().map(|s| s.0 as u32).sum();
        report += &format!("{name}: compiled C {total} bytes\n");
    }
    write("ra2_c_sizes.txt", &report);
}

/// Register allocation round 2: is Glimmerwood 2's attract-mode golden
/// (tests/glimmerwood2.rs `title_and_attract_pictures`: the picture 400
/// ticks into attract mode, 128K) changed by timing only? Builds before
/// (`M12B_BEFORE`, default `no-ra2`) and after (the compiler's own), runs
/// each 800 ticks into attract mode, and looks for each build's picture at
/// tick 400 among the other's frames (with the updates done by then).
/// Run without ZXC_NEXT_EXTRA. Writes M9_OUT/ra2_attract_picture.txt.
#[test]
#[ignore]
fn ra2_attract_picture() {
    use ferrite_games::front_end::{FE_ATTRACT, FE_TITLE, until_scene};
    assert!(std::env::var_os("ZXC_NEXT_EXTRA").is_none(), "run without ZXC_NEXT_EXTRA");
    let before = std::env::var("M12B_BEFORE").unwrap_or("no-ra2".into());
    let p = glimmerwood2::project();
    let golden = std::fs::read(ferrite_games::games_dir().join("glimmerwood2/tests/attract-128k.png")).unwrap();
    let mut runs = Vec::new();
    for extra in [before.as_str(), ""] {
        unsafe { std::env::set_var("ZXC_NEXT_EXTRA", extra) };
        let b = p.build(&p.manifest().unwrap()).unwrap_or_else(|e| panic!("{e}"));
        unsafe { std::env::remove_var("ZXC_NEXT_EXTRA") };
        let model = zx::Model::Spectrum128k;
        let mut m = zx::Machine::new(model);
        m.set_options(zx::Options { tape_sound: false, ..Default::default() });
        m.load_file("glimmer2.tap", b.output.file("glimmer2.tap").unwrap()).unwrap();
        let mut g = ferrite_games::harness::Game { m, symbols: b.output.symbols.clone(), model };
        let main = g.sym("_main");
        g.m.set_breakpoints(&[main]);
        for _ in 0..6000 {
            if g.m.run_frame().breakpoint {
                break;
            }
        }
        g.m.set_breakpoints(&[]);
        assert!(until_scene(&mut g, FE_TITLE, 60, 1500));
        assert!(until_scene(&mut g, FE_ATTRACT, 0, 8000));
        // (tick, updates, picture, screen memory) from the start of attract
        // mode, and the frame buffer at tick 400
        let mut frames = Vec::new();
        let mut fb = Vec::new();
        while g.word("scn_ticks") < 800 && frames.len() < 4000 {
            let t = g.word("scn_ticks");
            if t >= 400 && fb.is_empty() {
                fb = g.m.framebuffer().to_vec();
            }
            let mem: Vec<u8> = (0x4000u16..0x5B00).map(|a| g.m.peek(a)).collect();
            frames.push((t, g.word("fr_updates"), ferrite_games::harness::png(&g.m, 1), mem));
            g.m.run_frame();
        }
        runs.push((frames, fb, g.m.framebuffer_size()));
    }
    let shot = |r: &Vec<(u16, u16, Vec<u8>, Vec<u8>)>| r.iter().find(|f| f.0 >= 400).cloned().unwrap();
    let mut report = String::new();
    for (k, name) in ["before", "after"].iter().enumerate() {
        let s = shot(&runs[k].0);
        let other = &runs[1 - k].0;
        let found: Vec<String> = other.iter().filter(|f| f.2 == s.2).map(|f| format!("tick {} (updates {})", f.0, f.1)).collect();
        let same_mem: Vec<String> = other.iter().filter(|f| f.3 == s.3).map(|f| format!("tick {} (updates {})", f.0, f.1)).collect();
        report += &format!(
            "{name}: the picture at tick {} (updates {}) {} the golden; in the {} build at {}; its screen memory at {}\n",
            s.0,
            s.1,
            if s.2 == golden { "is" } else { "is not" },
            ["before", "after"][1 - k],
            if found.is_empty() { "no frame".to_string() } else { found.join(", ") },
            if same_mem.is_empty() { "no frame".to_string() } else { same_mem.join(", ") }
        );
    }
    // where the two frame buffers differ at tick 400
    let (w, _) = runs[0].2;
    let (mut n, mut x0, mut y0, mut x1, mut y1) = (0usize, usize::MAX, usize::MAX, 0usize, 0usize);
    for (i, (a, b)) in runs[0].1.iter().zip(&runs[1].1).enumerate() {
        if a != b {
            n += 1;
            let (x, y) = (i % w, i / w);
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
        }
    }
    report += &format!("frame buffers at tick 400 ({w} pixels wide): {n} pixels differ, x {x0}-{x1}, y {y0}-{y1}\n");
    // the screen memory at every update count both builds show at a frame
    let (mut eq, mut ne) = (0, 0);
    for f in &runs[0].0 {
        if let Some(g) = runs[1].0.iter().find(|g| g.1 == f.1) {
            if g.3 == f.3 { eq += 1 } else { ne += 1 }
        }
    }
    report += &format!("first frames with the same update count: screen memory equal at {eq}, different at {ne}\n");
    write("ra2_attract_picture.txt", &report);
}
