//! PC keyboard to Spectrum keyboard.
//!
//! Every physical key remembers what it produced when it went down, so the
//! release always undoes exactly that, whatever the modifiers or layout are
//! at release time. The Spectrum matrix is recomputed from the set of held
//! keys after every change and only the difference is sent.
//!
//! * Positional: PC keys stand for the Spectrum keys at the same place;
//!   Left Shift is CAPS SHIFT, Right Shift and Ctrl are SYMBOL SHIFT.
//! * Symbolic: the character a key types (winit's logical key, so any host
//!   layout works) becomes the Spectrum key combination for it: `"` is
//!   SYMBOL SHIFT + P, `+` is SYMBOL SHIFT + K, `A` is CAPS SHIFT + A. While
//!   such a combination is held, the host Shift/Ctrl keys used to type it are
//!   masked so they do not add a CAPS/SYMBOL SHIFT of their own.

use winit::keyboard::{Key as Logical, KeyCode, NamedKey, PhysicalKey};
use zx::Key;

use crate::config::KeyboardMode;

/// All keys in matrix order (`Key as usize` is the index).
#[rustfmt::skip]
pub const ALL_KEYS: [Key; 40] = [
    Key::Caps, Key::Z, Key::X, Key::C, Key::V,
    Key::A, Key::S, Key::D, Key::F, Key::G,
    Key::Q, Key::W, Key::E, Key::R, Key::T,
    Key::N1, Key::N2, Key::N3, Key::N4, Key::N5,
    Key::N0, Key::N9, Key::N8, Key::N7, Key::N6,
    Key::P, Key::O, Key::I, Key::U, Key::Y,
    Key::Enter, Key::L, Key::K, Key::J, Key::H,
    Key::Space, Key::Sym, Key::M, Key::N, Key::B,
];

pub const fn bit(k: Key) -> u64 {
    1u64 << (k as u64)
}

const CAPS: u64 = bit(Key::Caps);
const SYM: u64 = bit(Key::Sym);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// A shift key on its own (masked while a combination is held).
    Modifier,
    /// Ordinary keys.
    Plain,
    /// A combination with its own CAPS/SYMBOL SHIFT.
    Combo,
    /// Keyboard joystick direction / fire bits.
    Joy(u8),
}

#[derive(Clone, Copy, Debug)]
struct Held {
    code: KeyCode,
    keys: u64,
    kind: Kind,
}

/// What changed after an event.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Change {
    /// New Spectrum key matrix (bit per `Key`), if it changed.
    pub keys: Option<u64>,
    /// New keyboard-joystick bits (`zx::JOY_*`), if they changed.
    pub joy: Option<u8>,
}

pub struct Keyboard {
    pub mode: KeyboardMode,
    /// Arrow keys and `fire` drive a joystick instead of the cursor keys.
    pub joystick: bool,
    pub fire: KeyCode,
    held: Vec<Held>,
    sent_keys: u64,
    sent_joy: u8,
}

impl Keyboard {
    pub fn new(mode: KeyboardMode, joystick: bool, fire: KeyCode) -> Keyboard {
        Keyboard { mode, joystick, fire, held: Vec::new(), sent_keys: 0, sent_joy: 0 }
    }

    /// Handle a key event. `logical` is winit's logical key (layout and Shift
    /// applied); repeats must be filtered out by the caller.
    pub fn event(&mut self, physical: PhysicalKey, logical: &Logical, pressed: bool) -> Change {
        let PhysicalKey::Code(code) = physical else { return Change::default() };
        self.held.retain(|h| h.code != code);
        if pressed && let Some((keys, kind)) = self.map(code, logical) {
            self.held.push(Held { code, keys, kind });
        }
        self.update()
    }

    /// Release everything (focus lost, UI took the keyboard).
    pub fn release_all(&mut self) -> Change {
        self.held.clear();
        self.update()
    }

    fn update(&mut self) -> Change {
        let combo = self.held.iter().any(|h| h.kind == Kind::Combo);
        let mut keys = 0;
        let mut joy = 0;
        for h in &self.held {
            match h.kind {
                Kind::Modifier if combo && self.mode == KeyboardMode::Symbolic => {}
                Kind::Joy(b) => joy |= b,
                _ => keys |= h.keys,
            }
        }
        let mut change = Change::default();
        if keys != self.sent_keys {
            self.sent_keys = keys;
            change.keys = Some(keys);
        }
        if joy != self.sent_joy {
            self.sent_joy = joy;
            change.joy = Some(joy);
        }
        change
    }

