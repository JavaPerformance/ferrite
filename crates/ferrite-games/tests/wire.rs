//! The Kit's wireframe module (games/kit/wire.asm) against its exact
//! model, zx_gfx::wire: random scenes (cameras, objects, instances near
//! and far, crossing the near plane, beyond the view) drawn on a flat Z80
//! and by the reference renderer must give the same screen byte for
//! byte, the same per-instance results (drawn, camera-space position,
//! faces seen, edges, vertices, near cuts), and w3_matrix, w3_turn,
//! w3_orthonormalise, w3_project and the stars the same words. Also: the
//! erase modes (REDRAW and XOR leave a clear screen, SHADOW copies), and
//! the costs that zx_gfx::model's estimate and the README quote.

use std::sync::OnceLock;

use ferrite_games::kit_support::{self, Cpu, Rng};
use zx_gfx::model::{make_model, parse_model, Object};
use zx_gfx::raster::{self, Mode};
use zx_gfx::wire::{self, Inst, Stars, Wire};

/// Test data: objects at OBJS, the camera at CAM, the instance at INST.
const OBJS: u16 = 0xB000;
const CAM: u16 = 0xB700;
const INST: u16 = 0xB720;
const POINT: u16 = 0xB760;
const AXES: u16 = 0xB780;

fn program(erase: u8, stars: u8, view: [u8; 4]) -> String {
    program_at(erase, stars, view, [0xD200, 0xDA00, 0xE000])
}

/// As `program` with W3_LOG, W3_STAR_TAB and W3_SHADOW at `at`.
fn program_at(erase: u8, stars: u8, view: [u8; 4], at: [u16; 3]) -> String {
    format!(
        "
scr_hi  equ $5B0D
MX_QSQ  equ $C000
MX_SIN  equ $C400
GX_TAB  equ $C800
W3_VARS equ $CE00
W3_VC   equ $CF00
W3_LOG  equ ${:04X}
W3_STAR_TAB equ ${:04X}
W3_SHADOW equ ${:04X}
W3_ERASE equ {erase}
W3_STARS equ {stars}
        org $8000
start:  call mx_init
        call gx_init
        ld hl,gx_view
        ld (hl),{}
        inc hl
        ld (hl),{}
        inc hl
        ld (hl),{}
        inc hl
        ld (hl),{}
        jp w3_init
        include \"maths.asm\"
        include \"pixel.asm\"
        include \"wire.asm\"
code_end:
        assert code_end <= OBJS
OBJS    equ ${OBJS:04X}
",
        at[0], at[1], at[2], view[0], view[1], view[2], view[3]
    )
}

fn cpu_for(erase: u8, stars: u8, view: [u8; 4]) -> Cpu {
    let mut c = Cpu::new(&kit_support::assemble(&program(erase, stars, view)));
    c.poke(0x5B0D, 0x40);
    c.call_sym("start");
    c
}

const VIEW: [u8; 4] = [0, 0, 255, 191];

fn cpu() -> Cpu {
    static C: OnceLock<Cpu> = OnceLock::new();
    C.get_or_init(|| cpu_for(0, 0, VIEW)).clone()
}

/// The test objects: a cube, a dart, a long needle, a beacon of 18 faces,
/// an open frame (no faces: always drawn) and a cube drawn whole.
fn objects() -> Vec<Object> {
    let texts = [
        "shift = 2\nhull = true\nvertices = [[-30,-30,-30],[30,-30,-30],[30,30,-30],[-30,30,-30],[-30,-30,30],[30,-30,30],[30,30,30],[-30,30,30]]",
        "shift = 3\nhull = true\nvertices = [[0,0,96],[-72,-4,-40],[72,-4,-40],[0,20,-44],[0,-14,-44],[-24,10,-48],[24,10,-48],[-24,-10,-48],[24,-10,-48]]",
        "shift = 1\nhull = true\nvertices = [[0,0,120],[0,26,-20],[26,0,-20],[0,-26,-20],[-26,0,-20],[0,14,-90],[14,0,-90],[0,-14,-90],[-14,0,-90]]",
        "shift = 4\nhull = true\nvertices = [[60,-30,0],[60,30,0],[30,-30,52],[30,30,52],[-30,-30,52],[-30,30,52],[-60,-30,0],[-60,30,0],[-30,-30,-52],[-30,30,-52],[30,-30,-52],[30,30,-52],[0,80,0],[0,-80,0]]",
        "shift = 0\nvertices = [[-100,0,0],[100,0,0],[0,-100,0],[0,100,0],[0,0,-100],[0,0,100]]\nlines = [[0,1],[2,3],[4,5],[0,2],[2,1],[1,3],[3,0]]",
        "shift = 5\nall_edges = true\nhull = true\nvertices = [[-30,-30,-30],[30,-30,-30],[30,30,-30],[-30,30,-30],[-30,-30,30],[30,-30,30],[30,30,30],[-30,30,30]]",
    ];
    texts.iter().map(|t| make_model(&parse_model(t).unwrap()).unwrap().0).collect()
}

