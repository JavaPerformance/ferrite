//! The printable cassette inlay (U2): a compact-cassette J-card in a
//! 1980s budget-label style of Ferrite's own, as SVG, a 300 dpi PNG and a
//! PDF, on an A4 page to print at actual size.
//!
//! The card is the standard J-card, 4 in (101.6 mm) tall: the back flap
//! (0.625 in, 15.875 mm), the spine (0.5 in, 12.7 mm) and the front (2.5 in,
//! 63.5 mm), 92.075 mm across, with corner cut marks and fold marks outside
//! it. The front stands upright, as Spectrum game inlays do. A second card
//! below it is the inside (controls, loading, machines): its panels are in
//! mirror order, so the two glue back to back.
//!
//! Everything is drawn from one list of shapes (rectangles, the picture and
//! text in the Spectrum's own ROM font), so the SVG, the PNG and the PDF
//! match. The PDF holds the PNG (no new crates: zlib from miniz_oxide).

use super::Info;

const INCH: f64 = 25.4;
/// The PNG's resolution (and the PDF's picture).
pub const DPI: f64 = 300.0;
/// The J-card: 4 in tall; back flap, spine and front.
pub const CARD_H: f64 = 4.0 * INCH;
pub const FLAP_W: f64 = 0.625 * INCH;
pub const SPINE_W: f64 = 0.5 * INCH;
pub const FRONT_W: f64 = 2.5 * INCH;
pub const CARD_W: f64 = FLAP_W + SPINE_W + FRONT_W;
/// The page: A4 portrait.
pub const PAGE_W: f64 = 210.0;
pub const PAGE_H: f64 = 297.0;
/// Where the cards sit on the page (their top left corner).
pub const CARD_X: f64 = (PAGE_W - CARD_W) / 2.0;
pub const OUTSIDE_Y: f64 = 30.0;
pub const INSIDE_Y: f64 = 160.0;

/// The PNG's size in pixels.
pub fn png_size() -> (u32, u32) {
    (px(PAGE_W) as u32, px(PAGE_H) as u32)
}

/// One panel of a card on the page (millimetres).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Panel {
    pub id: &'static str,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// The six panels: the outside card (flap, spine, front from the left)
/// and the inside card (front, spine, flap: the mirror image).
pub fn panels() -> [Panel; 6] {
    let p = |id, x, y, w| Panel { id, x, y, w, h: CARD_H };
    [
        p("outside-flap", CARD_X, OUTSIDE_Y, FLAP_W),
        p("outside-spine", CARD_X + FLAP_W, OUTSIDE_Y, SPINE_W),
        p("outside-front", CARD_X + FLAP_W + SPINE_W, OUTSIDE_Y, FRONT_W),
        p("inside-front", CARD_X, INSIDE_Y, FRONT_W),
        p("inside-spine", CARD_X + FRONT_W, INSIDE_Y, SPINE_W),
        p("inside-flap", CARD_X + FRONT_W + SPINE_W, INSIDE_Y, FLAP_W),
    ]
}

/// The inlay's files: (name, contents).
pub struct Inlay {
    pub svg: String,
    pub png: Vec<u8>,
    pub pdf: Vec<u8>,
}

/// Draw the inlay for `info`.
pub fn make(info: &Info) -> Result<Inlay, String> {
    let ops = draw(info);
    let font = Font::rom();
    let (w, h) = png_size();
    let rgb = raster(&ops, &font, info, w, h);
    let png = png_rgb(&rgb, w, h, Some(DPI))?;
    let picture_png = match &info.picture {
        Some(p) => Some(png_rgb(&p.rgb(), 256, 192, None)?),
        None => None,
    };
    let svg = svg(&ops, &font, info, picture_png.as_deref());
    let pdf = pdf(&rgb, w, h, &info.title);
    Ok(Inlay { svg, png, pdf })
}

// ------------------------------------------------------------------ shapes

const BLACK: [u8; 3] = [0, 0, 0];
const WHITE: [u8; 3] = [255, 255, 255];
const YELLOW: [u8; 3] = [255, 255, 0];
const CYAN: [u8; 3] = [0, 255, 255];
const MAGENTA: [u8; 3] = [255, 0, 255];
const RED: [u8; 3] = [215, 0, 0];
const GREY: [u8; 3] = [96, 96, 96];

