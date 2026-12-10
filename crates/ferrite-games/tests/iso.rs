//! K8: the isometric module (games/kit/iso.asm, `iso_`).
//!
//! * The spike: one room of 8 x 8 cells
//!   with blocks, 6 movers (24 x 24 pictures, boxes 12 x 12 x 12)
//!   bouncing round it and off each other, timed update by update on the
//!   emulated 48K and 128K (contention included); the frame rate each
//!   reaches. Writes `iso-spike.txt` to `harness::shots_dir()`.
//! * The picture iso_frame leaves on the screen equals zx_assets::iso's
//!   reference renderer (the room drawn whole, back to front), byte for
//!   byte, after every update of the spike.
//! * Movement: walls, blocks, pushing, falling, landing, touching.

use ferrite_games::{harness, kit_support};
use zx_assets::iso::{art, Bx, Frame, Obj, Scene, AREA_H, CELL};

const ROW: usize = 16; // ISO_ROW
const COL: usize = 4; // ISO_COL

fn line_addr(y: usize) -> u16 {
    (0x4000 | ((y & 0xC0) << 5) | ((y & 7) << 8) | ((y & 0x38) << 2)) as u16
}

/// The spike's frames: 0 floor, 1 wall along x, 2 along y, 3 stone block,
/// 4 the movers (12 x 12 x 12 boxes; `small`: 8 x 8 x 12, 16 x 20
/// pictures, the size of a game's figures), 5 a pushable crate.
fn frames_for(small: bool) -> Vec<Frame> {
    let m = if small { 8 } else { CELL };
    vec![
        art::floor(),
        art::wall(36, true),
        art::wall(36, false),
        art::block(CELL, CELL, CELL, art::Style::Stone),
        art::block(m, m, CELL, art::Style::Brick),
        art::block(CELL, CELL, CELL, art::Style::Crate),
    ]
}

/// Blocks of the spike's room (x, y, z in cells).
const BLOCKS: [(u8, u8, u8); 7] = [(2, 2, 0), (2, 2, 1), (5, 2, 0), (2, 5, 0), (5, 5, 0), (5, 5, 1), (0, 4, 0)];

/// Movers: start (x, y), velocity per update (dx, dy).
const MOVERS: [(u8, u8, i8, i8); 6] = [(2, 2, 4, 2), (84, 2, -2, 4), (2, 84, 4, -4), (84, 84, -4, -2), (38, 38, 2, 4), (40, 84, -4, 4)];

fn program(n_movers: usize, small: bool) -> String {
    let fr = frames_for(small);
    let m = if small { 8 } else { 12 };
    let mut data = String::new();
    let names = ["f_floor", "f_wall_x", "f_wall_y", "f_stone", "f_mover", "f_crate"];
    for (f, n) in fr.iter().zip(names) {
        data += &f.to_asm(n);
    }
    data += "types:\n        db 12,12,12\n        dw f_stone\n";
    data += &format!("room:\n        db $38,8,8\n        dw f_floor,f_wall_x,f_wall_y\n        db %00010000,%00000100\n        dw types\n        db {}\n", BLOCKS.len());
    for (x, y, z) in BLOCKS {
        data += &format!("        db {},{},{},0\n", x * CELL, y * CELL, z * CELL);
    }
    data += "movers:\n";
    for (x, y, _, _) in MOVERS.iter().take(n_movers) {
        data += &format!("        db ISO_SHOWN+ISO_SOLID,{x},{y},0,{m},{m},12,0\n        dw f_mover\n");
    }
    data += "vel:\n";
    for (_, _, dx, dy) in MOVERS.iter().take(n_movers) {
        data += &format!("        db {dx},{dy}\n");
    }
    let code = format!(
        "NMOV equ {n_movers}
start:  di
        ld sp,STACK_TOP
        call kit_init
        call iso_init
        ld hl,room
        call iso_room
        ld b,0
        ld hl,movers
.n:     push bc
        push hl
        ld a,b
        ex de,hl
        call iso_new
        pop hl
        ld de,10
        add hl,de
        pop bc
        inc b
        ld a,b
        cp NMOV
        jr nz,.n
        call iso_frame
ready:  nop
loop:   ld b,0
.m:     push bc
        ld a,b
        add a,a
        ld l,a
        ld h,0
        ld de,vel
        add hl,de
        push hl
        ld e,(hl)
        inc hl
        ld c,(hl)
        ld a,b
        call iso_move
        pop hl
        bit 0,a                 ; ISO_BLOCK_X: turn round
        jr z,.x
        push af
        ld a,(hl)
        neg
        ld (hl),a
        pop af
.x:     inc hl
        bit 1,a
        jr z,.y
        ld a,(hl)
        neg
        ld (hl),a
.y:     pop bc
        inc b
        ld a,b
        cp NMOV
        jr nz,.m
        call iso_frame
mark:   jr loop
{data}"
    );
    format!(
        "KIT_VARS equ $5B00\nMIRROR_BUF equ $5E00\nMIRROR_START equ $DB00\nIM2_PAGE equ $BE\nSTACK_TOP equ $BE00\n\
         ISO_MAX equ 16\nISO_W equ 24\nISO_H equ 160\nISO_COL equ 4\nISO_ROW equ 16\nISO_CX equ 96\nISO_CY equ 64\n\
         ISO_CELL equ 12\nISO_BUF equ $C000\nISO_LMAX equ 16\n\
         ISO_TAB equ $B000\nISO_VARS equ $B100\nISO_DIRTY equ $B1C0\nISO_LTAB equ $B200\n\
         org $8000\n{code}\n include \"core.asm\"\n include \"iso.asm\"\ncode_end:\n assert code_end <= ISO_TAB\n assert ISO_BUF_END <= $E000\n"
    )
}

