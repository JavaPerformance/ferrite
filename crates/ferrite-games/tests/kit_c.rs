//! Every Kit routine called from C through the generated `kit.h`.
//!
//! A C program (generated here from the Kit's contracts) calls each
//! routine once with known arguments, some constants and some from
//! globals, keeps a value across the call and stores every output: the
//! result and the outputs after it, through pointers. It is built as a
//! Kit project (games/kit/demo-c with this `main.c`) and run on a flat
//! Z80 where each Kit routine is a stub: at its entry the test checks
//! that every input is in the register the contract names, then writes
//! known outputs, scrambles everything else the contract says may change
//! and returns. Afterwards the globals must hold the outputs and the
//! kept values. So the bindings, the register shapes (IX and flag
//! results, extra outputs, the default ABI's callee-saved IX/IY) and the
//! compiler's save/restore around each call are all checked, without
//! running the Kit itself (the C demo does that, tests/kit.rs).

use std::collections::{BTreeMap, HashSet};

use ferrite_games::demo;
use zx::z80::{Bus, Z80};
use zxc_contract::bind::{Style, c_type, callable};
use zxc_contract::{CType, Contract, Loc};

struct Flat {
    mem: Vec<u8>,
}

impl Bus for Flat {
    fn fetch(&mut self, a: u16, _ir: u16) -> u8 {
        self.mem[a as usize]
    }
    fn read(&mut self, a: u16) -> u8 {
        self.mem[a as usize]
    }
    fn write(&mut self, a: u16, v: u8) {
        if a >= 0x4000 {
            self.mem[a as usize] = v;
        }
    }
    fn internal(&mut self, _a: u16, _n: u32) {}
    fn input(&mut self, _p: u16) -> u8 {
        0xFF
    }
    fn output(&mut self, _p: u16, _v: u8) {}
    fn int_ack(&mut self) -> u8 {
        0xFF
    }
    fn int_line(&mut self) -> bool {
        false
    }
}

/// A test value for argument or output `k` of routine `i`, `bytes` wide.
fn value(i: usize, k: usize, bytes: u8) -> u32 {
    let x = (i as u32 * 7 + k as u32 * 13 + 1).wrapping_mul(0x9E37_79B1);
    match bytes {
        1 => x >> 24,
        2 => (x >> 16) | 0x4000, // pointers into RAM (stores through them are harmless)
        _ => x,
    }
}

/// The value routine `i` gives for output `j` (bools 0 or 1).
fn out_value(i: usize, j: usize, t: &CType) -> u32 {
    let v = value(i, 100 + j, width(t));
    if *t == CType::Bool { v & 1 } else { v }
}

fn width(t: &CType) -> u8 {
    match t {
        CType::U8 | CType::I8 | CType::Bool | CType::Char => 1,
        CType::U32 | CType::I32 | CType::Fixed => 4,
        _ => 2,
    }
}

fn reg8(c: &Z80, r: &str) -> u8 {
    match r {
        "A" => (c.af >> 8) as u8,
        "B" => (c.bc >> 8) as u8,
        "C" => c.bc as u8,
        "D" => (c.de >> 8) as u8,
        "E" => c.de as u8,
        "H" => (c.hl >> 8) as u8,
        "L" => c.hl as u8,
        _ => panic!("{r}"),
    }
}

fn set8(c: &mut Z80, r: &str, v: u8) {
    let v = v as u16;
    match r {
        "A" => c.af = c.af & 0xFF | v << 8,
        "B" => c.bc = c.bc & 0xFF | v << 8,
        "C" => c.bc = c.bc & 0xFF00 | v,
        "D" => c.de = c.de & 0xFF | v << 8,
        "E" => c.de = c.de & 0xFF00 | v,
        "H" => c.hl = c.hl & 0xFF | v << 8,
        "L" => c.hl = c.hl & 0xFF00 | v,
        _ => panic!("{r}"),
    }
}

fn reg16<'a>(c: &'a mut Z80, r: &str) -> &'a mut u16 {
    match r {
        "BC" => &mut c.bc,
        "DE" => &mut c.de,
        "HL" => &mut c.hl,
        "IX" => &mut c.ix,
        "IY" => &mut c.iy,
        _ => panic!("{r}"),
    }
}

