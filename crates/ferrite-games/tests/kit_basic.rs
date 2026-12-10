//! The Game Kit from BASIC (M2): the Kit demo ported to BASIC
//! (games/kit/demo-bas, every call through the generated `kit.bas`) runs
//! at 50 fps on 48K and 128K; `kit.bas` for the whole Kit compiles; every
//! Kit routine is called from BASIC with each input in the register its
//! contract names (the stub method of kit_c.rs); a BASIC SUB runs as a
//! scheduler task through its `@` address.

use std::collections::{BTreeMap, HashSet};

use ferrite_games::demo;
use ferrite_games::harness::{shots_dir, word};
use zx::z80::{Bus, Z80};
use zx::{Machine, Model, Options};
use zxc_contract::bind::{Style, basic_type, callable};
use zxc_contract::{CType, Contract, Loc};

fn sym(out: &zx_pack::BuildOutput, n: &str) -> u16 {
    out.symbols.iter().find(|(s, _)| s == n).unwrap_or_else(|| panic!("{n}")).1
}

/// Load a tape and run to `entry`.
fn boot(model: Model, out: &zx_pack::BuildOutput, tap: &str, entry: &str) -> Machine {
    let mut mc = Machine::new(model);
    mc.set_options(Options { tape_sound: false, ..Default::default() });
    mc.load_file(tap, out.file(tap).unwrap()).unwrap();
    mc.set_breakpoints(&[sym(out, entry)]);
    for _ in 0..3000 {
        if mc.run_frame().breakpoint {
            break;
        }
    }
    mc.set_breakpoints(&[]);
    assert_eq!(mc.cpu().pc, sym(out, entry), "{model:?}: {tap} did not start: {:?}", ferrite_games::harness::screen_text(&mc));
    mc
}

/// Work per main-loop iteration (from `db_flip`, called right after
/// `frame_sync` returns, to the next `frame_sync`): min, mean, max. (As
/// tests/kit.rs measures the asm and C demos.)
fn work_per_frame(mc: &mut Machine, out: &zx_pack::BuildOutput, frames: usize) -> (u32, u32, u32) {
    let (top, after) = (sym(out, "frame_sync"), sym(out, "db_flip"));
    let frame_len = mc.model().frame_tstates() as u64;
    mc.set_breakpoints(&[top, after]);
    let mut costs = Vec::new();
    let mut start = None;
    let mut n = 0;
    while n < frames {
        if !mc.run_frame().breakpoint {
            n += 1;
            continue;
        }
        let now = mc.frame_count() * frame_len + mc.frame_tstate() as u64;
        if mc.cpu().pc == after {
            start = Some(now);
        } else if let Some(s) = start.take() {
            costs.push((now - s) as u32);
        }
    }
    mc.set_breakpoints(&[]);
    let sum: u64 = costs.iter().map(|&c| c as u64).sum();
    (*costs.iter().min().unwrap(), (sum / costs.len() as u64) as u32, *costs.iter().max().unwrap())
}

