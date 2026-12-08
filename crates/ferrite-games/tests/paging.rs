//! 128K paging and the frame interrupt (games/kit/core.asm, "Paging").
//!
//! Kit 1's `page_c000` and `show_screen` wrote port $7FFD between DI and
//! EI, about 50 T with interrupts off: longer than the interrupt pulse
//! (36 T on the 128K, 32 T on the +2A/+3), so a call made just before the
//! frame interrupt lost it (docs/kit2/PLAN.md, experiment E4: 21 of 160
//! entry points on the 128K, 25 on the +3). The Kit now never turns
//! interrupts off to page. These tests enter the routines at every T-state
//! in the 240 T before the frame interrupt, in the real machine with the
//! Kit's own IM 2 handler counting interrupts (`frames`), and check:
//!
//! * no interrupt is lost (and, run the same way, the old routines, kept
//!   below, lose the ones E4 found: the test can see a loss);
//! * the port ends as the variables say, also when the interrupt handler
//!   pages too: a hook that flips the screen (`show_screen` in the ISR),
//!   one that reads another bank and restores with `page_out`, and one
//!   that pages with `page_c000` and puts the saved bank back;
//! * `kit_init` finds the 128K however the tape was started (USR 0 or
//!   128 BASIC) and a 48K in a 128K locked in 48K mode.
//!
//! The demo is started without a tape (its blocks poked into memory, the
//! port as a tape loader leaves it), so the tape start does not matter.

use ferrite_games::demo;
use ferrite_games::harness::word;
use zx::{Machine, Model, Options, Tape128Mode};

/// Free memory in the demo (checked against its blocks): the parking
/// loop, the call sled, the old routines and the test hooks.
const PARK: u16 = 0xB000;
const SLED: u16 = 0xB010;
const OLD: u16 = 0xB100;
const HOOKS: u16 = 0xB200;
const FREE_END: u16 = 0xB300;
/// The stub that sets the paging and jumps to the program (screen memory:
/// the program clears it).
const STUB: u16 = 0x5000;
/// T-states before the frame interrupt at which the routines are entered.
const WINDOW: u32 = 240;
/// The 128K models (the Kit pages on all of them).
const MODELS_128: [Model; 5] = [Model::Spectrum128k, Model::SpectrumPlus2, Model::SpectrumPlus2A, Model::SpectrumPlus3, Model::Pentagon128];

/// Kit 1's paging routines before the fix (games/kit/core.asm until
/// 2026-12-06), with `bank_port` holding the whole port value.
const OLD_ROUTINES: &str = "
old_page_c000:
        push bc
        ld b,a
        ld a,(machine)
        or a
        jr z,.no
        ld a,(bank_port)
        and $F8
        or b
        ld c,a
        di                      ; the ISR also writes $7FFD from bank_port
        ld (bank_port),a
        ld a,c
        ld bc,$7FFD
        out (c),a
        ei
.no:    pop bc
        ret
old_show_screen:
        push bc
        ld c,a
        ld a,(machine)
        or a
        jr z,.no
        ld a,c
        add a,a
        add a,a
        add a,a                 ; bit 3
        ld c,a
        di
        ld a,(bank_port)
        and $F7
        or c
        ld (bank_port),a
        ld bc,$7FFD
        out (c),a
        ei
.no:    pop bc
        ret
";

/// isr_hook routines that page, as a game's might.
const TEST_HOOKS: &str = "
flip_hook:                      ; flip the screen in the ISR
        ld a,(bank_scr)
        xor 8
        rrca
        rrca
        rrca                    ; 0 / 1
        jp show_screen
temp_hook:                      ; read bank 3 with an OUT of its own
        ld a,(bank_port)
        and $F8
        or 3
        ld bc,$7FFD
        out (c),a
        ld a,($C000)
        ld (peeked),a
        jp page_out             ; the port as the variables say
save_hook:                      ; page bank 3 with page_c000, then back
        ld a,(bank_port)
        push af
        ld a,3
        call page_c000
        ld a,($C000)
        ld (peeked),a
        pop af
        jp page_c000            ; the saved bank: bank_port as it was
