//! The Game Kit's platform physics (games/kit/plat.asm, pf_step) in
//! Rust, step for step and with the same 8- and 16-bit arithmetic, so the
//! map studio's jump arcs and reachability are the game's own. The Kit's
//! tests (ferrite-games tests/tile_maps.rs) run both on the same rooms and
//! inputs and compare every frame.

use super::{LADDER, PLATFORM, Physics, SLOPE_L, SLOPE_R, SOLID};

/// Body flags (plat.asm's PF_GROUND ...).
pub const GROUND: u8 = 1;
pub const CLIMB: u8 = 2;
pub const HELD: u8 = 4;
pub const WALL: u8 = 8;
pub const HEAD: u8 = 16;
pub const JUMPED: u8 = 32;
pub const LANDED: u8 = 64;
/// Input bits (read_input's): IN_RIGHT, IN_LEFT, IN_DOWN, IN_UP, IN_FIRE.
pub const RIGHT: u8 = 1;
pub const LEFT: u8 = 2;
pub const DOWN: u8 = 4;
pub const UP: u8 = 8;
pub const JUMP: u8 = 16;
/// Px of floor the wall test leaves to the feet on the ground.
pub const STEP: u8 = 4;

/// pf_body.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Body {
    pub xf: u8,
    pub x: i16,
    pub yf: u8,
    pub y: i16,
    pub vx: i16,
    pub vy: i16,
    pub flags: u8,
    pub coyote: u8,
    pub ride: u8,
    pub w: u8,
    pub h: u8,
    pub hit: u8,
}

impl Body {
    pub fn new(x: i16, y: i16, w: u8, h: u8) -> Body {
        Body { x, y, w, h, ..Default::default() }
    }
    /// pf_body's 16 bytes.
    pub fn bytes(&self) -> [u8; 16] {
        let x = self.x.to_le_bytes();
        let y = self.y.to_le_bytes();
        let vx = self.vx.to_le_bytes();
        let vy = self.vy.to_le_bytes();
        [self.xf, x[0], x[1], self.yf, y[0], y[1], vx[0], vx[1], vy[0], vy[1], self.flags, self.coyote, self.ride, self.w, self.h, self.hit]
    }
    pub fn from_bytes(b: &[u8]) -> Body {
        Body {
            xf: b[0],
            x: i16::from_le_bytes([b[1], b[2]]),
            yf: b[3],
            y: i16::from_le_bytes([b[4], b[5]]),
            vx: i16::from_le_bytes([b[6], b[7]]),
            vy: i16::from_le_bytes([b[8], b[9]]),
            flags: b[10],
            coyote: b[11],
            ride: b[12],
            w: b[13],
            h: b[14],
            hit: b[15],
        }
    }
    pub fn on_ground(&self) -> bool {
        self.flags & GROUND != 0
    }
}

/// pf_plat.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Plat {
    pub x: u8,
    pub y: u8,
    pub w: u8,
    pub dx: i8,
    pub dy: i8,
    pub lo: u8,
    pub hi: u8,
    pub rate: u8,
    pub time: u8,
    pub moved: u8,
}

impl Plat {
    pub fn bytes(&self) -> [u8; 10] {
        [self.x, self.y, self.w, self.dx as u8, self.dy as u8, self.lo, self.hi, self.rate, self.time, self.moved]
    }
    pub fn from_bytes(b: &[u8]) -> Plat {
        Plat { x: b[0], y: b[1], w: b[2], dx: b[3] as i8, dy: b[4] as i8, lo: b[5], hi: b[6], rate: b[7], time: b[8], moved: b[9] }
    }
}

/// The tiles the body moves through: map.asm's map_at, the flags of the
/// tile at a pixel; off the map, the nearest edge cell's (floors, walls
/// and ladders go on past the edge, openings stay open).
pub trait World {
    fn at(&self, x: i16, y: i16) -> u8;
}

/// A room's tile flags as map_at sees them: 32 x 24 cells of flags and
/// the first map row.
#[derive(Clone)]
pub struct Cells {
    pub flags: Vec<u8>,
    pub top_row: usize,
}

