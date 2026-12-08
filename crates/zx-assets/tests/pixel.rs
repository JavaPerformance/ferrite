//! U5.1: the pixel editor's operations on the asset model: each tool's
//! effect on every kind of plane, undo and redo, masks and pre-shifts
//! against hand-checked bytes, tile duplicates and flips, font bytes, the
//! SCREEN$ round trip and the converter. All pictures are made here.

use zx_assets::model::*;
use zx_assets::pixel::{self, AttrPaint, Flip, Mask, Region, Transform};
use zx_assets::{Op, Px, UndoStack};
use zx_gfx::{Font, Sprite};

fn sprite(rows: &[&str]) -> Sprite {
    Sprite::from_ascii(rows)
}

/// A document with one of each kind: an image, a tile set, a font, a screen.
fn doc() -> Document {
    let mut d = Document::default();
    let mut img = ImageItem::from_sprite("hero", sprite(&["..##....", ".####...", "..##...."]), false);
    img.shifts = 8;
    let tiles = TilesItem {
        name: "walls".into(),
        w: 8,
        h: 8,
        tiles: vec![
            Tile { sprite: sprite(&["##......", "#.......", "........", "........", "........", "........", "........", "........"]), flags: vec![] },
            Tile { sprite: sprite(&["......##", ".......#", "........", "........", "........", "........", "........", "........"]), flags: vec![] },
            Tile { sprite: sprite(&["##......", "#.......", "........", "........", "........", "........", "........", "........"]), flags: vec![] },
            Tile { sprite: sprite(&["........", "........", "........", "........", "........", "........", "#.......", "##......"]), flags: vec![] },
            Tile { sprite: sprite(&["#.#.#.#.", "........", "........", "........", "........", "........", "........", "........"]), flags: vec![] },
        ],
    };
    let mut font = Font::blank(32, 96);
    // 'A' (code 65) drawn by hand, 6 pixels wide.
    font.glyphs[33] = [0x00, 0x38, 0x44, 0x44, 0x7C, 0x44, 0x44, 0x00];
    for op in [
        Op::Put { item: Item::Image(img), at: None },
        Op::Put { item: Item::Tiles(tiles), at: None },
        Op::Put { item: Item::Font(FontItem { name: "letters".into(), font }), at: None },
        Op::Put { item: Item::Screen(ScreenItem::new("title", ScreenMode::Standard)), at: None },
    ] {
        d.apply(&op).unwrap();
    }
    d
}

fn plane(d: &Document, item: &str, p: usize) -> Sprite {
    let it = d.get(item).unwrap();
    let img = pixel::plane_image(it, p).unwrap();
    let layer = if matches!(it, Item::Image(_)) { p } else { 0 };
    img.layers[layer].sprite.clone()
}

#[test]
fn shapes_and_fills() {
    assert_eq!(pixel::line((0, 0), (3, 1)), vec![(0, 0), (1, 0), (2, 1), (3, 1)]);
    let r = pixel::shape((0, 0), (3, 2), false);
    assert_eq!(r.len(), 10, "a 4x3 rectangle's outline");
    let e = pixel::shape((0, 0), (8, 4), true);
    assert!(e.contains(&(0, 2)) && e.contains(&(8, 2)) && e.contains(&(4, 0)) && e.contains(&(4, 4)));
    // A fill over a 16-wide plane spreads everywhere, or stays in its cell.
    let s = Sprite::new(16, 8);
    assert_eq!(pixel::flood(&s, 3, 3, None).len(), 128);
    let in_cell = pixel::flood(&s, 3, 3, Some(8));
    assert_eq!(in_cell.len(), 64);
    assert!(in_cell.iter().all(|&(x, _)| x < 8));
    // Timex 8x1 cells: one line of 8.
    assert_eq!(pixel::flood(&s, 9, 5, Some(1)), (8..16).map(|x| (x, 5)).collect::<Vec<_>>());
    // Bounded by ink.
    let w = sprite(&["...#....", "...#....", "...#....", "########"]);
    assert_eq!(pixel::flood(&w, 0, 0, None).len(), 9);
}

