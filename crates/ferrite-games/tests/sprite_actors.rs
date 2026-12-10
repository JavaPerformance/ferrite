//! Kit's collision (collide.asm), actors (actor.asm), animations, XOR
//! objects and particles (sprite_frames.asm) against Rust models, on the flat
//! Z80 (kit_support::Cpu) with the Kit test program (kit_support::sprite_actors_program).
//! The animated renderer's drawing and its interrupts are tested in sprite_frames.rs.

use ferrite_games::assets::{sprite2_frame_asm, xor8_asm, FrameGeom};
use ferrite_games::kit_support::{assemble, sprite_actors_program, Cpu, Rng};
use zx_gfx::{MaskKind, Sprite};

fn program(defs: &str, code: &str) -> Cpu {
    let a = assemble(&sprite_actors_program(defs, code));
    let mut c = Cpu::new(&a);
    let kv = c.sym("KIT_VARS");
    c.poke(kv + 13, 0x40); // scr_hi: the screen at $4000
    c.call_sym("spr_clear");
    c
}

fn call(c: &mut Cpu, name: &str, a: u8, bc: u16, de: u16, hl: u16) -> u64 {
    c.set_a(a);
    c.cpu.bc = bc;
    c.cpu.de = de;
    c.cpu.hl = hl;
    c.call_sym(name)
}

fn frame(r: &mut Rng, w: usize, h: usize) -> (Sprite, FrameGeom) {
    let mut s = Sprite::new(w, h);
    for y in 0..h {
        for x in 0..w {
            if r.u8() & 1 == 1 {
                s.set_pixel(x, y, true);
            }
        }
    }
    s.generate_mask(MaskKind::Outline);
    let g = FrameGeom {
        hot_x: r.u8() % w as u8,
        hot_y: r.u8() % h as u8,
        box_x: (r.u8() % 41) as i8 - 20,
        box_y: (r.u8() % 41) as i8 - 20,
        box_w: 1 + r.u8() % 40,
        box_h: 1 + r.u8() % 40,
    };
    (s, g)
}

// ------------------------------------------------------------ collision

/// A slot's hitbox in the model: x0, x1, y0, y1 (x1, y1 just past it).
fn model_box(c: &Cpu, slot: u8, geoms: &[(u16, FrameGeom, usize)]) -> Option<(i32, i32, i32, i32)> {
    let s = c.sym("SPR_TAB") + slot as u16 * 32;
    let flags = c.peek(s + c.sym("S_FLAGS"));
    if flags & 1 == 0 {
        return None;
    }
    if flags & 0x20 == 0 {
        let (x, y) = (c.peek(s + c.sym("S_X")) as i32, c.peek(s + c.sym("S_Y")) as i32);
        return Some((x, x + 16, y, y + 16));
    }
    let gfx = c.word(s + c.sym("S_GFX"));
    let &(_, g, w) = geoms.iter().find(|(a, _, _)| *a == gfx).unwrap();
    let xt = c.sym("SPR_XTAB") + slot as u16 * 32;
    let (x, y) = (c.word(xt) as i16 as i32, c.word(xt + 2) as i16 as i32);
    let g = if flags & 0x80 != 0 { g.flipped(w) } else { g };
    let x0 = x + g.box_x as i32;
    let y0 = y + g.box_y as i32;
    Some((x0, x0 + g.box_w as i32, y0, y0 + g.box_h as i32))
}

