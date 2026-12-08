//! U5.1: the image converter's clash-aware dithering, chosen per cell, on
//! generated test images (original: made here by code).

use std::time::{Duration, Instant};
use zx_gfx::{ConvertOptions, Dither, Fit, Image, Prepared};

/// Flat colour blocks on the left, a smooth diagonal gradient on the right,
/// a white disc over both.
fn test_image(w: usize, h: usize) -> Image {
    let mut img = Image::new(w, h);
    for y in 0..h {
        for x in 0..w {
            let (fx, fy) = (x as f32 / w as f32, y as f32 / h as f32);
            let mut c = if fx < 0.5 {
                match ((fx * 8.0) as usize + (fy * 4.0) as usize) % 4 {
                    0 => [200, 0, 0],
                    1 => [0, 0, 200],
                    2 => [0, 200, 0],
                    _ => [0, 0, 0],
                }
            } else {
                let g = ((fx - 0.5) * 2.0 * 0.6 + fy * 0.4) * 255.0;
                [g as u8, (g * 0.8) as u8, (255.0 - g) as u8]
            };
            let (dx, dy) = (fx - 0.3, fy - 0.6);
            if dx * dx + dy * dy < 0.02 {
                c = [255, 255, 255];
            }
            img.set(x, y, [c[0], c[1], c[2], 255]);
        }
    }
    img
}

/// Distinct colours in each 8 x `cell_h` cell of a rendered picture.
fn max_colours_per_cell(img: &Image, cell_h: usize) -> usize {
    let mut worst = 0;
    for cy in 0..img.height / cell_h {
        for cx in 0..img.width / 8 {
            let mut seen = std::collections::BTreeSet::new();
            for y in cy * cell_h..(cy + 1) * cell_h {
                for x in cx * 8..cx * 8 + 8 {
                    seen.insert(img.rgb(x, y));
                }
            }
            worst = worst.max(seen.len());
        }
    }
    worst
}

#[test]
fn auto_dither_is_chosen_per_cell_without_clash() {
    let img = test_image(256, 192);
    let opts = ConvertOptions { fit: Fit::Stretch, ..ConvertOptions::default() };
    let p = Prepared::screen(&img, &opts);
    let (a, methods) = p.to_bitmap_auto(&opts, 8);
    let (b, methods_b) = p.to_bitmap_auto(&opts, 8);
    // Deterministic.
    assert_eq!(a.result, b.result);
    assert_eq!(methods, methods_b);
    assert_eq!(methods.len(), 32 * 24);
    // Flat blocks stay plain; the gradient is dithered somewhere.
    assert_eq!(methods[0], Dither::None, "a flat cell is drawn plainly");
    assert!(methods.iter().any(|&m| m != Dither::None), "the gradient uses a dither");
    assert!(methods.iter().filter(|&&m| m == Dither::None).count() > 100);
    // Within the 48K's attribute rules: two colours a cell at most.
    let pic = a.result.render(false, None);
    assert!(max_colours_per_cell(&pic, 8) <= 2);
    // At least as close as any single method.
    for d in [Dither::None, Dither::Bayer4, Dither::FloydSteinberg] {
        let one = p.to_bitmap(&ConvertOptions { dither: d, ..opts.clone() });
        assert!(a.error.perceived <= one.error.perceived * 1.05 + 0.01, "{d:?}: {} vs auto {}", one.error.perceived, a.error.perceived);
    }
    // Timex 8x1 cells.
    let (t, _) = p.to_bitmap_auto(&opts, 1);
    assert_eq!(t.result.cell_height, 1);
    assert!(max_colours_per_cell(&t.result.render(false, None), 1) <= 2);
    // The brightness/contrast pre-step changes the result.
    let darker = ConvertOptions { adjust: zx_gfx::Adjust { brightness: -0.3, contrast: 1.4, ..Default::default() }, ..opts.clone() };
    let (d, _) = p.to_bitmap_auto(&darker, 8);
    assert_ne!(d.result, a.result);
}

#[test]
fn a_large_image_converts_in_bounded_time() {
    let big = test_image(4000, 3000);
    let t0 = Instant::now();
    let small = big.reduced(1024);
    assert!(small.width <= 1024 && small.height <= 1024, "{}x{}", small.width, small.height);
    let opts = ConvertOptions::default();
    let p = Prepared::screen(&small, &opts);
    let (c, _) = p.to_bitmap_auto(&opts, 8);
    assert_eq!((c.result.width, c.result.height), (256, 192));
    let took = t0.elapsed();
    assert!(took < Duration::from_secs(30), "took {took:?}");
    // A tiny image is kept as it is.
    let tiny = test_image(10, 10);
    assert_eq!(tiny.reduced(1024), tiny);
}