#[test]
fn every_tool_paints_every_kind_of_plane_and_undoes() {
    let original = doc();
    let mut d = original.clone();
    let mut u: UndoStack<Op> = UndoStack::new();
    // Pencil/line on each kind: image layer, tile 3, glyph 'A', screen.
    for (item, p) in [("hero", 0), ("walls", 3), ("letters", 33), ("title", 0)] {
        let px = pixel::paint_px(&pixel::line((0, 2), (5, 2)), 8, 8, true, true);
        u.apply(&mut d, format!("Line on {item}"), Op::Paint { item: item.into(), plane: p, pixels: px }).unwrap();
        let s = plane(&d, item, p);
        assert!((0..=5).all(|x| s.pixel(x, 2)), "{item}: the line is drawn");
    }
    // Rectangle on the screen.
    let px = pixel::paint_px(&pixel::shape((10, 10), (20, 15), false), 256, 192, true, true);
    u.apply(&mut d, "Rectangle", Op::Paint { item: "title".into(), plane: 0, pixels: px }).unwrap();
    assert!(plane(&d, "title", 0).pixel(10, 15) && !plane(&d, "title", 0).pixel(15, 12));
    // Fill inside the rectangle, kept in its cell.
    let s = plane(&d, "title", 0);
    let region = pixel::flood(&s, 12, 12, Some(8));
    assert!(region.iter().all(|&(x, y)| (8..16).contains(&x) && (8..16).contains(&y)));
    let at: Vec<(i32, i32)> = region.iter().map(|&(x, y)| (x as i32, y as i32)).collect();
    u.apply(&mut d, "Fill", Op::Paint { item: "title".into(), plane: 0, pixels: pixel::paint_px(&at, 256, 192, true, true) }).unwrap();
    assert!(plane(&d, "title", 0).pixel(12, 12) && !plane(&d, "title", 0).pixel(17, 12), "the fill stopped at the cell");
    // Transforms: flip, rotate, shift, wrap.
    let before = plane(&d, "walls", 0);
    { let op = pixel::transform(&d, "walls", 0, None, Transform::FlipH).unwrap(); u.apply(&mut d, "Flip", op).unwrap(); }
    assert_eq!(plane(&d, "walls", 0).data, before.flip_h().data);
    let g = plane(&d, "letters", 33);
    { let op = pixel::transform(&d, "letters", 33, None, Transform::Rotate).unwrap(); u.apply(&mut d, "Rotate", op).unwrap(); }
    assert_eq!(plane(&d, "letters", 33).data, g.rotate_cw().data);
    let h0 = plane(&d, "hero", 0);
    { let op = pixel::transform(&d, "hero", 0, None, Transform::Wrap(-3, 0)).unwrap(); u.apply(&mut d, "Wrap", op).unwrap(); }
    let h1 = plane(&d, "hero", 0);
    for y in 0..h0.height {
        for x in 0..8 {
            assert_eq!(h1.pixel(x, y), h0.pixel((x + 3) % 8, y), "wrapped ({x}, {y})");
        }
    }
    { let op = pixel::transform(&d, "hero", 0, Some(Region { x: 0, y: 0, w: 8, h: 3 }), Transform::Shift(0, 1)).unwrap(); u.apply(&mut d, "Shift", op).unwrap(); }
    assert_eq!(plane(&d, "hero", 0).data[1], h1.data[0]);
    assert!(pixel::transform(&d, "hero", 0, None, Transform::Rotate).is_err(), "8x3 cannot turn");
    // Colours: ink, paper, bright and flash per cell.
    let paint = AttrPaint { ink: Some(2), paper: Some(6), bright: Some(true), flash: Some(true) };
    { let op = pixel::attr_op(&d, "title", 0, &[(1, 1), (2, 1)], paint, 8, 0x38).unwrap(); u.apply(&mut d, "Colour", op).unwrap(); }
    let Item::Screen(sc) = d.get("title").unwrap() else { panic!() };
    assert_eq!(sc.bitmap.attrs[32 + 1], 0x80 | 0x40 | (6 << 3) | 2);
    // An image without colours gets its cells (8x2 on a multicolour target).
    { let op = pixel::attr_op(&d, "hero", 0, &[(0, 0)], AttrPaint { ink: Some(4), ..AttrPaint::default() }, 2, 0x38).unwrap(); u.apply(&mut d, "Colour hero", op).unwrap(); }
    let a = d.image("hero").unwrap().attrs.clone().unwrap();
    assert_eq!((a.cell_h, a.get(0, 0), a.get(0, 1)), (2, Some(0x3C), Some(0x38)));
    { let op = pixel::attr_op(&d, "walls", 4, &[(0, 0)], AttrPaint { paper: Some(1), ink: None, ..AttrPaint::default() }, 8, 0x38).unwrap(); u.apply(&mut d, "Colour tile", op).unwrap(); }
    assert!(pixel::attr_op(&d, "letters", 33, &[(0, 0)], paint, 8, 0x38).is_err(), "fonts have no colours");
    // Undo everything: the document as it was; redo: as it was after.
    let after = d.clone();
    while u.undo(&mut d).is_some() {}
    assert_eq!(d, original);
    while u.redo(&mut d).is_some() {}
    assert_eq!(d, after);
    // Text round trip of the edited document.
    let back = zx_assets::text::parse(&after.to_text()).unwrap();
    assert_eq!(back.items, after.items);
}

