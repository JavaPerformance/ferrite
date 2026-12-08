//! New assets from elsewhere: a region of a running game's screen ("Grab
//! from emulator"), and frames cut from a PNG strip or sheet.

use zx_gfx::{Image, MaskKind, PixelRules, Screen, Sprite};

use crate::model::*;

/// A region of the screen (6912 bytes as at $4000), in pixels: an image
/// with the screen's attributes (one plane of 8x8 cells), all opaque.
/// Cell-aligned regions keep their colours exactly; others take each
/// cell's colour from the screen cell under its top-left pixel.
pub fn image_from_screen(name: &str, scr: &[u8], x: usize, y: usize, w: usize, h: usize) -> Result<ImageItem, String> {
    if !valid_name(name) {
        return Err(format!("'{name}': a name is letters, digits and _"));
    }
    if w == 0 || h == 0 || w > MAX_W || h > MAX_H {
        return Err(format!("{w}x{h}: an image is 1-{MAX_W} wide and 1-{MAX_H} high (grab a whole screen as a screen)"));
    }
    let screen = Screen::from_scr(scr).map_err(|e| e.to_string())?;
    let mut s = Sprite::from_screen(&screen, x, y, w, h).map_err(|e| e.to_string())?;
    let attrs = s.attrs.take().map(|bytes| AttrPlane { cell_h: 8, cols: s.cell_columns(), rows: s.cell_rows(), bytes });
    let mut img = ImageItem::from_sprite(name, s, false);
    img.attrs = attrs;
    Ok(img)
}

/// The whole screen as a screen item.
pub fn screen_item(name: &str, scr: &[u8]) -> Result<ScreenItem, String> {
    let s = Screen::from_scr(scr).map_err(|e| e.to_string())?;
    Ok(ScreenItem::from_screen(name, &s))
}

/// A region snapped outwards to whole 8x8 cells (what the grab tool
/// suggests, so the colours come across exactly).
pub fn snap_to_cells(x: usize, y: usize, w: usize, h: usize) -> (usize, usize, usize, usize) {
    let (x0, y0) = (x / 8 * 8, y / 8 * 8);
    let (x1, y1) = ((x + w).div_ceil(8) * 8, (y + h).div_ceil(8) * 8);
    (x0, y0, (x1 - x0).min(256 - x0), (y1 - y0).min(192 - y0))
}

/// Frames cut from a PNG: `fw` x `fh` each, left to right then top to
/// bottom, at most `count` (blank frames at the end are dropped). Pixel
/// classes follow `rules` (by default the commonest colour is paper and
/// every other is ink; transparent PNG pixels are transparent). Frames
/// without transparency get an outline mask, as K3's new images.
pub fn frames_from_png(png: &[u8], base: &str, fw: usize, fh: usize, count: Option<usize>, rules: &PixelRules) -> Result<Vec<ImageItem>, String> {
    let img = Image::decode_png(png).map_err(|e| format!("not a PNG: {e}"))?;
    frames_from_image(&img, base, fw, fh, count, rules)
}

pub fn frames_from_image(img: &Image, base: &str, fw: usize, fh: usize, count: Option<usize>, rules: &PixelRules) -> Result<Vec<ImageItem>, String> {
    if !valid_name(base) {
        return Err(format!("'{base}': a name is letters, digits and _"));
    }
    if fw == 0 || fh == 0 || fw > MAX_W || fh > MAX_H {
        return Err(format!("frames of {fw}x{fh}: 1-{MAX_W} wide and 1-{MAX_H} high"));
    }
    let s = rules.scale.max(1);
    let (cols, rows) = (img.width / (fw * s), img.height / (fh * s));
    if cols == 0 || rows == 0 {
        return Err(format!("the picture ({}x{}) is smaller than one {fw}x{fh} frame", img.width, img.height));
    }
    let mut out: Vec<ImageItem> = Vec::new();
    'grid: for r in 0..rows {
        for c in 0..cols {
            if count.is_some_and(|n| out.len() >= n) {
                break 'grid;
            }
            let mut sp = Sprite::from_image(img, c * fw * s, r * fh * s, fw, fh, rules);
            sp.attrs = None;
            let outline = sp.mask.is_none();
            if outline {
                sp.generate_mask(MaskKind::Outline);
            }
            out.push(ImageItem::from_sprite(&format!("{base}_{}", out.len()), sp, outline));
        }
    }
    // Drop blank frames at the end (a sheet's empty slots).
    while out.len() > 1 && out.last().is_some_and(|i| (0..i.height()).all(|y| (0..i.width()).all(|x| !i.ink_at(x, y)))) {
        out.pop();
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use zx_gfx::Attr;

    #[test]
    fn grab_keeps_cell_colours() {
        let mut s = Screen::filled(Attr::new(7, 0, false, false));
        s.set_attr(3, 2, Attr::new(2, 1, true, false));
        s.set_byte(3, 16, 0xF0);
        let img = image_from_screen("hero", &s.to_scr(), 24, 16, 16, 8).unwrap();
        assert!(img.ink_at(0, 0) && img.ink_at(3, 0) && !img.ink_at(4, 0));
        let a = img.attrs.as_ref().unwrap();
        assert_eq!((a.cols, a.rows), (2, 1));
        assert_eq!(Attr(a.at(0, 0)).ink(), 2);
        assert_eq!(img.colour_at(0, 0, 7, 0), Some(10), "bright red");
        assert_eq!(snap_to_cells(25, 17, 10, 3), (24, 16, 16, 8));
        assert!(image_from_screen("x", &s.to_scr(), 0, 0, 64, 8).is_err());
        assert_eq!(screen_item("s", &s.to_scr()).unwrap().bitmap.width, 256);
    }

    #[test]
    fn frames_from_a_strip() {
        // Three 8x4 frames on a white strip, the last one blank.
        let mut img = Image::filled(24, 4, [255, 255, 255, 255]);
        img.set(0, 0, [0, 0, 0, 255]);
        img.set(9, 1, [0, 0, 0, 255]);
        let f = frames_from_image(&img, "walk", 8, 4, None, &PixelRules::default()).unwrap();
        assert_eq!(f.len(), 2, "the blank third frame is dropped");
        assert!(f[0].ink_at(0, 0) && f[1].ink_at(1, 1));
        assert!(f[0].outline);
        assert_eq!(f[1].name, "walk_1");
        let png = img.encode_png();
        assert_eq!(frames_from_png(&png, "walk", 8, 4, Some(1), &PixelRules::default()).unwrap().len(), 1);
        assert!(frames_from_png(&png, "walk", 30, 4, None, &PixelRules::default()).is_err());
    }
}
