//! Kit (2.5D road racing, docs/kit/ROAD.md): the road
//! (games/kit/road.asm, `road_`) against its exact model (zx_gfx::road)
//! on a flat Z80: random courses (curves, hills, crests, widths,
//! tunnels, objects), positions, water lines, eye heights and horizons
//! give the same boundaries and the same ground and sky rows byte for
//! byte; then the spikes' costs (R1, R2: ROAD.md §4.10).
//!
//! `ROAD_RENDER_DIR` (a folder with road.asm / scale.asm) overrides games/kit
//! for those files while they are being written.

use ferrite_games::kit_support::{Cpu, Rng};
use zx_gfx::road::{self, Cam, Road, Walker};

const COURSE: u16 = 0x9000;
const PATS: u16 = 0x9800;
const PANO: u16 = 0x9900; // 512 bytes

fn assemble(main: &str) -> z80_asm::Assembly {
    let kit = ferrite_games::games_dir().join("kit");
    let wip = std::env::var_os("ROAD_RENDER_DIR").or_else(|| std::env::var_os("KIT10_DIR")).map(std::path::PathBuf::from);
    let read = |path: &str| -> std::io::Result<Vec<u8>> {
        if path == "main.asm" {
            return Ok(main.as_bytes().to_vec());
        }
        if let Some(w) = &wip {
            if let Ok(b) = std::fs::read(w.join(path)) {
                return Ok(b);
            }
        }
        std::fs::read(kit.join(path))
    };
    let ex = zx_pack::include::expand_includes("main.asm", &read).unwrap_or_else(|e| panic!("{e}"));
    z80_asm::assemble(&ex.text).unwrap_or_else(|errs| {
        let lines: Vec<String> = errs
            .iter()
            .map(|e| {
                let (f, l) = ex.origin(e.line).unwrap_or(("?", 0));
                format!("{f}:{l}:{}: {}", e.column, e.message)
            })
            .collect();
        panic!("assembly failed:\n{}", lines.join("\n"))
    })
}

fn program() -> String {
    "
scr_hi  equ $5B0D
db_on   equ $5B0F
MX_TRIG equ 0
MX_RECIP equ 0
MX_QSQ  equ $A000
ROAD_TAB equ $B000
ROAD_LUT equ $A400
        org $6000
start:  call mx_init
        ld hl,$9000
        jp road_init
        include \"maths.asm\"
        include \"road.asm\"
code_end:
        assert code_end <= $9000
"
    .to_string()
}

/// A random course: n segments (curves, slopes, widths, flags, objects,
/// forks' steps) and forks: a conditional jump to the second branch,
/// the first branch, a jump past the second, the second branch.
fn course(rng: &mut Rng, n: usize, forks: bool) -> Vec<u8> {
    let mut c = Vec::new();
    let seg = |rng: &mut Rng, c: &mut Vec<u8>, fork: i8| {
        let len = 1 + rng.u8() % 40;
        let curve = (rng.u8() as i8 as i16 * 60 / 128) as i8;
        let slope = if rng.u8() < 100 { (rng.u8() as i8) / 24 } else { 0 };
        let hw = 8 + rng.u8() % 48;
        let mut flags = if rng.u8() < 30 { road::F_TUNNEL } else { 0 } | if rng.u8() < 30 { road::F_NOLINE } else { 0 };
        let f = if fork != 0 { fork } else if forks && rng.u8() < 50 { (rng.u8() % 7) as i8 - 3 } else { 0 };
        flags |= (f as u8) << 4;
        let obj = rng.u8() % 4;
        let objx = rng.u8();
        let gap = rng.u8() % 5;
        c.extend_from_slice(&[len, curve as u8, slope as u8, hw, flags, obj, objx, gap]);
    };
    let mut i = 0;
    while i < n {
        if forks && rng.u8() < 40 {
            // a fork: 1-3 segments a branch, the other road on either side
            let at = |c: &Vec<u8>| COURSE + c.len() as u16;
            let cj = c.len();
            c.extend_from_slice(&[1, 0, 1, 0, road::F_JUMP, 0, 0, 0]);
            let d = 1 + (rng.u8() % 3) as i8;
            for _ in 0..1 + rng.u8() % 3 {
                seg(rng, &mut c, d);
            }
            let uj = c.len();
            c.extend_from_slice(&[1, 0, 0, 0, road::F_JUMP, 0, 0, 0]);
            let b = at(&c);
            c[cj + 5..cj + 7].copy_from_slice(&b.to_le_bytes());
            for _ in 0..1 + rng.u8() % 3 {
                seg(rng, &mut c, -d);
            }
            let j = at(&c);
            c[uj + 5..uj + 7].copy_from_slice(&j.to_le_bytes());
            i += 3;
        } else {
            seg(rng, &mut c, 0);
            i += 1;
        }
    }
    c.extend_from_slice(&[0; 8]);
    c
}

