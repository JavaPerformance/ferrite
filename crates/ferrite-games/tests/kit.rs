//! The kit demo builds and runs on 48K and 128K at 50 fps; the kit's
//! routines are timed in the emulated machine (for games/kit/README.md).

use ferrite_games::demo;
use ferrite_games::harness::{shots_dir, word};
use zx::{Machine, Model, Options};

fn build() -> zx_pack::BuildOutput {
    let p = demo::project();
    let m = p.manifest().unwrap();
    p.build(&m).unwrap_or_else(|e| panic!("{e}")).output
}

fn sym(out: &zx_pack::BuildOutput, n: &str) -> u16 {
    out.symbols.iter().find(|(s, _)| s == n).unwrap_or_else(|| panic!("{n}")).1
}

fn boot(model: Model, out: &zx_pack::BuildOutput) -> Machine {
    let mut mc = Machine::new(model);
    mc.set_options(Options { tape_sound: false, ..Default::default() });
    mc.load_file("kitdemo.tap", out.file("kitdemo.tap").unwrap()).unwrap();
    mc.set_breakpoints(&[sym(out, "main")]);
    for _ in 0..3000 {
        if mc.run_frame().breakpoint {
            break;
        }
    }
    mc.set_breakpoints(&[]);
    assert_eq!(mc.cpu().pc, sym(out, "main"), "{model:?}: the demo did not start");
    mc
}

#[test]
fn kit_demo_runs_at_50fps() {
    let out = build();
    eprintln!("{}", out.report);
    for model in [Model::Spectrum48k, Model::Spectrum128k] {
        let mut mc = boot(model, &out);
        for _ in 0..50 {
            mc.run_frame();
        }
        let (t0, o0) = (word(&mc, sym(&out, "ticks")), word(&mc, sym(&out, "KIT_VARS") + 3));
        for _ in 0..500 {
            mc.run_frame();
        }
        let (t1, o1) = (word(&mc, sym(&out, "ticks")), word(&mc, sym(&out, "KIT_VARS") + 3));
        eprintln!("{model:?}: {} loops in 500 frames, {} overruns", t1 - t0, o1 - o0);
        assert!(t1 - t0 >= 499, "{model:?}: the demo dropped frames");
        assert_eq!(o1, o0, "{model:?}: overruns");
        let img = zx_gfx::Image::from_argb(352, 296, mc.framebuffer());
        std::fs::create_dir_all(shots_dir()).unwrap();
        std::fs::write(shots_dir().join(format!("kitdemo-{}.png", model.id())), img.scaled(2).encode_png()).unwrap();
    }
}

/// Call `addr` with the given registers at the start of a frame (top
/// border: no contention, no interrupt), return the T-states to its RET.
fn time_call(mc: &mut Machine, main: u16, addr: u16, set: &dyn Fn(&mut zx::z80::Z80)) -> u32 {
    // stop at the top of the demo's main loop (no routine half done) ...
    mc.set_breakpoints(&[main]);
    for _ in 0..3 {
        if mc.run_frame().breakpoint {
            break;
        }
    }
    mc.set_breakpoints(&[]);
    assert_eq!(mc.cpu().pc, main);
    let saved = mc.cpu().clone();
    // ... park the CPU on a JR $ with interrupts off until the frame ends
    let (park, sentinel) = (0xBDF4u16, 0xBDF0u16);
    mc.poke(park, 0x18);
    mc.poke(park + 1, 0xFE);
    mc.poke(sentinel, 0x00);
    {
        let cpu = mc.cpu_mut();
        cpu.pc = park;
        cpu.iff1 = false;
        cpu.iff2 = false;
        cpu.halted = false;
    }
    mc.run_frame();
    // a new frame: call the routine, returning to the sentinel
    let cpu = mc.cpu_mut();
    cpu.sp = 0xBDE0;
    set(cpu);
    cpu.pc = addr;
    let sp = cpu.sp.wrapping_sub(2);
    cpu.sp = sp;
    mc.poke(sp, sentinel as u8);
    mc.poke(sp + 1, (sentinel >> 8) as u8);
    let t0 = mc.frame_tstate() as u64 + mc.frame_count() * mc.model().frame_tstates() as u64;
    mc.set_breakpoints(&[sentinel]);
    for _ in 0..10 {
        if mc.run_frame().breakpoint {
            break;
        }
    }
    mc.set_breakpoints(&[]);
    assert_eq!(mc.cpu().pc, sentinel, "routine at {addr:04X} did not return");
    let t1 = mc.frame_tstate() as u64 + mc.frame_count() * mc.model().frame_tstates() as u64;
    *mc.cpu_mut() = saved;
    (t1 - t0) as u32
}

