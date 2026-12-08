//! Glimmerwood's music (original compositions) in a small text notation,
//! compiled for the kit's AY player (games/kit/sound.asm).
//!
//! Notation, per channel, whitespace separated:
//!   `C4` `F#3` `Bb5`  a note (octaves 1-8)   `r` rest   `-` hold
//!   `i3`  instrument 3      `l8`  following notes last 8 frames
//!   `[ ... ]3`  repeat 3 times    `|` ignored (bar lines)
//!   `end` stop the channel (otherwise it loops)

use std::collections::HashMap;
use std::fmt::Write;

/// An instrument: mixer flags (bit 0 tone, bit 1 noise), noise period,
/// volume envelope (0-15 per frame, held at the end, or looping from
/// `vol_loop`), arpeggio (semitones per frame, held/looped), detune.
pub struct Instrument {
    pub name: &'static str,
    pub flags: u8,
    pub noise: u8,
    pub vol: &'static [u8],
    pub vol_loop: Option<usize>,
    pub arp: &'static [i8],
    pub arp_loop: Option<usize>,
    pub detune: i8,
}

pub const INSTRUMENTS: &[Instrument] = &[
    // 0 lead: soft attack, slow decay, slight vibrato by detune-free arp
    Instrument { name: "lead", flags: 1, noise: 0, vol: &[9, 12, 14, 13, 13, 12, 12, 11, 11, 11, 10, 10, 10, 9, 9, 9, 8], vol_loop: None, arp: &[0], arp_loop: None, detune: 0 },
    // 1 bass
    Instrument { name: "bass", flags: 1, noise: 0, vol: &[15, 14, 13, 12, 11, 11, 10, 10, 9], vol_loop: None, arp: &[0], arp_loop: None, detune: 0 },
    // 2 minor chord arpeggio
    Instrument { name: "minor", flags: 1, noise: 0, vol: &[11, 10, 9, 9, 8, 8, 7, 7, 6, 6, 5], vol_loop: None, arp: &[0, 3, 7], arp_loop: Some(0), detune: 0 },
    // 3 major chord arpeggio
    Instrument { name: "major", flags: 1, noise: 0, vol: &[11, 10, 9, 9, 8, 8, 7, 7, 6, 6, 5], vol_loop: None, arp: &[0, 4, 7], arp_loop: Some(0), detune: 0 },
    // 4 hi-hat
    Instrument { name: "hat", flags: 2, noise: 1, vol: &[9, 6, 3, 1, 0], vol_loop: None, arp: &[0], arp_loop: None, detune: 0 },
    // 5 drum: noise burst with a falling tone
    Instrument { name: "drum", flags: 3, noise: 6, vol: &[15, 13, 10, 7, 4, 2, 0], vol_loop: None, arp: &[0, -5, -9, -12], arp_loop: None, detune: 0 },
    // 6 bell: octave blip and a long decay
    Instrument { name: "bell", flags: 1, noise: 0, vol: &[15, 13, 11, 10, 9, 8, 7, 6, 6, 5, 5, 4, 4, 3, 3, 2, 2, 1, 1, 0], vol_loop: None, arp: &[12, 0], arp_loop: None, detune: 0 },
    // 7 pad: slow swell
    Instrument { name: "pad", flags: 1, noise: 0, vol: &[3, 4, 5, 6, 7, 8, 8, 8, 8, 7, 7, 7, 7, 8, 8, 8, 8], vol_loop: Some(9), arp: &[0], arp_loop: None, detune: 1 },
    // 8 echo lead: quieter copy of the lead for delays
    Instrument { name: "echo", flags: 1, noise: 0, vol: &[5, 7, 8, 7, 7, 6, 6, 5, 5, 4], vol_loop: None, arp: &[0], arp_loop: None, detune: 2 },
    // 9 sus4 chord
    Instrument { name: "sus", flags: 1, noise: 0, vol: &[10, 9, 9, 8, 8, 7, 7, 6, 6, 5], vol_loop: None, arp: &[0, 5, 7], arp_loop: Some(0), detune: 0 },
];

pub struct SongDef {
    pub label: &'static str,
    pub channels: [String; 3],
}

