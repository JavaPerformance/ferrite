//! MIDI file import (U6.1): a small Standard MIDI File reader (formats 0
//! and 1, written here: no crate) and an importer that maps the file's
//! tracks onto the AY's three channels with a voice allocator, quantised
//! to tracker rows. Notes that find no free channel are lost, and every
//! loss is reported, never silent.
//!
//! The allocator: each (track, MIDI channel) with notes gets a home AY
//! channel (the first three in file order: A, B, C; later ones share).
//! A note goes to its home channel when that is free at its row, else to
//! another free channel, else it is lost. Highest notes are placed first
//! on a row, so a chord keeps its top. Drums (MIDI channel 10) are left
//! out (the groove engine, U6.4, maps drums onto the AY).

use crate::{Cell, Note, Pattern, Sample, SampleTick, Song};

/// A note of the file, in MIDI ticks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MidiNote {
    pub track: usize,
    /// MIDI channel 0-15 (9 is drums).
    pub channel: u8,
    pub key: u8,
    pub velocity: u8,
    pub start: u64,
    pub end: u64,
}

/// What the reader found.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct MidiFile {
    pub format: u16,
    /// Ticks per quarter note.
    pub division: u16,
    pub tracks: usize,
    /// Track names (empty when a track has none).
    pub names: Vec<String>,
    /// The first tempo (microseconds per quarter; 500 000 = 120 BPM).
    pub tempo_us: u32,
    /// Tempo changes after the first (the importer keeps one tempo).
    pub tempo_changes: usize,
    /// Notes sorted by start, then key.
    pub notes: Vec<MidiNote>,
    /// Note ons without a note off (ended at the track's end).
    pub unterminated: usize,
}

fn vlq(d: &[u8], i: &mut usize) -> Result<u64, String> {
    let mut v = 0u64;
    for _ in 0..4 {
        let b = *d.get(*i).ok_or("MIDI: truncated number")?;
        *i += 1;
        v = (v << 7) | (b & 0x7F) as u64;
        if b & 0x80 == 0 {
            return Ok(v);
        }
    }
    Err("MIDI: number longer than 4 bytes".into())
}