/// The scene the machine holds now (its object table), for the reference
/// renderer.
fn scene_of(m: &zx::Machine, a: &z80_asm::Assembly) -> Scene {
    let sym = |n: &str| a.symbol(n).unwrap_or_else(|| panic!("no {n}"));
    let small = m.peek(sym("ISO_TAB") + 4) == 8;
    let fr = frames_for(small);
    let names = ["f_floor", "f_wall_x", "f_wall_y", "f_stone", "f_mover", "f_crate"];
    let addrs: Vec<u16> = names.iter().map(|n| sym(n)).collect();
    let mut s = Scene { frames: fr, floor: Some(0), wall_x: Some(1), wall_y: Some(2), nx: 8, ny: 8, doors_x: 0x10, doors_y: 0x04, objs: Vec::new() };
    let tab = sym("ISO_TAB");
    for slot in 0..16u16 {
        let r = |k: u16| m.peek(tab + slot * 16 + k);
        let flags = r(0);
        let gfx = r(8) as u16 | (r(9) as u16) << 8;
        let frame = if flags & 1 != 0 { addrs.iter().position(|&a| a == gfx) } else { None };
        s.objs.push(Obj { bx: Bx::new(r(1), r(2), r(3), r(4), r(5), r(6)), frame, fixed: flags & 2 != 0 });
    }
    s
}

/// Lines of the play area that differ from the reference renderer.
fn compare(m: &zx::Machine, s: &Scene) -> Vec<usize> {
    let want = s.render();
    (0..AREA_H)
        .filter(|&y| {
            let w = want.line_bytes(y);
            let bad = (0..24).any(|c| m.peek(line_addr(ROW + y) + (COL + c) as u16) != w[c]);
            bad
        })
        .collect()
}

/// T-states of each update (from one `mark` to the next), `n` updates.
fn updates(m: &mut zx::Machine, mark: u16, n: usize, mut each: impl FnMut(&zx::Machine)) -> Vec<u64> {
    let frame_len = m.model().frame_tstates() as u64;
    m.set_breakpoints(&[mark]);
    let mut out = Vec::new();
    let mut last: Option<u64> = None;
    let mut guard = 0;
    while out.len() < n && guard < n * 20 + 100 {
        guard += 1;
        if !m.run_frame().breakpoint {
            continue;
        }
        let now = m.frame_count() * frame_len + m.frame_tstate() as u64;
        if let Some(l) = last {
            out.push(now - l);
        }
        each(m);
        last = Some(now);
    }
    m.set_breakpoints(&[]);
    out
}