/// The objects poked at OBJS; their addresses.
fn load_objects(c: &mut Cpu, objs: &[Object]) -> Vec<u16> {
    let mut at = OBJS;
    let mut addrs = Vec::new();
    for o in objs {
        addrs.push(at);
        for b in o.to_bytes() {
            c.poke(at, b);
            at += 1;
        }
    }
    assert!(at <= CAM);
    addrs
}

fn poke_inst(c: &mut Cpu, at: u16, i: &Inst, obj: u16) {
    for (k, b) in i.to_bytes(obj).iter().enumerate() {
        c.poke(at + k as u16, *b);
    }
}

fn screen(c: &Cpu, base: u16) -> Vec<u8> {
    (0..6144).map(|i| c.peek(base + i)).collect()
}

fn clear_screen(c: &mut Cpu) {
    for i in 0..6144 {
        c.poke(0x4000 + i, 0);
    }
}

fn words(c: &Cpu, at: u16, n: usize) -> Vec<i16> {
    (0..n).map(|k| c.word(at + 2 * k as u16) as i16).collect()
}

/// A random orientation (yaw, pitch, roll through wire::matrix) or the
/// result of random turns.
fn random_axes(r: &mut Rng) -> [[i16; 3]; 3] {
    let mut a = wire::matrix(r.u8(), r.u8(), r.u8());
    if r.u8() < 64 {
        for _ in 0..r.u8() % 20 {
            wire::turn(&mut a, r.u8() % 3, r.u8() as i8);
        }
    }
    a
}

/// A camera at a random place, and an instance placed relative to it:
/// mostly in front within a few thousand units, some near (crossing the
/// near plane), some behind, beside, far or hidden.
fn scene(r: &mut Rng, nobj: usize) -> (Inst, Vec<(usize, Inst)>) {
    let mut cam = Inst::at([(r.u16() as i16) / 2, (r.u16() as i16) / 2, (r.u16() as i16) / 2]);
    cam.axes = random_axes(r);
    let n = 1 + r.u8() as usize % 4;
    let mut v = Vec::new();
    for _ in 0..n {
        let kind = r.u8();
        let dist: i32 = match kind % 8 {
            0 => 100 + (r.u16() % 400) as i32,  // close: near cuts
            1 => 12000 + (r.u16() % 5000) as i32, // far: dots or out of range
            _ => 500 + (r.u16() % 5000) as i32,
        };
        let sx = ((r.u16() % 2001) as i32 - 1000) as f64 / 1000.0 * if kind & 64 != 0 { 1.5 } else { 0.6 };
        let sy = ((r.u16() % 2001) as i32 - 1000) as f64 / 1000.0 * 0.6;
        let back = if kind % 16 == 3 { -1.0 } else { 1.0 };
        let dir = [sx, sy, back];
        let mut p = [0i16; 3];
        for (k, pk) in p.iter_mut().enumerate() {
            let w: f64 = (0..3).map(|a| cam.axes[a][k] as f64 / 16384.0 * dir[a]).sum::<f64>() * dist as f64;
            *pk = (cam.pos[k] as i32 + w as i32).clamp(-32768, 32767) as i16;
        }
        let mut i = Inst::at(p);
        i.axes = random_axes(r);
        if kind % 32 == 7 {
            i.flags = 1;
        }
        v.push((r.u8() as usize % nobj, i));
    }
    (cam, v)
}

