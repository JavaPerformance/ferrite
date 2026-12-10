//! Skerry Post (games/skerry), Kit's demo, on the emulated 128K: the
//! build; the attract mode's flight (the pilot takes off and flies a
//! circuit), its rate, overruns and the work an update takes; a player's
//! game from the title (taking off by the keys); the scenes (take-off,
//! climb-out, banked turn, approach, touchdown, a crash in the sea,
//! cruise) with their costs; the robot playtester; spike S9 (a 48K
//! build, ignored); screenshots (FERRITE_SHOTS).

use ferrite_games::harness::{loop_costs, shots_dir, Game};
use ferrite_games::front_end::{until_scene, FE_ATTRACT, FE_PLAY, FE_TITLE};
use ferrite_games::skerry;
use zx::{Key, Machine, Model, Options};

fn build() -> zx_pack::BuildOutput {
    let p = skerry::project();
    let m = p.manifest().unwrap();
    let b = p.build(&m).unwrap_or_else(|e| panic!("{e}\n{e:?}"));
    eprintln!("{}\n{}", b.output.report, b.kit.as_ref().unwrap().report());
    if let Some(dir) = std::env::var_os("SKERRY_DUMP") {
        let dir = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        let k = b.kit.as_ref().unwrap();
        std::fs::write(dir.join("kit.h"), &k.header).unwrap();
        std::fs::write(dir.join("kit.bas"), &k.basic).unwrap();
    }
    b.output
}

pub fn boot(out: &zx_pack::BuildOutput, file: &str, model: Model) -> Game {
    let mut m = Machine::new(model);
    m.set_options(Options { tape_sound: false, tape_fast_load: true, ..Default::default() });
    m.load_file(file, out.file(file).unwrap()).unwrap();
    let mut g = Game { m, symbols: out.symbols.clone(), model };
    let main = g.sym("_main");
    g.m.set_breakpoints(&[main]);
    for _ in 0..4000 {
        if g.m.run_frame().breakpoint {
            break;
        }
    }
    g.m.set_breakpoints(&[]);
    assert_eq!(g.m.cpu().pc, main, "{model:?}: Skerry Post did not start");
    g
}

/// The plane (fl_state at _plane): x, y, h (m), V (m/s), heading
/// (degrees), throttle.
pub fn plane(g: &Game) -> (f64, f64, f64, f64, f64, u16) {
    let a = g.sym("_plane");
    let m24 = |o: u16| (g.m.peek(a + o) as u32 | (g.m.peek(a + o + 1) as u32) << 8 | (g.m.peek(a + o + 2) as u32) << 16) as f64 / 256.0;
    let w = |o: u16| g.m.peek(a + o) as u16 | (g.m.peek(a + o + 1) as u16) << 8;
    (m24(0), m24(3), m24(6), w(9) as f64 / 256.0, w(13) as f64 * 360.0 / 65536.0, g.m.peek(a + 25) as u16)
}

/// The attract mode flies: it takes off, climbs and circles; the rate,
/// overruns and update costs; screenshots of the title and the flight.
#[test]
fn skerry_attract_flies_at_its_rate() {
    let out = build();
    let model = Model::Spectrum128k;
    let mut g = boot(&out, "skerry.tap", model);
    assert!(until_scene(&mut g, FE_TITLE, 20, 3000), "no title");
    g.shot("skerry-title");
    let ok = until_scene(&mut g, FE_ATTRACT, 0, 6000);
    assert!(ok, "no attract mode");
    let (u0, o0) = (g.word("fr_updates"), g.word("overruns"));
    let (mut max_h, mut in_game, mut shots) = (0f64, 0u32, 0);
    let mut log = String::new();
    for n in 0..3000 {
        g.m.run_frame();
        if g.peek("scn_now") != FE_ATTRACT {
            continue;
        }
        in_game += 1;
        let p = plane(&g);
        max_h = max_h.max(p.2);
        if n % 250 == 0 {
            let a = g.sym("_plane");
            let st: Vec<u8> = (0..48).map(|i| g.m.peek(a + i)).collect();
            let fv = g.sym("FL_VARS");
            let vars: Vec<u8> = (0..24).map(|i| g.m.peek(fv + i)).collect();
            log += &format!("frame {n}: x {:.0} y {:.0} h {:.1} V {:.1} hdg {:.0} thr {} lives {}\n  {st:02X?}\n  {vars:02X?}\n", p.0, p.1, p.2, p.3, p.4, p.5, g.peek("_lives"));
        }
        if [300, 900, 1500, 2100].contains(&n) {
            g.shot(&format!("skerry-attract-{shots}"));
            shots += 1;
        }
    }
    let (u1, o1) = (g.word("fr_updates"), g.word("overruns"));
    let rate = g.peek("fr_rate");
    let work = {
        let mut w = loop_costs(&mut g, "fr_update", "fr_update.go", 1500);
        w.sort();
        w
    };
    let pct = |q: usize| work[(work.len() - 1) * q / 100];
    // the next 1,500 frames by the emulator's clock (the true lateness)
    let soak = frame_costs(&mut g, &[], 1500);
    let line = format!(
        "Skerry Post 128K: rate {rate} ({:.1} fps): {} updates (of {} on time), {} overruns in {in_game} frames of attract; highest {max_h:.0} m; update work median {} T, 90% {} T, most {} T (frame {} T)\nthe next 1,500 frames:\n{}{log}",
        50.0 / rate as f64,
        u1.wrapping_sub(u0),
        in_game / rate as u32,
        o1.wrapping_sub(o0),
        pct(50),
        pct(90),
        work[work.len() - 1],
        model.frame_tstates(),
        soak.line("attract", rate)
    );
    eprint!("{line}");
    std::fs::create_dir_all(shots_dir()).unwrap();
    std::fs::write(shots_dir().join("skerry-report.txt"), &line).unwrap();
    assert!(max_h > 80.0, "the pilot did not climb: {max_h} m");
    // the ground truth (FLIGHT.md 4.11, the speed pass): the cruise after
    // the climb at its rate, no update late by the clock or over budget
    // (before the pass: 4 over the budget)
    assert_eq!((soak.late, soak.over_budget), (0, 0), "the attract's soak is late: {soak:?}");
}

