//! gx_clear_view (games/kit/pixel.asm) clears with PUSH while interrupts
//! are on: SP points into the buffer, so the frame interrupt pushes its
//! registers there. Its contract says `sp guarded GX_GUARD`: the lowest
//! GX_GUARD bytes of each run are written with LD, so the interrupt's
//! pushes land only on bytes not cleared yet. This test proves it in the
//! real machine (experiment E4's method, as tests/paging.rs): Gauges is
//! booted on the 48K and the 128K, a hook that pushes until the whole
//! ISR (kit_isr, the test hook, fr_isr) uses exactly GX_GUARD bytes is
//! chained in front of isr_hook, and gx_clear_view is entered so that
//! the frame interrupt arrives at every few T-states of its run (the
//! screen's third 0 and the attributes around it full of junk). After
//! each call:
//!
//! * the view's rows are cleared, every byte;
//! * no other byte of the screen (or of bank 7 on the 128K) changed;
//! * the interrupt was taken once (`frames` + 1) and returned: the call
//!   came back to its caller with SP as before;
//! * the ISR used GX_GUARD bytes at the deepest point.
//!
//! A hook 32 bytes deeper than the guard makes the same runs fail
//! (bytes below the view change): the test can see the problem it rules
//! out. It also reports the Kit's own ISR depth (kit_isr + fr_isr).

use ferrite_games::gauges;
use ferrite_games::harness::{word, Game};
use zx::{Machine, Model};

/// Free, uncontended memory in Gauges (above its tables, below its
/// stack): the test's code and its caller's stack.
const CODE: u16 = 0xB400;
const SLED: u16 = 0xB700;
const PARK: u16 = 0xB900;
const TEST_SP: u16 = 0xBC00;
/// The view: rows 64-191 (thirds 1 and 2, one 4 KB run); third 0 below
/// it is junk that must survive.
const VIEW: [u8; 4] = [0, 64, 255, 191];

fn boot(model: Model) -> Game {
    let p = gauges::project();
    let m = p.manifest().unwrap();
    let out = p.build(&m).unwrap_or_else(|e| panic!("{e}")).output;
    let mut mc = Machine::new(model);
    mc.set_options(zx::Options { tape_sound: false, ..Default::default() });
    mc.load_file("gauges.tap", out.file("gauges.tap").unwrap()).unwrap();
    let mut g = Game { m: mc, symbols: out.symbols.clone(), model };
    let main = g.sym("main");
    g.m.set_breakpoints(&[main]);
    for _ in 0..3000 {
        if g.m.run_frame().breakpoint {
            break;
        }
    }
    g.m.set_breakpoints(&[]);
    assert_eq!(g.m.cpu().pc, main, "{model:?}: main not reached");
    g
}

/// The test code: `setup` pages bank 7 at $C000 (128K) and targets the
/// buffer; `deep_hook` pushes `depth` bytes and calls the hook it was
/// chained in front of.
fn test_code(g: &Game, pushes: usize, target: u8) -> z80_asm::Assembly {
    let mut text = String::new();
    for n in ["isr_hook", "gx_target", "page_c000", "machine"] {
        text += &format!("{n} equ {}\n", g.sym(n));
    }
    text += &format!(
        " org {CODE}
setup:  ld a,(machine)
        or a
        jr z,.t
        ld a,7
        call page_c000
.t:     ld a,{target}
        call gx_target
        ld a,(isr_hook)
        ld (deep_next),a
        ld hl,(isr_hook+1)
        ld (deep_next+1),hl
        ld hl,deep_hook
        ld (isr_hook+1),hl
        ld a,$C3
        ld (isr_hook),a
        ret
deep_hook:
        rept {pushes}
        push hl
        endr
        call deep_next
        rept {pushes}
        pop hl
        endr
        ret
deep_next: ds 3
"
    );
    z80_asm::assemble(&text).unwrap_or_else(|e| panic!("{e:?}"))
}