impl World for Cells {
    fn at(&self, x: i16, y: i16) -> u8 {
        let x = x.clamp(0, 255) as usize;
        let y = y.clamp(self.top_row as i16 * 8, 191) as usize;
        self.flags[(y / 8) * 32 + x / 8]
    }
}

fn sense(b: &Body, w: &dyn World, dx: u8, dy: u8) -> u8 {
    w.at(b.x.wrapping_add(dx as i16), b.y.wrapping_add(dy as i16))
}

fn yh(b: &Body) -> i16 {
    b.y.wrapping_add(b.h as i16)
}

fn feet(b: &mut Body, f: i16) {
    b.y = f.wrapping_sub(b.h as i16);
    b.yf = 0;
}

/// pf_min / pf_max: the sign of the 16-bit difference.
fn min16(a: i16, b: i16) -> i16 {
    if a.wrapping_sub(b) < 0 { a } else { b }
}
fn max16(a: i16, b: i16) -> i16 {
    if a.wrapping_sub(b) >= 0 { a } else { b }
}

/// 24-bit position + 8.8 velocity (sign-extended).
fn advance(f: &mut u8, p: &mut i16, v: i16) {
    let pos = ((*p as u16 as u32) << 8 | *f as u32).wrapping_add(v as i32 as u32) & 0xFF_FFFF;
    *f = pos as u8;
    *p = (pos >> 8) as u16 as i16;
}

/// pf_plats_move: one frame of the moving platforms.
pub fn plats_move(plats: &mut [Plat]) {
    for p in plats {
        p.moved = 0;
        p.time = p.time.wrapping_sub(1);
        if p.time != 0 {
            continue;
        }
        p.time = p.rate;
        p.moved = 1;
        if p.dx != 0 {
            let a = (p.dx as u8).wrapping_add(p.x);
            if a < p.lo || a > p.hi {
                p.dx = p.dx.wrapping_neg();
                p.x = (p.dx as u8).wrapping_add(p.x);
            } else {
                p.x = a;
            }
        } else {
            let a = (p.dy as u8).wrapping_add(p.y);
            if a < p.lo || a > p.hi {
                p.dy = p.dy.wrapping_neg();
                p.y = (p.dy as u8).wrapping_add(p.y);
            } else {
                p.y = a;
            }
        }
    }
}

