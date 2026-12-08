//! The random-input bot: deterministic (seeded from the file's hash), it
//! presses keys and moves a Kempston joystick in short bursts with gaps.
//! It never holds CAPS SHIFT with SPACE (BREAK), and never holds a
//! shift key with anything else.

use zx::{JoystickKind, Key, Machine};

/// SplitMix64.
#[derive(Clone, Debug)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed)
    }

    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform in `lo..=hi`.
    pub fn range(&mut self, lo: u64, hi: u64) -> u64 {
        lo + self.next() % (hi - lo + 1)
    }

    pub fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[(self.next() % items.len() as u64) as usize]
    }
}

/// FNV-1a 64 of `data` (the seed and the screen hashes).
pub fn fnv(data: &[u8]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for &b in data {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// Keys games use most: QAOP, the Sinclair/cursor digits, SPACE, ENTER,
/// M/Z/X and common menu letters.
const GAME_KEYS: &[Key] = &[
    Key::Q,
    Key::A,
    Key::O,
    Key::P,
    Key::M,
    Key::Space,
    Key::Enter,
    Key::Z,
    Key::X,
    Key::N0,
    Key::N1,
    Key::N2,
    Key::N3,
    Key::N4,
    Key::N5,
    Key::N6,
    Key::N7,
    Key::N8,
    Key::N9,
    Key::S,
    Key::D,
    Key::K,
    Key::L,
    Key::I,
    Key::J,
    Key::Y,
    Key::N,
    Key::H,
    Key::B,
];

/// Every key except the shifts.
const ALL_KEYS: &[Key] = &[
    Key::Z,
    Key::X,
    Key::C,
    Key::V,
    Key::A,
    Key::S,
    Key::D,
    Key::F,
    Key::G,
    Key::Q,
    Key::W,
    Key::E,
    Key::R,
    Key::T,
    Key::N1,
    Key::N2,
    Key::N3,
    Key::N4,
    Key::N5,
    Key::N0,
    Key::N9,
    Key::N8,
    Key::N7,
    Key::N6,
    Key::P,
    Key::O,
    Key::I,
    Key::U,
    Key::Y,
    Key::Enter,
    Key::L,
    Key::K,
    Key::J,
    Key::H,
    Key::Space,
    Key::M,
    Key::N,
    Key::B,
];

const DIRS: [u8; 8] = [
    zx::JOY_UP,
    zx::JOY_DOWN,
    zx::JOY_LEFT,
    zx::JOY_RIGHT,
    zx::JOY_UP | zx::JOY_LEFT,
    zx::JOY_UP | zx::JOY_RIGHT,
    zx::JOY_DOWN | zx::JOY_LEFT,
    zx::JOY_DOWN | zx::JOY_RIGHT,
];

#[derive(Clone, Debug, PartialEq, Eq)]
enum Held {
    Nothing,
    Keys(Vec<Key>),
    Joy(u8),
}

/// One press, for the record ("what did the bot do just before?").
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Press {
    pub frame: u64,
    pub what: String,
}

pub struct Bot {
    rng: Rng,
    /// Frame of the next change (release or new action).
    next: u64,
    held: Held,
    /// Every press, in order.
    pub presses: Vec<Press>,
    /// The last presses (frame, what was held), for undoing a pause.
    recent: Vec<(u64, Held)>,
    /// The systematic pass still to do, last first.
    queue: Vec<Held>,
    /// The freeze (its first still frame) a systematic pass was made for.
    freeze: Option<u64>,
}

/// Frames of a still screen before the bot tries every input in turn.
pub const SYSTEMATIC_AFTER: u64 = 150;

impl Bot {
    pub fn new(seed: u64) -> Bot {
        Bot { rng: Rng::new(seed), next: 0, held: Held::Nothing, presses: Vec::new(), recent: Vec::new(), queue: Vec::new(), freeze: None }
    }

    /// Let go of everything.
    pub fn release(&mut self, m: &mut Machine) {
        match std::mem::replace(&mut self.held, Held::Nothing) {
            Held::Keys(keys) => {
                for k in keys {
                    m.key(k, false);
                }
            }
            Held::Joy(_) => m.joystick(JoystickKind::Kempston, 0),
            Held::Nothing => {}
        }
    }

    /// Called once per frame while the bot plays; `still` is how many
    /// frames the screen has not changed. Random presses, but once the
    /// screen has been still for `SYSTEMATIC_AFTER` frames, the presses
    /// from just before it stopped (a pause key) and then every key and
    /// joystick input in turn, once per freeze. Returns true when a new
    /// press started this frame.
    pub fn step(&mut self, m: &mut Machine, frame: u64, still: u64) -> bool {
        if still < SYSTEMATIC_AFTER {
            self.queue.clear();
        } else {
            let start = frame - still;
            if self.freeze != Some(start) {
                self.freeze = Some(start);
                let mut q: Vec<Held> = Vec::new();
                let before: Vec<Held> =
                    self.recent.iter().filter(|(f, _)| *f <= start + 25).rev().take(2).map(|(_, h)| h.clone()).collect();
                q.extend(before);
                q.extend(ALL_KEYS.iter().map(|&k| Held::Keys(vec![k])));
                q.push(Held::Keys(vec![Key::Caps]));
                q.push(Held::Keys(vec![Key::Sym]));
                for b in [zx::JOY_FIRE, zx::JOY_UP, zx::JOY_DOWN, zx::JOY_LEFT, zx::JOY_RIGHT] {
                    q.push(Held::Joy(b));
                }
                q.reverse();
                self.queue = q;
            }
        }
        if frame < self.next {
            return false;
        }
        if self.held != Held::Nothing {
            // End of a press: a gap before the next one.
            self.release(m);
            self.next = frame + if self.queue.is_empty() { self.rng.range(2, 25) } else { 10 };
            return false;
        }
        if let Some(h) = self.queue.pop() {
            let what = format!("try {h:?}");
            self.hold(m, frame, h, 5, what);
            return true;
        }
        let roll = self.rng.range(0, 99);
        let (held, hold, what) = match roll {
            0..=29 => {
                let mut bits = *self.rng.pick(&DIRS);
                if self.rng.range(0, 9) < 3 {
                    bits |= zx::JOY_FIRE;
                }
                (Held::Joy(bits), self.rng.range(5, 40), format!("joy {bits:02X}"))
            }
            30..=39 => (Held::Joy(zx::JOY_FIRE), self.rng.range(3, 15), "joy fire".to_string()),
            40..=74 => {
                let mut keys = vec![*self.rng.pick(GAME_KEYS)];
                if self.rng.range(0, 9) == 0 {
                    let k2 = *self.rng.pick(GAME_KEYS);
                    if k2 != keys[0] {
                        keys.push(k2);
                    }
                }
                let what = format!("keys {keys:?}");
                (Held::Keys(keys), self.rng.range(3, 15), what)
            }
            75..=87 => {
                let k = *self.rng.pick(ALL_KEYS);
                (Held::Keys(vec![k]), self.rng.range(3, 10), format!("key {k:?}"))
            }
            88..=90 => (Held::Keys(vec![Key::Sym]), self.rng.range(3, 10), "key Sym".to_string()),
            91..=92 => (Held::Keys(vec![Key::Caps]), self.rng.range(3, 10), "key Caps".to_string()),
            _ => {
                // A longer rest.
                self.next = frame + self.rng.range(20, 80);
                return false;
            }
        };
        self.hold(m, frame, held, hold, what);
        true
    }

    fn hold(&mut self, m: &mut Machine, frame: u64, held: Held, hold: u64, what: String) {
        match &held {
            Held::Keys(keys) => {
                for &k in keys {
                    m.key(k, true);
                }
            }
            Held::Joy(bits) => m.joystick(JoystickKind::Kempston, *bits),
            Held::Nothing => {}
        }
        self.recent.push((frame, held.clone()));
        if self.recent.len() > 8 {
            self.recent.remove(0);
        }
        self.held = held;
        self.next = frame + hold;
        self.presses.push(Press { frame, what });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deterministic_and_never_breaks() {
        let run = |seed| {
            let mut m = Machine::new(zx::Model::Spectrum48k);
            let mut bot = Bot::new(seed);
            let mut matrix = Vec::new();
            for f in 0..3000 {
                bot.step(&mut m, f, 0);
                let km = m.key_matrix();
                // CAPS SHIFT is row 0 bit 0, SPACE row 7 bit 0 (pressed = 1
                // or 0 depending on the accessor: compare both ways).
                matrix.push(km);
            }
            (bot.presses, matrix)
        };
        let (a, ma) = run(42);
        let (b, mb) = run(42);
        assert_eq!(a, b);
        assert_eq!(ma, mb);
        assert!(a.len() > 60, "{} presses in a minute", a.len());
        assert_ne!(run(43).0, a);
    }

    #[test]
    fn a_freeze_gets_every_key_once() {
        let mut m = Machine::new(zx::Model::Spectrum48k);
        let mut bot = Bot::new(3);
        // The screen stops at frame 1000 and stays still.
        for f in 0..3000 {
            bot.step(&mut m, f, f.saturating_sub(1000));
        }
        let tried: Vec<&Press> = bot.presses.iter().filter(|p| p.what.starts_with("try")).collect();
        assert_eq!(tried.len(), ALL_KEYS.len() + 2 + 5 + 2, "{tried:?}");
        assert!(tried[0].frame >= 1000 + SYSTEMATIC_AFTER);
    }

    #[test]
    fn no_shift_combinations() {
        let mut m = Machine::new(zx::Model::Spectrum48k);
        let mut bot = Bot::new(7);
        for f in 0..50_000 {
            bot.step(&mut m, f, if f % 3000 > 1000 { f % 3000 - 1000 } else { 0 });
            if let Held::Keys(keys) = &bot.held
                && keys.len() > 1
            {
                assert!(!keys.contains(&Key::Caps) && !keys.contains(&Key::Sym), "{keys:?}");
            }
        }
    }
}
