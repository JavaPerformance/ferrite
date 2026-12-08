//! AY music for the 48K beeper: [`to_beeper`] reduces a three-channel AY
//! [`Song`] to what the Game Kit's two-voice beeper engine (`b2_`,
//! `games/kit/beep2.asm`) plays well, and [`BeeperSong`] is the result:
//! the engine's song bytes, an assembler/C/BASIC export and a report.
//!
//! What the converter does, frame by frame of the AY version (the
//! reference player's registers, so samples, ornaments, envelopes and
//! effects are all heard as the AY plays them):
//!
//! * **Two voices: melody and bass.** The melody is chosen per row from
//!   the three channels by how much they sound, how loud and how high
//!   they are, how often they start notes and whether they are chord
//!   arpeggios, with a cost for switching (so the melody stays on one
//!   channel through a phrase and moves when another takes it over). The
//!   bass is the lowest other channel that sounds, chosen the same way.
//! * **The third channel**, optionally, as a fast arpeggio folded into a
//!   voice ([`Fold`]): the voice alternates between its own note and the
//!   third channel's, and plays the third channel's whenever its own is
//!   silent.
//! * **Drums.** Notes with noise (or a steep tone drop, a "kick") become
//!   the engine's short drums: kick, snare, hi-hat.
//! * **Volume** becomes pulse width, the beeper's only volume: the width
//!   whose fundamental has the AY level's amplitude (`sin(pi w) =
//!   level`), on a ladder of steps 1.5 dB apart. The hardware envelope's
//!   level is followed frame by frame; a fast periodic envelope (the
//!   "buzzer" bass) is a tone at its own frequency.
//! * **Pitches** are the AY's own (the song's note table at the AY clock),
//!   as phase steps of the engine's 128-T loop: the error of each, in
//!   cents, is in the report. The voices' phases stand still while the
//!   engine works between ticks (its own work, the hook: `hook_t`, the
//!   events on average), so the steps are raised by that share and the
//!   mean pitch is the AY's. Slides and vibrato smaller than a semitone
//!   are rounded to the nearest note.
//!
//! The engine's tick is one AY frame (the song's tempo, by default the
//! 128K's 50.02 Hz so the two versions keep time), its work between ticks
//! is taken from the tick's loops, so the tempo is exact.

use std::collections::HashMap;
use std::fmt::Write;

use crate::model::Song;
use crate::player::Pt3Player;
use crate::tables::ToneTableVariant;

/// The engine's source (the Game Kit module, `games/kit/beep2.asm`).
pub const ENGINE_SOURCE: &str = include_str!("../../../games/kit/beep2.asm");

/// T-states of one sound loop of the engine (both voices).
pub const LOOP_T: u32 = 128;

/// The engine's timing constants (the `B2_*` EQUs of beep2.asm, read
/// from [`ENGINE_SOURCE`]), in T-states.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EngineTiming {
    /// Between one tick's sound loops and the next tick's (the hook's
    /// T-states come on top).
    pub tick: u32,
    /// An event with no fields ...
    pub event: u32,
    /// ... and per note or instrument byte, per drum or ticks byte, per
    /// voice started.
    pub ev_note: u32,
    pub ev_byte: u32,
    pub ev_start: u32,
    pub kick: u32,
    pub snare: u32,
    pub hat: u32,
}

impl EngineTiming {
    /// The constants as the engine's source defines them.
    pub fn of_engine() -> EngineTiming {
        let get = |name: &str| -> u32 {
            for line in ENGINE_SOURCE.lines() {
                let mut w = line.split_whitespace();
                if w.next() == Some(name) && w.next().is_some_and(|e| e.eq_ignore_ascii_case("equ")) {
                    return w.next().and_then(|v| v.parse().ok()).unwrap_or_else(|| panic!("beep2.asm: {name}"));
                }
            }
            panic!("beep2.asm has no {name}")
        };
        EngineTiming {
            tick: get("B2_TICK_T"),
            event: get("B2_EVENT_T"),
            ev_note: get("B2_EV_NOTE"),
            ev_byte: get("B2_EV_BYTE"),
            ev_start: get("B2_EV_START"),
            kick: get("B2_KICK_T"),
            snare: get("B2_SNARE_T"),
            hat: get("B2_HAT_T"),
        }
    }

    /// T-states a drum takes.
    pub fn drum(&self, d: Drum) -> u32 {
        match d {
            Drum::Kick => self.kick,
            Drum::Snare => self.snare,
            Drum::Hat => self.hat,
        }
    }

    /// T-states an event with these flags takes (its drum not included).
    pub fn event_cost(&self, flags: u8) -> u32 {
        let bit = |b: u8| ((flags >> b) & 1) as u32;
        self.event
            + self.ev_note * (bit(0) + bit(1) + bit(2) + bit(3))
            + self.ev_byte * (bit(4) + bit(5))
            + self.ev_start * ((flags & 3 != 0) as u32 + (flags & 12 != 0) as u32)
    }
}

/// The engine's drums.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Drum {
    /// A falling square (about 3 ms).
    Kick = 1,
    /// Noise, then quieter noise (about 2.5 ms).
    Snare = 2,
    /// Short noise (about 0.75 ms).
    Hat = 3,
}

impl Drum {
    pub fn name(self) -> &'static str {
        match self {
            Drum::Kick => "kick",
            Drum::Snare => "snare",
            Drum::Hat => "hat",
        }
    }
}

/// Which channel becomes a voice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    /// Chosen per row (see the module documentation).
    Auto,
    /// Always this AY channel (0 = A).
    Channel(u8),
    /// No voice (bass only).
    Off,
}

