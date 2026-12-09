//! Editable AY phrase variations. A first-order interval model learns melodic
//! motion from Ferrite's demo and the current song. Each channel has its own seed.
use crate::{Cell, Note, Pattern, Song};

pub const KEYS: [&str; 12] = ["C", "C♯", "D", "E♭", "E", "F", "F♯", "G", "A♭", "A", "B♭", "B"];

#[derive(Clone, Debug)]
pub struct Settings {
    pub seed: u32,
    pub root: u8,
    pub minor: bool,
    pub density: u8,
    pub locked: [bool; 3],
    pub keep_rhythm: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            seed: 1,
            root: 9,
            minor: true,
            density: 6,
            locked: [false; 3],
            keep_rhythm: false,
        }
    }
}

pub type Events = [Vec<(usize, u8)>; 3];

struct Rng(u64);
impl Rng {
    fn below(&mut self, n: u32) -> u32 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 32) as u32 % n
    }
}

fn learn(song: &Song, channel: usize, weights: &mut [[u32; 15]; 15], weight: u32) {
    for p in &song.patterns {
        let mut last: Option<i16> = None;
        let mut previous = 7;
        for row in &p.rows {
            if let Note::On(n) = row.cells[channel].note {
                if let Some(note) = last {
                    let interval = ((n as i16 - note).clamp(-7, 7) + 7) as usize;
                    weights[previous][interval] += weight;
                    previous = interval;
                }
                last = Some(n as i16);
            }
        }
    }
}

pub fn phrase(song: &Song, rows: usize, settings: &Settings) -> Events {
    let demo = crate::demo_song();
    let scale = if settings.minor {
        [0, 2, 3, 5, 7, 8, 10]
    } else {
        [0, 2, 4, 5, 7, 9, 11]
    };
    std::array::from_fn(|ch| {
        let mut weights = [[1; 15]; 15];
        learn(&demo, ch, &mut weights, 1);
        learn(song, ch, &mut weights, 4);
        let mut rng = Rng(settings.seed as u64 + (ch as u64 + 1) * 7919);
        let mut previous = 7;
        let mut pitch = [48, 24, 36][ch] + i16::from(settings.root % 12);
        let mut notes = Vec::new();
        for row in (0..rows).step_by(if ch == 1 { 4 } else { 2 }) {
            if row % 16 != 0 && rng.below(10) >= u32::from(settings.density) {
                continue;
            }
            let counts = &weights[previous];
            let mut draw = rng.below(counts.iter().sum());
            previous = counts
                .iter()
                .position(|count| {
                    if draw < *count {
                        true
                    } else {
                        draw -= count;
                        false
                    }
                })
                .unwrap();
            let base = [36, 12, 24][ch] + i16::from(settings.root % 12);
            let desired = (pitch + previous as i16 - 7).clamp(base, base + 23);
            pitch = (base..=base + 23)
                .filter(|n| scale.contains(&((n - base) % 12)))
                .min_by_key(|n| (desired - n).abs())
                .unwrap();
            notes.push((row, pitch as u8));
        }
        notes
    })
}

