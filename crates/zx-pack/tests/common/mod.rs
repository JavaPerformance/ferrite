//! Shared test data and helpers.

#![allow(dead_code)]

pub mod exact;

pub static ROM_48: &[u8] = include_bytes!("../../../../roms/48.rom");
pub static ROM_128_0: &[u8] = include_bytes!("../../../../roms/128-0.rom");

/// Deterministic pseudo-random bytes (xorshift64*).
pub fn random(n: usize, seed: u64) -> Vec<u8> {
    let mut s = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    (0..n)
        .map(|_| {
            s ^= s >> 12;
            s ^= s << 25;
            s ^= s >> 27;
            (s.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 56) as u8
        })
        .collect()
}

/// English prose (the 48K ROM's own messages are too short).
pub const TEXT: &str = "\
The ZX Spectrum is an 8-bit personal computer developed and marketed by \
Sinclair Research. It was released in the United Kingdom on 23 April 1982. \
Referred to during development as the ZX81 Colour and ZX82, it was launched \
as the ZX Spectrum to highlight the machine's colour display, which differed \
from the black-and-white display of its predecessor, the ZX81. The Spectrum \
was released as eight different models, ranging from the entry level with \
16 KB RAM released in 1982 to the ZX Spectrum +3 with 128 KB RAM and built \
in floppy disk drive in 1987; together they sold over 5 million units \
worldwide. The Spectrum was among the first home computers in the United \
Kingdom aimed at a mainstream audience, similar in significance to the \
Commodore 64 in the United States. The introduction of the ZX Spectrum led \
to a boom in companies producing software and hardware for the machine, the \
effects of which are still seen. Some credit it as the machine which \
launched the British information technology industry. Licensing deals and \
clones followed, and earned Clive Sinclair a knighthood for services to \
British industry. The machine's Zilog Z80 central processing unit runs at \
3.5 MHz. The video output is through an RF modulator and was designed for \
use with contemporary television sets, for a simple colour graphic display. \
Text can be displayed using 32 columns by 24 rows of characters from the \
ZX Spectrum character set or from a set provided within an application, \
from a palette of 15 shades: seven colours at two levels of brightness \
each, plus black. The image resolution is 256 by 192 with the same colour \
limitations. To conserve memory, colour is stored separate from the pixel \
bitmap in a low resolution, 32 by 24 grid overlay, corresponding to the \
character cells. In practice, this means that all pixels of an 8 by 8 \
character block share one foreground colour and one background colour. \
Altering graphics without taking this into account results in the \
distinctive colour clash. Games that made the most of the machine are \
still played and written today.";

/// A Spectrum screen drawn procedurally: a title in the ROM font at
/// several places, diagonal stripes, a filled circle, dithering, and
/// attribute bands, as loading screens tend to look.
pub fn synthetic_screen() -> Vec<u8> {
    let mut scr = vec![0u8; 6912];
    let mut set = |x: usize, y: usize| {
        let addr = ((y & 0xC0) << 5) | ((y & 7) << 8) | ((y & 0x38) << 2) | (x >> 3);
        scr[addr] |= 0x80 >> (x & 7);
    };
    for y in 0..192usize {
        for x in 0..256usize {
            let (dx, dy) = (x as i32 - 128, y as i32 - 100);
            let circle = dx * dx + dy * dy < 60 * 60;
            let stripes = (x + y) % 16 < 3 && y > 150;
            let dither = y < 40 && (x + y) % 2 == 0 && x > y * 2;
            if circle && (dx * dx + dy * dy > 50 * 50 || (x ^ y) & 4 == 0) || stripes || dither {
                set(x, y);
            }
        }
    }
    let font = &ROM_48[0x3D00..0x4000];
    for (row, col) in [(1usize, 4usize), (11, 9), (21, 2)] {
        for (i, c) in "FERRITE ZX PACK".bytes().enumerate() {
            let g = &font[(c - b' ') as usize * 8..][..8];
            for (line, &bits) in g.iter().enumerate() {
                let y = row * 8 + line;
                let addr = ((y & 0xC0) << 5) | ((y & 7) << 8) | ((y & 0x38) << 2) | (col + i);
                scr[addr] = bits;
            }
        }
    }
    for (cell, a) in scr[6144..].iter_mut().enumerate() {
        let (row, col) = (cell / 32, cell % 32);
        *a = match row {
            0..=3 => 0x47,
            4..=7 => 0x05 | ((col as u8 / 4) & 7) << 3,
            8..=15 => 0x42 | if (row + col) % 7 == 0 { 0x08 } else { 0 },
            _ => 0x0E | (((row + col) as u8) & 1) << 6,
        };
    }
    scr
}

/// The 48K's boot screen ("© 1982 Sinclair Research Ltd"), from the
/// emulator.
pub fn boot_screen() -> Vec<u8> {
    let mut m = zx::Machine::new(zx::Model::Spectrum48k);
    m.set_frame_skip(true);
    for _ in 0..120 {
        m.run_frame();
    }
    m.save_screen()
}

/// Data blocks of real tapes on this machine (read-only; empty if absent):
/// (description, bytes without flag and checksum).
pub fn real_tape_blocks() -> Vec<(String, Vec<u8>)> {
    let mut out = Vec::new();
    for path in [
        "/root/thingy/spectrum/games/horace-goes-to-the-tower/horace.tzx",
        "/root/thingy/spectrum/games/lighthouse-of-doom/lihouse.tap",
        "/root/thingy/spectrum/games/wonky-one-key/wonky_latest.tap",
    ] {
        let Ok(bytes) = std::fs::read(path) else { continue };
        let Ok(tape) = zx_tape::Tape::from_bytes(&bytes, path) else { continue };
        let name = path.rsplit('/').next().unwrap();
        for i in 0..tape.blocks().len() {
            if let Some(d) = tape.block_data(i)
                && d.len() > 1000
                && d[0] == 0xFF
            {
                out.push((format!("{name} block {i} ({} bytes)", d.len() - 2), d[1..d.len() - 1].to_vec()));
            }
        }
    }
    out
}

/// The 32x24 character screen as text (ROM font, normal or inverse).
pub fn screen_text(m: &zx::Machine) -> Vec<String> {
    let font = &ROM_48[0x3D00..0x4000];
    (0..24u16)
        .map(|row| {
            let mut s = String::new();
            for col in 0..32u16 {
                let mut cell = [0u8; 8];
                for (i, b) in cell.iter_mut().enumerate() {
                    let y = row * 8 + i as u16;
                    *b = m.peek(0x4000 | ((y & 0xC0) << 5) | ((y & 7) << 8) | ((y & 0x38) << 2) | col);
                }
                let found = (0..96).find(|&c| {
                    let g = &font[c * 8..c * 8 + 8];
                    g == cell || g.iter().zip(cell.iter()).all(|(a, b)| *a == !*b)
                });
                s.push(match found {
                    Some(95) => '©',
                    Some(c) => (b' ' + c as u8) as char,
                    None => '?',
                });
            }
            s.trim_end().to_string()
        })
        .collect()
}
