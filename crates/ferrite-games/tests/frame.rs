//! Kit's frame module (games/kit/frame.asm) on the emulated machines:
//!
//! * `fr_detect` names all eight models (16K, 48K, 128K, +2, +2A, +3,
//!   Pentagon 128, TC2048);
//! * `fr_page` entered at every T-state in the 240 T before the frame
//!   interrupt, with `fr_isr` flipping the screen in that interrupt: no
//!   interrupt lost, the port as the variables say, the flip kept, the
//!   old bank returned (as tests/paging.rs does for the base Kit's paging);
//! * `fr_update`: the elapsed frames at 50 and 25 fps, late loops counted
//!   in `overruns` and capped, and the idle spins in `fr_spare`.

use ferrite_games::harness::word;
use ferrite_games::kit_support::{self, Map};
use zx::{Machine, Model};

/// The test program: kit_init, fr_init(1), then HALT in a loop; tests
/// call routines through `sled`.
const CODE: &str = "
start:  di
        ld sp,STACK_TOP
        call kit_init
        ld a,1
        call fr_init
main:   halt
        jr main
; fr_update's test: `count` updates, each logging the elapsed frames and
; then burning `work` loops of 33 T.
upd_test:
        ld a,4
        call fr_update
        ld hl,(log_p)
        ld (hl),a
        inc hl
        ld (log_p),hl
        ld bc,(work)
.w:     ld a,b
        or c
        jr z,.e
        dec bc
        jr .w
.e:     ld hl,count
        dec (hl)
        jr nz,upd_test
        ret
log_p:  dw 0
work:   dw 0
count:  db 0
log:    ds 64
park:   jr park
sled:   ds 40
";

fn build(map: Map, modules: &[&str]) -> z80_asm::Assembly {
    kit_support::assemble(&kit_support::program(map, modules, CODE))
}

fn sym(a: &z80_asm::Assembly, n: &str) -> u16 {
    a.symbol(n).unwrap_or_else(|| panic!("no symbol {n}"))
}

/// Call `routine` with A = `a` and interrupts on from `sled`; run until
/// it returns (at most `frames` frames). Returns A.
fn call(mc: &mut Machine, a: &z80_asm::Assembly, routine: &str, reg_a: u8, frames: usize) -> u8 {
    let sled = sym(a, "sled");
    let code = [0x3E, reg_a, 0xCD, sym(a, routine) as u8, (sym(a, routine) >> 8) as u8, 0x18, 0xFE];
    for (i, b) in code.iter().enumerate() {
        mc.poke(sled + i as u16, *b);
    }
    {
        let c = mc.cpu_mut();
        (c.pc, c.iff1, c.iff2, c.halted) = (sled, true, true, false);
    }
    kit_support::run_to(mc, sled + 5, frames);
    (mc.cpu().af >> 8) as u8
}

/// fr_detect with the Kit's variables in contended RAM ($5B00, as the
/// demos had them) and in fast RAM (as core.asm's reserve asks): the
/// same answer on every model, and the same spins (its loop reads only
/// $C000 and its own code).
#[test]
fn fr_detect_names_every_model() {
    let mut spins_by_place = Vec::new();
    for kit_vars in [0x5B00u16, kit_support::TEST_DATA] {
        spins_by_place.push(detect_every_model(kit_vars));
    }
    assert_eq!(spins_by_place[0], spins_by_place[1], "the spins depend on where KIT_VARS is");
}

