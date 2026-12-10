//! Kit K9 trick add-ons (games/kit guard, multi, ulaplus, mouse,
//! tsound, drums, b2slice): contracts, then each add-on on the emulated
//! machines with its hardware on and off.
//!
//! * guard (`tg_check`): a Spectrum's speed on every model, 2x, 4x
//!   (7 and 14 MHz) and 8x with Ferrite's turbo option; the Issue 2
//!   check (every keyboard read of port $FE in the Kit keeps bits 0-4;
//!   the key routines on an Issue 2 machine with every EAR/MIC output).
//! * multi (`mc_`): the 8x2 band, pixel for pixel, on the 48K, 128K,
//!   +3 and Pentagon, early and late ULA; the window measured by sweeping
//!   MC_AIM; the fallback at 7 and 14 MHz.
//!
//! Development: with `K9_WIP=dir` the Kit files there replace games/kit's
//! (the add-ons were written in a scratch copy first).

use std::collections::BTreeMap;
use std::io;
use std::path::PathBuf;

use ferrite_games::games_dir;
use ferrite_games::kit_support::{self, Map};
use zx::{Machine, Model, Options};

fn wip() -> Option<PathBuf> {
    std::env::var_os("K9_WIP").map(PathBuf::from)
}

/// A Kit file: the scratch copy's (K9_WIP) if it has one, else games/kit's.
fn read_kit(path: &str) -> io::Result<Vec<u8>> {
    if let Some(w) = wip()
        && w.join(path).exists()
    {
        return std::fs::read(w.join(path));
    }
    std::fs::read(games_dir().join("kit").join(path))
}

fn kit_text(f: &str) -> String {
    String::from_utf8(read_kit(f).unwrap_or_else(|e| panic!("{f}: {e}"))).unwrap()
}

/// As kit_support::assemble, through read_kit.
fn assemble(main: &str) -> z80_asm::Assembly {
    let read = |path: &str| -> io::Result<Vec<u8>> { if path == "main.asm" { Ok(main.as_bytes().to_vec()) } else { read_kit(path) } };
    let ex = zx_pack::include::expand_includes("main.asm", &read).unwrap_or_else(|e| panic!("{e}"));
    z80_asm::assemble(&ex.text).unwrap_or_else(|errs| {
        let lines: Vec<String> = errs
            .iter()
            .map(|e| {
                let (f, l) = ex.origin(e.line).unwrap_or(("?", 0));
                format!("{f}:{l}:{}: {}", e.column, e.message)
            })
            .collect();
        panic!("assembly failed:\n{}", lines.join("\n"))
    })
}

fn sym(a: &z80_asm::Assembly, n: &str) -> u16 {
    a.symbol(n).unwrap_or_else(|| panic!("no symbol {n}"))
}

const MODELS4: [Model; 4] = [Model::Spectrum48k, Model::Spectrum128k, Model::SpectrumPlus3, Model::Pentagon128];

/// Start a program (kit_support::start_machine) with options.
fn start(a: &z80_asm::Assembly, model: Model, options: Options, turbo: u32, stop: &str) -> Machine {
    let mut mc = kit_support::start_machine(a, model, "start");
    mc.set_options(Options { tape_sound: false, ..options });
    mc.set_cpu_speed(turbo);
    kit_support::run_to(&mut mc, sym(a, stop), 600);
    mc
}

// ------------------------------------------------------------ contracts

