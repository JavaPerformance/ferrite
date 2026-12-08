//! Image -> Spectrum conversion.

mod common;

use common::{colours_per_cell, flat_cells, gradient, is_spectrum_colour, photo};
use zx_gfx::colour::{oklab, rgb_to_linear, ColourSpace};
use zx_gfx::palette::{ulaplus_rgb, PALETTE};
use zx_gfx::{
    convert, convert_bitmap, convert_hicolour, convert_ulaplus, Adjust, Attr, Attributes, BrightMode, ConvertOptions,
    Dither, Filter, Fit, Image, InkRule, Prepared, Screen,
};

const DITHERS: [Dither; 6] =
    [Dither::None, Dither::Bayer2, Dither::Bayer4, Dither::Bayer8, Dither::FloydSteinberg, Dither::Atkinson];

fn opts(d: Dither) -> ConvertOptions {
    ConvertOptions { dither: d, fit: Fit::Cover, ..ConvertOptions::default() }
}

/// Every cell shows at most its attribute's two colours, which share BRIGHT.
fn check_screen_constraint(s: &Screen) {
    let img = s.render(false);
    for (c, colours) in colours_per_cell(&img, 8).iter().enumerate() {
        let a = s.attr(c % 32, c / 32);
        assert!(colours.len() <= 2, "cell {c}: {colours:?}");
        for col in colours {
            assert!(
                *col == PALETTE[a.ink_index() as usize] || *col == PALETTE[a.paper_index() as usize],
                "cell {c} shows {col:?}, not from {a:?}"
            );
        }
    }
}

#[test]
fn flat_cells_convert_exactly_with_zero_error() {
    for seed in [1, 2, 3] {
        let (img, reference) = flat_cells(seed);
        for space in [ColourSpace::Oklab, ColourSpace::CieLab, ColourSpace::Srgb] {
            for d in DITHERS {
                let o = ConvertOptions { dither: d, colour_space: space, ..ConvertOptions::default() };
                let c = convert(&img, &o);
                assert_eq!(c.error.perceived, 0.0, "seed {seed} {space:?} {d:?}");
                assert_eq!(c.error.pixel, 0.0);
                assert!(c.error.cells.iter().all(|&e| e == 0.0));
                assert_eq!(c.result.render(false), img, "seed {seed} {space:?} {d:?}");
                // Same picture as the reference; the bitmap may differ only
                // in which colour is ink.
                assert_eq!(reference.render(false), c.result.render(false));
            }
        }
    }
}

#[test]
fn ink_rule_and_solid_cells() {
    let (img, _) = flat_cells(9);
    let c = convert(&img, &ConvertOptions::default());
    for row in 0..24 {
        for col in 0..32 {
            let ones: u32 = (0..8).map(|y| c.result.byte(col, row * 8 + y).count_ones()).sum();
            let a = c.result.attr(col, row);
            assert!(ones <= 32, "minority colour is ink ({col},{row})");
            if ones == 32 {
                assert!(a.ink() < a.paper(), "tie: lower colour is ink");
            }
        }
    }
    let dark = convert(&img, &ConvertOptions { ink_rule: InkRule::Darker, ..ConvertOptions::default() });
    for row in 0..24 {
        for col in 0..32 {
            let a = dark.result.attr(col, row);
            let ones: u32 = (0..8).map(|y| dark.result.byte(col, row * 8 + y).count_ones()).sum();
            if ones > 0 {
                let l = |i: u8| zx_gfx::colour::luma(rgb_to_linear(PALETTE[i as usize]));
                assert!(l(a.ink_index()) <= l(a.paper_index()), "ink is the darker colour");
            }
        }
    }
    // A solid cell: clear bitmap, the colour as paper.
    let solid = Image::filled(256, 192, [0, 0xD7, 0xD7, 255]);
    let s = convert(&solid, &ConvertOptions::default()).result;
    assert!(s.bitmap.iter().all(|&b| b == 0));
    assert!(s.attrs.iter().all(|&a| Attr(a).paper() == 5 && !Attr(a).bright()));
}