/// The flag mask and the value making condition `cond` true.
fn flag(cond: zxc_contract::Cond, on: bool) -> (u8, u8) {
    use zxc_contract::Cond::*;
    let (mask, set_when_true) = match cond {
        Z => (0x40, true),
        Nz => (0x40, false),
        C => (0x01, true),
        Nc => (0x01, false),
        Pe => (0x04, true),
        Po => (0x04, false),
        M => (0x80, true),
        P => (0x80, false),
    };
    (mask, if on == set_when_true { mask } else { 0 })
}

/// Kit's modules (games/kit/README.md): built in a program of their
/// own, with core.
const KIT_SUPPORT: [&str; 6] = ["maths", "pixel", "frame", "sched", "bank", "wire"];
/// Kit's arcade core: a third program (with what it uses).
const SPRITE_ACTORS: [&str; 3] = ["sprite_frames", "collide", "actor"];

#[test]
fn every_kit_routine_from_c() {
    // Every module in the Kit, in three programs (all of it no longer
    // fits below the fast blocks): the base Kit's modules, core with Kit's,
    // Kit's with what they use.
    let p = demo::project_c();
    let all = zxc::kit::find_modules("..", &|f| p.read(f), &|d| p.list(d)).unwrap_or_else(|e| panic!("{e:?}"));
    let names: Vec<String> = all.iter().map(|md| md.name.clone()).collect();
    let base_kit: Vec<String> =
        names.iter().filter(|n| ![&KIT_SUPPORT[..], &SPRITE_ACTORS, &TILE_MAPS, &FRONT_END, &SCROLLING, &FLIGHT_KIT, &ISOMETRIC, &PERIPHERALS, &ROAD_RENDER].iter().any(|k| k.contains(&n.as_str()))).cloned().collect();
    let kit_support: Vec<String> = names.iter().filter(|n| *n == "core" || KIT_SUPPORT.contains(&n.as_str())).cloned().collect();
    let sprite_actors: Vec<String> = SPRITE_ACTORS.iter().map(|n| n.to_string()).collect();
    let tile_maps: Vec<String> = TILE_MAPS.iter().map(|n| n.to_string()).collect();
    let front_end: Vec<String> = FRONT_END.iter().map(|n| n.to_string()).collect();
    let scrolling: Vec<String> = SCROLLING.iter().map(|n| n.to_string()).collect();
    let flight_kit: Vec<String> = names.iter().filter(|n| FLIGHT_KIT.contains(&n.as_str())).cloned().collect();
    let isometric: Vec<String> = names.iter().filter(|n| ISOMETRIC.contains(&n.as_str())).cloned().collect();
    let peripherals: Vec<String> = names.iter().filter(|n| PERIPHERALS.contains(&n.as_str())).cloned().collect();
    let road_render: Vec<String> = names.iter().filter(|n| ROAD_RENDER.contains(&n.as_str())).cloned().collect();
    assert_eq!(
        base_kit.len() + kit_support.len() + sprite_actors.len() + tile_maps.len() + front_end.len() + scrolling.len() + flight_kit.len() + isometric.len() + peripherals.len() + road_render.len(),
        names.len() + 1,
        "{names:?}"
    );
    // (Kit's road and scaled sprites: a program of their own, with
    // what they use)
    if !road_render.is_empty() {
        from_c(road_render);
    }
    // (Kit's add-ons first: two programs, all seven with what they use
    // do not fit)
    if !peripherals.is_empty() {
        from_c(peripherals[..4].to_vec());
        from_c(peripherals[4..].to_vec());
    }
    from_c(base_kit);
    from_c(kit_support);
    from_c(sprite_actors);
    from_c(tile_maps);
    from_c(front_end);
    // (two programs: all four with what they use do not fit)
    from_c(scrolling[..2].to_vec());
    from_c(scrolling[2..].to_vec());
    if !isometric.is_empty() {
        from_c(isometric);
    }
    // (Kit's in four programs, each calling its own modules' routines
    // (with the code of what they use): solid and flight; cells; world;
    // panel; more together do not fit)
    if !flight_kit.is_empty() {
        for part in [&["solid", "flight"][..], &["cells"], &["world"], &["panel"]] {
            from_c(flight_kit.iter().filter(|n| part.contains(&n.as_str())).cloned().collect());
        }
    }
}

