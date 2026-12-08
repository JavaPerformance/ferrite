//! Rollback netplay for two players over UDP.
//!
//! Two computers run the same Spectrum: the host's machine state is sent
//! to the guest, then each side sends its player's input for every frame.
//! A side never waits for the other's input to arrive: it predicts it
//! (the last input it knows, repeated), runs the frame at once, and when
//! the real input turns out different it loads the state of that frame
//! and re-emulates the frames since with the corrected input (GGPO-style
//! rollback). Because `zx::Machine` is deterministic, both machines then
//! go through exactly the same frames.
//!
//! ```no_run
//! # use zx_netplay::*;
//! # let mut machine = zx::Machine::new(zx::Model::Spectrum48k);
//! # let my_input = Input::NONE;
//! let mut session = Session::host("0.0.0.0:7777".parse().unwrap(), Options::default()).unwrap();
//! // or: Session::join("203.0.113.5:7777".parse().unwrap(), Options::default())
//! let mut audio = Vec::new();
//! loop {
//!     for event in session.poll(&mut machine) {
//!         println!("{event:?}");
//!     }
//!     if session.advance_frame(&mut machine, my_input).ran() {
//!         // present machine.framebuffer()
//!     }
//!     session.take_audio(&mut machine, &mut audio);
//!     // ... wait for the next 1/50 s
//! #   break;
//! }
//! ```
//!
//! See README.md for the protocol, the rollback design and the limits.

#![forbid(unsafe_code)]

mod compress;
mod input;
mod protocol;
mod session;
pub mod sim;
mod transport;

pub use input::{apply_inputs, Input, JoystickPort};
pub use protocol::{RejectReason, VERSION as PROTOCOL_VERSION};
pub use session::{
    state_hash, Advance, DisconnectReason, Event, InputLog, Options, Phase, Role, Session, Stall, Stats,
};
pub use sim::Clock;
pub use transport::{Transport, UdpTransport};

/// The default UDP port (forward it to the host's computer when hosting
/// from behind a router).
pub const DEFAULT_PORT: u16 = 7777;
