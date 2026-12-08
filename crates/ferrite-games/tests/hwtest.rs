//! The hardware test tape (games/hwtest, docs/studio/HWTEST.md) headless
//! on every model (and the 48K / 128K with late ULA timings, the 48K as
//! an Issue 2), loaded through the real signal as on real hardware (the
//! fast-load trap is checked against it in `tzx_and_wav_give_the_same`):
//! every test passes or is skipped where the model lacks the
//! feature, the result screen (golden PNGs in games/hwtest/tests/) and
//! the summary codes (games/hwtest/tests/codes.txt, which README.md
//! quotes) stay the same, and two runs give identical results.
//!
//! It also checks the tape's cycle accounting with breakpoints: every
//! sample of a sweep starts its measuring ISR at the T-state the tape
//! measured (`r_e`), the floating bus INs and the contended reads run at
//! the T-states planned, and fr_page is entered 296 down to 41 T before
//! the interrupt (about) in the paging test.
//!
//! `FERRITE_UPDATE_SNAPSHOTS=1` rewrites the golden screenshots and
//! codes; every run also writes the screenshots to `harness::shots_dir()`.
//! `FERRITE_BLESS=1` rewrites games/hwtest/hwtest.tap / .tzx (the copies
//! for real machines) and build/ from the sources.
//!
//! S2.1: `attached_hardware` and `turbo_cpu` run it with the add-ons
//! Ferrite emulates (the AY on a 48K, TurboSound, ULAplus, the Kempston
//! mouse, a DivMMC) and a turbo CPU, and check the attached-hardware line
//! and that nothing above it changes; `existing_codes_unchanged` keeps
//! the summary codes byte-for-byte.

use ferrite_games::harness::{png, screen_text, shots_dir};
use ferrite_games::{games_dir, hwtest};
use zx::{Machine, Model};

fn build() -> zx_pack::BuildOutput {
    let p = hwtest::project();
    let m = p.manifest().unwrap();
    p.build(&m).unwrap_or_else(|e| panic!("{e}")).output
}

fn sym(out: &zx_pack::BuildOutput, n: &str) -> u16 {
    out.symbols.iter().find(|(s, _)| s == n).unwrap_or_else(|| panic!("no symbol {n}")).1
}

/// A model and the ULA variants Ferrite emulates.
#[derive(Clone, Copy)]
struct Config {
    model: Model,
    late: bool,
    issue2: bool,
}

impl Config {
    fn name(&self) -> String {
        format!("{}{}{}", self.model.id(), if self.late { "-late" } else { "" }, if self.issue2 { "-issue2" } else { "" })
    }
}

fn configs() -> Vec<Config> {
    let mut v: Vec<Config> = Model::ALL.iter().map(|&model| Config { model, late: false, issue2: false }).collect();
    v.push(Config { model: Model::Spectrum48k, late: true, issue2: false });
    v.push(Config { model: Model::Spectrum48k, late: false, issue2: true });
    v.push(Config { model: Model::Spectrum128k, late: true, issue2: false });
    v
}

/// Hardware attached for a run (S2.1): the AY on a 48K, TurboSound,
/// ULAplus, the Kempston mouse, a DivMMC (attached when the program
/// starts, as a test firmware with no automap code to run: the tape
/// fetches nothing below $4000), and the CPU's speed from then on.
#[derive(Clone, Copy, Debug)]
struct Attach {
    ay48: bool,
    turbosound: bool,
    ulaplus: bool,
    mouse: bool,
    divmmc: bool,
    cpu: u32,
}

const NOTHING: Attach = Attach { ay48: false, turbosound: false, ulaplus: false, mouse: false, divmmc: false, cpu: 1 };

impl Attach {
    fn name(&self) -> String {
        let mut v = Vec::new();
        for (on, n) in [(self.ay48, "ay48"), (self.turbosound, "turbosound"), (self.ulaplus, "ulaplus"), (self.mouse, "mouse"), (self.divmmc, "divmmc")] {
            if on {
                v.push(n.to_string());
            }
        }
        if self.cpu != 1 {
            v.push(format!("{}x", self.cpu));
        }
        if v.is_empty() { "nothing".into() } else { v.join("+") }
    }

