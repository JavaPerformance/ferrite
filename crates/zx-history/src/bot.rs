//! A seeded random-input bot for determinism tests: presses keys and
//! moves a Kempston joystick like an impatient player.

use zx::{JoystickKind, Key, Machine};

const KEYS: [Key; 40] = [
    Key::Caps, Key::Z, Key::X, Key::C, Key::V,
    Key::A, Key::S, Key::D, Key::F, Key::G,
    Key::Q, Key::W, Key::E, Key::R, Key::T,
    Key::N1, Key::N2, Key::N3, Key::N4, Key::N5,
    Key::N0, Key::N9, Key::N8, Key::N7, Key::N6,
    Key::P, Key::O, Key::I, Key::U, Key::Y,
    Key::Enter, Key::L, Key::K, Key::J, Key::H,
    Key::Space, Key::Sym, Key::M, Key::N, Key::B,
];

/// Keys games use to start, move and fire (picked more often).
const GAME_KEYS: [Key; 12] =
    [Key::Enter, Key::Space, Key::N0, Key::N1, Key::Q, Key::A, Key::O, Key::P, Key::M, Key::N5, Key::N6, Key::N7];

pub struct Bot {
    rng: u64,
    held: Vec<(Key, u32)>,
    joy: u8,
    joy_left: u32,
    /// Inputs changed so far.
    pub changes: u64,
}

impl Bot {
    pub fn new(seed: u64) -> Bot {
        Bot { rng: seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1, held: Vec::new(), joy: 0, joy_left: 0, changes: 0 }
    }

    fn next(&mut self) -> u64 {
        // xorshift64*
        let mut x = self.rng;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.rng = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n.max(1)
    }

    /// Call once before each frame.
    pub fn frame(&mut self, m: &mut Machine) {
        // Release keys whose time is up.
        let mut i = 0;
        while i < self.held.len() {
            if self.held[i].1 == 0 {
                m.key(self.held[i].0, false);
                self.held.swap_remove(i);
                self.changes += 1;
            } else {
                self.held[i].1 -= 1;
                i += 1;
            }
        }
        if self.held.len() < 3 && self.below(6) == 0 {
            let key = if self.below(3) == 0 {
                KEYS[self.below(KEYS.len() as u64) as usize]
            } else {
                GAME_KEYS[self.below(GAME_KEYS.len() as u64) as usize]
            };
            if !self.held.iter().any(|h| h.0 == key) {
                let len = 1 + self.below(25) as u32;
                m.key(key, true);
                self.held.push((key, len));
                self.changes += 1;
            }
        }
        if self.joy_left == 0 {
            self.joy = if self.below(3) == 0 { 0 } else { self.below(32) as u8 };
            self.joy_left = 3 + self.below(40) as u32;
            m.joystick(JoystickKind::Kempston, self.joy);
            self.changes += 1;
        } else {
            self.joy_left -= 1;
        }
    }

    /// Let go of everything.
    pub fn release(&mut self, m: &mut Machine) {
        for (k, _) in self.held.drain(..) {
            m.key(k, false);
        }
        m.joystick(JoystickKind::Kempston, 0);
    }
}