/// Kit's maps and platforms (K4): a fourth program (with what they use).
const TILE_MAPS: [&str; 3] = ["bankres", "map", "plat"];
/// Kit's game framework (K5): a fifth program (with what it uses).
const FRONT_END: [&str; 7] = ["input2", "replay", "hiscore", "scene", "ui", "save", "front"];
/// Kit's scrolling, camera and bullets (K6): a sixth and a seventh
/// program (scroll and stamp; camera and script; with what they use).
const SCROLLING: [&str; 4] = ["scroll", "stamp", "camera", "script"];
/// Kit's flight modules (K7; those there are): an eighth program.
const FLIGHT_KIT: [&str; 5] = ["solid", "cells", "world", "flight", "panel"];
/// Kit's isometric rooms (K8): a ninth program.
const ISOMETRIC: [&str; 1] = ["iso"];
/// Kit's trick add-ons (K9): a tenth program (with what they use).
const PERIPHERALS: [&str; 7] = ["guard", "multi", "ulaplus", "mouse", "tsound", "drums", "b2slice"];
/// Kit's road and scaled sprites (K10): an eleventh program.
const ROAD_RENDER: [&str; 2] = ["road", "scale"];

/// `modules` and every module they use (what the build selects).
fn with_uses(all: &[zxc::kit::Module], modules: &[String]) -> HashSet<String> {
    let mut sel: HashSet<String> = modules.iter().cloned().collect();
    loop {
        let more: Vec<String> = all
            .iter()
            .filter(|m| sel.contains(&m.name))
            .flat_map(|m| m.decls.module.as_ref().map(|d| d.uses.clone()).unwrap_or_default())
            .filter(|u| !sel.contains(u))
            .collect();
        if more.is_empty() {
            return sel;
        }
        sel.extend(more);
    }
}

