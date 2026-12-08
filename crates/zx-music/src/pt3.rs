//! Pro Tracker 3 module files: writing a [`Song`] and reading one back.
//!
//! Layout (all pointers are offsets from the start of the module):
//!
//! | Offset | Size | |
//! |---|---|---|
//! | 0 | 30 | `ProTracker 3.6 compilation of ` (byte 13 = version digit) or `Vortex Tracker II 1.0 module: ` |
//! | 30 | 32 | title, space padded |
//! | 62 | 4 | ` by ` |
//! | 66 | 32 | author, space padded |
//! | 98 | 1 | space (Turbo Sound modules put a pattern count here) |
//! | 99 | 1 | note table 0-3 |
//! | 100 | 1 | speed |
//! | 101 | 1 | number of positions |
//! | 102 | 1 | loop position |
//! | 103 | 2 | pattern table |
//! | 105 | 64 | sample pointers 0-31 (0 = none) |
//! | 169 | 32 | ornament pointers 0-15 |
//! | 201 | n+1 | positions (`pattern * 3`), then 255 |
//!
//! The pattern table has three stream pointers (channels A, B, C) per
//! pattern. A sample is `loop, length, length * 4 tick bytes`, an ornament
//! `loop, length, length offset bytes`. A channel stream is a list of
//! events; an event is commands, then the note byte that ends it, then the
//! parameters of the special commands in reverse order:
//!
//! | Byte | Meaning |
//! |---|---|
//! | 00 | at the start of a channel A event: end of pattern |
//! | 01-09 | special command (1 glissando, 2 portamento, 3 sample offset, 4 ornament offset, 5 on/off, 8 envelope slide, 9 speed; others nothing) |
//! | 10, s*2 | envelope off, sample s |
//! | 11-1F, hi, lo, s*2 | envelope shape 1-15 with period, sample s |
//! | 20-3F | noise base 0-31 |
//! | 40-4F | ornament 0-15 |
//! | 50-AF | note 0-95 (ends the event) |
//! | B0 | envelope off |
//! | B1, n | this and following events last n rows (0 = 256) |
//! | B2-BF, hi, lo | envelope shape 1-14 with period |
//! | C0 | note off (ends the event) |
//! | C1-CF | volume 1-15 |
//! | D0 | no note (ends the event) |
//! | D1-EF | sample 1-31 |
//! | F0-FF, s*2 | ornament 0-15, envelope off, sample s |

use std::collections::HashMap;
use std::fmt;

use crate::model::*;
use crate::tables::note_period;

pub(crate) const HEADER_LEN: usize = 201;
const PT_ID: &[u8; 30] = b"ProTracker 3.6 compilation of ";
const VT_ID: &[u8; 30] = b"Vortex Tracker II 1.0 module: ";

/// The sample a module gets for a sample number that is used but not
/// defined (Vortex Tracker writes the same): one silent tick.
pub(crate) const EMPTY_SAMPLE: [u8; 6] = [0, 1, 0x01, 0x90, 0, 0];
pub(crate) const EMPTY_ORNAMENT: [u8; 3] = [0, 1, 0];

/// Why a module could not be written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CompileError {
    Invalid(Vec<ValidationError>),
    /// Something the format cannot express (see the message).
    Unencodable(String),
    /// The module would be larger than 64K.
    TooBig,
}

impl fmt::Display for CompileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CompileError::Invalid(e) => {
                write!(f, "invalid song:")?;
                for e in e.iter().take(10) {
                    write!(f, "\n  {e}")?;
                }
                Ok(())
            }
            CompileError::Unencodable(m) => f.write_str(m),
            CompileError::TooBig => f.write_str("module larger than 64K"),
        }
    }
}

impl std::error::Error for CompileError {}

