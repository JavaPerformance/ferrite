//! Kit (flight simulation, docs/kit/FLIGHT.md): the solid view
//! (games/kit/solid.asm) against its exact model
//! (ferrite_games::flight_kit::solid) on a flat Z80: random horizons (level,
//! banked, inverted, every band count, both screens) and polygons give the
//! same screens byte for byte, and the same rows written; then the
//! spikes' costs (S1, S2: FLIGHT.md §4.10); the view in cells
//! (games/kit/cells.asm: sd_cells against its exact model below, sd_cpoly
//! against the cells' centres) and its costs.

use ferrite_games::kit_support::{self, Cpu, Rng};
use ferrite_games::flight_kit::solid::{Hz, Solid};

const HZ: u16 = 0xB900;
const POLY: u16 = 0xB940;
const PATS: u16 = 0xBA00;
const VIEW: u16 = 0xBA80;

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
        org $7000
start:  call mx_init
        call gx_init
        jp sd_init
        include \"maths.asm\"
        include \"pixel.asm\"
        include \"solid.asm\"
        include \"cells.asm\"
code_end:
        assert code_end <= MX_QSQ
"
    .to_string()
}

/// Patterns: sky clear, then dithers and stripes (the game's kind).
pub fn patterns() -> [[u8; 8]; 16] {
    let mut p = [[0u8; 8]; 16];
    let rows = |a: u8, b: u8| [a, b, a, b, a, b, a, b];
    p[1] = [0xFF; 8];
    p[2] = rows(0xAA, 0x55);
    p[3] = rows(0x88, 0x22);
    p[4] = rows(0xEE, 0xBB);
    p[5] = [0x80, 0, 0x08, 0, 0x80, 0, 0x08, 0];
    p[6] = [0xFF, 0, 0xFF, 0, 0xFF, 0, 0xFF, 0];
    p[7] = [0x11, 0x22, 0x44, 0x88, 0x11, 0x22, 0x44, 0x88];
    for (i, q) in p.iter_mut().enumerate().skip(8) {
        for (r, b) in q.iter_mut().enumerate() {
            *b = (i as u8).wrapping_mul(37).rotate_left(r as u32) ^ (r as u8 * 17);
        }
    }
    p
}

struct Rig {
    cpu: Cpu,
    model: Solid,
}

fn rig(view: [u8; 4]) -> Rig {
    let a = kit_support::assemble(&program());
    let mut cpu = Cpu::new(&a);
    cpu.call_sym("start");
    let trig = cpu.sym("SD_TRIG");
    let mut csc = [0u16; 65];
    let mut cot = [0u16; 65];
    for q in 0..65u16 {
        csc[q as usize] = cpu.word(trig + 2 * q);
        cot[q as usize] = cpu.word(trig + 256 + 2 * q);
    }
    let pats = patterns();
    for (p, rows) in pats.iter().enumerate() {
        for (r, b) in rows.iter().enumerate() {
            cpu.poke(PATS + p as u16 * 8 + r as u16, *b);
        }
    }
    cpu.cpu.hl = PATS;
    cpu.call_sym("sd_patterns");
    for (i, b) in view.iter().enumerate() {
        cpu.poke(VIEW + i as u16, *b);
    }
    cpu.cpu.hl = VIEW;
    cpu.call_sym("sd_view");
    let mut model = Solid::new(csc, cot);
    model.pat = pats;
    model.view(view[0], view[1], view[2], view[3]);
    Rig { cpu, model }
}

