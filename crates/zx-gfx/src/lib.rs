//! Spectrum graphics tools: the data and algorithm layer under Ferrite's
//! graphics editors.
//!
//! * [`Screen`] (6144-byte bitmap in the Spectrum's interleaved layout +
//!   768 attributes), [`HiColourScreen`] (Timex 8x1 attributes) and
//!   [`UlaPlusScreen`] (64-colour palette), with `.scr` load/save and RGBA
//!   rendering.
//! * [`convert`]: any RGBA image to a Spectrum screen (fit/crop/resample,
//!   adjustments, perceptual colour distance, per-cell attribute choice,
//!   ordered and error-diffusion dithering that respect the two colours of
//!   each cell), plus the Timex and ULAplus variants.
//! * [`Sprite`] (1 bpp, optional mask and attributes): pre-shifting,
//!   mirroring, rotation, mask generation, import from images.
//! * [`TileSet`] / [`TileMap`]: cut an image into tiles, deduplicate
//!   (including mirrored tiles).
//! * [`Font`]: 96 x 8 bytes like the ROM character set, and UDGs.
//! * [`export`]: Ferrite assembler source (`DB` lines with ASCII-art
//!   previews) and raw binary in the layouts sprite routines use.
//! * [`preview`]: RGBA previews of screens (grid, clash highlight),
//!   sprites, tiles and maps.
//! * [`raster`], [`model`], [`wire`]: the Game Kit's pixel routines as
//!   exact models, the wireframe object format with `make_model`, and
//!   the reference renderer that draws a 3D frame exactly as the Kit's
//!   `wire.asm` does.
//!
//! Everything is plain data plus pure functions; nothing here touches the
//! file system or the network. See README.md for the algorithms.
//!
//! ```
//! use zx_gfx::{convert, ConvertOptions, Dither, Fit, Image, Prepared};
//!
//! let photo = Image::filled(640, 480, [200, 120, 40, 255]);
//! let opts = ConvertOptions { fit: Fit::Cover, dither: Dither::FloydSteinberg, ..Default::default() };
//! let c = convert(&photo, &opts);
//! assert_eq!(c.result.to_scr().len(), 6912);
//! println!("ΔE {:.1} in {:?}", c.error.perceived, c.timings.total());
//!
//! // Interactive: resample once, re-quantise as settings change.
//! let prepared = Prepared::screen(&photo, &opts);
//! let preview = prepared.to_screen(&ConvertOptions { dither: Dither::Bayer4, ..opts.clone() });
//! let rgba = preview.result.render(false); // 256x192 RGBA for the UI
//! assert_eq!(rgba.data.len(), 256 * 192 * 4);
//! ```

#![forbid(unsafe_code)]

pub mod anim;
pub mod colour;
pub mod convert;
pub mod export;
mod font;
mod image;
mod import;
pub mod loading;
pub mod model;
pub mod palette;
pub mod preview;
pub mod raster;
mod resample;
mod screen;
mod sprite;
mod tiles;
pub mod wire;
pub mod road;

pub use convert::{
    convert, convert_bitmap, convert_hicolour, convert_ulaplus, Adjust, Attributes, BrightMode, Conversion,
    ConvertOptions, Dither, ErrorReport, InkRule, Prepared, Timings,
};
pub use font::{Font, FontLayout};
pub use image::Image;
pub use import::{PixelClass, PixelRules};
pub use resample::{Filter, Fit};
pub use screen::{
    attr_address, attr_offset, line_offset, offset_to_xy, pixel_address, pixel_offset, Attr, Bitmap,
    HiColourScreen, Screen, UlaPlusScreen, ATTR_SIZE, BITMAP_SIZE, HEIGHT, SCR_SIZE, WIDTH,
};
pub use sprite::{mirror_byte, MaskKind, Sprite};
pub use tiles::{Mirroring, TileMap, TileRef, TileSet};

use std::fmt;

/// Errors from loading data (wrong size, bad PNG, inconsistent arguments).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// The data has the wrong length.
    Size { what: &'static str, expected: usize, got: usize },
    /// The PNG could not be decoded.
    Png(String),
    /// Arguments that do not fit together (a region outside the image...).
    Invalid(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Size { what, expected, got } => write!(f, "{what}: expected {expected} bytes, got {got}"),
            Error::Png(m) => write!(f, "PNG: {m}"),
            Error::Invalid(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for Error {}
