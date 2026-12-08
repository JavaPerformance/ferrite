//! Ferrite Vector (games/vector), Kit 2's wireframe demo, on the emulated
//! 48K (the shadow-buffer build, 16.7 fps) and 128K (the double-buffered
//! CLEAR build, 25 fps): the update rate holds (no overrun) with the
//! T-states each update takes; the flight against golden screenshots;
//! and two set scenes, one for clipping (a ship through the near plane,
//! ships across the view's edges) and one for culling (behind, outside
//! the view cone, far away: a dot), each against a golden screenshot and
//! against the reference renderer (zx_gfx::wire) for the view's 128 rows,
//! byte for byte.
//!
//! `FERRITE_UPDATE_SNAPSHOTS=1` rewrites the golden screenshots
//! (games/vector/tests/*.png); every run also writes them, with a report,
//! to `harness::shots_dir()`.

use ferrite_games::harness::{loop_costs, png, shots_dir, word, Game};
use ferrite_games::vector;
use zx::{Machine, Model};
use zx_gfx::model::Object;
use zx_gfx::wire::{self, Inst, Wire};

fn build(p: ferrite_games::project::Project) -> zx_pack::BuildOutput {
    let m = p.manifest().unwrap();
    p.build(&m).unwrap_or_else(|e| panic!("{e}")).output
}

/// The build for a machine: SHADOW on the 48K, CLEAR on the 128K.
fn build_for(model: Model) -> zx_pack::BuildOutput {
    if model == Model::Spectrum48k { build(vector::project()) } else { build(vector::project_128()) }
}

/// The autopilot's flight for `frames` after 20: (updates, frames,
/// overruns, average and worst T-states of an update over 600 frames).
fn flight(g: &mut Game, frames: usize) -> (u32, u32, u32, u64, u32) {
    g.run(20);
    let (l0, f0, o0) = (g.word("loops"), g.word("frames"), g.word("overruns"));
    g.run(frames);
    let (l1, f1, o1) = (g.word("loops"), g.word("frames"), g.word("overruns"));
    let costs = loop_costs(g, "main", "main.go", 600);
    let worst = *costs.iter().max().unwrap();
    let avg = costs.iter().map(|c| *c as u64).sum::<u64>() / costs.len() as u64;
    (l1.wrapping_sub(l0) as u32, f1.wrapping_sub(f0) as u32, o1.wrapping_sub(o0) as u32, avg, worst)
}

