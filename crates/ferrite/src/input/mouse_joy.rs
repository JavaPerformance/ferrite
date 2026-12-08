//! The mouse as a joystick (UX.md §11 U1-17). Two styles:
//! - **relative:** how fast the mouse moves becomes the direction (above a
//!   dead zone, scaled by the sensitivity); it recentres when the mouse
//!   stops;
//! - **position:** where the pointer is, from the middle, becomes the
//!   direction, outside a dead-zone circle.
//!
//! With the bound buttons (`bindings.rs`) it gives the joystick bits and
//! Spectrum keys to apply, and the commands to run. Time is in seconds
//! (the caller's clock), so tests drive it frame by frame.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::bindings::{MouseButton, Target, held, mouse_target};
use crate::ui::keys::Command;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Style {
    #[default]
    Relative,
    Position,
}

impl Style {
    pub fn label(self) -> &'static str {
        match self {
            Style::Relative => "Relative (move to steer)",
            Style::Position => "Position (distance from the middle)",
        }
    }
}

/// Mouse speed (pixels a second, at sensitivity 1) that is a full push:
/// the dead zone is a fraction of it.
const FULL_SPEED: f32 = 1000.0;
/// How far the pointer goes (pixels, at sensitivity 1) from the middle to
/// the edge of the stick's travel in the position style.
const RADIUS: f32 = 300.0;
/// A direction outlives the last movement by this long (mouse events come
/// in bursts; shorter gaps must not flicker).
const HOLD: f64 = 0.06;
/// Wheel clicks press fire or a key for this long.
const PULSE: f64 = 0.08;

/// Eight directions: a component counts when it is at least sin 22.5° of
/// the length (so the diagonals get a 45° sector each). `y` grows down.
pub fn direction(x: f32, y: f32) -> u8 {
    let len = (x * x + y * y).sqrt();
    if len == 0.0 {
        return 0;
    }
    let min = len * 0.382_683_43;
    let mut bits = 0;
    if x > min {
        bits |= zx::JOY_RIGHT;
    }
    if x < -min {
        bits |= zx::JOY_LEFT;
    }
    if y > min {
        bits |= zx::JOY_DOWN;
    }
    if y < -min {
        bits |= zx::JOY_UP;
    }
    bits
}

/// Mouse movement to joystick directions.
#[derive(Clone, Debug)]
pub struct MouseJoy {
    pub style: Style,
    pub sensitivity: f32,
    /// 0-1: of a full push (relative) or of the travel (position).
    pub deadzone: f32,
    /// Movement since the last tick (relative), in pixels.
    acc: (f32, f32),
    last_tick: Option<f64>,
    dir: u8,
    dir_until: f64,
    /// Where the stick is (position), -1..1 each way.
    pos: (f32, f32),
}

impl Default for MouseJoy {
    fn default() -> Self {
        MouseJoy {
            style: Style::Relative,
            sensitivity: 1.0,
            deadzone: 0.2,
            acc: (0.0, 0.0),
            last_tick: None,
            dir: 0,
            dir_until: 0.0,
            pos: (0.0, 0.0),
        }
    }
}

impl MouseJoy {
    /// Raw mouse movement in pixels (y grows down).
    pub fn motion(&mut self, dx: f32, dy: f32) {
        match self.style {
            Style::Relative => {
                self.acc.0 += dx;
                self.acc.1 += dy;
            }
            Style::Position => {
                let k = self.sensitivity / RADIUS;
                let (x, y) = (self.pos.0 + dx * k, self.pos.1 + dy * k);
                let len = (x * x + y * y).sqrt();
                self.pos = if len > 1.0 { (x / len, y / len) } else { (x, y) };
            }
        }
    }

    /// Where the pointer is (position style): -1..1 each way from the
    /// middle of the picture.
    pub fn set_position(&mut self, x: f32, y: f32) {
        let len = (x * x + y * y).sqrt();
        self.pos = if len > 1.0 { (x / len, y / len) } else { (x, y) };
    }

