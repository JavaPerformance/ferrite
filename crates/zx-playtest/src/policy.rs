//! Input policies: who plays. Every policy is deterministic for a seed.
//!
//! * `random`: the compatibility sweep's bot (`zx_sweep::bot::Bot`):
//!   keys and Kempston bursts with hold times, and every key once when the
//!   screen freezes.
//! * `joystick`: directions and fire, held like a player holds them, on
//!   one control scheme at a time (Kempston, QAOP + SPACE, Sinclair,
//!   cursor). A frozen screen gets fire and the start keys after 3 s,
//!   and every key once after 10 s.
//! * `explorer`: prefers the inputs that led to screens it had not seen
//!   (a bandit over about 50 inputs, rewarded by new stable screens and
//!   rooms).
//! * `kit`: for Kit games: reads the game's control mode and keys
//!   (`in_mode`, `in_keys`), and in a K4 map game the current room and
//!   the player's body, and heads for the least-visited room through the
//!   world's exits, jumping when it is stuck. A frozen screen gets the
//!   joystick policy's start keys, then every key.

use zx::{JoystickKind, Key, Machine, Model};
use zx_sweep::bot::{Bot, Press, Rng};
use zx_sweep::recorder::Turn;

use crate::target::{Kit, World};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Policy {
    Random,
    Joystick,
    Explorer,
    Kit,
}

impl Policy {
    pub const ALL: [Policy; 4] = [Policy::Random, Policy::Joystick, Policy::Explorer, Policy::Kit];

    pub fn id(self) -> &'static str {
        match self {
            Policy::Random => "random",
            Policy::Joystick => "joystick",
            Policy::Explorer => "explorer",
            Policy::Kit => "kit",
        }
    }

    pub fn from_id(s: &str) -> Option<Policy> {
        Policy::ALL.into_iter().find(|p| p.id() == s)
    }

    /// One line for people.
    pub fn describe(self) -> &'static str {
        match self {
            Policy::Random => "Random keys and joystick, held a while",
            Policy::Joystick => "Mostly directions and fire, on one control scheme at a time",
            Policy::Explorer => "Prefers inputs that reached screens it had not seen",
            Policy::Kit => "Kit games: the game's own controls, heading for rooms it has not visited",
        }
    }
}

/// What a policy may look at each frame (besides the machine).
#[derive(Clone, Copy, Debug, Default)]
pub struct View {
    /// A screen not seen before in this run has been stable for a while.
    pub new_screen: bool,
    /// The K4 room the game is in.
    pub room: Option<usize>,
}

/// One held input.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Held {
    Keys(Vec<Key>),
    Joy(JoystickKind, u8),
}

impl Held {
    fn what(&self) -> String {
        match self {
            Held::Keys(k) => format!("keys {k:?}"),
            Held::Joy(kind, b) => format!("{} {}", joy_name(*kind), bits_name(*b)),
        }
    }
}

fn joy_name(k: JoystickKind) -> &'static str {
    match k {
        JoystickKind::Kempston => "kempston",
        JoystickKind::Sinclair1 => "sinclair1",
        JoystickKind::Sinclair2 => "sinclair2",
        JoystickKind::Cursor => "cursor",
        JoystickKind::Fuller => "fuller",
    }
}

/// "left+fire".
pub fn bits_name(b: u8) -> String {
    let mut v = Vec::new();
    for (bit, n) in [(zx::JOY_UP, "up"), (zx::JOY_DOWN, "down"), (zx::JOY_LEFT, "left"), (zx::JOY_RIGHT, "right"), (zx::JOY_FIRE, "fire")] {
        if b & bit != 0 {
            v.push(n);
        }
    }
    if v.is_empty() { "none".into() } else { v.join("+") }
}

/// Holding and letting go, with a record of the presses.
#[derive(Default)]
struct Hands {
    held: Option<Held>,
    presses: Vec<Press>,
}

impl Hands {
    fn release(&mut self, m: &mut Machine) {
        match self.held.take() {
            Some(Held::Keys(keys)) => {
                for k in keys {
                    m.key(k, false);
                }
            }
            Some(Held::Joy(kind, _)) => m.joystick(kind, 0),
            _ => {}
        }
    }

