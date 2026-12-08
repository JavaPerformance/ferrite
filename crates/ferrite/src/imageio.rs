//! Picture decoding for the library's screens and the graphics studio:
//! Spectrum .scr (6912 bytes; also Timex hi-colour 12288 and ULAplus 6976),
//! PNG, GIF (first frame) and JPEG, all to RGBA.

use zx_gfx::Image;

/// Decode any supported picture.
pub fn decode(bytes: &[u8]) -> Result<Image, String> {
    if bytes.starts_with(b"\x89PNG") {
        return Image::decode_png(bytes).map_err(|e| format!("PNG: {e:?}"));
    }
    if bytes.starts_with(b"GIF8") {
        return decode_gif(bytes);
    }
    if bytes.starts_with(&[0xFF, 0xD8]) {
        return decode_jpeg(bytes);
    }
    decode_scr(bytes).ok_or_else(|| "not a PNG, GIF, JPEG or Spectrum screen".to_string())
}

/// A Spectrum screen file by its size.
pub fn decode_scr(bytes: &[u8]) -> Option<Image> {
    match bytes.len() {
        6912..=6913 => zx_gfx::Screen::from_scr(bytes).ok().map(|s| s.render(false)),
        6976 => zx_gfx::UlaPlusScreen::from_bytes(bytes).ok().map(|s| s.render()),
        12288..=12289 => zx_gfx::HiColourScreen::from_bytes(bytes).ok().map(|s| s.render(false)),
        _ => None,
    }
}

fn decode_gif(bytes: &[u8]) -> Result<Image, String> {
    let mut opts = gif::DecodeOptions::new();
    opts.set_color_output(gif::ColorOutput::RGBA);
    let mut dec = opts.read_info(std::io::Cursor::new(bytes)).map_err(|e| format!("GIF: {e}"))?;
    let (w, h) = (dec.width() as usize, dec.height() as usize);
    let mut canvas = vec![0u8; w * h * 4];
    // The first frame, placed on the logical screen.
    let frame = dec.read_next_frame().map_err(|e| format!("GIF: {e}"))?.ok_or("GIF: no frames")?;
    let (fx, fy, fw, fh) = (frame.left as usize, frame.top as usize, frame.width as usize, frame.height as usize);
    for y in 0..fh.min(h.saturating_sub(fy)) {
        for x in 0..fw.min(w.saturating_sub(fx)) {
            let s = (y * fw + x) * 4;
            let d = ((fy + y) * w + fx + x) * 4;
            if frame.buffer[s + 3] > 0 {
                canvas[d..d + 4].copy_from_slice(&frame.buffer[s..s + 4]);
            }
        }
    }
    Ok(Image { width: w, height: h, data: canvas })
}

fn decode_jpeg(bytes: &[u8]) -> Result<Image, String> {
    let mut dec = jpeg_decoder::Decoder::new(std::io::Cursor::new(bytes));
    let px = dec.decode().map_err(|e| format!("JPEG: {e}"))?;
    let info = dec.info().ok_or("JPEG: no image")?;
    let (w, h) = (info.width as usize, info.height as usize);
    let data: Vec<u8> = match info.pixel_format {
        jpeg_decoder::PixelFormat::RGB24 => {
            px.as_chunks::<3>().0.iter().flat_map(|p| [p[0], p[1], p[2], 255]).collect()
        }
        jpeg_decoder::PixelFormat::L8 => px.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        jpeg_decoder::PixelFormat::L16 => px.as_chunks::<2>().0.iter().flat_map(|p| [p[0], p[0], p[0], 255]).collect(),
        jpeg_decoder::PixelFormat::CMYK32 => px
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|p| {
                let k = 255 - p[3] as u32;
                let c = |v: u8| ((255 - v as u32) * k / 255) as u8;
                [c(p[0]), c(p[1]), c(p[2]), 255]
            })
            .collect(),
    };
    Ok(Image { width: w, height: h, data })
}

/// An egui image from RGBA.
pub fn to_egui(img: &Image) -> egui::ColorImage {
    egui::ColorImage::from_rgba_unmultiplied([img.width, img.height], &img.data)
}

#[cfg(test)]
mod tests {
    #[test]
    fn scr_png_gif() {
        let mut screen = zx_gfx::Screen::default();
        screen.set_pixel(0, 0, true);
        let scr = screen.to_scr();
        let img = super::decode(&scr).unwrap();
        assert_eq!((img.width, img.height), (256, 192));
        let png = img.encode_png();
        let back = super::decode(&png).unwrap();
        assert_eq!(back.data, img.data);
        // A 2x1 GIF.
        let mut gif_bytes = Vec::new();
        {
            let mut e = gif::Encoder::new(&mut gif_bytes, 2, 1, &[255, 0, 0, 0, 0, 255]).unwrap();
            e.write_frame(&gif::Frame {
                width: 2,
                height: 1,
                buffer: std::borrow::Cow::Owned(vec![0, 1]),
                ..Default::default()
            })
            .unwrap();
        }
        let g = super::decode(&gif_bytes).unwrap();
        assert_eq!(&g.data[..8], &[255, 0, 0, 255, 0, 0, 255, 255]);
    }
}