impl Rig {
    fn screen(&self, scr: usize) -> Vec<u8> {
        let base = if scr == 1 { 0xC000 } else { 0x4000 };
        (0..6144).map(|i| self.cpu.peek(base + i as u16)).collect()
    }
    fn set_screen(&mut self, scr: usize) {
        let hi = if scr == 1 { 0xC0 } else { 0x40 };
        self.cpu.poke(0x5B0D, hi);
        self.cpu.set_a(hi);
        self.cpu.call_sym("gx_target");
    }
    fn horizon(&mut self, hz: &Hz, scr: usize, mem: &mut [u8]) -> u64 {
        self.set_screen(scr);
        for (i, b) in hz.bytes().iter().enumerate() {
            self.cpu.poke(HZ + i as u16, *b);
        }
        self.cpu.cpu.hl = HZ;
        let t = self.cpu.call_sym("sd_horizon");
        self.model.horizon(hz, scr, mem);
        t
    }
    fn poly(&mut self, pat: u8, v: &[(i16, i16)], scr: usize, mem: &mut [u8]) -> (bool, u64) {
        self.set_screen(scr);
        self.cpu.poke(POLY, v.len() as u8);
        self.cpu.poke(POLY + 1, pat);
        for (i, (x, y)) in v.iter().enumerate() {
            let at = POLY + 2 + 4 * i as u16;
            self.cpu.poke(at, *x as u8);
            self.cpu.poke(at + 1, (*x >> 8) as u8);
            self.cpu.poke(at + 2, *y as u8);
            self.cpu.poke(at + 3, (*y >> 8) as u8);
        }
        self.cpu.cpu.hl = POLY;
        let t = self.cpu.call_sym("sd_poly");
        let drawn = !self.cpu.zero();
        let m = self.model.poly(v.len() as u8, pat, v, scr, mem);
        assert_eq!(drawn, m, "sd_poly drawn {v:?}");
        (drawn, t)
    }
}

fn random_hz(r: &mut Rng) -> Hz {
    let roll = match r.u8() % 4 {
        0 => 0,
        1 => 128,
        2 => r.u8() % 24 + 232,
        _ => r.u8(),
    };
    let nb = r.u8() % 6;
    let mut bands = [(0u8, 0u8); 5];
    let mut d = 0u8;
    for b in bands.iter_mut().take(nb as usize) {
        d = d.saturating_add(r.u8() % 60 + 1);
        *b = (d, r.u8() % 16);
    }
    let cy = match r.u8() % 4 {
        0 => (r.u16() % 2048) as i16 - 1024,
        1 => (r.u16() as i16) / 2,
        _ => (r.u16() % 512) as i16 - 256,
    };
    Hz { roll, cy, flags: if r.u8() % 16 == 0 { 2 } else { 0 }, sky: r.u8() % 16, ground: r.u8() % 16, bands, nbands: nb }
}

fn random_poly(r: &mut Rng) -> Vec<(i16, i16)> {
    // a convex polygon: points on an ellipse in angle order
    let n = 3 + r.u8() as usize % 6;
    let cx = (r.u16() % 600) as i32 - 172;
    let cy = (r.u16() % 400) as i32 - 100;
    let rx = (r.u16() % 300) as i32 + 1;
    let ry = (r.u16() % 200) as i32 + 1;
    let mut a: Vec<f64> = (0..n).map(|_| r.u16() as f64 / 65536.0 * std::f64::consts::TAU).collect();
    a.sort_by(|x, y| x.partial_cmp(y).unwrap());
    a.iter().map(|t| ((cx + (rx as f64 * t.cos()) as i32) as i16, (cy + (ry as f64 * t.sin()) as i32) as i16)).collect()
}

