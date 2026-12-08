//! The *Tricks gallery* (games/tricks, K9): every page on the 48K, 128K,
//! +3 and Pentagon, with the add-ons' hardware off and on (ULAplus, the
//! Kempston mouse, TurboSound, Specdrum), against golden framebuffer
//! hashes (games/tricks/tests/golden.txt; `FERRITE_UPDATE_SNAPSHOTS=1`
//! rewrites it). Screenshots of every page go to `$K9_SHOTS` (if set).
//! Sound is rendered to a buffer and analysed (never played): the
//! TurboSound voices, the drum hits, the 1.75 MHz note table.
//!
//! With `K9_WIP=dir` the Kit files there replace games/kit's.

use std::collections::BTreeMap;
use std::path::PathBuf;

use zx::{Machine, Model, Options};

fn build() -> zx_pack::BuildOutput {
    let mut p = ferrite_games::tricks::project();
    if let Some(w) = std::env::var_os("K9_WIP") {
        for e in std::fs::read_dir(PathBuf::from(w)).unwrap().flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if name.ends_with(".asm") {
                p.generated.insert(format!("../kit/{name}"), std::fs::read(e.path()).unwrap());
            }
        }
    }
    let m = p.manifest().unwrap();
    p.build(&m).unwrap_or_else(|e| panic!("{e}")).output
}

struct G {
    m: Machine,
    syms: BTreeMap<String, u16>,
}

impl G {
    fn sym(&self, n: &str) -> u16 {
        *self.syms.get(n).unwrap_or_else(|| panic!("no symbol {n}"))
    }
    fn page(&mut self, p: u8, frames: usize) {
        let want = self.sym("want");
        self.m.poke(want, p);
        for _ in 0..frames {
            self.m.run_frame();
        }
    }
}

const RATE: f64 = 44_100.0;

fn boot(out: &zx_pack::BuildOutput, model: Model, hw: bool) -> G {
    let mut m = Machine::new(model);
    m.set_options(Options {
        tape_sound: false,
        ulaplus: hw,
        kempston_mouse: hw,
        turbosound: hw,
        specdrum: hw,
        ..Options::default()
    });
    m.set_sample_rate(RATE);
    m.load_file("tricks.tap", out.file("tricks.tap").unwrap()).unwrap();
    let syms: BTreeMap<String, u16> = out.symbols.iter().cloned().collect();
    let main = syms["main"];
    m.set_breakpoints(&[main]);
    for _ in 0..3000 {
        if m.run_frame().breakpoint {
            break;
        }
    }
    m.set_breakpoints(&[]);
    assert_eq!(m.cpu().pc, main, "{model:?}: main not reached");
    let mut g = G { m, syms };
    if hw {
        g.m.mouse(10, -6, 0); // the mouse has moved: detection reads it
    }
    g
}

fn hash(m: &Machine) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    m.framebuffer().hash(&mut h);
    h.finish()
}

const MODELS: [Model; 4] = [Model::Spectrum48k, Model::Spectrum128k, Model::SpectrumPlus3, Model::Pentagon128];
const PAGES: [&str; 7] = ["band", "beeper", "bass", "mouse", "ulaplus", "turbosound", "drums"];