peeked: db 0
";

/// What a bank 3 marker reads as in the hooks' `peeked`.
const BANK3_MARK: u8 = 0xB3;

struct Prog {
    image: Vec<(u16, Vec<u8>)>,
    symbols: Vec<(String, u16)>,
    tap: Vec<u8>,
}

impl Prog {
    fn demo() -> Prog {
        let p = demo::project();
        let m = p.manifest().unwrap();
        let b = p.build(&m).unwrap_or_else(|e| panic!("{e}"));
        for (at, bytes) in b.build.image() {
            let end = at as u32 + bytes.len() as u32;
            assert!(end <= PARK as u32 || at >= FREE_END, "the demo now uses {at:04X}-{end:04X}: move the test's code");
        }
        let tap = b.output.file("kitdemo.tap").unwrap().to_vec();
        Prog { image: b.build.image(), symbols: b.output.symbols, tap }
    }

    fn sym(&self, n: &str) -> u16 {
        self.symbols.iter().find(|(s, _)| s == n).unwrap_or_else(|| panic!("no symbol {n}")).1
    }

    /// Assemble test code at `org` against the demo's symbols.
    fn assemble(&self, org: u16, src: &str) -> z80_asm::Assembly {
        let mut text = String::new();
        for n in ["machine", "bank_port", "bank_scr", "page_c000", "page_out", "show_screen"] {
            text += &format!("{n} equ {}\n", self.sym(n));
        }
        text += &format!(" org {org}\n{src}");
        z80_asm::assemble(&text).unwrap_or_else(|e| panic!("{e:?}"))
    }

    /// Start the demo on `model` without a tape and run it to `main`: its
    /// blocks poked into memory, then a stub sets the port as a loader
    /// leaves it ($7FFD = `p7ffd`, on the +2A/+3 $1FFD = 4: the 48 BASIC
    /// ROM) and jumps to `start`.
    fn start(&self, model: Model, p7ffd: u8) -> Machine {
        let mut mc = Machine::new(model);
        mc.set_options(Options { tape_sound: false, ..Default::default() });
        for (at, bytes) in &self.image {
            for (i, b) in bytes.iter().enumerate() {
                mc.poke(at + i as u16, *b);
            }
        }
        let plus3 = matches!(model, Model::SpectrumPlus2A | Model::SpectrumPlus3);
        let stub = format!(
            " org {STUB}\n{} ld bc,$7FFD\n ld a,{p7ffd}\n out (c),a\n jp {}\n",
            if plus3 { " ld bc,$1FFD\n ld a,4\n out (c),a\n" } else { "" },
            self.sym("start")
        );
        let a = z80_asm::assemble(&stub).unwrap();
        for (at, bytes) in &a.chunks {
            for (i, b) in bytes.iter().enumerate() {
                mc.poke(at + i as u16, *b);
            }
        }
        {
            let c = mc.cpu_mut();
            (c.pc, c.sp, c.iff1, c.iff2, c.halted) = (STUB, 0x5800, false, false, false);
        }
        run_to(&mut mc, self.sym("main"));
        mc
    }
}

fn run_to(mc: &mut Machine, pc: u16) {
    mc.set_breakpoints(&[pc]);
    for _ in 0..500 {
        if mc.run_frame().breakpoint {
            break;
        }
    }
    mc.set_breakpoints(&[]);
    assert_eq!(mc.cpu().pc, pc, "{:?}: {pc:04X} not reached", mc.model());
}

fn poke_all(mc: &mut Machine, a: &z80_asm::Assembly) {
    for (at, bytes) in &a.chunks {
        for (i, b) in bytes.iter().enumerate() {
            mc.poke(at + i as u16, *b);
        }
    }
}

/// Port $7FFD as the machine has it (0 on a 48K).
fn port_7ffd(mc: &Machine) -> u8 {
    let d = mc.paging_description();
    d.find("7FFD=").map_or(0, |at| u8::from_str_radix(&d[at + 5..at + 7], 16).unwrap())
}