    /// Hold `h` (after letting go of what was held). Returns true for a
    /// new press.
    fn hold(&mut self, m: &mut Machine, frame: u64, h: Held) -> bool {
        if self.held.as_ref() == Some(&h) {
            return false;
        }
        self.release(m);
        match &h {
            Held::Keys(keys) => {
                for &k in keys {
                    m.key(k, true);
                }
            }
            Held::Joy(kind, bits) => m.joystick(*kind, *bits),
        }
        self.presses.push(Press { frame, what: h.what() });
        self.held = Some(h);
        true
    }
}

/// The keyboard in matrix order (half-row * 5 + bit).
pub const MATRIX: [Key; 40] = [
    Key::Caps, Key::Z, Key::X, Key::C, Key::V,
    Key::A, Key::S, Key::D, Key::F, Key::G,
    Key::Q, Key::W, Key::E, Key::R, Key::T,
    Key::N1, Key::N2, Key::N3, Key::N4, Key::N5,
    Key::N0, Key::N9, Key::N8, Key::N7, Key::N6,
    Key::P, Key::O, Key::I, Key::U, Key::Y,
    Key::Enter, Key::L, Key::K, Key::J, Key::H,
    Key::Space, Key::Sym, Key::M, Key::N, Key::B,
];

/// The key a Kit `in_keys` entry (port high byte, bit mask) stands for.
pub fn key_of(port_hi: u8, mask: u8) -> Option<Key> {
    let row = (0..8).find(|r| port_hi == !(1u8 << r))?;
    let bit = (0..5).find(|b| mask == 1 << b)?;
    Some(MATRIX[row * 5 + bit])
}

/// Directions + fire as keys: QAOP + SPACE.
fn qaop(bits: u8) -> Vec<Key> {
    let mut v = Vec::new();
    for (b, k) in [(zx::JOY_UP, Key::Q), (zx::JOY_DOWN, Key::A), (zx::JOY_LEFT, Key::O), (zx::JOY_RIGHT, Key::P), (zx::JOY_FIRE, Key::Space)] {
        if bits & b != 0 {
            v.push(k);
        }
    }
    v
}

const DIRS: [u8; 8] = [
    zx::JOY_LEFT,
    zx::JOY_RIGHT,
    zx::JOY_UP,
    zx::JOY_DOWN,
    zx::JOY_UP | zx::JOY_LEFT,
    zx::JOY_UP | zx::JOY_RIGHT,
    zx::JOY_DOWN | zx::JOY_LEFT,
    zx::JOY_DOWN | zx::JOY_RIGHT,
];

/// Keys that start games and pick menu items.
const START_KEYS: [Key; 6] = [Key::Enter, Key::Space, Key::N0, Key::N1, Key::S, Key::N5];

/// A frozen screen, as a persistent player handles it: after 3 s still,
/// fire and the start keys; after 10 s, every key once (a menu waiting
/// for a key it has not tried, a redefine-keys page that wants a new
/// key, the ROM's tape loader that SPACE breaks out of). Once each per
/// freeze.
#[derive(Default)]
struct Freeze {
    start: Option<u64>,
    stage: u8,
}

impl Freeze {
    /// What to queue now (in the order to press), if anything.
    fn update(&mut self, turn: Turn, fire: Held) -> Option<Vec<Held>> {
        if turn.still < 150 {
            self.start = None;
            return None;
        }
        let start = turn.frame - turn.still;
        if self.start != Some(start) {
            self.start = Some(start);
            self.stage = 0;
        }
        match self.stage {
            0 => {
                self.stage = 1;
                Some(std::iter::once(fire).chain(START_KEYS.iter().map(|&k| Held::Keys(vec![k]))).collect())
            }
            1 if turn.still >= 500 => {
                self.stage = 2;
                Some(MATRIX.iter().filter(|&&k| k != Key::Caps && k != Key::Sym).map(|&k| Held::Keys(vec![k])).collect())
            }
            _ => None,
        }
    }
}

/// A player.
pub enum Player {
    Random(Bot),
    Joystick(JoyBot),
    Explorer(Explorer),
    Kit(KitBot),
}

