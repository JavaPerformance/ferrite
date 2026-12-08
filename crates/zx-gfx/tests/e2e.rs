//! End to end: pictures made here, shown by the emulator (`zx` crate),
//! compared pixel for pixel with this crate's own rendering.

mod common;

use common::{photo, rom};
use zx::{Machine, Model, PAPER_X, PAPER_Y};
use zx_gfx::{
    convert, convert_hicolour, convert_ulaplus, Attr, ConvertOptions, Dither, Fit, Font, FontLayout, Image,
    PixelRules, Screen,
};

/// The paper area of the framebuffer (every `px`-th pixel horizontally).
fn paper(m: &Machine) -> Vec<u32> {
    let (w, _) = m.framebuffer_size();
    let px = w / zx::SCREEN_WIDTH;
    let fb = m.framebuffer();
    let mut v = Vec::with_capacity(256 * 192);
    for y in 0..192 {
        for x in 0..256 {
            let i = (PAPER_Y + y) * w + (PAPER_X + x) * px;
            for k in 1..px {
                assert_eq!(fb[i + k], fb[i], "double-width pixel ({x},{y})");
            }
            v.push(fb[i]);
        }
    }
    v
}

fn assert_same(machine: &[u32], mine: &[u32], what: &str) {
    let diff = machine.iter().zip(mine).position(|(a, b)| a != b);
    if let Some(i) = diff {
        panic!("{what}: first difference at ({},{}): emulator {:08X}, render {:08X}", i % 256, i / 256, machine[i], mine[i]);
    }
}

fn booted(model: Model) -> Machine {
    let mut m = Machine::new(model);
    for _ in 0..150 {
        m.run_frame();
    }
    m
}

/// Run machine code at $8000 (assembled with z80-asm) for a few frames.
fn run_code(m: &mut Machine, src: &str) {
    let asm = z80_asm::assemble(&format!("        ORG $8000\n{src}")).expect("test program assembles");
    for (addr, bytes) in &asm.chunks {
        for (i, &b) in bytes.iter().enumerate() {
            m.poke(addr + i as u16, b);
        }
    }
    m.cpu_mut().pc = 0x8000;
    m.cpu_mut().halted = false;
    for _ in 0..5 {
        m.run_frame();
    }
}

#[test]
fn converted_scr_matches_the_emulator() {
    let img = photo(640, 480);
    for d in [Dither::None, Dither::Bayer4, Dither::FloydSteinberg] {
        let c = convert(&img, &ConvertOptions { dither: d, fit: Fit::Cover, ..ConvertOptions::default() });
        let mut m = Machine::new(Model::Spectrum48k);
        m.load_file("picture.scr", &c.result.to_scr()).unwrap();
        assert_same(&paper(&m), &c.result.render_argb(false), &format!("{d:?}"));
    }
}

#[test]
fn flash_phases_match_the_emulator() {
    let font = Font::from_rom(&rom("48.rom")).unwrap();
    let mut s = Screen::new();
    for i in 0..22 * 32 {
        let a = Attr::new((i % 8) as u8, ((i / 8) % 8) as u8, i % 3 == 0, i % 2 == 0);
        font.print(&mut s, i % 32, i / 32, &[32 + (i % 96) as u8], a);
    }
    let mut m = booted(Model::Spectrum48k);
    m.load_file("chars.scr", &s.to_scr()).unwrap();
    let (off, on) = (s.render_argb(false), s.render_argb(true));
    let mut seen = [0usize; 2];
    for _ in 0..40 {
        m.run_frame();
        let p = paper(&m);
        // The ROM keeps the bottom two lines (its copyright message).
        let top = 22 * 8 * 256;
        if p[..top] == off[..top] {
            seen[0] += 1;
        } else {
            assert_same(&p[..top], &on[..top], "flash on");
            seen[1] += 1;
        }
    }
    assert!(seen[0] >= 16 && seen[1] >= 16, "both phases seen: {seen:?}");
}