#[test]
fn collide_as_the_model() {
    let mut r = Rng(0xC0_11DE_5EED_0001);
    let sizes = [(8, 8), (16, 16), (24, 16), (32, 32), (16, 8)];
    let frames: Vec<(Sprite, FrameGeom)> = sizes.iter().map(|&(w, h)| frame(&mut r, w, h)).collect();
    let mut src = String::from("start: ret\n");
    for (i, (s, g)) in frames.iter().enumerate() {
        src += &sprite2_frame_asm(&format!("cf{i}"), s, *g, 2);
    }
    src += &ferrite_games::assets::sprite_frame_asm("k1f", &ferrite_games::assets::sprite_from_art(&["#"; 16]), 8);
    let mut c = program("SPR_MIRROR equ 1\n", &src);
    let geoms: Vec<(u16, FrameGeom, usize)> = (0..frames.len()).map(|i| (c.sym(&format!("cf{i}")), frames[i].1, frames[i].0.width)).collect();
    let (tm, k1) = (c.sym("TILEMAP"), c.sym("k1f"));
    for i in 0..768 {
        let g = r.u8();
        c.poke(tm + i, g);
    }
    let mut checks = 0;
    for round in 0..300 {
        for slot in 0..8u8 {
            match r.u8() % 8 {
                0 => {
                    call(&mut c, "spr_hide", slot, 0, 0, 0);
                }
                1 => {
                    call(&mut c, "spr_set", slot, (r.u8() as u16) << 8 | (r.u8() % 192) as u16, 0xF800, k1);
                }
                _ => {
                    let f = r.u8() as usize % frames.len();
                    call(&mut c, "spr_image", slot, 0, geoms[f].0, 0);
                    call(&mut c, "spr_flip", slot, 0, (r.u8() & 1) as u16, 0);
                    // Near the screen, and far off it (boxes to +-16,000).
                    let (x, y) = if round % 10 == 9 {
                        (r.u16() as i16 as i32 % 15000, r.u16() as i16 as i32 % 15000)
                    } else {
                        (-60 + (r.u16() % 380) as i32, -60 + (r.u16() % 320) as i32)
                    };
                    call(&mut c, "spr_move", slot, y as u16, x as u16, 0);
                }
            }
        }
        c.call_sym("col_update");
        let boxes: Vec<_> = (0..8).map(|s| model_box(&c, s, &geoms)).collect();
        let overlap = |a: (i32, i32, i32, i32), b: (i32, i32, i32, i32)| a.0 < b.1 && b.0 < a.1 && a.2 < b.3 && b.2 < a.3;
        for a in 0..8u8 {
            for b in 0..8u8 {
                call(&mut c, "col_hit", a, 0, b as u16, 0);
                let want = matches!((boxes[a as usize], boxes[b as usize]), (Some(p), Some(q)) if overlap(p, q));
                assert_eq!(!c.zero(), want, "round {round}: col_hit {a} {b}: {:?} {:?}", boxes[a as usize], boxes[b as usize]);
                checks += 1;
            }
            let (first, count) = (r.u8() % 8, r.u8() % 9);
            call(&mut c, "col_scan", a, count as u16, first as u16, 0);
            let want = (first..first.saturating_add(count))
                .filter(|&s| s != a)
                .find(|&s| matches!((boxes[a as usize], boxes.get(s as usize).copied().flatten()), (Some(p), Some(q)) if overlap(p, q)))
                .filter(|&s| s < 8);
            // (slots past 7 are not tested: the range stays in the table)
            if first as u16 + count as u16 <= 8 {
                assert_eq!(c.a(), want.unwrap_or(0xFF), "round {round}: col_scan {a} from {first} count {count}");
                checks += 1;
            }
        }
        let (first, count) = (r.u8() % 8, r.u8() % 9);
        let count = count.min(8 - first);
        call(&mut c, "col_range", first, 0, count as u16, 0);
        for _ in 0..40 {
            // Points near a random box's edges, and anywhere.
            let (x, y) = match (r.u8() % 3, boxes[r.u8() as usize % 8]) {
                (0 | 1, Some(b)) => (b.0 - 2 + (r.u8() % 5) as i32 + if r.u8() & 1 == 1 { b.1 - b.0 - 1 } else { 0 }, b.2 - 2 + (r.u8() % 5) as i32),
                _ => (-40 + (r.u16() % 340) as i32, -40 + (r.u16() % 280) as i32),
            };
            let inside = |b: Option<(i32, i32, i32, i32)>| b.is_some_and(|b| b.0 <= x && x < b.1 && b.2 <= y && y < b.3);
            for s in 0..8u8 {
                call(&mut c, "col_point", s, y as u16, x as u16, 0);
                assert_eq!(!c.zero(), inside(boxes[s as usize]), "round {round}: col_point {s} {x},{y}: {:?}", boxes[s as usize]);
            }
            call(&mut c, "col_find", 0, 0, y as u16, x as u16);
            let want = (first..first + count).find(|&s| inside(boxes[s as usize]));
            assert_eq!(c.a(), want.unwrap_or(0xFF), "round {round}: col_find {x},{y} in {first}+{count}");
            call(&mut c, "col_tile", 0, 0, y as u16, x as u16);
            let want = if (0..256).contains(&x) && (0..192).contains(&y) { c.peek(tm + (y as u16 >> 3) * 32 + (x as u16 >> 3)) } else { 0 };
            assert_eq!(c.a(), want, "col_tile {x},{y}");
            checks += 10;
        }
    }
    eprintln!("{checks} collision checks as the model");
}

// --------------------------------------------------------------- actors

const PATH_END: u8 = 0;
const PATH_VEL: u8 = 1;
const PATH_TURN: u8 = 2;
const PATH_HOME: u8 = 3;
const PATH_AIM: u8 = 4;
const PATH_WAIT: u8 = 5;
const PATH_EVENT: u8 = 6;
const EV_SPAWN: u8 = 1;
const EV_END: u8 = 2;
const EV_HOME: u8 = 3;
const ACT_MAX: usize = 6;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Act {
    ty: u8,
    /// 24 bits: pixels x 256 + fraction.
    x: u32,
    y: u32,
    vx: u16,
    vy: u16,
    path: u16,
    time: u8,
    cmd: u8,
    arg: u8,
    event: u8,
    hx: u16,
    hy: u16,
}

