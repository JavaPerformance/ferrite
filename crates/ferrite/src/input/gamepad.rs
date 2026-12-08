//! Gamepads through gilrs, polled on the emulation thread right before each
//! frame (lowest latency). Each pad drives the joystick interface chosen for
//! it (Kempston by default, or the one the game reads): the d-pad and both
//! sticks for directions. Every button can be bound (`bindings.rs`): fire,
//! fire 2, a Spectrum key or a command such as Rewind (hold). Unbound, the
//! face buttons and triggers fire, Start presses ENTER and Back/Select
//! SPACE, which gets through most menus without touching the keyboard.
//!
//! `PadMapper` turns what the pads hold (`PadInput`, from gilrs or made up
//! in tests) into joystick bits, keys and command presses.

use std::collections::{BTreeMap, BTreeSet};

use gilrs::{Axis, Button, Gilrs};

use super::bindings::{PAD_BUTTONS, Target, held, pad_target};
use crate::config::Joystick;
use crate::input::keyboard::bit;
use crate::ui::keys::Command;

#[derive(Clone, Debug, PartialEq)]
pub struct PadInfo {
    pub name: String,
    pub interface: Joystick,
    /// Current `zx::JOY_*` bits (for the UI's live indicator).
    pub bits: u8,
}

pub struct Gamepads {
    gilrs: Gilrs,
    pub deadzone: f32,
    pub default: Joystick,
    pub map: BTreeMap<String, Joystick>,
    /// Button bindings (gilrs button name → `Target` text).
    pub buttons: BTreeMap<String, String>,
    mapper: PadMapper,
}

/// Combined state of all pads.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PadState {
    /// `zx::JOY_*` bits per interface, indexed like `Joystick::ALL`.
    pub joy: [u8; 6],
    /// Spectrum keys held by pad buttons.
    pub keys: u64,
    /// Bound commands pressed or released since the last poll.
    pub commands: Vec<(Command, bool)>,
}

/// What one pad holds now.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PadInput {
    /// Buttons held (gilrs names, as in `bindings::PAD_BUTTONS`).
    pub buttons: Vec<&'static str>,
    /// The d-pad as `zx::JOY_*` bits.
    pub dpad: u8,
    /// Sticks, -1..1, y up (as gilrs gives them).
    pub left: (f32, f32),
    pub right: (f32, f32),
}

/// Pads to joystick bits, keys and commands, remembering which commands
/// are down (so a command runs on the press, and a held one is released).
#[derive(Clone, Debug, Default)]
pub struct PadMapper {
    down: BTreeSet<(usize, &'static str)>,
}

impl PadMapper {
    /// `pads`: each pad's interface and controls.
    pub fn map(&mut self, pads: &[(Joystick, PadInput)], buttons: &BTreeMap<String, String>, deadzone: f32) -> PadState {
        let mut state = PadState::default();
        let mut down = BTreeSet::new();
        for (n, (iface, pad)) in pads.iter().enumerate() {
            let mut bits = pad.dpad | stick_bits(pad.left, deadzone) | stick_bits(pad.right, deadzone);
            for b in &pad.buttons {
                match pad_target(buttons, b) {
                    Target::Fire => bits |= zx::JOY_FIRE,
                    Target::Fire2 => bits |= super::mouse_joy::FIRE2,
                    Target::Key(k) => state.keys |= bit(k),
                    Target::Command(c) => {
                        down.insert((n, *b));
                        if !self.down.contains(&(n, *b)) {
                            state.commands.push((c, true));
                        }
                    }
                    Target::None => {}
                }
            }
            if let Some(i) = Joystick::ALL.iter().position(|j| j == iface) {
                state.joy[i] |= bits;
            }
        }
        // Released: held commands let go (bindings looked up again: a
        // button rebound while held releases what it is now).
        for (n, b) in self.down.difference(&down) {
            let _ = n;
            if let Target::Command(c) = pad_target(buttons, b)
                && held(c)
            {
                state.commands.push((c, false));
            }
        }
        self.down = down;
        state
    }
}

/// A stick's directions outside the dead zone (y up).
fn stick_bits((x, y): (f32, f32), deadzone: f32) -> u8 {
    let mut bits = 0;
    if x > deadzone {
        bits |= zx::JOY_RIGHT;
    }
    if x < -deadzone {
        bits |= zx::JOY_LEFT;
    }
    if y < -deadzone {
        bits |= zx::JOY_DOWN;
    }
    if y > deadzone {
        bits |= zx::JOY_UP;
    }
    bits
}

impl Gamepads {
    /// `None` if gamepads are not supported here (logged, not an error).
    pub fn new() -> Option<Gamepads> {
        match Gilrs::new() {
            Ok(gilrs) => {
                for (_, pad) in gilrs.gamepads() {
                    log::info!("gamepad: {}", pad.name());
                }
                Some(Gamepads {
                    gilrs,
                    deadzone: 0.35,
                    default: Joystick::Kempston,
                    map: BTreeMap::new(),
                    buttons: BTreeMap::new(),
                    mapper: PadMapper::default(),
                })
            }
            Err(gilrs::Error::NotImplemented(_)) => {
                log::info!("gamepads are not supported on this platform");
                None
            }
            Err(e) => {
                log::warn!("gamepads unavailable: {e}");
                None
            }
        }
    }