#[test]
fn scenes_equal_the_reference() {
    let objs = objects();
    let base = {
        let mut c = cpu();
        let addrs = load_objects(&mut c, &objs);
        (c, addrs)
    };
    let scenes = 1200u32;
    let results = kit_support::parallel(&base.0, scenes, |c, range| {
        let addrs = &base.1;
        let mut costs = Vec::new();
        let mut stats = [0u32; 6];
        for s in range {
            let mut r = Rng(0x9E37_79B9_7F4A_7C15 ^ (s as u64 + 1).wrapping_mul(0x1234_5678_9ABC_DEF1));
            let (cam, insts) = scene(&mut r, objs.len());
            let mut w = Wire::new(VIEW);
            w.camera(&cam);
            let mut buf = vec![0u8; 6144];
            clear_screen(c);
            poke_inst(c, CAM, &cam, 0);
            c.cpu.ix = CAM;
            c.call_sym("w3_camera");
            for (oi, inst) in &insts {
                let want = w.draw(&objs[*oi], inst, &mut buf);
                poke_inst(c, INST, inst, addrs[*oi]);
                c.cpu.ix = INST;
                let t = c.call_sym("w3_draw");
                let got_drawn = !c.zero();
                let st = c.sym("w3_stat");
                let got = [c.peek(st), c.peek(st + 1), c.peek(st + 2), c.peek(st + 3)];
                let ctx = || format!("scene {s}: object {oi} at {:?} axes {:?} from {:?} {:?}", inst.pos, inst.axes, cam.pos, cam.axes);
                assert_eq!(got_drawn, want.drawn, "{}: drawn ({want:?})", ctx());
                assert_eq!(got, [want.faces, want.edges, want.verts, want.near_cuts], "{}: faces, edges, verts, cuts ({want:?})", ctx());
                if let Some(tw) = want.t {
                    assert_eq!(words(c, c.sym("w3_t"), 3), tw.to_vec(), "{}: w3_t", ctx());
                }
                assert_eq!(c.cpu.ix, INST, "IX kept");
                stats[0] += 1;
                stats[1] += want.drawn as u32;
                stats[2] += want.dot as u32;
                stats[3] += (want.near_cuts > 0) as u32;
                if want.drawn && !want.dot {
                    costs.push((t, objs[*oi].faces.len() as u32, want.verts as u32, want.edges as u32, want.pixels, objs[*oi].flags));
                }
                let scr = screen(c, 0x4000);
                if scr != buf {
                    let first = (0..6144).find(|&i| scr[i] != buf[i]).unwrap();
                    panic!("{}: screens differ at offset {first} ({want:?}): z80 {:08b} model {:08b}", ctx(), scr[first], buf[first]);
                }
            }
        }
        (costs, stats)
    });
    let mut stats = [0u32; 6];
    let mut costs = Vec::new();
    for (c, s) in results {
        costs.extend(c);
        for k in 0..6 {
            stats[k] += s[k];
        }
    }
    eprintln!("{} instances: {} drawn, {} dots, {} with near cuts", stats[0], stats[1], stats[2], stats[3]);
    report_costs(&costs);
    assert!(stats[1] > stats[0] / 3 && stats[2] > 20 && stats[3] > 100, "the scenes cover the cases: {stats:?}");
}

/// Fit T = setup + F per face + V per vertex + E per edge + P per pixel
/// (least squares) over the drawn (not dot) instances.
#[allow(clippy::needless_range_loop)] // Gaussian elimination reads best indexed
fn report_costs(costs: &[(u64, u32, u32, u32, u32, u8)]) {
    const N: usize = 5;
    let rows: Vec<([f64; N], f64)> =
        costs.iter().filter(|c| c.5 == 0).map(|&(t, f, v, e, p, _)| ([1.0, f as f64, v as f64, e as f64, p as f64], t as f64)).collect();
    let mut m = [[0f64; N]; N];
    let mut b = [0f64; N];
    for (x, y) in &rows {
        for i in 0..N {
            b[i] += x[i] * y;
            for j in 0..N {
                m[i][j] += x[i] * x[j];
            }
        }
    }
    for i in 0..N {
        let p = m[i][i];
        for j in 0..N {
            m[i][j] /= p;
        }
        b[i] /= p;
        for k in 0..N {
            if k != i {
                let f = m[k][i];
                for j in 0..N {
                    m[k][j] -= f * m[i][j];
                }
                b[k] -= f * b[i];
            }
        }
    }
    let worst = rows.iter().map(|(x, y)| y - (0..N).map(|i| b[i] * x[i]).sum::<f64>()).fold(0f64, |a, d| a.max(d.abs()));
    eprintln!(
        "w3_draw ({} drawn instances): about {:.0} T + {:.0} per face + {:.0} per vertex + {:.0} per edge + {:.1} per pixel (worst miss {worst:.0} T)",
        rows.len(),
        b[0],
        b[1],
        b[2],
        b[3],
        b[4]
    );
}

#[test]
fn matrix_turn_orthonormalise() {
    let mut c = cpu();
    let mut r = Rng(77);
    let (mut tm, mut tt, mut to) = (0u64, 0u64, 0u64);
    for n in 0..300 {
        let (y, p, ro) = (r.u8(), r.u8(), r.u8());
        let want = wire::matrix(y, p, ro);
        c.set_a(y);
        c.cpu.de = p as u16;
        c.cpu.bc = ro as u16;
        c.cpu.hl = AXES;
        tm = tm.max(c.call_sym("w3_matrix"));
        let got = words(&c, AXES, 9);
        assert_eq!(got, want.iter().flatten().copied().collect::<Vec<_>>(), "matrix {y} {p} {ro}");
        // Turns, then orthonormalise.
        let mut a = want;
        let mut inst = Inst::at([0, 0, 0]);
        inst.axes = a;
        poke_inst(&mut c, INST, &inst, 0);
        for _ in 0..(n % 7) {
            let (axis, e) = (r.u8() % 3, r.u8() as i8);
            wire::turn(&mut a, axis, e);
            c.cpu.ix = INST;
            c.set_a(axis);
            c.cpu.de = e as u8 as u16;
            tt = tt.max(c.call_sym("w3_turn"));
            assert_eq!(words(&c, INST + 8, 9), a.iter().flatten().copied().collect::<Vec<_>>(), "turn {axis} {e}");
        }
        if n % 3 == 0 {
            // Spoil it a little first.
            for v in a.iter_mut().flatten() {
                *v = v.wrapping_add((r.u8() as i8 as i16) * 4);
            }
            inst.axes = a;
            poke_inst(&mut c, INST, &inst, 0);
        }
        wire::orthonormalise(&mut a);
        c.cpu.ix = INST;
        to = to.max(c.call_sym("w3_orthonormalise"));
        assert_eq!(words(&c, INST + 8, 9), a.iter().flatten().copied().collect::<Vec<_>>(), "orthonormalise");
    }
    eprintln!("w3_matrix up to {tm} T, w3_turn up to {tt} T, w3_orthonormalise up to {to} T");
}