/// Read a Standard MIDI File.
pub fn parse_midi(d: &[u8]) -> Result<MidiFile, String> {
    let be16 = |i: usize| -> Result<u16, String> {
        Ok(u16::from_be_bytes([*d.get(i).ok_or("MIDI: truncated")?, *d.get(i + 1).ok_or("MIDI: truncated")?]))
    };
    let be32 = |i: usize| -> Result<u32, String> { Ok((be16(i)? as u32) << 16 | be16(i + 2)? as u32) };
    if !d.starts_with(b"MThd") {
        return Err("not a MIDI file (no MThd)".into());
    }
    let hlen = be32(4)? as usize;
    let format = be16(8)?;
    let ntracks = be16(10)? as usize;
    let division = be16(12)?;
    if division & 0x8000 != 0 {
        return Err("MIDI: SMPTE time division is not supported".into());
    }
    if format > 1 {
        return Err(format!("MIDI format {format} is not supported (0 and 1 are)"));
    }
    let mut f = MidiFile { format, division: division.max(1), tempo_us: 500_000, ..Default::default() };
    let mut pos = 8 + hlen;
    let mut first_tempo = true;
    let mut open: Vec<(usize, u8, u8, u8, u64)> = Vec::new();
    while f.tracks < ntracks && pos + 8 <= d.len() {
        let id = &d[pos..pos + 4];
        let len = be32(pos + 4)? as usize;
        let body = pos + 8;
        let end = (body + len).min(d.len());
        pos = body + len;
        if id != b"MTrk" {
            continue;
        }
        let track = f.tracks;
        f.tracks += 1;
        f.names.push(String::new());
        let mut i = body;
        let mut t = 0u64;
        let mut status = 0u8;
        while i < end {
            t += vlq(d, &mut i)?;
            let mut b = *d.get(i).ok_or("MIDI: truncated event")?;
            if b & 0x80 != 0 {
                i += 1;
                if b < 0xF0 {
                    status = b;
                }
            } else {
                // Running status: `b` is the first data byte.
                if status == 0 {
                    return Err("MIDI: data byte without a status".into());
                }
                b = status;
            }
            match b {
                0xFF => {
                    let kind = *d.get(i).ok_or("MIDI: truncated meta event")?;
                    i += 1;
                    let n = vlq(d, &mut i)? as usize;
                    let data = d.get(i..i + n).ok_or("MIDI: truncated meta event")?;
                    i += n;
                    match kind {
                        0x51 if n == 3 => {
                            let us = (data[0] as u32) << 16 | (data[1] as u32) << 8 | data[2] as u32;
                            if first_tempo {
                                f.tempo_us = us.max(1);
                                first_tempo = false;
                            } else {
                                f.tempo_changes += 1;
                            }
                        }
                        0x03 => f.names[track] = String::from_utf8_lossy(data).into_owned(),
                        0x2F => break,
                        _ => {}
                    }
                }
                0xF0 | 0xF7 => {
                    let n = vlq(d, &mut i)? as usize;
                    i += n;
                }
                0xF1..=0xFE => {}
                _ => {
                    let ch = b & 15;
                    let nbytes = if matches!(b & 0xF0, 0xC0 | 0xD0) { 1 } else { 2 };
                    let data = d.get(i..i + nbytes).ok_or("MIDI: truncated channel event")?;
                    i += nbytes;
                    let kind = b & 0xF0;
                    let (key, vel) = (data[0] & 0x7F, data.get(1).copied().unwrap_or(0) & 0x7F);
                    if kind == 0x90 && vel > 0 {
                        open.push((track, ch, key, vel, t));
                    } else if kind == 0x80 || kind == 0x90 {
                        if let Some(k) = open.iter().position(|o| o.0 == track && o.1 == ch && o.2 == key) {
                            let o = open.remove(k);
                            f.notes.push(MidiNote { track, channel: ch, key, velocity: o.3, start: o.4, end: t });
                        }
                    }
                }
            }
        }
        // Notes still on at the track's end.
        for o in open.drain(..) {
            f.unterminated += 1;
            f.notes.push(MidiNote { track: o.0, channel: o.1, key: o.2, velocity: o.3, start: o.4, end: t.max(o.4 + 1) });
        }
    }
    if f.tracks == 0 {
        return Err("MIDI: no tracks".into());
    }
    f.notes.sort_by_key(|n| (n.start, std::cmp::Reverse(n.key), n.track));
    Ok(f)
}

/// How to import.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MidiImportOptions {
    /// Rows per quarter note (4: a row is a sixteenth).
    pub rows_per_beat: u32,
    /// Rows per pattern.
    pub pattern_rows: usize,
    /// Frames per second of the machine (50).
    pub frame_hz: f64,
}

impl Default for MidiImportOptions {
    fn default() -> Self {
        MidiImportOptions { rows_per_beat: 4, pattern_rows: 64, frame_hz: 50.0 }
    }
}

/// A note the allocator placed or lost, in rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placed {
    pub chan: Option<usize>,
    pub row: usize,
    pub len: usize,
    /// Pro Tracker note (C-1 = 0).
    pub note: u8,
    pub track: usize,
}

/// The imported song and what happened on the way.
#[derive(Clone, Debug)]
pub struct MidiImport {
    pub song: Song,
    pub file: MidiFile,
    /// Every note: where it went (`chan: None` = lost).
    pub placed: Vec<Placed>,
    /// Home channel of each (track, MIDI channel) group.
    pub homes: Vec<((usize, u8), usize)>,
    pub lost: usize,
    pub warnings: Vec<String>,
}

