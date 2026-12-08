//! Per-frame player input and how it is applied to the machine.

use zx::{JoystickKind, Key, Machine};

/// What one player does during one frame.
///
/// `keys` is the keyboard matrix in the layout of [`Machine::key_matrix`]:
/// one byte per half-row (address lines A8..A15), bit 0-4 set = key down.
/// `joystick` uses the Kempston layout (`zx::JOY_RIGHT` .. `zx::JOY_FIRE`);
/// which interface it reaches is chosen per player with [`JoystickPort`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Input {
    pub keys: [u8; 8],
    pub joystick: u8,
}

/// All 40 keys in matrix order: `KEYS[row * 5 + bit]`.
#[rustfmt::skip]
pub(crate) const KEYS: [Key; 40] = [
    Key::Caps, Key::Z, Key::X, Key::C, Key::V,
    Key::A, Key::S, Key::D, Key::F, Key::G,
    Key::Q, Key::W, Key::E, Key::R, Key::T,
    Key::N1, Key::N2, Key::N3, Key::N4, Key::N5,
    Key::N0, Key::N9, Key::N8, Key::N7, Key::N6,
    Key::P, Key::O, Key::I, Key::U, Key::Y,
    Key::Enter, Key::L, Key::K, Key::J, Key::H,
    Key::Space, Key::Sym, Key::M, Key::N, Key::B,
];

impl Input {
    /// Nothing pressed.
    pub const NONE: Input = Input { keys: [0; 8], joystick: 0 };

    /// An input with these keys held.
    pub fn with_keys(keys: &[Key]) -> Input {
        let mut i = Input::NONE;
        for &k in keys {
            i.set_key(k, true);
        }
        i
    }

    /// Press or release one key. A frontend keeps one `Input` for its
    /// player and updates it from keyboard events.
    pub fn set_key(&mut self, key: Key, down: bool) {
        let (row, bit) = key.row_bit();
        if down {
            self.keys[row] |= 1 << bit;
        } else {
            self.keys[row] &= !(1 << bit);
        }
    }

    pub fn key_down(&self, key: Key) -> bool {
        let (row, bit) = key.row_bit();
        self.keys[row] & (1 << bit) != 0
    }

    pub fn is_empty(&self) -> bool {
        self.joystick & 0x1F == 0 && self.keys.iter().all(|r| r & 0x1F == 0)
    }

    /// Only the bits the machine looks at (so unused bits cannot make the
    /// two sides disagree about whether a prediction was right).
    pub fn sanitized(self) -> Input {
        Input { keys: self.keys.map(|r| r & 0x1F), joystick: self.joystick & 0x1F }
    }

    pub(crate) fn to_bytes(self) -> [u8; 9] {
        let mut b = [0u8; 9];
        b[..8].copy_from_slice(&self.keys);
        b[8] = self.joystick;
        b
    }

    pub(crate) fn from_bytes(b: &[u8]) -> Input {
        let mut keys = [0u8; 8];
        keys.copy_from_slice(&b[..8]);
        Input { keys, joystick: b[8] }.sanitized()
    }
}

/// The joystick interface a player's `Input::joystick` drives.
///
/// The names follow `zx::JoystickKind`: `Sinclair1` = keys 6-0 (Interface 2
/// left port), `Sinclair2` = keys 1-5 (right port), `Cursor` = keys 5-8 and 0. When both players
/// use the same interface their bits are ORed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum JoystickPort {
    /// The player's joystick is ignored (keyboard only).
    None,
    #[default]
    Kempston,
    Sinclair1,
    Sinclair2,
    Cursor,
    Fuller,
}

/// The interfaces `apply_inputs` drives, in the order of `JoystickPort::slot`.
const KINDS: [JoystickKind; 5] =
    [JoystickKind::Kempston, JoystickKind::Sinclair1, JoystickKind::Sinclair2, JoystickKind::Cursor, JoystickKind::Fuller];

impl JoystickPort {
    pub const ALL: [JoystickPort; 6] = [
        JoystickPort::None,
        JoystickPort::Kempston,
        JoystickPort::Sinclair1,
        JoystickPort::Sinclair2,
        JoystickPort::Cursor,
        JoystickPort::Fuller,
    ];