    fn map(&self, code: KeyCode, logical: &Logical) -> Option<(u64, Kind)> {
        if self.joystick {
            let b = match code {
                KeyCode::ArrowRight => zx::JOY_RIGHT,
                KeyCode::ArrowLeft => zx::JOY_LEFT,
                KeyCode::ArrowDown => zx::JOY_DOWN,
                KeyCode::ArrowUp => zx::JOY_UP,
                c if c == self.fire => zx::JOY_FIRE,
                _ => 0,
            };
            if b != 0 {
                return Some((0, Kind::Joy(b)));
            }
        }
        if let Some(m) = special(code) {
            return Some(m);
        }
        match self.mode {
            KeyboardMode::Positional => positional(code),
            KeyboardMode::Symbolic => {
                match code {
                    KeyCode::ShiftLeft | KeyCode::ShiftRight => return Some((CAPS, Kind::Modifier)),
                    KeyCode::ControlLeft | KeyCode::ControlRight => return Some((SYM, Kind::Modifier)),
                    _ => {}
                }
                if let Logical::Character(s) = logical {
                    let mut chars = s.chars();
                    if let (Some(c), None) = (chars.next(), chars.next())
                        && let Some(m) = char_combo(c)
                    {
                        return Some(m);
                    }
                }
                match logical {
                    Logical::Named(NamedKey::Space) => Some((bit(Key::Space), Kind::Plain)),
                    Logical::Named(NamedKey::Enter) => Some((bit(Key::Enter), Kind::Plain)),
                    // Characters the Spectrum cannot type, dead keys, etc.:
                    // fall back to the key's position.
                    _ => positional(code).filter(|(_, k)| *k == Kind::Plain),
                }
            }
        }
    }
}

/// Editing and cursor keys, the same in both modes.
fn special(code: KeyCode) -> Option<(u64, Kind)> {
    let combo = |k: Key| Some((CAPS | bit(k), Kind::Combo));
    match code {
        KeyCode::Backspace | KeyCode::Delete => combo(Key::N0),
        KeyCode::ArrowLeft => combo(Key::N5),
        KeyCode::ArrowDown => combo(Key::N6),
        KeyCode::ArrowUp => combo(Key::N7),
        KeyCode::ArrowRight => combo(Key::N8),
        // BREAK.
        KeyCode::Escape => combo(Key::Space),
        // EXTENDED MODE.
        KeyCode::Tab => Some((CAPS | SYM, Kind::Combo)),
        KeyCode::Enter | KeyCode::NumpadEnter => Some((bit(Key::Enter), Kind::Plain)),
        _ => None,
    }
}

fn positional(code: KeyCode) -> Option<(u64, Kind)> {
    use KeyCode as C;
    let k = match code {
        C::Digit1 => Key::N1,
        C::Digit2 => Key::N2,
        C::Digit3 => Key::N3,
        C::Digit4 => Key::N4,
        C::Digit5 => Key::N5,
        C::Digit6 => Key::N6,
        C::Digit7 => Key::N7,
        C::Digit8 => Key::N8,
        C::Digit9 => Key::N9,
        C::Digit0 => Key::N0,
        C::KeyQ => Key::Q,
        C::KeyW => Key::W,
        C::KeyE => Key::E,
        C::KeyR => Key::R,
        C::KeyT => Key::T,
        C::KeyY => Key::Y,
        C::KeyU => Key::U,
        C::KeyI => Key::I,
        C::KeyO => Key::O,
        C::KeyP => Key::P,
        C::KeyA => Key::A,
        C::KeyS => Key::S,
        C::KeyD => Key::D,
        C::KeyF => Key::F,
        C::KeyG => Key::G,
        C::KeyH => Key::H,
        C::KeyJ => Key::J,
        C::KeyK => Key::K,
        C::KeyL => Key::L,
        C::KeyZ => Key::Z,
        C::KeyX => Key::X,
        C::KeyC => Key::C,
        C::KeyV => Key::V,
        C::KeyB => Key::B,
        C::KeyN => Key::N,
        C::KeyM => Key::M,
        C::Space => Key::Space,
        C::ShiftLeft => return Some((CAPS, Kind::Modifier)),
        C::ShiftRight | C::ControlLeft | C::ControlRight => return Some((SYM, Kind::Modifier)),
        // Spectrum CAPS LOCK.
        C::CapsLock => return Some((CAPS | bit(Key::N2), Kind::Combo)),
        _ => return None,
    };
    Some((bit(k), Kind::Plain))
}