    /// The directions now (call once a frame or more).
    pub fn tick(&mut self, now: f64) -> u8 {
        match self.style {
            Style::Relative => {
                let dt = self.last_tick.map_or(0.02, |t| (now - t).max(0.001)) as f32;
                self.last_tick = Some(now);
                let (vx, vy) = (self.acc.0 / dt * self.sensitivity, self.acc.1 / dt * self.sensitivity);
                self.acc = (0.0, 0.0);
                let speed = (vx * vx + vy * vy).sqrt();
                if speed > self.deadzone * FULL_SPEED {
                    self.dir = direction(vx, vy);
                    self.dir_until = now + HOLD;
                } else if now >= self.dir_until {
                    // The mouse stopped: back to the middle.
                    self.dir = 0;
                }
                self.dir
            }
            Style::Position => {
                let (x, y) = self.pos;
                if (x * x + y * y).sqrt() > self.deadzone { direction(x, y) } else { 0 }
            }
        }
    }

    /// The stick's position (position style).
    #[cfg(test)]
    pub fn position(&self) -> Option<(f32, f32)> {
        (self.style == Style::Position).then_some(self.pos)
    }

    /// Let go: the stick in the middle.
    pub fn centre(&mut self) {
        self.acc = (0.0, 0.0);
        self.pos = (0.0, 0.0);
        self.dir = 0;
        self.last_tick = None;
    }
}

/// The mouse as the game's joystick, with its bound buttons.
#[derive(Clone, Debug, Default)]
pub struct MouseControl {
    pub joy: MouseJoy,
    pub buttons: BTreeMap<String, String>,
    /// Buttons held (by `MouseButton` index).
    down: u8,
    /// Wheel pulses: (target, until).
    pulses: Vec<(Target, f64)>,
}

/// What a mouse button press means in joystick mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    None,
    /// Take the pointer (a click on the picture before it is taken).
    Capture,
    /// Ctrl+right-click: let the pointer go and open the menus.
    Menus,
    /// A bound command, pressed or released.
    Command(Command, bool),
}

/// What the mouse gives the machine now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MouseState {
    /// `zx::JOY_*` bits (bit 5: fire 2).
    pub joy: u8,
    /// Spectrum keys held (bit per `zx::Key`).
    pub keys: u64,
}

impl MouseControl {
    /// Settings from the configuration.
    pub fn configure(&mut self, input: &crate::config::InputCfg) {
        self.joy.style = input.mouse_joy_style;
        self.joy.sensitivity = input.mouse_joy_sensitivity;
        self.joy.deadzone = input.mouse_joy_deadzone;
        self.buttons = input.mouse_buttons.clone();
    }

    pub fn target(&self, b: MouseButton) -> Target {
        mouse_target(&self.buttons, b)
    }

    /// A button went down or up: the command to run, if it is bound to
    /// one (a held command gets its release too).
    pub fn button(&mut self, b: MouseButton, pressed: bool) -> Option<(Command, bool)> {
        let i = 1u8 << MouseButton::ALL.iter().position(|x| *x == b).unwrap_or(0);
        let was = self.down & i != 0;
        if pressed == was {
            return None;
        }
        if pressed {
            self.down |= i;
        } else {
            self.down &= !i;
        }
        match self.target(b) {
            Target::Command(c) if pressed || held(c) => Some((c, pressed)),
            _ => None,
        }
    }

    /// A button in joystick mode, with the pointer taken (`captured`) or
    /// not: a click on the picture takes it; then the buttons do what they
    /// are bound to, and Ctrl+right-click opens the menus.
    pub fn button_event(&mut self, captured: bool, b: MouseButton, pressed: bool, ctrl: bool, on_picture: bool) -> Press {
        if !captured {
            return if pressed && b == MouseButton::Left && on_picture { Press::Capture } else { Press::None };
        }
        if b == MouseButton::Right && ctrl && pressed {
            return Press::Menus;
        }
        match self.button(b, pressed) {
            Some((c, p)) => Press::Command(c, p),
            None => Press::None,
        }
    }

    /// A wheel click: fire or a key for a moment, or a command (a held one
    /// is pressed and released).
    pub fn wheel(&mut self, b: MouseButton, now: f64) -> Vec<(Command, bool)> {
        match self.target(b) {
            Target::Command(c) if held(c) => vec![(c, true), (c, false)],
            Target::Command(c) => vec![(c, true)],
            Target::None => Vec::new(),
            t => {
                self.pulses.push((t, now + PULSE));
                Vec::new()
            }
        }
    }

