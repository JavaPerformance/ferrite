//! Display goldens (CRT.md unit D0): headless renders of the display
//! filters and presets, compared with PNGs in `goldens/display/`.
//!
//! A golden holds three crops of the rendered target side by side (the
//! picture's top-left corner, the checkerboard and lines, the bright bars),
//! each 320x180 output pixels, so masks and scanlines are kept at full
//! resolution while the files stay small. 4K cases cover a quarter of the
//! area of 1080p ones.
//!
//! - `cargo test golden`: renders and compares (skipped without Vulkan).
//! - `FERRITE_UPDATE_GOLDENS=1 cargo test golden`: writes the goldens.
//!
//! A failing case writes its render to `$OUT_DIR/goldens-out/` beside a
//! difference image.

use std::path::{Path, PathBuf};

use super::*;
use crate::config::{Config, Filter};

const CROP: (u32, u32) = (320, 180);

pub struct Case {
    pub name: String,
    pub size: (u32, u32),
    pub pattern: &'static str,
    /// Frames rendered; the last is read back.
    pub frames: u64,
    pub cfg: Config,
    /// Largest mean absolute difference (0-255 per channel) and share of
    /// channel values more than 6 apart that still pass.
    pub tolerance: (f64, f64),
    /// Check every pixel against the unprocessed nearest-neighbour pattern.
    pub exact_nearest: bool,
}

impl Case {
    pub fn new(name: impl Into<String>, size: (u32, u32), cfg: Config) -> Case {
        Case { name: name.into(), size, pattern: "bars", frames: 3, cfg, tolerance: (0.5, 0.002), exact_nearest: false }
    }
}

pub fn dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("goldens/display")
}

fn out_dir() -> PathBuf {
    Path::new(env!("OUT_DIR")).join("goldens-out")
}

/// Render a case off screen: `None` without a usable Vulkan device.
pub fn render(case: &Case) -> Option<Readback> {
    // A device can fail to come up while other tests hold large targets:
    // try again before deciding there is no Vulkan.
    let mut tries = 0;
    let mut r = loop {
        match Renderer::new_offscreen(case.size, "", true) {
            Ok(r) => break r,
            Err(e) if tries < 3 => {
                eprintln!("golden {}: no device yet ({e}), retrying", case.name);
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(250));
            }
            Err(e) => {
                eprintln!("golden {}: skipped, no Vulkan ({e})", case.name);
                return None;
            }
        }
    };
    let ds = display_settings(&case.cfg, case.cfg.machine.model());
    let mut last = None;
    for f in 0..case.frames {
        let px = patterns::pattern(case.pattern, f).expect("pattern");
        let out = r
            .render(FrameInput {
                framebuffer: &mut |sink| {
                    sink(&px, zx::SCREEN_WIDTH as u32, zx::SCREEN_HEIGHT as u32, f)
                },
                display: &ds,
                area: None,
                egui: None,
                readback: f + 1 == case.frames,
                meta: FrameMeta { discontinuity: f == 0, time: Some(f as f64 * 0.02), ..Default::default() },
            })
            .expect("render");
        if let Outcome::Presented(Some(rb)) = out {
            last = Some(rb);
        }
    }
    last
}

fn crop_origins(rb: &Readback, ds: &DisplaySettings, cw: u32, ch: u32) -> [(u32, u32); 3] {
    let pic = letterbox_in(PxRect::full(rb.width, rb.height), ds);
    [(0.0, 0.0), (0.12, 0.47), (0.55, 0.70)].map(|(fx, fy)| {
        let x0 = (pic.x as f64 + fx * pic.w as f64) as i64;
        let y0 = (pic.y as f64 + fy * pic.h as f64) as i64;
        (x0.clamp(0, (rb.width - cw) as i64) as u32, y0.clamp(0, (rb.height - ch) as i64) as u32)
    })
}

/// The three crops of a render, side by side (RGBA).
pub fn crops(rb: &Readback, ds: &DisplaySettings) -> (u32, u32, Vec<u8>) {
    let (cw, ch) = (CROP.0.min(rb.width), CROP.1.min(rb.height));
    let mut out = vec![0u8; (cw * 3 * ch * 4) as usize];
    for (i, (x0, y0)) in crop_origins(rb, ds, cw, ch).into_iter().enumerate() {
        for y in 0..ch {
            let src = (((y0 + y) * rb.width + x0) * 4) as usize;
            let dst = ((y * cw * 3 + i as u32 * cw) * 4) as usize;
            out[dst..dst + (cw * 4) as usize].copy_from_slice(&rb.rgba[src..src + (cw * 4) as usize]);
        }
    }
    (cw * 3, ch, out)
}

/// Nearest-neighbour at fractional scales can select either texel only
/// when the output pixel centre is exactly on their shared edge. Check the
/// saved image and the GPU result independently against the Spectrum frame.
fn check_nearest(case: &Case, rb: &Readback, ds: &DisplaySettings, got: &[u8], want: &[u8]) -> Option<String> {
    let pic = letterbox_in(PxRect::full(rb.width, rb.height), ds);
    let [sx, sy, sw, sh] = ds.crop;
    let source = patterns::pattern(case.pattern, case.frames - 1).expect("nearest test pattern");
    let samples = |pixel: u32, source_len: u32, output_len: u32| {
        let numerator = (2 * pixel + 1) * source_len;
        let denominator = 2 * output_len;
        let index = numerator / denominator;
        (index - u32::from(numerator % denominator == 0))..=index
    };
    let (cw, ch) = (CROP.0.min(rb.width), CROP.1.min(rb.height));
    for (i, (x0, y0)) in crop_origins(rb, ds, cw, ch).into_iter().enumerate() {
        for y in 0..ch {
            for x in 0..cw {
                let offset = ((y * cw * 3 + i as u32 * cw + x) * 4) as usize;
                let u = x0 + x - pic.x as u32;
                let v = y0 + y - pic.y as u32;
                for (name, bytes) in [("render", got), ("golden", want)] {
                    let colour = &bytes[offset..offset + 3];
                    let valid = samples(v, sh, pic.h).any(|row| samples(u, sw, pic.w).any(|col| {
                        let pixel = source[(sy + row) as usize * zx::SCREEN_WIDTH + (sx + col) as usize];
                        pixel.to_be_bytes()[1..] == *colour
                    }));
                    if !valid {
                        return Some(format!("{name} has RGB {colour:?} at ({}, {}), outside the nearest source colours", x0 + x, y0 + y));
                    }
                }
            }
        }
    }
    None
}

pub fn read_png(path: &Path) -> Option<(u32, u32, Vec<u8>)> {
    let dec = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path).ok()?));
    let mut reader = dec.read_info().ok()?;
    let mut buf = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    if info.color_type != png::ColorType::Rgba || info.bit_depth != png::BitDepth::Eight {
        return None;
    }
    buf.truncate(info.buffer_size());
    Some((info.width, info.height, buf))
}

/// Mean absolute difference and share of channel values more than 6 apart
/// (alpha ignored).
pub fn difference(a: &[u8], b: &[u8]) -> (f64, f64) {
    let (mut sum, mut big, mut n) = (0u64, 0u64, 0u64);
    for (pa, pb) in a.chunks_exact(4).zip(b.chunks_exact(4)) {
        for c in 0..3 {
            let d = pa[c].abs_diff(pb[c]) as u64;
            sum += d;
            big += (d > 6) as u64;
            n += 1;
        }
    }
    (sum as f64 / n.max(1) as f64, big as f64 / n.max(1) as f64)
}