struct Call {
    /// The frame interrupt was taken (`frames` + 1).
    taken: bool,
    /// Port $7FFD afterwards.
    port: u8,
    /// Jumps back to `loop_pc` from the 32 bytes after it (page_out's
    /// loop: it wrote the port again).
    again: u32,
}

/// Call `routine` with A = `a` and interrupts on, entering it `k`
/// T-states before the next frame interrupt; run on past the interrupt.
fn call_before_int(mc: &mut Machine, frames: u16, routine: u16, a: u8, k: u32, loop_pc: u16) -> Call {
    let len = mc.model().frame_tstates();
    // Park (JR $, interrupts off) until a new frame has started ...
    mc.poke(PARK, 0x18);
    mc.poke(PARK + 1, 0xFE);
    {
        let c = mc.cpu_mut();
        (c.pc, c.sp, c.iff1, c.iff2, c.halted) = (PARK, 0xBDE0, false, false, false);
    }
    mc.run_frame();
    // ... and on through it until a delay of 28-39 T leads to the CALL
    // (17 T) that enters the routine k T-states before the frame ends.
    let call_at = len - k - 17;
    while mc.frame_tstate() + 12 + 28 <= call_at {
        mc.step_instruction();
    }
    let d = call_at - mc.frame_tstate();
    let sevens = (1..=4).find(|c| (d - 7 * c) % 4 == 0).unwrap();
    let mut code = Vec::new();
    for _ in 0..sevens {
        code.extend([0x3E, a]); // LD A,a (7 T)
    }
    code.extend(std::iter::repeat_n(0u8, ((d - 7 * sevens) / 4) as usize)); // NOP (4 T)
    code.push(0xCD); // CALL routine
    code.extend(routine.to_le_bytes());
    let wait = SLED + code.len() as u16;
    code.extend([0x18, 0xFE]); // JR $ with interrupts on
    assert!(wait + 2 <= OLD);
    for (i, b) in code.iter().enumerate() {
        mc.poke(SLED + i as u16, *b);
    }
    {
        let c = mc.cpu_mut();
        (c.pc, c.iff1, c.iff2) = (SLED, true, true);
    }
    let before = word(mc, frames);
    let f0 = mc.frame_count();
    let mut entered = None;
    let mut again = 0;
    for _ in 0..20_000 {
        let prev = mc.cpu().pc;
        mc.step_instruction();
        let pc = mc.cpu().pc;
        if pc == routine && entered.is_none() {
            entered = Some(mc.frame_tstate());
        }
        if pc == loop_pc && prev > loop_pc && prev < loop_pc.wrapping_add(32) {
            again += 1;
        }
        if pc == wait && mc.frame_count() > f0 && mc.frame_tstate() > 100 {
            break;
        }
    }
    assert_eq!(mc.cpu().pc, wait, "{:?}: the call at k = {k} did not come back", mc.model());
    assert_eq!(entered, Some(len - k), "{:?}: entered at the wrong T-state", mc.model());
    let after = word(mc, frames);
    assert!(after.wrapping_sub(before) <= 1, "{:?}: two interrupts in one frame", mc.model());
    Call { taken: after != before, port: port_7ffd(mc), again }
}

