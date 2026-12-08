//! A summary of the history for the timeline bar.

use crate::history::Mode;
use crate::{History, MarkKind, Pos};

#[derive(Clone, Debug, PartialEq)]
pub struct MarkerInfo {
    pub frame: u64,
    pub kind: MarkKind,
    pub label: String,
}

/// What the timeline draws.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HistoryStatus {
    pub recording: bool,
    /// The machine follows the recording (behind its end).
    pub replaying: bool,
    pub start: u64,
    pub end: u64,
    pub pos: Pos,
    pub frame_hz: f64,
    /// Keyframe frames (at most `MAX_TICKS`, evenly picked).
    pub keyframes: Vec<u64>,
    pub markers: Vec<MarkerInfo>,
    /// Where each history segment starts, and what began it.
    pub segments: Vec<(u64, String)>,
    /// The range an "undo the drop" would put back.
    pub dropped: Option<(u64, u64)>,
    pub bytes: usize,
    pub budget: usize,
    /// A replayed stretch disagreed with the recorded state hash here.
    pub diverged: Option<u64>,
}

const MAX_TICKS: usize = 600;
const MAX_MARKERS: usize = 400;

impl HistoryStatus {
    pub fn seconds(&self) -> f64 {
        (self.end - self.start) as f64 / self.frame_hz.max(1.0)
    }
}

impl History {
    pub fn status(&self) -> HistoryStatus {
        let n = self.keyframes.len();
        let step = n.div_ceil(MAX_TICKS).max(1);
        let keyframes = self.keyframes.iter().step_by(step).map(|k| k.pos.frame).collect();
        let m = self.markers.len();
        let mstep = m.div_ceil(MAX_MARKERS).max(1);
        // Loads always; the rest evenly picked when there are many.
        let markers = self
            .markers
            .iter()
            .enumerate()
            .filter(|(i, mk)| mk.kind == MarkKind::Load || i % mstep == 0)
            .map(|(_, mk)| MarkerInfo { frame: mk.pos.frame, kind: mk.kind, label: mk.label.clone() })
            .collect();
        HistoryStatus {
            recording: self.recording,
            replaying: self.mode == Mode::Replay && self.pos < self.end,
            start: self.start().frame,
            end: self.end.frame,
            pos: self.pos,
            frame_hz: self.frame_hz,
            keyframes,
            markers,
            segments: self.segments.iter().map(|s| (s.start.frame, s.label.clone())).collect(),
            dropped: self.dropped_range().map(|(a, b)| (a.frame, b.frame)),
            bytes: self.bytes,
            budget: self.settings.budget_bytes,
            diverged: self.diverged,
        }
    }
}
