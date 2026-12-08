#![allow(dead_code)]

use std::path::PathBuf;

use zx_lang::{Pos, Project};

pub fn games() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../games")
}

/// A game project with its generated assets (`gen/...`) served as
/// ferrite-games serves them to the build.
pub fn open(game: &str) -> Project {
    let fg = match game {
        "glimmerwood2" => ferrite_games::glimmerwood2::project(),
        "saltglass" => ferrite_games::saltglass::project(),
        "skerry" => ferrite_games::skerry::project(),
        "skerry-bas" => ferrite_games::skerry::project_bas(),
        "kit/demo" => ferrite_games::demo::project(),
        "kit/demo-c" => ferrite_games::demo::project_c(),
        "kit/demo-bas" => ferrite_games::demo::project_bas(),
        g => ferrite_games::project::Project::new(games().join(g)),
    };
    let fg = std::sync::Arc::new(fg);
    let (a, b) = (fg.clone(), fg.clone());
    Project::with_files(Box::new(move |p| a.read(p)), Box::new(move |d| b.list(d)))
}

/// The position of the `nth` (0-based) occurrence of `needle` in `path`,
/// plus `delta` characters.
pub fn find(p: &Project, path: &str, needle: &str, nth: usize, delta: u32) -> Pos {
    let t = p.text(path).unwrap_or_else(|| panic!("{path}"));
    let mut from = 0;
    let mut off = 0;
    for _ in 0..=nth {
        off = from + t[from..].find(needle).unwrap_or_else(|| panic!("'{needle}' not in {path}"));
        from = off + 1;
    }
    let line = t[..off].matches('\n').count() as u32;
    let ls = t[..off].rfind('\n').map_or(0, |i| i + 1);
    Pos { line, col: t[ls..off].chars().count() as u32 + delta }
}