#[test]
fn masks_and_preshifts_against_hand_checked_bytes() {
    let d = doc();
    let img = d.image("hero").unwrap().clone();
    // ..##.... / .####... / ..##....
    let mask = |m: Mask| {
        let mut d2 = d.clone();
        d2.apply(&pixel::mask_op(&img, m)).unwrap();
        d2.image("hero").unwrap().layers[0].sprite.mask.clone()
    };
    assert_eq!(mask(Mask::None), None);
    assert_eq!(mask(Mask::Ink), Some(vec![0x30, 0x78, 0x30]));
    assert_eq!(mask(Mask::Filled), Some(vec![0x30, 0x78, 0x30]));
    assert_eq!(mask(Mask::Outline), Some(vec![0xFC, 0xFC, 0xFC]));
    let mut d2 = d.clone();
    d2.apply(&pixel::mask_op(&img, Mask::AutoOutline)).unwrap();
    assert!(d2.image("hero").unwrap().outline);
    // Hand-edited: a transparent pixel painted into the outline mask.
    d2.apply(&pixel::mask_op(&img, Mask::Outline)).unwrap();
    d2.apply(&Op::Paint { item: "hero".into(), plane: 0, pixels: vec![Px { x: 0, y: 0, ink: false, opaque: false }] }).unwrap();
    assert_eq!(d2.image("hero").unwrap().layers[0].sprite.mask.as_ref().unwrap()[0], 0x7C);

    // Pre-shifts of the outline-masked sprite, 2 copies (shift 0 and 4),
    // (mask, data) pairs with mask 1 = transparent.
    let mut s = img.clone();
    s.layers[0].sprite.generate_mask(zx_gfx::MaskKind::Outline);
    s.shifts = 2;
    let copies = pixel::preshifts(&s);
    assert_eq!(copies.len(), 2);
    // Line 0: data 0x30 0x00, opaque 0xFC 0x00 -> mask 0x03 0xFF.
    assert_eq!(&pixel::copy_bytes(&copies[0])[..4], &[0x03, 0x30, 0xFF, 0x00]);
    // Shift 4: data 0x03 0x00, opaque 0x0F 0xC0 -> mask 0xF0 0x3F.
    assert_eq!(&pixel::copy_bytes(&copies[1])[..4], &[0xF0, 0x03, 0x3F, 0x00]);
    // Line 1 of shift 4: .####... -> data 0x07 0x80; opaque 0x0F 0xC0.
    assert_eq!(&pixel::copy_bytes(&copies[1])[4..8], &[0xF0, 0x07, 0x3F, 0x80]);
    assert_eq!(pixel::copy_bytes(&copies[0]).len(), 3 * 2 * 2);
    // 8 shifts: shift 1 of line 0 is data 0x18, mask from opaque 0x7E.
    s.shifts = 8;
    let c8 = pixel::preshifts(&s);
    assert_eq!(c8.len(), 8);
    assert_eq!(&pixel::copy_bytes(&c8[1])[..4], &[0x81, 0x18, 0xFF, 0x00]);
    // Without a mask every pixel of the sprite is opaque; the spill is not.
    let mut plain = img.clone();
    plain.layers[0].sprite.mask = None;
    plain.shifts = 8;
    let p = pixel::preshifts(&plain);
    assert_eq!(&pixel::copy_bytes(&p[3])[..4], &[0xE0, 0x06, 0x1F, 0x00]);
    // The engines' bytes: Sprites 2's frame size; Sprites 1 only for 16x16.
    let costs = pixel::engine_costs(&s);
    assert_eq!(costs[0].bytes, None);
    assert_eq!(costs[1].bytes, Some(zx_gfx::anim::frame_bytes(&s.flattened(), 8)));
    let big = ImageItem::new("big", 16, 16);
    assert_eq!(pixel::engine_costs(&big)[0].bytes, Some(16 + 8 * 96));
}

