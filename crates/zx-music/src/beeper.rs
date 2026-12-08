//! Beeper sound effects for 48K games: an effect description, a Z80
//! engine that plays it on the speaker (port 0xFE bit 4) in a busy loop,
//! and a renderer that predicts the engine's speaker edges to the T-state.
//!
//! An effect is a list of segments; each runs `steps` times `iterations`
//! loop iterations, and after every step its slides are applied:
//!
//! * **Tone**: a 16-bit phase accumulator advances by `freq` every
//!   iteration (64 T-states); the speaker is high while the top byte of the
//!   phase is below `duty` (128 = square wave). Frequency in Hz =
//!   `freq * cpu_hz / (65536 * 64)` (`freq * 0.8345` at 3.5 MHz). Per
//!   step: `freq += freq_slide`, `duty += duty_slide` (wrapping).
//! * **Noise**: a 16-bit maximal-length LFSR is clocked every iteration
//!   (`72 + 13 * period` T-states) and its bit 12 drives the speaker. Per
//!   step: `period += period_slide` (wrapping; 0 means 256).
//! * **Pause**: speaker low, the timing of a tone segment.
//!
//! Byte format (what the engine reads; `steps` and `iterations` 0 = 256):
//!
//! ```text
//! 01 steps iterations freq.w freq_slide.w duty duty_slide   tone
//! 02 steps iterations period period_slide                    noise
//! 03 steps iterations                                        pause
//! 00                                                         end
//! ```
//!
//! The engine (`beep_play`, HL = effect) disables interrupts while it
//! plays, restores them after and leaves the speaker low. It keeps the
//! border colour in `beep_border` (0-7). For exact timing the engine and
//! the effect data must be in uncontended memory (0x8000 and up on a 48K);
//! then the only contention is the ULA's on the OUT, which the renderer
//! models (48K/128K timings).

use zx_sound::Blip;

/// One part of an effect (see the module documentation).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Segment {
    Tone { steps: u16, iterations: u16, freq: u16, freq_slide: i16, duty: u8, duty_slide: i8 },
    Noise { steps: u16, iterations: u16, period: u16, period_slide: i8 },
    Pause { steps: u16, iterations: u16 },
}

/// T-states of one tone (or pause) iteration.
pub const TONE_ITERATION_T: u32 = 64;
/// Extra T-states at the end of each tone step (applying the slides).
pub const TONE_STEP_T: u32 = 64;

/// T-states of one noise iteration with `period` (1-256).
pub fn noise_iteration_t(period: u16) -> u32 {
    72 + 13 * period as u32
}

impl Segment {
    /// A tone sweeping linearly in frequency (Hz) from `from` to `to` over
    /// `ms` milliseconds, with `duty` (128 = square). Computed for 3.5 MHz
    /// (1.3 % higher on the 128K's 3.5469 MHz).
    pub fn sweep(from: f64, to: f64, ms: f64, duty: u8) -> Segment {
        let cpu = 3_500_000.0;
        let total = ms / 1000.0 * cpu / TONE_ITERATION_T as f64;
        // A steady tone in as few steps as possible; a sweep in steps of
        // at least 16 iterations.
        let per = if from == to { 256.0 } else { 16.0 };
        let steps = (total / per).ceil().clamp(1.0, 256.0);
        let iterations = (total / steps).round().clamp(1.0, 256.0);
        // Each step adds one iteration's worth of time (TONE_STEP_T).
        let k = 65536.0 * TONE_ITERATION_T as f64 / cpu * (iterations + 1.0) / iterations;
        let f0 = (from * k).round();
        let f1 = (to * k).round();
        let slide = if steps > 1.0 { ((f1 - f0) / (steps - 1.0)).round() } else { 0.0 };
        Segment::Tone {
            steps: steps as u16,
            iterations: iterations as u16,
            freq: f0.clamp(0.0, 65535.0) as u16,
            freq_slide: slide.clamp(-32768.0, 32767.0) as i16,
            duty,
            duty_slide: 0,
        }
    }

