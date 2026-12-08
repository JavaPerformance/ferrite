//! The graphics studio's core (stage U5.0): one asset model and one API
//! for every graphics editor and for the AI tools.
//!
//! * [`model`]: a [`Document`] (one asset file) holds items: images
//!   (sprite frames with layers, colours, masks, hotspot and hitbox,
//!   reference images), animations (step lists, keyframe tracks), tile
//!   sets, fonts, screens, and stubs that later editors (maps, isometric
//!   rooms, vector pictures) extend.
//! * [`text`]: the text format, one item a line, diffable and versioned
//!   (`format 2`). K3's `.anim` files (format 1) are read as they are and,
//!   while they use nothing newer, written back byte for byte as format 1.
//! * [`ops`]: typed operations ([`Op`]) with exact inverses, and
//!   [`undo::UndoStack`] (labelled steps, a generic stack any editor can use).
//! * [`proposal`]: a change set with before/after pictures and a cost
//!   delta. AI edits are always proposals; nothing applies silently.
//! * [`target`]: the machine targets (48K, 128K, +2A/+3, Timex hi-colour
//!   and hi-res, ULAplus, Pentagon), each with its colour cells, frame
//!   length and a derived preview drawn as the emulator's ULA draws it.
//! * [`cost`]: bytes, ZX0 size, bank and draw T-states from the Game Kit's
//!   `;@ cost` contracts, against the frame.
//! * [`style`]: the per-project style sheet editors and AIs read.
//! * [`critique`]: clash count, legibility at 1x, silhouette, mask errors,
//!   frame-to-frame change.
//! * [`clash`] (U5.2): colour clash measured from the Kit's sprite table,
//!   the colour plan the engine reads, heat maps, the optimiser;
//!   [`ulaplus`]: ULAplus palettes as the Kit's palette block.
//! * [`render`], [`cvd`], [`grab`], [`export`]: pictures (PNG for the AI),
//!   colour-blind simulation, a screen region to an asset, PNG frames to
//!   images, and the assembler a build and live reload use.
//!
//! No UI and no file system access here (callers read and write); the
//! studio (`crates/ferrite/src/ui/gfx`) and the MCP tools
//! (`crates/ferrite-ai/src/tools/assets.rs`) both go through this API.

#![forbid(unsafe_code)]

// U5.3: the animation studio (keyframes, motion paths, cut-out rigs).
pub mod anim;
pub mod clash;
pub mod cost;
pub mod critique;
pub mod cvd;
pub mod export;
pub mod grab;
pub mod iso;
pub mod map;
pub mod model;
pub mod ops;
pub mod path;
pub mod pixel;
pub mod rig;
pub mod proposal;
pub mod render;
pub mod style;
pub mod target;
pub mod text;
pub mod ulaplus;
pub mod undo;

pub use model::{
    AnimItem, AttrPlane, Document, Ease, Export, FontItem, ImageItem, Item, Key, Kind, Layer, RefImage, ScreenItem,
    ScreenMode, StubItem, Tile, TilesItem, Track,
};
pub use ops::{Op, Px};
pub use proposal::{Proposal, ProposalStatus};
pub use style::StyleSheet;
pub use target::Target;
pub use undo::{UndoStack, Undoable};

/// The newest format this crate writes.
pub const FORMAT: u32 = 2;

/// File extensions the studio opens as asset documents.
pub const EXTENSIONS: [&str; 2] = ["anim", "zxa"];

/// Is this a file the graphics studio opens (`.anim`, `.zxa`)?
pub fn is_asset_path(name: &str) -> bool {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    EXTENSIONS.contains(&ext.as_str())
}
