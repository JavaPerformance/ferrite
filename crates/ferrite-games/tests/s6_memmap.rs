//! S6: the memory map and the move analysis on Glimmerwood 2 (built in
//! memory: nothing is written into games/).
//!
//! `S6_OUT=DIR cargo test -p ferrite-games --test s6_memmap -- --ignored`
//! writes a copy of the game with its generated assets (gen/) and of the
//! Kit into DIR, for the studio's screenshots (docs/studio/ux/s6).

use std::sync::OnceLock;

use ferrite_games::glimmerwood2;
use zxc::memmap::{self, Kind};

fn build() -> &'static zxc::project::ProjectBuild {
    static OUT: OnceLock<zxc::project::ProjectBuild> = OnceLock::new();
    OUT.get_or_init(|| {
        let p = glimmerwood2::project();
        let m = p.manifest().unwrap();
        p.build(&m).unwrap_or_else(|e| panic!("{e}"))
    })
}

#[test]
fn glimmerwood2_map() {
    let pb = build();
    let map = memmap::of_project(pb, true, None);
    if std::env::var("S6_DETAIL").is_ok() {
        eprintln!("{}", map.text(true));
    }
    for a in std::iter::once(&map.main).chain(map.banks.iter()) {
        let sum: u32 = a.totals().iter().map(|t| t.1).sum();
        assert_eq!(sum, a.size, "{}", a.title());
    }
    // The play logic is in bank 1, the Kit in main memory, the far-call
    // stubs below $C000.
    let b1 = map.area(Some(1));
    assert!(b1.bytes(Kind::Code) > 6000, "{}", map.text(true));
    assert!(map.main.bytes(Kind::Kit) > 5000);
    assert!(map.main.bytes(Kind::FarCalls) > 0);
    // The Kit's IM2 table and its stack (below STACK_TOP) are not free.
    assert_eq!(map.main.at(0xBE00).map(|r| r.name.as_str()), Some("IM2 vector table (Kit core)"));
    assert_eq!(map.main.at(0xBFBF).map(|r| r.kind), Some(Kind::Kit));
    assert_eq!(map.main.at(0xBDFF).map(|r| r.kind), Some(Kind::Stack));
    assert_eq!(map.stack_top, Some(0xBE00));
    // The bank map's bank 1 agrees: its functions are the map's.
    let bm = pb.build.bank_map.as_ref().unwrap();
    let u = bm.banks.iter().find(|u| u.bank == 1).unwrap();
    for (n, size) in &u.functions {
        let f = map.function(n).unwrap_or_else(|| panic!("{n}"));
        assert_eq!((f.bank, f.bytes), (Some(1), *size), "{n}");
    }
}

