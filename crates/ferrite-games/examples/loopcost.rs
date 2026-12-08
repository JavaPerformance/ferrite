//! Debug: game loop cost distribution per level and machine.
use ferrite_games::{harness::{loop_costs, Game}, showcase};
use zx::{Key, Model};

fn main() {
    let p = showcase::project();
    let out = p.build(&p.manifest().unwrap()).unwrap_or_else(|e| panic!("{e}")).output;
    let levels: Vec<u8> = std::env::args().filter_map(|a| a.strip_prefix("level=").map(|v| v.parse().unwrap())).collect();
    let levels = if levels.is_empty() { vec![0, 1, 2, 3, 4, 5, 6, 7] } else { levels };
    for model in [Model::Spectrum48k, Model::Spectrum128k] {
        for &lv in &levels {
            let mut g = Game::boot(model, &out, "glimmerwood.tap");
            g.poke("g_levsel", lv);
            g.press(&[Key::Enter], 3);
            g.run(5);
            g.poke("g_cheat", 7);
            g.run(200);
            let mut c = loop_costs(&mut g, "game_frame", "game_frame.ontime", 1500);
            c.sort();
            let avg = c.iter().map(|&x| x as u64).sum::<u64>() / c.len().max(1) as u64;
            let p = |q: f64| c[((c.len() - 1) as f64 * q) as usize];
            let over = c.iter().filter(|&&x| x > model.frame_tstates() - 300).count();
            println!("{model:?} level {lv}: n={} avg {avg} p50 {} p90 {} p99 {} max {} (>frame: {over}) level now {}", c.len(), p(0.5), p(0.9), p(0.99), p(1.0), g.peek("g_level"));
        }
    }
}
