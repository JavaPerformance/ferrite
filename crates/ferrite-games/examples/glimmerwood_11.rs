//! Glimmerwood 1.1, the candidate (a development tool; see
//! tmp/glimmerwood-1.1/CHANGES.txt). Builds 1.1 from the sources in
//! tmp/glimmerwood-1.1/src (over games/showcase), measures it against the
//! release (1.0) and writes the candidate tapes, WAVs and reports to
//! tmp/glimmerwood-1.1/. The release files are not touched.
//!
//!   cargo run --release -p ferrite-games --example glimmerwood_11 -- \
//!       [all | tapes | title | budget | compare | attract] [frames]
//!
//! Two candidates from the same sources: `full` (the 48K title's beeps
//! and the HUD fix for the 128K's late frame) and `title-only` (the
//! beeps; the game's code is 1.0's: title_only_sources).
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use ferrite_games::project::Project;
use ferrite_games::{harness::Game, showcase};
use zx::{Key, Machine, Model, Options, StopReason, WatchKind, Watchpoint};
use zx_music::render::wav;

const RATE: u32 = 44_100;

// ------------------------------------------------------------ builds

fn release() -> zx_pack::BuildOutput {
    let p = showcase::project();
    p.build(&p.manifest().unwrap()).unwrap_or_else(|e| panic!("{e}")).output
}

/// tmp/glimmerwood-1.1: the candidate's sources (src/) and outputs.
fn cand_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tmp/glimmerwood-1.1")
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Variant {
    Full,
    TitleOnly,
}

impl Variant {
    fn name(self) -> &'static str {
        match self {
            Variant::Full => "full",
            Variant::TitleOnly => "title-only",
        }
    }
}

/// The files 1.1 changes or adds in games/showcase (the full candidate).
const CHANGED: [&str; 5] = ["title.asm", "hud.asm", "main.asm", "hud128.asm", "beeps.asm"];

fn full_sources() -> Vec<(String, String)> {
    CHANGED.iter().map(|f| (f.to_string(), std::fs::read_to_string(cand_dir().join("src").join(f)).unwrap_or_else(|e| panic!("{f}: {e}")))).collect()
}

/// The title-only candidate: the full one less the HUD fix (no
/// hud128.asm; 1.0's hud.asm; t_ay_check patches nothing).
fn title_only_sources() -> Vec<(String, String)> {
    let mut v = Vec::new();
    for (name, text) in full_sources() {
        let text = match name.as_str() {
            "hud128.asm" | "hud.asm" => continue,
            "title.asm" => {
                let t = cut(&text, "; On the 128K and +3 t_ay_check also points the HUD at hud128.asm.\n", "");
                let t = cut(&t, "        jr nz,.k128\n", "        ret nz                  ; the 128K and +3 (NZ)\n");
                cut(
                    &t,
                    ".k128:  ld a,$C3                ; the lantern icons: only those that\n        ld (hud_parts.lamps),a  ; change (JP hud_lamps128, hud128.asm)\n        ld hl,hud_lamps128\n        ld (hud_parts.lamps+1),hl\n        ld a,1                  ; (NZ from the OR above)\n        ret\n",
                    "",
                )
            }
            "main.asm" => cut(&text, "mod_hud128:\n        include \"hud128.asm\"\n", ""),
            _ => text,
        };
        v.push((name, text));
    }
    v
}

fn cut(text: &str, old: &str, new: &str) -> String {
    assert_eq!(text.matches(old).count(), 1, "{old:?}");
    text.replace(old, new)
}

fn sources(v: Variant) -> Vec<(String, String)> {
    match v {
        Variant::Full => full_sources(),
        Variant::TitleOnly => title_only_sources(),
    }
}

fn project(v: Variant) -> Project {
    let mut p = showcase::project();
    for (f, text) in sources(v) {
        p.generated.insert(f, text.into_bytes());
    }
    p
}

fn candidate(v: Variant) -> zx_pack::BuildOutput {
    let p = project(v);
    p.build(&p.manifest().unwrap()).unwrap_or_else(|e| panic!("{v:?}: {e}")).output
}

fn sym_of(s: &[(String, u16)], n: &str) -> u16 {
    sym_opt(s, n).unwrap_or_else(|| panic!("no symbol {n}"))
}

fn sym_opt(s: &[(String, u16)], n: &str) -> Option<u16> {
    s.iter().find(|(m, _)| m == n).map(|x| x.1)
}

// ------------------------------------------------------------ gameplay

fn fnv(h: &mut u64, bytes: &[u8]) {
    for &b in bytes {
        *h = (*h ^ b as u64).wrapping_mul(0x100_0000_01B3);
    }
}

/// GVARS bytes left out of the comparison: the test counters (g_dbg_*),
/// 1.1's g_lamps, the path-finder's frame numbers (pf_sfr, pf_fr), g_cheat
/// and, in a replay (1.1's autopilot runs but its decisions are replaced),
/// the autopilot's own state: g_auto..g_wdir, pf_*.
fn excluded(auto: bool) -> Vec<usize> {
    let mut v: Vec<usize> = (100..106).chain(116..118).chain(143..145).chain([12]).collect();
    if !auto {
        v.extend((34..48).chain(128..149));
    }
    v
}