fn note_number(tok: &str) -> Option<u8> {
    let b = tok.as_bytes();
    let base = match b.first()? {
        b'C' => 0,
        b'D' => 2,
        b'E' => 4,
        b'F' => 5,
        b'G' => 7,
        b'A' => 9,
        b'B' => 11,
        _ => return None,
    };
    let (acc, rest) = match b.get(1) {
        Some(b'#') => (1, &tok[2..]),
        Some(b'b') => (-1, &tok[2..]),
        _ => (0, &tok[1..]),
    };
    let oct: i32 = rest.parse().ok()?;
    let n = (oct - 1) * 12 + base + acc;
    (0..96).contains(&n).then_some(n as u8)
}

fn expand(text: &str) -> Result<Vec<String>, String> {
    let toks: Vec<&str> = text.split_whitespace().filter(|t| *t != "|").collect();
    fn go(toks: &[&str], i: &mut usize, out: &mut Vec<String>, depth: usize) -> Result<(), String> {
        while *i < toks.len() {
            let t = toks[*i];
            *i += 1;
            if t == "[" {
                let mut inner = Vec::new();
                go(toks, i, &mut inner, depth + 1)?;
                let rep = toks.get(*i - 1).copied().unwrap_or("]");
                let n: usize = rep.strip_prefix(']').unwrap_or("1").parse().unwrap_or(1).max(1);
                for _ in 0..n {
                    out.extend(inner.iter().cloned());
                }
            } else if t.starts_with(']') {
                if depth == 0 {
                    return Err("unbalanced ]".into());
                }
                return Ok(());
            } else {
                out.push(t.to_string());
            }
        }
        if depth > 0 { Err("missing ]".into()) } else { Ok(()) }
    }
    let mut out = Vec::new();
    let mut i = 0;
    go(&toks, &mut i, &mut out, 0)?;
    Ok(out)
}

/// Compile one channel to the player's stream bytes; also its length in
/// frames.
pub fn compile_channel(text: &str) -> Result<(Vec<u8>, u32, bool), String> {
    let mut out = Vec::new();
    let mut len = 0u32;
    let mut frames = 0u32;
    let mut ended = false;
    for t in expand(text)? {
        let t = t.as_str();
        if let Some(n) = t.strip_prefix('i').and_then(|v| v.parse::<u8>().ok()) {
            if n as usize >= INSTRUMENTS.len() {
                return Err(format!("no instrument {n}"));
            }
            out.push(0xC0 | n);
        } else if let Some(n) = t.strip_prefix('l').and_then(|v| v.parse::<u32>().ok()) {
            if !(1..=64).contains(&n) {
                return Err(format!("length {n} not 1-64"));
            }
            len = n;
            out.push(0x7F + n as u8);
        } else if t == "r" || t == "-" || note_number(t).is_some() {
            if len == 0 {
                return Err("note before any length".into());
            }
            out.push(match t {
                "r" => 0x60,
                "-" => 0x61,
                _ => note_number(t).unwrap(),
            });
            frames += len;
        } else if t == "end" {
            out.push(0xFF);
            ended = true;
        } else {
            return Err(format!("bad token {t:?}"));
        }
    }
    Ok((out, frames, ended))
}