impl Player {
    pub fn new(policy: Policy, seed: u64, model: Model, kit: Option<Kit>, world: Option<&World>) -> Player {
        match policy {
            Policy::Random => Player::Random(Bot::new(seed)),
            Policy::Joystick => Player::Joystick(JoyBot::new(seed)),
            Policy::Explorer => Player::Explorer(Explorer::new(seed)),
            Policy::Kit => Player::Kit(KitBot::new(seed, model, kit, world)),
        }
    }

    /// Before a frame on which the recorder says to play. Returns true
    /// when a new press started.
    pub fn step(&mut self, m: &mut Machine, turn: Turn, view: &View) -> bool {
        match self {
            Player::Random(b) => b.step(m, turn.frame, turn.still),
            Player::Joystick(b) => b.step(m, turn, view),
            Player::Explorer(b) => b.step(m, turn, view),
            Player::Kit(b) => b.step(m, turn, view),
        }
    }

    pub fn release(&mut self, m: &mut Machine) {
        match self {
            Player::Random(b) => b.release(m),
            Player::Joystick(b) => b.hands.release(m),
            Player::Explorer(b) => b.hands.release(m),
            Player::Kit(b) => b.release(m),
        }
    }

    pub fn take_presses(&mut self) -> Vec<Press> {
        match self {
            Player::Random(b) => std::mem::take(&mut b.presses),
            Player::Joystick(b) => std::mem::take(&mut b.hands.presses),
            Player::Explorer(b) => std::mem::take(&mut b.hands.presses),
            Player::Kit(b) => std::mem::take(&mut b.hands.presses),
        }
    }
}

// ------------------------------------------------------------- joystick

/// A control scheme for directions and fire.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scheme {
    Joy(JoystickKind),
    Qaop,
}

impl Scheme {
    fn held(self, bits: u8) -> Held {
        match self {
            Scheme::Joy(k) => Held::Joy(k, bits),
            Scheme::Qaop => Held::Keys(qaop(bits)),
        }
    }
}

pub struct JoyBot {
    rng: Rng,
    hands: Hands,
    scheme: Scheme,
    scheme_until: u64,
    next: u64,
    /// Keys still to try for the current freeze, and the freeze.
    queue: Vec<Held>,
    freeze: Freeze,
}

impl JoyBot {
    pub fn new(seed: u64) -> JoyBot {
        JoyBot {
            rng: Rng::new(seed ^ 0x4A6F_7953_7469_636B),
            hands: Hands::default(),
            scheme: Scheme::Joy(JoystickKind::Kempston),
            scheme_until: 0,
            next: 0,
            queue: Vec::new(),
            freeze: Freeze::default(),
        }
    }

    fn step(&mut self, m: &mut Machine, turn: Turn, _view: &View) -> bool {
        let frame = turn.frame;
        if frame >= self.scheme_until {
            self.scheme = match self.rng.range(0, 9) {
                0..=3 => Scheme::Joy(JoystickKind::Kempston),
                4..=6 => Scheme::Qaop,
                7 => Scheme::Joy(JoystickKind::Sinclair1),
                _ => Scheme::Joy(JoystickKind::Cursor),
            };
            self.scheme_until = frame + self.rng.range(750, 2000);
        }
        // A still screen: the start keys, then every key.
        if turn.still < 150 {
            self.queue.clear();
        }
        if let Some(q) = self.freeze.update(turn, self.scheme.held(zx::JOY_FIRE)) {
            self.queue = q.into_iter().rev().collect();
        }
        if frame < self.next {
            return false;
        }
        if self.hands.held.is_some() {
            self.hands.release(m);
            self.next = frame + if self.queue.is_empty() { self.rng.range(1, 12) } else { 10 };
            return false;
        }
        if let Some(h) = self.queue.pop() {
            self.next = frame + 6;
            return self.hands.hold(m, frame, h);
        }
        let (bits, hold) = match self.rng.range(0, 99) {
            0..=59 => {
                // Horizontal moves twice as often.
                let d = DIRS[[0, 0, 1, 1, 2, 3, 4, 5, 6, 7][self.rng.range(0, 9) as usize]];
                let fire = if self.rng.range(0, 9) < 3 { zx::JOY_FIRE } else { 0 };
                (d | fire, self.rng.range(8, 50))
            }
            60..=79 => (zx::JOY_FIRE, self.rng.range(3, 10)),
            80..=89 => (DIRS[self.rng.range(0, 7) as usize] | zx::JOY_FIRE, self.rng.range(20, 80)),
            _ => {
                self.next = frame + self.rng.range(10, 40);
                return false;
            }
        };
        self.next = frame + hold;
        let h = self.scheme.held(bits);
        self.hands.hold(m, frame, h)
    }
}

