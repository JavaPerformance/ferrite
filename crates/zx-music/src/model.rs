//! The song model: what a tracker edits. It maps one to one onto Pro
//! Tracker 3 / Vortex Tracker II modules (see `pt3.rs` for the encoding).

use std::fmt;

/// Highest pattern number: the position list stores `pattern * 3` in a
/// byte and 255 ends it.
pub const MAX_PATTERN: usize = 84;
/// Rows per pattern (Pro Tracker 3 itself allows 64, Vortex Tracker 256).
pub const MAX_ROWS: usize = 256;
/// Ticks per sample: players address the sample with `position * 4` in a
/// byte.
pub const MAX_SAMPLE_LEN: usize = 64;
/// Offsets per ornament.
pub const MAX_ORNAMENT_LEN: usize = 255;
/// Entries in the position list.
pub const MAX_POSITIONS: usize = 255;

/// A whole module.
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Song {
    /// Up to 32 characters each.
    pub title: String,
    pub author: String,
    /// Pro Tracker version digit: 3.`version`. Players change behaviour
    /// with it: 3 or lower selects the old note tables, 4 or lower the old
    /// volume table, 6 and higher make a portamento start from the current
    /// slide, 7 and higher make a glissando with delay 0 step once.
    /// Vortex Tracker II writes 6 (or 5 / 7 for its PT 3.5 / 3.7 modes).
    pub version: u8,
    /// Write the header as "Vortex Tracker II 1.0 module: " instead of
    /// "ProTracker 3.x compilation of " (players then use version 6).
    pub vortex_header: bool,
    /// Note table number 0-3 (see [`ToneTable`]).
    pub tone_table: u8,
    /// Frames per row at the start (1-255; the speed effect changes it).
    pub speed: u8,
    /// Pattern numbers in play order.
    pub order: Vec<u8>,
    /// Index in `order` where the song continues after the end.
    pub loop_position: u8,
    /// Pattern `n` is `patterns[n]` (0..=84). Patterns not in the order
    /// list are kept in the module too.
    pub patterns: Vec<Pattern>,
    /// Samples 1-31 (`samples[0]` is unused and must be `None`).
    #[cfg_attr(feature = "serde", serde(default, skip_serializing_if = "Vec::is_empty"))]
    pub samples: Vec<Option<Sample>>,
    /// Ornaments 0-15. `None` for ornament 0 means the standard empty one
    /// (one offset of 0); a note uses ornament 0 until told otherwise.
    #[cfg_attr(feature = "serde", serde(default, skip_serializing_if = "Vec::is_empty"))]
    pub ornaments: Vec<Option<Ornament>>,
}

/// Note table numbers as stored in the header.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum ToneTable {
    ProTracker = 0,
    SoundTracker = 1,
    /// "ASM or PSC" (1.75 MHz): Vortex Tracker's default.
    AsmPsc = 2,
    /// "Real sound" (natural tuning).
    Real = 3,
}

impl Default for Song {
    fn default() -> Self {
        Song {
            title: String::new(),
            author: String::new(),
            version: 6,
            vortex_header: false,
            tone_table: ToneTable::AsmPsc as u8,
            speed: 3,
            order: vec![0],
            loop_position: 0,
            patterns: vec![Pattern::new(64)],
            samples: vec![None; 32],
            ornaments: vec![None; 16],
        }
    }
}

/// Rows of three channels. All channels have the same length.
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Pattern {
    pub rows: Vec<Row>,
}

impl Pattern {
    pub fn new(rows: usize) -> Pattern {
        Pattern { rows: vec![Row::default(); rows] }
    }
}

/// One row: the three channels plus the two things the AY has only once.
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Row {
    /// Envelope period (R11/R12) for the channels that set an envelope
    /// shape on this row.
    pub envelope_period: u16,
    /// Noise period base 0-31, from this row to the end of the pattern
    /// (each pattern starts with 0). Samples add their noise offset to it.
    pub noise: Option<u8>,
    pub cells: [Cell; 3],
}

/// One channel of one row. Every field is optional: what is not given
/// keeps its previous value.
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Cell {
    pub note: Note,
    /// Sample 1-31. Changes the sample at once (without restarting it).
    pub sample: Option<u8>,
    /// Ornament 0-15; restarts the ornament.
    pub ornament: Option<u8>,
    /// Envelope shape (writes R13 and restarts the hardware envelope) or
    /// envelope off; either restarts the ornament.
    pub envelope: Option<EnvelopeCmd>,
    /// Channel volume 1-15 (15 at the start).
    pub volume: Option<u8>,
    pub effect: Option<Effect>,
}