/// actor.asm as a model: the same fixed-point arithmetic, step by step.
struct World {
    acts: [Act; ACT_MAX],
    wave_at: u16,
    wave_t: u8,
    tx: u16,
    ty: u16,
    log: Vec<(u8, u8)>,
    mem: Vec<u8>,
    hidden: [bool; ACT_MAX],
}

fn x16(v: u8) -> u16 {
    (v as i8 as i16 * 16) as u16
}

fn mul(v: u16, k: u8) -> u16 {
    let neg = (v ^ ((k as u16) << 8)) & 0x8000 != 0;
    let av = if v & 0x8000 != 0 { v.wrapping_neg() } else { v } as u32;
    let ak = (k as i8).unsigned_abs() as u32;
    let m = ((av * ak + 128) >> 8) as u16;
    if neg {
        m.wrapping_neg()
    } else {
        m
    }
}

impl World {
    fn word(&self, a: u16) -> u16 {
        self.mem[a as usize] as u16 | (self.mem[a.wrapping_add(1) as usize] as u16) << 8
    }

    /// The test's handler (asm `handler`): log every event; on a spawn,
    /// home = (40 + 32 n, 60 + 8 type); event 9 kills the actor.
    fn tell(&mut self, n: usize, ev: u8) {
        self.acts[n].event = ev;
        self.log.push((ev, n as u8));
        if ev == EV_SPAWN {
            self.acts[n].hx = 40 + 32 * n as u16;
            self.acts[n].hy = 60 + 8 * self.acts[n].ty as u16;
        } else if ev == 9 {
            self.kill(n);
        }
    }

    fn kill(&mut self, n: usize) {
        self.acts[n].ty = 0;
        self.hidden[n] = true;
    }

    fn spawn(&mut self, ty: u8, x: u16, y: u16) -> Option<usize> {
        let n = self.acts.iter().position(|a| a.ty == 0)?;
        self.acts[n] = Act { ty, x: (x as u32) << 8, y: (y as u32) << 8, ..Act::default() };
        Some(n)
    }

    fn update(&mut self, el: u8) {
        for _ in 0..el {
            self.wave();
            for n in 0..ACT_MAX {
                if self.acts[n].ty != 0 {
                    self.step(n);
                }
            }
        }
    }

    fn wave(&mut self) {
        if self.wave_at == 0 {
            return;
        }
        if self.wave_t != 0 {
            self.wave_t -= 1;
            if self.wave_t != 0 {
                return;
            }
        }
        loop {
            let at = self.wave_at;
            if self.mem[at as usize] == 0xFF {
                self.wave_at = 0;
                return;
            }
            let ty = self.mem[at as usize + 1];
            let (path, x, y) = (self.word(at + 2), self.word(at + 4), self.word(at + 6));
            self.wave_at = at + 8;
            match self.spawn(ty, x, y) {
                Some(n) => {
                    self.acts[n].path = path;
                    self.acts[n].time = 0;
                    self.acts[n].cmd = PATH_VEL;
                    self.tell(n, EV_SPAWN);
                }
                None => {
                    // No actor free: the step waits a frame.
                    self.wave_at = at;
                    self.wave_t = 1;
                    return;
                }
            }
            let d = self.mem[self.wave_at as usize];
            if d == 0xFF {
                self.wave_at = 0;
                return;
            }
            self.wave_t = d;
            if d != 0 {
                return;
            }
        }
    }

    fn step(&mut self, n: usize) {
        if self.acts[n].cmd == PATH_END {
            return;
        }
        if self.acts[n].time == 0 {
            for _ in 0..8 {
                self.next(n);
                let a = &self.acts[n];
                if a.ty == 0 || a.cmd == PATH_END {
                    return;
                }
                if a.time != 0 {
                    return self.run(n);
                }
            }
            return;
        }
        self.run(n)
    }

    fn run(&mut self, n: usize) {
        if self.acts[n].cmd == PATH_TURN {
            let a = &mut self.acts[n];
            a.vx = a.vx.wrapping_sub(mul(a.vy, a.arg));
            a.vy = a.vy.wrapping_add(mul(a.vx, a.arg));
        }
        if self.acts[n].cmd == PATH_HOME {
            return self.home(n);
        }
        self.mv(n);
        self.acts[n].time = self.acts[n].time.wrapping_sub(1);
    }

    fn mv(&mut self, n: usize) {
        let a = &mut self.acts[n];
        a.x = (a.x.wrapping_add(a.vx as i16 as i32 as u32)) & 0xFF_FFFF;
        a.y = (a.y.wrapping_add(a.vy as i16 as i32 as u32)) & 0xFF_FFFF;
    }

