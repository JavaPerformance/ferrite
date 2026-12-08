//! Pictures of items: for the AI (PNG), proposals' before and after,
//! history thumbnails and sheets.

use zx_gfx::palette::PALETTE;
use zx_gfx::Image;

use crate::model::*;

/// How an image is coloured.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Colours {
    /// The editor's look: black ink, light paper, transparent checkered
    /// (what K3's canvas shows).
    Editor,
    /// As on a Spectrum: layer inks, attributes, else these defaults;
    /// transparent shows the paper.
    Spectrum { ink: u8, paper: u8 },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub scale: usize,
    pub colours: Colours,
}

impl Look {
    pub fn editor(scale: usize) -> Look {
        Look { scale, colours: Colours::Editor }
    }

    pub fn spectrum(scale: usize, ink: u8, paper: u8) -> Look {
        Look { scale, colours: Colours::Spectrum { ink, paper } }
    }
}

pub const EDITOR_INK: [u8; 4] = [0, 0, 0, 255];
pub const EDITOR_PAPER: [u8; 4] = [215, 215, 215, 255];
pub const CHECK: [[u8; 4]; 2] = [[52, 56, 64, 255], [64, 68, 78, 255]];

fn zx(c: u8) -> [u8; 4] {
    let [r, g, b] = PALETTE[(c & 15) as usize];
    [r, g, b, 255]
}

/// An image's layers merged, at `look.scale`.
pub fn image(img: &ImageItem, look: Look) -> Image {
    let (w, h, s) = (img.width(), img.height(), look.scale.max(1));
    let mut out = Image::new(w * s, h * s);
    for y in 0..h {
        for x in 0..w {
            let c = match look.colours {
                Colours::Editor => match img.top_layer_at(x, y) {
                    None => CHECK[((x / 2) ^ (y / 2)) & 1],
                    Some(i) if img.layers[i].sprite.pixel(x, y) => EDITOR_INK,
                    Some(_) => EDITOR_PAPER,
                },
                Colours::Spectrum { ink, paper } => zx(img.colour_at(x, y, ink, paper).unwrap_or(paper)),
            };
            out.fill_rect(x * s, y * s, s, s, c);
        }
    }
    out
}

/// A sprite (one plane) alone.
pub fn sprite(sp: &zx_gfx::Sprite, look: Look) -> Image {
    image(&ImageItem::from_sprite("_", sp.clone(), false), look)
}

/// Pictures side by side with a gap.
pub fn sheet(parts: &[Image], gap: usize) -> Image {
    let w = parts.iter().map(|p| p.width + gap).sum::<usize>().saturating_sub(gap).max(1);
    let h = parts.iter().map(|p| p.height).max().unwrap_or(1).max(1);
    let mut img = Image::filled(w, h, [40, 42, 48, 255]);
    let mut x = 0;
    for p in parts {
        img.blit(p, x, 0);
        x += p.width + gap;
    }
    img
}

/// Any item: an image; an animation's frames in step order; a tile set;
/// a font's glyphs; a screen.
pub fn item(doc: &Document, it: &Item, look: Look) -> Image {
    match it {
        Item::Image(i) => image(i, look),
        Item::Anim(a) => {
            let frames: Vec<Image> = a.spans().iter().filter_map(|(_, n, _, _)| doc.image(n)).map(|i| image(i, look)).collect();
            sheet(&frames, 4 * look.scale.max(1))
        }
        Item::Tiles(t) => {
            let tiles: Vec<Image> = t.tiles.iter().map(|x| sprite(&x.sprite, look)).collect();
            sheet(&tiles, 2 * look.scale.max(1))
        }
        Item::Font(f) => {
            let cols = 16;
            let s = look.scale.max(1);
            let n = f.font.glyphs.len();
            let mut img = Image::filled(cols * 9 * s, n.div_ceil(cols) * 9 * s, [40, 42, 48, 255]);
            let (ink, paper) = match look.colours {
                Colours::Editor => (EDITOR_INK, EDITOR_PAPER),
                Colours::Spectrum { ink, paper } => (zx(ink), zx(paper)),
            };
            for (k, g) in f.font.glyphs.iter().enumerate() {
                let (ox, oy) = ((k % cols) * 9 * s, (k / cols) * 9 * s);
                for (y, b) in g.iter().enumerate() {
                    for x in 0..8 {
                        img.fill_rect(ox + x * s, oy + y * s, s, s, if b & (0x80 >> x) != 0 { ink } else { paper });
                    }
                }
            }
            img
        }
        Item::Screen(sc) => {
            let img = match sc.mode {
                ScreenMode::HiRes => crate::target::render_hires(&sc.bitmap, sc.hires_ink),
                ScreenMode::UlaPlus => sc.bitmap.render(false, sc.palette.as_ref()),
                _ => sc.bitmap.render(false, None),
            };
            if look.scale > 1 { img.scaled(look.scale) } else { img }
        }
        Item::Stub(_) => Image::filled(8 * look.scale.max(1), 8 * look.scale.max(1), [40, 42, 48, 255]),
    }
}

/// `after` with every pixel that differs from `before` outlined (both the
/// same size; the proposals' "changed pixels outlined", not by colour
/// alone: a two-tone frame round each changed pixel).
pub fn outline_changes(before: &Image, after: &Image, scale: usize) -> (Image, usize) {
    let mut out = after.clone();
    if before.width != after.width || before.height != after.height {
        return (out, 0);
    }
    let s = scale.max(1);
    let mut n = 0;
    for y in (0..after.height).step_by(s) {
        for x in (0..after.width).step_by(s) {
            if before.get(x, y) != after.get(x, y) {
                n += 1;
                if s >= 3 {
                    for i in 0..s {
                        let c = if i % 2 == 0 { [255, 255, 255, 255] } else { [0, 0, 0, 255] };
                        out.set(x + i, y, c);
                        out.set(x + i, y + s - 1, c);
                        out.set(x, y + i, c);
                        out.set(x + s - 1, y + i, c);
                    }
                }
            }
        }
    }
    (out, n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_and_outlines() {
        let img = ImageItem::from_sprite("a", zx_gfx::Sprite::from_ascii(&["#. ", " .#"]), false);
        let e = image(&img, Look::editor(1));
        assert_eq!(e.get(0, 0), EDITOR_INK);
        assert_eq!(e.get(1, 0), EDITOR_PAPER);
        assert_eq!(e.get(2, 0), CHECK[1]);
        let z = image(&img, Look::spectrum(2, 2, 0));
        assert_eq!((z.width, z.height), (6, 4));
        assert_eq!(z.rgb(0, 0), [0xD7, 0, 0]);
        let mut other = img.clone();
        other.layers[0].sprite.set_pixel(1, 0, true);
        let (_, n) = outline_changes(&image(&img, Look::editor(4)), &image(&other, Look::editor(4)), 4);
        assert_eq!(n, 1);
    }
}