/// The static checker on every routine of `files` (assembled in `a`): no
/// undeclared change, nothing declared that no path changes, the stack
/// as declared. Calls into other files use their contracts.
fn hold_statically(a: &z80_asm::Assembly, files: &[&str], others: &[&str]) {
    let mut mem = vec![0u8; 65536];
    for (at, bytes) in &a.chunks {
        mem[*at as usize..*at as usize + bytes.len()].copy_from_slice(bytes);
    }
    let symbols: BTreeMap<String, u16> = a.symbols.iter().cloned().collect();
    let mut all = Vec::new();
    for f in files.iter().chain(others) {
        let d = zxc_contract::parse_source(&kit_text(f));
        assert!(d.errors.is_empty(), "{f}: {:?}", d.errors);
        for c in d.contracts {
            all.push((*f, c));
        }
    }
    let by_addr: Vec<(u16, zxc_contract::Contract)> = all.iter().filter_map(|(_, c)| Some((*symbols.get(&c.name)?, c.clone()))).collect();
    let mut bad = Vec::new();
    for (f, c) in &all {
        if !files.contains(f) {
            continue;
        }
        let text = kit_text(f);
        let rs = zx_unit::routines::parse(&text);
        assert!(rs.iter().all(|r| r.contract.is_some()), "{f}: a routine without a contract: {:?}", rs.iter().filter(|r| r.contract.is_none()).map(|r| &r.name).collect::<Vec<_>>());
        let Some(&entry) = symbols.get(&c.name) else {
            bad.push(format!("{f}: {}: no symbol", c.name));
            continue;
        };
        if c.name.ends_with("_next") {
            continue; // a hook (a JP in the module's variables)
        }
        let callee = |x: u16| by_addr.iter().find(|(y, cc)| *y == x && cc.name != c.name).map(|(_, cc)| cc.clone());
        let r = zxc_contract::check_with(c, entry, &|x| mem[x as usize], &zxc_contract::CheckOptions { callee: &callee, patches: &[], shapes: &[] });
        if let Some(n) = &r.not_checkable {
            if !c.internal {
                bad.push(format!("{f}: {}: not checkable: {n}", c.name));
            }
            continue;
        }
        if !r.undeclared.is_empty() {
            bad.push(format!("{f}: {}: changes {} (not declared)", c.name, r.undeclared));
        }
        let over = c.changed() - r.changed;
        if !over.is_empty() {
            bad.push(format!("{f}: {}: declares {over}, which no path changes", c.name));
        }
        if c.stack.unwrap_or(0) != r.max_stack || c.stack_more != r.stack_more {
            bad.push(format!("{f}: {}: stack {}{} (declared {:?}{})", c.name, r.max_stack, if r.stack_more { "+" } else { "" }, c.stack, if c.stack_more { "+" } else { "" }));
        }
        for p in &r.problems {
            bad.push(format!("{f}: {}: {p}", c.name));
        }
        eprintln!("{:<16} changes {:<20} stack {:>2}  {}", c.name, r.changed.to_string(), r.max_stack, c.to_line());
    }
    assert!(bad.is_empty(), "{} contract problems:\n{}", bad.len(), bad.join("\n"));
}

// ------------------------------------------------------------ guard

const GUARD_DEFS: &str = "TG_VARS equ $B100\nTG_TURBO equ 2400\n";

fn guard_program() -> z80_asm::Assembly {
    let code = format!(
        "{GUARD_DEFS}start:  call kit_init\n        call tg_check\n        ld (res),a\nmain:   halt\n        jr main\nres:    db $55\n"
    );
    assemble(&kit_support::program_vars(Map::High, &["guard.asm"], &code, 0xB000))
}

#[test]
fn guard_contracts_hold_statically() {
    hold_statically(&guard_program(), &["guard.asm"], &["core.asm"]);
}

#[test]
fn turbo_guard_on_every_model_and_speed() {
    let a = guard_program();
    let mut report = Vec::new();
    for model in [Model::Spectrum48k, Model::Spectrum128k, Model::SpectrumPlus2A, Model::SpectrumPlus3, Model::Pentagon128, Model::TimexTc2048] {
        for turbo in [1u32, 2, 4, 8] {
            let mc = start(&a, model, Options::default(), turbo, "main");
            let spins = mc.peek(0xB101) as u32 | (mc.peek(0xB102) as u32) << 8;
            let flag = mc.peek(sym(&a, "res"));
            report.push(format!("{model:?} x{turbo}: {spins} spins, turbo {flag}"));
            assert_eq!(flag, (turbo > 1) as u8, "{model:?} x{turbo}: {spins} spins");
            assert_eq!(mc.peek(0xB100), flag);
        }
    }
    eprintln!("{}", report.join("\n"));
}