    fn next(&mut self, n: usize) {
        let p = self.acts[n].path;
        let (cmd, e, d, c) = (self.mem[p as usize], self.mem[p as usize + 1], self.mem[p as usize + 2], self.mem[p as usize + 3]);
        let a = &mut self.acts[n];
        a.path = p + 4;
        a.cmd = cmd;
        a.time = c;
        a.arg = e;
        match cmd {
            PATH_END => {
                a.vx = 0;
                a.vy = 0;
                self.tell(n, EV_END);
            }
            PATH_VEL => {
                a.vx = x16(e);
                a.vy = x16(d);
            }
            PATH_TURN => {}
            PATH_HOME => {
                if c == 0 {
                    a.time = 255;
                }
            }
            PATH_AIM => {
                a.time = 0;
                self.aim(n);
            }
            PATH_WAIT => {
                a.vx = 0;
                a.vy = 0;
            }
            PATH_EVENT => {
                a.time = 0;
                self.tell(n, e);
            }
            _ => {
                a.time = 0;
                let off = e.wrapping_mul(4).wrapping_sub(4) as i8 as i16 as u16;
                a.path = (p + 4).wrapping_add(off);
            }
        }
    }

    fn home(&mut self, n: usize) {
        let a = &mut self.acts[n];
        let mut reach = (a.arg >> 4) & 15;
        if reach == 0 {
            reach = 1;
        }
        let axis = |home: u16, pos: u16, arg: u8| -> Option<u16> {
            let d = home.wrapping_sub(pos);
            if d & 0x8000 == 0 {
                if d >> 8 == 0 && reach >= d as u8 {
                    return None;
                }
                Some(x16(arg))
            } else {
                let m = (d as u8).wrapping_neg();
                if d >> 8 == 0xFF && m != 0 && m <= reach {
                    return None;
                }
                Some(x16(arg.wrapping_neg()))
            }
        };
        let mut there = 0;
        match axis(a.hx, (a.x >> 8) as u16, a.arg) {
            Some(v) => a.vx = v,
            None => {
                a.vx = 0;
                a.x = (a.hx as u32) << 8;
                there += 1;
            }
        }
        match axis(a.hy, (a.y >> 8) as u16, a.arg) {
            Some(v) => a.vy = v,
            None => {
                a.vy = 0;
                a.y = (a.hy as u32) << 8;
                there += 1;
            }
        }
        self.mv(n);
        if there == 2 {
            self.acts[n].time = 0;
            self.tell(n, EV_HOME);
        } else {
            self.acts[n].time = self.acts[n].time.wrapping_sub(1);
        }
    }

    fn aim(&mut self, n: usize) {
        let a = &mut self.acts[n];
        let dx = self.tx.wrapping_sub((a.x >> 8) as u16);
        let dy = self.ty.wrapping_sub((a.y >> 8) as u16);
        let abs = |v: u16| if v & 0x8000 != 0 { v.wrapping_neg() } else { v };
        let (ax, ay) = (abs(dx), abs(dy));
        let xm = ax.wrapping_add(ax) >= ay;
        let ym = ay.wrapping_add(ay) >= ax;
        let mut s = a.arg;
        if xm && ym {
            let e = s >> 1;
            let t = (e >> 2).wrapping_add(e);
            s = (t >> 3).wrapping_add(t);
        }
        a.vx = if xm { x16(if dx & 0x8000 != 0 { s.wrapping_neg() } else { s }) } else { 0 };
        a.vy = if ym { x16(if dy & 0x8000 != 0 { s.wrapping_neg() } else { s }) } else { 0 };
    }
}

const ACTOR_PROGRAM: &str = "start: ret
; The test's actor handler: log (event, actor); on a spawn, home =
; (40 + 32 n, 60 + 8 type); event 9 kills the actor.
handler:
        ld a,(ix+A_EVENT)
        ld hl,(logp)
        ld (hl),a
        inc hl
        ld b,a
        ld a,ixl
        rlca
        rlca
        rlca
        and 7
        ld c,a
        ld (hl),a
        inc hl
        ld (logp),hl
        ld a,b
        cp ACT_EV_SPAWN
        jr nz,.h1
        ld a,c
        rrca
        rrca
        rrca
        add a,40
        ld (ix+A_HOMEX),a
        ld (ix+A_HOMEX+1),0
        ld a,(ix+A_TYPE)
        add a,a
        add a,a
        add a,a
        add a,60
        ld (ix+A_HOMEY),a
        ld (ix+A_HOMEY+1),0
        ret
.h1:    cp 9
        ret nz
        ld a,c
        jp act_kill
