//! The play report on Swarm (docs/studio/S8.md): a seeded S5 session and
//! its watch runs, on a copy of the game, twice: the same report, byte
//! for byte; no model.

use std::path::{Path, PathBuf};

use zx::Model;
use zx_playtest::policy::Policy;
use zx_playtest::session::Config;
use zx_playtest::target::Target;

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let p = e.path();
        let name = e.file_name();
        if name == "build" || name == "tmp" {
            continue;
        }
        if p.is_dir() {
            copy_dir(&p, &to.join(&name));
        } else {
            std::fs::copy(&p, to.join(&name)).unwrap();
        }
    }
}

/// Swarm and the Kit, copied (the games are never touched).
fn swarm_copy(tag: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("zx-playreport-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let games = ferrite_games::games_dir();
    copy_dir(&games.join("swarm"), &root.join("swarm"));
    copy_dir(&games.join("kit"), &root.join("kit"));
    root
}

fn swarm_target(root: &Path) -> (Target, zxc_debug::DebugInfo) {
    let mut p = ferrite_games::swarm::project();
    p.dir = root.join("swarm");
    let man = p.manifest().unwrap();
    let b = p.build(&man).unwrap();
    let tap = b.output.files.iter().find(|f| f.name.ends_with(".tap")).expect("a tape");
    let mut t = Target::build("Swarm", &tap.name, tap.data.clone(), b.build.assembly.symbols.clone(), b.build.image());
    t.machines = vec![Model::Spectrum48k];
    (t, b.build.debug.clone())
}

#[test]
fn a_seeded_play_report_on_swarm_is_deterministic() {
    let root = swarm_copy("det");
    let (t, debug) = swarm_target(&root);
    let w = zx_playreport::Watch::from_debug(&debug);
    assert_eq!(w.lives.as_ref().map(|v| v.name.as_str()), Some("lives"), "{w:?}");
    assert_eq!(w.area.as_ref().map(|v| v.name.as_str()), Some("round_no"));
    assert!(w.score.as_ref().is_some_and(|v| v.bcd && v.size == 3), "{w:?}");
    let cfg = Config { runs: 2, minutes: 1.0, machines: vec![Model::Spectrum48k], policies: vec![Policy::Kit, Policy::Joystick], seed: 7, threads: 2, examples: 1 };
    let out = root.join("swarm").join("tmp").join("play-report");
    let a = zx_playreport::play(&t, Some(&debug), &cfg, &out).expect("the report");
    let md = a.markdown();
    let path = a.write(&out).unwrap();
    println!("{md}");
    // Keep a copy to look at (scratch, when given).
    if let Ok(dir) = std::env::var("S8_REPORT_OUT") {
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::write(Path::new(&dir).join("swarm-play-report.md"), &md);
    }
    assert!(path.ends_with("tmp/play-report/report.md"));
    for head in ["# Play report: Swarm", "## Headline", "Time to first death", "## Deaths per area", "## Difficulty over time", "## Findings", "## Overruns and their causes", "## Clash hot spots", "## Rooms", "## Runs", "## The player's view"] {
        assert!(md.contains(head), "missing {head}");
    }
    assert_eq!(a.runs.len(), 2);
    assert!(a.runs.iter().all(|r| r.frames >= 2900), "{:?}", a.runs.iter().map(|r| r.frames).collect::<Vec<_>>());
    assert!(md.contains("Not written: no model was asked"));
    // The same seed: the same report.
    let out2 = root.join("again");
    let b = zx_playreport::play(&t, Some(&debug), &cfg, &out2).unwrap();
    assert_eq!(b.markdown(), md, "the report is deterministic");
    // The player's view goes in place of the note, once.
    let with = zx_playreport::set_players_view(&md, "The keeper dies to bombs it cannot see coming.");
    let again = zx_playreport::set_players_view(&with, "Second thoughts.");
    assert!(again.contains("Second thoughts.") && !again.contains("bombs it cannot") && !again.contains("Not written"), "{again}");
    let _ = std::fs::remove_dir_all(&root);
}

/// The record's report (docs/studio/S8.md): three runs a machine of two
/// minutes on the 48K and the 128K. `S8_REPORT_OUT=dir cargo test -p
/// zx-playreport -- --ignored` writes it there.
#[test]
#[ignore]
fn swarm_report_for_the_record() {
    let root = swarm_copy("record");
    let (mut t, debug) = swarm_target(&root);
    t.machines = vec![Model::Spectrum48k, Model::Spectrum128k];
    let cfg = Config {
        runs: 3,
        minutes: 2.0,
        machines: vec![Model::Spectrum48k, Model::Spectrum128k],
        policies: vec![Policy::Kit, Policy::Joystick, Policy::Random],
        seed: 1,
        threads: 4,
        examples: 1,
    };
    let out = root.join("swarm").join("tmp").join("play-report");
    let r = zx_playreport::play(&t, Some(&debug), &cfg, &out).unwrap();
    r.write(&out).unwrap();
    let md = r.markdown();
    println!("{md}");
    if let Ok(dir) = std::env::var("S8_REPORT_OUT") {
        let _ = std::fs::create_dir_all(&dir);
        std::fs::write(Path::new(&dir).join("swarm-play-report.md"), &md).unwrap();
    }
    let _ = std::fs::remove_dir_all(&root);
}
