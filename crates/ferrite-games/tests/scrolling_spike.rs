//! K6's scrolling spike (games/scrolltest/spike.asm, docs/kit/SCROLLING.md "The
//! spike"): every §4.11 mode as a prototype on a 24 x 16-cell window and
//! a 32 x 8 strip, timed update by update on the emulated 48K and 128K
//! (contention included) and checked against a model of the picture it
//! must show. Writes `scrolling-spike.txt` to `harness::shots_dir()`.

use ferrite_games::{games_dir, harness, kit_support};

const GLY: u16 = 0xA000;
const MAP: u16 = 0x9000;
const WIN_COL: usize = 4;
const WIN_W: usize = 24;
const WIN_TOP: usize = 32;
const WIN_H: usize = 128;
const STRIP_TOP: usize = 128;

const NAMES: [&str; 10] = ["char_ldi", "char_pop", "rl2", "pair2", "ring4", "vring", "vcopy", "strip_ldi", "strip_pop", "strip_ldi2"];

fn line_addr(y: usize) -> u16 {
    (0x4000 | ((y & 0xC0) << 5) | ((y & 7) << 8) | ((y & 0x38) << 2)) as u16
}

fn screen_bit(m: &zx::Machine, x: usize, y: usize) -> u8 {
    (m.peek(line_addr(y) + (x >> 3) as u16) >> (7 - (x & 7))) & 1
}

/// The map's pixel at x (pixels, wrapping at 2048) on the window's line k.
fn map_bit(m: &zx::Machine, x: usize, k: usize) -> u8 {
    let col = (x >> 3) & 255;
    let g = m.peek(MAP + (col * 16 + (k >> 3)) as u16);
    (m.peek(GLY + ((k & 7) * 256) as u16 + g as u16) >> (7 - (x & 7))) & 1
}

/// The picture the mode that just ended must show; an error per wrong
/// line (the first few).
fn check(m: &zx::Machine, mode: usize, sym: &dyn Fn(&str) -> u16) -> Vec<String> {
    let word = |a: u16| harness::word(m, a);
    let mut bad = Vec::new();
    match mode {
        0..=4 => {
            let cam = word(sym("cam_x")) as usize;
            let cam_px = if mode < 2 { (cam & 255) * 8 } else { cam };
            for k in 0..WIN_H {
                if (0..WIN_W * 8).any(|px| screen_bit(m, WIN_COL * 8 + px, WIN_TOP + k) != map_bit(m, cam_px + px, k)) {
                    bad.push(format!("{}: line {k} wrong (cam {cam_px})", NAMES[mode]));
                }
            }
        }
        5 | 6 => {
            let cam = word(sym("cam_y")) as usize;
            for k in 0..WIN_H {
                let w = (cam + k) & 255;
                let row = w >> 3;
                for i in 0..WIN_W {
                    let tile = m.peek(MAP + ((row * 32 + i) & 4095) as u16);
                    let want = m.peek(GLY + ((w & 7) * 256) as u16 + tile as u16);
                    if m.peek(line_addr(WIN_TOP + k) + (WIN_COL + i) as u16) != want {
                        bad.push(format!("{}: line {k} col {i} wrong (cam {cam})", NAMES[mode]));
                        break;
                    }
                }
            }
        }
        _ => {
            let cam = word(sym("cam_x")) as usize;
            let (ring, sz) = if mode == 7 { (0xC000u16, 32usize) } else { (0xC000, 64) }; // 8, 9: doubled
            let layers: [(usize, usize, usize); 3] = [(16, 2, 0), (24, 1, 4 * 16 * sz), (24, 0, 4 * 40 * sz)];
            let mut y = STRIP_TOP;
            for (lines, rate, base) in layers {
                let x = cam >> rate;
                for j in 0..lines {
                    let line = ring + (base + j * sz) as u16;
                    let pat = |px: usize| (m.peek(line + ((px & 255) >> 3) as u16) >> (7 - (px & 7))) & 1;
                    if (0..256).any(|sx| screen_bit(m, sx, y) != pat(x + sx)) {
                        bad.push(format!("{}: line {y} wrong (x {x})", NAMES[mode]));
                    }
                    y += 1;
                }
            }
        }
    }
    bad.truncate(6);
    bad
}

struct Stats {
    costs: Vec<u32>,
    ends: Vec<u32>,
}