/// Read a MIDI file and make a song of it.
pub fn import_midi(bytes: &[u8], opts: &MidiImportOptions) -> Result<MidiImport, String> {
    let file = parse_midi(bytes)?;
    let mut warnings = Vec::new();
    let div = file.division as f64;
    let rpb = opts.rows_per_beat.max(1) as f64;
    let to_row = |tick: u64| (tick as f64 * rpb / div).round() as usize;
    // Speed: frames per row from the tempo.
    let row_s = file.tempo_us as f64 / 1e6 / rpb;
    let speed = (row_s * opts.frame_hz).round().clamp(1.0, 255.0) as u8;
    let bpm = 60e6 / file.tempo_us as f64;
    let played_bpm = 60.0 * opts.frame_hz / (speed as f64 * rpb);
    if (played_bpm - bpm).abs() > 0.5 {
        warnings.push(format!(
            "tempo {bpm:.1} BPM plays at {played_bpm:.1} BPM ({speed} frames a row at {} rows a beat)",
            opts.rows_per_beat
        ));
    }
    if file.tempo_changes > 0 {
        warnings.push(format!("{} tempo changes ignored (one tempo per song)", file.tempo_changes));
    }
    if file.unterminated > 0 {
        warnings.push(format!("{} notes had no note off (ended at their track's end)", file.unterminated));
    }
    let drums = file.notes.iter().filter(|n| n.channel == 9).count();
    if drums > 0 {
        warnings.push(format!("{drums} drum notes (MIDI channel 10) left out"));
    }
    // Home channels.
    let mut homes: Vec<((usize, u8), usize)> = Vec::new();
    for n in file.notes.iter().filter(|n| n.channel != 9) {
        let g = (n.track, n.channel);
        if !homes.iter().any(|h| h.0 == g) {
            let k = homes.len();
            homes.push((g, k % 3));
        }
    }
    if homes.len() > 3 {
        warnings.push(format!("{} parts share the AY's 3 channels", homes.len()));
    }
    // Allocation: notes in order of row, highest first.
    let mut notes: Vec<(usize, usize, &MidiNote)> = file
        .notes
        .iter()
        .filter(|n| n.channel != 9)
        .map(|n| {
            let r = to_row(n.start);
            (r, to_row(n.end).max(r + 1), n)
        })
        .collect();
    notes.sort_by_key(|&(r, _, n)| (r, std::cmp::Reverse(n.key), n.track));
    let mut busy_until = [0usize; 3];
    let mut placed = Vec::new();
    let mut transposed = 0;
    let mut lost = 0;
    for &(row, end, n) in &notes {
        let home = homes.iter().find(|h| h.0 == (n.track, n.channel)).map_or(0, |h| h.1);
        let free = |c: usize| busy_until[c] <= row;
        let chan = if free(home) { Some(home) } else { (0..3).find(|&c| free(c)) };
        let mut key = n.key as i32 - 24;
        while key < 0 {
            key += 12;
        }
        while key > 95 {
            key -= 12;
        }
        if key != n.key as i32 - 24 {
            transposed += 1;
        }
        let p = Placed { chan, row, len: end - row, note: key as u8, track: n.track };
        match chan {
            Some(c) => busy_until[c] = end,
            None => lost += 1,
        }
        placed.push(p);
    }
    if transposed > 0 {
        warnings.push(format!("{transposed} notes outside C-1..B-8 moved by octaves"));
    }
    if lost > 0 {
        warnings.push(format!("{lost} notes lost: more than 3 at once (the AY has 3 channels)"));
        for p in placed.iter().filter(|p| p.chan.is_none()).take(8) {
            warnings.push(format!(
                "  lost: {} at row {} (pattern {}, row {}), track {}",
                crate::note_name(p.note),
                p.row,
                p.row / opts.pattern_rows.max(1),
                p.row % opts.pattern_rows.max(1),
                p.track
            ));
        }
    }
    // The song.
    let total = placed.iter().filter(|p| p.chan.is_some()).map(|p| p.row + p.len).max().unwrap_or(1);
    let prow = opts.pattern_rows.clamp(1, crate::MAX_ROWS);
    let mut npat = total.div_ceil(prow).max(1);
    if npat > crate::MAX_PATTERN + 1 {
        warnings.push(format!("song cut to {} patterns", crate::MAX_PATTERN + 1));
        npat = crate::MAX_PATTERN + 1;
    }
    let mut samples = vec![None; 32];
    // A plain tone that decays a little and holds.
    samples[1] = Some(Sample {
        loop_start: 5,
        ticks: [15u8, 14, 13, 12, 12, 11].iter().map(|&v| SampleTick::tone(v)).collect(),
    });
    let mut song = Song {
        title: file.names.iter().find(|n| !n.is_empty()).cloned().unwrap_or_default().chars().take(32).collect(),
        speed,
        order: (0..npat as u8).collect(),
        patterns: vec![Pattern::new(prow); npat],
        samples,
        ..Song::default()
    };
    fn cell_at(song: &mut Song, prow: usize, row: usize, c: usize) -> Option<&mut Cell> {
        song.patterns.get_mut(row / prow).map(|p| &mut p.rows[row % prow].cells[c])
    }
    // Note offs first (a note starting on the same row overwrites them).
    for p in placed.iter().filter(|p| p.chan.is_some()) {
        if let Some(cell) = cell_at(&mut song, prow, p.row + p.len, p.chan.unwrap()) {
            cell.note = Note::Off;
        }
    }
    for (p, &(_, _, n)) in placed.iter().zip(&notes) {
        let Some(c) = p.chan else { continue };
        if let Some(cell) = cell_at(&mut song, prow, p.row, c) {
            *cell = Cell {
                note: Note::On(p.note),
                sample: Some(1),
                volume: Some((1 + n.velocity as u32 * 14 / 127).min(15) as u8),
                ..Cell::default()
            };
        }
    }
    Ok(MidiImport { song, file, placed, homes, lost, warnings })
}

