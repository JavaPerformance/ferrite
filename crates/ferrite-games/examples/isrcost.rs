//! The ISR's cost with music on the 128K: title (zx-music PT3 player) and
//! game (the kit's player), and on the 48K title (kit player, beeper lead).
use ferrite_games::{harness::Game, showcase};
use zx::{Key, Model};

fn isr_costs(g: &mut Game, frames: usize) -> (u32, u32) {
    let isr = g.sym("kit_isr");
    let (mut max, mut sum, mut n) = (0, 0u64, 0u64);
    g.m.set_breakpoints(&[isr]);
    let mut f = 0;
    while f < frames {
        let st = g.m.run_frame();
        if !st.breakpoint {
            f += 1;
            continue;
        }
        let t0 = g.m.frame_tstate();
        let sp = g.m.cpu().sp;
        g.m.set_breakpoints(&[]);
        g.m.step_instruction();
        while !(g.m.cpu().sp == sp + 2 && g.m.cpu().iff1) {
            g.m.step_instruction();
        }
        let c = g.m.frame_tstate() - t0 + 19; // + the IM 2 acknowledge
        if c > 5500 && g.peek("g_scene") == 1 {
            println!("  long ISR {c} T: state {} scene {} mus_on {} xhook {:02X} sfx_left {}", g.peek("g_state"), g.peek("g_scene"), g.peek("mus_on"), g.peek("mus_xhook"), g.peek("sfx_left"));
        }
        max = max.max(c);
        sum += c as u64;
        n += 1;
        g.m.set_breakpoints(&[isr]);
    }
    g.m.set_breakpoints(&[]);
    (max, (sum / n.max(1)) as u32)
}

fn main() {
    let p = showcase::project();
    let out = p.build(&p.manifest().unwrap()).unwrap().output;
    for model in [Model::Spectrum48k, Model::Spectrum128k] {
        let mut g = Game::boot(model, &out, "glimmerwood.tap");
        let (max, avg) = isr_costs(&mut g, 300);
        println!("{model:?} title ISR: avg {avg} T, max {max} T");
        let mut g = Game::boot(model, &out, "glimmerwood.tap");
        g.press(&[Key::Enter], 3);
        for _ in 0..400 {
            g.run(1);
            if g.peek("g_scene") == 1 && g.word("g_dbg_loops") > 5 {
                break;
            }
        }
        assert_eq!(g.peek("g_scene"), 1);
        g.poke("g_cheat", 7);
        let (max, avg) = isr_costs(&mut g, 1000);
        println!("{model:?} game ISR: avg {avg} T, max {max} T");
    }
}