/// A player's game: the throttle opened (space with Q), the run, the
/// nose raised (A): airborne.
#[test]
fn skerry_player_takes_off() {
    let out = build();
    let mut g = boot(&out, "skerry.tap", Model::Spectrum128k);
    assert!(until_scene(&mut g, FE_TITLE, 20, 3000), "no title");
    g.press(&[Key::N1], 12);
    g.run(12);
    assert!(until_scene(&mut g, FE_PLAY, 0, 300), "no game");
    // full throttle (SPACE+Q), the roll to 30 m/s, the nose up (A)
    let mut n = 0;
    while plane(&g).5 < 255 && n < 100 {
        g.press(&[Key::Space, Key::Q], 10);
        n += 1;
    }
    let mut n = 0;
    while plane(&g).3 < 30.0 && n < 300 {
        g.run(10);
        n += 1;
    }
    let mut n = 0;
    while plane(&g).2 < 10.0 && n < 60 {
        g.press(&[Key::A], 10);
        n += 1;
    }
    g.run(100);
    let p = plane(&g);
    g.shot("skerry-play");
    eprintln!("player: {p:?}");
    assert!(p.2 > 5.0, "not airborne: {p:?}");
}

#[test]
#[ignore]
fn skerry_dump_code() {
    let out = build();
    let mut syms: Vec<(String, u16)> = out.symbols.iter().filter(|(_, a)| (0x7A00..0x7C00).contains(a)).cloned().collect();
    syms.sort_by_key(|x| x.1);
    for (n, a) in &syms {
        eprintln!("SYM {a:04X} {n}");
    }
    let g = boot(&out, "skerry.tap", Model::Spectrum128k);
    eprintln!("BYTES {:02X?}", (0x7B50u16..0x7B70).map(|a| g.m.peek(a)).collect::<Vec<_>>());
}

