//! Images: PNG output (indexed when the picture has 256 colours or fewer,
//! as Spectrum screens do, so the sweep's thousands of screenshots stay
//! small), nearest-neighbour thumbnails and text in the Spectrum ROM font
//! (no font dependency).

use std::collections::HashMap;
use std::io::Write;

/// The 48K ROM: its character set draws the sheets' text and reads the
/// screen (`ocr`); its routines identify the 48 BASIC ROM (`run`).
pub static ROM_48: &[u8] = include_bytes!("../../../roms/48.rom");

fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for &b in data {
        c ^= b as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
        }
    }
    !c
}

/// An RGB image (0x00RRGGBB pixels).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u32>,
}

impl Image {
    pub fn new(w: usize, h: usize, fill: u32) -> Image {
        Image { w, h, px: vec![fill; w * h] }
    }

    /// A machine framebuffer (ARGB) as an image.
    pub fn from_frame(fb: &[u32], w: usize, h: usize) -> Image {
        Image { w, h, px: fb.iter().map(|p| p & 0xFF_FFFF).collect() }
    }

    /// Downscale to `w` x `h` by picking pixels (keeps the palette).
    pub fn resize_nearest(&self, w: usize, h: usize) -> Image {
        let mut out = Image::new(w, h, 0);
        for y in 0..h {
            let sy = y * self.h / h;
            for x in 0..w {
                out.px[y * w + x] = self.px[sy * self.w + x * self.w / w];
            }
        }
        out
    }

    pub fn blit(&mut self, src: &Image, x0: usize, y0: usize) {
        for y in 0..src.h.min(self.h.saturating_sub(y0)) {
            for x in 0..src.w.min(self.w.saturating_sub(x0)) {
                self.px[(y0 + y) * self.w + x0 + x] = src.px[y * src.w + x];
            }
        }
    }

    pub fn fill_rect(&mut self, x0: usize, y0: usize, w: usize, h: usize, c: u32) {
        for y in y0..(y0 + h).min(self.h) {
            for x in x0..(x0 + w).min(self.w) {
                self.px[y * self.w + x] = c;
            }
        }
    }

    /// A one-pixel rectangle outline.
    pub fn frame_rect(&mut self, x0: usize, y0: usize, w: usize, h: usize, c: u32) {
        self.fill_rect(x0, y0, w, 1, c);
        self.fill_rect(x0, y0 + h.saturating_sub(1), w, 1, c);
        self.fill_rect(x0, y0, 1, h, c);
        self.fill_rect(x0 + w.saturating_sub(1), y0, 1, h, c);
    }

    /// Text in the ROM font, 8x8 per character (ASCII 32-127; others
    /// as '?'), scaled by `scale`.
    pub fn text_scaled(&mut self, x0: usize, y0: usize, s: &str, fg: u32, scale: usize) {
        let font = &ROM_48[0x3D00..0x4000];
        for (i, ch) in s.chars().enumerate() {
            let c = ch as u32;
            let c = if (32..128).contains(&c) { c - 32 } else { '?' as u32 - 32 } as usize;
            for row in 0..8 {
                let bits = font[c * 8 + row];
                for col in 0..8 {
                    if bits & (0x80 >> col) != 0 {
                        let (x, y) = (x0 + (i * 8 + col) * scale, y0 + row * scale);
                        self.fill_rect(x, y, scale, scale, fg);
                    }
                }
            }
        }
    }

    pub fn text(&mut self, x0: usize, y0: usize, s: &str, fg: u32) {
        self.text_scaled(x0, y0, s, fg, 1);
    }

