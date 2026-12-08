//! Renders a few seconds of Spectrum sound to a 16-bit stereo WAV file:
//! beeper square waves and a sweep, an AY tune (chords, envelope "buzzer"
//! bass, noise drums), the same tune on a YM2149, and beeper + AY together
//! at full level.
//!
//! cargo run -p zx-sound --release --example demo -- out.wav
//!
//! Prints peak, RMS, DC and clipping statistics of what it wrote.

use std::io::Write;
use zx_sound::{Ay, AyChip, Blip, StereoMode};

/// 128K timing.
const CLOCK: f64 = 3_546_900.0;
const FRAME: u32 = 70908;
const RATE: u32 = 48_000;
const AY_CLOCK: f64 = CLOCK / 2.0;

/// Beeper level when the speaker bit is set (it is 0 otherwise).
const BEEPER_HIGH: i32 = 14_000;

fn midi_hz(note: i32) -> f64 {
    440.0 * 2f64.powf((note - 69) as f64 / 12.0)
}

fn tone_period(note: i32) -> u16 {
    (AY_CLOCK / (16.0 * midi_hz(note)))
        .round()
        .clamp(1.0, 4095.0) as u16
}

struct Sound {
    l: Blip,
    r: Blip,
    ay: Ay,
    beeper: i32,
    /// Next beeper edge (absolute T-state) and half period, if playing.
    beep_next: u64,
    beep_half: f64,
    beep_phase: f64,
    /// T-state of the current frame's start.
    frame_start: u64,
    out: Vec<f32>,
}

impl Sound {
    fn new() -> Self {
        let mut l = Blip::new();
        let mut r = Blip::new();
        l.set_rates(CLOCK, RATE as f64);
        r.set_rates(CLOCK, RATE as f64);
        Sound {
            l,
            r,
            ay: Ay::new(AyChip::Ay8912),
            beeper: 0,
            beep_next: 0,
            beep_half: 0.0,
            beep_phase: 0.0,
            frame_start: 0,
            out: Vec::new(),
        }
    }

    fn ay(&mut self, t: u32, reg: u8, v: u8) {
        self.ay.select(reg);
        self.ay.write(t, v, &mut self.l, &mut self.r);
    }

    /// Beeper square wave at `hz` (0 = silent).
    fn beep(&mut self, hz: f64) {
        if hz <= 0.0 {
            self.beep_half = 0.0;
            return;
        }
        let was_playing = self.beep_half > 0.0;
        self.beep_half = CLOCK / (2.0 * hz);
        if !was_playing {
            self.beep_phase = self.frame_start as f64;
            self.beep_next = self.frame_start;
        }
    }

    fn set_beeper(&mut self, t: u32, level: i32) {
        if level != self.beeper {
            self.l.add_delta(t, level - self.beeper);
            self.r.add_delta(t, level - self.beeper);
            self.beeper = level;
        }
    }

    fn end_frame(&mut self) {
        let end = self.frame_start + FRAME as u64;
        if self.beep_half > 0.0 {
            // Edges at whole T-states, as a real beeper loop produces them.
            while self.beep_next < end {
                let t = (self.beep_next - self.frame_start) as u32;
                let level = if self.beeper == 0 { BEEPER_HIGH } else { 0 };
                self.set_beeper(t, level);
                self.beep_phase += self.beep_half;
                self.beep_next = self.beep_phase.round() as u64;
            }
        } else {
            self.set_beeper(0, 0);
        }
        self.ay.end_frame(FRAME, &mut self.l, &mut self.r);
        self.l.end_frame(FRAME);
        self.r.end_frame(FRAME);
        let n = self.l.samples_avail();
        let start = self.out.len();
        self.out.resize(start + 2 * n, 0.0);
        self.l.read_samples(&mut self.out[start..], n, 2);
        self.r.read_samples(&mut self.out[start + 1..], n, 2);
        self.frame_start = end;
    }
}

/// Beeper: a scale, staccato notes and a sweep to 8 kHz (a naive
/// emulator's sweep "whistles" with aliases; this one must not).
fn beeper_part(s: &mut Sound) {
    let scale = [60, 62, 64, 65, 67, 69, 71, 72, 76, 79, 84];
    for &n in &scale {
        s.beep(midi_hz(n));
        for _ in 0..8 {
            s.end_frame();
        }
        s.beep(0.0);
        s.end_frame();
    }
    // Sweep 200 Hz -> 8 kHz over 1.5 s.
    for f in 0..75 {
        s.beep(200.0 * 40f64.powf(f as f64 / 75.0));
        s.end_frame();
    }
    s.beep(0.0);
    for _ in 0..15 {
        s.end_frame();
    }
}