impl Cell {
    pub fn is_empty(&self) -> bool {
        *self == Cell::default()
    }

    /// A note with a sample, the most common cell.
    pub fn note(note: u8, sample: u8) -> Cell {
        Cell { note: Note::On(note), sample: Some(sample), ..Cell::default() }
    }
}

#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Note {
    /// No note: the channel goes on as it was.
    #[default]
    Empty,
    /// Note 0-95 (C-1 .. B-8): restarts the sample, ornament and slides.
    On(u8),
    /// Note off (`R--`): silences the channel.
    Off,
}

/// Note number from name and octave: `note_number("C#", 4)`; octaves 1-8.
pub fn note_number(name: &str, octave: u8) -> Option<u8> {
    let i = NOTE_NAMES.iter().position(|&n| n.eq_ignore_ascii_case(name))?;
    let n = (octave.checked_sub(1)? as usize) * 12 + i;
    (n < 96).then_some(n as u8)
}

/// `C-1` .. `B-8` (the convention of Pro Tracker / Vortex Tracker).
pub fn note_name(note: u8) -> String {
    let n = note.min(95) as usize;
    format!("{}{}", NOTE_NAMES[n % 12], n / 12 + 1)
}

pub(crate) const NOTE_NAMES: [&str; 12] = ["C-", "C#", "D-", "D#", "E-", "F-", "F#", "G-", "G#", "A-", "A#", "B-"];

#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EnvelopeCmd {
    /// The hardware envelope off for this channel (samples can no longer
    /// switch it on).
    Off,
    /// AY envelope shape 1-15 (R13), using the row's `envelope_period`;
    /// samples whose ticks have envelope on then use it. Shape 15 needs a
    /// sample in the same cell (or an earlier one in the pattern).
    Shape(u8),
    /// Writes shape 1-15 and the period like `Shape`, but leaves this
    /// channel's envelope off (what an envelope command followed by an
    /// "envelope off" in the same event does; some tools write that).
    ShapeOnly(u8),
}

/// The effect column (one per channel and row).
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    /// Slide the tone period by `step` every `delay` frames (positive step
    /// = longer period = lower pitch). Vortex Tracker effects 1 (+) and 2
    /// (-). Delay 0 never steps, except in version 7+ where it steps once.
    Glissando { delay: u8, step: i16 },
    /// Slide from the previous note to this row's note by `step` every
    /// `delay` frames, then hold it (effect 3).
    Portamento { delay: u8, step: u8 },
    /// Continue the sample from tick `n` (effect 4).
    SampleOffset(u8),
    /// Continue the ornament from position `n` (effect 5).
    OrnamentOffset(u8),
    /// Gate the channel: `on` frames sounding, `off` frames silent, repeat
    /// (effect 6, "vibrato" in Pro Tracker's terms). Also stops a slide.
    OnOff { on: u8, off: u8 },
    /// Add `step` to the envelope period every `delay` frames (effects 9
    /// (+) and A (-)); a new envelope shape stops it.
    EnvelopeSlide { delay: u8, step: i16 },
    /// Frames per row from now on, 1-255 (effect B).
    Speed(u8),
}

/// An instrument: one tick per frame, looping from `loop_start` to the end.
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sample {
    pub loop_start: u8,
    pub ticks: Vec<SampleTick>,
}

impl Sample {
    /// A sample with one tick played forever.
    pub fn constant(tick: SampleTick) -> Sample {
        Sample { loop_start: 0, ticks: vec![tick] }
    }
}

/// One frame of a sample.
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SampleTick {
    /// Added to the note's tone period.
    pub tone: i16,
    /// Keep the sum as the new base (`tone` then accumulates every tick).
    pub tone_accumulate: bool,
    /// Amplitude 0-15 (scaled by the channel volume).
    pub volume: u8,
    pub volume_slide: VolumeSlide,
    /// Mixer: tone and noise on for this channel.
    pub tone_on: bool,
    pub noise_on: bool,
    /// Use the hardware envelope (if the channel has one).
    pub envelope_on: bool,
    /// -16..=15. With noise on: added to the noise period (mod 32). With
    /// noise off: added to the envelope period.
    pub offset: i8,
    /// Keep the sum as the new noise / envelope offset base.
    pub offset_accumulate: bool,
}