// ------------------------------------------------------------- explorer

/// The explorer's inputs.
fn explorer_actions() -> Vec<Held> {
    let mut v = Vec::new();
    for d in DIRS {
        v.push(Held::Joy(JoystickKind::Kempston, d));
        v.push(Held::Joy(JoystickKind::Kempston, d | zx::JOY_FIRE));
    }
    v.push(Held::Joy(JoystickKind::Kempston, zx::JOY_FIRE));
    for d in [zx::JOY_LEFT, zx::JOY_RIGHT, zx::JOY_UP, zx::JOY_DOWN, zx::JOY_FIRE] {
        v.push(Held::Keys(qaop(d)));
    }
    for k in [
        Key::Enter, Key::Space, Key::M, Key::Z, Key::X, Key::N0, Key::N1, Key::N2, Key::N3, Key::N4, Key::N5, Key::N6,
        Key::N7, Key::N8, Key::N9, Key::S, Key::D, Key::K, Key::L, Key::I, Key::J, Key::Y, Key::N, Key::H, Key::B,
        Key::C, Key::G, Key::T, Key::R, Key::E, Key::W, Key::U, Key::V, Key::F,
    ] {
        v.push(Held::Keys(vec![k]));
    }
    v
}

pub struct Explorer {
    rng: Rng,
    hands: Hands,
    actions: Vec<Held>,
    /// Per action: tries and rewards.
    tries: Vec<u32>,
    reward: Vec<f32>,
    /// Recent choices (frame, action), newest last.
    recent: Vec<(u64, usize)>,
    next: u64,
    queue: Vec<usize>,
    freeze: Option<u64>,
}

impl Explorer {
    pub fn new(seed: u64) -> Explorer {
        let actions = explorer_actions();
        let n = actions.len();
        Explorer {
            rng: Rng::new(seed ^ 0x4578_706C_6F72_6572),
            hands: Hands::default(),
            actions,
            tries: vec![0; n],
            reward: vec![0.0; n],
            recent: Vec::new(),
            next: 0,
            queue: Vec::new(),
            freeze: None,
        }
    }

    fn pick(&mut self) -> usize {
        let n = self.actions.len();
        if self.rng.range(0, 99) < 25 {
            return self.rng.range(0, n as u64 - 1) as usize;
        }
        // Weighted by the reward rate (with a floor so nothing dies out).
        let w: Vec<f32> = (0..n).map(|i| 0.15 + self.reward[i] / (self.tries[i] as f32 + 1.0)).collect();
        let total: f32 = w.iter().sum();
        let mut x = (self.rng.next() % 1_000_000) as f32 / 1_000_000.0 * total;
        for (i, wi) in w.iter().enumerate() {
            if x < *wi {
                return i;
            }
            x -= wi;
        }
        n - 1
    }

    fn step(&mut self, m: &mut Machine, turn: Turn, view: &View) -> bool {
        let frame = turn.frame;
        if view.new_screen {
            // Credit the inputs of the last two seconds, the latest most.
            let n = self.recent.len();
            for (j, &(f, a)) in self.recent.iter().enumerate() {
                if frame - f <= 100 {
                    self.reward[a] += if j + 1 == n { 2.0 } else { 1.0 };
                }
            }
        }
        if turn.still >= 150 {
            let start = frame - turn.still;
            if self.freeze != Some(start) {
                self.freeze = Some(start);
                // Every input once, the best first.
                let mut order: Vec<usize> = (0..self.actions.len()).collect();
                order.sort_by(|&a, &b| self.reward[b].total_cmp(&self.reward[a]).then(a.cmp(&b)));
                order.reverse();
                self.queue = order;
            }
        } else {
            self.queue.clear();
        }
        if frame < self.next {
            return false;
        }
        if self.hands.held.is_some() {
            self.hands.release(m);
            self.next = frame + if self.queue.is_empty() { self.rng.range(2, 15) } else { 8 };
            return false;
        }
        let a = match self.queue.pop() {
            Some(a) => {
                self.next = frame + 5;
                a
            }
            None => {
                let a = self.pick();
                self.next = frame + self.rng.range(5, 40);
                a
            }
        };
        self.tries[a] += 1;
        self.recent.push((frame, a));
        if self.recent.len() > 6 {
            self.recent.remove(0);
        }
        let h = self.actions[a].clone();
        self.hands.hold(m, frame, h)
    }
}

