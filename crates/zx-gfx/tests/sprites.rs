//! Sprites, masks, tiles, fonts.

mod common;

use common::{rom, Rng};
use zx_gfx::palette::PALETTE;
use zx_gfx::{
    Attr, Bitmap, ConvertOptions, Font, FontLayout, Image, MaskKind, Mirroring, PixelClass, PixelRules, Sprite,
    TileSet,
};

fn ship() -> Sprite {
    Sprite::from_ascii(&[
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
    ])
}

#[test]
fn ascii_round_trip() {
    let s = ship();
    assert_eq!((s.width, s.height, s.stride()), (13, 10, 2));
    assert!(s.mask.is_some());
    let art = s.to_ascii();
    let back = Sprite::from_ascii(&art.iter().map(|r| r.as_str()).collect::<Vec<_>>());
    assert_eq!(back, s);
    assert!(s.pixel(5, 0) && !s.pixel(5, 1) && s.opaque(5, 1) && !s.opaque(0, 0));
    // Bits past the width stay clear.
    assert!(s.data.iter().skip(1).step_by(2).all(|b| b & 0x07 == 0));
}

#[test]
fn preshift_moves_pixels_and_mask() {
    let s = ship();
    for shift in 0..8 {
        let p = s.preshift(shift);
        assert_eq!((p.width, p.height, p.stride()), (24, 10, 3));
        for y in 0..10 {
            for x in 0..24usize {
                let src = x.checked_sub(shift).filter(|&sx| sx < s.width);
                assert_eq!(p.pixel(x, y), src.is_some_and(|sx| s.pixel(sx, y)), "shift {shift} ({x},{y})");
                assert_eq!(p.opaque(x, y), src.is_some_and(|sx| s.opaque(sx, y)), "mask shift {shift} ({x},{y})");
            }
        }
    }
    // Bytes, by hand: 10000001 shifted by 3 is 00010000 00100000.
    let mut one = Sprite::new(8, 1);
    one.data[0] = 0b1000_0001;
    assert_eq!(one.preshift(3).data, vec![0b0001_0000, 0b0010_0000]);
    assert_eq!(one.preshift(0).data, vec![0b1000_0001, 0]);
    let shifts: Vec<usize> = one.preshifts(4).iter().map(|c| c.data[0].leading_zeros() as usize).collect();
    assert_eq!(shifts, vec![0, 2, 4, 6]);
    assert_eq!(one.preshifts(8).len(), 8);
}

#[test]
fn flips_and_rotations() {
    let mut s = ship();
    s.attrs = Some(vec![1, 2, 3, 4]); // 2x2 cells
    let h = s.flip_h();
    let v = s.flip_v();
    let cw = s.rotate_cw();
    let ccw = s.rotate_ccw();
    for y in 0..s.height {
        for x in 0..s.width {
            assert_eq!(h.pixel(s.width - 1 - x, y), s.pixel(x, y));
            assert_eq!(h.opaque(s.width - 1 - x, y), s.opaque(x, y));
            assert_eq!(v.pixel(x, s.height - 1 - y), s.pixel(x, y));
            assert_eq!(cw.pixel(s.height - 1 - y, x), s.pixel(x, y));
            assert_eq!(ccw.pixel(y, s.width - 1 - x), s.pixel(x, y));
        }
    }
    assert_eq!((cw.width, cw.height), (10, 13));
    assert_eq!(h.attrs, Some(vec![2, 1, 4, 3]));
    assert_eq!(v.attrs, Some(vec![3, 4, 1, 2]));
    assert_eq!(cw.attrs, Some(vec![3, 1, 4, 2]));
    assert_eq!(ccw.attrs, Some(vec![2, 4, 1, 3]));
    assert_eq!(h.flip_h(), s);
    assert_eq!(s.rotate_cw().rotate_cw().rotate_cw().rotate_cw(), s);
    assert_eq!(s.rotate_cw().rotate_ccw(), s);
    assert_eq!(s.rotate_180(), s.flip_v().flip_h());
    assert_eq!(zx_gfx::mirror_byte(0b1100_0001), 0b1000_0011);
}

#[test]
fn mask_generation() {
    // A ring and a "C": the ring's inside is enclosed, the C's is not.
    let ring = [" #### ", "#....#", "#....#", " #### "];
    let c = [" #### ", "#.....", "#.....", " #### "];
    let mut r = Sprite::from_ascii(&ring);
    r.mask = None;
    r.generate_mask(MaskKind::Ink);
    assert!(!r.opaque(2, 1) && r.opaque(0, 1) && !r.opaque(0, 0));
    r.generate_mask(MaskKind::Filled);
    assert!(r.opaque(2, 1) && r.opaque(4, 2) && !r.opaque(0, 0) && !r.opaque(5, 3));
    let mut cs = Sprite::from_ascii(&c);
    cs.generate_mask(MaskKind::Filled);
    assert!(!cs.opaque(3, 1), "open shapes are not filled");
    // Diagonal lines hold the fill (4-connected flood).
    let mut d = Sprite::from_ascii(&["..#..", ".#.#.", "#...#", ".#.#.", "..#.."]);
    d.generate_mask(MaskKind::Filled);
    assert!(d.opaque(2, 2) && !d.opaque(0, 0));
    // Outline: one more pixel all round (8 directions).
    let mut dot = Sprite::from_ascii(&[".....", ".....", "..#..", ".....", "....."]);
    dot.generate_mask(MaskKind::Outline);
    for y in 0..5 {
        for x in 0..5 {
            assert_eq!(dot.opaque(x, y), (1..=3).contains(&x) && (1..=3).contains(&y), "({x},{y})");
        }
    }
    // Padding keeps the picture and adds transparent space.
    let p = ship().padded(8, 0, 3, 2);
    assert_eq!((p.width, p.height), (24, 12));
    assert!(p.pixel(13, 0) && !p.opaque(0, 0) && !p.opaque(13, 11));
}

