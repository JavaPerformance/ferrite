//! Kit's Sprites (games/kit/sprite_frames.asm): clipped, mirrored,
//! animated sprites, XOR objects and particles.

use ferrite_games::kit_support::{assemble, sprite_actors_program};

#[test]
fn sprite_frames_assembles() {
    for defs in ["", "SPR_MIRROR equ 1\n"] {
        let program = sprite_actors_program(defs, "start: ret\n");
        let a = assemble(&program);
        let old_include = program.replace("sprite_frames.asm", "sprites2.asm");
        assert_ne!(old_include, program);
        assert_eq!(a.chunks, assemble(&old_include).chunks);
        let end = a.symbol("code_end").unwrap();
        eprintln!("{defs:?}: code ends at {end:04X}, sprite_frames {} bytes", end - a.symbol("spr2_clear").unwrap());
    }
}

// ------------------------------------------------- interrupts (item 1)
//
// the base Kit's spr_blit reads the graphic with POP between DI and EI, about
// 2,500 T with interrupts off: much longer than the frame interrupt's
// pulse (32 T on the 48K, 36 T on the 128K), so an interrupt due while
// it runs is lost. The animated renderer's
// blit leaves interrupts on: the Kit's ISR with SPR_EXT switches to its
// own stack and puts back, from DE, the two bytes the CPU pushed into
// the graphic. These tests enter the blits at every T-state from just
// before the interrupt to past their end (the style of paging.rs), on
// the real machine with the Kit's own IM 2 handler counting interrupts,
// and check that none is lost, the screen is drawn right every time and
// the graphic is never changed; the base Kit's spr_blit, run the same way,
// loses the interrupt all through its DI window.

use ferrite_games::assets::{sprite2_frame_asm, sprite_frame_asm, sprite_from_art, FrameGeom};
use ferrite_games::harness::word;
use zx::{Machine, Model, Options};

/// Free memory of the Kit test program (TEST_DATA): the parking loop
/// and the call sled.
const PARK: u16 = 0xB000;
const SLED: u16 = 0xB010;

const ART: [&str; 24] = [
    "     ######     ",
    "   ##########   ",
    "  ############  ",
    " ###  ####  ### ",
    " ##    ##    ## ",
    "################",
    "################",
    "## ## #### ## ##",
    "################",
    " ############## ",
    "  ##  ####  ##  ",
    " ##   ####   ## ",
    "##   ######   ##",
    "#   ## ## ##   #",
    "   ##  ##  ##   ",
    "  ##   ##   ##  ",
    " ##    ##    ## ",
    "##############  ",
    "  ############  ",
    "   ##########   ",
    "    ########    ",
    "     ######     ",
    "      ####      ",
    "       ##       ",
];

/// The test program: slot 0 a 16 x 24 animation frame in full view,
/// slot 1 the same cut at the left edge (and mirrored with SPR_MIRROR),
/// each placed once (spr2_place); go0 / go1 blit them, k1go draws a base Kit
/// frame with the base Kit's spr_blit.
fn blit_program(mirror: bool) -> z80_asm::Assembly {
    let mut s = zx_gfx::Sprite::from_ascii(&ART);
    s.generate_mask(zx_gfx::MaskKind::Outline);
    let k1 = sprite_from_art(&ART[..16]);
    let code = format!(
        "start:  di
        ld sp,STACK_TOP
        call kit_init
        call spr_clear
        xor a
        ld de,big
        call spr_image
        xor a
        ld de,100
        ld bc,80
        call spr_move
        ld ix,SPR_TAB
        call spr2_place
        ld a,1
        ld de,big
        call spr_image
        ld a,1
        ld de,-3
        ld bc,120
        call spr_move
        IF SPR_MIRROR
        ld a,1
        ld e,1
        call spr_flip
        ENDIF
        ld ix,SPR_TAB+32
        call spr2_place
main:   jr main
go0:    ld ix,SPR_TAB
        jp spr2_blit
go1:    ld ix,SPR_TAB+32
        jp spr2_blit
k1go:   ld bc,40*256+40
        ld hl,k1frame
        jp spr_blit
gfx_start:
{}
{}
gfx_end:
",
        sprite2_frame_asm("big", &s, FrameGeom::centred(16, 24), 8),
        sprite_frame_asm("k1frame", &k1, 8)
    );
    assemble(&sprite_actors_program(if mirror { "SPR_MIRROR equ 1\n" } else { "" }, &code))
}

