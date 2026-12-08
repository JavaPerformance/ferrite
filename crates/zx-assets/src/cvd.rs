//! Colour-vision deficiency preview: how a picture looks to people with
//! protanopia, deuteranopia or tritanopia (full severity), or with no
//! colour vision at all. The matrices are Machado, Oliveira and Fernandes
//! (2009), applied in linear RGB, as UX.md §7.2 measured the UI with.

use zx_gfx::Image;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Vision {
    Normal,
    Protanopia,
    Deuteranopia,
    Tritanopia,
    /// Luminance only.
    Achromatopsia,
}

impl Vision {
    pub const ALL: [Vision; 5] = [Vision::Normal, Vision::Protanopia, Vision::Deuteranopia, Vision::Tritanopia, Vision::Achromatopsia];

    pub fn label(self) -> &'static str {
        match self {
            Vision::Normal => "Normal vision",
            Vision::Protanopia => "Protanopia (no red cones)",
            Vision::Deuteranopia => "Deuteranopia (no green cones)",
            Vision::Tritanopia => "Tritanopia (no blue cones)",
            Vision::Achromatopsia => "Achromatopsia (no colour)",
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            Vision::Normal => "normal",
            Vision::Protanopia => "protanopia",
            Vision::Deuteranopia => "deuteranopia",
            Vision::Tritanopia => "tritanopia",
            Vision::Achromatopsia => "achromatopsia",
        }
    }

    pub fn from_word(w: &str) -> Option<Vision> {
        Vision::ALL.into_iter().find(|v| v.word() == w)
    }

    fn matrix(self) -> Option<[[f32; 3]; 3]> {
        match self {
            Vision::Normal | Vision::Achromatopsia => None,
            Vision::Protanopia => Some([[0.152286, 1.052583, -0.204868], [0.114503, 0.786281, 0.099216], [-0.003882, -0.048116, 1.051998]]),
            Vision::Deuteranopia => Some([[0.367322, 0.860646, -0.227968], [0.280085, 0.672501, 0.047413], [-0.011820, 0.042940, 0.968881]]),
            Vision::Tritanopia => Some([[1.255528, -0.076749, -0.178779], [-0.078411, 0.930809, 0.147602], [0.004733, 0.691367, 0.303900]]),
        }
    }
}

fn to_lin(v: u8) -> f32 {
    let v = v as f32 / 255.0;
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

fn to_srgb(v: f32) -> u8 {
    let v = v.clamp(0.0, 1.0);
    let s = if v <= 0.0031308 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 };
    (s * 255.0).round() as u8
}

/// One colour as seen.
pub fn simulate_rgb(rgb: [u8; 3], v: Vision) -> [u8; 3] {
    let l = [to_lin(rgb[0]), to_lin(rgb[1]), to_lin(rgb[2])];
    match v {
        Vision::Normal => rgb,
        Vision::Achromatopsia => {
            let y = to_srgb(0.2126 * l[0] + 0.7152 * l[1] + 0.0722 * l[2]);
            [y, y, y]
        }
        _ => {
            let m = v.matrix().expect("a matrix");
            let mut o = [0u8; 3];
            for (i, row) in m.iter().enumerate() {
                o[i] = to_srgb(row[0] * l[0] + row[1] * l[1] + row[2] * l[2]);
            }
            o
        }
    }
}

/// A picture as seen (alpha kept). Uses a cache of the colours met, as
/// Spectrum pictures have few.
pub fn simulate(img: &Image, v: Vision) -> Image {
    if v == Vision::Normal {
        return img.clone();
    }
    let mut out = img.clone();
    let mut cache: std::collections::HashMap<[u8; 3], [u8; 3]> = std::collections::HashMap::new();
    for px in out.data.as_chunks_mut::<4>().0 {
        let rgb = [px[0], px[1], px[2]];
        let s = *cache.entry(rgb).or_insert_with(|| simulate_rgb(rgb, v));
        px[..3].copy_from_slice(&s);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn red_and_green_merge_for_deuteranopes() {
        // The Spectrum's red and green are told apart by normal vision but
        // come close without green cones: the preview must show that.
        let (r, g) = ([0xD7, 0, 0], [0, 0xD7, 0]);
        let d = |a: [u8; 3], b: [u8; 3]| a.iter().zip(b).map(|(x, y)| (*x as i32 - y as i32).abs()).sum::<i32>();
        let (sr, sg) = (simulate_rgb(r, Vision::Deuteranopia), simulate_rgb(g, Vision::Deuteranopia));
        assert!(d(sr, sg) < d(r, g) / 2, "{sr:?} vs {sg:?}");
        assert_eq!(simulate_rgb([0, 0, 0], Vision::Protanopia), [0, 0, 0]);
        assert_eq!(simulate_rgb([255, 255, 255], Vision::Tritanopia)[1], 255);
        let grey = simulate_rgb([0xD7, 0, 0xD7], Vision::Achromatopsia);
        assert!(grey[0] == grey[1] && grey[1] == grey[2]);
        let img = Image::filled(2, 2, [0xD7, 0, 0, 255]);
        assert_eq!(simulate(&img, Vision::Deuteranopia).get(1, 1)[..3], sr);
    }
}