/// Every IN of port $FE (or of (C)) in the Kit keeps only key bits (bits
/// 0-4): bit 6 (EAR) differs on Issue 2 keyboards.
#[test]
fn issue2_every_keyboard_read_masks_bit_6() {
    let dir = games_dir().join("kit");
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir).unwrap().filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "asm")).collect();
    if let Some(w) = wip() {
        files.extend(std::fs::read_dir(&w).unwrap().filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "asm")));
    }
    files.sort();
    let mut bad = Vec::new();
    let mut seen = 0;
    for f in &files {
        let text = std::fs::read_to_string(f).unwrap();
        let lines: Vec<String> = text.lines().map(|l| l.split(';').next().unwrap().trim().to_ascii_lowercase()).collect();
        for (i, l) in lines.iter().enumerate() {
            let fe = l.contains("in a,($fe)") || l.contains("in a,(254)");
            // IN r,(C) reads the keyboard when BC's low byte is $FE
            let c = l.starts_with("in ") && l.contains(",(c)") || l.contains(": in ") && l.contains(",(c)");
            if !fe && !c {
                continue;
            }
            let back = lines[i.saturating_sub(6)..i].join(" ");
            if c && !(back.contains("$fefe") || back.contains("$fe") && !back.contains("$fffd") && !back.contains("$bffd")) {
                continue; // not the keyboard (the AY, the mouse...)
            }
            seen += 1;
            let next: Vec<&String> = lines[i + 1..].iter().filter(|l| !l.is_empty()).take(2).collect();
            let ok = next.iter().any(|n| n.starts_with("and $1f") || n.starts_with("and (hl)") || n.starts_with("and 31") || n.starts_with("and e") && back.contains("key_bits"));
            if !ok {
                bad.push(format!("{}:{}: {l} then {next:?}", f.file_name().unwrap().to_string_lossy(), i + 1));
            }
        }
    }
    eprintln!("{seen} keyboard reads checked");
    assert!(seen >= 6, "only {seen} keyboard reads found");
    assert!(bad.is_empty(), "keyboard reads that may see bit 6:\n{}", bad.join("\n"));
}

/// The Kit's key reads on an Issue 2 48K, after OUTs to $FE with every
/// EAR/MIC combination: no key is seen (and one pressed key is).
#[test]
fn issue2_no_phantom_keys() {
    let code = "INPUT_DEFS\nstart:  call kit_init\n        di\n        ld hl,res\n        ld e,0\n.o:     ld a,e\n        out ($FE),a\n        push de\n        push hl\n        call scan_key\n        pop hl\n        ld (hl),a\n        inc hl\n        push hl\n        call any_key\n        pop hl\n        ld a,0\n        jr z,.z\n        inc a\n.z:     ld (hl),a\n        inc hl\n        pop de\n        ld a,e\n        add a,8\n        ld e,a\n        cp 32\n        jr c,.o\n        ei\nmain:   halt\n        jr main\nres:    ds 8\n";
    let a = assemble(&kit_support::program_vars(Map::High, &["screen.asm", "input.asm"], &code.replace("INPUT_DEFS", "GLYPHS equ $F800"), 0xB000));
    for issue2 in [false, true] {
        for key in [None, Some(zx::Key::Q)] {
            let mut mc = kit_support::start_machine(&a, Model::Spectrum48k, "start");
            mc.set_options(Options { issue2, tape_sound: false, ..Options::default() });
            if let Some(k) = key {
                mc.key(k, true);
            }
            kit_support::run_to(&mut mc, sym(&a, "main"), 100);
            let r: Vec<u8> = (0..8).map(|i| mc.peek(sym(&a, "res") + i)).collect();
            eprintln!("issue2 {issue2} key {key:?}: {r:02X?}");
            for p in r.chunks(2) {
                match key {
                    None => assert_eq!(p, [0xFF, 0], "issue2 {issue2}: a phantom key"),
                    Some(_) => assert_eq!(p, [10, 1], "issue2 {issue2}: Q (code 10) not seen"),
                }
            }
        }
    }
}