    /// The joystick and keys now.
    pub fn tick(&mut self, now: f64) -> MouseState {
        let mut s = MouseState { joy: self.joy.tick(now), keys: 0 };
        self.pulses.retain(|(_, until)| now < *until);
        let held_targets = MouseButton::ALL
            .iter()
            .enumerate()
            .filter(|(i, _)| self.down & (1 << i) != 0)
            .map(|(_, b)| self.target(*b))
            .chain(self.pulses.iter().map(|(t, _)| *t))
            .collect::<Vec<_>>();
        for t in held_targets {
            match t {
                Target::Fire => s.joy |= zx::JOY_FIRE,
                Target::Fire2 => s.joy |= FIRE2,
                Target::Key(k) => s.keys |= crate::input::keyboard::bit(k),
                Target::None | Target::Command(_) => {}
            }
        }
        s
    }

    /// The pointer was let go: nothing held, the stick in the middle. The
    /// held commands to release.
    pub fn release(&mut self) -> Vec<(Command, bool)> {
        let out = MouseButton::ALL
            .iter()
            .enumerate()
            .filter(|(i, _)| self.down & (1 << i) != 0)
            .filter_map(|(_, b)| match self.target(*b) {
                Target::Command(c) if held(c) => Some((c, false)),
                _ => None,
            })
            .collect();
        self.down = 0;
        self.pulses.clear();
        self.joy.centre();
        out
    }
}

/// Fire 2 in the joystick bits (Kempston bit 5).
pub const FIRE2: u8 = 0x20;

#[cfg(test)]
mod tests {
    use super::*;
    use zx::{JOY_DOWN, JOY_FIRE, JOY_LEFT, JOY_RIGHT, JOY_UP};

    #[test]
    fn eight_directions() {
        assert_eq!(direction(1.0, 0.0), JOY_RIGHT);
        assert_eq!(direction(-1.0, 0.1), JOY_LEFT);
        assert_eq!(direction(0.0, -1.0), JOY_UP);
        assert_eq!(direction(1.0, 1.0), JOY_RIGHT | JOY_DOWN);
        assert_eq!(direction(-1.0, -0.6), JOY_LEFT | JOY_UP);
        assert_eq!(direction(1.0, 0.3), JOY_RIGHT, "inside the right sector");
        assert_eq!(direction(0.0, 0.0), 0);
    }

    /// Relative: a fast move steers, a slow one is inside the dead zone,
    /// and the stick recentres when the mouse stops.
    #[test]
    fn relative_motion() {
        let mut j = MouseJoy::default();
        let mut t = 0.0;
        let mut frame = |j: &mut MouseJoy, dx: f32, dy: f32| {
            t += 0.02;
            j.motion(dx, dy);
            j.tick(t)
        };
        assert_eq!(frame(&mut j, 0.0, 0.0), 0);
        // 10 px a frame = 500 px/s: above the 0.2 dead zone (200 px/s).
        assert_eq!(frame(&mut j, 10.0, 0.0), JOY_RIGHT);
        assert_eq!(frame(&mut j, 10.0, -10.0), JOY_RIGHT | JOY_UP);
        // 2 px a frame = 100 px/s: in the dead zone. It holds briefly, then
        // recentres.
        assert_eq!(frame(&mut j, 2.0, 0.0), JOY_RIGHT | JOY_UP);
        assert_eq!(frame(&mut j, 2.0, 0.0), JOY_RIGHT | JOY_UP);
        assert_eq!(frame(&mut j, 2.0, 0.0), 0);
        assert_eq!(frame(&mut j, 0.0, 0.0), 0);
        // Sensitivity: the same slow move counts at 3x.
        j.sensitivity = 3.0;
        assert_eq!(frame(&mut j, 0.0, 2.0), JOY_DOWN);
        // A wider dead zone ignores it again.
        j.deadzone = 0.5;
        assert_eq!(frame(&mut j, 0.0, 0.0), JOY_DOWN, "held for a moment");
        for _ in 0..5 {
            frame(&mut j, 0.0, 2.0);
        }
        assert_eq!(frame(&mut j, 0.0, 2.0), 0);
    }