/// The third channel folded into a voice as a fast arpeggio.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fold {
    /// Into the bass voice (`true`) or the melody.
    pub into_bass: bool,
    /// Ticks of the voice's own note, then `other` ticks of the third
    /// channel's (when both sound).
    pub own: u8,
    pub other: u8,
}

impl Default for Fold {
    fn default() -> Fold {
        Fold { into_bass: true, own: 1, other: 1 }
    }
}

/// Converter options. `Default` is the automatic conversion for a 48K.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BeeperOptions {
    pub melody: Choice,
    pub bass: Choice,
    /// The third channel as an arpeggio in a voice (`None`: left out).
    pub fold: Option<Fold>,
    /// Noise notes and kicks as the engine's drums (else they are left
    /// out; a kick-like tone stays a tone).
    pub drums: bool,
    /// Pulse width for AY level `l` (0-1): `asin(l^curve) / pi`. 1.0
    /// keeps the AY's dynamics, less than 1 brings quiet notes up.
    pub volume_curve: f64,
    /// Narrowest pulse for a note that sounds (in 1/256 of the period).
    pub min_width: u8,
    /// The target: CPU clock (3 500 000 on the 48K) ...
    pub cpu_hz: f64,
    /// ... and the length of a tick in seconds: the song's frame. The
    /// default is the 128K's frame (70 908 T at 3 546 900 Hz), so the 48K
    /// version keeps time with the AY one.
    pub tick_seconds: f64,
    /// The AY clock the pitches are taken from (1 773 450 Hz: the 128K).
    pub ay_clock: f64,
    /// Loop at the end (from the song's loop position), else stop.
    pub looping: bool,
    /// The hook's T-states the song is tuned for (b2_play's BC; 36 is
    /// b2_anykey's, DE = 0). The voices are silent (their phase stands)
    /// while the engine works between ticks. A short gap (less than half
    /// a note's period) is heard as a slower phase: that note's step is
    /// raised so the mean pitch is the AY's (100 T more or less hook
    /// detunes it by about 2.5 cents). A longer gap (a hook that draws
    /// the screen) is heard as bursts of tone: the step is the AY's pitch
    /// itself.
    pub hook_t: u16,
}

impl Default for BeeperOptions {
    fn default() -> BeeperOptions {
        BeeperOptions {
            melody: Choice::Auto,
            bass: Choice::Auto,
            fold: None,
            drums: true,
            volume_curve: 1.0,
            min_width: 3,
            cpu_hz: 3_500_000.0,
            tick_seconds: 70_908.0 / 3_546_900.0,
            ay_clock: 1_773_450.0,
            looping: true,
            hook_t: 36,
        }
    }
}

/// One step of an instrument: pulse width (0-127, in 1/256 of the
/// period) and note offset from the voice's note.
pub type Step = (u8, i8);

/// An instrument: steps, one a tick, repeating from `loop_start`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Instrument {
    pub steps: Vec<Step>,
    pub loop_start: usize,
}

impl Instrument {
    /// Step `i` (looping).
    pub fn step(&self, i: usize) -> Step {
        if i < self.steps.len() {
            self.steps[i]
        } else {
            let period = self.steps.len() - self.loop_start;
            self.steps[self.loop_start + (i - self.loop_start) % period]
        }
    }

    /// Engine bytes: per step width, note offset and where the next step
    /// is (signed, from that byte).
    pub fn bytes(&self) -> Vec<u8> {
        let mut v = Vec::with_capacity(3 * self.steps.len());
        let n = self.steps.len();
        for (i, &(w, o)) in self.steps.iter().enumerate() {
            v.push(w);
            v.push(o as u8);
            let next = if i + 1 < n { 3 * (i + 1) } else { 3 * self.loop_start };
            v.push((next as i32 - (3 * i + 2) as i32) as i8 as u8);
        }
        v
    }

    /// The longest loop a step's signed byte can reach back over.
    const MAX_LOOP: usize = 42;

    /// The shortest instrument that plays `seq` (and anything after it).
    fn compress(seq: &[Step]) -> Instrument {
        let n = seq.len();
        let mut best = (n, n - 1, 1usize); // (stored steps, loop start, period): hold the last
        for start in 0..n {
            for period in 1..=(n - start).min(Self::MAX_LOOP) {
                if start + period >= best.0 {
                    break;
                }
                if (start + period..n).all(|i| seq[i] == seq[i - period]) {
                    best = (start + period, start, period);
                    break;
                }
            }
        }
        Instrument { steps: seq[..best.0].to_vec(), loop_start: best.1 }
    }

    /// Instrument 0: silence.
    pub fn silent() -> Instrument {
        Instrument { steps: vec![(0, 0)], loop_start: 0 }
    }
}

/// What a voice does at an event: start note `note` (index into the
/// pitch table) with an instrument (0 = silence).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VoiceCmd {
    pub note: u8,
    pub instrument: u8,
}

/// One event of the engine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Event {
    /// Tick it starts at.
    pub tick: u32,
    /// Ticks until the next event (1-255).
    pub wait: u8,
    pub a: Option<VoiceCmd>,
    pub b: Option<VoiceCmd>,
    pub drum: Option<Drum>,
}

/// A pitch of the song: the AY note and the engine's phase step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pitch {
    /// Note number (0 = C-1).
    pub note: u8,
    /// The AY's frequency of that note (the song's note table).
    pub ay_hz: f64,
    /// The engine's phase step and its (mean) frequency: the loops a
    /// tick less the engine's work, the hook (`hook_t`) and the events.
    pub step: u16,
    pub hz: f64,
    /// Error of the beeper's frequency against the AY's, in cents.
    pub cents: f64,
}

/// What a voice plays in a tick (from the encoded song): pitch index and
/// pulse width (0 = silent).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct VoiceTick {
    pub pitch: u8,
    pub width: u8,
}

