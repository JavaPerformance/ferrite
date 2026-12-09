//! PNG output for screenshots and the test mode.

use std::path::{Path, PathBuf};

pub fn write_png(path: &Path, width: u32, height: u32, rgba: &[u8]) -> Result<(), String> {
    let file = std::fs::File::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), width, height);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut w = enc.write_header().map_err(|e| e.to_string())?;
    w.write_image_data(rgba).map_err(|e| e.to_string())?;
    w.finish().map_err(|e| e.to_string())
}

/// Encode only the Studio's composited window, in memory, for this request.
pub fn studio_png(frame: Option<&crate::video::Readback>) -> Result<Vec<u8>, String> {
    let frame = frame.ok_or("This renderer could not read back the Studio window.")?;
    let (w, h) = (frame.width as usize, frame.height as usize);
    if w == 0 || h == 0 || w.checked_mul(h).and_then(|n| n.checked_mul(4)) != Some(frame.rgba.len()) {
        return Err("The Studio renderer returned an incomplete window image.".into());
    }
    const LIMIT: usize = 5 * 1024 * 1024 / 2;
    // Prefer readable text. Only a noisy, poorly compressible window needs
    // the second size, whose uncompressed RGB fits within the byte limit.
    for longest in [1600, 800] {
        let span = w.max(h);
        let scale = |v: usize| ((v as u64 * longest.min(span) as u64 / span as u64) as usize).max(1);
        let (out_w, out_h) = (scale(w), scale(h));
        let mut rgb = Vec::with_capacity(out_w * out_h * 3);
        if (w, h) == (out_w, out_h) {
            for p in frame.rgba.chunks_exact(4) {
                rgb.extend_from_slice(&p[..3]);
            }
        } else {
            // Average each source region so narrow text strokes remain visible.
            let columns: Vec<_> = (0..out_w).map(|x| x * w / out_w..(x + 1) * w / out_w).collect();
            for y in 0..out_h {
                let rows = y * h / out_h..(y + 1) * h / out_h;
                for col in &columns {
                    let mut sum = [0u64; 3];
                    for sy in rows.clone() {
                        let start = (sy * w + col.start) * 4;
                        for px in frame.rgba[start..start + col.len() * 4].chunks_exact(4) {
                            for k in 0..3 {
                                sum[k] += u64::from(px[k]);
                            }
                        }
                    }
                    let count = (rows.len() * col.len()) as u64;
                    rgb.extend(sum.map(|v| ((v + count / 2) / count) as u8));
                }
            }
        }
        let mut bytes = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut bytes, out_w as u32, out_h as u32);
            enc.set_color(png::ColorType::Rgb);
            enc.set_depth(png::BitDepth::Eight);
            enc.set_compression(png::Compression::Fast);
            let mut writer = enc.write_header().map_err(|e| e.to_string())?;
            writer.write_image_data(&rgb).map_err(|e| e.to_string())?;
            writer.finish().map_err(|e| e.to_string())?;
        }
        if bytes.len() <= LIMIT {
            return Ok(bytes);
        }
    }
    Err("The Studio window image exceeds the attachment limit.".into())
}

/// The visible part (`crop` = x, y, w, h, in framebuffer pixels) of a
/// 0xFFRRGGBB framebuffer `fb_w` pixels wide, as RGBA.
pub fn framebuffer_rgba(px: &[u32], fb_w: u32, crop: [u32; 4]) -> (u32, u32, Vec<u8>) {
    let [cx, cy, cw, ch] = crop;
    let mut out = Vec::with_capacity((cw * ch * 4) as usize);
    for y in cy..cy + ch {
        let row = &px[(y * fb_w) as usize..][..fb_w as usize];
        for &p in &row[cx as usize..(cx + cw) as usize] {
            out.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, p as u8, 0xFF]);
        }
    }
    (cw, ch, out)
}

/// A 352x296 test pattern (0xFFRRGGBB): the eight Spectrum colours as
/// vertical bars at the top, a one-pixel checkerboard and one-pixel lines in
/// the middle, bright colour bars at the bottom.
pub fn test_pattern() -> Vec<u32> {
    let (w, h) = (zx::SCREEN_WIDTH, zx::SCREEN_HEIGHT);
    let normal = [0x000000, 0x0000D7, 0xD70000, 0xD700D7, 0x00D700, 0x00D7D7, 0xD7D700, 0xD7D7D7];
    let bright = [0x000000, 0x0000FF, 0xFF0000, 0xFF00FF, 0x00FF00, 0x00FFFF, 0xFFFF00, 0xFFFFFF];
    let mut px = vec![0u32; w * h];
    for y in 0..h {
        for x in 0..w {
            let c = if y < 128 {
                normal[x * 8 / w]
            } else if y < 200 {
                if x < w / 2 {
                    if (x + y) % 2 == 0 { 0xFFFFFF } else { 0x000000 }
                } else if y % 2 == 0 {
                    0x00D7D7
                } else {
                    0xD700D7
                }
            } else if y < 216 {
                // A dark band.
                0x202020
            } else {
                bright[x * 8 / w]
            };
            px[y * w + x] = 0xFF00_0000 | c;
        }
    }
    px
}

/// `<pictures dir>/ferrite-YYYYMMDD-HHMMSS.png` (UTC), not overwriting.
pub fn new_path() -> PathBuf {
    let dir = directories::UserDirs::new()
        .and_then(|u| u.picture_dir().map(Path::to_path_buf))
        .filter(|d| d.is_dir())
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("."));
    let stem = format!("ferrite-{}", timestamp());
    let mut path = dir.join(format!("{stem}.png"));
    let mut n = 1;
    while path.exists() {
        path = dir.join(format!("{stem}-{n}.png"));
        n += 1;
    }
    path
}

fn timestamp() -> String {
    let secs =
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // Civil date from days since 1970-01-01 (H. Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}{m:02}{d:02}-{:02}{:02}{:02}", rem / 3600, rem % 3600 / 60, rem % 60)
}

#[cfg(test)]
mod tests {
    #[test]
    fn studio_capture_scales_composited_rgb_and_rejects_incomplete_frames() {
        use crate::video::Readback;
        let rgba = [250, 0, 90, 255, 0, 100, 10, 255].repeat(1600);
        let mut rb = Readback { width: 3200, height: 1, rgba };
        let png = super::studio_png(Some(&rb)).unwrap();
        let image = zx_gfx::Image::decode_png(&png).unwrap();
        assert_eq!((image.width, image.height), (1600, 1));
        assert_eq!(image.get(850, 0), [125, 50, 50, 255]);
        rb.rgba.pop();
        assert!(super::studio_png(Some(&rb)).is_err());
        assert!(super::studio_png(None).is_err());
    }

    #[test]
    fn crop_rgba() {
        let mut px = vec![0xFF00_0000u32; zx::SCREEN_WIDTH * zx::SCREEN_HEIGHT];
        px[zx::PAPER_Y * zx::SCREEN_WIDTH + zx::PAPER_X] = 0xFF11_2233;
        let (w, h, rgba) =
            super::framebuffer_rgba(&px, zx::SCREEN_WIDTH as u32, [zx::PAPER_X as u32, zx::PAPER_Y as u32, 256, 192]);
        assert_eq!((w, h), (256, 192));
        assert_eq!(&rgba[..4], &[0x11, 0x22, 0x33, 0xFF]);
    }
}
