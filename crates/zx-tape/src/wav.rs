//! RIFF/WAVE audio turned into edges with a Schmitt trigger, and any tape
//! rendered as RIFF/WAVE audio ([`render`], `Tape::to_wav`).
//!
//! Supported: PCM 8-bit (unsigned), 16/24/32-bit (signed), IEEE float
//! 32/64-bit, WAVE_FORMAT_EXTENSIBLE with those; any number of channels
//! (averaged to mono).
//!
//! Trigger: the signal is compared with `centre ± hysteresis`, where the
//! centre is the midpoint of a peak/trough envelope (instant attack, 20 ms
//! release towards the signal) and the hysteresis is 1/8 of the envelope's
//! peak-to-peak span, but at least 2 % of full scale. This copes with
//! unipolar or DC-shifted recordings, quiet passages, and long constant
//! levels in generated square waves. The crossing time is interpolated
//! linearly between the two samples around it, to 1/256 of a sample.

use crate::block::{Block, RleBlock, T35};
use crate::describe::{info, seconds};
use crate::generator::{Gen, Raw};
use crate::reader::{le16, le32};
use crate::{ArchiveInfo, Tape, TapeError, TapeFormat};

/// Sub-sample resolution of the edge times.
pub(crate) const SUBSAMPLE: u32 = 256;
const RELEASE_S: f64 = 0.020;
const MIN_HYSTERESIS: f64 = 0.02;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Encoding {
    Unsigned8,
    Signed16,
    Signed24,
    Signed32,
    Float32,
    Float64,
}

pub(crate) fn parse(data: &[u8]) -> Result<Tape, TapeError> {
    let err = |m: &str| TapeError::new(format!("WAV: {m}"));
    let mut pos = 12;
    let mut fmt: Option<&[u8]> = None;
    let mut samples: Option<&[u8]> = None;
    while data.len() - pos >= 8 {
        let id = &data[pos..pos + 4];
        let size = le32(&data[pos + 4..]) as usize;
        let start = pos + 8;
        // Streaming writers leave the data size as 0 or 0xFFFFFFFF.
        let end = start.saturating_add(size).min(data.len());
        match id {
            b"fmt " => fmt = Some(&data[start..end]),
            b"data" => {
                let end = if size == 0 { data.len() } else { end };
                samples = Some(&data[start..end]);
            }
            _ => {}
        }
        if samples.is_some() && fmt.is_some() {
            break;
        }
        pos = start.saturating_add(size).saturating_add(size & 1);
        if pos >= data.len() {
            break;
        }
    }
    let fmt = fmt.ok_or_else(|| err("no fmt chunk"))?;
    let samples = samples.ok_or_else(|| err("no data chunk"))?;
    if fmt.len() < 16 {
        return Err(err("fmt chunk too short"));
    }
    let mut tag = le16(fmt);
    let channels = le16(&fmt[2..]) as usize;
    let rate = le32(&fmt[4..]);
    let block_align = le16(&fmt[12..]) as usize;
    let bits = le16(&fmt[14..]);
    if tag == 0xFFFE {
        if fmt.len() < 26 {
            return Err(err("extensible fmt chunk too short"));
        }
        tag = le16(&fmt[24..]);
    }
    let enc = match (tag, bits) {
        (1, 8) => Encoding::Unsigned8,
        (1, 16) => Encoding::Signed16,
        (1, 24) => Encoding::Signed24,
        (1, 32) => Encoding::Signed32,
        (3, 32) => Encoding::Float32,
        (3, 64) => Encoding::Float64,
        _ => {
            return Err(err(&format!(
                "unsupported sample format {tag}, {bits} bits"
            )));
        }
    };
    if channels == 0 || rate == 0 || rate > u32::MAX / SUBSAMPLE {
        return Err(err("bad channel count or sample rate"));
    }
    let width = (bits as usize).div_ceil(8);
    // Frames are `block_align` bytes; some writers leave it 0.
    let frame = block_align.max(width * channels);
    let n = samples.len() / frame;
    let sample = |i: usize| -> f64 {
        let f = &samples[i * frame..];
        let mut sum = 0.0;
        for c in 0..channels {
            let s = &f[c * width..];
            sum += match enc {
                Encoding::Unsigned8 => (s[0] as f64 - 128.0) / 128.0,
                Encoding::Signed16 => i16::from_le_bytes([s[0], s[1]]) as f64 / 32768.0,
                Encoding::Signed24 => {
                    (i32::from_le_bytes([0, s[0], s[1], s[2]]) >> 8) as f64 / 8_388_608.0
                }
                Encoding::Signed32 => {
                    i32::from_le_bytes([s[0], s[1], s[2], s[3]]) as f64 / 2_147_483_648.0
                }
                Encoding::Float32 => f32::from_le_bytes([s[0], s[1], s[2], s[3]]) as f64,
                Encoding::Float64 => {
                    f64::from_le_bytes([s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7]])
                }
            };
        }
        sum / channels as f64
    };
    let (initial, pulses) = edges(n, rate, sample);
    let desc = format!(
        "{} Hz {}-bit {}, {}, {} pulses",
        rate,
        bits,
        match channels {
            1 => "mono".to_string(),
            2 => "stereo".to_string(),
            c => format!("{c} channels"),
        },
        seconds(n as u64, rate),
        pulses.len()
    );
    let block = Block::Rle(RleBlock {
        rate: rate * SUBSAMPLE,
        pause_ms: 0,
        initial: Some(initial),
        pulses,
    });
    Ok(Tape::new(
        TapeFormat::Wav,
        vec![block],
        vec![info("WAV recording", desc, false)],
        ArchiveInfo::default(),
        Vec::new(),
    ))
}

