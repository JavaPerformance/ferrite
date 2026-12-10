//! Cogwhistle (games/cogwhistle): Kit's demo, an isometric game in C
//! on the Kit's isometric rooms (iso.asm), 48K and 128K. Its generated
//! sources are current in games/cogwhistle/gen (the studio builds from
//! them); it builds from the disk; its rooms pass the studio's checks;
//! a soak (keys held at random, game after game) runs at its rate (an
//! update every 4 frames: 12.5 fps) with no overruns, through all four
//! rooms; the robot playtester (zx-playtest) finds no crash, hang,
//! stack leak or write into code; golden screenshots
//! (`FERRITE_UPDATE_SNAPSHOTS=1` rewrites them); screenshots in
//! `harness::shots_dir()`.

use ferrite_games::cogwhistle;
use ferrite_games::harness::{loop_costs, png, shots_dir, Game};
use ferrite_games::front_end::{until_scene, FE_ATTRACT, FE_PLAY, FE_TITLE};
use zx::{Key, Machine, Model, Options};

fn build_full() -> zxc::project::ProjectBuild {
    let p = cogwhistle::project();
    let m = p.manifest().unwrap();
    let b = p.build(&m).unwrap_or_else(|e| panic!("{e}"));
    eprintln!("{}\n{}", b.output.report, b.kit.as_ref().unwrap().report());
    b
}

fn boot(out: &zx_pack::BuildOutput, model: Model) -> Game {
    let mut m = Machine::new(model);
    m.set_options(Options { tape_sound: false, tape_fast_load: true, ..Default::default() });
    m.load_file("cogwhistle.tap", out.file("cogwhistle.tap").unwrap()).unwrap();
    let mut g = Game { m, symbols: out.symbols.clone(), model };
    let main = g.sym("_main");
    g.m.set_breakpoints(&[main]);
    for _ in 0..4000 {
        if g.m.run_frame().breakpoint {
            break;
        }
    }
    g.m.set_breakpoints(&[]);
    assert_eq!(g.m.cpu().pc, main, "Cogwhistle did not start");
    g
}

#[test]
fn generated_sources_are_current() {
    let changed = cogwhistle::write_gen();
    assert!(changed.is_empty(), "games/cogwhistle/gen was out of date (now rewritten): {changed:?}");
}

/// The studio's Build & Run builds the folder as it is on the disk.
#[test]
fn builds_from_its_files_on_disk() {
    let disk = ferrite_games::Project::new(ferrite_games::games_dir().join("cogwhistle"));
    let m = disk.manifest().unwrap();
    let b = disk.build(&m).unwrap_or_else(|e| panic!("{e}"));
    let tap = b.output.file("cogwhistle.tap").unwrap().to_vec();
    assert_eq!(Some(&tap[..]), build_full().output.file("cogwhistle.tap"), "the disk's gen/ differs from the asset");
}

/// The rooms pass the studio's checks (no interpenetrating boxes, no
/// list overflow, everything on the play area), and their costs.
#[test]
fn rooms_pass_the_studio_checks() {
    let d = cogwhistle::doc();
    let it = cogwhistle::tower();
    assert_eq!(it.rooms.len(), 4);
    let errs: Vec<_> = zx_assets::iso::room::checks(&d, &it).into_iter().filter(|c| c.error).collect();
    assert!(errs.is_empty(), "{errs:#?}");
    for r in 0..4 {
        let (room, update) = zx_assets::iso::room::costs(&d, &it, r);
        eprintln!("{}: iso_room about {room} T, an update moving everything about {update} T", it.rooms[r].name);
    }
}

