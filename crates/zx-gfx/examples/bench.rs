//! Conversion timings and errors on the procedural test photo (or a PNG).
//!
//! `cargo run --release -p zx-gfx --example bench -- [--png in.png] [--out DIR]`
//! prints the median time of each mode; with `--out` it also writes a
//! preview PNG per mode there.

#[path = "../tests/common/mod.rs"]
mod common;

use std::time::{Duration, Instant};
use zx_gfx::{ConvertOptions, Dither, Fit, Image, Prepared};

fn median(mut v: Vec<Duration>) -> Duration {
    v.sort();
    v[v.len() / 2]
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let arg = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let img = match arg("--png") {
        Some(p) => Image::decode_png(&std::fs::read(&p).expect("read PNG")).expect("decode PNG"),
        None => common::photo(640, 480),
    };
    let out = arg("--out");
    let runs = 15;
    let base = ConvertOptions { fit: Fit::Cover, ..ConvertOptions::default() };
    let times: Vec<Duration> = (0..runs)
        .map(|_| {
            let t = Instant::now();
            let _ = Prepared::screen(&img, &base);
            t.elapsed()
        })
        .collect();
    println!("input {}x{}; resample to 256x192 (Lanczos3): {:.2?}", img.width, img.height, median(times));
    let prep = Prepared::screen(&img, &base);
    if let Some(dir) = &out {
        let src = Image::from_rgba(
            256,
            192,
            prep.linear()
                .iter()
                .flat_map(|&c| {
                    let r = zx_gfx::colour::linear_to_rgb(c);
                    [r[0], r[1], r[2], 255]
                })
                .collect(),
        )
        .unwrap();
        std::fs::write(format!("{dir}/source.png"), src.scaled(2).encode_png()).unwrap();
    }
    println!("{:<28} {:>9} {:>9} {:>9} {:>9}  {:>8} {:>8}", "mode", "total", "choose", "dither", "metric", "ΔE blur", "ΔE px");
    let dithers = [
        ("none", Dither::None),
        ("bayer2", Dither::Bayer2),
        ("bayer4", Dither::Bayer4),
        ("bayer8", Dither::Bayer8),
        ("floyd-steinberg", Dither::FloydSteinberg),
        ("atkinson", Dither::Atkinson),
    ];
    for kind in ["standard", "hicolour", "ulaplus"] {
        for (name, d) in dithers {
            if kind == "ulaplus" && !matches!(d, Dither::None | Dither::Bayer4 | Dither::FloydSteinberg) {
                continue;
            }
            let opts = ConvertOptions { dither: d, ..base.clone() };
            let n = if kind == "ulaplus" { 5 } else { runs };
            let mut totals = vec![];
            let mut last = None;
            for _ in 0..n {
                let t = Instant::now();
                let (img, tm, err) = match kind {
                    "standard" => {
                        let c = prep.to_screen(&opts);
                        (c.result.render(false), c.timings, c.error)
                    }
                    "hicolour" => {
                        let c = prep.to_hicolour(&opts);
                        (c.result.render(false), c.timings, c.error)
                    }
                    _ => {
                        let c = prep.to_ulaplus(&opts);
                        (c.result.render(), c.timings, c.error)
                    }
                };
                totals.push(t.elapsed());
                last = Some((img, tm, err));
            }
            let (render, tm, err) = last.unwrap();
            println!(
                "{:<28} {:>9.2?} {:>9.2?} {:>9.2?} {:>9.2?}  {:>8.2} {:>8.2}",
                format!("{kind} {name}"),
                median(totals),
                tm.choose + tm.palette,
                tm.dither,
                tm.metric,
                err.perceived,
                err.pixel
            );
            if let Some(dir) = &out {
                std::fs::write(format!("{dir}/{kind}-{name}.png"), render.scaled(2).encode_png()).unwrap();
            }
        }
    }
}