/// Where an update's time goes (by routine), for tuning: 600 frames of
/// the attract mode stepped.
#[test]
#[ignore]
fn skerry_profile() {
    let out = build();
    let mut g = boot(&out, "skerry.tap", Model::Spectrum128k);
    if std::env::var("SKERRY_BANK").is_ok() {
        assert!(until_scene(&mut g, FE_TITLE, 20, 3000), "no title");
        g.press(&[Key::N1], 12);
        g.run(12);
        assert!(until_scene(&mut g, FE_PLAY, 0, 300), "no game");
        if std::env::var("SKERRY_BANK").unwrap() == "start" {
        } else if std::env::var("SKERRY_BANK").unwrap() == "climb" {
            place(&mut g, 8000.0, 7900.0, 45.0, 34.0, 10.0, 0.0, 5.0, 3.0, false, 255);
        } else if std::env::var("SKERRY_BANK").unwrap() == "approach" {
            place(&mut g, 8650.0, 9800.0, 40.0, 30.0, 90.0, 0.0, 0.0, -3.3, false, 120);
        } else if std::env::var("SKERRY_BANK").unwrap() == "cruise" {
            place(&mut g, 5000.0, 6000.0, 150.0, 40.0, 200.0, 0.0, 2.0, 0.0, false, 180);
        } else {
            place(&mut g, 7300.0, 7600.0, 120.0, 38.0, 60.0, 30.0, 3.0, 0.0, false, 200);
            g.m.key(Key::P, true);
        }
        g.run(30);
    } else {
        assert!(until_scene(&mut g, FE_ATTRACT, 0, 6000));
        g.run(std::env::var("SKERRY_AT").ok().and_then(|v| v.parse().ok()).unwrap_or(100));
    }
    let fine = std::env::var("SKERRY_FINE").unwrap_or_default();
    let mut syms: Vec<(String, u16)> =
        out.symbols.iter().filter(|(n, _)| !n.contains('.') || (!fine.is_empty() && n.starts_with(&fine))).cloned().collect();
    syms.sort_by_key(|x| x.1);
    let mut by: std::collections::BTreeMap<String, u64> = Default::default();
    let frame = Model::Spectrum128k.frame_tstates() as i64;
    let mut total = 0u64;
    let mut calls: std::collections::BTreeMap<String, u64> = Default::default();
    let u0 = g.m.peek(g.sym("_ticks")) as u64 | (g.m.peek(g.sym("_ticks") + 1) as u64) << 8;
    for _ in 0..3_000_000u64 {
        let pc = g.m.cpu().pc;
        let t0 = g.m.frame_tstate() as i64;
        g.m.step_instruction();
        let mut dt = g.m.frame_tstate() as i64 - t0;
        if dt < 0 {
            dt += frame;
        }
        let name = syms.iter().rev().find(|(_, a)| *a <= pc).map(|x| x.0.clone()).unwrap_or_default();
        if syms.iter().any(|(_, a)| *a == pc) {
            *calls.entry(name.clone()).or_default() += 1;
        }
        *by.entry(name).or_default() += dt as u64;
        total += dt as u64;
    }
    let mut v: Vec<_> = by.into_iter().collect();
    v.sort_by_key(|x| std::cmp::Reverse(x.1));
    for (n, t) in v.iter().take(30) {
        eprintln!("PROF {n:24} {:5.1} % {} calls", *t as f64 * 100.0 / total as f64, calls.get(n).copied().unwrap_or(0));
    }
    let u1 = g.m.peek(g.sym("_ticks")) as u64 | (g.m.peek(g.sym("_ticks") + 1) as u64) << 8;
    eprintln!("PROF {} updates, {} T; the plane {:?}", u1 - u0, total, plane(&g));
}

/// A frame of the attract mode's view, dumped (attributes and pixels of
/// both screens' view rows), for debugging the look.
#[test]
#[ignore]
fn skerry_dump_view() {
    let out = build();
    let mut g = boot(&out, "skerry.tap", Model::Spectrum128k);
    if std::env::var("SKERRY_BANK").is_ok() {
        assert!(until_scene(&mut g, FE_TITLE, 20, 3000), "no title");
        g.press(&[Key::N1], 12);
        g.run(12);
        assert!(until_scene(&mut g, FE_PLAY, 0, 300), "no game");
        place(&mut g, 7300.0, 7600.0, 120.0, 38.0, 60.0, 30.0, 3.0, 0.0, false, 200);
        g.press(&[Key::P], 30);
    } else {
        assert!(until_scene(&mut g, FE_ATTRACT, 0, 6000));
        let at: usize = std::env::var("SKERRY_AT").ok().and_then(|v| v.parse().ok()).unwrap_or(1500);
        g.run(at);
    }
    for bank in [5u8, 7] {
        let b = g.m.ram_bank(bank);
        eprintln!("bank {bank}");
        for k in 8..16 {
            let row: Vec<String> = (0..32).map(|c| format!("{:02X}", b[0x1800 + k * 32 + c])).collect();
            eprintln!("A{k:2} {}", row.join(" "));
            for i in 0..8 {
                let y = k * 8 + i;
                let o = ((y & 0xC0) << 5) | ((y & 7) << 8) | ((y & 0x38) << 2);
                let row: Vec<String> = (0..32).map(|c| format!("{:02X}", b[o + c])).collect();
                eprintln!("    {}", row.join(" "));
            }
        }
    }
    g.shot("skerry-dump");
    // the polygons of one update (sd_cpoly's): n, colour, vertices
    let at = g.sym("sd_cpoly");
    let top = g.sym("fr_update");
    g.m.set_breakpoints(&[top]);
    while !g.m.run_frame().breakpoint {}
    g.m.set_breakpoints(&[at, top]);
    g.m.step_instruction();
    loop {
        while !g.m.run_frame().breakpoint {}
        let c = g.m.cpu().clone();
        if c.pc == top {
            break;
        }
        let hl = c.hl;
        let n = g.m.peek(hl);
        let v: Vec<(i16, i16)> = (0..n as u16).map(|i| (ferrite_games::harness::word(&g.m, hl + 2 + 4 * i) as i16, ferrite_games::harness::word(&g.m, hl + 4 + 4 * i) as i16)).collect();
        eprintln!("CPOLY {:02X} {:?}", (c.af >> 8) as u8, v);
        let sp0 = c.sp;
        let dump = |g: &Game, what: &str| {
            let hi = g.m.peek(g.sym("scr_hi")) as u16;
            for y in [100u16, 104, 106, 108, 110] {
                let o = (hi << 8) + (((y & 0xC0) << 5) | ((y & 7) << 8) | ((y & 0x38) << 2));
                let a: Vec<String> = (14..22).map(|c| format!("{:02X}", g.m.peek(o + c))).collect();
                eprintln!("  {what} y {y} {}", a.join(" "));
            }
            let at: Vec<String> = (10..22).map(|c| format!("{:02X}", g.m.peek((hi << 8) + 0x1800 + 13 * 32 + c))).collect();
            eprintln!("  {what} attrs row 13 (10..) {}", at.join(" "));
        };
        dump(&g, "before");
        // to its return (sd3_cells' rows on the way)
        let cells = g.sym("sd3_cells");
        let sa = g.sym("sdq_a");
        let merge = g.sym("sd3_merge");
        eprintln!("  sd_mask {:?}", (0..8).map(|i| g.m.peek(sa + 0x50 + i)).collect::<Vec<_>>());
        loop {
            g.m.step_instruction();
            if g.m.cpu().pc == merge && g.m.peek(sa - 1) == 104 {
                eprintln!("      merge c {} m {:02X?}", g.m.cpu().bc & 255, (0..8).map(|i| g.m.peek(sa - 16 + i)).collect::<Vec<_>>());
            }
            if g.m.cpu().pc == cells {
                let r = g.m.peek(sa - 1);
                let f = |o: u16| -> String { (0..8).map(|i| format!("{:3}", g.m.peek(sa + o + i))).collect::<Vec<_>>().join("") };
                eprintln!("    row {r}: a{} b{} v{} | f0 {} fe {} amin {} amax {} bmin {} bmax {}", f(0), f(16), f(24), g.m.peek(sa - 4), g.m.peek(sa - 3), g.m.peek(sa - 8), g.m.peek(sa - 7), g.m.peek(sa - 6), g.m.peek(sa - 5));
            }
            if g.m.cpu().sp > sp0 {
                break;
            }
        }
        dump(&g, "after ");
    }
    g.m.set_breakpoints(&[]);
}

