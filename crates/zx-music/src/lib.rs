//! The Ferrite sound studio: AY music and beeper sound effects for
//! Spectrum games.
//!
//! * [`Song`]: a Pro Tracker 3 / Vortex Tracker II compatible song model
//!   (positions, patterns, samples, ornaments, effects, note tables).
//! * [`to_pt3`] / [`from_pt3`]: PT3 module files; [`text`]: a diff-friendly
//!   text form of the model.
//! * [`Pt3Player`]: the reference player, one interrupt at a time, giving
//!   the AY registers a Z80 player writes; [`render`] turns them into audio.
//! * [`z80player`]: Ferrite's own Z80 PT3 player routine (assembler source),
//!   producing exactly the same register writes.
//! * [`beeper`]: sound effects for the 48K speaker: an effect description,
//!   a Z80 engine and a renderer that predicts its speaker edges to the
//!   T-state.
//! * [`export`]: `.asm` sources, binaries and a demo `.tap`.
//! * U6.1, the music studio's core: [`roll`] (the piano roll's notes on
//!   the same patterns), [`tuning`] (each note's error in cents on a
//!   machine's AY clock), [`keymap`] (the rebindable computer-keyboard
//!   piano), [`studio`] (songs on emulated machines through the real Z80
//!   player: audio, T-states, sizes; mute, solo, stereo), [`analysis`]
//!   (spectrum, spectrogram, envelope shapes), [`midi`] (MIDI file
//!   import with a voice allocator) and [`turbosound`] (6 voices folded
//!   to 3).
//!
//! See README.md for the formats, the player APIs, sizes and timings.

#![forbid(unsafe_code)]

#[cfg(feature = "cue-bank")]
pub mod cue_bank;
pub mod analysis;
pub mod beeper;
pub mod beeper_music;
pub mod compose;
pub mod export;
pub mod keymap;
pub mod midi;
mod model;
mod player;
mod pt3;
pub mod render;
pub mod roll;
pub mod studio;
pub mod tables;
pub mod text;
pub mod tuning;
pub mod turbosound;
pub mod z80player;

pub use model::*;
pub use player::{AyFrame, FrameEvents, Pt3Player};
pub use pt3::{CompileError, ImportError, effective_version, from_pt3, module_version, to_pt3};

/// A short demo song (Am - F - C - G, lead, bass and drums), in the text
/// format: a starting point for new songs and the default of the demo tape.
pub fn demo_song() -> Song {
    text::from_text(DEMO_SONG_TEXT).expect("the demo song parses")
}

/// The text of [`demo_song`].
pub const DEMO_SONG_TEXT: &str = include_str!("demo_song.txt");