/// A short AY tune in A minor: buzzer bass on A (hardware envelope synced
/// to the tone), melody on B, arpeggio and noise drums on C.
fn ay_part(s: &mut Sound, frames: usize) {
    let chords: [[i32; 3]; 4] = [[57, 60, 64], [53, 57, 60], [48, 52, 55], [55, 59, 62]]; // Am F C G
    let melody: [i32; 16] = [
        69, 72, 76, 74, 72, 69, 67, 69, 65, 69, 72, 71, 67, 71, 74, 72,
    ];
    s.ay(0, 7, 0b0011_1000); // tones on, noise off
    s.ay(0, 13, 8);
    let rows_per_chord = 8;
    let frames_per_row = 6;
    let mut drum_frame = usize::MAX;
    let mut snare = false;
    for f in 0..frames {
        let row = f / frames_per_row;
        let sub = f % frames_per_row;
        let chord = chords[(row / rows_per_chord) % 4];
        // A music player in the frame interrupt: writes from T-state 200 on,
        // about 40 T-states apart.
        let mut t = 200u32;
        let mut w = |s: &mut Sound, reg: u8, v: u8| {
            s.ay(t, reg, v);
            t += 40;
        };
        // Channel A: bass. Envelope sawtooth at the bass frequency, tone
        // at the same period: the classic synced "buzzer".
        let bass = chord[0] - 24 + if row % 2 == 1 { 12 } else { 0 };
        let tp = tone_period(bass);
        w(s, 0, tp as u8);
        w(s, 1, (tp >> 8) as u8);
        let ep = ((AY_CLOCK / (256.0 * midi_hz(bass))).round() as u16).max(1);
        w(s, 11, ep as u8);
        w(s, 12, (ep >> 8) as u8);
        if sub == 0 && row % 2 == 0 {
            w(s, 13, 8);
        }
        w(s, 8, 0x10);
        // Channel B: melody with a software volume decay and vibrato.
        let note = melody[(row / 2) % 16];
        let vib = ((f as f64) * 0.9).sin() * 0.004;
        let p = (tone_period(note) as f64 * (1.0 + vib)).round() as u16;
        w(s, 2, p as u8);
        w(s, 3, (p >> 8) as u8);
        let age = (row % 2) * frames_per_row + sub;
        w(s, 9, (13 - (age as i32).min(9)) as u8);
        // Channel C: drums every 4 rows, otherwise the arpeggio.
        if sub == 0 && row % 4 == 0 {
            drum_frame = f;
            snare = row % 8 == 4;
        }
        let d = f.wrapping_sub(drum_frame);
        if d < 7 {
            if snare {
                w(s, 6, 6);
                w(s, 7, 0b0001_1100); // C: noise only; A, B: tone
            } else {
                // Kick: falling tone plus a burst of low noise.
                let kp = 400 + 250 * d as u16;
                w(s, 4, kp as u8);
                w(s, 5, (kp >> 8) as u8);
                w(s, 6, 20);
                w(s, 7, if d < 2 { 0b0001_1000 } else { 0b0011_1000 });
            }
            w(s, 10, (15 - 2 * d as i32).max(0) as u8);
        } else {
            let arp = chord[f % 3] + 12;
            let p = tone_period(arp);
            w(s, 7, 0b0011_1000);
            w(s, 4, p as u8);
            w(s, 5, (p >> 8) as u8);
            w(s, 10, 8);
        }
        s.end_frame();
    }
    // Let it ring out.
    for reg in 8..11 {
        s.ay(0, reg, 0);
    }
    for _ in 0..10 {
        s.end_frame();
    }
}

