//! RGBA8 images (the exchange format with the UI), PNG load/save.

use crate::Error;
use std::fmt;

/// An 8-bit RGBA image, row-major, not premultiplied: `data[(y * width + x) * 4..][..4]`
/// is R, G, B, A. This is the format egui's `ColorImage::from_rgba_unmultiplied`
/// and the `png` crate take.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct Image {
    pub width: usize,
    pub height: usize,
    pub data: Vec<u8>,
}

impl fmt::Debug for Image {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Image({}x{})", self.width, self.height)
    }
}

impl Image {
    /// Transparent black.
    pub fn new(width: usize, height: usize) -> Image {
        Image { width, height, data: vec![0; width * height * 4] }
    }

    pub fn filled(width: usize, height: usize, rgba: [u8; 4]) -> Image {
        let mut data = Vec::with_capacity(width * height * 4);
        for _ in 0..width * height {
            data.extend_from_slice(&rgba);
        }
        Image { width, height, data }
    }

    pub fn from_rgba(width: usize, height: usize, data: Vec<u8>) -> Result<Image, Error> {
        if data.len() != width * height * 4 {
            return Err(Error::Size { what: "RGBA image", expected: width * height * 4, got: data.len() });
        }
        Ok(Image { width, height, data })
    }

    /// From 0xAARRGGBB pixels (the `zx` crate's framebuffer format).
    pub fn from_argb(width: usize, height: usize, pixels: &[u32]) -> Image {
        assert_eq!(pixels.len(), width * height, "pixel count");
        let mut data = Vec::with_capacity(width * height * 4);
        for &p in pixels {
            data.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, p as u8, (p >> 24) as u8]);
        }
        Image { width, height, data }
    }

    /// To 0xAARRGGBB pixels.
    pub fn to_argb(&self) -> Vec<u32> {
        self.data
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| (c[3] as u32) << 24 | (c[0] as u32) << 16 | (c[1] as u32) << 8 | c[2] as u32)
            .collect()
    }

    #[inline]
    pub fn get(&self, x: usize, y: usize) -> [u8; 4] {
        let i = (y * self.width + x) * 4;
        [self.data[i], self.data[i + 1], self.data[i + 2], self.data[i + 3]]
    }

    /// The RGB of a pixel (alpha ignored).
    #[inline]
    pub fn rgb(&self, x: usize, y: usize) -> [u8; 3] {
        let i = (y * self.width + x) * 4;
        [self.data[i], self.data[i + 1], self.data[i + 2]]
    }

    #[inline]
    pub fn set(&mut self, x: usize, y: usize, rgba: [u8; 4]) {
        let i = (y * self.width + x) * 4;
        self.data[i..i + 4].copy_from_slice(&rgba);
    }

    /// Alpha-blend `rgba` over the pixel (sRGB-space blend, for overlays).
    pub fn blend(&mut self, x: usize, y: usize, rgba: [u8; 4]) {
        let a = rgba[3] as u32;
        if a == 0 {
            return;
        }
        let i = (y * self.width + x) * 4;
        for (d, &s) in self.data[i..i + 3].iter_mut().zip(&rgba[..3]) {
            *d = ((s as u32 * a + *d as u32 * (255 - a) + 127) / 255) as u8;
        }
        let da = self.data[i + 3] as u32;
        self.data[i + 3] = (a + da * (255 - a) / 255) as u8;
    }

    /// Fill a rectangle (clipped to the image).
    pub fn fill_rect(&mut self, x: usize, y: usize, w: usize, h: usize, rgba: [u8; 4]) {
        for yy in y..(y + h).min(self.height) {
            for xx in x..(x + w).min(self.width) {
                self.set(xx, yy, rgba);
            }
        }
    }

    /// A region; parts outside the image are transparent.
    pub fn crop(&self, x: usize, y: usize, w: usize, h: usize) -> Image {
        let mut out = Image::new(w, h);
        for yy in 0..h {
            for xx in 0..w {
                if x + xx < self.width && y + yy < self.height {
                    out.set(xx, yy, self.get(x + xx, y + yy));
                }
            }
        }
        out
    }

    /// Copy `src` with its top-left corner at (x, y) (clipped, no blending).
    pub fn blit(&mut self, src: &Image, x: usize, y: usize) {
        for yy in 0..src.height {
            if y + yy >= self.height {
                break;
            }
            for xx in 0..src.width {
                if x + xx < self.width {
                    self.set(x + xx, y + yy, src.get(xx, yy));
                }
            }
        }
    }

    /// Integer nearest-neighbour enlargement (`factor` >= 1).
    pub fn scaled(&self, factor: usize) -> Image {
        let f = factor.max(1);
        if f == 1 {
            return self.clone();
        }
        let mut out = Image::new(self.width * f, self.height * f);
        for y in 0..out.height {
            for x in 0..out.width {
                out.set(x, y, self.get(x / f, y / f));
            }
        }
        out
    }

    /// Decode a PNG (any colour type and bit depth) to RGBA8.
    /// The picture shrunk by a whole factor (averaging the pixels of each
    /// block, alpha included) until neither side is over `max_side`; the
    /// same image when it already fits. Converters call it first, so a
    /// huge photo takes a bounded time.
    pub fn reduced(&self, max_side: usize) -> Image {
        let max_side = max_side.max(1);
        let f = self.width.max(self.height).div_ceil(max_side).max(1);
        if f == 1 {
            return self.clone();
        }
        let (w, h) = (self.width.div_ceil(f), self.height.div_ceil(f));
        let mut out = Image::new(w, h);
        let mut acc = vec![[0u32; 5]; w];
        for oy in 0..h {
            acc.iter_mut().for_each(|a| *a = [0; 5]);
            for y in oy * f..((oy + 1) * f).min(self.height) {
                let row = &self.data[y * self.width * 4..(y + 1) * self.width * 4];
                for (x, px) in row.as_chunks::<4>().0.iter().enumerate() {
                    let a = &mut acc[x / f];
                    for k in 0..4 {
                        a[k] += px[k] as u32;
                    }
                    a[4] += 1;
                }
            }
            for (ox, a) in acc.iter().enumerate() {
                let n = a[4].max(1);
                out.set(ox, oy, [(a[0] / n) as u8, (a[1] / n) as u8, (a[2] / n) as u8, (a[3] / n) as u8]);
            }
        }
        out
    }

    pub fn decode_png(bytes: &[u8]) -> Result<Image, Error> {
        let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
        decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
        let mut reader = decoder.read_info().map_err(|e| Error::Png(e.to_string()))?;
        let size = reader.output_buffer_size().ok_or_else(|| Error::Png("image too large".into()))?;
        let mut buf = vec![0; size];
        let info = reader.next_frame(&mut buf).map_err(|e| Error::Png(e.to_string()))?;
        let (w, h) = (info.width as usize, info.height as usize);
        if info.bit_depth != png::BitDepth::Eight {
            return Err(Error::Png(format!("unexpected bit depth {:?} after expansion", info.bit_depth)));
        }
        let channels = match info.color_type {
            png::ColorType::Grayscale => 1,
            png::ColorType::GrayscaleAlpha => 2,
            png::ColorType::Rgb => 3,
            png::ColorType::Rgba => 4,
            png::ColorType::Indexed => return Err(Error::Png("palette not expanded".into())),
        };
        let mut data = Vec::with_capacity(w * h * 4);
        for y in 0..h {
            let row = &buf[y * info.line_size..][..w * channels];
            for p in row.chunks_exact(channels) {
                let px = match channels {
                    1 => [p[0], p[0], p[0], 255],
                    2 => [p[0], p[0], p[0], p[1]],
                    3 => [p[0], p[1], p[2], 255],
                    _ => [p[0], p[1], p[2], p[3]],
                };
                data.extend_from_slice(&px);
            }
        }
        Ok(Image { width: w, height: h, data })
    }

    /// Encode as an RGBA8 PNG.
    pub fn encode_png(&self) -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut out, self.width as u32, self.height as u32);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            // Writing to a Vec cannot fail; a failure would be a bug.
            let mut w = enc.write_header().expect("PNG header");
            w.write_image_data(&self.data).expect("PNG data");
            w.finish().expect("PNG end");
        }
        out
    }
}
