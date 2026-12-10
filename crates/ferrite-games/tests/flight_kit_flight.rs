//! Kit's flight model (games/kit/flight.asm, fl_) on a flat Z80
//! against an f64 model of the same equations (FLIGHT.md §4.5, spike
//! S3): cruise, a 30-degree turn, the stall and the take-off agree
//! within 5 %; the step's cost; fl_run's steps for any elapsed pattern;
//! fl_camera's horizon and bands; fl_judge.

use ferrite_games::kit_support::{self, Cpu};
use std::f64::consts::PI;

const STATE: u16 = 0xBC00;
const CRAFT: u16 = 0xBC40;
const VIEWP: u16 = 0xBC60;
const HZP: u16 = 0xBC80;
const RWY: u16 = 0xBD00;

/// Skerry Post's mail plane (the same bytes as games/skerry/data.asm).
pub const TERN: [u8; 18] = [0, 65, 77, 36, 9, 123, 205, 90, 16, 20, 60, 21, 8, 77, 22, 40, 7, 2];

fn program() -> String {
    "
frames  equ $5B00
scr_hi  equ $5B0D
MX_QSQ  equ $A000
MX_SIN  equ $A400
GX_TAB  equ $A800
SD_VARS equ $AD00
SD_ROWS equ $AE00
SD_TRIG equ $B600
FL_VARS equ $B800
WD_VARS equ $B900
        org $6400
start:  jp mx_init
start2: call gx_init
        jp sd_init
        include \"maths.asm\"
        include \"pixel.asm\"
        include \"solid.asm\"
        include \"cells.asm\"
        include \"flight.asm\"
        include \"world.asm\"
code_end:
        assert code_end <= MX_QSQ
"
    .to_string()
}

const RIGHT: u8 = 1;
const LEFT: u8 = 2;
const DOWN: u8 = 4;
const UP: u8 = 8;
const FIRE: u8 = 16;

struct Asm {
    cpu: Cpu,
    cost: Vec<u64>,
}

fn ang(a: f64) -> i32 {
    (a * 65536.0 / 360.0).round() as i32
}