impl Default for SampleTick {
    /// A plain full-volume tone.
    fn default() -> Self {
        SampleTick {
            tone: 0,
            tone_accumulate: false,
            volume: 15,
            volume_slide: VolumeSlide::None,
            tone_on: true,
            noise_on: false,
            envelope_on: false,
            offset: 0,
            offset_accumulate: false,
        }
    }
}

impl SampleTick {
    /// A tone tick at `volume`.
    pub fn tone(volume: u8) -> SampleTick {
        SampleTick { volume, ..SampleTick::default() }
    }

    /// Silence (tone and noise off, amplitude 0).
    pub fn silent() -> SampleTick {
        SampleTick { volume: 0, tone_on: false, ..SampleTick::default() }
    }

    /// The 4 bytes of a PT3 sample tick.
    pub fn to_bytes(&self) -> [u8; 4] {
        let mut b0 = ((self.offset as u8) & 31) << 1;
        if !self.envelope_on {
            b0 |= 1;
        }
        match self.volume_slide {
            VolumeSlide::None => {}
            VolumeSlide::Up => b0 |= 0xC0,
            VolumeSlide::Down => b0 |= 0x80,
        }
        let mut b1 = self.volume & 15;
        if !self.tone_on {
            b1 |= 0x10;
        }
        if self.offset_accumulate {
            b1 |= 0x20;
        }
        if self.tone_accumulate {
            b1 |= 0x40;
        }
        if !self.noise_on {
            b1 |= 0x80;
        }
        let t = self.tone as u16;
        [b0, b1, t as u8, (t >> 8) as u8]
    }

    pub fn from_bytes(b: [u8; 4]) -> SampleTick {
        let raw = (b[0] >> 1) & 31;
        SampleTick {
            tone: u16::from_le_bytes([b[2], b[3]]) as i16,
            tone_accumulate: b[1] & 0x40 != 0,
            volume: b[1] & 15,
            volume_slide: match b[0] & 0xC0 {
                0xC0 => VolumeSlide::Up,
                0x80 => VolumeSlide::Down,
                _ => VolumeSlide::None,
            },
            tone_on: b[1] & 0x10 == 0,
            noise_on: b[1] & 0x80 == 0,
            envelope_on: b[0] & 1 == 0,
            offset: if raw & 16 != 0 { raw as i8 - 32 } else { raw as i8 },
            offset_accumulate: b[1] & 0x20 != 0,
        }
    }
}

#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum VolumeSlide {
    #[default]
    None,
    /// +1 per tick (up to +15 over the sample's amplitude).
    Up,
    /// -1 per tick.
    Down,
}

/// Per-frame note offsets (arpeggios), looping from `loop_start`.
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ornament {
    pub loop_start: u8,
    pub offsets: Vec<i8>,
}

impl Ornament {
    /// The standard ornament 0: no offset.
    pub fn empty() -> Ornament {
        Ornament { loop_start: 0, offsets: vec![0] }
    }

    /// An arpeggio looping over `offsets`.
    pub fn arpeggio(offsets: &[i8]) -> Ornament {
        Ornament { loop_start: 0, offsets: offsets.to_vec() }
    }
}

/// A problem that makes a song impossible to write as a module.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValidationError {
    pub message: String,
}

impl fmt::Display for ValidationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ValidationError {}