/// Write `song` as a Pro Tracker 3 module.
///
/// The output is canonical: the same song always gives the same bytes, and
/// [`from_pt3`] of it then [`to_pt3`] gives them again. Commands that
/// cannot change anything are left out (a sample or volume that is already
/// set; an ornament or "envelope off" that is already set on a row with a
/// note, which restarts the ornament anyway), so the song read back may
/// lack those fields but plays identically. Identical channel streams are
/// stored once.
pub fn to_pt3(song: &Song) -> Result<Vec<u8>, CompileError> {
    let errs = song.validate();
    if !errs.is_empty() {
        return Err(CompileError::Invalid(errs));
    }
    if song.vortex_header && song.version != 6 {
        return Err(CompileError::Unencodable("a Vortex Tracker header implies version 6".into()));
    }
    let mut out = vec![0u8; HEADER_LEN];
    out[..30].copy_from_slice(if song.vortex_header { VT_ID } else { PT_ID });
    if !song.vortex_header {
        out[13] = b'0' + song.version;
    }
    put_text(&mut out[30..62], &song.title);
    out[62..66].copy_from_slice(b" by ");
    put_text(&mut out[66..98], &song.author);
    out[98] = b' ';
    out[99] = song.tone_table;
    out[100] = song.speed;
    out[101] = song.order.len() as u8;
    out[102] = song.loop_position;
    for &p in &song.order {
        out.push(p * 3);
    }
    out.push(0xFF);
    let pats_ptr = out.len();
    set_word(&mut out, 103, pats_ptr);
    out.resize(pats_ptr + 6 * song.patterns.len(), 0);

    // Channel streams, each identical stream once, in order of first use.
    let mut streams: HashMap<Vec<u8>, usize> = HashMap::new();
    for (pi, pat) in song.patterns.iter().enumerate() {
        for ch in 0..3 {
            let s = compile_channel(song, pat, ch).map_err(|m| CompileError::Unencodable(format!("pattern {pi} channel {}: {m}", (b'A' + ch as u8) as char)))?;
            let at = match streams.get(&s) {
                Some(&at) => at,
                None => {
                    let at = out.len();
                    out.extend_from_slice(&s);
                    streams.insert(s, at);
                    at
                }
            };
            set_word(&mut out, pats_ptr + 6 * pi + 2 * ch, at);
        }
    }

    let (used_samples, used_ornaments) = used_instruments(song);
    for (i, (smp, &used)) in song.samples.iter().zip(&used_samples).enumerate().skip(1) {
        let bytes = match smp {
            Some(s) => sample_bytes(s),
            None if used => EMPTY_SAMPLE.to_vec(),
            None => continue,
        };
        let at = out.len();
        set_word(&mut out, 105 + 2 * i, at);
        out.extend_from_slice(&bytes);
    }
    for (i, &used) in used_ornaments.iter().enumerate() {
        let bytes = match song.ornament(i) {
            Some(o) => ornament_bytes(&o),
            None if used => EMPTY_ORNAMENT.to_vec(),
            None => continue,
        };
        let at = out.len();
        set_word(&mut out, 169 + 2 * i, at);
        out.extend_from_slice(&bytes);
    }
    if out.len() > 0x10000 {
        return Err(CompileError::TooBig);
    }
    Ok(out)
}

fn put_text(dst: &mut [u8], s: &str) {
    dst.fill(b' ');
    for (d, c) in dst.iter_mut().zip(s.chars()) {
        *d = if (' '..='~').contains(&c) { c as u8 } else { b'?' };
    }
}

fn set_word(out: &mut [u8], at: usize, v: usize) {
    out[at] = v as u8;
    out[at + 1] = (v >> 8) as u8;
}

fn sample_bytes(s: &Sample) -> Vec<u8> {
    let mut v = vec![s.loop_start, s.ticks.len() as u8];
    for t in &s.ticks {
        v.extend_from_slice(&t.to_bytes());
    }
    v
}

fn ornament_bytes(o: &Ornament) -> Vec<u8> {
    let mut v = vec![o.loop_start, o.offsets.len() as u8];
    v.extend(o.offsets.iter().map(|&x| x as u8));
    v
}