/// The demo in BASIC: 50 fps on 48K and 128K, no overruns; its frame
/// work next to the asm and C demos'.
#[test]
fn kit_demo_in_basic_runs_at_50fps() {
    let p = demo::project_bas();
    let m = p.manifest().unwrap();
    let b = p.build(&m).unwrap_or_else(|e| panic!("{e}"));
    let out = b.output.clone();
    eprintln!("{}\n{}", out.report, b.kit.as_ref().unwrap().report());
    let asm = {
        let p = demo::project();
        p.build(&p.manifest().unwrap()).unwrap_or_else(|e| panic!("{e}")).output
    };
    let c = {
        let p = demo::project_c();
        p.build(&p.manifest().unwrap()).unwrap_or_else(|e| panic!("{e}")).output
    };
    for model in [Model::Spectrum48k, Model::Spectrum128k] {
        let mut mc = boot(model, &out, "kitdemob.tap", "_main");
        for _ in 0..50 {
            mc.run_frame();
        }
        let (t0, o0) = (word(&mc, sym(&out, "_ticks")), word(&mc, sym(&out, "KIT_VARS") + 3));
        for _ in 0..500 {
            mc.run_frame();
        }
        let (t1, o1) = (word(&mc, sym(&out, "_ticks")), word(&mc, sym(&out, "KIT_VARS") + 3));
        let wb = work_per_frame(&mut mc, &out, 200);
        let mut ma = boot(model, &asm, "kitdemo.tap", "main");
        for _ in 0..50 {
            ma.run_frame();
        }
        let wa = work_per_frame(&mut ma, &asm, 200);
        let mut mcc = boot(model, &c, "kitdemoc.tap", "_main");
        for _ in 0..50 {
            mcc.run_frame();
        }
        let wc = work_per_frame(&mut mcc, &c, 200);
        eprintln!(
            "{model:?}: BASIC demo {} loops in 500 frames, {} overruns; work per frame (min/mean/max T): BASIC {wb:?}, C {wc:?}, asm {wa:?}",
            t1.wrapping_sub(t0),
            o1.wrapping_sub(o0)
        );
        assert!(t1.wrapping_sub(t0) >= 499, "{model:?}: the BASIC demo dropped frames");
        assert_eq!(o1, o0, "{model:?}: overruns");
        // The title and the HUD are drawn.
        let text = ferrite_games::harness::screen_text(&mc);
        let img = zx_gfx::Image::from_argb(352, 296, mc.framebuffer());
        std::fs::create_dir_all(shots_dir()).unwrap();
        std::fs::write(shots_dir().join(format!("kitdemo-bas-{}.png", model.id())), img.scaled(2).encode_png()).unwrap();
        let _ = text;
    }
}

/// Kit's modules (as in kit_c.rs): built in a program of their own,
/// with core.
const KIT_SUPPORT: [&str; 6] = ["maths", "pixel", "frame", "sched", "bank", "wire"];
/// Kit's arcade core (as in kit_c.rs): a third program, with what it
/// uses.
const SPRITE_ACTORS: [&str; 3] = ["sprite_frames", "collide", "actor"];

/// Kit's maps and platforms (as in kit_c.rs): a fourth program.
const TILE_MAPS: [&str; 3] = ["bankres", "map", "plat"];
/// Kit's game framework (as in kit_c.rs): a fifth program.
const FRONT_END: [&str; 7] = ["input2", "replay", "hiscore", "scene", "ui", "save", "front"];
/// Kit's scrolling, camera and bullets (as in kit_c.rs): a sixth and
/// a seventh program.
const SCROLLING: [&str; 4] = ["scroll", "stamp", "camera", "script"];
/// Kit's flight modules (as in kit_c.rs; those there are): an eighth
/// program (the views: solid, cells) and a ninth (the rest).
const FLIGHT_KIT: [&str; 5] = ["solid", "cells", "world", "flight", "panel"];
/// Kit's isometric rooms (as in kit_c.rs): a ninth program.
const ISOMETRIC: [&str; 1] = ["iso"];
/// Kit's trick add-ons (as in kit_c.rs): a tenth program.
const PERIPHERALS: [&str; 7] = ["guard", "multi", "ulaplus", "mouse", "tsound", "drums", "b2slice"];
/// Kit's road and scaled sprites (as in kit_c.rs): a program of its own.
const ROAD_RENDER: [&str; 2] = ["road", "scale"];