#[derive(Clone, Debug)]
enum Op {
    /// A filled rectangle (an `id` names a panel in the SVG).
    Rect { x: f64, y: f64, w: f64, h: f64, c: [u8; 3], id: Option<&'static str> },
    /// Text in the ROM font, `px` millimetres to a font pixel; `x`, `y`
    /// its top left, or with `up` its bottom left, reading upwards.
    Text { x: f64, y: f64, px: f64, s: String, c: [u8; 3], up: bool },
    /// The game's picture (256x192).
    Picture { x: f64, y: f64, w: f64, h: f64 },
}

fn rect(ops: &mut Vec<Op>, x: f64, y: f64, w: f64, h: f64, c: [u8; 3]) {
    ops.push(Op::Rect { x, y, w, h, c, id: None });
}

fn text(ops: &mut Vec<Op>, x: f64, y: f64, px: f64, s: &str, c: [u8; 3]) {
    ops.push(Op::Text { x, y, px, s: s.to_string(), c, up: false });
}

fn text_up(ops: &mut Vec<Op>, x: f64, y: f64, px: f64, s: &str, c: [u8; 3]) {
    ops.push(Op::Text { x, y, px, s: s.to_string(), c, up: true });
}

/// Text centred across `w` from `x`, as large as fits up to `max_px`.
fn centred(ops: &mut Vec<Op>, x: f64, y: f64, w: f64, max_px: f64, s: &str, c: [u8; 3]) -> f64 {
    let n = s.chars().count().max(1) as f64;
    let px = max_px.min(w / (n * 8.0));
    text(ops, x + (w - n * 8.0 * px) / 2.0, y, px, s, c);
    px
}

/// Words wrapped to `cols` characters (a word longer than a line is cut).
pub fn wrap(s: &str, cols: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in s.split_whitespace() {
        let mut word = word.to_string();
        while word.chars().count() > cols {
            if !line.is_empty() {
                lines.push(std::mem::take(&mut line));
            }
            let head: String = word.chars().take(cols).collect();
            word = word.chars().skip(cols).collect();
            lines.push(head);
        }
        if !line.is_empty() && line.chars().count() + 1 + word.chars().count() > cols {
            lines.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(&word);
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

/// The machines in short: "48K/128K".
fn machines_short(info: &Info) -> String {
    info.machines_short.join("/")
}

fn draw(info: &Info) -> Vec<Op> {
    let mut ops = Vec::new();
    let [flap, spine, front, ifront, ispine, iflap] = panels();
    let title = info.title.to_uppercase();
    let by = match (&info.author, &info.year) {
        (Some(a), Some(y)) => format!("by {a}, {y}"),
        (Some(a), None) => format!("by {a}"),
        (None, Some(y)) => y.clone(),
        (None, None) => String::new(),
    };

    // The page's own words, outside the cards.
    text(&mut ops, CARD_X, 6.0, 0.45, &format!("{} - CASSETTE INLAY", truncate(&title, 22)), BLACK);
    text(&mut ops, CARD_X, OUTSIDE_Y - 16.0, 0.22, "OUTSIDE. Cut at the corner marks,", BLACK);
    text(&mut ops, CARD_X, OUTSIDE_Y - 13.5, 0.22, "fold at the FOLD marks.", BLACK);
    text(&mut ops, CARD_X, INSIDE_Y - 16.0, 0.22, "INSIDE. Cut it out the same way and", BLACK);
    text(&mut ops, CARD_X, INSIDE_Y - 13.5, 0.22, "glue it to the back of the outside.", BLACK);
    let foot = INSIDE_Y + CARD_H + 12.0;
    text(&mut ops, CARD_X - 20.0, foot, 0.22, "Compact cassette J-card, 92.1 x 101.6 mm:", GREY);
    text(&mut ops, CARD_X - 20.0, foot + 2.6, 0.22, "flap 15.9, spine 12.7, front 63.5 mm.", GREY);
    text(&mut ops, CARD_X - 20.0, foot + 5.2, 0.22, "Print at actual size (100 %).", GREY);

    // Panel backgrounds (named for the SVG and the test).
    for (p, c) in [(flap, BLACK), (spine, YELLOW), (front, BLACK), (ifront, WHITE), (ispine, WHITE), (iflap, WHITE)] {
        ops.push(Op::Rect { x: p.x, y: p.y, w: p.w, h: p.h, c, id: Some(p.id) });
    }

    // The front: the title band, a strip, the picture, the blurb, the
    // machines band.
    let (fx, fy) = (front.x, front.y);
    rect(&mut ops, fx, fy, FRONT_W, 17.0, YELLOW);
    let title_lines = if title.chars().count() > 14 { wrap(&title, 14) } else { vec![title.clone()] };
    let lines = title_lines.len().min(2);
    for (i, l) in title_lines.iter().take(2).enumerate() {
        let px = if lines == 1 { 0.8 } else { 0.5 };
        let y = fy + 8.5 - (lines as f64 * 8.0 * px + (lines - 1) as f64 * 1.0) / 2.0 + i as f64 * (8.0 * px + 1.0);
        centred(&mut ops, fx + 2.0, y, FRONT_W - 4.0, px, l, BLACK);
    }
    // A checked strip under the band: two rows of 1.5 mm squares.
    let sq = FRONT_W / 42.0;
    for i in 0..42 {
        for row in 0..2 {
            let c = if (i + row) % 2 == 0 { CYAN } else { MAGENTA };
            rect(&mut ops, fx + i as f64 * sq, fy + 17.0 + row as f64 * sq, sq, sq, c);
        }
    }
    let (pw, ph) = (56.0, 42.0);
    let (px0, py0) = (fx + (FRONT_W - pw) / 2.0, fy + 22.0);
    rect(&mut ops, px0 - 0.6, py0 - 0.6, pw + 1.2, ph + 1.2, WHITE);
    if info.picture.is_some() {
        ops.push(Op::Picture { x: px0, y: py0, w: pw, h: ph });
    } else {
        rect(&mut ops, px0, py0, pw, ph, BLACK);
        centred(&mut ops, px0, py0 + ph / 2.0 - 1.0, pw, 0.25, "NO PICTURE", WHITE);
    }
    let blurb = info.blurb();
    let mut y = fy + 67.0;
    let blines = wrap(&blurb, 28);
    for (i, l) in blines.iter().take(5).enumerate() {
        let l = if i == 4 && blines.len() > 5 { truncate(&format!("{l} ..."), 28) } else { l.clone() };
        text(&mut ops, fx + 3.75, y, 0.25, &l, WHITE);
        y += 2.6;
    }
    if !by.is_empty() {
        text(&mut ops, fx + 3.75, fy + 81.0, 0.25, &truncate(&by, 28), CYAN);
    }
    rect(&mut ops, fx, fy + 86.0, FRONT_W, CARD_H - 86.0, RED);
    centred(&mut ops, fx + 2.0, fy + 88.2, FRONT_W - 4.0, 0.45, &format!("SPECTRUM {}", machines_short(info)), WHITE);
    centred(&mut ops, fx + 2.0, fy + 94.5, FRONT_W - 4.0, 0.25, "CASSETTE  -  LOAD \"\"", YELLOW);

    // The spine: the title reading upwards, the machines in a black block
    // at the top.
    let (sx, sy) = (spine.x, spine.y);
    rect(&mut ops, sx, sy, SPINE_W, 24.0, BLACK);
    let m = machines_short(info);
    let mpx = 0.4f64.min(20.0 / (m.chars().count().max(1) as f64 * 8.0));
    text_up(&mut ops, sx + (SPINE_W - 8.0 * mpx) / 2.0, sy + 22.0, mpx, &m, WHITE);
    let n = title.chars().count().max(1) as f64;
    let tpx = 0.9f64.min((CARD_H - 24.0 - 8.0) / (n * 8.0));
    let tlen = n * 8.0 * tpx;
    let ty = sy + 24.0 + (CARD_H - 24.0 + tlen) / 2.0;
    text_up(&mut ops, sx + (SPINE_W - 8.0 * tpx) / 2.0, ty, tpx, &title, BLACK);

    // The back flap: the title, how to load, who made it.
    let (lx, ly) = (flap.x, flap.y);
    let bottom = ly + CARD_H - 4.0;
    text_up(&mut ops, lx + 2.5, bottom, 0.45f64.min((CARD_H - 8.0) / (n * 8.0)), &title, WHITE);
    text_up(&mut ops, lx + 7.4, bottom, 0.3, &truncate(&format!("LOAD \"\"  {m}"), 38), CYAN);
    if !by.is_empty() {
        text_up(&mut ops, lx + 10.9, bottom, 0.3, &truncate(&by, 38), WHITE);
    }

    // The inside: controls, loading, machines.
    let (ix, iy) = (ifront.x, ifront.y);
    let (cols, tpx, lh) = (31, 0.22, 2.25);
    let mut y = iy + 3.0;
    let max_y = iy + CARD_H - 3.0;
    let mut full = false;
    let heading = |ops: &mut Vec<Op>, y: &mut f64, s: &str| {
        if *y + 3.4 > max_y {
            return false;
        }
        rect(ops, ix + 3.0, *y, FRONT_W - 6.0, 3.2, BLACK);
        text(ops, ix + 4.0, *y + 0.6, 0.25, s, WHITE);
        *y += 4.2;
        true
    };
    // Lines of `s`, `indent` characters in; with `hang`, the lines after
    // the first one more.
    let put = |ops: &mut Vec<Op>, y: &mut f64, full: &mut bool, s: &str, indent: usize, hang: bool| {
        let first = wrap(s, cols - indent);
        let lines = match (hang, first.split_first()) {
            (true, Some((head, _))) => {
                let rest = s.trim_start().get(head.len()..).unwrap_or("").to_string();
                std::iter::once(head.clone()).chain(wrap(&rest, cols - indent - 1).into_iter().map(|l| format!(" {l}"))).collect()
            }
            _ => first,
        };
        for l in lines {
            if *y + lh > max_y {
                *full = true;
                return;
            }
            text(ops, ix + 3.5 + indent as f64 * 8.0 * tpx, *y, tpx, &l, BLACK);
            *y += lh;
        }
    };
    if !info.controls.is_empty() && heading(&mut ops, &mut y, "CONTROLS") {
        for (k, v) in &info.controls {
            put(&mut ops, &mut y, &mut full, &k.to_uppercase(), 0, false);
            put(&mut ops, &mut y, &mut full, v, 2, false);
        }
        y += 1.0;
    }
    if heading(&mut ops, &mut y, "LOADING") {
        for (k, v) in &info.loading {
            put(&mut ops, &mut y, &mut full, &format!("{}: {v}", k.to_uppercase()), 0, true);
        }
        y += 1.0;
    }
    if heading(&mut ops, &mut y, "MACHINES") {
        put(&mut ops, &mut y, &mut full, &info.machines.join(", "), 0, true);
        if !info.uses.is_empty() {
            put(&mut ops, &mut y, &mut full, &format!("Uses: {}.", info.uses.join("; ")), 0, true);
        }
    }
    if full {
        rect(&mut ops, ix + 3.0, max_y - lh, FRONT_W - 6.0, lh + 0.5, WHITE);
        text(&mut ops, ix + 3.5, max_y - lh + 0.2, tpx, "... more in README.TXT", GREY);
    }
    text_up(&mut ops, iflap.x + 3.0, iflap.y + CARD_H - 4.0, 0.25, &truncate(&format!("Released {}", info.date), 44), GREY);
    text_up(&mut ops, iflap.x + 7.0, iflap.y + CARD_H - 4.0, 0.25, "Made with Ferrite", GREY);
    let _ = ispine;

    // Cut marks at the cards' corners and fold marks at the folds, all
    // outside the cards.
    for (y0, folds) in [(OUTSIDE_Y, [CARD_X + FLAP_W, CARD_X + FLAP_W + SPINE_W]), (INSIDE_Y, [CARD_X + FRONT_W, CARD_X + FRONT_W + SPINE_W])] {
        let (x0, x1, y1) = (CARD_X, CARD_X + CARD_W, y0 + CARD_H);
        let t = 0.2;
        for (cx, cy) in [(x0, y0), (x1, y0), (x0, y1), (x1, y1)] {
            let dx = if cx == x0 { -1.0 } else { 1.0 };
            let dy = if cy == y0 { -1.0 } else { 1.0 };
            // Horizontal: from 2 to 7 mm outside, on the card's edge.
            let hx = if dx < 0.0 { cx - 7.0 } else { cx + 2.0 };
            rect(&mut ops, hx, cy - t / 2.0, 5.0, t, BLACK);
            let vy = if dy < 0.0 { cy - 7.0 } else { cy + 2.0 };
            rect(&mut ops, cx - t / 2.0, vy, t, 5.0, BLACK);
        }
        for fx in folds {
            for (from, label_y) in [(y0 - 7.0, y0 - 9.6), (y1 + 2.0, y1 + 7.6)] {
                // Dashed: three dashes of 1 mm.
                for k in 0..3 {
                    rect(&mut ops, fx - t / 2.0, from + k as f64 * 2.0, t, 1.0, BLACK);
                }
                let _ = label_y;
            }
        }
        text(&mut ops, folds[0] - 4.0, y0 - 2.3 - 8.0 * 0.15 - 6.0, 0.15, "FOLD", GREY);
        text(&mut ops, folds[1] - 0.5, y0 - 2.3 - 8.0 * 0.15 - 6.0, 0.15, "FOLD", GREY);
    }
    ops
}

fn truncate(s: &str, n: usize) -> String {
    if s.chars().count() <= n { s.to_string() } else { format!("{}...", s.chars().take(n.saturating_sub(3)).collect::<String>()) }
}

// -------------------------------------------------------------------- font

/// The Spectrum's ROM font (characters 32-127, 8x8), from the 48K ROM the
/// emulator carries.
pub struct Font([[u8; 8]; 96]);

impl Font {
    pub fn rom() -> Font {
        let m = zx::Machine::new(zx::Model::Spectrum48k);
        let mut g = [[0u8; 8]; 96];
        for (i, glyph) in g.iter_mut().enumerate() {
            for (r, row) in glyph.iter_mut().enumerate() {
                *row = m.peek(0x3D00 + (i * 8 + r) as u16);
            }
        }
        Font(g)
    }

    /// The glyph of `c` (the ROM's £ and ©; anything else outside ASCII a
    /// question mark).
    pub fn glyph(&self, c: char) -> &[u8; 8] {
        let code = match c {
            '£' => 0x60,
            '©' => 0x7F,
            ' '..='~' if c != '`' => c as usize,
            '`' => '\'' as usize,
            _ => '?' as usize,
        };
        &self.0[code - 32]
    }
}

// ------------------------------------------------------------------ raster

/// Millimetres to pixels at the PNG's resolution.
fn px(mm: f64) -> i64 {
    (mm * DPI / INCH).round() as i64
}

fn raster(ops: &[Op], font: &Font, info: &Info, w: u32, h: u32) -> Vec<u8> {
    let mut img = vec![255u8; (w * h * 3) as usize];
    let fill = |img: &mut Vec<u8>, x: f64, y: f64, ww: f64, hh: f64, c: [u8; 3]| {
        let (x0, y0) = (px(x).clamp(0, w as i64), px(y).clamp(0, h as i64));
        let x1 = px(x + ww).clamp(0, w as i64).max(x0 + 1).min(w as i64);
        let y1 = px(y + hh).clamp(0, h as i64).max(y0 + 1).min(h as i64);
        for yy in y0..y1 {
            let row = (yy as usize) * w as usize * 3;
            for xx in x0..x1 {
                img[row + xx as usize * 3..row + xx as usize * 3 + 3].copy_from_slice(&c);
            }
        }
    };
    let picture = info.picture.as_ref().map(|p| p.rgb());
    for op in ops {
        match op {
            Op::Rect { x, y, w, h, c, .. } => fill(&mut img, *x, *y, *w, *h, *c),
            Op::Text { x, y, px: p, s, c, up } => {
                for (i, ch) in s.chars().enumerate() {
                    let g = font.glyph(ch);
                    for (gy, row) in g.iter().enumerate() {
                        for gx in 0..8 {
                            if row & (0x80 >> gx) == 0 {
                                continue;
                            }
                            let (dx, dy) = ((i * 8 + gx) as f64, gy as f64);
                            if *up {
                                fill(&mut img, x + dy * p, y - (dx + 1.0) * p, *p, *p, *c);
                            } else {
                                fill(&mut img, x + dx * p, y + dy * p, *p, *p, *c);
                            }
                        }
                    }
                }
            }
            Op::Picture { x, y, w: pw, h: ph } => {
                let Some(rgb) = &picture else { continue };
                let (x0, y0, x1, y1) = (px(*x), px(*y), px(x + pw), px(y + ph));
                for yy in y0.max(0)..y1.min(h as i64) {
                    let sy = ((yy - y0) * 192 / (y1 - y0)).clamp(0, 191) as usize;
                    for xx in x0.max(0)..x1.min(w as i64) {
                        let sx = ((xx - x0) * 256 / (x1 - x0)).clamp(0, 255) as usize;
                        let o = (yy as usize * w as usize + xx as usize) * 3;
                        let s = (sy * 256 + sx) * 3;
                        img[o..o + 3].copy_from_slice(&rgb[s..s + 3]);
                    }
                }
            }
        }
    }
    img
}

/// An RGB PNG (with its resolution when `dpi` is given).
pub fn png_rgb(rgb: &[u8], w: u32, h: u32, dpi: Option<f64>) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, w, h);
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Eight);
        if let Some(d) = dpi {
            let ppm = (d / 0.0254).round() as u32;
            enc.set_pixel_dims(Some(png::PixelDimensions { xppu: ppm, yppu: ppm, unit: png::Unit::Meter }));
        }
        let mut wr = enc.write_header().map_err(|e| e.to_string())?;
        wr.write_image_data(rgb).map_err(|e| e.to_string())?;
        wr.finish().map_err(|e| e.to_string())?;
    }
    Ok(out)
}