fn used_instruments(song: &Song) -> ([bool; 32], [bool; 16]) {
    let mut s = [false; 32];
    let mut o = [false; 16];
    o[0] = true;
    for p in &song.patterns {
        for r in &p.rows {
            for c in &r.cells {
                if let Some(n) = c.sample {
                    s[n as usize & 31] = true;
                }
                if let Some(n) = c.ornament {
                    o[n as usize & 15] = true;
                }
            }
        }
    }
    (s, o)
}

/// What the compiler knows about a channel within one stream.
#[derive(Default)]
struct Known {
    sample: Option<u8>,
    ornament: Option<u8>,
    envelope_on: Option<bool>,
    volume: Option<u8>,
    note: Option<u8>,
}

fn compile_channel(song: &Song, pat: &Pattern, ch: usize) -> Result<Vec<u8>, String> {
    let mut known = Known::default();
    let mut noise = 0u8;
    // (row, commands, note byte, parameters)
    let mut events: Vec<(usize, Vec<u8>, u8, Vec<u8>)> = Vec::new();
    for (r, row) in pat.rows.iter().enumerate() {
        let cell = &row.cells[ch];
        let restarts = matches!(cell.note, Note::On(_) | Note::Off);
        let mut sample = cell.sample.filter(|&s| known.sample != Some(s));
        let mut ornament = cell.ornament.filter(|&o| !(restarts && known.ornament == Some(o)));
        let envelope = cell.envelope.filter(|&e| !(restarts && e == EnvelopeCmd::Off && known.envelope_on == Some(false)));
        let mut cmds = Vec::new();
        let period = row.envelope_period;
        let (hi, lo) = ((period >> 8) as u8, period as u8);
        // A shape, then (for ShapeOnly) the channel's envelope off again.
        let shape = match envelope {
            Some(EnvelopeCmd::Shape(x) | EnvelopeCmd::ShapeOnly(x)) => Some(x),
            _ => None,
        };
        if let Some(x) = shape {
            if x == 15 && sample.is_none() {
                sample = cell.sample.or(known.sample);
                if sample.is_none() {
                    return Err(format!("row {r}: envelope shape 15 needs a sample"));
                }
            }
            if x == 15 || matches!(envelope, Some(EnvelopeCmd::Shape(_))) && sample.is_some() {
                let s = sample.take().unwrap();
                cmds.extend_from_slice(&[0x10 + x, hi, lo, s * 2]);
            } else {
                cmds.extend_from_slice(&[0xB1 + x, hi, lo]);
            }
        }
        if matches!(envelope, Some(EnvelopeCmd::Off | EnvelopeCmd::ShapeOnly(_))) {
            match (sample, ornament) {
                (Some(s), Some(o)) => {
                    cmds.extend_from_slice(&[0xF0 + o, s * 2]);
                    sample = None;
                    ornament = None;
                }
                (Some(s), None) => {
                    cmds.extend_from_slice(&[0x10, s * 2]);
                    sample = None;
                }
                _ => cmds.push(0xB0),
            }
        }
        if let Some(s) = sample {
            cmds.push(0xD0 + s);
        }
        if let Some(o) = ornament {
            cmds.push(0x40 + o);
        }
        if let Some(v) = cell.volume
            && known.volume != Some(v)
        {
            cmds.push(0xC0 + v);
        }
        if ch == 1
            && let Some(n) = row.noise
            && n != noise
        {
            cmds.push(0x20 + n);
            noise = n;
        }
        let mut params = Vec::new();
        if let Some(e) = cell.effect {
            let (cmd, p) = effect_bytes(song, e, cell.note, known.note);
            cmds.push(cmd);
            params = p;
        }
        let note_byte = match cell.note {
            Note::Empty => 0xD0,
            Note::On(n) => 0x50 + n,
            Note::Off => 0xC0,
        };
        if r == 0 || !cmds.is_empty() || note_byte != 0xD0 {
            events.push((r, cmds, note_byte, params));
        }
        if let Some(s) = cell.sample {
            known.sample = Some(s);
        }
        if let Some(o) = cell.ornament {
            known.ornament = Some(o);
        }
        if let Some(e) = cell.envelope {
            known.envelope_on = Some(matches!(e, EnvelopeCmd::Shape(_)));
        }
        if let Some(v) = cell.volume {
            known.volume = Some(v);
        }
        if let Note::On(n) = cell.note {
            known.note = Some(n);
        }
    }
    let mut out = Vec::new();
    let mut skip = None;
    for (i, (r, cmds, note, params)) in events.iter().enumerate() {
        let next = events.get(i + 1).map_or(pat.rows.len(), |e| e.0);
        let n = (next - r) as u8; // 256 rows -> 0
        out.extend_from_slice(cmds);
        if skip != Some(n) {
            out.extend_from_slice(&[0xB1, n]);
            skip = Some(n);
        }
        out.push(*note);
        out.extend_from_slice(params);
    }
    out.push(0);
    Ok(out)
}