fn detect_every_model(kit_vars: u16) -> Vec<Vec<u16>> {
    let high = kit_support::assemble(&kit_support::program_vars(Map::High, &["frame.asm"], CODE, kit_vars));
    let low = build(Map::Low, &["frame.asm"]);
    let mut report = Vec::new();
    let mut all_spins = Vec::new();
    for (model, want) in [
        (Model::Spectrum16k, 5),
        (Model::Spectrum48k, 0),
        (Model::Spectrum128k, 1),
        (Model::SpectrumPlus2, 1),
        (Model::SpectrumPlus2A, 2),
        (Model::SpectrumPlus3, 2),
        (Model::Pentagon128, 3),
        (Model::TimexTc2048, 4),
    ] {
        let a = if model == Model::Spectrum16k { &low } else { &high };
        let mut mc = kit_support::start_machine(a, model, "main");
        let hook: Vec<u8> = (0..3).map(|i| mc.peek(sym(a, "isr_hook") + i)).collect();
        let bank_port = mc.peek(sym(a, "bank_port"));
        let f0 = word(&mc, sym(a, "frames"));
        // The spins counted (bank 0, bank 4), for the margins.
        let (c0, c4) = (sym(a, "fr_detect.c0"), sym(a, "fr_detect.c4"));
        let mut spins = Vec::new();
        let sled = sym(a, "sled");
        for (i, b) in [0xCD, sym(a, "fr_detect") as u8, (sym(a, "fr_detect") >> 8) as u8, 0x18, 0xFE].iter().enumerate() {
            mc.poke(sled + i as u16, *b);
        }
        {
            let c = mc.cpu_mut();
            (c.pc, c.iff1, c.iff2, c.halted) = (sled, true, true, false);
        }
        for _ in 0..2_000_000 {
            mc.step_instruction();
            let pc = mc.cpu().pc;
            if pc == c0 || pc == c4 {
                spins.push(mc.cpu().hl);
            }
            if pc == sled + 3 {
                break;
            }
        }
        assert_eq!(mc.cpu().pc, sled + 3, "{model:?}: fr_detect did not return");
        let got = (mc.cpu().af >> 8) as u8;
        let frames = word(&mc, sym(a, "frames")).wrapping_sub(f0);
        report.push(format!("{model:?}: {got} (machine {}, {frames} frames, spins {spins:?})", mc.peek(sym(a, "machine"))));
        assert_eq!(got, want, "{model:?}: fr_detect");
        assert_eq!(mc.peek(sym(a, "fr_model")), want, "{model:?}: fr_model");
        let hook_now: Vec<u8> = (0..3).map(|i| mc.peek(sym(a, "isr_hook") + i)).collect();
        assert_eq!(hook_now, hook, "{model:?}: the ISR hook is back");
        assert_eq!(mc.peek(sym(a, "bank_port")), bank_port, "{model:?}: the bank is back");
        assert!(frames <= 5, "{model:?}: {frames} frames");
        all_spins.push(spins);
    }
    eprintln!("KIT_VARS ${kit_vars:04X}:\n{}", report.join("\n"));
    all_spins
}

/// Port $7FFD as the machine has it (0 on a 48K).
fn port_7ffd(mc: &Machine) -> u8 {
    let d = mc.paging_description();
    d.find("7FFD=").map_or(0, |at| u8::from_str_radix(&d[at + 5..at + 7], 16).unwrap())
}

/// Call `routine` with A = `a`, entering it `k` T-states before the next
/// frame interrupt (a parking loop, then a sled of LD A / NOP timed to
/// the T-state, as tests/paging.rs). Returns (interrupt taken, A after).
fn call_before_int(mc: &mut Machine, a: &z80_asm::Assembly, routine: u16, reg_a: u8, k: u32) -> (bool, u8) {
    let (park, sled, frames) = (sym(a, "park"), sym(a, "sled"), sym(a, "frames"));
    let len = mc.model().frame_tstates();
    {
        let c = mc.cpu_mut();
        (c.pc, c.iff1, c.iff2, c.halted) = (park, false, false, false);
    }
    mc.run_frame();
    let call_at = len - k - 17;
    while mc.frame_tstate() + 12 + 28 <= call_at {
        mc.step_instruction();
    }
    let d = call_at - mc.frame_tstate();
    let sevens = (1..=4).find(|c| (d - 7 * c).is_multiple_of(4)).unwrap();
    let mut code = Vec::new();
    for _ in 0..sevens {
        code.extend([0x3E, reg_a]);
    }
    code.extend(std::iter::repeat_n(0u8, ((d - 7 * sevens) / 4) as usize));
    code.push(0xCD);
    code.extend(routine.to_le_bytes());
    let wait = sled + code.len() as u16;
    code.extend([0x18, 0xFE]);
    assert!(code.len() <= 40);
    for (i, b) in code.iter().enumerate() {
        mc.poke(sled + i as u16, *b);
    }
    {
        let c = mc.cpu_mut();
        (c.pc, c.iff1, c.iff2) = (sled, true, true);
    }
    let before = word(mc, frames);
    let f0 = mc.frame_count();
    let mut entered = None;
    for _ in 0..20_000 {
        mc.step_instruction();
        let pc = mc.cpu().pc;
        if pc == routine && entered.is_none() {
            entered = Some(mc.frame_tstate());
        }
        if pc == wait && mc.frame_count() > f0 && mc.frame_tstate() > 100 {
            break;
        }
    }
    assert_eq!(mc.cpu().pc, wait, "{:?}: the call at k = {k} did not come back", mc.model());
    assert_eq!(entered, Some(len - k), "{:?}: entered at the wrong T-state", mc.model());
    let after = word(mc, frames);
    assert!(after.wrapping_sub(before) <= 1, "{:?}: two interrupts in one frame", mc.model());
    (after != before, (mc.cpu().af >> 8) as u8)
}