struct Rig {
    cpu: Cpu,
    road: Road,
    walk: Walker,
}

fn rig(rng: &mut Rng) -> Rig {
    rig_with(rng, false)
}

fn rig_with(rng: &mut Rng, forks: bool) -> Rig {
    let a = assemble(&program());
    let mut cpu = Cpu::new(&a);
    let nseg = 6 + rng.u8() as usize % 20;
    let crs = course(rng, nseg, forks);
    for (i, b) in crs.iter().enumerate() {
        cpu.poke(COURSE + i as u16, *b);
    }
    let mut road = Road::default();
    for p in 0..road::NPATS {
        for r in 0..8 {
            let b = rng.u8();
            road.pats[p][r] = b;
            cpu.poke(PATS + (p * 8 + r) as u16, b);
        }
    }
    for r in 0..16 {
        for i in 0..32 {
            let b = rng.u8();
            road.pano[r][i] = b;
            cpu.poke(PANO + (r * 32 + i) as u16, b);
        }
    }
    let rt = cpu.sym("ROAD_TAB");
    cpu.poke(rt + 0x29D, 0xC0); // road_shadow: the drawing buffer at $C000
    road.cam = Cam { frac: 0, slot: 0, x: 0, eye: 35, hz: 100 };
    cpu.poke(rt + 0x284, 35);
    cpu.poke(rt + 0x285, 100);
    cpu.call_sym("start");
    cpu.cpu.hl = PATS;
    cpu.call_sym("road_patterns");
    cpu.poke(rt + 0x289, PANO as u8);
    cpu.poke(rt + 0x28A, (PANO >> 8) as u8);
    let mut walk = Walker::at(&crs, COURSE);
    walk.fill_ring(&road.cam.clone(), &mut road.ring);
    Rig { cpu, road, walk }
}