/// Command byte and parameters of an effect.
fn effect_bytes(song: &Song, e: Effect, note: Note, prev: Option<u8>) -> (u8, Vec<u8>) {
    match e {
        Effect::Glissando { delay, step } => (1, vec![delay, step as u8, (step as u16 >> 8) as u8]),
        Effect::Portamento { delay, step } => {
            // The tone difference the slide covers, for players that use it
            // (the Vortex Tracker and Ferrite players compute it themselves).
            let delta = match (note, prev) {
                (Note::On(n), Some(p)) => {
                    note_period(song.tone_table, effective_version(song), n) as i32
                        - note_period(song.tone_table, effective_version(song), p) as i32
                }
                _ => 0,
            } as u16;
            (2, vec![delay, delta as u8, (delta >> 8) as u8, step, 0])
        }
        Effect::SampleOffset(n) => (3, vec![n]),
        Effect::OrnamentOffset(n) => (4, vec![n]),
        Effect::OnOff { on, off } => (5, vec![on, off]),
        Effect::EnvelopeSlide { delay, step } => (8, vec![delay, step as u8, (step as u16 >> 8) as u8]),
        Effect::Speed(n) => (9, vec![n]),
    }
}

/// The version digit players will see.
pub fn effective_version(song: &Song) -> u8 {
    if song.vortex_header { 6 } else { song.version }
}

/// The version digit a player derives from a module header.
pub fn module_version(module: &[u8]) -> u8 {
    match module.get(13) {
        Some(&c) if c.is_ascii_digit() => c - b'0',
        _ => 6,
    }
}

/// Why a file could not be read as a module.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportError(pub String);

impl fmt::Display for ImportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ImportError {}