    /// The line the tape should show.
    fn code(&self, model: Model) -> String {
        let own_ay = !matches!(model, Model::Spectrum48k | Model::Spectrum16k | Model::TimexTc2048);
        let ay = (own_ay || self.ay48 || self.turbosound) as u8 + self.turbosound as u8;
        let a = hwtest::Attached { ay, ulaplus: self.ulaplus, divmmc: self.divmmc, mouse: self.mouse, cpu: self.cpu as u8 };
        format!("HW {}", a.code())
    }
}

/// One run: the result screen, its text, the summary code and the
/// T-states at which the breakpoints were hit.
struct Run {
    m: Machine,
    text: Vec<String>,
    code: String,
    /// The attached-hardware line (S2.1).
    hw: String,
    frames: usize,
    misr: Vec<u32>,
    page: Vec<u32>,
    ins: Vec<u32>,
    rds: Vec<u32>,
}

/// `trap`: the ROM loader's fast-load trap (else the ROM reads the real
/// signal, with edge acceleration).
fn run(out: &zx_pack::BuildOutput, c: Config, file: &str, trap: bool) -> Run {
    run_with(out, c, file, trap, NOTHING)
}

fn run_with(out: &zx_pack::BuildOutput, c: Config, file: &str, trap: bool, hw: Attach) -> Run {
    // A WAV loads in real time (the ROM's loader reading every edge).
    let real_time = file.ends_with(".wav");
    let mut m = Machine::new(c.model);
    m.set_options(zx::Options {
        tape_sound: false,
        late_timings: c.late,
        issue2: c.issue2,
        tape_fast_load: trap && !real_time,
        tape_accelerate: !real_time,
        ay_on_48k: hw.ay48,
        turbosound: hw.turbosound,
        ulaplus: hw.ulaplus,
        kempston_mouse: hw.mouse,
        ..Default::default()
    });
    m.load_file(file, out.file(file).unwrap()).unwrap();
    let bps = [sym(out, "misr"), sym(out, "act_pg.pg"), sym(out, "dbg_in"), sym(out, "dbg_rd"), sym(out, "start")];
    m.set_breakpoints(&bps);
    let mut hits: [Vec<u32>; 5] = Default::default();
    let mut frames = 0;
    let mut done = None;
    while frames < 8000 && done.is_none_or(|d| frames < d + 60) {
        while m.run_frame().breakpoint {
            let i = bps.iter().position(|&b| b == m.cpu().pc).unwrap();
            hits[i].push(m.frame_tstate());
            if i == 4 && hits[4].len() == 1 {
                // The program starts: plug in the DivMMC (attaching
                // power-cycles: the state is put back), set the speed.
                if hw.divmmc {
                    let state = m.save_state();
                    let mut fw = vec![0xFF; 0x2000];
                    fw[..16].copy_from_slice(b"FERRITE S2.1 FW!");
                    m.attach_divmmc(fw, 128).unwrap();
                    m.load_state(&state).unwrap();
                    m.set_breakpoints(&bps);
                }
                m.set_cpu_speed(hw.cpu);
            }
            m.step_instruction();
        }
        frames += 1;
        // The attached-hardware line comes last (16K: the loader's
        // message).
        if done.is_none() && (screen_text(&m).iter().any(|l| l.starts_with("HW ")) || (c.model == Model::Spectrum16k && frames > 600)) {
            done = Some(frames);
        }
    }
    m.set_breakpoints(&[]);
    let text = screen_text(&m);
    let code = if c.model == Model::Spectrum16k {
        "16K-needs-48K".to_string()
    } else {
        text.iter().find(|l| l.starts_with("CODE ")).map(|l| l[5..].trim().to_string()).unwrap_or_default()
    };
    let hw = text.iter().find(|l| l.starts_with("HW ")).map(|l| l.trim().to_string()).unwrap_or_default();
    let [misr, page, ins, rds, _] = hits;
    Run { m, text, code, hw, frames: done.unwrap_or(frames), misr, page, ins, rds }
}

