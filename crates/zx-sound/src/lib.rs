//! Sound for the ZX Spectrum.
//!
//! * [`Blip`]: band-limited step synthesis. Sound sources report amplitude
//!   *changes* at exact CPU T-state times; the buffer turns them into
//!   alias-free samples at the host rate.
//! * [`Ay`]: the General Instrument AY-3-8912 (128K, +2, +2A, +3) and the
//!   Yamaha YM2149 variant, writing its output into a left and right `Blip`.
//!
//! The machine uses one `Blip` per output channel (left, right). The beeper
//! adds its deltas to both; the AY pans its three channels according to the
//! [`StereoMode`].
//!
//! Per frame:
//!
//! ```
//! use zx_sound::{Ay, AyChip, Blip};
//!
//! let (mut left, mut right) = (Blip::new(), Blip::new());
//! left.set_rates(3_546_900.0, 48_000.0);
//! right.set_rates(3_546_900.0, 48_000.0);
//! let mut ay = Ay::new(AyChip::Ay8912);
//!
//! // Beeper edge at T-state 1000 (added to both sides).
//! left.add_delta(1000, 8000);
//! right.add_delta(1000, 8000);
//! // OUT (0xFFFD), 8; OUT (0xBFFD), 15 at T-state 2000.
//! ay.select(8);
//! ay.write(2000, 15, &mut left, &mut right);
//!
//! let frame = 70908;
//! ay.end_frame(frame, &mut left, &mut right);
//! left.end_frame(frame);
//! right.end_frame(frame);
//!
//! let n = left.samples_avail();
//! let mut out = vec![0.0f32; 2 * n];
//! left.read_samples(&mut out, n, 2);
//! right.read_samples(&mut out[1..], n, 2);
//! ```
//!
//! See `README.md` for the design, sources and measurements.

#![forbid(unsafe_code)]

mod ay;
mod blip;
mod tables;

pub use ay::{Ay, DEFAULT_SEPARATION};
pub use blip::{Blip, DEFAULT_HIGHPASS_HZ};

/// Which chip: they differ in their volume curves (16 vs 32 envelope steps).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum AyChip {
    #[default]
    Ay8912,
    Ym2149,
}

/// How the three AY channels are placed in the stereo field.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum StereoMode {
    Mono,
    /// A left, B centre, C right (the common Western add-on wiring).
    #[default]
    Abc,
    /// A left, C centre, B right (Pentagon / Russian wiring).
    Acb,
}