logp:   dw $B000

p_loop: db PATH_VEL,20,-8,10
        db PATH_TURN,16,0,50
        db PATH_EVENT,5,0,0
        db PATH_WAIT,0,0,5
        db PATH_AIM,40,0,0
        db PATH_TURN,0,0,10
        db PATH_HOME,40,0,0
        db PATH_END,0,0,0
p_circ: db PATH_VEL,-30,4,6
        db PATH_EVENT,7,0,0
        db PATH_GOTO,-2,0,0
p_kill: db PATH_HOME,24,0,20
        db PATH_EVENT,9,0,0
        db PATH_VEL,1,1,1
        db PATH_END,0,0,0
p_spin: db PATH_GOTO,0,0,0
p_fast: db PATH_VEL,-128,127,30
        db PATH_TURN,-128,0,40
        db PATH_AIM,127,0,0
        db PATH_TURN,5,0,200
        db PATH_HOME,16,0,0
        db PATH_END,0,0,0
p_far:  db PATH_HOME,64,0,0
        db PATH_GOTO,-1,0,0

wave:   db 0,1
        dw p_loop,-20,30
        db 0,2
        dw p_circ,200,10
        db 5,3
        dw p_kill,300,-40
        db 3,4
        dw p_spin,100,100
        db 0,5
        dw p_fast,128,96
        db 10,1
        dw p_loop,260,180
        db 0,2
        dw p_circ,0,0
        db 40,3
        dw p_kill,10,10
        db 1,6
        dw p_far,-3000,2000
        db 200,1
        dw p_loop,128,-10
        db $FF
";

fn read_actor(c: &Cpu, n: usize) -> Act {
    let at = c.sym("ACT_TAB") + 32 * n as u16;
    let p = |o: u16| c.peek(at + o);
    let w = |o: u16| c.word(at + o);
    Act {
        ty: p(0),
        x: p(2) as u32 | (w(3) as u32) << 8,
        y: p(5) as u32 | (w(6) as u32) << 8,
        vx: w(8),
        vy: w(10),
        path: w(12),
        time: p(14),
        cmd: p(15),
        arg: p(16),
        event: p(17),
        hx: w(18),
        hy: w(20),
    }
}

#[test]
fn actors_fly_their_paths_as_the_model() {
    let mut c = program("", ACTOR_PROGRAM);
    let mem: Vec<u8> = (0..=0xFFFFu16).map(|a| c.peek(a)).collect();
    let mut w = World { acts: [Act::default(); ACT_MAX], wave_at: 0, wave_t: 0, tx: 128, ty: 170, log: Vec::new(), mem, hidden: [false; ACT_MAX] };
    let handler = c.sym("handler");
    call(&mut c, "act_init", 0, 0, 0, handler);
    let wave = c.sym("wave");
    call(&mut c, "act_wave", 0, 0, 0, wave);
    w.wave_at = wave;
    w.wave_t = w.mem[wave as usize];
    let (tvar, logp) = (c.sym("act_target_x"), c.sym("logp"));
    let mut r = Rng(0xAC70_0001_2345_6789);
    let mut events = 0;
    for frame in 0..900 {
        if r.u8() < 16 {
            w.tx = (r.u16() % 300) as u16;
            w.ty = (r.u16() % 220) as u16;
        }
        for (i, v) in [w.tx, w.ty].iter().enumerate() {
            c.poke(tvar + 2 * i as u16, *v as u8);
            c.poke(tvar + 2 * i as u16 + 1, (*v >> 8) as u8);
        }
        let el = [1, 1, 1, 2, 3, 0][r.u8() as usize % 6];
        c.poke(logp, 0x00);
        c.poke(logp + 1, 0xB0);
        call(&mut c, "act_update", el, 0, 0, 0);
        w.log.clear();
        w.update(el);
        let end = c.word(logp);
        let log: Vec<(u8, u8)> = (0xB000..end).step_by(2).map(|a| (c.peek(a), c.peek(a + 1))).collect();
        assert_eq!(log, w.log, "frame {frame}: the events");
        events += log.len();
        for n in 0..ACT_MAX {
            assert_eq!(read_actor(&c, n), w.acts[n], "frame {frame} (elapsed {el}): actor {n}");
            let slot = c.sym("SPR_TAB") + 32 * (n as u16 + 1);
            let shown = c.peek(slot) & 1 == 1;
            if w.acts[n].ty != 0 && el > 0 {
                assert!(shown, "frame {frame}: actor {n}'s sprite shown");
                let xt = c.sym("SPR_XTAB") + 32 * (n as u16 + 1);
                assert_eq!((c.word(xt), c.word(xt + 2)), ((w.acts[n].x >> 8) as u16, (w.acts[n].y >> 8) as u16), "frame {frame}: actor {n}'s sprite");
            } else if w.hidden[n] && w.acts[n].ty == 0 {
                assert!(!shown, "frame {frame}: killed actor {n}'s sprite hidden");
            }
        }
    }
    assert!(events > 100, "{events} events");
    eprintln!("900 frames of actors as the model, {events} events");
}