/// The Spectrum key combination that types `c`.
fn char_combo(c: char) -> Option<(u64, Kind)> {
    let letter = |c: char| -> Option<Key> {
        Some(match c.to_ascii_lowercase() {
            'a' => Key::A,
            'b' => Key::B,
            'c' => Key::C,
            'd' => Key::D,
            'e' => Key::E,
            'f' => Key::F,
            'g' => Key::G,
            'h' => Key::H,
            'i' => Key::I,
            'j' => Key::J,
            'k' => Key::K,
            'l' => Key::L,
            'm' => Key::M,
            'n' => Key::N,
            'o' => Key::O,
            'p' => Key::P,
            'q' => Key::Q,
            'r' => Key::R,
            's' => Key::S,
            't' => Key::T,
            'u' => Key::U,
            'v' => Key::V,
            'w' => Key::W,
            'x' => Key::X,
            'y' => Key::Y,
            'z' => Key::Z,
            _ => return None,
        })
    };
    let sym = |k: Key| Some((SYM | bit(k), Kind::Combo));
    match c {
        'a'..='z' => Some((bit(letter(c)?), Kind::Plain)),
        'A'..='Z' => Some((CAPS | bit(letter(c)?), Kind::Combo)),
        '1' => Some((bit(Key::N1), Kind::Plain)),
        '2' => Some((bit(Key::N2), Kind::Plain)),
        '3' => Some((bit(Key::N3), Kind::Plain)),
        '4' => Some((bit(Key::N4), Kind::Plain)),
        '5' => Some((bit(Key::N5), Kind::Plain)),
        '6' => Some((bit(Key::N6), Kind::Plain)),
        '7' => Some((bit(Key::N7), Kind::Plain)),
        '8' => Some((bit(Key::N8), Kind::Plain)),
        '9' => Some((bit(Key::N9), Kind::Plain)),
        '0' => Some((bit(Key::N0), Kind::Plain)),
        ' ' => Some((bit(Key::Space), Kind::Plain)),
        '\r' | '\n' => Some((bit(Key::Enter), Kind::Plain)),
        '!' => sym(Key::N1),
        '@' => sym(Key::N2),
        '#' => sym(Key::N3),
        '$' => sym(Key::N4),
        '%' => sym(Key::N5),
        '&' => sym(Key::N6),
        '\'' => sym(Key::N7),
        '(' => sym(Key::N8),
        ')' => sym(Key::N9),
        '_' => sym(Key::N0),
        '<' => sym(Key::R),
        '>' => sym(Key::T),
        ';' => sym(Key::O),
        '"' => sym(Key::P),
        '^' | '↑' => sym(Key::H),
        '-' => sym(Key::J),
        '+' => sym(Key::K),
        '=' => sym(Key::L),
        ':' => sym(Key::Z),
        '£' => sym(Key::X),
        '?' => sym(Key::C),
        '/' => sym(Key::V),
        '*' => sym(Key::B),
        ',' => sym(Key::N),
        '.' => sym(Key::M),
        _ => None,
    }
}

/// Fire key choices offered in the UI (winit `KeyCode` names).
pub const FIRE_KEYS: [(&str, KeyCode); 8] = [
    ("AltRight", KeyCode::AltRight),
    ("Tab", KeyCode::Tab),
    ("ControlRight", KeyCode::ControlRight),
    ("AltLeft", KeyCode::AltLeft),
    ("Space", KeyCode::Space),
    ("Insert", KeyCode::Insert),
    ("Numpad0", KeyCode::Numpad0),
    ("ShiftRight", KeyCode::ShiftRight),
];