/// Put the plane somewhere: x, y, h (m), V (m/s), heading, roll, pitch
/// and path (degrees), on the ground or not, the throttle.
#[allow(clippy::too_many_arguments)]
fn place(g: &mut Game, x: f64, y: f64, h: f64, v: f64, hdg: f64, roll: f64, pitch: f64, path: f64, ground: bool, thr: u8) {
    let a = g.sym("_plane");
    let put24 = |g: &mut Game, o: u16, m: f64| {
        let v = (m * 256.0).round() as u32;
        for i in 0..3 {
            g.m.poke(a + o + i, (v >> (8 * i)) as u8);
        }
    };
    let put16 = |g: &mut Game, o: u16, v: i32| {
        g.m.poke(a + o, v as u8);
        g.m.poke(a + o + 1, (v >> 8) as u8);
    };
    let ang = |d: f64| (d * 65536.0 / 360.0).round() as i32;
    put24(g, 0, x);
    put24(g, 3, y);
    put24(g, 6, h);
    put16(g, 9, (v * 256.0) as i32);
    put16(g, 11, ang(path));
    put16(g, 13, ang(hdg));
    put16(g, 15, ang(roll));
    put16(g, 17, ang(pitch));
    g.m.poke(a + 25, thr);
    let f = g.m.peek(a + 31);
    g.m.poke(a + 31, if ground { f | 1 } else { f & !1 });
}

/// What the frames of a scene (or the soak) took, from the emulator's
/// clock rather than the Kit's own counters (`overruns` is kept for
/// reference: it counts an update as late only from the frames it saw
/// pass, so it is not the ground truth).
#[derive(Debug, Default, Clone, Copy)]
pub struct Cost {
    /// update work (fr_update.go to the next fr_update): median, most
    pub med: u32,
    pub most: u32,
    /// the drawing alone (fr_begin to db_end): median
    pub draw: u32,
    /// updates started, frames run, the Kit's overruns
    pub updates: u32,
    pub frames: u32,
    pub overruns: u16,
    /// late by the clock: updates that started more than `rate` frames
    /// after the one before (the true lateness)
    pub late: u32,
    /// updates whose work was over the rate's budget
    pub over_budget: u32,
}

impl Cost {
    pub fn line(&self, name: &str, rate: u8) -> String {
        format!(
            "  {name:12} median {} T, most {} T, drawing {} T; {} updates in {} frames ({:.1} a second, {} on time at rate {rate}); late {} (by the clock), over the budget {}, overruns {}\n",
            self.med,
            self.most,
            self.draw,
            self.updates,
            self.frames,
            self.updates as f64 * 50.0 / self.frames.max(1) as f64,
            self.frames / rate as u32,
            self.late,
            self.over_budget,
            self.overruns
        )
    }
}