    /// A steady tone of `hz` for `ms` milliseconds.
    pub fn tone(hz: f64, ms: f64) -> Segment {
        Segment::sweep(hz, hz, ms, 128)
    }

    /// Noise for `ms` milliseconds, its clock period going from `from` to
    /// `to` (1-255: higher is a lower rumble).
    pub fn noise(from: u8, to: u8, ms: f64) -> Segment {
        let cpu = 3_500_000.0;
        let avg = (from as f64 + to as f64) / 2.0;
        let total = ms / 1000.0 * cpu / noise_iteration_t(avg.round().max(1.0) as u16) as f64;
        let steps = (to as f64 - from as f64).abs().clamp(1.0, 256.0).min(total.max(1.0));
        let iterations = (total / steps).round().clamp(1.0, 256.0);
        let slide = if steps > 1.0 { ((to as f64 - from as f64) / (steps - 1.0)).round() } else { 0.0 };
        Segment::Noise {
            steps: steps as u16,
            iterations: iterations as u16,
            period: from.max(1) as u16,
            period_slide: slide.clamp(-128.0, 127.0) as i8,
        }
    }

    /// Silence for `ms` milliseconds.
    pub fn pause(ms: f64) -> Segment {
        let total = ms / 1000.0 * 3_500_000.0 / TONE_ITERATION_T as f64;
        let steps = (total / 256.0).ceil().clamp(1.0, 256.0);
        let iterations = (total / steps).round().clamp(1.0, 256.0);
        Segment::Pause { steps: steps as u16, iterations: iterations as u16 }
    }

    fn check(&self) -> Result<(), String> {
        let ok = |n: u16| (1..=256).contains(&n);
        match *self {
            Segment::Tone { steps, iterations, .. } | Segment::Pause { steps, iterations } if ok(steps) && ok(iterations) => Ok(()),
            Segment::Noise { steps, iterations, period, .. } if ok(steps) && ok(iterations) && ok(period) => Ok(()),
            _ => Err(format!("{self:?}: steps, iterations and period must be 1-256")),
        }
    }
}

/// A sound effect.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct SoundEffect {
    /// Used as the label in exported sources (letters, digits, `_`).
    pub name: String,
    pub segments: Vec<Segment>,
}

impl SoundEffect {
    pub fn new(name: &str, segments: Vec<Segment>) -> SoundEffect {
        SoundEffect { name: name.to_string(), segments }
    }