/// Replace the chosen voices at one order position. Other uses of a shared
/// pattern keep the original pattern, effects and instruments.
pub fn draft(song: &Song, pos: usize, events: &Events, settings: &Settings) -> Result<Song, String> {
    let id = *song.order.get(pos).ok_or("Select a song position.")?;
    let original = song.patterns.get(id as usize).ok_or("Select a pattern.")?;
    let locked = settings.locked;
    if locked.iter().all(|v| *v) {
        return Err("Unlock a channel to generate a variation.".into());
    }
    let mut output = song.clone();
    let mut pattern: Pattern = original.clone();
    let demo = crate::demo_song();
    for ch in 0..3 {
        if locked[ch] {
            continue;
        }
        if events[ch].is_empty() {
            return Err(format!("Channel {} has no notes.", ["A", "B", "C"][ch]));
        }
        if events[ch]
            .iter()
            .any(|&(row, pitch)| row >= pattern.rows.len() || pitch > 95)
            || events[ch].windows(2).any(|pair| pair[0].0 >= pair[1].0)
        {
            return Err("Notes must be in row order and inside the selected pattern and AY note range.".into());
        }
        if settings.keep_rhythm {
            let mut pitches = events[ch].iter().cycle();
            for row in &mut pattern.rows {
                if matches!(row.cells[ch].note, Note::On(_)) {
                    row.cells[ch].note = Note::On(pitches.next().unwrap().1);
                }
            }
            continue;
        }
        let sample = original
            .rows
            .iter()
            .filter_map(|r| r.cells[ch].sample)
            .find(|&n| n > 0 && output.samples.get(n as usize).is_some_and(Option::is_some));
        let instrument = match sample {
            Some(n) => n,
            None => {
                output.samples.resize(32, None);
                let slot = (1..32).find(|&i| output.samples[i].is_none()).unwrap_or(ch + 1);
                if output.samples[slot].is_none() {
                    output.samples[slot] = demo.samples[ch + 1].clone();
                }
                slot as u8
            }
        };
        // Speed commands apply to the whole pattern, including locked voices.
        for row in &mut pattern.rows {
            let speed = row.cells[ch].effect.filter(|e| matches!(e, crate::Effect::Speed(_)));
            row.cells[ch] = Cell {
                effect: speed,
                ..Cell::default()
            };
        }
        for &(row, note) in &events[ch] {
            let cell = &mut pattern.rows[row].cells[ch];
            cell.note = Note::On(note);
            cell.sample = Some(instrument);
        }
    }
    if pattern == *original {
        return Err("The phrase is unchanged. Try another seed or release Keep rhythm.".into());
    }
    if song.order.iter().filter(|p| **p == id).count() > 1 {
        if output.patterns.len() >= 85 {
            return Err("The song has no spare pattern for this variation.".into());
        }
        output.order[pos] = output.patterns.len() as u8;
        output.patterns.push(pattern);
    } else {
        output.patterns[id as usize] = pattern;
    }
    crate::to_pt3(&output).map_err(|e| e.to_string())?;
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn variations_are_repeatable_editable_and_isolate_shared_patterns() {
        let song = crate::demo_song();
        let mut opts = Settings::default();
        opts.locked[1] = true;
        let rows = song.patterns[0].rows.len();
        let a = phrase(&song, rows, &opts);
        assert_eq!(a, phrase(&song, rows, &opts));
        opts.seed += 1;
        assert_ne!(a, phrase(&song, rows, &opts));
        let out = draft(&song, 0, &a, &opts).unwrap();
        assert_ne!(out.order[0], out.order[2]);
        assert_eq!(out.patterns[0], song.patterns[0]);
        let p = &out.patterns[out.order[0] as usize];
        assert!(
            p.rows
                .iter()
                .zip(&song.patterns[0].rows)
                .all(|(a, b)| a.cells[1] == b.cells[1])
        );
        let bytes = crate::to_pt3(&out).unwrap();
        assert!(
            crate::Pt3Player::new(&bytes)
                .frames(100)
                .iter()
                .any(|f| (8..11).any(|r| f.regs[r] != 0))
        );
    }
    #[test]
    fn keep_rhythm_changes_only_pitches_and_rejects_bad_model_rows() {
        let song = crate::demo_song();
        let opts = Settings {
            keep_rhythm: true,
            ..Settings::default()
        };
        let p = &song.patterns[song.order[0] as usize];
        let mut events = phrase(&song, p.rows.len(), &opts);
        let out = draft(&song, 0, &events, &opts).unwrap();
        let mut pattern = out.patterns[out.order[0] as usize].clone();
        for (row, original) in pattern.rows.iter_mut().zip(&p.rows) {
            for (c, old) in row.cells.iter_mut().zip(original.cells) {
                if matches!(c.note, Note::On(_)) && matches!(old.note, Note::On(_)) {
                    c.note = old.note;
                }
            }
        }
        assert_eq!(&pattern, p);
        events[0].push((p.rows.len(), 42));
        assert!(draft(&song, 0, &events, &opts).is_err());
        let blank = Song::default();
        let opts = Settings::default();
        let notes = phrase(&blank, 64, &opts);
        let generated = draft(&blank, 0, &notes, &opts).unwrap();
        let bytes = crate::to_pt3(&generated).unwrap();
        assert!(
            crate::Pt3Player::new(&bytes)
                .frames(80)
                .iter()
                .any(|f| (8..11).any(|i| f.regs[i] > 0))
        );
    }
}
