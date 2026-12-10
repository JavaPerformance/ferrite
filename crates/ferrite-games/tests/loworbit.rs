//! Low Orbit (games/loworbit), Kit's demo, on the emulated 48K and
//! 128K: a soak of the attract mode's game (the pilot plays, the same
//! game every time) at its rate (an update every 2 frames: 25 fps), no
//! overruns, the world scrolling round (the camera past the wrap),
//! raiders shot; the work an update takes; and a screenshot per machine (games/loworbit/tests/golden-*.png;
//! `FERRITE_UPDATE_SNAPSHOTS=1` rewrites them). Kit's whole loop is in
//! tests/front_end_demos.rs.

use ferrite_games::harness::{loop_costs, png, shots_dir, Game};
use ferrite_games::front_end::{until_scene, FE_ATTRACT};
use ferrite_games::loworbit;
use zx::{Machine, Model, Options};

fn build() -> zx_pack::BuildOutput {
    let p = loworbit::project();
    let m = p.manifest().unwrap();
    let b = p.build(&m).unwrap_or_else(|e| panic!("{e:?}"));
    eprintln!("{}\n{}", b.output.report, b.kit.as_ref().unwrap().report());
    b.output
}

fn boot(out: &zx_pack::BuildOutput, model: Model) -> Game {
    let mut m = Machine::new(model);
    m.set_options(Options { tape_sound: false, tape_fast_load: true, ..Default::default() });
    m.load_file("loworbit.tap", out.file("loworbit.tap").unwrap()).unwrap();
    let mut g = Game { m, symbols: out.symbols.clone(), model };
    let main = g.sym("_main");
    g.m.set_breakpoints(&[main]);
    for _ in 0..4000 {
        if g.m.run_frame().breakpoint {
            break;
        }
    }
    g.m.set_breakpoints(&[]);
    assert_eq!(g.m.cpu().pc, main, "{model:?}: Low Orbit did not start");
    g
}

#[test]
fn low_orbit_plays_at_its_rate_with_no_overruns() {
    let out = build();
    let update = std::env::var_os("FERRITE_UPDATE_SNAPSHOTS").is_some();
    let mut report = String::new();
    for model in [Model::Spectrum48k, Model::Spectrum128k] {
        let mut g = boot(&out, model);
        assert!(until_scene(&mut g, FE_ATTRACT, 0, 3000), "{model:?}: no attract mode");
        g.run(20);
        let (u0, f0, o0) = (g.word("fr_updates"), g.word("frames"), g.word("overruns"));
        let rate = g.peek("fr_rate").max(1) as u16;
        let (mut wrapped, mut last_cam, mut cam_min, mut cam_max) = (false, g.word("scl_x"), u16::MAX, 0u16);
        let frames = 3000;
        let (mut in_game, mut game_updates, mut last_u) = (0u32, 0u32, u0);
        for n in 0..frames {
            g.m.run_frame();
            let u = g.word("fr_updates");
            if g.peek("scn_now") == FE_ATTRACT {
                in_game += 1;
                game_updates += u.wrapping_sub(last_u) as u32;
            }
            last_u = u;
            let c = g.word("scl_x");
            if (c as i32 - last_cam as i32).abs() > 1024 {
                wrapped = true;
            }
            last_cam = c;
            cam_min = cam_min.min(c);
            cam_max = cam_max.max(c);
            if n == 600 {
                g.shot("loworbit-play");
                let shot = png(&g.m, 2);
                let golden = ferrite_games::games_dir().join("loworbit/tests").join(format!("golden-{}.png", model.id()));
                if update || !golden.exists() {
                    std::fs::create_dir_all(golden.parent().unwrap()).unwrap();
                    std::fs::write(&golden, &shot).unwrap();
                }
                assert!(std::fs::read(&golden).unwrap() == shot, "{model:?}: the picture differs from {}", golden.display());
            }
        }
        let (u1, f1, o1) = (g.word("fr_updates"), g.word("frames"), g.word("overruns"));
        let (updates, ticks, overruns) = (u1.wrapping_sub(u0), f1.wrapping_sub(f0), o1.wrapping_sub(o0));
        let mut work = loop_costs(&mut g, "fr_update", "fr_update.go", 3000);
        work.sort();
        let pct = |q: usize| work[(work.len() - 1) * q / 100];
        let line = format!(
            "{model:?}: {:.1} fps (rate {rate}): {game_updates} updates in {in_game} frames of play ({updates} in all {ticks}), {overruns} overruns; update work median {} T, 90% {} T, \
             most {} T (frame {} T); camera x {cam_min}..{cam_max}, wrapped {wrapped}; {} raiders shot, {} drains, {} pods alive; score {:02X}{:02X}{:02X}\n",
            50.0 / rate as f64,
            pct(50),
            pct(90),
            work[work.len() - 1],
            model.frame_tstates(),
            g.word("_kills"),
            g.word("_drains"),
            g.peek("_pods_alive"),
            g.m.peek(g.sym("_score")),
            g.m.peek(g.sym("_score") + 1),
            g.m.peek(g.sym("_score") + 2),
        );
        eprint!("{line}");
        report += &line;
        assert_eq!(overruns, 0, "{model:?}: overruns");
        assert!(game_updates * rate as u32 + rate as u32 >= in_game && in_game > 1000, "{model:?}: {game_updates} updates in {in_game} frames of play");
        assert!(g.word("_kills") > 0, "{model:?}: no raider shot");
        assert!(cam_max > cam_min + 256, "{model:?}: the camera stayed put");
    }
    std::fs::create_dir_all(shots_dir()).unwrap();
    std::fs::write(shots_dir().join("loworbit-report.txt"), &report).unwrap();
}