impl Song {
    /// Everything that would make the module invalid (empty = fine).
    pub fn validate(&self) -> Vec<ValidationError> {
        let mut errs = Vec::new();
        let mut err = |m: String| errs.push(ValidationError { message: m });
        if self.title.chars().count() > 32 {
            err("title longer than 32 characters".into());
        }
        if self.author.chars().count() > 32 {
            err("author longer than 32 characters".into());
        }
        if self.version > 9 {
            err(format!("version digit {} is not 0-9", self.version));
        }
        if self.tone_table > 3 {
            err(format!("note table {} is not 0-3", self.tone_table));
        }
        if self.speed == 0 {
            err("speed 0".into());
        }
        if self.order.is_empty() || self.order.len() > MAX_POSITIONS {
            err(format!("{} positions (1-{MAX_POSITIONS})", self.order.len()));
        }
        if self.loop_position as usize >= self.order.len().max(1) {
            err(format!("loop position {} beyond the order list", self.loop_position));
        }
        if self.patterns.is_empty() || self.patterns.len() > MAX_PATTERN + 1 {
            err(format!("{} patterns (1-{})", self.patterns.len(), MAX_PATTERN + 1));
        }
        for (i, &p) in self.order.iter().enumerate() {
            if p as usize >= self.patterns.len() {
                err(format!("position {i} plays pattern {p}, which does not exist"));
            }
        }
        if self.samples.len() != 32 || self.ornaments.len() != 16 {
            err("there must be 32 sample and 16 ornament slots".into());
        }
        if self.samples.first().is_some_and(|s| s.is_some()) {
            err("sample 0 cannot be used".into());
        }
        for (i, s) in self.samples.iter().enumerate() {
            let Some(s) = s else { continue };
            if s.ticks.is_empty() || s.ticks.len() > MAX_SAMPLE_LEN {
                err(format!("sample {i}: {} ticks (1-{MAX_SAMPLE_LEN})", s.ticks.len()));
            }
            if s.loop_start as usize >= s.ticks.len().max(1) {
                err(format!("sample {i}: loop {} beyond the end", s.loop_start));
            }
            for (k, t) in s.ticks.iter().enumerate() {
                if t.volume > 15 || !(-16..=15).contains(&t.offset) {
                    err(format!("sample {i} tick {k}: volume or offset out of range"));
                }
            }
        }
        for (i, o) in self.ornaments.iter().enumerate() {
            let Some(o) = o else { continue };
            if o.offsets.is_empty() || o.offsets.len() > MAX_ORNAMENT_LEN {
                err(format!("ornament {i}: {} offsets (1-{MAX_ORNAMENT_LEN})", o.offsets.len()));
            }
            if o.loop_start as usize >= o.offsets.len().max(1) {
                err(format!("ornament {i}: loop {} beyond the end", o.loop_start));
            }
        }
        for (pi, p) in self.patterns.iter().enumerate() {
            if p.rows.is_empty() || p.rows.len() > MAX_ROWS {
                err(format!("pattern {pi}: {} rows (1-{MAX_ROWS})", p.rows.len()));
            }
            for (ri, row) in p.rows.iter().enumerate() {
                let at = |c: usize| format!("pattern {pi} row {ri} channel {}", (b'A' + c as u8) as char);
                if row.noise.is_some_and(|n| n > 31) {
                    err(format!("pattern {pi} row {ri}: noise above 31"));
                }
                for (c, cell) in row.cells.iter().enumerate() {
                    if let Note::On(n) = cell.note
                        && n > 95
                    {
                        err(format!("{}: note {n} above 95", at(c)));
                    }
                    if cell.sample.is_some_and(|s| s == 0 || s > 31) {
                        err(format!("{}: sample not 1-31", at(c)));
                    }
                    if cell.ornament.is_some_and(|o| o > 15) {
                        err(format!("{}: ornament not 0-15", at(c)));
                    }
                    if cell.volume.is_some_and(|v| v == 0 || v > 15) {
                        err(format!("{}: volume not 1-15", at(c)));
                    }
                    if let Some(EnvelopeCmd::Shape(s) | EnvelopeCmd::ShapeOnly(s)) = cell.envelope
                        && !(1..=15).contains(&s)
                    {
                        err(format!("{}: envelope shape not 1-15", at(c)));
                    }
                    if let Some(Effect::Speed(0)) = cell.effect {
                        err(format!("{}: speed 0", at(c)));
                    }
                }
            }
        }
        errs
    }

    /// The ornament a module would contain for slot `n` (the empty one for
    /// an unset ornament 0 or an unset ornament that is used).
    pub fn ornament(&self, n: usize) -> Option<Ornament> {
        match self.ornaments.get(n).cloned().flatten() {
            Some(o) => Some(o),
            None if n == 0 => Some(Ornament::empty()),
            None => None,
        }
    }

    /// Frames until the song first reaches its end (speed effects
    /// included), i.e. the length of one pass through the order list.
    pub fn duration_frames(&self) -> u64 {
        let mut speed = self.speed as u64;
        let mut frames = 0u64;
        for &p in &self.order {
            let Some(pat) = self.patterns.get(p as usize) else { continue };
            for row in &pat.rows {
                for c in &row.cells {
                    if let Some(Effect::Speed(s)) = c.effect
                        && s > 0
                    {
                        speed = s as u64;
                    }
                }
                frames += speed;
            }
        }
        frames
    }
}