    /// The engine's bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>, String> {
        let mut v = Vec::new();
        let b = |n: u16| n as u8; // 256 -> 0
        for s in &self.segments {
            s.check()?;
            match *s {
                Segment::Tone { steps, iterations, freq, freq_slide, duty, duty_slide } => {
                    v.extend_from_slice(&[1, b(steps), b(iterations)]);
                    v.extend_from_slice(&freq.to_le_bytes());
                    v.extend_from_slice(&freq_slide.to_le_bytes());
                    v.extend_from_slice(&[duty, duty_slide as u8]);
                }
                Segment::Noise { steps, iterations, period, period_slide } => {
                    v.extend_from_slice(&[2, b(steps), b(iterations), b(period), period_slide as u8]);
                }
                Segment::Pause { steps, iterations } => v.extend_from_slice(&[3, b(steps), b(iterations)]),
            }
        }
        v.push(0);
        Ok(v)
    }

    /// Read the engine's bytes back (stops at the end byte).
    pub fn from_bytes(name: &str, bytes: &[u8]) -> Result<SoundEffect, String> {
        let mut segments = Vec::new();
        let mut i = 0;
        let n = |x: u8| if x == 0 { 256 } else { x as u16 };
        let get = |i: usize, len: usize| bytes.get(i..i + len).ok_or_else(|| "effect data ends early".to_string());
        loop {
            match bytes.get(i) {
                None => return Err("no end byte".into()),
                Some(1) => {
                    let d = get(i + 1, 8)?;
                    segments.push(Segment::Tone {
                        steps: n(d[0]),
                        iterations: n(d[1]),
                        freq: u16::from_le_bytes([d[2], d[3]]),
                        freq_slide: i16::from_le_bytes([d[4], d[5]]),
                        duty: d[6],
                        duty_slide: d[7] as i8,
                    });
                    i += 9;
                }
                Some(2) => {
                    let d = get(i + 1, 4)?;
                    segments.push(Segment::Noise { steps: n(d[0]), iterations: n(d[1]), period: n(d[2]), period_slide: d[3] as i8 });
                    i += 5;
                }
                Some(3) => {
                    let d = get(i + 1, 2)?;
                    segments.push(Segment::Pause { steps: n(d[0]), iterations: n(d[1]) });
                    i += 3;
                }
                Some(_) => break,
            }
        }
        Ok(SoundEffect { name: name.to_string(), segments })
    }

    /// Some typical game sounds.
    pub fn presets() -> Vec<SoundEffect> {
        vec![
            SoundEffect::new("jump", vec![Segment::sweep(300.0, 1200.0, 120.0, 128)]),
            SoundEffect::new("coin", vec![Segment::tone(988.0, 60.0), Segment::tone(1319.0, 200.0)]),
            SoundEffect::new("laser", vec![Segment::sweep(3000.0, 300.0, 150.0, 64)]),
            SoundEffect::new("explosion", vec![Segment::noise(2, 120, 500.0)]),
            SoundEffect::new("hit", vec![Segment::noise(1, 8, 40.0), Segment::sweep(400.0, 100.0, 60.0, 100)]),
            SoundEffect::new(
                "powerup",
                vec![
                    Segment::sweep(400.0, 800.0, 80.0, 128),
                    Segment::pause(20.0),
                    Segment::sweep(600.0, 1200.0, 80.0, 128),
                    Segment::pause(20.0),
                    Segment::sweep(800.0, 1600.0, 120.0, 128),
                ],
            ),
            SoundEffect::new("step", vec![Segment::noise(1, 1, 8.0)]),
        ]
    }
}

/// The machine's timing as the engine sees it: frame layout and whether
/// I/O to port 0xFE is contended.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BeeperTiming {
    pub cpu_hz: f64,
    pub frame_len: u32,
    pub line_len: u32,
    /// First contended T-state of the frame.
    pub contention_start: u32,
    /// The ULA delays I/O (16K/48K/128K/+2); the +2A/+3 gate array and the
    /// Pentagon do not.
    pub io_contended: bool,
}

impl BeeperTiming {
    pub const SPECTRUM_48K: BeeperTiming =
        BeeperTiming { cpu_hz: 3_500_000.0, frame_len: 69_888, line_len: 224, contention_start: 14_335, io_contended: true };
    pub const SPECTRUM_128K: BeeperTiming =
        BeeperTiming { cpu_hz: 3_546_900.0, frame_len: 70_908, line_len: 228, contention_start: 14_361, io_contended: true };
    pub const SPECTRUM_PLUS3: BeeperTiming =
        BeeperTiming { cpu_hz: 3_546_900.0, frame_len: 70_908, line_len: 228, contention_start: 14_361, io_contended: false };
    pub const PENTAGON: BeeperTiming =
        BeeperTiming { cpu_hz: 3_500_000.0, frame_len: 71_680, line_len: 224, contention_start: 0, io_contended: false };

    /// Wait states for a contended cycle at absolute T-state `t` (frame 0
    /// starts at 0).
    pub fn delay(&self, t: u64) -> u32 {
        if !self.io_contended {
            return 0;
        }
        let f = (t % self.frame_len as u64) as u32;
        if f < self.contention_start {
            return 0;
        }
        let o = f - self.contention_start;
        let x = o % self.line_len;
        if o / self.line_len >= 192 || x >= 128 {
            return 0;
        }
        [6, 5, 4, 3, 2, 1, 0, 0][(x % 8) as usize]
    }
}