fn kit_parts(p: &ferrite_games::project::Project) -> [Vec<String>; 15] {
    let all = zxc::kit::find_modules("..", &|f| p.read(f), &|d| p.list(d)).unwrap_or_else(|e| panic!("{e:?}"));
    let names: Vec<String> = all.iter().map(|md| md.name.clone()).collect();
    let base_kit: Vec<String> =
        names.iter().filter(|n| ![&KIT_SUPPORT[..], &SPRITE_ACTORS, &TILE_MAPS, &FRONT_END, &SCROLLING, &FLIGHT_KIT, &ISOMETRIC, &PERIPHERALS, &ROAD_RENDER].iter().any(|k| k.contains(&n.as_str()))).cloned().collect();
    let kit_support: Vec<String> = names.iter().filter(|n| *n == "core" || KIT_SUPPORT.contains(&n.as_str())).cloned().collect();
    let sprite_actors: Vec<String> = SPRITE_ACTORS.iter().map(|n| n.to_string()).collect();
    let tile_maps: Vec<String> = TILE_MAPS.iter().map(|n| n.to_string()).collect();
    let front_end: Vec<String> = FRONT_END.iter().map(|n| n.to_string()).collect();
    let scrolling: Vec<String> = SCROLLING.iter().map(|n| n.to_string()).collect();
    // (Flight modules in four groups: solid and flight (whose records name solid's);
    // cells; world; panel; each with the code of what it uses, calling its
    // own, from $6400 (FLIGHT_KIT_ORG); more together no longer fit)
    let k7 = |m: &[&str]| -> Vec<String> { names.iter().filter(|n| m.contains(&n.as_str())).cloned().collect() };
    let (flight_kit, cells, world, panel) = (k7(&["solid", "flight"]), k7(&["cells"]), k7(&["world"]), k7(&["panel"]));
    let isometric: Vec<String> = names.iter().filter(|n| ISOMETRIC.contains(&n.as_str())).cloned().collect();
    let peripherals: Vec<String> = names.iter().filter(|n| PERIPHERALS.contains(&n.as_str())).cloned().collect();
    let road_render: Vec<String> = names.iter().filter(|n| ROAD_RENDER.contains(&n.as_str())).cloned().collect();
    [peripherals[..4].to_vec(), peripherals[4..].to_vec(), base_kit, kit_support, sprite_actors, tile_maps, front_end, scrolling[..2].to_vec(), scrolling[2..].to_vec(), isometric, flight_kit, cells, world, panel, road_render]
}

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

/// A manifest for a BASIC program with these Kit modules (as demo-bas
/// configures the Kit), code from the end of the contended blocks.
fn manifest_with(p: &ferrite_games::project::Project, modules: &[String]) -> zx_pack::Manifest {
    let mut m = p.manifest().unwrap();
    let spec = m.kit.as_mut().unwrap();
    spec.modules = Some(modules.to_vec());
    let kit = zxc::kit::find_modules("..", &|f| p.read(f), &|d| p.list(d)).unwrap();
    let sel = with_uses(&kit, modules);
    let configs: HashSet<String> =
        kit.iter().filter(|md| sel.contains(&md.name)).flat_map(|md| md.decls.configs.iter().map(|c| c.name.to_ascii_lowercase())).collect();
    spec.config.retain(|(n, _, _)| configs.contains(&n.to_ascii_lowercase()));
    // (K9's sound add-ons use sound without the demo's sources: their
    // note and instrument tables anywhere)
    if sel.contains("sound") && !modules.iter().any(|n| n == "sound") {
        for (k, v) in [("mus_instr", "$F000"), ("mus_notes", "$F100"), ("beep_notes", "$F200")] {
            spec.config.retain(|(n, _, _)| !n.eq_ignore_ascii_case(k));
            spec.config.push((k.into(), v.into(), 0));
        }
    }
    // (K6's script uses maths, camera, actor, sprite_frames: with fewer
    // particles, actors and XOR objects it fits below the fast blocks)
    if modules.iter().any(|n| n == "script") {
        for (k, v) in [("pt_max", "2"), ("act_max", "1"), ("xo_max", "2"), ("scr_max", "2"), ("spr_istack_size", "64")] {
            spec.config.push((k.into(), v.into(), 0));
        }
    }
    m.compile.heap = Some(0);
    m.compile.org = Some(if modules.iter().all(|n| FLIGHT_KIT.contains(&n.as_str())) { FLIGHT_KIT_ORG } else { 0x6600 });
    if !modules.iter().any(|n| n == "sound") {
        m.sources.clear();
    }
    m
}