// ------------------------------------------------------------ multi

const MC_ROW: usize = 1;
const MC_ROWS: usize = 3;
const MC_COL: usize = 8;

/// The test band: paper colour by row, slot and column, bright, ink 0.
fn band_attr(r: usize, s: usize, c: usize) -> u8 {
    let paper = ((r * 4 + s + c) % 7 + 1) as u8;
    0x40 | paper << 3
}

fn multi_program(aim: i32, entry: u32) -> z80_asm::Assembly {
    let mut band = String::from("band:\n");
    for r in 0..MC_ROWS {
        for s in 0..4 {
            let b: Vec<String> = (0..16).map(|c| format!("${:02X}", band_attr(r, s, c))).collect();
            band += &format!("        db {}\n", b.join(","));
        }
    }
    let code = format!(
        "{GUARD_DEFS}MC_VARS equ $B110\nMC_BUF equ $B200\nMC_ROW equ {MC_ROW}\nMC_ROWS equ {MC_ROWS}\nMC_COL equ {MC_COL}\nMC_ENTRY equ {entry}\nMC_AIM equ {aim}\n\
start:  call kit_init\n        call fr_detect\n        ld (model),a\n        ld hl,band\n        call mc_load\n        ld a,(model)\n        call mc_on\n        ld (on),a\nmain:   halt\n        jr main\nmodel:  db 0\non:     db $55\n{band}"
    );
    assemble(&kit_support::program_vars(Map::High, &["frame.asm", "guard.asm", "multi.asm"], &code, 0xB000))
}

/// Wrong (row, slot, column) cells in the picture: each pixel line of the
/// band must show its slot's paper; with `plain`, slot 0's for all lines.
fn band_errors(mc: &Machine, plain: bool) -> usize {
    let (w, _) = mc.framebuffer_size();
    let scale = w / zx::SCREEN_WIDTH;
    let fb = mc.framebuffer();
    let mut wrong = 0;
    for r in 0..MC_ROWS {
        for line in 0..8 {
            for c in 0..16 {
                let s = if plain { 0 } else { line / 2 };
                let paper = (band_attr(r, s, c) >> 3 & 7) as usize;
                let want = PALETTE[8 + paper];
                let y = zx::PAPER_Y + 8 * (MC_ROW + r) + line;
                let bad = (0..8).any(|px| {
                    let x = zx::PAPER_X + 8 * (MC_COL + c) + px;
                    fb[(y * scale) * w + x * scale] != want
                });
                wrong += bad as usize;
            }
        }
    }
    wrong
}

const PALETTE: [u32; 16] = [
    0xFF00_0000, 0xFF00_00D7, 0xFFD7_0000, 0xFFD7_00D7, 0xFF00_D700, 0xFF00_D7D7, 0xFFD7_D700, 0xFFD7_D7D7, 0xFF00_0000, 0xFF00_00FF, 0xFFFF_0000,
    0xFFFF_00FF, 0xFF00_FF00, 0xFF00_FFFF, 0xFFFF_FF00, 0xFFFF_FFFF,
];

fn multi_run(model: Model, late: bool, aim: i32, turbo: u32) -> (Machine, z80_asm::Assembly) {
    let a = multi_program(aim, 220);
    let mut mc = start(&a, model, Options { late_timings: late, ..Options::default() }, turbo, "main");
    for _ in 0..3 {
        mc.run_frame();
    }
    (mc, a)
}

