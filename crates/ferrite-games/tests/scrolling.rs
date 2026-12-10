//! Kit's modules (games/kit scroll, stamp, camera, script) on the flat
//! Z80 (ferrite_games::scrolling), each against a Rust model: every scroll
//! layer kind drawn at positions on a random walk (steps, jumps, the
//! map's wrap) and compared pixel by pixel with the picture it must show;
//! the camera's follow, dead zone, look-ahead and wrap; the bullet
//! patterns' angles and speeds and the scripts' steps. The declared
//! costs are checked against the T-states measured. The machines (48K
//! and 128K: the turbo guard, the beam race, the flip) are in
//! scrolling_window.rs.

use std::collections::BTreeMap;

use ferrite_games::kit_support::{Cpu, Rng};
use ferrite_games::{games_dir, scrolling};
use zxc_contract::Contract;

fn contracts() -> BTreeMap<String, Contract> {
    let mut all = BTreeMap::new();
    for f in scrolling::SCROLLING_MODULES {
        let text = std::fs::read_to_string(games_dir().join("kit").join(f)).unwrap();
        let d = zxc_contract::parse_source(&text);
        assert!(d.errors.is_empty(), "{f}: {:?}", d.errors);
        for c in d.contracts {
            all.insert(c.name.clone(), c);
        }
    }
    all
}

/// A K6 program on the flat Z80, the Kit's variables as kit_init leaves
/// them on a 48K (screen 0, no double buffer), every scroll layer off,
/// glyph planes of random bytes at GLY.
fn started(seed: u64) -> Cpu {
    let mut c = scrolling::cpu("", "start: ret\n");
    let kv = c.sym("KIT_VARS");
    c.poke(kv + 13, 0x40); // scr_hi
    for i in 0..4 {
        c.poke(scrolling::SCL_TAB + i * 32 + 5, 0x80);
    }
    let clip = c.sym("scl_clip");
    for (i, v) in [0u8, 32, 0, 192].iter().enumerate() {
        c.poke(clip + i as u16, *v);
    }
    let mut r = Rng(seed);
    for i in 0..2048u16 {
        c.poke(scrolling::GLY + i, r.next_u64() as u8);
    }
    c
}

fn line_addr(y: usize) -> u16 {
    (0x4000 | ((y & 0xC0) << 5) | ((y & 7) << 8) | ((y & 0x38) << 2)) as u16
}

/// A layer definition (struct scl_def).
#[derive(Clone, Copy, Debug)]
struct Def {
    top: u8,
    lines: u8,
    col: u8,
    cols: u8,
    shift: u8,
    flags: u8,
    ring: u16,
    map: u16,
    width: u16,
    mask: u8,
}

const FINE: u8 = 1;
const WIDE: u8 = 2;
const MAP: u8 = 4;
const VERT: u8 = 8;

impl Def {
    fn bytes(&self) -> [u8; 16] {
        let mut b = [0u8; 16];
        b[0] = self.top;
        b[1] = self.lines;
        b[2] = self.col;
        b[3] = self.cols;
        b[4] = self.shift;
        b[5] = self.flags;
        b[6..8].copy_from_slice(&self.ring.to_le_bytes());
        b[8..10].copy_from_slice(&self.map.to_le_bytes());
        b[10..12].copy_from_slice(&self.width.to_le_bytes());
        b[12..14].copy_from_slice(&scrolling::GLY.to_le_bytes());
        b[14] = self.mask;
        b
    }

    /// The pixel the layer shows at screen line `top + k`, bit `px` of
    /// its window, at camera `cam` (x or y).
    fn want(&self, c: &Cpu, cam: u16, k: usize, px: usize) -> u8 {
        let glyph = |tile: u8, line: usize| c.peek(scrolling::GLY + (line * 256) as u16 + tile as u16);
        let pos = if self.shift >= 16 { 0 } else { (cam >> self.shift) as usize };
        if self.flags & VERT != 0 {
            let w = self.width as usize;
            let y = if self.flags & MAP != 0 { (pos % (w * 8) + k) % (w * 8) } else { (pos + k) & self.mask as usize };
            let tile = c.peek(self.map + ((y >> 3) * 32 + self.col as usize + (px >> 3)) as u16);
            (glyph(tile, y & 7) >> (7 - (px & 7))) & 1
        } else {
            let w = self.width as usize;
            let pos = if self.flags & MAP != 0 { pos % (w * 8) } else { pos };
            let step = if self.flags & FINE != 0 { pos & !1 } else { pos & !7 };
            let x = step + px;
            let col = if self.flags & MAP != 0 { (x >> 3) % w } else { (x >> 3) & 31 };
            let tile = c.peek(self.map + ((k >> 3) * w + col) as u16);
            (glyph(tile, k & 7) >> (7 - (x & 7))) & 1
        }
    }

    /// The first wrong line ("" if none).
    fn check(&self, c: &Cpu, cam: u16) -> Option<String> {
        for k in 0..self.lines as usize {
            let at = line_addr(self.top as usize + k) + self.col as u16;
            for j in 0..self.cols as usize {
                let got = c.peek(at + j as u16);
                let want = (0..8).fold(0u8, |a, b| a << 1 | self.want(c, cam, k, j * 8 + b));
                if got != want {
                    return Some(format!("line {k} byte {j}: {got:08b}, want {want:08b} (cam {cam})"));
                }
            }
        }
        None
    }
}