fn start(a: &z80_asm::Assembly, model: Model) -> Machine {
    let sym = |n: &str| a.symbol(n).unwrap_or_else(|| panic!("no symbol {n}"));
    for (at, bytes) in &a.chunks {
        let end = *at as u32 + bytes.len() as u32;
        assert!(end <= PARK as u32 || *at >= 0xB100, "the program uses {at:04X}-{end:04X}");
    }
    let mut mc = Machine::new(model);
    mc.set_options(Options { tape_sound: false, ..Default::default() });
    ferrite_games::kit_support::poke_chunks(&mut mc, a);
    {
        let c = mc.cpu_mut();
        (c.pc, c.sp, c.iff1, c.iff2, c.halted) = (sym("start"), 0x5800, false, false, false);
    }
    ferrite_games::kit_support::run_to(&mut mc, sym("main"), 500);
    mc
}

/// Call `routine` with interrupts on, entering it `k` T-states before the
/// next frame interrupt; run on until it has come back after the
/// interrupt. True if the interrupt was taken (`frames` + 1).
fn call_before_int(mc: &mut Machine, frames: u16, routine: u16, k: u32) -> bool {
    let len = mc.model().frame_tstates();
    mc.poke(PARK, 0x18);
    mc.poke(PARK + 1, 0xFE);
    {
        let c = mc.cpu_mut();
        (c.pc, c.sp, c.iff1, c.iff2, c.halted) = (PARK, 0xBD00, false, false, false);
    }
    mc.run_frame();
    // A delay of 28-39 T (LD A,n and NOPs) leads to the CALL (17 T).
    let call_at = len - k - 17;
    while mc.frame_tstate() + 12 + 28 <= call_at {
        mc.step_instruction();
    }
    let d = call_at - mc.frame_tstate();
    let sevens = (1..=4).find(|c| (d - 7 * c) % 4 == 0).unwrap();
    let mut code = Vec::new();
    for _ in 0..sevens {
        code.extend([0x3E, 0]);
    }
    code.extend(std::iter::repeat_n(0u8, ((d - 7 * sevens) / 4) as usize));
    code.push(0xCD);
    code.extend(routine.to_le_bytes());
    let wait = SLED + code.len() as u16;
    code.extend([0x18, 0xFE]);
    for (i, b) in code.iter().enumerate() {
        mc.poke(SLED + i as u16, *b);
    }
    {
        let c = mc.cpu_mut();
        (c.pc, c.iff1, c.iff2) = (SLED, true, true);
    }
    let before = word(mc, frames);
    let f0 = mc.frame_count();
    let mut entered = None;
    for _ in 0..40_000 {
        mc.step_instruction();
        let pc = mc.cpu().pc;
        if pc == routine && entered.is_none() {
            entered = Some(mc.frame_tstate());
        }
        if pc == wait && mc.frame_count() > f0 && mc.frame_tstate() > 100 {
            break;
        }
    }
    assert_eq!(mc.cpu().pc, wait, "{:?}: the call at k = {k} did not come back", mc.model());
    assert_eq!(entered, Some(len - k), "{:?}: entered at the wrong T-state", mc.model());
    let after = word(mc, frames);
    assert!(after.wrapping_sub(before) <= 1, "{:?}: two interrupts in one frame", mc.model());
    after != before
}

fn mem(mc: &Machine, from: u16, to: u16) -> Vec<u8> {
    (from..to).map(|a| mc.peek(a)).collect()
}