#[test]
fn project_points() {
    let mut c = cpu();
    let mut r = Rng(5);
    let mut tmax = 0;
    let mut seen = 0;
    for _ in 0..3000 {
        let mut cam = Inst::at([r.u16() as i16 / 4, r.u16() as i16 / 4, r.u16() as i16 / 4]);
        cam.axes = random_axes(&mut r);
        let mut w = Wire::new(VIEW);
        w.camera(&cam);
        poke_inst(&mut c, CAM, &cam, 0);
        c.cpu.ix = CAM;
        c.call_sym("w3_camera");
        let d = (r.u16() % 6000) as f64;
        let p: [i16; 3] = [0, 1, 2].map(|k| {
            let dir = [(r.u16() as f64 / 65536.0 - 0.5) * 2.0, (r.u16() as f64 / 65536.0 - 0.5) * 1.6, 1.0];
            let wv: f64 = (0..3).map(|a| cam.axes[a][k] as f64 / 16384.0 * dir[a]).sum::<f64>() * d;
            (cam.pos[k] as f64 + wv).clamp(-32768.0, 32767.0) as i16
        });
        for (k, v) in p.iter().enumerate() {
            c.poke(POINT + 2 * k as u16, *v as u8);
            c.poke(POINT + 2 * k as u16 + 1, (*v >> 8) as u8);
        }
        let (t, s) = w.project_world(p);
        c.cpu.hl = POINT;
        tmax = tmax.max(c.call_sym("w3_project"));
        if let Some(t) = t {
            assert_eq!(words(&c, c.sym("w3_t"), 3), t.to_vec(), "w3_t of {p:?}");
        }
        match s {
            Some((x, y)) => {
                assert!(!c.carry(), "{p:?}: visible at {x},{y}");
                assert_eq!(((c.cpu.bc >> 8) as u8, c.cpu.bc as u8), (x, y), "{p:?}");
                seen += 1;
            }
            None => assert!(c.carry(), "{p:?}: not visible"),
        }
    }
    eprintln!("w3_project: up to {tmax} T ({seen} of 3000 points visible)");
    assert!(seen > 1000);
}

#[test]
fn stars_equal_the_reference() {
    for (erase, view) in [(0u8, VIEW), (1, [16, 8, 239, 159])] {
        let mut c = cpu_for(erase, 24, view);
        let mut w = Wire::new(view);
        if erase == 1 {
            w.cap = Some(128);
        }
        c.cpu.hl = 1234;
        c.call_sym("w3_stars_init");
        let mut s = Stars::new(24, 1234);
        let tab = c.sym("W3_STAR_TAB");
        let mut r = Rng(9);
        let (mut tmax, mut tsum) = (0, 0);
        let mut buf = vec![0u8; 6144];
        for f in 0..400 {
            let (speed, roll, pitch) = (r.u8() % 5, (r.u8() as i8) / 32, (r.u8() as i8) / 40);
            if erase == 1 {
                c.call_sym("w3_begin");
                w.erase(&mut buf, Mode::Clear);
            } else {
                clear_screen(&mut c);
                buf.fill(0);
            }
            s.step(&mut w, &mut buf, speed, roll, pitch);
            c.set_a(speed);
            c.cpu.de = roll as u8 as u16;
            c.cpu.bc = pitch as u8 as u16;
            let t = c.call_sym("w3_stars");
            (tmax, tsum) = (tmax.max(t), tsum + t);
            for (i, st) in s.stars.iter().enumerate() {
                let at = tab + 6 * i as u16;
                let got = (c.word(at) as i16, c.word(at + 2) as i16, c.peek(at + 4), c.peek(at + 5));
                assert_eq!(got, *st, "erase {erase} frame {f} star {i}");
            }
            assert_eq!(screen(&c, 0x4000), buf, "erase {erase} frame {f}: the screen");
        }
        eprintln!("w3_stars (24 stars, view {view:?}): up to {tmax} T a frame, {} T a star on average", tsum / 400 / 24);
    }
}