fn peek_sym(r: &Run, out: &zx_pack::BuildOutput, n: &str) -> u8 {
    r.m.peek(sym(out, n))
}

/// The cycle accounting: misr starts every sample of a sweep (after the
/// first, which sets the phase) at T r_e; the actions at their T-states.
fn check_timing(out: &zx_pack::BuildOutput, c: Config, r: &Run) {
    let what = c.name();
    let e = peek_sym(r, out, "r_e") as u32;
    let model = peek_sym(r, out, "r_model");
    let fb = model <= 2; // 48K, 128K, +2A: the floating bus test runs
    let paged = model != 0 && model != 4;
    let mut sweeps: Vec<usize> = if fb { vec![81, 25, 111] } else { vec![81, 111] };
    if paged {
        sweeps.extend([129, 129]);
    }
    let total: usize = sweeps.iter().sum();
    assert!(r.misr.len() > total, "{what}: {} samples, expected {total} and the beam race", r.misr.len());
    let mut i = 0;
    for n in &sweeps {
        // (The Pentagon has no contention to lock each sweep to the
        // same phase: constant within a sweep.)
        let s = &r.misr[i + 1..i + n];
        let want = if c.model == Model::Pentagon128 { s[0] } else { e };
        assert!(s.iter().all(|&t| t == want), "{what}: misr at {:?} in a sweep, r_e {e}", s);
        i += n;
    }
    // The beam race repeats one sample: the same T-state every frame
    // (r_e on the machines whose contention locks the phase).
    let beam = &r.misr[total + 1..];
    assert!(!beam.is_empty() && beam.iter().all(|&t| t == beam[0]), "{what}: the beam race's misr at {beam:?}");
    if c.model != Model::Pentagon128 {
        assert_eq!(beam[0], e, "{what}: the beam race's misr");
    }
    // The floating bus INs at FBX-6 .. FBX+17 (planned with r_e).
    let p = sym(out, "mparams") + 32 * model as u16;
    let word = |a: u16| r.m.peek(a) as u32 | (r.m.peek(a + 1) as u32) << 8;
    if fb {
        let fbx = word(p + 8);
        let want: Vec<u32> = (0..24).map(|k| fbx - 6 + k).collect();
        assert_eq!(&r.ins[1..], &want[..], "{what}: the floating bus INs");
    } else {
        assert!(r.ins.is_empty(), "{what}: no floating bus test");
    }
    // The reads: the control's LD A,(HL) at cs-4 (its read at cs), then
    // $4000's at cs-5+p, 10 each.
    let cs = word(p + 6);
    let mut want = vec![cs - 4; 10];
    for k in 0..10 {
        want.extend(std::iter::repeat_n(cs - 5 + k, 10));
    }
    // (On the Pentagon each sweep has its own phase: the same, shifted.)
    let shift = if c.model == Model::Pentagon128 { r.rds[1] as i64 - want[0] as i64 } else { 0 };
    let got: Vec<u32> = r.rds[1..].iter().map(|&t| (t as i64 - shift) as u32).collect();
    assert!(shift.abs() <= 3, "{what}: reads shifted by {shift}");
    assert_eq!(got, want, "{what}: the contention test's reads");
    // fr_page entered 296 down to 41 T before the interrupt, one T-state
    // apart (two sweeps of 128 after their first sample); on the
    // Pentagon one T-state apart from wherever its phase put them.
    let fl = c.model.frame_tstates();
    if !paged {
        assert!(r.page.is_empty(), "{what}: no paging test");
    } else {
        assert_eq!(r.page.len(), 258, "{what}: fr_page entries");
        let got: Vec<u32> = r.page[1..129].iter().chain(&r.page[130..]).copied().collect();
        if c.model == Model::Pentagon128 {
            // No contention to lock the phase: the interrupt's place in
            // act_pg moves the next sample by up to 3 T.
            let (lo, hi) = (*got.iter().min().unwrap(), *got.iter().max().unwrap());
            assert!(lo >= fl - 300 && hi <= fl - 36, "{what}: fr_page entered from T {lo} to {hi} (frame {fl})");
        } else {
            let want: Vec<u32> = (0..256).map(|k| fl - 296 + k).collect();
            assert_eq!(got, want, "{what}: fr_page entered at (frame {fl})");
        }
    }
    // The measured values are Ferrite's own timings.
    let rfl = peek_sym(r, out, "r_fl") as u32 | (r.m.peek(sym(out, "r_fl") + 1) as u32) << 8 | (r.m.peek(sym(out, "r_fl") + 2) as u32) << 16;
    assert_eq!(rfl, fl, "{what}: frame length");
}