/// One tick of the encoded song as the engine plays it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Tick {
    pub a: VoiceTick,
    pub b: VoiceTick,
    pub drum: Option<Drum>,
}

/// Which AY channel each voice follows, per row.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ConvertReport {
    /// Frames of one pass of the AY song.
    pub frames: usize,
    /// Rows (row steps) in that pass.
    pub rows: usize,
    /// Per row: the melody's channel (`None`: silent) and the bass's.
    pub melody_rows: Vec<Option<u8>>,
    pub bass_rows: Vec<Option<u8>>,
    /// Per frame: the AY channel the melody voice follows (if it sounds)
    /// and the AY's frequency there (with its slides and vibrato).
    pub melody_frames: Vec<Option<(u8, f64)>>,
    pub bass_frames: Vec<Option<(u8, f64)>>,
    /// Frames in which a third tonal channel sounded and was not played.
    pub dropped_frames: usize,
    /// Drums by kind.
    pub drums: Vec<(Drum, usize)>,
    /// Largest difference between the AY's pitch in a frame (slides,
    /// vibrato, detune) and the nearest note, in cents.
    pub rounding_cents: f64,
    /// Notes with noise that were dropped (`drums: false`).
    pub dropped_drums: usize,
}

impl ConvertReport {
    /// One line per row: `A`/`B`/`C` or `.`, melody then bass.
    pub fn voices_line(&self) -> (String, String) {
        let f = |v: &[Option<u8>]| v.iter().map(|c| c.map_or('.', |c| (b'A' + c) as char)).collect::<String>();
        (f(&self.melody_rows), f(&self.bass_rows))
    }
}

/// A song for the `b2_` engine.
#[derive(Clone, Debug, PartialEq)]
pub struct BeeperSong {
    pub title: String,
    /// Sound loops per tick, in 1/256 loop.
    pub tick_loops: u32,
    pub pitches: Vec<Pitch>,
    pub instruments: Vec<Instrument>,
    pub events: Vec<Event>,
    /// Index of the event the song loops to (`None`: it stops).
    pub loop_event: Option<usize>,
    /// Ticks in one pass.
    pub ticks: u32,
    pub options: BeeperOptions,
    pub report: ConvertReport,
}

/// The AY-3-8912's 16 output levels (zx-sound's table, from ayumi).
pub const AY_LEVELS: [f64; 16] = [
    0.0,
    0.00999465934234,
    0.0144502937362,
    0.0210574502174,
    0.0307011520562,
    0.0455481803616,
    0.0644998855573,
    0.107362478065,
    0.126588845655,
    0.20498970016,
    0.292210269322,
    0.372838941024,
    0.492530708782,
    0.635324635691,
    0.805584802014,
    1.0,
];

/// One channel in one frame, as heard.
#[derive(Clone, Copy, Debug, Default)]
struct ChanFrame {
    /// A tone sounds (tone on, level > 0, an audible frequency): its
    /// frequency.
    tone_hz: Option<f64>,
    /// Noise sounds.
    noise: bool,
    /// The level (0-1).
    level: f64,
}

/// The AY envelope's level (0-1) `t` seconds after shape `shape` was
/// written, with a ramp (16 steps) of `ramp` seconds.
fn envelope_level(shape: u8, t: f64, ramp: f64) -> f64 {
    let step = (t / ramp * 16.0).floor().max(0.0) as u64;
    let (n, k) = (step / 16, (step % 16) as usize);
    let attack = shape & 4 != 0;
    let idx = if shape & 8 == 0 {
        // one ramp, then 0
        if n == 0 { if attack { k } else { 15 - k } } else { 0 }
    } else {
        let hold = shape & 1 != 0;
        let alt = shape & 2 != 0;
        if n == 0 {
            if attack { k } else { 15 - k }
        } else if hold {
            // the end of the first ramp, or its other end with alternate
            let end_high = attack != alt;
            if end_high { 15 } else { 0 }
        } else {
            let up = if alt { attack == (n % 2 == 0) } else { attack };
            if up { k } else { 15 - k }
        }
    };
    AY_LEVELS[idx]
}

/// One note of one channel: frames [start, end).
#[derive(Clone, Copy, Debug)]
struct NoteSpan {
    start: usize,
    end: usize,
    drum: Option<Drum>,
}