#[test]
fn multi_contracts_hold_statically() {
    hold_statically(&multi_program(62, 220), &["multi.asm"], &["core.asm", "guard.asm", "frame.asm"]);
}

/// The ISR reaches mc_isr at MC_ENTRY (the main loop HALTed).
#[test]
fn multi_entry_time() {
    for model in MODELS4 {
        let (mut mc, a) = multi_run(model, false, 62, 1);
        mc.set_breakpoints(&[sym(&a, "mc_isr")]);
        let mut ts = Vec::new();
        for _ in 0..5 {
            assert!(mc.run_frame().breakpoint);
            ts.push(mc.frame_tstate());
            mc.set_breakpoints(&[]);
            mc.run_frame();
            mc.set_breakpoints(&[sym(&a, "mc_isr")]);
        }
        eprintln!("{model:?}: mc_isr at {ts:?}");
        assert!(ts.iter().all(|&t| (218..=224).contains(&t)), "{model:?}: {ts:?}");
    }
}

/// Pixel for pixel on all four timings, early and late ULA; then the
/// window of MC_AIM values that work, which must contain the default
/// with room on both sides.
#[test]
fn multi_band_on_every_timing() {
    let mut report = Vec::new();
    for model in MODELS4 {
        for late in [false, true] {
            if late && matches!(model, Model::SpectrumPlus3 | Model::Pentagon128) {
                continue; // (no late timings there)
            }
            let (mc, a) = multi_run(model, late, 62, 1);
            assert_eq!(mc.peek(sym(&a, "on")), 1, "{model:?}: mc_on");
            let e = band_errors(&mc, false);
            if std::env::var_os("K9_SHOTS").is_some() {
                let dir = PathBuf::from(std::env::var_os("K9_SHOTS").unwrap());
                std::fs::write(dir.join(format!("multi-{}{}.png", model.id(), if late { "-late" } else { "" })), ferrite_games::harness::png(&mc, 2)).unwrap();
            }
            // the window
            let errs: Vec<(i32, usize)> = (-40..240).step_by(4).map(|aim| (aim, band_errors(&multi_run(model, late, aim, 1).0, false))).collect();
            let ok: Vec<i32> = errs.iter().filter(|(_, e)| *e == 0).map(|(a, _)| *a).collect();
            eprintln!("{model:?} late {late}: {errs:?}");
            report.push(format!("{model:?} late {late}: {e} wrong at MC_AIM 62; works for MC_AIM {:?}..{:?} ({} values)", ok.first(), ok.last(), ok.len()));
            assert_eq!(e, 0, "{model:?} late {late}: {e} wrong cells");
            assert!(ok.contains(&36) && ok.contains(&88), "{model:?} late {late}: window {ok:?}");
        }
    }
    eprintln!("{}", report.join("\n"));
}

/// At 7 and 14 MHz the guard turns the band off: the plain colours.
#[test]
fn multi_falls_back_on_a_turbo_cpu() {
    for model in [Model::Spectrum48k, Model::Spectrum128k] {
        for turbo in [2u32, 4] {
            let (mc, a) = multi_run(model, false, 62, turbo);
            assert_eq!(mc.peek(sym(&a, "on")), 0, "{model:?} x{turbo}");
            assert_eq!(mc.peek(sym(&a, "mc_active")), 0);
            assert_eq!(band_errors(&mc, true), 0, "{model:?} x{turbo}: the plain picture");
        }
    }
}

// ------------------------------------------------------------ the rest: contracts