fn set_layer(c: &mut Cpu, n: u8, d: &Def) -> u64 {
    let at = scrolling::MAPS + 0x900 + n as u16 * 16;
    for (i, b) in d.bytes().iter().enumerate() {
        c.poke(at + i as u16, *b);
    }
    c.set_a(n);
    c.cpu.hl = at;
    let t = c.call_sym("scl_layer");
    t
}

fn draw(c: &mut Cpu, x: u16, y: u16) -> u64 {
    c.cpu.hl = x;
    c.cpu.de = y;
    c.call_sym("scl_move");
    c.call_sym("scl_draw")
}

/// A random walk of positions: steps of -9..9, now and then a jump.
fn walk(r: &mut Rng, n: usize, start: u16) -> Vec<u16> {
    let mut x = start as i32;
    (0..n)
        .map(|i| {
            if i % 37 == 36 {
                x += (r.next_u64() % 4000) as i32;
            } else {
                x += (r.next_u64() % 19) as i32 - 9;
            }
            x = x.rem_euclid(65536);
            x as u16
        })
        .collect()
}

fn fill_map(c: &mut Cpu, r: &mut Rng, at: u16, n: usize) {
    for i in 0..n {
        c.poke(at + i as u16, (r.next_u64() % 256) as u8);
    }
}

