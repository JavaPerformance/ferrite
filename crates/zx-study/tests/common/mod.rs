//! Our own games, copied to a scratch folder and built there (the games
//! themselves are never touched), and robot-played sessions of them.

#![allow(dead_code)]

use std::path::{Path, PathBuf};

use zx::Model;
use zx_playtest::policy::Policy;
use zx_playtest::target::Target;

pub fn scratch(tag: &str) -> PathBuf {
    let base = std::env::var("S7_SCRATCH").map(PathBuf::from).unwrap_or_else(|_| std::env::temp_dir());
    let root = base.join(format!("zx-study-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    root
}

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

/// A built game: its tape as a target, its debug info and symbols.
pub struct Built {
    pub target: Target,
    pub debug: zxc_debug::DebugInfo,
    pub symbols: Vec<(String, u16)>,
    pub tap: Vec<u8>,
}

impl Built {
    pub fn sym(&self, name: &str) -> Option<u16> {
        self.symbols.iter().find(|(n, _)| n == name).map(|(_, a)| *a)
    }
}

/// Build `game` ("showcase" or "swarm") from a copy (with the Kit).
pub fn build(game: &str, root: &Path) -> Built {
    copy_dir(&ferrite_games::games_dir().join(game), &root.join(game));
    copy_dir(&ferrite_games::games_dir().join("kit"), &root.join("kit"));
    let mut p = match game {
        "showcase" => ferrite_games::showcase::project(),
        "swarm" => ferrite_games::swarm::project(),
        _ => panic!("not one of ours: {game}"),
    };
    p.dir = root.join(game);
    let man = p.manifest().unwrap();
    let b = p.build(&man).unwrap();
    let tap = b.output.files.iter().find(|f| f.name.ends_with(".tap")).expect("a tape");
    let mut t = Target::build(game, &tap.name, tap.data.clone(), b.build.assembly.symbols.clone(), b.build.image());
    t.machines = vec![Model::Spectrum48k];
    Built { target: t, debug: b.build.debug.clone(), symbols: b.build.assembly.symbols.clone(), tap: tap.data.clone() }
}

/// A robot-played session (the Kit policy).
pub fn session(b: &Built, seconds: f64, seed: u64, policy: Policy) -> Vec<u8> {
    zx_study::record::record(&b.target, &zx_study::record::Play { model: Model::Spectrum48k, policy, seed, seconds }).expect("a session")
}
