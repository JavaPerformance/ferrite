//! Swarm (games/swarm), Kit 3's demo, on the emulated 48K and 128K: it
//! keeps 50 fps in play (one update a frame: the Kit's fr_updates keep
//! pace with the frame counter), the frame budget it leaves (fr_spare),
//! its sprites half off every edge of the view while it plays, budding
//! (the twist), and screenshots in play. The attract mode plays itself
//! (no keys pressed), deterministically: Kit 5's front end (fe_run) shows
//! the title, then the hi-scores, then the pilot's game, the autoplay
//! game of before (the same seed); the measures are taken in it.
//!
//! `FERRITE_UPDATE_SNAPSHOTS=1` rewrites the golden screenshots
//! (games/swarm/tests/golden-*.png); every run also writes them, with a
//! report, to `harness::shots_dir()`.

use ferrite_games::harness::{loop_costs, png, shots_dir, word, Game};
use ferrite_games::kit5::{until_scene, FE_ATTRACT};
use ferrite_games::swarm;
use zx::{Machine, Model, Options};

fn build() -> zx_pack::BuildOutput {
    let p = swarm::project();
    let m = p.manifest().unwrap();
    let b = p.build(&m).unwrap_or_else(|e| panic!("{e:?}"));
    eprintln!("{}\n{}", b.output.report, b.kit.as_ref().unwrap().report());
    b.output
}

fn boot(out: &zx_pack::BuildOutput, model: Model) -> Game {
    let mut m = Machine::new(model);
    m.set_options(Options { tape_sound: false, ..Default::default() });
    m.load_file("swarm.tap", out.file("swarm.tap").unwrap()).unwrap();
    let mut g = Game { m, symbols: out.symbols.clone(), model };
    let main = g.sym("_main");
    g.m.set_breakpoints(&[main]);
    for _ in 0..3000 {
        if g.m.run_frame().breakpoint {
            break;
        }
    }
    g.m.set_breakpoints(&[]);
    assert_eq!(g.m.cpu().pc, main, "{model:?}: Swarm did not start");
    g
}

