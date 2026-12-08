//! Debug: profile the costliest game-loop iterations (deterministic rerun).
use ferrite_games::{harness::Game, showcase};
use zx::{Key, Model};

fn run(out: &zx_pack::BuildOutput, model: Model, lv: u8, prof: &[usize]) -> (Vec<u32>, Vec<(usize, Vec<(String, u64)>, String)>) {
    let mut g = Game::boot(model, out, "glimmerwood.tap");
    g.poke("g_levsel", lv);
    g.press(&[Key::Enter], 3);
    g.run(5);
    g.poke("g_cheat", 7);
    g.run(200);
    let (top, after) = (g.sym("game_frame"), g.sym("game_frame.ontime"));
    let frame_len = model.frame_tstates() as u64;
    g.m.set_breakpoints(&[top, after]);
    let mut globals: Vec<(u16, String)> = out.symbols.iter().filter(|(n, _)| !n.contains('.') && n.chars().next().is_some_and(|c| c.is_ascii_lowercase())).map(|(n, a)| (*a, n.clone())).collect();
    globals.sort();
    let (mut costs, mut profs) = (Vec::new(), Vec::new());
    let mut start = None;
    let mut n = 0;
    let mut info = String::new();
    while n < 1500 {
        let st = g.m.run_frame();
        if !st.breakpoint {
            n += 1;
            continue;
        }
        let now = g.m.frame_count() * frame_len + g.m.frame_tstate() as u64;
        let pc = g.m.cpu().pc;
        if pc == after {
            start = Some(now);
            if prof.contains(&costs.len()) {
                g.m.set_profiling(true);
                g.m.reset_profile();
                let ent = g.sym("ENT");
                let shown: Vec<String> = (0..7u16).filter(|i| g.m.peek(ent + i * 32) & 1 != 0).map(|i| format!("{}@{},{}", g.m.peek(ent + i * 32 + 16), g.m.peek(ent + i * 32 + 1), g.m.peek(ent + i * 32 + 2))).collect();
                info = format!("flare {} job {} state {} bgq {} sprites [{}]", g.peek("g_flare"), g.peek("g_jobl"), g.peek("g_state"), g.peek("bgq_n"), shown.join(" "));
            }
        } else if pc == top {
            if let Some(s) = start.take() {
                if g.m.profile().is_some() {
                    let p = g.m.profile().unwrap().to_vec();
                    g.m.set_profiling(false);
                    let mut acc: std::collections::HashMap<String, u64> = Default::default();
                    for (pc, &t) in p.iter().enumerate() {
                        if t > 0 {
                            let i = globals.partition_point(|(a, _)| *a as usize <= pc);
                            let nm = if i == 0 { "?".into() } else { globals[i - 1].1.clone() };
                            *acc.entry(nm).or_default() += t as u64;
                        }
                    }
                    let mut v: Vec<_> = acc.into_iter().collect();
                    v.sort_by(|a, b| b.1.cmp(&a.1));
                    profs.push((costs.len(), v, info.clone()));
                }
                costs.push((now - s) as u32);
            }
        }
    }
    (costs, profs)
}

fn main() {
    let model = if std::env::args().any(|a| a == "128") { Model::Spectrum128k } else { Model::Spectrum48k };
    let lv: u8 = std::env::args().find_map(|a| a.strip_prefix("level=").map(|v| v.parse().unwrap())).unwrap_or(5);
    let p = showcase::project();
    let out = p.build(&p.manifest().unwrap()).unwrap_or_else(|e| panic!("{e}")).output;
    let (costs, _) = run(&out, model, lv, &[]);
    let mut idx: Vec<usize> = (0..costs.len()).filter(|&i| costs[i] < 1_000_000).collect();
    idx.sort_by_key(|&i| std::cmp::Reverse(costs[i]));
    let top: Vec<usize> = idx.iter().take(4).copied().collect();
    let (costs2, profs) = run(&out, model, lv, &top);
    for (i, v, info) in profs {
        println!("iteration {i}: {} T (rerun {}) {info}", costs[i], costs2[i]);
        for (n, t) in v.iter().take(14) {
            println!("    {n:<18} {t}");
        }
    }
}
