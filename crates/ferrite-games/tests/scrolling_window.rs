//! K6's full-window test (games/scrolltest/window.asm, docs/kit/SCROLLING.md):
//! the scroll module's modes on the emulated 48K and 128K, contention
//! included. Every scl_draw is timed and its picture checked against the
//! model (ferrite_games::scrolling::LayerDef); on the 48K every frame the
//! beam drew is checked for tears (each layer shows one position from
//! its top line to its bottom); the updates keep their rate (no
//! overruns). A 48K with a turbo CPU (4x) must be noticed by scl_guard
//! and still draw right. Writes `scrolling-window.txt` and a PNG per mode to
//! `harness::shots_dir()`.

use ferrite_games::scrolling::{self, LayerDef};
use ferrite_games::{harness, kit_support};

const NAMES: [&str; 7] = ["fine 24x16", "char 24x16", "vertical 24x16", "strip 32x8", "strip 32x5", "band 3 layers", "strip 32x5 (32-byte)"];

struct Mode {
    costs: Vec<u32>,
    ends: Vec<u32>,
    overruns: u16,
    frames: u64,
    updates: usize,
    rate: u8,
}

fn layers(m: &zx::Machine, sym: &dyn Fn(&str) -> u16, mode: usize) -> Vec<LayerDef> {
    let rec = sym("win_modes") + mode as u16 * 8;
    let n = m.peek(rec + 4);
    let defs = harness::word(m, rec + 6);
    (0..n).map(|i| LayerDef::read(&|a| m.peek(a), defs + i as u16 * 16)).collect()
}

/// Which of `cams` each line of layer d shows in the framebuffer (None:
/// none of them).
fn shown(m: &zx::Machine, d: &LayerDef, cams: &[u16]) -> Vec<Option<u16>> {
    let fb = m.framebuffer();
    let (w, _) = m.framebuffer_size();
    let peek = |a: u16| m.peek(a);
    (0..d.lines as usize)
        .map(|k| {
            let y = zx::PAPER_Y + d.top as usize + k;
            let got: Vec<u8> = (0..d.cols as usize)
                .map(|j| {
                    (0..8).fold(0u8, |a, b| {
                        let x = zx::PAPER_X + (d.col as usize + j) * 8 + b;
                        a << 1 | (fb[y * w + x] & 0xFFFFFF != 0) as u8
                    })
                })
                .collect();
            cams.iter().rev().copied().find(|&c| d.line(&peek, c, k) == got)
        })
        .collect()
}

