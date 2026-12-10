//! What is played: a tape or snapshot, and what is known about it (a
//! project build's symbols and image, the Kit's telemetry, a K4 world).

use std::sync::Arc;

use zx::{Machine, Model};
use zx_assets::map::MapItem;
use zx_assets::model::Document;

/// A game to playtest.
#[derive(Clone, Debug)]
pub struct Target {
    /// For people ("Swarm").
    pub name: String,
    /// The file's name, which says what it is ("swarm.tap").
    pub file_name: String,
    pub data: Arc<Vec<u8>>,
    /// The machines it is meant for (the default set of a session).
    pub machines: Vec<Model>,
    /// A project build's symbols (labels and EQUs).
    pub symbols: Vec<(String, u16)>,
    /// A project build's loaded bytes (what the tape puts in memory):
    /// reads of other bytes the program never wrote are "uninitialised".
    /// Empty: not known (the detector is off).
    pub image: Vec<(u16, Vec<u8>)>,
    /// Code that must not be written to (`--code-range`): any write is a
    /// finding. (Writes into code that has run are found anyway.)
    pub code_ranges: Vec<(u16, u16)>,
    /// The main stack, lowest and highest SP (the Kit: `STACK_TOP -
    /// STACK_SIZE`, `STACK_TOP`). None: learned from the first seconds.
    pub stack: Option<(u16, u16)>,
    /// SP at or below this is a finding (default: the stack's lowest SP
    /// plus 8 bytes when the stack is known).
    pub stack_floor: Option<u16>,
    /// A K4 map game's world (unreached rooms, the Kit policy's goals).
    pub world: Option<World>,
    /// What the game says about its screen updates.
    pub claims: Claims,
}

/// What the game claims about drawing (beam races are findings only then).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Claims {
    /// It races the beam (`--claims beam`, or the Kit's `KIT_BEAM`).
    pub beam: bool,
    /// It double-buffers on the 128K (the Kit's `flip_req`, or seen:
    /// $7FFD flips while it plays).
    pub double_buffer: bool,
}

impl Target {
    /// A plain file (no symbols): a tape or a snapshot.
    pub fn file(name: &str, file_name: &str, data: Vec<u8>) -> Target {
        Target {
            name: name.to_string(),
            file_name: file_name.to_string(),
            data: Arc::new(data),
            machines: vec![Model::Spectrum48k],
            symbols: Vec::new(),
            image: Vec::new(),
            code_ranges: Vec::new(),
            stack: None,
            stack_floor: None,
            world: None,
            claims: Claims::default(),
        }
    }

    /// A project build: its tape, symbols and image. The Kit's stack and
    /// claims come from the symbols.
    pub fn build(name: &str, file_name: &str, data: Vec<u8>, symbols: Vec<(String, u16)>, image: Vec<(u16, Vec<u8>)>) -> Target {
        let mut t = Target::file(name, file_name, data);
        t.symbols = symbols;
        t.image = image;
        // The Kit's stack (perf.rs, Telemetry::resolve: STACK_SIZE is 512
        // unless the project sets it).
        if let Some(top) = t.sym("STACK_TOP") {
            let size = t.sym("STACK_SIZE").unwrap_or(512);
            if size > 0 && size < top {
                t.stack = Some((top - size, top));
            }
        }
        t.claims.beam = t.sym("KIT_BEAM").is_some();
        t.claims.double_buffer = t.sym("flip_req").is_some();
        t
    }

    pub fn sym(&self, name: &str) -> Option<u16> {
        self.symbols.iter().find(|(n, _)| n == name).map(|(_, a)| *a)
    }

    /// "name+offset" for an address (the nearest lower-case label below
    /// it, within 1 KB), else "$XXXX".
    pub fn symbolize(&self, addr: u16) -> String {
        let best = self
            .symbols
            .iter()
            .filter(|(n, a)| *a <= addr && !n.contains("_END") && n.chars().next().is_some_and(|c| c.is_ascii_lowercase() || c == '_' || c == '.'))
            .max_by_key(|(_, a)| *a);
        match best {
            Some((n, a)) if addr - a < 0x400 && *a >= 0x4000 => {
                if addr == *a {
                    format!("${addr:04X} {n}")
                } else {
                    format!("${addr:04X} {n}+{}", addr - a)
                }
            }
            _ => format!("${addr:04X}"),
        }
    }

    /// A K4 game: its world from a map document, the current room from
    /// the Kit's `room_cur`.
    pub fn with_world(mut self, doc: &Document, map: &MapItem) -> Target {
        if let Some(var) = self.sym("room_cur") {
            self.world = Some(World::from_map(doc, map, var));
        }
        self
    }
}

/// A K4 world as the playtester needs it.
#[derive(Clone, Debug)]
pub struct World {
    pub names: Vec<String>,
    /// Places on the world grid (the coverage map's layout).
    pub at: Vec<(i32, i32)>,
    /// Rooms of the 48K's (smaller) world.
    pub on48: Vec<bool>,
    /// Exits (left, right, up, down) on the 128K and on the 48K.
    pub exits: Vec<[Option<usize>; 4]>,
    pub exits48: Vec<[Option<usize>; 4]>,
    /// The physics model's answer (`zx_assets::map::reach`), per machine
    /// class: rooms a player can get to. None: not worked out.
    pub reach: Option<Vec<bool>>,
    pub reach48: Option<Vec<bool>>,
    pub start: usize,
    /// The game's current-room byte (the Kit's `room_cur`; $FF: none).
    pub room_var: u16,
}