/// Run the Schmitt trigger over `n` samples. Returns the initial level and
/// the pulse lengths in 1/[`SUBSAMPLE`] sample units (levels alternate).
pub(crate) fn edges(n: usize, rate: u32, sample: impl Fn(usize) -> f64) -> (bool, Vec<u32>) {
    let mut pulses = Vec::new();
    if n == 0 {
        return (false, pulses);
    }
    let release = (1.0 / (rate as f64 * RELEASE_S)).min(1.0);
    let x0 = sample(0);
    let (mut hi, mut lo) = (x0, x0);
    let mut state = x0 > MIN_HYSTERESIS;
    let initial = state;
    let mut prev = x0;
    let mut last_edge: u64 = 0;
    let sub = SUBSAMPLE as f64;
    let push = |pulses: &mut Vec<u32>, mut d: u64| {
        // Longer than u32: split with zero-length pulses (which keep the level).
        while d > u32::MAX as u64 {
            pulses.push(u32::MAX);
            pulses.push(0);
            d -= u32::MAX as u64;
        }
        pulses.push(d as u32);
    };
    for i in 1..n {
        let x = sample(i);
        let centre = (hi + lo) * 0.5;
        let h = ((hi - lo) * 0.125).max(MIN_HYSTERESIS);
        let threshold = if state { centre - h } else { centre + h };
        let flip = if state { x < threshold } else { x > threshold };
        if flip {
            let f = if x != prev {
                ((threshold - prev) / (x - prev)).clamp(0.0, 1.0)
            } else {
                1.0
            };
            let t = ((((i - 1) as f64) + f) * sub).round() as u64;
            let t = t.max(last_edge);
            push(&mut pulses, t - last_edge);
            last_edge = t;
            state = !state;
        }
        if x > hi {
            hi = x;
        } else {
            hi += (x - hi) * release;
        }
        if x < lo {
            lo = x;
        } else {
            lo += (x - lo) * release;
        }
        prev = x;
    }
    push(&mut pulses, n as u64 * SUBSAMPLE as u64 - last_edge);
    (initial, pulses)
}

// ------------------------------------------------------------------ writing

/// How [`Tape::to_wav`](crate::Tape::to_wav) renders a tape as audio.
///
/// The defaults suit playing the file into a Spectrum's EAR socket from a
/// phone or a PC: 44.1 kHz, 16-bit, mono, peaks at 90 % of full scale, half
/// a second of silence before and after.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WavOptions {
    /// Sample rate in Hz (44 100 and 48 000 are the usual ones; 8 000 to
    /// 192 000 are accepted).
    pub rate: u32,
    /// 8 (unsigned) or 16 (signed) bits per sample.
    pub bits: u16,
    /// Peak level as a fraction of full scale (0.05 - 1.0). The low level
    /// is the negative of the high one.
    pub level: f32,
    /// Silence (low level) before the first block, in milliseconds.
    pub lead_ms: u32,
    /// Silence where the tape stops itself ("pause 0", block 0x20 with 0,
    /// PZX STOP): a real tape deck would be stopped there; in the file the
    /// tape simply goes on after it.
    pub stop_ms: u32,
    /// Silence after the last block.
    pub tail_ms: u32,
}

impl Default for WavOptions {
    fn default() -> Self {
        WavOptions { rate: 44_100, bits: 16, level: 0.9, lead_ms: 500, stop_ms: 2000, tail_ms: 500 }
    }
}

/// The longest audio [`render`] writes (an endless TZX loop would
/// otherwise never finish): two hours (a C90 cassette holds 45 minutes a
/// side).
const MAX_SECONDS: u64 = 2 * 3600;
/// Sub-sample resolution of the edge positions while rendering.
const OUT_SUB: u64 = 1 << 12;