impl Asm {
    fn new() -> Asm {
        let a = kit_support::assemble(&program());
        let mut cpu = Cpu::new(&a);
        cpu.call_sym("start");
        for (i, b) in TERN.iter().enumerate() {
            cpu.poke(CRAFT + i as u16, *b);
        }
        cpu.cpu.ix = STATE;
        cpu.cpu.hl = CRAFT;
        cpu.call_sym("fl_init");
        Asm { cpu, cost: Vec::new() }
    }
    fn set24(&mut self, off: u16, v: f64) {
        let n = (v * 256.0).round() as i32;
        for i in 0..3 {
            self.cpu.poke(STATE + off + i, (n >> (8 * i)) as u8);
        }
    }
    fn get24(&self, off: u16) -> f64 {
        let n = self.cpu.peek(STATE + off) as i32 | (self.cpu.peek(STATE + off + 1) as i32) << 8 | (self.cpu.peek(STATE + off + 2) as i8 as i32) << 16;
        n as f64 / 256.0
    }
    fn setw(&mut self, off: u16, v: i32) {
        self.cpu.poke(STATE + off, v as u8);
        self.cpu.poke(STATE + off + 1, (v >> 8) as u8);
    }
    fn w(&self, off: u16) -> u16 {
        self.cpu.word(STATE + off)
    }
    fn fly(&mut self, s: &Init) {
        self.set24(6, s.h);
        self.setw(9, (s.v * 256.0) as i32);
        self.setw(17, ang(s.the));
        self.cpu.poke(STATE + 25, s.thr);
        self.cpu.poke(STATE + 31, if s.h > 0.0 { 0 } else { 1 });
    }
    fn step(&mut self, keys: u8) -> u8 {
        self.cpu.cpu.ix = STATE;
        self.cpu.set_a(keys);
        self.cpu.cpu.de = 0;
        self.cpu.call_sym("fl_controls");
        self.cpu.cpu.ix = STATE;
        let t = self.cpu.call_sym("fl_step");
        self.cost.push(t);
        self.cpu.a()
    }
    fn obs(&self) -> Obs {
        Obs {
            v: self.w(9) as f64 / 256.0,
            gam: self.w(11) as i16 as f64 * 360.0 / 65536.0,
            psi: self.w(13) as f64 * 360.0 / 65536.0,
            h: self.get24(6),
            trip: self.get24(41).rem_euclid(65536.0),
            ground: self.cpu.peek(STATE + 31) & 1 != 0,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Obs {
    v: f64,
    gam: f64,
    psi: f64,
    h: f64,
    trip: f64,
    ground: bool,
}

struct Init {
    h: f64,
    v: f64,
    the: f64,
    thr: u8,
}

/// The same equations in f64 (radians, m, s), the controls as the asm
/// takes them.
struct Model {
    v: f64,
    gam: f64,
    psi: f64,
    phi: f64,
    the: f64,
    h: f64,
    trip: f64,
    thr: f64,
    ground: bool,
}

const RAD: f64 = 2.0 * PI / 65536.0; // an angle unit

impl Model {
    fn new(s: &Init) -> Model {
        Model { v: s.v, gam: 0.0, psi: 0.0, phi: 0.0, the: ang(s.the) as f64 * RAD, h: s.h, trip: 0.0, thr: s.thr as f64, ground: s.h <= 0.0 }
    }
    fn step(&mut self, keys: u8) -> u8 {
        let c = TERN;
        let (g, dt) = (9.81, 0.04);
        let sr = (keys & RIGHT != 0) as i32 - (keys & LEFT != 0) as i32;
        let (mut sp, mut brakes) = (0, false);
        if keys & FIRE != 0 {
            if keys & UP != 0 {
                self.thr = (self.thr + 4.0).min(255.0);
            }
            if keys & DOWN != 0 {
                self.thr = (self.thr - 4.0).max(0.0);
            }
            brakes = keys & (UP | DOWN) == 0;
        } else {
            sp = (keys & DOWN != 0) as i32 - (keys & UP != 0) as i32;
        }
        let mut ev = 0;
        let target = if self.ground {
            if sr != 0 && self.v >= 2.0 {
                self.psi += sr as f64 * c[10] as f64 * 2.0 * RAD;
            }
            0.0
        } else {
            sr as f64 * c[11] as f64 * 256.0 * RAD
        };
        let rate = c[10] as f64 * 4.0 * RAD;
        self.phi = if (self.phi - target).abs() <= rate { target } else { self.phi - rate * (self.phi - target).signum() };
        self.the += sp as f64 * c[9] as f64 * 4.0 * RAD;
        let (lo, hi) = if self.ground { (0.0, 2731.0 * RAD) } else { (-5461.0 * RAD, 5461.0 * RAD) };
        self.the = self.the.clamp(lo, hi);
        let alpha = (self.the - self.gam).clamp(-3641.0 * RAD, 5461.0 * RAD);
        let mut au = alpha / RAD / 256.0;
        if au > c[4] as f64 {
            au = 2.0 * c[4] as f64 - au;
        }
        let cl = c[2] as f64 / 256.0 + c[3] as f64 / 256.0 * au;
        self.v = self.v.min(160.0);
        let qk = c[1] as f64 / 256.0 * (self.v / 16.0).powi(2);
        let n = qk * cl;
        let dw = qk * (c[5] as f64 / 256.0 + c[6] as f64 / 256.0 * cl * cl) / 16.0;
        let tw = self.thr / 256.0 * (c[7] as f64 / 256.0 - c[8] as f64 / 256.0 * self.v / 16.0).max(0.0);
        let mu = if self.ground { (if brakes { c[13] } else { c[12] }) as f64 / 256.0 } else { 0.0 };
        self.v = (self.v + g * dt * (tw - dw - self.gam.sin() - mu)).max(0.0);
        let k = g * dt / self.v.max(4.0);
        let (sg, cg) = (self.gam.sin(), self.gam.cos());
        self.gam += k * (n * self.phi.cos() - cg);
        let glo = if self.ground { 0.0 } else { -80f64.to_radians() };
        self.gam = self.gam.clamp(glo, 80f64.to_radians());
        self.psi += k * n * self.phi.sin();
        let dist = self.v * dt;
        let hor = dist * cg;
        self.trip += hor;
        self.h += dist * sg;
        if self.h < 0.0 {
            self.h = 0.0;
            if !self.ground {
                self.ground = true;
                ev |= 1;
            }
            self.gam = self.gam.max(0.0);
        } else if self.ground && self.h > 0.0 {
            self.ground = false;
            ev |= 2;
        }
        ev
    }
    fn obs(&self) -> Obs {
        Obs { v: self.v, gam: self.gam.to_degrees(), psi: self.psi.to_degrees().rem_euclid(360.0), h: self.h, trip: self.trip, ground: self.ground }
    }
}

fn within(what: &str, a: f64, m: f64, pct: f64, report: &mut String) {
    let e = if m.abs() < 1e-9 { a.abs() } else { ((a - m) / m).abs() * 100.0 };
    let line = format!("S3 {what}: asm {a:.3}, f64 {m:.3} ({e:.2} %)\n");
    eprint!("{line}");
    report.push_str(&line);
    assert!(e <= pct, "{what}: asm {a} against f64 {m}: {e:.2} % (at most {pct} %)");
}

/// Both models through `steps` steps of `keys(step, obs)`; the asm's
/// observations each step and the model's.
fn both(init: &Init, steps: usize, keys: impl Fn(usize, &Obs) -> u8) -> (Vec<Obs>, Vec<Obs>, Vec<u64>) {
    let mut a = Asm::new();
    a.fly(init);
    let mut m = Model::new(init);
    let (mut oa, mut om) = (Vec::new(), Vec::new());
    for s in 0..steps {
        let ka = keys(s, &a.obs());
        a.step(ka);
        oa.push(a.obs());
        let km = keys(s, &m.obs());
        m.step(km);
        om.push(m.obs());
    }
    (oa, om, a.cost)
}

fn mean(o: &[Obs], f: impl Fn(&Obs) -> f64) -> f64 {
    o.iter().map(f).sum::<f64>() / o.len() as f64
}

#[test]
fn spike_s3_flight_model_against_f64() {
    let mut report = String::new();
    let cruise = Init { h: 300.0, v: 40.0, the: 3.0, thr: 110 };
    // Cruise: 60 s hands off; the last 30 s's mean speed and climb.
    let (a, m, cost) = both(&cruise, 1500, |_, _| 0);
    within("cruise speed, m/s", mean(&a[750..], |o| o.v), mean(&m[750..], |o| o.v), 5.0, &mut report);
    let climb = |o: &[Obs]| (o[o.len() - 1].h - o[750].h) / 30.0;
    within("cruise climb rate, m/s (difference)", climb(&a) - climb(&m), 0.0, 0.5, &mut report);
    // A 30-degree turn: the turn rate over 20 s once banked.
    let (a, m, _) = both(&cruise, 750, |_, _| RIGHT);
    let rate = |o: &[Obs]| {
        let mut d = o[749].psi - o[249].psi;
        if d < 0.0 {
            d += 360.0;
        }
        d / 20.0
    };
    within("turn rate at the bank command, deg/s", rate(&a), rate(&m), 5.0, &mut report);
    // The stall: throttle closed, the nose raised until alpha passes the
    // stall: the speed then.
    let stall = Init { h: 500.0, v: 40.0, the: 2.0, thr: 0 };
    let mut aa = Asm::new();
    aa.fly(&stall);
    let mut mm = Model::new(&stall);
    let (mut va, mut vm) = (None, None);
    for s in 0..2000 {
        let k = if s % 3 == 0 { DOWN } else { 0 };
        if va.is_none() {
            if aa.step(k) & 4 != 0 {
                va = Some(aa.obs().v);
            }
        }
        if vm.is_none() {
            mm.step(k);
            let au = (mm.the - mm.gam) / RAD / 256.0;
            if au > TERN[4] as f64 {
                vm = Some(mm.v);
            }
        }
    }
    within("stall speed, m/s", va.expect("asm: no stall"), vm.expect("f64: no stall"), 5.0, &mut report);
    // Take-off: full throttle from rest, the nose up from v_rot.
    let to = Init { h: 0.0, v: 0.0, the: 0.0, thr: 255 };
    let keys = |_: usize, o: &Obs| if o.v >= TERN[14] as f64 && o.gam < 4.0 && o.h < 5.0 { DOWN } else { 0 };
    let (a, m, _) = both(&to, 2000, keys);
    // (to 10 m: the lift-off itself bounces in both)
    let off = |o: &[Obs]| o.iter().find(|o| o.h >= 10.0).map(|o| o.trip).expect("no climb-out");
    within("take-off distance to 10 m, m", off(&a), off(&m), 5.0, &mut report);
    let mut c = cost.clone();
    c.sort();
    let line = format!("S3 fl_step: median {} T, most {} T, least {} T ({} steps)\n", c[c.len() / 2], c[c.len() - 1], c[0], c.len());
    eprint!("{line}");
    report.push_str(&line);
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("flight-kit");
    if dir.exists() {
        std::fs::write(dir.join("spike-s3.txt"), &report).unwrap();
    }
    assert!(c[c.len() - 1] < 20_000, "fl_step costs {} T", c[c.len() - 1]);
}

/// fl_run: a step for every 2 frames, an odd frame carried, whatever the
/// pattern: the same flight for 1, 2, 3, 4 frames an update.
#[test]
fn fl_run_steps_by_frames() {
    let mut states = Vec::new();
    for pattern in [[2u8, 2, 2, 2], [4, 4, 4, 4], [1, 3, 1, 3], [3, 3, 1, 1]] {
        let mut a = Asm::new();
        a.fly(&Init { h: 200.0, v: 40.0, the: 2.0, thr: 120 });
        let mut frames = 0u32;
        let mut i = 0;
        while frames < 400 {
            let el = pattern[i % 4];
            i += 1;
            frames += el as u32;
            a.cpu.cpu.ix = STATE;
            a.cpu.set_a(el);
            a.cpu.call_sym("fl_run");
        }
        assert_eq!(a.w(32), 200, "{pattern:?}: steps");
        states.push((0..48).map(|k| a.cpu.peek(STATE + k)).collect::<Vec<_>>());
    }
    assert!(states.windows(2).all(|w| w[0] == w[1]), "the same state for every pattern");
}

/// fl_camera: the horizon's roll and offset, the bands ascending with
/// alternating patterns, the basis orthonormal (s0.7); fl_judge.
#[test]
fn fl_camera_and_judge() {
    let mut a = Asm::new();
    a.fly(&Init { h: 50.0, v: 40.0, the: 10.0, thr: 120 });
    a.setw(15, ang(20.0));
    a.set24(41, 1000.0);
    for (i, b) in [6u8, 5, 2, 3, 0, 0].iter().enumerate() {
        a.cpu.poke(VIEWP + i as u16, *b);
    }
    a.cpu.cpu.ix = STATE;
    a.cpu.cpu.hl = HZP;
    a.cpu.cpu.de = VIEWP;
    let t = a.cpu.call_sym("fl_camera");
    let hz: Vec<u8> = (0..17).map(|i| a.cpu.peek(HZP + i)).collect();
    eprintln!("fl_camera {t} T: {hz:?}");
    assert_eq!(hz[0], (ang(20.0) >> 8) as u8);
    let cy = hz[1] as i16 | (hz[2] as i16) << 8;
    let want = 16.0 * 160.0 * 10f64.to_radians().tan();
    assert!((cy as f64 - want).abs() < 20.0, "cy {cy} for {want}");
    assert_eq!(hz[6], 5);
    let b: Vec<u8> = (0..5).map(|k| hz[7 + 2 * k]).collect();
    assert!(b.windows(2).all(|w| w[0] <= w[1]), "bands ascending: {b:?}");
    for k in 0..5 {
        let d = (5 - k) as f64 * 64.0 - (1000.0f64 % 64.0);
        let px = (160.0 * 52.0 / d).min(255.0);
        assert!((b[k] as f64 - px).abs() <= 2.0, "band {k}: {} for {px}", b[k]);
    }
    let pats: Vec<u8> = [hz[5]].into_iter().chain((0..5).map(|k| hz[8 + 2 * k])).collect();
    assert!(pats.windows(2).all(|w| w[0] != w[1]) && pats.iter().all(|p| *p == 2 || *p == 3), "{pats:?}");
    let m: Vec<f64> = (0..9).map(|i| a.cpu.peek(a.cpu.sym("fl_m") + i) as i8 as f64 / 127.0).collect();
    for r in 0..3 {
        let len: f64 = (0..3).map(|c| m[r * 3 + c] * m[r * 3 + c]).sum();
        assert!((len - 1.0).abs() < 0.06, "row {r}: {m:?}");
    }
    // a touchdown at 1 m/s, level: a good landing; at 4 m/s: hard
    for (vs, bank, the, score_min, reason) in [(-256i32, 0u8, 3u8, 90u8, 0u8), (-1024, 0, 3, 0, 1), (-256, 20, 3, 0, 2), (-256, 0, 0xFE, 0, 3)] {
        a.setw(37, vs);
        a.cpu.poke(STATE + 39, bank);
        a.cpu.poke(STATE + 40, the);
        a.cpu.cpu.ix = STATE;
        a.cpu.call_sym("fl_judge");
        let (s, r) = (a.cpu.a(), a.cpu.cpu.de as u8);
        eprintln!("fl_judge sink {vs} bank {bank} pitch {the}: score {s} reason {r}");
        assert!(s >= score_min && s <= 100 && r == reason, "score {s} reason {r}");
    }
}

#[test]
#[ignore]
fn debug_takeoff() {
    let to = Init { h: 0.0, v: 0.0, the: 0.0, thr: 255 };
    let keys = |_: usize, o: &Obs| if o.v >= TERN[14] as f64 { DOWN } else { 0 };
    let (a, m, _) = both(&to, 400, keys);
    for s in (0..400).step_by(20) {
        eprintln!("{s}: asm v {:.2} gam {:.2} h {:.2} trip {:.1} g {} | f64 v {:.2} gam {:.2} h {:.2} trip {:.1} g {}", a[s].v, a[s].gam, a[s].h, a[s].trip, a[s].ground, m[s].v, m[s].gam, m[s].h, m[s].trip, m[s].ground);
    }
}

/// wd_ground: a runway seen on the approach projects where an f64
/// camera puts it (within the s0.7 basis's error), clipped at the near
/// plane when the aircraft is over it; wd_runway's frame.
#[test]
fn wd_ground_projects_and_clips() {
    let mut a = Asm::new();
    a.cpu.call_sym("start2");
    for (i, b) in [0u8, 0, 32, 128].iter().enumerate() {
        a.cpu.poke(VIEWP + 0x10 + i as u16, *b);
    }
    a.cpu.cpu.hl = VIEWP + 0x10;
    a.cpu.call_sym("sd_view");
    for (i, b) in [6u8, 0, 2, 3, 0, 0].iter().enumerate() {
        a.cpu.poke(VIEWP + i as u16, *b);
    }
    // the runway: 4000..4020 m east, 3000..3600 m north
    let corners = [(4000u16, 3000u16), (4020, 3000), (4020, 3600), (4000, 3600)];
    for (i, b) in [4u8, 1, 0xAA, 0x0F, 0x1C, 0x0D, 0x2C, 0x01].iter().enumerate() {
        a.cpu.poke(RWY + i as u16, *b); // n, pattern, centre (4010, 3356), r 300
    }
    for (i, (x, y)) in corners.iter().enumerate() {
        a.cpu.poke(RWY + 8 + 4 * i as u16, *x as u8);
        a.cpu.poke(RWY + 9 + 4 * i as u16, (*x >> 8) as u8);
        a.cpu.poke(RWY + 10 + 4 * i as u16, *y as u8);
        a.cpu.poke(RWY + 11 + 4 * i as u16, (*y >> 8) as u8);
    }
    for (ex, ey, eh, psi, the, phi, clipped) in [
        (4010.0, 2000.0, 60.0, 0.0, -3.0, 0.0, false),
        (3900.0, 2500.0, 100.0, 10.0, 0.0, 10.0, false),
        (4010.0, 3100.0, 3.0, 0.0, 0.0, 0.0, true),
        (4010.0, 4500.0, 100.0, 0.0, 0.0, 0.0, true),
    ] {
        a.set24(0, ex);
        a.set24(3, ey);
        a.set24(6, eh - 2.0);
        a.setw(13, ang(psi));
        a.setw(17, ang(the));
        a.setw(15, ang(phi));
        a.cpu.cpu.ix = STATE;
        a.cpu.cpu.hl = HZP;
        a.cpu.cpu.de = VIEWP;
        a.cpu.call_sym("fl_camera");
        a.cpu.cpu.hl = RWY;
        let t = a.cpu.call_sym("wd_ground");
        let out = a.cpu.sym("wd_out");
        let n = a.cpu.peek(out) as usize;
        let got: Vec<(i16, i16)> = (0..n).map(|i| (a.cpu.word(out + 2 + 4 * i as u16) as i16, a.cpu.word(out + 4 + 4 * i as u16) as i16)).collect();
        // the f64 camera (the asm's basis from the angles' high bytes)
        let r = |d: f64| ((ang(d) >> 8) as f64 * 360.0 / 256.0).to_radians();
        let (sp, cp, st, ct, sf, cf) = (r(psi).sin(), r(psi).cos(), r(the).sin(), r(the).cos(), r(phi).sin(), r(phi).cos());
        let f = [sp * ct, cp * ct, st];
        let rt = [cf * cp + sf * st * sp, -cf * sp + sf * st * cp, -sf * ct];
        let u = [sf * cp - cf * st * sp, -sf * sp - cf * st * cp, cf * ct];
        let cam: Vec<(f64, f64, f64)> = corners
            .iter()
            .map(|(x, y)| {
                let d = [*x as f64 - ex, *y as f64 - ey, -eh];
                let dot = |m: [f64; 3]| m[0] * d[0] + m[1] * d[1] + m[2] * d[2];
                (dot(rt), dot(u), dot(f))
            })
            .collect();
        eprintln!("wd_ground {t} T, {n} vertices {got:?}; camera {cam:?}");
        if ey > 4000.0 {
            assert!(!a.cpu.zero() == false || t < 5000, "behind: {t} T");
            assert!(t < 5000, "behind the eye: culled at once ({t} T)");
            continue;
        }
        if clipped {
            assert!(n >= 3 && n <= 5, "{n}");
            assert!(got.iter().any(|p| p.1 > 128), "the near edge below the view: {got:?}");
            continue;
        }
        assert_eq!(n, 4);
        for (i, (x, y, z)) in cam.iter().enumerate() {
            let (sx, sy) = (128.0 + 160.0 * x / z, 64.0 - 160.0 * y / z);
            let (gx, gy) = (got[i].0 as f64, got[i].1 as f64);
            let tol = 3.0 + 0.04 * ((sx - 128.0).abs() + (sy - 64.0).abs());
            assert!((gx - sx).abs() <= tol && (gy - sy).abs() <= tol, "corner {i}: asm ({gx}, {gy}), f64 ({sx:.1}, {sy:.1})");
        }
    }
    // wd_runway: threshold (4010, 3000), heading 0, 20 x 600
    for (i, b) in [0xAAu8, 0x0F, 0xB8, 0x0B, 0, 20, 0x58, 0x02].iter().enumerate() {
        a.cpu.poke(RWY + 0x40 + i as u16, *b);
    }
    for (x, y, on, along, across) in [(4012.0, 3100.0, 1u8, 100i16, 2i16), (4030.0, 3100.0, 0, 100, 20), (4010.0, 2990.0, 0, -10, 0)] {
        a.set24(0, x);
        a.set24(3, y);
        a.cpu.cpu.ix = STATE;
        a.cpu.cpu.hl = RWY + 0x40;
        a.cpu.call_sym("wd_runway");
        let (o, b, d) = (a.cpu.a(), a.cpu.cpu.bc as i16, a.cpu.cpu.de as i16);
        assert!(o == on && (b - along).abs() <= 2 && (d - across).abs() <= 1, "({x}, {y}): on {o} along {b} across {d}");
    }
}
