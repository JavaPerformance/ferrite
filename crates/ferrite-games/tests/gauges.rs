//! Gauges (games/gauges), Kit 2's first demo, on the emulated 48K and
//! 128K: it keeps 50 fps (one main-loop update per frame, no overrun,
//! no task overrun), the frame times and each task's T-states, the
//! picture against golden screenshots, and on the 128K both screens
//! brought to the same picture by the scheduler's second-screen runs.
//!
//! `FERRITE_UPDATE_SNAPSHOTS=1` rewrites the golden screenshots
//! (games/gauges/tests/golden-*.png); every run also writes them, with a
//! report, to `harness::shots_dir()`.

use std::collections::BTreeMap;

use ferrite_games::gauges;
use ferrite_games::harness::{loop_costs, png, shots_dir, word, Game};
use zx::{Machine, Model};

fn build() -> zx_pack::BuildOutput {
    let p = gauges::project();
    let m = p.manifest().unwrap();
    p.build(&m).unwrap_or_else(|e| panic!("{e}")).output
}

/// Load the tape and run to the main loop.
fn boot(out: &zx_pack::BuildOutput, model: Model) -> Game {
    let mut m = Machine::new(model);
    m.set_options(zx::Options { tape_sound: false, ..Default::default() });
    m.load_file("gauges.tap", out.file("gauges.tap").unwrap()).unwrap();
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

/// T-states each task takes per call (CALL to RET included in the
/// task's, the CALL's 17 T not), over `frames` frames: name -> costs.
fn task_costs(g: &mut Game, frames: usize) -> BTreeMap<String, Vec<u32>> {
    let call = g.sym("fr_tasks.call");
    let back = call + 3;
    let len = g.model.frame_tstates() as u64;
    let names: BTreeMap<u16, String> = ["horizon", "dial_speed", "dial_alt", "dial_vs", "dial_head", "clock"]
        .iter()
        .map(|n| (g.sym(n), n.to_string()))
        .collect();
    g.m.set_breakpoints(&[call, back]);
    let mut out: BTreeMap<String, Vec<u32>> = BTreeMap::new();
    let mut open: Option<(String, u64)> = None;
    let mut n = 0;
    while n < frames {
        let st = g.m.run_frame();
        if !st.breakpoint {
            n += 1;
            continue;
        }
        let now = g.m.frame_count() * len + g.m.frame_tstate() as u64;
        if g.m.cpu().pc == call {
            let target = word(&g.m, call + 1);
            open = Some((names.get(&target).cloned().unwrap_or(format!("{target:04X}")), now));
        } else if let Some((name, t0)) = open.take() {
            out.entry(name).or_default().push((now - t0 - 17) as u32);
        }
    }
    g.m.set_breakpoints(&[]);
    out
}

/// The task table's overrun counts.
fn task_overruns(g: &Game) -> Vec<u8> {
    let tab = g.sym("FR_TASK_TAB");
    (0..6).map(|i| g.m.peek(tab + 10 * i + 6)).collect()
}

#[test]
fn fifty_fps_on_48k_and_128k() {
    let out = build();
    let mut report = String::new();
    for model in [Model::Spectrum48k, Model::Spectrum128k] {
        let mut g = boot(&out, model);
        let db_on = g.peek("db_on");
        assert_eq!(db_on, (model == Model::Spectrum128k) as u8, "{model:?}: double buffering");
        g.run(20);
        let (l0, f0, o0) = (g.word("loops"), g.word("frames"), g.word("overruns"));
        g.run(500);
        let (l1, f1, o1) = (g.word("loops"), g.word("frames"), g.word("overruns"));
        let (loops, frames) = (l1.wrapping_sub(l0), f1.wrapping_sub(f0));
        let overruns = task_overruns(&g);
        let spare = g.word("fr_spare");
        let costs = loop_costs(&mut g, "main", "main.go", 300);
        let worst = *costs.iter().max().unwrap();
        let avg = costs.iter().map(|c| *c as u64).sum::<u64>() / costs.len() as u64;
        let len = model.frame_tstates();
        let tasks = task_costs(&mut g, 200);
        report += &format!(
            "{model:?}: {loops} updates in {frames} frames, {} overruns, task overruns {overruns:?}; main loop {avg} T average, \
             {worst} T worst of {len} ({:.0} %); idle at the last wait {spare} spins x 35 T\n",
            o1.wrapping_sub(o0),
            worst as f64 * 100.0 / len as f64
        );
        for (name, c) in &tasks {
            let max = c.iter().max().unwrap();
            let min = c.iter().min().unwrap();
            let avg = c.iter().map(|x| *x as u64).sum::<u64>() / c.len() as u64;
            report += &format!("  {name:<11} {:>4} runs  {min:>6}..{max:<6} T  average {avg}\n", c.len());
        }
        eprintln!("{report}");
        assert!(loops + 1 >= frames && loops <= frames + 1, "{model:?}: {loops} updates in {frames} frames");
        assert_eq!(o1, o0, "{model:?}: main loop overruns");
        assert!(overruns.iter().all(|o| *o == 0), "{model:?}: task overruns {overruns:?}");
        assert!(worst < len - 2000, "{model:?}: worst frame {worst} T of {len}");
        assert!(task_overruns(&g).iter().all(|o| *o == 0), "{model:?}: task overruns {:?}", task_overruns(&g));
    }
    let dir = shots_dir();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("gauges-report.txt"), &report).unwrap();
}