/// Every entry point from 8 T before the interrupt to past the blit's end.
#[test]
fn sprite_frames_blit_never_loses_the_frame_interrupt() {
    let mut report = Vec::new();
    for mirror in [false, true] {
        let a = blit_program(mirror);
        let sym = |n: &str| a.symbol(n).unwrap();
        let (frames, gfx) = (sym("frames"), (sym("gfx_start"), sym("gfx_end")));
        for model in [Model::Spectrum48k, Model::Spectrum128k] {
            let mut mc = start(&a, model);
            let graphic = mem(&mc, gfx.0, gfx.1);
            for (name, routine, window) in [("slot 0", sym("go0"), 3600), ("slot 1 (cut, mirrored?)", sym("go1"), 3600), ("the base Kit spr_blit", sym("k1go"), 2900)] {
                // The picture drawn without an interrupt (entered right after one).
                call_before_int(&mut mc, frames, routine, model.frame_tstates() - 400);
                let want = mem(&mc, 0x4000, 0x5800);
                let mut lost = Vec::new();
                let step = if mirror && name.starts_with("the base Kit") { 7 } else { 1 };
                for k in (8..=window).step_by(step) {
                    if !call_before_int(&mut mc, frames, routine, k) {
                        lost.push(k);
                    }
                    assert!(mem(&mc, 0x4000, 0x5800) == want, "{model:?} {name} k {k}: the picture differs");
                    assert!(mem(&mc, gfx.0, gfx.1) == graphic, "{model:?} {name} k {k}: the graphic was changed");
                }
                let span = match (lost.first(), lost.last()) {
                    (Some(a), Some(b)) => format!("{} entries lost, {a}..{b} T before the interrupt", lost.len()),
                    _ => "none lost".into(),
                };
                report.push(format!("mirror {mirror} {model:?} {name}: {span}"));
                if name.starts_with("the base Kit") {
                    assert!(lost.len() > 300, "{model:?}: the base Kit's DI blit should lose interrupts: {lost:?}");
                } else {
                    assert!(lost.is_empty(), "{model:?} {name}: interrupts lost at {lost:?}");
                }
            }
        }
    }
    eprintln!("{}", report.join("\n"));
}

// ------------------------------------------------------ the picture
//
// spr_render (Sprites) against a model, on the flat Z80: frames of
// 8x8 to 32x32 (8 and 4 shifts, mirrored at build time and at run time)
// at positions all round and past every edge of views of several sizes,
// over a patterned background: every pixel and every attribute as the
// model says, after drawing, after moving (the old place erased) and
// after hiding.

use ferrite_games::kit_support::{Cpu, Rng};
use zx_gfx::{MaskKind, Sprite};

const BG_ATTR: u8 = 0x38;
const INK: u8 = 0x42;

fn bg_byte(y: usize) -> u8 {
    if y & 1 == 0 { 0xAA } else { 0x55 }
}

struct Frame {
    sprite: Sprite,
    geom: FrameGeom,
    shifts: usize,
    label: String,
}

fn random_frame(r: &mut Rng, w: usize, h: usize, shifts: usize, label: &str) -> Frame {
    let mut s = Sprite::new(w, h);
    for y in 0..h {
        for x in 0..w {
            s.set_pixel(x, y, r.u8() & 3 != 0);
        }
    }
    s.generate_mask(MaskKind::Outline);
    // Some transparent pixels inside too.
    for _ in 0..w * h / 6 {
        let (x, y) = (r.u8() as usize % w, r.u8() as usize % h);
        s.set_pixel(x, y, false);
        s.set_opaque(x, y, false);
    }
    let geom = FrameGeom { hot_x: r.u8() % w as u8, hot_y: r.u8() % h as u8, box_x: 0, box_y: 0, box_w: 1, box_h: 1 };
    Frame { sprite: s, geom, shifts, label: label.into() }
}