/// One OUT to port 0xFE by the engine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Out {
    /// Absolute T-state of the write (frame 0 starts at 0).
    pub t: u64,
    pub value: u8,
}

/// Every OUT the engine makes for `bytes` (an effect in the engine format),
/// when its segment loop (`beep_seg`) is first entered at absolute T-state
/// `start`, with border colour `border`. Exact to the T-state when the
/// engine and data are in uncontended memory.
pub fn render_outs(bytes: &[u8], timing: &BeeperTiming, start: u64, border: u8) -> Vec<Out> {
    let mut s = Sim { t: start, timing: *timing, outs: Vec::new() };
    let border = border & 7;
    let rd = |i: usize| bytes.get(i).copied().unwrap_or(0);
    let mut p = 0usize;
    let mut phase = 0u16;
    let mut lfsr = 0xACE1u16;
    loop {
        // beep_seg: ld a,(hl) / inc hl / dec a / jr z ...
        let kind = rd(p);
        p += 1;
        s.op(7 + 6 + 4);
        // Tone and pause share the tone loop: (steps, iterations, freq,
        // freq slide, duty, duty slide).
        let (steps, it, freq, fs, duty, ds) = match kind {
            1 => {
                s.op(12);
                let v = (rd(p), rd(p + 1), u16::from_le_bytes([rd(p + 2), rd(p + 3)]), u16::from_le_bytes([rd(p + 4), rd(p + 5)]), rd(p + 6), rd(p + 7));
                p += 8;
                s.op(7 + 6 + 8 + 7 + 6 + 13 + 7 + 6 + 7 + 6 + 7 + 6 + 13 + 7 + 6 + 13 + 7 + 6 + 7 + 6 + 13);
                v
            }
            3 => {
                s.op(7 + 4 + 7 + 4 + 12);
                let v = (rd(p), rd(p + 1), 0, 0, 0, 0);
                p += 2;
                s.op(7 + 6 + 8 + 7 + 6 + 13 + 4 + 4 + 4 + 4 + 13 + 13 + 13 + 10);
                v
            }
            2 => {
                s.op(7 + 4 + 12);
                let steps = rd(p);
                let it = rd(p + 1);
                let mut period = rd(p + 2);
                let ps = rd(p + 3);
                p += 4;
                s.op(7 + 6 + 8 + 7 + 6 + 13 + 7 + 6 + 7 + 6 + 13 + 16 + 16);
                let mut st = steps;
                loop {
                    s.op(7); // ld e,n
                    let mut e = it;
                    loop {
                        let carry = lfsr & 0x8000 != 0;
                        lfsr <<= 1;
                        if carry {
                            lfsr ^= 0x2D;
                        }
                        s.op(11 + 4 + 7 + 4 + 4 + 4 + 7 + 7);
                        s.out(((lfsr >> 8) as u8 & 0x10) | border);
                        let b = if period == 0 { 256 } else { period as u32 };
                        s.op(4 + 13 * (b - 1) + 8 + 4 + 10);
                        e = e.wrapping_sub(1);
                        if e == 0 {
                            break;
                        }
                    }
                    period = period.wrapping_add(ps);
                    s.op(4 + 7 + 4 + 8 + 10);
                    st = st.wrapping_sub(1);
                    if st == 0 {
                        break;
                    }
                }
                s.op(16 + 16 + 10);
                continue;
            }
            _ => {
                // end: ld a,border / out (#FE),a
                s.op(7 + 4 + 7 + 4 + 7 + 7);
                s.out(border);
                break;
            }
        };
        // beep_t_go
        s.op(16 + 16);
        let (mut st, mut duty, mut freq) = (steps, duty, freq);
        loop {
            s.op(7); // ld c,n
            let mut c = it;
            loop {
                phase = phase.wrapping_add(freq);
                s.op(11 + 4 + 4 + 4 + 7 + 7);
                let bit = if ((phase >> 8) as u8) < duty { 0x10 } else { 0 };
                s.out(bit | border);
                c = c.wrapping_sub(1);
                if c != 0 {
                    s.op(4 + 12);
                } else {
                    s.op(4 + 7);
                    break;
                }
            }
            duty = duty.wrapping_add(ds);
            freq = freq.wrapping_add(fs);
            s.op(4 + 7 + 4 + 10 + 11 + 4 + 4 + 8 + 10);
            st = st.wrapping_sub(1);
            if st == 0 {
                break;
            }
        }
        s.op(16 + 16 + 10);
    }
    s.outs
}

