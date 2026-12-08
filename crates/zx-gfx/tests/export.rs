//! Export: the generated assembler source assembles (crates/z80-asm) to
//! exactly the bytes of the binary export.

mod common;

use common::rom;
use zx_gfx::export::{
    bytes_asm, font_asm, label, preshifted_asm, preshifted_bytes, screen_asm, sprite_asm, sprite_bytes, tilemap_asm,
    tilemap_bytes, tileset_asm, tileset_bytes, AsmOptions, Layout, MaskPlacement, MaskPolarity, Order, Radix,
};
use zx_gfx::{Font, Mirroring, Screen, Sprite, TileSet};

/// z80-asm reads `%` right after `DB` as modulo, so `DB %0101` does not
/// assemble (yet). Sources using `Radix::Binary` that fail only for that
/// reason are skipped (None); everything else must assemble.
fn try_assemble(src: &str, radix: Radix) -> Option<(Vec<u8>, z80_asm::Assembly)> {
    let full = format!("        ORG $8000\n{src}");
    match z80_asm::assemble(&full) {
        Ok(_) => Some(assemble(src)),
        Err(errs) if radix == Radix::Binary && errs.iter().all(|e| e.message.contains("found '%'")) => None,
        Err(_) => Some(assemble(src)),
    }
}

/// Assemble at $8000; the output must be one contiguous block.
fn assemble(src: &str) -> (Vec<u8>, z80_asm::Assembly) {
    let full = format!("        ORG $8000\n{src}");
    let asm = z80_asm::assemble(&full).unwrap_or_else(|errs| {
        let msgs: Vec<String> = errs.iter().map(|e| e.to_string()).collect();
        panic!("assembly failed:\n{}\n---\n{full}", msgs.join("\n"))
    });
    let mut bytes = vec![];
    let mut next = 0x8000u16;
    for (addr, chunk) in &asm.chunks {
        assert_eq!(*addr, next, "contiguous output");
        bytes.extend_from_slice(chunk);
        next = next.wrapping_add(chunk.len() as u16);
    }
    (bytes, asm)
}

fn ship() -> Sprite {
    let mut s = Sprite::from_ascii(&[
        "     ##      ",
        "    #..#     ",
        "   #....#    ",
        "  #..##..#   ",
        " #..####..#  ",
        "#..######..# ",
        "#.##....##.##",
        " ##  ##  ##  ",
        "  #  ##  #   ",
        "     ##      ",
    ]);
    s.attrs = Some(vec![0x47, 0x42, 0x06, 0x45]);
    s
}

const ORDERS: [Order; 5] = [Order::RowMajor, Order::ColumnMajor, Order::Cells, Order::ScreenOrder, Order::Zigzag];
const MASKS: [MaskPlacement; 5] = [
    MaskPlacement::None,
    MaskPlacement::Interleaved,
    MaskPlacement::InterleavedDataFirst,
    MaskPlacement::MaskFirst,
    MaskPlacement::MaskAfter,
];

#[test]
fn every_layout_assembles_to_its_bytes() {
    let sprites = [ship(), ship().preshift(3), Sprite::from_ascii(&["#.#.#.#.", "########"])];
    let (mut n, mut skipped) = (0, 0);
    for s in &sprites {
        for order in ORDERS {
            for mask in MASKS {
                for polarity in [MaskPolarity::And, MaskPolarity::Opaque] {
                    for attrs in [false, true] {
                        let layout = Layout { order, mask, polarity, attrs };
                        let expect = sprite_bytes(s, &layout);
                        for radix in [Radix::BinarySuffix, Radix::Binary, Radix::Hex, Radix::Decimal] {
                            for (per_line, comments) in [(0, true), (5, false), (0, false)] {
                                let o = AsmOptions { label: "ship".into(), layout, radix, per_line, comments };
                                let src = sprite_asm(s, &o);
                                let Some((bytes, asm)) = try_assemble(&src, radix) else {
                                    skipped += 1;
                                    continue;
                                };
                                assert_eq!(bytes, expect, "{layout:?} {radix:?} per_line {per_line}\n{src}");
                                assert_eq!(asm.symbol("ship"), Some(0x8000));
                                n += 1;
                            }
                        }
                    }
                }
            }
        }
    }
    eprintln!("{n} sources assembled; {skipped} with '%' binary skipped (z80-asm reads DB % as modulo)");
}