/// The frames' costs (see `Cost`), keys held, over `frames` frames.
pub fn frame_costs(g: &mut Game, keys: &[Key], frames: usize) -> Cost {
    for &k in keys {
        g.m.key(k, true);
    }
    let (top, go, begin, end) = (g.sym("fr_update"), g.sym("fr_update.go"), g.sym("fr_begin"), g.sym("db_end"));
    let frame_len = g.model.frame_tstates() as u64;
    let rate = g.peek("fr_rate") as u64;
    let budget = (rate * frame_len).saturating_sub(3000);
    let o0 = g.word("overruns");
    g.m.set_breakpoints(&[top, go, begin, end]);
    let (mut work, mut draw, mut c) = (Vec::new(), Vec::new(), Cost::default());
    let (mut start, mut drawing, mut last_go) = (None::<u64>, None::<u64>, None::<u64>);
    let mut n = 0;
    while n < frames {
        let st = g.m.run_frame();
        if !st.breakpoint {
            n += 1;
            continue;
        }
        let now = g.m.frame_count() * frame_len + g.m.frame_tstate() as u64;
        let pc = g.m.cpu().pc;
        if pc == go {
            start = Some(now);
            c.updates += 1;
            // (an update starts just after the interrupt that ends its
            // wait: more than rate frames and a half since the last is a
            // frame or more late)
            if let Some(l) = last_go.replace(now) {
                if now - l > rate * frame_len + frame_len / 2 {
                    c.late += 1;
                }
            }
        } else if pc == top {
            if let Some(s) = start.take() {
                work.push((now - s) as u32);
                if now - s > budget {
                    c.over_budget += 1;
                }
            }
        } else if pc == begin {
            drawing = Some(now);
        } else if pc == end {
            if let Some(s) = drawing.take() {
                draw.push((now - s) as u32);
            }
        }
    }
    g.m.set_breakpoints(&[]);
    for &k in keys {
        g.m.key(k, false);
    }
    work.sort();
    draw.sort();
    c.med = work.get(work.len() / 2).copied().unwrap_or(0);
    c.most = work.last().copied().unwrap_or(0);
    c.draw = draw.get(draw.len() / 2).copied().unwrap_or(0);
    c.frames = frames as u32;
    c.overruns = g.word("overruns").wrapping_sub(o0);
    c
}

/// The scenes for the look (FERRITE_SHOTS): the take-off on Ness, the
/// climb-out over it, a banked turn, the approach to Holm, the
/// touchdown, a ditching in the sea; each checked to go on flying.
#[test]
fn skerry_scenes() {
    let out = build();
    let mut g = boot(&out, "skerry.tap", Model::Spectrum128k);
    assert!(until_scene(&mut g, FE_TITLE, 20, 3000), "no title");
    g.press(&[Key::N1], 12);
    g.run(12);
    assert!(until_scene(&mut g, FE_PLAY, 0, 300), "no game");
    // the take-off run: full throttle, 25 m/s
    let mut n = 0;
    while plane(&g).5 < 255 && n < 100 {
        g.press(&[Key::Space, Key::Q], 10);
        n += 1;
    }
    let mut n = 0;
    while plane(&g).3 < 24.0 && n < 300 {
        g.run(5);
        n += 1;
    }
    // (sd_cpoly's edges need sd_init's masks: without them every edge
    // is whole cells)
    assert_eq!((0..8).map(|i| g.m.peek(g.sym("sd_mask") + i)).collect::<Vec<_>>(), [0, 0x80, 0xC0, 0xE0, 0xF0, 0xF8, 0xFC, 0xFE], "sd_init's masks");
    g.shot("skerry-takeoff");
    let mut costs = vec![("take-off", frame_costs(&mut g, &[], 60))];
    // the climb-out: 45 m over Ness's strip, climbing, the island's north
    // half and the strip's end ahead
    place(&mut g, 8000.0, 7900.0, 45.0, 34.0, 10.0, 0.0, 5.0, 3.0, false, 255);
    g.run(30);
    g.shot("skerry-climb");
    costs.push(("climb-out", frame_costs(&mut g, &[], 60)));
    // a banked turn to the right at 120 m, Ness to the right
    place(&mut g, 7300.0, 7600.0, 120.0, 38.0, 60.0, 30.0, 3.0, 0.0, false, 200);
    g.press(&[Key::P], 30);
    g.shot("skerry-bank");
    costs.push(("banked turn", frame_costs(&mut g, &[Key::P], 60)));
    let a = g.sym("_plane");
    eprintln!("bank: {:?} phi {}", plane(&g), g.m.peek(a + 15) as u16 | (g.m.peek(a + 16) as u16) << 8);
    g.run(30);
    // the approach to Holm (its threshold at 9350, 9800, landing east): 700 m out, 40 m
    place(&mut g, 8650.0, 9800.0, 40.0, 30.0, 90.0, 0.0, 0.0, -3.3, false, 120);
    g.run(30);
    g.shot("skerry-approach");
    costs.push(("approach", frame_costs(&mut g, &[], 60)));
    // the touchdown on Holm, 2 m up and sinking slowly
    place(&mut g, 9380.0, 9800.0, 6.0, 27.0, 90.0, 0.0, 3.0, -2.5, false, 40);
    let mut n = 0;
    while g.m.peek(g.sym("_plane") + 31) & 1 == 0 && n < 100 {
        g.run(2);
        n += 1;
    }
    g.run(8);
    g.shot("skerry-touchdown");
    let air = out.symbols.iter().find(|(n, _)| n == "_air").map(|x| g.m.peek(x.1));
    eprintln!("touchdown: {:?} flags {:02X} n {n} air {air:?} td_vs {} msg {:?}", plane(&g), g.m.peek(a + 31), g.m.peek(a + 37) as i8, (0..28).map(|i| g.m.peek(0x5800 - 0x800 + 23 * 32 + i)).collect::<Vec<_>>().len());
    let landed = g.peek("_landed_on");
    // a ditching: diving into the sea between the islands
    place(&mut g, 7000.0, 9000.0, 40.0, 40.0, 300.0, 0.0, -20.0, -20.0, false, 200);
    g.run(30);
    g.shot("skerry-ditching");
    let mut n = 0;
    while g.peek("_lives") == 3 && n < 100 {
        g.run(2);
        n += 1;
    }
    g.run(16);
    g.shot("skerry-ditched");
    let lives = g.peek("_lives");
    // level cruise over the sea, nothing near
    place(&mut g, 5000.0, 6000.0, 150.0, 40.0, 200.0, 0.0, 2.0, 0.0, false, 180);
    g.run(30);
    g.shot("skerry-cruise");
    costs.push(("sea cruise", frame_costs(&mut g, &[], 60)));
    let rate = g.peek("fr_rate");
    let mut line = format!("Skerry Post scenes at rate {rate} (budget {} T):\n", rate as u32 * 70908 - 3000);
    for (name, c) in &costs {
        line += &c.line(name, rate);
    }
    eprint!("{line}");
    std::fs::create_dir_all(shots_dir()).unwrap();
    std::fs::write(shots_dir().join("skerry-scenes.txt"), &line).unwrap();
    eprintln!("scenes: landed on {landed}, lives {lives}, the plane {:?}", plane(&g));
    assert_eq!(landed, 1, "the touchdown on Holm");
    assert_eq!(lives, 2, "the ditching costs a plane");
    // the ground truth (FLIGHT.md 4.11, the speed pass): the open sea at
    // 12.5 fps with no update late by the clock or over its budget
    let sea = costs.iter().find(|c| c.0 == "sea cruise").unwrap().1;
    assert_eq!((sea.late, sea.over_budget), (0, 0), "the sea cruise is late: {sea:?}");
}