pub fn fire_key(name: &str) -> KeyCode {
    FIRE_KEYS.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map_or(KeyCode::AltRight, |(_, c)| *c)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ch(s: &str) -> Logical {
        Logical::Character(s.into())
    }

    #[test]
    fn matrix_order() {
        for (i, k) in ALL_KEYS.iter().enumerate() {
            assert_eq!(*k as usize, i);
        }
    }

    #[test]
    fn symbolic_quote_masks_shift() {
        let mut kb = Keyboard::new(KeyboardMode::Symbolic, false, KeyCode::AltRight);
        // US layout: Shift then the quote key gives '"'.
        assert_eq!(
            kb.event(PhysicalKey::Code(KeyCode::ShiftLeft), &Logical::Named(NamedKey::Shift), true).keys,
            Some(CAPS)
        );
        let c = kb.event(PhysicalKey::Code(KeyCode::Quote), &ch("\""), true);
        assert_eq!(c.keys, Some(SYM | bit(Key::P)));
        // Shift released first: the quote key still holds SYM+P.
        let c = kb.event(PhysicalKey::Code(KeyCode::ShiftLeft), &Logical::Named(NamedKey::Shift), false);
        assert_eq!(c.keys, None);
        // Releasing the quote key (now reporting '\'') releases SYM+P.
        let c = kb.event(PhysicalKey::Code(KeyCode::Quote), &ch("'"), false);
        assert_eq!(c.keys, Some(0));
    }

    #[test]
    fn symbolic_letters_and_symbol_shift() {
        let mut kb = Keyboard::new(KeyboardMode::Symbolic, false, KeyCode::AltRight);
        assert_eq!(kb.event(PhysicalKey::Code(KeyCode::KeyA), &ch("A"), true).keys, Some(CAPS | bit(Key::A)));
        kb.release_all();
        // Ctrl (SYMBOL SHIFT) + A = STOP.
        kb.event(PhysicalKey::Code(KeyCode::ControlLeft), &Logical::Named(NamedKey::Control), true);
        assert_eq!(kb.event(PhysicalKey::Code(KeyCode::KeyA), &ch("a"), true).keys, Some(SYM | bit(Key::A)));
    }

    #[test]
    fn non_us_layout_uses_characters() {
        let mut kb = Keyboard::new(KeyboardMode::Symbolic, false, KeyCode::AltRight);
        // German layout: Shift+0 types '='.
        kb.event(PhysicalKey::Code(KeyCode::ShiftLeft), &Logical::Named(NamedKey::Shift), true);
        assert_eq!(kb.event(PhysicalKey::Code(KeyCode::Digit0), &ch("="), true).keys, Some(SYM | bit(Key::L)));
        kb.release_all();
        // French layout: the unshifted 2 key types 'é' -> falls back to its position.
        assert_eq!(kb.event(PhysicalKey::Code(KeyCode::Digit2), &ch("é"), true).keys, Some(bit(Key::N2)));
    }

    #[test]
    fn cursor_keys_and_joystick() {
        let mut kb = Keyboard::new(KeyboardMode::Symbolic, false, KeyCode::AltRight);
        let left = Logical::Named(NamedKey::ArrowLeft);
        assert_eq!(kb.event(PhysicalKey::Code(KeyCode::ArrowLeft), &left, true).keys, Some(CAPS | bit(Key::N5)));
        kb.release_all();
        kb.joystick = true;
        let c = kb.event(PhysicalKey::Code(KeyCode::ArrowLeft), &left, true);
        assert_eq!(c, Change { keys: None, joy: Some(zx::JOY_LEFT) });
        let c = kb.event(PhysicalKey::Code(KeyCode::AltRight), &Logical::Named(NamedKey::AltGraph), true);
        assert_eq!(c.joy, Some(zx::JOY_LEFT | zx::JOY_FIRE));
        assert_eq!(kb.release_all().joy, Some(0));
    }

    #[test]
    fn positional_shifts() {
        let mut kb = Keyboard::new(KeyboardMode::Positional, false, KeyCode::AltRight);
        kb.event(PhysicalKey::Code(KeyCode::ShiftRight), &Logical::Named(NamedKey::Shift), true);
        assert_eq!(kb.event(PhysicalKey::Code(KeyCode::KeyP), &ch("P"), true).keys, Some(SYM | bit(Key::P)));
    }
}