/// The choices: each erase mode's machine at each rate with one to three
/// ships, per-object update rates off and on, the 128K also with the
/// mothership and planet; 1,500 frames each. A report
/// (vector-options.txt), not a check.
#[test]
fn options_report() {
    let mut cases = Vec::new();
    for (erase, model, rates) in [(3u8, Model::Spectrum48k, [3u8, 4]), (0, Model::Spectrum128k, [2, 3])] {
        for rate in rates {
            for ships in 1..=3u8 {
                for extras in [false, true] {
                    if extras && erase == 3 {
                        continue;
                    }
                    for on in [false, true] {
                        cases.push((vector::Config { erase, rate, ships, rates: on, extras }, model));
                    }
                }
            }
        }
    }
    let rows: Vec<String> = std::thread::scope(|s| {
        let hs: Vec<_> = cases
            .chunks(cases.len().div_ceil(8))
            .map(|chunk| {
                s.spawn(move || {
                    chunk
                        .iter()
                        .map(|(c, model)| {
                            let out = build(vector::project_with(*c));
                            let mut g = boot(&out, *model);
                            let (loops, frames, overruns, avg, worst) = flight(&mut g, 1500);
                            format!(
                                "| {} | {}{} | {} | {} | {:.1} | {overruns} | {avg} | {worst} | {} |",
                                if c.erase == 3 { "48K SHADOW" } else { "128K CLEAR" },
                                c.ships,
                                if c.extras { " + mothership, planet" } else { "" },
                                c.rate,
                                if c.rates { "on" } else { "off" },
                                50.0 * loops as f64 / frames as f64,
                                c.rate as u32 * model.frame_tstates()
                            )
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        hs.into_iter().flat_map(|h| h.join().unwrap()).collect()
    });
    let report = format!("| Build | Ships | RATE | per-object rates | fps | overruns | average T | worst T | budget T |\n|---|---|---|---|---|---|---|---|---|\n{}\n", rows.join("\n"));
    eprintln!("{report}");
    std::fs::create_dir_all(shots_dir()).unwrap();
    std::fs::write(shots_dir().join("vector-options.txt"), &report).unwrap();
}

fn boot(out: &zx_pack::BuildOutput, model: Model) -> Game {
    let mut m = Machine::new(model);
    m.set_options(zx::Options { tape_sound: false, ..Default::default() });
    m.load_file("vector.tap", out.file("vector.tap").unwrap()).unwrap();
    let mut g = Game { m, symbols: out.symbols.clone(), model };
    let main = g.sym("main");
    g.m.set_breakpoints(&[main]);
    for _ in 0..3000 {
        if g.m.run_frame().breakpoint {
            break;
        }
    }
    g.m.set_breakpoints(&[]);
    assert_eq!(g.m.cpu().pc, main, "{model:?}: main not reached");
    g
}

/// Run on to the start of an update (`main`): the last update's
/// drawing is finished, on both screens of the 128K.
fn to_main(g: &mut Game) {
    let main = g.sym("main");
    g.m.set_breakpoints(&[main]);
    for _ in 0..50 {
        if g.m.run_frame().breakpoint {
            break;
        }
    }
    g.m.set_breakpoints(&[]);
    assert_eq!(g.m.cpu().pc, main, "main not reached");
}

fn save_golden(name: &str, shot: &[u8]) {
    let update = std::env::var_os("FERRITE_UPDATE_SNAPSHOTS").is_some();
    std::fs::create_dir_all(shots_dir()).unwrap();
    std::fs::write(shots_dir().join(format!("vector-{name}")), shot).unwrap();
    let golden = ferrite_games::games_dir().join("vector/tests").join(name);
    if update || !golden.exists() {
        std::fs::create_dir_all(golden.parent().unwrap()).unwrap();
        std::fs::write(&golden, shot).unwrap();
    }
    assert!(std::fs::read(&golden).unwrap() == shot, "the picture differs from {}", golden.display());
}

/// The default builds' update rates over 1,500 frames of the autopilot's
/// flight, per-object update rates on and off: the 48K (SHADOW, two
/// ships, RATE 4: 12.5 fps at most), the 128K (CLEAR, three ships, RATE
/// 3: 16.7 fps at most) and the 128K with the mothership and the planet
/// (EXTRAS_128), each at least the
/// floor measured at K2.5 less a margin (a regression guard: neither is free of overruns;
/// see docs/kit2/PROGRESS.md), with the T-states an update takes.
#[test]
fn frame_rates() {
    let cases = [
        (Model::Spectrum48k, vector::SHADOW, true, 12.0),
        (Model::Spectrum48k, vector::SHADOW, false, 12.0),
        (Model::Spectrum128k, vector::CLEAR_128, true, 15.0),
        (Model::Spectrum128k, vector::CLEAR_128, false, 14.5),
        (Model::Spectrum128k, vector::EXTRAS_128, true, 11.6),
        (Model::Spectrum128k, vector::EXTRAS_128, false, 10.7),
    ];
    let results: Vec<(String, f64, f64)> = std::thread::scope(|s| {
        let hs: Vec<_> = cases
            .iter()
            .map(|&(model, c, on, floor)| {
                s.spawn(move || {
                    let out = if c.extras { build(vector::project_with(c)) } else { build_for(model) };
                    let mut g = boot(&out, model);
                    g.poke("rates", on as u8);
                    assert_eq!(g.peek("fr_rate"), c.rate, "{model:?}: rate");
                    assert_eq!(g.peek("db_on"), (model == Model::Spectrum128k) as u8, "{model:?}: double buffering");
                    let (loops, frames, overruns, avg, worst) = flight(&mut g, 1500);
                    let fps = 50.0 * loops as f64 / frames as f64;
                    let budget = c.rate as u32 * model.frame_tstates();
                    let r = format!(
                        "{model:?} ({}, {} ships{}, RATE {}, per-object rates {}): {loops} updates in {frames} frames ({fps:.1} fps), {overruns} overruns; an update {avg} T average, {worst} T worst of {budget}\n",
                        if c.erase == 3 { "SHADOW" } else { "CLEAR, double buffered" },
                        c.ships,
                        if c.extras { " + mothership, planet" } else { "" },
                        c.rate,
                        if on { "on" } else { "off" },
                    );
                    (r, fps, floor)
                })
            })
            .collect();
        hs.into_iter().map(|h| h.join().unwrap()).collect()
    });
    let report: String = results.iter().map(|r| r.0.clone()).collect();
    eprintln!("{report}");
    std::fs::create_dir_all(shots_dir()).unwrap();
    std::fs::write(shots_dir().join("vector-report.txt"), &report).unwrap();
    for (r, fps, floor) in results {
        assert!(fps >= floor, "below {floor} fps: {r}");
    }
}

/// K2.5's per-object update rates off and on, with the autopilot rolling
/// (the camera's roll turns every outline: short periods) and calm (no
/// roll: the mothership, the planet and small ships redrawn from their
/// slots): a report (vector-rates.txt), not a check.
#[test]
fn rates_report() {
    std::fs::create_dir_all(shots_dir()).unwrap();
    let mut cases = Vec::new();
    for (model, c) in [(Model::Spectrum48k, vector::SHADOW), (Model::Spectrum128k, vector::CLEAR_128), (Model::Spectrum128k, vector::EXTRAS_128)] {
        for calm in [false, true] {
            for on in [false, true] {
                cases.push((model, c, calm, on));
            }
        }
    }
    let rows: Vec<String> = std::thread::scope(|s| {
        let hs: Vec<_> = cases
            .chunks(cases.len().div_ceil(8))
            .map(|chunk| {
                s.spawn(move || {
                    chunk
                        .iter()
                        .map(|&(model, c, calm, on)| {
                            let mut g = boot(&build(vector::project_with(c)), model);
                            g.poke("rates", on as u8);
                            g.poke("calm", calm as u8);
                            let (loops, frames, overruns, avg, worst) = flight(&mut g, 1500);
                            if c.extras && on && !calm {
                                std::fs::write(shots_dir().join("vector-extras-128k.png"), png(&g.m, 2)).unwrap();
                            }
                            format!(
                                "| {} | {}{} | {} | {} | {} | {:.1} | {overruns} | {avg} | {worst} |",
                                if c.erase == 3 { "48K SHADOW" } else { "128K CLEAR" },
                                c.ships,
                                if c.extras { " + mothership, planet" } else { "" },
                                c.rate,
                                if calm { "calm" } else { "rolling" },
                                if on { "on" } else { "off" },
                                50.0 * loops as f64 / frames as f64
                            )
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        hs.into_iter().flat_map(|h| h.join().unwrap()).collect()
    });
    let report = format!("| Build | Ships | RATE | autopilot | per-object rates | fps | overruns | average T | worst T |\n|---|---|---|---|---|---|---|---|---|\n{}\n", rows.join("\n"));
    eprintln!("{report}");
    std::fs::create_dir_all(shots_dir()).unwrap();
    std::fs::write(shots_dir().join("vector-rates.txt"), &report).unwrap();
}

/// The autopilot's flight after FLIGHT_FRAMES frames (or
/// VECTOR_FRAMES), frozen until both screens agree.
const FLIGHT_FRAMES: usize = 600;

#[test]
fn golden_flight() {
    let frames = std::env::var("VECTOR_FRAMES").ok().and_then(|v| v.parse().ok()).unwrap_or(FLIGHT_FRAMES);
    for model in [Model::Spectrum48k, Model::Spectrum128k] {
        let out = build_for(model);
        let mut g = boot(&out, model);
        g.run(frames);
        g.poke("frozen", 1);
        g.run(40);
        to_main(&mut g);
        if model == Model::Spectrum128k {
            let (s0, s1) = (&g.m.ram_bank(5)[..6912], &g.m.ram_bank(7)[..6912]);
            let diff = s0.iter().zip(s1).filter(|(a, b)| a != b).count();
            assert!(diff < 64, "128K: the two screens differ in {diff} bytes (only stars may)");
        }
        if frames != FLIGHT_FRAMES {
            std::fs::create_dir_all(shots_dir()).unwrap();
            std::fs::write(shots_dir().join(format!("vector-flight-{}-{frames}.png", model.id())), png(&g.m, 2)).unwrap();
            continue;
        }
        save_golden(&format!("flight-{}.png", model.id()), &png(&g.m, 2));
    }
}

/// Instances as w3_draw sees them, from the machine's memory.
fn inst_at(m: &Machine, at: u16) -> (u16, Inst) {
    let b: Vec<u8> = (0..32).map(|i| m.peek(at + i)).collect();
    (word(m, at), Inst::from_bytes(&b))
}

fn object_at(m: &Machine, at: u16) -> Object {
    let b: Vec<u8> = (0..400).map(|i| m.peek(at.wrapping_add(i))).collect();
    Object::from_bytes(&b).unwrap()
}

/// A set scene (the build with three ships): the camera at the origin
/// looking along +z, the ships placed, nothing moving and no stars; the
/// view after a few updates against the reference renderer and a golden
/// screenshot.
fn scene(model: Model, name: &str, ships: [([i16; 3], (u8, u8, u8)); 3]) {
    let c = if model == Model::Spectrum48k { vector::SHADOW } else { vector::CLEAR_128 };
    // Full draws only (the cached redraws: tests/wire.rs), no extras.
    let out = build(vector::project_with(vector::Config { ships: 3, rates: false, extras: false, ..c }));
    let mut g = boot(&out, model);
    g.poke("frozen", 1);
    g.poke("nostars", 1);
    let insts = g.sym("INSTS");
    let cam = Inst::at([0, 0, 0]);
    let objs = ["m_kestrel", "m_quill", "m_tortoise"].map(|n| g.sym(n));
    for (k, b) in cam.to_bytes(0).iter().enumerate() {
        g.m.poke(insts + k as u16, *b);
    }
    for (i, (pos, (y, p, r))) in ships.iter().enumerate() {
        let mut s = Inst::at(*pos);
        s.axes = wire::matrix(*y, *p, *r);
        for (k, b) in s.to_bytes(objs[i]).iter().enumerate() {
            g.m.poke(insts + 32 * (i as u16 + 1) + k as u16, *b);
        }
    }
    g.run(40); // several updates: both screens (128K) drawn
    to_main(&mut g);
    // The reference: the same instances, the view's rows.
    let mut w = Wire::new([0, 0, 255, 127]);
    let (_, c) = inst_at(&g.m, insts);
    w.camera(&c);
    let mut buf = vec![0u8; 6144];
    let mut stats = Vec::new();
    for i in 1..4u16 {
        let (obj, inst) = inst_at(&g.m, insts + 32 * i);
        stats.push(w.draw(&object_at(&g.m, obj), &inst, &mut buf));
    }
    let screen: Vec<u8> = (0..4096u16).map(|i| g.m.peek(0x4000 + i)).collect();
    let diff = (0..4096).filter(|&i| screen[i] != buf[i]).count();
    assert_eq!(diff, 0, "{model:?} {name}: the view differs from the reference in {diff} bytes ({stats:?})");
    if model == Model::Spectrum128k {
        let s1 = &g.m.ram_bank(7)[..4096];
        assert_eq!(&screen[..], s1, "128K {name}: both screens");
    }
    eprintln!("{model:?} {name}: {stats:?}");
    save_golden(&format!("{name}-{}.png", model.id()), &png(&g.m, 2));
}

#[test]
fn clipping_scene() {
    for model in [Model::Spectrum48k, Model::Spectrum128k] {
        // The Kestrel through the near plane, the Quill across the left
        // edge, the Tortoise across the top.
        scene(model, "clipping", [([40, -30, 260], (20, 230, 10)), ([-900, 100, 1200], (70, 10, 40)), ([300, 520, 1400], (150, 20, 0))]);
    }
}

#[test]
fn culling_scene() {
    for model in [Model::Spectrum48k, Model::Spectrum128k] {
        // The Kestrel behind the camera, the Quill outside the view cone
        // (beside), the Tortoise far away (a few pixels: Vector's ships
        // are never dots within w3_draw's 16,383 units).
        scene(model, "culling", [([0, 0, -2000], (0, 0, 0)), ([3000, 0, 1000], (64, 0, 0)), ([-1500, 900, 16000], (30, 0, 0))]);
    }
}

/// Where an update's time goes (local labels too), on the 48K and the
/// 128K, with the T-states contention added (zx's frame usage): a
/// report (vector-profile.txt), not a check.
#[test]
fn profile_report() {
    let mut all = String::new();
    for model in [Model::Spectrum48k, Model::Spectrum128k] {
        all += &profile_one(model);
    }
    eprintln!("{all}");
    std::fs::create_dir_all(shots_dir()).unwrap();
    std::fs::write(shots_dir().join("vector-profile.txt"), &all).unwrap();
}

fn profile_one(model: Model) -> String {
    let out = build_for(model);
    let mut g = boot(&out, model);
    g.run(50);
    let frames = 300;
    let (l0, code_end) = (g.word("loops"), g.sym("code_end"));
    g.m.set_profiling(true);
    g.m.reset_profile();
    g.m.set_frame_usage(true);
    let (mut busy, mut cont) = (0u64, 0u64);
    for _ in 0..frames {
        g.m.run_frame();
        let u = g.m.frame_usage().unwrap();
        busy += u.busy as u64;
        cont += u.contention as u64;
    }
    g.m.set_frame_usage(false);
    let updates = g.word("loops").wrapping_sub(l0).max(1) as u64;
    let prof = g.m.profile().unwrap().to_vec();
    g.m.set_profiling(false);
    let mut labels: Vec<(u16, &str)> = out.symbols.iter().filter(|(n, a)| *a >= 0x8000 && *a < code_end && !n.starts_with('_')).map(|(n, a)| (*a, n.as_str())).collect();
    labels.sort();
    labels.dedup_by_key(|l| l.0);
    let mut acc: std::collections::BTreeMap<&str, u64> = Default::default();
    for (pc, &t) in prof.iter().enumerate() {
        if t == 0 || !(0x8000..code_end as usize).contains(&pc) {
            continue;
        }
        let i = labels.partition_point(|(a, _)| *a as usize <= pc);
        if i > 0 {
            *acc.entry(labels[i - 1].1).or_default() += t as u64;
        }
    }
    let mut v: Vec<(&str, u64)> = acc.into_iter().collect();
    v.sort_by_key(|x| std::cmp::Reverse(x.1));
    let total: u64 = v.iter().map(|x| x.1).sum();
    let mut r = format!(
        "{model:?}: {} T a frame in the program, {updates} updates in {frames} frames; busy {} T a frame, of which contention {} T ({:.1} %); code ends at {code_end:04X}\n",
        total / frames as u64,
        busy / frames as u64,
        cont / frames as u64,
        cont as f64 * 100.0 / busy.max(1) as f64
    );
    let mut glob: std::collections::BTreeMap<&str, u64> = Default::default();
    for (n, t) in &v {
        *glob.entry(n.split('.').next().unwrap()).or_default() += t;
    }
    let mut gv: Vec<_> = glob.into_iter().collect();
    gv.sort_by_key(|x| std::cmp::Reverse(x.1));
    for (n, t) in gv.iter().take(25) {
        r += &format!("  {n:<28} {:>8} T/frame  {:>5.1} %\n", t / frames as u64, *t as f64 * 100.0 / total as f64);
    }
    r += "  ----\n";
    for (n, t) in v.iter().take(60) {
        r += &format!("  {n:<28} {:>8} T/frame  {:>5.1} %\n", t / frames as u64, *t as f64 * 100.0 / total as f64);
    }
    r
}

/// games/vector/gen/models.asm (for builds outside ferrite_games::vector,
/// such as the studio's) is make_model's output for models/*.toml:
/// `FERRITE_UPDATE_SNAPSHOTS=1` rewrites it.
#[test]
fn generated_models_are_current() {
    let want = vector::models_asm().unwrap();
    let path = ferrite_games::games_dir().join("vector/gen/models.asm");
    if std::env::var_os("FERRITE_UPDATE_SNAPSHOTS").is_some() || !path.exists() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, &want).unwrap();
    }
    assert!(std::fs::read_to_string(&path).unwrap() == want, "{} is stale: FERRITE_UPDATE_SNAPSHOTS=1", path.display());
    for (name, obj, rep) in vector::models().unwrap() {
        assert!(rep.convex && rep.warnings.is_empty(), "{name}: {rep:?}");
        assert!(obj.verts.len() <= 14 && obj.faces.len() <= 18, "{name}");
    }
}
