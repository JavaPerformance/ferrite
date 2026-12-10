//! Ferrite Game Kit and the showcase game: asset generation (font,
//! sprites, tiles, levels, music, loading screen), the build (through
//! `zxc::project`, the studio's build path) and helpers for play-testing in
//! `zx::Machine`. The Z80 sources live in `games/kit` and
//! `games/showcase`.

pub mod art;
pub mod assets;
pub mod template_assets;
pub mod demo;
pub mod flight;
pub mod font;
pub mod gauges;
pub mod glimmerwood2;
pub mod harness;
pub mod hwtest;
pub mod kit_support;
pub mod tile_maps;
pub mod front_end;
pub mod scrolling;
pub mod flight_kit;
pub mod loworbit;
pub mod rooms;
pub mod saltglass;
pub mod cogwhistle;
pub mod course;
pub mod levels;
pub mod music;
pub mod screens;
pub mod showcase;
pub mod skerry;
pub mod swarm;
pub mod tideway;
pub mod tricks;
pub mod project;
pub mod vector;

pub use project::{games_dir, Project};