/// TURN's symplectic step: a full turn comes back to its start.
#[test]
fn turns_close() {
    for (speed, rate) in [(32u8, 8u8), (16, 16), (48, 7), (80, 24), (24, 0xF0)] {
        let mut w = World { acts: [Act::default(); ACT_MAX], wave_at: 0, wave_t: 0, tx: 0, ty: 0, log: Vec::new(), mem: vec![0; 65536], hidden: [false; ACT_MAX] };
        let frames = (2.0 * std::f64::consts::PI * 256.0 / (rate as i8).unsigned_abs() as f64).round() as u8;
        // VEL speed, 0, 1; TURN rate, 0, frames; END
        w.mem[0x100..0x10C].copy_from_slice(&[PATH_VEL, speed, 0, 1, PATH_TURN, rate, 0, frames, PATH_END, 0, 0, 0]);
        let n = w.spawn(1, 100, 100).unwrap();
        w.acts[n].path = 0x100;
        w.acts[n].cmd = PATH_VEL;
        w.update(1);
        w.update(frames);
        let a = w.acts[n];
        let (x, y) = (a.x as f64 / 256.0, a.y as f64 / 256.0);
        let lap = (speed as f64 / 16.0) * frames as f64 / std::f64::consts::PI / 2.0;
        // One frame of VEL before the turn: start + speed / 16 along x.
        let (sx, sy) = (100.0 + speed as f64 / 16.0, 100.0);
        let miss = ((x - sx).powi(2) + (y - sy).powi(2)).sqrt();
        eprintln!("speed {speed} rate {rate}: {frames} frames, radius {lap:.1}, back within {miss:.2} px");
        assert!(miss < 1.0 + lap / 20.0, "speed {speed} rate {rate}: {miss:.2} px off after a full turn");
    }
}

// ----------------------------------------------------------- animations

const ANIM_PROGRAM: &str = "start: ret
an1:    dw fa
        db 3
        dw fb
        db 2
        dw ANIM_EVENT
        db 7
        dw fc
        db 1
        dw ANIM_GOTO
        db 1
an2:    dw fa
        db 2
        dw ANIM_HIDE
        db 0
an3:    dw fb
        db 4
        dw fc
        db 255
        dw ANIM_END
        db 0
an4:    dw ANIM_EVENT
        db 9
        dw fc
        db 1
        dw fa
        db 1
        dw ANIM_GOTO
        db 0
";

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Slot {
    anim: u16,
    step: u16,
    time: u8,
    event: u8,
    gfx: u16,
    shown: bool,
}

fn anim_slot(mem: &dyn Fn(u16) -> u8, s: &mut Slot, b: u8) {
    if s.anim >> 8 == 0 {
        return;
    }
    if s.time > b {
        s.time -= b;
        return;
    }
    let c = s.time.wrapping_sub(b);
    loop {
        let (lo, hi, arg) = (mem(s.step), mem(s.step + 1), mem(s.step + 2));
        if hi != 0 {
            s.gfx = lo as u16 | (hi as u16) << 8;
            s.step += 3;
            let (sum, carry) = arg.overflowing_add(c);
            s.time = if sum == 0 || (c >= 128 && !carry) { 1 } else { sum };
            return;
        }
        match lo {
            0 => {
                s.anim = 0;
                return;
            }
            1 => s.step = s.anim + 3 * arg as u16,
            2 => {
                s.event = arg;
                s.step += 3;
            }
            _ => {
                s.shown = false;
                s.anim = 0;
                return;
            }
        }
    }
}

