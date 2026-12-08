//! Colour science: sRGB <-> linear light, Oklab, CIELAB.
//!
//! Mixing (resampling, dithering, error diffusion, the error metric's blur)
//! happens in linear light, because that is how a dither pattern averages
//! on a display. Distances are measured in a perceptual space, Oklab by
//! default.

use std::sync::OnceLock;

/// The space colour distances are measured in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Hash)]
pub enum ColourSpace {
    /// Björn Ottosson's Oklab: perceptually uniform, cheap (three cube roots).
    #[default]
    Oklab,
    /// CIE L*a*b* (D65), scaled by 1/100 so L is 0..1 like Oklab.
    CieLab,
    /// Gamma-encoded sRGB, Euclidean: the naive metric, for comparison.
    Srgb,
}

fn srgb_lut() -> &'static [f32; 256] {
    static LUT: OnceLock<[f32; 256]> = OnceLock::new();
    LUT.get_or_init(|| {
        let mut t = [0.0; 256];
        for (i, v) in t.iter_mut().enumerate() {
            *v = srgb_decode(i as f32 / 255.0);
        }
        t
    })
}

/// sRGB transfer function, 0..1 encoded -> 0..1 linear.
pub fn srgb_decode(v: f32) -> f32 {
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

/// 0..1 linear -> 0..1 sRGB encoded.
pub fn srgb_encode(v: f32) -> f32 {
    let v = v.clamp(0.0, 1.0);
    if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
}

/// An 8-bit sRGB channel in linear light (table lookup, exact and fast).
#[inline]
pub fn to_linear(v: u8) -> f32 {
    srgb_lut()[v as usize]
}

/// An 8-bit sRGB colour in linear light.
#[inline]
pub fn rgb_to_linear(c: [u8; 3]) -> [f32; 3] {
    let t = srgb_lut();
    [t[c[0] as usize], t[c[1] as usize], t[c[2] as usize]]
}

/// Linear light back to 8-bit sRGB (rounded, clamped).
pub fn linear_to_rgb(c: [f32; 3]) -> [u8; 3] {
    let e = |v: f32| (srgb_encode(v) * 255.0 + 0.5) as u8;
    [e(c[0]), e(c[1]), e(c[2])]
}

/// Linear sRGB -> Oklab (L 0..1, a/b about -0.4..0.4).
#[inline]
pub fn oklab(c: [f32; 3]) -> [f32; 3] {
    let [r, g, b] = c;
    let l = (0.412_221_47 * r + 0.536_332_55 * g + 0.051_445_995 * b).max(0.0).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).max(0.0).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).max(0.0).cbrt();
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}

/// Linear sRGB -> CIE L*a*b* (D65) / 100.
pub fn cielab(c: [f32; 3]) -> [f32; 3] {
    let [r, g, b] = c;
    let x = (0.412_456_4 * r + 0.357_576_1 * g + 0.180_437_5 * b) / 0.950_47;
    let y = 0.212_672_9 * r + 0.715_152_2 * g + 0.072_175 * b;
    let z = (0.019_333_9 * r + 0.119_192 * g + 0.950_304_1 * b) / 1.088_83;
    const E: f32 = 216.0 / 24389.0;
    const K: f32 = 24389.0 / 27.0;
    let f = |t: f32| if t > E { t.cbrt() } else { (K * t + 16.0) / 116.0 };
    let (fx, fy, fz) = (f(x), f(y), f(z));
    [(116.0 * fy - 16.0) / 100.0, 5.0 * (fx - fy), 2.0 * (fy - fz)]
}

impl ColourSpace {
    /// Coordinates of a linear-light colour in this space.
    #[inline]
    pub fn from_linear(self, c: [f32; 3]) -> [f32; 3] {
        match self {
            ColourSpace::Oklab => oklab(c),
            ColourSpace::CieLab => cielab(c),
            ColourSpace::Srgb => [srgb_encode(c[0]), srgb_encode(c[1]), srgb_encode(c[2])],
        }
    }
}

/// Squared Euclidean distance.
#[inline]
pub fn dist2(a: [f32; 3], b: [f32; 3]) -> f32 {
    let d0 = a[0] - b[0];
    let d1 = a[1] - b[1];
    let d2 = a[2] - b[2];
    d0 * d0 + d1 * d1 + d2 * d2
}

/// Relative luminance of a linear colour.
#[inline]
pub fn luma(c: [f32; 3]) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

/// Perceived difference of two 8-bit sRGB colours: Oklab distance x 100
/// (on roughly the CIE ΔE scale: about 1-2 is just noticeable).
pub fn delta_e(a: [u8; 3], b: [u8; 3]) -> f32 {
    dist2(oklab(rgb_to_linear(a)), oklab(rgb_to_linear(b))).sqrt() * 100.0
}
