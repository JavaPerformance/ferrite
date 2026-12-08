//! Test helpers: procedural images, the ROM.
#![allow(dead_code)]

use zx_gfx::palette::PALETTE;
use zx_gfx::{Attr, Image, Screen};

pub fn rom(name: &str) -> Vec<u8> {
    let p = format!("{}/../../roms/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(&p).unwrap_or_else(|e| panic!("{p}: {e}"))
}

/// Small deterministic PRNG (xorshift64*).
pub struct Rng(pub u64);

impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    pub fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

fn hash(x: i64, y: i64, seed: u64) -> f32 {
    let mut h = (x as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (y as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F) ^ seed;
    h ^= h >> 29;
    h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h ^= h >> 32;
    (h & 0xFFFF) as f32 / 65535.0
}

/// Smooth value noise in 0..1.
fn noise(x: f32, y: f32, seed: u64) -> f32 {
    let (xi, yi) = (x.floor() as i64, y.floor() as i64);
    let (fx, fy) = (x - x.floor(), y - y.floor());
    let s = |t: f32| t * t * (3.0 - 2.0 * t);
    let (u, v) = (s(fx), s(fy));
    let a = hash(xi, yi, seed);
    let b = hash(xi + 1, yi, seed);
    let c = hash(xi, yi + 1, seed);
    let d = hash(xi + 1, yi + 1, seed);
    a + (b - a) * u + (c - a) * v + (a - b - c + d) * u * v
}

fn fbm(x: f32, y: f32, seed: u64) -> f32 {
    let (mut sum, mut amp, mut f) = (0.0, 0.5, 1.0);
    for o in 0..5 {
        sum += amp * noise(x * f, y * f, seed + o);
        amp *= 0.5;
        f *= 2.0;
    }
    sum
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

/// A photo-like landscape: sky gradient, sun with glow, mountains,
/// textured meadow, flowers, a lake with a reflection.
pub fn photo(w: usize, h: usize) -> Image {
    let mut img = Image::new(w, h);
    let (wf, hf) = (w as f32, h as f32);
    for y in 0..h {
        for x in 0..w {
            let (u, v) = (x as f32 / wf, y as f32 / hf);
            let horizon = 0.55;
            let mut c = mix([20.0, 40.0, 120.0], [250.0, 175.0, 110.0], (v / horizon).powf(1.6));
            // clouds
            let cl = fbm(u * 6.0, v * 14.0, 7);
            if v < 0.45 && cl > 0.55 {
                c = mix(c, [240.0, 230.0, 235.0], (cl - 0.55) * 3.0);
            }
            // sun and glow
            let d = ((u - 0.7) * wf / hf).hypot(v - 0.33);
            if d < 0.06 {
                c = [255.0, 245.0, 190.0];
            } else {
                c = mix(c, [255.0, 220.0, 150.0], (0.25 - d).max(0.0) * 2.5);
            }
            // mountains
            let ridge = 0.42 + 0.12 * fbm(u * 3.0, 0.5, 3);
            if v > ridge {
                let shade = fbm(u * 10.0, v * 10.0, 5);
                c = mix([90.0, 70.0, 110.0], [160.0, 140.0, 170.0], shade + (v - ridge) * 2.0);
                if v < ridge + 0.03 {
                    c = mix(c, [235.0, 235.0, 245.0], 0.8);
                }
            }
            // meadow
            let field = 0.66 + 0.04 * (u * 9.0).sin();
            if v > field {
                let t = fbm(u * 30.0, v * 30.0, 11);
                c = mix([40.0, 120.0, 30.0], [150.0, 200.0, 60.0], t);
                c = mix(c, [20.0, 60.0, 10.0], (v - field) * 1.5);
                let f = hash((u * 120.0) as i64, (v * 120.0) as i64, 99);
                if f > 0.985 {
                    c = if f > 0.993 { [230.0, 40.0, 40.0] } else { [250.0, 220.0, 40.0] };
                }
            }
            // lake with reflection of the sky
            let lake = ((u - 0.3) / 0.22).powi(2) + ((v - 0.8) / 0.07).powi(2);
            if lake < 1.0 {
                let rv = (2.0 * 0.73 - v).clamp(0.0, 1.0);
                let sky = mix([20.0, 40.0, 120.0], [250.0, 175.0, 110.0], (rv / horizon).powf(1.6));
                c = mix(sky, [30.0, 60.0, 120.0], 0.4 + 0.2 * noise(u * 40.0, v * 200.0, 4));
            }
            img.set(x, y, [c[0] as u8, c[1] as u8, c[2] as u8, 255]);
        }
    }
    img
}

/// 256x192: top half a grey ramp left to right, bottom half a hue sweep.
pub fn gradient() -> Image {
    let mut img = Image::new(256, 192);
    for y in 0..192 {
        for x in 0..256 {
            let c = if y < 96 {
                let v = (x as f32 / 255.0 * 255.0) as u8;
                [v, v, v]
            } else {
                let hue = x as f32 / 256.0 * 6.0;
                let sat = 1.0 - (y - 96) as f32 / 96.0 * 0.7;
                let f = |n: f32| {
                    let k = (n + hue) % 6.0;
                    let v = 1.0 - sat * (k.min(4.0 - k).clamp(0.0, 1.0));
                    (v * 230.0) as u8
                };
                [f(5.0), f(3.0), f(1.0)]
            };
            img.set(x, y, [c[0], c[1], c[2], 255]);
        }
    }
    img
}

/// A random screen whose cells each use two Spectrum colours of the same
/// brightness, and that screen. (`Screen` is the reference result.)
pub fn flat_cells(seed: u64) -> (Image, Screen) {
    let mut r = Rng(seed);
    let mut s = Screen::new();
    for row in 0..24 {
        for col in 0..32 {
            let bright = r.below(2) == 1;
            let ink = r.below(8) as u8;
            let mut paper = r.below(8) as u8;
            if paper == ink {
                paper = (paper + 1) % 8;
            }
            s.set_attr(col, row, Attr::new(ink, paper, bright, false));
            for y in 0..8 {
                // Mostly patterns with both colours; some solid cells.
                let b = match r.below(10) {
                    0 => 0,
                    1 => 0xFF,
                    _ => r.next() as u8,
                };
                s.set_byte(col, row * 8 + y, b);
            }
        }
    }
    (s.render(false), s)
}

/// Count distinct RGB values in each 8 x `cell_h` cell of a 256x192 render.
pub fn colours_per_cell(img: &Image, cell_h: usize) -> Vec<Vec<[u8; 3]>> {
    let mut out = vec![];
    for cy in 0..192 / cell_h {
        for cx in 0..32 {
            let mut v: Vec<[u8; 3]> = vec![];
            for y in cy * cell_h..cy * cell_h + cell_h {
                for x in cx * 8..cx * 8 + 8 {
                    let c = img.rgb(x, y);
                    if !v.contains(&c) {
                        v.push(c);
                    }
                }
            }
            out.push(v);
        }
    }
    out
}

pub fn is_spectrum_colour(c: [u8; 3]) -> bool {
    PALETTE.contains(&c)
}