// --------------------------------------------------------------------- svg

fn hex(c: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

fn num(v: f64) -> String {
    let s = format!("{v:.3}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.to_string() }
}

fn svg(ops: &[Op], font: &Font, info: &Info, picture_png: Option<&[u8]>) -> String {
    let mut s = String::new();
    s.push_str(&format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<svg xmlns=\"http://www.w3.org/2000/svg\" \
         xmlns:xlink=\"http://www.w3.org/1999/xlink\" width=\"{}mm\" height=\"{}mm\" viewBox=\"0 0 {} {}\" \
         role=\"img\" aria-labelledby=\"title desc\">\n",
        num(PAGE_W),
        num(PAGE_H),
        num(PAGE_W),
        num(PAGE_H)
    ));
    s.push_str(&format!("<title id=\"title\">{} - cassette inlay</title>\n", super::web::esc(&info.title)));
    s.push_str(&format!("<desc id=\"desc\">{}</desc>\n", super::web::esc(&info.alt_text())));
    // The glyphs used, once each.
    let mut used: Vec<char> = ops
        .iter()
        .filter_map(|o| if let Op::Text { s, .. } = o { Some(s.chars()) } else { None })
        .flatten()
        .collect();
    used.sort_unstable();
    used.dedup();
    s.push_str("<defs>\n");
    for c in &used {
        let g = font.glyph(*c);
        let mut d = String::new();
        for (y, row) in g.iter().enumerate() {
            let mut x = 0;
            while x < 8 {
                if row & (0x80 >> x) != 0 {
                    let start = x;
                    while x < 8 && row & (0x80 >> x) != 0 {
                        x += 1;
                    }
                    d.push_str(&format!("M{start} {y}h{}v1h-{}z", x - start, x - start));
                } else {
                    x += 1;
                }
            }
        }
        s.push_str(&format!("<symbol id=\"g{:x}\" viewBox=\"0 0 8 8\"><path d=\"{d}\"/></symbol>\n", *c as u32));
    }
    s.push_str("</defs>\n<rect width=\"100%\" height=\"100%\" fill=\"#ffffff\"/>\n");
    for op in ops {
        match op {
            Op::Rect { x, y, w, h, c, id } => {
                let id = id.map(|i| format!(" id=\"{i}\"")).unwrap_or_default();
                s.push_str(&format!(
                    "<rect{id} x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"{}\"/>\n",
                    num(*x),
                    num(*y),
                    num(*w),
                    num(*h),
                    hex(*c)
                ));
            }
            Op::Text { x, y, px, s: t, c, up } => {
                let transform =
                    if *up { format!("translate({} {}) rotate(-90)", num(*x), num(*y)) } else { format!("translate({} {})", num(*x), num(*y)) };
                s.push_str(&format!("<g transform=\"{transform}\" fill=\"{}\" aria-label=\"{}\">", hex(*c), super::web::esc(t)));
                for (i, ch) in t.chars().enumerate() {
                    if ch == ' ' {
                        continue;
                    }
                    s.push_str(&format!(
                        "<use xlink:href=\"#g{:x}\" x=\"{}\" y=\"0\" width=\"{}\" height=\"{}\"/>",
                        ch as u32,
                        num(i as f64 * 8.0 * px),
                        num(8.0 * px),
                        num(8.0 * px)
                    ));
                }
                s.push_str("</g>\n");
            }
            Op::Picture { x, y, w, h } => {
                if let Some(png) = picture_png {
                    s.push_str(&format!(
                        "<image x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" preserveAspectRatio=\"none\" \
                         style=\"image-rendering:pixelated\" xlink:href=\"data:image/png;base64,{}\"/>\n",
                        num(*x),
                        num(*y),
                        num(*w),
                        num(*h),
                        base64(png)
                    ));
                }
            }
        }
    }
    s.push_str("</svg>\n");
    s
}

pub fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        s.push(T[(n >> 18) as usize & 63] as char);
        s.push(T[(n >> 12) as usize & 63] as char);
        s.push(if c.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        s.push(if c.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    s
}

// --------------------------------------------------------------------- pdf

/// A one-page A4 PDF showing the 300 dpi picture at actual size.
fn pdf(rgb: &[u8], w: u32, h: u32, title: &str) -> Vec<u8> {
    let (pw, ph) = (PAGE_W / INCH * 72.0, PAGE_H / INCH * 72.0);
    let image = miniz_oxide::deflate::compress_to_vec_zlib(rgb, 6);
    let content = format!("q {:.3} 0 0 {:.3} 0 0 cm /Im0 Do Q\n", pw, ph);
    let title: String = title.chars().filter(|c| c.is_ascii() && !matches!(c, '(' | ')' | '\\')).collect();
    let mut out: Vec<u8> = b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut offsets = Vec::new();
    let mut obj = |out: &mut Vec<u8>, body: &[u8]| {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", offsets.len()).as_bytes());
        out.extend_from_slice(body);
        out.extend_from_slice(b"\nendobj\n");
    };
    obj(&mut out, b"<< /Type /Catalog /Pages 2 0 R >>");
    obj(&mut out, b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>");
    obj(
        &mut out,
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {pw:.2} {ph:.2}] /Resources << /XObject << /Im0 4 0 R >> >> /Contents 5 0 R >>"
        )
        .as_bytes(),
    );
    let mut img = format!(
        "<< /Type /XObject /Subtype /Image /Width {w} /Height {h} /ColorSpace /DeviceRGB /BitsPerComponent 8 \
         /Filter /FlateDecode /Length {} >>\nstream\n",
        image.len()
    )
    .into_bytes();
    img.extend_from_slice(&image);
    img.extend_from_slice(b"\nendstream");
    obj(&mut out, &img);
    let mut c = format!("<< /Length {} >>\nstream\n", content.len()).into_bytes();
    c.extend_from_slice(content.as_bytes());
    c.extend_from_slice(b"endstream");
    obj(&mut out, &c);
    obj(&mut out, format!("<< /Title ({title} - cassette inlay) /Producer (Ferrite) >>").as_bytes());
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len() + 1).as_bytes());
    for o in &offsets {
        out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!("trailer\n<< /Size {} /Root 1 0 R /Info 6 0 R >>\nstartxref\n{xref}\n%%EOF\n", offsets.len() + 1).as_bytes(),
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The J-card's geometry: 101.6 mm tall, flap 15.875, spine 12.7,
    /// front 63.5 mm, the inside mirrored; the files at that size (the SVG
    /// in millimetres, the PNG at 300 dpi, the PDF at A4).
    #[test]
    fn inlay_geometry() {
        assert!((CARD_W - 92.075).abs() < 1e-9 && (CARD_H - 101.6).abs() < 1e-9);
        let p = panels();
        let w: Vec<f64> = p.iter().map(|p| p.w).collect();
        assert_eq!(w, [15.875, 12.7, 63.5, 63.5, 12.7, 15.875]);
        // Panels touch, side by side; the cards fit on the page with room
        // for the marks.
        for pair in [&p[..3], &p[3..]] {
            for i in 1..3 {
                assert!((pair[i].x - (pair[i - 1].x + pair[i - 1].w)).abs() < 1e-9);
                assert_eq!(pair[i].y, pair[0].y);
            }
            assert!(pair[0].x >= 10.0 && pair[2].x + pair[2].w <= PAGE_W - 10.0);
            assert!(pair[0].y >= 10.0 && pair[0].y + CARD_H <= PAGE_H - 10.0);
        }
        assert!(p[0].y + CARD_H + 10.0 < p[3].y, "the cards and their marks do not overlap");

        let info = Info::sample();
        let inlay = make(&info).unwrap();
        // SVG: millimetres, the panels named at their sizes.
        assert!(inlay.svg.contains("width=\"210mm\" height=\"297mm\" viewBox=\"0 0 210 297\""));
        for q in &p {
            let r = format!(
                "<rect id=\"{}\" x=\"{}\" y=\"{}\" width=\"{}\" height=\"101.6\"",
                q.id,
                num(q.x),
                num(q.y),
                num(q.w)
            );
            assert!(inlay.svg.contains(&r), "{r}");
        }
        assert!(!inlay.svg.contains("http://") || inlay.svg.matches("http://").count() == 2, "only the two namespaces");
        // PNG: A4 at 300 dpi, with its resolution.
        let d = png::Decoder::new(std::io::Cursor::new(&inlay.png)).read_info().unwrap();
        let i = d.info();
        assert_eq!((i.width, i.height), (2480, 3508));
        assert_eq!(png_size(), (2480, 3508));
        let dims = i.pixel_dims.unwrap();
        assert_eq!((dims.xppu, dims.unit), (11811, png::Unit::Meter));
        // The card's corner pixels: the front panel's background is black,
        // the paper outside it white.
        let mut reader = png::Decoder::new(std::io::Cursor::new(&inlay.png)).read_info().unwrap();
        let mut buf = vec![0; reader.output_buffer_size().unwrap()];
        reader.next_frame(&mut buf).unwrap();
        let at = |mm_x: f64, mm_y: f64| {
            let o = (px(mm_y) as usize * 2480 + px(mm_x) as usize) * 3;
            [buf[o], buf[o + 1], buf[o + 2]]
        };
        let f = p[2];
        assert_eq!(at(f.x + f.w - 0.3, f.y + 0.3), YELLOW, "the front's title band");
        assert_eq!(at(f.x + f.w + 0.5, f.y + 50.0), WHITE, "the paper right of the card");
        assert_eq!(at(p[0].x + 0.3, p[0].y + 50.0), BLACK, "the flap");
        assert_eq!(at(p[0].x - 0.5, p[0].y + 50.0), WHITE, "the paper left of the card");
        // PDF: one A4 page.
        let pdf = String::from_utf8_lossy(&inlay.pdf);
        assert!(pdf.starts_with("%PDF-1.4") && pdf.trim_end().ends_with("%%EOF"));
        assert!(pdf.contains("/MediaBox [0 0 595.28 841.89]") && pdf.contains("/Width 2480 /Height 3508"));
    }

    #[test]
    fn wrapping() {
        assert_eq!(wrap("one two three four", 9), ["one two", "three", "four"]);
        assert_eq!(wrap("abcdefghijkl", 5), ["abcde", "fghij", "kl"]);
        assert_eq!(base64(b"Ferrite"), "RmVycml0ZQ==");
    }
}