    fn slot(self) -> Option<usize> {
        match self {
            JoystickPort::None => None,
            JoystickPort::Kempston => Some(0),
            JoystickPort::Sinclair1 => Some(1),
            JoystickPort::Sinclair2 => Some(2),
            JoystickPort::Cursor => Some(3),
            JoystickPort::Fuller => Some(4),
        }
    }

    pub(crate) fn to_u8(self) -> u8 {
        JoystickPort::ALL.iter().position(|p| *p == self).unwrap() as u8
    }

    pub(crate) fn from_u8(v: u8) -> Option<JoystickPort> {
        JoystickPort::ALL.get(v as usize).copied()
    }
}

/// Set the machine's whole input for the next frame from both players'
/// inputs: keyboard matrices ORed, each joystick on its player's interface
/// (interfaces nobody uses are set idle). This replaces any key or joystick
/// state the frontend set directly, so it is the only input the machine
/// sees: the same inputs give the same frame on every computer.
pub fn apply_inputs(machine: &mut Machine, inputs: &[Input; 2], ports: [JoystickPort; 2]) {
    machine.release_all_keys();
    for row in 0..8 {
        let bits = (inputs[0].keys[row] | inputs[1].keys[row]) & 0x1F;
        if bits == 0 {
            continue;
        }
        for bit in 0..5 {
            if bits & (1 << bit) != 0 {
                machine.key(KEYS[row * 5 + bit], true);
            }
        }
    }
    let mut joy = [0u8; 5];
    for (input, port) in inputs.iter().zip(ports) {
        if let Some(s) = port.slot() {
            joy[s] |= input.joystick & 0x1F;
        }
    }
    for (kind, bits) in KINDS.into_iter().zip(joy) {
        machine.joystick(kind, bits);
    }
}

/// Offline frames (no peer): press and release only the keys that changed
/// since `prev`, so the machine's own automatic typing (LOAD "" after
/// inserting a tape) keeps working. Netplay frames use `apply_inputs`.
pub(crate) fn apply_changes(machine: &mut Machine, inputs: &[Input; 2], prev: &[Input; 2], ports: [JoystickPort; 2]) {
    for row in 0..8 {
        let now = (inputs[0].keys[row] | inputs[1].keys[row]) & 0x1F;
        let was = (prev[0].keys[row] | prev[1].keys[row]) & 0x1F;
        for bit in 0..5 {
            if (now ^ was) & (1 << bit) != 0 {
                machine.key(KEYS[row * 5 + bit], now & (1 << bit) != 0);
            }
        }
    }
    let mut joy = [0u8; 5];
    for (input, port) in inputs.iter().zip(ports) {
        if let Some(s) = port.slot() {
            joy[s] |= input.joystick & 0x1F;
        }
    }
    for (kind, bits) in KINDS.into_iter().zip(joy) {
        machine.joystick(kind, bits);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_table_matches_matrix() {
        for (i, k) in KEYS.iter().enumerate() {
            assert_eq!(k.row_bit(), (i / 5, (i % 5) as u8), "{k:?}");
        }
    }

    #[test]
    fn apply_sets_matrix() {
        let mut m = Machine::new(zx::Model::Spectrum48k);
        let a = Input::with_keys(&[Key::Q, Key::Space]);
        let b = Input { keys: Input::with_keys(&[Key::P]).keys, joystick: zx::JOY_FIRE | zx::JOY_LEFT };
        apply_inputs(&mut m, &[a, b], [JoystickPort::Kempston, JoystickPort::Sinclair2]);
        // Sinclair 2 (Interface 2 right, keys 1-5): left = 1, fire = 5.
        let want = Input::with_keys(&[Key::Q, Key::Space, Key::P, Key::N1, Key::N5]).keys;
        assert_eq!(m.key_matrix(), want);
        apply_inputs(&mut m, &[Input::NONE, Input::NONE], [JoystickPort::Kempston, JoystickPort::Sinclair2]);
        assert_eq!(m.key_matrix(), [0; 8]);
    }
}