/// The erase modes on one buffer: REDRAW and XOR leave the screen clear
/// after the next w3_begin, the frames in between equal the reference;
/// SHADOW draws into its buffer and w3_end copies the view.
#[test]
fn erase_modes() {
    let objs = objects();
    for erase in [1u8, 2, 3] {
        let view = if erase == 3 { [0, 0, 255, 127] } else { VIEW };
        let mut c = cpu_for(erase, 0, view);
        let addrs = load_objects(&mut c, &objs);
        let mut r = Rng(31 + erase as u64);
        let mut prev = vec![0u8; 6144];
        let mut tb = 0;
        for f in 0..120 {
            let (cam, insts) = scene(&mut r, objs.len());
            let mut w = Wire::new(view);
            w.camera(&cam);
            w.mode = if erase == 2 { Mode::Xor } else { Mode::Or };
            if erase != 3 {
                w.cap = Some(128);
            }
            tb = tb.max(c.call_sym("w3_begin"));
            let target = if erase == 3 { 0xE000 } else { 0x4000 };
            if erase == 3 {
                // The shadow buffer's view rows are clear; the rest is not ours.
                let mut b = screen(&c, target);
                raster::clear_view(&mut b, view, 0);
                assert_eq!(screen(&c, target), b, "SHADOW frame {f}: cleared");
            } else {
                assert!(screen(&c, target).iter().all(|b| *b == 0), "erase {erase} frame {f}: the last frame is erased");
            }
            let mut buf = vec![0u8; 6144];
            poke_inst(&mut c, CAM, &cam, 0);
            c.cpu.ix = CAM;
            c.call_sym("w3_camera");
            for (oi, inst) in &insts {
                w.draw(&objs[*oi], inst, &mut buf);
                poke_inst(&mut c, INST, inst, addrs[*oi]);
                c.cpu.ix = INST;
                c.call_sym("w3_draw");
            }
            c.call_sym("w3_end");
            assert_eq!(screen(&c, target), buf, "erase {erase} frame {f}: the frame");
            if erase == 3 {
                let mut want = prev.clone();
                raster::copy_view(&buf, &mut want, view);
                assert_eq!(screen(&c, 0x4000), want, "SHADOW frame {f}: copied to the screen");
                prev = want;
            }
        }
        eprintln!("w3_begin (erase {erase}): up to {tb} T");
    }
}

/// A reserve of size 0 gets the next block's address: with each erase
/// mode and without stars, nothing may be written through the unused
/// ones (W3_LOG, W3_STAR_TAB, W3_SHADOW pointed at guarded memory), and
/// SHADOW cuts a taller view to the buffer's 128 rows (the block after
/// it, here W3_LOG, stays untouched).
#[test]
fn unused_reserves_stay_untouched() {
    // Settings beyond the range do not assemble.
    for (e, l) in [(4u8, 128u32), (0, 0), (1, 256)] {
        let text = program(e, 0, VIEW).replace("W3_STARS equ 0", &format!("W3_STARS equ 0\nW3_LINES equ {l}"));
        assert!(std::panic::catch_unwind(|| kit_support::assemble(&text)).is_err(), "W3_ERASE {e} W3_LINES {l} assembled");
    }
    let objs = objects();
    const GUARD: std::ops::Range<u16> = 0xE000..0xF800;
    for erase in 0..4u8 {
        for stars in [0u8, 24] {
            let logs = (3 - erase) % 3 != 0;
            // Used reserves where they belong; unused ones in the guard.
            let at = [if logs { 0xD200 } else { 0xF000 }, if stars > 0 { 0xDA00 } else { 0xF400 }, 0xE000];
            let view = [0, 0, 255, 191];
            let mut c = Cpu::new(&kit_support::assemble(&program_at(erase, stars, view, at)));
            c.poke(0x5B0D, 0x40);
            for a in GUARD {
                c.poke(a, (a as u8) ^ 0x5A);
            }
            c.call_sym("start");
            let addrs = load_objects(&mut c, &objs);
            let mut r = Rng(3 + erase as u64);
            c.cpu.hl = 99;
            c.call_sym("w3_stars_init");
            for _ in 0..30 {
                let (cam, insts) = scene(&mut r, objs.len());
                c.call_sym("w3_begin");
                if erase == 3 {
                    let v = c.sym("gx_view");
                    assert_eq!((c.peek(v + 1), c.peek(v + 3)), (0, 127), "SHADOW: the view cut to 128 rows");
                }
                poke_inst(&mut c, CAM, &cam, 0);
                c.cpu.ix = CAM;
                c.call_sym("w3_camera");
                for (oi, inst) in &insts {
                    poke_inst(&mut c, INST, inst, addrs[*oi]);
                    c.cpu.ix = INST;
                    c.call_sym("w3_draw");
                }
                c.set_a(3);
                c.cpu.de = 1;
                c.cpu.bc = 1;
                c.call_sym("w3_stars");
                c.call_sym("w3_end");
            }
            for a in GUARD {
                if erase == 3 && a < 0xF000 {
                    continue; // the shadow buffer itself
                }
                assert_eq!(c.peek(a), (a as u8) ^ 0x5A, "erase {erase} stars {stars}: {a:04X} written");
            }
        }
    }
}

