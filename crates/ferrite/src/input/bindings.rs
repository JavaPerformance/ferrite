//! What a mouse or gamepad button does (UX.md §11 U1-17): a joystick fire
//! button, a Spectrum key, or a command from the shortcut registry
//! (`ui/keys.rs`), held for as long as the button is when the command has
//! a hold (Rewind, Fast-forward). One model for mouse and pad buttons;
//! bindings are saved as text (`"fire"`, `"key:SPACE"`, `"rewind"`).

use crate::ui::keys::Command;

/// What a button does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    None,
    /// The joystick's fire button.
    Fire,
    /// A second fire button (Kempston bit 5; only some games read it).
    Fire2,
    Key(zx::Key),
    Command(Command),
}

/// The commands a button can run: (command, saved name, label, held).
pub const COMMANDS: &[(Command, &str, &str, bool)] = &[
    (Command::Rewind, "rewind", "Rewind (hold)", true),
    (Command::RewindFrame, "rewind_frame", "Step back one frame", false),
    (Command::FastForward, "fast_forward", "Fast-forward (hold)", true),
    (Command::QuickSave, "quick_save", "Quick save", false),
    (Command::QuickLoad, "quick_load", "Quick load", false),
    (Command::Pause, "pause", "Pause", false),
    (Command::Menus, "menus", "Menus", false),
    (Command::Screenshot, "screenshot", "Screenshot", false),
    (Command::Fullscreen, "fullscreen", "Full screen", false),
    (Command::ToggleMode, "toggle_mode", "Studio or play mode", false),
    (Command::TapePlay, "tape_play", "Play or stop the tape", false),
    (Command::Reset, "reset", "Reset", false),
];

/// Whether a command lasts while its button is held (else it runs once,
/// on the press).
pub fn held(c: Command) -> bool {
    COMMANDS.iter().any(|(x, _, _, h)| *x == c && *h)
}

impl Target {
    /// The saved form.
    pub fn name(self) -> String {
        match self {
            Target::None => "none".into(),
            Target::Fire => "fire".into(),
            Target::Fire2 => "fire2".into(),
            Target::Key(k) => format!("key:{}", key_name(k)),
            Target::Command(c) => COMMANDS.iter().find(|(x, ..)| *x == c).map_or("none".into(), |(_, n, ..)| (*n).into()),
        }
    }

    pub fn parse(s: &str) -> Option<Target> {
        let s = s.trim();
        Some(match s.to_ascii_lowercase().as_str() {
            "none" | "" => Target::None,
            "fire" | "fire1" => Target::Fire,
            "fire2" => Target::Fire2,
            l => match l.strip_prefix("key:") {
                Some(_) => Target::Key(parse_key(&s[4..])?),
                None => Target::Command(COMMANDS.iter().find(|(_, n, ..)| *n == l)?.0),
            },
        })
    }

    /// For the UI.
    pub fn label(self) -> String {
        match self {
            Target::None => "Nothing".into(),
            Target::Fire => "Fire".into(),
            Target::Fire2 => "Fire 2".into(),
            Target::Key(k) => format!("Key {}", key_name(k)),
            Target::Command(c) => COMMANDS.iter().find(|(x, ..)| *x == c).map_or("?".into(), |(_, _, l, _)| (*l).into()),
        }
    }

    /// Everything a button can be set to, in menu order.
    pub fn choices() -> Vec<Target> {
        let mut v = vec![Target::None, Target::Fire, Target::Fire2];
        v.extend(COMMANDS.iter().map(|(c, ..)| Target::Command(*c)));
        v.extend(crate::input::keyboard::ALL_KEYS.iter().map(|k| Target::Key(*k)));
        v
    }
}

/// A Spectrum key as the keyboard labels it.
pub fn key_name(k: zx::Key) -> String {
    use zx::Key as Z;
    match k {
        Z::Caps => "CAPS SHIFT".into(),
        Z::Sym => "SYMBOL SHIFT".into(),
        Z::Enter => "ENTER".into(),
        Z::Space => "SPACE".into(),
        k => {
            let d = format!("{k:?}");
            // N0-N9 are the digits.
            if d.len() == 2 && d.starts_with('N') { d[1..].to_string() } else { d }
        }
    }
}

fn parse_key(s: &str) -> Option<zx::Key> {
    let s = s.trim().to_ascii_uppercase();
    crate::input::keyboard::ALL_KEYS.into_iter().find(|k| key_name(*k) == s)
}

/// The mouse's buttons and wheel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MouseButton {
    Left,
    Right,
    Middle,
    Back,
    Forward,
    WheelUp,
    WheelDown,
}

impl MouseButton {
    pub const ALL: [MouseButton; 7] = [
        MouseButton::Left,
        MouseButton::Right,
        MouseButton::Middle,
        MouseButton::Back,
        MouseButton::Forward,
        MouseButton::WheelUp,
        MouseButton::WheelDown,
    ];