impl Rig {
    fn rt(&self) -> u16 {
        self.cpu.sym("ROAD_TAB")
    }
    fn set_cam(&mut self) {
        let rt = self.rt();
        for (i, b) in self.road.cam.to_bytes().iter().enumerate() {
            self.cpu.poke(rt + 0x280 + i as u16, *b);
        }
        self.cpu.poke(rt + 0x286, self.road.water as u8);
        self.cpu.poke(rt + 0x287, (self.road.water >> 8) as u8);
    }
    fn ring_matches(&self) {
        let rt = self.rt();
        for (k, s) in self.road.ring.iter().enumerate() {
            let b: Vec<u8> = (0..8).map(|i| self.cpu.peek(rt + (k * 8 + i) as u16)).collect();
            assert_eq!(&b[..], &s.to_bytes()[..], "ring slot {k}");
        }
    }
    fn mv(&mut self, dz: u16) {
        self.cpu.cpu.hl = dz;
        self.cpu.call_sym("road_move");
        let slots = self.cpu.a();
        let n = self.walk.advance(&mut self.road.cam, &mut self.road.ring, dz);
        assert_eq!(slots, n, "road_move's slots");
    }
    fn refork(&mut self, alt: u8) {
        self.cpu.set_a(alt);
        self.cpu.call_sym("road_refork");
        self.walk.refork(&self.road.cam.clone(), &mut self.road.ring, alt);
    }
    fn buf(&self) -> Vec<u8> {
        (0..6144).map(|i| self.cpu.peek(0xC000 + i as u16)).collect()
    }
    fn project(&mut self) -> u64 {
        self.set_cam();
        let t = self.cpu.call_sym("road_project");
        self.road.project();
        let rt = self.rt();
        let w = |c: &Cpu, off: u16, j: usize| c.peek(rt + 0x100 + off + j as u16) as u16 | (c.peek(rt + 0x120 + off + j as u16) as u16) << 8;
        for j in 0..=road::SLOTS {
            let b = self.road.bnd[j];
            let got = (w(&self.cpu, 0, j) as i16, w(&self.cpu, 0x40, j) as i16, w(&self.cpu, 0x80, j), w(&self.cpu, 0xC0, j), self.cpu.peek(rt + 0x200 + j as u16));
            assert_eq!(got, (b.y, b.cx, b.hw, b.s, b.style), "boundary {j}, cam {:?}, water {}", self.road.cam, self.road.water);
            if b.style & 16 != 0 {
                let fo = self.cpu.peek(rt + 0x740 + j as u16) as u16 | (self.cpu.peek(rt + 0x760 + j as u16) as u16) << 8;
                assert_eq!(fo as i16, b.fo, "boundary {j}'s fork");
            }
        }
        t
    }
    fn draw(&mut self) -> u64 {
        let mut want = self.buf();
        let t = self.cpu.call_sym("road_draw");
        self.road.draw(&mut want);
        let got = self.buf();
        let rt = self.rt();
        let ys: Vec<i16> = self.road.bnd.iter().map(|b| b.y).collect();
        assert_eq!(self.cpu.peek(rt + 0x28D) as i16, self.road.top, "road_top, cam {:?} ys {ys:?}", self.road.cam);
        for y in 64..192i16 {
            let o = road::row_offset(y);
            assert_eq!(&got[o..o + 32], &want[o..o + 32], "row {y}, cam {:?}, water {}, bnd {:?}", self.road.cam, self.road.water, self.road.bnd);
        }
        for j in 0..=road::SLOTS {
            assert_eq!(self.cpu.peek(rt + 0x220 + j as u16), self.road.bnd[j].clip, "clip {j}");
        }
        t
    }
    fn sky(&mut self) -> u64 {
        let mut want = self.buf();
        let rt = self.rt();
        self.cpu.poke(rt + 0x288, self.road.sky_x);
        // (every row: none known clean)
        self.cpu.poke(rt + 0x2CB, 64);
        self.cpu.poke(rt + 0x2CC, 64);
        let t = self.cpu.call_sym("road_sky");
        self.road.sky(&mut want);
        let got = self.buf();
        for y in 64..192i16 {
            let o = road::row_offset(y);
            assert_eq!(&got[o..o + 32], &want[o..o + 32], "sky row {y}, cam {:?}, top {}", self.road.cam, self.road.top);
        }
        t
    }
}

#[test]
fn road_walker_projection_and_rows_match_the_model() {
    let mut rng = Rng(0x7AD0_0001);
    let (mut tp, mut td, mut nd) = (0u64, 0u64, 0u64);
    let mut most = (0u64, 0u64);
    let (mut forks, mut fork_rows, mut ceil) = (0, 0, 0);
    for course in 0..10 {
        // (forks in every other course)
        let mut r = rig_with(&mut rng, course % 2 == 1);
        r.ring_matches();
        for step in 0..120 {
            let dz = if step % 7 == 0 { rng.u16() % 2048 } else { rng.u16() % 400 };
            r.mv(dz);
            r.ring_matches();
            if rng.u8() < 40 {
                r.refork(rng.u8() & 1);
                r.ring_matches();
                forks += 1;
            }
            r.road.cam.x = (rng.u8() as i8) / 2;
            r.road.cam.eye = 20 + rng.u8() % 40;
            r.road.cam.hz = 70 + rng.u8() % 100;
            r.road.water = if rng.u8() < 128 { -32768 } else { (rng.u16() % 600) as i16 - 300 };
            let t = r.project();
            fork_rows += r.road.bnd[..r.road.far].iter().filter(|b| b.style & 16 != 0).count();
            let u = r.draw();
            ceil += r.road.ceiling().is_some() as usize;
            r.road.sky_x = rng.u8() % 32;
            r.sky();
            tp += t;
            td += u;
            nd += 1;
            most = (most.0.max(t), most.1.max(u));
            let _ = course;
        }
    }
    eprintln!("road_project: mean {} T, most {}; road_draw: mean {} T, most {}; {forks} reforks, {fork_rows} fork pairs, {ceil} views with a ceiling", tp / nd, most.0, td / nd, most.1);
    assert!(forks > 20 && fork_rows > 500 && ceil > 50, "coverage: {forks} reforks, {fork_rows} fork pairs, {ceil} ceilings");
}