// ------------------------------------------------------------- kit

pub struct KitBot {
    rng: Rng,
    hands: Hands,
    kit: Option<Kit>,
    /// Exits on this machine and the rooms present.
    exits: Vec<[Option<usize>; 4]>,
    present: Vec<bool>,
    /// Entries per room in this run.
    visits: Vec<u32>,
    room: Option<usize>,
    /// The way out of the room it is heading for (0 left .. 3 down).
    goal: Option<usize>,
    want: u8,
    next: u64,
    /// The body's x a few frames ago, and how long it has not moved.
    last_x: i16,
    stuck: u32,
    jumps: u32,
    /// A detour (the other way) until this frame.
    detour_until: u64,
    /// The bits currently applied, and how.
    applied: u8,
    applied_mode: u8,
    /// Since when it has headed for the goal, and the ways out it gave
    /// up on (room, direction): times.
    goal_since: u64,
    failed: std::collections::HashMap<(usize, usize), u32>,
    /// A frozen screen: the keys still to try (last first), and until
    /// when the last one is held.
    freeze: Freeze,
    queue: Vec<Held>,
    queue_until: u64,
}

impl KitBot {
    pub fn new(seed: u64, model: Model, kit: Option<Kit>, world: Option<&World>) -> KitBot {
        let (exits, present) = match world {
            Some(w) => (w.exits_on(model).to_vec(), w.present(model)),
            None => (Vec::new(), Vec::new()),
        };
        let n = exits.len();
        KitBot {
            rng: Rng::new(seed ^ 0x4B69_7442_6F74_0001),
            hands: Hands::default(),
            kit,
            exits,
            present,
            visits: vec![0; n],
            room: None,
            goal: None,
            want: 0,
            next: 0,
            last_x: 0,
            stuck: 0,
            jumps: 0,
            detour_until: 0,
            applied: 0,
            applied_mode: 0,
            goal_since: 0,
            failed: std::collections::HashMap::new(),
            freeze: Freeze::default(),
            queue: Vec::new(),
            queue_until: 0,
        }
    }

    fn release(&mut self, m: &mut Machine) {
        self.hands.release(m);
        self.applied = 0;
    }

    /// The exit (direction) of a shortest path to the least-visited room
    /// this machine has.
    fn plan(&mut self, from: usize) -> Option<usize> {
        let n = self.exits.len();
        if from >= n {
            return None;
        }
        // Breadth-first: the first step and the distance of every room.
        let mut first: Vec<Option<(usize, u32)>> = vec![None; n];
        let mut q = std::collections::VecDeque::new();
        first[from] = Some((4, 0));
        q.push_back(from);
        while let Some(r) = q.pop_front() {
            let (step, dist) = first[r].unwrap();
            for d in 0..4 {
                if let Some(t) = self.exits[r][d]
                    && t < n
                    && self.present[t]
                    && first[t].is_none()
                {
                    first[t] = Some((if r == from { d } else { step }, dist + 1));
                    q.push_back(t);
                }
            }
        }
        let best = (0..n)
            .filter(|&r| r != from && first[r].is_some())
            .min_by_key(|&r| {
                let (step, dist) = first[r].unwrap();
                // Ways out that did not work come last.
                let failed = self.failed.get(&(from, step)).copied().unwrap_or(0);
                (failed, self.visits[r], dist, (self.rng.next() & 3) as u32)
            })?;
        first[best].map(|(d, _)| d)
    }

