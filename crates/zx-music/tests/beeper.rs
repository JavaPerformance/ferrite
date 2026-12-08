//! The beeper engine on the emulated 48K / 128K / +3 against the renderer:
//! every OUT to the ULA must come at the predicted T-state.
mod common;

use zx::{Machine, Model, StopReason, WatchKind, Watchpoint};
use zx_music::beeper::*;

const ENGINE_ORG: u16 = 0x8000;
const DATA_ORG: u16 = 0x9000;

struct EngineRun {
    /// Absolute T-state of the first entry to `beep_seg`.
    start: u64,
    outs: Vec<Out>,
    /// Interrupts enabled after the call returned.
    iff1: bool,
}

/// Play `bytes` with the Z80 engine after a delay loop of `wait` turns
/// (to vary the frame phase), with interrupts `ei` before the call.
fn run_engine(model: Model, bytes: &[u8], border: u8, wait: u16, ei: bool) -> EngineRun {
    let engine = z80_asm::assemble(&engine_source(Some(ENGINE_ORG))).expect("engine assembles");
    let sym = |n: &str| engine.symbol(n).unwrap();
    let harness = format!(
        "beep_play EQU {}\nbeep_border EQU {}\n
        ORG #A000
start:  di
        ld sp,#BFF0
        ld a,{border}
        ld (beep_border),a
        ld bc,{wait}
wait:   dec bc
        ld a,b
        or c
        jr nz,wait
        {}
        ld hl,{DATA_ORG}
        call beep_play
done:   jr done
",
        sym("beep_play"),
        sym("beep_border"),
        if ei { "ei" } else { "nop" }
    );
    let h = z80_asm::assemble(&harness).expect("harness assembles");
    let mut m = Machine::new(model);
    // Let the ROM set up (the IM 1 handler and IY are used when `ei`).
    for _ in 0..120 {
        m.run_frame();
    }
    for (a, b) in engine.chunks.iter().chain(h.chunks.iter()).chain(std::iter::once(&(DATA_ORG, bytes.to_vec()))) {
        for (i, &v) in b.iter().enumerate() {
            m.poke(a + i as u16, v);
        }
    }
    m.cpu_mut().pc = 0xA000;
    m.cpu_mut().halted = false;
    let seg = sym("beep_seg");
    let done = h.symbol("done").unwrap();
    m.set_breakpoints(&[seg, done]);
    let fl = model.frame_tstates() as u64;
    let now = |m: &Machine| m.frame_count() * fl + m.frame_tstate() as u64;
    let mut start = None;
    let mut outs = Vec::new();
    for _ in 0..2_000_000 {
        let st = m.run_frame();
        if !st.breakpoint {
            continue;
        }
        match m.stop_reason() {
            Some(StopReason::Breakpoint { pc }) if pc == seg => {
                if start.is_none() {
                    start = Some(now(&m));
                    m.set_breakpoints(&[done]);
                    m.set_watchpoints(&[Watchpoint::port(WatchKind::Out, 0x00FE, 0x0001)]);
                }
            }
            Some(StopReason::Breakpoint { pc }) if pc == done => {
                return EngineRun { start: start.unwrap(), outs, iff1: m.cpu().iff1 };
            }
            Some(StopReason::Watch { kind: WatchKind::Out, value, .. }) => outs.push(Out { t: now(&m) - 1, value }),
            other => panic!("unexpected stop {other:?}"),
        }
    }
    panic!("the engine did not return");
}

fn check(model: Model, timing: &BeeperTiming, effect: &SoundEffect, border: u8, wait: u16, ei: bool) {
    let bytes = effect.to_bytes().unwrap();
    let run = run_engine(model, &bytes, border, wait, ei);
    let predicted = render_outs(&bytes, timing, run.start, border);
    assert_eq!(run.outs.len(), predicted.len(), "{}: number of OUTs", effect.name);
    for (i, (a, b)) in run.outs.iter().zip(&predicted).enumerate() {
        assert_eq!(a, b, "{} ({model:?}, wait {wait}): OUT {i} of {}", effect.name, predicted.len());
    }
    assert_eq!(run.iff1, ei, "interrupts restored");
    assert_eq!(run.outs.last().unwrap().value & 0x10, 0, "speaker left low");
}