/// Every horizontal and vertical kind, alone, drawn along a walk and
/// compared with the model after every scl_draw.
#[test]
fn scroll_layers_show_the_picture() {
    let kinds: Vec<(&str, Def, usize)> = vec![
        ("char pattern", Def { top: 8, lines: 16, col: 3, cols: 20, shift: 0, flags: 0, ring: scrolling::RING, map: scrolling::MAPS, width: 32, mask: 0 }, 64),
        ("fine pattern", Def { top: 40, lines: 16, col: 0, cols: 32, shift: 1, flags: FINE, ring: scrolling::RING, map: scrolling::MAPS, width: 32, mask: 0 }, 64),
        ("fine wide", Def { top: 160, lines: 32, col: 0, cols: 32, shift: 2, flags: FINE | WIDE, ring: scrolling::RING, map: scrolling::MAPS, width: 32, mask: 0 }, 128),
        ("fine window", Def { top: 37, lines: 24, col: 5, cols: 22, shift: 0, flags: FINE, ring: scrolling::RING, map: scrolling::MAPS, width: 32, mask: 0 }, 96),
        ("char map", Def { top: 16, lines: 16, col: 4, cols: 24, shift: 0, flags: MAP, ring: scrolling::RING, map: scrolling::MAPS, width: 37, mask: 0 }, 74),
        ("fine map", Def { top: 64, lines: 24, col: 2, cols: 28, shift: 0, flags: MAP | FINE, ring: scrolling::RING, map: scrolling::MAPS, width: 41, mask: 0 }, 123),
        ("fine map wide", Def { top: 100, lines: 16, col: 1, cols: 31, shift: 1, flags: MAP | FINE | WIDE, ring: scrolling::RING, map: scrolling::MAPS, width: 300, mask: 0 }, 600),
        ("fine map wide, 32 columns", Def { top: 160, lines: 24, col: 0, cols: 32, shift: 0, flags: MAP | FINE | WIDE, ring: scrolling::RING, map: scrolling::MAPS, width: 120, mask: 0 }, 360),
        ("vertical pattern", Def { top: 20, lines: 100, col: 6, cols: 20, shift: 0, flags: VERT, ring: scrolling::RING, map: scrolling::MAPS, width: 0, mask: 63 }, 256),
        ("vertical map", Def { top: 32, lines: 128, col: 4, cols: 24, shift: 0, flags: VERT | MAP, ring: scrolling::RING, map: scrolling::MAPS, width: 50, mask: 255 }, 1600),
    ];
    let all = contracts();
    let mut r = Rng(0x6B6);
    let mut report = String::new();
    let mut bad = Vec::new();
    for (name, d, map_bytes) in kinds {
        let mut c = started(r.next_u64());
        fill_map(&mut c, &mut r, scrolling::MAPS, map_bytes);
        let t = set_layer(&mut c, 1, &d);
        let mut costs = Vec::new();
        let mut skipped = Vec::new();
        let start = (r.next_u64() % 1000) as u16;
        for (i, p) in walk(&mut r, 300, start).into_iter().enumerate() {
            let (x, y) = if d.flags & VERT != 0 { (0, p) } else { (p, 0) };
            let before: Vec<u8> = (0..4).map(|k| c.peek(scrolling::SCL_TAB + 32 + 18 + k)).collect();
            let t = draw(&mut c, x, y);
            if let Some(e) = d.check(&c, p) {
                panic!("{name}: update {i}: {e}");
            }
            let after: Vec<u8> = (0..4).map(|k| c.peek(scrolling::SCL_TAB + 32 + 18 + k)).collect();
            if before == after { skipped.push(t) } else { costs.push(t) }
        }
        costs.sort();
        skipped.sort();
        let bytes = d.lines as u64 * d.cols as u64;
        report += &format!(
            "{name:<18} {:>3}x{:<3} layer set {t:>7} T; draw {:>6}..{:>6} (median {:>6}, {:>4.1} T/byte); skipped {:?}\n",
            d.cols,
            d.lines,
            costs[0],
            costs[costs.len() - 1],
            costs[costs.len() / 2],
            costs[costs.len() / 2] as f64 / bytes as f64,
            skipped.first()
        );
        // without new map columns, the declared cost holds
        if d.flags & MAP == 0 {
            let cost = all["scl_draw"].cost.clone().unwrap();
            let count = |item: &str| match item {
                "byte" => bytes,
                "line" => d.lines as u64,
                "layer" => 1,
                _ => 1,
            };
            for t in [costs[0], costs[costs.len() - 1]] {
                if !cost.holds(t, &count) {
                    bad.push(format!("{name}: scl_draw {t} T, declared {cost}"));
                }
            }
        }
    }
    eprintln!("{report}");
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// scl_move, scl_dirty, scl_view: their declared costs; scl_dirty makes
/// a layer drawn again where it was skipped.
#[test]
fn scroll_small_routines() {
    let all = contracts();
    let mut c = started(7);
    let mut r = Rng(9);
    fill_map(&mut c, &mut r, scrolling::MAPS, 64);
    let d = Def { top: 8, lines: 16, col: 0, cols: 32, shift: 0, flags: 0, ring: scrolling::RING, map: scrolling::MAPS, width: 32, mask: 0 };
    set_layer(&mut c, 2, &d);
    draw(&mut c, 40, 0);
    let skipped = draw(&mut c, 41, 0);
    c.set_a(2);
    let t = c.call_sym("scl_dirty");
    assert!(all["scl_dirty"].cost.as_ref().unwrap().holds(t, &|_| 1), "scl_dirty {t}");
    let again = draw(&mut c, 41, 0);
    assert!(skipped < 1000 && again > 10000, "{skipped} {again}");
    c.cpu.hl = 1;
    c.cpu.de = 2;
    let t = c.call_sym("scl_move");
    assert!(all["scl_move"].cost.as_ref().unwrap().holds(t, &|_| 1), "scl_move {t}");
    c.set_a(1);
    c.cpu.de = 30;
    c.cpu.bc = 190 << 8 | 150;
    let t = c.call_sym("scl_view");
    assert!(all["scl_view"].cost.as_ref().unwrap().holds(t, &|_| 1), "scl_view {t}");
    let clip = c.sym("scl_clip");
    assert_eq!((0..4).map(|i| c.peek(clip + i)).collect::<Vec<_>>(), vec![1, 30, 150, 190]);
}

// ---------------------------------------------------------------- camera

/// The camera in Rust, as camera.asm works it out.
#[derive(Clone, Debug)]
struct Cam {
    ww: i32,
    wh: i32,
    vh: i32,
    dz: [i32; 4],
    look: i32,
    rate: i32,
    x: i32,
    y: i32,
    la: i32,
}

impl Cam {
    fn near(&self, d: i32) -> i32 {
        if self.ww == 0 {
            d
        } else if d >= self.ww / 2 {
            d - self.ww
        } else if d < -self.ww / 2 {
            d + self.ww
        } else {
            d
        }
    }
    fn wrap(&self, x: i32) -> i32 {
        if self.ww == 0 {
            x
        } else if x < 0 {
            x + self.ww
        } else if x >= self.ww {
            x - self.ww
        } else {
            x
        }
    }
    fn clamp(&self, y: i32) -> i32 {
        if self.wh == 0 {
            y
        } else if y < 0 {
            0
        } else {
            y.min(self.wh - self.vh)
        }
    }
    fn dz(v: i32, lo: i32, hi: i32) -> i32 {
        if v < lo {
            v - lo
        } else if v > hi {
            v - hi
        } else {
            0
        }
    }
    fn follow(&mut self, tx: i32, ty: i32, facing: i8) {
        let goal = match facing {
            0 => self.la,
            f if f > 0 => self.look,
            _ => -self.look,
        };
        self.la += (goal - self.la).clamp(-self.rate, self.rate);
        let sx = self.near(tx + self.la - self.x);
        self.x = self.wrap(self.x + Cam::dz(sx, self.dz[0], self.dz[1]));
        let sy = ty - self.y;
        self.y = self.clamp(self.y + Cam::dz(sy, self.dz[2], self.dz[3]));
    }
}

fn i16_at(c: &Cpu, n: &str) -> i32 {
    c.word(c.sym(n)) as i16 as i32
}

fn cam_started(def: &[u8; 14]) -> Cpu {
    let mut c = started(3);
    let at = scrolling::MAPS;
    for (i, b) in def.iter().enumerate() {
        c.poke(at + i as u16, *b);
    }
    c.cpu.hl = at;
    c.call_sym("cam_init");
    c
}

#[test]
fn camera_follows_like_the_model() {
    let all = contracts();
    // a 2048-pixel wrapping world, 400 high; the view 256 x 128 at line
    // 24; dead zone x 96-160, y 40-80; look-ahead 48 at 3 a frame
    let def: [u8; 14] = [0x00, 0x08, 0x90, 0x01, 0, 24, 0, 128, 96, 160, 40, 80, 48, 3];
    let mut c = cam_started(&def);
    let mut m = Cam { ww: 2048, wh: 400, vh: 128, dz: [96, 160, 40, 80], look: 48, rate: 3, x: 0, y: 0, la: 0 };
    let mut r = Rng(0xCA3);
    let (mut tx, mut ty, mut vx, mut vy) = (100i32, 100i32, 0i32, 0i32);
    let mut costs = Vec::new();
    let mut sx_t = Vec::new();
    for i in 0..3000 {
        if i % 50 == 0 {
            vx = (r.next_u64() % 13) as i32 - 6;
            vy = (r.next_u64() % 7) as i32 - 3;
        }
        tx = (tx + vx).rem_euclid(2048);
        ty = (ty + vy).clamp(0, 399);
        let facing: i8 = if i % 300 < 20 { 0 } else { vx.signum() as i8 };
        m.follow(tx, ty, facing);
        c.cpu.de = tx as u16;
        c.cpu.bc = ty as u16;
        c.set_a(facing as u8);
        costs.push(c.call_sym("cam_follow"));
        let got = (i16_at(&c, "cam_x"), i16_at(&c, "cam_y"), i16_at(&c, "cam_look_now"), i16_at(&c, "cam_ox"));
        assert_eq!(got, (m.x, m.y, m.la, m.x), "update {i}: target {tx},{ty} facing {facing}");
        // world to screen: the short way round
        c.cpu.de = tx as u16;
        let t = c.call_sym("cam_sx");
        assert!(all["cam_sx"].cost.as_ref().unwrap().holds(t, &|_| 1), "cam_sx {t}");
        sx_t.push(t);
        assert_eq!(c.cpu.hl as i16 as i32, m.near(tx - m.x), "cam_sx {tx} at {}", m.x);
        c.cpu.bc = ty as u16;
        let t = c.call_sym("cam_sy");
        assert!(all["cam_sy"].cost.as_ref().unwrap().holds(t, &|_| 1), "cam_sy {t}");
        assert_eq!(c.cpu.hl as i16 as i32, ty - m.y + 24);
    }
    costs.sort();
    sx_t.sort();
    eprintln!("cam_follow {}..{} T, cam_sx {}..{}", costs[0], costs[costs.len() - 1], sx_t[0], sx_t[sx_t.len() - 1]);
    let cost = all["cam_follow"].cost.clone().unwrap();
    assert!(cost.holds(costs[0], &|_| 1) && cost.holds(costs[costs.len() - 1], &|_| 1), "cam_follow {costs:?}");
    // jump: the target in the middle of the dead zone
    c.cpu.de = 2040;
    c.cpu.bc = 10;
    let t = c.call_sym("cam_jump");
    assert!(all["cam_jump"].cost.as_ref().unwrap().holds(t, &|_| 1), "cam_jump {t}");
    assert_eq!((i16_at(&c, "cam_x"), i16_at(&c, "cam_y"), i16_at(&c, "cam_look_now")), (2040 - 128, 0, 0));
    c.cpu.de = 30;
    c.cpu.bc = 390;
    c.call_sym("cam_jump");
    assert_eq!((i16_at(&c, "cam_x"), i16_at(&c, "cam_y")), (2048 + 30 - 128, 400 - 128));
}

#[test]
fn camera_shakes_within_its_amplitude() {
    let all = contracts();
    let def: [u8; 14] = [0x00, 0x08, 0, 0, 0, 0, 0, 192, 100, 156, 60, 130, 0, 0];
    let mut c = cam_started(&def);
    c.cpu.hl = 0x1234;
    c.call_sym("srand");
    c.cpu.de = 1000;
    c.cpu.bc = 100;
    c.call_sym("cam_jump");
    c.set_a(30);
    c.cpu.de = 5;
    let t = c.call_sym("cam_shake");
    assert!(all["cam_shake"].cost.as_ref().unwrap().holds(t, &|_| 1), "cam_shake {t}");
    let mut seen = std::collections::BTreeSet::new();
    for i in 0..40 {
        c.cpu.de = 1000;
        c.cpu.bc = 100;
        c.set_a(0);
        c.call_sym("cam_follow");
        let (dx, dy) = (i16_at(&c, "cam_ox") - i16_at(&c, "cam_x"), i16_at(&c, "cam_oy") - i16_at(&c, "cam_y"));
        if i < 30 {
            assert!(dx.abs() <= 5 && dy.abs() <= 5, "{dx},{dy}");
            seen.insert((dx, dy));
        } else {
            assert_eq!((dx, dy), (0, 0), "the shake is over");
        }
    }
    assert!(seen.len() > 10, "{seen:?}");
}

#[test]
fn cam_sprites_places_actors_through_the_camera() {
    let all = contracts();
    let def: [u8; 14] = [0x00, 0x08, 0, 0, 8, 24, 240, 128, 96, 160, 40, 80, 0, 0];
    let mut c = cam_started(&def);
    c.cpu.de = 30; // the camera at 2048 + 30 - 128 = 1950
    c.cpu.bc = 0;
    c.call_sym("cam_jump");
    // actors 0 and 2 alive at world 1990, 50 and 20, 70
    let act = c.sym("ACT_TAB");
    for (n, x, y) in [(0u16, 1990u16, 50u16), (2, 20, 70)] {
        let a = act + n * 32;
        c.poke(a, 1);
        c.poke(a + 3, x as u8);
        c.poke(a + 4, (x >> 8) as u8);
        c.poke(a + 6, y as u8);
        c.poke(a + 7, (y >> 8) as u8);
    }
    let t = c.call_sym("cam_sprites");
    assert!(all["cam_sprites"].cost.as_ref().unwrap().holds(t, &|_| 2), "cam_sprites {t}");
    let xt = c.sym("SPR_XTAB");
    let slot0 = c.sym("ACT_SLOT0") as u16;
    let pos = |slot: u16| (c.word(xt + slot * 32) as i16, c.word(xt + slot * 32 + 2) as i16);
    // (no world height: the camera's y is 0 - 60, the dead zone's middle)
    assert_eq!(pos(slot0), (1990 - 1950 + 8, 50 + 60 + 24));
    assert_eq!(pos(slot0 + 2), (20 + 2048 - 1950 + 8, 70 + 60 + 24));
}

// ---------------------------------------------------------------- script

/// A K6 program with a camera on a 2048-pixel world
/// (the view 256 x 128 at line 24, from world 1000, 0), actors and
/// bullets cleared, patterns at MAPS+$100 (the table at MAPS+$80).
fn scr_started() -> Cpu {
    let def: [u8; 14] = [0x00, 0x08, 0, 0, 0, 24, 0, 128, 0, 255, 0, 127, 0, 0];
    let mut c = cam_started(&def);
    c.cpu.de = 1000 + 128;
    c.cpu.bc = 64;
    c.call_sym("cam_jump");
    let ret = c.sym("start"); // a RET: the actors' handler
    c.cpu.hl = ret;
    c.call_sym("act_init");
    c.cpu.hl = scrolling::MAPS + 0x80;
    c.cpu.de = 0x1234;
    c.call_sym("scr_init");
    c
}

/// script.asm's s0.7 cosine and sine (its quarter table).
fn cos_sin(c: &Cpu, a: u8) -> (i32, i32) {
    let t = c.sym("scr_sin_tab");
    let sin = |a: u8| {
        let q = a & 127;
        let v = c.peek(t + if q > 64 { 128 - q } else { q } as u16) as i32;
        if a & 128 != 0 { -v } else { v }
    };
    (sin(a.wrapping_add(64)), sin(a))
}

struct Bullet {
    on: bool,
    life: u8,
    x: i32, // 1/256 pixel
    y: i32,
    vx: i32,
    vy: i32,
}

fn bullet(c: &Cpu, n: u16) -> Bullet {
    let b = scrolling::SCR_TAB + n * 16;
    let v24 = |at: u16| ((c.peek(at) as u32 | (c.peek(at + 1) as u32) << 8 | (c.peek(at + 2) as u32) << 16) << 8) as i32 >> 8;
    Bullet { on: c.peek(b) != 0, life: c.peek(b + 1), x: v24(b + 2), y: v24(b + 5), vx: v24(b + 8), vy: v24(b + 11) }
}

fn fire(c: &mut Cpu, x: u16, y: u16, angle: u8, speed: u8, life: u8) -> (u8, u64) {
    c.cpu.de = x;
    c.cpu.bc = y;
    c.set_a(angle);
    c.cpu.hl = (life as u16) << 8 | speed as u16;
    let t = c.call_sym("scr_fire");
    (c.a(), t)
}

#[test]
fn bullets_fly_at_their_angle_and_speed() {
    let all = contracts();
    let mut c = scr_started();
    let mut ts = Vec::new();
    for (i, (a, s)) in [(0u8, 16u8), (64, 32), (128, 127), (200, 1), (37, 77)].into_iter().enumerate() {
        let (n, t) = fire(&mut c, 1100, 60, a, s, 0);
        ts.push(t);
        assert_eq!(n, i as u8);
        let b = bullet(&c, i as u16);
        let (cs, sn) = cos_sin(&c, a);
        assert_eq!((b.vx, b.vy), ((cs * s as i32) >> 3, (sn * s as i32) >> 3), "angle {a} speed {s}");
        assert_eq!((b.x, b.y), (1100 * 256 + 128, 60 * 256 + 128));
    }
    for t in ts {
        assert!(all["scr_fire"].cost.as_ref().unwrap().holds(t, &|_| 1), "scr_fire {t}");
    }
    // 10 frames: each moves 10 velocities; the slow ones stay in view
    let before: Vec<Bullet> = (0..5).map(|i| bullet(&c, i)).collect();
    c.set_a(10);
    c.call_sym("scr_update");
    for (i, b0) in before.iter().enumerate() {
        let b = bullet(&c, i as u16);
        if b.on {
            assert_eq!((b.x, b.y), (b0.x + 10 * b0.vx, b0.y + 10 * b0.vy), "bullet {i}");
        }
    }
    // XOR objects: bullet 0 (angle 0, 254/256 px a frame) at 1110 less
    // the camera (1001, 1: the dead zone's middle), the view at line 24
    let xo = c.sym("XO_TAB");
    assert_eq!((i16_at(&c, "cam_x"), i16_at(&c, "cam_y")), (1001, 1));
    assert_eq!((c.peek(xo) & 1, c.peek(xo + 1), c.peek(xo + 2)), (1, 109, 60 + 24 - 1));
    // life: a bullet of 3 frames is gone after 3
    let (n, _) = fire(&mut c, 1100, 60, 0, 1, 3);
    c.set_a(2);
    c.call_sym("scr_update");
    assert!(bullet(&c, n as u16).on);
    c.set_a(1);
    c.call_sym("scr_update");
    assert!(!bullet(&c, n as u16).on);
    // out of the view: gone (bullet 2 flies left at 127/16 px a frame)
    c.set_a(20);
    c.call_sym("scr_update");
    assert!(!bullet(&c, 2).on);
    // all SCR_MAX flying: $FF
    for _ in 0..8 {
        fire(&mut c, 1100, 60, 0, 1, 0);
    }
    assert_eq!(fire(&mut c, 1100, 60, 0, 1, 0).0, 0xFF);
    let t = c.call_sym("scr_clear");
    assert!(all["scr_clear"].cost.as_ref().unwrap().holds(t, &|_| 8), "scr_clear {t}");
    assert!((0..8).all(|i| !bullet(&c, i).on));
    c.cpu.hl = scrolling::MAPS + 0x80;
    c.cpu.de = 0x1234;
    let t = c.call_sym("scr_init");
    assert!(all["scr_init"].cost.as_ref().unwrap().holds(t, &|_| 8), "scr_init {t}");
}

/// The patterns: the angles of the bullets they fire.
#[test]
fn patterns_fire_their_angles() {
    let all = contracts();
    let mut c = scr_started();
    let pat = scrolling::MAPS + 0x100;
    let angles = |c: &Cpu| -> Vec<u8> {
        (0..8)
            .map(|i| bullet(c, i))
            .filter(|b| b.on)
            .map(|b| (0..=255u8).find(|&a| cos_sin(c, a).0 * 40 >> 3 == b.vx && cos_sin(c, a).1 * 40 >> 3 == b.vy).unwrap())
            .collect()
    };
    let mut fire_pat = |c: &mut Cpu, bytes: [u8; 6]| -> Vec<u8> {
        c.call_sym("scr_clear");
        for (i, b) in bytes.iter().enumerate() {
            c.poke(pat + i as u16, *b);
        }
        c.cpu.hl = pat;
        c.cpu.de = 1100;
        c.cpu.bc = 60;
        let t = c.call_sym("scr_pattern");
        let n = bytes[1] as u64;
        assert!(all["scr_pattern"].cost.as_ref().unwrap().holds(t, &|_| n), "scr_pattern {bytes:?}: {t}");
        angles(c)
    };
    // fan of 3 at 64, 20 apart
    assert_eq!(fire_pat(&mut c, [1, 3, 64, 20, 40, 0]), vec![44, 64, 84]);
    // ring of 8 from 10
    assert_eq!(fire_pat(&mut c, [2, 8, 10, 32, 40, 0]), (0..8).map(|i| 10 + 32 * i).collect::<Vec<u8>>());
    // aimed: the target straight below (angle 64), 2 bullets 16 apart
    let tx = c.sym("act_target_x");
    c.poke(tx, (1100u16 & 255) as u8);
    c.poke(tx + 1, (1100u16 >> 8) as u8);
    let ty = c.sym("act_target_y");
    c.poke(ty, 160);
    c.poke(ty + 1, 0);
    assert_eq!(fire_pat(&mut c, [0, 2, 0, 16, 40, 0]), vec![56, 72]);
    // aimed across the world's seam: target at 30 (2048 + 30 is right)
    c.poke(tx, 30);
    c.poke(tx + 1, 0);
    c.poke(ty, 60);
    c.cpu.hl = pat;
    c.call_sym("scr_clear");
    for (i, b) in [0u8, 1, 0, 0, 40, 0].iter().enumerate() {
        c.poke(pat + i as u16, *b);
    }
    c.cpu.hl = pat;
    c.cpu.de = 2040;
    c.cpu.bc = 60;
    c.call_sym("scr_pattern");
    assert_eq!(angles(&c), vec![0]);
    // spiral: 2 bullets 128 apart from the spin, which turns 10 a shot
    let spin = c.sym("scr_spin");
    c.poke(spin, 5);
    assert_eq!(fire_pat(&mut c, [3, 2, 10, 128, 40, 0]), vec![5, 133]);
    assert_eq!(fire_pat(&mut c, [3, 2, 10, 128, 40, 0]), vec![15, 143]);
    assert_eq!(c.peek(spin), 25);
}

/// A script: spawn, wait, fire, loop, clear, signal, end; and an
/// actor's path event firing through scr_event.
#[test]
fn scripts_run_their_steps() {
    let all = contracts();
    let mut c = scr_started();
    let pat = scrolling::MAPS + 0x100;
    for (i, b) in [1u8, 1, 64, 0, 16, 0].iter().enumerate() {
        c.poke(pat + i as u16, *b); // a fan of 1, straight down
    }
    let path = scrolling::MAPS + 0x110;
    c.poke(path, 0); // PATH_END: the actors stand still
    let script = scrolling::MAPS + 0x200;
    let step = |cmd: u8, a: u8, p: u16, x: u16, y: u16| -> Vec<u8> {
        let mut v = vec![cmd, a];
        v.extend(p.to_le_bytes());
        v.extend(x.to_le_bytes());
        v.extend(y.to_le_bytes());
        v
    };
    let steps: Vec<Vec<u8>> = vec![
        step(1, 5, path, 1050, 40), // 0 spawn type 5
        step(3, 0, pat, 0, 0),      // 1 fire from it
        step(2, 3, 0, 0, 0),        // 2 wait 3
        step(1, 6, path, 1150, 40), // 3 spawn type 6
        step(4, 2, 3, 0, 0),        // 4 loop back 3 steps, twice in all
        step(3, 5, pat, 0, 0),      // 5 fire from every type 5
        step(5, 0, 0, 0, 0),        // 6 wait until cleared
        step(6, 42, 0, 0, 0),       // 7 signal 42
        step(0, 0, 0, 0, 0),        // 8 end
    ];
    for (i, b) in steps.concat().iter().enumerate() {
        c.poke(script + i as u16, *b);
    }
    c.cpu.hl = script;
    let t = c.call_sym("scr_script");
    assert!(all["scr_script"].cost.as_ref().unwrap().holds(t, &|_| 1), "scr_script {t}");
    let act = c.sym("ACT_TAB");
    let alive = |c: &Cpu| -> Vec<u8> { (0..6).map(|i| c.peek(act + i * 32)).filter(|&t| t != 0).collect() };
    let on = |c: &Cpu| (0..8).filter(|&i| bullet(c, i).on).count();
    let frame = |c: &mut Cpu| {
        c.set_a(1);
        c.call_sym("scr_update");
    };
    frame(&mut c); // spawn 5, fire 1, wait 3
    assert_eq!((alive(&c), on(&c)), (vec![5], 1));
    frame(&mut c);
    frame(&mut c);
    assert_eq!(alive(&c), vec![5]);
    frame(&mut c); // 3 frames later: spawn 6, loop back to step 1: fire from the last (6)
    assert_eq!((alive(&c), on(&c)), (vec![5, 6], 2));
    for _ in 0..3 {
        frame(&mut c);
    }
    // the second pass: spawn 6 again, the loop done; fire from every 5; wait for clear
    assert_eq!((alive(&c), on(&c)), (vec![5, 6, 6], 3));
    for _ in 0..5 {
        frame(&mut c);
    }
    assert_eq!(c.peek(c.sym("scr_signal")), 0, "still waiting for the clear");
    for i in 0..6 {
        c.poke(act + i * 32, 0);
    }
    frame(&mut c);
    assert_eq!(c.peek(c.sym("scr_signal")), 42);
    assert_eq!(c.word(c.sym("scr_at")), 0, "the script is over");
    // a path event fires pattern event - SCR_EV of the table
    c.poke(scrolling::MAPS + 0x80 + 2, (pat & 255) as u8);
    c.poke(scrolling::MAPS + 0x80 + 3, (pat >> 8) as u8);
    c.call_sym("scr_clear");
    c.cpu.ix = act;
    c.poke(act + 3, (1077u16 & 255) as u8);
    c.poke(act + 4, (1077u16 >> 8) as u8);
    c.poke(act + 6, 30);
    c.poke(act + 7, 0);
    c.set_a(17);
    let t = c.call_sym("scr_event");
    assert!(all["scr_event"].cost.as_ref().unwrap().holds(t, &|_| 1), "scr_event {t}");
    let b = bullet(&c, 0);
    assert!(b.on && b.x >> 8 == 1077 && b.y >> 8 == 30);
    c.set_a(3);
    c.call_sym("scr_event");
    assert_eq!(on(&c), 1, "events below SCR_EV fire nothing");
}

#[test]
fn scr_hit_finds_and_kills_bullets() {
    let all = contracts();
    let mut c = scr_started();
    fire(&mut c, 1100, 60, 0, 1, 0);
    fire(&mut c, 2046, 61, 0, 1, 0);
    let bx = scrolling::MAPS + 0x180;
    let mut hit = |c: &mut Cpu, x: u16, y: u16, w: u8, h: u8| -> u8 {
        for (i, b) in [x as u8, (x >> 8) as u8, y as u8, (y >> 8) as u8, w, h].iter().enumerate() {
            c.poke(bx + i as u16, *b);
        }
        c.cpu.hl = bx;
        let t = c.call_sym("scr_hit");
        assert!(all["scr_hit"].cost.as_ref().unwrap().holds(t, &|_| 8), "scr_hit {t}");
        c.a()
    };
    assert_eq!(hit(&mut c, 1101, 55, 8, 8), 0xFF, "left of the box");
    assert_eq!(hit(&mut c, 1092, 55, 8, 8), 0xFF, "x 1100 is past 1092 + 8 - 1");
    assert_eq!(hit(&mut c, 1094, 61, 8, 8), 0xFF, "above the box");
    assert_eq!(hit(&mut c, 1094, 53, 8, 8), 0);
    assert!(!bullet(&c, 0).on);
    assert_eq!(hit(&mut c, 1094, 53, 8, 8), 0xFF, "gone");
    assert_eq!(hit(&mut c, 2044, 60, 8, 8), 1, "by the seam");
    fire(&mut c, 3, 61, 0, 1, 0);
    assert_eq!(hit(&mut c, 2044, 60, 8, 8), 0, "across the seam");
    c.set_a(0);
    let t = c.call_sym("scr_kill");
    assert!(all["scr_kill"].cost.as_ref().unwrap().holds(t, &|_| 1), "scr_kill {t}");
}

// ---------------------------------------------------------------- stamp

/// An animation frame of 8 x `lines` pixels (one byte a line, OR-drawn:
/// the mask is the complement of the image), all 8 shifts, at `at`.
fn or_frame(c: &mut Cpu, at: u16, img: &[u8]) {
    let h = img.len() as u16;
    let copy = |s: u16| at + 24 + s * h * 4;
    for s in 0..8u16 {
        c.poke(at + s * 2, copy(s) as u8);
        c.poke(at + s * 2 + 1, (copy(s) >> 8) as u8);
        for (k, &b) in img.iter().enumerate() {
            let w = (b as u16) << 8 >> s;
            let p = copy(s) + k as u16 * 4;
            for (i, d) in [(w >> 8) as u8, w as u8].into_iter().enumerate() {
                c.poke(p + i as u16 * 2, !d);
                c.poke(p + i as u16 * 2 + 1, d);
            }
        }
    }
    for (i, v) in [2u8, h as u8, 0, 0, 0, 0, 8, h as u8].into_iter().enumerate() {
        c.poke(at + 16 + i as u16, v);
    }
}

/// scl_stamp: a sprite over a layer, clipped to scl_view, no erase; the
/// layers under it drawn again at the next scl_draw (and only those).
#[test]
fn stamps_draw_over_the_layers() {
    let all = contracts();
    let mut c = started(11);
    let mut r = Rng(12);
    c.call_sym("spr_clear");
    fill_map(&mut c, &mut r, scrolling::MAPS, 64);
    let d = Def { top: 152, lines: 16, col: 0, cols: 32, shift: 0, flags: FINE | WIDE, ring: scrolling::RING, map: scrolling::MAPS, width: 32, mask: 0 };
    set_layer(&mut c, 0, &d);
    let d2 = Def { top: 40, lines: 8, col: 0, cols: 32, shift: 0, flags: 0, ring: scrolling::RING + 0x2000, map: scrolling::MAPS, width: 32, mask: 0 };
    set_layer(&mut c, 1, &d2);
    let img: Vec<u8> = (0..12).map(|_| r.u8()).collect();
    let frame = scrolling::MAPS + 0x400;
    or_frame(&mut c, frame, &img);
    // the view: columns 2-29, lines 150-165
    c.set_a(2);
    c.cpu.de = 30;
    c.cpu.bc = 166 << 8 | 150;
    c.call_sym("scl_view");
    let mut ts = Vec::new();
    for (n, (x, y)) in [(100i32, 155i32), (13, 148), (-3, 160), (229, 158), (60, 100)].into_iter().enumerate() {
        let cam = 77 + n as u16 * 6;
        draw(&mut c, cam, 0);
        c.set_a(2);
        c.cpu.de = frame;
        c.call_sym("spr_image");
        c.set_a(2);
        c.cpu.de = x as u16;
        c.cpu.bc = y as u16;
        c.call_sym("spr_move");
        c.set_a(2);
        let t = c.call_sym("scl_stamp");
        for k in 0..16usize {
            let sy = 152 + k;
            for px in 0..256usize {
                let layer = d.want(&c, cam, k, px);
                let (ix, iy) = (px as i32 - x, sy as i32 - y);
                let inside = (0..8).contains(&ix) && (0..img.len() as i32).contains(&iy) && (16..240).contains(&px) && (150..166).contains(&sy);
                let spr = if inside { (img[iy as usize] >> (7 - ix)) & 1 } else { 0 };
                let got = (c.peek(line_addr(sy) + (px >> 3) as u16) >> (7 - (px & 7))) & 1;
                assert_eq!(got, layer | spr, "stamp {n} at {x},{y}: pixel {px},{sy}");
            }
        }
        let drawn = (y + img.len() as i32).min(166) - y.max(150);
        if drawn > 0 && x + 8 > 16 && x < 240 {
            let bytes = 2 * drawn as u64;
            ts.push((t, bytes, drawn as u64));
            // layer 0 is drawn again, layer 1 not
            assert_eq!(c.word(scrolling::SCL_TAB + 18), 0xFFFF, "stamp {n}: layer 0 to be drawn again");
            assert_ne!(c.word(scrolling::SCL_TAB + 32 + 18), 0xFFFF, "stamp {n}: layer 1 not");
        } else {
            assert!(t < 1800, "stamp {n} draws nothing: {t} T");
            assert_ne!(c.word(scrolling::SCL_TAB + 18), 0xFFFF, "stamp {n}: nothing to draw again");
        }
    }
    let cost = all["scl_stamp"].cost.clone().unwrap();
    eprintln!("scl_stamp (T, bytes, lines): {ts:?}");
    for (t, bytes, lines) in ts {
        let count = |i: &str| if i == "byte" { bytes } else { lines };
        assert!(cost.holds(t, &count), "scl_stamp {t} T for {bytes} bytes, {lines} lines; declared {cost}");
    }
}

/// scl_retile: a map changed under a layer is composed again where the
/// ring holds it (a fine map, a fine pattern, a char map) and the picture
/// then shows the change; a column the ring has not is left (composed
/// when the camera gets there, from the changed map).
#[test]
fn retile_shows_a_changed_map() {
    let kinds = [
        ("fine map wide, 32 columns", Def { top: 184, lines: 8, col: 0, cols: 32, shift: 0, flags: MAP | FINE | WIDE, ring: scrolling::RING, map: scrolling::MAPS, width: 256, mask: 0 }, 256usize),
        ("fine map wide", Def { top: 100, lines: 16, col: 1, cols: 31, shift: 1, flags: MAP | FINE | WIDE, ring: scrolling::RING, map: scrolling::MAPS, width: 90, mask: 0 }, 180),
        ("fine pattern", Def { top: 40, lines: 16, col: 0, cols: 32, shift: 1, flags: FINE, ring: scrolling::RING, map: scrolling::MAPS, width: 32, mask: 0 }, 64),
        ("char map", Def { top: 16, lines: 16, col: 4, cols: 24, shift: 0, flags: MAP, ring: scrolling::RING, map: scrolling::MAPS, width: 37, mask: 0 }, 74),
    ];
    let all = contracts();
    let mut r = Rng(0x7E7);
    let mut costs = Vec::new();
    for (name, d, n) in kinds {
        let mut c = started(r.next_u64());
        fill_map(&mut c, &mut r, scrolling::MAPS, n);
        set_layer(&mut c, 0, &d);
        let mut cam = 300u16;
        draw(&mut c, cam, 0);
        for round in 0..40 {
            // a tile changes somewhere near the view (or far from it)
            let w = d.width as usize;
            let pos = (cam >> d.shift) as usize;
            let col = (pos / 8 + (r.next_u64() % 40) as usize + w - 4) % w;
            let row = (r.next_u64() % (d.lines as u64 / 8)) as usize;
            c.poke(d.map + (row * w + col) as u16, r.next_u64() as u8);
            c.set_a(0);
            c.cpu.hl = col as u16;
            let t = c.call_sym("scl_retile");
            costs.push(t);
            if round % 3 == 0 {
                cam = cam.wrapping_add((r.next_u64() % 9) as u16).wrapping_sub(4);
            }
            draw(&mut c, cam, 0);
            if let Some(e) = d.check(&c, cam) {
                panic!("{name}: round {round} (column {col}): {e}");
            }
        }
    }
    let _ = &all["scl_retile"];
    costs.sort();
    eprintln!("scl_retile {}..{} T (median {})", costs[0], costs[costs.len() - 1], costs[costs.len() / 2]);
}