/// The C program calling every routine of `modules`, run with stubs.
fn from_c(modules: Vec<String>) {
    // The Kit as demo-c configures it, with these modules.
    let mut p = demo::project_c();
    let mut m = p.manifest().unwrap();
    let spec = m.kit.as_mut().unwrap();
    spec.modules = Some(modules.clone());
    // Only the settings of modules in this program (demo-c sets glyphs).
    let kit = zxc::kit::find_modules("..", &|f| p.read(f), &|d| p.list(d)).unwrap_or_else(|e| panic!("{e:?}"));
    let sel = with_uses(&kit, &modules);
    let configs: HashSet<String> = kit.iter().filter(|md| sel.contains(&md.name)).flat_map(|md| md.decls.configs.iter().map(|c| c.name.to_ascii_lowercase())).collect();
    spec.config.retain(|(n, _, _)| configs.contains(&n.to_ascii_lowercase()));
    // (K9's sound add-ons use sound without the demo's sources: their
    // note and instrument tables anywhere)
    if sel.contains("sound") && !modules.iter().any(|n| n == "sound") {
        for (k, v) in [("mus_instr", "$F000"), ("mus_notes", "$F100"), ("beep_notes", "$F200")] {
            spec.config.retain(|(n, _, _)| !n.eq_ignore_ascii_case(k));
            spec.config.push((k.into(), v.into(), 0));
        }
    }
    // Room for all of it: no heap, code from the end of the contended
    // blocks (timing does not matter here).
    m.compile.heap = Some(0);
    m.compile.org = Some(0x6600);
    // (demo-c's own main.c and asm sources need the base Kit's modules: an
    // empty main.c first, and the sources only with the base Kit.)
    if !modules.iter().any(|n| n == "sound") {
        m.sources.clear();
    }
    p.generated.insert("main.c".into(), b"int main(void)\n{\n    for (;;) {}\n}\n".to_vec());
    let kit = p.build(&m).unwrap_or_else(|e| panic!("{e}")).kit.unwrap();
    assert!(kit.binding_errors.is_empty(), "kit.h: {:?}", kit.binding_errors);
    let records: HashSet<String> = kit.modules.iter().flat_map(|m| m.decls.structs.iter().map(|s| s.name.clone())).collect();
    let st = Style::kit();
    // (Kit's programs call their own modules' routines only: those of
    // the modules they use are called in those modules' programs)
    let own = modules.iter().all(|n| FLIGHT_KIT.contains(&n.as_str()));
    let contracts: Vec<Contract> = kit
        .modules
        .iter()
        .filter(|m| !own || modules.contains(&m.name))
        .flat_map(|m| m.decls.contracts.iter().cloned())
        .filter(|c| callable(c).is_ok())
        .collect();

    // The C program.
    let asm_h = if m.sources.is_empty() { "" } else { "#include \"asm.h\"\n" };
    let mut c = format!("#include <stdint.h>\n#define KIT_INTERNAL\n#include \"kit.h\"\n{asm_h}\nuint16_t keep_in = 0x5A5A;\nuint16_t kept[200];\nvoid finished(void) {{}}\n\n");
    let mut calls = String::new();
    for (i, k) in contracts.iter().enumerate() {
        let n = st.name(&k.name);
        let mut args = Vec::new();
        for (j, q) in k.inputs.iter().enumerate() {
            let t = c_type(&q.ty, &st, &records);
            let v = value(i, j, width(&q.ty));
            // (Constants are checked against `requires`: these values
            // are arbitrary, so such routines get variables.)
            if j % 2 == 0 && k.requires.is_empty() {
                args.push(format!("({t})0x{v:X}"));
            } else {
                c += &format!("{} a_{i}_{j} = ({t})0x{v:X};\n", t.replace("void (*)(void)", "void *"));
                args.push(if t == "void (*)(void)" { format!("(void (*)(void))a_{i}_{j}") } else { format!("a_{i}_{j}") });
            }
        }
        for (j, q) in k.extra_outputs().iter().enumerate() {
            c += &format!("{} o_{i}_{j};\n", c_type(&q.ty, &st, &records));
            args.push(format!("&o_{i}_{j}"));
        }
        let call = format!("{n}({})", args.join(", "));
        let body = match k.outputs.first() {
            Some(r) => {
                c += &format!("{} r_{i};\n", c_type(&r.ty, &st, &records));
                format!("r_{i} = {call};")
            }
            None => format!("{call};"),
        };
        let noreturn = k.noreturn;
        c += &format!(
            "static void t_{i}(void)\n{{\n    uint16_t keep = keep_in + {i};\n    {body}\n    kept[{i}] = keep;\n}}\n"
        );
        if !noreturn {
            calls += &format!("    t_{i}();\n");
        }
    }
    c += &format!("\nint main(void)\n{{\n{calls}    finished();\n    for (;;) {{}}\n}}\n");
    p.generated.insert("main.c".into(), c.clone().into_bytes());
    // Every routine is called (the stubs check each call): no pasting
    // in, nothing left out.
    for k in ["strip", "inline"] {
        m.kit.as_mut().unwrap().config.push((k.into(), "0".into(), 0));
    }
    let b = p.build(&m).unwrap_or_else(|e| panic!("{e}\n{c}"));
    let syms: BTreeMap<String, u16> = b.output.symbols.iter().cloned().collect();
    let sym = |n: &str| *syms.get(n).unwrap_or_else(|| panic!("no symbol {n}"));

    // Run with stubs.
    let mut mem = vec![0u8; 65536];
    for (at, bytes) in b.build.image() {
        mem[at as usize..at as usize + bytes.len()].copy_from_slice(&bytes);
    }
    let mut bus = Flat { mem };
    let mut cpu = Z80::new();
    cpu.pc = b.output.entry.unwrap();
    let stubs: BTreeMap<u16, usize> = contracts.iter().enumerate().filter(|(_, k)| !k.noreturn).map(|(i, k)| (sym(&k.name), i)).collect();
    let done = sym("_finished");
    let mut called = vec![false; contracts.len()];
    let mut bad = Vec::new();
    let mut steps = 0u64;
    while cpu.pc != done {
        if let Some(&i) = stubs.get(&cpu.pc) {
            let k = &contracts[i];
            called[i] = true;
            // Inputs where the contract says.
            let mut stack_off = 2u16;
            for (j, q) in k.inputs.iter().enumerate() {
                let w = width(&q.ty);
                let want = value(i, j, w);
                let got: u32 = match &q.loc {
                    Loc::Reg8(r) => reg8(&cpu, r) as u32,
                    Loc::Reg16(r) => *reg16(&mut cpu, r) as u32,
                    Loc::Dehl => (cpu.de as u32) << 16 | cpu.hl as u32,
                    Loc::Bcde => (cpu.bc as u32) << 16 | cpu.de as u32,
                    Loc::Stack => {
                        let a = cpu.sp.wrapping_add(stack_off);
                        let rd = |o: u16| bus.mem[a.wrapping_add(o) as usize] as u32;
                        stack_off += if w == 4 { 4 } else { 2 };
                        match w {
                            1 => rd(0),
                            2 => rd(0) | rd(1) << 8,
                            _ => rd(0) | rd(1) << 8 | rd(2) << 16 | rd(3) << 24,
                        }
                    }
                    l => panic!("{}: input in {l}", k.name),
                };
                let mask = if w == 4 { u32::MAX } else { (1u32 << (w * 8)) - 1 };
                if got & mask != want & mask {
                    bad.push(format!("{}: input {} in {} is {got:X}, expected {want:X}", k.name, q.name, q.loc));
                }
            }
            // Scramble what may change, then the outputs.
            let ch = k.changed();
            let junk = 0xC3u8.wrapping_add(i as u8);
            for r in ["A", "B", "C", "D", "E", "H", "L"] {
                if ch.contains_item(r) {
                    set8(&mut cpu, r, junk);
                }
            }
            if ch.contains_item("F") {
                cpu.af = cpu.af & 0xFF00 | junk as u16;
            }
            for (r, v) in [("IX", &mut cpu.ix), ("IY", &mut cpu.iy)] {
                if ch.contains_item(&format!("{r}H")) {
                    *v = 0xDEAD;
                }
            }
            if ch.contains_item("A'") {
                cpu.af_alt = 0xBEEF;
            }
            if ch.contains_item("B'") {
                cpu.bc_alt = 0xBEEF;
                cpu.de_alt = 0xBEEF;
                cpu.hl_alt = 0xBEEF;
            }
            for (j, q) in k.outputs.iter().enumerate() {
                let v = out_value(i, j, &q.ty);
                match &q.loc {
                    Loc::Reg8(r) => set8(&mut cpu, r, v as u8),
                    Loc::Reg16(r) => *reg16(&mut cpu, r) = v as u16,
                    Loc::Dehl => (cpu.de, cpu.hl) = ((v >> 16) as u16, v as u16),
                    Loc::Bcde => (cpu.bc, cpu.de) = ((v >> 16) as u16, v as u16),
                    Loc::Flag(cond) => {
                        let (mask, bits) = flag(*cond, v & 1 != 0);
                        cpu.af = cpu.af & !(mask as u16) | bits as u16;
                    }
                    l => panic!("{}: output in {l}", k.name),
                }
            }
            // RET.
            let sp = cpu.sp;
            cpu.pc = bus.mem[sp as usize] as u16 | (bus.mem[sp.wrapping_add(1) as usize] as u16) << 8;
            cpu.sp = sp.wrapping_add(2);
            continue;
        }
        cpu.step(&mut bus);
        steps += 1;
        assert!(steps < 5_000_000, "the program did not finish (pc {:04X})", cpu.pc);
        assert!(cpu.pc >= 0x4000, "jumped into the ROM at {:04X}", cpu.pc);
    }
    // Outputs stored, kept values kept.
    let rd = |a: u16, w: u8| (0..w).fold(0u32, |v, k| v | (bus.mem[a.wrapping_add(k as u16) as usize] as u32) << (8 * k));
    for (i, k) in contracts.iter().enumerate() {
        if k.noreturn {
            continue;
        }
        if !called[i] {
            bad.push(format!("{}: not called", k.name));
            continue;
        }
        for (j, q) in k.outputs.iter().enumerate() {
            let w = width(&q.ty);
            let want = out_value(i, j, &q.ty);
            let at = if j == 0 { sym(&format!("_r_{i}")) } else { sym(&format!("_o_{i}_{}", j - 1)) };
            let got = rd(at, w);
            let want = if matches!(q.loc, Loc::Flag(_)) { want & 1 } else { want };
            if got != want {
                bad.push(format!("{}: output {} ({}) stored {got:X}, expected {want:X}", k.name, q.name, q.loc));
            }
        }
        let kept = rd(sym("_kept") + 2 * i as u16, 2);
        if kept != 0x5A5A + i as u32 {
            bad.push(format!("{}: a value kept across the call became {kept:X}", k.name));
        }
    }
    let n = contracts.iter().filter(|k| !k.noreturn).count();
    eprintln!("{n} Kit routines of {modules:?} called from C ({} bytes of code)", b.build.image().iter().map(|(_, b)| b.len()).sum::<usize>());
    assert!(bad.is_empty(), "{} problems:\n{}", bad.len(), bad.join("\n"));
}