fn run(model: zx::Model) -> (Vec<Stats>, Vec<String>) {
    let src = std::fs::read_to_string(games_dir().join("scrolltest/spike.asm")).unwrap();
    let a = z80_asm::assemble(&src).unwrap_or_else(|e| panic!("{e:?}"));
    let sym = |n: &str| a.symbol(n).unwrap_or_else(|| panic!("no symbol {n}"));
    let mut m = kit_support::start_machine(&a, model, "next_mode");
    let (call, back, shown, done) = (sym("spike_call"), sym("spike_back"), sym("spike_shown"), sym("spike_done"));
    m.set_breakpoints(&[call, back, shown, done]);
    let len = model.frame_tstates() as u64;
    let mut stats: Vec<Stats> = (0..NAMES.len()).map(|_| Stats { costs: vec![], ends: vec![] }).collect();
    let mut bad = Vec::new();
    let mut start = None;
    for _ in 0..4000 {
        if !m.run_frame().breakpoint {
            continue;
        }
        let pc = m.cpu().pc;
        let now = m.frame_count() * len + m.frame_tstate() as u64;
        let mode = m.peek(sym("mode_no")) as usize;
        if pc == call {
            start = Some(now);
        } else if pc == back {
            let s = start.take().expect("spike_back without spike_call");
            stats[mode].costs.push((now - s) as u32);
            stats[mode].ends.push(m.frame_tstate());
        } else if pc == shown {
            bad.extend(check(&m, mode, &sym));
            let dir = harness::shots_dir();
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join(format!("scrolling-spike-{}-{}.png", NAMES[mode], model.id())), harness::png(&m, 2)).unwrap();
        } else if pc == done {
            break;
        }
    }
    if m.cpu().pc != done {
        let counts: Vec<usize> = stats.iter().map(|s| s.costs.len()).collect();
        panic!("{model:?}: the spike did not finish: pc {:04X}, mode {}, updates {counts:?}", m.cpu().pc, m.peek(sym("mode_no")));
    }
    (stats, bad)
}

/// The same routines on a flat (uncontended) Z80: each mode's set-up, then
/// STEPS updates timed; the median update.
fn flat() -> Vec<u64> {
    use zx::z80::Z80;
    let src = std::fs::read_to_string(games_dir().join("scrolltest/spike.asm")).unwrap();
    let a = z80_asm::assemble(&src).unwrap_or_else(|e| panic!("{e:?}"));
    let sym = |n: &str| a.symbol(n).unwrap_or_else(|| panic!("no symbol {n}"));
    let mut mem = vec![0u8; 65536];
    for (at, bytes) in &a.chunks {
        mem[*at as usize..*at as usize + bytes.len()].copy_from_slice(bytes);
    }
    let mut bus = kit_support::Flat::new(mem);
    let mut cpu = Z80::new();
    let call = |cpu: &mut Z80, bus: &mut kit_support::Flat, at: u16| -> u64 {
        // the program's stack, a return to $0008
        cpu.sp = 0xBEFE;
        bus.mem[0xBEFE] = 8;
        bus.mem[0xBEFF] = 0;
        cpu.pc = at;
        let t0 = bus.t;
        while cpu.pc != 8 {
            cpu.step(bus);
            assert!(bus.t - t0 < 50_000_000, "{at:04X} runs away");
        }
        bus.t - t0
    };
    bus.mem[sym("seed") as usize] = 0x3B;
    bus.mem[sym("seed") as usize + 1] = 0x9C;
    for r in ["mk_linetab", "mk_glyphs", "mk_shifts", "mk_map"] {
        call(&mut cpu, &mut bus, sym(r));
    }
    let modes = sym("modes");
    (0..NAMES.len())
        .map(|i| {
            let w = |o: u16| bus.mem[(modes + o) as usize] as u16 | (bus.mem[(modes + o + 1) as usize] as u16) << 8;
            let (init, step) = (w(i as u16 * 4), w(i as u16 * 4 + 2));
            call(&mut cpu, &mut bus, init);
            let mut c: Vec<u64> = (0..40).map(|_| call(&mut cpu, &mut bus, step)).collect();
            c.sort();
            c[c.len() / 2]
        })
        .collect()
}

#[test]
fn spike_modes_measured() {
    let mut report = String::from(
        "K6 scrolling spike (games/scrolltest/spike.asm): T-states an update, contention included\n\
         window 24x16 cells (3,072 bytes, lines 32-159), strip 32x8 cells (2,048 bytes, lines 128-191)\n\
         'end' = the T-state in the frame the update finished (the update starts right after the interrupt)\n\n",
    );
    let mut all_bad = Vec::new();
    let flat = flat();
    report += "flat Z80 (uncontended), median update:\n";
    for (i, t) in flat.iter().enumerate() {
        let bytes = if i >= 7 { 2048.0 } else { 3072.0 };
        report += &format!("{:<10} {:>8} {:>6.1} T/byte\n", NAMES[i], t, *t as f64 / bytes);
    }
    report += "\n";
    for model in [zx::Model::Spectrum48k, zx::Model::Spectrum128k] {
        let (stats, bad) = run(model);
        all_bad.extend(bad.into_iter().map(|b| format!("{model:?} {b}")));
        report += &format!("{model:?} (frame {} T)\n{:<10} {:>8} {:>8} {:>8} {:>8} {:>10}\n", model.frame_tstates(), "mode", "min", "median", "max", "T/byte", "end (max)");
        for (i, s) in stats.iter().enumerate() {
            let mut c = s.costs.clone();
            c.sort();
            assert!(!c.is_empty(), "{}: no updates timed", NAMES[i]);
            let bytes = if i >= 7 { 2048.0 } else { 3072.0 };
            report += &format!(
                "{:<10} {:>8} {:>8} {:>8} {:>8.1} {:>10}\n",
                NAMES[i],
                c[0],
                c[c.len() / 2],
                c[c.len() - 1],
                c[c.len() / 2] as f64 / bytes,
                s.ends.iter().max().unwrap()
            );
        }
        report += "\n";
    }
    eprintln!("{report}");
    let dir = harness::shots_dir();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("scrolling-spike.txt"), &report).unwrap();
    assert!(all_bad.is_empty(), "pictures wrong:\n{}", all_bad.join("\n"));
}