/// pf_step: one frame of body `b` with `input`.
pub fn step(b: &mut Body, input: u8, p: &Physics, w: &dyn World, plats: &[Plat]) {
    let mut newp = input & JUMP;
    if b.flags & HELD != 0 {
        newp = 0;
    }
    let mut f = b.flags & (GROUND | CLIMB);
    if input & JUMP != 0 {
        f |= HELD;
    }
    b.flags = f;
    let mut land = false;
    let half = b.w >> 1;
    if b.ride != 0 {
        carry(b, plats);
    }
    // Ladders.
    let mut climbing = b.flags & CLIMB != 0;
    if !climbing {
        let grab = (input & UP != 0 && sense(b, w, half, b.h.wrapping_sub(1)) & LADDER != 0)
            || (input & DOWN != 0 && sense(b, w, half, b.h) & LADDER != 0);
        if grab {
            let cx = b.x.wrapping_add(half as i16);
            let cx = (cx & !0xFF) | ((cx & 0xF8) | 4);
            b.x = cx.wrapping_sub(half as i16);
            b.xf = 0;
            b.yf = 0;
            b.vx = 0;
            b.vy = 0;
            b.ride = 0;
            b.flags = (b.flags & !GROUND) | CLIMB;
            climbing = true;
        }
    }
    let mut jump_now = false;
    if climbing {
        if newp != 0 {
            b.flags &= !CLIMB;
            jump_now = true;
        } else {
            if input & UP != 0 {
                b.y = b.y.wrapping_sub(p.climb as i16);
                if sense(b, w, half, b.h.wrapping_sub(1)) & LADDER == 0 {
                    let mut hl = yh(b).wrapping_sub(1);
                    hl |= 7;
                    feet(b, hl.wrapping_add(1));
                    b.flags = (b.flags & !CLIMB) | GROUND;
                    b.coyote = p.coyote;
                }
            } else if input & DOWN != 0 {
                b.y = b.y.wrapping_add(p.climb as i16);
                let a = sense(b, w, half, b.h.wrapping_sub(1));
                if a & SOLID != 0 {
                    let hl = yh(b).wrapping_sub(1) & !7;
                    feet(b, hl);
                    b.flags = (b.flags & !CLIMB) | GROUND;
                    b.coyote = p.coyote;
                } else if a & LADDER == 0 {
                    b.flags &= !CLIMB;
                }
            }
            hits(b, w, half);
            return;
        }
    }
    if !jump_now {
        // Walking.
        let mut hl = b.vx;
        if input & RIGHT != 0 {
            hl = hl.wrapping_add(p.accel as i16);
            hl = min16(hl, p.walk as i16);
        } else if input & LEFT != 0 {
            hl = hl.wrapping_sub(p.accel as i16);
            hl = max16(hl, (p.walk as i16).wrapping_neg());
        } else {
            let d = p.decel as u16;
            let u = hl as u16;
            if u & 0x8000 != 0 {
                let (r, c) = u.overflowing_add(d);
                hl = if c { 0 } else { r as i16 };
            } else if u != 0 {
                let (r, c) = u.overflowing_sub(d);
                hl = if c { 0 } else { r as i16 };
            }
        }
        b.vx = hl;
        if newp != 0 && (b.flags & GROUND != 0 || b.coyote != 0) {
            jump_now = true;
        }
    }
    if jump_now {
        b.vy = (p.jump as i16).wrapping_neg();
        b.coyote = 0;
        b.ride = 0;
        b.flags = (b.flags & !GROUND) | JUMPED;
    }
    // Gravity.
    let g = if b.vy < 0 && input & JUMP != 0 { p.ghold } else { p.grav };
    b.vy = min16(b.vy.wrapping_add(g as i16), p.fall as i16);
    // x.
    advance(&mut b.xf, &mut b.x, b.vx);
    let wall_x = if b.vx < 0 {
        wall(b, w, 0).then(|| (b.x | 7).wrapping_add(1))
    } else if b.vx != 0 {
        wall(b, w, b.w.wrapping_sub(1)).then(|| (b.x.wrapping_add(b.w as i16).wrapping_sub(1) & !7).wrapping_sub(b.w as i16))
    } else {
        None
    };
    if let Some(x) = wall_x {
        b.x = x;
        b.xf = 0;
        b.vx = 0;
        b.flags |= WALL;
    }
    // y.
    let ofy = yh(b);
    advance(&mut b.yf, &mut b.y, b.vy);
    let mut air = false;
    if b.vy < 0 {
        let a = sense(b, w, 1, 0) | sense(b, w, b.w.wrapping_sub(2), 0);
        if a & SOLID != 0 {
            b.y = (b.y | 7).wrapping_add(1);
            b.yf = 0;
            b.vy = 0;
            b.flags |= HEAD;
        }
        air = true;
    } else {
        b.ride = 0;
        if !slope(b, w, half, &mut land) {
            foot(b, w, 1, ofy, &mut land);
            foot(b, w, b.w.wrapping_sub(2), ofy, &mut land);
            if !land {
                onplat(b, plats, ofy, &mut land);
            }
        }
        if !land {
            air = true;
        }
    }
    if air {
        b.flags &= !GROUND;
        b.ride = 0;
        if b.coyote != 0 {
            b.coyote -= 1;
        }
    } else {
        if b.flags & GROUND == 0 {
            b.flags |= LANDED;
        }
        b.flags |= GROUND;
        b.vy = 0;
        b.yf = 0;
        b.coyote = p.coyote;
    }
    hits(b, w, half);
}

fn hits(b: &mut Body, w: &dyn World, half: u8) {
    b.hit = sense(b, w, half, 0) | sense(b, w, half, b.h >> 1) | sense(b, w, half, b.h.wrapping_sub(1));
}

fn carry(b: &mut Body, plats: &[Plat]) {
    let Some(p) = plats.get(b.ride as usize - 1) else { return };
    if p.moved == 0 {
        return;
    }
    b.x = b.x.wrapping_add(p.dx as i16);
    b.y = b.y.wrapping_add(p.dy as i16);
}