/// The songs. Rows are 8th notes of `E` frames (title) / 16ths.
pub fn songs() -> Vec<SongDef> {
    // ---- Title: "Glimmerwood" (A minor, Am F C G Am F Dm E) ----
    let e = 10; // frames per 8th note
    let q = 2 * e;
    let h = 4 * e;
    let dq = 3 * e;
    let melody = format!(
        "i0 l{q} A4 l{e} C5 E5 l{dq} A5 l{e} G5 | l{q} F5 l{e} E5 C5 l{h} A4 | \
         l{q} G4 l{e} C5 E5 l{dq} G5 l{e} F5 | l{q} E5 l{e} D5 B4 l{h} G4 | \
         l{e} A4 B4 C5 E5 l{q} D5 l{e} C5 B4 | l{dq} A4 l{e} C5 l{h} F5 | \
         l{q} D5 l{e} F5 A5 l{q} G5 F5 | l{h} E5 l{q} G#4 B4 | \
         l{q} A5 l{e} G5 E5 l{dq} C5 l{e} D5 | l{q} E5 l{e} F5 E5 l{h} C5 | \
         l{q} G5 l{e} F5 E5 l{dq} D5 l{e} E5 | l{q} D5 l{e} C5 B4 l{h} G4 | \
         l{e} A4 C5 E5 A5 l{q} G5 l{e} E5 C5 | l{dq} F5 l{e} E5 l{h} D5 | \
         l{e} B4 C5 D5 E5 l{q} F5 E5 | l{h} A4 r"
    );
    let bass_bar = |root: &str, fifth: &str| format!("l{e} {root} r {fifth} r {root} {root} {fifth} r");
    let prog = [("A2", "E3"), ("F2", "C3"), ("C3", "G3"), ("G2", "D3"), ("A2", "E3"), ("F2", "C3"), ("D3", "A3"), ("E2", "B2")];
    let mut bass = String::from("i1 ");
    for _ in 0..2 {
        for (r, f) in prog {
            bass += &bass_bar(r, f);
            bass += " | ";
        }
    }
    let chord = |inst: u8, n: &str| format!("i{inst} l{h} {n} l{q} {n} l{e} {n} {n}");
    let chords = [(2, "A4"), (3, "F4"), (3, "C5"), (3, "G4"), (2, "A4"), (3, "F4"), (2, "D5"), (3, "E4")];
    let mut harm = String::new();
    for _ in 0..2 {
        for (i, n) in chords {
            harm += &chord(i, n);
            harm += " | ";
        }
    }
    let title = SongDef { label: "song_title", channels: [melody, bass, harm] };

    // ---- In game: "Lantern Night" (E minor, Em C D Bm, driving) ----
    let s = 6; // 16th note
    let s2 = 2 * s;
    let s4 = 4 * s;
    let s3 = 3 * s;
    let lead = format!(
        "i0 l{s4} r r r r | r r r r | r r r r | r r r r | \
         l{s2} E5 G5 l{s3} B5 l{s} A5 l{s2} G5 F#5 l{s4} E5 | l{s2} C5 E5 l{s3} G5 l{s} F#5 l{s2} E5 D5 l{s4} C5 | \
         l{s2} D5 F#5 l{s3} A5 l{s} G5 l{s2} F#5 E5 l{s4} D5 | l{s2} B4 D5 F#5 B5 l{s4} A5 F#5 | \
         l{s2} E5 G5 l{s3} B5 l{s} A5 l{s2} G5 F#5 l{s4} E5 | l{s2} C5 E5 l{s3} G5 l{s} A5 l{s2} B5 C6 l{s4} B5 | \
         l{s2} A5 G5 F#5 E5 l{s4} D5 F#5 | l{s4} E5 - - r"
    );
    let bb = |a: &str, b: &str| format!("l{s2} {a} {a} {b} {a} {a} {b} {a} {b}");
    let mut gbass = String::from("i1 ");
    for (a, b) in [("E2", "E3"), ("C2", "C3"), ("D2", "D3"), ("B1", "B2")] {
        gbass += &bb(a, b);
        gbass += " | ";
    }
    for (a, b) in [("E2", "E3"), ("C2", "C3"), ("D2", "D3"), ("B1", "B2"), ("E2", "E3"), ("C2", "C3"), ("D2", "D3"), ("E2", "B2")] {
        gbass += &bb(a, b);
        gbass += " | ";
    }
    // Channel C is left to the sound effects in game (and costs nothing).
    let ingame = SongDef { label: "song_game", channels: [lead, gbass, "end".into()] };

    // ---- Jingles ----
    let dawn = SongDef {
        label: "song_dawn",
        channels: [
            "i6 l5 C5 E5 G5 C6 E6 l30 G6 l20 r end".into(),
            "i0 l5 r r r G4 C5 l30 E5 l20 r end".into(),
            "i3 l40 C4 l30 C5 end".into(),
        ],
    };
    let over = SongDef {
        label: "song_over",
        channels: [
            "i0 l20 A4 G4 F4 l40 E4 l12 D4 C4 l50 A3 end".into(),
            "i1 l40 F2 E2 l30 D2 l50 A1 end".into(),
            "i7 l40 A3 G#3 l30 F3 l50 E3 end".into(),
        ],
    };
    let ready = SongDef {
        label: "song_ready",
        channels: [
            "i6 l6 E5 r B5 r E6 l24 - end".into(),
            "i1 l12 E2 E3 l24 E2 end".into(),
            "i2 l48 E4 end".into(),
        ],
    };
    vec![title, ingame, dawn, over, ready]
}