/// T-states by routine (the labels' ranges) of one call.
fn profile_call(cpu: &mut Cpu, at: u16) -> Vec<(String, u64)> {
    let mut labels: Vec<(u16, String)> = cpu.symbols.iter().filter(|(n, _)| !n.contains('.') && n.chars().next().unwrap().is_ascii_lowercase()).map(|(n, a)| (*a, n.clone())).collect();
    labels.sort();
    let sentinel = ferrite_games::kit_support::SENTINEL;
    let stack = ferrite_games::kit_support::STACK;
    cpu.cpu.sp = stack - 2;
    cpu.bus.mem[(stack - 2) as usize] = sentinel as u8;
    cpu.bus.mem[(stack - 1) as usize] = (sentinel >> 8) as u8;
    cpu.cpu.pc = at;
    let mut acc: std::collections::BTreeMap<String, u64> = Default::default();
    while cpu.cpu.pc != sentinel {
        let pc = cpu.cpu.pc;
        let t0 = cpu.bus.t;
        cpu.cpu.step(&mut cpu.bus);
        let i = labels.partition_point(|(a, _)| *a <= pc);
        let name = if i > 0 { labels[i - 1].1.clone() } else { "?".into() };
        *acc.entry(name).or_default() += cpu.bus.t - t0;
    }
    let mut v: Vec<(String, u64)> = acc.into_iter().collect();
    v.sort_by(|a, b| b.1.cmp(&a.1));
    v
}

#[test]
#[ignore]
fn road_profile() {
    let mut rng = Rng(0x7AD0_0002);
    let mut r = rig(&mut rng);
    {
        let a = assemble(&(program().replace("code_end:", "") + " include \"scale.asm\"\ncode_end:\n"));
        let sym = |n: &str| a.symbols.iter().find(|(s, _)| s == n).unwrap().1;
        eprintln!(
            "sizes: road.asm {} bytes (the fill chains in aligned blocks; the tables are made into ROAD_LUT), scale.asm {} bytes",
            sym("rsp_draw") - sym("road_init"),
            sym("code_end") - sym("rsp_draw")
        );
    }
    let mut tot: std::collections::BTreeMap<String, u64> = Default::default();
    for _ in 0..40 {
        let dz = rng.u16() % 400;
        r.mv(dz);
        r.road.cam.x = (rng.u8() as i8) / 4;
        r.road.cam.eye = 35;
        r.road.cam.hz = 100;
        r.set_cam();
        let at = r.cpu.sym("road_project");
        for (n, t) in profile_call(&mut r.cpu, at) {
            *tot.entry(format!("P {n}")).or_default() += t / 40;
        }
        let at = r.cpu.sym("road_draw");
        for (n, t) in profile_call(&mut r.cpu, at) {
            *tot.entry(format!("D {n}")).or_default() += t / 40;
        }
    }
    let mut v: Vec<_> = tot.into_iter().collect();
    v.sort_by(|a, b| b.1.cmp(&a.1));
    eprintln!("{v:?}");
}