#[test]
fn tile_duplicates_and_flips() {
    let d = doc();
    let Item::Tiles(t) = d.get("walls").unwrap() else { panic!() };
    let dups = pixel::tile_duplicates(t, true);
    // 1 mirrors 0 left-right, 2 is 0 again, 3 is 0 upside down.
    assert_eq!(dups.len(), 3, "{dups:?}");
    assert!(dups.contains(&pixel::Duplicate { tile: 1, of: 0, flip: Flip::H }));
    assert!(dups.contains(&pixel::Duplicate { tile: 2, of: 0, flip: Flip::Same }));
    assert!(dups.contains(&pixel::Duplicate { tile: 3, of: 0, flip: Flip::V }));
    // Without flips only the exact copy.
    assert_eq!(pixel::tile_duplicates(t, false), vec![pixel::Duplicate { tile: 2, of: 0, flip: Flip::Same }]);
    // Colours count: tile 2 with another attribute is no longer a copy.
    let mut t2 = t.clone();
    t2.tiles[2].sprite.attrs = Some(vec![0x47]);
    t2.tiles[0].sprite.attrs = Some(vec![0x38]);
    assert!(!pixel::tile_duplicates(&t2, false).iter().any(|d| d.tile == 2));
    // Removing them: two tiles left, and the remap for maps.
    let (op, remap) = pixel::dedupe_op(t, true);
    let mut d2 = d.clone();
    let inv = d2.apply(&op).unwrap();
    let Item::Tiles(n) = d2.get("walls").unwrap() else { panic!() };
    assert_eq!(n.tiles.len(), 2);
    assert_eq!(remap, vec![(0, Flip::Same), (0, Flip::H), (0, Flip::Same), (0, Flip::V), (1, Flip::Same)]);
    d2.apply(&inv).unwrap();
    assert_eq!(d2, d);
    // A 16x16 meta-tile set works the same.
    let mut a = Sprite::new(16, 16);
    a.set_pixel(0, 0, true);
    a.set_pixel(9, 3, true);
    let meta = TilesItem { name: "meta".into(), w: 16, h: 16, tiles: vec![Tile { sprite: a.clone(), flags: vec![] }, Tile { sprite: a.rotate_180(), flags: vec![] }] };
    assert_eq!(pixel::tile_duplicates(&meta, true), vec![pixel::Duplicate { tile: 1, of: 0, flip: Flip::HV }]);
}

#[test]
fn font_bytes_widths_and_sample() {
    let d = doc();
    let Item::Font(f) = d.get("letters").unwrap() else { panic!() };
    let bytes = pixel::font_bytes(f);
    assert_eq!(bytes.len(), 768);
    // 'A' is glyph 33: bytes 264..272.
    assert_eq!(&bytes[264..272], &[0x00, 0x38, 0x44, 0x44, 0x7C, 0x44, 0x44, 0x00]);
    assert!(bytes[..264].iter().all(|&b| b == 0));
    // The assembler export has the same bytes.
    let asm = zx_gfx::export::font_asm(&f.font, &zx_gfx::export::AsmOptions { label: "font".into(), ..Default::default() });
    assert_eq!(asm.lines().filter(|l| l.trim_start().to_ascii_lowercase().starts_with("db")).count(), 96, "{asm}");
    let w = pixel::glyph_widths(f);
    assert_eq!(w[33], 7, "'A' uses columns 1-5: 6 + a space");
    assert_eq!(w[0], 4, "space");
    let fixed = pixel::sample(f, "A A", false);
    let prop = pixel::sample(f, "A A", true);
    assert_eq!(fixed.width, 24);
    assert_eq!(prop.width, 7 + 4 + 7);
    assert!(prop.pixel(2, 1) && prop.pixel(11 + 2, 1));
}

