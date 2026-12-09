//! Glimmerwood: measurement helpers for the frame budget (development
//! tools, all `#[ignore]`; see games/showcase/README.md "Frame budget").
//!
//!   GW_SRC=dir        .asm files in `dir` replace games/showcase's (to
//!                     measure an older or other version); default: none
//!   GW_FRAMES=n       frames per budget run (default 12000)
//!   GW_SEEDS=n        seeds for the garden sweep (default 102)
//!   GW_THREADS=n      worker threads (default 8)
//!
//!   cargo test --release -p ferrite-games --test gw_polish -- --ignored --nocapture gw_budget
//!   cargo test --release -p ferrite-games --test gw_polish -- --ignored --nocapture gw_sweep
//!
//! `gw_budget`: long autopilot runs (8 seeds x 8 starting gardens
//! invulnerable, and every other garden mortal, which goes on into the
//! attract mode; 48K, 128K, +3) with the loop's work per iteration in
//! parts, as tmp/glimmerwood-1.1's budget measured it. `gw_sweep`: every
//! garden from each seed, invulnerable autopilot, until dawn (at most
//! 120 s), counting the game's own late frames (g_dbg_over).
use ferrite_games::harness::Game;
use ferrite_games::project::Project;
use ferrite_games::showcase;
use zx::{Key, Model};

fn env_num(name: &str, default: usize) -> usize {
    std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(default)
}

fn build() -> zx_pack::BuildOutput {
    let mut p: Project = showcase::project();
    if let Ok(dir) = std::env::var("GW_SRC") {
        for e in std::fs::read_dir(&dir).unwrap() {
            let path = e.unwrap().path();
            if path.extension().is_some_and(|x| x == "asm") {
                let name = path.file_name().unwrap().to_string_lossy().to_string();
                p.generated.insert(name, std::fs::read(&path).unwrap());
            }
        }
        eprintln!("sources: games/showcase with the .asm files of {dir}");
    }
    p.build(&p.manifest().unwrap()).unwrap_or_else(|e| panic!("{e}")).output
}

/// Run `jobs` on GW_THREADS threads.
fn pool<J: Sync, R: Send>(jobs: &[J], f: impl Fn(&J) -> R + Sync) -> Vec<R> {
    let next = std::sync::atomic::AtomicUsize::new(0);
    let out = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for _ in 0..env_num("GW_THREADS", 8) {
            s.spawn(|| loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                if i >= jobs.len() {
                    break;
                }
                let r = f(&jobs[i]);
                out.lock().unwrap().push((i, r));
            });
        }
    });
    let mut v = out.into_inner().unwrap();
    v.sort_by_key(|x| x.0);
    v.into_iter().map(|x| x.1).collect()
}

const MODELS: [Model; 3] = [Model::Spectrum48k, Model::Spectrum128k, Model::SpectrumPlus3];
const SEEDS: [u16; 8] = [0x003E, 0x0005, 0x4539, 0x78DD, 0xCC5D, 0xDAA5, 0x1196, 0x5381];

/// From the title with ENTER on `garden`, the random numbers from `seed`
/// (set as the game starts), g_cheat set once play begins.
fn start(out: &zx_pack::BuildOutput, model: Model, seed: u16, garden: u8, cheat: u8) -> Game {
    let mut g = Game::boot(model, out, "glimmerwood.tap");
    let gstart = g.sym("game_start");
    g.poke("g_levsel", garden);
    g.m.key(Key::Enter, true);
    g.m.set_breakpoints(&[gstart]);
    let mut n = 0;
    loop {
        let st = g.m.run_frame();
        if st.breakpoint && g.m.cpu().pc == gstart {
            break;
        }
        n += 1;
        if n == 3 {
            g.m.key(Key::Enter, false);
        }
        assert!(n < 2000, "no game");
    }
    g.m.key(Key::Enter, false);
    let a = g.sym("rnd_seed");
    g.m.poke(a, seed as u8);
    g.m.poke(a + 1, (seed >> 8) as u8);
    g.m.set_breakpoints(&[]);
    for _ in 0..400 {
        g.m.run_frame();
        if g.peek("g_scene") != 0 && g.peek("g_state") == 0 && g.word("g_dbg_loops") > 2 {
            break;
        }
    }
    g.poke("g_cheat", cheat);
    g
}