/// Every segment kind and the wrap-arounds (256 steps / iterations /
/// period as 0, slides that wrap).
fn edge_effect() -> SoundEffect {
    SoundEffect::new(
        "edges",
        vec![
            Segment::Tone { steps: 3, iterations: 256, freq: 700, freq_slide: -150, duty: 250, duty_slide: 20 },
            Segment::Pause { steps: 2, iterations: 7 },
            Segment::Noise { steps: 4, iterations: 3, period: 256, period_slide: 1 },
            Segment::Noise { steps: 256, iterations: 1, period: 1, period_slide: -1 },
            Segment::Tone { steps: 256, iterations: 1, freq: 65000, freq_slide: 300, duty: 0, duty_slide: 1 },
            Segment::Tone { steps: 1, iterations: 1, freq: 0, freq_slide: 0, duty: 128, duty_slide: 0 },
        ],
    )
}

#[test]
fn engine_matches_renderer_48k() {
    for (i, e) in SoundEffect::presets().iter().enumerate() {
        check(Model::Spectrum48k, &BeeperTiming::SPECTRUM_48K, e, (i % 8) as u8, 1 + 997 * i as u16, i % 2 == 0);
    }
    for wait in [1, 50, 1234, 4321] {
        check(Model::Spectrum48k, &BeeperTiming::SPECTRUM_48K, &edge_effect(), 2, wait, false);
    }
}

#[test]
fn engine_matches_renderer_128k_and_plus3() {
    for e in [edge_effect(), SoundEffect::presets()[0].clone(), SoundEffect::presets()[3].clone()] {
        check(Model::Spectrum128k, &BeeperTiming::SPECTRUM_128K, &e, 1, 777, false);
        check(Model::SpectrumPlus3, &BeeperTiming::SPECTRUM_PLUS3, &e, 5, 333, true);
    }
}

#[test]
fn contention_matters() {
    // The same effect started at another frame phase: different edges (the
    // renderer is not just shifting times).
    let bytes = SoundEffect::presets()[0].to_bytes().unwrap();
    let a = render_outs(&bytes, &BeeperTiming::SPECTRUM_48K, 0, 0);
    let b = render_outs(&bytes, &BeeperTiming::SPECTRUM_48K, 3, 0);
    let shifted: Vec<u64> = a.iter().map(|o| o.t + 3).collect();
    assert_ne!(shifted, b.iter().map(|o| o.t).collect::<Vec<_>>());
    let p = render_outs(&bytes, &BeeperTiming::PENTAGON, 0, 0);
    // No contention: every tone iteration is exactly 64 T-states apart
    // within a step.
    assert!(p.windows(2).filter(|w| w[1].t - w[0].t == 64).count() > p.len() * 9 / 10);
}

#[test]
fn effect_bytes_round_trip_and_audio() {
    for e in SoundEffect::presets().into_iter().chain([edge_effect()]) {
        let b = e.to_bytes().unwrap();
        assert_eq!(SoundEffect::from_bytes(&e.name, &b).unwrap(), e);
        let audio = render_audio(&e, &BeeperTiming::SPECTRUM_48K, 48_000).unwrap();
        let (peak, rms) = zx_music::render::levels(&audio);
        assert!(peak < 1.0 && rms > 0.01, "{}: peak {peak} rms {rms}", e.name);
    }
    // A 1 kHz square from the builder is within 1 % of 1 kHz.
    let e = SoundEffect::new("tone", vec![Segment::tone(1000.0, 200.0)]);
    let ed = edges(&render_outs(&e.to_bytes().unwrap(), &BeeperTiming::PENTAGON, 0, 0));
    let rising: Vec<u64> = ed.iter().filter(|e| e.1).map(|e| e.0).collect();
    let period = (rising[rising.len() - 1] - rising[0]) as f64 / (rising.len() - 1) as f64;
    let hz = 3_500_000.0 / period;
    assert!((hz - 1000.0).abs() < 10.0, "{hz} Hz");
}

#[test]
fn engine_size() {
    let a = z80_asm::assemble(&engine_source(Some(0x8000))).unwrap();
    let size = a.symbol("beep_engine_end").unwrap() - 0x8000;
    let data: usize = SoundEffect::presets().iter().map(|e| e.to_bytes().unwrap().len()).sum();
    eprintln!("beeper engine: {size} bytes; {} presets: {data} bytes of data", SoundEffect::presets().len());
    assert!(size < 256);
}

#[test]
fn write_effect_previews() {
    let dir = common::scratch_dir();
    let mut all = Vec::new();
    for e in SoundEffect::presets() {
        let a = render_audio(&e, &BeeperTiming::SPECTRUM_48K, 48_000).unwrap();
        all.extend_from_slice(&a);
        all.extend(std::iter::repeat_n(0.0, 9600));
    }
    std::fs::write(dir.join("beeper_presets.wav"), zx_music::render::wav(&all, 1, 48_000)).unwrap();
}