/// Freeze the flight, let every task bring both screens up to date, and
/// compare the picture with the golden screenshot; on the 128K both
/// screens must be the same.
#[test]
fn golden_screens() {
    let out = build();
    let update = std::env::var_os("FERRITE_UPDATE_SNAPSHOTS").is_some();
    for model in [Model::Spectrum48k, Model::Spectrum128k] {
        let mut g = boot(&out, model);
        g.run(400);
        g.poke("frozen", 1);
        g.run(60);
        if model == Model::Spectrum128k {
            let (s0, s1) = (&g.m.ram_bank(5)[..6912], &g.m.ram_bank(7)[..6912]);
            let diff = s0.iter().zip(s1).filter(|(a, b)| a != b).count();
            assert_eq!(diff, 0, "128K: the two screens differ in {diff} bytes");
        }
        let shot = png(&g.m, 2);
        let name = format!("golden-{}.png", model.id());
        std::fs::create_dir_all(shots_dir()).unwrap();
        std::fs::write(shots_dir().join(format!("gauges-{}.png", model.id())), &shot).unwrap();
        let golden = ferrite_games::games_dir().join("gauges/tests").join(&name);
        if update || !golden.exists() {
            std::fs::create_dir_all(golden.parent().unwrap()).unwrap();
            std::fs::write(&golden, &shot).unwrap();
        }
        assert!(std::fs::read(&golden).unwrap() == shot, "{model:?}: the picture differs from {}", golden.display());
    }
}

/// Beam races on the 48K (one screen): writes that change the displayed
/// screen on the paper line the beam is drawing (zx's tear detector,
/// docs/studio/PERF.md). The dials are drawn where the beam is not:
/// the top two before the horizon, the bottom two after it (K3).
#[test]
fn no_beam_races_on_the_48k() {
    let out = build();
    let mut g = boot(&out, Model::Spectrum48k);
    g.run(20);
    g.m.set_perf(Some(zx::PerfConfig::default()));
    let (mut races, mut frames_with, mut lines) = (0u32, 0u32, vec![0u32; 192]);
    let frames = 1500;
    for _ in 0..frames {
        g.m.run_frame();
        for f in g.m.take_perf_frames() {
            races += f.races;
            frames_with += (f.races > 0) as u32;
            for (i, n) in f.race_lines.iter().enumerate() {
                lines[i] += *n as u32;
            }
        }
    }
    g.m.set_perf(None);
    let hit: Vec<String> = lines.iter().enumerate().filter(|(_, n)| **n > 0).map(|(i, n)| format!("{i}:{n}")).collect();
    let line = format!("Gauges 48K: {races} beam races in {frames_with} of {frames} frames; lines {}\n", hit.join(" "));
    eprint!("{line}");
    std::fs::create_dir_all(shots_dir()).unwrap();
    std::fs::write(shots_dir().join("gauges-races.txt"), &line).unwrap();
    assert!(races <= 10, "{line}");
}
