//! The per-machine previews are what the machines show: each target's
//! derived picture, placed on a screen, is poked into the emulator (`zx`
//! crate) of that model and the emulator's ULA output is compared pixel
//! for pixel with `Placed::render`.

use zx::{Machine, Model, PAPER_X, PAPER_Y};
use zx_assets::model::{ImageItem, Layer};
use zx_assets::target::{Placed, Target, derive};
use zx_gfx::Sprite;

/// The paper area (`w` pixels wide: 256, or 512 for hi-res).
fn paper(m: &Machine, w: usize) -> Vec<u32> {
    let (fw, _) = m.framebuffer_size();
    let px = fw / zx::SCREEN_WIDTH;
    let step = px * 256 / w;
    assert!(step >= 1, "the framebuffer has {px} pixels a Spectrum pixel");
    let fb = m.framebuffer();
    let mut v = Vec::with_capacity(w * 192);
    for y in 0..192 {
        for x in 0..w {
            v.push(fb[(PAPER_Y + y) * fw + PAPER_X * px + x * step]);
        }
    }
    v
}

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

fn model(t: Target) -> Model {
    match t {
        Target::Zx48 | Target::UlaPlus => Model::Spectrum48k,
        Target::Zx128 => Model::Spectrum128k,
        Target::Plus3 => Model::SpectrumPlus3,
        Target::TimexHiColour | Target::TimexHiRes => Model::TimexTc2048,
        Target::Pentagon => Model::Pentagon128,
    }
}

/// Show a placed picture on the target's machine.
fn show(t: Target, p: &Placed) -> Machine {
    let mut m = Machine::new(model(t));
    if t == Target::UlaPlus {
        let mut o = m.options().clone();
        o.ulaplus = true;
        m.set_options(o);
    }
    for _ in 0..150 {
        m.run_frame();
    }
    for (i, &b) in p.screen0.iter().enumerate() {
        m.poke(0x4000 + i as u16, b);
    }
    for (i, &b) in p.screen1.iter().enumerate() {
        m.poke(0x6000 + i as u16, b);
    }
    let mut code = String::from("        DI\n");
    if let Some(v) = p.scld {
        code += &format!("        LD A,{v}\n        OUT ($FF),A\n");
    }
    if let Some(pal) = &p.ulaplus {
        let entries: Vec<String> = pal.iter().map(|v| v.to_string()).collect();
        code += "        LD HL,palette
        LD E,0
pal:    LD BC,$BF3B
        LD A,E
        OUT (C),A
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
        OUT (C),A
        LD B,$FF
        LD A,1
        OUT (C),A
";
        code += &format!("done:   JR done\npalette: DB {}\n", entries.join(","));
    } else {
        code += "done:   JR done\n";
    }
    run_code(&mut m, &code);
    m
}

/// A colourful sprite: a red body, a bright cyan visor, a yellow belt, on
/// transparent ground (so the derivation has clash to resolve).
fn hero() -> ImageItem {
    let mut img = ImageItem::from_sprite(
        "hero",
        Sprite::from_ascii(&[
            "     ######     ",
            "    #......#    ",
            "   #.######.#   ",
            "   #.#....#.#   ",
            "   #.######.#   ",
            "    #......#    ",
            "  ############  ",
            " #.##########.# ",
            " #.#........#.# ",
            " #.##########.# ",
            "  ############  ",
            "    ##    ##    ",
            "   ###    ###   ",
            "  ####    ####  ",
        ]),
        false,
    );
    img.layers[0].ink = Some(2);
    let mut visor = Layer::empty("visor", 16, 14);
    for x in 5..11 {
        visor.sprite.set_pixel(x, 3, true);
        visor.sprite.set_opaque(x, 3, true);
    }
    visor.ink = Some(13);
    let mut belt = Layer::empty("belt", 16, 14);
    for x in 3..13 {
        belt.sprite.set_pixel(x, 8, true);
        belt.sprite.set_opaque(x, 8, true);
    }
    belt.ink = Some(6);
    img.layers.push(visor);
    img.layers.push(belt);
    img
}

#[test]
fn every_target_preview_is_what_its_machine_shows() {
    let img = hero();
    for t in Target::ALL {
        for (x_off, col, row) in [(0, 4, 3), (3, 20, 10)] {
            let d = derive(&img, t, 7, 1, x_off);
            let p = d.place(col, row, 1);
            let want = p.render();
            let m = show(t, &p);
            let got = paper(&m, want.width);
            let mine = want.to_argb();
            if let Some(i) = got.iter().zip(&mine).position(|(a, b)| a != b) {
                panic!(
                    "{t:?} offset {x_off}: first difference at ({},{}): emulator {:08X}, preview {:08X}",
                    i % want.width,
                    i / want.width,
                    got[i],
                    mine[i]
                );
            }
        }
    }
}

#[test]
fn the_previews_differ_where_the_machines_do() {
    let img = hero();
    let d48 = derive(&img, Target::Zx48, 7, 1, 0);
    let dhc = derive(&img, Target::TimexHiColour, 7, 1, 0);
    let dp = derive(&img, Target::Pentagon, 7, 1, 0);
    assert!(d48.differing_cells(&dp).is_empty(), "the Pentagon's picture is the 48K's");
    assert!(!d48.differing_cells(&dhc).is_empty(), "8x1 cells keep the visor and belt colours");
}