/// The game's state at the top of the loop: the sprite slots (entities),
/// the game variables (less `excluded`) and the lanterns.
fn state_bytes(g: &Game, auto: bool) -> Vec<u8> {
    let mut v: Vec<u8> = (0xB100..0xB330u16).map(|a| g.m.peek(a)).collect();
    for i in excluded(auto) {
        v[256 + i] = 0;
    }
    v
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Start {
    /// From the title with ENTER on garden `garden` (seed `seed`), g_cheat
    /// set once play begins (4 autopilot, 1 invulnerable).
    Game { seed: u16, garden: u8, cheat: u8 },
    /// The attract mode from power-on: title pages, demos, title...
    Attract,
}

/// A game being played and watched, a frame at a time.
struct Run {
    g: Game,
    top: u16,
    start: u16,
    after_input: u16,
    db_end: u16,
    sfx_play: u16,
    seed: u16,
    /// forced after game_input in each iteration (a replay): in_now, in_new
    /// and the random seed (the autopilot draws random numbers too)
    replay: Option<(Vec<[u8; 4]>, usize)>,
    set_r: bool,
    auto: bool,
    iters: Vec<Iter>,
    /// late frames counted in finished games; per finished game: score,
    /// gardens, deaths
    late: u32,
    games: Vec<(u32, u8, u8)>,
    /// the first iterations' state bytes (to say what differs)
    dbg: Vec<Vec<u8>>,
}

/// Per iteration: the state at its top, what game_input left (input and
/// seed), the pictures it drew (the drawing screen at db_end) and the
/// effects it started (sfx_play's HL and A).
#[derive(Default, Clone, PartialEq)]
struct Iter {
    state: u64,
    input: [u8; 4],
    draws: Vec<u64>,
    sfx: Vec<(u16, u8)>,
}

/// What a frame showed and played: the displayed screen, the OUTs to $FE
/// (beeper, border: T-state and value), the AY's registers at its end.
struct Frame {
    scr: Vec<u8>,
    outs: u64,
    ay: [u8; 14],
}

fn word_at(m: &Machine, a: u16) -> u16 {
    m.peek(a) as u16 | (m.peek(a + 1) as u16) << 8
}

impl Run {
    fn new(out: &zx_pack::BuildOutput, model: Model, start: Start) -> Run {
        let g = Game::boot(model, out, "glimmerwood.tap");
        let seed = match start {
            Start::Game { seed, .. } => seed,
            Start::Attract => 0x1234,
        };
        let (top, gstart) = (g.sym("game_frame"), g.sym("game_start"));
        let after_input = (top..top + 80).find(|&a| g.m.peek(a) == 0xCD && word_at(&g.m, a + 1) == g.sym("game_input")).unwrap() + 3;
        let (db_end, sfx_play) = (g.sym("db_end"), g.sym("sfx_play"));
        let mut r = Run { g, top, start: gstart, after_input, db_end, sfx_play, seed, replay: None, set_r: false, auto: true, iters: vec![], late: 0, games: vec![], dbg: vec![] };
        if let Start::Game { garden, cheat, .. } = start {
            r.g.poke("g_levsel", garden);
            r.g.m.key(Key::Enter, true);
            r.g.m.set_breakpoints(&[gstart]);
            let mut n = 0;
            loop {
                let st = r.g.m.run_frame();
                if st.breakpoint && r.g.m.cpu().pc == gstart {
                    break;
                }
                n += 1;
                if n == 3 {
                    r.g.m.key(Key::Enter, false);
                }
                assert!(n < 2000, "no game");
            }
            r.reseed();
            r.g.m.set_breakpoints(&[]);
            for _ in 0..400 {
                r.g.m.run_frame();
                if r.g.peek("g_scene") != 0 && r.g.peek("g_state") == 0 && r.g.word("g_dbg_loops") > 2 {
                    break;
                }
            }
            r.g.poke("g_cheat", cheat);
        }
        r.g.m.cpu_mut().r = 0;
        r.set_r = false;
        r
    }

    /// As a game starts: the same seed and frame counter (the path-finder
    /// compares it with frames it saw) in both builds, whose titles take
    /// different times; R (the beeper's noise) at the loop's first
    /// iteration, the same point of a frame in both.
    fn reseed(&mut self) {
        let a = self.g.sym("rnd_seed");
        self.g.m.poke(a, self.seed as u8);
        self.g.m.poke(a + 1, (self.seed >> 8) as u8);
        self.set_r = true;
        let (fr, last) = (self.g.sym("frames"), self.g.sym("last_frame"));
        let lag = self.g.m.peek(fr).wrapping_sub(self.g.m.peek(last));
        self.g.m.poke(fr, 0x00);
        self.g.m.poke(fr + 1, 0x10);
        self.g.m.poke(last, 0u8.wrapping_sub(lag));
    }

    fn frame(&mut self) -> Frame {
        self.g.m.set_breakpoints(&[self.top, self.start, self.after_input, self.db_end, self.sfx_play]);
        self.g.m.set_watchpoints(&[Watchpoint::port(WatchKind::Out, 0x00FE, 0x0001)]);
        let f = self.g.m.frame_count();
        let mut outs = 0xCBF2_9CE4_8422_2325u64;
        let rnd = self.g.sym("rnd_seed");
        while self.g.m.frame_count() == f {
            let st = self.g.m.run_frame();
            if !st.breakpoint {
                continue;
            }
            if let Some(StopReason::Watch { value, .. }) = self.g.m.stop_reason() {
                if self.g.m.frame_count() == f {
                    fnv(&mut outs, &self.g.m.frame_tstate().to_le_bytes());
                    fnv(&mut outs, &[value]);
                }
                continue;
            }
            let pc = self.g.m.cpu().pc;
            if pc == self.top && self.set_r {
                self.g.m.cpu_mut().r = 0;
                self.set_r = false;
            }
            let playing = self.g.peek("g_scene") != 0;
            if pc == self.top && playing {
                let v = state_bytes(&self.g, self.auto);
                let mut state = 0xCBF2_9CE4_8422_2325u64;
                fnv(&mut state, &v);
                if self.dbg.len() < 2000 {
                    self.dbg.push(v);
                }
                self.iters.push(Iter { state, ..Default::default() });
            } else if pc == self.after_input && !self.iters.is_empty() {
                if let Some((v, k)) = &mut self.replay
                    && let Some(&x) = v.get(*k)
                {
                    self.g.poke("in_now", x[0]);
                    self.g.poke("in_new", x[1]);
                    self.g.m.poke(rnd, x[2]);
                    self.g.m.poke(rnd + 1, x[3]);
                    *k += 1;
                }
                let x = [self.g.peek("in_now"), self.g.peek("in_new"), self.g.m.peek(rnd), self.g.m.peek(rnd + 1)];
                self.iters.last_mut().unwrap().input = x;
            } else if pc == self.db_end && playing && !self.iters.is_empty() {
                let base = if self.g.peek("scr_hi") == 0xC0 { 0xC000u16 } else { 0x4000 };
                let scr: Vec<u8> = (0..6912u16).map(|i| self.g.m.peek(base + i)).collect();
                let mut h = 0xCBF2_9CE4_8422_2325u64;
                fnv(&mut h, &scr);
                self.iters.last_mut().unwrap().draws.push(h);
            } else if pc == self.sfx_play && playing && !self.iters.is_empty() {
                let c = self.g.m.cpu();
                let x = (c.hl, c.a());
                self.iters.last_mut().unwrap().sfx.push(x);
            } else if pc == self.start {
                self.games.push((self.g.score(), self.g.peek("g_dbg_level"), self.g.peek("g_dbg_deaths")));
                self.late += self.g.word("g_dbg_over") as u32;
                self.reseed();
            }
        }
        self.g.m.set_watchpoints(&[]);
        let r = self.g.m.ay_registers().unwrap_or([0; 16]);
        Frame { scr: self.g.m.save_screen(), outs, ay: r[..14].try_into().unwrap() }
    }

    /// late frames, score, gardens, deaths (all games so far)
    fn summary(&self) -> [u32; 4] {
        let late = self.late + self.g.word("g_dbg_over") as u32;
        let gardens = self.games.iter().map(|x| x.1 as u32).sum::<u32>() + self.g.peek("g_dbg_level") as u32;
        let deaths = self.games.iter().map(|x| x.2 as u32).sum::<u32>() + self.g.peek("g_dbg_deaths") as u32;
        [late, self.g.score(), gardens, deaths]
    }
}

/// One comparison of 1.0 and 1.1 from the same start.
#[derive(Debug, Default, Clone)]
struct Cmp {
    what: String,
    model: String,
    replay: bool,
    rel: [u32; 4],
    cand: [u32; 4],
    iters: (usize, usize),
    /// per iteration: the first that differs in state, input (and seed),
    /// pictures drawn, effects started
    state: Option<usize>,
    input: Option<usize>,
    draws: Option<usize>,
    sfx: Option<usize>,
    /// per frame: the first that differs and how many: the screen, the
    /// OUTs to $FE, the AY's registers
    scr: (Option<usize>, usize),
    outs: (Option<usize>, usize),
    ay: (Option<usize>, usize),
    /// frames whose count of iterations so far differs between the builds
    /// (the same game a frame earlier or later), and the most iterations
    /// apart
    shifted: usize,
    apart: i64,
    dbg: String,
}

fn first_diff<T: PartialEq>(a: &[T], b: &[T]) -> Option<usize> {
    let n = a.len().min(b.len());
    (0..n).find(|&i| a[i] != b[i])
}

/// The per-iteration comparisons of two runs: state, input, pictures,
/// effects.
fn iter_diffs(a: &[Iter], b: &[Iter]) -> [Option<usize>; 4] {
    // the last iteration may be unfinished in one of them
    let n = a.len().min(b.len()).saturating_sub(1);
    let (a, b) = (&a[..n], &b[..n]);
    [
        first_diff(&a.iter().map(|x| x.state).collect::<Vec<_>>(), &b.iter().map(|x| x.state).collect::<Vec<_>>()),
        first_diff(&a.iter().map(|x| x.input).collect::<Vec<_>>(), &b.iter().map(|x| x.input).collect::<Vec<_>>()),
        first_diff(&a.iter().map(|x| &x.draws).collect::<Vec<_>>(), &b.iter().map(|x| &x.draws).collect::<Vec<_>>()),
        first_diff(&a.iter().map(|x| &x.sfx).collect::<Vec<_>>(), &b.iter().map(|x| &x.sfx).collect::<Vec<_>>()),
    ]
}

/// `replay`: 1.1 gets 1.0's input and random seed after game_input in
/// each iteration (from a first run of 1.0) instead of its own
/// autopilot's (which still runs, as in 1.0): the game itself compared,
/// whatever the autopilot does with the idle time.
fn compare(rel: &zx_pack::BuildOutput, cand: &zx_pack::BuildOutput, model: Model, start: Start, frames: usize, replay: bool) -> Cmp {
    let mut a = Run::new(rel, model, start);
    let mut b = Run::new(cand, model, start);
    if replay {
        let mut rec = Run::new(rel, model, start);
        for _ in 0..frames + 100 {
            rec.frame();
        }
        b.replay = Some((rec.iters.iter().map(|x| x.input).collect(), 0));
        a.auto = false;
        b.auto = false;
    }
    let mut c = Cmp { what: format!("{model:?} {start:?}{}", if replay { " replay" } else { "" }), model: format!("{model:?}"), replay, ..Default::default() };
    for f in 0..frames {
        let x = a.frame();
        let y = b.frame();
        for (same, slot) in [(x.scr == y.scr, &mut c.scr), (x.outs == y.outs, &mut c.outs), (x.ay == y.ay, &mut c.ay)] {
            if !same {
                slot.0.get_or_insert(f);
                slot.1 += 1;
            }
        }
        let d = b.iters.len() as i64 - a.iters.len() as i64;
        if d != 0 {
            c.shifted += 1;
            if d.abs() > c.apart.abs() {
                c.apart = d;
            }
        }
    }
    [c.state, c.input, c.draws, c.sfx] = iter_diffs(&a.iters, &b.iters);
    c.iters = (a.iters.len(), b.iters.len());
    if let Some(i) = c.state.filter(|&i| i < a.dbg.len().min(b.dbg.len())) {
        let (p, q) = (&a.dbg[i], &b.dbg[i]);
        let d: Vec<String> = (0..p.len()).filter(|&k| p[k] != q[k]).take(8).map(|k| format!("{:04X}:{:02X}/{:02X}", 0xB100 + k, p[k], q[k])).collect();
        c.dbg = format!("state bytes at iteration {i}, 1.0/1.1: {}", d.join(" "));
    }
    c.rel = a.summary();
    c.cand = b.summary();
    c
}

fn show(c: &Cmp) -> String {
    let o = |x: Option<usize>| x.map_or("same".to_string(), |i| format!("from {i}"));
    let of = |x: (Option<usize>, usize)| x.0.map_or("same".to_string(), |i| format!("{} differ, from {i}", x.1));
    format!(
        "{}: late/score/gardens/deaths 1.0 {:?} 1.1 {:?}; iterations {} / {}; per iteration: state {}, input {}, pictures {}, effects {}; per frame: screen {}, OUTs {}, AY {}; frames out of step {} (at most {:+} iterations){}",
        c.what,
        c.rel,
        c.cand,
        c.iters.0,
        c.iters.1,
        o(c.state),
        o(c.input),
        o(c.draws),
        o(c.sfx),
        of(c.scr),
        of(c.outs),
        of(c.ay),
        c.shifted,
        c.apart,
        if c.dbg.is_empty() { String::new() } else { format!(" ({})", c.dbg) }
    )
}

/// Run `jobs` on 4 threads.
fn pool<J: Sync, R: Send>(jobs: &[J], f: impl Fn(&J) -> R + Sync) -> Vec<R> {
    let next = std::sync::atomic::AtomicUsize::new(0);
    let out = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| {
                loop {
                    let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    if i >= jobs.len() {
                        break;
                    }
                    let r = f(&jobs[i]);
                    out.lock().unwrap().push((i, r));
                }
            });
        }
    });
    let mut v = out.into_inner().unwrap();
    v.sort_by_key(|x| x.0);
    v.into_iter().map(|x| x.1).collect()
}