#[test]
fn solid_equals_its_model() {
    for view in [[0u8, 0, 32, 128], [0, 8, 32, 96], [4, 16, 24, 100]] {
        let mut g = rig(view);
        let mut mem = [g.screen(0), g.screen(1)];
        let mut r = Rng(0x5EED_0007 ^ view[1] as u64);
        for n in 0..1000 {
            let scr = (n / 3) % 2;
            if r.u8() % 3 == 0 {
                let v = random_poly(&mut r);
                let pat = r.u8() % 16;
                g.poly(pat, &v, scr, &mut mem[scr]);
                assert!(g.screen(scr) == mem[scr], "view {view:?} scene {n}: polygon {v:?} differs");
            }
            let hz = random_hz(&mut r);
            g.horizon(&hz, scr, &mut mem[scr]);
            let got = g.screen(scr);
            if got != mem[scr] {
                let bad = (0..6144).find(|&i| got[i] != mem[scr][i]).unwrap();
                let y = ((bad >> 5) & 0xC0) | ((bad >> 8) & 7) | ((bad >> 2) & 0x38);
                let rr = y - view[1] as usize;
                let rows = g.cpu.sym("SD_ROWS");
                let pk = |o: u16| g.cpu.peek(rows + o + rr as u16);
                eprintln!("row {rr}: asm sig {:02X} right {:02X} splits {:?}; model {}", pk(0), pk(0x80), [(pk(0x200), pk(0x280)), (pk(0x300), pk(0x380)), (pk(0x400), pk(0x480))], g.model.last[rr]);
                let vars = g.cpu.sym("SD_VARS");
                eprintln!("vars {:02X?}", (0x20..0x50).map(|o| g.cpu.peek(vars + o)).collect::<Vec<_>>());
                panic!("view {view:?} scene {n} screen {scr}: {hz:?} differs at offset {bad:04X}: {:02X} model {:02X}", got[bad], mem[scr][bad]);
            }
            assert_eq!(g.cpu.peek(g.cpu.sym("sd_written")), g.model.written, "scene {n}: rows written");
        }
    }
}

/// Spike S1 and S2 (FLIGHT.md §4.10) on the flat Z80 (uncontended T):
/// the horizon every row, level and banked; a cruise with three bands
/// sliding (rows skipped), level and in a steady 30-degree turn; a
/// runway polygon close up and far. The numbers go to docs/kit/K7.md.
#[test]
fn spike_s1_s2_costs() {
    let mut g = rig([0, 0, 32, 128]);
    let mut mem = [g.screen(0), g.screen(1)];
    let bands = |phase: u8| {
        // three band edges sliding towards the viewer (a 16-update cycle)
        let mut b = [(0u8, 0u8); 5];
        let base = [6u8, 14, 30];
        for (i, e) in b.iter_mut().take(3).enumerate() {
            *e = (base[i] + (phase as u16 * base[i] as u16 / 16) as u8, [2u8, 3, 2][i]);
        }
        b
    };
    let hz = |roll: u8, cy: i16, flags: u8, phase: u8| Hz { roll, cy, flags, sky: 0, ground: 4, bands: bands(phase), nbands: 3 };
    let mut out = String::new();
    let mut line = |name: &str, v: &[u64]| {
        let avg = v.iter().sum::<u64>() as f64 / v.len() as f64;
        let s = format!("{name}: average {avg:.0} T, most {} T, least {} T ({} calls)\n", v.iter().max().unwrap(), v.iter().min().unwrap(), v.len());
        eprint!("{s}");
        out += &s;
    };
    // every row (SD_ALL), horizon only and with 3 bands
    for (roll, name) in [(0u8, "level"), (21, "banked 30 deg"), (128, "inverted")] {
        let mut v = Vec::new();
        let mut v3 = Vec::new();
        for n in 0..20 {
            let mut h = hz(roll, 16 * (n as i16 - 10), 2, 0);
            h.nbands = 0;
            v.push(g.horizon(&h, n % 2, &mut mem[n % 2]));
            v3.push(g.horizon(&hz(roll, 16 * (n as i16 - 10), 2, n as u8), n % 2, &mut mem[n % 2]));
        }
        line(&format!("S1 every row, horizon only, {name}"), &v);
        line(&format!("S1 every row, 3 bands, {name}"), &v3);
    }
    // cruise: bands slide, pitch wobbles a little; both screens alternate
    for (roll, name) in [(0u8, "level"), (21, "steady 30-degree turn")] {
        let mut v = Vec::new();
        for n in 0..200 {
            let cy = 8 * ((n / 25) % 3) as i16;
            v.push(g.horizon(&hz(roll, cy, 0, (n % 16) as u8), n % 2, &mut mem[n % 2]));
        }
        line(&format!("S1 cruise, 3 bands sliding, rows skipped, {name}"), &v);
    }
    // S2: a runway as a trapezoid close up (the roll) and far
    let mut v = Vec::new();
    for n in 0..10 {
        g.horizon(&hz(0, 0, 0, 0), n % 2, &mut mem[n % 2]);
        let (_, t) = g.poly(6, &[(100, 64), (156, 64), (255, 127), (0, 127)], n % 2, &mut mem[n % 2]);
        v.push(t);
    }
    line("S2 runway close up (64 rows, the whole width at the bottom)", &v);
    let mut v = Vec::new();
    for n in 0..10 {
        g.horizon(&hz(0, 0, 0, 0), n % 2, &mut mem[n % 2]);
        let (_, t) = g.poly(6, &[(126, 66), (130, 66), (133, 70), (123, 70)], n % 2, &mut mem[n % 2]);
        v.push(t);
    }
    line("S2 distant field (5 rows)", &v);
    let mut v = Vec::new();
    for n in 0..10 {
        let (d, t) = g.poly(6, &[(-300, -200), (-250, -200), (-250, -150), (-300, -150)], n % 2, &mut mem[n % 2]);
        assert!(!d);
        v.push(t);
    }
    line("S2 a field out of view", &v);
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("flight-kit");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("spike-s1-s2.txt"), out).unwrap();
}