/// The parts of an iteration: db_flip, db_begin, bg_apply, spr_render,
/// flare_draw, hud_draw, dawn_draw, db_end, the game's logic,
/// light_update, sync_sprites.
const PARTS: [&str; 11] = ["flip", "begin", "bg", "sprites", "flare", "hud", "dawn", "db_end", "logic", "light", "sync"];

#[derive(Default, Clone)]
struct Budget {
    frames: u64,
    iters: u64,
    late: u32,
    max: u32,
    over66: u32,
    over68: u32,
    /// the least time left before the next interrupt when an iteration
    /// ended (T; negative: it ran past it)
    slack: i64,
    /// (work, parts, where) of the iterations before late frames
    lates: Vec<(u32, [u32; 11], String)>,
    /// (work, parts, where) of the iterations over 63,000 T
    worst: Vec<(u32, [u32; 11], String)>,
}

fn budget_run(out: &zx_pack::BuildOutput, model: Model, seed: u16, garden: u8, cheat: u8, frames: usize) -> Budget {
    let mut g = start(out, model, seed, garden, cheat);
    let (ontime, top, gstart, common) = (g.sym("game_frame.ontime"), g.sym("game_frame"), g.sym("game_start"), g.sym("game_frame.common"));
    let flen = model.frame_tstates() as u64;
    // ontime + 3k: the calls db_flip ... db_end, then the logic to .common
    let mut marks_at: Vec<u16> = (0..9).map(|k| ontime + 3 * k).collect();
    marks_at.push(common);
    marks_at.push(common + 3);
    let mut bps = marks_at.clone();
    bps.extend([top, gstart]);
    g.m.set_breakpoints(&bps);
    let mut b = Budget { slack: i64::MAX, ..Default::default() };
    let mut marks: [Option<u64>; 11] = [None; 11];
    let mut last: Option<(u32, [u32; 11])> = None;
    let mut games_late = 0u32;
    let mut over = g.word("g_dbg_over");
    let f0 = g.m.frame_count();
    let what = |g: &Game, iters: u64| format!("{model:?} seed {seed:04X}, from garden {}, cheat {cheat}, iteration {iters}, garden {}", garden + 1, g.peek("g_level") as u32 + 1);
    while g.m.frame_count() < f0 + frames as u64 {
        let st = g.m.run_frame();
        if !st.breakpoint {
            continue;
        }
        let now = g.m.frame_count() * flen + g.m.frame_tstate() as u64;
        let pc = g.m.cpu().pc;
        if pc == ontime {
            let o = g.word("g_dbg_over");
            if o != over
                && let Some((w, p)) = last
            {
                let t = g.m.frame_tstate();
                b.lates.push((w, p, format!("{}; the flip after T {t} of the next frame", what(&g, b.iters))));
            }
            over = o;
            last = None;
        }
        if let Some(k) = marks_at.iter().position(|&x| x == pc) {
            marks[k] = Some(now);
        } else if pc == top {
            if marks.iter().all(|m| m.is_some()) {
                let m: Vec<u64> = marks.iter().map(|x| x.unwrap()).collect();
                let w = (now - m[0]) as u32;
                if w as u64 > 2 * flen {
                    // a garden's end: level_start and its banner came in between
                    marks = [None; 11];
                    last = None;
                    continue;
                }
                let mut p = [0u32; 11];
                for k in 0..11 {
                    p[k] = ((if k == 10 { now } else { m[k + 1] }) - m[k]) as u32;
                }
                b.iters += 1;
                b.max = b.max.max(w);
                b.slack = b.slack.min(flen as i64 - (m[0] % flen) as i64 - w as i64);
                b.over66 += (w > 66_000) as u32;
                b.over68 += (w > 68_000) as u32;
                if w > 63_000 {
                    b.worst.push((w, p, what(&g, b.iters)));
                }
                last = Some((w, p));
            }
            marks = [None; 11];
        } else if pc == gstart {
            games_late += g.word("g_dbg_over") as u32;
            over = 0;
            marks = [None; 11];
            last = None;
        }
    }
    g.m.set_breakpoints(&[]);
    b.late = games_late + g.word("g_dbg_over") as u32;
    b.frames = frames as u64;
    b
}