/// Read a Pro Tracker 3 / Vortex Tracker II module.
///
/// Tolerant: oddities that a player would survive (a position list whose
/// length disagrees with the header, two effects in one channel row,
/// samples longer than 64 ticks, loops past the end...) are repaired and
/// reported in the returned warnings. Turbo Sound (two-chip) modules give
/// the first module.
pub fn from_pt3(data: &[u8]) -> Result<(Song, Vec<String>), ImportError> {
    let mut warn = Vec::new();
    if data.len() < HEADER_LEN + 1 {
        return Err(ImportError("too short for a PT3 module".into()));
    }
    let vortex = data.starts_with(b"Vortex Tracker II");
    if !vortex && !data.starts_with(b"ProTracker 3.") {
        warn.push("no Pro Tracker 3 / Vortex Tracker II header".into());
    }
    let text = |r: std::ops::Range<usize>| -> String {
        let s: String = data[r].iter().map(|&b| if (32..127).contains(&b) { b as char } else { ' ' }).collect();
        s.trim_end().to_string()
    };
    let mut song = Song {
        title: text(30..62),
        author: text(66..98),
        version: module_version(data),
        vortex_header: vortex,
        tone_table: data[99],
        speed: data[100],
        order: Vec::new(),
        loop_position: data[102],
        patterns: Vec::new(),
        samples: vec![None; 32],
        ornaments: vec![None; 16],
    };
    if vortex {
        song.version = 6;
    }
    if song.tone_table > 3 {
        warn.push(format!("note table {} (players use {})", song.tone_table, song.tone_table & 3));
        song.tone_table &= 3;
    }
    if song.speed == 0 {
        warn.push("speed 0 (read as 1)".into());
        song.speed = 1;
    }
    // Players stop at the 255; the header count is only informative.
    let mut i = HEADER_LEN;
    while let Some(&b) = data.get(i) {
        if b == 0xFF || song.order.len() == MAX_POSITIONS {
            break;
        }
        if b % 3 != 0 {
            warn.push(format!("position {} holds {b}, not a multiple of 3", song.order.len()));
        }
        song.order.push((b / 3).min(MAX_PATTERN as u8));
        i += 1;
    }
    if song.order.is_empty() {
        return Err(ImportError("empty position list".into()));
    }
    if data[101] as usize != song.order.len() {
        warn.push(format!("header says {} positions, the list has {}", data[101], song.order.len()));
    }
    if song.loop_position as usize >= song.order.len() {
        warn.push(format!("loop position {} beyond the end (read as 0)", song.loop_position));
        song.loop_position = 0;
    }

    let word = |at: usize| -> Option<usize> { Some(u16::from_le_bytes([*data.get(at)?, *data.get(at + 1)?]) as usize) };
    let pats_ptr = word(103).unwrap();
    let entry = |p: usize| -> Option<[usize; 3]> {
        let at = pats_ptr + 6 * p;
        let v = [word(at)?, word(at + 2)?, word(at + 4)?];
        v.iter().all(|&x| x < data.len()).then_some(v)
    };
    let used = *song.order.iter().max().unwrap() as usize + 1;
    let mut entries = Vec::new();
    for p in 0..used {
        entries.push(entry(p).ok_or_else(|| ImportError(format!("pattern {p} points outside the file")))?);
    }
    // Patterns past the last one played, if the table has room for them
    // (a module keeps unused patterns).
    let mut first_stream = entries.iter().flatten().copied().min().unwrap_or(data.len());
    let mut extra = Vec::new();
    while used + extra.len() <= MAX_PATTERN && pats_ptr + 6 * (used + extra.len() + 1) <= first_stream {
        match entry(used + extra.len()) {
            Some(e) if e.iter().all(|&x| x >= pats_ptr + 6 * (used + extra.len() + 1)) => {
                first_stream = first_stream.min(*e.iter().min().unwrap());
                extra.push(e);
            }
            _ => break,
        }
    }

    // Decode the played patterns in play order: a stream without a leading
    // B1 inherits the row count of the previous one.
    let mut decoded: Vec<Option<Pattern>> = vec![None; used];
    let mut skip = [1u16; 3];
    let mut instr = Vec::new();
    for &p in &song.order {
        let p = p as usize;
        if decoded[p].is_none() {
            let pat = decode_pattern(data, entries[p], &mut skip, &mut warn, p, &mut instr)?;
            decoded[p] = Some(pat);
        } else {
            // Replay its streams for the row count they leave behind.
            let _ = decode_pattern(data, entries[p], &mut skip, &mut Vec::new(), p, &mut Vec::new());
        }
    }
    for (p, d) in decoded.iter_mut().enumerate() {
        if d.is_none() {
            let mut s = [1u16; 3];
            *d = Some(decode_pattern(data, entries[p], &mut s, &mut warn, p, &mut instr)?);
        }
    }
    song.patterns = decoded.into_iter().map(Option::unwrap).collect();
    for (k, e) in extra.into_iter().enumerate() {
        let mut s = [1u16; 3];
        let mut w = Vec::new();
        match decode_pattern(data, e, &mut s, &mut w, used + k, &mut instr) {
            Ok(p) if w.is_empty() => song.patterns.push(p),
            _ => break,
        }
    }

    for n in 1..32 {
        let ptr = word(105 + 2 * n).unwrap();
        if ptr == 0 {
            continue;
        }
        match read_sample(data, ptr) {
            Some((s, w)) => {
                if let Some(w) = w {
                    warn.push(format!("sample {n}: {w}"));
                }
                song.samples[n] = Some(s);
            }
            None => warn.push(format!("sample {n} points outside the file")),
        }
    }
    for n in 0..16 {
        let ptr = word(169 + 2 * n).unwrap();
        if ptr == 0 {
            continue;
        }
        match read_ornament(data, ptr) {
            Some((o, w)) => {
                if let Some(w) = w {
                    warn.push(format!("ornament {n}: {w}"));
                }
                if !(n == 0 && o == Ornament::empty()) {
                    song.ornaments[n] = Some(o);
                }
            }
            None => warn.push(format!("ornament {n} points outside the file")),
        }
    }
    for (kind, n) in instr {
        let missing = if kind == 's' { song.samples[n as usize].is_none() } else { n != 0 && song.ornaments[n as usize].is_none() };
        if missing && n != 0 {
            let w = format!("{} {n} is used but not in the module", if kind == 's' { "sample" } else { "ornament" });
            if !warn.contains(&w) {
                warn.push(w);
            }
        }
    }
    Ok((song, warn))
}