/// Everything at once at full level: the headroom check.
fn together_part(s: &mut Sound) {
    s.ay.set_chip(AyChip::Ay8912);
    s.ay.set_stereo(StereoMode::Abc);
    s.ay(0, 7, 0b0011_1000);
    for (ch, note) in [57, 64, 69].into_iter().enumerate() {
        let p = tone_period(note);
        s.ay(0, 2 * ch as u8, p as u8);
        s.ay(0, 2 * ch as u8 + 1, (p >> 8) as u8);
        s.ay(0, 8 + ch as u8, 15);
    }
    let tune = [81, 84, 88, 86, 84, 81, 79, 81];
    for &n in &tune {
        s.beep(midi_hz(n));
        for _ in 0..12 {
            s.end_frame();
        }
    }
    s.beep(0.0);
    for reg in 8..11 {
        s.ay(0, reg, 0);
    }
    for _ in 0..25 {
        s.end_frame();
    }
}

fn write_wav(path: &str, samples: &[f32]) -> std::io::Result<usize> {
    let mut clipped = 0;
    let mut data = Vec::with_capacity(samples.len() * 2);
    for &v in samples {
        let x = (v * 32767.0).round();
        if !(-32768.0..=32767.0).contains(&x) {
            clipped += 1;
        }
        data.extend_from_slice(&(x.clamp(-32768.0, 32767.0) as i16).to_le_bytes());
    }
    let mut f = std::io::BufWriter::new(std::fs::File::create(path)?);
    let channels = 2u16;
    let bits = 16u16;
    let block = channels * bits / 8;
    f.write_all(b"RIFF")?;
    f.write_all(&(36 + data.len() as u32).to_le_bytes())?;
    f.write_all(b"WAVEfmt ")?;
    f.write_all(&16u32.to_le_bytes())?;
    f.write_all(&1u16.to_le_bytes())?; // PCM
    f.write_all(&channels.to_le_bytes())?;
    f.write_all(&RATE.to_le_bytes())?;
    f.write_all(&(RATE * block as u32).to_le_bytes())?;
    f.write_all(&block.to_le_bytes())?;
    f.write_all(&bits.to_le_bytes())?;
    f.write_all(b"data")?;
    f.write_all(&(data.len() as u32).to_le_bytes())?;
    f.write_all(&data)?;
    f.flush()?;
    Ok(clipped)
}

fn stats(name: &str, x: &[f32]) {
    let n = x.len().max(1) as f64;
    let peak = x.iter().fold(0.0f32, |m, &v| m.max(v.abs())) as f64;
    let rms = (x.iter().map(|&v| (v as f64).powi(2)).sum::<f64>() / n).sqrt();
    let dc = x.iter().map(|&v| v as f64).sum::<f64>() / n;
    let db = |v: f64| 20.0 * v.max(1e-12).log10();
    println!(
        "  {name:<6} peak {peak:.4} ({:+.1} dBFS)  RMS {:+.1} dBFS  DC {dc:+.1e}",
        db(peak),
        db(rms)
    );
}

fn main() {
    let path = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "out.wav".to_string());
    let mut s = Sound::new();
    let mut marks = vec![("beeper", 0)];
    beeper_part(&mut s);
    marks.push(("AY", s.out.len()));
    ay_part(&mut s, 250);
    marks.push(("YM2149", s.out.len()));
    s.ay.set_chip(AyChip::Ym2149);
    s.ay.set_stereo(StereoMode::Acb);
    ay_part(&mut s, 250);
    marks.push(("both", s.out.len()));
    together_part(&mut s);
    marks.push(("end", s.out.len()));

    let clipped = write_wav(&path, &s.out).expect("writing the WAV file");
    let frames = s.out.len() / 2;
    println!(
        "{path}: {frames} frames, {:.2} s, {RATE} Hz stereo 16-bit",
        frames as f64 / RATE as f64
    );
    for w in marks.windows(2) {
        let (name, a) = w[0];
        let b = w[1].1;
        println!(
            " {name} ({:.2} s .. {:.2} s)",
            a as f64 / 2.0 / RATE as f64,
            b as f64 / 2.0 / RATE as f64
        );
        let left: Vec<f32> = s.out[a..b].iter().step_by(2).copied().collect();
        let right: Vec<f32> = s.out[a + 1..b].iter().step_by(2).copied().collect();
        stats("left", &left);
        stats("right", &right);
    }
    println!(" whole file");
    let left: Vec<f32> = s.out.iter().step_by(2).copied().collect();
    let right: Vec<f32> = s.out.iter().skip(1).step_by(2).copied().collect();
    stats("left", &left);
    stats("right", &right);
    println!(" clipped samples: {clipped}");
}