fn parts(p: &[u32; 11]) -> String {
    PARTS.iter().zip(p).map(|(n, t)| format!("{n} {t}")).collect::<Vec<_>>().join(", ")
}

#[test]
#[ignore]
fn gw_budget() {
    let out = build();
    let frames = env_num("GW_FRAMES", 12000);
    let mut jobs = Vec::new();
    for model in MODELS {
        for &seed in &SEEDS {
            for garden in 0..8u8 {
                jobs.push((model, seed, garden, 4u8 | 1));
                if garden % 2 == 0 {
                    jobs.push((model, seed, garden, 4)); // mortal: on into the attract mode
                }
            }
        }
    }
    let t0 = std::time::Instant::now();
    let res = pool(&jobs, |&(model, seed, garden, cheat)| budget_run(&out, model, seed, garden, cheat, frames));
    println!("== frame budget: {} runs of {frames} frames ({:.0} s)", jobs.len(), t0.elapsed().as_secs_f64());
    println!("model  frames      iterations  late  most work (T)  > 66,000 T  > 68,000 T  least slack (T)");
    for model in MODELS {
        let mut s = Budget { slack: i64::MAX, ..Default::default() };
        for (j, x) in res.iter().enumerate() {
            if jobs[j].0 != model {
                continue;
            }
            s.frames += x.frames;
            s.iters += x.iters;
            s.late += x.late;
            s.max = s.max.max(x.max);
            s.over66 += x.over66;
            s.over68 += x.over68;
            s.slack = s.slack.min(x.slack);
            s.worst.extend(x.worst.iter().cloned());
            s.lates.extend(x.lates.iter().cloned());
        }
        println!("{:6} {:10} {:11} {:5} {:14} {:11} {:11} {:16}", format!("{model:?}").replace("Spectrum", ""), s.frames, s.iters, s.late, s.max, s.over66, s.over68, s.slack);
        s.worst.sort_by_key(|x| std::cmp::Reverse(x.0));
        for (w, p, what) in s.worst.iter().take(4) {
            println!("         most: {w} T ({}): {what}", parts(p));
        }
        for (w, p, what) in &s.lates {
            println!("         late after {w} T ({}): {what}", parts(p));
        }
    }
    println!("(a frame: 69,888 T on the 48K, 70,908 T on the 128K and +3; work: from frame_sync's return to the next loop, the interrupt included)");
}

#[test]
#[ignore]
fn gw_sweep() {
    let out = build();
    let n = env_num("GW_SEEDS", 102);
    // the eight seeds above, then a fixed pseudo-random sequence
    let mut seeds: Vec<u16> = SEEDS.to_vec();
    let mut x = 0x2545u32;
    while seeds.len() < n {
        x = x.wrapping_mul(1_103_515_245).wrapping_add(12345) & 0x7FFF_FFFF;
        let s = (x >> 8) as u16;
        if !seeds.contains(&s) {
            seeds.push(s);
        }
    }
    seeds.truncate(n);
    let mut jobs = Vec::new();
    for model in MODELS {
        for &seed in &seeds {
            for garden in 0..8u8 {
                jobs.push((model, seed, garden));
            }
        }
    }
    let t0 = std::time::Instant::now();
    let res = pool(&jobs, |&(model, seed, garden)| {
        let mut g = start(&out, model, seed, garden, 4 | 1);
        let mut done = None;
        for f in 0..120 * 50 {
            g.m.run_frame();
            if g.peek("g_dbg_level") >= 1 {
                done = Some(f);
                break;
            }
        }
        (done, g.word("g_dbg_over"))
    });
    let late: u32 = res.iter().map(|r| r.1 as u32).sum();
    let unfinished = res.iter().filter(|r| r.0.is_none()).count();
    println!("== garden sweep: {} runs ({} seeds x 3 models x 8 gardens; {:.0} s): {late} late frames, {unfinished} unfinished", jobs.len(), seeds.len(), t0.elapsed().as_secs_f64());
    for (j, r) in res.iter().enumerate() {
        let (model, seed, garden) = jobs[j];
        if r.1 != 0 || r.0.is_none() {
            println!("  {model:?} seed {seed:04X} garden {}: {} late, {}", garden + 1, r.1, r.0.map_or("not finished in 120 s".to_string(), |f| format!("dawn after {:.1} s", f as f64 / 50.0)));
        }
    }
    for model in MODELS {
        let t: Vec<f64> = res.iter().zip(&jobs).filter(|(r, j)| j.0 == model && r.0.is_some()).map(|(r, _)| r.0.unwrap() as f64 / 50.0).collect();
        let max = t.iter().cloned().fold(0.0, f64::max);
        println!("  {model:?}: dawn in {:.1} s on average, {max:.1} s at most", t.iter().sum::<f64>() / t.len().max(1) as f64);
    }
}