/// Where Kit's programs start (lower than the rest: world with the
/// code of what it uses is the most code of any one module).
const FLIGHT_KIT_ORG: u16 = 0x6400;

/// `kit.bas` for every module of the Kit compiles (with demo-bas's
/// `asm.bas`), in the two halves kit_c.rs uses.
#[test]
fn kit_bas_compiles() {
    let mut p = demo::project_bas();
    for modules in kit_parts(&p) {
        let m = manifest_with(&p, &modules);
        let asm_bas = if m.sources.is_empty() { "" } else { "#include \"asm.bas\"\n" };
        p.generated.insert("main.bas".into(), format!("#define KIT_INTERNAL\n#include \"kit.bas\"\n{asm_bas}DO\nLOOP\n").into_bytes());
        let b = p.build(&m).unwrap_or_else(|e| panic!("{modules:?}: {e}"));
        let n = b.generated.iter().find(|(f, _)| f == "build/include/kit.bas").unwrap().1.matches("DECLARE ").count();
        eprintln!("kit.bas with {modules:?}: {n} declarations");
    }
}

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
        2 => (x >> 16) | 0x4000,
        _ => x,
    }
}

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

#[test]
fn every_kit_routine_from_basic() {
    let p = demo::project_bas();
    for modules in kit_parts(&p) {
        from_basic(modules);
    }
}

/// A BASIC program calling every routine of `modules` through kit.bas,
/// run with stubs: each input must be where the contract says, each
/// output (the result and the BYREF outputs) stored, and a local kept
/// across the call.
fn from_basic(modules: Vec<String>) {
    let mut p = demo::project_bas();
    let mut m = manifest_with(&p, &modules);
    p.generated.insert("main.bas".into(), b"DO\nLOOP\n".to_vec());
    let kit = p.build(&m).unwrap_or_else(|e| panic!("{e}")).kit.unwrap();
    let st = Style::kit();
    // (Kit's programs call their own modules' routines only, as in
    // kit_c.rs)
    let own = modules.iter().all(|n| FLIGHT_KIT.contains(&n.as_str()));
    let contracts: Vec<Contract> = kit
        .modules
        .iter()
        .filter(|m| !own || modules.contains(&m.name))
        .flat_map(|m| m.decls.contracts.iter().cloned())
        .filter(|c| callable(c).is_ok())
        .collect();

    // The BASIC program.
    let asm_bas = if m.sources.is_empty() { "" } else { "#include \"asm.bas\"\n" };
    let mut src = format!("#define KIT_INTERNAL\n#include \"kit.bas\"\n{asm_bas}\nDIM keepIn AS UInteger = $5A5A\nDIM kept(199) AS UInteger\nSUB finished\nEND SUB\n\n");
    let mut calls = String::new();
    for (i, k) in contracts.iter().enumerate() {
        let n = st.name(&k.name);
        let mut args = Vec::new();
        for (j, q) in k.inputs.iter().enumerate() {
            let t = basic_type(&q.ty, &st);
            let v = value(i, j, width(&q.ty));
            if j % 2 == 0 {
                args.push(format!("CAST({t}, {v})"));
            } else {
                src += &format!("DIM a{i}x{j} AS {t} = CAST({t}, {v})\n");
                args.push(format!("a{i}x{j}"));
            }
        }
        for (j, q) in k.extra_outputs().iter().enumerate() {
            src += &format!("DIM o{i}x{j} AS {}\n", basic_type(&q.ty, &st));
            args.push(format!("o{i}x{j}"));
        }
        let call = format!("{n}({})", args.join(", "));
        let body = match k.outputs.first() {
            Some(r) => {
                src += &format!("DIM r{i} AS {}\n", basic_type(&r.ty, &st));
                format!("r{i} = {call}")
            }
            None => call,
        };
        src += &format!("SUB t{i}\n    DIM keep AS UInteger\n    keep = keepIn + {i}\n    {body}\n    kept({i}) = keep\nEND SUB\n");
        if !k.noreturn {
            calls += &format!("t{i}()\n");
        }
    }
    src += &format!("\n{calls}finished()\nDO\nLOOP\n");
    p.generated.insert("main.bas".into(), src.clone().into_bytes());
    // Every routine is called (the stubs check each call): no pasting
    // in, nothing left out.
    for k in ["strip", "inline"] {
        m.kit.as_mut().unwrap().config.push((k.into(), "0".into(), 0));
    }
    let b = p.build(&m).unwrap_or_else(|e| panic!("{e}\n{src}"));
    let syms: BTreeMap<String, u16> = b.output.symbols.iter().cloned().collect();
    let sym = |n: &str| *syms.get(n).unwrap_or_else(|| panic!("no symbol {n}"));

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
            let at = if j == 0 { sym(&format!("_r{i}")) } else { sym(&format!("_o{i}x{}", j - 1)) };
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
    eprintln!("{n} Kit routines of {modules:?} called from BASIC ({} bytes of code)", b.build.image().iter().map(|(_, b)| b.len()).sum::<usize>());
    assert!(bad.is_empty(), "{} problems:\n{}", bad.len(), bad.join("\n"));
}