/// The screen as the model draws `f` with its hotspot at x, y in the view
/// (columns, lines), mirrored or not: pixels (true = ink) and the cells it
/// colours.
fn model(f: &Frame, x: i32, y: i32, flip: bool, view: (u8, u8, u8, u8)) -> (Vec<u8>, Vec<u8>) {
    let s = f.sprite.padded(0, 0, f.sprite.width.div_ceil(8) * 8 - f.sprite.width, 0);
    let (w, h) = (s.width as i32, s.height as i32);
    let hx = if flip { w - 1 - f.geom.hot_x as i32 } else { f.geom.hot_x as i32 };
    let mut left = x - hx;
    let top = y - f.geom.hot_y as i32;
    // 4 shifts: the copy for x & 7 is shift (x & 6).
    let sh = left.rem_euclid(8);
    left -= sh - (sh as usize * f.shifts / 8 * 8 / f.shifts) as i32;
    let mut screen: Vec<u8> = (0..6144).map(|a| bg_byte(((a >> 8) & 7) as usize)).collect();
    let (cl, cr, ct, cb) = (view.0 as i32 * 8, view.1 as i32 * 8, view.2 as i32, view.3 as i32);
    for j in 0..h {
        for i in 0..w {
            let (px, py) = (left + i, top + j);
            if px < cl || px >= cr || py < ct || py >= cb {
                continue;
            }
            let si = if flip { w - 1 - i } else { i };
            if !s.opaque(si as usize, j as usize) {
                continue;
            }
            let a = ((py & 0xC0) << 5 | (py & 7) << 8 | (py & 0x38) << 2 | px >> 3) as usize;
            let bit = 0x80 >> (px & 7);
            if s.pixel(si as usize, j as usize) { screen[a] |= bit } else { screen[a] &= !bit }
        }
    }
    let mut attrs = vec![BG_ATTR; 768];
    let rows = (ct >> 3, (cb + 7) >> 3);
    // Cells: those of the image as drawn (padded to whole bytes), when
    // any of it is in the view.
    if left + w <= cl || left >= cr || top + h <= ct || top >= cb {
        return (screen, attrs);
    }
    let c0 = left.div_euclid(8);
    let c1 = (left + w - 1).div_euclid(8);
    for row in top.div_euclid(8)..=(top + h - 1).div_euclid(8) {
        for col in c0..=c1 {
            if col >= view.0 as i32 && col < view.1 as i32 && row >= rows.0 && row < rows.1 {
                attrs[(row * 32 + col) as usize] = (BG_ATTR & 0xF8) | INK;
            }
        }
    }
    (screen, attrs)
}

fn render_program(frames: &[Frame], mirror: bool) -> Cpu {
    // The frames take about 5.7 KB, more than is left below TILEMAP: the
    // big 8-copy ones go in the test data block.
    let mut src = String::from("start: ret\n");
    let mut high = String::new();
    for f in frames {
        let asm = sprite2_frame_asm(&f.label, &f.sprite, f.geom, f.shifts);
        if f.sprite.width * f.sprite.height >= 1024 && f.shifts == 8 {
            high += &asm;
        } else {
            src += &asm;
        }
    }
    if !high.is_empty() {
        src += &format!("frames_end:\n org ${:04X}\n{high} assert $ <= ACT_TAB\n org frames_end\n", ferrite_games::kit_support::TEST_DATA);
    }
    let a = assemble(&sprite_actors_program(if mirror { "SPR_MIRROR equ 1\n" } else { "" }, &src));
    let mut c = Cpu::new(&a);
    let (kv, glyphs) = (c.sym("KIT_VARS"), c.sym("GLYPHS"));
    c.poke(kv + 13, 0x40); // scr_hi
    for line in 0..8 {
        c.poke(glyphs + line * 256 + 1, bg_byte(line as usize)); // glyph 0 is blank by design
    }
    let (tm, ab) = (c.sym("TILEMAP"), c.sym("ATTRBG"));
    for i in 0..768 {
        c.poke(tm + i, 1);
        c.poke(ab + i, BG_ATTR);
    }
    for a in 0..6144u16 {
        c.poke(0x4000 + a, bg_byte(((a >> 8) & 7) as usize));
    }
    for a in 0..768 {
        c.poke(0x5800 + a, BG_ATTR);
    }
    c.call_sym("spr_clear");
    c
}