#[test]
fn layouts_by_hand() {
    // 16x2: data F0 0F / AA 55; opaque mask FF F0 / 0F FF.
    let s = Sprite { width: 16, height: 2, data: vec![0xF0, 0x0F, 0xAA, 0x55], mask: Some(vec![0xFF, 0xF0, 0x0F, 0xFF]), attrs: None };
    let l = |order, mask, polarity| Layout { order, mask, polarity, attrs: false };
    use MaskPlacement as M;
    use MaskPolarity::{And, Opaque};
    assert_eq!(sprite_bytes(&s, &l(Order::RowMajor, M::None, And)), [0xF0, 0x0F, 0xAA, 0x55]);
    assert_eq!(sprite_bytes(&s, &l(Order::ColumnMajor, M::None, And)), [0xF0, 0xAA, 0x0F, 0x55]);
    assert_eq!(sprite_bytes(&s, &l(Order::Cells, M::None, And)), [0xF0, 0xAA, 0x0F, 0x55]);
    assert_eq!(sprite_bytes(&s, &l(Order::Zigzag, M::None, And)), [0xF0, 0x0F, 0x55, 0xAA]);
    assert_eq!(
        sprite_bytes(&s, &l(Order::RowMajor, M::Interleaved, And)),
        [0x00, 0xF0, 0x0F, 0x0F, 0xF0, 0xAA, 0x00, 0x55]
    );
    assert_eq!(
        sprite_bytes(&s, &l(Order::RowMajor, M::InterleavedDataFirst, And)),
        [0xF0, 0x00, 0x0F, 0x0F, 0xAA, 0xF0, 0x55, 0x00]
    );
    assert_eq!(
        sprite_bytes(&s, &l(Order::RowMajor, M::MaskFirst, Opaque)),
        [0xFF, 0xF0, 0x0F, 0xFF, 0xF0, 0x0F, 0xAA, 0x55]
    );
    assert_eq!(
        sprite_bytes(&s, &l(Order::ColumnMajor, M::MaskAfter, And)),
        [0xF0, 0xAA, 0x0F, 0x55, 0x00, 0xF0, 0x0F, 0x00]
    );
    // Screen order: lines 0, 8, 1, 9, ... like screen memory.
    let mut tall = Sprite::new(8, 16);
    for y in 0..16 {
        tall.data[y] = y as u8;
    }
    let screen_order = sprite_bytes(&tall, &l(Order::ScreenOrder, M::None, And));
    assert_eq!(screen_order, [0, 8, 1, 9, 2, 10, 3, 11, 4, 12, 5, 13, 6, 14, 7, 15]);
    // Cells: 16x16 = four 8x8 cells, top-left, top-right, bottom-left, bottom-right.
    let mut quad = Sprite::new(16, 16);
    for y in 0..16 {
        quad.data[y * 2] = (y * 2) as u8;
        quad.data[y * 2 + 1] = (y * 2 + 1) as u8;
    }
    let cells = sprite_bytes(&quad, &l(Order::Cells, M::None, And));
    let expect: Vec<u8> = [(0..8, 0), (0..8, 1), (8..16, 0), (8..16, 1)]
        .iter()
        .flat_map(|(ys, c)| ys.clone().map(move |y| (y * 2 + c) as u8))
        .collect();
    assert_eq!(cells, expect);
    // A sprite without a mask is opaque over its width only.
    let narrow = Sprite::from_ascii(&["#.#"]);
    assert_eq!(sprite_bytes(&narrow, &l(Order::RowMajor, M::Interleaved, And)), [0b0001_1111, 0b1010_0000]);
}