#[test]
#[ignore]
fn debug_one() {
    let view = [0u8, 0, 32, 128];
    let mut g = rig(view);
    let mut mem = [g.screen(0), g.screen(1)];
    let mut r = Rng(0x5EED_0007 ^ view[1] as u64);
    let v = g.cpu.sym("SD_VARS");
    for n in 0..280 {
        let scr = (n / 3) % 2;
        if r.u8() % 3 == 0 {
            let pv = random_poly(&mut r);
            let pat = r.u8() % 16;
            g.poly(pat, &pv, scr, &mut mem[scr]);
        }
        let hz = random_hz(&mut r);
        if n >= 278 {
            eprintln!("scene {n}: {hz:?}");
        }
        g.horizon(&hz, scr, &mut mem[scr]);
        if n >= 278 {
            eprintln!("w {:02X?} step {:02X?} csc {:04X} cot {:04X} lo hi {} {} t {:04X}", (0..3).map(|i| g.cpu.peek(v + 0x44 + i)).collect::<Vec<_>>(), (0..3).map(|i| g.cpu.peek(v + 0x47 + i)).collect::<Vec<_>>(), g.cpu.word(v + 0x4A), g.cpu.word(v + 0x4C), g.cpu.peek(v + 0x0D), g.cpu.peek(v + 0x0E), g.cpu.word(v + 0x4E));
            eprintln!("model {}", g.model.last[1]);
        }
    }
}

/// Where sd_horizon's time goes (by label), for tuning.
#[test]
#[ignore]
fn profile_horizon() {
    let mut g = rig([0, 0, 32, 128]);
    let syms: Vec<(String, u16)> = {
        let mut v: Vec<(String, u16)> = g.cpu.symbols.iter().filter(|(n, _)| n.starts_with("sd")).map(|(n, a)| (n.clone(), *a)).collect();
        v.sort_by_key(|x| x.1);
        v
    };
    for (roll, nb) in [(21u8, 0u8), (21, 3), (0, 3)] {
        let hz = Hz { roll, cy: 32, flags: 2, sky: 0, ground: 4, bands: [(6, 2), (14, 3), (30, 2), (0, 0), (0, 0)], nbands: nb };
        for (i, b) in hz.bytes().iter().enumerate() {
            g.cpu.poke(HZ + i as u16, *b);
        }
        g.cpu.poke(0x5B0D, 0x40);
        let at = g.cpu.sym("sd_horizon");
        g.cpu.cpu.hl = HZ;
        g.cpu.cpu.sp = kit_support::STACK - 2;
        g.cpu.poke(kit_support::STACK - 2, kit_support::SENTINEL as u8);
        g.cpu.poke(kit_support::STACK - 1, 0);
        g.cpu.cpu.pc = at;
        let mut by: std::collections::BTreeMap<String, u64> = Default::default();
        while g.cpu.cpu.pc != kit_support::SENTINEL {
            let pc = g.cpu.cpu.pc;
            let t0 = g.cpu.bus.t;
            g.cpu.cpu.step(&mut g.cpu.bus);
            let name = syms.iter().rev().find(|(_, a)| *a <= pc).map(|x| x.0.clone()).unwrap_or_default();
            *by.entry(name).or_default() += g.cpu.bus.t - t0;
        }
        let mut v: Vec<_> = by.into_iter().collect();
        v.sort_by_key(|x| std::cmp::Reverse(x.1));
        eprintln!("roll {roll} bands {nb}: {:?}", &v[..v.len().min(12)]);
    }
}