/// The ROM prints its own character set (RST $10); the picture the
/// emulator shows is read back as a font and must equal the ROM's bytes.
#[test]
fn font_read_from_the_roms_own_printing() {
    let rom = rom("48.rom");
    let mut m = booted(Model::Spectrum48k);
    run_code(
        &mut m,
        "        LD A,2
        CALL $1601      ; CHAN-OPEN: upper screen
        LD A,32
loop:   PUSH AF
        RST $10
        POP AF
        INC A
        CP 128
        JR NZ,loop
done:   JR done",
    );
    let fb = m.framebuffer();
    let (w, h) = m.framebuffer_size();
    let shot = Image::from_argb(w, h, fb);
    let layout = FontLayout { x: PAPER_X, y: PAPER_Y, columns: 32, count: 96, first: 32, gap_x: 0, gap_y: 0 };
    let font = Font::from_image(&shot, &layout, &PixelRules::new());
    assert_eq!(font.to_bytes(), &rom[0x3D00..0x4000]);
    // And the screen memory equals what Font::print makes.
    let mut mine = Screen::new();
    font.print(&mut mine, 0, 0, &(32..128).collect::<Vec<u8>>(), Attr::new(0, 7, false, false));
    let scr: Vec<u8> = (0x4000..0x5B00).map(|a| m.peek(a as u16)).collect();
    let emu = Screen::from_scr(&scr).unwrap();
    for row in 0..3 {
        for col in 0..32 {
            assert_eq!(emu.attr(col, row), mine.attr(col, row));
            for y in 0..8 {
                assert_eq!(emu.byte(col, row * 8 + y), mine.byte(col, row * 8 + y), "cell ({col},{row}) line {y}");
            }
        }
    }
}

#[test]
fn timex_hicolour_matches_the_tc2048() {
    let img = photo(512, 384);
    let c = convert_hicolour(&img, &ConvertOptions { dither: Dither::Bayer4, fit: Fit::Cover, ..ConvertOptions::default() });
    let mut m = booted(Model::TimexTc2048);
    let bytes = c.result.to_bytes();
    for (i, &b) in bytes[..6144].iter().enumerate() {
        m.poke(0x4000 + i as u16, b);
    }
    for (i, &b) in bytes[6144..].iter().enumerate() {
        m.poke(0x6000 + i as u16, b);
    }
    // SCLD mode 2: hi-colour.
    run_code(&mut m, "        LD A,2\n        OUT ($FF),A\ndone:   JR done");
    assert_same(&paper(&m), &c.result.render(false).to_argb(), "hi-colour");
}

#[test]
fn ulaplus_matches_the_emulator() {
    let img = photo(512, 384);
    let c = convert_ulaplus(&img, &ConvertOptions { dither: Dither::FloydSteinberg, fit: Fit::Cover, ..ConvertOptions::default() });
    let mut m = Machine::new(Model::Spectrum48k);
    let mut o = m.options().clone();
    o.ulaplus = true;
    m.set_options(o);
    for _ in 0..150 {
        m.run_frame();
    }
    let palette: Vec<String> = c.result.palette.iter().map(|v| v.to_string()).collect();
    m.load_file("picture.scr", &c.result.screen.to_scr()).unwrap();
    run_code(
        &mut m,
        &format!(
            "        LD HL,palette
        LD E,0
pal:    LD BC,$BF3B
        LD A,E
        OUT (C),A       ; register: palette entry E
        LD B,$FF
        LD A,(HL)
        OUT (C),A
        INC HL
        INC E
        LD A,E
        CP 64
        JR NZ,pal
        LD BC,$BF3B
        LD A,$40
        OUT (C),A       ; register: mode
        LD B,$FF
        LD A,1
        OUT (C),A       ; palette on
done:   JR done
palette: DB {}",
            palette.join(",")
        ),
    );
    assert_same(&paper(&m), &c.result.render().to_argb(), "ULAplus");
}