/// The robot playtester (zx-playtest) on the 128K: no crash, hang, stack
/// leak or write into code (overruns are reported, not failed: see
/// README.md's rate).
#[test]
fn skerry_robot_playtest() {
    use zx_playtest::policy::Policy;
    use zx_playtest::session::{play, Config};
    let p = skerry::project();
    let m = p.manifest().unwrap();
    let b = p.build(&m).unwrap_or_else(|e| panic!("{e}\n{e:?}"));
    let tap = b.output.file("skerry.tap").unwrap().to_vec();
    let t = zx_playtest::target::Target::build("Skerry Post", "skerry.tap", tap, b.output.symbols.clone(), b.build.image());
    let cfg = Config { runs: 4, minutes: 2.0, machines: vec![Model::Spectrum128k], policies: Policy::ALL.to_vec(), seed: 0x5CE, threads: 8, examples: 1 };
    let out = shots_dir().join("skerry-playtest");
    let s = play(&t, &cfg, &out, &|_| {}, &std::sync::atomic::AtomicBool::new(false)).unwrap();
    let found: Vec<String> = s.groups.iter().map(|g| format!("{} [{}] {} runs {}/{}: {}", g.kind, g.severity, g.key, g.runs, g.of_runs, g.summary)).collect();
    eprintln!("playtest: {} runs; findings: {found:#?}", s.runs.len());
    if std::env::var_os("SKERRY_SYMS").is_some() {
        for a in [0x7620u16, 0x791C, 0x79E4, 0x79F3, 0x7A34] {
            eprintln!("{a:04X} {}", t.symbolize(a));
        }
    }
    let bad: Vec<&String> = s.groups.iter().zip(&found).filter(|(g, _)| !g.deliberate && g.severity.eq_ignore_ascii_case("error") && g.kind != "overrun").map(|(_, f)| f).collect();
    assert!(bad.is_empty(), "the playtester found: {bad:#?}");
}