/// `kit.bas` (the BASIC bindings) reads back: one DECLARE per callable
/// routine, named like kit.h's, the parameters the contract's inputs then
/// its further outputs (BYREF), the result its first output, and the
/// contract text the same contract.
#[test]
fn kit_bas_matches_the_contracts() {
    // (Kit's flight modules in a build of their own: with the rest
    // they do not fit)
    let p = demo::project_c();
    let all = zxc::kit::find_modules("..", &|f| p.read(f), &|d| p.list(d)).unwrap();
    let names: Vec<String> = all.iter().map(|md| md.name.clone()).collect();
    // (Kit's add-ons in two builds, as from_c; with maths, which every
    // build here configures)
    let peripherals: Vec<String> = names.iter().filter(|n| PERIPHERALS.contains(&n.as_str())).cloned().collect();
    if !peripherals.is_empty() {
        bas_matches(["screen".to_string(), "maths".to_string()].into_iter().chain(peripherals[..4].iter().cloned()).collect());
        bas_matches(["screen".to_string(), "maths".to_string()].into_iter().chain(peripherals[4..].iter().cloned()).collect());
    }
    bas_matches(
        names
            .iter()
            .filter(|n| !FLIGHT_KIT.contains(&n.as_str()) && !ISOMETRIC.contains(&n.as_str()) && !PERIPHERALS.contains(&n.as_str()) && !ROAD_RENDER.contains(&n.as_str()))
            .cloned()
            .collect(),
    );
    // (Kit's in a build of its own, with maths)
    let road_render: Vec<String> = names.iter().filter(|n| ROAD_RENDER.contains(&n.as_str())).cloned().collect();
    if !road_render.is_empty() {
        bas_matches(["screen".to_string(), "maths".to_string()].into_iter().chain(road_render).collect());
    }
    let flight_kit: Vec<String> = names.iter().filter(|n| FLIGHT_KIT.contains(&n.as_str())).cloned().collect();
    let isometric: Vec<String> = names.iter().filter(|n| ISOMETRIC.contains(&n.as_str())).cloned().collect();
    if !isometric.is_empty() {
        bas_matches(["screen".to_string()].into_iter().chain(isometric).collect());
    }
    if !flight_kit.is_empty() {
        bas_matches(["screen".to_string()].into_iter().chain(flight_kit).collect());
    }
}

