//! The +3's floppy disk controller (NEC µPD765A) and its disk images.
//!
//! The +3 decodes the FDC at port 0x2FFD (main status register, read) and
//! 0x3FFD (data register, read/write); bit 3 of port 0x1FFD switches the
//! drive motor. Time is passed in as absolute CPU T-states (`t`, 3.5469 MHz
//! on the +3), so the controller can model rotation, stepping and data rate.
//!
//! [`Disk`] holds a standard or extended DSK image as the controller sees
//! it (sector IDs in physical order, sizes, CRC / deleted / missing-mark
//! status, weak sectors). [`Upd765`] is the controller with its two drives.
//! See the crate README for what is modelled and how the timing works.

#![forbid(unsafe_code)]

use std::fmt;

mod fdc;
mod image;
mod layout;

pub use fdc::{CPU_HZ, Upd765};
pub use image::Disk;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiskError(pub String);

impl fmt::Display for DiskError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for DiskError {}