/// sd_cells' exact model: the attributes (768) and pixels (6144) of the
/// screen at `scr` after sd_cells(roll, cy) on the view (c0, y0, nc, nr).
fn cells_model(roll: u8, cy: i16, view: [u8; 4], col: [u8; 3], attrs: &mut [u8], pix: &mut [u8]) {
    const TAN: [i32; 33] = [
        0, 6, 13, 19, 25, 32, 38, 44, 51, 57, 64, 71, 78, 85, 92, 99, 106, 113, 121, 129, 137, 145, 153, 162, 171, 180, 190, 200, 210, 221,
        232, 244, 256,
    ];
    let [c0, y0, nc, nr] = view.map(|v| v as i32);
    let (nk, r0) = (nr >> 3, y0 >> 3);
    let neg = roll & 0x80 != 0;
    let a = if neg { roll.wrapping_neg() } else { roll };
    let t = TAN[a.min(32) as usize];
    let paint = |attrs: &mut [u8], j: i32, ks: i32, kg: i32| {
        for k in 0..nk {
            attrs[((r0 + k) * 32 + c0 + j) as usize] = if k < ks { col[0] } else if k < kg { col[2] } else { col[1] };
        }
    };
    let clamp = |g: i32| (g - 64).clamp(0, nr);
    let at = |r: i32, c: i32| {
        let y = y0 + r;
        (((y & 0xC0) << 5) | ((y & 7) << 8) | ((y & 0x38) << 2) | c) as usize
    };
    if t == 0 {
        let y = 16 * cy as i32 + 128 * nr + 64 * 256 + 128;
        let g = if y < 0 { 0 } else if y >= 65536 { 255 } else { y >> 8 };
        let rg = clamp(g);
        let (ks, kg) = (rg >> 3, (rg + 7) >> 3);
        for j in 0..nc {
            paint(attrs, j, ks, kg);
            if kg > ks {
                for r in 8 * ks..8 * ks + 8 {
                    pix[at(r, c0 + j)] = if r < rg { 0 } else { 0xFF };
                }
            }
        }
        return;
    }
    let masks: Vec<u8> = (0..9).map(|k| if neg { (0xFF00u16 >> k) as u8 } else { ((1u16 << k) - 1) as u8 }).collect();
    let d: Vec<u16> = (0..8).map(|k| (((7 * t) >> 1) - 128 - k * t) as u16).collect();
    let mut y = 16 * cy as i32 + 128 * nr + 64 * 256 + if neg { -1 } else { 1 } * (4 * nc - 4) * t;
    let step = if neg { 8 * t } else { -8 * t };
    for j in 0..nc {
        let yb: u16 = if y < 0 || (0..8 * 256).contains(&y) {
            8 * 256
        } else if y >= 247 * 256 {
            247 * 256
        } else {
            y as u16
        };
        let g: Vec<i32> = d.iter().map(|dk| (yb.wrapping_sub(*dk) >> 8) as i32).collect();
        let (ks, kg) = (clamp(g[0]) >> 3, (clamp(g[7]) + 7) >> 3);
        paint(attrs, j, ks, kg);
        for r in 8 * ks..8 * kg {
            let n = g.iter().filter(|gk| **gk < r + 65).count();
            pix[at(r, c0 + j)] = masks[n];
        }
        y += step;
    }
}