#[test]
fn every_model() {
    let out = build();
    assert!(sym(&out, "prog_end") <= sym(&out, "GX_TAB"), "the program overlaps the Kit's tables");
    let update = std::env::var_os("FERRITE_UPDATE_SNAPSHOTS").is_some();
    let dir = games_dir().join("hwtest/tests");
    std::fs::create_dir_all(shots_dir()).unwrap();
    let mut codes = String::new();
    let mut report = String::new();
    for c in configs() {
        let what = c.name();
        // Loaded through the real signal, the path real hardware takes: the
        // trap returns within an EAR sample (some ±30 T) of where the ROM
        // would, and the Pentagon's INT-to-ISR latency (no contention to
        // lock the phase) shows that (T 32 trapped, T 29 for real).
        let r = run(&out, c, "hwtest.tap", false);
        report += &format!("== {what}: {} ({} frames to the summary)\n{}\n", r.code, r.frames, r.text.join("\n"));
        codes += &format!("{what:<16} {}\n", r.code);
        if c.model == Model::Spectrum16k {
            let t = r.text.join("\n");
            assert!(t.contains("This program needs 48K") && t.contains("STOP statement"), "16K:\n{t}");
        } else {
            // Every test passes, or is skipped where the model lacks it:
            // the floating bus (Pentagon, TC2048), paging (48K, TC2048).
            let letters: String = r.code.split('-').nth(1).unwrap_or("").to_string();
            let want = match c.model {
                Model::Spectrum48k => "PPPPPPS",
                Model::TimexTc2048 => "PPSPPPS",
                Model::Pentagon128 => "PPSPPPP",
                _ => "PPPPPPP",
            };
            assert_eq!(letters, want, "{what}: {}\n{}", r.code, r.text.join("\n"));
            let variant = |row: &str| r.text.iter().find(|l| l.starts_with(row)).cloned().unwrap_or_default();
            if c.late {
                assert!(variant("FBUS").ends_with("late") && variant("CONT").ends_with("late"), "{what}: late timings not named");
            }
            if c.issue2 {
                assert!(variant("EAR").contains("issue 2 0111"), "{what}: {}", variant("EAR"));
            }
            check_timing(&out, c, &r);
            // Nothing attached: the model's own AY only, 3.5 MHz.
            assert_eq!(r.hw, NOTHING.code(c.model), "{what}: the attached-hardware line");
        }
        // The same again: identical.
        let again = run(&out, c, "hwtest.tap", false);
        let shot = png(&r.m, 2);
        assert!(again.code == r.code && again.text == r.text && png(&again.m, 2) == shot, "{what}: a second run differs");
        std::fs::write(shots_dir().join(format!("hwtest-{what}.png")), &shot).unwrap();
        let golden = dir.join(format!("golden-{what}.png"));
        if update || !golden.exists() {
            std::fs::write(&golden, &shot).unwrap();
        }
        assert!(std::fs::read(&golden).unwrap() == shot, "{what}: the screen differs from {}", golden.display());
    }
    std::fs::write(shots_dir().join("hwtest-report.txt"), &report).unwrap();
    let path = dir.join("codes.txt");
    if update || !path.exists() {
        std::fs::write(&path, &codes).unwrap();
    }
    assert_eq!(std::fs::read_to_string(&path).unwrap(), codes, "the summary codes differ from {}", path.display());
}

