//! [`PlayerPosition`]: the player's whole dynamic state without the tape,
//! for exact save states (time travel keyframes, docs/studio/S4.md).
//!
//! The machine's own save state keeps only the block index and whether the
//! tape plays; a state taken in the middle of a block (a turbo loader, a
//! pilot tone the fast-load trap waits in) then comes back at the start of
//! that block. A position restores the signal to the exact T-state.

use super::TapePlayer;
use crate::generator::Gen;

/// Where a [`TapePlayer`] is, to the T-state: the generator, the current
/// segment and the look-ahead. Opaque; restore it into a player of the
/// same tape with [`TapePlayer::set_position`].
#[derive(Clone, Debug)]
pub struct PlayerPosition {
    sig: Gen,
    playing: bool,
    stop_event: bool,
    level: bool,
    primed: bool,
    seg_left: u64,
    seg_total: u64,
    seg_flags: u8,
    clock: u64,
    next_edge_at: Option<u64>,
    edge_horizon: u64,
    /// The tape's block count (a position only fits its own tape).
    blocks: usize,
}

impl PlayerPosition {
    /// The block being played (as [`TapePlayer::current_block`]).
    pub fn block(&self) -> usize {
        self.sig.block
    }

    pub fn is_playing(&self) -> bool {
        self.playing
    }
}

impl TapePlayer {
    /// The player's exact position (everything but the tape itself).
    pub fn position(&self) -> PlayerPosition {
        PlayerPosition {
            sig: self.sig.clone(),
            playing: self.playing,
            stop_event: self.stop_event,
            level: self.level,
            primed: self.primed,
            seg_left: self.seg_left,
            seg_total: self.seg_total,
            seg_flags: self.seg_flags,
            clock: self.clock,
            next_edge_at: self.next_edge_at,
            edge_horizon: self.edge_horizon,
            blocks: self.tape.blocks.len(),
        }
    }

    /// Go back (or forward) to a position taken from this tape. Returns
    /// false, changing nothing, if it was taken from a different tape.
    pub fn set_position(&mut self, p: &PlayerPosition) -> bool {
        if p.blocks != self.tape.blocks.len() {
            return false;
        }
        self.sig = p.sig.clone();
        self.playing = p.playing;
        self.stop_event = p.stop_event;
        self.level = p.level;
        self.primed = p.primed;
        self.seg_left = p.seg_left;
        self.seg_total = p.seg_total;
        self.seg_flags = p.seg_flags;
        self.clock = p.clock;
        self.next_edge_at = p.next_edge_at;
        self.edge_horizon = p.edge_horizon;
        true
    }
}

#[cfg(test)]
mod tests {
    use crate::{Tape, TapePlayer};

    fn tap(data: &[u8]) -> Vec<u8> {
        let mut v = Vec::new();
        v.extend_from_slice(&((data.len() + 2) as u16).to_le_bytes());
        v.push(0xFF);
        v.extend_from_slice(data);
        v.push(data.iter().fold(0xFF, |a, b| a ^ b));
        v
    }

    #[test]
    fn a_position_restores_the_signal_mid_block() {
        let tape = Tape::from_bytes(&tap(&[0x55; 300]), "t.tap").unwrap();
        let mut p = TapePlayer::new(tape, 3_500_000.0);
        p.play();
        for _ in 0..20 { p.advance(61_728); }
        let pos = p.position();
        let mut a = Vec::new();
        for _ in 0..400 {
            p.advance(997);
            a.push(p.level());
        }
        p.set_position(&pos);
        let mut b = Vec::new();
        for _ in 0..400 {
            p.advance(997);
            b.push(p.level());
        }
        assert_eq!(a, b);
    }
}
