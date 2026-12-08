//! Tuning (U6.1): what each note of a song's note table sounds like on a
//! machine's AY clock, and how far that is from equal temperament.
//!
//! The AY's tone frequency is `clock / (16 × period)`, `period` 1..=4095.
//! Note numbers are Pro Tracker's: note 0 is C-1 (32.70 Hz), note 45 is
//! A-4 (440 Hz), so note `n` is MIDI note `n + 24`. The error of a note in
//! cents is `1200 × log2(f_played / f_ideal)` with
//! `f_ideal = 440 × 2^((n - 45) / 12)`.

use crate::tables::ToneTableVariant;

/// The AY's clock on a machine.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AyClock {
    /// 128K, +2, +2A, +3: 1.7734 MHz (half the 3.5469 MHz CPU clock).
    Spectrum128k,
    /// Pentagon: 1.75 MHz.
    Pentagon,
    /// An AY interface on a 48K: its own clock, set by the user (the
    /// emulated interface runs at 1.75 MHz, half the 48K's CPU clock).
    Ay48k(f64),
}

impl AyClock {
    /// The clock in Hz.
    pub fn hz(self) -> f64 {
        match self {
            AyClock::Spectrum128k => 1_773_450.0,
            AyClock::Pentagon => 1_750_000.0,
            AyClock::Ay48k(hz) => hz,
        }
    }

    pub fn name(self) -> String {
        match self {
            AyClock::Spectrum128k => "128K AY (1.7734 MHz)".into(),
            AyClock::Pentagon => "Pentagon AY (1.75 MHz)".into(),
            AyClock::Ay48k(hz) => format!("AY on a 48K ({:.4} MHz)", hz / 1e6),
        }
    }

    /// The default clock of an AY on a 48K (the emulated interface's).
    pub const AY48K_DEFAULT_HZ: f64 = 1_750_000.0;
}

/// Equal-tempered frequency of note `n` (C-1 = 0), A-4 = 440 Hz.
pub fn ideal_hz(note: f64) -> f64 {
    440.0 * 2f64.powf((note - 45.0) / 12.0)
}

/// The tone frequency of an AY tone period on `clock_hz`.
pub fn period_hz(period: u16, clock_hz: f64) -> f64 {
    clock_hz / (16.0 * period.clamp(1, 4095) as f64)
}

/// Cents from note `note`'s ideal pitch to `hz` (positive = sharp).
pub fn cents(hz: f64, note: f64) -> f64 {
    1200.0 * (hz / ideal_hz(note)).log2()
}

/// The ideal tone period of `note` on `clock_hz` (unrounded).
pub fn ideal_period(note: f64, clock_hz: f64) -> f64 {
    clock_hz / (16.0 * ideal_hz(note))
}

/// The nearest note (fractional) to a frequency: `45 + 12 log2(hz / 440)`.
pub fn note_of_hz(hz: f64) -> f64 {
    45.0 + 12.0 * (hz / 440.0).log2()
}

/// One note of a note table on a clock.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NoteTuning {
    pub note: u8,
    pub period: u16,
    pub hz: f64,
    /// Error from equal temperament (A-4 = 440 Hz), in cents.
    pub cents: f64,
}

/// All 96 notes of a table variant on a clock.
pub fn table_tuning(table: ToneTableVariant, clock_hz: f64) -> Vec<NoteTuning> {
    table
        .periods()
        .iter()
        .enumerate()
        .map(|(n, &p)| {
            let hz = period_hz(p, clock_hz);
            NoteTuning { note: n as u8, period: p, hz, cents: cents(hz, n as f64) }
        })
        .collect()
}

/// The notes the AY can play at all on `clock_hz` (period 1..=4095
/// within half a semitone), as a range of Pro Tracker note numbers
/// (notes below C-1 or above B-8 are cut to the tracker's 0..=95).
pub fn ay_range(clock_hz: f64) -> (u8, u8) {
    // Lowest: period 4095; highest useful: period 1 is clock/16, far above
    // the tracker's notes.
    let lo = note_of_hz(period_hz(4095, clock_hz)).ceil().clamp(0.0, 95.0) as u8;
    let hi = note_of_hz(period_hz(1, clock_hz)).floor().clamp(0.0, 95.0) as u8;
    (lo, hi)
}

/// The best period for each note on `clock_hz` (rounded), and its error:
/// how well the AY *could* be tuned on this clock (the error grows at the
/// top, where periods are small integers).
pub fn best_tuning(clock_hz: f64) -> Vec<NoteTuning> {
    (0..96u8)
        .map(|n| {
            let p = ideal_period(n as f64, clock_hz).round().clamp(1.0, 4095.0) as u16;
            let hz = period_hz(p, clock_hz);
            NoteTuning { note: n, period: p, hz, cents: cents(hz, n as f64) }
        })
        .collect()
}

/// The least and most error (cents) of `notes` in `lo..=hi`.
pub fn error_range(notes: &[NoteTuning], lo: u8, hi: u8) -> (f64, f64) {
    notes
        .iter()
        .filter(|t| t.note >= lo && t.note <= hi)
        .fold((f64::MAX, f64::MIN), |(a, b), t| (a.min(t.cents), b.max(t.cents)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a4_is_440_and_c1_is_32_7() {
        assert!((ideal_hz(45.0) - 440.0).abs() < 1e-9);
        assert!((ideal_hz(0.0) - 32.703).abs() < 0.001);
        assert!((note_of_hz(440.0) - 45.0).abs() < 1e-9);
    }

    #[test]
    fn asm_table_is_tuned_for_1_75_mhz() {
        let t = table_tuning(ToneTableVariant::AsmPsc, AyClock::Pentagon.hz());
        // On its own clock the notes up to B-5 are within the period's
        // rounding (half a period step, plus a little); the top octaves
        // are rounded less well by the table (B-8 is 80 cents sharp).
        for n in 0..60 {
            let bound = 1200.0 * (1.0 + 0.6 / t[n].period as f64).log2();
            assert!(t[n].cents.abs() < bound, "note {n}: {} cents", t[n].cents);
        }
        // The same table on the 128K's faster clock is sharp by
        // 1200 log2(1.77345 / 1.75) = 23.1 cents.
        let t128 = table_tuning(ToneTableVariant::AsmPsc, AyClock::Spectrum128k.hz());
        for n in 0..96 {
            let d = t128[n].cents - t[n].cents;
            assert!((d - 1200.0 * (1_773_450.0f64 / 1_750_000.0).log2()).abs() < 1e-6);
        }
    }

    #[test]
    fn range_follows_the_clock() {
        let (lo, hi) = ay_range(1_773_450.0);
        // 1.7734 MHz / 16 / 4095 = 27.07 Hz: just above A-0 (27.5 Hz is
        // below C-1), so every tracker note from C-1 up.
        assert_eq!((lo, hi), (0, 95));
        // A 4 MHz AY cannot go below 61 Hz (note 11, B-1).
        let (lo, _) = ay_range(4_000_000.0);
        assert_eq!(lo, 11);
    }
}