    fn body(&self, m: &Machine) -> Option<(i16, i16, u8)> {
        let b = self.kit?.body?;
        let w = |a: u16| (m.peek(a) as u16 | (m.peek(a + 1) as u16) << 8) as i16;
        Some((w(b + 1), w(b + 4), m.peek(b + self.kit?.body_flags)))
    }

    fn decide(&mut self, frame: u64, m: &Machine, view: &View) {
        let r = self.rng.range(0, 99);
        // Some randomness always: it finds what the plan misses.
        if r < 12 || self.exits.is_empty() || view.room.is_none() {
            let bits = match self.rng.range(0, 9) {
                0..=4 => DIRS[self.rng.range(0, 7) as usize] | if self.rng.range(0, 1) == 0 { zx::JOY_FIRE } else { 0 },
                5..=7 => DIRS[self.rng.range(0, 1) as usize],
                _ => zx::JOY_FIRE,
            };
            self.want = bits;
            self.next = frame + self.rng.range(8, 40);
            return;
        }
        let dir = self.goal.unwrap_or(4);
        let side = if self.rng.range(0, 1) == 0 { zx::JOY_LEFT } else { zx::JOY_RIGHT };
        let (mut bits, hold) = match dir {
            0 => (zx::JOY_LEFT, self.rng.range(20, 60)),
            1 => (zx::JOY_RIGHT, self.rng.range(20, 60)),
            // Up: climb if there is a ladder, jump about otherwise.
            2 => (zx::JOY_UP | if self.rng.range(0, 2) > 0 { side } else { 0 }, self.rng.range(15, 50)),
            3 => (zx::JOY_DOWN | if self.rng.range(0, 2) > 0 { side } else { 0 }, self.rng.range(15, 50)),
            _ => (DIRS[self.rng.range(0, 3) as usize], self.rng.range(10, 30)),
        };
        if frame < self.detour_until {
            bits ^= zx::JOY_LEFT | zx::JOY_RIGHT;
        }
        if dir == 2 && self.body(m).is_some_and(|(_, _, f)| f & 2 == 0) && self.rng.range(0, 2) == 0 {
            bits |= zx::JOY_FIRE;
        }
        self.want = bits;
        self.next = frame + hold;
    }

    /// Put `bits` on the game's controls (its mode and keys, read now).
    fn apply(&mut self, m: &mut Machine, frame: u64, bits: u8) -> bool {
        let mode = self.kit.and_then(|k| k.in_mode).map_or(0, |a| m.peek(a));
        if bits == self.applied && mode == self.applied_mode && self.hands.held.is_some() {
            return false;
        }
        self.applied = bits;
        self.applied_mode = mode;
        let h = match mode {
            1 => Held::Joy(JoystickKind::Kempston, bits),
            2 => Held::Joy(JoystickKind::Sinclair1, bits),
            3 => Held::Joy(JoystickKind::Sinclair2, bits),
            4 => Held::Joy(JoystickKind::Cursor, bits),
            _ => {
                // The redefinable keys: R L D U F.
                let keys = match self.kit.and_then(|k| k.in_keys) {
                    Some(t) => {
                        let mut v = Vec::new();
                        for (i, b) in [zx::JOY_RIGHT, zx::JOY_LEFT, zx::JOY_DOWN, zx::JOY_UP, zx::JOY_FIRE].iter().enumerate() {
                            if bits & b != 0
                                && let Some(k) = key_of(m.peek(t + 2 * i as u16), m.peek(t + 2 * i as u16 + 1))
                            {
                                v.push(k);
                            }
                        }
                        v
                    }
                    None => qaop(bits),
                };
                // Never CAPS SHIFT with SPACE (BREAK).
                if keys.contains(&Key::Caps) && keys.contains(&Key::Space) {
                    Held::Keys(keys.into_iter().filter(|k| *k != Key::Caps).collect())
                } else {
                    Held::Keys(keys)
                }
            }
        };
        if bits == 0 {
            self.hands.release(m);
            return false;
        }
        self.hands.hold(m, frame, h)
    }