#[test]
fn animations_play_as_the_model() {
    let mut r = Rng(0xA417_0003_0000_0001);
    let mut src = String::from(ANIM_PROGRAM);
    for l in ["fa", "fb", "fc"] {
        let (s, g) = frame(&mut r, 16, 8);
        src += &sprite2_frame_asm(l, &s, g, 4);
    }
    let mut c = program("", &src);
    let anims = [c.sym("an1"), c.sym("an2"), c.sym("an3"), c.sym("an4")];
    let mem: Vec<u8> = (0..=0xFFFFu16).map(|a| c.peek(a)).collect();
    let peek = |a: u16| mem[a as usize];
    let mut slots = [Slot::default(); 8];
    for (i, s) in slots.iter_mut().enumerate() {
        call(&mut c, "spr_move", i as u8, 50, 20 * i as u16, 0);
        s.shown = true;
    }
    let (xt, st) = (c.sym("SPR_XTAB"), c.sym("SPR_TAB"));
    for tick in 0..2000 {
        if r.u8() < 40 {
            let (i, a) = (r.u8() as usize % 8, anims[r.u8() as usize % 4]);
            call(&mut c, "anim_play", i as u8, 0, a, 0);
            let s = &mut slots[i];
            if s.anim != a {
                s.anim = a;
                s.step = a;
                s.time = 1;
                anim_slot(&peek, s, 1);
            }
            if !s.shown && r.u8() & 1 == 1 {
                call(&mut c, "spr_move", i as u8, 50, 20 * i as u16, 0);
                s.shown = true;
            }
        }
        let el = 1 + r.u8() % 4;
        call(&mut c, "anim_tick", el, 0, 0, 0);
        for s in slots.iter_mut() {
            anim_slot(&peek, s, el);
        }
        for (i, s) in slots.iter().enumerate() {
            let x = xt + 32 * i as u16;
            let got = Slot {
                anim: c.word(x + 4),
                step: if s.anim == 0 { s.step } else { c.word(x + 6) },
                time: if s.anim == 0 { s.time } else { c.peek(x + 8) },
                event: c.peek(x + 9),
                gfx: c.word(st + 32 * i as u16 + c.sym("S_GFX")),
                shown: c.peek(st + 32 * i as u16) & 1 == 1,
            };
            assert_eq!(got, *s, "tick {tick} (elapsed {el}): slot {i}");
        }
    }
}

// ------------------------------------------------- XOR objects, particles

fn bg_byte(a: usize) -> u8 {
    [0x81, 0x42, 0x24, 0x18, 0x18, 0x24, 0x42, 0x81][(a >> 8) & 7] ^ (a as u8 & 0x11)
}

/// The test background: the screen and the tile map's glyph 1 (the same
/// pattern; glyph 0 is blank by design), so the sprites erase to it.
fn xor_program(src: &str) -> Cpu {
    let mut c = program("", src);
    let (tm, ab, glyphs) = (c.sym("TILEMAP"), c.sym("ATTRBG"), c.sym("GLYPHS"));
    for line in 0..8u16 {
        c.poke(glyphs + line * 256 + 1, bg_byte((line as usize) << 8));
    }
    for i in 0..768 {
        c.poke(tm + i, 1);
        c.poke(ab + i, 0x38);
    }
    for a in 0..6144usize {
        c.poke(0x4000 + a as u16, bg_byte(a));
    }
    c
}

fn screen_addr(x: usize, y: usize) -> usize {
    ((y & 0xC0) << 5) | ((y & 7) << 8) | ((y & 0x38) << 2) | (x >> 3)
}

#[test]
fn xor_objects_as_the_model() {
    let lines_a: Vec<u8> = vec![0x18, 0x3C, 0x7E, 0x18];
    let lines_b: Vec<u8> = (0..12).map(|i| (0x81u8).rotate_left(i)).collect();
    let src = format!("start: ret\n{}{}", xor8_asm("xa", &lines_a), xor8_asm("xb", &lines_b));
    let mut c = xor_program(&src);
    let bg: Vec<u8> = (0..6144).map(|a| c.peek(0x4000 + a as u16)).collect();
    let gfx = [(c.sym("xa"), &lines_a), (c.sym("xb"), &lines_b)];
    let mut r = Rng(0x0B0B_1E75_0000_0003);
    let mut objs: [Option<(u8, u8, usize)>; 8] = [None; 8];
    let views = [(0u8, 32u8, 0u8, 192u8), (2, 30, 16, 176), (5, 9, 40, 60)];
    for round in 0..400 {
        let view = views[(round / 40) % 3];
        call(&mut c, "spr_view", view.0, (view.3 as u16) << 8 | view.2 as u16, view.1 as u16, 0);
        for (o, slot) in objs.iter_mut().enumerate() {
            match r.u8() % 6 {
                0 => {
                    call(&mut c, "spr_hide_xor", o as u8, 0, 0, 0);
                    *slot = None;
                }
                1 | 2 => {
                    let g = r.u8() as usize & 1;
                    let (x, y) = (r.u8(), r.u8() % 200);
                    call(&mut c, "spr_image_xor", o as u8, 0, gfx[g].0, 0);
                    call(&mut c, "spr_move_xor", o as u8, y as u16, x as u16, 0);
                    *slot = Some((x, y, g));
                }
                _ => {}
            }
        }
        c.call_sym("spr_frame");
        let mut want = bg.clone();
        for &(x, y, g) in objs.iter().flatten() {
            for (l, &bits) in gfx[g].1.iter().enumerate() {
                let yy = y as usize + l;
                if yy < view.2 as usize || yy >= view.3 as usize || yy >= 192 {
                    continue;
                }
                let w = (bits as u16) << 8 >> (x & 7);
                for (k, b) in [(w >> 8) as u8, w as u8].into_iter().enumerate() {
                    let col = (x as usize >> 3) + k;
                    if col >= view.0 as usize && col < view.1 as usize && col < 32 {
                        want[screen_addr(col * 8, yy)] ^= b;
                    }
                }
            }
        }
        for a in 0..6144 {
            assert_eq!(c.peek(0x4000 + a as u16), want[a], "round {round}: byte {a:04X} ({objs:?}, view {view:?})");
        }
    }
    // spr_xor8 straight: twice puts the screen back.
    for _ in 0..200 {
        let (x, y) = (r.u8(), r.u8());
        call(&mut c, "spr_xor8", x, gfx[1].0, y as u16, 0);
        call(&mut c, "spr_xor8", x, gfx[1].0, y as u16, 0);
    }
    call(&mut c, "spr_view", 0, 192 << 8, 32, 0);
    for o in 0..8 {
        call(&mut c, "spr_hide_xor", o, 0, 0, 0);
    }
    c.call_sym("spr_frame");
    assert!((0..6144).all(|a| c.peek(0x4000 + a as u16) == bg[a]), "the screen back after every object is hidden");
}