    /// The PNG file: 8-bit indexed with up to 256 colours, else 8-bit RGB.
    pub fn png(&self) -> Vec<u8> {
        let mut palette: HashMap<u32, u8> = HashMap::new();
        let mut order: Vec<u32> = Vec::new();
        for &p in &self.px {
            if !palette.contains_key(&p) {
                if order.len() == 256 {
                    order.clear();
                    break;
                }
                palette.insert(p, order.len() as u8);
                order.push(p);
            }
        }
        let indexed = !order.is_empty();
        let bpp = if indexed { 1 } else { 3 };
        let mut raw = Vec::with_capacity(self.h * (self.w * bpp + 1));
        for y in 0..self.h {
            raw.push(0);
            for &p in &self.px[y * self.w..(y + 1) * self.w] {
                if indexed {
                    raw.push(palette[&p]);
                } else {
                    raw.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, p as u8]);
                }
            }
        }
        let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
        let chunk = |out: &mut Vec<u8>, tag: &[u8], data: &[u8]| {
            out.extend_from_slice(&(data.len() as u32).to_be_bytes());
            let mut c = tag.to_vec();
            c.extend_from_slice(data);
            out.extend_from_slice(&c);
            out.extend_from_slice(&crc32(&c).to_be_bytes());
        };
        let mut ihdr = Vec::new();
        ihdr.extend_from_slice(&(self.w as u32).to_be_bytes());
        ihdr.extend_from_slice(&(self.h as u32).to_be_bytes());
        ihdr.extend_from_slice(&[8, if indexed { 3 } else { 2 }, 0, 0, 0]);
        chunk(&mut out, b"IHDR", &ihdr);
        if indexed {
            let plte: Vec<u8> = order.iter().flat_map(|&p| [(p >> 16) as u8, (p >> 8) as u8, p as u8]).collect();
            chunk(&mut out, b"PLTE", &plte);
        }
        chunk(&mut out, b"IDAT", &miniz_oxide::deflate::compress_to_vec_zlib(&raw, 9));
        chunk(&mut out, b"IEND", &[]);
        out
    }

    pub fn save_png(&self, path: &std::path::Path) -> std::io::Result<()> {
        std::fs::File::create(path)?.write_all(&self.png())
    }

    /// Reads back the PNGs `png` writes (8-bit indexed or RGB, filter 0
    /// rows); None for anything else.
    pub fn load_png(path: &std::path::Path) -> Option<Image> {
        let d = std::fs::read(path).ok()?;
        if !d.starts_with(b"\x89PNG\r\n\x1a\n") {
            return None;
        }
        let (mut w, mut h, mut kind) = (0usize, 0usize, 0u8);
        let mut plte: Vec<u32> = Vec::new();
        let mut idat = Vec::new();
        let mut i = 8;
        while i + 8 <= d.len() {
            let len = u32::from_be_bytes(d[i..i + 4].try_into().ok()?) as usize;
            let tag = &d[i + 4..i + 8];
            let body = d.get(i + 8..i + 8 + len)?;
            match tag {
                b"IHDR" => {
                    w = u32::from_be_bytes(body[0..4].try_into().ok()?) as usize;
                    h = u32::from_be_bytes(body[4..8].try_into().ok()?) as usize;
                    kind = body[9];
                    if body[8] != 8 || (kind != 2 && kind != 3) {
                        return None;
                    }
                }
                b"PLTE" => plte = body.chunks(3).map(|c| (c[0] as u32) << 16 | (c[1] as u32) << 8 | c[2] as u32).collect(),
                b"IDAT" => idat.extend_from_slice(body),
                _ => {}
            }
            i += 12 + len;
        }
        let raw = miniz_oxide::inflate::decompress_to_vec_zlib(&idat).ok()?;
        let bpp = if kind == 3 { 1 } else { 3 };
        let mut img = Image::new(w, h, 0);
        for y in 0..h {
            let row = raw.get(y * (w * bpp + 1)..(y + 1) * (w * bpp + 1))?;
            if row[0] != 0 {
                return None;
            }
            for x in 0..w {
                img.px[y * w + x] = if kind == 3 {
                    *plte.get(row[1 + x] as usize)?
                } else {
                    let p = &row[1 + x * 3..4 + x * 3];
                    (p[0] as u32) << 16 | (p[1] as u32) << 8 | p[2] as u32
                };
            }
        }
        Some(img)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn png_round_trip_indexed_and_rgb() {
        let dir = std::env::temp_dir().join(format!("zx-sweep-png-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut a = Image::new(37, 11, 0x0000CD);
        a.text(1, 1, "Hi!", 0xFFFFFF);
        let p = dir.join("a.png");
        a.save_png(&p).unwrap();
        assert_eq!(Image::load_png(&p).unwrap(), a);
        // More than 256 colours: RGB.
        let mut b = Image::new(20, 20, 0);
        for (i, px) in b.px.iter_mut().enumerate() {
            *px = ((i as u32) * 0x010203) & 0xFF_FFFF;
        }
        b.save_png(&p).unwrap();
        assert_eq!(Image::load_png(&p).unwrap(), b);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