/// The other add-ons in one flat program (with what they use), for the
/// static checker.
fn addons_program() -> z80_asm::Assembly {
    let code = format!(
        "{GUARD_DEFS}UP_VARS equ $B120\nMS_VARS equ $B170\nMS_XMAX equ 248\nMS_YMAX equ 184\nTS_VARS equ $B180\nDR_VARS equ $B1E0\nB2S_VARS equ $B1E4\n\
         MUS_INSTR equ $C000\nMUS_NOTES equ $C100\nBEEP_NOTES equ $C200\nTS_NOTES175 equ $C300\nGLYPHS equ $F800\n\
         start:  call kit_init\nmain:   halt\n        jr main\n"
    );
    assemble(&kit_support::program_vars(
        Map::High,
        &["screen.asm", "input.asm", "sound.asm", "ay48.asm", "beep2.asm", "ulaplus.asm", "mouse.asm", "tsound.asm", "drums.asm", "b2slice.asm"],
        &code,
        0xB000,
    ))
}

#[test]
fn addon_contracts_hold_statically() {
    hold_statically(
        &addons_program(),
        &["ulaplus.asm", "mouse.asm", "tsound.asm", "drums.asm", "b2slice.asm"],
        &["core.asm", "sound.asm", "ay48.asm", "beep2.asm", "screen.asm", "input.asm"],
    );
}

/// The C bindings (kit.h) and BASIC bindings (kit.bas) generate for every
/// K9 routine (demo-c's build with the K9 modules; the scratch copies
/// with K9_WIP).
#[test]
fn bindings_generate() {
    for proj in [ferrite_games::demo::project_c(), ferrite_games::demo::project_bas()] {
        let mut p = proj;
        if let Some(w) = wip() {
            for e in std::fs::read_dir(&w).unwrap().flatten() {
                let name = e.file_name().to_string_lossy().to_string();
                if name.ends_with(".asm") {
                    p.generated.insert(format!("../{name}"), std::fs::read(e.path()).unwrap());
                }
            }
        }
        let mut m = p.manifest().unwrap();
        let spec = m.kit.as_mut().unwrap();
        let mods: Vec<String> = ["guard", "multi", "ulaplus", "mouse", "tsound", "drums", "b2slice"].iter().map(|s| s.to_string()).collect();
        spec.config.retain(|(name, _, _)| !name.to_ascii_lowercase().starts_with("spr_"));
        spec.modules = Some(mods.iter().cloned().chain(["sound".to_string(), "screen".to_string(), "input".to_string()]).collect());
        m.compile.heap = Some(0);
        m.compile.org = Some(0x6600);
        let main = if p.dir.ends_with("demo-c") { ("main.c", "int main(void)\n{\n    for (;;) {}\n}\n") } else { ("main.bas", "DO\nLOOP\n") };
        m.sources.clear();
        p.generated.insert(main.0.into(), main.1.as_bytes().to_vec());
        for (k, v) in [("MUS_INSTR", "$F000"), ("MUS_NOTES", "$F100"), ("BEEP_NOTES", "$F200")] {
            if !m.kit.as_ref().unwrap().config.iter().any(|(n, _, _)| n.eq_ignore_ascii_case(k)) {
                m.kit.as_mut().unwrap().config.push((k.into(), v.into(), 0));
            }
        }
        let b = p.build(&m).unwrap_or_else(|e| panic!("{}: {e}", main.0));
        let kit = b.kit.unwrap();
        assert!(kit.binding_errors.is_empty(), "{}: {:?}", main.0, kit.binding_errors);
        let names: Vec<String> = kit.modules.iter().filter(|md| mods.contains(&md.name)).flat_map(|md| md.decls.contracts.iter().filter(|c| !c.internal).map(|c| c.name.clone())).collect();
        let text = format!("{}\n{}", kit.header, kit.basic);
        let missing: Vec<&String> = names.iter().filter(|n| !text.to_ascii_lowercase().contains(&format!("kit_{n}"))).collect();
        eprintln!("{}: {} K9 routines bound", main.0, names.len());
        assert!(missing.is_empty(), "{}: no binding for {missing:?}", main.0);
    }
}
