//! Debug: the autopilot game on the 128K; report the state at late frames.
use ferrite_games::{harness::Game, showcase};
use zx::{Key, Model};

fn main() {
    let p = showcase::project();
    let out = p.build(&p.manifest().unwrap()).unwrap().output;
    let mut g = Game::boot(Model::Spectrum128k, &out, "glimmerwood.tap");
    g.poke("g_levsel", 0);
    g.press(&[Key::Enter], 3);
    for _ in 0..400 {
        g.run(1);
        if g.peek("g_scene") == 1 && g.peek("g_state") == 0 && g.word("g_dbg_loops") > 2 {
            break;
        }
    }
    g.poke("g_cheat", 4);
    let mut last = g.word("g_dbg_over");
    let mut prev = String::new();
    for f in 0..2500 {
        let ent = g.sym("ENT");
        let now = format!("f{f} state {} timer {} lives {} flare {} job {} dew {} inv {} sprites {}", g.peek("g_state"), g.peek("g_timer"), g.peek("g_lives"), g.peek("g_flare"), g.peek("g_jobl"), g.peek("g_dewon"), g.peek("g_inv"), (0..6u16).filter(|i| g.m.peek(ent + i * 32) & 1 != 0).count());
        g.run(1);
        let o = g.word("g_dbg_over");
        if o != last {
            println!("late after: {prev}\n       now: {now}");
            last = o;
        }
        prev = now;
        if g.peek("g_scene") != 1 {
            break;
        }
    }
}