/// Every entry point in the window: the Kit's paging never loses the
/// frame interrupt and leaves the port right; the old DI ... EI routines,
/// run the same way, lose it where E4 found.
#[test]
fn paging_never_loses_the_frame_interrupt() {
    let p = Prog::demo();
    let old = p.assemble(OLD, OLD_ROUTINES);
    let (frames, bank_port, bank_scr) = (p.sym("frames"), p.sym("bank_port"), p.sym("bank_scr"));
    let mut report = Vec::new();
    for model in [&[Model::Spectrum48k][..], &MODELS_128].concat() {
        let mut mc = p.start(model, 0x10);
        let is128 = model != Model::Spectrum48k;
        assert_eq!(mc.peek(p.sym("machine")), is128 as u8, "{model:?}: machine");
        let mut lost = Vec::new();
        for k in 1..=WINDOW {
            let bank = [7u8, 0, 3, 1][k as usize % 4];
            let c = call_before_int(&mut mc, frames, p.sym("page_c000"), bank, k, 0);
            if !c.taken {
                lost.push(format!("page_c000 {k}"));
            }
            assert_eq!(mc.peek(bank_port), 0x10 | bank, "{model:?} k {k}: bank_port");
            if is128 {
                assert_eq!(c.port, 0x10 | bank | mc.peek(bank_scr), "{model:?} k {k}: page_c000({bank}): port");
            }
            let screen = (k % 2) as u8;
            let c = call_before_int(&mut mc, frames, p.sym("show_screen"), screen, k, 0);
            if !c.taken {
                lost.push(format!("show_screen {k}"));
            }
            assert_eq!(mc.peek(bank_scr), screen * 8, "{model:?} k {k}: bank_scr");
            if is128 {
                assert_eq!(c.port, mc.peek(bank_port) | screen * 8, "{model:?} k {k}: show_screen({screen}): port");
                let c = call_before_int(&mut mc, frames, p.sym("page_out"), 0, k, 0);
                if !c.taken {
                    lost.push(format!("page_out {k}"));
                }
                assert_eq!(c.port, mc.peek(bank_port) | mc.peek(bank_scr), "{model:?} k {k}: page_out: port");
            }
        }
        assert!(lost.is_empty(), "{model:?}: interrupts lost at {lost:?} T before the interrupt");
        if !is128 {
            report.push(format!("{model:?}: none lost (no paging)"));
            continue;
        }
        // The old routines, run the same way (they keep the screen bit in
        // bank_port, so start them from a fresh machine).
        let mut mc = p.start(model, 0x10);
        poke_all(&mut mc, &old);
        let mut old_lost = |name: &str, a: &dyn Fn(u32) -> u8| -> Vec<u32> {
            let at = old.symbol(name).unwrap();
            (1..=WINDOW).filter(|&k| !call_before_int(&mut mc, frames, at, a(k), k, 0).taken).collect()
        };
        let pc = old_lost("old_page_c000", &|k| [7u8, 0][k as usize % 2]);
        let ss = old_lost("old_show_screen", &|k| (k % 2) as u8);
        let range = |v: &[u32]| format!("{} lost, {}-{} T before", v.len(), v.first().unwrap_or(&0), v.last().unwrap_or(&0));
        report.push(format!("{model:?}: Kit none lost; old page_c000 {}; old show_screen {}", range(&pc), range(&ss)));
        // E4's numbers (and a contiguous run: the DI window less the pulse).
        let want = if matches!(model, Model::Spectrum128k | Model::SpectrumPlus2) { 21 } else { 25 };
        assert_eq!(pc.len(), want, "{model:?}: the old page_c000 lost {pc:?}");
        assert_eq!(ss.len(), want + 20, "{model:?}: the old show_screen lost {ss:?}");
        for v in [&pc, &ss] {
            assert!(v.windows(2).all(|w| w[1] == w[0] + 1), "{model:?}: {v:?}");
        }
    }
    eprintln!("entered 1-{WINDOW} T before the frame interrupt:\n{}", report.join("\n"));
}