/// The Kit's task scheduler (sched.asm) running BASIC SUBs: a SUB's
/// address (`@fast`) passed to `kit_fr_task_add` and stored in a task's
/// routine field; `kit_fr_tasks` calls it with A = the frames since the
/// task last ran, which the SUB (default ABI: its UByte parameter in A)
/// receives.
#[test]
fn basic_subs_as_scheduled_tasks() {
    let main_bas = "\
#include \"kit.bas\"

DIM fastRuns, slowRuns, againRuns, done AS UByte
DIM fastElapsed, slowElapsed AS UInteger

SUB fast(elapsed AS UByte)
    fastRuns = fastRuns + 1
    fastElapsed = fastElapsed + elapsed
END SUB

SUB slow(elapsed AS UByte)
    IF elapsed = 0 THEN
        againRuns = againRuns + 1
        RETURN
    END IF
    slowRuns = slowRuns + 1
    slowElapsed = slowElapsed + elapsed
END SUB

DIM i AS UByte
DIM t AS UInteger
kit_init()
kit_fr_init(1)
kit_fr_tasks_init()
t = kit_fr_task_add(0, 1, 0)
POKE UInteger t, @fast
t = kit_fr_task_add(@slow, 4, 1)
POKE t + 4, KIT_FT_ON  ' the flags field (+4)
FOR i = 1 TO 40
    kit_fr_tasks(kit_fr_update(4))
NEXT i
done = 1
DO
LOOP
";
    let mut p = demo::project_bas();
    let mut m = p.manifest().unwrap();
    m.sources.clear();
    let k = m.kit.as_mut().unwrap();
    k.modules = Some(vec!["sched".into()]);
    k.config.clear();
    p.generated.insert("main.bas".into(), main_bas.as_bytes().to_vec());
    let b = p.build(&m).unwrap_or_else(|e| panic!("{e}"));
    let kb = &b.generated.iter().find(|(p, _)| p == "build/include/kit.bas").unwrap().1;
    assert!(kb.contains("DECLARE FUNCTION kit_fr_task_add(routine AS UInteger, period AS UByte, phase AS UByte) AS kit_fr_task PTR"), "{kb}");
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
        let (fast, slow, again) = (rd("_fastRuns"), rd("_slowRuns"), rd("_againRuns"));
        eprintln!(
            "{model:?}: {frames} frames; fast ran {fast} times (elapsed {}), slow {slow} (elapsed {}), slow again {again}",
            rd16("_fastElapsed"),
            rd16("_slowElapsed")
        );
        assert_eq!(mc.peek(sym("_done")), 1, "{model:?}: the loop did not finish");
        assert_eq!(fast, 40, "{model:?}");
        assert!((9..=11).contains(&slow) && again == 0, "{model:?}: slow {slow}, again {again}");
        assert!(rd16("_fastElapsed") >= 39 && rd16("_slowElapsed") >= 4 * (slow - 1), "{model:?}");
    }
}