#[test]
fn cells_equal_their_model() {
    let mut r = Rng(0x5EA5);
    let col = [0x6D, 0x49, 0x69];
    let mut worst = (0u64, 0u64);
    for view in [[0u8, 0, 32, 128], [2, 8, 28, 96], [4, 16, 16, 64]] {
        let mut g = rig(view);
        g.set_screen(0);
        for case in 0..120 {
            let roll = match case {
                0 => 0,
                1 => 32,
                2 => 224,
                3 => 40,
                4 => 128,
                _ => match r.u8() % 3 {
                    0 => 0,
                    1 => r.u8() % 33,
                    _ => (r.u8() % 33).wrapping_neg(),
                },
            };
            let cy = match r.u8() % 4 {
                0 => (r.u8() as i16 - 128) * 4,
                1 => (r.u8() as i16 - 128) * 16,
                2 => (r.u16() as i16) / 2,
                _ => r.u16() as i16,
            };
            for i in 0..6912u16 {
                g.cpu.poke(0x4000 + i, r.u8());
            }
            let mut pix: Vec<u8> = (0..6144).map(|i| g.cpu.peek(0x4000 + i as u16)).collect();
            let mut attrs: Vec<u8> = (0..768).map(|i| g.cpu.peek(0x5800 + i as u16)).collect();
            for (i, b) in [roll, cy as u8, (cy >> 8) as u8].iter().enumerate() {
                g.cpu.poke(HZ + i as u16, *b);
            }
            for (i, b) in col.iter().enumerate() {
                g.cpu.poke(PATS + i as u16, *b);
            }
            g.cpu.cpu.hl = HZ;
            g.cpu.cpu.de = PATS;
            let t = g.cpu.call_sym("sd_cells");
            let slot = if roll == 0 { &mut worst.0 } else { &mut worst.1 };
            *slot = (*slot).max(t);
            cells_model(roll, cy, view, col, &mut attrs, &mut pix);
            let got_a: Vec<u8> = (0..768).map(|i| g.cpu.peek(0x5800 + i as u16)).collect();
            let got_p = g.screen(0);
            if let Some(i) = (0..768).find(|&i| got_a[i] != attrs[i]) {
                panic!("view {view:?} roll {roll} cy {cy}: attribute {i} (row {}, col {}) {:02X}, the model {:02X}", i / 32, i % 32, got_a[i], attrs[i]);
            }
            if let Some(i) = (0..6144).find(|&i| got_p[i] != pix[i]) {
                panic!("view {view:?} roll {roll} cy {cy}: pixel byte {i:04X} {:02X}, the model {:02X}", got_p[i], pix[i]);
            }
        }
    }
    eprintln!("sd_cells (32 x 16 cells at most): level {} T, banked {} T at most", worst.0, worst.1);
    assert!(worst.0 < 25_000, "level: {} T", worst.0);
    assert!(worst.1 < 100_000, "banked: {} T", worst.1);
}