    /// The saved name.
    pub fn name(self) -> &'static str {
        match self {
            MouseButton::Left => "left",
            MouseButton::Right => "right",
            MouseButton::Middle => "middle",
            MouseButton::Back => "back",
            MouseButton::Forward => "forward",
            MouseButton::WheelUp => "wheel_up",
            MouseButton::WheelDown => "wheel_down",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            MouseButton::Left => "Left button",
            MouseButton::Right => "Right button",
            MouseButton::Middle => "Middle button",
            MouseButton::Back => "Back (side button)",
            MouseButton::Forward => "Forward (side button)",
            MouseButton::WheelUp => "Wheel up",
            MouseButton::WheelDown => "Wheel down",
        }
    }

    pub fn parse(s: &str) -> Option<MouseButton> {
        MouseButton::ALL.into_iter().find(|b| b.name() == s)
    }
}

/// The defaults in joystick mode: left fires, the back side button
/// rewinds while held (right is left free: Ctrl+right-click opens the
/// menus).
pub fn default_mouse_buttons() -> std::collections::BTreeMap<String, String> {
    [("left", "fire"), ("back", "rewind")].into_iter().map(|(b, t)| (b.to_string(), t.to_string())).collect()
}

/// What a mouse button is bound to.
pub fn mouse_target(map: &std::collections::BTreeMap<String, String>, b: MouseButton) -> Target {
    map.get(b.name()).and_then(|t| Target::parse(t)).unwrap_or(Target::None)
}

/// Gamepad buttons that can be bound (gilrs names), with labels. The
/// d-pad and sticks stay directions.
pub const PAD_BUTTONS: &[(&str, &str)] = &[
    ("South", "A / Cross"),
    ("East", "B / Circle"),
    ("West", "X / Square"),
    ("North", "Y / Triangle"),
    ("LeftTrigger", "Left shoulder (L1)"),
    ("RightTrigger", "Right shoulder (R1)"),
    ("LeftTrigger2", "Left trigger (L2)"),
    ("RightTrigger2", "Right trigger (R2)"),
    ("LeftThumb", "Left stick press"),
    ("RightThumb", "Right stick press"),
    ("Select", "Back / Select"),
    ("Start", "Start"),
];

/// A pad button's binding when none is saved: today's mapping (face
/// buttons and triggers fire, Start = ENTER, Select = SPACE).
pub fn default_pad_target(button: &str) -> Target {
    match button {
        "South" | "East" | "West" | "North" | "LeftTrigger" | "RightTrigger" | "LeftTrigger2" | "RightTrigger2" => {
            Target::Fire
        }
        "Start" => Target::Key(zx::Key::Enter),
        "Select" => Target::Key(zx::Key::Space),
        _ => Target::None,
    }
}

/// What a pad button is bound to.
pub fn pad_target(map: &std::collections::BTreeMap<String, String>, button: &str) -> Target {
    map.get(button).and_then(|t| Target::parse(t)).unwrap_or_else(|| default_pad_target(button))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targets_round_trip() {
        for t in Target::choices() {
            assert_eq!(Target::parse(&t.name()), Some(t), "{t:?}");
        }
        assert_eq!(Target::parse("key:space"), Some(Target::Key(zx::Key::Space)));
        assert_eq!(Target::parse("key:1"), Some(Target::Key(zx::Key::N1)));
        assert_eq!(Target::parse("Rewind"), Some(Target::Command(Command::Rewind)));
        assert_eq!(Target::parse("warp"), None);
        assert!(held(Command::Rewind) && !held(Command::QuickSave));
    }

    #[test]
    fn bindings_resolve() {
        let mut m = default_mouse_buttons();
        assert_eq!(mouse_target(&m, MouseButton::Left), Target::Fire);
        assert_eq!(mouse_target(&m, MouseButton::Back), Target::Command(Command::Rewind));
        assert_eq!(mouse_target(&m, MouseButton::Right), Target::None, "right is free for Ctrl+right-click");
        m.insert("wheel_up".into(), "key:Q".into());
        m.insert("middle".into(), "nonsense".into());
        assert_eq!(mouse_target(&m, MouseButton::WheelUp), Target::Key(zx::Key::Q));
        assert_eq!(mouse_target(&m, MouseButton::Middle), Target::None, "an unknown binding does nothing");
        let mut p = std::collections::BTreeMap::new();
        assert_eq!(pad_target(&p, "South"), Target::Fire);
        assert_eq!(pad_target(&p, "Start"), Target::Key(zx::Key::Enter));
        p.insert("LeftTrigger".into(), "rewind".into());
        assert_eq!(pad_target(&p, "LeftTrigger"), Target::Command(Command::Rewind));
        assert_eq!(pad_target(&p, "LeftThumb"), Target::None);
    }
}