/// Spike S9 (docs/kit/FLIGHT.md §4.10): Skerry Post's module set built
/// for the 48K (no shadow screen: the same sources, `model = "48k"`):
/// the layout's report, and whether it boots and flies.
#[test]
#[ignore]
fn skerry_s9_48k_layout() {
    let p = skerry::project();
    let mut m = p.manifest().unwrap();
    m.model = zx_pack::Target::Spectrum48k;
    m.models = vec![zx_pack::Machine::Spectrum48k];
    m.best = None;
    match p.build(&m) {
        Ok(b) => {
            eprintln!("S9 48K: builds\n{}\n{}", b.output.report, b.kit.as_ref().unwrap().report());
            let mut g = boot(&b.output, "skerry.tap", Model::Spectrum48k);
            let ok = until_scene(&mut g, FE_ATTRACT, 0, 6000);
            let (u0, o0) = (g.word("fr_updates"), g.word("overruns"));
            g.run(1500);
            let mut w = loop_costs(&mut g, "fr_update", "fr_update.go", 500);
            w.sort();
            eprintln!(
                "S9 48K: attract {ok}; {} updates, {} overruns in 1500 frames; work median {} T, most {} T",
                g.word("fr_updates").wrapping_sub(u0),
                g.word("overruns").wrapping_sub(o0),
                w.get(w.len() / 2).copied().unwrap_or(0),
                w.last().copied().unwrap_or(0)
            );
            g.shot("skerry-s9-48k");
        }
        Err(e) => eprintln!("S9 48K: does not build: {e}"),
    }
}

/// What each ground polygon and landmark costs in a scene (SKERRY_BANK
/// as skerry_profile's): wd_ground / wd_post / wd_waves calls timed
/// from entry to return, by the record's label, over 200 frames.
#[test]
#[ignore]
fn skerry_poly_costs() {
    let out = build();
    let mut g = boot(&out, "skerry.tap", Model::Spectrum128k);
    assert!(until_scene(&mut g, FE_TITLE, 20, 3000), "no title");
    g.press(&[Key::N1], 12);
    g.run(12);
    assert!(until_scene(&mut g, FE_PLAY, 0, 300), "no game");
    let mut hold = None;
    match std::env::var("SKERRY_BANK").unwrap_or_default().as_str() {
        "climb" => place(&mut g, 8000.0, 7900.0, 45.0, 34.0, 10.0, 0.0, 5.0, 3.0, false, 255),
        "approach" => place(&mut g, 8650.0, 9800.0, 40.0, 30.0, 90.0, 0.0, 0.0, -3.3, false, 120),
        "bank" => {
            place(&mut g, 7300.0, 7600.0, 120.0, 38.0, 60.0, 30.0, 3.0, 0.0, false, 200);
            hold = Some(Key::P);
        }
        _ => {}
    }
    if let Some(k) = hold {
        g.m.key(k, true);
    }
    g.run(30);
    let mut labels: Vec<(String, u16)> = out.symbols.iter().filter(|(n, _)| !n.contains('.')).cloned().collect();
    labels.sort_by_key(|x| x.1);
    let name = |a: u16| labels.iter().rev().find(|(_, s)| *s <= a).map(|(n, s)| format!("{n}+{}", a - s)).unwrap_or_default();
    let entries = [g.sym("wd_ground"), g.sym("wd_post"), g.sym("wd_waves"), g.sym("sd_cells"), g.sym("fr_update.go")];
    // SKERRY_PIN: the bench's banked-30 state at every update
    let pin = std::env::var_os("SKERRY_PIN").is_some();
    let mut by: std::collections::BTreeMap<String, (u64, u32)> = Default::default();
    let frame = g.model.frame_tstates() as u64;
    let mut frames = 0;
    g.m.set_breakpoints(&entries);
    while frames < 200 {
        if !g.m.run_frame().breakpoint {
            frames += 1;
            continue;
        }
        let c = g.m.cpu().clone();
        if c.pc == entries[4] {
            if pin {
                place(&mut g, 7300.0, 7600.0, 120.0, 38.0, 60.0, 30.0, 3.0, 0.0, false, 200);
            }
            g.m.set_breakpoints(&[]);
            g.m.step_instruction();
            g.m.set_breakpoints(&entries);
            continue;
        }
        let key = if c.pc == entries[2] { "wd_waves".to_string() } else if c.pc == entries[3] { "sd_cells".to_string() } else { name(c.hl) };
        let t0 = g.m.frame_count() * frame + g.m.frame_tstate() as u64;
        g.m.set_breakpoints(&[]);
        let fine = std::env::var("SKERRY_ONE").ok().filter(|k| *k == key && frames > 190);
        let mut prof: std::collections::BTreeMap<String, u64> = Default::default();
        loop {
            let pc = g.m.cpu().pc;
            let a = g.m.frame_tstate() as i64;
            g.m.step_instruction();
            if fine.is_some() {
                let mut d = g.m.frame_tstate() as i64 - a;
                if d < 0 {
                    d += frame as i64;
                }
                let n = out.symbols.iter().filter(|(n, s)| *s <= pc && (!n.contains('.') || n.starts_with("wd_") || n.starts_with("sd"))).max_by_key(|x| x.1).map(|x| x.0.clone()).unwrap_or_default();
                *prof.entry(n).or_default() += d as u64;
            }
            if g.m.cpu().sp > c.sp {
                break;
            }
        }
        if fine.is_some() {
            let mut v: Vec<_> = prof.into_iter().collect();
            v.sort_by_key(|x| std::cmp::Reverse(x.1));
            eprintln!("ONE {key}: {:?}", &v[..v.len().min(25)]);
        }
        let t1 = g.m.frame_count() * frame + g.m.frame_tstate() as u64;
        if std::env::var_os("SKERRY_SHAPES").is_some() && frames > 190 {
            let o = g.sym("wd_out");
            let n = g.m.peek(o) as u16;
            let v: Vec<(i16, i16)> = (0..n).map(|i| (ferrite_games::harness::word(&g.m, o + 2 + 4 * i) as i16, ferrite_games::harness::word(&g.m, o + 4 + 4 * i) as i16)).collect();
            eprintln!("SHAPE {key} {} T: {v:?}", t1 - t0);
        }
        let e = by.entry(key).or_default();
        e.0 += t1 - t0;
        e.1 += 1;
        g.m.set_breakpoints(&entries);
    }
    g.m.set_breakpoints(&[]);
    let mut v: Vec<_> = by.into_iter().collect();
    v.sort_by_key(|x| std::cmp::Reverse(x.1 .0));
    for (n, (t, k)) in v {
        eprintln!("POLY {n:20} {:7} T a call, {k} calls, {} kT in all", t / k as u64, t / 1000);
    }
}