fn bas_matches(modules: Vec<String>) {
    let mut p = demo::project_c();
    let mut m = p.manifest().unwrap();
    // (mx_recip only where maths is in the build: K8's iso uses core alone)
    let maths = {
        let kit = zxc::kit::find_modules("..", &|f| p.read(f), &|d| p.list(d)).unwrap();
        with_uses(&kit, &modules).contains("maths")
    };
    let every = modules.iter().any(|n| n == "actor");
    if !every {
        // (Kit's build: only its own settings and no demo sources)
        let kit = zxc::kit::find_modules("..", &|f| p.read(f), &|d| p.list(d)).unwrap();
        let sel = with_uses(&kit, &modules);
        let configs: HashSet<String> =
            kit.iter().filter(|md| sel.contains(&md.name)).flat_map(|md| md.decls.configs.iter().map(|c| c.name.to_ascii_lowercase())).collect();
        m.kit.as_mut().unwrap().config.retain(|(n, _, _)| configs.contains(&n.to_ascii_lowercase()));
        m.sources.clear();
        // (K9's sound add-ons use sound without the demo's sources: their
        // note and instrument tables anywhere)
        if sel.contains("sound") && !modules.iter().any(|n| n == "sound") {
            for (k, v) in [("mus_instr", "$F000"), ("mus_notes", "$F100"), ("beep_notes", "$F200")] {
                m.kit.as_mut().unwrap().config.retain(|(n, _, _)| !n.eq_ignore_ascii_case(k));
                m.kit.as_mut().unwrap().config.push((k.into(), v.into(), 0));
            }
        }
    }
    m.kit.as_mut().unwrap().modules = Some(modules);
    m.compile.heap = Some(0);
    m.compile.org = Some(0x6600);
    // Every module at once (no game takes them all) is more code than fits
    // between the contended blocks and the fast ones: this build is for
    // its bindings (kit.h compiled, kit.bas read back), so unreferenced
    // routines are left out (`strip`), and every module still declares
    // all of its routines and reserves all of its blocks.
    m.kit.as_mut().unwrap().config.push(("strip".into(), "1".into(), 0));
    // (with K6's modules too: maths without its reciprocal table, fewer
    // particles and actors)
    for (k, v) in [("mx_recip", "0"), ("pt_max", "4"), ("act_max", "2")] {
        if every || (k == "mx_recip" && maths) {
            m.kit.as_mut().unwrap().config.push((k.into(), v.into(), 0));
        }
    }
    p.generated.insert("main.c".into(), b"#define KIT_INTERNAL\n#include \"kit.h\"\nint main(void) { return 0; }\n".to_vec());
    let kit = p.build(&m).unwrap_or_else(|e| panic!("{e}")).kit.unwrap();
    let decls = zxc_contract::bind::read_basic(&kit.basic).unwrap_or_else(|e| panic!("kit.bas: {e}"));
    let st = Style::kit();
    // kit.bas's order: the public routines, the generated step routines
    // (kit_setup, ...), then the internal ones (under KIT_INTERNAL).
    let all: Vec<Contract> = kit.modules.iter().flat_map(|m| m.decls.contracts.iter().cloned()).filter(|c| callable(c).is_ok()).collect();
    let contracts: Vec<Contract> = all
        .iter()
        .filter(|c| !c.internal)
        .cloned()
        .chain(zxc_contract::parse_source(&kit.steps).contracts)
        .chain(all.iter().filter(|c| c.internal).cloned())
        .collect();
    assert_eq!(decls.len(), contracts.len(), "one DECLARE per callable routine");
    let mut bad = Vec::new();
    for (d, c) in decls.iter().zip(&contracts) {
        let again = zxc_contract::parse_source(&format!(";@ {}", d.contract));
        let again = again.contracts.first().unwrap_or_else(|| panic!("{}: CONTRACT does not parse: {:?}", d.name, again.errors));
        if d.name != st.name(&c.name) || again.to_line() != c.to_line() {
            bad.push(format!("{}: {} for {}", d.name, d.contract, c.to_line()));
        }
        // (An output named like an input is `name_out`.)
        let ins: Vec<&str> = c.inputs.iter().map(|q| q.name.as_str()).collect();
        let want: Vec<(String, bool)> = c
            .inputs
            .iter()
            .map(|q| (q.name.clone(), false))
            .chain(c.extra_outputs().iter().map(|q| (if ins.contains(&q.name.as_str()) { format!("{}_out", q.name) } else { q.name.clone() }, true)))
            .collect();
        let got: Vec<(String, bool)> = d.params.iter().map(|(n, _, r)| (n.clone(), *r)).collect();
        if got != want {
            bad.push(format!("{}: parameters {got:?}, expected {want:?}", d.name));
        }
        let records = HashSet::new();
        for ((_, t, _), q) in d.params.iter().zip(c.inputs.iter().chain(c.extra_outputs())) {
            if *t != zxc_contract::bind::basic_type(&q.ty, &st) {
                bad.push(format!("{}: {} AS {t} for {}", d.name, q.name, c_type(&q.ty, &st, &records)));
            }
        }
        if d.result.is_some() != !c.outputs.is_empty() {
            bad.push(format!("{}: result {:?} for {} outputs", d.name, d.result, c.outputs.len()));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
    eprintln!("kit.bas: {} declarations", decls.len());
}

/// The Kit's task scheduler (sched.asm) running C functions: kit.h's
/// `kit_task_fn` and `kit_fr_task`, a C function's address passed to
/// `kit_fr_task_add` and stored in a task's `routine` field, called by
/// `kit_fr_tasks` with A = the frames since the task last ran.
#[test]
fn c_functions_as_scheduled_tasks() {
    let main_c = "\
#include <stdint.h>
#include \"kit.h\"

uint8_t fast_runs, slow_runs, again_runs, done;
uint16_t fast_elapsed, slow_elapsed;

void fast(uint8_t elapsed)
{
    fast_runs++;
    fast_elapsed += elapsed;
}

static void slow(uint8_t elapsed)
{
    if (elapsed == 0) {
        again_runs++;
        return;
    }
    slow_runs++;
    slow_elapsed += elapsed;
}

int main(void)
{
    uint8_t i;
    kit_fr_task *t;
    kit_task_fn f = slow;
    kit_init();
    kit_fr_init(1);
    kit_fr_tasks_init();
    t = kit_fr_task_add(0, 1, 0);
    t->routine = fast;
    t = kit_fr_task_add(f, 4, 1);
    t->flags = KIT_FT_ON;
    for (i = 0; i < 40; i++)
        kit_fr_tasks(kit_fr_update(4));
    done = 1;
    for (;;) {
    }
}
";
    let mut p = demo::project_c();
    let mut m = p.manifest().unwrap();
    m.sources.clear();
    let k = m.kit.as_mut().unwrap();
    k.modules = Some(vec!["sched".into()]);
    k.config.clear();
    p.generated.insert("main.c".into(), main_c.as_bytes().to_vec());
    let b = p.build(&m).unwrap_or_else(|e| panic!("{e}"));
    let h = &b.generated.iter().find(|(p, _)| p == "build/include/kit.h").unwrap().1;
    assert!(h.contains("typedef void (*kit_task_fn)(uint8_t elapsed);"), "{h}");
    assert!(h.contains("    kit_task_fn routine; /* +0 */"), "{h}");
    assert!(h.contains("kit_fr_task *kit_fr_task_add(kit_task_fn routine, uint8_t period, uint8_t phase)"), "{h}");
    let sym = |n: &str| b.build.symbol(n).unwrap_or_else(|| panic!("no symbol {n}"));
    for model in [zx::Model::Spectrum48k, zx::Model::Spectrum128k] {
        let mut mc = zx::Machine::new(model);
        for _ in 0..100 {
            mc.run_frame();
        }
        for (at, bytes) in b.build.image() {
            for (i, x) in bytes.iter().enumerate() {
                mc.poke(at.wrapping_add(i as u16), *x);
            }
        }
        mc.cpu_mut().pc = b.build.entry;
        let mut frames = 0;
        while mc.peek(sym("_done")) == 0 && frames < 200 {
            mc.run_frame();
            frames += 1;
        }
        let rd = |n: &str| mc.peek(sym(n)) as u16;
        let rd16 = |n: &str| mc.peek(sym(n)) as u16 | (mc.peek(sym(n) + 1) as u16) << 8;
        let (fast, slow, again) = (rd("_fast_runs"), rd("_slow_runs"), rd("_again_runs"));
        eprintln!(
            "{model:?}: {frames} frames; fast ran {fast} times (elapsed {}), slow {slow} (elapsed {}), slow again {again}",
            rd16("_fast_elapsed"),
            rd16("_slow_elapsed")
        );
        assert_eq!(mc.peek(sym("_done")), 1, "{model:?}: the loop did not finish");
        assert_eq!(fast, 40, "{model:?}");
        assert!((9..=11).contains(&slow) && again == 0, "{model:?}: slow {slow}, again {again}");
        // Each run gets the frames since the last one: about 4 for slow.
        assert!(rd16("_fast_elapsed") >= 39 && rd16("_slow_elapsed") >= 4 * (slow - 1), "{model:?}");
    }
}