const MODELS: [Model; 3] = [Model::Spectrum48k, Model::Spectrum128k, Model::SpectrumPlus3];
const SEEDS: [u16; 8] = [0x003E, 0x0005, 0x4539, 0x78DD, 0xCC5D, 0xDAA5, 0x1196, 0x5381];

fn compare_all(rel: &zx_pack::BuildOutput, cand: &zx_pack::BuildOutput, frames: usize, report: &mut String, title: &str) {
    let mut jobs = Vec::new();
    for model in MODELS {
        for seed in &SEEDS[..4] {
            for garden in 0..8u8 {
                let start = Start::Game { seed: *seed, garden, cheat: 4 | 1 };
                jobs.push((model, start, false));
                if model != Model::Spectrum48k {
                    jobs.push((model, start, true));
                }
            }
        }
    }
    let t0 = std::time::Instant::now();
    let res = pool(&jobs, |&(model, start, replay)| compare(rel, cand, model, start, frames, replay));
    let _ = writeln!(
        report,
        "\n== {title}: 1.0 and 1.1 from the same games ({} runs of {frames} frames: 4 seeds x 8 starting gardens per model, the autopilot from the title, invulnerable; {:.0} s)",
        res.len(),
        t0.elapsed().as_secs_f64()
    );
    for model in MODELS {
        for replay in [false, true] {
            let v: Vec<&Cmp> = res.iter().filter(|c| c.model == format!("{model:?}") && c.replay == replay).collect();
            if v.is_empty() {
                continue;
            }
            let count = |f: &dyn Fn(&Cmp) -> bool| v.iter().filter(|c| f(c)).count();
            let _ = writeln!(
                report,
                "{model:?}{}: {} runs, {} frames, {} iterations. Runs the same per iteration: state {}, input {}, pictures drawn {}, effects started {}; per frame: screen {}, OUTs to $FE {}, AY registers {}; outcome (score, gardens, deaths) {}; with frames out of step {} (most {}). Late frames 1.0 {}, 1.1 {}",
                if replay { " replay (1.1 given 1.0's input and seed)" } else { " autopilot" },
                v.len(),
                v.len() * frames,
                v.iter().map(|c| c.iters.0).sum::<usize>(),
                count(&|c| c.state.is_none()),
                count(&|c| c.input.is_none()),
                count(&|c| c.draws.is_none()),
                count(&|c| c.sfx.is_none()),
                count(&|c| c.scr.0.is_none()),
                count(&|c| c.outs.0.is_none()),
                count(&|c| c.ay.0.is_none()),
                count(&|c| c.rel[1..] == c.cand[1..]),
                count(&|c| c.shifted > 0),
                v.iter().map(|c| c.apart.abs()).max().unwrap_or(0),
                v.iter().map(|c| c.rel[0]).sum::<u32>(),
                v.iter().map(|c| c.cand[0]).sum::<u32>(),
            );
        }
    }
    let _ = writeln!(report, "-- each run:");
    for c in &res {
        let _ = writeln!(report, "{}", show(c));
    }
}