/// Screenshots of every garden on the 48K and 128K (FERRITE_SHOTS):
/// `gardenN-early` (seed $003E, mortal autopilot after 8 s: the lanterns
/// being lit, the creatures out) and `gardenN-busy` (invulnerable, endless
/// glow, no dawn, after 18 s: most lanterns lit, flares).
#[test]
#[ignore]
fn gw_shots() {
    let out = build();
    for model in [Model::Spectrum48k, Model::Spectrum128k] {
        for garden in 0..8u8 {
            let mut g = start(&out, model, 0x003E, garden, 4);
            g.m.run_frame();
            for _ in 0..400 {
                g.m.run_frame();
            }
            g.shot(&format!("garden{}-early", garden + 1));
            let mut g = start(&out, model, 0x003E, garden, 8 | 4 | 2 | 1);
            for _ in 0..900 {
                g.m.run_frame();
            }
            g.shot(&format!("garden{}-busy", garden + 1));
        }
    }
}

/// The HUD is right: whenever the score, best score, lives, glow and
/// lanterns have stood still for 40 frames (the HUD draws only a few
/// glyphs a frame, so it may lag behind a change), every HUD cell of the
/// displayed screen shows its glyph (pixels and colour): the digits, the
/// life icons, the lantern icons and the glow bar's cells.
#[test]
#[ignore]
fn gw_hud_check() {
    let out = build();
    let mut jobs = Vec::new();
    for model in MODELS {
        for &seed in &SEEDS[..4] {
            for garden in 0..8u8 {
                for cheat in [4u8 | 1, 4 | 2 | 1, 4] {
                    jobs.push((model, seed, garden, cheat));
                }
            }
        }
    }
    let res = pool(&jobs, |&(model, seed, garden, cheat)| {
        let mut g = start(&out, model, seed, garden, cheat);
        let glyph = |g: &Game, code: u8| -> [u8; 8] { std::array::from_fn(|k| g.m.peek(0xF800 + k as u16 * 256 + code as u16)) };
        let (score, hi, lives, glow, nlant, lant) = (g.sym("g_score"), g.sym("g_hiscore"), g.sym("g_lives"), g.sym("g_glow"), g.sym("g_nlant"), g.sym("LANT"));
        let state = |g: &Game| -> Vec<u8> {
            let mut v: Vec<u8> = (0..3).map(|i| g.m.peek(score + i)).collect();
            v.extend((0..3).map(|i| g.m.peek(hi + i)));
            v.push(g.m.peek(lives));
            v.push(g.m.peek(glow));
            let n = g.m.peek(nlant);
            v.extend((0..n as u16).map(|i| (g.m.peek(lant + i * 8 + 2) != 0) as u8));
            v.push(g.peek("g_scene"));
            v.push(g.peek("g_state"));
            v
        };
        let (mut last, mut still, mut checks, mut bad) = (Vec::new(), 0, 0u32, Vec::new());
        for f in 0..3000 {
            g.m.run_frame();
            let s = state(&g);
            if s == last {
                still += 1;
            } else {
                still = 0;
                last = s.clone();
            }
            if still < 40 || g.peek("g_scene") == 0 || g.peek("g_state") != 0 || g.peek("g_dawntxt") != 0 {
                continue;
            }
            still = 0;
            checks += 1;
            let scr = g.m.save_screen();
            // (column, row, glyph, attribute or None)
            let mut want: Vec<(u8, u8, u8, Option<u8>)> = Vec::new();
            for (col, a, attr) in [(6u8, score, 0x46u8), (17, hi, 0x45)] {
                for i in 0..3u8 {
                    let b = g.m.peek(a + i as u16);
                    want.push((col + 2 * i, 0, b'0' + (b >> 4), Some(attr)));
                    want.push((col + 2 * i + 1, 0, b'0' + (b & 15), Some(attr)));
                }
            }
            let nl = g.m.peek(lives).min(5);
            for i in 0..5u8 {
                want.push((26 + i, 0, if i < nl { 15 } else { b' ' }, Some(0x46)));
            }
            let n = g.m.peek(nlant);
            for i in 0..n {
                let lit = g.m.peek(lant + i as u16 * 8 + 2) != 0;
                want.push((25 + i, 1, if lit { 17 } else { 16 }, Some(if lit { 0x46 } else { 0x07 })));
            }
            // the glow bar: redrawn when glow / 4 changes, each cell with
            // the glow of that moment (1.0's design), so at rest a cell
            // may show any glow within 3 units
            let gl = g.m.peek(glow) as i32;
            let mut alt: Vec<(u8, Vec<u8>)> = Vec::new();
            for k in 0..16u8 {
                let v = (gl - 8 * k as i32).clamp(0, 8) as u8;
                want.push((6 + k, 1, 4 + v, Some(if gl < 24 { 0x42 } else { 0x44 })));
                alt.push((6 + k, (gl - 3..=gl + 3).map(|x| 4 + (x - 8 * k as i32).clamp(0, 8) as u8).collect()));
            }
            for (col, row, code, attr) in want {
                let px: [u8; 8] = std::array::from_fn(|k| scr[k * 256 + row as usize * 32 + col as usize]);
                let at = scr[6144 + row as usize * 32 + col as usize];
                let ok_px = if row == 1 && (6..22).contains(&col) {
                    alt.iter().find(|a| a.0 == col).unwrap().1.iter().any(|&c| px == glyph(&g, c))
                } else {
                    px == glyph(&g, code)
                };
                if !ok_px || attr.is_some_and(|x| x != at) {
                    if bad.len() < 3 {
                        let row0: Vec<String> = (0..32).map(|c| format!("{:02X}", scr[6144 + c])).collect();
                        let sh = g.sym("g_shown");
                        let shown: Vec<String> = (0..12).map(|i| format!("{:02X}", g.m.peek(sh + i))).collect();
                        bad.push(format!(
                            "{model:?} seed {seed:04X} garden {} cheat {cheat} frame {f}: cell {col},{row} should be glyph {code} attr {attr:02X?}, shows attr {at:02X} (row 0 attrs {}; g_shown {}; level {} at {})",
                            garden + 1,
                            row0.join(" "),
                            shown.join(" "),
                            g.peek("g_level"),
                            g.where_()
                        ));
                    }
                }
            }
        }
        (checks, bad)
    });
    let checks: u32 = res.iter().map(|r| r.0).sum();
    let bad: Vec<&String> = res.iter().flat_map(|r| r.1.iter()).collect();
    println!("== HUD check: {} runs, {checks} settled HUDs checked, {} runs with a wrong cell", jobs.len(), res.iter().filter(|r| !r.1.is_empty()).count());
    for b in bad.iter().take(20) {
        println!("  {b}");
    }
    assert!(checks > 100, "too few checks");
    assert!(bad.is_empty(), "the HUD shows something else");
}