fn read_sample(data: &[u8], ptr: usize) -> Option<(Sample, Option<String>)> {
    let lp = *data.get(ptr)?;
    let len = *data.get(ptr + 1)? as usize;
    let mut w = None;
    let mut n = len;
    if n == 0 {
        w = Some("length 0 (read as 1)".to_string());
        n = 1;
    }
    if n > MAX_SAMPLE_LEN {
        w = Some(format!("{n} ticks (players wrap after {MAX_SAMPLE_LEN}; cut)"));
        n = MAX_SAMPLE_LEN;
    }
    // A loop at or past the end makes players repeat the tick at the loop
    // position, read from whatever follows: keep that tick as the last one.
    let mut loop_start = lp;
    if lp as usize >= n {
        if (lp as usize) < MAX_SAMPLE_LEN && data.len() >= ptr + 2 + 4 * (lp as usize + 1) {
            w = Some(format!("loop {lp} at or past the end {n} (the tick there is kept)"));
            n = lp as usize + 1;
        } else {
            w = Some(format!("loop {lp} beyond the end (read as {})", n - 1));
            loop_start = (n - 1) as u8;
        }
    }
    let mut ticks = Vec::new();
    for k in 0..n {
        let at = ptr + 2 + 4 * k;
        let b = data.get(at..at + 4)?;
        ticks.push(SampleTick::from_bytes([b[0], b[1], b[2], b[3]]));
    }
    Some((Sample { loop_start, ticks }, w))
}

fn read_ornament(data: &[u8], ptr: usize) -> Option<(Ornament, Option<String>)> {
    let lp = *data.get(ptr)?;
    let mut n = *data.get(ptr + 1)? as usize;
    let mut w = None;
    if n == 0 {
        w = Some("length 0 (read as 1)".to_string());
        n = 1;
    }
    let mut loop_start = lp;
    if lp as usize >= n {
        if (lp as usize) < MAX_ORNAMENT_LEN && data.len() > ptr + 2 + lp as usize {
            w = Some(format!("loop {lp} at or past the end {n} (the offset there is kept)"));
            n = lp as usize + 1;
        } else {
            w = Some(format!("loop {lp} beyond the end (read as {})", n - 1));
            loop_start = (n - 1) as u8;
        }
    }
    let offsets = data.get(ptr + 2..ptr + 2 + n)?.iter().map(|&b| b as i8).collect();
    Some((Ornament { loop_start, offsets }, w))
}

/// One decoded event of a channel stream.
struct Event {
    cell: Cell,
    noise: Option<u8>,
    period: Option<u16>,
    extra: Vec<Effect>,
    rows: usize,
}

