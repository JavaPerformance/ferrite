//! The Game Kit's `;@` routine contracts (games/kit/*.asm) against the
//! assembled demo: every routine has one and they parse; the static
//! checker (`zxc_contract::check`) finds no register changed but not
//! declared, nothing declared that no path changes, and the declared
//! stack depths; and the declared costs and kept registers hold when the
//! routines run (uncontended: a flat-memory Z80 started from the demo's
//! state at its main loop, the same timing as the Kit's `time_call` in
//! the top border).
//!
//! The checker runs on two builds: the demo as it is, and the demo with
//! every sprite option on (`SPR_PAINT`, `SPR_STILL`, `SPR_INTERLEAVE`,
//! `SPR_CELLS`), so all conditionally assembled Kit code is covered. Kit's modules (maths,
//! pixel, frame, sched, bank) get the same contract checks on Gauges,
//! which includes them all; their runs and costs are tested in maths.rs,
//! pixel.rs, frame.rs, sched.rs and bank.rs. The wireframe module (wire)
//! is checked on flat programs, one per erase mode (tests/wire.rs runs it).

use std::collections::{BTreeMap, BTreeSet};
use std::io;

use ferrite_games::{demo, gauges, games_dir};
use zx::z80::{Bus, Z80};
use zxc_contract::{CheckOptions, CheckResult, Contract, Cost, RegSet};

/// The Kit's sources (the demo includes all of them).
const KIT: [&str; 7] = ["core.asm", "screen.asm", "bg.asm", "sprites.asm", "input.asm", "sound.asm", "util.asm"];

/// Kit's modules (Gauges includes them all), with core.asm: they call
/// its routines.
const KIT_SUPPORT: [&str; 6] = ["core.asm", "maths.asm", "pixel.asm", "frame.asm", "sched.asm", "bank.asm"];

/// Hooks are contracts on variables (a JP or RET in the Kit's variables
/// that a game may point at its own routine): what the Kit assumes of any
/// routine put there, with no code of their own to check. Self-modifying
/// call sites are declared in the Kit (`;@ patch`) and followed to every
/// target; jumps into hooks are tail calls through the hook's contract;
/// routines calling a hook declare `stack N+`.
fn is_hook(b: &Built, name: &str) -> bool {
    let at = b.symbols[name];
    let within = |vars: &str, n: u16| b.symbols.get(vars).is_some_and(|&v| (v..v.wrapping_add(n)).contains(&at));
    within("KIT_VARS", 256) || within("FR_VARS", 16)
}

/// The demo with every sprite option on.
const OPTIONS: &str = "SPR_PAINT   equ $B800\nSPR_STILL   equ 1\nSPR_INTERLEAVE equ 1\nSPR_CELLS   equ 1\n";

struct Built {
    mem: Vec<u8>,
    symbols: BTreeMap<String, u16>,
    entry: u16,
}

#[path = "support/classic_renderer.rs"]
mod classic_renderer;

fn build(options: &str) -> Built {
    build_project(classic_renderer::project(demo::project()).0, options)
}

/// Gauges, Kit's demo.
fn build_gauges() -> Built {
    build_project(gauges::project(), "")
}

fn build_project(p: ferrite_games::project::Project, options: &str) -> Built {
    let read = |path: &str| -> io::Result<Vec<u8>> {
        let mut bytes = p.read(path)?;
        if path == "main.asm" {
            bytes.splice(0..0, options.bytes());
        }
        Ok(bytes)
    };
    let m = zx_pack::read_manifest(&read).unwrap_or_else(|e| panic!("{e}"));
    let b = zxc::project::build_project(&m, &read).unwrap_or_else(|e| panic!("{e}"));
    let mut mem = vec![0u8; 65536];
    for (at, bytes) in b.build.image() {
        mem[at as usize..at as usize + bytes.len()].copy_from_slice(&bytes);
    }
    let symbols: BTreeMap<String, u16> = b.output.symbols.iter().cloned().collect();
    let entry = symbols["start"];
    Built { mem, symbols, entry }
}

/// The Kit's sources, read through the demo project.
fn kit_sources() -> Vec<(&'static str, String)> {
    let p = demo::project();
    KIT.iter()
        .map(|f| (*f, String::from_utf8(p.read(&format!("../{f}")).unwrap_or_else(|e| panic!("{f}: {e}"))).unwrap()))
        .collect()
}

/// Kit's sources (and core.asm), from games/kit.
fn kit_support_sources() -> Vec<(&'static str, String)> {
    KIT_SUPPORT.iter()
        .map(|f| (*f, std::fs::read_to_string(games_dir().join("kit").join(f)).unwrap_or_else(|e| panic!("{f}: {e}"))))
        .collect()
}

/// Every contract of the Kit, by name, with its file.
fn kit_contracts() -> BTreeMap<String, (&'static str, Contract)> {
    contracts_of(kit_sources())
}