/// The 48K beam race (as showcase.rs's beam_race_on_the_48k counts it):
/// sprite redraws whose top line the beam reached after the erase began
/// and before the draw began, on every garden (autopilot, endless glow,
/// no dawn; 1500 frames each, 4 seeds).
#[test]
#[ignore]
fn gw_beam_race() {
    let out = build();
    let mut jobs = Vec::new();
    for &seed in &SEEDS[..4] {
        for garden in 0..8u8 {
            jobs.push((seed, garden));
        }
    }
    let res = pool(&jobs, |&(seed, garden)| {
        let mut g = start(&out, Model::Spectrum48k, seed, garden, 8 | 4 | 2);
        for _ in 0..100 {
            g.m.run_frame();
        }
        let (erase, draw) = (g.sym("spr_erase"), g.sym("spr_draw"));
        g.m.set_breakpoints(&[erase, draw]);
        let mut first_t = std::collections::HashMap::new();
        let (mut total, mut torn) = (0u32, 0u32);
        let mut frames = 0;
        while frames < 1500 {
            let st = g.m.run_frame();
            if !st.breakpoint {
                frames += 1;
                continue;
            }
            let ix = g.m.cpu().ix;
            let t = g.m.frame_tstate();
            if g.m.cpu().pc == erase {
                first_t.insert(ix, (t, g.m.peek(ix + 9) as u32));
            } else if let Some((t0, oy)) = first_t.remove(&ix) {
                let y = (g.m.peek(ix + 2) as u32).min(oy);
                let beam = 14336 + y * 224;
                total += 1;
                torn += (t0 < beam && beam < t) as u32;
            }
        }
        (total, torn)
    });
    let total: u32 = res.iter().map(|r| r.0).sum();
    let torn: u32 = res.iter().map(|r| r.1).sum();
    println!("== 48K beam race: {torn} of {total} sprite redraws ({:.3} %), {} runs", 100.0 * torn as f64 / total.max(1) as f64, jobs.len());
}