impl World {
    pub fn from_map(doc: &Document, map: &MapItem, room_var: u16) -> World {
        let n = map.rooms.len();
        let exits = |on48: bool| -> Vec<[Option<usize>; 4]> {
            (0..n).map(|r| std::array::from_fn(|d| map.exit_target(r, d, on48))).collect()
        };
        let reach = |on48: bool| zx_assets::map::reach::reach(doc, map, on48).ok().map(|r| r.rooms);
        World {
            names: map.rooms.iter().map(|r| r.name.clone()).collect(),
            at: map.rooms.iter().map(|r| r.at).collect(),
            on48: map.rooms.iter().map(|r| r.on48).collect(),
            exits: exits(false),
            exits48: exits(true),
            reach: reach(false),
            reach48: reach(true),
            start: map.room_index(&map.start.0).unwrap_or(0),
            room_var,
        }
    }

    /// A world given by hand (tests, games without a map document): rooms
    /// and their exits, the same on every machine.
    pub fn simple(names: &[&str], exits: Vec<[Option<usize>; 4]>, room_var: u16) -> World {
        World {
            names: names.iter().map(|s| s.to_string()).collect(),
            at: (0..names.len() as i32).map(|i| (i, 0)).collect(),
            on48: vec![true; names.len()],
            exits48: exits.clone(),
            exits,
            reach: None,
            reach48: None,
            start: 0,
            room_var,
        }
    }

    pub fn len(&self) -> usize {
        self.names.len()
    }

    pub fn is_empty(&self) -> bool {
        self.names.is_empty()
    }

    /// Rooms this machine has.
    pub fn present(&self, model: Model) -> Vec<bool> {
        if model.is_48k_class() { self.on48.clone() } else { vec![true; self.len()] }
    }

    pub fn exits_on(&self, model: Model) -> &[[Option<usize>; 4]] {
        if model.is_48k_class() { &self.exits48 } else { &self.exits }
    }

    pub fn reach_on(&self, model: Model) -> Option<&Vec<bool>> {
        if model.is_48k_class() { self.reach48.as_ref() } else { self.reach.as_ref() }
    }

    /// The rooms with an exit into `room` on this machine.
    pub fn ways_in(&self, model: Model, room: usize) -> Vec<(usize, usize)> {
        let present = self.present(model);
        let mut v = Vec::new();
        for (r, ex) in self.exits_on(model).iter().enumerate() {
            for (d, t) in ex.iter().enumerate() {
                if *t == Some(room) && present[r] && r != room {
                    v.push((r, d));
                }
            }
        }
        v
    }
}

/// Where the Kit keeps what the playtester reads, found from the symbols
/// and (for the telemetry record's pointers) the loaded program.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Kit {
    /// The overrun counter (word): `fr_stats`' pointer, or the base Kit's
    /// `overruns`.
    pub overruns: Option<u16>,
    /// Updates given (word).
    pub updates: Option<u16>,
    /// The scheduler's task table: (address, count, stride).
    pub tasks: Option<(u16, u16, u16)>,
    /// The input mode and the redefinable keys (`in_mode`, `in_keys`).
    pub in_mode: Option<u16>,
    pub in_keys: Option<u16>,
    /// The player's platform body (`pf_body`: x at +1, y at +4, flags
    /// at +10), when the game exposes one as `player` or `pip`.
    pub body: Option<u16>,
    /// The body's flags offset (`PF_FLAGS`).
    pub body_flags: u16,
}

impl Kit {
    /// Look the Kit up in `t`'s symbols; `m` holds the loaded program.
    /// None: not a Kit game.
    pub fn resolve(t: &Target, m: &Machine) -> Option<Kit> {
        let sym = |n: &str| t.sym(n);
        let word = |a: u16| m.peek(a) as u16 | (m.peek(a.wrapping_add(1)) as u16) << 8;
        let mut k = Kit::default();
        // fr_stats (version 1): dw updates, frames, overruns, rate, spare.
        if let Some(s) = sym("fr_stats")
            && m.peek(s) == 1
        {
            let (u, o) = (word(s + 1), word(s + 5));
            if u >= 0x4000 && o >= 0x4000 {
                k.updates = Some(u);
                k.overruns = Some(o);
            }
        }
        if k.overruns.is_none() {
            k.overruns = sym("overruns");
            k.updates = sym("fr_updates");
        }
        if let Some(tab) = sym("FR_TASK_TAB") {
            k.tasks = Some((tab, sym("FR_TASKS").unwrap_or(8), 10));
        }
        k.in_mode = sym("in_mode");
        k.in_keys = sym("in_keys");
        k.body = ["_player", "player", "_pip", "pip"].iter().find_map(|n| sym(n));
        k.body_flags = sym("PF_FLAGS").unwrap_or(10);
        (k.overruns.is_some() || k.in_keys.is_some() || k.tasks.is_some()).then_some(k)
    }
}
