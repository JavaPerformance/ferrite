//! Game build pipeline for Ferrite: ZX0 compression, Z80 decompressors, a
//! TAP/TZX builder with a BASIC loader, loading screen and turbo loader, and
//! a manifest-driven `build` that assembles a game and writes its tapes.
//!
//! ```no_run
//! use zx_pack::{LoaderOptions, TapeBuilder, Turbo};
//! # let (scr, code) = (vec![0u8; 6912], vec![0xC9u8]);
//! let mut t = TapeBuilder::new("mygame");
//! t.basic_loader(LoaderOptions { entry: Some(32768), border: Some(0), ..Default::default() });
//! t.loading_screen(&scr);
//! t.code_compressed("code", 32768, &code);
//! let tap = t.to_tap();
//! let tzx = t.to_tzx(Some(Turbo::x3()));
//! ```
//!
//! See README.md for the ZX0 format, the decompressor's cost, the tape
//! layout, the manifest format and the turbo loader.

#![forbid(unsafe_code)]

mod bankload;
pub mod banks;
mod basic;
mod build;
pub mod include;
mod manifest;
pub mod routines;
mod tape;
pub mod turbo;
pub mod zx0;

use std::fmt;

pub use bankload::BankBlock;
pub use basic::list as list_basic;
pub use build::{BlockReport, BuildOutput, OutputFile, Report, build, package};
pub use include::{Expanded, ProjectBuild, ProjectFailure, SourceError, build_project, expand_includes, read_manifest};
pub use manifest::{Basic, BlockSpec, Compile, Format, Hardware, Joystick, KitSpec, Manifest, edit_asset};
pub use tape::{BlockLayout, Boot, Layout, LoaderOptions, MIN_CODE, Machine, Packing, TapeBuilder, TapeInfo, Target};
pub use turbo::{Stripes, Turbo};

/// Why a build failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BuildError {
    /// The manifest is malformed (1-based line).
    Manifest { line: usize, message: String },
    /// A file could not be read.
    Io { file: String, message: String },
    /// The source did not assemble.
    Asm { file: String, errors: Vec<z80_asm::AsmError> },
    /// The blocks cannot be placed in memory or on the tape.
    Layout(String),
}

impl fmt::Display for BuildError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BuildError::Manifest { line, message } => write!(f, "manifest line {line}: {message}"),
            BuildError::Io { file, message } => write!(f, "{file}: {message}"),
            BuildError::Asm { file, errors } => {
                write!(f, "{file}: {} error(s)", errors.len())?;
                for e in errors.iter().take(20) {
                    write!(f, "\n  {file}:{e}")?;
                }
                Ok(())
            }
            BuildError::Layout(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for BuildError {}