/// Convert an AY song (see the module documentation).
// (frame loops index several per-frame tables, with one past the end)
#[allow(clippy::needless_range_loop)]
pub fn to_beeper(song: &Song, opts: &BeeperOptions) -> Result<BeeperSong, String> {
    let module = crate::to_pt3(song).map_err(|e| format!("{e:?}"))?;
    let frames_n = Pt3Player::length_frames(&module, 100_000).max(1);
    // ---- the AY version, frame by frame
    let mut player = Pt3Player::new(&module);
    let version = player.version();
    let table = ToneTableVariant::select(module.get(99).copied().unwrap_or(0), version).periods();
    let note_hz = |n: usize| opts.ay_clock / (16.0 * table[n.min(95)].max(1) as f64);
    let mut chans: Vec<[ChanFrame; 3]> = Vec::with_capacity(frames_n);
    let mut evs = Vec::with_capacity(frames_n);
    let mut noise_period = Vec::with_capacity(frames_n);
    let (mut env_shape, mut env_start) = (0u8, 0usize);
    let frame_s = opts.tick_seconds;
    let mut loop_frame = None;
    for f in 0..frames_n {
        let fr = player.next_frame();
        let ev = player.events();
        if loop_frame.is_none() && ev.position == song.loop_position as usize {
            loop_frame = Some(f);
        }
        if let Some(s) = fr.envelope_shape() {
            env_shape = s;
            env_start = f;
        }
        let r = &fr.regs;
        let env_period = (r[11] as u16 | (r[12] as u16) << 8).max(1) as f64;
        let ramp = 256.0 * env_period / opts.ay_clock;
        let mut cf = [ChanFrame::default(); 3];
        for (c, ch) in cf.iter_mut().enumerate() {
            let vol = r[8 + c];
            let tone_on = r[7] & (1 << c) == 0;
            let noise_on = r[7] & (8 << c) == 0;
            let period = (r[2 * c] as u16 | ((r[2 * c + 1] as u16 & 15) << 8)).max(1) as f64;
            let mut hz = opts.ay_clock / (16.0 * period);
            let mut tone = tone_on;
            let level = if vol & 16 != 0 {
                let periodic = matches!(env_shape, 8 | 10 | 12 | 14);
                let env_hz = if matches!(env_shape, 10 | 14) { 0.5 / ramp } else { 1.0 / ramp };
                if periodic && env_hz >= 25.0 {
                    // a buzzer: the envelope is the waveform
                    if !tone_on {
                        hz = env_hz;
                        tone = true;
                    }
                    0.8
                } else {
                    envelope_level(env_shape, (f - env_start) as f64 * frame_s + frame_s / 2.0, ramp)
                }
            } else {
                AY_LEVELS[vol as usize & 15]
            };
            ch.level = level;
            if level > 0.0 && tone && (16.0..=12_000.0).contains(&hz) {
                ch.tone_hz = Some(hz);
            }
            ch.noise = noise_on && level > 0.0;
        }
        chans.push(cf);
        evs.push(ev);
        noise_period.push(r[6] & 31);
    }
    let loop_frame = loop_frame.unwrap_or(0);
    // nearest note of the table to a frequency, and its error in cents
    let nearest = |hz: f64| -> (u8, f64) {
        let mut best = (0u8, f64::MAX);
        for n in 0..96 {
            let c = 1200.0 * (hz / note_hz(n)).log2();
            if c.abs() < best.1.abs() {
                best = (n as u8, c);
            }
        }
        best
    };

    // ---- notes per channel; drums
    let mut spans: [Vec<NoteSpan>; 3] = Default::default();
    for (c, list) in spans.iter_mut().enumerate() {
        let mut start = None;
        for f in 0..=frames_n {
            let boundary = f == frames_n || evs[f].note_on[c] || evs[f].note_off[c] || (f == 0);
            if boundary {
                if let Some(s) = start.take() {
                    list.push(NoteSpan { start: s, end: f, drum: None });
                }
                if f < frames_n && !evs[f].note_off[c] {
                    start = Some(f);
                }
            }
        }
        for sp in list.iter_mut() {
            let frames = &chans[sp.start..sp.end];
            let audible: Vec<usize> = (0..frames.len()).filter(|&i| frames[i][c].tone_hz.is_some() || frames[i][c].noise).collect();
            if audible.is_empty() {
                continue;
            }
            let first = &audible[..audible.len().min(8)];
            let noisy = first.iter().filter(|&&i| frames[i][c].noise).count();
            let all_noisy = audible.iter().filter(|&&i| frames[i][c].noise).count();
            let span = audible.last().unwrap() - audible[0] + 1;
            if noisy > 0 && (span <= 10 || 2 * all_noisy >= audible.len()) {
                let np: f64 = first.iter().map(|&i| noise_period[sp.start + i] as f64).sum::<f64>() / first.len() as f64;
                let low_tone = first.iter().any(|&i| frames[i][c].tone_hz.is_some_and(|h| h < 160.0));
                sp.drum = Some(if low_tone && np >= 8.0 {
                    Drum::Kick
                } else if np <= 3.0 && span <= 6 {
                    Drum::Hat
                } else {
                    Drum::Snare
                });
            } else if noisy == 0 && span <= 12 {
                // a kick made of tone: a steep drop at the start
                let hz: Vec<f64> = first.iter().filter_map(|&i| frames[i][c].tone_hz).collect();
                if hz.len() >= 3 && 12.0 * (hz[0] / hz.iter().cloned().fold(f64::MAX, f64::min)).log2() >= 7.0 {
                    sp.drum = Some(Drum::Kick);
                }
            }
        }
    }
    // per frame and channel: the tonal note it plays (a span index), if any
    let mut tonal: Vec<[Option<usize>; 3]> = vec![[None; 3]; frames_n];
    let mut drum_at: Vec<Option<Drum>> = vec![None; frames_n];
    let mut report = ConvertReport { frames: frames_n, ..Default::default() };
    let mut drum_count: HashMap<Drum, usize> = HashMap::new();
    for c in 0..3 {
        for (k, sp) in spans[c].iter().enumerate() {
            match sp.drum {
                Some(d) => {
                    if opts.drums {
                        let f = (sp.start..sp.end).find(|&f| chans[f][c].tone_hz.is_some() || chans[f][c].noise).unwrap_or(sp.start);
                        if drum_at[f].is_none_or(|o| d < o) {
                            drum_at[f] = Some(d);
                        }
                    } else {
                        report.dropped_drums += 1;
                    }
                }
                None => {
                    for t in tonal.iter_mut().take(sp.end).skip(sp.start) {
                        t[c] = Some(k);
                    }
                }
            }
        }
    }
    for d in drum_at.iter().flatten() {
        *drum_count.entry(*d).or_default() += 1;
    }
    let mut dc: Vec<(Drum, usize)> = drum_count.into_iter().collect();
    dc.sort();
    report.drums = dc;
    let sounding = |f: usize, c: usize| tonal[f][c].is_some() && chans[f][c].tone_hz.is_some();

    // ---- rows and the choice of channels
    let mut rows: Vec<(usize, usize)> = Vec::new(); // frame ranges
    let mut rs = 0;
    for f in 1..=frames_n {
        if f == frames_n || evs[f].row {
            rows.push((rs, f));
            rs = f;
        }
    }
    report.rows = rows.len();
    struct RowStat {
        presence: f64,
        level: f64,
        pitch: f64,
        onsets: f64,
        arp: f64,
    }
    let stats: Vec<[RowStat; 3]> = rows
        .iter()
        .map(|&(s, e)| {
            std::array::from_fn(|c| {
                let fr: Vec<usize> = (s..e).filter(|&f| sounding(f, c)).collect();
                let n = fr.len().max(1) as f64;
                let level = fr.iter().map(|&f| chans[f][c].level).sum::<f64>() / n;
                let pitch = fr.iter().map(|&f| nearest(chans[f][c].tone_hz.unwrap()).0 as f64).sum::<f64>() / n;
                let arp = fr.iter().filter(|&&f| (nearest(chans[f][c].tone_hz.unwrap()).0 as i32 - evs[f].note[c] as i32).abs() >= 2).count() as f64 / n;
                let onsets = (s..e).filter(|&f| evs[f].note_on[c] && tonal[f][c].is_some()).count() as f64;
                RowStat { presence: fr.len() as f64 / (e - s) as f64, level, pitch, onsets, arp }
            })
        })
        .collect();
    let melody_score = |st: &RowStat| -> f64 {
        if st.presence == 0.0 {
            return 0.0;
        }
        st.presence * (0.3 + st.level) * (0.4 + st.pitch / 48.0) * (1.0 + 0.4 * st.onsets.min(2.0)) * (1.0 - 0.7 * st.arp)
    };
    let bass_score = |st: &RowStat| -> f64 {
        if st.presence == 0.0 {
            return 0.0;
        }
        st.presence * (0.3 + st.level) * (1.0 + ((60.0 - st.pitch) / 24.0).clamp(-0.8, 2.0)) * (1.0 - 0.5 * st.arp)
    };
    // best path through the rows: states 0-2 = channels, 3 = none
    let choose = |score: &dyn Fn(usize, usize) -> f64, allowed: &dyn Fn(usize, usize) -> bool, switch: f64| -> Vec<Option<u8>> {
        let n = rows.len();
        if n == 0 {
            return Vec::new();
        }
        let mut best = vec![[f64::NEG_INFINITY; 4]; n];
        let mut from = vec![[0usize; 4]; n];
        for r in 0..n {
            for s in 0..4 {
                if s < 3 && !allowed(r, s) {
                    continue;
                }
                let gain = if s < 3 { score(r, s) } else { 0.02 };
                if r == 0 {
                    best[r][s] = gain;
                    continue;
                }
                for p in 0..4 {
                    let cost = if p == s { 0.0 } else { switch };
                    let v = best[r - 1][p] - cost + gain;
                    if v > best[r][s] {
                        best[r][s] = v;
                        from[r][s] = p;
                    }
                }
            }
        }
        let mut s = (0..4).max_by(|&a, &b| best[n - 1][a].total_cmp(&best[n - 1][b])).unwrap();
        let mut out = vec![None; n];
        for r in (0..n).rev() {
            out[r] = (s < 3).then_some(s as u8);
            s = from[r][s];
        }
        out
    };
    let typical = stats.iter().flat_map(|r| r.iter().map(melody_score)).fold(0.0, f64::max).max(0.01);
    let melody_rows: Vec<Option<u8>> = match opts.melody {
        Choice::Channel(c) => vec![Some(c.min(2)); rows.len()],
        Choice::Off => vec![None; rows.len()],
        Choice::Auto => choose(&|r, c| melody_score(&stats[r][c]), &|_, _| true, 1.5 * typical),
    };
    let typical_b = stats.iter().flat_map(|r| r.iter().map(bass_score)).fold(0.0, f64::max).max(0.01);
    let bass_rows: Vec<Option<u8>> = match opts.bass {
        Choice::Channel(c) => (0..rows.len()).map(|r| (melody_rows[r] != Some(c.min(2))).then_some(c.min(2))).collect(),
        Choice::Off => vec![None; rows.len()],
        Choice::Auto => choose(&|r, c| bass_score(&stats[r][c]), &|r, c| melody_rows[r] != Some(c as u8), 1.5 * typical_b),
    };
    report.melody_rows = melody_rows.clone();
    report.bass_rows = bass_rows.clone();

    // ---- what each voice plays, frame by frame: (channel, note, width)
    let ladder: Vec<u8> = {
        let mut v: Vec<u8> = (0..40)
            .map(|k| {
                let amp = 10f64.powf(-(k as f64) * 1.5 / 20.0);
                ((amp.asin() / std::f64::consts::PI * 256.0).round() as u8).min(127)
            })
            .filter(|&w| w >= opts.min_width.max(1))
            .collect();
        v.push(opts.min_width.max(1));
        v.sort();
        v.dedup();
        v
    };
    let width_of = |level: f64| -> u8 {
        if level <= 0.0 {
            return 0;
        }
        let w = (level.min(1.0).powf(opts.volume_curve).asin() / std::f64::consts::PI * 256.0).clamp(1.0, 127.0);
        *ladder.iter().min_by(|&&a, &&b| ((a as f64).ln() - w.ln()).abs().total_cmp(&((b as f64).ln() - w.ln()).abs())).unwrap()
    };
    let row_of: Vec<usize> = {
        let mut v = vec![0; frames_n];
        for (r, &(s, e)) in rows.iter().enumerate() {
            for x in v.iter_mut().take(e).skip(s) {
                *x = r;
            }
        }
        v
    };
    // (source channel, note number, width); width 0 = silent
    type Play = Option<(u8, u8, u8)>;
    let mut voice: [Vec<Play>; 2] = [vec![None; frames_n], vec![None; frames_n]];
    let mut rounding = 0.0f64;
    let fold_cycle = opts.fold.map(|f| (f.own.max(1) as usize, f.other.max(1) as usize));
    for f in 0..frames_n {
        let r = row_of[f];
        let chosen = [melody_rows[r], bass_rows[r]];
        let third = (0..3u8).find(|&c| Some(c) != chosen[0] && Some(c) != chosen[1]);
        let play = |c: u8| -> Play {
            let c = c as usize;
            if !sounding(f, c) {
                return None;
            }
            let (n, _) = nearest(chans[f][c].tone_hz.unwrap());
            Some((c as u8, n, width_of(chans[f][c].level)))
        };
        for (v, ch) in chosen.iter().enumerate() {
            let own = ch.and_then(play);
            voice[v][f] = own;
        }
        if let (Some(fold), Some(t)) = (opts.fold, third) {
            let v = if fold.into_bass { 1 } else { 0 };
            let other = play(t);
            if other.is_some() {
                let (own_n, other_n) = fold_cycle.unwrap();
                let phase = f % (own_n + other_n);
                if voice[v][f].is_none() || phase >= own_n {
                    voice[v][f] = other;
                }
            }
        }
        // what is left out, and the rounding of pitches
        for c in 0..3 {
            if sounding(f, c) {
                let (_, cents) = nearest(chans[f][c].tone_hz.unwrap());
                rounding = rounding.max(cents.abs());
            }
        }
        let used = |c: u8| Some(c) == chosen[0] || Some(c) == chosen[1] || (opts.fold.is_some() && Some(c) == third);
        if (0..3u8).any(|c| sounding(f, c as usize) && !used(c)) {
            report.dropped_frames += 1;
        }
    }
    report.rounding_cents = rounding;
    report.melody_frames = (0..frames_n).map(|f| voice[0][f].and_then(|p| chans[f][p.0 as usize].tone_hz.map(|h| (p.0, h)))).collect();
    report.bass_frames = (0..frames_n).map(|f| voice[1][f].and_then(|p| chans[f][p.0 as usize].tone_hz.map(|h| (p.0, h)))).collect();

    // ---- segments: a voice starts a note where its source starts one
    let chosen_at = |f: usize| [melody_rows[row_of[f]], bass_rows[row_of[f]]];
    let third_at = |f: usize| {
        let ch = chosen_at(f);
        (0..3u8).find(|&c| Some(c) != ch[0] && Some(c) != ch[1])
    };
    let starts = |v: usize, f: usize| -> bool {
        if f == 0 || f == loop_frame {
            return true;
        }
        let (now, before) = (chosen_at(f)[v], chosen_at(f - 1)[v]);
        if now != before || now.is_some_and(|c| evs[f].note_on[c as usize]) {
            return true;
        }
        match opts.fold {
            Some(fold) if fold.into_bass == (v == 1) => {
                let (t, t0) = (third_at(f), third_at(f - 1));
                t != t0 || t.is_some_and(|c| evs[f].note_on[c as usize])
            }
            _ => false,
        }
    };
    // segments per voice: (start, end)
    let mut segs: [Vec<(usize, usize)>; 2] = Default::default();
    for (v, list) in segs.iter_mut().enumerate() {
        let mut s = 0;
        for f in 1..=frames_n {
            if f == frames_n || starts(v, f) {
                list.push((s, f));
                s = f;
            }
        }
    }
    // the notes: used note numbers, to index the pitch table from the lowest
    let mut used: Vec<u8> = voice.iter().flatten().flatten().map(|p| p.1).collect();
    used.sort();
    used.dedup();
    let lo = used.first().copied().unwrap_or(45);
    let hi = used.last().copied().unwrap_or(45);
    // instrument sequences
    struct Seg {
        voice: usize,
        start: usize,
        base: Option<u8>,
        seq: Vec<Step>,
    }
    let mut all: Vec<Seg> = Vec::new();
    for (v, list) in segs.iter().enumerate() {
        for &(s, e) in list {
            let base = (s..e).find_map(|f| voice[v][f].map(|p| p.1));
            let seq: Vec<Step> = (s..e)
                .map(|f| match (voice[v][f], base) {
                    (Some(p), Some(b)) => (p.2, (p.1 as i32 - b as i32).clamp(-127, 127) as i8),
                    _ => (0, 0),
                })
                .collect();
            all.push(Seg { voice: v, start: s, base, seq });
        }
    }
    // instruments: longest first, so shorter notes reuse them
    let mut order: Vec<usize> = (0..all.len()).filter(|&i| all[i].base.is_some()).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(all[i].seq.len()));
    let mut instruments: Vec<Instrument> = vec![Instrument::silent()];
    let mut inst_of: HashMap<usize, u8> = HashMap::new();
    for i in order {
        let seq = &all[i].seq;
        let found = instruments.iter().skip(1).position(|ins| seq.iter().enumerate().all(|(k, s)| ins.step(k) == *s)).map(|k| k + 1);
        let k = match found {
            Some(k) => k,
            None => {
                if instruments.len() >= 255 {
                    return Err("more than 255 instruments: the song is too varied for the beeper engine".into());
                }
                instruments.push(Instrument::compress(seq));
                instruments.len() - 1
            }
        };
        inst_of.insert(i, k as u8);
    }
    // ---- events
    let mut at: std::collections::BTreeMap<usize, Event> = std::collections::BTreeMap::new();
    for (i, sg) in all.iter().enumerate() {
        let cmd = match sg.base {
            Some(b) => VoiceCmd { note: b - lo, instrument: inst_of[&i] },
            None => VoiceCmd { note: 0, instrument: 0 },
        };
        let e = at.entry(sg.start).or_insert(Event { tick: sg.start as u32, wait: 0, a: None, b: None, drum: None });
        if sg.voice == 0 {
            e.a = Some(cmd);
        } else {
            e.b = Some(cmd);
        }
    }
    for (f, d) in drum_at.iter().enumerate() {
        if let Some(d) = d {
            at.entry(f).or_insert(Event { tick: f as u32, wait: 0, a: None, b: None, drum: None }).drum = Some(*d);
        }
    }
    at.entry(loop_frame).or_insert(Event { tick: loop_frame as u32, wait: 0, a: None, b: None, drum: None });
    let mut events: Vec<Event> = Vec::new();
    let keys: Vec<usize> = at.keys().copied().collect();
    for (k, &f) in keys.iter().enumerate() {
        let next = keys.get(k + 1).copied().unwrap_or(frames_n);
        let mut e = at[&f];
        let mut t = f;
        loop {
            let w = (next - t).min(255);
            e.tick = t as u32;
            e.wait = w as u8;
            events.push(e);
            t += w;
            if t >= next {
                break;
            }
            e = Event { tick: t as u32, wait: 0, a: None, b: None, drum: None };
        }
    }
    let loop_event = opts.looping.then(|| events.iter().position(|e| e.tick as usize == loop_frame).unwrap());

    // ---- pitches
    // A voice's phase moves only in the sound loop: per tick, the loops
    // left after the engine's work, the hook and (on average over the
    // song) the events, as the engine counts them. Drums are left out:
    // the tone stops for them (a gap, not a pitch). Where the gap is
    // shorter than half the note's period, the strongest line of the
    // sound is at the mean frequency: the step makes the phase move the
    // AY's cycles a tick. Where it is longer, the tone is heard as bursts
    // at the loop's own frequency (the lines 1/tick apart, around it):
    // the step is the AY's pitch.
    let tick_loops = (opts.tick_seconds * opts.cpu_hz / LOOP_T as f64 * 256.0).round() as u32;
    let mut b = BeeperSong { title: song.title.clone(), tick_loops, pitches: Vec::new(), instruments, events, loop_event, ticks: frames_n as u32, options: *opts, report };
    let timing = EngineTiming::of_engine();
    let ev_t: u64 = b.event_flags().iter().map(|&f| timing.event_cost(f) as u64).sum();
    let loops = tick_loops as f64 / 256.0 - (timing.tick as f64 + opts.hook_t as f64 + ev_t as f64 / frames_n.max(1) as f64) / LOOP_T as f64;
    let gap_s = (tick_loops as f64 / 256.0 - loops) * LOOP_T as f64 / opts.cpu_hz;
    let mean_step = loops / opts.tick_seconds / 65536.0; // Hz per unit of step
    let loop_step = opts.cpu_hz / LOOP_T as f64 / 65536.0;
    for n in lo..=hi {
        let ay_hz = note_hz(n as usize);
        let per_step = if ay_hz * gap_s < 0.5 { mean_step } else { loop_step };
        let step = (ay_hz / per_step).round().clamp(1.0, 32767.0) as u16;
        let hz = step as f64 * per_step;
        b.pitches.push(Pitch { note: n, ay_hz, step, hz, cents: 1200.0 * (hz / ay_hz).log2() });
    }
    Ok(b)
}