fn wall(b: &Body, w: &dyn World, dx: u8) -> bool {
    let mut bot = b.h.wrapping_sub(1);
    if b.flags & GROUND != 0 {
        bot = bot.wrapping_sub(STEP);
    }
    let mut c: u8 = 0;
    loop {
        if sense(b, w, dx, c) & SOLID != 0 {
            return true;
        }
        if bot == c {
            return false;
        }
        c = c.wrapping_add(8);
        if bot < c {
            c = bot;
        }
    }
}

/// pf_slope: true if a slope decided (land set if it landed).
fn slope(b: &mut Body, w: &dyn World, half: u8, land: &mut bool) -> bool {
    let mut c = b.h.wrapping_sub(1);
    let mut a = sense(b, w, half, c) & (SLOPE_R | SLOPE_L);
    if a == 0 {
        c = c.wrapping_add(1);
        a = sense(b, w, half, c) & (SLOPE_R | SLOPE_L);
        if a == 0 {
            return false;
        }
    }
    let top = (b.y as u8).wrapping_add(c) & 0xF8;
    let mut lx = half.wrapping_add(b.x as u8) & 7;
    if a & SLOPE_R != 0 {
        lx = !lx & 7;
    }
    let surface = lx.wrapping_add(top);
    let diff = (b.y as u8).wrapping_add(b.h).wrapping_sub(surface);
    let on = diff & 0x80 == 0 || (b.flags & GROUND != 0 && diff >= 0u8.wrapping_sub(STEP));
    if on {
        b.y = b.y.wrapping_sub(diff as i8 as i16);
        b.yf = 0;
        *land = true;
    }
    true
}

/// pf_foot.
fn foot(b: &mut Body, w: &dyn World, dx: u8, ofy: i16, land: &mut bool) {
    let c = sense(b, w, dx, b.h.wrapping_sub(1));
    if c & (SOLID | PLATFORM) != 0 {
        let top = yh(b).wrapping_sub(1) & !7;
        let crossed = (c & SOLID != 0 && b.flags & GROUND != 0) || ofy.wrapping_sub(top) <= 0;
        if crossed {
            feet(b, top);
            *land = true;
            return;
        }
    }
    if (b.y as u8).wrapping_add(b.h) & 7 != 0 {
        return;
    }
    if sense(b, w, dx, b.h) & (SOLID | PLATFORM) == 0 {
        return;
    }
    *land = true;
    b.yf = 0;
}

/// pf_onplat.
fn onplat(b: &mut Body, plats: &[Plat], ofy: i16, land: &mut bool) {
    for (i, p) in plats.iter().enumerate() {
        let right = p.x as i16 + p.w as i16;
        if b.x.wrapping_sub(right) >= 0 {
            continue;
        }
        let d = b.x.wrapping_add(b.w as i16).wrapping_sub(p.x as i16);
        if d <= 0 {
            continue;
        }
        let o = ofy.wrapping_sub(p.y as i16);
        if o > 0 {
            continue;
        }
        if yh(b).wrapping_sub(p.y as i16) < 0 {
            continue;
        }
        feet(b, p.y as i16);
        *land = true;
        b.ride = i as u8 + 1;
        return;
    }
}

/// Where a body goes for an input sequence: its states after each frame.
pub fn simulate(start: Body, inputs: impl IntoIterator<Item = u8>, p: &Physics, w: &dyn World) -> Vec<Body> {
    let mut b = start;
    inputs
        .into_iter()
        .map(|i| {
            step(&mut b, i, p, w, &[]);
            b
        })
        .collect()
}

/// The highest jump (px, holding jump) and the shortest hop (a tap), with
/// these constants: from the free-flight arithmetic alone.
pub fn jump_heights(p: &Physics) -> (i32, i32) {
    let peak = |hold: bool| {
        let (mut y, mut yf, mut vy) = (0i16, 0u8, (p.jump as i16).wrapping_neg());
        let mut top = 0i16;
        for _ in 0..400 {
            let g = if vy < 0 && hold { p.ghold } else { p.grav };
            vy = min16(vy.wrapping_add(g as i16), p.fall as i16);
            advance(&mut yf, &mut y, vy);
            top = top.min(y);
            if vy > 0 {
                break;
            }
        }
        -top as i32
    };
    (peak(true), peak(false))
}