    fn interface(&self, name: &str) -> Joystick {
        self.map.get(name).copied().unwrap_or(self.default)
    }

    /// Process pending events and return the combined state.
    pub fn poll(&mut self) -> PadState {
        while let Some(ev) = self.gilrs.next_event() {
            match ev.event {
                gilrs::EventType::Connected => {
                    log::info!("gamepad connected: {}", self.gilrs.gamepad(ev.id).name())
                }
                gilrs::EventType::Disconnected => log::info!("gamepad disconnected"),
                _ => {}
            }
        }
        let pads: Vec<(Joystick, PadInput)> =
            self.gilrs.gamepads().map(|(_, pad)| (self.interface(pad.name()), pad_input(&pad))).collect();
        self.mapper.map(&pads, &self.buttons, self.deadzone)
    }

    pub fn list(&self) -> Vec<PadInfo> {
        self.gilrs
            .gamepads()
            .map(|(_, pad)| PadInfo {
                name: pad.name().to_string(),
                interface: self.interface(pad.name()),
                bits: {
                    let input = pad_input(&pad);
                    let fire = input.buttons.iter().any(|b| pad_target(&self.buttons, b) == Target::Fire);
                    input.dpad
                        | stick_bits(input.left, self.deadzone)
                        | stick_bits(input.right, self.deadzone)
                        | if fire { zx::JOY_FIRE } else { 0 }
                },
            })
            .collect()
    }
}

/// What a gilrs pad holds.
fn pad_input(pad: &gilrs::Gamepad<'_>) -> PadInput {
    let mut dpad = 0;
    for (b, bit) in [
        (Button::DPadRight, zx::JOY_RIGHT),
        (Button::DPadLeft, zx::JOY_LEFT),
        (Button::DPadDown, zx::JOY_DOWN),
        (Button::DPadUp, zx::JOY_UP),
    ] {
        if pad.is_pressed(b) {
            dpad |= bit;
        }
    }
    let buttons = PAD_BUTTONS
        .iter()
        .filter(|(name, _)| button_of(name).is_some_and(|b| pad.is_pressed(b)))
        .map(|(name, _)| *name)
        .collect();
    PadInput {
        buttons,
        dpad,
        left: (pad.value(Axis::LeftStickX), pad.value(Axis::LeftStickY)),
        right: (pad.value(Axis::RightStickX), pad.value(Axis::RightStickY)),
    }
}

fn button_of(name: &str) -> Option<Button> {
    Some(match name {
        "South" => Button::South,
        "East" => Button::East,
        "West" => Button::West,
        "North" => Button::North,
        "LeftTrigger" => Button::LeftTrigger,
        "RightTrigger" => Button::RightTrigger,
        "LeftTrigger2" => Button::LeftTrigger2,
        "RightTrigger2" => Button::RightTrigger2,
        "LeftThumb" => Button::LeftThumb,
        "RightThumb" => Button::RightThumb,
        "Select" => Button::Select,
        "Start" => Button::Start,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use zx::{JOY_DOWN, JOY_FIRE, JOY_LEFT, JOY_RIGHT, JOY_UP};

    fn pad(buttons: &[&'static str]) -> PadInput {
        PadInput { buttons: buttons.to_vec(), ..Default::default() }
    }

    /// A fake pad: sticks and d-pad steer the pad's interface; unbound
    /// buttons keep today's mapping; bound ones fire 2, press a key or run
    /// a command (Rewind held while the button is).
    #[test]
    fn fake_pad_bindings() {
        let mut m = PadMapper::default();
        let none = BTreeMap::new();
        let k = Joystick::ALL.iter().position(|j| *j == Joystick::Kempston).unwrap();
        let s1 = Joystick::ALL.iter().position(|j| *j == Joystick::Sinclair1).unwrap();
        let st = m.map(&[(Joystick::Kempston, PadInput { left: (0.9, 0.0), ..pad(&["South"]) })], &none, 0.35);
        assert_eq!(st.joy[k], JOY_RIGHT | JOY_FIRE);
        let st = m.map(&[(Joystick::Sinclair1, PadInput { right: (-0.2, 0.8), dpad: JOY_LEFT, ..pad(&[]) })], &none, 0.35);
        assert_eq!(st.joy[s1], JOY_LEFT | JOY_UP, "the right stick and the d-pad steer too");
        let st = m.map(&[(Joystick::Kempston, PadInput { left: (0.0, -0.3), ..pad(&["Start"]) })], &none, 0.35);
        assert_eq!((st.joy[k], st.keys), (0, bit(zx::Key::Enter)), "inside the dead zone; Start is ENTER");
        let st = m.map(&[(Joystick::Kempston, PadInput { left: (0.0, -0.5), ..pad(&[]) })], &none, 0.35);
        assert_eq!(st.joy[k], JOY_DOWN);

        let mut b = BTreeMap::new();
        b.insert("LeftTrigger".to_string(), "rewind".to_string());
        b.insert("North".to_string(), "fire2".to_string());
        b.insert("East".to_string(), "key:SPACE".to_string());
        b.insert("Select".to_string(), "quick_save".to_string());
        let st = m.map(&[(Joystick::Kempston, pad(&["LeftTrigger", "North", "East", "Select"]))], &b, 0.35);
        assert_eq!(st.joy[k], super::super::mouse_joy::FIRE2);
        assert_eq!(st.keys, bit(zx::Key::Space));
        assert_eq!(st.commands, vec![(Command::Rewind, true), (Command::QuickSave, true)]);
        let st = m.map(&[(Joystick::Kempston, pad(&["LeftTrigger", "Select"]))], &b, 0.35);
        assert!(st.commands.is_empty(), "held: nothing new");
        let st = m.map(&[(Joystick::Kempston, pad(&[]))], &b, 0.35);
        assert_eq!(st.commands, vec![(Command::Rewind, false)], "Rewind lets go; quick save has no release");
        // Two pads on two interfaces.
        let st = m.map(
            &[(Joystick::Kempston, PadInput { dpad: JOY_UP, ..pad(&[]) }), (Joystick::Sinclair1, pad(&["West"]))],
            &none,
            0.35,
        );
        assert_eq!((st.joy[k], st.joy[s1]), (JOY_UP, JOY_FIRE));
    }
}