#[test]
fn photo_respects_two_colours_per_cell() {
    let img = photo(640, 480);
    let prep = Prepared::screen(&img, &opts(Dither::None));
    for d in DITHERS {
        let c = prep.to_screen(&opts(d));
        check_screen_constraint(&c.result);
        // The error report agrees with an independent measurement of the
        // per-pixel error against the prepared source.
        let render = c.result.render(false);
        let mut sum = 0.0f64;
        for (i, src) in prep.linear().iter().enumerate() {
            let r = rgb_to_linear(render.rgb(i % 256, i / 256));
            let (a, b) = (oklab(*src), oklab(r));
            sum += (((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt() * 100.0) as f64;
        }
        let mean = (sum / (256.0 * 192.0)) as f32;
        assert!((mean - c.error.pixel).abs() < 0.01, "{d:?}: {mean} vs {}", c.error.pixel);
        assert_eq!(c.error.cells.len(), 768);
        let t = c.timings;
        eprintln!(
            "standard {d:?}: perceived {:.2}, pixel {:.2}, {:.2?} (choose {:.2?}, dither {:.2?}, metric {:.2?})",
            c.error.perceived,
            c.error.pixel,
            t.total(),
            t.choose,
            t.dither,
            t.metric
        );
    }
}

#[test]
fn dithering_lowers_the_perceived_error() {
    for (name, img) in [("gradient", gradient()), ("photo", photo(640, 480))] {
        let prep = Prepared::screen(&img, &opts(Dither::None));
        let none = prep.to_screen(&opts(Dither::None)).error.perceived;
        for d in [Dither::Bayer2, Dither::Bayer4, Dither::Bayer8, Dither::FloydSteinberg] {
            let e = prep.to_screen(&opts(d)).error.perceived;
            eprintln!("{name}: {d:?} {e:.2} vs none {none:.2}");
            assert!(e < none * 0.75, "{name}: {d:?} gives {e}, none {none}");
        }
        let at = prep.to_screen(&opts(Dither::Atkinson)).error.perceived;
        assert!(at < none, "{name}: Atkinson {at} vs none {none}");
    }
}

#[test]
fn conversion_is_deterministic() {
    let img = photo(400, 300);
    for d in DITHERS {
        let a = convert(&img, &opts(d));
        let b = convert(&img, &opts(d));
        assert_eq!(a.result, b.result, "{d:?}");
        assert_eq!(a.error, b.error);
    }
    let a = convert_ulaplus(&img, &opts(Dither::Bayer4));
    let b = convert_ulaplus(&img, &opts(Dither::Bayer4));
    assert_eq!(a.result, b.result);
}

#[test]
fn bright_handling() {
    // Left half: bright blue on black; right half: normal red on yellow.
    let mut img = Image::new(256, 192);
    for y in 0..192 {
        for x in 0..256 {
            let c = if x < 128 {
                if (x + y) % 3 == 0 { [0, 0, 0xFF] } else { [0, 0, 0] }
            } else if (x / 2 + y) % 2 == 0 {
                [0xD7, 0, 0]
            } else {
                [0xD7, 0xD7, 0]
            };
            img.set(x, y, [c[0], c[1], c[2], 255]);
        }
    }
    let c = convert(&img, &ConvertOptions::default());
    assert_eq!(c.error.perceived, 0.0);
    for row in 0..24 {
        for col in 0..32 {
            let a = c.result.attr(col, row);
            if col < 16 {
                assert!(a.bright(), "black + bright blue needs BRIGHT");
                assert_eq!([a.ink(), a.paper()], [1, 0]);
            } else {
                assert!(!a.bright());
                let mut ip = [a.ink(), a.paper()];
                ip.sort();
                assert_eq!(ip, [2, 6]);
            }
        }
    }
    let never = convert(&img, &ConvertOptions { bright: BrightMode::Never, ..ConvertOptions::default() });
    assert!(never.result.attrs.iter().all(|&a| !Attr(a).bright()));
    assert!(never.error.perceived > 0.0);
    let always = convert(&img, &ConvertOptions { bright: BrightMode::Always, ..ConvertOptions::default() });
    assert!(always.result.attrs.iter().all(|&a| Attr(a).bright()));
    // No FLASH ever.
    assert!(c.result.attrs.iter().all(|&a| !Attr(a).flash()));
}

#[test]
fn global_attributes_have_no_clash() {
    let img = photo(320, 240);
    for d in [Dither::None, Dither::Bayer4, Dither::FloydSteinberg] {
        let c = convert(&img, &ConvertOptions { attributes: Attributes::Global(None), ..opts(d) });
        let a0 = c.result.attrs[0];
        assert!(c.result.attrs.iter().all(|&a| a == a0), "{d:?}");
        let fixed = Attr::new(0, 7, false, false);
        let c = convert(&img, &ConvertOptions { attributes: Attributes::Global(Some(fixed)), ..opts(d) });
        assert!(c.result.attrs.iter().all(|&a| a == fixed.0));
    }
    // Monochrome dithering of a grey ramp beats no dithering.
    let g = gradient();
    let mono = |d| {
        convert(&g, &ConvertOptions { attributes: Attributes::Global(Some(Attr::new(0, 7, true, false))), ..opts(d) })
            .error
            .perceived
    };
    assert!(mono(Dither::FloydSteinberg) < mono(Dither::None) * 0.7);
}

#[test]
fn fixed_paper_and_colour_mask() {
    let img = photo(320, 240);
    let c = convert(&img, &ConvertOptions { paper: Some(0), ..opts(Dither::Bayer4) });
    assert!(c.result.attrs.iter().all(|&a| Attr(a).paper() == 0));
    check_screen_constraint(&c.result);
    // Only black, blue, white.
    let mask = 1 << 0 | 1 << 1 | 1 << 7;
    let c = convert(&img, &ConvertOptions { colours: mask, ..opts(Dither::FloydSteinberg) });
    for &a in c.result.attrs.iter() {
        let a = Attr(a);
        assert!(mask & (1 << a.ink()) != 0 && mask & (1 << a.paper()) != 0, "{a:?}");
    }
}

#[test]
fn hicolour_respects_8x1_cells_and_beats_standard() {
    let img = photo(640, 480);
    let prep = Prepared::screen(&img, &opts(Dither::None));
    for d in [Dither::None, Dither::Bayer4, Dither::FloydSteinberg] {
        let h = prep.to_hicolour(&opts(d));
        let s = prep.to_screen(&opts(d));
        let render = h.result.render(false);
        for (c, colours) in colours_per_cell(&render, 1).iter().enumerate() {
            let a = h.result.attr(c % 32, c / 32);
            assert!(colours.len() <= 2);
            for col in colours {
                assert!(*col == PALETTE[a.ink_index() as usize] || *col == PALETTE[a.paper_index() as usize]);
            }
        }
        eprintln!("{d:?}: hi-colour {:.2} standard {:.2}", h.error.perceived, s.error.perceived);
        if d == Dither::None {
            // Every 8x1 cell can take its 8x8 cell's pair, so it is never worse.
            assert!(h.error.pixel <= s.error.pixel, "{d:?}");
        } else {
            assert!(h.error.perceived <= s.error.perceived * 1.02, "{d:?}");
        }
        assert_eq!(h.error.cells.len(), 32 * 192);
    }
    // Stripes of 1-line colour pairs are exact in hi-colour, not in standard.
    let mut img = Image::new(256, 192);
    for y in 0..192 {
        for x in 0..256 {
            let (a, b) = (PALETTE[1 + y % 7], PALETTE[(y + 3) % 8]);
            let c = if (x ^ y) & 1 == 0 { a } else { b };
            img.set(x, y, [c[0], c[1], c[2], 255]);
        }
    }
    assert_eq!(convert_hicolour(&img, &ConvertOptions::default()).error.pixel, 0.0);
    assert!(convert(&img, &ConvertOptions::default()).error.pixel > 1.0);
}

#[test]
fn ulaplus_palette_and_cells() {
    let img = photo(640, 480);
    let prep = Prepared::screen(&img, &opts(Dither::None));
    let std_err = prep.to_screen(&opts(Dither::FloydSteinberg)).error.perceived;
    for d in [Dither::None, Dither::Bayer4, Dither::FloydSteinberg] {
        let u = prep.to_ulaplus(&opts(d));
        let render = u.result.render();
        // Each cell shows only its CLUT's ink and paper entries.
        for (c, colours) in colours_per_cell(&render, 8).iter().enumerate() {
            let (i, p) = u.result.screen.attr(c % 32, c / 32).ulaplus_entries();
            for col in colours {
                assert!(*col == ulaplus_rgb(u.result.palette[i]) || *col == ulaplus_rgb(u.result.palette[p]));
            }
        }
        eprintln!(
            "ULAplus {d:?}: perceived {:.2} (standard FS {std_err:.2}), {:.2?} (palette {:.2?})",
            u.error.perceived,
            u.timings.total(),
            u.timings.palette
        );
        assert!(u.error.perceived < std_err * 0.6, "64 colours beat 15");
    }
    // Random pairs of the 15 Spectrum colours in every cell: 105 different
    // pairs for 4 CLUTs of 8 inks x 8 papers. The heuristic gets close
    // (GRB332 itself cannot show 0xD7 exactly: about 1 ΔE).
    let (flat, _) = flat_cells(4);
    let u = convert_ulaplus(&flat, &ConvertOptions::default());
    eprintln!("ULAplus on random Spectrum cells: pixel error {:.2}", u.error.pixel);
    assert!(u.error.pixel < 3.0, "pixel error {}", u.error.pixel);
    // A picture with 4 colour pairs is exact up to GRB332 rounding.
    let mut few = Image::new(256, 192);
    let cols = [[255, 0, 0], [0, 0, 255], [255, 255, 0], [0, 255, 0], [255, 255, 255], [0, 0, 0], [146, 73, 0], [0, 146, 182]];
    for y in 0..192 {
        for x in 0..256 {
            let k = ((x / 8 + y / 8) % 4) * 2 + ((x ^ y) & 1);
            let c = cols[k];
            few.set(x, y, [c[0], c[1], c[2], 255]);
        }
    }
    assert_eq!(convert_ulaplus(&few, &ConvertOptions::default()).error.pixel, 0.0);
}

#[test]
fn fit_and_resampling() {
    let (img, _) = flat_cells(5);
    // 2x enlargement shrunk back with a box filter is exact.
    let big = img.scaled(2);
    let c = convert(&big, &ConvertOptions { fit: Fit::Stretch, filter: Filter::Box, ..ConvertOptions::default() });
    assert_eq!(c.error.pixel, 0.0);
    assert_eq!(c.result.render(false), img);
    // Letterboxing: a wide image is centred with background bands.
    let wide = Image::filled(512, 96, [0xFF, 0xFF, 0, 255]);
    let o = ConvertOptions { fit: Fit::Contain, background: [0, 0, 0xD7], ..ConvertOptions::default() };
    let s = convert(&wide, &o).result.render(false);
    assert_eq!(s.rgb(100, 10), [0, 0, 0xD7]);
    assert_eq!(s.rgb(100, 96), [0xFF, 0xFF, 0]);
    assert_eq!(s.rgb(100, 180), [0, 0, 0xD7]);
    // Cover crops instead.
    let s = convert(&wide, &ConvertOptions { fit: Fit::Cover, ..o.clone() }).result.render(false);
    assert!((0..192).all(|y| s.rgb(0, y) == [0xFF, 0xFF, 0]));
    // Transparent pixels show the background.
    let clear = Image::new(256, 192);
    let s = convert(&clear, &o).result.render(false);
    assert_eq!(s.rgb(5, 5), [0, 0, 0xD7]);
    // A region: the top-left quarter of the 2x image is the top-left
    // 128x96 of the original, enlarged.
    let q = convert(
        &big,
        &ConvertOptions {
            fit: Fit::Region { x: 0.0, y: 0.0, width: 256.0, height: 192.0 },
            ..ConvertOptions::default()
        },
    );
    assert_eq!(q.result.render(false), img.scaled(2).crop(0, 0, 256, 192));
    // Any size: a 24x16 bitmap at 1:1.
    let small = img.crop(0, 0, 24, 16);
    let b = convert_bitmap(
        &small,
        24,
        16,
        &ConvertOptions { fit: Fit::Region { x: 0.0, y: 0.0, width: 24.0, height: 16.0 }, ..ConvertOptions::default() },
    );
    assert_eq!(b.result.render(false, None), small);
}

#[test]
fn adjustments() {
    let img = gradient();
    let white = convert(&img, &ConvertOptions { adjust: Adjust { brightness: 1.0, ..Adjust::default() }, ..ConvertOptions::default() });
    assert!(white.result.render(false).data.chunks(4).all(|p| p[..3] == [0xFF, 0xFF, 0xFF]));
    // Saturation 0 is the same as converting a grey version (luminance in
    // linear light); allow a few pixels of rounding difference.
    let grey = convert(&img, &ConvertOptions { adjust: Adjust { saturation: 0.0, ..Adjust::default() }, ..ConvertOptions::default() });
    let mut greyed = img.clone();
    for y in 0..192 {
        for x in 0..256 {
            let l = zx_gfx::colour::luma(rgb_to_linear(img.rgb(x, y)));
            let v = zx_gfx::colour::linear_to_rgb([l, l, l])[0];
            greyed.set(x, y, [v, v, v, 255]);
        }
    }
    let manual = convert(&greyed, &ConvertOptions::default()).result.render(false);
    let r = grey.result.render(false);
    let differ = r.data.chunks(4).zip(manual.data.chunks(4)).filter(|(a, b)| a != b).count();
    assert!(differ < 256 * 192 / 100, "{differ} pixels differ");
    let flat = convert(&img, &ConvertOptions { adjust: Adjust { contrast: 0.0, ..Adjust::default() }, ..ConvertOptions::default() });
    let first = flat.result.render(false).rgb(0, 0);
    assert!(flat.result.render(false).data.chunks(4).all(|p| p[..3] == first));
    // Gamma > 1 brightens.
    let mean = |s: &Screen| s.render(false).data.chunks(4).map(|p| p[1] as u32).sum::<u32>();
    let g = convert(&img, &ConvertOptions { adjust: Adjust { gamma: 2.0, ..Adjust::default() }, ..opts(Dither::FloydSteinberg) });
    let n = convert(&img, &opts(Dither::FloydSteinberg));
    assert!(mean(&g.result) > mean(&n.result));
    assert!(g.result.render(false).data.chunks(4).all(|p| is_spectrum_colour([p[0], p[1], p[2]])));
}