/// Build a Standard MIDI File (format 1) from tracks of
/// `(start tick, length, key, velocity)`, with a tempo: tests and demos.
pub fn write_midi(division: u16, tempo_us: u32, tracks: &[(&str, u8, Vec<(u64, u64, u8, u8)>)]) -> Vec<u8> {
    fn put_vlq(v: &mut Vec<u8>, mut x: u64) {
        let mut b = vec![(x & 0x7F) as u8];
        x >>= 7;
        while x > 0 {
            b.push((x & 0x7F) as u8 | 0x80);
            x >>= 7;
        }
        b.reverse();
        v.extend(b);
    }
    let mut out = b"MThd".to_vec();
    out.extend(6u32.to_be_bytes());
    out.extend(1u16.to_be_bytes());
    out.extend((tracks.len() as u16 + 1).to_be_bytes());
    out.extend(division.to_be_bytes());
    // Tempo track.
    let mut t0 = vec![0x00, 0xFF, 0x51, 0x03, (tempo_us >> 16) as u8, (tempo_us >> 8) as u8, tempo_us as u8];
    t0.extend([0x00, 0xFF, 0x2F, 0x00]);
    for (name, ch, notes) in std::iter::once(&("", 0u8, Vec::new())).chain(tracks.iter()) {
        let mut body = Vec::new();
        if name.is_empty() && notes.is_empty() {
            body = t0.clone();
        } else {
            body.extend([0x00, 0xFF, 0x03, name.len() as u8]);
            body.extend(name.as_bytes());
            let mut ev: Vec<(u64, bool, u8, u8)> = Vec::new();
            for &(s, l, k, v) in notes {
                ev.push((s, true, k, v));
                ev.push((s + l, false, k, 0));
            }
            // Offs before ons at the same tick.
            ev.sort_by_key(|e| (e.0, e.1));
            let mut now = 0;
            for (t, on, k, v) in ev {
                put_vlq(&mut body, t - now);
                now = t;
                body.extend([if on { 0x90 } else { 0x80 } | ch, k, v]);
            }
            body.extend([0x00, 0xFF, 0x2F, 0x00]);
        }
        out.extend(b"MTrk");
        out.extend((body.len() as u32).to_be_bytes());
        out.extend(body);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn running_status_and_note_on_zero() {
        // One track: note on C4, running status note on with velocity 0
        // (= note off) a quarter later.
        let mut d = b"MThd".to_vec();
        d.extend([0, 0, 0, 6, 0, 0, 0, 1, 0, 96]);
        let body = [0x00, 0x90, 60, 100, 0x60, 60, 0, 0x00, 0xFF, 0x2F, 0x00];
        d.extend(b"MTrk");
        d.extend((body.len() as u32).to_be_bytes());
        d.extend(body);
        let f = parse_midi(&d).unwrap();
        assert_eq!(f.notes, vec![MidiNote { track: 0, channel: 0, key: 60, velocity: 100, start: 0, end: 96 }]);
    }
}
