//! PNG output, thumbnails and contact sheets (titles drawn with the
//! Spectrum ROM font, so there is no font dependency).

use std::io::Write;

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
#[derive(Clone)]
pub struct Image {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u32>,
}

impl Image {
    pub fn new(w: usize, h: usize, fill: u32) -> Image {
        Image { w, h, px: vec![fill; w * h] }
    }

    pub fn from_frame(fb: &[u32], w: usize, h: usize) -> Image {
        Image { w, h, px: fb.iter().map(|p| p & 0xFF_FFFF).collect() }
    }

    /// Downscale by an integer factor (box filter); a Timex hi-res frame
    /// (704 wide) is first halved horizontally by the caller's factor pair.
    pub fn shrink(&self, fx: usize, fy: usize) -> Image {
        let (w, h) = (self.w / fx, self.h / fy);
        let mut out = Image::new(w, h, 0);
        for y in 0..h {
            for x in 0..w {
                let (mut r, mut g, mut b) = (0u32, 0u32, 0u32);
                for dy in 0..fy {
                    for dx in 0..fx {
                        let p = self.px[(y * fy + dy) * self.w + x * fx + dx];
                        r += (p >> 16) & 0xFF;
                        g += (p >> 8) & 0xFF;
                        b += p & 0xFF;
                    }
                }
                let n = (fx * fy) as u32;
                out.px[y * w + x] = (r / n) << 16 | (g / n) << 8 | (b / n);
            }
        }
        out
    }

    pub fn blit(&mut self, src: &Image, x0: usize, y0: usize) {
        for y in 0..src.h {
            if y0 + y >= self.h {
                break;
            }
            for x in 0..src.w {
                if x0 + x >= self.w {
                    break;
                }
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

    /// Text in the ROM font, 8x8 per character (ASCII 32-127).
    pub fn text(&mut self, x0: usize, y0: usize, s: &str, fg: u32) {
        let font = &ROM_48[0x3D00..0x4000];
        for (i, ch) in s.chars().enumerate() {
            let c = ch as u32;
            let c = if (32..128).contains(&c) { c - 32 } else { '?' as u32 - 32 } as usize;
            for row in 0..8 {
                let bits = font[c * 8 + row];
                for col in 0..8 {
                    if bits & (0x80 >> col) != 0 {
                        let (x, y) = (x0 + i * 8 + col, y0 + row);
                        if x < self.w && y < self.h {
                            self.px[y * self.w + x] = fg;
                        }
                    }
                }
            }
        }
    }

    pub fn save_png(&self, path: &std::path::Path) -> std::io::Result<()> {
        let mut raw = Vec::with_capacity(self.h * (self.w * 3 + 1));
        for y in 0..self.h {
            raw.push(0);
            for &p in &self.px[y * self.w..(y + 1) * self.w] {
                raw.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, p as u8]);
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
        ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
        chunk(&mut out, b"IHDR", &ihdr);
        chunk(&mut out, b"IDAT", &miniz_oxide::deflate::compress_to_vec_zlib(&raw, 6));
        chunk(&mut out, b"IEND", &[]);
        std::fs::File::create(path)?.write_all(&out)
    }

    /// Minimal PNG reader for the files `save_png` writes (8-bit RGB,
    /// filter 0 rows); None for anything else.
    pub fn load_png(path: &std::path::Path) -> Option<Image> {
        let d = std::fs::read(path).ok()?;
        if !d.starts_with(b"\x89PNG\r\n\x1a\n") {
            return None;
        }
        let (mut w, mut h) = (0usize, 0usize);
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
                    if body[8] != 8 || body[9] != 2 {
                        return None;
                    }
                }
                b"IDAT" => idat.extend_from_slice(body),
                _ => {}
            }
            i += 12 + len;
        }
        let raw = miniz_oxide::inflate::decompress_to_vec_zlib(&idat).ok()?;
        let mut img = Image::new(w, h, 0);
        for y in 0..h {
            let row = raw.get(y * (w * 3 + 1)..(y + 1) * (w * 3 + 1))?;
            if row[0] != 0 {
                return None;
            }
            for x in 0..w {
                let p = &row[1 + x * 3..4 + x * 3];
                img.px[y * w + x] = (p[0] as u32) << 16 | (p[1] as u32) << 8 | p[2] as u32;
            }
        }
        Some(img)
    }
}

/// Thumbnail of a 352x296 (or 704x296) frame: 176x148.
pub fn thumbnail(frame: &Image) -> Image {
    let fx = frame.w / 176;
    frame.shrink(fx.max(1), 2)
}

/// One cell of a contact sheet.
pub struct Cell {
    pub thumb: Image,
    pub lines: Vec<String>,
    /// Label background.
    pub colour: u32,
}

/// Contact sheet: `cols` columns of 176x148 thumbnails with two 8-pixel
/// text lines under each.
pub fn contact_sheet(cells: &[Cell], cols: usize, heading: &str) -> Image {
    let (tw, th) = (176usize, 148usize);
    let (cw, ch) = (tw + 6, th + 2 + 8 * 2 + 6);
    let rows = cells.len().div_ceil(cols);
    let top = 14;
    let mut img = Image::new(cols * cw + 6, top + rows * ch + 6, 0x202020);
    img.text(6, 3, heading, 0xFFFFFF);
    for (i, c) in cells.iter().enumerate() {
        let (x, y) = (6 + (i % cols) * cw, top + (i / cols) * ch);
        img.blit(&c.thumb, x, y);
        img.fill_rect(x, y + th, tw, 2 + 16 + 1, c.colour);
        for (j, l) in c.lines.iter().take(2).enumerate() {
            let s: String = l.chars().take(tw / 8).collect();
            img.text(x, y + th + 2 + j * 8, &s, 0xFFFFFF);
        }
    }
    img
}