#[test]
fn fr_page_keeps_every_interrupt_and_the_isr_flip() {
    let a = build(Map::High, &["frame.asm"]);
    let (bank_port, bank_scr, draw_buf, flip_req) = (sym(&a, "bank_port"), sym(&a, "bank_scr"), sym(&a, "draw_buf"), sym(&a, "flip_req"));
    let fr_page = sym(&a, "fr_page");
    let mut report = Vec::new();
    for model in [Model::Spectrum48k, Model::Spectrum128k, Model::SpectrumPlus2, Model::SpectrumPlus2A, Model::SpectrumPlus3, Model::Pentagon128] {
        let mut mc = kit_support::start_machine(&a, model, "main");
        let is128 = model != Model::Spectrum48k;
        assert_eq!(mc.peek(sym(&a, "machine")), is128 as u8, "{model:?}");
        assert_eq!(mc.peek(sym(&a, "isr_hook") + 1) as u16 | (mc.peek(sym(&a, "isr_hook") + 2) as u16) << 8, sym(&a, "fr_isr"));
        let mut lost = Vec::new();
        for k in 1..=240u32 {
            let bank = [7u8, 0, 3, 1, 4, 6][k as usize % 6];
            let old = mc.peek(bank_port) & 7;
            let buf = mc.peek(draw_buf);
            mc.poke(flip_req, 1); // a frame finished: the ISR shows draw_buf
            let (taken, prev) = call_before_int(&mut mc, &a, fr_page, bank, k);
            let what = format!("{model:?} fr_page({bank}) k {k}");
            if !taken {
                lost.push(k);
            }
            assert_eq!(prev, old, "{what}: the old bank");
            assert_eq!(mc.peek(bank_port), 0x10 | bank, "{what}: bank_port");
            assert_eq!(mc.peek(flip_req), 0, "{what}: the ISR did not flip");
            assert_eq!(mc.peek(bank_scr), buf * 8, "{what}: bank_scr");
            assert_eq!(mc.peek(draw_buf), buf ^ 1, "{what}: draw_buf");
            if is128 {
                assert_eq!(port_7ffd(&mc), mc.peek(bank_port) | mc.peek(bank_scr), "{what}: the port");
            }
        }
        assert!(lost.is_empty(), "{model:?}: interrupts lost {lost:?} T before");
        report.push(format!("{model:?}: 240 entry points, no interrupt lost, every flip kept"));
    }
    eprintln!("{}", report.join("\n"));
}

/// Run `n` updates of `upd_test` at `rate` with `work` loops of 33 T after
/// each; the elapsed frames logged, the frames and overruns it took.
fn updates(mc: &mut Machine, a: &z80_asm::Assembly, rate: u8, n: u8, work: u16) -> (Vec<u8>, u16, u16) {
    let s = |x: &str| sym(a, x);
    let log = s("log");
    mc.poke(s("log_p"), log as u8);
    mc.poke(s("log_p") + 1, (log >> 8) as u8);
    mc.poke(s("work"), work as u8);
    mc.poke(s("work") + 1, (work >> 8) as u8);
    mc.poke(s("count"), n);
    call(mc, a, "fr_init", rate, 5);
    let (f0, o0) = (word(mc, s("frames")), word(mc, s("overruns")));
    call(mc, a, "upd_test", 0, 400);
    let (f1, o1) = (word(mc, s("frames")), word(mc, s("overruns")));
    ((0..n as u16).map(|i| mc.peek(log + i)).collect(), f1.wrapping_sub(f0), o1.wrapping_sub(o0))
}