/// The interrupt handler pages too: whatever instruction of `page_c000`
/// or `show_screen` it interrupts, the port ends as the variables say and
/// a flip done in the ISR stays.
#[test]
fn paging_stays_right_when_the_isr_pages() {
    let p = Prog::demo();
    let hooks = p.assemble(HOOKS, TEST_HOOKS);
    let (frames, bank_port, bank_scr) = (p.sym("frames"), p.sym("bank_port"), p.sym("bank_scr"));
    let isr_hook = p.sym("isr_hook");
    let peeked = hooks.symbol("peeked").unwrap();
    let again = p.sym("page_out.again");
    let mut report = Vec::new();
    for model in MODELS_128 {
        for hook in ["flip_hook", "temp_hook", "save_hook"] {
            let mut mc = p.start(model, 0x10);
            poke_all(&mut mc, &hooks);
            mc.poke_ram_bank(3, 0, BANK3_MARK);
            let at = hooks.symbol(hook).unwrap();
            mc.poke(isr_hook, 0xC3);
            mc.poke(isr_hook + 1, at as u8);
            mc.poke(isr_hook + 2, (at >> 8) as u8);
            let mut retries = 0;
            // With the flip in the ISR the main program does not call
            // show_screen (one writer per variable).
            let routines: &[&str] = if hook == "flip_hook" { &["page_c000"] } else { &["page_c000", "show_screen"] };
            for k in 1..=WINDOW {
                for &routine in routines {
                    let a = match routine {
                        "page_c000" => [7u8, 0, 1][k as usize % 3],
                        _ => (k % 2) as u8,
                    };
                    let scr0 = mc.peek(bank_scr);
                    mc.poke(peeked, 0);
                    let c = call_before_int(&mut mc, frames, p.sym(routine), a, k, again);
                    let what = format!("{model:?} {hook} {routine}({a}) k {k}");
                    assert!(c.taken, "{what}: interrupt lost");
                    retries += c.again;
                    let (bp, scr) = (mc.peek(bank_port), mc.peek(bank_scr));
                    assert_eq!(c.port, bp | scr, "{what}: the port is not bank_port | bank_scr");
                    if routine == "page_c000" {
                        assert_eq!(bp, 0x10 | a, "{what}: bank_port");
                    } else {
                        assert_eq!(scr, a * 8, "{what}: bank_scr");
                    }
                    if hook == "flip_hook" {
                        assert_eq!(scr, scr0 ^ 8, "{what}: the ISR's flip was lost");
                    } else {
                        assert_eq!(mc.peek(peeked), BANK3_MARK, "{what}: the hook did not see bank 3");
                    }
                }
            }
            report.push(format!("{model:?} {hook}: right at every entry; page_out wrote again {retries} times"));
            if hook == "flip_hook" {
                assert!(retries > 0, "{model:?}: page_out's second write never happened: the test does not reach it");
            }
        }
    }
    eprintln!("{}", report.join("\n"));
}

/// kit_init finds a 128K however the tape started it (USR 0: the 48 BASIC
/// ROM paged and paging unlocked, system variables as 48 BASIC leaves
/// them; or 128 BASIC), and a 48K in a 128K locked in 48K mode.
#[test]
fn kit_init_detects_the_128k_after_usr0() {
    let p = Prog::demo();
    let machine = p.sym("machine");
    let mut report = Vec::new();
    for model in MODELS_128 {
        for mode in [Tape128Mode::Usr0, Tape128Mode::Basic128] {
            let mut mc = Machine::new(model);
            mc.set_options(Options { tape_sound: false, tape_128_mode: mode, ..Default::default() });
            mc.load_file("kitdemo.tap", &p.tap).unwrap();
            run_to(&mut mc, p.sym("main"));
            let started = mc.tape_start().map(|s| s.mode);
            report.push(format!("{model:?} tape in {}: machine {}, {}", mode.name(), mc.peek(machine), mc.paging_description()));
            assert_eq!(started, Some(mode), "{model:?}: the tape did not start in {}", mode.name());
            assert_eq!(mc.peek(machine), 1, "{model:?} started in {}: the 128K was not found", mode.name());
            assert_eq!(port_7ffd(&mc) & 0x37, 0x10, "{model:?}: {}", mc.paging_description());
        }
        // SPECTRUM (48K mode) sets the lock bit: no paging, a 48K for the Kit.
        let mc = p.start(model, 0x30);
        report.push(format!("{model:?} locked: machine {}", mc.peek(machine)));
        assert_eq!(mc.peek(machine), 0, "{model:?} locked in 48K mode is a 48K");
    }
    eprintln!("{}", report.join("\n"));
}