#[test]
fn iso_spike_frame_rate() {
    let mut report = String::new();
    for (n, small) in [(6usize, false), (4, false), (3, false), (6, true), (5, true), (4, true)] {
        let a = kit_support::assemble(&program(n, small));
        let code = a.symbol("code_end").unwrap() - 0x8000;
        for model in [zx::Model::Spectrum48k, zx::Model::Spectrum128k] {
            let mut m = kit_support::start_machine(&a, model, "ready");
            // the room's drawing: from ready to the first mark
            let mut bad_lines = 0;
            let costs = updates(&mut m, a.symbol("mark").unwrap(), 400, |m| {
                let s = scene_of(m, &a);
                assert!(s.tangles().is_empty(), "boxes interpenetrate: {:?}", s.tangles());
                let bad = compare(m, &s);
                bad_lines += bad.len();
            });
            if n == 6 && !small && model == zx::Model::Spectrum48k {
                let prof = harness::profile(&mut m, &a.symbols, 200);
                let top: Vec<String> = prof.iter().take(16).map(|(n, t)| format!("{n} {t:.0}")).collect();
                let line = format!("  T a frame by routine: {}\n", top.join(", "));
                eprint!("{line}");
                report += &line;
            }
            let mut sorted = costs.clone();
            sorted.sort();
            let frame = model.frame_tstates() as u64;
            let worst = *sorted.last().unwrap();
            let mean = costs.iter().sum::<u64>() / costs.len() as u64;
            let p90 = sorted[sorted.len() * 9 / 10];
            let rate = |t: u64| 50.0 / t.div_ceil(frame) as f64;
            let line = format!(
                "{:?}, {n} movers of {}: update mean {mean} T, 90% {p90}, worst {worst} ({:.2} frames): {:.1} fps at the worst, {:.1} at 90%; code {code} bytes; wrong lines vs the reference: {bad_lines}\n",
                model,
                if small { "16 x 20 px (8 x 8 x 12)" } else { "24 x 24 px (12 x 12 x 12)" },
                worst as f64 / frame as f64,
                rate(worst),
                rate(p90)
            );
            eprint!("{line}");
            report += &line;
            if n == 6 && !small {
                let want = scene_of(&m, &a).render();
                let mut img = zx_gfx::Image::new(192, 160);
                for y in 0..160 { for x in 0..192 { if want.get(x, y) { img.set(x, y, [0,0,0,255]); } else { img.set(x, y, [255,255,255,255]); } } }
                std::fs::create_dir_all(harness::shots_dir()).unwrap();
                std::fs::write(harness::shots_dir().join(format!("iso-spike-ref-{}.png", model.id())), img.scaled(2).encode_png()).unwrap();
                std::fs::write(harness::shots_dir().join(format!("iso-spike-{}.png", model.id())), harness::png(&m, 2)).unwrap();
            }
            assert_eq!(bad_lines, 0, "{model:?} {n}: the screen differs from the reference renderer");
        }
    }
    std::fs::create_dir_all(harness::shots_dir()).unwrap();
    std::fs::write(harness::shots_dir().join("iso-spike.txt"), &report).unwrap();
}

/// The spike's room on the flat Z80, iso_init and iso_room called, no
/// movers: slot `s`'s record address.
fn flat_room() -> (kit_support::Cpu, u16) {
    let a = kit_support::assemble(&program(0, true).replace("NMOV equ 0", "NMOV equ 1"));
    let mut c = kit_support::Cpu::new(&a);
    c.call_sym("iso_init");
    c.cpu.hl = c.sym("room");
    c.call_sym("iso_room");
    assert_eq!(c.a(), BLOCKS.len() as u8, "blocks placed");
    let tab = c.sym("ISO_TAB");
    (c, tab)
}

fn put(c: &mut kit_support::Cpu, tab: u16, slot: u16, flags: u8, b: [u8; 6]) {
    let r = tab + slot * 16;
    c.poke(r, flags | 0x80);
    for (i, v) in b.iter().enumerate() {
        c.poke(r + 1 + i as u16, *v);
    }
    let g = c.sym("f_mover");
    c.poke(r + 8, g as u8);
    c.poke(r + 9, (g >> 8) as u8);
}

fn mv(c: &mut kit_support::Cpu, slot: u8, dx: i8, dy: i8) -> u8 {
    c.set_a(slot);
    c.cpu.de = dx as u8 as u16;
    c.cpu.bc = dy as u8 as u16;
    c.call_sym("iso_move");
    c.a()
}

fn fall(c: &mut kit_support::Cpu, slot: u8, dz: i8) -> u8 {
    c.set_a(slot);
    c.cpu.de = dz as u8 as u16;
    c.call_sym("iso_fall");
    c.a()
}

const SOLID: u8 = 4;
const SHOWN: u8 = 1;