/// showcase.rs's frame_budget_holds_50fps on GW_SRC's build (to compare a
/// version with today's): every garden, 48K and 128K, autopilot with
/// endless glow, invulnerable, no dawn; the loop's work over 750 frames
/// and the frame usage over 250, as the README's table gives them.
#[test]
#[ignore]
fn gw_frame_budget() {
    let out = build();
    for model in [Model::Spectrum48k, Model::Spectrum128k] {
        let budget = model.frame_tstates();
        let (mut all_max, mut all_sum, mut all_n) = (0u32, 0u64, 0u64);
        let (mut busy_max, mut busy_sum, mut busy_n, mut late) = (0u32, 0u64, 0u64, 0u32);
        for level in 0..8u8 {
            let mut g = Game::boot(model, &out, "glimmerwood.tap");
            g.poke("g_levsel", level);
            g.press(&[Key::Enter], 3);
            for _ in 0..400 {
                g.run(1);
                if g.peek("g_scene") == 1 && g.peek("g_state") == 0 && g.word("g_dbg_loops") > 2 {
                    break;
                }
            }
            g.poke("g_cheat", 8 | 4 | 2 | 1);
            g.run(100);
            let over0 = g.word("g_dbg_over");
            let costs = ferrite_games::harness::loop_costs(&mut g, "game_frame", "game_frame.ontime", 750);
            let level_now = g.peek("g_level");
            g.m.set_frame_usage(true);
            g.m.set_profiling(true);
            let idle = [(g.sym("beeper_idle"), g.sym("ay_out")), (g.sym("pf_idle"), g.sym("pf_end"))];
            for _ in 0..250 {
                g.m.reset_profile();
                g.m.run_frame();
                let u = g.m.frame_usage().unwrap().clone();
                let p = g.m.profile().unwrap();
                let idle_t: u32 = idle.iter().flat_map(|&(a, b)| a..b).map(|a| p[a as usize]).sum();
                if g.peek("g_state") == 0 && g.peek("g_level") == level_now {
                    let busy = u.busy - idle_t.min(u.busy);
                    busy_max = busy_max.max(busy);
                    busy_sum += busy as u64;
                    busy_n += 1;
                }
            }
            g.m.set_profiling(false);
            g.m.set_frame_usage(false);
            let play: Vec<u32> = costs.iter().copied().filter(|&c| c < 1_000_000).collect();
            all_max = all_max.max(*play.iter().max().unwrap());
            all_sum += play.iter().map(|&c| c as u64).sum::<u64>();
            all_n += play.len() as u64;
            late += (g.word("g_dbg_over") - over0) as u32;
        }
        println!(
            "{:<6} loop avg {} T, max {all_max} T ({:.1} % of {budget}); frame busy avg {:.1} %, max {:.1} %; late {late}",
            model.id(),
            all_sum / all_n,
            100.0 * all_max as f64 / budget as f64,
            100.0 * busy_sum as f64 / busy_n as f64 / budget as f64,
            100.0 * busy_max as f64 / budget as f64
        );
    }
}
