//! Ferrite's compatibility sweep (docs/compat/SWEEP.md).
//!
//! For each title of a local collection (`catalog`): choose the machine
//! with `zx::assess`, load the file headless as the studio would, play a
//! minute with a deterministic random-input bot (`bot`, `run`), classify
//! what happened (`classify`), and write rows, a summary and contact
//! sheets (`report`). The collection is only read.

pub mod bot;
pub mod catalog;
pub mod classify;
pub mod image;
pub mod ocr;
// The run loop one frame at a time, for other drivers (the playtester, docs/studio/S5.md).
pub mod recorder;
pub mod report;
pub mod run;
pub mod suites;
pub mod sweep;