/// Render and compare (or write, with FERRITE_UPDATE_GOLDENS=1) each case.
/// Returns the failures as text.
pub fn check(cases: &[Case]) -> Vec<String> {
    let update = std::env::var_os("FERRITE_UPDATE_GOLDENS").is_some_and(|v| v == "1");
    let mut failures = Vec::new();
    for case in cases {
        let Some(rb) = render(case) else { return failures };
        let ds = display_settings(&case.cfg, case.cfg.machine.model());
        let (w, h, got) = crops(&rb, &ds);
        let path = dir().join(format!("{}.png", case.name));
        if update {
            std::fs::create_dir_all(dir()).unwrap();
            crate::screenshot::write_png(&path, w, h, &got).unwrap();
            eprintln!("golden {}: written", case.name);
            continue;
        }
        let Some((gw, gh, want)) = read_png(&path) else {
            failures.push(format!("{}: no golden at {} (FERRITE_UPDATE_GOLDENS=1 writes it)", case.name, path.display()));
            continue;
        };
        let (mean, share) = if (gw, gh) == (w, h) { difference(&got, &want) } else { (255.0, 1.0) };
        eprintln!("golden {}: mean difference {mean:.3}, {:.4} % of values off by more than 6", case.name, share * 100.0);
        let error = if (gw, gh) != (w, h) {
            Some(format!("golden size {gw}×{gh}, rendered {w}×{h}"))
        } else if case.exact_nearest {
            check_nearest(case, &rb, &ds, &got, &want)
        } else if mean > case.tolerance.0 || share > case.tolerance.1 {
            Some(format!("mean difference {mean:.3} (allowed {}), {:.4} % off by more than 6 (allowed {:.4} %)",
                case.tolerance.0, share * 100.0, case.tolerance.1 * 100.0))
        } else {
            None
        };
        if let Some(error) = error {
            let out = out_dir();
            std::fs::create_dir_all(&out).unwrap();
            let got_path = out.join(format!("{}.png", case.name));
            crate::screenshot::write_png(&got_path, w, h, &got).unwrap();
            if (gw, gh) == (w, h) {
                let diff: Vec<u8> = got
                    .chunks_exact(4)
                    .zip(want.chunks_exact(4))
                    .flat_map(|(a, b)| {
                        let d = (0..3).map(|c| a[c].abs_diff(b[c])).max().unwrap_or(0).saturating_mul(8);
                        [d, d, d, 255]
                    })
                    .collect();
                crate::screenshot::write_png(&out.join(format!("{}-diff.png", case.name)), w, h, &diff).unwrap();
            }
            failures.push(format!("{}: {error}; render in {}", case.name, got_path.display()));
        }
    }
    let (errors, _) = crate::validation_counts();
    if errors > 0 {
        failures.push(format!("{errors} Vulkan validation errors"));
    }
    failures
}

/// PAL TV against the goldens of D0 (decoded per output pixel then): the
/// decode now runs once per frame at 8 samples per Spectrum pixel and the
/// tube interpolates linearly between samples, which moves a one-pixel
/// checkerboard by up to a few levels (mean 0.43).
const PAL_V1: (f64, f64) = (0.6, 0.005);

pub const HD: (u32, u32) = (1920, 1080);
pub const UHD: (u32, u32) = (3840, 2160);

/// What an existing user has: today's defaults, from a file written
/// before the newer settings existed.
pub fn legacy_cfg() -> Config {
    let mut cfg = Config::default();
    cfg.video.motion = Default::default();
    cfg
}

fn filter_cfg(f: Filter) -> Config {
    let mut cfg = legacy_cfg();
    cfg.video.filter = f;
    cfg
}

/// The four filters with the settings an existing user has by default.
pub fn filter_cases() -> Vec<Case> {
    let mut cases = Vec::new();
    for (size, tag) in [(HD, "1080p"), (UHD, "4k")] {
        for (f, name) in [(Filter::Sharp, "sharp"), (Filter::Smooth, "smooth"), (Filter::Crt, "crt"), (Filter::Pal, "pal")] {
            let mut case = Case::new(format!("{name}-{tag}"), size, filter_cfg(f));
            case.exact_nearest = f == Filter::Sharp;
            if f == Filter::Pal {
                case.tolerance = PAL_V1;
            }
            cases.push(case);
        }
    }
    // Today's geometry switches and the other masks, on the CRT.
    let mut cfg = filter_cfg(Filter::Crt);
    cfg.video.crt.curvature = 1.0;
    cfg.video.crt.vignette = 0.6;
    cfg.video.crt.mask = crate::config::CrtMask::SlotMask;
    cases.push(Case::new("crt-curved-slot-1080p", HD, cfg));
    let mut cfg = filter_cfg(Filter::Pal);
    cfg.video.crt.mask = crate::config::CrtMask::ShadowMask;
    cfg.video.pal.colour_bleed = 2.0;
    let mut case = Case::new("pal-shadow-bleed2-1080p", HD, cfg);
    case.tolerance = PAL_V1;
    cases.push(case);
    cases
}