/// The module's size per erase mode, with and without stars (for the
/// README), and the Kit modules a 3D game needs.
#[test]
fn sizes() {
    for (erase, stars) in [(0u8, 0u8), (0, 24), (1, 24), (2, 0), (3, 24)] {
        let text = format!(
            "KIT_VARS equ $5B00\nMIRROR_BUF equ $5E00\nMIRROR_START equ $DB00\nMX_QSQ equ $C000\nMX_SIN equ $C400\nGX_TAB equ $C800\n\
             FR_VARS equ $CD00\nW3_VARS equ $CE00\nW3_VC equ $CF00\nW3_LOG equ $D200\nW3_STAR_TAB equ $D300\nW3_SHADOW equ $E000\n\
             IM2_PAGE equ $BE\nSTACK_TOP equ $BE00\nW3_ERASE equ {erase}\nW3_STARS equ {stars}\nMX_RECIP equ 0\n org $8000\n\
             a0:\n include \"core.asm\"\na1:\n include \"maths.asm\"\na2:\n include \"pixel.asm\"\na3:\n include \"frame.asm\"\n\
             a4:\n include \"input.asm\"\na5:\n include \"wire.asm\"\na6:\n"
        );
        let a = kit_support::assemble(&text);
        let s = |n: &str| a.symbol(n).unwrap();
        eprintln!(
            "W3_ERASE {erase} W3_STARS {stars}: wire {} B; core {}, maths {}, pixel {}, frame {}, input {}; all {}",
            s("a6") - s("a5"),
            s("a1") - s("a0"),
            s("a2") - s("a1"),
            s("a3") - s("a2"),
            s("a4") - s("a3"),
            s("a5") - s("a4"),
            s("a6") - s("a0")
        );
    }
}

/// Where w3_draw's time goes for Vector's ships in view (900 to 5,000
/// units ahead, turned anyhow): T-states by label, a report (run
/// with --nocapture), not a check.
#[test]
fn draw_profile() {
    // Vector's ships (games/vector/models) at the distances it sees them.
    profile(&["kestrel", "quill", "tortoise", "lantern"], 70);
}

/// The cost of detail: Heron (games/vector/models/heron.toml, 28
/// vertices, 13 faces, 38 edges, about the detail of the larger 8-bit
/// space-game ships) at the same distances.
#[test]
fn detail_profile() {
    profile(&["heron"], 30);
}