/// Render `tape` as a RIFF/WAVE file (PCM, mono). The signal is the one
/// the player gives (every format reduced to levels, TZX flow control
/// followed, standard timings for TAP blocks, turbo, pure tone, pulse and
/// data blocks as written, pauses), starting and ending low. Each sample
/// is the mean level over its interval (a box filter), so an edge between
/// two samples gives an intermediate value and its position survives to
/// within a fraction of a sample. TZX block 0x2A ("stop the tape in 48K
/// mode") is ignored: the file plays on, as for a 128K.
pub(crate) fn render(tape: &Tape, o: &WavOptions) -> Result<Vec<u8>, TapeError> {
    let err = |m: String| TapeError::new(format!("WAV: {m}"));
    if !(8_000..=192_000).contains(&o.rate) {
        return Err(err(format!("sample rate {} Hz (8000-192000)", o.rate)));
    }
    if o.bits != 8 && o.bits != 16 {
        return Err(err(format!("{} bits per sample (8 or 16)", o.bits)));
    }
    if !(o.level.is_finite() && (0.05..=1.0).contains(&o.level)) {
        return Err(err(format!("level {} (0.05-1.0)", o.level)));
    }
    let (lo, hi) = if o.bits == 8 {
        let a = (127.0 * o.level).round() as i32;
        (128 - a, 128 + a)
    } else {
        let a = (32767.0 * o.level).round() as i32;
        (-a, a)
    };
    let limit = MAX_SECONDS * o.rate as u64 * OUT_SUB;
    let ms = |m: u32| m as u64 * o.rate as u64 * OUT_SUB / 1000;
    // Twice: the length first (an endless loop is an error before any
    // memory is taken), then the samples.
    let mut out = Pcm { data: Vec::new(), bits: o.bits, lo, hi, acc: 0, pos: 0, count_only: true };
    for pass in 0..2 {
        out.level(false, ms(o.lead_ms));
        let mut g = Gen::new(T35 as u64 * 1000, false);
        // Exact scaling of source units to sub-samples, the remainder
        // carried (as the player scales to T-states).
        let (mut den, mut frac) = (T35 as u128, 0u128);
        loop {
            match g.next_raw(tape) {
                Raw::Seg { level, dur, base, .. } => {
                    let d = base as u128;
                    if d != den {
                        frac = frac * d / den;
                        den = d;
                    }
                    let total = dur as u128 * o.rate as u128 * OUT_SUB as u128 + frac;
                    frac = total % den;
                    out.level(level, (total / den).min(limit as u128 + 1) as u64);
                }
                Raw::Stop => out.level(false, ms(o.stop_ms)),
                Raw::End => break,
            }
            if out.pos > limit {
                return Err(err(format!("the tape plays for more than {} hours (an endless loop?)", MAX_SECONDS / 3600)));
            }
        }
        if pass == 0 {
            let n = (out.pos + ms(o.tail_ms)).div_ceil(OUT_SUB) as usize;
            out = Pcm { data: Vec::with_capacity(n * (o.bits / 8) as usize), bits: o.bits, lo, hi, acc: 0, pos: 0, count_only: false };
        }
    }
    out.level(false, ms(o.tail_ms));
    out.flush();
    let mut f = Vec::with_capacity(out.data.len() + 44);
    let bytes = (o.bits / 8) as u32;
    f.extend_from_slice(b"RIFF");
    f.extend_from_slice(&(36 + out.data.len() as u32).to_le_bytes());
    f.extend_from_slice(b"WAVEfmt ");
    f.extend_from_slice(&16u32.to_le_bytes());
    f.extend_from_slice(&1u16.to_le_bytes()); // PCM
    f.extend_from_slice(&1u16.to_le_bytes()); // mono
    f.extend_from_slice(&o.rate.to_le_bytes());
    f.extend_from_slice(&(o.rate * bytes).to_le_bytes());
    f.extend_from_slice(&(bytes as u16).to_le_bytes());
    f.extend_from_slice(&o.bits.to_le_bytes());
    f.extend_from_slice(b"data");
    f.extend_from_slice(&(out.data.len() as u32).to_le_bytes());
    f.extend_from_slice(&out.data);
    Ok(f)
}

/// The samples being written: `pos` in 1/[`OUT_SUB`] samples, `acc` the
/// high time inside the current sample.
struct Pcm {
    data: Vec<u8>,
    bits: u16,
    lo: i32,
    hi: i32,
    acc: u64,
    pos: u64,
    /// Only count the time (the first pass).
    count_only: bool,
}

impl Pcm {
    fn level(&mut self, high: bool, mut len: u64) {
        if self.count_only {
            self.pos += len;
            return;
        }
        while len > 0 {
            let room = OUT_SUB - self.pos % OUT_SUB;
            if room == OUT_SUB && len >= OUT_SUB {
                // Whole samples at one level.
                let n = len / OUT_SUB;
                let v = if high { self.hi } else { self.lo };
                for _ in 0..n {
                    self.push(v);
                }
                self.pos += n * OUT_SUB;
                len -= n * OUT_SUB;
                continue;
            }
            let step = len.min(room);
            if high {
                self.acc += step;
            }
            self.pos += step;
            len -= step;
            if self.pos.is_multiple_of(OUT_SUB) {
                self.emit();
            }
        }
    }

    fn emit(&mut self) {
        let v = self.lo + ((self.hi - self.lo) as i64 * self.acc as i64 / OUT_SUB as i64) as i32;
        self.push(v);
        self.acc = 0;
    }

    fn flush(&mut self) {
        if !self.pos.is_multiple_of(OUT_SUB) {
            self.pos += OUT_SUB - self.pos % OUT_SUB;
            self.emit();
        }
    }

    fn push(&mut self, v: i32) {
        if self.bits == 8 {
            self.data.push(v as u8);
        } else {
            self.data.extend_from_slice(&(v as i16).to_le_bytes());
        }
    }
}