#[test]
fn golden_filters() {
    let failures = check(&filter_cases());
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Flicker blending (D2) on the GigaScreen and three-colour patterns.
pub fn motion_cases() -> Vec<Case> {
    use super::settings::FlickerBlend;
    let mut cases = Vec::new();
    for (f, name) in [(Filter::Smooth, "smooth"), (Filter::Crt, "crt"), (Filter::Pal, "pal")] {
        let mut cfg = filter_cfg(f);
        cfg.video.motion.flicker_blend = FlickerBlend::Auto;
        let mut case = Case::new(format!("gigascreen-{name}-auto-1080p"), HD, cfg);
        case.pattern = "gigascreen";
        case.frames = 7;
        cases.push(case);
    }
    let mut cfg = filter_cfg(Filter::Crt);
    cfg.video.motion.flicker_blend = FlickerBlend::Auto;
    let mut case = Case::new("cycle3-crt-auto-1080p", HD, cfg);
    case.pattern = "cycle3";
    case.frames = 8;
    cases.push(case);
    cases
}

#[test]
fn golden_motion() {
    let failures = check(&motion_cases());
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// A Sharp render at exactly 2x (square pixels, full border) of `frames`
/// frames of a pattern: framebuffer pixel (x, y) is target pixel
/// (2x, 2y). `None` without Vulkan.
fn sharp_2x(pattern: &'static str, frames: u64, blend: super::settings::FlickerBlend) -> Option<Readback> {
    let mut cfg = filter_cfg(Filter::Sharp);
    cfg.video.aspect = crate::config::Aspect::Square;
    cfg.video.motion.flicker_blend = blend;
    let mut case = Case::new("probe", (704, 592), cfg);
    case.pattern = pattern;
    case.frames = frames;
    render(&case)
}

fn px(rb: &Readback, x: u32, y: u32) -> [u8; 3] {
    let i = ((2 * y * rb.width + 2 * x) * 4) as usize;
    [rb.rgba[i], rb.rgba[i + 1], rb.rgba[i + 2]]
}

/// The linear-light mean of palette colours, gamma-encoded again (2.4).
fn linear_mean(colours: &[u32]) -> [u8; 3] {
    std::array::from_fn(|c| {
        let shift = 16 - 8 * c;
        let sum: f64 = colours.iter().map(|&p| ((p >> shift) & 0xFF) as f64 / 255.0).map(|v| v.powf(2.4)).sum();
        ((sum / colours.len() as f64).powf(1.0 / 2.4) * 255.0).round() as u8
    })
}

fn close(a: [u8; 3], b: [u8; 3]) -> bool {
    a.iter().zip(b).all(|(x, y)| x.abs_diff(y) <= 1)
}

/// A Spectrum FLASH cell holds each polarity for 16 frames. Both the ink
/// and paper must stay distinct even after Auto has built up its history.
#[test]
fn auto_flicker_preserves_spectrum_flash() {
    let mut cfg = filter_cfg(Filter::Sharp);
    cfg.video.aspect = crate::config::Aspect::Square;
    cfg.video.motion.flicker_blend = super::settings::FlickerBlend::Auto;
    let ds = display_settings(&cfg, cfg.machine.model());
    let Ok(mut r) = Renderer::new_offscreen((704, 592), "", false) else {
        eprintln!("FLASH test skipped: no Vulkan device");
        return;
    };
    let mut fb = vec![0xff000000u32; zx::SCREEN_WIDTH * zx::SCREEN_HEIGHT];
    let green = 0xff00ff00;
    for f in 0..80u64 {
        let inverse = f & 16 != 0;
        for y in 128..136 {
            for x in 96..104 {
                fb[y * zx::SCREEN_WIDTH + x] = if (x < 100) ^ inverse { green } else { 0xff000000 };
            }
        }
        let sample = f >= 47 && (f % 16 == 0 || f % 16 == 15);
        let output = r.render(FrameInput {
            framebuffer: &mut |sink| sink(&fb, zx::SCREEN_WIDTH as u32, zx::SCREEN_HEIGHT as u32, f),
            display: &ds,
            area: None,
            egui: None,
            readback: sample,
            meta: FrameMeta { time: Some(f as f64 * 0.02), ..Default::default() },
        }).expect("render flashing attribute");
        if sample {
            let Outcome::Presented(Some(rb)) = output else { panic!("missing FLASH readback") };
            let colours = [px(&rb, 98, 130), px(&rb, 102, 130)];
            let expected = if inverse { [[0, 0, 0], [0, 255, 0]] } else { [[0, 255, 0], [0, 0, 0]] };
            assert_eq!(colours, expected, "FLASH ink and paper at published frame {f}");
        }
    }
}

/// Synthetic alternating frames blend to their linear-light mean, in Auto
/// and Always; Off shows the newest frame as it is.
#[test]
fn flicker_blends_to_the_linear_mean() {
    use super::settings::FlickerBlend;
    let Some(off) = sharp_2x("gigascreen", 7, FlickerBlend::Off) else { return };
    let auto = sharp_2x("gigascreen", 7, FlickerBlend::Auto).unwrap();
    let always = sharp_2x("gigascreen", 7, FlickerBlend::Always).unwrap();
    let a = patterns::pattern("gigascreen", 5).unwrap();
    let b = patterns::pattern("gigascreen", 6).unwrap();
    let w = zx::SCREEN_WIDTH as u32;
    let mut mixed = 0;
    for cy in 0..4 {
        for cx in 0..8 {
            // The middle of each cell.
            let (x, y) = (cx * 44 + 22, cy * 74 + 37);
            let (pa, pb) = (a[(y * w + x) as usize] & 0xFF_FFFF, b[(y * w + x) as usize] & 0xFF_FFFF);
            let newest = [(pb >> 16) as u8, (pb >> 8) as u8, pb as u8];
            assert_eq!(px(&off, x, y), newest, "off shows the newest frame at cell {cx},{cy}");
            let want = linear_mean(&[pa, pb]);
            assert!(close(px(&auto, x, y), want), "auto at cell {cx},{cy}: {:?} want {want:?}", px(&auto, x, y));
            assert!(close(px(&always, x, y), want), "always at cell {cx},{cy}");
            mixed += (pa != pb) as u32;
        }
    }
    assert!(mixed >= 24, "the pattern mixes different colours");
    // Three colours in turn blend to the mean of the three.
    let cycle = sharp_2x("cycle3", 9, FlickerBlend::Auto).unwrap();
    let want = linear_mean(&[0xFF0000, 0x00FF00, 0x0000FF]);
    assert!(close(px(&cycle, 176, 148), want), "cycle3: {:?} want {want:?}", px(&cycle, 176, 148));
}

/// A sprite moving over black is not blended in Auto: the picture equals
/// the one without blending.
#[test]
fn moving_sprite_does_not_smear() {
    use super::settings::FlickerBlend;
    for frames in [6, 11, 17] {
        let Some(off) = sharp_2x("sprite", frames, FlickerBlend::Off) else { return };
        let auto = sharp_2x("sprite", frames, FlickerBlend::Auto).unwrap();
        let differ = off.rgba.chunks_exact(4).zip(auto.rgba.chunks_exact(4)).filter(|(a, b)| a != b).count();
        assert_eq!(differ, 0, "{differ} pixels differ after {frames} frames");
        let scroll_off = sharp_2x("scroll", frames, FlickerBlend::Off).unwrap();
        let scroll_auto = sharp_2x("scroll", frames, FlickerBlend::Auto).unwrap();
        assert!(scroll_off.rgba == scroll_auto.rgba, "a smooth scroll is not blended ({frames} frames)");
    }
}

/// Today's defaults with a preset chosen.
pub fn preset_cfg(id: &str) -> Config {
    let mut cfg = legacy_cfg();
    presets::find(id).expect("preset").apply(&mut cfg.video);
    cfg
}

/// Each preset at 1080p (D3). Units D4-D8 give the presets their new
/// parts, so these goldens change deliberately with them.
pub fn preset_cases() -> Vec<Case> {
    presets::PRESETS
        .iter()
        .map(|p| {
            let mut case = Case::new(format!("preset-{}-1080p", p.id), HD, preset_cfg(p.id));
            case.frames = 7;
            case
        })
        .collect()
}

#[test]
fn golden_presets() {
    let failures = check(&preset_cases());
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// The gallery's thumbnails: a 1080p render, 10x smaller (box filter).
pub const THUMB: (u32, u32) = (192, 108);

pub fn thumbnail(rb: &Readback) -> Vec<u8> {
    let (fx, fy) = (rb.width / THUMB.0, rb.height / THUMB.1);
    let mut out = Vec::with_capacity((THUMB.0 * THUMB.1 * 4) as usize);
    for ty in 0..THUMB.1 {
        for tx in 0..THUMB.0 {
            let mut sum = [0u32; 3];
            for y in ty * fy..(ty + 1) * fy {
                for x in tx * fx..(tx + 1) * fx {
                    let i = ((y * rb.width + x) * 4) as usize;
                    for c in 0..3 {
                        sum[c] += rb.rgba[i + c] as u32;
                    }
                }
            }
            let n = fx * fy;
            out.extend(sum.map(|s| ((s + n / 2) / n) as u8));
            out.push(255);
        }
    }
    out
}

pub fn thumbnail_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/looks")
}

/// The thumbnails in `assets/looks/` match the presets (written with
/// FERRITE_UPDATE_GOLDENS=1).
#[test]
fn preset_thumbnails() {
    let update = std::env::var_os("FERRITE_UPDATE_GOLDENS").is_some_and(|v| v == "1");
    let mut failures = Vec::new();
    for case in preset_cases() {
        let Some(rb) = render(&case) else { return };
        let id = case.name.trim_start_matches("preset-").trim_end_matches("-1080p");
        let got = thumbnail(&rb);
        let path = thumbnail_dir().join(format!("{id}.png"));
        if update {
            crate::screenshot::write_png(&path, THUMB.0, THUMB.1, &got).unwrap();
            continue;
        }
        match read_png(&path) {
            Some((w, h, want)) if (w, h) == THUMB => {
                let (mean, _) = difference(&got, &want);
                if mean > 1.0 {
                    failures.push(format!("{id}: thumbnail differs by {mean:.2} (FERRITE_UPDATE_GOLDENS=1 rewrites it)"));
                }
            }
            _ => failures.push(format!("{id}: no thumbnail at {}", path.display())),
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Mean linear light per channel over the middle half of the picture.
fn mean_linear(rb: &Readback, ds: &DisplaySettings) -> [f64; 3] {
    let pic = letterbox_in(PxRect::full(rb.width, rb.height), ds);
    let (x0, y0) = (pic.x.max(0) as u32 + pic.w / 4, pic.y.max(0) as u32 + pic.h / 4);
    let (mut sum, mut n) = ([0f64; 3], 0f64);
    for y in y0..y0 + pic.h / 2 {
        for x in x0..x0 + pic.w / 2 {
            let i = ((y * rb.width + x) * 4) as usize;
            for c in 0..3 {
                sum[c] += (rb.rgba[i + c] as f64 / 255.0).powf(2.2);
            }
            n += 1.0;
        }
    }
    sum.map(|s| s / n)
}

/// A flat mid-grey field through the tube with nothing but the mask.
fn flat_mask_cfg(mask: crate::config::CrtMask) -> Config {
    let mut cfg = filter_cfg(Filter::Crt);
    let c = &mut cfg.video.crt;
    c.scanlines = 0.0;
    c.glow = 0.0;
    c.mask = mask;
    c.mask_strength = 0.5;
    cfg
}

/// D4: every mask type, stripe order and period (2-8 pixels per triad)
/// keeps a flat field's average brightness within 2 %.
#[test]
fn mask_keeps_flat_field_brightness() {
    use super::settings::MaskLayout;
    use crate::config::CrtMask;
    let measure = |cfg: &Config| {
        let mut case = Case::new("flat", HD, cfg.clone());
        case.pattern = "flat";
        case.frames = 1;
        let rb = render(&case)?;
        Some(mean_linear(&rb, &display_settings(cfg, cfg.machine.model())))
    };
    let Some(reference) = measure(&flat_mask_cfg(CrtMask::None)) else { return };
    let cfg = flat_mask_cfg(CrtMask::ApertureGrille);
    let h = letterbox_in(PxRect::full(HD.0, HD.1), &display_settings(&cfg, cfg.machine.model())).h as f32;
    let mut worst = (0.0f64, String::new());
    for mask in [CrtMask::ApertureGrille, CrtMask::SlotMask, CrtMask::ShadowMask] {
        let layouts: &[MaskLayout] =
            if mask == CrtMask::ApertureGrille { &[MaskLayout::Rgb, MaskLayout::Bgr, MaskLayout::Mono] } else { &[MaskLayout::Rgb] };
        for &layout in layouts {
            for p in 2..=8u32 {
                let mut cfg = flat_mask_cfg(mask);
                cfg.video.crt.mask_tvl = h / p as f32;
                cfg.video.crt.mask_layout = layout;
                assert_eq!(super::settings::mask_period(h as u32, cfg.video.crt.mask_tvl), p);
                let got = measure(&cfg).unwrap();
                for c in 0..3 {
                    let off = (got[c] / reference[c] - 1.0).abs();
                    let what = format!("{mask:?} {layout:?} p={p} channel {c}: {:.4} against {:.4}", got[c], reference[c]);
                    assert!(off < 0.02, "{what}");
                    if off > worst.0 {
                        worst = (off, what);
                    }
                }
            }
        }
    }
    eprintln!("mask flat field: worst {:.2} % ({})", worst.0 * 100.0, worst.1);
}

/// D4: the mask v2 with curvature at 1080p, 1440p and 4K (moiré shows here).
pub fn mask_cases() -> Vec<Case> {
    let mut cases = Vec::new();
    for (size, res) in [(HD, "1080p"), ((2560, 1440), "1440p"), (UHD, "4k")] {
        for id in ["aperture-tv", "family-rf", "portable-rf"] {
            let mut case = Case::new(format!("mask-{id}-{res}"), size, preset_cfg(id));
            case.frames = 7;
            cases.push(case);
        }
    }
    let mut cfg = preset_cfg("grille-monitor");
    cfg.video.crt.mask_layout = super::settings::MaskLayout::Mono;
    cfg.video.crt.mask_policy = super::settings::MaskPolicy::PreserveBrightness;
    let mut case = Case::new("mask-mono-keep-brightness-1440p", (2560, 1440), cfg);
    case.frames = 7;
    cases.push(case);
    cases
}

#[test]
fn golden_masks() {
    let failures = check(&mask_cases());
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// The light of each Spectrum line on the `lines` pattern (each line red,
/// green or blue in turn, so a channel holds every third line and the
/// lines' tails do not mix), for the middle half of the lines; and the
/// darkest row's share of the brightest (scanline depth).
fn line_light(rb: &Readback, ds: &DisplaySettings) -> (Vec<f64>, f64) {
    let pic = letterbox_in(PxRect::full(rb.width, rb.height), ds);
    let lines = ds.crop[3] as f64;
    let lp = pic.h as f64 / lines;
    let (x0, x1) = (pic.x.max(0) as u32 + pic.w / 4, pic.x.max(0) as u32 + 3 * pic.w / 4);
    let row = |y: u32, c: usize| -> f64 {
        let r = &rb.rgba[(y * rb.width * 4) as usize..];
        (x0..x1).map(|x| (r[(x * 4) as usize + c] as f64 / 255.0).powf(2.2)).sum::<f64>() / (x1 - x0) as f64
    };
    let first = (lines / 4.0) as usize;
    let energy = (first..first + lines as usize / 2)
        .map(|j| {
            let centre = pic.y as f64 + (j as f64 + 0.5) * lp;
            let (a, b) = ((centre - 1.5 * lp).floor() as u32, (centre + 1.5 * lp).ceil() as u32);
            (a..b).map(|y| row(y, j % 3)).sum::<f64>()
        })
        .collect();
    let mid = pic.y as u32 + pic.h / 2;
    let total: Vec<f64> = (mid..mid + 12).map(|y| (0..3).map(|c| row(y, c)).sum()).collect();
    let (lo, hi) = total.iter().fold((f64::MAX, 0f64), |(lo, hi), &v| (lo.min(v), hi.max(v)));
    (energy, lo / hi)
}

fn spread(v: &[f64]) -> f64 {
    let mean = v.iter().sum::<f64>() / v.len() as f64;
    (v.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / v.len() as f64).sqrt() / mean
}

/// D5: with the integrated beam every scanline carries the same light at
/// small, non-integer scales (1.62 and 1.89 output rows per line), where
/// the point-sampled beam misses part of the narrow Gaussian (a CPU model
/// of it gives 11 % and 4.5 %, which is why the older beam fades its
/// scanlines out below 2.5 rows per line), and the scanlines stay deep.
#[test]
fn even_scanlines_at_any_scale() {
    for size in [(854, 480), (1000, 560), HD] {
        let mut cfg = flat_mask_cfg(crate::config::CrtMask::None);
        cfg.video.crt.scanlines = 1.0;
        cfg.video.crt.even_scanlines = true;
        let mut case = Case::new("lines", size, cfg.clone());
        case.pattern = "lines";
        case.frames = 1;
        let Some(rb) = render(&case) else { return };
        let (energy, depth) = line_light(&rb, &display_settings(&cfg, cfg.machine.model()));
        let s = spread(&energy);
        eprintln!("scanlines at {size:?}: lines differ by {:.3} %, darkest row {:.2} of the brightest", s * 100.0, depth);
        assert!(s < 0.01, "integrated beam at {size:?}: lines differ by {:.3} %", s * 100.0);
        assert!(depth < 0.5, "scanlines still visible at {size:?}");
    }
}

/// D5: beam widths, the integrated beam, halation, spread glow and raster
/// bloom.
pub fn light_cases() -> Vec<Case> {
    use super::settings::GlowMode;
    let mut cfg = filter_cfg(Filter::Crt);
    let c = &mut cfg.video.crt;
    c.even_scanlines = true;
    c.beam_min = 0.12;
    c.beam_max = 0.34;
    c.halation = 0.25;
    c.halation_radius = 5.0;
    c.glow_mode = GlowMode::Spread;
    c.glow = 0.2;
    c.raster_bloom = 0.04;
    let mut cases = vec![Case::new("light-crt-1080p", HD, cfg.clone())];
    cfg.video.filter = Filter::Pal;
    cases.push(Case::new("light-pal-1440p", (2560, 1440), cfg));
    cases
}

#[test]
fn golden_light() {
    let failures = check(&light_cases());
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

fn smooth(p: &[f64], sigma: f64) -> Vec<f64> {
    let r = (3.0 * sigma) as i64;
    let k: Vec<f64> = (-r..=r).map(|i| (-0.5 * (i as f64 / sigma).powi(2)).exp()).collect();
    let sum: f64 = k.iter().sum();
    (0..p.len() as i64)
        .map(|i| (-r..=r).map(|j| p[(i + j).clamp(0, p.len() as i64 - 1) as usize] * k[(j + r) as usize]).sum::<f64>() / sum)
        .collect()
}

/// Bands on a flat field: the rows' light (middle columns) smoothed over
/// about 2 lines, against a much wider smoothing that keeps the slow
/// fall-off of curvature; the peak-to-peak of the ratio over the middle
/// of the picture.
fn banding(rb: &Readback, ds: &DisplaySettings) -> f64 {
    let pic = letterbox_in(PxRect::full(rb.width, rb.height), ds);
    let (x0, x1) = (pic.x.max(0) as u32 + pic.w * 47 / 100, pic.x.max(0) as u32 + pic.w * 53 / 100);
    let prof: Vec<f64> = (0..rb.height)
        .map(|y| {
            let r = &rb.rgba[(y * rb.width * 4) as usize..];
            (x0..x1).map(|x| (r[(x * 4 + 1) as usize] as f64 / 255.0).powf(2.2)).sum::<f64>() / (x1 - x0) as f64
        })
        .collect();
    let lp = pic.h as f64 / ds.crop[3] as f64;
    let (a, b) = (smooth(&prof, 2.0 * lp), smooth(&prof, 12.0 * lp));
    let rows = pic.y as usize + pic.h as usize / 5..pic.y as usize + pic.h as usize * 4 / 5;
    let res: Vec<f64> = rows.map(|y| a[y] / b[y] - 1.0).collect();
    res.iter().cloned().fold(f64::MIN, f64::max) - res.iter().cloned().fold(f64::MAX, f64::min)
}

/// D4: no moiré with curvature at 1080p, 1440p and 4K: each mask type's
/// slot or dot rows follow the raster, so nothing beats against the
/// scanlines (rows with their own period gave 1.7 % bands at 1440p).
#[test]
fn masks_make_no_moire() {
    use crate::config::CrtMask;
    let mut worst = (0.0f64, String::new());
    for size in [HD, (2560, 1440), UHD] {
        for mask in [CrtMask::ApertureGrille, CrtMask::SlotMask, CrtMask::ShadowMask] {
            let mut cfg = flat_mask_cfg(mask);
            let c = &mut cfg.video.crt;
            c.scanlines = 0.65;
            c.mask_strength = 0.35;
            c.mask_tvl = 350.0;
            c.curvature = 0.5;
            c.even_scanlines = true;
            let mut case = Case::new("flat", size, cfg.clone());
            case.pattern = "flat";
            case.frames = 1;
            let Some(rb) = render(&case) else { return };
            let b = banding(&rb, &display_settings(&cfg, cfg.machine.model()));
            let what = format!("{mask:?} at {size:?}: bands of {:.2} %", b * 100.0);
            assert!(b < 0.005, "{what}");
            if b > worst.0 {
                worst = (b, what);
            }
        }
    }
    eprintln!("moiré: worst {}", worst.1);
}

/// D6: shape, corners, overscan, convergence and room light.
pub fn geometry_cases() -> Vec<Case> {
    use super::settings::CurvatureShape;
    let mut cases = Vec::new();
    let mut cfg = filter_cfg(Filter::Crt);
    cfg.video.crt.curvature = 1.0;
    cfg.video.crt.curvature_shape = CurvatureShape::Cylindrical;
    cases.push(Case::new("geom-cylindrical-1080p", HD, cfg.clone()));
    cfg.video.crt.curvature_shape = CurvatureShape::Spherical;
    cfg.video.crt.corner_radius = 0.08;
    cfg.video.crt.overscan = 6.0;
    cases.push(Case::new("geom-spherical-overscan-1080p", HD, cfg.clone()));
    let mut cfg = filter_cfg(Filter::Crt);
    cfg.video.crt.convergence = 0.4;
    cfg.video.crt.misconvergence = 0.8;
    cfg.video.crt.ambient = 0.08;
    cfg.video.crt.curvature = 0.5;
    cases.push(Case::new("geom-convergence-ambient-1440p", (2560, 1440), cfg));
    cases
}

#[test]
fn golden_geometry() {
    let failures = check(&geometry_cases());
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// D6: a cylindrical tube is curved left to right only: the picture's
/// sides stay straight while its top bows; a spherical one bows both.
#[test]
fn cylindrical_tube_is_flat_top_to_bottom() {
    use super::settings::CurvatureShape;
    let lit = |rb: &Readback, x: u32, y: u32| rb.rgba[((y * rb.width + x) * 4 + 1) as usize] > 40;
    for shape in [CurvatureShape::Cylindrical, CurvatureShape::Spherical] {
        let mut cfg = flat_mask_cfg(crate::config::CrtMask::None);
        cfg.video.crt.curvature = 1.0;
        cfg.video.crt.curvature_shape = shape;
        let mut case = Case::new("flat", HD, cfg.clone());
        case.pattern = "flat";
        case.frames = 1;
        let Some(rb) = render(&case) else { return };
        let pic = letterbox_in(PxRect::full(rb.width, rb.height), &display_settings(&cfg, cfg.machine.model()));
        let left: Vec<u32> = [0.1, 0.5, 0.9]
            .map(|f| (pic.y as f64 + f * pic.h as f64) as u32)
            .iter()
            .map(|&y| (0..rb.width).find(|&x| lit(&rb, x, y)).unwrap())
            .collect();
        let top: Vec<u32> = [0.1, 0.5, 0.9]
            .map(|f| (pic.x as f64 + f * pic.w as f64) as u32)
            .iter()
            .map(|&x| (0..rb.height).find(|&y| lit(&rb, x, y)).unwrap())
            .collect();
        let side_bow = left.iter().max().unwrap() - left.iter().min().unwrap();
        let top_bow = top.iter().max().unwrap() - top.iter().min().unwrap();
        eprintln!("{shape:?}: side bows {side_bow} px, top bows {top_bow} px");
        assert!(top_bow >= 8, "{shape:?}: the top bows ({top:?})");
        match shape {
            CurvatureShape::Cylindrical => assert!(side_bow <= 1, "the sides stay straight ({left:?})"),
            CurvatureShape::Spherical => assert!(side_bow >= 8, "the sides bow ({left:?})"),
        }
    }
}

/// D8: phosphor persistence decays in real time, per channel: on the
/// `flash` pattern (a white box in frame 4 only), the box's light falls to
/// 10 % (green) over `persistence_ms`, also between emulated frames; red
/// glows longer and blue shorter. Off changes nothing.
#[test]
fn persistence_decays_in_real_time() {
    // Mean linear light per channel in the middle of the flash box, after
    // frames 0-5 (frame 5 at 80 ms + `first`) and then frame 5 again at
    // 80 ms + `then`.
    let run = |persistence: f32, first: f64, then: f64| -> Option<([f64; 3], [f64; 3])> {
        let mut cfg = flat_mask_cfg(crate::config::CrtMask::None);
        cfg.video.crt.persistence = persistence;
        cfg.video.crt.persistence_ms = 8.0;
        let ds = display_settings(&cfg, cfg.machine.model());
        let mut r = Renderer::new_offscreen(HD, "", true).ok()?;
        let pic = letterbox_in(PxRect::full(HD.0, HD.1), &ds);
        let mut out = Vec::new();
        for (f, t) in [(0, 0.0), (1, 0.02), (2, 0.04), (3, 0.06), (4, 0.08), (5, 0.08 + first), (5, 0.08 + then)] {
            let px = patterns::pattern("flash", f).unwrap();
            let readback = f == 5;
            let o = r
                .render(FrameInput {
                    framebuffer: &mut |sink| {
                        sink(&px, zx::SCREEN_WIDTH as u32, zx::SCREEN_HEIGHT as u32, f)
                    },
                    display: &ds,
                    area: None,
                    egui: None,
                    readback,
                    meta: FrameMeta { discontinuity: f == 0, time: Some(t), ..Default::default() },
                })
                .expect("render");
            if let Outcome::Presented(Some(rb)) = o {
                // The box is x 128-224, y 100-196 of the 352 x 296 frame.
                let (x0, x1) = (pic.x as f64 + pic.w as f64 * 150.0 / 352.0, pic.x as f64 + pic.w as f64 * 200.0 / 352.0);
                let (y0, y1) = (pic.y as f64 + pic.h as f64 * 120.0 / 296.0, pic.y as f64 + pic.h as f64 * 176.0 / 296.0);
                let mut sum = [0f64; 3];
                let mut n = 0.0;
                for y in y0 as u32..y1 as u32 {
                    for x in x0 as u32..x1 as u32 {
                        let i = ((y * rb.width + x) * 4) as usize;
                        for c in 0..3 {
                            sum[c] += (rb.rgba[i + c] as f64 / 255.0).powf(2.2);
                        }
                        n += 1.0;
                    }
                }
                out.push(sum.map(|s| s / n));
            }
        }
        Some((out[0], out[1]))
    };
    let Some((early, late)) = run(1.0, 0.0005, 0.0085) else { return };
    let ratio: Vec<f64> = (0..3).map(|c| late[c] / early[c]).collect();
    eprintln!("persistence: light after 0.5 ms {early:.4?}, after 8.5 ms {late:.4?}, ratio {ratio:.4?}");
    assert!((ratio[1] - 0.1).abs() < 0.01, "green falls to 10 % over persistence_ms: {:.4}", ratio[1]);
    assert!(ratio[0] > ratio[1] && ratio[1] > ratio[2], "red lasts longest, blue shortest: {ratio:?}");
    // A new frame 8 ms later decays the same as a repeated present.
    let (_, new_late) = run(1.0, 0.0085, 0.0085).unwrap();
    assert!((new_late[1] / late[1] - 1.0).abs() < 0.03, "{new_late:?} against {late:?}");
    // Off: the box is gone at once.
    let (off, _) = run(0.0, 0.0005, 0.0085).unwrap();
    assert!(off.iter().all(|&v| v < 1e-4), "no trail when off: {off:?}");
}

/// D8: the persistence trail on the flash pattern, part way through its
/// decay (a golden of the look, not of the timing).
pub fn persistence_cases() -> Vec<Case> {
    let mut cfg = filter_cfg(Filter::Crt);
    cfg.video.crt.persistence = 0.8;
    cfg.video.crt.persistence_ms = 30.0;
    let mut case = Case::new("persistence-flash-crt-1080p", HD, cfg);
    case.pattern = "flash";
    case.frames = 6;
    vec![case]
}

#[test]
fn golden_persistence() {
    let failures = check(&persistence_cases());
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// D7: renders frames `0..=max(frames)` of `pattern` and reads back the
/// listed ones, with the parameters of the last.
fn render_frames(
    cfg: &Config,
    size: (u32, u32),
    pattern: &str,
    frames: &[u64],
) -> Option<(Vec<Readback>, display::TvParams)> {
    let ds = display_settings(cfg, cfg.machine.model());
    let mut r = Renderer::new_offscreen(size, "", true).ok()?;
    let mut out = Vec::new();
    for f in 0..=*frames.iter().max().unwrap() {
        let px = patterns::pattern(pattern, f).expect("pattern");
        let o = r
            .render(FrameInput {
                framebuffer: &mut |sink| {
                    sink(&px, zx::SCREEN_WIDTH as u32, zx::SCREEN_HEIGHT as u32, f)
                },
                display: &ds,
                area: None,
                egui: None,
                readback: frames.contains(&f),
                meta: FrameMeta { discontinuity: f == 0, time: Some(f as f64 * 0.02), ..Default::default() },
            })
            .expect("render");
        if let Outcome::Presented(Some(rb)) = o {
            out.push(rb);
        }
    }
    Some((out, r.last_tv_params()?))
}

/// The PAL TV filter with the modelled subcarrier on `model`, through a
/// tube that shows the decoded signal unchanged (no scanlines, mask, glow
/// or curvature; square pixels; gamma 2.2 in and out).
fn composite_cfg(model: &str) -> Config {
    let mut cfg = filter_cfg(Filter::Pal);
    cfg.machine.model = model.into();
    cfg.video.aspect = crate::config::Aspect::Square;
    cfg.video.border = crate::config::Border::Full;
    let c = &mut cfg.video.crt;
    c.scanlines = 0.0;
    c.glow = 0.0;
    c.curvature = 0.0;
    c.vignette = 0.0;
    c.mask = crate::config::CrtMask::None;
    cfg.video.pal.colour_bleed = 1.0;
    cfg.video.pal.rf = 0.0;
    cfg.video.signal.subcarrier = true;
    cfg.video.signal.crt_gamma = 2.2;
    cfg
}

/// Mean and largest channel difference (0-255) of two readbacks.
fn frame_difference(a: &Readback, b: &Readback) -> (f64, u8) {
    let mut max = 0u8;
    let mut sum = 0u64;
    for (x, y) in a.rgba.iter().zip(&b.rgba) {
        let d = x.abs_diff(*y);
        max = max.max(d);
        sum += d as u64;
    }
    (sum as f64 / a.rgba.len() as f64, max)
}

/// Mean colourfulness (largest minus smallest channel, 0-1) of a box of
/// the picture given in Spectrum pixels.
fn chroma_in(rb: &Readback, cfg: &Config, x: (f64, f64), y: (f64, f64)) -> f64 {
    let ds = display_settings(cfg, cfg.machine.model());
    let pic = letterbox_in(PxRect::full(rb.width, rb.height), &ds);
    let px = |fx: f64| (pic.x as f64 + pic.w as f64 * fx / 352.0) as u32;
    let py = |fy: f64| (pic.y as f64 + pic.h as f64 * fy / 296.0) as u32;
    let (mut sum, mut n) = (0.0, 0.0);
    for yy in py(y.0)..py(y.1) {
        for xx in px(x.0)..px(x.1) {
            let i = ((yy * rb.width + xx) * 4) as usize;
            let c = &rb.rgba[i..i + 3];
            sum += (*c.iter().max().unwrap() as f64 - *c.iter().min().unwrap() as f64) / 255.0;
            n += 1.0;
        }
    }
    sum / n
}

/// D7: the 128K's single crystal holds the cross-colour pattern still; the
/// 48K's two crystals make it crawl at `crawl_step` cycles a frame.
#[test]
fn the_128k_pattern_stands_still_and_the_48k_crawls() {
    let size = (704, 592);
    let Some((f, _)) = render_frames(&composite_cfg("128k"), size, "dither", &[2, 3]) else { return };
    let (mean, max) = frame_difference(&f[0], &f[1]);
    assert_eq!(max, 0, "128K: frames 2 and 3 differ (mean {mean})");

    let cfg = composite_cfg("48k");
    assert_eq!(cfg.video.signal.crawl_step, 0.48);
    let (f, _) = render_frames(&cfg, size, "dither", &[2, 3, 52]).unwrap();
    let (next, _) = frame_difference(&f[0], &f[1]);
    let (after50, max50) = frame_difference(&f[0], &f[2]);
    eprintln!("48K: frame 2 against 3 {next:.3}, against 52 {after50:.4} (max {max50})");
    assert!(next > 1.0, "48K: the pattern moves from frame to frame: {next}");
    assert!(max50 <= 1, "48K: 50 frames of 0.48 cycles are whole cycles: {after50} {max50}");
    // With flicker blending (every preset) the 25 Hz colour flicker is
    // averaged as the eye does (colour only: the eye follows brightness at
    // 25 Hz); the slow crawl stays.
    let colour_flicker = |a: &Readback, b: &Readback| -> f64 {
        let chroma = |p: &[u8]| {
            let y = 0.299 * p[0] as f64 + 0.587 * p[1] as f64 + 0.114 * p[2] as f64;
            [p[0] as f64 - y, p[1] as f64 - y, p[2] as f64 - y]
        };
        let mut sum = 0.0;
        for (pa, pb) in a.rgba.chunks_exact(4).zip(b.rgba.chunks_exact(4)) {
            let (ca, cb) = (chroma(pa), chroma(pb));
            sum += (0..3).map(|k| (ca[k] - cb[k]).abs()).sum::<f64>() / 3.0;
        }
        sum / (a.rgba.len() / 4) as f64
    };
    let raw = colour_flicker(&f[0], &f[1]);
    let mut blended = cfg.clone();
    blended.video.motion.flicker_blend = super::settings::FlickerBlend::Auto;
    let (f, _) = render_frames(&blended, size, "dither", &[2, 3]).unwrap();
    let seen = colour_flicker(&f[0], &f[1]);
    let checker = chroma_in(&f[0], &blended, (16.0, 120.0), (8.0, 40.0));
    eprintln!("48K colour flicker frame 2 against 3: {raw:.3} shown as made, {seen:.3} blended (colour {checker:.3})");
    assert!(seen < raw / 4.0, "{seen} against {raw}");

    // A quarter cycle a frame: back after 4 frames, inverted after 2.
    let mut cfg = composite_cfg("48k");
    cfg.video.signal.crawl_step = 0.25;
    let (f, _) = render_frames(&cfg, size, "dither", &[2, 4, 6]).unwrap();
    let (two, _) = frame_difference(&f[0], &f[1]);
    let (four, max4) = frame_difference(&f[0], &f[2]);
    eprintln!("48K at 0.25: frame 2 against 4 {two:.3}, against 6 {four:.4}");
    assert!(two > 1.0 && max4 <= 1, "{two} {four} {max4}");
}

/// D7: a one-pixel checkerboard decodes with false colour through
/// composite (its luma sits in the colour band), not through RGB, and not
/// with the older bleed model; plain areas stay plain.
#[test]
fn dither_shows_cross_colour_only_on_composite() {
    let size = (1408, 1184);
    // Band 0 of `dither`: white and black; the checkerboard is x < 140,
    // a plain white field x 282-316.
    let checker = ((16.0, 120.0), (8.0, 40.0));
    let plain = ((288.0, 312.0), (8.0, 40.0));
    let composite = composite_cfg("48k");
    let Some((f, _)) = render_frames(&composite, size, "dither", &[2]) else { return };
    let comp = chroma_in(&f[0], &composite, checker.0, checker.1);
    let comp_plain = chroma_in(&f[0], &composite, plain.0, plain.1);
    let mut rgb = composite_cfg("48k");
    rgb.video.filter = Filter::Crt;
    let (f, _) = render_frames(&rgb, size, "dither", &[2]).unwrap();
    let rgb_c = chroma_in(&f[0], &rgb, checker.0, checker.1);
    let mut older = composite_cfg("48k");
    older.video.signal.subcarrier = false;
    let (f, _) = render_frames(&older, size, "dither", &[2]).unwrap();
    let older_c = chroma_in(&f[0], &older, checker.0, checker.1);
    eprintln!("cross-colour: composite {comp:.4} (plain {comp_plain:.4}), RGB {rgb_c:.4}, older PAL {older_c:.4}");
    assert!(comp > 0.10, "composite shows cross-colour on the checkerboard: {comp}");
    assert!(comp_plain < 0.02, "a plain field stays plain: {comp_plain}");
    assert!(rgb_c < 0.01 && older_c < 0.02, "RGB {rgb_c}, older PAL {older_c}");
}

/// D7: the CPU reference of the encoder and decoder (`composite.rs`) gives
/// what the shaders give, within 2/255 on every sample of the lines
/// checked, for the 48K (notch, comb, faults, aerial) and the 128K.
#[test]
fn cpu_reference_matches_the_shader() {
    use super::composite::reference::Input;
    use super::settings::Decoder;
    // 8 output pixels per decoded sample row, one per `vis` sample.
    let size = (2816, 2368);
    let mut cases = Vec::new();
    let mut a = composite_cfg("48k");
    let s = &mut a.video.signal;
    (s.luma_mhz, s.sharpness, s.jail_bars, s.uv_bias) = (3.0, 0.2, 0.15, 0.5);
    (s.noise, s.ghost, s.ghost_px, s.hum) = (0.0, 0.1, 5.0, 0.05);
    a.video.pal.rf = 0.3;
    cases.push(("48K notch, faults, ghost, hum", a, 5));
    let mut b = composite_cfg("48k");
    let s = &mut b.video.signal;
    (s.decoder, s.delay_line, s.normal_level) = (Decoder::Comb, false, 0.8);
    b.video.pal.colour_bleed = 1.4;
    cases.push(("48K comb, PAL-S, levels", b, 3));
    let mut c = composite_cfg("128k");
    c.video.pal.rf = 0.5;
    c.video.signal.saturation = 1.1;
    cases.push(("128K aerial (snow)", c, 4));
    for (name, cfg, frame) in cases {
        let Some((f, p)) = render_frames(&cfg, size, "bars", &[frame]) else { return };
        let rb = &f[0];
        let px = patterns::pattern("bars", frame).unwrap();
        let input = Input {
            px: &px,
            w: zx::SCREEN_WIDTH,
            h: zx::SCREEN_HEIGHT,
            p: super::composite::Params { comp: p.comp, dec: p.dec, rf: p.rf, lev: p.lev, ker: p.ker, taps: p.taps },
            bleed: p.path[2] as f64,
            frame: p.path[1] as u32,
            ctl: p.ctl.map(|v| v as f64),
        };
        let (mut worst, mut sum, mut n) = (0.0f64, 0.0, 0.0);
        for row in [3i64, 40, 100, 150, 151, 200, 260, 295] {
            let line = input.finish(row);
            let y = (row as u32 * 8 + 4) as usize;
            for (x, c) in line.iter().enumerate() {
                let i = (y * rb.width as usize + x) * 4;
                for k in 0..3 {
                    // Gamma 2.2 in the tube and out: the tube shows c.
                    let want = c[k].powf(1.0 / 2.2) * 255.0;
                    let d = (rb.rgba[i + k] as f64 - want).abs();
                    worst = worst.max(d);
                    sum += d;
                    n += 1.0;
                }
            }
        }
        eprintln!("{name}: largest difference {worst:.2}/255, mean {:.3}", sum / n);
        assert!(worst <= 2.0 && sum / n < 0.3, "{name}: {worst} {}", sum / n);
    }
}

/// D7: the modelled PAL signal's look.
pub fn pal2_cases() -> Vec<Case> {
    let mut cases = Vec::new();
    let mut cfg = filter_cfg(Filter::Pal);
    cfg.video.signal.subcarrier = true;
    let mut case = Case::new("pal2-48k-dither-1080p", HD, cfg.clone());
    case.pattern = "dither";
    cases.push(case);
    let mut c128 = cfg.clone();
    c128.machine.model = "128k".into();
    cases.push(Case::new("pal2-128k-bars-1080p", HD, c128));
    let mut rf = cfg;
    rf.video.signal.decoder = super::settings::Decoder::Comb;
    rf.video.pal.rf = 0.5;
    rf.video.signal.jail_bars = 0.15;
    cases.push(Case::new("pal2-48k-comb-aerial-1080p", HD, rf));
    cases
}

#[test]
fn golden_pal2() {
    let failures = check(&pal2_cases());
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Room light is added in display space: a black screen shows `ambient`
/// of white. The TV presets stay below about 4 % grey, the
/// aperture-grille and pro presets below 2 %, Clean and Upscaler black.
#[test]
fn room_light_sets_the_black_level() {
    for id in super::presets::IDS {
        let mut cfg = legacy_cfg();
        super::presets::find(id).unwrap().apply(&mut cfg.video);
        // `flash` is black until frame 4.
        let Some((f, _)) = render_frames(&cfg, HD, "flash", &[2]) else { return };
        let rb = &f[0];
        let (mut sum, mut n) = (0.0, 0.0);
        for y in (rb.height / 3..rb.height * 2 / 3).step_by(3) {
            for x in (rb.width / 3..rb.width * 2 / 3).step_by(3) {
                let i = ((y * rb.width + x) * 4) as usize;
                sum += rb.rgba[i..i + 3].iter().map(|&v| v as f64).sum::<f64>() / 3.0;
                n += 1.0;
            }
        }
        let black = sum / n / 255.0;
        let limit = match id {
            "clean" | "upscaler" => 0.0,
            "aperture-tv" | "grille-monitor" | "pro-monitor" => 0.021,
            _ => 0.042,
        };
        eprintln!("{id}: black shows {:.1} % of white ({:.1}/255)", black * 100.0, black * 255.0);
        assert!(black <= limit + 0.5 / 255.0, "{id}: black {black:.4} > {limit}");
    }
}

/// Blue ink on black paper through composite and the aerial: a large blue
/// area decodes to the PAL luma of Spectrum blue (0.114 of its level) and
/// keeps its colour; strokes two pixels wide keep most of that luma (the
/// colour, a 1.3 MHz signal, spreads and dims, as on a real TV).
#[test]
fn blue_ink_keeps_its_pal_luma() {
    let size = (1408, 1184);
    for (tag, rf) in [("composite", 0.0), ("aerial", 0.25)] {
        let mut cfg = composite_cfg("48k");
        cfg.video.pal.colour_bleed = 1.1;
        cfg.video.pal.rf = rf;
        let s = &mut cfg.video.signal;
        (s.luma_mhz, s.normal_level, s.sharpness) = (3.0, 0.84, 0.1);
        let Some((f, _)) = render_frames(&cfg, size, "ink", &[2]) else { return };
        let rb = &f[0];
        let ds = display_settings(&cfg, cfg.machine.model());
        let pic = letterbox_in(PxRect::full(rb.width, rb.height), &ds);
        let at = |sx: f64, sy: f64| -> [f64; 3] {
            let x = (pic.x as f64 + pic.w as f64 * sx / 352.0) as u32;
            let y = (pic.y as f64 + pic.h as f64 * sy / 296.0) as u32;
            let i = ((y * rb.width + x) * 4) as usize;
            [0, 1, 2].map(|k| rb.rgba[i + k] as f64 / 255.0)
        };
        let luma = |c: [f64; 3]| 0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2];
        // The square's middle, averaged over a few lines (snow).
        let mut sq = [0.0; 3];
        for dy in 0..8 {
            let c = at(112.5, 92.5 + dy as f64);
            for k in 0..3 {
                sq[k] += c[k] / 8.0;
            }
        }
        let want = 0.114 * 0.84;
        let y_sq = luma(sq);
        // The strokes: the peak luma across the 2-pixel and 1-pixel ones.
        let peak = |x0: f64| (0..24).map(|k| luma(at(x0 + k as f64 * 0.25, 96.5))).fold(0.0, f64::max);
        let (two, one) = (peak(205.0), peak(197.0));
        eprintln!(
            "{tag}: blue square {sq:.3?} luma {y_sq:.4} (PAL Y {want:.4}); 2-px strokes {:.0} %, 1-px {:.0} % of it",
            100.0 * two / y_sq,
            100.0 * one / y_sq
        );
        assert!((y_sq / want - 1.0).abs() < 0.08, "{tag}: luma {y_sq} against {want}");
        assert!(sq[2] > 0.75 && sq[0] < 0.05 && sq[1] < 0.05, "{tag}: the square stays blue: {sq:?}");
        assert!(two > 0.7 * y_sq, "{tag}: 2-pixel strokes keep their luma: {two} against {y_sq}");
    }
}