// ------------------------------------------------------------ frame budget

/// A long autopilot run: per iteration the work from frame_sync's return
/// (game_frame.ontime) to the next loop (an interrupt in between counts:
/// it takes the frame's time), in parts; late frames as the game counts
/// them, with the parts of the iteration before each.
#[derive(Default, Clone)]
struct Budget {
    frames: u64,
    iters: u64,
    late: u32,
    max: u32,
    over66: u32,
    over68: u32,
    /// (work, parts, where) of the iterations before late frames
    lates: Vec<(u32, [u32; 11], String)>,
    worst: Vec<(u32, String)>,
}

/// The parts of an iteration: db_flip, db_begin, bg_apply, spr_render,
/// flare_draw, hud_draw, dawn_draw, db_end, the game's logic, light_update,
/// sync_sprites.
const PARTS: [&str; 11] = ["flip", "begin", "bg", "sprites", "flare", "hud", "dawn", "db_end", "logic", "light", "sync"];

fn budget_run(out: &zx_pack::BuildOutput, model: Model, seed: u16, garden: u8, cheat: u8, frames: usize) -> Budget {
    let mut r = Run::new(out, model, Start::Game { seed, garden, cheat });
    let g = &mut r.g;
    let (ontime, top, gstart, common) = (g.sym("game_frame.ontime"), g.sym("game_frame"), g.sym("game_start"), g.sym("game_frame.common"));
    let flen = model.frame_tstates() as u64;
    // ontime + 3k: the calls db_flip ... db_end, then the logic to .common
    let mut marks_at: Vec<u16> = (0..9).map(|k| ontime + 3 * k).collect();
    marks_at.push(common);
    marks_at.push(common + 3);
    let mut bps = marks_at.clone();
    bps.extend([top, gstart]);
    g.m.set_breakpoints(&bps);
    let mut b = Budget::default();
    let mut marks: [Option<u64>; 11] = [None; 11];
    let mut last: Option<(u32, [u32; 11])> = None;
    let mut games_late = 0u32;
    let mut over = g.word("g_dbg_over");
    let f0 = g.m.frame_count();
    while g.m.frame_count() < f0 + frames as u64 {
        let st = g.m.run_frame();
        if !st.breakpoint {
            continue;
        }
        let now = g.m.frame_count() * flen + g.m.frame_tstate() as u64;
        let pc = g.m.cpu().pc;
        if pc == ontime {
            let o = g.word("g_dbg_over");
            if o != over {
                if let Some((w, p)) = last {
                    // the flip (db_flip, next) this far into the frame
                    let t = g.m.frame_tstate();
                    b.lates.push((w, p, format!("{model:?} seed {seed:04X}, from garden {}, cheat {cheat}, iteration {}, garden {}; the flip after T {t} of the next frame", garden + 1, b.iters, g.peek("g_level") as u32 + 1)));
                }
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
                    // a garden's end: level_start and its banner came in
                    // between (not a loop's work)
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
                b.over66 += (w > 66_000) as u32;
                b.over68 += (w > 68_000) as u32;
                if w > 66_000 {
                    b.worst.push((w, format!("seed {seed:04X}, from garden {}, cheat {cheat}, iteration {}", garden + 1, b.iters)));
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

fn budget_all(rel: &zx_pack::BuildOutput, builds: &[(Variant, &zx_pack::BuildOutput)], frames: usize, report: &mut String) {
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
    let mut all: Vec<(&str, Vec<Budget>)> = vec![("1.0", pool(&jobs, |&(model, seed, garden, cheat)| budget_run(rel, model, seed, garden, cheat, frames)))];
    for (v, out) in builds {
        all.push((v.name(), pool(&jobs, |&(model, seed, garden, cheat)| budget_run(out, model, seed, garden, cheat, frames))));
    }
    let _ = writeln!(
        report,
        "\n== The frame budget: {} autopilot runs of {frames} frames per build ({} per model: 8 seeds x 8 starting gardens invulnerable, and every other garden mortal, which goes on into the attract mode; {:.0} s)",
        jobs.len(),
        jobs.len() / 3,
        t0.elapsed().as_secs_f64()
    );
    let _ = writeln!(report, "model  build        frames      iterations  late  most work (T)  > 66,000 T  > 68,000 T");
    for model in MODELS {
        for (name, res) in &all {
            let mut s = Budget::default();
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
                s.worst.extend(x.worst.iter().cloned());
            }
            s.lates.clear();
            let _ = writeln!(report, "{:6} {name:11} {:10} {:11} {:5} {:14} {:11} {:11}", format!("{model:?}").replace("Spectrum", ""), s.frames, s.iters, s.late, s.max, s.over66, s.over68);
            s.worst.sort_by_key(|x| std::cmp::Reverse(x.0));
            for (w, what) in s.worst.iter().take(2) {
                let _ = writeln!(report, "         most: {w} T: {what}");
            }
            for (j, x) in res.iter().enumerate() {
                if jobs[j].0 == model {
                    s.lates.extend(x.lates.iter().cloned());
                }
            }
            for (w, p, what) in &s.lates {
                let parts: Vec<String> = PARTS.iter().zip(p).map(|(n, t)| format!("{n} {t}")).collect();
                let _ = writeln!(report, "         late after {w} T ({}): {what}", parts.join(", "));
            }
        }
    }
    let _ = writeln!(report, "(a frame: 69,888 T on the 48K, 70,908 T on the 128K and +3; work: from frame_sync's return to the next loop, the interrupt included when it comes in between; the parts: {})", PARTS.join(", "));
}

// ------------------------------------------------------------ attract mode

fn attract(rel: &zx_pack::BuildOutput, cand: &zx_pack::BuildOutput, name: &str, frames: usize, report: &mut String) {
    let res = pool(&MODELS, |&model| {
        let mut a = Run::new(rel, model, Start::Attract);
        let mut b = Run::new(cand, model, Start::Attract);
        for _ in 0..frames {
            a.frame();
            b.frame();
        }
        let d = iter_diffs(&a.iters, &b.iters);
        (model, a.games.len(), b.games.len(), a.iters.len().min(b.iters.len()), d, a.summary(), b.summary())
    });
    let _ = writeln!(report, "\n== {name}: the attract mode from power-on, {frames} frames (title pages, demo, title...; each demo's seed set the same in both)");
    for (model, ga, gb, n, d, sa, sb) in res {
        let o = |x: Option<usize>| x.map_or("the same".to_string(), |i| format!("differs from demo iteration {i}"));
        let _ = writeln!(
            report,
            "{model:?}: demos started 1.0 {ga}, 1.1 {gb}; over the first {n} demo iterations: state {}, input {}, pictures {}, effects {}; late frames 1.0 {}, 1.1 {}",
            o(d[0]),
            o(d[1]),
            o(d[2]),
            o(d[3]),
            sa[0],
            sb[0]
        );
    }
}

// ------------------------------------------------------------ the title

fn boot(model: Model, ay_on_48k: bool, out: &zx_pack::BuildOutput) -> Machine {
    let mut m = Machine::new(model);
    m.set_options(Options { tape_sound: false, ay_on_48k, ..Default::default() });
    m.set_sample_rate(RATE as f64);
    m.load_file("glimmerwood.tap", out.file("glimmerwood.tap").unwrap()).unwrap();
    m
}

/// Run to `pc` (a breakpoint), dropping the sound.
fn run_to(m: &mut Machine, pc: u16) {
    let mut junk = Vec::new();
    m.set_breakpoints(&[pc]);
    let mut n = 0;
    loop {
        let st = m.run_frame();
        m.take_audio(&mut junk);
        junk.clear();
        if st.breakpoint && m.cpu().pc == pc {
            break;
        }
        n += 1;
        assert!(n < 9000, "{pc:04X} not reached");
    }
    m.set_breakpoints(&[]);
}

struct AnimRun {
    /// per frame: the fireflies' updates so far, the title page, the AY's
    /// registers; the sound
    updates: Vec<u32>,
    page: Vec<u8>,
    ay: Vec<[u8; 14]>,
    audio: Vec<f32>,
    /// the positions after each update (at flies_update's RET)
    pos: Vec<[u8; 6]>,
}

/// The title from title_scene's start, `frames` frames; `keys`: (frame,
/// key, down).
fn anim_run(m: &mut Machine, s: &[(String, u16)], frames: usize, keys: &[(usize, Key, bool)]) -> AnimRun {
    let sym = |n: &str| sym_of(s, n);
    run_to(m, sym("title_scene"));
    let done = sym("fly_buf") - 1; // flies_update's RET
    assert_eq!(m.peek(done), 0xC9);
    m.set_breakpoints(&[done]);
    let (tab, tpage, gtick) = (0xB100u16, sym("g_tpage"), sym("g_tick"));
    let mut run = AnimRun { updates: vec![], page: vec![], ay: vec![], audio: vec![], pos: vec![] };
    let mut frame = m.frame_count();
    let (mut last_tick, mut count, mut last_done) = (m.peek(gtick), 0u32, None);
    let skip = (m.frame_tstate() as f64 / (m.model().frame_tstates() as f64) * RATE as f64 / 50.0).round() as usize * 2;
    let mut first = true;
    while run.updates.len() < frames {
        for &(f, k, down) in keys {
            if f == run.updates.len() {
                m.key(k, down);
            }
        }
        let st = m.run_frame();
        if st.breakpoint && m.cpu().pc == done && Some(m.peek(gtick)) != last_done {
            last_done = Some(m.peek(gtick));
            let mut v = [0u8; 6];
            for k in 0..3 {
                v[2 * k] = m.peek(tab + 32 * k as u16 + 1);
                v[2 * k + 1] = m.peek(tab + 32 * k as u16 + 2);
            }
            run.pos.push(v);
        }
        if m.frame_count() != frame {
            frame = m.frame_count();
            let t = m.peek(gtick);
            count += t.wrapping_sub(last_tick) as u32;
            last_tick = t;
            run.updates.push(count);
            run.page.push(m.peek(tpage));
            let r = m.ay_registers().unwrap_or([0; 16]);
            run.ay.push(r[..14].try_into().unwrap());
            let mut a = Vec::new();
            m.take_audio(&mut a);
            if first {
                a.drain(..skip.min(a.len()));
                first = false;
            }
            run.audio.extend(a);
        }
    }
    m.set_breakpoints(&[]);
    run
}

/// The title from title_scene with keys (frame, key, down): the sound and
/// the control mode after each key.
fn keys_run(model: Model, out: &zx_pack::BuildOutput, frames: usize, keys: &[(usize, Key, bool)]) -> (Vec<f32>, Vec<u8>) {
    let mut m = boot(model, false, out);
    run_to(&mut m, sym_of(&out.symbols, "title_scene"));
    let mode = sym_of(&out.symbols, "in_mode");
    let (mut audio, mut modes) = (Vec::new(), Vec::new());
    for f in 0..frames {
        for &(k, key, down) in keys {
            if k == f {
                if !down {
                    modes.push(m.peek(mode));
                }
                m.key(key, down);
            }
        }
        m.run_frame();
        m.take_audio(&mut audio);
    }
    (audio, modes)
}

/// Fireflies: per frame, updates in `b` less those in `a`; the positions
/// after the same number of updates; frames without an update; page turns.
fn compare_anim(a: &AnimRun, b: &AnimRun, names: (&str, &str)) -> String {
    let n = a.updates.len().min(b.updates.len());
    let mut hist = std::collections::BTreeMap::new();
    for f in 0..n {
        *hist.entry(b.updates[f] as i64 - a.updates[f] as i64).or_insert(0usize) += 1;
    }
    let mut top: Vec<(i64, usize)> = hist.into_iter().collect();
    top.sort_by_key(|x| std::cmp::Reverse(x.1));
    let top: Vec<String> = top.iter().take(3).map(|(o, k)| format!("{o:+} in {k} frames")).collect();
    let k = a.pos.len().min(b.pos.len());
    let same = (0..k).filter(|&i| a.pos[i] == b.pos[i]).count();
    let still = |r: &AnimRun| (1..n).filter(|&f| r.updates[f] == r.updates[f - 1]).count();
    let turns = |r: &AnimRun| -> Vec<usize> { (1..n).filter(|&f| r.page[f] != r.page[f - 1]).collect() };
    format!(
        "over {n} frames from title_scene, updates {} less {}: {}; positions after the same update the same in {same} of {k}; frames without an update {} {}, {} {}; page turns at frames {} {:?}, {} {:?}",
        names.1,
        names.0,
        top.join(", "),
        names.0,
        still(a),
        names.1,
        still(b),
        names.0,
        turns(a),
        names.1,
        turns(b)
    )
}

/// The frame from which the fireflies fly (their second update).
fn flying(r: &AnimRun) -> usize {
    r.updates.iter().position(|&u| u >= 2).unwrap_or(0)
}

fn mono(st: &[f32]) -> Vec<f32> {
    st.chunks(2).map(|c| (c[0] + c.get(1).copied().unwrap_or(c[0])) * 0.5).collect()
}

/// Sound level per 20 ms (RMS about the window's mean).
fn levels(x: &[f32]) -> Vec<f32> {
    x.chunks(RATE as usize / 50)
        .map(|w| {
            let mean = w.iter().sum::<f32>() / w.len() as f32;
            (w.iter().map(|v| (v - mean) * (v - mean)).sum::<f32>() / w.len() as f32).sqrt()
        })
        .collect()
}

/// The frequency of a square wave: upward crossings of its mean, first
/// to last.
fn pitch(x: &[f32]) -> f64 {
    let mean = x.iter().sum::<f32>() / x.len().max(1) as f32;
    let ups: Vec<usize> = (1..x.len()).filter(|&i| x[i - 1] < mean && x[i] >= mean).collect();
    if ups.len() < 2 {
        return 0.0;
    }
    (ups.len() - 1) as f64 * RATE as f64 / (ups[ups.len() - 1] - ups[0]) as f64
}

fn write_wav(dir: &Path, name: &str, stereo: &[f32]) {
    std::fs::write(dir.join(format!("{name}.wav")), wav(stereo, 2, RATE)).unwrap();
}

fn fft(re: &mut [f64], im: &mut [f64]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let ang = -2.0 * std::f64::consts::PI / len as f64;
        for s in (0..n).step_by(len) {
            for k in 0..len / 2 {
                let (wr, wi) = ((ang * k as f64).cos(), (ang * k as f64).sin());
                let (a, b) = (s + k, s + k + len / 2);
                let (xr, xi) = (re[b] * wr - im[b] * wi, re[b] * wi + im[b] * wr);
                re[b] = re[a] - xr;
                im[b] = im[a] - xi;
                re[a] += xr;
                im[a] += xi;
            }
        }
        len <<= 1;
    }
}

/// Log-frequency spectrogram, 10 ms a column, 30 Hz - 5 kHz over 480 rows.
fn spectrogram(dir: &Path, name: &str, x: &[f32]) {
    const N: usize = 4096;
    const H: usize = 480;
    let hop = RATE as usize / 100;
    let cols = x.len().saturating_sub(N) / hop;
    let (flo, fhi) = (30.0f64, 5000.0f64);
    let row_hz = |r: usize| flo * (fhi / flo).powf(1.0 - r as f64 / (H - 1) as f64);
    let mut db = vec![0.0f64; cols * H];
    let mut peak = f64::MIN;
    for c in 0..cols {
        let (mut re, mut im) = (vec![0.0; N], vec![0.0; N]);
        for i in 0..N {
            let hann = 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / N as f64).cos();
            re[i] = x[c * hop + i] as f64 * hann;
        }
        fft(&mut re, &mut im);
        for r in 0..H {
            let bin = (row_hz(r) * N as f64 / RATE as f64).round() as usize;
            let v = 10.0 * (re[bin] * re[bin] + im[bin] * im[bin] + 1e-12).log10();
            db[r * cols + c] = v;
            peak = peak.max(v);
        }
    }
    let mut img = zx_gfx::Image::new(cols.max(1), H);
    for r in 0..H {
        for c in 0..cols {
            let v = ((db[r * cols + c] - (peak - 80.0)) / 80.0).clamp(0.0, 1.0);
            img.set(c, r, heat(v));
        }
    }
    std::fs::write(dir.join(format!("{name}-spectrogram.png")), img.encode_png()).unwrap();
}

fn heat(v: f64) -> [u8; 4] {
    let stops = [(0.0, [0.0, 0.0, 0.0]), (0.3, [20.0, 20.0, 120.0]), (0.55, [170.0, 30.0, 140.0]), (0.8, [250.0, 140.0, 30.0]), (1.0, [255.0, 255.0, 200.0])];
    for w in stops.windows(2) {
        let ((a, ca), (b, cb)) = (w[0], w[1]);
        if v <= b {
            let f = (v - a) / (b - a);
            let c = |i: usize| (ca[i] + (cb[i] - ca[i]) * f) as u8;
            return [c(0), c(1), c(2), 255];
        }
    }
    [255, 255, 200, 255]
}

/// Stretches of sound (level above `floor`) as (start s, length s).
fn sounding(lv: &[f32], floor: f32) -> Vec<(f64, f64)> {
    let mut v = Vec::new();
    let mut start = None;
    for (i, &l) in lv.iter().chain([0.0].iter()).enumerate() {
        match (start, l > floor) {
            (None, true) => start = Some(i),
            (Some(s), false) => {
                v.push((s as f64 * 0.02, (i - s) as f64 * 0.02));
                start = None;
            }
            _ => {}
        }
    }
    v
}

fn spans(v: &[(f64, f64)]) -> String {
    let s: Vec<String> = v.iter().map(|(s, l)| format!("{s:.2}+{l:.2}")).collect();
    if s.is_empty() { "none".into() } else { s.join(", ") }
}

const FLOOR: f32 = 0.005;

fn title(rel: &zx_pack::BuildOutput, cand: &zx_pack::BuildOutput, name: &str, dir: &Path, report: &mut String) {
    let (rs, cs) = (&rel.symbols, &cand.symbols);
    let _ = writeln!(report, "\n== The title ({name}); sound stretches as start+length in seconds from title_scene");
    // two pages and two page turns, short of the demo (after 3 pages)
    const N: usize = 1150;
    // 128K: 1.0 and 1.1, the AY's registers and the fireflies, frame for frame
    let mut a = boot(Model::Spectrum128k, false, rel);
    let mut b = boot(Model::Spectrum128k, false, cand);
    let ra = anim_run(&mut a, rs, N, &[]);
    let rb = anim_run(&mut b, cs, N, &[]);
    let ay_same = (0..N).filter(|&f| ra.ay[f] == rb.ay[f]).count();
    let _ = writeln!(report, "128K, 1.0 against 1.1: the AY's registers the same at the end of {ay_same} of {N} frames; fireflies {}", compare_anim(&ra, &rb, ("1.0", "1.1")));
    let mut a3 = boot(Model::SpectrumPlus3, false, rel);
    let mut b3 = boot(Model::SpectrumPlus3, false, cand);
    let ra3 = anim_run(&mut a3, rs, N, &[]);
    let rb3 = anim_run(&mut b3, cs, N, &[]);
    let ay3 = (0..N).filter(|&f| ra3.ay[f] == rb3.ay[f]).count();
    let pos3 = ra3.pos.len().min(rb3.pos.len());
    let _ = writeln!(
        report,
        "+3, 1.0 against 1.1: AY registers the same in {ay3} of {N} frames; updates the same in {} of {N} frames; positions the same after {} of {pos3} updates",
        (0..N).filter(|&f| ra3.updates[f] == rb3.updates[f]).count(),
        (0..pos3).filter(|&i| ra3.pos[i] == rb3.pos[i]).count()
    );
    // 48K without an AY: the animation against the 128K's; the sound
    let mut c = boot(Model::Spectrum48k, false, cand);
    let rc = anim_run(&mut c, cs, N + 80, &[]);
    let t_ay = c.peek(sym_of(cs, "t_ay"));
    let _ = writeln!(report, "48K without an AY: snd_ay48 found {t_ay} (t_ay). Fireflies against the 128K 1.1's: {}", compare_anim(&rb, &rc, ("128K", "48K")));
    let mono_c = mono(&rc.audio);
    let lv = levels(&mono_c);
    let parts = sounding(&lv, FLOOR);
    let _ = writeln!(report, "48K sound over {:.1} s: {}", mono_c.len() as f64 / RATE as f64, spans(&parts));
    if let Some(&(s0, l0)) = parts.first() {
        let notes = [(0.0, 0.39), (0.40, 0.19), (0.60, 0.19), (0.80, 0.60)];
        let hz: Vec<String> = notes
            .iter()
            .map(|&(at, len)| {
                let i = (((s0 + at + 0.04) * RATE as f64) as usize).min(mono_c.len());
                let j = (((s0 + at + len - 0.04) * RATE as f64) as usize).min(mono_c.len());
                format!("{:.1}", pitch(&mono_c[i..j.max(i)]))
            })
            .collect();
        let _ = writeln!(report, "the jingle: {l0:.2} s from {s0:.2} s; its notes measure {} Hz (A4 440.0, C5 523.3, E5 659.3, A5 880.0)", hz.join(", "));
        let first_move = flying(&rc);
        let _ = writeln!(report, "the fireflies fly from frame {first_move} ({:.2} s; the 128K's from frame {})", first_move as f64 / 50.0, flying(&rb));
        let after: Vec<f32> = lv.iter().skip(((s0 + l0) / 0.02) as usize + 2).copied().collect();
        let _ = writeln!(
            report,
            "after the jingle: {} of {} 20 ms windows above {FLOOR} (the page-turn beeps: {}); outside them the loudest window {:.5}",
            after.iter().filter(|&&l| l > FLOOR).count(),
            after.len(),
            spans(&parts[1..]),
            {
                let mut quiet = lv.clone();
                for &(s, l) in &parts {
                    for w in quiet.iter_mut().skip((s / 0.02) as usize).take((l / 0.02) as usize + 1) {
                        *w = 0.0;
                    }
                }
                quiet.iter().skip(((s0 + l0) / 0.02) as usize + 2).cloned().fold(0.0f32, f32::max)
            }
        );
    }
    write_wav(dir, &format!("{name}-48k-title"), &rc.audio);
    spectrogram(dir, &format!("{name}-48k-title"), &mono_c);
    // 1.0's 48K title, for comparison
    let mut d = boot(Model::Spectrum48k, false, rel);
    let rd = anim_run(&mut d, rs, N, &[]);
    let lvd = levels(&mono(&rd.audio));
    let _ = writeln!(
        report,
        "1.0's 48K title for comparison: {} of {} windows sounding (its beeper tune); fireflies against the 128K's: {}",
        lvd.iter().filter(|&&l| l > FLOOR).count(),
        lvd.len(),
        compare_anim(&rb, &rd, ("128K", "1.0 48K"))
    );
    // a key in the jingle ends it
    let mut e = boot(Model::Spectrum48k, false, cand);
    let re = anim_run(&mut e, cs, 150, &[(25, Key::N, true), (30, Key::N, false)]);
    let first_move = flying(&re);
    let _ = writeln!(report, "a key (N) pressed 0.5 s into the jingle: sound {}; the fireflies fly from frame {first_move}", spans(&sounding(&levels(&mono(&re.audio)), FLOOR)));
    // event beeps: choices in the menu (C at 4.0 s, K at 6.0 s)
    let keys = [(200, Key::C, true), (204, Key::C, false), (300, Key::K, true), (304, Key::K, false)];
    let (af, modes) = keys_run(Model::Spectrum48k, cand, 420, &keys);
    write_wav(dir, &format!("{name}-48k-menu-keys"), &af);
    let _ = writeln!(report, "48K, C at 4.0 s and K at 6.0 s (control choices; in_mode then {modes:?}): sound {}", spans(&sounding(&levels(&mono(&af)), FLOOR)));
    let mut f1 = boot(Model::Spectrum128k, false, rel);
    let mut f2 = boot(Model::Spectrum128k, false, cand);
    let (r1, r2) = (anim_run(&mut f1, rs, 400, &keys), anim_run(&mut f2, cs, 400, &keys));
    let _ = writeln!(
        report,
        "128K, the same keys, 1.0 against 1.1: AY registers the same in {} of 400 frames, firefly updates the same in {} of 400",
        (0..400).filter(|&k| r1.ay[k] == r2.ay[k]).count(),
        (0..400).filter(|&k| r1.updates[k] == r2.updates[k]).count()
    );
    // 48K with an AY
    let mut g = boot(Model::Spectrum48k, true, cand);
    let rg = anim_run(&mut g, cs, N, &[]);
    let t_ay = g.peek(sym_of(cs, "t_ay"));
    // the same registers, frame for frame, some frames later or earlier
    let span = N - 20;
    let (lag, same) = (0..20usize).map(|d| (d, (0..span).filter(|&k| rb.ay[k] == rg.ay[k + d]).count())).max_by_key(|x| x.1).unwrap();
    let lg = levels(&mono(&rg.audio));
    let _ = writeln!(
        report,
        "48K with an AY interface: snd_ay48 found {t_ay}; the AY's registers, {lag} frame(s) behind the 128K's, the same as the 128K's in {same} of {span} frames; sounding in {} of {} windows; fireflies against the 128K's: {}",
        lg.iter().filter(|&&l| l > FLOOR).count(),
        lg.len(),
        compare_anim(&rb, &rg, ("128K", "48K+AY"))
    );
    write_wav(dir, &format!("{name}-48k-ay-title"), &rg.audio);
}

// ------------------------------------------------------------ tapes

fn sha256(data: &[u8]) -> String {
    use std::io::Write;
    let mut c = std::process::Command::new("sha256sum").stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).spawn().unwrap();
    c.stdin.take().unwrap().write_all(data).unwrap();
    let out = c.wait_with_output().unwrap();
    String::from_utf8_lossy(&out.stdout).split_whitespace().next().unwrap_or("").to_string()
}

fn tapes(rel: &zx_pack::BuildOutput, builds: &[(Variant, &zx_pack::BuildOutput)], dir: &Path, report: &mut String) {
    let _ = writeln!(report, "\n== Tapes");
    for name in ["glimmerwood.tap", "glimmerwood.tzx"] {
        let kept = std::fs::read(ferrite_games::games_dir().join("showcase").join(name)).unwrap();
        let _ = writeln!(report, "1.0 games/showcase/{name}: {} bytes, sha256 {} (a fresh build the same: {})", kept.len(), sha256(&kept), rel.file(name).unwrap() == kept.as_slice());
    }
    for (v, out) in builds {
        let sub = dir.join(v.name());
        std::fs::create_dir_all(sub.join("src")).unwrap();
        for name in ["glimmerwood.tap", "glimmerwood.tzx"] {
            let data = out.file(name).unwrap();
            std::fs::write(sub.join(name), data).unwrap();
            let _ = writeln!(report, "1.1 {}/{name}: {} bytes, sha256 {}", v.name(), data.len(), sha256(data));
        }
        // the sources this candidate is built from (for the re-bless)
        for (f, text) in sources(*v) {
            std::fs::write(sub.join("src").join(&f), text).unwrap();
        }
        let tzx = out.file("glimmerwood.tzx").unwrap();
        let hw = zx_tape::Tape::from_bytes(tzx, "glimmerwood.tzx").map(|t| format!("{:?}", t.hardware())).unwrap_or_else(|e| format!("{e:?}"));
        let rel_hw = zx_tape::Tape::from_bytes(rel.file("glimmerwood.tzx").unwrap(), "glimmerwood.tzx").map(|t| format!("{:?}", t.hardware())).unwrap_or_default();
        let _ = writeln!(report, "    TZX hardware block: {hw} (1.0's the same: {})", hw == rel_hw);
        let sym = |n: &str| sym_of(&out.symbols, n);
        let _ = writeln!(
            report,
            "    memory: data area to {:04X} (1.0 {:04X}; limit 8000), code to {:04X} (1.0 {:04X}; limit B000); in song_title's old place ({:04X}-{:04X}): {}",
            sym("data_end"),
            sym_of(&rel.symbols, "data_end"),
            sym("code_end"),
            sym_of(&rel.symbols, "code_end"),
            sym("song_title"),
            sym("song_game"),
            match sym_opt(&out.symbols, "mod_hud128") {
                Some(h) => format!("hud128 at {h:04X}, ay48 at {:04X}", sym("mod_ay48")),
                None => format!("ay48 at {:04X}", sym("mod_ay48")),
            }
        );
        // everything 1.0 had before the title stays put
        let same: Vec<&str> = [
            "mod_data", "mod_music", "song_game", "mod_notes", "mod_logo", "mod_sprites_low", "mod_title", "start", "mod_core", "mod_sound", "mod_game", "mod_light", "mod_path", "mod_hud", "mod_tables", "cold_start", "mod_cold", "cold_end", "mod_gen_sprites", "sprites_end", "mod_glyphs",
        ]
            .into_iter()
            .filter(|n| sym_opt(&rel.symbols, n).is_some() && sym_opt(&rel.symbols, n) == sym_opt(&out.symbols, n))
            .collect();
        let _ = writeln!(report, "    at 1.0's addresses ({} of 21 modules checked): {}", same.len(), same.join(", "));
    }
}

// ------------------------------------------------------------ main

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let what = args.get(1).cloned().unwrap_or_else(|| "all".into());
    let frames: usize = args.get(2).and_then(|a| a.parse().ok()).unwrap_or(12_000);
    let dir = cand_dir();
    std::fs::create_dir_all(&dir).unwrap();
    let rel = release();
    let full = candidate(Variant::Full);
    let tonly = candidate(Variant::TitleOnly);
    let mut report = String::new();
    let t0 = std::time::Instant::now();
    let all = what == "all";
    if all || what == "tapes" {
        tapes(&rel, &[(Variant::Full, &full), (Variant::TitleOnly, &tonly)], &dir, &mut report);
    }
    if all || what == "title" {
        title(&rel, &full, "full", &dir, &mut report);
        title(&rel, &tonly, "title-only", &dir, &mut report);
    }
    if all || what == "budget" {
        budget_all(&rel, &[(Variant::Full, &full), (Variant::TitleOnly, &tonly)], frames, &mut report);
    }
    if all || what == "compare" {
        compare_all(&rel, &full, frames, &mut report, "full");
        compare_all(&rel, &tonly, frames, &mut report, "title-only");
    }
    if all || what == "attract" {
        attract(&rel, &full, "full", 30_000, &mut report);
        attract(&rel, &tonly, "title-only", 30_000, &mut report);
    }
    let _ = writeln!(report, "\n({:.0} s)", t0.elapsed().as_secs_f64());
    print!("{report}");
    let file = dir.join(format!("report-{what}.txt"));
    std::fs::write(&file, &report).unwrap();
    eprintln!("written {}", file.display());
}