/// The .tzx, and the .wav loaded in real time, give the same result as
/// the .tap (48K, 128K).
#[test]
fn tzx_and_wav_give_the_same() {
    let out = build();
    for model in [Model::Spectrum48k, Model::Spectrum128k] {
        let c = Config { model, late: false, issue2: false };
        let a = run(&out, c, "hwtest.tap", true);
        assert!(!a.code.is_empty());
        for file in ["hwtest.tzx", "hwtest.wav"] {
            let b = run(&out, c, file, true);
            assert!(a.code == b.code && a.text == b.text, "{} {file}: {} / {}", c.name(), a.code, b.code);
            if file.ends_with(".wav") {
                assert!(b.frames > a.frames + 2500, "{}: the .wav took {} frames (the .tap {})", c.name(), b.frames, a.frames);
            }
        }
    }
}

/// The copies for real machines (games/hwtest/hwtest.tap / .tzx) are
/// what the sources build. `FERRITE_BLESS=1` rewrites them.
#[test]
fn release_tapes_match_the_sources() {
    let out = build();
    let dir = games_dir().join("hwtest");
    let bless = std::env::var_os("FERRITE_BLESS").is_some();
    for name in ["hwtest.tap", "hwtest.tzx"] {
        let fresh = out.file(name).unwrap();
        let path = dir.join(name);
        if bless {
            std::fs::write(&path, fresh).unwrap();
        }
        let kept = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        assert!(kept == fresh, "{} differs from a fresh build: FERRITE_BLESS=1 cargo test -p ferrite-games --test hwtest release", path.display());
    }
    // The audio for a real machine's EAR socket is built too.
    let wav = out.file("hwtest.wav").unwrap();
    assert_eq!(&wav[..4], b"RIFF");
    // Blessing also writes the studio's Build output (build/hwtest.wav is
    // the audio README.md points real machines at).
    if bless {
        let b = dir.join("build");
        std::fs::create_dir_all(&b).unwrap();
        for f in &out.files {
            std::fs::write(b.join(&f.name), &f.data).unwrap();
        }
    }
}

/// The summary codes as they were before the attached-hardware line
/// (S2.1): real machines' reports quote them, so they never change.
const CODES_BEFORE_S21: &str = "\
16k              16K-needs-48K
48k              48K-PPPPPPS-93C4
128k             128-PPPPPPP-E8D7
plus2            128-PPPPPPP-E8D7
plus2a           2A3-PPPPPPP-2C8D
plus3            2A3-PPPPPPP-2C8D
pentagon         PEN-PPSPPPP-5726
tc2048           TC2-PPSPPPS-C647
48k-late         48K-PPPPPPS-CE6F
48k-issue2       48K-PPPPPPS-9CA9
128k-late        128-PPPPPPP-13AD
";

/// The existing codes are byte-for-byte what they were (every_model
/// checks the tape against codes.txt).
#[test]
fn existing_codes_unchanged() {
    let path = games_dir().join("hwtest/tests/codes.txt");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), CODES_BEFORE_S21, "{} changed", path.display());
    assert_eq!(hwtest::FERRITE_CODES, CODES_BEFORE_S21);
}