/// Which edges of the view (left, right, top, bottom) a shown Sprites 2
/// sprite straddles now.
fn edges(g: &Game) -> [bool; 4] {
    let (tab, xt, gfx) = (g.sym("SPR_TAB"), g.sym("SPR_XTAB"), g.sym("S_GFX"));
    let mut e = [false; 4];
    for slot in 0..8u16 {
        let flags = g.m.peek(tab + 32 * slot);
        if flags & 0x21 != 0x21 {
            continue;
        }
        let f = word(&g.m, tab + 32 * slot + gfx);
        let (w, h, hx, hy) = (g.m.peek(f + 16) & 0x7F, g.m.peek(f + 17), g.m.peek(f + 18), g.m.peek(f + 19));
        let width = 8 * (w as i32 - 1);
        let left = word(&g.m, xt + 32 * slot) as i16 as i32 - hx as i32;
        let top = word(&g.m, xt + 32 * slot + 2) as i16 as i32 - hy as i32;
        let across = |a: i32, n: i32, at: i32| a < at && a + n > at;
        e[0] |= across(left, width, 0);
        e[1] |= across(left, width, 256);
        e[2] |= across(top, h as i32, 8);
        e[3] |= across(top, h as i32, 192);
    }
    e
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

#[test]
fn swarm_plays_at_50fps_with_sprites_off_every_edge() {
    let out = build();
    let update = std::env::var_os("FERRITE_UPDATE_SNAPSHOTS").is_some();
    let mut report = String::new();
    for model in [Model::Spectrum48k, Model::Spectrum128k] {
        let mut g = boot(&out, model);
        assert!(until_scene(&mut g, FE_ATTRACT, 0, 3000), "{model:?}: no attract mode");
        g.run(50);
        assert_eq!(g.peek("db_on"), (model == Model::Spectrum128k) as u8, "{model:?}: double buffering");
        let (u0, f0) = (g.word("fr_updates"), g.word("frames"));
        // The picture: the goldens' moment of the game (made before Kit 5
        // at frame 750 of the autoplay, after its start-up), by the
        // pilot's updates now: the front end's pages do not move it.
        let shot_at = if model == Model::Spectrum48k { 739 } else { 728 };
        let len = model.frame_tstates();
        let frames = 3000;
        let (mut spare_min, mut spare_sum, mut samples, mut seen, mut hooked) = (u16::MAX, 0u64, 0u64, [0u32; 4], false);
        for n in 0..frames {
            g.m.run_frame();
            let s = g.word("fr_spare");
            if n < 10 {
                // (the first updates of a game: its start)
            } else if s != 0xFFFF {
                spare_min = spare_min.min(s);
                spare_sum += s as u64;
                samples += 1;

            } else {
                hooked = true;
            }
            for (k, on) in edges(&g).iter().enumerate() {
                seen[k] += *on as u32;
            }
            if g.word("scn_ticks") == shot_at {
                g.shot("swarm-play");
                let shot = png(&g.m, 2);
                let golden = ferrite_games::games_dir().join("swarm/tests").join(format!("golden-{}.png", model.id()));
                if update || !golden.exists() {
                    std::fs::create_dir_all(golden.parent().unwrap()).unwrap();
                    std::fs::write(&golden, &shot).unwrap();
                }
                assert!(std::fs::read(&golden).unwrap() == shot, "{model:?}: the picture differs from {}", golden.display());
            }
        }
        let (u1, f1) = (g.word("fr_updates"), g.word("frames"));
        let (updates, ticks) = (u1.wrapping_sub(u0), f1.wrapping_sub(f0));
        // fr_spare: the wait's spins (35 T each); $FFFF when the wait
        // runs an idle hook instead (the 48K's beeper music).
        let busy = if hooked {
            "the wait plays the beeper (no fr_spare)".to_string()
        } else {
            let busy_max = len as u64 - (spare_min as u64 * 35).min(len as u64);
            let busy_avg = len as u64 - (spare_sum * 35 / samples.max(1)).min(len as u64);
            format!(
                "main loop busy {busy_avg} T on average, {busy_max} T at most of {len} ({:.0} %), spare at least {} T",
                busy_max as f64 * 100.0 / len as f64,
                spare_min as u32 * 35
            )
        };
        let (u2, f2) = (g.word("fr_updates"), g.word("frames"));
        let mut work = loop_costs(&mut g, "fr_update", "fr_update.go", 6000);
        let (u3, f3) = (g.word("fr_updates"), g.word("frames"));
        let (more_updates, more_frames) = (u3.wrapping_sub(u2), f3.wrapping_sub(f2));
        work.sort();
        let pct = |q: usize| work[(work.len() - 1) * q / 100];
        let over = work.iter().filter(|&&w| w as usize > len as usize).count();
        let work_line = format!(
            "  main loop work per update (fr_update's wait to the next fr_update, 6000 more frames): median {} T, 90% {} T, 99% {} T, \
             most {} T; {over} of {} over a frame; {more_updates} updates in {more_frames} frames\n",
            pct(50),
            pct(90),
            pct(99),
            work[work.len() - 1],
            work.len()
        );
        // (200: the pilot's game is over 9258 updates in; then the title)
        let prof = profile(&mut g, 200);
        let mut top: Vec<String> = prof.iter().take(24).map(|(n, t)| format!("{n} {t:.0}")).collect();
        // The game's own C functions (`_name`), all together.
        let c_work: f64 = prof.iter().filter(|(n, _)| n.starts_with('_')).map(|(_, t)| t).sum();
        top.push(format!("(the C functions together {c_work:.0})"));
        let line = format!(
            "{model:?}: {updates} updates in {ticks} frames; {busy}; sprites across the left/right/top/bottom edge in {seen:?} \
             frames; score {:02X}{:02X}{:02X}, {} buds\n",
            g.m.peek(g.sym("_score")),
            g.m.peek(g.sym("_score") + 1),
            g.m.peek(g.sym("_score") + 2),
            g.word("_buds"),
        );
        let line = format!("{line}{work_line}  T a frame by routine (200 frames): {}\n", top.join(", "));
        eprint!("{line}");
        report += &line;
        assert!(updates + 1 >= ticks && updates <= ticks + 1, "{model:?}: {updates} updates in {ticks} frames: frames dropped");
        assert!(seen.iter().all(|&n| n > 0), "{model:?}: sprites across the edges (left, right, top, bottom) in {seen:?} frames");
        assert!(g.word("_buds") > 0, "{model:?}: no drone budded");
        assert!(
            more_updates + 1 >= more_frames && more_updates <= more_frames + 1,
            "{model:?}: {more_updates} updates in {more_frames} more frames: frames dropped (the most work in an update {} T)",
            work[work.len() - 1]
        );
    }
    std::fs::create_dir_all(shots_dir()).unwrap();
    std::fs::write(shots_dir().join("swarm-report.txt"), &report).unwrap();
}