#[test]
fn ascii_art_comments() {
    let src = sprite_asm(&ship(), &AsmOptions { label: "ship".into(), layout: Layout::MASKED, ..AsmOptions::default() });
    assert!(src.contains("DB 11111001b,00000110b,11111111b,00000000b ; |     ##      |"), "{src}");
    let pct = sprite_asm(&ship(), &AsmOptions { label: "ship".into(), radix: Radix::Binary, ..AsmOptions::default() });
    assert!(pct.contains("DB %00000110,%00000000 ; |     ##      |"), "{pct}");
    assert!(src.contains("; 13 x 10 pixels (2 bytes x 10 lines), masked"));
    let cells = sprite_asm(&ship(), &AsmOptions { label: "ship".into(), layout: Layout::CELLS, ..AsmOptions::default() });
    assert!(cells.contains("; |#.##....##.##|"), "{cells}");
}

#[test]
fn preshifted_set_assembles() {
    let s = ship();
    let o = AsmOptions { label: "ship".into(), layout: Layout::MASKED, ..AsmOptions::default() };
    let src = preshifted_asm(&s, 4, &o);
    let (bytes, asm) = assemble(&src);
    let body = preshifted_bytes(&s, 4, &Layout::MASKED);
    assert_eq!(&bytes[8..], &body[..]);
    // The table holds the copies' addresses.
    for (i, shift) in [0, 2, 4, 6].iter().enumerate() {
        let addr = asm.symbol(&format!("ship_{shift}")).unwrap();
        assert_eq!(u16::from_le_bytes([bytes[i * 2], bytes[i * 2 + 1]]), addr);
        assert_eq!(addr as usize, 0x8000 + 8 + i * body.len() / 4);
    }
}

#[test]
fn rom_font_assembles_to_the_rom() {
    let rom = rom("48.rom");
    let font = Font::from_rom(&rom).unwrap();
    for radix in [Radix::BinarySuffix, Radix::Binary, Radix::Hex] {
        let src = font_asm(&font, &AsmOptions { label: "font".into(), radix, ..AsmOptions::default() });
        if let Some((bytes, _)) = try_assemble(&src, radix) {
            assert_eq!(bytes, &rom[0x3D00..0x4000], "{radix:?}");
        }
    }
}

#[test]
fn tiles_map_and_screen_assemble() {
    let mut screen = Screen::new();
    let font = Font::from_rom(&rom("48.rom")).unwrap();
    font.print(&mut screen, 0, 0, b"HELLO WORLD! HELLO WORLD!", zx_gfx::Attr::new(2, 6, true, false));
    let (set, map) = TileSet::from_screen(&screen, 16, 16, Mirroring::Both).unwrap();
    for attrs in [false, true] {
        let layout = Layout { attrs, ..Layout::CELLS };
        let src = tileset_asm(&set, &AsmOptions { label: "tiles".into(), layout, ..AsmOptions::default() });
        assert_eq!(assemble(&src).0, tileset_bytes(&set, &layout), "attrs {attrs}");
    }
    for flags in [false, true] {
        let src = tilemap_asm(&map, "level1", Radix::Decimal, flags).unwrap();
        assert_eq!(assemble(&src).0, tilemap_bytes(&map, flags).unwrap());
    }
    let src = screen_asm(&screen, "title screen");
    let (bytes, asm) = assemble(&src);
    assert_eq!(bytes, screen.to_scr());
    assert!(asm.symbol("title_screen").is_some());
    let raw = bytes_asm("data", &[1, 2, 3, 250], Radix::Hex, 3, Some("two\nlines"));
    assert_eq!(assemble(&raw).0, [1, 2, 3, 250]);
}

#[test]
fn labels_are_made_valid() {
    assert_eq!(label("my sprite-1"), "my_sprite_1");
    assert_eq!(label("2fast"), "_2fast");
    assert_eq!(label(""), "_");
}
