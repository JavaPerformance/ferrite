//! The piano roll's view of the song (U6.1): notes with a start and a
//! length, read from and written to the same pattern cells the tracker
//! shows, so an edit in either view is the other's too (there is one song
//! model; this module only reads and edits it).
//!
//! A note starts at a cell with `Note::On` and lasts until the next
//! `Note::On` or `Note::Off` in its channel, or the end of the pattern.

use crate::{Cell, Note, Pattern, Song};

/// A note as the piano roll draws it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RollNote {
    /// Channel 0-2 (A, B, C).
    pub chan: usize,
    pub row: usize,
    /// Rows it sounds (at least 1).
    pub len: usize,
    pub note: u8,
    /// The cell's sample and volume, if it sets them.
    pub sample: Option<u8>,
    pub volume: Option<u8>,
    /// It ends with an explicit note off (rather than the next note or
    /// the pattern's end).
    pub ends_with_off: bool,
}

/// The notes of a pattern, by channel then row.
pub fn pattern_notes(p: &Pattern) -> Vec<RollNote> {
    let rows = p.rows.len();
    let mut out = Vec::new();
    for chan in 0..3 {
        let mut open: Option<RollNote> = None;
        for (r, row) in p.rows.iter().enumerate() {
            let cell = &row.cells[chan];
            match cell.note {
                Note::Empty => {}
                Note::Off => {
                    if let Some(mut n) = open.take() {
                        n.len = r - n.row;
                        n.ends_with_off = true;
                        out.push(n);
                    }
                }
                Note::On(note) => {
                    if let Some(mut n) = open.take() {
                        n.len = r - n.row;
                        out.push(n);
                    }
                    open = Some(RollNote {
                        chan,
                        row: r,
                        len: 1,
                        note,
                        sample: cell.sample,
                        volume: cell.volume,
                        ends_with_off: false,
                    });
                }
            }
        }
        if let Some(mut n) = open.take() {
            n.len = rows - n.row;
            out.push(n);
        }
    }
    out
}

/// The note sounding in `chan` at `row`, if any.
pub fn note_at(p: &Pattern, chan: usize, row: usize) -> Option<RollNote> {
    pattern_notes(p).into_iter().find(|n| n.chan == chan && row >= n.row && row < n.row + n.len)
}

/// Draw a note: `note` at `row` for `len` rows in `chan`, with `sample`
/// (kept from the cell if `None`). A note that was sounding there is cut
/// at `row`; the new note ends with a note off at `row + len` unless the
/// pattern ends first or another note starts there.
pub fn add_note(p: &mut Pattern, chan: usize, row: usize, len: usize, note: u8, sample: Option<u8>) {
    let rows = p.rows.len();
    if row >= rows || chan > 2 {
        return;
    }
    let len = len.max(1);
    // Rows the new note covers lose their notes (a note drawn over others
    // replaces them).
    for r in row + 1..(row + len).min(rows) {
        p.rows[r].cells[chan].note = Note::Empty;
    }
    let cell = &mut p.rows[row].cells[chan];
    cell.note = Note::On(note.min(95));
    if sample.is_some() {
        cell.sample = sample;
    }
    let end = row + len;
    if end < rows && p.rows[end].cells[chan].note == Note::Empty {
        p.rows[end].cells[chan].note = Note::Off;
    }
}

/// Remove the note starting at `row` in `chan` (and the note off that
/// ended it). The cell's other columns (sample, effect...) stay.
pub fn remove_note(p: &mut Pattern, chan: usize, row: usize) {
    let Some(n) = pattern_notes(p).into_iter().find(|n| n.chan == chan && n.row == row) else { return };
    p.rows[row].cells[chan].note = Note::Empty;
    if n.ends_with_off {
        p.rows[row + n.len].cells[chan].note = Note::Empty;
    }
}

/// Move the note starting at `row` in `chan` to `new_row` with pitch
/// `new_note`, keeping its length, sample and volume.
pub fn move_note(p: &mut Pattern, chan: usize, row: usize, new_row: usize, new_note: u8) {
    let Some(n) = pattern_notes(p).into_iter().find(|n| n.chan == chan && n.row == row) else { return };
    let old: Cell = p.rows[row].cells[chan];
    remove_note(p, chan, row);
    let cell = &mut p.rows[row].cells[chan];
    // The cell's sample and volume go with the note.
    if cell.sample == old.sample {
        cell.sample = None;
    }
    if cell.volume == old.volume {
        cell.volume = None;
    }
    let new_row = new_row.min(p.rows.len().saturating_sub(1));
    add_note(p, chan, new_row, n.len, new_note, n.sample);
    if n.volume.is_some() {
        p.rows[new_row].cells[chan].volume = n.volume;
    }
}

/// Every note of the song in play order: (order position, note).
pub fn song_notes(song: &Song) -> Vec<(usize, RollNote)> {
    let mut out = Vec::new();
    for (pos, &pat) in song.order.iter().enumerate() {
        if let Some(p) = song.patterns.get(pat as usize) {
            out.extend(pattern_notes(p).into_iter().map(|n| (pos, n)));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_last_until_the_next_event() {
        let mut p = Pattern::new(16);
        p.rows[0].cells[0] = Cell::note(36, 1);
        p.rows[4].cells[0].note = Note::On(40);
        p.rows[6].cells[0].note = Note::Off;
        p.rows[2].cells[1] = Cell::note(24, 2);
        let n = pattern_notes(&p);
        assert_eq!(n.len(), 3);
        assert_eq!((n[0].row, n[0].len, n[0].note, n[0].ends_with_off), (0, 4, 36, false));
        assert_eq!((n[1].row, n[1].len, n[1].note, n[1].ends_with_off), (4, 2, 40, true));
        assert_eq!((n[2].chan, n[2].row, n[2].len), (1, 2, 14));
        assert_eq!(note_at(&p, 0, 5).map(|n| n.note), Some(40));
        assert_eq!(note_at(&p, 0, 7), None);
    }

    #[test]
    fn draw_move_and_remove() {
        let mut p = Pattern::new(16);
        add_note(&mut p, 2, 3, 4, 50, Some(3));
        assert_eq!(p.rows[3].cells[2], Cell::note(50, 3));
        assert_eq!(p.rows[7].cells[2].note, Note::Off);
        let n = pattern_notes(&p);
        assert_eq!((n[0].row, n[0].len), (3, 4));
        move_note(&mut p, 2, 3, 8, 52);
        assert!(p.rows[3].cells[2].is_empty() && p.rows[7].cells[2].is_empty());
        assert_eq!(p.rows[8].cells[2], Cell::note(52, 3));
        assert_eq!(p.rows[12].cells[2].note, Note::Off);
        remove_note(&mut p, 2, 8);
        assert!(pattern_notes(&p).is_empty());
        assert_eq!(p.rows[8].cells[2].sample, Some(3), "the cell's sample stays");
    }
}