/// S2.1: with each add-on and with all of them (the AY on the 48K,
/// TurboSound, ULAplus, the Kempston mouse, a DivMMC) and with none, on
/// the 48K, 128K, +2A, +3 and Pentagon: the attached-hardware line says
/// what is there (its check digit decodes), and everything above it, the
/// summary code included, is exactly the run without them.
#[test]
fn attached_hardware() {
    let out = build();
    let one = |f: fn(&mut Attach)| {
        let mut a = NOTHING;
        f(&mut a);
        a
    };
    let sets = [
        NOTHING,
        one(|a| a.ay48 = true),
        one(|a| a.turbosound = true),
        one(|a| a.ulaplus = true),
        one(|a| a.mouse = true),
        one(|a| a.divmmc = true),
        Attach { ay48: true, turbosound: true, ulaplus: true, mouse: true, divmmc: true, cpu: 1 },
    ];
    let mut report = String::new();
    for model in [Model::Spectrum48k, Model::Spectrum128k, Model::SpectrumPlus2A, Model::SpectrumPlus3, Model::Pentagon128] {
        let c = Config { model, late: false, issue2: false };
        let plain = run(&out, c, "hwtest.tap", false);
        let want_code = CODES_BEFORE_S21.lines().find(|l| l.split_whitespace().next() == Some(model.id())).unwrap();
        assert_eq!(plain.code, want_code.split_whitespace().nth(1).unwrap(), "{model:?}");
        let above = |r: &Run| -> Vec<String> {
            r.text.iter().enumerate().filter(|(i, _)| ![16, 17, 19].contains(i)).map(|(_, l)| l.clone()).collect()
        };
        for hw in sets {
            let what = format!("{} {}", c.name(), hw.name());
            let r = run_with(&out, c, "hwtest.tap", false, hw);
            report += &format!("{what:<40} CODE {}  {}  {}\n", r.code, r.hw, r.text[17].trim());
            assert_eq!(r.code, plain.code, "{what}: the summary code");
            assert_eq!(above(&r), above(&plain), "{what}: the screen above the new lines");
            assert_eq!(r.hw, hw.code(model), "{what}:\n{}", r.text.join("\n"));
            let a = hwtest::decode_attached(&r.hw).unwrap_or_else(|e| panic!("{what}: {e}"));
            assert_eq!(format!("HW {}", a.code()), r.hw);
            assert!(r.text[17].starts_with("CPU   3.5 MHz"), "{what}: {}", r.text[17]);
            let words = r.text[16].split_whitespace().collect::<Vec<_>>().join(" ");
            let yn = |b: bool| if b { "yes" } else { "no" };
            let want = format!("AY {} ULA+ {} DIV {} MOUSE {}", a.ay, yn(hw.ulaplus), yn(hw.divmmc), yn(hw.mouse));
            assert_eq!(words, want, "{what}");
            assert_eq!(r.m.has_divmmc(), hw.divmmc, "{what}");
        }
    }
    std::fs::write(shots_dir().join("hwtest-attached.txt"), &report).unwrap();
}

/// S2.1: a turbo CPU (Ferrite's CPU speed, set when the program starts,
/// as a turbo board would run it) shows in the attached-hardware line:
/// 2 and 4 times 3.5 MHz on the 48K and the 128K. (The timing tests above
/// it measure nothing of the Spectrum's at that speed.)
#[test]
fn turbo_cpu() {
    let out = build();
    for model in [Model::Spectrum48k, Model::Spectrum128k] {
        for (cpu, mhz) in [(2, 7.0), (4, 14.0)] {
            let c = Config { model, late: false, issue2: false };
            let hw = Attach { cpu, ..NOTHING };
            let r = run_with(&out, c, "hwtest.tap", false, hw);
            let what = format!("{} {}x", c.name(), cpu);
            assert_eq!(r.hw, hw.code(model), "{what}:\n{}", r.text.join("\n"));
            // (fr_detect may take a turbo 128K for another model: the
            // MHz are then up to 2.5 % off, the multiple is not.)
            let got: f64 = r.text[17].split_whitespace().nth(1).and_then(|v| v.parse().ok()).unwrap_or(0.0);
            assert!((got - mhz).abs() <= mhz * 0.03, "{what}: {}", r.text[17]);
            let d = hwtest::decode(&format!("CODE {}\n{}", r.code, r.hw)).join("\n");
            assert!(d.contains("turbo CPU"), "{what}: {d}");
        }
    }
}