fn contracts_of(sources: Vec<(&'static str, String)>) -> BTreeMap<String, (&'static str, Contract)> {
    let mut all = BTreeMap::new();
    for (f, text) in sources {
        let d = zxc_contract::parse_source(&text);
        assert!(d.errors.is_empty(), "{f}: {:?}", d.errors);
        for c in d.contracts {
            if let Some((g, _)) = all.insert(c.name.clone(), (f, c.clone())) {
                panic!("{} has contracts in {g} and {f}", c.name);
            }
        }
    }
    all
}


/// The wireframe module (with maths and pixel, which it calls) on its
/// own: a flat program per erase mode, with and without stars, so every
/// conditionally assembled part is checked (Gauges does not include it).
const WIRE: [&str; 3] = ["maths.asm", "pixel.asm", "wire.asm"];

fn build_wire(erase: u8, stars: u8) -> Built {
    // With stars, the per-instance caches and planets too (K2.5).
    let more = if stars > 0 { 1 } else { 0 };
    let text = format!(
        "scr_hi equ $5B0D\nMX_QSQ equ $C000\nMX_SIN equ $C400\nGX_TAB equ $C800\nW3_VARS equ $CE00\nW3_VC equ $CF00\n\
         W3_LOG equ $D200\nW3_STAR_TAB equ $DA00\nW3_SHADOW equ $E000\nW3_ERASE equ {erase}\nW3_STARS equ {stars}\n\
         W3_CACHE equ $F000\nW3_CACHES equ {}\nW3_PLANETS equ {more}\n\
         org $8000\nstart: ret\n include \"maths.asm\"\n include \"pixel.asm\"\n include \"wire.asm\"\n",
        4 * more
    );
    let a = ferrite_games::kit_support::assemble(&text);
    let mut mem = vec![0u8; 65536];
    for (at, bytes) in &a.chunks {
        mem[*at as usize..*at as usize + bytes.len()].copy_from_slice(bytes);
    }
    let symbols: BTreeMap<String, u16> = a.symbols.iter().cloned().collect();
    Built { mem, entry: symbols["start"], symbols }
}

fn wire_sources() -> Vec<(&'static str, String)> {
    WIRE.iter()
        .map(|f| (*f, std::fs::read_to_string(games_dir().join("kit").join(f)).unwrap_or_else(|e| panic!("{f}: {e}"))))
        .collect()
}

#[test]
fn wire_every_routine_has_a_contract() {
    covered(&build_wire(1, 24), wire_sources());
}

#[test]
fn wire_contracts_hold_statically() {
    let builds: Vec<Built> = (0..4).flat_map(|e| [build_wire(e, 0), build_wire(e, 24)]).collect();
    hold_statically(&builds, wire_sources());
}

/// The vector picture player (vecpic.asm, opt-in, U5.6) with the pixel
/// module it calls: a flat program (the demos do not include it; its
/// pictures are checked against the studio's replay in Ferrite's
/// ui::gfx::vector_engine tests).
fn build_vecpic() -> Built {
    let a = ferrite_games::kit_support::assemble("scr_hi equ $5B0D\nGX_TAB equ $C800\nVP_VARS equ $CE00\n org $8000\nstart: ret\n include \"pixel.asm\"\n include \"vecpic.asm\"\n");
    let mut mem = vec![0u8; 65536];
    for (at, bytes) in &a.chunks {
        mem[*at as usize..*at as usize + bytes.len()].copy_from_slice(bytes);
    }
    let symbols: BTreeMap<String, u16> = a.symbols.iter().cloned().collect();
    Built { mem, entry: symbols["start"], symbols }
}

fn vecpic_sources() -> Vec<(&'static str, String)> {
    ["pixel.asm", "vecpic.asm"].iter().map(|f| (*f, std::fs::read_to_string(games_dir().join("kit").join(f)).unwrap_or_else(|e| panic!("{f}: {e}")))).collect()
}

#[test]
fn vecpic_every_routine_has_a_contract() {
    covered(&build_vecpic(), vecpic_sources());
}

#[test]
fn vecpic_contracts_hold_statically() {
    hold_statically(&[build_vecpic()], vecpic_sources());
}

/// Kit's modules (sprite_frames, collide, actor) with every file they build
/// on, SPR_EXT on: flat programs (kit_support::sprite_actors_program) with and without
/// SPR_MIRROR, so the run-time mirroring is checked too, and the base Kit
/// routines that take the Sprites path (kit_isr, spr_clear, spr_set,
/// spr_render) are checked as assembled with it. tests/sprite_frames.rs and
/// tests/sprite_actors.rs run them.
const SPRITE_ACTORS: [&str; 11] = [
    "core.asm",
    "screen.asm",
    "bg.asm",
    "sprites.asm",
    "input.asm",
    "sound.asm",
    "util.asm",
    "frame.asm",
    "sprite_frames.asm",
    "collide.asm",
    "actor.asm",
];

fn build_sprite_actors(defs: &str) -> Built {
    let a = ferrite_games::kit_support::assemble(&ferrite_games::kit_support::sprite_actors_program(defs, "start: ret\n"));
    let mut mem = vec![0u8; 65536];
    for (at, bytes) in &a.chunks {
        mem[*at as usize..*at as usize + bytes.len()].copy_from_slice(bytes);
    }
    let symbols: BTreeMap<String, u16> = a.symbols.iter().cloned().collect();
    Built { mem, entry: symbols["start"], symbols }
}

fn sprite_actors_sources() -> Vec<(&'static str, String)> {
    SPRITE_ACTORS.iter()
        .map(|f| (*f, std::fs::read_to_string(games_dir().join("kit").join(f)).unwrap_or_else(|e| panic!("{f}: {e}"))))
        .collect()
}

#[test]
fn sprite_actors_every_routine_has_a_contract() {
    let mut variants = build_sprite_actors("SPR_MIRROR equ 1\n");
    // Symbol coverage includes the alternative fixed-size single-screen build.
    for (name, addr) in build("SPR_CELLS equ 1\nSPR_BACKDROP equ $E000\n").symbols {
        variants.symbols.entry(name).or_insert(addr);
    }
    covered(&variants, sprite_actors_sources());
}

/// Kit's files exactly; the files of the base Kit and frame.asm as bounds:
/// they are checked exactly on their own builds above, and with SPR_EXT
/// (spr_render, spr_clear, spr_set and kit_isr take the Sprites path)
/// may only do less (nothing undeclared, no more stack). With SPR_EXT
/// the ISR (kit_isr) runs on its own stack (SPR_ISTACK), which the static
/// checker cannot follow: sprite_frames.rs runs it on the machine instead, an
/// interrupt at every T-state of the blits.
#[test]
fn sprite_actors_contracts_hold_statically() {
    let builds = [build_sprite_actors(""), build_sprite_actors("SPR_MIRROR equ 1\n")];
    hold_statically_except(&builds, sprite_actors_sources(), &["kit_isr"], &SPRITE_ACTORS[..8]);
}

/// Kit's modules (bank, bankres, map, plat) on Kit's flat
/// program (ferrite_games::tile_maps), the glyph planes above $C000 (so the
/// 128K's second copy is assembled) and below; Kit's files are bounds.
/// tests/tile_maps.rs runs them.
const TILE_MAPS: [&str; 4] = ["bank.asm", "bankres.asm", "map.asm", "plat.asm"];

fn build_tile_maps(defs: &str) -> Built {
    let a = ferrite_games::kit_support::assemble(&ferrite_games::tile_maps::tile_maps_program(defs, "start: ret\n"));
    let mut mem = vec![0u8; 65536];
    for (at, bytes) in &a.chunks {
        mem[*at as usize..*at as usize + bytes.len()].copy_from_slice(bytes);
    }
    let symbols: BTreeMap<String, u16> = a.symbols.iter().cloned().collect();
    Built { mem, entry: symbols["start"], symbols }
}

fn tile_maps_sources(with_sprite_actors: bool) -> Vec<(&'static str, String)> {
    let sprite_actors = if with_sprite_actors { &SPRITE_ACTORS[..] } else { &[][..] };
    sprite_actors.iter()
        .chain(TILE_MAPS.iter())
        .map(|f| (*f, std::fs::read_to_string(games_dir().join("kit").join(f)).unwrap_or_else(|e| panic!("{f}: {e}"))))
        .collect()
}

#[test]
fn tile_maps_every_routine_has_a_contract() {
    covered(&build_tile_maps(""), tile_maps_sources(false));
}

#[test]
fn tile_maps_contracts_hold_statically() {
    let builds = [build_tile_maps(""), build_tile_maps("SPR_MIRROR equ 1\n")];
    hold_statically_except(&builds, tile_maps_sources(true), &["kit_isr"], &SPRITE_ACTORS);
}

/// Kit's modules (input2, replay, hiscore, scene, ui, save, front) on
/// Kit's flat program (ferrite_games::front_end), with IN_EXT (input.asm's
/// read_input passes Fuller and mouse to input2); Kit's files are
/// bounds. tests/front_end.rs runs them.
fn build_front_end(defs: &str) -> Built {
    let a = ferrite_games::kit_support::assemble(&ferrite_games::front_end::front_end_program(defs, "start: ret\n"));
    let mut mem = vec![0u8; 65536];
    for (at, bytes) in &a.chunks {
        mem[*at as usize..*at as usize + bytes.len()].copy_from_slice(bytes);
    }
    let symbols: BTreeMap<String, u16> = a.symbols.iter().cloned().collect();
    Built { mem, entry: symbols["start"], symbols }
}

fn front_end_sources(with_sprite_actors: bool) -> Vec<(&'static str, String)> {
    let sprite_actors = if with_sprite_actors { &SPRITE_ACTORS[..] } else { &[][..] };
    sprite_actors.iter()
        .chain(ferrite_games::front_end::FRONT_END_MODULES.iter())
        .map(|f| (*f, std::fs::read_to_string(games_dir().join("kit").join(f)).unwrap_or_else(|e| panic!("{f}: {e}"))))
        .collect()
}

#[test]
fn front_end_every_routine_has_a_contract() {
    covered(&build_front_end(""), front_end_sources(false));
}

#[test]
fn front_end_contracts_hold_statically() {
    let builds = [build_front_end(""), build_front_end("HS_N equ 10\nHS_BYTES equ 1\nHS_NAME equ 8\n")];
    // The routines that call the ROM, esxDOS or TR-DOS (through the
    // guard) are run on the machines instead (tests/front_end.rs).
    let rom = [
        "kit_isr", "sav_init", "sav_save", "sav_load", "sav_tape", "sav_tape_load", "sav_esx_save", "sav_esx_load", "sav_trd_save",
        "sav_trd_load", "sav2_call", "sav2_go", "sav2_esx_ver", "sav2_esx_rw", "sav2_tape_run", "sav2_tape_load_run", "sav2_trd_hook",
        "sav2_trd_rd", "sav2_trd_wr", "sav2_trd_find", "sav2_trd_where", "sav2_trd_load_run", "sav2_trd_save_run", "sav2_trd_info",
        "fe_run", "fe2_save", "fe2_load", "fe2_title_frame", "fe2_load_menu", "fe2_name",
    ];
    hold_statically_except(&builds, front_end_sources(true), &rom, &SPRITE_ACTORS);
}

/// Kit's modules (scroll, stamp, camera, script) on Kit's flat
/// program with maths (ferrite_games::scrolling); Kit's files and maths are
/// bounds. tests/scrolling.rs runs them.
fn build_scrolling(defs: &str) -> Built {
    let a = ferrite_games::kit_support::assemble(&ferrite_games::scrolling::scrolling_program(defs, "start: ret\n"));
    let mut mem = vec![0u8; 65536];
    for (at, bytes) in &a.chunks {
        mem[*at as usize..*at as usize + bytes.len()].copy_from_slice(bytes);
    }
    let symbols: BTreeMap<String, u16> = a.symbols.iter().cloned().collect();
    Built { mem, entry: symbols["start"], symbols }
}

fn scrolling_sources(with_bounds: bool) -> Vec<(&'static str, String)> {
    let bounds: Vec<&str> = if with_bounds { SPRITE_ACTORS.iter().copied().chain(["maths.asm"]).collect() } else { Vec::new() };
    bounds
        .into_iter()
        .chain(ferrite_games::scrolling::SCROLLING_MODULES.iter().copied())
        .map(|f| (f, std::fs::read_to_string(games_dir().join("kit").join(f)).unwrap_or_else(|e| panic!("{f}: {e}"))))
        .collect()
}

#[test]
fn scrolling_every_routine_has_a_contract() {
    covered(&build_scrolling(""), scrolling_sources(false));
}

#[test]
fn scrolling_contracts_hold_statically() {
    let builds = [build_scrolling(""), build_scrolling("SPR_MIRROR equ 1\n")];
    // scl_guard and scl_init wait for interrupts (HALT): tests/scrolling.rs
    // runs them on the machines.
    let bounds: Vec<&str> = SPRITE_ACTORS.iter().copied().chain(["maths.asm"]).collect();
    hold_statically_except(&builds, scrolling_sources(true), &["kit_isr"], &bounds);
}

/// Kit's road and scaled sprites (road, scale) in a flat program with
/// maths (as tests/road_render.rs builds them); maths is a bound.
fn build_road_render() -> Built {
    let src = "
scr_hi  equ $5B0D
db_on   equ $5B0F
MX_TRIG equ 0
MX_RECIP equ 0
MX_QSQ  equ $A000
ROAD_TAB equ $B000
ROAD_LUT equ $A400
        org $6000
start:  call mx_init
        ld hl,$9000
        jp road_init
        include \"maths.asm\"
        include \"road.asm\"
        include \"scale.asm\"
";
    let a = ferrite_games::kit_support::assemble(src);
    let mut mem = vec![0u8; 65536];
    for (at, bytes) in &a.chunks {
        mem[*at as usize..*at as usize + bytes.len()].copy_from_slice(bytes);
    }
    let symbols: BTreeMap<String, u16> = a.symbols.iter().cloned().collect();
    Built { mem, entry: symbols["start"], symbols }
}

fn road_render_sources(with_bounds: bool) -> Vec<(&'static str, String)> {
    let files: &[&'static str] = if with_bounds { &["maths.asm", "road.asm", "scale.asm"] } else { &["road.asm", "scale.asm"] };
    files.iter().map(|f| (*f, std::fs::read_to_string(games_dir().join("kit").join(f)).unwrap_or_else(|e| panic!("{f}: {e}")))).collect()
}

#[test]
fn road_render_every_routine_has_a_contract() {
    covered(&build_road_render(), road_render_sources(false));
}

#[test]
fn road_render_contracts_hold_statically() {
    // The row writers move SP (the runs pushed and popped) and return
    // through the fill chains (JP (IX)), as road_sky does: tests/road_render.rs
    // runs them against the model.
    let except = ["rd_row", "rd_write", "rd_write2", "road_draw", "road_sky", "rd_fill", "rd_fend", "rd_fill2", "rd_fend2", "rd_fkr", "rd_fkl"];
    hold_statically_except(&[build_road_render()], road_render_sources(true), &except, &["maths.asm"]);
}

/// Every routine has a contract; each contract names a routine (or a
/// hook); the `;@ var` / `;@ const` exports name symbols.
#[test]
fn every_routine_has_a_contract() {
    covered(&build(&format!("{OPTIONS}SPR_BACKDROP equ $E000\n")), kit_sources());
}

/// The same for Kit's modules, on Gauges.
#[test]
fn kit_support_every_routine_has_a_contract() {
    covered(&build_gauges(), kit_support_sources());
}

fn covered(b: &Built, sources: Vec<(&'static str, String)>) {
    let all = contracts_of(sources.clone());
    let mut missing = Vec::new();
    let mut routines = BTreeSet::new();
    let mut count = Vec::new();
    for (f, text) in sources {
        let rs = zx_unit::routines::parse(&text);
        count.push(format!("{f} {}", rs.len()));
        for r in rs {
            match &r.contract {
                Some(c) => assert_eq!(c.name, r.name),
                None => missing.push(format!("{f}:{} {}", r.line, r.name)),
            }
            assert!(r.comment.iter().all(|c| !c.starts_with('@')), "{}: a ;@ line in the prose: {:?}", r.name, r.comment);
            routines.insert(r.name);
        }
        let d = zx_unit::routines::declarations(&text);
        for v in &d.vars {
            assert!(b.symbols.contains_key(v.label()), "{f}:{}: var {} is no symbol", v.line, v.label());
        }
        for c in &d.consts {
            assert!(b.symbols.contains_key(&c.name), "{f}:{}: const {} is no symbol", c.line, c.name);
        }
    }
    eprintln!("routines: {}; contracts: {}", count.join(", "), all.len());
    assert!(missing.is_empty(), "routines without a ;@ contract: {missing:?}");
    for (name, (f, c)) in &all {
        assert!(b.symbols.contains_key(name), "{f}:{}: contract for {name}, no such symbol", c.line);
        assert!(routines.contains(name) || is_hook(b, name), "{f}:{}: {name} is not a routine", c.line);
    }
}

/// What the checker found for one routine over the builds.
#[derive(Default)]
struct Found {
    changed: RegSet,
    undeclared: RegSet,
    max_stack: u16,
    stack_more: bool,
    not_checkable: Option<String>,
    problems: Vec<String>,
}

fn check_build(b: &Built, sources: &[(&'static str, String)], all: &BTreeMap<String, (&str, Contract)>, out: &mut BTreeMap<String, Found>) {
    let mut patches = Vec::new();
    let mut shapes = Vec::new();
    let decls: Vec<(&str, zxc_contract::Declarations)> = sources.iter().map(|(f, t)| (*f, zxc_contract::parse_source(t))).collect();
    for (f, d) in &decls {
        for p in &d.patches {
            // Code assembled out (IF): its sites and targets are all absent.
            if !b.symbols.contains_key(&p.site) && p.targets.iter().all(|t| !b.symbols.contains_key(t)) {
                continue;
            }
            let site = *b.symbols.get(&p.site).unwrap_or_else(|| panic!("{f}:{}: patch site {} is no symbol", p.line, p.site));
            // A target is a routine, or a callback: any routine of its shape.
            match decls.iter().flat_map(|(_, d)| &d.callbacks).find(|cb| p.targets == [cb.name.clone()]) {
                Some(cb) => shapes.push((site, cb.clone())),
                None => patches.push((site, p.targets.iter().map(|t| b.symbols[t]).collect::<Vec<u16>>())),
            }
        }
    }
    // A routine assembled out of this build (IF) is checked in the others.
    let by_addr: Vec<(u16, &Contract)> = all.values().filter_map(|(_, c)| Some((*b.symbols.get(&c.name)?, c))).collect();
    for (name, (_, c)) in all {
        let Some(&entry) = b.symbols.get(name) else { continue };
        if is_hook(b, name) {
            continue;
        }
        let callee = |a: u16| by_addr.iter().find(|(x, cc)| *x == a && cc.name != c.name).map(|(_, cc)| (*cc).clone());
        let r: CheckResult = zxc_contract::check_with(c, entry, &|a| b.mem[a as usize], &CheckOptions { callee: &callee, patches: &patches, shapes: &shapes });
        let f = out.entry(name.clone()).or_default();
        f.changed = f.changed | r.changed;
        f.undeclared = f.undeclared | r.undeclared;
        f.max_stack = f.max_stack.max(r.max_stack);
        f.stack_more |= r.stack_more;
        if f.not_checkable.is_none() {
            f.not_checkable = r.not_checkable;
        }
        f.problems.extend(r.problems);
    }
}

/// The static checker on every routine: no undeclared change, nothing
/// declared that no path changes, the stack and interrupt state as
/// declared.
#[test]
fn contracts_hold_statically() {
    // SPR_CELLS alone too: its colour path without SPR_PAINT.
    hold_statically(&[build(""), build(OPTIONS), build("SPR_CELLS   equ 1\n"), build("SPR_CELLS equ 1\nSPR_BACKDROP equ $E000\n")], kit_sources());
}

/// The same for Kit's modules, on Gauges.
#[test]
fn kit_support_contracts_hold_statically() {
    hold_statically(&[build_gauges()], kit_support_sources());
}

fn hold_statically(builds: &[Built], sources: Vec<(&'static str, String)>) {
    hold_statically_except(builds, sources, &[], &[]);
}

/// The same, but for the routines named in `except` (tested on the
/// machine instead), and with the contracts of the files in `bounds`
/// only as upper bounds (declared changes and stack not all used).
fn hold_statically_except(builds: &[Built], sources: Vec<(&'static str, String)>, except: &[&str], bounds: &[&str]) {
    let all = contracts_of(sources.clone());
    let mut found = BTreeMap::new();
    for b in builds {
        check_build(b, &sources, &all, &mut found);
    }
    found.retain(|name: &String, _| !except.contains(&name.as_str()));
    let mut bad = Vec::new();
    let mut report = Vec::new();
    for (name, f) in &found {
        let (file, c) = &all[name];
        if let Some(r) = &f.not_checkable {
            bad.push(format!("{file}: {name}: not checkable: {r}"));
            continue;
        }
        let over = c.changed() - f.changed;
        let bound = bounds.contains(file);
        if !f.undeclared.is_empty() {
            bad.push(format!("{file}: {name}: changes {} (not declared)", f.undeclared));
        }
        if !over.is_empty() && !bound {
            bad.push(format!("{file}: {name}: declares {over}, which no path changes"));
        }
        if bound && c.stack.unwrap_or(0) >= f.max_stack && (c.stack_more || !f.stack_more) {
            f.problems.iter().filter(|p| !p.contains("bytes of stack")).for_each(|p| bad.push(format!("{file}: {name}: {p}")));
            continue;
        }
        if c.stack.unwrap_or(0) != f.max_stack || c.stack_more != f.stack_more {
            let more = if f.stack_more { "+ (a hook)" } else { "" };
            bad.push(format!("{file}: {name}: stack {}{more} (declared {:?}{})", f.max_stack, c.stack, if c.stack_more { "+" } else { "" }));
        }
        for p in &f.problems {
            bad.push(format!("{file}: {name}: {p}"));
        }
        report.push(format!("{name:<16} changes {:<24} stack {:>2}  {}", f.changed.to_string(), f.max_stack, c.to_line()));
    }
    eprintln!("{}", report.join("\n"));
    bad.dedup();
    assert!(bad.is_empty(), "{} contract problems:\n{}", bad.len(), bad.join("\n"));
}

// ---------------------------------------------------------------- runs

/// Flat 64K, uncontended; a keyboard and a Kempston port; optionally a
/// frame counter that ticks once after some T-states (for the idle hook).
#[derive(Clone)]
struct Flat {
    mem: Vec<u8>,
    t: u64,
    /// Half-rows $FEFE.. $7FFE: bits 0-4, 0 = pressed.
    keys: [u8; 8],
    kempston: u8,
    tick: Option<(u16, u64)>,
}

impl Bus for Flat {
    fn fetch(&mut self, a: u16, _ir: u16) -> u8 {
        if let Some((at, when)) = self.tick
            && self.t >= when
        {
            self.mem[at as usize] = self.mem[at as usize].wrapping_add(1);
            self.tick = None;
        }
        self.t += 4;
        self.mem[a as usize]
    }
    fn read(&mut self, a: u16) -> u8 {
        self.t += 3;
        self.mem[a as usize]
    }
    fn write(&mut self, a: u16, v: u8) {
        self.t += 3;
        self.mem[a as usize] = v;
    }
    fn internal(&mut self, _a: u16, n: u32) {
        self.t += n as u64;
    }
    fn input(&mut self, p: u16) -> u8 {
        self.t += 4;
        if p & 1 == 0 {
            let hi = (p >> 8) as u8;
            (0..8).filter(|r| hi & (1 << r) == 0).fold(0xFF, |v, r| v & (self.keys[r] | 0xE0))
        } else if p & 0xFF == 0x1F {
            self.kempston
        } else {
            0xFF
        }
    }
    fn output(&mut self, _p: u16, _v: u8) {
        self.t += 4;
    }
    fn int_ack(&mut self) -> u8 {
        self.t += 7;
        0xFF
    }
    fn int_line(&mut self) -> bool {
        false
    }
}

/// The routine returns here (ROM: no Kit code runs there).
const SENTINEL: u16 = 0x3FFE;
const SP: u16 = 0xBDE0;
/// Scratch memory for test data (free in the demo).
const SCRATCH: u16 = 0xB000;

/// The demo's memory at its main loop (start-up run on the flat Z80).
struct Kit {
    base: Vec<u8>,
    symbols: BTreeMap<String, u16>,
}

struct Ctx<'a> {
    cpu: Z80,
    bus: Flat,
    kit: &'a Kit,
}

impl Ctx<'_> {
    fn sym(&self, n: &str) -> u16 {
        self.kit.sym(n)
    }
    fn poke(&mut self, n: &str, v: u8) {
        let a = self.sym(n);
        self.bus.mem[a as usize] = v;
    }
    fn put(&mut self, a: u16, bytes: &[u8]) {
        self.bus.mem[a as usize..a as usize + bytes.len()].copy_from_slice(bytes);
    }
    fn peek(&self, a: u16) -> u8 {
        self.bus.mem[a as usize]
    }
}

struct Run {
    t: u64,
    before: Z80,
    after: Z80,
}

impl Kit {
    fn new() -> Kit {
        let b = build("");
        let mut bus = Flat { mem: b.mem, t: 0, keys: [0x1F; 8], kempston: 0, tick: None };
        let mut cpu = Z80::new();
        cpu.pc = b.entry;
        let main = b.symbols["main"];
        let mut n = 0;
        while cpu.pc != main {
            cpu.step(&mut bus);
            n += 1;
            assert!(n < 5_000_000, "the demo's start-up did not reach main (pc {:04X})", cpu.pc);
        }
        assert_eq!(bus.mem[b.symbols["machine"] as usize], 0, "a 48K");
        Kit { base: bus.mem, symbols: b.symbols }
    }

    fn sym(&self, n: &str) -> u16 {
        *self.symbols.get(n).unwrap_or_else(|| panic!("no symbol {n}"))
    }

    /// Call `at` with the registers set to a pattern, interrupts on (as
    /// the Kit runs after kit_init) or off, then `setup`; run to the RET.
    fn run(&self, at: u16, ints: bool, setup: &dyn Fn(&mut Ctx)) -> Run {
        let mut c = Ctx {
            cpu: Z80::new(),
            bus: Flat { mem: self.base.clone(), t: 0, keys: [0x1F; 8], kempston: 0, tick: None },
            kit: self,
        };
        let p = &mut c.cpu;
        (p.af, p.bc, p.de, p.hl, p.ix, p.iy) = (0x3C81, 0x4D92, 0x5EA3, 0x6FB4, 0x70C5, 0x81D6);
        (p.af_alt, p.bc_alt, p.de_alt, p.hl_alt) = (0x92E7, 0xA3F8, 0xB409, 0xC51A);
        (p.iff1, p.iff2, p.im) = (ints, ints, 2);
        setup(&mut c);
        let Ctx { mut cpu, mut bus, .. } = c;
        cpu.sp = SP - 2;
        bus.mem[(SP - 2) as usize] = SENTINEL as u8;
        bus.mem[(SP - 1) as usize] = (SENTINEL >> 8) as u8;
        cpu.pc = at;
        let before = cpu.clone();
        let mut n = 0;
        while cpu.pc != SENTINEL {
            cpu.step(&mut bus);
            n += 1;
            assert!(n < 2_000_000 && !cpu.halted, "{at:04X} did not return (pc {:04X})", cpu.pc);
        }
        assert_eq!(cpu.sp, SP, "{at:04X}: the stack is balanced");
        Run { t: bus.t, before, after: cpu }
    }
}

/// Register byte `i` in RegSet order (A F B C D E H L IXH IXL IYH IYL,
/// then the shadow set).
fn reg(c: &Z80, i: usize) -> u8 {
    let w = [c.af, c.bc, c.de, c.hl, c.ix, c.iy, c.af_alt, c.bc_alt, c.de_alt, c.hl_alt][i / 2];
    if i.is_multiple_of(2) { (w >> 8) as u8 } else { w as u8 }
}

/// Registers that differ after the call.
fn changed(r: &Run) -> RegSet {
    (0..20).filter(|&i| reg(&r.before, i) != reg(&r.after, i)).fold(RegSet::EMPTY, |s, i| s | RegSet(1 << i))
}

/// The cost's terms over the measured T-states (`items` for every `per`
/// term).
fn cost_holds(c: &Cost, t: u64, items: u64) -> bool {
    c.holds(t, &|_| items)
}

type Setup = Box<dyn Fn(&mut Ctx)>;

/// One measured call: routine, what, entry offset, items (for `per`
/// costs), setup.
struct Case {
    routine: &'static str,
    what: &'static str,
    offset: u16,
    items: u64,
    setup: Setup,
}

fn case(routine: &'static str, what: &'static str, setup: impl Fn(&mut Ctx) + 'static) -> Case {
    Case { routine, what, offset: 0, items: 1, setup: Box::new(setup) }
}

impl Case {
    fn at(mut self, offset: u16) -> Case {
        self.offset = offset;
        self
    }
    fn items(mut self, n: u64) -> Case {
        self.items = n;
        self
    }
}

/// Index of cell (col, row) in TILEMAP / ATTRBG / the owner maps.
fn cell(col: u8, row: u8) -> u16 {
    ((row as u16 / 8) << 8) | ((row as u16 % 8) * 32) | col as u16
}

fn cases() -> Vec<Case> {
    let k = 'K' as u16;
    vec![
        // core
        case("page_c000", "48K", |c| c.cpu.af = 0x0700),
        case("page_c000", "128K", |c| {
            c.cpu.af = 0x0700;
            c.poke("machine", 1);
        }),
        case("page_c000", "128K, screen 1 shown", |c| {
            c.cpu.af = 0x0300;
            c.poke("machine", 1);
            c.poke("bank_scr", 8);
        }),
        case("page_out", "128K", |c| c.poke("machine", 1)),
        case("show_screen", "48K", |c| c.cpu.af = 0x0100),
        case("show_screen", "128K", |c| {
            c.cpu.af = 0x0100;
            c.poke("machine", 1);
        }),
        case("db_flip", "no frame finished", |c| c.poke("flip_req", 0)),
        case("db_flip", "48K", |c| c.poke("flip_req", 1)),
        case("db_flip", "128K", |c| {
            c.poke("flip_req", 1);
            c.poke("machine", 1);
        }),
        case("db_begin", "single", |c| c.poke("db_on", 0)),
        case("db_begin", "double, screen 0", |c| {
            c.poke("db_on", 1);
            c.poke("draw_buf", 0);
        }),
        case("db_begin", "double, screen 1", |c| {
            c.poke("db_on", 1);
            c.poke("draw_buf", 1);
            c.poke("machine", 1);
        }),
        case("db_end", "single", |c| c.poke("db_on", 0)),
        case("db_end", "double", |c| {
            c.poke("db_on", 1);
            c.poke("machine", 1);
        }),
        case("db_other", "single", |c| c.poke("db_on", 0)),
        case("db_other", "double, to screen 1", |c| {
            c.poke("db_on", 1);
            c.poke("machine", 1);
            c.poke("scr_hi", 0x40);
        }),
        case("db_other", "double, to screen 0", |c| {
            c.poke("db_on", 1);
            c.poke("machine", 1);
            c.poke("scr_hi", 0xC0);
        }),
        // screen
        case("cell_pix", "5, 10", |c| c.cpu.bc = 5 << 8 | 10),
        case("cell_attr", "5, 10", |c| c.cpu.bc = 5 << 8 | 10),
        case("print_glyph", "K at 3, 2", move |c| {
            c.cpu.af = k << 8;
            c.cpu.bc = 3 << 8 | 2;
            c.cpu.de = 0x47;
        }),
        case("print_str", "13 characters", |c| {
            c.put(SCRATCH, b"KIT CONTRACTS\0");
            c.cpu.hl = SCRATCH;
            c.cpu.bc = 2;
            c.cpu.de = 0x46;
        })
        .items(13),
        case("print_bcd", "3 bytes", |c| {
            c.put(SCRATCH, &[0x12, 0x34, 0x56]);
            c.cpu.hl = SCRATCH;
            c.cpu.af = 3 << 8;
            c.cpu.bc = 2;
            c.cpu.de = 0x46;
        })
        .items(3),
        case("print_u8", "0", |c| {
            c.cpu.af = 0;
            c.cpu.bc = 2;
            c.cpu.de = 0x46;
        }),
        case("print_u8", "199", |c| {
            c.cpu.af = 199 << 8;
            c.cpu.bc = 2;
            c.cpu.de = 0x46;
        }),
        case("print_u8", "255", |c| {
            c.cpu.af = 255 << 8;
            c.cpu.bc = 2;
            c.cpu.de = 0x46;
        }),
        case("cls", "", |c| c.cpu.af = 0x4700),
        // bg
        case("bg_index", "5, 10", |c| c.cpu.bc = 5 << 8 | 10),
        case("bg_set_glyph", "queued", |c| {
            c.cpu.af = 0x8000;
            c.cpu.bc = 5 << 8 | 10;
            c.poke("bgq_n", 0);
        }),
        case("bg_set_glyph", "queue full", |c| {
            c.cpu.af = 0x8000;
            c.cpu.bc = 5 << 8 | 10;
            c.poke("bgq_n", 128);
        }),
        case("bg_set_attr", "unchanged", |c| {
            let a = c.peek(c.sym("ATTRBG") + cell(5, 10));
            c.cpu.af = (a as u16) << 8;
            c.cpu.bc = 5 << 8 | 10;
        }),
        case("bg_set_attr", "queued", |c| {
            let a = c.peek(c.sym("ATTRBG") + cell(5, 10)) ^ 1;
            c.cpu.af = (a as u16) << 8;
            c.cpu.bc = 5 << 8 | 10;
            c.poke("bgq_n", 0);
        }),
        case("bg_set_attr", "queue full", |c| {
            let a = c.peek(c.sym("ATTRBG") + cell(5, 10)) ^ 1;
            c.cpu.af = (a as u16) << 8;
            c.cpu.bc = 5 << 8 | 10;
            c.poke("bgq_n", 128);
        }),
        case("bg_queue", "queued", |c| {
            c.cpu.hl = 0x8000 | cell(5, 10);
            c.poke("bgq_n", 0);
        }),
        case("bg_queue", "queue full", |c| {
            c.cpu.hl = 0x8000 | cell(5, 10);
            c.poke("bgq_n", 128);
        }),
        case("bg_draw_cell", "5, 10", |c| c.cpu.hl = cell(5, 10)),
        case("bg_refresh_attrs", "", |_| {}),
        case("fwd_copy", "lines 0-7", move |c| {
            c.cpu.de = c.sym("GLYPHS") + k;
            c.cpu.hl = 0x4000;
        }),
        case("fwd_copy", "line 7", move |c| {
            c.cpu.de = c.sym("GLYPHS") + 0x700 + k;
            c.cpu.hl = 0x4700;
        })
        .at(28),
        case("fwd_zero", "lines 0-7", |c| {
            c.cpu.af = 0;
            c.cpu.hl = 0x4000;
        }),
        case("fwd_zero", "line 7", |c| {
            c.cpu.af = 0;
            c.cpu.hl = 0x4700;
        })
        .at(14),
        case("bwd_copy", "lines 7-0", move |c| {
            c.cpu.de = c.sym("GLYPHS") + 0x700 + k;
            c.cpu.hl = 0x4700;
        }),
        case("bwd_copy", "line 0", move |c| {
            c.cpu.de = c.sym("GLYPHS") + k;
            c.cpu.hl = 0x4000;
        })
        .at(28),
        case("bwd_zero", "lines 7-0", |c| {
            c.cpu.af = 0;
            c.cpu.hl = 0x4700;
        }),
        case("bwd_zero", "line 0", |c| {
            c.cpu.af = 0;
            c.cpu.hl = 0x4000;
        })
        .at(14),
        // sprites
        case("spr_slot", "2", |c| c.cpu.af = 0x0200),
        case("spr_set", "same colours", |c| {
            c.cpu.af = 0;
            c.cpu.bc = 64 << 8 | 40;
            c.cpu.hl = c.sym("gfx_ball");
            c.cpu.de = 0xF842;
        }),
        case("spr_set", "new OR colour", |c| {
            c.cpu.af = 0;
            c.cpu.bc = 64 << 8 | 40;
            c.cpu.hl = c.sym("gfx_ball");
            c.cpu.de = 0xF843;
        }),
        case("spr_paint", "same colours", |c| {
            c.cpu.ix = c.sym("SPR_TAB");
            c.cpu.de = 0xF842;
        }),
        case("spr_paint", "new AND colour", |c| {
            c.cpu.ix = c.sym("SPR_TAB");
            c.cpu.de = 0xFF42;
        }),
        case("spr_paint", "new OR colour", |c| {
            c.cpu.ix = c.sym("SPR_TAB");
            c.cpu.de = 0xF843;
        }),
        case("spr_hide", "0", |c| c.cpu.af = 0),
        case("spr_old", "slot 0", |c| c.cpu.ix = c.sym("SPR_TAB")),
        case("spr_rect", "64, 40", |c| c.cpu.bc = 64 << 8 | 40),
        case("spr_rect", "bottom", |c| c.cpu.bc = 64 << 8 | 176),
        case("spr_ownpage", "screen 0", |c| c.poke("draw_buf", 0)),
        case("spr_ownpage", "screen 1", |c| c.poke("draw_buf", 1)),
        case("spr_cell_attr", "background", |c| {
            c.poke("draw_buf", 0);
            let at = c.sym("SPR_OWN0") + cell(5, 10);
            c.put(at, &[0]);
            c.cpu.de = cell(5, 10);
        }),
        case("spr_cell_attr", "a sprite's", |c| {
            c.poke("draw_buf", 1);
            let at = c.sym("SPR_OWN1") + cell(5, 10);
            c.put(at, &[1]);
            c.cpu.de = cell(5, 10);
        }),
        case("spr_blit", "x&7=0", |c| {
            c.cpu.bc = 64 << 8 | 40;
            c.cpu.hl = c.sym("gfx_ball");
        }),
        case("spr_blit", "y&7=3", |c| {
            c.cpu.bc = 67 << 8 | 43;
            c.cpu.hl = c.sym("gfx_ball");
        }),
        // input
        case("read_input", "keys, none", |c| c.poke("in_mode", 0)),
        case("read_input", "keys, all", |c| {
            c.poke("in_mode", 0);
            c.bus.keys = [0; 8];
        }),
        case("read_input", "Kempston", |c| c.poke("in_mode", 1)),
        case("read_input", "cursor keys, all", |c| {
            c.poke("in_mode", 4);
            c.bus.keys = [0; 8];
        }),
        case("scan_key", "none", |_| {}),
        case("scan_key", "CAPS", |c| c.bus.keys = [0; 8]),
        case("scan_key", "B", |c| c.bus.keys[7] = 0x0F),
        case("any_key", "a key", |c| c.bus.keys = [0; 8]),
        case("any_key", "none", |c| c.poke("in_mode", 0)),
        case("any_key", "Kempston", |c| c.poke("in_mode", 1)),
        // sound
        case("sfx_stop", "", |_| {}),
        case("mus_external", "off", |c| c.cpu.hl = 0),
        case("mus_external", "on", |c| c.cpu.hl = 0x1234),
        case("ay_out", "", |_| {}),
        case("ay_silence", "", |_| {}),
        case("mus_start_ins", "", |c| {
            c.cpu.ix = c.sym("mus_ch");
            let s = c.sym("mus_silent");
            c.put(c.sym("mus_ch") + 7, &[s as u8, (s >> 8) as u8]);
        }),
        case("beeper_idle", "a tone until the frame ends", |c| {
            c.poke("snd_period", 20);
            c.bus.tick = Some((c.sym("frames"), 3000));
        }),
        // util
        case("rand", "seed 1", |c| c.put(c.sym("rnd_seed"), &[1, 0])),
        case("srand", "0", |c| c.cpu.hl = 0),
        case("srand", "$1234", |c| c.cpu.hl = 0x1234),
        case("rand_below", "1", |c| c.cpu.af = 0x0100),
        case("rand_below", "255", |c| c.cpu.af = 0xFF00),
        case("bcd_add", "3 bytes", |c| {
            c.put(SCRATCH, &[0x00, 0x09, 0x99, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x00, 0x00, 0x01]);
            c.cpu.hl = SCRATCH + 2;
            c.cpu.de = SCRATCH + 18;
            c.cpu.bc = 3 << 8;
        })
        .items(3),
        case("memset", "16 bytes", |c| {
            c.cpu.hl = SCRATCH;
            c.cpu.bc = 16;
            c.cpu.af = 0xAA00;
        })
        .items(16),
        case("memset", "256 bytes", |c| {
            c.cpu.hl = SCRATCH;
            c.cpu.bc = 256;
            c.cpu.af = 0xAA00;
        })
        .items(256),
        case("mul8", "0 x 6", |c| {
            c.cpu.af = 0;
            c.cpu.de = 6;
        }),
        case("mul8", "255 x 255", |c| {
            c.cpu.af = 0xFF00;
            c.cpu.de = 0xFF;
        }),
    ]
}

/// The declared costs hold for representative inputs (every declared
/// cost is measured), and every run keeps the registers its contract
/// says it keeps (also for the routines the checker cannot follow).
#[test]
fn runs() {
    let all = kit_contracts();
    let kit = Kit::new();
    let mut bad = Vec::new();
    let mut report = Vec::new();
    let mut measured = BTreeSet::new();
    for cs in cases() {
        let (_, c) = all.get(cs.routine).unwrap_or_else(|| panic!("no contract for {}", cs.routine));
        // `ei`: on afterwards even if off before; otherwise the state the
        // Kit runs in (on) is kept.
        let ei = c.ints == Some(zxc_contract::Ints::Ei);
        let r = kit.run(kit.sym(cs.routine) + cs.offset, !ei, &*cs.setup);
        let kept = changed(&r) & c.preserved();
        if !kept.is_empty() {
            bad.push(format!("{} ({}): changed {kept}, which its contract keeps", cs.routine, cs.what));
        }
        if !r.after.iff1 {
            bad.push(format!("{} ({}): interrupts off on return", cs.routine, cs.what));
        }
        let declared = c.cost.as_ref().map(|x| x.to_string()).unwrap_or_else(|| "-".into());
        report.push(format!("{:<16} {:<28} {:>7} T  (contract {declared})", cs.routine, cs.what, r.t));
        if let Some(cost) = &c.cost {
            measured.insert(cs.routine);
            if !cost_holds(cost, r.t, cs.items) {
                bad.push(format!("{} ({}): {} T, contract cost {cost}", cs.routine, cs.what, r.t));
            }
        }
    }
    // spr_blit over every y and x & 7: the declared range is the extremes.
    let blit = &all["spr_blit"].1;
    let (mut lo, mut hi) = (u64::MAX, 0);
    for y in 0..=176u16 {
        for x in [0u16, 3, 7, 232, 239] {
            let r = kit.run(kit.sym("spr_blit"), false, &|c| {
                c.cpu.bc = x << 8 | y;
                c.cpu.hl = c.sym("gfx_ship");
            });
            assert!((changed(&r) & blit.preserved()).is_empty(), "spr_blit {x},{y}: {}", changed(&r));
            (lo, hi) = (lo.min(r.t), hi.max(r.t));
        }
    }
    report.push(format!("spr_blit         every y, x 0/3/7/232/239     {lo}..{hi} T (contract {})", blit.cost.as_ref().unwrap()));
    let c = blit.cost.as_ref().unwrap();
    if (lo, hi) != (c.min as u64, c.max as u64) {
        bad.push(format!("spr_blit: {lo}..{hi} T over every position, contract {c}"));
    }
    for (name, (_, c)) in &all {
        if let Some(cost) = &c.cost
            && !measured.contains(name.as_str())
        {
            bad.push(format!("{name}: cost {cost} declared but not measured here"));
        }
    }
    eprintln!("{}", report.join("\n"));
    assert!(bad.is_empty(), "{} problems:\n{}", bad.len(), bad.join("\n"));
}

/// Costs the Kit's prose and README quote (no contract: they depend on
/// the map, the queue or the hook), measured the same way: map cells all
/// glyphs or all blank (glyph 0, the cheaper copy).
#[test]
fn prose_costs() {
    let kit = Kit::new();
    let t = |name: &str, setup: &dyn Fn(&mut Ctx)| kit.run(kit.sym(name), true, setup).t;
    // TILEMAP cells cols x rows from (col, row) set to glyph g.
    fn tiles(c: &mut Ctx, col: u8, row: u8, cols: u8, rows: u8, g: u8) {
        let map = c.sym("TILEMAP");
        for r in row..row + rows {
            for k in col..col + cols {
                c.put(map + cell(k, r), &[g]);
            }
        }
    }
    let (mut report, mut bad) = (Vec::new(), Vec::new());
    let mut row = |what: String, want: u64, v: u64| {
        report.push(format!("{what:<44} {v:>6} T"));
        if v != want {
            bad.push(format!("{what}: {v} T, the prose says {want} T"));
        }
    };
    row("kit_isr, isr_hook = RET".into(), 325, t("kit_isr", &|c| c.poke("isr_hook", 0xC9)));
    // bg_draw_list: 115 T + 139 per attribute (228 under a sprite), 548 per glyph.
    for n in [1u8, 8] {
        let list = |glyph: bool, owned: bool| {
            move |c: &mut Ctx| {
                for i in 0..n {
                    let at = cell(i, 10);
                    c.put(SCRATCH + 2 * i as u16, &[at as u8, (at >> 8) as u8 | if glyph { 0x80 } else { 0 }]);
                    if owned {
                        let own = c.sym("SPR_OWN0") + at;
                        c.put(own, &[1]);
                    }
                }
                c.cpu.af = (n as u16) << 8;
                c.cpu.hl = SCRATCH;
            }
        };
        let n64 = n as u64;
        row(format!("bg_draw_list, {n} attributes"), 115 + 139 * n64, t("bg_draw_list", &list(false, false)));
        row(format!("bg_draw_list, {n} under a sprite"), 115 + 228 * n64, t("bg_draw_list", &list(false, true)));
        row(format!("bg_draw_list, {n} glyphs"), 115 + 548 * n64, t("bg_draw_list", &list(true, false)));
    }
    // bg_apply: 159 T (double 300 T), + 100 T per list with entries.
    let queue = |n: u8, double: bool| {
        move |c: &mut Ctx| {
            let q = c.sym("bgq_cur");
            let list = c.peek(q) as u16 | (c.peek(q + 1) as u16) << 8;
            for i in 0..n {
                let at = cell(i, 10);
                c.put(list + 2 * i as u16, &[at as u8, (at >> 8) as u8]);
            }
            c.poke("bgq_n", n);
            c.poke("bgq_pn", 0);
            c.poke("bgq_full", 0);
            c.poke("db_on", double as u8);
        }
    };
    row("bg_apply, nothing queued".into(), 159, t("bg_apply", &queue(0, false)));
    row("bg_apply, 1 attribute".into(), 159 + 100 + 139, t("bg_apply", &queue(1, false)));
    row("bg_apply, 8 attributes".into(), 159 + 100 + 8 * 139, t("bg_apply", &queue(8, false)));
    row("bg_apply, nothing queued, double".into(), 300, t("bg_apply", &queue(0, true)));
    row("bg_apply, 1 attribute, double".into(), 300 + 100 + 139, t("bg_apply", &queue(1, true)));
    for (g, k) in [(1u8, "glyphs"), (0, "blank")] {
        let blank = g == 0;
        // About 325 T a cell (blank 235 T).
        let v = t("bg_draw_rows", &|c| {
            tiles(c, 0, 10, 32, 1, g);
            c.cpu.bc = 10;
            c.cpu.de = 1;
        });
        let per = if blank { 235 } else { 325 };
        row(format!("bg_draw_rows, 1 row, {k}: ~{per} a cell"), per, (v as f64 / 32.0 / 5.0).round() as u64 * 5);
        row(format!("bg_restore 3x3, {k}"), if blank { 3817 } else { 4663 }, t("bg_restore", &|c| {
            tiles(c, 4, 6, 3, 3, g);
            c.cpu.bc = 4 << 8 | 6;
            c.cpu.de = 3 << 8 | 3;
        }));
        row(format!("bg_restore_px 3 columns, line 48, {k}"), if blank { 1919 } else { 2483 }, t("bg_restore_px", &|c| {
            tiles(c, 4, 6, 3, 2, g);
            c.cpu.bc = 4 << 8 | 48;
            c.cpu.de = 3 << 8;
        }));
        row(format!("bg_restore_px 3 columns, line 51, {k}"), if blank { 2598 } else { 3180 }, t("bg_restore_px", &|c| {
            tiles(c, 4, 6, 3, 3, g);
            c.cpu.bc = 4 << 8 | 51;
            c.cpu.de = 3 << 8;
        }));
        row(format!("spr_unblit x 64, y 40, {k}"), if blank { 1307 } else { 1667 }, t("spr_unblit", &|c| {
            tiles(c, 8, 5, 3, 3, g);
            c.cpu.bc = 64 << 8 | 40;
        }));
        row(format!("spr_unblit x 67, y 43, {k}"), if blank { 2173 } else { 2719 }, t("spr_unblit", &|c| {
            tiles(c, 8, 5, 3, 3, g);
            c.cpu.bc = 67 << 8 | 43;
        }));
    }
    // attr_restore: 45 T a cell + 147 T a row + 5; spr_colour (no
    // SPR_PAINT): 175 T + 219 T a row + 76 T a cell.
    for (cols, rows) in [(1u8, 1u8), (3, 1), (3, 3)] {
        let (w, h) = (cols as u64, rows as u64);
        row(format!("attr_restore {cols}x{rows}"), 5 + 147 * h + 45 * w * h, t("attr_restore", &|c| {
            c.cpu.bc = 4 << 8 | 6;
            c.cpu.de = (cols as u16) << 8 | rows as u16;
        }));
        row(format!("spr_colour {cols}x{rows}"), 175 + 219 * h + 76 * w * h, t("spr_colour", &|c| {
            c.cpu.ix = c.sym("SPR_TAB");
            c.cpu.bc = 4 << 8 | 6;
            c.cpu.de = (cols as u16) << 8 | rows as u16;
        }));
    }
    row("read_input, keys, none pressed".into(), 533, t("read_input", &|c| c.poke("in_mode", 0)));
    eprintln!("{}", report.join("\n"));
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// ERGONOMICS F14: no Kit parameter, output or callback parameter is
/// named like a BASIC word (Boriel's reserved words and the library
/// functions a game may include) or a C keyword: the names show in kit.h,
/// kit.bas, the docs and hover, and zxbc rejects reserved words.
#[test]
fn kit_names_are_not_basic_or_c_words() {
    const BASIC: &[&str] = &[
        "abs", "acs", "and", "as", "asm", "asn", "at", "atn", "attr", "beep", "bin", "bold", "border", "bright", "byref", "byval", "cast", "chr", "circle", "cls",
        "code", "const", "continue", "cos", "csrlin", "data", "declare", "dim", "do", "draw", "else", "elseif", "end", "erase", "exit", "exp", "fastcall", "flash",
        "for", "function", "go", "gosub", "goto", "hex", "if", "in", "ink", "inkey", "input", "int", "inverse", "italic", "lbound", "len", "let", "line", "ln",
        "load", "loop", "mod", "next", "not", "on", "or", "out", "over", "paper", "pause", "peek", "pi", "plot", "point", "poke", "pos", "print", "randomize",
        "read", "redim", "rem", "restore", "return", "rnd", "save", "screen", "sgn", "shl", "shr", "sin", "sqr", "stdcall", "step", "stop", "str", "sub", "tab",
        "tan", "then", "to", "type", "ubound", "until", "usr", "val", "verify", "wend", "while", "xor",
    ];
    const C: &[&str] = &[
        "auto", "break", "case", "char", "const", "continue", "default", "do", "double", "else", "enum", "extern", "float", "for", "goto", "if", "int", "long",
        "register", "return", "short", "signed", "sizeof", "static", "struct", "switch", "typedef", "union", "unsigned", "void", "volatile", "while", "bool",
    ];
    let dir = games_dir().join("kit");
    let mut bad = Vec::new();
    let mut files: Vec<_> = std::fs::read_dir(&dir).unwrap().filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "asm")).collect();
    files.sort();
    for f in files {
        let text = std::fs::read_to_string(&f).unwrap();
        let d = zxc_contract::parse_source(&text);
        let name = f.file_name().unwrap().to_string_lossy().to_string();
        for c in d.contracts.iter().chain(&d.callbacks) {
            for p in c.inputs.iter().chain(&c.outputs) {
                let n = p.name.to_ascii_lowercase();
                if BASIC.contains(&n.as_str()) || C.contains(&n.as_str()) {
                    bad.push(format!("{name}:{} {}: {}", c.line, c.name, p.name));
                }
            }
        }
    }
    assert!(bad.is_empty(), "parameters named like BASIC or C words:\n{}", bad.join("\n"));
}