/// The drawing's cost (fr_begin to db_end) of five pinned scenes: the
/// plane is put back at the same state at every update, so each update
/// draws the same picture (on alternate screens): take-off on Ness,
/// climb-out over it, a banked turn by it, the approach to Holm, the
/// sea. Median and most of 24 updates; the screens (FERRITE_SHOTS).
#[test]
#[ignore]
fn skerry_render_bench() {
    let out = build();
    let mut g = boot(&out, "skerry.tap", Model::Spectrum128k);
    assert!(until_scene(&mut g, FE_TITLE, 20, 3000), "no title");
    g.press(&[Key::N1], 12);
    g.run(12);
    assert!(until_scene(&mut g, FE_PLAY, 0, 300), "no game");
    type S = (&'static str, f64, f64, f64, f64, f64, f64, f64, f64, bool, u8);
    let scenes: [S; 6] = [
        ("take-off", 8000.0, 7850.0, 0.0, 24.0, 0.0, 0.0, 0.0, 0.0, true, 255),
        ("climb-out", 8000.0, 7900.0, 45.0, 34.0, 10.0, 0.0, 5.0, 3.0, false, 255),
        ("banked 30", 7300.0, 7600.0, 120.0, 38.0, 60.0, 30.0, 3.0, 0.0, false, 200),
        ("banked 45", 7350.0, 7650.0, 119.0, 50.0, 100.0, 45.0, 3.0, 0.0, false, 200),
        ("approach", 8650.0, 9800.0, 40.0, 30.0, 90.0, 0.0, 0.0, -3.3, false, 120),
        ("sea", 5000.0, 6000.0, 150.0, 40.0, 200.0, 0.0, 2.0, 0.0, false, 180),
    ];
    let (go, begin, end) = (g.sym("fr_update.go"), g.sym("fr_begin"), g.sym("db_end"));
    let frame = g.model.frame_tstates() as u64;
    let mut report = String::from("Skerry Post, the drawing of pinned scenes (fr_begin to db_end):\n");
    for s in scenes {
        let pin = |g: &mut Game| place(g, s.1, s.2, s.3, s.4, s.5, s.6, s.7, s.8, s.9, s.10);
        pin(&mut g);
        g.m.set_breakpoints(&[go, begin, end]);
        let (mut t0, mut costs, mut n) = (None, Vec::new(), 0);
        while costs.len() < 24 && n < 2000 {
            if !g.m.run_frame().breakpoint {
                n += 1;
                continue;
            }
            let now = g.m.frame_count() * frame + g.m.frame_tstate() as u64;
            let pc = g.m.cpu().pc;
            if pc == go {
                pin(&mut g);
            } else if pc == begin {
                t0 = Some(now);
            } else if let Some(t) = t0.take() {
                if pc == end && n > 8 {
                    costs.push((now - t) as u32);
                }
            }
        }
        g.m.set_breakpoints(&[]);
        g.shot(&format!("skerry-bench-{}", s.0.replace(' ', "")));
        costs.sort();
        report += &format!("  {:10} median {:6} T, most {:6} T\n", s.0, costs[costs.len() / 2], costs[costs.len() - 1]);
    }
    eprint!("{report}");
    std::fs::create_dir_all(shots_dir()).unwrap();
    std::fs::write(shots_dir().join("skerry-bench.txt"), &report).unwrap();
}