fn poke_all(mc: &mut Machine, a: &z80_asm::Assembly) {
    for (at, bytes) in &a.chunks {
        for (i, b) in bytes.iter().enumerate() {
            mc.poke(at + i as u16, *b);
        }
    }
}

/// Run the routine at `at` (interrupts off) to its return.
fn call(mc: &mut Machine, at: u16) {
    mc.poke(PARK, 0x18);
    mc.poke(PARK + 1, 0xFE);
    let c = mc.cpu_mut();
    (c.sp, c.iff1, c.iff2, c.halted) = (TEST_SP - 2, false, false, false);
    mc.poke(TEST_SP - 2, PARK as u8);
    mc.poke(TEST_SP - 1, (PARK >> 8) as u8);
    mc.cpu_mut().pc = at;
    for _ in 0..1_000_000 {
        mc.step_instruction();
        if mc.cpu().pc == PARK {
            return;
        }
    }
    panic!("{at:04X} did not return");
}

struct Run {
    /// Interrupts taken during the call.
    taken: u16,
    /// The ISR's deepest stack use below the interrupted SP.
    depth: u16,
    /// The call's T-states.
    t: u32,
}

/// Call gx_clear_view (A = 0) with interrupts on, entering it `k`
/// T-states before the next frame interrupt.
fn clear_before_int(g: &mut Game, k: u32) -> Run {
    let (frames, routine, kit_isr) = (g.sym("frames"), g.sym("gx_clear_view"), g.sym("kit_isr"));
    let mc = &mut g.m;
    let len = mc.model().frame_tstates();
    mc.poke(PARK, 0x18);
    mc.poke(PARK + 1, 0xFE);
    {
        let c = mc.cpu_mut();
        (c.pc, c.sp, c.iff1, c.iff2, c.halted) = (PARK, TEST_SP, false, false, false);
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
        code.extend([0x3E, 0]); // LD A,0 (7 T)
    }
    code.extend(std::iter::repeat_n(0u8, ((d - 7 * sevens) / 4) as usize));
    code.push(0xCD);
    code.extend(routine.to_le_bytes());
    let wait = SLED + code.len() as u16;
    code.extend([0x18, 0xFE]);
    assert!(wait + 2 <= PARK);
    for (i, b) in code.iter().enumerate() {
        mc.poke(SLED + i as u16, *b);
    }
    {
        let c = mc.cpu_mut();
        (c.pc, c.iff1, c.iff2) = (SLED, true, true);
    }
    let before = word(mc, frames);
    let (mut entered, mut left) = (None, None);
    let (mut in_isr, mut isr_sp, mut depth) = (false, 0u16, 0u16);
    let f0 = mc.frame_count();
    for _ in 0..200_000 {
        mc.step_instruction();
        let (pc, sp) = (mc.cpu().pc, mc.cpu().sp);
        let now = (mc.frame_count() - f0) as u32 * len + mc.frame_tstate();
        if pc == routine && entered.is_none() {
            entered = Some(now);
        }
        if pc == kit_isr && !in_isr {
            (in_isr, isr_sp) = (true, sp.wrapping_add(2));
        }
        if in_isr {
            depth = depth.max(isr_sp.wrapping_sub(sp));
            if sp == isr_sp {
                in_isr = false;
            }
        }
        if pc == wait {
            left = Some(now);
            break;
        }
    }
    let (e, l) = (entered.expect("not entered"), left.unwrap_or_else(|| panic!("k {k}: the call did not come back")));
    assert_eq!(mc.cpu().sp, TEST_SP, "k {k}: SP not restored");
    Run { taken: word(mc, frames).wrapping_sub(before), depth, t: l - e }
}

/// The screen's bitmap as the CPU sees it at `base` (and its attributes).
fn snapshot(mc: &Machine, base: u16) -> Vec<u8> {
    (0..6912u16).map(|i| mc.peek(base + i)).collect()
}

fn junk(mc: &mut Machine, base: u16, seed: u32) {
    let mut r = seed.wrapping_mul(2654435761) | 1;
    for i in 0..6912u16 {
        r ^= r << 13;
        r ^= r >> 17;
        r ^= r << 5;
        mc.poke(base + i, (r >> 8) as u8 | 1);
    }
}