fn run(model: zx::Model, turbo: u32, modes: usize, report: &mut String) -> Vec<String> {
    let a = kit_support::assemble(&scrolling::window_program(model));
    let sym = |n: &str| a.symbol(n).unwrap_or_else(|| panic!("no symbol {n}"));
    let mut m = kit_support::start_machine(&a, model, "next_mode");
    m.set_cpu_speed(turbo);
    let (call, back, done) = (sym("win_call"), sym("win_back"), sym("win_done"));
    m.set_breakpoints(&[call, back, done]);
    let len = model.frame_tstates() as u64 * turbo as u64;
    let kv = sym("KIT_VARS");
    let mut stats: Vec<Mode> = (0..NAMES.len()).map(|_| Mode { costs: vec![], ends: vec![], overruns: 0, frames: 0, updates: 0, rate: 0 }).collect();
    let mut bad = Vec::new();
    let mut start = None;
    let mut cams: Vec<u16> = Vec::new();
    let mut cur = usize::MAX;
    let mut tears = 0;
    for _ in 0..20000 {
        let r = m.run_frame();
        let mode = m.peek(sym("win_mode")) as usize;
        if mode >= modes {
            break;
        }
        if mode != cur {
            cur = mode;
            cams.clear();
            stats[mode].overruns = harness::word(&m, kv + 3);
        }
        if !r.breakpoint {
            stats[mode].frames += 1;
            // a frame the beam drew: each layer one position, top to bottom
            if model == zx::Model::Spectrum48k && turbo == 1 && cams.len() > 1 {
                // (the camera of a draw not yet at win_back counts too)
                let mut cands = cams.clone();
                cands.push(harness::word(&m, sym("win_cam")));
                for d in layers(&m, &sym, mode) {
                    let s = shown(&m, &d, &cands);
                    let first = s[0];
                    if first.is_none() || s.iter().any(|&p| p != first) {
                        tears += 1;
                        if bad.len() < 6 {
                            let lines: Vec<String> = s.iter().enumerate().filter(|(_, p)| **p != first).take(4).map(|(k, p)| format!("line {k}: {p:?}")).collect();
                            bad.push(format!("{model:?} {}: torn frame: top {first:?}, {}", NAMES[mode], lines.join(", ")));
                        }
                    }
                }
            }
            continue;
        }
        let pc = m.cpu().pc;
        let now = m.frame_count() * len + m.frame_tstate() as u64;
        if pc == call {
            start = Some(now);
        } else if pc == back {
            let s = start.take().expect("win_back without win_call");
            stats[mode].costs.push(((now - s) / turbo as u64) as u32);
            stats[mode].ends.push(m.frame_tstate() / turbo);
            stats[mode].updates += 1;
            stats[mode].rate = m.peek(sym("fr_rate"));
            let cam = harness::word(&m, sym("win_cam"));
            cams.push(cam);
            let hi: u16 = if m.peek(kv + 13) == 0xC0 { 0x8000 } else { 0 };
            let peek = |a: u16| m.peek(a);
            for d in layers(&m, &sym, mode) {
                for k in 0..d.lines as usize {
                    let at = scrolling::line_addr(d.top as usize + k) + hi + d.col as u16;
                    let got: Vec<u8> = (0..d.cols as u16).map(|j| m.peek(at + j)).collect();
                    if got != d.line(&peek, cam, k) {
                        if bad.len() < 12 {
                            bad.push(format!("{model:?} x{turbo} {}: update {} line {k} wrong (cam {cam})", NAMES[mode], stats[mode].updates));
                        }
                        break;
                    }
                }
            }
            if stats[mode].updates == 40 {
                let dir = harness::shots_dir();
                std::fs::create_dir_all(&dir).unwrap();
                let name = NAMES[mode].replace([' ', '(', ')', '-'], "");
                std::fs::write(dir.join(format!("scrolling-window-{name}-{}{}.png", model.id(), if turbo > 1 { "-turbo" } else { "" })), harness::png(&m, 2)).unwrap();
            }
        } else if pc == done {
            break;
        }
    }
    let turbo_flag = m.peek(sym("scl_turbo"));
    let spins = harness::word(&m, sym("scl_spins"));
    *report += &format!(
        "{model:?}{} (frame {} T; scl_guard: {spins} spins, turbo {turbo_flag})\n{:<22} {:>4} {:>8} {:>8} {:>8} {:>8} {:>9}\n",
        if turbo > 1 { format!(" turbo x{turbo}") } else { String::new() },
        model.frame_tstates(),
        "mode",
        "fps",
        "min",
        "median",
        "max",
        "end max",
        "overruns"
    );
    assert_eq!(turbo_flag, (turbo > 1) as u8, "{model:?} x{turbo}: scl_guard ({spins} spins)");
    for (i, s) in stats.iter().enumerate().take(modes) {
        let mut c = s.costs.clone();
        c.sort();
        assert!(c.len() >= 50, "{model:?} {}: {} updates", NAMES[i], c.len());
        let over_after = if i + 1 < modes { stats[i + 1].overruns } else { harness::word(&m, kv + 3) };
        // (the first update of a mode waits for its first frame: one late
        // update at most, when the mode's first draw composes everything)
        let overruns = over_after.wrapping_sub(s.overruns);
        *report += &format!(
            "{:<22} {:>4.1} {:>8} {:>8} {:>8} {:>8} {:>9}\n",
            NAMES[i],
            50.0 / s.rate as f64,
            c[0],
            c[c.len() / 2],
            c[c.len() - 1],
            s.ends.iter().max().unwrap(),
            overruns
        );
        if turbo == 1 && overruns > 1 {
            bad.push(format!("{model:?} {}: {overruns} overruns", NAMES[i]));
        }
    }
    *report += &format!("tears seen: {tears}\n\n");
    bad
}

#[test]
fn full_window_modes_on_the_machines() {
    let mut report = String::from(
        "K6 full-window test (games/scrolltest/window.asm on scroll.asm): T-states of each scl_draw, contention included\n\
         'end max' = the latest T-state in the frame a draw finished\n\n",
    );
    let mut bad = Vec::new();
    bad.extend(run(zx::Model::Spectrum48k, 1, NAMES.len(), &mut report));
    bad.extend(run(zx::Model::Spectrum128k, 1, NAMES.len(), &mut report));
    bad.extend(run(zx::Model::Spectrum48k, 4, 2, &mut report));
    eprintln!("{report}");
    let dir = harness::shots_dir();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("scrolling-window.txt"), &report).unwrap();
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}