struct Sim {
    t: u64,
    timing: BeeperTiming,
    outs: Vec<Out>,
}

impl Sim {
    fn op(&mut self, t: u32) {
        self.t += t as u64;
    }

    /// OUT (#FE),A: opcode fetch and operand read (7 T, uncontended), then
    /// the I/O cycle N:1 C:3 (the port's high byte, A, is below #40).
    fn out(&mut self, value: u8) {
        let io = self.t + 7;
        let d = self.timing.delay(io + 1) as u64;
        self.outs.push(Out { t: io + 1 + d + 2, value });
        self.t = io + 1 + d + 3;
    }
}

/// Speaker level changes (bit 4) from a list of OUTs, starting low.
pub fn edges(outs: &[Out]) -> Vec<(u64, bool)> {
    let mut level = false;
    let mut v = Vec::new();
    for o in outs {
        let l = o.value & 0x10 != 0;
        if l != level {
            v.push((o.t, l));
            level = l;
        }
    }
    v
}

/// Mono f32 audio of an effect at `sample_rate`, as the 48K would play it
/// (starting at the top of a frame).
pub fn render_audio(effect: &SoundEffect, timing: &BeeperTiming, sample_rate: u32) -> Result<Vec<f32>, String> {
    let outs = render_outs(&effect.to_bytes()?, timing, 0, 0);
    Ok(audio_from_edges(&edges(&outs), timing, sample_rate))
}

/// Band-limited audio of speaker edges (level 0.5 of full scale, DC removed).
pub fn audio_from_edges(edges: &[(u64, bool)], timing: &BeeperTiming, sample_rate: u32) -> Vec<f32> {
    let mut blip = Blip::new();
    blip.set_rates(timing.cpu_hz, sample_rate as f64);
    let fl = timing.frame_len as u64;
    let end = edges.last().map_or(0, |e| e.0) + fl / 4;
    let mut out = Vec::new();
    let mut buf = Vec::new();
    let mut i = 0;
    let mut frame = 0u64;
    let amp = 16384;
    while frame * fl <= end {
        while i < edges.len() && edges[i].0 < (frame + 1) * fl {
            let (t, high) = edges[i];
            blip.add_delta((t - frame * fl) as u32, if high { amp } else { -amp });
            i += 1;
        }
        blip.end_frame(timing.frame_len);
        let n = blip.samples_avail();
        buf.resize(n, 0.0);
        blip.read_samples(&mut buf, n, 1);
        out.extend_from_slice(&buf);
        frame += 1;
    }
    out
}

/// The engine's assembler source (labels `beep_play`, `beep_border`, all
/// starting with `beep_`). `org`: an `ORG` line, or none to paste it into a
/// program. About 190 bytes.
pub fn engine_source(org: Option<u16>) -> String {
    let mut s = String::from(
        "; Ferrite beeper effects engine (zx-music).\n\
         ; beep_play: HL = effect; plays it with interrupts off, then returns.\n\
         ; beep_border: border colour 0-7 kept while playing.\n\
         ; Uses AF BC DE HL; keeps IX, IY and the alternate registers.\n\n",
    );
    if let Some(o) = org {
        s.push_str(&format!("        ORG #{o:04X}\n\n"));
    }
    s.push_str(ENGINE);
    s
}