/// sd_cpoly against its exact model (flight_kit::solid::cpoly): random
/// screens (cells of one colour and of two, as sd_cells and earlier
/// polygons leave them), then up to three random polygons each (some far
/// beyond the view, some slivers), on 3 views: the whole screen equal,
/// attributes and pixels; and the costs.
#[test]
fn cpoly_equals_its_model() {
    let mut r = Rng(0xC0FF);
    let (mut most, mut sum, mut calls) = (0u64, 0u64, 0u64);
    for view in [[0u8, 0, 32, 128], [2, 8, 28, 96], [4, 16, 16, 64]] {
        let mut g = rig(view);
        g.set_screen(0);
        for case in 0..150 {
            for i in 0..6144u16 {
                g.cpu.poke(0x4000 + i, r.u8());
            }
            for i in 0..768u16 {
                let c = r.u8() & 7;
                let a = if r.u8() & 1 == 0 { 0x40 | c << 3 | c } else { r.u8() & 0x7F };
                g.cpu.poke(0x5800 + i, a);
            }
            let mut pix: Vec<u8> = (0..6144).map(|i| g.cpu.peek(0x4000 + i as u16)).collect();
            let mut attrs: Vec<u8> = (0..768).map(|i| g.cpu.peek(0x5800 + i as u16)).collect();
            for _ in 0..1 + r.u8() % 3 {
                let (cx, cy) = (r.u8() as f64 + if r.u8() & 3 == 0 { (r.u8() as f64 - 128.0) * 20.0 } else { 0.0 }, r.u8() as f64 * 0.6);
                let rad = match r.u8() % 4 {
                    0 => 1.0 + r.u8() as f64 / 16.0,
                    1 => 6.0 + r.u8() as f64 * 20.0,
                    _ => 6.0 + r.u8() as f64 * 0.5,
                };
                let squash = if r.u8() & 1 == 0 { 0.7 } else { 0.08 };
                let n = 3 + r.u8() as usize % 6;
                let a0 = r.u8() as f64 / 40.0;
                let v: Vec<(i16, i16)> = (0..n)
                    .map(|i| {
                        let a = a0 + i as f64 * std::f64::consts::TAU / n as f64;
                        ((cx + rad * a.cos()).clamp(-12000.0, 12000.0) as i16, (cy + rad * squash * a.sin()).clamp(-12000.0, 12000.0) as i16)
                    })
                    .collect();
                let c = r.u8() & 7;
                let colour = (r.u8() & 0x40) | c << 3 | c;
                g.cpu.poke(POLY, v.len() as u8);
                for (i, (x, y)) in v.iter().enumerate() {
                    let at = POLY + 2 + 4 * i as u16;
                    g.cpu.poke(at, *x as u8);
                    g.cpu.poke(at + 1, (*x >> 8) as u8);
                    g.cpu.poke(at + 2, *y as u8);
                    g.cpu.poke(at + 3, (*y >> 8) as u8);
                }
                g.cpu.cpu.hl = POLY;
                g.cpu.set_a(colour);
                let t = g.cpu.call_sym("sd_cpoly");
                let drawn = !g.cpu.zero();
                let m = g.model.cpoly(v.len() as u8, &v, colour, &mut attrs, &mut pix);
                assert_eq!(drawn, m, "view {view:?} case {case}: drawn {v:?}");
                if drawn {
                    most = most.max(t);
                    sum += t;
                    calls += 1;
                }
                let got_a: Vec<u8> = (0..768).map(|i| g.cpu.peek(0x5800 + i as u16)).collect();
                let got_p = g.screen(0);
                if let Some(i) = (0..768).find(|&i| got_a[i] != attrs[i]) {
                    panic!("view {view:?} case {case} {v:?} colour {colour:02X}: attribute {i} (row {}, col {}) {:02X}, the model {:02X}", i / 32, i % 32, got_a[i], attrs[i]);
                }
                if let Some(i) = (0..6144).find(|&i| got_p[i] != pix[i]) {
                    panic!("view {view:?} case {case} {v:?} colour {colour:02X}: pixel byte {i:04X} {:02X}, the model {:02X}", got_p[i], pix[i]);
                }
            }
        }
    }
    eprintln!("sd_cpoly: {calls} polygons drawn, {} T average, {most} T at most", sum / calls.max(1));
}