/// M10b's contention hint: bank 1's hot play logic (25 functions,
/// 6,778 bytes then; 6,773 since M12a) fits in bank 4, uncontended on
/// the 128K. The analysis agrees on the room and the contention, and
/// adds what the hint does not check: `level_setup` reads the level data
/// in bank 1 (`level_head`, `level_name`, `level_map`, which point to the
/// eight levels' data there), so the code moves with that data (2,965
/// bytes), or without `level_setup`.
#[test]
fn glimmerwood2_play_logic_to_bank_4() {
    let pb = build();
    let bm = pb.build.bank_map.as_ref().unwrap();
    let hot = memmap::hot_in_bank(&pb.build, 1);
    let hint = bm.contention_hint().unwrap();
    let r = memmap::analyse_move(&pb.build, &hot, 4, true, None);
    eprintln!("{hint}\n\n{}", r.text());
    assert_eq!(hot.len(), 25, "{hot:?}");
    assert!(hint.contains(&format!("and 19 more ({} bytes)", r.bytes)) && hint.contains("it all fits in bank 4"), "{hint}");
    assert!(r.fits && r.bank_free == 16384 - 2, "{}", r.text());
    // Already banked: main memory loses only bank 4's trampoline.
    assert_eq!(r.stubs, 0);
    assert_eq!(r.freed_main, -(r.trampoline as i64));
    assert_eq!(r.far_t, memmap::FAR_T_KIT);
    assert!(r.hot);
    assert!(r.contention.iter().any(|c| c.starts_with("128K and +2: bank 4 is not contended (bank 1 is): faster")), "{:?}", r.contention);
    assert!(r.contention.iter().any(|c| c.starts_with("+2A and +3: bank 4 is contended")), "{:?}", r.contention);
    // The code alone: level_setup reads bank 1's level data.
    assert!(!r.allowed());
    assert!(r.blockers.iter().all(|b| b.starts_with("level_setup (in bank 4) uses level_")), "{:?}", r.blockers);
    // With its data: allowed, and it all fits.
    let data = memmap::banked_data_of(&pb.build, &hot);
    let mut with: Vec<String> = hot.clone();
    with.extend(data.iter().cloned());
    let w = memmap::analyse_move(&pb.build, &with, 4, true, None);
    eprintln!("{data:?}\n{}", w.text());
    assert!(["level_head", "level_name", "level_map"].iter().all(|n| data.iter().any(|d| d == n)), "{data:?}");
    // (And the levels they point to: level0_map...level7_map and so on.)
    assert!(data.iter().any(|d| d == "level7_map") && data.len() == 27, "{data:?}");
    assert!(w.allowed(), "{}", w.text());
    assert!(w.bytes > r.bytes && w.bytes < 16382);
    // Without level_setup (called once a level): allowed too.
    let rest: Vec<String> = hot.iter().filter(|n| *n != "level_setup").cloned().collect();
    let x = memmap::analyse_move(&pb.build, &rest, 4, true, None);
    eprintln!("{}", x.text());
    assert!(x.allowed(), "{}", x.text());
    assert!(x.far_sites > 0, "level_setup's calls into the moved code become far");
}

/// Functions that must not move: the Kit front end's `frame` callback
/// (it calls `db_end` through `draw`, which returns with the back
/// screen's bank at $C000), `draw` itself, and main. `pilot` (bank 1, a
/// callback that uses no pointer) may.
#[test]
fn glimmerwood2_functions_that_must_stay() {
    let pb = build();
    let m = &pb.build.module;
    let mut blocked = Vec::new();
    for f in &m.functions {
        let r = memmap::analyse_move(&pb.build, &[f.name.clone()], 4, true, None);
        if !r.allowed() {
            blocked.push((f.name.clone(), r.blockers.join("; ")));
        }
    }
    eprintln!("{blocked:#?}");
    let why = |n: &str| blocked.iter().find(|b| b.0 == n).map(|b| b.1.clone()).unwrap_or_else(|| panic!("{n} may move: {blocked:?}"));
    assert!(why("frame").contains("frame (in bank 4) calls db_end (through draw, in main memory), which returns with another bank paged in at $C000"));
    assert!(why("draw").contains("calls db_end"));
    assert!(why("main").contains("main stays in main memory"));
    let r = memmap::analyse_move(&pb.build, &["pilot".into()], 4, true, None);
    assert!(r.allowed(), "{}", r.text());
}

#[test]
#[ignore]
fn write_glimmerwood2_copy() {
    let Ok(out) = std::env::var("S6_OUT") else { return };
    let out = std::path::PathBuf::from(out);
    let games = ferrite_games::games_dir();
    for (from, to) in [("glimmerwood2", "glimmerwood2"), ("kit", "kit")] {
        copy_dir(&games.join(from), &out.join(to));
    }
    let _ = std::fs::remove_dir_all(out.join("glimmerwood2/build"));
    for (path, data) in glimmerwood2::assets() {
        let to = out.join("glimmerwood2").join(&path);
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::write(to, data).unwrap();
    }
    let p = out.join("glimmerwood2/gen");
    std::fs::create_dir_all(&p).unwrap();
    std::fs::write(p.join("variant.h"), "/* build variant: Plain */\n").unwrap();
    std::fs::write(p.join("variant.asm"), "; build variant: Plain\n").unwrap();
}

fn copy_dir(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let name = e.file_name();
        if name == "build" || name == "tests" || name == "target" {
            continue;
        }
        if e.file_type().unwrap().is_dir() {
            copy_dir(&e.path(), &to.join(&name));
        } else {
            std::fs::copy(e.path(), to.join(&name)).unwrap();
        }
    }
}