fn decode_pattern(
    data: &[u8],
    ptrs: [usize; 3],
    skip: &mut [u16; 3],
    warn: &mut Vec<String>,
    pn: usize,
    instr: &mut Vec<(char, u8)>,
) -> Result<Pattern, ImportError> {
    let mut chans: Vec<Vec<(usize, Event)>> = Vec::new();
    let mut len = 0;
    for ch in 0..3 {
        let mut at = ptrs[ch];
        let mut row = 0;
        let mut evs = Vec::new();
        loop {
            if ch == 0 {
                match data.get(at) {
                    Some(0) => break,
                    None => return Err(ImportError(format!("pattern {pn} runs off the end of the file"))),
                    _ => {}
                }
            } else if row >= len {
                break;
            } else if data.get(at) == Some(&0) {
                warn.push(format!("pattern {pn} channel {} is shorter than channel A", (b'A' + ch as u8) as char));
                break;
            }
            if ch == 0 && row >= MAX_ROWS {
                warn.push(format!("pattern {pn} longer than {MAX_ROWS} rows (cut)"));
                break;
            }
            let before = at;
            let ev = decode_event(data, &mut at, &mut skip[ch], pn, warn)
                .ok_or_else(|| ImportError(format!("pattern {pn} channel {} runs off the end of the file", (b'A' + ch as u8) as char)))?;
            if evs.is_empty() && !data[before..at].contains(&0xB1) {
                warn.push(format!(
                    "pattern {pn} channel {} has no row count at its start (it inherits the one that played before)",
                    (b'A' + ch as u8) as char
                ));
            }
            let n = ev.rows;
            if let Some(s) = ev.cell.sample {
                instr.push(('s', s));
            }
            if let Some(o) = ev.cell.ornament {
                instr.push(('o', o));
            }
            evs.push((row, ev));
            row += n;
        }
        if ch == 0 {
            len = row.min(MAX_ROWS);
            if len == 0 {
                warn.push(format!("pattern {pn} has no rows (read as 1 empty row)"));
                len = 1;
            }
        } else if row > len {
            warn.push(format!("pattern {pn} channel {} is longer than channel A (cut)", (b'A' + ch as u8) as char));
        }
        chans.push(evs);
    }
    let mut pat = Pattern::new(len);
    let mut speeds: Vec<(usize, Effect)> = Vec::new();
    for (ch, evs) in chans.into_iter().enumerate() {
        for (row, ev) in evs {
            if row >= len {
                continue;
            }
            let r = &mut pat.rows[row];
            r.cells[ch] = ev.cell;
            if let Some(n) = ev.noise {
                r.noise = Some(n);
            }
            if let Some(p) = ev.period {
                r.envelope_period = p;
            }
            for e in ev.extra {
                if matches!(e, Effect::Speed(_)) {
                    speeds.push((row, e));
                } else {
                    warn.push(format!("pattern {pn} row {row}: second effect {e:?} dropped"));
                }
            }
        }
    }
    for (row, e) in speeds {
        match pat.rows[row].cells.iter_mut().find(|c| c.effect.is_none()) {
            Some(c) => c.effect = Some(e),
            None => warn.push(format!("pattern {pn} row {row}: no free effect column for {e:?}")),
        }
    }
    Ok(pat)
}