impl BeeperSong {
    /// The engine's song bytes (see beep2.asm for the format).
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut v = vec![b'B', b'2', self.loop_event.is_some() as u8, (self.tick_loops & 255) as u8];
        v.extend_from_slice(&((self.tick_loops >> 8) as u16).to_le_bytes());
        let header = 14;
        let pitch_at = header;
        let inst_at = pitch_at + 2 * self.pitches.len();
        let env_at = inst_at + 2 * self.instruments.len();
        let mut envs = Vec::new();
        let mut env_offsets = Vec::new();
        for ins in &self.instruments {
            env_offsets.push(env_at + envs.len());
            envs.extend(ins.bytes());
        }
        let ev_at = env_at + envs.len();
        let (stream, loop_off) = self.event_bytes();
        for w in [pitch_at, inst_at, ev_at, ev_at + loop_off] {
            v.extend_from_slice(&(w as u16).to_le_bytes());
        }
        for p in &self.pitches {
            v.extend_from_slice(&p.step.to_le_bytes());
        }
        for o in env_offsets {
            v.extend_from_slice(&(o as u16).to_le_bytes());
        }
        v.extend(envs);
        v.extend(stream);
        v
    }

    /// The event stream and the offset in it of the loop event.
    fn event_bytes(&self) -> (Vec<u8>, usize) {
        let mut out = Vec::new();
        let mut loop_off = 0;
        let (mut wait, mut inst) = (0u8, [None::<u8>; 2]);
        for (i, e) in self.events.iter().enumerate() {
            let fresh = i == 0 || Some(i) == self.loop_event;
            if Some(i) == self.loop_event {
                loop_off = out.len();
            }
            if fresh {
                inst = [None; 2];
                wait = 0;
            }
            let mut flags = 0u8;
            let mut body = Vec::new();
            for (v, cmd) in [e.a, e.b].iter().enumerate() {
                if let Some(VoiceCmd { note, instrument }) = cmd {
                    flags |= 1 << (2 * v);
                    body.push(*note);
                    if inst[v] != Some(*instrument) {
                        flags |= 2 << (2 * v);
                        body.push(*instrument);
                        inst[v] = Some(*instrument);
                    }
                }
            }
            if let Some(d) = e.drum {
                flags |= 16;
                body.push(d as u8);
            }
            if e.wait != wait {
                flags |= 32;
                body.push(e.wait);
                wait = e.wait;
            }
            out.push(flags);
            out.extend(body);
        }
        out.push(0x80);
        (out, loop_off)
    }

    /// Size of the song bytes.
    pub fn size(&self) -> usize {
        self.to_bytes().len()
    }

    /// The song as the engine plays it, tick by tick (one pass), decoded
    /// from the events and instruments.
    pub fn ticks(&self) -> Vec<Tick> {
        let mut out = Vec::with_capacity(self.ticks as usize);
        let mut state = [(0u8, 0usize, 0usize); 2]; // note, instrument, step
        for e in &self.events {
            for (v, cmd) in [e.a, e.b].iter().enumerate() {
                if let Some(VoiceCmd { note, instrument }) = cmd {
                    state[v] = (*note, *instrument as usize, 0);
                }
            }
            for t in 0..e.wait {
                let mut tick = Tick { drum: if t == 0 { e.drum } else { None }, ..Tick::default() };
                for (v, st) in state.iter_mut().enumerate() {
                    let (w, o) = self.instruments[st.1].step(st.2);
                    let vt = VoiceTick { pitch: (st.0 as i32 + o as i32) as u8, width: w };
                    st.2 += 1;
                    if v == 0 { tick.a = vt } else { tick.b = vt }
                }
                out.push(tick);
            }
        }
        out
    }

    /// The flags byte of each event in the stream (for timing).
    pub fn event_flags(&self) -> Vec<u8> {
        let (bytes, _) = self.event_bytes();
        let mut out = Vec::new();
        let mut i = 0;
        while bytes[i] != 0x80 {
            let f = bytes[i];
            out.push(f);
            i += 1 + (0..6).filter(|b| f >> b & 1 != 0).count();
        }
        out
    }

    /// Worst and median pitch error over the notes played, in cents.
    pub fn cents(&self) -> (f64, f64) {
        let mut used = vec![false; self.pitches.len()];
        for t in self.ticks() {
            for v in [t.a, t.b] {
                if v.width > 0 {
                    used[v.pitch as usize] = true;
                }
            }
        }
        let mut c: Vec<f64> = self.pitches.iter().zip(&used).filter(|(_, u)| **u).map(|(p, _)| p.cents.abs()).collect();
        c.sort_by(f64::total_cmp);
        if c.is_empty() {
            return (0.0, 0.0);
        }
        (*c.last().unwrap(), c[c.len() / 2])
    }

    /// Assembler source: `label:` and the song as `db` lines.
    pub fn to_asm(&self, label: &str) -> String {
        let mut s = format!("; {} - b2_ beeper song (zx-music to_beeper): {} bytes\n", self.title, self.size());
        s += &crate::export::bytes_asm(label, &self.to_bytes());
        s
    }

    /// C: `const uint8_t name[] = {...};`
    pub fn to_c(&self, name: &str) -> String {
        let b = self.to_bytes();
        let mut s = format!("/* {} - b2_ beeper song (zx-music to_beeper) */\nconst uint8_t {name}[{}] = {{\n", self.title, b.len());
        for row in b.chunks(16) {
            let _ = writeln!(s, "    {},", row.iter().map(|x| format!("0x{x:02X}")).collect::<Vec<_>>().join(", "));
        }
        s += "};\n";
        s
    }

    /// BASIC: `DIM name(n) AS UByte => {...}`.
    pub fn to_basic(&self, name: &str) -> String {
        let b = self.to_bytes();
        let mut s = format!("' {} - b2_ beeper song (zx-music to_beeper)\nDIM {name}({}) AS UByte => {{ _\n", self.title, b.len() - 1);
        let rows: Vec<String> = b.chunks(16).map(|row| format!("    {}", row.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(", "))).collect();
        s += &rows.join(", _\n");
        s += " _\n}\n";
        s
    }

    /// A short text report.
    pub fn summary(&self) -> String {
        let (worst, median) = self.cents();
        let (m, b) = self.report.voices_line();
        let mut s = String::new();
        let _ = writeln!(s, "{}: {} ticks, {} events, {} instruments, {} pitches, {} bytes", self.title, self.ticks, self.events.len(), self.instruments.len(), self.pitches.len(), self.size());
        let _ = writeln!(s, "pitch error: worst {worst:.2} cents, median {median:.2} (notes rounded from the AY by up to {:.1} cents)", self.report.rounding_cents);
        let _ = writeln!(s, "melody per row: {m}");
        let _ = writeln!(s, "bass per row:   {b}");
        let drums: Vec<String> = self.report.drums.iter().map(|(d, n)| format!("{n} {}", d.name())).collect();
        let _ = writeln!(s, "drums: {}; third-channel frames left out: {}", if drums.is_empty() { "none".into() } else { drums.join(", ") }, self.report.dropped_frames);
        s
    }

    /// A program for previews and tests: the engine at `org`, the song
    /// after it, and a driver at `start` that plays it (`b2_play` with
    /// DE = 0: b2_anykey, 36 T, the default `hook_t`) until it ends or a
    /// key stops it, then `JR $` at `done` (interrupts on).
    pub fn program_source(&self, org: u16) -> String {
        let mut s = format!(
            "        org {org}\nstart:  di\n        ld sp,0\n        ld hl,song\n        ld de,0                 ; b2_anykey: a key stops it\n        call b2_play\ndone:   jr done\n"
        );
        s += ENGINE_SOURCE;
        s += "\n";
        s += &self.to_asm("song");
        s
    }
}