/// sd_cpoly's look on a plain background: a rectangle's inside cells
/// whole, its edges exact pixels; the costs of a rectangle of 66 cells and
/// of a wide, low island near the horizon.
#[test]
fn cpoly_edges_are_pixels() {
    let mut g = rig([0, 0, 32, 128]);
    g.set_screen(0);
    let call = |g: &mut Rig, v: &[(i16, i16)], attr: u8| -> (bool, u64, Vec<u8>, Vec<u8>) {
        for i in 0..768u16 {
            g.cpu.poke(0x5800 + i, 0x6D);
        }
        g.cpu.poke(POLY, v.len() as u8);
        for (i, (x, y)) in v.iter().enumerate() {
            let at = POLY + 2 + 4 * i as u16;
            g.cpu.poke(at, *x as u8);
            g.cpu.poke(at + 1, (*x >> 8) as u8);
            g.cpu.poke(at + 2, *y as u8);
            g.cpu.poke(at + 3, (*y >> 8) as u8);
        }
        g.cpu.cpu.hl = POLY;
        g.cpu.set_a(attr);
        let t = g.cpu.call_sym("sd_cpoly");
        (!g.cpu.zero(), t, (0..768).map(|i| g.cpu.peek(0x5800 + i as u16)).collect(), g.screen(0))
    };
    // a rectangle 20..100 x 20..60: cells 3..11 x 3..6 whole, the ring round them its edges
    let (drawn, t, a, p) = call(&mut g, &[(20, 20), (100, 20), (100, 60), (20, 60)], 0x64);
    assert!(drawn);
    for k in 0..16 {
        for j in 0..32 {
            let want = if (3..=11).contains(&j) && (3..=6).contains(&k) {
                0x64
            } else if (2..=12).contains(&j) && (2..=7).contains(&k) {
                0x6C
            } else {
                0x6D
            };
            assert_eq!(a[k * 32 + j], want, "rectangle: cell {j},{k}");
        }
    }
    let o = ferrite_games::flight_kit::solid::offset;
    assert_eq!(p[o(2, 20)], 0x0F, "left edge");
    assert_eq!(p[o(12, 20)], 0xF8, "right edge");
    assert_eq!(p[o(5, 19)], 0x00, "above the top");
    assert_eq!(p[o(5, 20)], 0xFF, "the top");
    eprintln!("sd_cpoly: a rectangle of 66 cells (40 whole) {t} T");
    let (_, t, _, _) = call(&mut g, &[(10, 62), (130, 58), (250, 63), (240, 69), (20, 70)], 0x64);
    eprintln!("sd_cpoly: a low island 240 x 12 px {t} T");
}

/// Where sd_cpoly's time goes (by label), for tuning.
#[test]
#[ignore]
fn profile_cpoly() {
    let mut g = rig([0, 0, 32, 128]);
    let syms: Vec<(String, u16)> = {
        let mut v: Vec<(String, u16)> =
            g.cpu.symbols.iter().filter(|(n, _)| n.starts_with("sd") || n.starts_with("mx")).map(|(n, a)| (n.clone(), *a)).collect();
        v.sort_by_key(|x| x.1);
        v
    };
    for v in [vec![(20i16, 20i16), (100, 20), (100, 60), (20, 60)], vec![(10, 62), (130, 58), (250, 63), (240, 69), (20, 70)]] {
        g.cpu.poke(POLY, v.len() as u8);
        for (i, (x, y)) in v.iter().enumerate() {
            let at = POLY + 2 + 4 * i as u16;
            g.cpu.poke(at, *x as u8);
            g.cpu.poke(at + 1, (*x >> 8) as u8);
            g.cpu.poke(at + 2, *y as u8);
            g.cpu.poke(at + 3, (*y >> 8) as u8);
        }
        g.cpu.poke(0x5B0D, 0x40);
        let at = g.cpu.sym("sd_cpoly");
        g.cpu.cpu.hl = POLY;
        g.cpu.set_a(0x64);
        g.cpu.cpu.sp = kit_support::STACK - 2;
        g.cpu.poke(kit_support::STACK - 2, kit_support::SENTINEL as u8);
        g.cpu.poke(kit_support::STACK - 1, 0);
        g.cpu.cpu.pc = at;
        let mut by: std::collections::BTreeMap<String, u64> = Default::default();
        while g.cpu.cpu.pc != kit_support::SENTINEL {
            let pc = g.cpu.cpu.pc;
            let t0 = g.cpu.bus.t;
            g.cpu.cpu.step(&mut g.cpu.bus);
            let name = syms.iter().rev().find(|(_, a)| *a <= pc).map(|x| x.0.clone()).unwrap_or_default();
            *by.entry(name).or_default() += g.cpu.bus.t - t0;
        }
        let mut v: Vec<_> = by.into_iter().collect();
        v.sort_by_key(|x| std::cmp::Reverse(x.1));
        eprintln!("{:?}", &v[..v.len().min(16)]);
    }
}