#[test]
fn kit_routine_timings() {
    let out = build();
    let s = |n: &str| sym(&out, n);
    let mut mc = boot(Model::Spectrum48k, &out);
    let mut rows: Vec<(String, u32)> = Vec::new();
    let main = s("main");
    let mut t = |name: &str, addr: u16, set: &dyn Fn(&mut zx::z80::Z80)| {
        let v = time_call(&mut mc, main, addr, set);
        rows.push((name.to_string(), v));
    };
    let ball = s("gfx_ball");
    t("spr_blit x&7=0 (2 char-row crossings)", s("spr_blit"), &|c| { c.bc = 64 << 8 | 40; c.hl = ball; });
    t("spr_blit x&7=3", s("spr_blit"), &|c| { c.bc = 67 << 8 | 40; c.hl = ball; });
    t("spr_blit y&7=3 (3 crossings)", s("spr_blit"), &|c| { c.bc = 67 << 8 | 43; c.hl = ball; });
    t("spr_unblit 2 cols, y aligned", s("spr_unblit"), &|c| c.bc = 64 << 8 | 40);
    t("spr_unblit 3 cols, y&7=3", s("spr_unblit"), &|c| c.bc = 67 << 8 | 43);
    t("print_glyph", s("print_glyph"), &|c| { c.af = (b'A' as u16) << 8; c.bc = 5 << 8 | 10; c.de = 0x47; });
    t("cell_pix", s("cell_pix"), &|c| c.bc = 5 << 8 | 10);
    t("cell_attr", s("cell_attr"), &|c| c.bc = 5 << 8 | 10);
    t("bg_index", s("bg_index"), &|c| c.bc = 5 << 8 | 10);
    t("rand", s("rand"), &|_| {});
    t("read_input (keys)", s("read_input"), &|_| {});
    t("spr_colour 3x3 cells", s("spr_colour"), &|c| { c.bc = 4 << 8 | 6; c.de = 3 << 8 | 3; c.ix = 0x5C00; });
    t("attr_restore 3x3", s("attr_restore"), &|c| { c.bc = 4 << 8 | 6; c.de = 3 << 8 | 3; });
    t("bg_restore 3x3 cells (glyphs + attrs)", s("bg_restore"), &|c| { c.bc = 4 << 8 | 6; c.de = 3 << 8 | 3; });
    t("bg_draw_rows: 22 rows x 32", s("bg_draw_rows"), &|c| { c.bc = 2; c.de = 22; });
    let mut report = String::from("| routine | T-states (48K, uncontended) |\n|---|---:|\n");
    for (n, v) in &rows {
        report += &format!("| {n} | {v} |\n");
        eprintln!("{n:<44} {v:>7}");
    }
    // The full render: N moving balls (spr_render via the demo's loop)
    let mut mc = boot(Model::Spectrum48k, &out);
    for _ in 0..10 {
        mc.run_frame();
    }
    let prof = ferrite_games::harness::profile(&mut mc, &out.symbols, 100);
    report += "\nDemo loop (5 moving 16x16 painted sprites + ship), average per frame:\n\n| routine | T-states |\n|---|---:|\n";
    for (n, v) in prof.iter().take(14) {
        report += &format!("| {n} | {v:.0} |\n");
    }
    // ISR cost on the 128K with music (kit player) and AY out
    let mut mc = boot(Model::Spectrum128k, &out);
    let isr = sym(&out, "kit_isr");
    mc.set_breakpoints(&[isr]);
    let mut costs = Vec::new();
    for _ in 0..40 {
        let st = mc.run_frame();
        if st.breakpoint {
            let t0 = mc.frame_tstate();
            mc.set_breakpoints(&[]);
            // step to the RETI's return
            let sp = mc.cpu().sp;
            while !(mc.cpu().sp == sp + 2 && mc.cpu().iff1) {
                mc.step_instruction();
            }
            costs.push(mc.frame_tstate() - t0);
            mc.set_breakpoints(&[isr]);
        }
    }
    mc.set_breakpoints(&[]);
    if let Some(m) = costs.iter().max() {
        report += &format!("\nkit_isr on the 128K, no music playing (sound effects only, AY written): max {m} T over {} interrupts\n", costs.len());
    }
    std::fs::create_dir_all(shots_dir()).unwrap();
    std::fs::write(shots_dir().join("kit-timings.md"), &report).unwrap();
    eprintln!("{report}");
}