#[test]
fn gallery_pages_on_every_model() {
    let out = build();
    let shots = std::env::var_os("K9_SHOTS").map(PathBuf::from);
    let mut lines = Vec::new();
    for model in MODELS {
        for hw in [false, true] {
            let mut g = boot(&out, model, hw);
            let chips = g.m.peek(g.sym("chips"));
            let have_ay = g.m.peek(g.sym("have_ay"));
            let ms = g.m.peek(g.sym("ms_have"));
            let up = g.m.peek(g.sym("up_have"));
            eprintln!("{model:?} hw {hw}: chips {chips} have_ay {have_ay} mouse {ms} ulaplus {up}");
            assert_eq!(chips, if hw { 2 } else if model == Model::Spectrum48k { 0 } else { 1 }, "{model:?} hw {hw}: AY chips");
            assert_eq!(ms, hw as u8, "{model:?} hw {hw}: mouse");
            assert_eq!(up, hw as u8, "{model:?} hw {hw}: ulaplus");
            for (p, name) in PAGES.iter().enumerate() {
                if p == 6 {
                    g.m.poke(g.sym("dac"), if hw { 2 } else { 0 });
                }
                g.page(p as u8, 40);
                if p == 3 && hw {
                    g.m.mouse(30, 20, 1); // right and down, left button
                    g.page(p as u8, 2);
                }
                match p {
                    0 => assert_eq!(g.m.peek(g.sym("mcon")), 1, "{model:?}: the band races"),
                    4 => assert_eq!(g.m.peek(g.sym("upon")), hw as u8),
                    _ => {}
                }
                lines.push(format!("{} {} {name} {:016X}", model.id(), if hw { "hw" } else { "plain" }, hash(&g.m)));
                if let Some(d) = &shots {
                    std::fs::write(d.join(format!("{}-{}-{}-{name}.png", model.id(), if hw { "hw" } else { "plain" }, p + 1)), ferrite_games::harness::png(&g.m, 2)).unwrap();
                }
            }
        }
    }
    let golden = ferrite_games::games_dir().join("tricks/tests/golden.txt");
    let text = lines.join("\n") + "\n";
    if std::env::var_os("FERRITE_UPDATE_SNAPSHOTS").is_some() || !golden.exists() {
        std::fs::write(&golden, &text).unwrap();
    }
    let want = std::fs::read_to_string(&golden).unwrap();
    let diff: Vec<String> = text.lines().zip(want.lines()).filter(|(a, b)| a != b).map(|(a, b)| format!("{a}  (golden {b})")).collect();
    assert!(diff.is_empty() && text.lines().count() == want.lines().count(), "pictures differ from {}:\n{}", golden.display(), diff.join("\n"));
}

/// A turbo CPU: the band's page falls back to the plain colours.
#[test]
fn gallery_band_falls_back_at_7_and_14_mhz() {
    let out = build();
    for turbo in [2u32, 4] {
        let mut g = boot(&out, Model::Spectrum48k, false);
        g.m.set_cpu_speed(turbo);
        g.page(1, 5);
        g.page(0, 10);
        assert_eq!(g.m.peek(g.sym("mcon")), 0, "x{turbo}");
    }
}

/// The audio of `frames` frames (mono, the left channel).
fn audio(g: &mut G, frames: usize) -> Vec<f32> {
    let mut out = Vec::new();
    let mut buf = Vec::new();
    for _ in 0..frames {
        g.m.run_frame();
        buf.clear();
        g.m.take_audio(&mut buf);
        out.extend(buf.iter().step_by(2));
    }
    out
}

/// The audio of `frames` frames as mono (left + right: the AY's channel C
/// is on the right in ABC stereo).
fn audio_mono(g: &mut G, frames: usize) -> Vec<f32> {
    let mut out = Vec::new();
    let mut buf = Vec::new();
    for _ in 0..frames {
        g.m.run_frame();
        buf.clear();
        g.m.take_audio(&mut buf);
        out.extend(buf.chunks(2).map(|c| 0.5 * (c[0] + c[1])));
    }
    out
}

/// Goertzel power at `f` Hz (normalised by length).
fn power(x: &[f32], f: f64) -> f64 {
    let w = 2.0 * std::f64::consts::PI * f / RATE;
    let c = 2.0 * w.cos();
    let (mut s1, mut s2) = (0.0f64, 0.0f64);
    let mean = x.iter().map(|&v| v as f64).sum::<f64>() / x.len() as f64;
    for &v in x {
        let s = v as f64 - mean + c * s1 - s2;
        s2 = s1;
        s1 = s;
    }
    (s1 * s1 + s2 * s2 - c * s1 * s2) / (x.len() as f64).powi(2)
}

/// TurboSound: voice F's bells (B7, 3,951 Hz, and G7) sound only with
/// the second AY; voice A's melody (C5 .. A5) with one AY too.
#[test]
fn turbosound_six_voices_or_three() {
    let out = build();
    let f = |n: f64| 440.0 * 2f64.powf((n - 45.0) / 12.0);
    let mut res = Vec::new();
    for (model, hw) in [(Model::Spectrum128k, true), (Model::Spectrum128k, false), (Model::Spectrum48k, true), (Model::Pentagon128, true)] {
        let mut g = boot(&out, model, hw);
        g.page(5, 10);
        let x = audio(&mut g, 200);
        let band = |hz: f64| (-24..=24).map(|k| power(&x, hz + k as f64 * 0.5)).fold(0.0, f64::max);
        let bells = band(f(83.0)) + band(f(79.0));
        let lead = band(f(48.0)) + band(f(52.0));
        res.push((model, hw, bells, lead));
        eprintln!("{model:?} TurboSound {hw}: bells {bells:.3e}, melody {lead:.3e}");
        assert!(lead > 1e-6, "{model:?}: the melody plays");
    }
    assert!(res[0].2 > 5.0 * res[1].2, "six voices with TurboSound, three without: {res:?}");
    assert!(res[2].2 > 5.0 * res[1].2 && res[3].2 > 5.0 * res[1].2, "{res:?}");
}

