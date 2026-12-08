//! Z80 unit tests for Ferrite game projects.
//!
//! A test calls one routine of the game on an emulated Spectrum with
//! given registers and memory, runs it to its `RET`, and checks what came
//! out: registers, flags, memory, the screen (text, attributes, pixels, a
//! PNG snapshot) and how many T-states it took. Tests live in the
//! project's `tests/*.toml` files (see README.md for the format).
//!
//! ```no_run
//! use zx_unit::{DirProject, Options, run_project};
//! let report = run_project(&DirProject::new("my-game"), &Options::default());
//! println!("{}", report.text(40));
//! assert!(report.ok());
//! ```
//!
//! The pieces are usable on their own: [`call::call`] (one routine on any
//! machine: the AI designer's `call_routine` tool uses it), [`spec`] (the
//! file format, or build [`TestSpec`]s in code), [`Program`] (a project
//! built from its manifest, or an assembled image from a compiler) and
//! [`run_files`].

pub mod call;
pub mod function;
pub mod input;
pub mod measure;
pub mod ocr;
pub mod project;
pub mod routines;
pub mod runner;
pub mod spec;
pub mod symbols;

pub use call::{Call, CallSpec, End, Reg};
pub use input::Num;
pub use project::{DirProject, ProjectFiles};
pub use runner::{Options, Program, Report, Runner, TestResult, run_files, run_project, skeleton};
pub use spec::{TestFile, TestSpec};
pub use symbols::{Resolve, Symbols, parse_number};