/// Work per main-loop iteration (from `db_flip`, called right after
/// `frame_sync` returns, to the next `frame_sync`): min, mean, max.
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

/// The demo ported to C (games/kit/demo-c, every call through kit.h):
/// 50 fps on 48K and 128K, no overruns; its frame work next to the asm
/// demo's.
#[test]
fn kit_demo_in_c_runs_at_50fps() {
    let p = demo::project_c();
    let m = p.manifest().unwrap();
    let b = p.build(&m).unwrap_or_else(|e| panic!("{e}"));
    let out = b.output.clone();
    eprintln!("{}\n{}", out.report, b.kit.as_ref().unwrap().report());
    let asm = build();
    for model in [Model::Spectrum48k, Model::Spectrum128k] {
        let mut mc = Machine::new(model);
        mc.set_options(Options { tape_sound: false, ..Default::default() });
        mc.load_file("kitdemoc.tap", out.file("kitdemoc.tap").unwrap()).unwrap();
        mc.set_breakpoints(&[sym(&out, "_main")]);
        for _ in 0..3000 {
            if mc.run_frame().breakpoint {
                break;
            }
        }
        mc.set_breakpoints(&[]);
        assert_eq!(mc.cpu().pc, sym(&out, "_main"), "{model:?}: the C demo did not start: {:?}", ferrite_games::harness::screen_text(&mc));
        for _ in 0..50 {
            mc.run_frame();
        }
        let (t0, o0) = (word(&mc, sym(&out, "_ticks")), word(&mc, sym(&out, "KIT_VARS") + 3));
        for _ in 0..500 {
            mc.run_frame();
        }
        let (t1, o1) = (word(&mc, sym(&out, "_ticks")), word(&mc, sym(&out, "KIT_VARS") + 3));
        let c = work_per_frame(&mut mc, &out, 200);
        let mut ma = boot(model, &asm);
        for _ in 0..50 {
            ma.run_frame();
        }
        let a = work_per_frame(&mut ma, &asm, 200);
        eprintln!(
            "{model:?}: C demo {} loops in 500 frames, {} overruns; work per frame (min/mean/max T): C {c:?}, asm {a:?}",
            t1.wrapping_sub(t0),
            o1.wrapping_sub(o0)
        );
        assert!(t1.wrapping_sub(t0) >= 499, "{model:?}: the C demo dropped frames");
        assert_eq!(o1, o0, "{model:?}: overruns");
        let img = zx_gfx::Image::from_argb(352, 296, mc.framebuffer());
        std::fs::create_dir_all(shots_dir()).unwrap();
        std::fs::write(shots_dir().join(format!("kitdemo-c-{}.png", model.id())), img.scaled(2).encode_png()).unwrap();
    }
}