    /// Position: the offset from the middle steers, outside the dead-zone
    /// circle; it stays until the mouse comes back.
    #[test]
    fn position_motion() {
        let mut j = MouseJoy { style: Style::Position, ..MouseJoy::default() };
        j.motion(30.0, 0.0); // 0.1 of the travel: in the dead zone
        assert_eq!(j.tick(0.02), 0);
        j.motion(60.0, 0.0);
        assert_eq!(j.tick(0.04), JOY_RIGHT);
        assert_eq!(j.tick(1.0), JOY_RIGHT, "no recentring in this style");
        j.motion(-90.0, -150.0);
        assert_eq!(j.tick(1.02), JOY_UP);
        j.motion(5000.0, 0.0); // clamped to the edge
        let (x, y) = j.position().unwrap();
        assert!((x * x + y * y - 1.0).abs() < 1e-4);
        j.centre();
        assert_eq!(j.tick(1.04), 0);
    }

    /// Buttons: fire while held, a held command pressed and released, a
    /// one-shot command on the press only, a wheel pulse.
    #[test]
    fn bound_buttons() {
        let mut m = MouseControl { buttons: crate::input::bindings::default_mouse_buttons(), ..Default::default() };
        m.buttons.insert("forward".into(), "quick_save".into());
        m.buttons.insert("wheel_up".into(), "key:SPACE".into());
        assert_eq!(m.button(MouseButton::Left, true), None);
        assert_eq!(m.tick(0.02).joy, JOY_FIRE);
        assert_eq!(m.button(MouseButton::Left, false), None);
        assert_eq!(m.tick(0.04).joy, 0);
        assert_eq!(m.button(MouseButton::Back, true), Some((Command::Rewind, true)));
        assert_eq!(m.button(MouseButton::Back, true), None, "repeats are ignored");
        assert_eq!(m.button(MouseButton::Back, false), Some((Command::Rewind, false)));
        assert_eq!(m.button(MouseButton::Forward, true), Some((Command::QuickSave, true)));
        assert_eq!(m.button(MouseButton::Forward, false), None);
        assert_eq!(m.button(MouseButton::Right, true), None, "unbound");
        assert!(m.wheel(MouseButton::WheelUp, 0.04).is_empty());
        assert_eq!(m.tick(0.06).keys, crate::input::keyboard::bit(zx::Key::Space));
        assert_eq!(m.tick(0.2).keys, 0, "the pulse ends");
        m.button(MouseButton::Back, true);
        assert_eq!(m.release(), vec![(Command::Rewind, false)], "letting go releases a held rewind");
        assert_eq!(m.tick(0.3), MouseState::default());
        // Taking the pointer, and the menus.
        assert_eq!(m.button_event(false, MouseButton::Left, true, false, true), Press::Capture);
        assert_eq!(m.button_event(false, MouseButton::Left, true, false, false), Press::None, "off the picture");
        assert_eq!(m.button_event(true, MouseButton::Left, false, false, true), Press::None, "the capturing click's release");
        assert_eq!(m.tick(0.32).joy, 0, "the capturing click does not fire");
        assert_eq!(m.button_event(true, MouseButton::Right, true, true, true), Press::Menus);
        assert_eq!(m.button_event(true, MouseButton::Back, true, false, true), Press::Command(Command::Rewind, true));
    }

    /// The UI script (docs/studio/ux/u1/scripts/u1-17-mouse-joystick.txt)
    /// in play mode: the Kempston port follows the mouse, the left button
    /// fires, the back button rewinds, and a menu gets the mouse.
    #[test]
    fn mouse_joystick_script() {
        let mut h = crate::script::Harness::new(crate::config::UiMode::Play);
        h.cfg.input.mouse_joystick = true;
        let script = include_str!("../../../../docs/studio/ux/u1/scripts/u1-17-mouse-joystick.txt");
        let failures = h.run(script, 2000);
        assert!(failures.is_empty(), "{failures:?}");
    }

    /// The script's checks can fail: wrong directions, no rewind without
    /// the button, a joystick before the pointer is taken.
    #[test]
    fn mouse_joystick_script_checks_bite() {
        let mut h = crate::script::Harness::new(crate::config::UiMode::Play);
        h.cfg.input.mouse_joystick = true;
        let failures = h.run(
            "wait 30\nmouse move 15 0\nexpect joystick right\nclick picture\nwait 2\nmouse move 15 0\n\
             expect joystick left\nwait 20\nmark-frame\nwait 5\nexpect frame-back",
            500,
        );
        assert_eq!(failures.len(), 3, "{failures:?}");
    }
}