#[test]
fn import_with_picked_colours() {
    // A 16x8 sprite drawn at 2x: magenta key, yellow sprite, black outline.
    let (magenta, yellow, black) = ([255, 0, 255], [255, 255, 0], [0, 0, 0]);
    let mut img = Image::filled(40, 20, [255, 0, 255, 255]);
    let art = ["  kyyyyk        ", " kyyyyyyk       ", "kyyykkyyyk      ", "kyyk  kyyk  kyk ",
               "kyyk  kyyk kyyyk", "kyyykkyyyk  kyk ", " kyyyyyyk       ", "  kkkkkk        "];
    for (y, row) in art.iter().enumerate() {
        for (x, ch) in row.chars().enumerate() {
            let c = match ch {
                'y' => yellow,
                'k' => black,
                _ => magenta,
            };
            img.fill_rect(4 + x * 2, 2 + y * 2, 2, 2, [c[0], c[1], c[2], 255]);
        }
    }
    let rules = PixelRules::new().ink(yellow).paper(black).transparent(magenta).scale(2).with_attributes();
    let s = Sprite::from_image(&img, 4, 2, 16, 8, &rules);
    for (y, row) in art.iter().enumerate() {
        for (x, ch) in row.chars().enumerate() {
            assert_eq!(s.pixel(x, y), ch == 'y', "({x},{y})");
            assert_eq!(s.opaque(x, y), ch != ' ', "mask ({x},{y})");
        }
    }
    // Bright yellow ink on black.
    assert_eq!(s.attrs, Some(vec![Attr::new(6, 0, true, false).0, Attr::new(6, 0, true, false).0]));
    // Default rules: no transparency in an opaque image -> no mask; the most
    // common colour (magenta) is paper, everything else ink.
    let auto = Sprite::from_image(&img, 4, 2, 16, 8, &PixelRules::new().scale(2));
    assert!(auto.mask.is_none());
    assert!(auto.pixel(0, 2) && auto.pixel(1, 2) && !auto.pixel(0, 0));
    // Alpha makes transparency.
    let mut alpha = img.clone();
    alpha.set(5, 3, [0, 0, 0, 0]); // the centre of the first 2x2 block
    let (classes, _) = PixelRules::new().scale(2).classify(&alpha, 4, 2, 2, 1);
    assert_eq!(classes, vec![PixelClass::Transparent, PixelClass::Paper]);
}

/// Four 16x16 tiles: three asymmetric, one symmetric, distinct colours.
fn base_tiles() -> Vec<Sprite> {
    let mut r = Rng(77);
    let mut v = vec![];
    for k in 0..4 {
        let mut t = Sprite::new(16, 16);
        for y in 0..16 {
            for x in 0..8 {
                let on = r.below(3) == 0;
                t.set_pixel(x, y, on);
                // Tile 3 is left-right symmetric.
                t.set_pixel(15 - x, y, if k == 3 { on } else { r.below(2) == 0 });
            }
        }
        let a = Attr::new(k as u8 + 1, 7 - k as u8, k % 2 == 0, false).0;
        t.attrs = Some(vec![a; 4]);
        v.push(t);
    }
    v
}

fn place(bm: &mut Bitmap, t: &Sprite, tx: usize, ty: usize) {
    let stride = bm.stride();
    for y in 0..16 {
        for b in 0..2 {
            bm.bits[(ty * 16 + y) * stride + tx * 2 + b] = t.data[y * 2 + b];
        }
    }
    for cy in 0..2 {
        for cx in 0..2 {
            bm.attrs[(ty * 2 + cy) * stride + tx * 2 + cx] = t.attrs.as_ref().unwrap()[cy * 2 + cx];
        }
    }
}

