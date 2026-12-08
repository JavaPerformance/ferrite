//! Jump arcs and reachability, with the game's own physics ([`super::phys`],
//! the Kit's pf_step) and its own room changes: the body leaves a room
//! when its centre crosses an edge and comes in at the other side of the
//! room that way (exits as the export resolves them; a closed exit is a
//! wall, as games/rooms does it).
//!
//! The search walks, jumps (held to the top, tapped, from a standstill and
//! with a run-up) and climbs from every standing place it finds, across
//! rooms, and records the places, rooms and items reached. It is a
//! check, not a proof: it tries the moves a player makes, frame by frame.

use std::collections::{HashSet, VecDeque};

use super::phys::{self, Body, Cells, World, DOWN, GROUND, JUMP, LEFT, RIGHT, UP};
use super::{EntClass, MapItem, HAZARD};
use crate::model::Document;

/// A simulated path: the room and the body after each frame.
#[derive(Clone, Debug, Default)]
pub struct Trace {
    pub frames: Vec<(usize, Body)>,
    /// It touched a hazard (the path stops there).
    pub died: bool,
}

impl Trace {
    /// Where it ended standing (room, body), if it did.
    pub fn landed(&self) -> Option<(usize, Body)> {
        self.frames.last().filter(|(_, b)| b.flags & (GROUND | phys::CLIMB) != 0).copied()
    }
}

/// The physics world of a map: every room's cells, exits per machine.
pub struct Sim<'a> {
    pub map: &'a MapItem,
    pub worlds: Vec<Cells>,
    pub on48: bool,
}

