//! Peripherals for the ZX Spectrum, written for Ferrite's "the bus owns the
//! clock" machine model:
//!
//! * [`if1::Interface1`]: the Sinclair ZX Interface 1 with ROM paging, up to
//!   eight ZX Microdrives ([`microdrive::Cartridge`], `.mdr` images) modelled
//!   as rotating tape loops in T-states, and the RS232 port as byte queues
//!   ([`rs232`]). The network is not emulated.
//! * [`printer::ZxPrinter`]: the ZX Printer (and the software-compatible
//!   Alphacom 32) on port 0xFB, with encoder and paper timing, printing into a
//!   growing 256-pixel-wide bitmap.
//! * [`lightgun::LightGun`]: Magnum Light Phaser (MIC or AUX socket),
//!   Defender (Kempston), Stack Light Rifle and the Gunstick (Sinclair or
//!   Kempston joystick), detecting the beam on the framebuffer.
//!
//! No dependencies, no `unsafe`, no ROMs (the Interface 1 ROM is copyrighted
//! and supplied by the user).
//!
//! # Time bases
//!
//! * Interface 1 and printer calls take `now: u64`, **CPU T-states since
//!   power-on**, monotonic (in Ferrite: `bus.frame_base + bus.t`). In turbo
//!   mode this is CPU time, so the devices speed up with the CPU, which keeps
//!   the ROMs' software timing loops consistent with the hardware (the same
//!   choice the tape player makes).
//! * Light guns take `t: u32`, **video T-states since the start of the
//!   frame** (in Ferrite: `bus.t / bus.turbo`), because they follow the beam.
//!
//! See README.md for the integration contract of each device.

#![forbid(unsafe_code)]

pub mod if1;
pub mod lightgun;
pub mod microdrive;
pub mod printer;
pub mod rs232;

mod png;

pub use if1::Interface1;
pub use lightgun::{BeamTiming, LightGun, LightGunKind};
pub use microdrive::Cartridge;
pub use printer::{PrinterModel, ZxPrinter};

/// Result of an I/O read from a device that can hold the CPU with /WAIT.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IoRead {
    /// The byte on the data bus at the end of the cycle. Bits the device does
    /// not drive read as 1 (AND it with whatever else answers the port).
    pub value: u8,
    /// Extra T-states the device held /WAIT low. The bus adds them to its
    /// clock after the I/O cycle.
    pub wait: u32,
}

/// CRC-32 (IEEE 802.3, as used by zip/PNG), bitwise; only used on small data.
pub(crate) fn crc32(data: &[u8]) -> u32 {
    crc32_update(0xFFFF_FFFF, data) ^ 0xFFFF_FFFF
}

pub(crate) fn crc32_update(mut crc: u32, data: &[u8]) -> u32 {
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
        }
    }
    crc
}

#[cfg(test)]
mod tests {
    #[test]
    fn crc32_known_value() {
        assert_eq!(super::crc32(b"123456789"), 0xCBF4_3926);
    }
}