pub fn music_asm() -> String {
    let mut out = String::from("; generated by ferrite-games music.rs\nMUS_INSTR:\n");
    for (i, ins) in INSTRUMENTS.iter().enumerate() {
        let _ = writeln!(out, "        db {},{}\n        dw ins{i}_vol,ins{i}_arp\n        db {},0 ; {}", ins.flags, ins.noise, ins.detune as u8, ins.name);
    }
    for (i, ins) in INSTRUMENTS.iter().enumerate() {
        let mut v: Vec<u8> = ins.vol.to_vec();
        v.push(match ins.vol_loop {
            Some(l) => 0x80 | l as u8,
            None => 0xFF,
        });
        out += &crate::assets::bytes_asm(&format!("ins{i}_vol"), &v);
        let mut a: Vec<u8> = ins.arp.iter().map(|&s| (s + 0x40) as u8).collect();
        a.push(match ins.arp_loop {
            Some(l) => 0x80 | l as u8,
            None => 0xFF,
        });
        out += &crate::assets::bytes_asm(&format!("ins{i}_arp"), &a);
    }
    for song in songs() {
        let _ = writeln!(out, "{}:\n        dw {0}_a,{0}_b,{0}_c", song.label);
        let mut lens = Vec::new();
        for (c, text) in song.channels.iter().enumerate() {
            let (mut bytes, frames, ended) = compile_channel(text).unwrap_or_else(|e| panic!("{} channel {c}: {e}", song.label));
            lens.push(frames);
            let name = format!("{}_{}", song.label, ["a", "b", "c"][c]);
            if !ended {
                // loop: jump back to the start
                out += &crate::assets::bytes_asm(&name, &bytes);
                let _ = writeln!(out, "        db $F2\n        dw {name}");
                continue;
            }
            bytes.shrink_to_fit();
            out += &crate::assets::bytes_asm(&name, &bytes);
        }
        let _ = writeln!(out, "; {} frames per channel: {:?}", song.label, lens);
    }
    out
}

pub fn assets() -> HashMap<String, Vec<u8>> {
    let mut g = HashMap::new();
    g.insert("gen/music.asm".into(), music_asm().into_bytes());
    // the PT3 player's variables share the light map (unused on the title)
    g.insert("gen/pt3.asm".into(), pt3_asm(0x5E00).into_bytes());
    g
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn songs_compile_and_channels_agree() {
        assert_eq!(note_number("C1"), Some(0));
        assert_eq!(note_number("A4"), Some(45));
        assert_eq!(note_number("F#3"), Some(30));
        for s in songs() {
            let lens: Vec<u32> = s.channels.iter().map(|c| compile_channel(c).unwrap().1).collect();
            // Looping songs: all sounding channels must have the same length.
            if !compile_channel(&s.channels[0]).unwrap().2 {
                assert!(lens.iter().all(|&l| l == lens[0] || l == 0), "{}: {lens:?}", s.label);
            }
        }
        z80_asm::assemble(&format!(" org $8000\n{}", music_asm())).unwrap();
    }
}

// ------------------------------------------------- zx-music (PT3) versions

fn gcd(a: u32, b: u32) -> u32 {
    if b == 0 { a } else { gcd(b, a % b) }
}

/// One channel as (frames, event) with the instrument in force.
#[derive(Clone, Copy, Debug)]
enum Ev {
    Note(u8, u8), // note, instrument
    Rest,
    Hold,
}

fn events(text: &str) -> (Vec<(u32, Ev)>, bool) {
    let mut out = Vec::new();
    let (mut len, mut inst, mut ended) = (0u32, 0u8, false);
    for t in expand(text).unwrap() {
        let t = t.as_str();
        if let Some(n) = t.strip_prefix('i').and_then(|v| v.parse::<u8>().ok()) {
            inst = n;
        } else if let Some(n) = t.strip_prefix('l').and_then(|v| v.parse::<u32>().ok()) {
            len = n;
        } else if t == "r" {
            out.push((len, Ev::Rest));
        } else if t == "-" {
            out.push((len, Ev::Hold));
        } else if t == "end" {
            ended = true;
        } else if let Some(n) = note_number(t) {
            out.push((len, Ev::Note(n, inst)));
        }
    }
    (out, ended)
}