/// Scaled objects (scale.asm's rsp_draw against zx_gfx::road::draw_scaled):
/// make_scaled's sizes at random places, scales and crest rows.
#[test]
fn scaled_sprites_match_the_model() {
    let master = [
        "...######...",
        "..########..",
        ".##-####-##.",
        ".##########.",
        "....####....",
        "....#--#....",
        "....#--#....",
        "....####....",
        "....#--#....",
        "....#--#....",
        "....####....",
        "....#--#....",
        "...######...",
        "..########..",
    ];
    let big: Vec<String> = master.iter().flat_map(|r| {
        let w: String = r.chars().flat_map(|c| [c, c, c]).collect();
        [w.clone(), w.clone(), w]
    }).collect();
    let rows: Vec<&str> = big.iter().map(|s| s.as_str()).collect();
    let (obj, rep) = road::make_scaled(&rows, 900, 8, 1.32);
    eprintln!("make_scaled: {} bytes, sizes {:?}", rep.bytes, rep.sizes);
    let src = format!("{}\n include \"scale.asm\"\n{}", program().replace("code_end:", ""), obj.to_asm("obj", "test")) + "\ncode_end:\n assert code_end <= $A000\n";
    let a = assemble(&src.replace("        assert code_end <= $9000\n", ""));
    let mut cpu = Cpu::new(&a);
    let mut rng = Rng(0x5CA1_0001);
    cpu.call_sym("start");
    let rt = cpu.sym("ROAD_TAB");
    cpu.poke(rt + 0x29D, 0xC0);
    cpu.call_sym("rd_target");
    let at = cpu.sym("obj");
    let (mut cost, mut n, mut most) = (0u64, 0u64, 0u64);
    for _ in 0..3000 {
        let x = (rng.u16() % 400) as i16 - 70;
        let y = (rng.u16() % 260) as i16 - 20;
        let s = rng.u16() % 1100;
        let clip = if rng.u8() < 60 { rng.u8() } else { 192 };
        let rec: u16 = 0x9F00;
        let b = [x as u8, (x >> 8) as u8, y as u8, (y >> 8) as u8, s as u8, (s >> 8) as u8, clip, 0, 0, 0];
        for (i, v) in b.iter().enumerate() {
            cpu.poke(rec + i as u16, *v);
        }
        for i in 0..6144u16 {
            let v = rng.u8();
            cpu.poke(0xC000 + i, v);
        }
        let mut want: Vec<u8> = (0..6144).map(|i| cpu.peek(0xC000 + i as u16)).collect();
        cpu.cpu.hl = at;
        cpu.cpu.de = rec;
        let t = cpu.call_sym("rsp_draw");
        let drew = road::draw_scaled(&mut want, &obj, x, y, s, clip);
        assert_eq!(cpu.carry(), drew.is_some(), "drawn? x {x} y {y} s {s} clip {clip}");
        let got: Vec<u8> = (0..6144).map(|i| cpu.peek(0xC000 + i as u16)).collect();
        assert!(got == want, "x {x} y {y} s {s} clip {clip}: size {drew:?}");
        if drew.is_some() {
            cost += t;
            n += 1;
            most = most.max(t);
        }
    }
    eprintln!("rsp_draw: {n} drawn, mean {} T, most {most}", cost / n.max(1));
}