#[test]
fn particles_stay_in_view_and_vanish() {
    let mut c = xor_program("start: ret\n");
    let bg: Vec<u8> = (0..6144).map(|a| c.peek(0x4000 + a as u16)).collect();
    let mut r = Rng(0x9A27_1C1E_0000_0004);
    let view = (3u8, 27u8, 24u8, 160u8);
    call(&mut c, "spr_view", view.0, (view.3 as u16) << 8 | view.2 as u16, view.1 as u16, 0);
    let pt_life = c.sym("PT_LIFE") as u32;
    let mut most = 0;
    for burst in 0..30 {
        let (x, y, n) = (r.u8(), r.u8() % 192, 1 + r.u8() % 30);
        call(&mut c, "pt_burst", x, n as u16, y as u16, 0);
        let mut ticks = 0;
        loop {
            c.call_sym("spr_frame");
            let mut on = 0;
            for a in 0..6144usize {
                let d = c.peek(0x4000 + a as u16) ^ bg[a];
                if d != 0 {
                    let y = ((a >> 5) & 0xC0) | ((a >> 8) & 7) | ((a >> 2) & 0x38);
                    let col = (a & 31) as u8;
                    assert!(col >= view.0 && col < view.1 && y >= view.2 as usize && y < view.3 as usize, "burst {burst}: a particle out of the view at column {col} line {y}");
                    on += d.count_ones();
                }
            }
            assert!(on <= c.sym("PT_MAX") as u32, "burst {burst}: {on} pixels");
            most = most.max(on);
            if on == 0 && ticks > 0 {
                break;
            }
            let el = 1 + r.u8() % 3;
            // The model: each live particle moves el frames (x, y 8.8 by
            // dx, dy), gone at a side, below line 191 or when its life ends.
            let (tab, max) = (c.sym("PT_TAB"), c.sym("PT_MAX"));
            let want: Vec<(u8, u16, u16)> = (0..max)
                .map(|i| {
                    let e = tab + i * 16;
                    let (mut life, mut x, mut y) = (c.peek(e), c.word(e + 1) as i32, c.word(e + 3) as i32);
                    let (dx, dy) = (c.word(e + 5) as i16 as i32, c.word(e + 7) as i16 as i32);
                    if life != 0 {
                        for _ in 0..el {
                            life -= 1;
                            if life == 0 {
                                break;
                            }
                            let nx = x + dx;
                            if !(0..0x10000).contains(&nx) {
                                life = 0;
                                break;
                            }
                            x = nx;
                            let ny = y + dy;
                            if !(0..0xC000).contains(&ny) {
                                life = 0;
                                break;
                            }
                            y = ny;
                        }
                    }
                    (life, x as u16, y as u16)
                })
                .collect();
            call(&mut c, "pt_tick", el, 0, 0, 0);
            for (i, w) in want.iter().enumerate() {
                let e = tab + i as u16 * 16;
                let got = (c.peek(e), c.word(e + 1), c.word(e + 3));
                let same = if w.0 == 0 { got.0 == 0 } else { got == *w };
                assert!(same, "burst {burst}: particle {i} after pt_tick {el}: {got:?}, the model {w:?}");
            }
            ticks += el as u32;
            // (PT_LIFE to PT_LIFE + 7 frames, and the last elapsed)
            assert!(ticks <= pt_life + 9, "burst {burst}: particles live past PT_LIFE + 7 ({ticks} frames)");
        }
    }
    assert!(most > 5, "particles were drawn ({most} at most)");
}