#[test]
fn screen_round_trip_is_byte_exact() {
    // An original SCREEN$: a pattern in every byte, colours in every cell.
    let scr: Vec<u8> = (0..6912usize).map(|i| if i < 6144 { (i * 7 % 251) as u8 } else { ((i % 64) as u8) | 0x40 }).collect();
    let s = pixel::screen_from_bytes("loading", &scr).unwrap();
    assert_eq!(pixel::screen_to_bytes(&s).unwrap(), scr);
    let mut d = Document::default();
    d.apply(&Op::Put { item: Item::Screen(s), at: None }).unwrap();
    // Through the text format and back.
    let mut d = zx_assets::text::parse(&d.to_text()).unwrap();
    let Item::Screen(s) = d.get("loading").unwrap() else { panic!() };
    assert_eq!(pixel::screen_to_bytes(s).unwrap(), scr);
    // Edit a pixel and a colour: exactly those bytes change.
    let mut u: UndoStack<Op> = UndoStack::new();
    let was = scr[zx_gfx::pixel_offset(100, 50)];
    let ink = was & (0x80 >> (100 % 8)) == 0;
    u.apply(&mut d, "Draw", Op::Paint { item: "loading".into(), plane: 0, pixels: vec![Px { x: 100, y: 50, ink, opaque: true }] }).unwrap();
    { let op = pixel::attr_op(&d, "loading", 0, &[(3, 4)], AttrPaint { ink: Some(7), paper: Some(0), bright: Some(false), flash: Some(false) }, 8, 0x38).unwrap(); u.apply(&mut d, "Colour", op).unwrap(); }
    let Item::Screen(s) = d.get("loading").unwrap() else { panic!() };
    let out = pixel::screen_to_bytes(s).unwrap();
    let diff: Vec<usize> = (0..6912).filter(|&i| out[i] != scr[i]).collect();
    assert_eq!(diff, vec![zx_gfx::pixel_offset(100, 50), 6144 + 4 * 32 + 3]);
    assert_eq!(out[6144 + 4 * 32 + 3], 0x07);
    // Undone: byte for byte the file it was.
    u.undo(&mut d);
    u.undo(&mut d);
    let Item::Screen(s) = d.get("loading").unwrap() else { panic!() };
    assert_eq!(pixel::screen_to_bytes(s).unwrap(), scr);
    // ULAplus (with its palette) and Timex hi-colour files too.
    let mut ula = scr.clone();
    ula.extend((0..64u8).map(|i| i.wrapping_mul(5)));
    assert_eq!(pixel::screen_to_bytes(&pixel::screen_from_bytes("u", &ula).unwrap()).unwrap(), ula);
    let hc: Vec<u8> = (0..12288usize).map(|i| (i * 13 % 256) as u8).collect();
    assert_eq!(pixel::screen_to_bytes(&pixel::screen_from_bytes("h", &hc).unwrap()).unwrap(), hc);
    assert!(pixel::screen_from_bytes("x", &[0; 100]).is_err());
}