#[test]
fn fr_update_paces_counts_and_caps() {
    let a = build(Map::High, &["frame.asm"]);
    let mut report = Vec::new();
    for model in [Model::Spectrum48k, Model::Spectrum128k] {
        let mut mc = kit_support::start_machine(&a, model, "main");
        let len = model.frame_tstates();
        // 50 fps, nothing to do: every update 1 frame, the frame idle.
        let (log, frames, over) = updates(&mut mc, &a, 1, 20, 0);
        assert!(log.iter().all(|e| *e == 1), "{model:?} 50 fps: {log:?}");
        assert!((20..=21).contains(&frames) && over == 0, "{model:?}: {frames} frames, {over} overruns");
        let spare = word(&mc, sym(&a, "fr_spare"));
        // (35 T a spin, a little more while the screen is drawn: KIT_VARS
        // at $5B00 is contended.)
        assert!(spare as u32 * 35 > len - 5000 && (spare as u32 * 35) < len, "{model:?}: fr_spare {spare}");
        report.push(format!("{model:?}: 50 fps idle: fr_spare {spare} spins ({} T)", spare as u32 * 35));
        // 25 fps.
        let (log, frames, over) = updates(&mut mc, &a, 2, 20, 0);
        assert!(log.iter().all(|e| *e == 2), "{model:?} 25 fps: {log:?}");
        assert!((40..=42).contains(&frames) && over == 0, "{model:?}: {frames} frames, {over} overruns");
        // 50 fps with 1.5 frames of work: late updates count elapsed 2.
        let work = (len * 3 / 2 / 33) as u16;
        let (log, frames, over) = updates(&mut mc, &a, 1, 20, work);
        let late = log.iter().filter(|e| **e > 1).count() as u16;
        let sum: u16 = log.iter().map(|e| *e as u16).sum();
        assert!(log[1..].iter().all(|e| (1..=2).contains(e)), "{model:?} late: {log:?}");
        assert_eq!(over, late, "{model:?}: overruns {over}, late updates {late}: {log:?}");
        assert!(sum.abs_diff(frames) <= 2, "{model:?}: elapsed sum {sum}, {frames} frames: {log:?}");
        report.push(format!("{model:?}: 1.5 frames of work: elapsed {log:?}, {over} overruns"));
        // 6 frames of work: capped at 4.
        let work = (len * 6 / 33) as u16;
        let (log, _, over) = updates(&mut mc, &a, 1, 6, work);
        assert!(log[1..].iter().all(|e| *e == 4), "{model:?} cap: {log:?}");
        assert_eq!(over, 5 + (log[0] > 1) as u16, "{model:?}: {log:?}");
    }
    eprintln!("{}", report.join("\n"));
}

/// fr_page's declared cost on a flat Z80: the 48K path and the 128K one
/// (its OUTs go nowhere), every bank.
#[test]
fn fr_page_cost() {
    let a = build(Map::High, &["frame.asm"]);
    let text = std::fs::read_to_string(ferrite_games::games_dir().join("kit/frame.asm")).unwrap();
    let d = zxc_contract::parse_source(&text);
    let cost = d.contracts.iter().find(|c| c.name == "fr_page").and_then(|c| c.cost.clone()).unwrap();
    let mut c = kit_support::Cpu::new(&a);
    let (mut lo, mut hi) = (u64::MAX, 0);
    for machine in [0u8, 1] {
        c.poke(c.sym("machine"), machine);
        c.poke(c.sym("bank_port"), 0x10);
        for bank in 0..8u8 {
            let prev = (bank + 5) % 8;
            c.poke(c.sym("bank_port"), 0x10 | prev);
            c.set_a(bank);
            let t = c.call_sym("fr_page");
            assert_eq!(c.a(), prev, "the old bank");
            assert_eq!(c.peek(c.sym("bank_port")), 0x10 | bank);
            (lo, hi) = (lo.min(t), hi.max(t));
            if !cost.holds(t, &|_| 1) {
                eprintln!("fr_page machine {machine} bank {bank}: {t} T, contract {cost}");
            }
        }
    }
    eprintln!("fr_page: {lo}..{hi} T");
    assert!(cost.holds(lo, &|_| 1) && cost.holds(hi, &|_| 1), "fr_page: {lo}..{hi} T, contract {cost}");
}