/// The same song as a zx-music `Song` (Pro Tracker 3 model): instruments
/// become samples (one tick per frame), arpeggios ornaments, events rows.
pub fn to_zx_music(def: &SongDef, title: &str) -> zx_music::Song {
    use zx_music::{Cell, Note, Ornament, Pattern, Sample, SampleTick};
    let chans: Vec<(Vec<(u32, Ev)>, bool)> = def.channels.iter().map(|c| events(c)).collect();
    let speed = chans.iter().flat_map(|(e, _)| e.iter().map(|x| x.0)).fold(0, gcd).clamp(1, 31);
    let rows_total = chans.iter().map(|(e, _)| e.iter().map(|x| x.0 / speed).sum::<u32>()).max().unwrap_or(1) as usize;
    let mut song = zx_music::Song { title: title.into(), author: "Ferrite Game Kit".into(), speed: speed as u8, ..Default::default() };
    // samples 1.. = instruments 0..; ornament 1.. = instruments with arpeggios
    let mut orn_of = vec![None; INSTRUMENTS.len()];
    let mut next_orn = 1;
    for (i, ins) in INSTRUMENTS.iter().enumerate() {
        let mut ticks: Vec<SampleTick> = ins
            .vol
            .iter()
            .map(|&v| SampleTick { volume: v, tone_on: ins.flags & 1 != 0, noise_on: ins.flags & 2 != 0, tone: ins.detune as i16, offset: if ins.flags & 2 != 0 { ins.noise as i8 & 15 } else { 0 }, ..SampleTick::default() })
            .collect();
        let loop_start = match ins.vol_loop {
            Some(l) => l,
            None => {
                // hold the last value: one more tick that loops on itself
                ticks.push(*ticks.last().unwrap());
                ticks.len() - 1
            }
        };
        song.samples[i + 1] = Some(Sample { loop_start: loop_start as u8, ticks });
        if ins.arp.len() > 1 || ins.arp[0] != 0 {
            let mut offsets: Vec<i8> = ins.arp.to_vec();
            let loop_start = match ins.arp_loop {
                Some(l) => l,
                None => {
                    offsets.push(*offsets.last().unwrap());
                    offsets.len() - 1
                }
            };
            song.ornaments[next_orn] = Some(Ornament { loop_start: loop_start as u8, offsets });
            orn_of[i] = Some(next_orn as u8);
            next_orn += 1;
        }
    }
    // rows
    let mut rows = vec![[Cell::default(); 3]; rows_total.max(1)];
    for (c, (evs, _)) in chans.iter().enumerate() {
        let mut r = 0usize;
        for &(frames, ev) in evs {
            let cell = &mut rows[r][c];
            match ev {
                Ev::Note(n, inst) => {
                    *cell = Cell { note: Note::On(n), sample: Some(inst + 1), ornament: Some(orn_of[inst as usize].unwrap_or(0)), ..Cell::default() };
                }
                Ev::Rest => cell.note = Note::Off,
                Ev::Hold => {}
            }
            r += (frames / speed) as usize;
        }
        if r < rows.len() && !evs.is_empty() {
            rows[r][c].note = Note::Off;
        }
    }
    song.patterns.clear();
    song.order.clear();
    for (i, chunk) in rows.chunks(64).enumerate() {
        let mut p = Pattern::new(chunk.len());
        for (row, cells) in p.rows.iter_mut().zip(chunk) {
            row.cells = *cells;
        }
        song.patterns.push(p);
        song.order.push(i as u8);
    }
    song
}

/// gen/pt3.asm: zx-music's Z80 PT3 player and the title tune as a PT3
/// module (128K title screen). `vars` = address of the player's 398 bytes.
pub fn pt3_asm(vars: u16) -> String {
    let title = songs().into_iter().find(|s| s.label == "song_title").unwrap();
    let song = to_zx_music(&title, "Glimmerwood");
    let module = zx_music::to_pt3(&song).unwrap_or_else(|e| panic!("title PT3: {e:?}"));
    let mut config = zx_music::z80player::PlayerConfig::for_modules(&[&module]);
    config.vars = Some(vars);
    let mut out = zx_music::z80player::player_source(&config);
    out.push('\n');
    out += &crate::assets::bytes_asm("pt3_title", &module);
    out
}

#[cfg(test)]
mod pt3_tests {
    use super::*;

    #[test]
    fn title_converts_to_a_playable_pt3_module() {
        let title = songs().into_iter().find(|s| s.label == "song_title").unwrap();
        let song = to_zx_music(&title, "Glimmerwood");
        assert!(song.validate().is_empty(), "{:?}", song.validate());
        let module = zx_music::to_pt3(&song).unwrap();
        // it plays: volumes move in the first seconds
        let mut p = zx_music::Pt3Player::new(&module);
        let frames = p.frames(400);
        assert!(frames.iter().any(|f| f.regs[8] > 8) && frames.iter().any(|f| f.regs[9] > 8));
        z80_asm::assemble(&format!(" org $C000\n{}", pt3_asm(0x5E00))).unwrap();
    }
}