#[test]
fn converter_makes_screens_within_the_attribute_rules() {
    // A generated picture: a red sun over a blue-to-yellow sky, a green hill.
    let mut img = zx_gfx::Image::new(320, 240);
    for y in 0..240 {
        for x in 0..320 {
            let t = y as f32 / 240.0;
            let mut c = [(t * 255.0) as u8, (t * 220.0) as u8, (255.0 - t * 255.0) as u8];
            if (x as i32 - 200).pow(2) + (y as i32 - 70).pow(2) < 1600 {
                c = [230, 30, 20];
            }
            if y as f32 > 170.0 + 20.0 * ((x as f32) / 40.0).sin() {
                c = [20, 160, 40];
            }
            img.set(x, y, [c[0], c[1], c[2], 255]);
        }
    }
    let c = pixel::Convert::default();
    let a = pixel::convert("pic", &img, &c);
    let b = pixel::convert("pic", &img, &c);
    assert_eq!(a.screen, b.screen, "deterministic");
    assert_eq!(a.methods.len(), 768);
    assert_eq!(pixel::clash_cells(&a.screen, zx_assets::Target::Zx48), 0);
    // Rendered, no 8x8 cell shows more than two colours.
    let pic = a.screen.bitmap.render(false, None);
    for cy in 0..24 {
        for cx in 0..32 {
            let mut seen = std::collections::BTreeSet::new();
            for y in cy * 8..cy * 8 + 8 {
                for x in cx * 8..cx * 8 + 8 {
                    seen.insert(pic.rgb(x, y));
                }
            }
            assert!(seen.len() <= 2, "cell {cx},{cy}");
        }
    }
    // Timex 8x1 and ULAplus targets; a fixed method; a SCREEN$ out.
    let hc = pixel::convert("pic", &img, &pixel::Convert { mode: ScreenMode::HiColour, ..c.clone() });
    assert_eq!(hc.screen.bitmap.cell_height, 1);
    assert!(hc.error.is_finite() && hc.methods.len() == 32 * 192);
    let ula = pixel::convert("pic", &img, &pixel::Convert { mode: ScreenMode::UlaPlus, ..c.clone() });
    assert!(ula.screen.palette.is_some());
    let fixed = pixel::convert("pic", &img, &pixel::Convert { dither: Some(zx_gfx::Dither::Bayer4), ..c.clone() });
    assert!(fixed.methods.iter().all(|&m| m == zx_gfx::Dither::Bayer4));
    assert_eq!(pixel::screen_to_bytes(&a.screen).unwrap().len(), 6912);
    // Brightness and contrast change the picture.
    let bright = pixel::convert("pic", &img, &pixel::Convert { brightness: 0.3, contrast: 1.3, ..c });
    assert_ne!(bright.screen.bitmap, a.screen.bitmap);
}

/// Flipping twice gives the item back, text and all (an `outline` image
/// from the U5.1 demo file, whose mask is kept as the ink is drawn).
#[test]
fn flipping_twice_gives_the_item_back() {
    let t = std::fs::read_to_string(format!("{}/../../docs/studio/ux/u51/demo/u51.zxa", env!("CARGO_MANIFEST_DIR"))).unwrap();
    let mut d = zx_assets::text::parse(&t).unwrap();
    for _ in 0..2 {
        let op = pixel::transform(&d, "robot_a", 0, None, pixel::Transform::FlipV).unwrap();
        d.apply(&op).unwrap();
        // Its text reads back as the same item (gfx_edit goes through it).
        let it = d.get("robot_a").unwrap().clone();
        let back = zx_assets::text::parse(&format!("format 2\n{}", zx_assets::text::item_text(&it))).unwrap();
        assert_eq!(back.get("robot_a"), Some(&it), "{}", zx_assets::text::item_text(&it));
    }
    assert_eq!(d.to_text(), t);
}

/// A screen cut into tiles: one copy of each, the map covering every cell.
#[test]
fn a_screen_cut_into_tiles() {
    let t = std::fs::read_to_string(format!("{}/../../docs/studio/ux/u51/demo/u51.zxa", env!("CARGO_MANIFEST_DIR"))).unwrap();
    let d = zx_assets::text::parse(&t).unwrap();
    let Some(zx_assets::model::Item::Screen(sc)) = d.get("loading") else { panic!() };
    let (set, map) = pixel::tiles_from_screen("cut", sc, 8, true).unwrap();
    assert_eq!((map.width, map.height, map.cells.len()), (32, 24, 768));
    assert!(set.tiles.len() > 10 && set.tiles.len() < 768, "{}", set.tiles.len());
    assert!(set.tiles.iter().all(|t| t.sprite.width == 8 && t.sprite.height == 8));
    assert!(pixel::tile_duplicates(&set, true).is_empty(), "no tile twice");
    let (set16, map16) = pixel::tiles_from_screen("cut", sc, 16, false).unwrap();
    assert_eq!((map16.width, map16.height, set16.w), (16, 12, 16));
    // A blank screen is one tile.
    let blank = pixel::screen_from_bytes("b", &[0u8; 6912]).unwrap();
    assert_eq!(pixel::tiles_from_screen("b", &blank, 8, true).unwrap().0.tiles.len(), 1);
}