/// w3_draw's cost over 200 scenes of the models, by phase and label.
fn profile(names: &[&str], top: usize) {
    let dir = ferrite_games::games_dir().join("vector/models");
    let objs: Vec<Object> = names
        .iter()
        .map(|n| make_model(&parse_model(&std::fs::read_to_string(dir.join(format!("{n}.toml"))).unwrap()).unwrap()).unwrap().0)
        .collect();
    let mut c = cpu();
    let addrs = load_objects(&mut c, &objs);
    let mut labels: Vec<(u16, String)> = c.symbols.iter().filter(|(n, a)| (n.starts_with("w3_") || n.starts_with("gx_") || n.starts_with("mx_")) && **a >= 0x8000 && **a < OBJS).map(|(n, a)| (*a, n.clone())).collect();
    labels.sort();
    let mut acc: std::collections::BTreeMap<String, u64> = Default::default();
    let mut r = Rng(4242);
    let (mut total, mut n, mut verts, mut faces, mut edges, mut pixels) = (0u64, 0u64, 0u64, 0u64, 0u64, 0u64);
    let mut tcam = 0u64;
    for _ in 0..200 {
        let mut cam = Inst::at([0, 0, 0]);
        cam.axes = wire::matrix(0, 0, 0);
        let oi = r.u8() as usize % objs.len();
        let z = 900 + (r.u16() % 4100) as i16;
        let mut i = Inst::at([((r.u16() % 1001) as i32 * z as i32 / 1000 - z as i32 / 2) as i16, ((r.u16() % 1001) as i32 * z as i32 / 2000 - z as i32 / 4) as i16, z]);
        i.axes = random_axes(&mut r);
        let mut w = Wire::new(VIEW);
        w.camera(&cam);
        let mut buf = vec![0u8; 6144];
        let want = w.draw(&objs[oi], &i, &mut buf);
        clear_screen(&mut c);
        poke_inst(&mut c, CAM, &cam, 0);
        c.cpu.ix = CAM;
        tcam = tcam.max(c.call_sym("w3_camera"));
        poke_inst(&mut c, INST, &i, addrs[oi]);
        c.cpu.ix = INST;
        let at = c.sym("w3_draw");
        c.cpu.sp = kit_support::STACK - 2;
        c.poke(kit_support::STACK - 2, kit_support::SENTINEL as u8);
        c.poke(kit_support::STACK - 1, (kit_support::SENTINEL >> 8) as u8);
        c.cpu.pc = at;
        let t0 = c.bus.t;
        let sub = [("w3_draw.vert", "vertices"), ("w3_line", "lines"), ("w3_draw.cut", "near cuts")].map(|(l, n)| (c.sym(l), n));
        let (face, edges_at) = (c.sym("w3_draw.face"), c.sym("w3_draw.edges"));
        let mut phase = "setup";
        let mut inner: Option<(&str, u16)> = None;
        while c.cpu.pc != kit_support::SENTINEL {
            let pc = c.cpu.pc;
            if inner.is_none()
                && let Some((_, n)) = sub.iter().find(|(a, _)| *a == pc)
            {
                inner = Some((n, c.cpu.sp));
            }
            if pc == face && phase == "setup" {
                phase = "faces";
            }
            if pc == edges_at {
                phase = "edges";
            }
            let t = c.bus.t;
            c.cpu.step(&mut c.bus);
            let k = labels.partition_point(|(a, _)| *a <= pc);
            let name = if k > 0 { labels[k - 1].1.clone() } else { format!("{pc:04X}") };
            let ph = inner.map_or(phase, |(n, _)| n);
            *acc.entry(format!("{ph}: {name}")).or_default() += c.bus.t - t;
            *acc.entry(format!("= {ph}")).or_default() += c.bus.t - t;
            if let Some((_, sp)) = inner
                && c.cpu.sp > sp
            {
                inner = None;
            }
        }
        total += c.bus.t - t0;
        n += 1;
        verts += want.verts as u64;
        faces += objs[oi].faces.len() as u64;
        edges += want.edges as u64;
        pixels += want.pixels as u64;
    }
    let mut v: Vec<_> = acc.into_iter().collect();
    v.sort_by_key(|x| std::cmp::Reverse(x.1));
    eprintln!(
        "w3_draw over {n} ships ({}) in view: {} T average; per ship {:.1} vertices, {:.1} faces, {:.1} edges, {:.0} pixels (w3_camera up to {tcam} T)",
        names.join(", "),
        total / n,
        verts as f64 / n as f64,
        faces as f64 / n as f64,
        edges as f64 / n as f64,
        pixels as f64 / n as f64
    );
    for (name, t) in v.iter().filter(|x| x.0.starts_with('=')).chain(v.iter().filter(|x| !x.0.starts_with('=')).take(top)) {
        eprintln!("  {name:<20} {:>7} T a ship  {:>5.1} %", t / n, *t as f64 * 100.0 / total as f64);
    }
}