/// Drum hits: bursts of sound on the page's beat, on a Specdrum, on the
/// AY (no DAC chosen) and on the beeper (no AY).
#[test]
fn drum_hits_on_each_device() {
    let out = build();
    for (model, hw, dac, dev) in [(Model::Spectrum48k, true, 2u8, 2u8), (Model::Spectrum128k, false, 0, 1), (Model::Spectrum48k, false, 0, 0)] {
        let mut g = boot(&out, model, hw);
        g.m.poke(g.sym("dac"), dac);
        g.page(6, 1);
        let x = audio_mono(&mut g, 250);
        assert_eq!(g.m.peek(g.sym("dr_dev")), dev);
        // RMS a 10 ms window, the hits as rises over a threshold (from
        // 500 ms: the page change's own blips before)
        let win = (RATE / 100.0) as usize;
        let rms: Vec<f64> = x.chunks(win).skip(50).map(|c| (c.iter().map(|&v| (v as f64).powi(2)).sum::<f64>() / c.len() as f64).sqrt()).collect();
        let peak = rms.iter().cloned().fold(0.0, f64::max);
        let mut hits = 0;
        let mut on = false;
        for &r in &rms {
            if !on && r > 0.12 * peak {
                hits += 1;
                on = true;
            } else if on && r < 0.04 * peak {
                on = false;
            }
        }
        eprintln!("{model:?} dev {dev}: {hits} hits in 4.5 s, peak RMS {peak:.4}");
        if std::env::var_os("K9_RMS").is_some() {
            let prof: String = rms.iter().map(|r| char::from(b'0' + (r / peak * 9.0) as u8)).collect();
            eprintln!("step {} profile {prof}", g.m.peek(g.sym("step")));
        }
        assert!(peak > 0.005, "{model:?} dev {dev}: silent");
        // a hit every 25 frames from 1.5 s: 8 (the step count), 7-9
        assert_eq!(g.m.peek(g.sym("step")), 8);
        assert!((7..=9).contains(&hits), "{model:?} dev {dev}: {hits} hits");
    }
}

/// The note table per AY clock: on the Pentagon (1.75 MHz) ts_init puts
/// TS_NOTES175 in MUS_NOTES, so A4 is 440 Hz there as on the 128K.
#[test]
fn note_table_per_ay_clock() {
    let out = build();
    for (model, want) in [(Model::Spectrum128k, ferrite_games::tricks::ay_periods(ferrite_games::tricks::AY_128K)), (Model::Pentagon128, ferrite_games::tricks::ay_periods(ferrite_games::tricks::AY_175))] {
        let g = boot(&out, model, false);
        let at = g.sym("MUS_NOTES");
        let got: Vec<u16> = (0..96).map(|i| g.m.peek(at + 2 * i) as u16 | (g.m.peek(at + 2 * i + 1) as u16) << 8).collect();
        assert_eq!(got, want, "{model:?}");
        // and the pitch of A4 heard: clock / (16 period)
        let clock = if model == Model::Pentagon128 { 1_750_000.0 } else { 1_773_400.0 };
        let hz = clock / (16.0 * got[45] as f64);
        eprintln!("{model:?}: A4 period {} = {hz:.2} Hz", got[45]);
        assert!((hz - 440.0).abs() < 1.0);
    }
}

/// The add-ons' sizes in the gallery's build (code and tables).
#[test]
fn addon_sizes() {
    let out = build();
    let s: BTreeMap<String, u16> = out.symbols.iter().cloned().collect();
    let order = ["tg_check", "mc_models", "up_detect", "ms_detect", "ts_init", "dr_pick", "b2_slice_on", "code_end"];
    for w in order.windows(2) {
        eprintln!("{:<12} {} bytes", w[0], s[w[1]] - s[w[0]]);
    }
}
