//! TurboSound (U6.1): six voices on two AYs, as two songs (one per AY,
//! as Vortex Tracker writes them), and [`fold`] to three voices for a
//! machine with one AY.
//!
//! The fold walks both songs row by row (one pass through each order
//! list). Output channel `c` plays AY 1's channel `c`; when that channel
//! is silent (before its first note or after a note off), AY 2's channel
//! `c` takes it over until AY 1 plays again. AY 2 notes that find their
//! channel busy are lost and counted. AY 2's samples and ornaments move to
//! free slots (equal ones are shared).

use crate::{Cell, Note, Ornament, Pattern, Row, Sample, Song};

/// What the fold did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FoldReport {
    /// AY 2 notes played in a free AY 1 channel.
    pub moved: usize,
    /// AY 2 notes lost (their channel busy on AY 1).
    pub lost: usize,
    /// AY 2 notes cut short when AY 1 started a note over them.
    pub cut: usize,
    pub warnings: Vec<String>,
}

/// The song's rows in play order (one pass).
pub fn flatten(song: &Song) -> Vec<Row> {
    song.order.iter().filter_map(|&p| song.patterns.get(p as usize)).flat_map(|p| p.rows.iter().cloned()).collect()
}

fn slot_for<T: PartialEq + Clone>(slots: &mut [Option<T>], item: &T, first: usize) -> Option<usize> {
    if let Some(i) = (first..slots.len()).find(|&i| slots[i].as_ref() == Some(item)) {
        return Some(i);
    }
    let i = (first..slots.len()).find(|&i| slots[i].is_none())?;
    slots[i] = Some(item.clone());
    Some(i)
}

/// Fold two AYs' songs (`a` on AY 1, `b` on AY 2) into one three-voice song.
pub fn fold(a: &Song, b: &Song) -> (Song, FoldReport) {
    let mut rep = FoldReport::default();
    if a.speed != b.speed {
        rep.warnings.push(format!("AY 2's speed {} differs: AY 1's {} is used", b.speed, a.speed));
    }
    let mut out = Song { order: Vec::new(), patterns: Vec::new(), loop_position: 0, ..a.clone() };
    // AY 2's samples and ornaments in the output's slots.
    let mut smap = [None; 32];
    let mut lost_samples = 0;
    for (i, s) in b.samples.iter().enumerate() {
        if let Some(s) = s {
            smap[i] = slot_for::<Sample>(&mut out.samples, s, 1);
            if smap[i].is_none() {
                lost_samples += 1;
            }
        }
    }
    let mut omap = [None; 16];
    for (i, o) in b.ornaments.iter().enumerate() {
        let o = o.clone().unwrap_or_else(Ornament::empty);
        omap[i] = if i == 0 && b.ornaments[0].is_none() && a.ornaments[0].is_none() {
            Some(0)
        } else {
            slot_for::<Ornament>(&mut out.ornaments, &o, 1)
        };
    }
    if lost_samples > 0 {
        rep.warnings.push(format!("{lost_samples} of AY 2's samples did not fit (sample 1 used)"));
    }
    let map_cell = |c: &Cell| -> Cell {
        Cell {
            sample: c.sample.map(|s| smap[s as usize & 31].unwrap_or(1) as u8),
            ornament: c.ornament.map(|o| omap[o as usize & 15].unwrap_or(0) as u8),
            ..*c
        }
    };
    let ra = flatten(a);
    let rb = flatten(b);
    let mut a_on = [false; 3];
    let mut b_on = [false; 3];
    let mut owner_b = [false; 3];
    let mut rows = Vec::with_capacity(ra.len());
    for (i, r) in ra.iter().enumerate() {
        let empty = Row::default();
        let rb_row = rb.get(i).unwrap_or(&empty);
        let mut row = Row { envelope_period: r.envelope_period, noise: r.noise.or(rb_row.noise), cells: r.cells };
        for c in 0..3 {
            let (ca, cb) = (&r.cells[c], &rb_row.cells[c]);
            let a_note = matches!(ca.note, Note::On(_));
            let b_note = matches!(cb.note, Note::On(_));
            match ca.note {
                Note::On(_) => a_on[c] = true,
                Note::Off => a_on[c] = false,
                Note::Empty => {}
            }
            let b_was_on = b_on[c];
            match cb.note {
                Note::On(_) => b_on[c] = true,
                Note::Off => b_on[c] = false,
                Note::Empty => {}
            }
            if a_note {
                if owner_b[c] && b_was_on {
                    rep.cut += 1;
                }
                owner_b[c] = false;
                if b_note {
                    rep.lost += 1;
                }
                continue;
            }
            // AY 1's channel is silent here: AY 2 may use it.
            if b_note && !a_on[c] {
                owner_b[c] = true;
                row.cells[c] = map_cell(cb);
                if cb.envelope.is_some() {
                    row.envelope_period = rb_row.envelope_period;
                }
                rep.moved += 1;
            } else if b_note {
                rep.lost += 1;
            } else if owner_b[c] && !a_on[c] {
                row.cells[c] = map_cell(cb);
            } else {
                owner_b[c] = false;
            }
        }
        rows.push(row);
    }
    if rb.len() > ra.len() {
        let n = rb[ra.len()..].iter().flat_map(|r| r.cells.iter()).filter(|c| matches!(c.note, Note::On(_))).count();
        if n > 0 {
            rep.lost += n;
            rep.warnings.push(format!("AY 2 is longer: {n} notes after AY 1's end lost"));
        }
    }
    for chunk in rows.chunks(64) {
        if out.patterns.len() > crate::MAX_PATTERN {
            rep.warnings.push("cut at 85 patterns".into());
            break;
        }
        out.order.push(out.patterns.len() as u8);
        out.patterns.push(Pattern { rows: chunk.to_vec() });
    }
    if out.patterns.is_empty() {
        out.patterns.push(Pattern::new(64));
        out.order.push(0);
    }
    if rep.lost > 0 {
        rep.warnings.push(format!("{} of AY 2's notes lost: their channel was busy on AY 1", rep.lost));
    }
    (out, rep)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ay2_fills_silent_channels() {
        let mut a = Song::default();
        a.samples[1] = Some(Sample::constant(crate::SampleTick::default()));
        let mut b = a.clone();
        b.samples[1] = Some(Sample::constant(crate::SampleTick::tone(9)));
        // AY 1: channel A plays all along, channel B rests until row 8.
        a.patterns[0].rows[0].cells[0] = Cell::note(36, 1);
        a.patterns[0].rows[8].cells[1] = Cell::note(40, 1);
        // AY 2: notes on A (lost: busy) and B at rows 0 and 4 (moved).
        b.patterns[0].rows[0].cells[0] = Cell::note(60, 1);
        b.patterns[0].rows[0].cells[1] = Cell::note(48, 1);
        b.patterns[0].rows[4].cells[1] = Cell::note(50, 1);
        let (f, rep) = fold(&a, &b);
        assert_eq!((rep.moved, rep.lost, rep.cut), (2, 1, 1), "{rep:?}");
        let p = &f.patterns[0];
        assert_eq!(p.rows[0].cells[0].note, Note::On(36));
        assert_eq!(p.rows[0].cells[1].note, Note::On(48));
        // AY 2's sample went to a free slot.
        assert_eq!(p.rows[0].cells[1].sample, Some(2));
        assert_eq!(f.samples[2], b.samples[1]);
        assert_eq!(p.rows[4].cells[1].note, Note::On(50));
        assert_eq!(p.rows[8].cells[1].note, Note::On(40));
        assert!(f.validate().is_empty());
    }
}