fn decode_event(data: &[u8], at: &mut usize, skip: &mut u16, pn: usize, warn: &mut Vec<String>) -> Option<Event> {
    let mut ev = Event { cell: Cell::default(), noise: None, period: None, extra: Vec::new(), rows: 0 };
    let mut next = || -> Option<u8> {
        let b = *data.get(*at)?;
        *at += 1;
        Some(b)
    };
    let mut cmds = Vec::new();
    // The last shape written and whether the channel's envelope ends on.
    let mut shape: Option<u8> = None;
    let mut env_on: Option<bool> = None;
    let sample_byte = |b: u8, warn: &mut Vec<String>| -> Option<u8> {
        let s = b >> 1;
        if (1..32).contains(&s) {
            Some(s)
        } else {
            warn.push(format!("pattern {pn}: sample byte {b:#04x}"));
            None
        }
    };
    loop {
        let b = next()?;
        match b {
            0xF0..=0xFF => {
                ev.cell.ornament = Some(b - 0xF0);
                env_on = Some(false);
                ev.cell.sample = sample_byte(next()?, warn);
            }
            0xD1..=0xEF => ev.cell.sample = Some(b - 0xD0),
            0xD0 => break,
            0xC1..=0xCF => ev.cell.volume = Some(b - 0xC0),
            0xC0 => {
                ev.cell.note = Note::Off;
                break;
            }
            0xB2..=0xBF => {
                shape = Some(b - 0xB1);
                env_on = Some(true);
                let hi = next()?;
                let lo = next()?;
                ev.period = Some(u16::from_be_bytes([hi, lo]));
            }
            0xB1 => {
                let n = next()?;
                *skip = if n == 0 { 256 } else { n as u16 };
            }
            0xB0 => env_on = Some(false),
            0x50..=0xAF => {
                ev.cell.note = Note::On(b - 0x50);
                break;
            }
            0x40..=0x4F => ev.cell.ornament = Some(b - 0x40),
            0x20..=0x3F => ev.noise = Some(b - 0x20),
            0x10..=0x1F => {
                if b == 0x10 {
                    env_on = Some(false);
                } else {
                    shape = Some(b - 0x10);
                    env_on = Some(true);
                    let hi = next()?;
                    let lo = next()?;
                    ev.period = Some(u16::from_be_bytes([hi, lo]));
                }
                ev.cell.sample = sample_byte(next()?, warn);
            }
            1 | 2 | 3 | 4 | 5 | 8 | 9 => cmds.push(b),
            _ => warn.push(format!("pattern {pn}: command {b:#04x} does nothing")),
        }
    }
    ev.cell.envelope = match (shape, env_on) {
        (Some(x), Some(true)) => Some(EnvelopeCmd::Shape(x)),
        (Some(x), _) => Some(EnvelopeCmd::ShapeOnly(x)),
        (None, Some(false)) => Some(EnvelopeCmd::Off),
        _ => None,
    };
    // Parameters follow the note, last command first.
    let mut effects = Vec::new();
    for &c in cmds.iter().rev() {
        let e = match c {
            1 => {
                let d = next()?;
                let s = u16::from_le_bytes([next()?, next()?]) as i16;
                Effect::Glissando { delay: d, step: s }
            }
            2 => {
                let d = next()?;
                next()?;
                next()?;
                let s = u16::from_le_bytes([next()?, next()?]);
                // Positive steps are written as `n, 0`, Vortex Tracker writes
                // negative ones as `-n, 255`: players use the magnitude.
                let m = (s as i16).unsigned_abs();
                if m > 255 {
                    warn.push(format!("pattern {pn}: portamento step {m} cut to 255"));
                }
                Effect::Portamento { delay: d, step: m.min(255) as u8 }
            }
            3 => Effect::SampleOffset(next()?),
            4 => Effect::OrnamentOffset(next()?),
            5 => {
                let on = next()?;
                let off = next()?;
                Effect::OnOff { on, off }
            }
            8 => {
                let d = next()?;
                let s = u16::from_le_bytes([next()?, next()?]) as i16;
                Effect::EnvelopeSlide { delay: d, step: s }
            }
            _ => {
                let n = next()?;
                if n == 0 {
                    warn.push(format!("pattern {pn}: speed 0 ignored"));
                    continue;
                }
                Effect::Speed(n)
            }
        };
        effects.push(e);
    }
    // The first command's effect takes the column (it is applied last).
    effects.reverse();
    let mut it = effects.into_iter();
    ev.cell.effect = it.next();
    ev.extra = it.collect();
    ev.rows = *skip as usize;
    Some(ev)
}
