//! PC keyboard (USB HID usage == SDL scancode, from tools/keybridge) to Spectrum
//! keys and the Kempston joystick: the same mapping as the C firmware
//! (spectrum/machine/zx_keymap.h).
//!
//!   letters, digits, Enter, Space     as on the Spectrum
//!   Shift                             CAPS SHIFT
//!   Ctrl                              SYMBOL SHIFT
//!   Backspace                         DELETE (CAPS+0)
//!   Esc                               BREAK (CAPS+SPACE)
//!   arrows                            cursor keys (CAPS+5/6/7/8) and Kempston directions
//!   Alt, Tab                          Kempston fire
//!   , . / ; ' - =                     SYMBOL SHIFT + N M V O 7 J L

use zx::{Key, JOY_DOWN, JOY_FIRE, JOY_LEFT, JOY_RIGHT, JOY_UP};

#[derive(Default)]
pub struct Mapping {
    pub keys: [Option<Key>; 2],
    pub joy: u8,
}

const LETTERS: [Key; 26] = [
    Key::A, Key::B, Key::C, Key::D, Key::E, Key::F, Key::G, Key::H, Key::I, Key::J, Key::K, Key::L, Key::M,
    Key::N, Key::O, Key::P, Key::Q, Key::R, Key::S, Key::T, Key::U, Key::V, Key::W, Key::X, Key::Y, Key::Z,
];
/// HID order: 1..9, 0.
const DIGITS: [Key; 10] = [Key::N1, Key::N2, Key::N3, Key::N4, Key::N5, Key::N6, Key::N7, Key::N8, Key::N9, Key::N0];

pub fn map_hid(usage: u16) -> Mapping {
    let one = |k: Key| Mapping { keys: [Some(k), None], joy: 0 };
    let two = |a: Key, b: Key| Mapping { keys: [Some(a), Some(b)], joy: 0 };
    let cursor = |k: Key, joy: u8| Mapping { keys: [Some(Key::Caps), Some(k)], joy };
    match usage {
        0x04..=0x1D => one(LETTERS[(usage - 0x04) as usize]),
        0x1E..=0x27 => one(DIGITS[(usage - 0x1E) as usize]),
        0x28 => one(Key::Enter),
        0x2C => one(Key::Space),
        0xE1 | 0xE5 => one(Key::Caps),
        0xE0 | 0xE4 => one(Key::Sym),
        0x2A => two(Key::Caps, Key::N0),
        0x29 => two(Key::Caps, Key::Space),
        0x50 => cursor(Key::N5, JOY_LEFT),
        0x51 => cursor(Key::N6, JOY_DOWN),
        0x52 => cursor(Key::N7, JOY_UP),
        0x4F => cursor(Key::N8, JOY_RIGHT),
        0xE2 | 0xE6 | 0x2B => Mapping { keys: [None, None], joy: JOY_FIRE },
        0x36 => two(Key::Sym, Key::N),
        0x37 => two(Key::Sym, Key::M),
        0x38 => two(Key::Sym, Key::V),
        0x33 => two(Key::Sym, Key::O),
        0x34 => two(Key::Sym, Key::N7),
        0x2D => two(Key::Sym, Key::J),
        0x2E => two(Key::Sym, Key::L),
        _ => Mapping::default(),
    }
}