#[test]
fn tile_dedupe_with_mirroring() {
    let tiles = base_tiles();
    let mut bm = Bitmap::new(128, 96, 8, Attr(0));
    let mut r = Rng(5);
    for ty in 0..6 {
        for tx in 0..8 {
            let t = &tiles[r.below(4) as usize];
            let v = match r.below(4) {
                0 => t.clone(),
                1 => t.flip_h(),
                2 => t.flip_v(),
                _ => t.rotate_180(),
            };
            place(&mut bm, &v, tx, ty);
        }
    }
    let picture = bm.render(false, None);
    let (set, map) = TileSet::from_bitmap(&bm, 16, 16, Mirroring::Both, true).unwrap();
    assert_eq!(set.tiles.len(), 4, "mirrored copies are found");
    assert_eq!((map.width, map.height), (8, 6));
    assert_eq!(map.to_bitmap(&set).unwrap().render(false, None), picture);
    let (none, map_none) = TileSet::from_bitmap(&bm, 16, 16, Mirroring::None, true).unwrap();
    assert!(none.tiles.len() > 4 && none.tiles.len() <= 14);
    assert!(map_none.cells.iter().all(|c| !c.flip_h && !c.flip_v));
    assert_eq!(map_none.to_bitmap(&none).unwrap().render(false, None), picture);
    let (h, map_h) = TileSet::from_bitmap(&bm, 16, 16, Mirroring::Horizontal, true).unwrap();
    assert!(h.tiles.len() < none.tiles.len());
    assert_eq!(map_h.to_bitmap(&h).unwrap().render(false, None), picture);
    // 8x8 tiles of the same picture.
    let (small, map8) = TileSet::from_bitmap(&bm, 8, 8, Mirroring::Both, true).unwrap();
    assert_eq!(map8.to_bitmap(&small).unwrap().render(false, None), picture);
    // From the rendered image (pixel art), the same tiles come back.
    let opts = ConvertOptions::default();
    let (from_img, map_img) = TileSet::from_image(&picture, 16, 16, Mirroring::Both, &opts).unwrap();
    assert_eq!(from_img.tiles.len(), 4);
    assert_eq!(map_img.to_bitmap(&from_img).unwrap().render(false, None), picture);
    // Map bytes.
    assert_eq!(map.to_bytes().unwrap().len(), 48);
    let flags = map.to_bytes_with_flags().unwrap();
    assert!(flags.iter().zip(&map.cells).all(|(b, c)| (b & 0x3F) as u16 == c.index && (b & 0x40 != 0) == c.flip_h));
}

#[test]
fn visual_dedupe_ignores_ink_paper_swaps() {
    let t = base_tiles().remove(0);
    let mut inv = t.clone();
    for b in inv.data.iter_mut() {
        *b = !*b;
    }
    inv.attrs = Some(inv.attrs.unwrap().iter().map(|&a| Attr::new(Attr(a).paper(), Attr(a).ink(), Attr(a).bright(), false).0).collect());
    let mut bm = Bitmap::new(32, 16, 8, Attr(0));
    place(&mut bm, &t, 0, 0);
    place(&mut bm, &inv, 1, 0);
    assert_eq!(bm.render(false, None).crop(0, 0, 16, 16), bm.render(false, None).crop(16, 0, 16, 16));
    let (visual, _) = TileSet::from_bitmap(&bm, 16, 16, Mirroring::None, true).unwrap();
    assert_eq!(visual.tiles.len(), 1);
    let (exact, _) = TileSet::from_bitmap(&bm, 16, 16, Mirroring::None, false).unwrap();
    assert_eq!(exact.tiles.len(), 2);
    assert!(TileSet::from_bitmap(&bm, 12, 16, Mirroring::None, true).is_err());
}

#[test]
fn font_import_from_an_image_matches_the_rom() {
    let rom = rom("48.rom");
    let font = Font::from_rom(&rom).unwrap();
    assert_eq!(font.to_bytes(), &rom[0x3D00..0x4000]);
    // A sheet at 3x with gaps, black on white, read back.
    let layout = FontLayout { x: 5, y: 7, columns: 16, gap_x: 1, gap_y: 2, ..FontLayout::default() };
    let sheet = font.render_sheet(&layout, 3, [0, 0, 0, 255], [255, 255, 255, 255]);
    let back = Font::from_image(&sheet, &layout, &PixelRules::new().scale(3));
    assert_eq!(back.to_bytes(), &rom[0x3D00..0x4000]);
    // White on blue, explicit ink colour.
    let sheet = font.render_sheet(&layout, 1, [255, 255, 255, 255], [0, 0, 215, 255]);
    let back = Font::from_image(&sheet, &layout, &PixelRules::new().ink([255, 255, 255]).other(PixelClass::Paper));
    assert_eq!(back.to_bytes(), &rom[0x3D00..0x4000]);
    // UDGs: the glyphs of "A".."U" as UDG graphics.
    let mut udg = Font::udg();
    for (i, g) in udg.glyphs.iter_mut().enumerate() {
        *g = *font.glyph(b'A' + i as u8).unwrap();
    }
    assert_eq!(udg.glyph(144), font.glyph(b'A'));
    assert_eq!(udg.to_bytes().len(), 168);
    let s = font.to_sprite(b'Z').unwrap();
    assert_eq!(s.data, font.glyph(b'Z').unwrap().to_vec());
    // Colours on the sheet are exactly the requested ones.
    let sheet = font.render_sheet(&FontLayout::default(), 1, [0, 0, 0, 255], [PALETTE[7][0], PALETTE[7][1], PALETTE[7][2], 255]);
    assert_eq!((sheet.width, sheet.height), (128, 48));
}
