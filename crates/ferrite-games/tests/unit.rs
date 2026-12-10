//! The Z80 unit tests in games/kit/tests/kit.toml (run against the kit
//! demo), games/kit/tests/kit_support.toml (Kit's modules, run against
//! Gauges), games/kit/tests/sprite_actors.toml (Kit's, run against Swarm),
//! games/kit/tests/tile_maps.toml (Kit's, run against Rooms) and
//! games/showcase/tests/*.toml (Glimmerwood), through zx-unit:
//! the same runner as the Project tab, `ferrite --test-project` and the AI
//! designer's run_tests. The generated assets (`gen/...`) are served from
//! memory, as the builds here do.
//!
//! `FERRITE_UPDATE_SNAPSHOTS=1 cargo test -p ferrite-games --test unit`
//! rewrites the PNG snapshots the tests compare with.

use ferrite_games::{demo, games_dir, showcase};
use zx_unit::{DirProject, Options};

fn run(p: ferrite_games::project::Project, extra: &[(&str, &str)]) -> zx_unit::Report {
    let mut d = DirProject::new(&p.dir);
    d.overlay = p.generated;
    for (as_path, file) in extra {
        d.overlay.insert(as_path.to_string(), std::fs::read(games_dir().join(file)).unwrap());
    }
    let opts = Options { update_snapshots: std::env::var_os("FERRITE_UPDATE_SNAPSHOTS").is_some(), ..Default::default() };
    let r = zx_unit::run_project(&d, &opts);
    println!("{}", r.text(usize::MAX));
    r
}

#[test]
fn kit_routines() {
    // The demo has no tests of its own: the kit's file, as a kit project
    // created by Ferrite has it.
    let r = run(demo::project(), &[("tests/kit.toml", "kit/tests/kit.toml")]);
    assert!(r.ok(), "{}", r.text(0));
    assert!(r.passed() >= 12, "{}", r.text(0));
}

/// Kit's modules (games/kit/tests/kit_support.toml) on Gauges, which includes
/// them all.
#[test]
fn kit_support_routines() {
    let r = run(ferrite_games::gauges::project(), &[("tests/kit_support.toml", "kit/tests/kit_support.toml")]);
    assert!(r.ok(), "{}", r.text(0));
    assert!(r.passed() >= 60, "{}", r.text(0));
}

/// Kit's modules (games/kit/tests/sprite_actors.toml) on Swarm, which includes
/// them all: every public routine of sprite_frames, collide and actor.
#[test]
fn sprite_actors_routines() {
    let r = run(ferrite_games::swarm::project(), &[("tests/sprite_actors.toml", "kit/tests/sprite_actors.toml")]);
    assert!(r.ok(), "{}", r.text(0));
    assert!(r.passed() >= 39, "{}", r.text(0));
}

/// Kit's modules (games/kit/tests/tile_maps.toml) on Rooms, which includes
/// them all: every public routine of bankres, map and plat.
#[test]
fn tile_maps_routines() {
    let r = run(ferrite_games::rooms::project(), &[("tests/tile_maps.toml", "kit/tests/tile_maps.toml")]);
    assert!(r.ok(), "{}", r.text(0));
    assert!(r.passed() >= 20, "{}", r.text(0));
}

/// Kit's modules (games/kit/tests/scrolling.toml) on Low Orbit, which
/// includes them all.
#[test]
fn scrolling_routines() {
    let r = run(ferrite_games::loworbit::project(), &[("tests/scrolling.toml", "kit/tests/scrolling.toml")]);
    assert!(r.ok(), "{}", r.text(0));
    assert!(r.passed() >= 8, "{}", r.text(0));
}

/// Kit's isometric rooms (games/kit/tests/isometric.toml) on Cogwhistle,
/// which includes them: every public routine of iso.
#[test]
fn isometric_routines() {
    let r = run(ferrite_games::cogwhistle::project(), &[("tests/isometric.toml", "kit/tests/isometric.toml")]);
    assert!(r.ok(), "{}", r.text(0));
    assert!(r.passed() >= 15, "{}", r.text(0));
}

#[test]
fn glimmerwood_routines() {
    let r = run(showcase::project(), &[]);
    assert!(r.ok(), "{}", r.text(0));
    assert!(r.passed() >= 14, "{}", r.text(0));
    // The HUD redraw is in the frame loop: its cost is part of the test.
    // In play it draws at most a frame's glyphs (g_hudb, polish of
    // 2026-12-08); the whole score at once only at a garden's start.
    let hud = r.results.iter().find(|t| t.name.starts_with("hud_digits: in play")).unwrap();
    assert!(hud.tstates.is_some_and(|t| t < 2800), "{:?}", hud.tstates);
    let full = r.results.iter().find(|t| t.name.starts_with("hud_digits: draws")).unwrap();
    assert!(full.tstates.is_some_and(|t| t < 3900), "{:?}", full.tstates);
}