/// The 48K's shadow and road_copy on a 48K: a loop (HALT, road_copy, a
/// move, road_project, road_draw, road_sky, road_attrs into the shadow at
/// $C000) on a random course, watched by the beam: every frame must show
/// one picture, the view's changed bytes all read before road_copy wrote
/// them (the old picture) or all after (the new). Also the copy's place
/// in the frame and the 48K's update rate.
#[test]
fn road_copy_shows_whole_pictures_on_the_48k() {
    use zx::{Machine, Model};
    // (the code in uncontended RAM, as a 48K game must place road_copy;
    // the course, patterns and skyline above it)
    let (course_at, pats_at, pano_at) = (0xA400u16, 0xA800u16, 0xA900u16);
    let src = program().replace("        org $6000", "        org $8000").replace("assert code_end <= $9000", "assert code_end <= $A000").replace(
        "start:  call mx_init\n        ld hl,$9000\n        jp road_init",
        "start:  di
        ld sp,$5FF0
        ld iy,$5C3A
        call mx_init
        ld hl,$A400
        call road_init
        ld a,$C0
        ld (road_shadow),a
        ld hl,$A800
        call road_patterns
        ld hl,$A900
        ld (road_pano),hl
        ld hl,$7168
        ld (road_colours),hl
        ld a,35
        ld (road_cam+4),a
        ld a,100
        ld (road_cam+5),a
        im 1
        ei
.loop:  halt
        call road_copy
        ld hl,150
        call road_move
        ld a,(updates)
        and 63
        sub 32
        ld (road_cam+3),a
        call road_project
        call road_draw
        call road_sky
        call road_attrs
        ld hl,(updates)
        inc hl
        ld (updates),hl
        jr .loop
updates: dw 0",
    );
    let a = assemble(&src);
    let sym = |n: &str| a.symbols.iter().find(|(s, _)| s == n).unwrap_or_else(|| panic!("no {n}")).1;
    let mut m = Machine::new(Model::Spectrum48k);
    for _ in 0..120 {
        m.run_frame();
    }
    let mut rng = Rng(0x48C0_0001);
    let crs = course(&mut rng, 20, false);
    for (i, b) in crs.iter().enumerate() {
        m.poke(course_at + i as u16, *b);
    }
    let pats: Vec<u8> = (0..96).map(|_| rng.u8()).collect();
    for (i, b) in pats.iter().enumerate() {
        m.poke(pats_at + i as u16, *b);
    }
    for i in 0..512u16 {
        let v = rng.u8();
        m.poke(pano_at + i, v);
    }
    for (at, bytes) in &a.chunks {
        for (i, &v) in bytes.iter().enumerate() {
            m.poke(at + i as u16, v);
        }
    }
    m.cpu_mut().pc = sym("start");
    m.cpu_mut().halted = false;
    for _ in 0..60 {
        m.run_frame();
    }
    let (copy0, copy1) = (sym("road_copy"), sym("road_collect"));
    let b5 = m.physical_address(0x4000).unwrap();
    let phys: Vec<u32> = (0..6912).map(|o| b5 + o).collect();
    m.set_write_watch(&phys);
    let u0 = m.peek(sym("updates")) as u16 | (m.peek(sym("updates") + 1) as u16) << 8;
    let (mut mixed, mut frames_with_copy, mut first_t, mut last_t) = (0, 0, u32::MAX, 0u32);
    let frames = 400;
    for _ in 0..frames {
        let s0: Vec<u8> = (0..6912u16).map(|o| m.peek(0x4000 + o)).collect();
        m.take_write_hits();
        m.run_frame();
        let hits = m.take_write_hits();
        let s1: Vec<u8> = (0..6912u16).map(|o| m.peek(0x4000 + o)).collect();
        let mut last: std::collections::HashMap<u32, u32> = Default::default();
        for h in &hits {
            assert!((copy0..copy1).contains(&h.pc), "a write to the screen from {:04X}", h.pc);
            last.insert(h.phys - b5, h.t);
            first_t = first_t.min(h.t);
            last_t = last_t.max(h.t);
        }
        if hits.is_empty() {
            continue;
        }
        frames_with_copy += 1;
        let (mut old, mut new) = (0, 0);
        let (mut old_l, mut new_l) = ((999u32, 0u32), (999u32, 0u32));
        for (&o, &t) in &last {
            if s0[o as usize] == s1[o as usize] {
                continue;
            }
            let c = o % 32;
            let lines: Vec<u32> =
                if o < 6144 { vec![((o >> 8) & 7) | ((o >> 2) & 0x38) | ((o >> 5) & 0xC0)] } else { ((o - 6144) / 32 * 8..(o - 6144) / 32 * 8 + 8).collect() };
            for line in lines {
                let read = 14336 + 224 * line + 4 * c;
                if t <= read {
                    new += 1;
                    new_l = (new_l.0.min(line), new_l.1.max(line));
                } else {
                    old += 1;
                    old_l = (old_l.0.min(line), old_l.1.max(line));
                }
            }
        }
        if old > 0 && new > 0 {
            if mixed < 4 {
                eprintln!("mixed frame: {old} bytes read old (lines {old_l:?}), {new} new (lines {new_l:?}); writes {}..{} T", hits.first().map_or(0, |h| h.t), hits.last().map_or(0, |h| h.t));
            }
            mixed += 1;
        }
    }
    m.set_write_watch(&[]);
    let u1 = m.peek(sym("updates")) as u16 | (m.peek(sym("updates") + 1) as u16) << 8;
    let updates = u1.wrapping_sub(u0);
    eprintln!(
        "48K road_copy: {frames_with_copy} of {frames} frames written, {mixed} showing two pictures; the copy's writes from {first_t} to {last_t} T in a frame; \
         {updates} updates in {frames} frames ({:.1} a second: the road alone, with the copy)",
        updates as f64 * 50.0 / frames as f64
    );
    assert_eq!(mixed, 0, "frames showing two pictures");
    assert!(updates > 0);
}