const ENGINE: &str = r#"beep_play:
        push ix
        ld a,i                  ; P/V = interrupts were on
        push af
        di
        ld a,(beep_border)
        and 7
        ld (beep_t_or+1),a
        ld (beep_n_or+1),a
        ld (beep_end+1),a
        ld de,0
        ld (beep_phase),de
        ld de,#ACE1
        ld (beep_lfsr),de
beep_seg:                       ; HL = next segment
        ld a,(hl)
        inc hl
        dec a
        jr z,beep_tone
        dec a
        jr z,beep_noise
        dec a
        jr z,beep_pause
beep_end:
        ld a,0                  ; speaker low, border
        out (#FE),a
        pop af
        jp po,beep_end_di
        ei
beep_end_di:
        pop ix
        ret

beep_tone:                      ; steps, iterations, freq, freq slide, duty, duty slide
        ld a,(hl)
        inc hl
        ld ixh,a
        ld a,(hl)
        inc hl
        ld (beep_t_it+1),a
        ld e,(hl)
        inc hl
        ld d,(hl)
        inc hl
        ld a,(hl)
        inc hl
        ld (beep_t_fs+1),a
        ld a,(hl)
        inc hl
        ld (beep_t_fs+2),a
        ld b,(hl)
        inc hl
        ld a,(hl)
        inc hl
        ld (beep_t_ds+1),a
beep_t_go:
        ld (beep_ptr),hl
        ld hl,(beep_phase)
beep_t_step:
beep_t_it:
        ld c,0
beep_t_loop:                    ; 64 T per iteration
        add hl,de
        ld a,h
        cp b
        sbc a,a                 ; #FF while the phase is below the duty
        and #10
beep_t_or:
        or 0
        out (#FE),a
        dec c
        jr nz,beep_t_loop
        ld a,b
beep_t_ds:
        add a,0                 ; duty slide
        ex de,hl
beep_t_fs:
        ld bc,0                 ; frequency slide
        add hl,bc
        ex de,hl
        ld b,a
        dec ixh
        jp nz,beep_t_step
        ld (beep_phase),hl
        ld hl,(beep_ptr)
        jp beep_seg

beep_pause:                     ; steps, iterations
        ld a,(hl)
        inc hl
        ld ixh,a
        ld a,(hl)
        inc hl
        ld (beep_t_it+1),a
        xor a
        ld d,a
        ld e,a
        ld b,a
        ld (beep_t_fs+1),a
        ld (beep_t_fs+2),a
        ld (beep_t_ds+1),a
        jp beep_t_go

beep_noise:                     ; steps, iterations, period, period slide
        ld a,(hl)
        inc hl
        ld ixh,a
        ld a,(hl)
        inc hl
        ld (beep_n_it+1),a
        ld d,(hl)
        inc hl
        ld a,(hl)
        inc hl
        ld (beep_n_ps+1),a
        ld (beep_ptr),hl
        ld hl,(beep_lfsr)
beep_n_step:
beep_n_it:
        ld e,0
beep_n_loop:                    ; 72 + 13 * period T per iteration
        add hl,hl               ; LFSR x^16+x^5+x^3+x^2+1
        sbc a,a
        and #2D
        xor l
        ld l,a
        ld a,h
        and #10
beep_n_or:
        or 0
        out (#FE),a
        ld b,d
beep_n_wait:
        djnz beep_n_wait
        dec e
        jp nz,beep_n_loop
        ld a,d
beep_n_ps:
        add a,0                 ; period slide
        ld d,a
        dec ixh
        jp nz,beep_n_step
        ld (beep_lfsr),hl
        ld hl,(beep_ptr)
        jp beep_seg

beep_border:
        DB 0
beep_ptr:
        DW 0
beep_phase:
        DW 0
beep_lfsr:
        DW 0
beep_engine_end:
"#;