fn call_with(c: &mut Cpu, name: &str, a: u8, bc: u16, de: u16) {
    c.set_a(a);
    c.cpu.bc = bc;
    c.cpu.de = de;
    c.call_sym(name);
}

fn check_screen(c: &Cpu, want: &(Vec<u8>, Vec<u8>), what: &str) {
    for a in 0..6144usize {
        let got = c.peek(0x4000 + a as u16);
        if got != want.0[a] {
            let y = (a >> 5 & 0xC0) | (a >> 8 & 7) | (a >> 2 & 0x38);
            panic!("{what}: line {y} column {}: {got:08b}, the model {:08b}", a & 31, want.0[a]);
        }
    }
    for a in 0..768usize {
        let got = c.peek(0x5800 + a as u16);
        assert_eq!(got, want.1[a], "{what}: attribute of cell {} row {}", a % 32, a / 32);
    }
}

#[test]
fn sprite_frames_draws_clipped_frames_as_the_model() {
    let mut r = Rng(0x5EED_F00D_1234_5678);
    let frames = vec![
        random_frame(&mut r, 8, 8, 8, "f8"),
        random_frame(&mut r, 16, 16, 8, "f16"),
        random_frame(&mut r, 16, 16, 4, "f16q"),
        random_frame(&mut r, 21, 13, 8, "f21"),
        random_frame(&mut r, 32, 32, 8, "f32"),
        random_frame(&mut r, 32, 24, 4, "f32q"),
    ];
    let views = [(0u8, 32u8, 0u8, 192u8), (2, 30, 16, 176), (5, 6, 40, 48), (0, 32, 8, 192)];
    let mut cases = 0;
    for mirror in [false, true] {
        let mut c = render_program(&frames, mirror);
        for (fi, f) in frames.iter().enumerate() {
            let gfx = c.sym(&f.label);
            for &view in &views {
                call_with(&mut c, "spr_view", view.0, (view.3 as u16) << 8 | view.2 as u16, view.1 as u16);
                for n in 0..60 {
                    let flip = mirror && f.shifts == 8 && n % 2 == 1;
                    // Positions near every edge of the view and the screen, and anywhere.
                    let x = match n % 4 {
                        0 => view.0 as i32 * 8 - 40 + (r.u8() % 80) as i32,
                        1 => view.1 as i32 * 8 - 40 + (r.u8() % 80) as i32,
                        2 => -60 + (r.u16() % 380) as i32,
                        _ => (r.u8() as i32) - 20,
                    };
                    let y = match n % 3 {
                        0 => view.2 as i32 - 40 + (r.u8() % 80) as i32,
                        1 => view.3 as i32 - 40 + (r.u8() % 80) as i32,
                        _ => -60 + (r.u16() % 320) as i32,
                    };
                    call_with(&mut c, "spr_image", 3, 0, gfx);
                    call_with(&mut c, "spr_ink", 3, 0, INK as u16);
                    call_with(&mut c, "spr_flip", 3, 0, flip as u16);
                    call_with(&mut c, "spr_move", 3, y as u16, x as u16);
                    c.call_sym("spr_render");
                    let what = format!("mirror {mirror} {} view {view:?} at {x},{y} flip {flip}", f.label);
                    if std::env::var_os("S2_TRACE").is_some() {
                        eprintln!("{what}");
                    }
                    check_screen(&c, &model(f, x, y, flip, view), &what);
                    cases += 1;
                }
                // Hidden: everything back.
                c.set_a(3);
                c.call_sym("spr_hide");
                c.call_sym("spr_render");
                let blank: (Vec<u8>, Vec<u8>) = ((0..6144).map(|a| bg_byte((a >> 8) & 7)).collect(), vec![BG_ATTR; 768]);
                check_screen(&c, &blank, &format!("{} hidden", f.label));
                let _ = fi;
            }
        }
    }
    eprintln!("{cases} placements drawn as the model");
}