impl<'a> Sim<'a> {
    pub fn new(doc: &Document, map: &'a MapItem, on48: bool) -> Result<Sim<'a>, String> {
        let tf = super::export::tile_flags(doc, map)?;
        let worlds = (0..map.rooms.len()).map(|r| super::export::room_world(map, r, &tf)).collect();
        Ok(Sim { map, worlds, on48 })
    }

    /// The body after its centre crossed an edge: the next room (or held
    /// at the edge when the exit is closed).
    pub fn cross(&self, room: usize, b: &mut Body) -> usize {
        let half = (b.w / 2) as i16;
        let hh = (b.h / 2) as i16;
        let top = self.map.top_row() as i16 * 8;
        let height = 192 - top;
        let cx = b.x + half;
        let cy = b.y + hh;
        let (dir, ok) = if cx < 0 {
            (0, true)
        } else if cx >= 256 {
            (1, true)
        } else if cy < top {
            (2, true)
        } else if cy >= 192 {
            (3, true)
        } else {
            (0, false)
        };
        if !ok {
            return room;
        }
        match self.map.exit_target(room, dir, self.on48) {
            Some(t) => {
                match dir {
                    0 => b.x += 256,
                    1 => b.x -= 256,
                    2 => b.y += height,
                    _ => b.y -= height,
                }
                t
            }
            None => {
                match dir {
                    0 => {
                        b.x = -half;
                        b.vx = 0;
                    }
                    1 => {
                        b.x = 255 - half;
                        b.vx = 0;
                    }
                    2 => {
                        b.y = top - hh;
                        b.vy = 0;
                    }
                    _ => {
                        b.y = 191 - hh;
                        b.vy = 0;
                    }
                }
                room
            }
        }
    }

    /// Run `input(frame, body)` from `room`, `b` until it returns None,
    /// or `max` frames, or a hazard.
    pub fn run(&self, mut room: usize, mut b: Body, max: usize, input: &dyn Fn(usize, &Body) -> Option<u8>) -> Trace {
        let mut t = Trace::default();
        for f in 0..max {
            let Some(i) = input(f, &b) else { break };
            phys::step(&mut b, i, &self.map.physics, &self.worlds[room], &[]);
            room = self.cross(room, &mut b);
            t.frames.push((room, b));
            if b.hit & HAZARD != 0 {
                t.died = true;
                break;
            }
        }
        t
    }

    /// A body standing at x, y in room (settled: it falls to the floor).
    pub fn settle(&self, room: usize, x: i16, y: i16) -> Option<(usize, Body)> {
        let p = &self.map.physics;
        let b = Body::new(x, y, p.body_w, p.body_h);
        let t = self.run(room, b, 200, &|_, b| (b.flags & GROUND == 0).then_some(0));
        if t.died {
            return None;
        }
        match t.frames.last() {
            Some((r, b)) if b.flags & GROUND != 0 => Some((*r, *b)),
            None => Some((room, b)),
            _ => None,
        }
    }

    /// The arcs a player can make from a standing body: a held jump and a
    /// hop each way and straight up, from a standstill and with a run-up.
    pub fn arcs(&self, room: usize, b: Body) -> Vec<Trace> {
        let mut out = Vec::new();
        for dir in [RIGHT, LEFT, 0] {
            for hold in [true, false] {
                for run in [false, true] {
                    if run && dir == 0 {
                        continue;
                    }
                    let mut start = b;
                    if run {
                        start.vx = if dir == RIGHT { self.map.physics.walk as i16 } else { -(self.map.physics.walk as i16) };
                    }
                    out.push(self.jump(room, start, dir, hold));
                }
            }
        }
        out
    }

    /// One jump: jump pressed at frame 0 (held to the top or tapped),
    /// `dir` held; until it stands again.
    pub fn jump(&self, room: usize, b: Body, dir: u8, hold: bool) -> Trace {
        let mut b = b;
        b.flags &= !phys::HELD;
        self.run(room, b, 160, &move |f, b| {
            if f > 0 && b.flags & (GROUND | phys::CLIMB) != 0 {
                return None;
            }
            let j = if f == 0 || (hold && b.vy < 0) { JUMP } else { 0 };
            Some(dir | j)
        })
    }
}

/// What the search reached.
#[derive(Clone, Debug, Default)]
pub struct Reach {
    /// Rooms entered.
    pub rooms: Vec<bool>,
    /// Per room, per entity: an item the player touched (None: not an item).
    pub items: Vec<Vec<Option<bool>>>,
    /// Standing places found (room, x, y).
    pub places: Vec<(usize, i16, i16)>,
    /// Exits used (room, direction).
    pub exits: HashSet<(usize, usize)>,
}

impl Reach {
    pub fn all_rooms(&self, map: &MapItem, on48: bool) -> bool {
        self.rooms.iter().zip(&map.rooms).all(|(r, room)| *r || (on48 && !room.on48))
    }
    /// Items not reached: (room, entity).
    pub fn missed_items(&self) -> Vec<(usize, usize)> {
        let mut v = Vec::new();
        for (r, its) in self.items.iter().enumerate() {
            for (e, i) in its.iter().enumerate() {
                if *i == Some(false) {
                    v.push((r, e));
                }
            }
        }
        v
    }
    /// A sentence for people and the AI.
    pub fn summary(&self, map: &MapItem, on48: bool) -> String {
        let want: Vec<usize> = (0..map.rooms.len()).filter(|&r| !on48 || map.rooms[r].on48).collect();
        let got = want.iter().filter(|&&r| self.rooms[r]).count();
        let items: Vec<bool> = want.iter().flat_map(|&r| self.items[r].iter().flatten().copied()).collect();
        let missed: Vec<String> = want.iter().filter(|&&r| !self.rooms[r]).map(|&r| map.rooms[r].name.clone()).collect();
        let mut s = format!(
            "{}: {got} of {} rooms reached, {} of {} items",
            if on48 { "48K" } else { "128K" },
            want.len(),
            items.iter().filter(|x| **x).count(),
            items.len()
        );
        if !missed.is_empty() {
            s += &format!("; not reached: {}", missed.join(", "));
        }
        for (r, e) in self.missed_items() {
            if want.contains(&r) {
                let en = &map.rooms[r].ents[e];
                s += &format!("; {} at {},{} in {} out of reach", en.kind, en.x, en.y, map.rooms[r].name);
            }
        }
        s
    }
}

/// Search the map from its start (on a 48K: its rooms only).
pub fn reach(doc: &Document, map: &MapItem, on48: bool) -> Result<Reach, String> {
    let sim = Sim::new(doc, map, on48)?;
    let n = map.rooms.len();
    let mut out = Reach {
        rooms: vec![false; n],
        items: map
            .rooms
            .iter()
            .map(|r| r.ents.iter().map(|e| map.etype(&e.kind).is_some_and(|t| t.class == EntClass::Item).then_some(false)).collect())
            .collect(),
        ..Default::default()
    };
    let start = map.room_index(&map.start.0).ok_or("no start room")?;
    let Some(first) = sim.settle(start, map.start.1 as i16, map.start.2 as i16) else {
        return Ok(out);
    };
    let mut seen: HashSet<(usize, i16, i16, bool)> = HashSet::new();
    let mut queue = VecDeque::new();
    let key = |r: usize, b: &Body| (r, b.x >> 1, b.y, b.flags & phys::CLIMB != 0);
    seen.insert(key(first.0, &first.1));
    queue.push_back(first);
    let mut budget = 40_000usize;
    while let Some((room, b)) = queue.pop_front() {
        budget = budget.saturating_sub(1);
        if budget == 0 {
            break;
        }
        out.rooms[room] = true;
        out.places.push((room, b.x, b.y));
        touch(map, &mut out, room, &b);
        let mut traces = Vec::new();
        if b.flags & phys::CLIMB != 0 {
            // 16 pixels up or down the ladder (a place every 16: jumps
            // off it at every height), on through a room edge (crossing
            // the bottom one lets go of the ladder for a moment: held
            // down, it grabs the ladder below again).
            for i in [UP, DOWN] {
                traces.push(sim.run(room, b, 120, &move |f, bb| {
                    let climbing = bb.flags & phys::CLIMB != 0;
                    let airborne = bb.flags & (phys::CLIMB | GROUND) == 0;
                    (f == 0 || (climbing && f < 16) || airborne).then_some(i)
                }));
            }
            for d in [RIGHT, LEFT] {
                traces.push(sim.jump(room, b, d, true));
            }
        } else {
            traces.extend(sim.arcs(room, b));
            for d in [RIGHT, LEFT] {
                // Walk 8 px (a standing place each), or off the edge.
                let x0 = b.x;
                traces.push(sim.run(room, b, 90, &move |f, bb| {
                    let gone = (bb.x - x0).abs() >= 8 && bb.flags & GROUND != 0;
                    (f == 0 || !gone).then_some(d)
                }));
            }
            for i in [UP, DOWN] {
                traces.push(sim.run(room, b, 2, &move |_, _| Some(i)));
            }
        }
        for t in traces {
            let mut last_room = room;
            for (r, fb) in &t.frames {
                if *r != last_room {
                    let dir = if fb.x > 128 && last_room != *r { 0 } else { 1 };
                    out.exits.insert((last_room, dir));
                    out.rooms[*r] = true;
                    last_room = *r;
                }
                touch(map, &mut out, *r, fb);
            }
            if t.died {
                continue;
            }
            if let Some((r, nb)) = t.landed() {
                let mut nb = nb;
                nb.vx = 0;
                nb.vy = 0;
                nb.xf = 0;
                nb.flags &= GROUND | phys::CLIMB;
                if seen.insert(key(r, &nb)) {
                    queue.push_back((r, nb));
                }
            }
        }
    }
    Ok(out)
}

/// Items the body overlaps (an item is 8 x 8 at its position).
fn touch(map: &MapItem, out: &mut Reach, room: usize, b: &Body) {
    for (i, e) in map.rooms[room].ents.iter().enumerate() {
        if out.items[room][i] == Some(false) {
            let (ex, ey) = (e.x as i16, e.y as i16);
            if b.x < ex + 8 && b.x + b.w as i16 > ex && b.y < ey + 8 && b.y + b.h as i16 > ey {
                out.items[room][i] = Some(true);
            }
        }
    }
}

/// The world at room `r`, for drawing arcs over the editor.
pub fn world(doc: &Document, map: &MapItem, r: usize) -> Result<Cells, String> {
    let tf = super::export::tile_flags(doc, map)?;
    Ok(super::export::room_world(map, r, &tf))
}

/// Does the body touch a hazard anywhere on this trace?
pub fn hazardous(w: &Cells, b: &Body) -> bool {
    w.at(b.x + (b.w / 2) as i16, b.y + (b.h / 2) as i16) & HAZARD != 0
}