    fn step(&mut self, m: &mut Machine, turn: Turn, view: &View) -> bool {
        let frame = turn.frame;
        // Room changes: count, plan the next goal.
        if view.room != self.room {
            self.room = view.room;
            if let Some(r) = view.room
                && r < self.visits.len()
            {
                self.visits[r] += 1;
                self.goal = self.plan(r);
                self.goal_since = frame;
                self.next = frame;
                self.stuck = 0;
                self.jumps = 0;
            }
        }
        // 12 s without getting out that way: try another.
        if let (Some(r), Some(g)) = (self.room, self.goal)
            && frame.saturating_sub(self.goal_since) > 600
        {
            *self.failed.entry((r, g)).or_insert(0) += 1;
            self.goal = self.plan(r);
            self.goal_since = frame;
        }
        // A frozen screen: the start keys, then every key (the game's own
        // controls did not get it going).
        if turn.still < 150 {
            self.queue.clear();
        }
        if let Some(q) = self.freeze.update(turn, Held::Joy(JoystickKind::Kempston, zx::JOY_FIRE)) {
            self.queue = q.into_iter().rev().collect();
        }
        if !self.queue.is_empty() || frame < self.queue_until {
            if frame < self.next {
                return false;
            }
            if self.hands.held.is_some() {
                self.hands.release(m);
                self.applied = 0xFF;
                self.next = frame + 10;
                return false;
            }
            let Some(h) = self.queue.pop() else { return false };
            self.next = frame + 6;
            self.queue_until = frame + 6;
            return self.hands.hold(m, frame, h);
        }
        // Not in a room (a title or menu), or a still screen: fire to
        // start, now and then.
        if view.room.is_none() && turn.still >= 50 && frame >= self.next {
            self.want = if self.want == zx::JOY_FIRE { 0 } else { zx::JOY_FIRE };
            self.next = frame + 8;
        }
        // Stuck against something while walking: jump, then try the
        // other way for a while.
        if let Some((x, _, _)) = self.body(m) {
            if self.want & (zx::JOY_LEFT | zx::JOY_RIGHT) != 0 && x == self.last_x {
                self.stuck += 1;
            } else {
                self.stuck = 0;
            }
            self.last_x = x;
            if self.stuck == 8 {
                self.jumps += 1;
                if self.jumps > 3 {
                    self.detour_until = frame + self.rng.range(30, 90);
                    self.jumps = 0;
                }
                self.want |= zx::JOY_FIRE;
                self.next = frame + self.rng.range(8, 20);
            }
        }
        if frame >= self.next {
            if self.applied != 0 && self.rng.range(0, 3) == 0 {
                // A short gap: let go (a new jump needs fire released).
                self.want = 0;
                self.next = frame + self.rng.range(1, 6);
            } else {
                self.decide(frame, m, view);
            }
        }
        self.apply(m, frame, self.want)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kit_keys_decode() {
        // P = port $DF bit 0, O = $DF bit 1, SPACE = $7F bit 0, Q = $FB bit 0.
        assert_eq!(key_of(0xDF, 1), Some(Key::P));
        assert_eq!(key_of(0xDF, 2), Some(Key::O));
        assert_eq!(key_of(0x7F, 1), Some(Key::Space));
        assert_eq!(key_of(0xFB, 1), Some(Key::Q));
        assert_eq!(key_of(0xFE, 1), Some(Key::Caps));
        assert_eq!(key_of(0x12, 1), None);
    }

    #[test]
    fn policies_are_deterministic() {
        for p in Policy::ALL {
            let run = |seed| {
                let mut m = Machine::new(Model::Spectrum48k);
                let mut pl = Player::new(p, seed, Model::Spectrum48k, None, None);
                let mut regs = Vec::new();
                for f in 0..3000u64 {
                    let turn = Turn { frame: f, play: true, still: if f % 1000 > 400 { f % 1000 - 400 } else { 0 }, loading: false };
                    let view = View { new_screen: f % 333 == 0, room: None };
                    pl.step(&mut m, turn, &view);
                    regs.push(m.input_regs());
                }
                (pl.take_presses(), regs)
            };
            let (a, ra) = run(7);
            let (b, rb) = run(7);
            assert_eq!(a, b, "{p:?}");
            assert_eq!(ra, rb, "{p:?}");
            assert!(a.len() > 40, "{p:?}: {} presses", a.len());
            assert_ne!(run(8).0, a, "{p:?}");
        }
    }
}