#[test]
fn iso_moves_stop_at_walls_and_blocks() {
    let (mut c, tab) = flat_room();
    put(&mut c, tab, 0, SHOWN | SOLID, [2, 14, 0, 8, 8, 12]);
    // the room's edge
    assert_eq!(mv(&mut c, 0, -4, 0), 1 | 4, "x edge");
    assert_eq!(c.peek(tab + 1), 0);
    assert_eq!(mv(&mut c, 0, 0, 100), 2 | 8, "y edge");
    assert_eq!(c.peek(tab + 2), 96 - 8);
    // a block (cell 2, 2: x 24-35, y 24-35): stopped touching it
    put(&mut c, tab, 0, SHOWN | SOLID, [10, 26, 0, 8, 8, 12]);
    assert_eq!(mv(&mut c, 0, 8, 0), 1, "blocked along x");
    assert_eq!(c.peek(tab + 1), 16, "touching the block");
    // above it (z 24: over the stack of two) it passes
    put(&mut c, tab, 0, SHOWN | SOLID, [10, 26, 24, 8, 8, 12]);
    assert_eq!(mv(&mut c, 0, 8, 0), 0);
    assert_eq!(c.peek(tab + 1), 18);
    // a hidden object collides with nothing
    put(&mut c, tab, 1, SHOWN | SOLID, [40, 14, 0, 8, 8, 12]);
    put(&mut c, tab, 0, SHOWN | SOLID, [30, 14, 0, 8, 8, 12]);
    assert_eq!(mv(&mut c, 0, 4, 0), 1, "slot 1 in the way");
    assert_eq!(c.peek(tab + 1), 32);
    c.set_a(1);
    c.call_sym("iso_hide");
    assert_eq!(mv(&mut c, 0, 4, 0), 0, "slot 1 hidden");
}

#[test]
fn iso_pushes_crates_and_crates_stop() {
    let (mut c, tab) = flat_room();
    // a pusher (ISO_PUSHER) and a crate (ISO_PUSH) in row y 12-23
    put(&mut c, tab, 0, SHOWN | SOLID | 16, [4, 14, 0, 8, 8, 12]);
    put(&mut c, tab, 1, SHOWN | SOLID | 8, [20, 12, 0, 12, 12, 12]);
    assert_eq!(mv(&mut c, 0, 4, 0), 0);
    assert_eq!(mv(&mut c, 0, 4, 0), 0, "touching, not pushing yet");
    assert_eq!(c.peek(tab + 1), 12);
    let r = mv(&mut c, 0, 4, 0);
    assert_eq!(r & 16, 16, "pushed: {r}");
    assert_eq!((c.peek(tab + 1), c.peek(tab + 16 + 1)), (16, 24), "both moved 4");
    for _ in 0..30 {
        mv(&mut c, 0, 4, 0);
    }
    assert_eq!(c.peek(tab + 16 + 1), 96 - 12, "the crate stops at the room's edge");
    assert_eq!(c.peek(tab + 1), 96 - 12 - 8, "and the pusher at the crate");
    // not a pusher: the crate is a wall
    put(&mut c, tab, 0, SHOWN | SOLID, [70, 14, 0, 8, 8, 12]);
    assert_eq!(mv(&mut c, 0, 8, 0), 1);
    assert_eq!((c.peek(tab + 1), c.peek(tab + 16 + 1)), (76, 84), "stopped at the crate, which stays");
    // touching: the crate is next to slot 0
    c.set_a(0);
    c.cpu.de = 0;
    c.call_sym("iso_touch");
    assert_eq!(c.a(), 1, "iso_touch finds the crate");
    c.set_a(0);
    c.cpu.de = 2;
    c.call_sym("iso_touch");
    assert_eq!(c.a(), 255, "nothing else");
}

#[test]
fn iso_falls_onto_blocks_and_the_floor() {
    let (mut c, tab) = flat_room();
    // over the stack at cell 2, 2 (two blocks: top at z 24)
    put(&mut c, tab, 0, SHOWN | SOLID, [26, 26, 40, 8, 8, 12]);
    let mut n = 0;
    while fall(&mut c, 0, -4) == 0 {
        n += 1;
        assert!(n < 20);
    }
    assert_eq!(c.peek(tab + 3), 24, "on the stack's top");
    // over the floor
    put(&mut c, tab, 0, SHOWN | SOLID, [40, 14, 6, 8, 8, 12]);
    assert_eq!(fall(&mut c, 0, -4), 0);
    assert_eq!(fall(&mut c, 0, -4), 1);
    assert_eq!(c.peek(tab + 3), 0, "on the floor");
    // jumping into the underside of a block: stopped under it
    // (slot 9 is the block in cell 0, 4: lifted to z 20-31)
    put(&mut c, tab, 0, SHOWN | SOLID, [2, 50, 0, 8, 8, 12]);
    c.poke(tab + 9 * 16 + 3, 20);
    let _ = fall(&mut c, 0, 10);
    assert_eq!(c.peek(tab + 3), 8, "its head under the block");
    // not moved: not marked
    c.poke(tab, SHOWN | SOLID);
    put(&mut c, tab, 2, SHOWN | SOLID, [70, 14, 0, 8, 8, 12]);
    c.poke(tab + 32, SHOWN | SOLID);
    assert_eq!(fall(&mut c, 2, -4), 1);
    assert_eq!(c.peek(tab + 32) & 0x80, 0, "standing still is not a move");
}