fn tap(g: &mut Game, k: Key) {
    g.press(&[k], 8);
    g.run(8);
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

fn force(g: &mut Game, bits: u8) {
    let at = g.sym("in_force");
    g.m.poke(at, bits);
}

/// A soak: the pilot plays (walks a while one way, then another, jumps
/// now and then), game after game, on `model`, `frames` frames.
/// Returns the report line; asserts no overruns.
fn soak(model: Model, frames: usize) -> String {
    let b = build_full();
    let mut g = boot(&b.output, model);
    play_start(&mut g, true);
    g.run(50);
    let (u0, f0, o0) = (g.word("fr_updates"), g.word("frames"), g.word("overruns"));
    let mut work: Vec<u32> = Vec::new();
    let tag = if model == Model::Spectrum48k { "48k" } else { "128k" };
    let mut seen = [false; 4];
    for n in 0..frames / 500 {
        let mut w = loop_costs(&mut g, "fr_update", "fr_update.go", 500);
        work.append(&mut w);
        seen[g.peek("_cw_room") as usize & 3] = true;
        if n % 3 == 0 {
            g.shot(&format!("cogwhistle-soak-{tag}-{:02}", n / 3));
        }
    }
    let (u1, f1, o1) = (g.word("fr_updates"), g.word("frames"), g.word("overruns"));
    let (updates, ticks, overruns) = (u1.wrapping_sub(u0), f1.wrapping_sub(f0), o1.wrapping_sub(o0));
    work.sort();
    // (an update that entered a room drew it whole: about 1.1 M T, with the
    // clock restarted after it; the rest are play)
    let play_most = work.iter().filter(|&&w| w < 600_000).max().copied().unwrap_or(0);
    let pct = |q: usize| work[(work.len() - 1) * q / 100];
    let line = format!(
        "{model:?}: {updates} updates in {ticks} frames ({:.1} fps), {overruns} overruns; update work median {} T, 90% {} T, most in play {play_most} T, most (a room entered) {} T (budget {} T); \
         {} games, {} rooms entered, {} keys lost, {} pushes; rooms seen at the samples {seen:?}",
        updates as f64 * 50.0 / ticks.max(1) as f64,
        pct(50),
        pct(90),
        work[work.len() - 1],
        4 * model.frame_tstates() as u32,
        g.word("_cw_games"),
        g.word("_cw_rooms_entered"),
        g.word("_cw_deaths"),
        g.word("_cw_pushes"),
    );
    eprintln!("{line}");
    assert_eq!(overruns, 0, "{line}");
    assert!(g.word("_cw_rooms_entered") > 0, "the pilot never left the landing: {line}");
    line
}

#[test]
fn cogwhistle_soak_48k_and_128k() {
    let a = soak(Model::Spectrum48k, 15000);
    let b = soak(Model::Spectrum128k, 6000);
    std::fs::create_dir_all(shots_dir()).unwrap();
    std::fs::write(shots_dir().join("cogwhistle-report.txt"), format!("{a}\n{b}\n")).unwrap();
}

#[test]
fn cogwhistle_robot_playtest() {
    use zx_playtest::policy::Policy;
    use zx_playtest::session::{play, Config};
    let b = build_full();
    let tap = b.output.file("cogwhistle.tap").unwrap().to_vec();
    let t = zx_playtest::target::Target::build("Cogwhistle", "cogwhistle.tap", tap, b.output.symbols.clone(), b.build.image());
    let cfg = Config { runs: 2, minutes: 1.0, machines: vec![Model::Spectrum48k, Model::Spectrum128k], policies: Policy::ALL.to_vec(), seed: 0xC06, threads: 8, examples: 1 };
    let out = shots_dir().join("cogwhistle-playtest");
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
    let golden = ferrite_games::games_dir().join("cogwhistle/tests").join(name);
    if update || !golden.exists() {
        std::fs::create_dir_all(golden.parent().unwrap()).unwrap();
        std::fs::write(&golden, shot).unwrap();
    }
    assert!(std::fs::read(&golden).unwrap() == shot, "the picture differs from {}", golden.display());
}

/// Golden screenshots on the 48K: the title page, the landing at the
/// start, and after a scripted walk: along x into the left front
/// doorway's column, then out through it into the crate yard.
#[test]
fn cogwhistle_goldens() {
    let b = build_full();
    let mut g = boot(&b.output, Model::Spectrum48k);
    assert!(until_scene(&mut g, FE_TITLE, 10, 3000), "no title");
    golden("title-48k.png", &png(&g.m, 1));
    g.shot("cogwhistle-title");
    play_start(&mut g, false);
    g.run(30);
    golden("landing-48k.png", &png(&g.m, 1));
    g.shot("cogwhistle-landing");
    assert_eq!(g.peek("_cw_room"), 0);
    // +x 16 units: the porter's middle in the doorway's column (x 60-71)
    force(&mut g, 1);
    g.run(32);
    force(&mut g, 4);
    let mut n = 0;
    while g.peek("_cw_room") == 0 && n < 600 {
        g.run(4);
        n += 4;
    }
    force(&mut g, 0);
    g.run(20);
    g.shot("cogwhistle-yard");
    assert_eq!((g.peek("_cw_room"), g.word("_cw_deaths")), (2, 0), "not through the doorway");
    golden("yard-48k.png", &png(&g.m, 1));
}

/// The busiest room on the 48K: the clock cellar, started there (the
/// tests' cw_start_room), the porter walking into the crate and pushing
/// it to the wall while the three mites patrol and the cog turns: six
/// objects moving in an update. Every update's work, against the budget
/// of 4 frames (12.5 fps).
#[test]
fn cogwhistle_six_movers_in_the_cellar() {
    let b = build_full();
    for model in [Model::Spectrum48k, Model::Spectrum128k] {
        let mut g = boot(&b.output, model);
        assert!(until_scene(&mut g, FE_TITLE, 2, 3000), "no title");
        let at = g.sym("_cw_start_room");
        g.m.poke(at, 3);
        play_start(&mut g, false);
        g.run(20);
        assert_eq!(g.peek("_cw_room"), 3);
        let o0 = g.word("overruns");
        // along x past the pillar, down (+y) to the crate's row, then
        // along x into it and on to the wall
        force(&mut g, 1);
        let mut work = loop_costs(&mut g, "fr_update", "fr_update.go", 84);
        force(&mut g, 4);
        work.extend(loop_costs(&mut g, "fr_update", "fr_update.go", 60));
        force(&mut g, 1);
        work.extend(loop_costs(&mut g, "fr_update", "fr_update.go", 160));
        force(&mut g, 0);
        let pushes = g.word("_cw_pushes");
        let overruns = g.word("overruns").wrapping_sub(o0);
        g.shot(&format!("cogwhistle-cellar-{}", if model == Model::Spectrum48k { "48k" } else { "128k" }));
        let budget = 4 * model.frame_tstates() as u32;
        let play: Vec<u32> = work.iter().copied().filter(|&w| w < 600_000).collect();
        let most = *play.iter().max().unwrap();
        let line = format!(
            "{model:?} cellar: {} updates, {} pushes, {} keys lost, {overruns} overruns; update work mean {} T, most {most} T ({:.0}% of {budget} T)",
            play.len(),
            pushes,
            g.word("_cw_deaths"),
            play.iter().map(|&w| w as u64).sum::<u64>() / play.len() as u64,
            100.0 * most as f64 / budget as f64
        );
        eprintln!("{line}");
        std::fs::create_dir_all(shots_dir()).unwrap();
        std::fs::write(shots_dir().join(format!("cogwhistle-cellar-{model:?}.txt")), &line).unwrap();
        assert!(pushes > 0, "{line}");
        assert_eq!(overruns, 0, "{line}");
    }
}

/// The attract mode: left at the title, the front end plays a game by
/// the pilot (the last game played once there is one).
#[test]
fn cogwhistle_attract_mode_plays() {
    let b = build_full();
    let mut g = boot(&b.output, Model::Spectrum48k);
    assert!(until_scene(&mut g, FE_ATTRACT, 0, 6000), "no attract mode");
    let u0 = g.word("fr_updates");
    g.run(400);
    assert!(g.word("fr_updates").wrapping_sub(u0) > 80, "the attract game does not run");
    g.shot("cogwhistle-attract");
}