/// K2.5's per-instance update rates: flights of a turning, moving camera
/// past turning instances (the test objects and a planet), each with a
/// cache slot and the period w3_period gives it, every update compared
/// with the reference (w3_period's flags, w3_stat, w3_cached, the
/// screen): full draws, shifted redraws from the slots, planets.
#[test]
fn cached_flights_equal_the_reference() {
    let mut objs = objects();
    objs.push(Object { shift: 4, radius: 90, flags: zx_gfx::model::PLANET, verts: vec![], faces: vec![], edges: vec![] });
    let (mut redrawn, mut full, mut planets) = (0, 0, 0);
    let (mut t_full, mut t_redrawn, mut t_period) = (0u64, 0u64, 0u64);
    for view in [VIEW, [16, 8, 239, 159]] {
        let text = program(0, 0, view).replace("W3_STARS equ 0\n", "W3_STARS equ 0\nW3_CACHES equ 4\nW3_PLANETS equ 1\nW3_CACHE equ $D200\n");
        let mut c = Cpu::new(&kit_support::assemble(&text));
        c.poke(0x5B0D, 0x40);
        c.call_sym("start");
        let addrs = load_objects(&mut c, &objs);
        let (frame, cached) = (c.sym("w3_frame"), c.sym("w3_cached"));
        let mut r = Rng(0x5EED_0025);
        for flight in 0..30 {
            let mut w = Wire::new(view).with_caches(4, 40);
            w.planets = true;
            w.frame = c.peek(frame);
            let mut cam = Inst::at([0, 0, 0]);
            cam.axes = random_axes(&mut r);
            let n = 2 + r.u8() as usize % 3;
            let mut insts: Vec<(usize, Inst, [i8; 3], u8)> = (0..n)
                .map(|k| {
                    let dist = 700 + (r.u16() % 3500) as i32;
                    let (sx, sy) = (((r.u16() % 1201) as i32 - 600) as f64 / 1000.0, ((r.u16() % 801) as i32 - 400) as f64 / 1000.0);
                    let mut p = [0i16; 3];
                    for (kk, pk) in p.iter_mut().enumerate() {
                        let d: f64 = (0..3).map(|a| cam.axes[a][kk] as f64 / 16384.0 * [sx, sy, 1.0][a]).sum::<f64>() * dist as f64;
                        *pk = d as i16;
                    }
                    let mut i = Inst::at(p);
                    i.axes = random_axes(&mut r);
                    i.flags = (k as u8) * wire::SLOT;
                    let oi = if k == 0 && flight % 3 == 0 { objs.len() - 1 } else { r.u8() as usize % (objs.len() - 1) };
                    let vel = [(r.u8() as i8) / 8, (r.u8() as i8) / 8, (r.u8() as i8) / 8];
                    (oi, i, vel, r.u8() % 24)
                })
                .collect();
            // Every slot empty at the start of a flight (as after w3_init).
            for s in 0..4u16 {
                c.poke(0xD200 + s * (16 + 8 * 40) + 4, 0xFF);
            }
            let (yaw, pitch) = ((r.u8() as i8) / 16, (r.u8() as i8) / 16);
            for u in 0..24 {
                wire::turn(&mut cam.axes, 1, yaw);
                wire::turn(&mut cam.axes, 0, pitch);
                c.poke(frame, c.peek(frame).wrapping_add(1));
                w.next_update();
                let mut buf = vec![0u8; 6144];
                clear_screen(&mut c);
                poke_inst(&mut c, CAM, &cam, 0);
                c.cpu.ix = CAM;
                c.call_sym("w3_camera");
                w.camera(&cam);
                for (k, (oi, inst, vel, spin)) in insts.iter_mut().enumerate() {
                    for (p, v) in inst.pos.iter_mut().zip(vel.iter()) {
                        *p = p.wrapping_add(*v as i16);
                    }
                    wire::turn(&mut inst.axes, (u % 3) as u8, *spin as i8);
                    let at = 0xB800 + 32 * k as u16;
                    let turn = spin.wrapping_add(yaw.unsigned_abs() + pitch.unsigned_abs()) / 4;
                    poke_inst(&mut c, at, inst, addrs[*oi]);
                    w.period(inst, turn);
                    c.cpu.ix = at;
                    c.set_a(turn);
                    t_period += c.call_sym("w3_period");
                    let ctx = format!("view {view:?} flight {flight} update {u} instance {k} (object {oi})");
                    assert_eq!(c.peek(at + 26), inst.flags, "{ctx}: w3_period");
                    let want = w.draw_at(&objs[*oi], inst, &mut buf, (at, addrs[*oi]));
                    c.cpu.ix = at;
                    let t = c.call_sym("w3_draw");
                    let st = c.sym("w3_stat");
                    assert_eq!(!c.zero(), want.drawn, "{ctx}: drawn ({want:?})");
                    let got = [c.peek(st), c.peek(st + 1), c.peek(st + 2), c.peek(st + 3)];
                    assert_eq!(got, [want.faces, want.edges, want.verts, want.near_cuts], "{ctx}: w3_stat ({want:?})");
                    if want.drawn && !want.dot {
                        assert_eq!(c.peek(cached) != 0, want.cached, "{ctx}: w3_cached ({want:?})");
                    }
                    if want.cached {
                        t_redrawn += t;
                    } else if want.drawn && !want.dot && *oi != objs.len() - 1 {
                        t_full += t;
                    }
                    redrawn += want.cached as u32;
                    full += (want.drawn && !want.cached && !want.dot) as u32;
                    planets += (*oi == objs.len() - 1 && want.drawn && !want.dot) as u32;
                    let scr = screen(&c, 0x4000);
                    if scr != buf {
                        let first = (0..6144).find(|&i| scr[i] != buf[i]).unwrap();
                        panic!("{ctx}: screens differ at offset {first} ({want:?}): z80 {:08b} model {:08b}", scr[first], buf[first]);
                    }
                }
            }
        }
    }
    eprintln!(
        "cached flights: {full} full draws, {redrawn} redrawn from the slots, {planets} planets drawn; a full draw (not planets) {} T, a redraw {} T on average; w3_period {} T",
        t_full / (full - planets).max(1) as u64,
        t_redrawn / redrawn.max(1) as u64,
        t_period / (full + redrawn).max(1) as u64
    );
    assert!(redrawn > 200 && full > 200 && planets > 50, "{full} {redrawn} {planets}");
}
