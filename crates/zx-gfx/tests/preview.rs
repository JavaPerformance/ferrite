//! RGBA previews.

mod common;

use common::{flat_cells, photo};
use zx_gfx::palette::PALETTE;
use zx_gfx::preview::{self, Backdrop, ScreenView, SpriteView};
use zx_gfx::{convert, Attr, Bitmap, ConvertOptions, Dither, Image, Mirroring, Sprite, TileSet};

#[test]
fn screen_with_grid_and_highlight() {
    let (img, screen) = flat_cells(3);
    let view = ScreenView { scale: 3, grid: Some([255, 0, 0, 255]), highlight: [0, 255, 0, 255], flash_phase: false };
    let mut marks = vec![false; 768];
    marks[33] = true; // cell (1, 1)
    let p = preview::screen(&screen, &view, Some(&marks));
    assert_eq!((p.width, p.height), (768, 576));
    // Grid lines on cell boundaries, opaque red here.
    assert_eq!(p.get(0, 5), [255, 0, 0, 255]);
    assert_eq!(p.get(24, 100), [255, 0, 0, 255]);
    // Inside an unmarked cell: the picture, enlarged.
    assert_eq!(p.rgb(4, 4), img.rgb(1, 1));
    // The marked cell is covered by the (opaque) highlight.
    assert_eq!(p.rgb(30, 30), [0, 255, 0]);
    // Without overlays it is just the enlarged render.
    let plain = preview::screen(&screen, &ScreenView { scale: 1, grid: None, ..view }, None);
    assert_eq!(plain, screen.render(false));
}

#[test]
fn clash_detection() {
    let (img, _) = flat_cells(3);
    assert!(preview::clash_cells(&img).iter().all(|&c| !c), "a real screen has no clash");
    let mut bad = img.clone();
    // Three colours in cell (0,0); bright and normal colours in cell (1,0).
    bad.set(0, 0, [0xD7, 0, 0, 255]);
    bad.set(1, 0, [0, 0xD7, 0, 255]);
    bad.set(2, 0, [0, 0, 0xD7, 255]);
    for x in 8..16 {
        for y in 0..8 {
            let c = if x < 12 { [0xFF, 0, 0, 255] } else { [0, 0xD7, 0, 255] };
            bad.set(x, y, c);
        }
    }
    let clash = preview::clash_cells(&bad);
    assert!(clash[0] && clash[1] && !clash[2]);
    // Conversion error per cell flags the cells that could not be matched.
    let c = convert(&bad, &ConvertOptions::default());
    let worst = preview::error_cells(&c.error, 1.0);
    assert!(worst[0] && worst[1] && !worst[5]);
    // A photo has plenty of clash; dithering does not change that measure.
    let p = convert(&photo(256, 192), &ConvertOptions { dither: Dither::Bayer4, ..ConvertOptions::default() });
    assert!(p.error.cells.iter().any(|&e| e > 5.0));
}

#[test]
fn sprite_tiles_and_map_previews() {
    let mut s = Sprite::from_ascii(&["  ##  ", " #..# ", "#....#", " #..# ", "  ##  "]);
    let v = SpriteView { scale: 2, transparent: Backdrop::Colour([1, 2, 3, 255]), ..SpriteView::default() };
    let p = preview::sprite(&s, &v);
    assert_eq!((p.width, p.height), (12, 10));
    assert_eq!(p.get(0, 0), [1, 2, 3, 255]);
    assert_eq!(p.get(4, 0), v.ink);
    assert_eq!(p.get(2, 2), v.ink);
    assert_eq!(p.get(4, 4), v.paper);
    // With attributes the Spectrum colours are used.
    s.attrs = Some(vec![Attr::new(2, 6, true, false).0]);
    let p = preview::sprite(&s, &v);
    assert_eq!(p.rgb(4, 0), PALETTE[10]);
    assert_eq!(p.rgb(4, 4), PALETTE[14]);
    // Checkerboard backdrop for transparency.
    let c = preview::sprite(&s, &SpriteView { transparent: Backdrop::Checker, ..v });
    assert!(c.get(0, 0)[0] == 200 || c.get(0, 0)[0] == 150);
    // Tile sheet and map.
    let (img, _) = flat_cells(8);
    let mut bm = Bitmap::new(64, 32, 8, Attr(0));
    let screen_bm = zx_gfx::Screen::from_scr(&convert(&img, &ConvertOptions::default()).result.to_scr()).unwrap().to_bitmap();
    for y in 0..32 {
        bm.bits[y * 8..y * 8 + 8].copy_from_slice(&screen_bm.bits[y * 32..y * 32 + 8]);
    }
    for r in 0..4 {
        bm.attrs[r * 8..r * 8 + 8].copy_from_slice(&screen_bm.attrs[r * 32..r * 32 + 8]);
    }
    let (set, map) = TileSet::from_bitmap(&bm, 16, 16, Mirroring::None, true).unwrap();
    let sheet = preview::tileset(&set, 4, 2, &SpriteView { scale: 1, ..SpriteView::default() });
    assert_eq!(sheet.width, 4 * 18 - 2);
    let m = preview::tilemap(&map, &set, &SpriteView { scale: 1, grid: None, ..SpriteView::default() });
    assert_eq!(m, bm.render(false, None));
    let both = preview::compare(&img, &m, 1);
    assert_eq!(both.width, 520);
    assert_eq!(Image::decode_png(&m.encode_png()).unwrap(), m);
}
