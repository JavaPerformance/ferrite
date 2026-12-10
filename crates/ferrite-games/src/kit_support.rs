//! Kit (games/kit maths, pixel, frame, sched, bank) test support: a
//! program that includes Kit files, assembled as the project build does
//! (includes expanded first, relative to games/kit), and a flat 64K Z80
//! to call its routines a great many times (the exhaustive maths tests
//! make millions of calls; `zx_unit::call` on a whole machine is for the
//! TOML tests).

use std::collections::BTreeMap;
use std::io;

use z80_asm::Assembly;
use zx::z80::{Bus, Z80};

use crate::games_dir;

/// Assemble `main` (Z80 source) as if it were games/kit/main.asm, so
/// `include "maths.asm"` reads the Kit's file. Panics with the file and
/// line of every error.
pub fn assemble(main: &str) -> Assembly {
    let kit = games_dir().join("kit");
    let read = |path: &str| -> io::Result<Vec<u8>> {
        if path == "main.asm" { Ok(main.as_bytes().to_vec()) } else { std::fs::read(kit.join(path)) }
    };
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

/// Flat 64K RAM, no contention; ports read $FF; a frame counter byte
/// that ticks every `frame` T-states when set (for routines that wait).
#[derive(Clone)]
pub struct Flat {
    pub mem: Vec<u8>,
    pub t: u64,
    pub tick: Option<(u16, u64)>,
    next: u64,
}

impl Flat {
    pub fn new(mem: Vec<u8>) -> Flat {
        Flat { mem, t: 0, tick: None, next: 0 }
    }
}

impl Bus for Flat {
    fn fetch(&mut self, a: u16, _ir: u16) -> u8 {
        if let Some((at, every)) = self.tick
            && self.t >= self.next
        {
            if self.next > 0 {
                self.mem[at as usize] = self.mem[at as usize].wrapping_add(1);
            }
            self.next = self.t + every;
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
    fn input(&mut self, _p: u16) -> u8 {
        self.t += 4;
        0xFF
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

/// Where calls return to (ROM: no test code there) and the stack.
pub const SENTINEL: u16 = 0x0008;
pub const STACK: u16 = 0xFF00;

/// An assembled program on the flat Z80.
#[derive(Clone)]
pub struct Cpu {
    pub cpu: Z80,
    pub bus: Flat,
    pub symbols: BTreeMap<String, u16>,
}

impl Cpu {
    pub fn new(a: &Assembly) -> Cpu {
        let mut mem = vec![0u8; 65536];
        for (at, bytes) in &a.chunks {
            mem[*at as usize..*at as usize + bytes.len()].copy_from_slice(bytes);
        }
        let mut cpu = Z80::new();
        cpu.sp = STACK;
        Cpu { cpu, bus: Flat::new(mem), symbols: a.symbols.iter().cloned().collect() }
    }

    pub fn sym(&self, n: &str) -> u16 {
        *self.symbols.get(n).unwrap_or_else(|| panic!("no symbol {n}"))
    }

    /// Call `at` with the registers as they are; T-states to the RET
    /// (included), or an error after `limit` T-states or on a HALT.
    pub fn try_call(&mut self, at: u16, limit: u64) -> Result<u64, String> {
        self.cpu.sp = STACK - 2;
        self.bus.mem[(STACK - 2) as usize] = SENTINEL as u8;
        self.bus.mem[(STACK - 1) as usize] = (SENTINEL >> 8) as u8;
        self.cpu.pc = at;
        let t0 = self.bus.t;
        while self.cpu.pc != SENTINEL {
            self.cpu.step(&mut self.bus);
            if self.bus.t - t0 >= limit || self.cpu.halted {
                return Err(format!("{at:04X} did not return (pc {:04X})", self.cpu.pc));
            }
        }
        if self.cpu.sp != STACK {
            return Err(format!("{at:04X}: the stack is not balanced (SP {:04X})", self.cpu.sp));
        }
        Ok(self.bus.t - t0)
    }

    /// As try_call, panicking on an error.
    pub fn call_limit(&mut self, at: u16, limit: u64) -> u64 {
        self.try_call(at, limit).unwrap_or_else(|e| panic!("{e}"))
    }

    pub fn call(&mut self, at: u16) -> u64 {
        self.call_limit(at, 10_000_000)
    }

    pub fn call_sym(&mut self, n: &str) -> u64 {
        let at = self.sym(n);
        self.call(at)
    }

    pub fn a(&self) -> u8 {
        (self.cpu.af >> 8) as u8
    }
    pub fn set_a(&mut self, v: u8) {
        self.cpu.af = (self.cpu.af & 0xFF) | (v as u16) << 8;
    }
    pub fn carry(&self) -> bool {
        self.cpu.af & 1 != 0
    }
    pub fn zero(&self) -> bool {
        self.cpu.af & 0x40 != 0
    }
    pub fn peek(&self, a: u16) -> u8 {
        self.bus.mem[a as usize]
    }
    pub fn poke(&mut self, a: u16, v: u8) {
        self.bus.mem[a as usize] = v;
    }
    pub fn word(&self, a: u16) -> u16 {
        self.peek(a) as u16 | (self.peek(a.wrapping_add(1)) as u16) << 8
    }
}

/// A small deterministic generator for random test inputs.
pub struct Rng(pub u64);

impl Rng {
    pub fn next_u64(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    pub fn u16(&mut self) -> u16 {
        (self.next_u64() >> 24) as u16
    }
    pub fn u8(&mut self) -> u8 {
        (self.next_u64() >> 32) as u8
    }
}

/// Split `0..n` over at most 8 threads and run `f` on each part (each
/// gets its own copy of `cpu`); the parts' results in order.
pub fn parallel<T: Send>(cpu: &Cpu, n: u32, f: impl Fn(&mut Cpu, std::ops::Range<u32>) -> T + Sync) -> Vec<T> {
    let parts = 8u32;
    let step = n.div_ceil(parts);
    std::thread::scope(|s| {
        let hs: Vec<_> = (0..parts)
            .map(|p| {
                let mut c = cpu.clone();
                let f = &f;
                s.spawn(move || f(&mut c, p * step..((p + 1) * step).min(n)))
            })
            .collect();
        hs.into_iter().map(|h| h.join().unwrap()).collect()
    })
}

/// Kit's module files (milestone K1), in games/kit.
pub const MODULES: [&str; 5] = ["maths.asm", "pixel.asm", "frame.asm", "sched.asm", "bank.asm"];

/// Where a test program lives: above $8000 (the usual map, any model
/// but the 16K) or wholly below it (the 16K; core and frame only).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Map {
    High,
    Low,
}

/// A test program: the memory map, `code` (which defines `start`) at the
/// code origin, then core.asm and `modules`. High: code $8000-$9FFF,
/// MX_QSQ $A000, MX_SIN $A400, GX_TAB $A800, FR_VARS $AD00, FR_TASK_TAB
/// $AD10, free for test data $AE00-$BDFF (`TEST_DATA`), IM2 table $BE00,
/// stack below it. Low: code $6000-$7AFF, FR_VARS $7B00, FR_TASK_TAB
/// $7B10, IM2 table $7C00, stack below it.
pub fn program(map: Map, modules: &[&str], code: &str) -> String {
    program_vars(map, modules, code, 0x5B00)
}

/// As [`program`], with `KIT_VARS` at `kit_vars` (page aligned; $5B00
/// is contended, [`TEST_DATA`] in a High map is fast).
pub fn program_vars(map: Map, modules: &[&str], code: &str, kit_vars: u16) -> String {
    let (head, end) = match map {
        Map::High => (
            "MX_QSQ equ $A000\nMX_SIN equ $A400\nGX_TAB equ $A800\nFR_VARS equ $AD00\nFR_TASK_TAB equ $AD10\n\
             IM2_PAGE equ $BE\nSTACK_TOP equ $BE00\n org $8000\n",
            "MX_QSQ",
        ),
        Map::Low => ("FR_VARS equ $7B00\nFR_TASK_TAB equ $7B10\nIM2_PAGE equ $7C\nSTACK_TOP equ $7C00\n org $6000\n", "FR_VARS"),
    };
    let mut s = format!("KIT_VARS equ ${kit_vars:04X}\nMIRROR_BUF equ $5E00\nMIRROR_START equ $DB00\n{head}{code}\n include \"core.asm\"\n");
    for m in modules {
        s += &format!(" include \"{m}\"\n");
    }
    s += &format!("code_end:\n assert code_end <= {end}\n");
    s
}

/// Kit's module files (Sprites, collision, actors), in games/kit.
pub const SPRITE_ACTORS_MODULES: [&str; 3] = ["sprite_frames.asm", "collide.asm", "actor.asm"];

/// A Kit test program: the base Kit (core, screen, bg, sprites, input, sound,
/// util), frame and Kit's modules, with Sprites on (`SPR_EXT`).
/// `defs` come first (configuration: `SPR_MIRROR equ 1`...; the sound
/// tables default to 0: no music), then
/// `code` (which defines `start`) at $6800. Map: KIT_VARS $5B00, SPR_TAB
/// $5C00 (8 slots), MIRROR_BUF $5E00, SPR_OWN0/1 $6200/$6500, code
/// $6800-$9FFF, TILEMAP $A000, ATTRBG $A300, BGQ $A600, SPR_XTAB $A800,
/// SPR2_VARS $A900, SPR_ISTACK $A940, XO_TAB $AA00, PT_TAB $AA80,
/// SPR_MIRTAB $AC00, FR_VARS $AD00, COL_VARS $AD20, ACT_VARS $AD40, test
/// data $AE00-$BBFF ([`TEST_DATA`]), ACT_TAB $BC00 (6 actors, from slot
/// 1), IM2 table $BE00, stack below it, glyphs $F800.
pub fn sprite_actors_program(defs: &str, code: &str) -> String {
    let mut s = String::from("SPR_EXT equ 1\n");
    let defaults = [
        ("SPR_MIRROR", "0"),
        ("SPR_ISTACK_SIZE", "128"),
        ("XO_MAX", "8"),
        ("PT_MAX", "24"),
        ("PT_LIFE", "20"),
        ("ACT_MAX", "6"),
        ("ACT_SLOT0", "1"),
        ("MUS_INSTR", "0"),
        ("MUS_NOTES", "0"),
        ("BEEP_NOTES", "0"),
    ];
    for (name, value) in defaults {
        if !defs.lines().any(|l| l.split_whitespace().next() == Some(name)) {
            s += &format!("{name} equ {value}\n");
        }
    }
    s += defs;
    s += "\nKIT_VARS equ $5B00\nSPR_TAB equ $5C00\nSPR_SLOTS equ 8\nMIRROR_BUF equ $5E00\nSPR_OWN0 equ $6200\n\
          SPR_OWN1 equ $6500\nTILEMAP equ $A000\nATTRBG equ $A300\nBGQ equ $A600\nSPR_XTAB equ $A800\n\
          SPR2_VARS equ $A900\nSPR_ISTACK equ $A940\nXO_TAB equ $AA00\nPT_TAB equ $AA80\nSPR_MIRTAB equ $AC00\n\
          FR_VARS equ $AD00\nCOL_VARS equ $AD20\nACT_VARS equ $AD40\nCOL_BOX equ $AD80\nACT_TAB equ $BC00\nIM2_PAGE equ $BE\nSTACK_TOP equ $BE00\nMIRROR_START equ $DB00\nGLYPHS equ $F800\n org $6800\n";
    s += code;
    s += "\n";
    for m in ["core.asm", "screen.asm", "bg.asm", "sprites.asm", "input.asm", "sound.asm", "util.asm", "frame.asm"].iter().chain(SPRITE_ACTORS_MODULES.iter()) {
        s += &format!(" include \"{m}\"\n");
    }
    s += "code_end:\n assert code_end <= TILEMAP\n";
    s
}

/// Free memory for test data in a [`Map::High`] program.
pub const TEST_DATA: u16 = 0xAE00;

/// A machine started on a program without a tape: its bytes poked into
/// memory, then a stub at $5000 sets the paging as a tape loader leaves
/// it ($7FFD = $10; on the +2A/+3 $1FFD = 4, the 48 BASIC ROM) and jumps
/// to `start`; run to `stop` (a label of the program).
pub fn start_machine(a: &Assembly, model: zx::Model, stop: &str) -> zx::Machine {
    let sym = |n: &str| a.symbol(n).unwrap_or_else(|| panic!("no symbol {n}"));
    let mut mc = zx::Machine::new(model);
    mc.set_options(zx::Options { tape_sound: false, ..Default::default() });
    poke_chunks(&mut mc, a);
    let plus3 = matches!(model, zx::Model::SpectrumPlus2A | zx::Model::SpectrumPlus3);
    let stub = format!(
        " org $5000\n{} ld bc,$7FFD\n ld a,$10\n out (c),a\n jp {}\n",
        if plus3 { " ld bc,$1FFD\n ld a,4\n out (c),a\n" } else { "" },
        sym("start")
    );
    poke_chunks(&mut mc, &z80_asm::assemble(&stub).unwrap());
    {
        let c = mc.cpu_mut();
        (c.pc, c.sp, c.iff1, c.iff2, c.halted) = (0x5000, 0x5800, false, false, false);
    }
    run_to(&mut mc, sym(stop), 500);
    mc
}

/// Poke an assembly's bytes into a machine (as the CPU sees memory now).
pub fn poke_chunks(mc: &mut zx::Machine, a: &Assembly) {
    for (at, bytes) in &a.chunks {
        for (i, b) in bytes.iter().enumerate() {
            mc.poke(at.wrapping_add(i as u16), *b);
        }
    }
}

/// Run frames until the PC reaches `pc` (at most `frames`); panics if not.
pub fn run_to(mc: &mut zx::Machine, pc: u16, frames: usize) {
    mc.set_breakpoints(&[pc]);
    for _ in 0..frames {
        if mc.run_frame().breakpoint {
            break;
        }
    }
    mc.set_breakpoints(&[]);
    assert_eq!(mc.cpu().pc, pc, "{:?}: {pc:04X} not reached", mc.model());
}