/// One machine: the Kit's ISR depth, then gx_clear_view interrupted at
/// every `step` T-states of its run with the ISR exactly GX_GUARD deep
/// (all must pass), then 32 bytes deeper (some must fail).
fn check(model: Model) -> String {
    let base: u16 = if model == Model::Spectrum48k { 0x4000 } else { 0xC000 };
    let target = (base >> 8) as u8;
    let guard = 64u16; // GX_GUARD's default (Gauges does not set it)
    let mut g = boot(model);
    // The Kit's own ISR (kit_isr + fr_isr), with an empty test hook.
    let code = test_code(&g, 0, target);
    poke_all(&mut g.m, &code);
    call(&mut g.m, code.symbol("setup").unwrap());
    let view = g.sym("gx_view");
    for (i, b) in VIEW.iter().enumerate() {
        g.m.poke(view + i as u16, *b);
    }
    let r = clear_before_int(&mut g, 5000);
    assert_eq!(r.taken, 1);
    let kit_depth = r.depth - 2; // less the test hook's CALL
    let duration = clear_before_int(&mut g, 60_000).t;
    // Hooks at GX_GUARD, then 32 bytes beyond.
    let mut out = format!("{model:?}: the Kit's ISR (kit_isr + fr_isr) {kit_depth} bytes; gx_clear_view {duration} T");
    for extra in [0u16, 32] {
        let mut g = boot(model);
        let pushes = ((guard + extra - kit_depth - 2) / 2) as usize;
        let code = test_code(&g, pushes, target);
        poke_all(&mut g.m, &code);
        call(&mut g.m, code.symbol("setup").unwrap());
        for (i, b) in VIEW.iter().enumerate() {
            g.m.poke(view + i as u16, *b);
        }
        let spans = zx_gfx::raster::view_spans(VIEW);
        let (mut runs, mut bad, mut deepest) = (0, Vec::new(), 0);
        let mut k = 8;
        while k < duration {
            junk(&mut g.m, base, k);
            let before = snapshot(&g.m, base);
            let r = clear_before_int(&mut g, k);
            runs += 1;
            deepest = deepest.max(r.depth);
            if r.taken == 0 && r.t <= k + 40 {
                break; // it ended before the interrupt (contention varies with the frame's timing)
            }
            assert_eq!(r.taken, 1, "{model:?} k {k}: interrupts taken {} (call {} T)", r.taken, r.t);
            let after = snapshot(&g.m, base);
            let mut want = before.clone();
            for &(o, n) in &spans {
                want[o..o + n].fill(0);
            }
            if after != want {
                let first = (0..6912).find(|&i| after[i] != want[i]).unwrap();
                bad.push(format!("k {k}: byte {:04X}", base as usize + first));
            }
            k += 97;
        }
        if extra == 0 {
            assert_eq!(deepest, guard, "{model:?}: the ISR's depth");
            assert!(bad.is_empty(), "{model:?}: ISR {deepest} bytes deep (GX_GUARD {guard}): {} of {runs} runs wrong: {:?}", bad.len(), &bad[..bad.len().min(5)]);
            out += &format!("; ISR {deepest} bytes deep: {runs} entries, all right");
        } else {
            assert!(!bad.is_empty(), "{model:?}: an ISR {deepest} bytes deep should spoil the bytes below the view");
            out += &format!("; {deepest} bytes deep: {} of {runs} wrong (as expected)", bad.len());
        }
    }
    out
}

#[test]
fn push_clear_survives_the_frame_interrupt() {
    let report: Vec<String> = std::thread::scope(|s| {
        let h: Vec<_> = [Model::Spectrum48k, Model::Spectrum128k].into_iter().map(|m| s.spawn(move || check(m))).collect();
        h.into_iter().map(|h| h.join().unwrap()).collect()
    });
    eprintln!("{}", report.join("\n"));
}
