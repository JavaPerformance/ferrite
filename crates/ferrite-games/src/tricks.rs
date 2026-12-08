//! The *Tricks gallery* (games/tricks, K9): one page per Kit trick
//! add-on. Its generated files (all of it our own, made here):
//!
//! * `gen/notes.asm`: the Kit player's note tables at the 128K's AY clock
//!   (`MUS_NOTES`, `BEEP_NOTES`) and the 1.75 MHz one (`TS_NOTES175`:
//!   a 48K's add-on AY, the Pentagon);
//! * `gen/b2song.asm`: zx-music's demo song as a `b2_` beeper song, a
//!   tick a 48K frame (for `b2_slice`);
//! * `gen/band.asm`: the multicolour band's attributes (8x2: a gradient
//!   per two lines behind the title's letters);
//! * `gen/drums.asm`: three drum samples synthesised here (a kick: a
//!   falling sine; a snare: noise and a tone; a hat: short noise),
//!   unsigned 8 bit at 7.8 kHz (`DR_RATE` 448 T).

use std::fmt::Write;

use crate::assets::bytes_asm;
use crate::project::Project;

pub const AY_128K: f64 = 1_773_400.0;
pub const AY_175: f64 = 1_750_000.0;

pub fn project() -> Project {
    let mut p = Project::new(crate::games_dir().join("tricks"));
    p.generated = assets();
    p
}

/// AY tone periods for notes 0..96 (0 = C1, A4 = 440 Hz) at `clock`.
pub fn ay_periods(clock: f64) -> Vec<u16> {
    let freq = |n: usize| 440.0 * 2f64.powf((n as f64 - 45.0) / 12.0);
    (0..96).map(|n| (clock / (16.0 * freq(n))).round().clamp(1.0, 4095.0) as u16).collect()
}

/// `note_tables_asm` (MUS_NOTES at 1.7734 MHz, BEEP_NOTES) plus the
/// same notes at another clock under `label` (tsound.asm's TS_NOTES175).
pub fn note_tables_asm_for(label: &str, clock: f64) -> String {
    let mut out = crate::assets::note_tables_asm();
    let _ = writeln!(out, "; the same notes for an AY at {clock} Hz\n{label}:");
    for row in ay_periods(clock).chunks(12) {
        let b: Vec<String> = row.iter().map(|v| format!("{v}")).collect();
        let _ = writeln!(out, "        dw {}", b.join(","));
    }
    out
}

/// The band: 3 rows x 4 slots x 16 attributes. Ink: a rainbow running
/// down two lines at a time; paper: black, the letters' shadow row blue.
pub fn band() -> Vec<u8> {
    const INKS: [u8; 7] = [2, 6, 4, 5, 1, 3, 7];
    let mut out = Vec::new();
    for r in 0..3 {
        for s in 0..4 {
            for c in 0..16 {
                let k = r * 4 + s;
                let ink = INKS[(k + c / 4) % 7];
                let paper = if k == 11 { 1 } else { 0 };
                out.push(0x40 | paper << 3 | ink);
            }
        }
    }
    out
}

/// The drums: (name, unsigned 8-bit samples at 3.5 MHz / 448).
pub fn drums() -> Vec<(&'static str, Vec<u8>)> {
    let rate = 3_500_000.0 / 448.0;
    let mut seed = 0x2545_F491u32;
    let mut noise = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        (seed >> 8) as f64 / (1u32 << 24) as f64 * 2.0 - 1.0
    };
    let to8 = |v: f64| (128.0 + 127.0 * v.clamp(-1.0, 1.0)).round() as u8;
    let mut kick = Vec::new();
    let mut ph = 0.0f64;
    for i in 0..1400 {
        let t = i as f64 / rate;
        let f = 50.0 + 110.0 * (-t * 28.0).exp();
        ph += 2.0 * std::f64::consts::PI * f / rate;
        kick.push(to8(ph.sin() * (-t * 9.0).exp()));
    }
    let mut snare = Vec::new();
    let mut ph = 0.0f64;
    for i in 0..1100 {
        let t = i as f64 / rate;
        ph += 2.0 * std::f64::consts::PI * 190.0 / rate;
        snare.push(to8(0.75 * noise() * (-t * 16.0).exp() + 0.4 * ph.sin() * (-t * 30.0).exp()));
    }
    let hat: Vec<u8> = (0..420).map(|i| to8(0.6 * noise() * (-(i as f64) / rate * 45.0).exp())).collect();
    vec![("dr_kick", kick), ("dr_snare", snare), ("dr_hat", hat)]
}

pub fn assets() -> std::collections::HashMap<String, Vec<u8>> {
    let mut g = std::collections::HashMap::new();
    g.insert("gen/notes.asm".to_string(), note_tables_asm_for("TS_NOTES175", AY_175).into_bytes());
    let opts = zx_music::beeper_music::BeeperOptions { tick_seconds: 69_888.0 / 3_500_000.0, hook_t: 40_000, ..Default::default() };
    let b2 = zx_music::beeper_music::to_beeper(&zx_music::demo_song(), &opts).expect("the demo song converts");
    g.insert("gen/b2song.asm".to_string(), b2.to_asm("b2song").into_bytes());
    g.insert("gen/band.asm".to_string(), bytes_asm("band", &band()).into_bytes());
    let mut d = String::new();
    for (name, s) in drums() {
        let _ = writeln!(d, "{name}:\n        dw {}", s.len());
        d += &bytes_asm(&format!("{name}_data"), &s);
    }
    g.insert("gen/drums.asm".to_string(), d.into_bytes());
    g
}
