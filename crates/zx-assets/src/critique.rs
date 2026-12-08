//! Critique: measurable faults in a picture, for the editors' checks panel
//! and the AI's `gfx_critique` tool. Each finding names where it is (a
//! cell, a pixel, a frame) so the UI can point at it and the AI can fix
//! it.
//!
//! * clash: colour cells (of the target's size) where the source wants
//!   more than one ink, more than one paper, or both BRIGHT levels;
//! * legibility at 1x: lone pixels, ink/paper contrast, coverage;
//! * silhouette: the opaque shape's area, holes and how compact it is
//!   (a blob reads badly); how alike two frames' shapes are;
//! * mask errors: ink where the mask is transparent (it leaks onto the
//!   background), pinholes, mask without ink near it, a missing outline;
//! * frame-to-frame change: pixels changed between an animation's
//!   frames, duplicates, jumps, hotspot drift.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use zx_gfx::palette::PALETTE;

use crate::model::*;
use crate::style::StyleSheet;
use crate::target::Target;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Severity {
    Info,
    Warn,
    Error,
}

impl Severity {
    pub fn word(self) -> &'static str {
        match self {
            Severity::Info => "info",
            Severity::Warn => "warning",
            Severity::Error => "error",
        }
    }
}

/// Where a finding is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    Item,
    /// A colour cell (column, row) of the target's cell size.
    Cell { col: usize, row: usize, cell_h: usize },
    Pixel { x: usize, y: usize },
    /// Between an animation's steps `from` and `to` (Show steps' images).
    Frames { from: String, to: String },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Finding {
    /// "clash", "lone-pixel", "low-contrast", "silhouette", "mask-leak",
    /// "pinhole", "stray-mask", "no-outline", "duplicate-frame",
    /// "frame-jump", "hotspot-drift".
    pub check: &'static str,
    pub severity: Severity,
    pub item: String,
    pub place: Place,
    pub message: String,
}

/// Summary numbers of a critique (what the checks panel and the AI see
/// first).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Scores {
    pub clash_cells: usize,
    pub cells: usize,
    pub lone_pixels: usize,
    /// Ink against paper (WCAG ratio of the Spectrum colours), the lowest
    /// of the cells.
    pub contrast: f32,
    /// Opaque share of the box (0-1).
    pub silhouette_area: f32,
    /// 4πA/P²: 1 for a disc, small for spiky or thin shapes.
    pub silhouette_compactness: f32,
    pub holes: usize,
    pub mask_errors: usize,
    /// Mean share of pixels that change between consecutive frames (0-1).
    pub frame_change: f32,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Critique {
    pub scores: Scores,
    pub findings: Vec<Finding>,
}

impl Critique {
    pub fn errors(&self) -> usize {
        self.findings.iter().filter(|f| f.severity == Severity::Error).count()
    }

    pub fn warnings(&self) -> usize {
        self.findings.iter().filter(|f| f.severity == Severity::Warn).count()
    }

    /// Findings as text, one a line (the AI's view; at most `max` lines).
    pub fn to_text(&self, max: usize) -> String {
        let s = &self.scores;
        let mut o = format!(
            "clash: {} of {} cells; lone pixels: {}; contrast {:.1}:1; silhouette {:.0}% of the box, compactness {:.2}, {} holes; mask errors: {}; frame change {:.0}%\n",
            s.clash_cells,
            s.cells,
            s.lone_pixels,
            s.contrast,
            100.0 * s.silhouette_area,
            s.silhouette_compactness,
            s.holes,
            s.mask_errors,
            100.0 * s.frame_change
        );
        for f in self.findings.iter().take(max) {
            let at = match &f.place {
                Place::Item => String::new(),
                Place::Cell { col, row, cell_h } => format!(" cell ({col},{row}) [8x{cell_h}]"),
                Place::Pixel { x, y } => format!(" pixel ({x},{y})"),
                Place::Frames { from, to } => format!(" {from} -> {to}"),
            };
            let _ = writeln!(o, "{} {} {}{}: {}", f.severity.word(), f.check, f.item, at, f.message);
        }
        if self.findings.len() > max {
            let _ = writeln!(o, "... and {} more", self.findings.len() - max);
        }
        o
    }
}

/// Relative luminance of a Spectrum colour (0-15).
fn lum(c: u8) -> f32 {
    let [r, g, b] = PALETTE[(c & 15) as usize];
    let ch = |v: u8| {
        let v = v as f32 / 255.0;
        if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * ch(r) + 0.7152 * ch(g) + 0.0722 * ch(b)
}

/// WCAG contrast between two Spectrum colours.
pub fn contrast(a: u8, b: u8) -> f32 {
    let (x, y) = (lum(a), lum(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

/// Colour cells where the source wants more than two colours.
pub fn clash(img: &ImageItem, target: Target, ink: u8, paper: u8, x_off: usize) -> (Vec<Finding>, usize) {
    let Some(cell_h) = target.cell_h() else {
        // Hi-res: two colours for the whole screen.
        let mut inks = BTreeSet::new();
        for y in 0..img.height() {
            for x in 0..img.width() {
                if let Some(c) = img.colour_at(x, y, ink, paper).filter(|_| img.ink_at(x, y)) {
                    inks.insert(c & 7);
                }
            }
        }
        let f = (inks.len() > 1).then(|| Finding {
            check: "clash",
            severity: Severity::Warn,
            item: img.name.clone(),
            place: Place::Item,
            message: format!("hi-res has one ink for the whole screen; this image wants {}", inks.len()),
        });
        return (f.into_iter().collect(), 1);
    };
    let x_off = x_off % 8;
    let (w, h) = (img.width(), img.height());
    let (cols, rows) = ((x_off + w).div_ceil(8), h.div_ceil(cell_h));
    let mut out = Vec::new();
    for r in 0..rows {
        for c in 0..cols {
            let (mut inks, mut papers) = (BTreeSet::new(), BTreeSet::new());
            for y in r * cell_h..((r + 1) * cell_h).min(h) {
                for px in c * 8..c * 8 + 8 {
                    let Some(x) = px.checked_sub(x_off).filter(|&x| x < w) else { continue };
                    if let Some(col) = img.colour_at(x, y, ink, paper) {
                        if img.ink_at(x, y) {
                            inks.insert(col);
                        } else {
                            papers.insert(col);
                        }
                    }
                }
            }
            // BRIGHT is one bit for the cell: black is black either way.
            let brights: BTreeSet<bool> = inks.iter().chain(papers.iter()).filter(|c| *c & 7 != 0).map(|c| *c >= 8).collect();
            let mut why = Vec::new();
            if inks.len() > 1 {
                why.push(format!("{} inks {:?}", inks.len(), inks));
            }
            if papers.len() > 1 {
                why.push(format!("{} papers {:?}", papers.len(), papers));
            }
            if brights.len() > 1 {
                why.push("both BRIGHT and normal colours".to_string());
            }
            if !why.is_empty() {
                out.push(Finding {
                    check: "clash",
                    severity: Severity::Warn,
                    item: img.name.clone(),
                    place: Place::Cell { col: c, row: r, cell_h },
                    message: format!("{} on {}", why.join(", "), target.label()),
                });
            }
        }
    }
    (out, cols * rows)
}

/// Lone ink pixels (no ink among their 8 neighbours) and the weakest
/// ink/paper contrast.
pub fn legibility(img: &ImageItem, ink: u8, paper: u8) -> (Vec<Finding>, f32) {
    let (w, h) = (img.width(), img.height());
    let mut out = Vec::new();
    let mut worst = 21.0f32;
    for y in 0..h {
        for x in 0..w {
            if !img.ink_at(x, y) {
                continue;
            }
            let mut alone = true;
            for dy in -1i32..=1 {
                for dx in -1i32..=1 {
                    let (nx, ny) = (x as i32 + dx, y as i32 + dy);
                    if (dx, dy) != (0, 0) && nx >= 0 && ny >= 0 && (nx as usize) < w && (ny as usize) < h && img.ink_at(nx as usize, ny as usize) {
                        alone = false;
                    }
                }
            }
            if alone {
                out.push(Finding {
                    check: "lone-pixel",
                    severity: Severity::Info,
                    item: img.name.clone(),
                    place: Place::Pixel { x, y },
                    message: "a single pixel flickers and vanishes at 1x".into(),
                });
            }
        }
    }
    // Contrast where ink meets the paper it is drawn on (per cell).
    for y in (0..h).step_by(8) {
        for x in (0..w).step_by(8) {
            let mut i = None;
            let mut p = None;
            for yy in y..(y + 8).min(h) {
                for xx in x..(x + 8).min(w) {
                    match (img.ink_at(xx, yy), img.colour_at(xx, yy, ink, paper)) {
                        (true, Some(c)) => i = i.or(Some(c)),
                        (false, Some(c)) => p = p.or(Some(c)),
                        _ => {}
                    }
                }
            }
            let i = match i {
                Some(i) => i,
                None => continue,
            };
            let p = p.or(img.paper).unwrap_or(paper);
            let r = contrast(i, p);
            worst = worst.min(r);
            if r < 3.0 {
                out.push(Finding {
                    check: "low-contrast",
                    severity: if r < 1.5 { Severity::Error } else { Severity::Warn },
                    item: img.name.clone(),
                    place: Place::Cell { col: x / 8, row: y / 8, cell_h: 8 },
                    message: format!("ink {i} on paper {p}: {r:.1}:1 (3:1 at least reads at 1x)"),
                });
            }
        }
    }
    (out, if worst > 20.9 { contrast(ink, paper) } else { worst })
}

/// The opaque shape: area share, compactness, holes (transparent regions
/// not reaching the edge).
pub fn silhouette(img: &ImageItem) -> (f32, f32, usize, Vec<(usize, usize)>) {
    let (w, h) = (img.width(), img.height());
    let solid = |x: usize, y: usize| img.top_layer_at(x, y).is_some();
    let mut area = 0usize;
    let mut perim = 0usize;
    for y in 0..h {
        for x in 0..w {
            if !solid(x, y) {
                continue;
            }
            area += 1;
            for (dx, dy) in [(-1i32, 0i32), (1, 0), (0, -1), (0, 1)] {
                let (nx, ny) = (x as i32 + dx, y as i32 + dy);
                if nx < 0 || ny < 0 || nx as usize >= w || ny as usize >= h || !solid(nx as usize, ny as usize) {
                    perim += 1;
                }
            }
        }
    }
    // Holes: flood the transparent pixels from the edge; the rest are holes.
    let mut seen = vec![false; w * h];
    let mut stack: Vec<(usize, usize)> = Vec::new();
    for y in 0..h {
        for x in 0..w {
            if (x == 0 || y == 0 || x == w - 1 || y == h - 1) && !solid(x, y) {
                stack.push((x, y));
                seen[y * w + x] = true;
            }
        }
    }
    let flood = |stack: &mut Vec<(usize, usize)>, seen: &mut Vec<bool>| {
        let mut n = 0;
        while let Some((x, y)) = stack.pop() {
            n += 1;
            for (dx, dy) in [(-1i32, 0i32), (1, 0), (0, -1), (0, 1)] {
                let (nx, ny) = (x as i32 + dx, y as i32 + dy);
                if nx >= 0 && ny >= 0 && (nx as usize) < w && (ny as usize) < h {
                    let (nx, ny) = (nx as usize, ny as usize);
                    if !seen[ny * w + nx] && !solid(nx, ny) {
                        seen[ny * w + nx] = true;
                        stack.push((nx, ny));
                    }
                }
            }
        }
        n
    };
    flood(&mut stack, &mut seen);
    let mut holes = Vec::new();
    for y in 0..h {
        for x in 0..w {
            if !seen[y * w + x] && !solid(x, y) {
                seen[y * w + x] = true;
                stack.push((x, y));
                flood(&mut stack, &mut seen);
                holes.push((x, y));
            }
        }
    }
    let share = area as f32 / (w * h).max(1) as f32;
    let compact = if perim == 0 { 0.0 } else { (4.0 * std::f32::consts::PI * area as f32 / (perim * perim) as f32).min(1.0) };
    (share, compact, holes.len(), holes)
}

/// How alike two images' silhouettes are (intersection over union of the
/// opaque pixels, aligned at their hotspots), 0-1.
pub fn silhouette_overlap(a: &ImageItem, b: &ImageItem) -> f32 {
    let (dx, dy) = (b.geom.hot_x as i32 - a.geom.hot_x as i32, b.geom.hot_y as i32 - a.geom.hot_y as i32);
    let (mut inter, mut union) = (0usize, 0usize);
    let x0 = (-dx).min(0);
    let y0 = (-dy).min(0);
    let x1 = (a.width() as i32).max(b.width() as i32 - dx);
    let y1 = (a.height() as i32).max(b.height() as i32 - dy);
    let at = |img: &ImageItem, x: i32, y: i32| x >= 0 && y >= 0 && (x as usize) < img.width() && (y as usize) < img.height() && img.top_layer_at(x as usize, y as usize).is_some();
    for y in y0..y1 {
        for x in x0..x1 {
            let (p, q) = (at(a, x, y), at(b, x + dx, y + dy));
            inter += (p && q) as usize;
            union += (p || q) as usize;
        }
    }
    if union == 0 { 1.0 } else { inter as f32 / union as f32 }
}

/// Mask faults of the base layer (and flattened layers).
pub fn mask_errors(img: &ImageItem, style: &StyleSheet) -> Vec<Finding> {
    let mut out = Vec::new();
    let (w, h) = (img.width(), img.height());
    let f = img.flattened();
    if f.mask.is_none() {
        return out;
    }
    let solid = |x: i32, y: i32| x >= 0 && y >= 0 && (x as usize) < w && (y as usize) < h && f.opaque(x as usize, y as usize);
    let inked = |x: i32, y: i32| x >= 0 && y >= 0 && (x as usize) < w && (y as usize) < h && f.pixel(x as usize, y as usize);
    for y in 0..h as i32 {
        for x in 0..w as i32 {
            let (ux, uy) = (x as usize, y as usize);
            let n4 = [(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)];
            if f.pixel(ux, uy) && !f.opaque(ux, uy) {
                out.push(Finding {
                    check: "mask-leak",
                    severity: Severity::Error,
                    item: img.name.clone(),
                    place: Place::Pixel { x: ux, y: uy },
                    message: "ink where the mask is transparent: it is ORed onto the background".into(),
                });
            }
            if !solid(x, y) && x > 0 && y > 0 && x < w as i32 - 1 && y < h as i32 - 1 && n4.iter().all(|&(a, b)| solid(a, b)) {
                out.push(Finding {
                    check: "pinhole",
                    severity: Severity::Warn,
                    item: img.name.clone(),
                    place: Place::Pixel { x: ux, y: uy },
                    message: "a one-pixel hole in the mask shows the background through the sprite".into(),
                });
            }
            if solid(x, y) && !f.pixel(ux, uy) {
                let near_ink = (-2..=2).any(|dy| (-2..=2).any(|dx| inked(x + dx, y + dy)));
                if !near_ink {
                    out.push(Finding {
                        check: "stray-mask",
                        severity: Severity::Info,
                        item: img.name.clone(),
                        place: Place::Pixel { x: ux, y: uy },
                        message: "opaque paper far from any ink (a block of background colour)".into(),
                    });
                }
            }
            if style.outline.as_deref() == Some("mask") && f.pixel(ux, uy) && n4.iter().any(|&(a, b)| !solid(a, b)) {
                out.push(Finding {
                    check: "no-outline",
                    severity: Severity::Info,
                    item: img.name.clone(),
                    place: Place::Pixel { x: ux, y: uy },
                    message: "ink touches the background: the style sheet asks for a paper outline".into(),
                });
            }
        }
    }
    out
}

/// Changes between consecutive frames of an animation.
pub fn frame_change(doc: &Document, anim: &AnimItem) -> (Vec<Finding>, f32) {
    let spans = anim.spans();
    let mut out = Vec::new();
    let mut shares = Vec::new();
    let mut pairs: Vec<(String, String)> = spans.windows(2).map(|w| (w[0].1.clone(), w[1].1.clone())).collect();
    // A loop back to the start is a change too.
    if let Some((start, _)) = anim.loop_range()
        && let (Some(last), Some(first)) = (spans.last(), spans.iter().find(|s| s.2 >= start))
        && spans.len() > 1
    {
        pairs.push((last.1.clone(), first.1.clone()));
    }
    for (a, b) in pairs {
        let (Some(ia), Some(ib)) = (doc.image(&a), doc.image(&b)) else { continue };
        if a == b {
            continue;
        }
        let (w, h) = (ia.width().max(ib.width()), ia.height().max(ib.height()));
        let px = |img: &ImageItem, x: usize, y: usize| -> (bool, bool) {
            if x < img.width() && y < img.height() { (img.top_layer_at(x, y).is_some(), img.ink_at(x, y)) } else { (false, false) }
        };
        let mut changed = 0;
        for y in 0..h {
            for x in 0..w {
                changed += (px(ia, x, y) != px(ib, x, y)) as usize;
            }
        }
        let share = changed as f32 / (w * h).max(1) as f32;
        shares.push(share);
        let place = Place::Frames { from: a.clone(), to: b.clone() };
        if changed == 0 {
            out.push(Finding { check: "duplicate-frame", severity: Severity::Info, item: anim.name.clone(), place: place.clone(), message: format!("{a} and {b} are the same picture") });
        } else if share > 0.5 {
            out.push(Finding {
                check: "frame-jump",
                severity: Severity::Warn,
                item: anim.name.clone(),
                place: place.clone(),
                message: format!("{:.0}% of the pixels change: it will read as a jump, not motion", 100.0 * share),
            });
        }
        let drift = (ia.geom.hot_x as i32 - ib.geom.hot_x as i32).abs() + (ia.geom.hot_y as i32 - ib.geom.hot_y as i32).abs();
        if drift > 2 {
            out.push(Finding {
                check: "hotspot-drift",
                severity: Severity::Warn,
                item: anim.name.clone(),
                place,
                message: format!("the hotspot moves {drift} pixels between {a} and {b}: the sprite will jitter"),
            });
        }
    }
    let mean = if shares.is_empty() { 0.0 } else { shares.iter().sum::<f32>() / shares.len() as f32 };
    (out, mean)
}

/// Every check on one item (an animation also checks its frames).
pub fn critique(doc: &Document, name: &str, target: Target, style: &StyleSheet) -> Result<Critique, String> {
    let it = doc.get(name).ok_or_else(|| format!("no item {name}"))?;
    let (ink, paper) = (style.ink_or_default(), style.paper_or_default());
    let mut c = Critique::default();
    let image = |img: &ImageItem, c: &mut Critique| {
        let (f, cells) = clash(img, target, ink, paper, 0);
        c.scores.clash_cells += f.len();
        c.scores.cells += cells;
        c.findings.extend(f);
        let (f, contrast) = legibility(img, ink, paper);
        c.scores.lone_pixels += f.iter().filter(|x| x.check == "lone-pixel").count();
        c.scores.contrast = if c.scores.contrast == 0.0 { contrast } else { c.scores.contrast.min(contrast) };
        c.findings.extend(f);
        let (area, compact, holes, at) = silhouette(img);
        c.scores.silhouette_area = c.scores.silhouette_area.max(area);
        c.scores.silhouette_compactness = if c.scores.silhouette_compactness == 0.0 { compact } else { c.scores.silhouette_compactness.min(compact) };
        c.scores.holes += holes;
        for (x, y) in at {
            c.findings.push(Finding {
                check: "silhouette",
                severity: Severity::Info,
                item: img.name.clone(),
                place: Place::Pixel { x, y },
                message: "a hole in the silhouette (fine if meant: it shows the background)".into(),
            });
        }
        if area > 0.0 && compact > 0.85 {
            c.findings.push(Finding {
                check: "silhouette",
                severity: Severity::Info,
                item: img.name.clone(),
                place: Place::Item,
                message: format!("a compact blob (compactness {compact:.2}): limbs or a distinct outline read better at 1x"),
            });
        }
        let m = mask_errors(img, style);
        c.scores.mask_errors += m.iter().filter(|f| f.check == "mask-leak" || f.check == "pinhole").count();
        c.findings.extend(m);
    };
    match it {
        Item::Image(img) => image(img, &mut c),
        Item::Anim(a) => {
            let mut seen = BTreeSet::new();
            for (_, n, _, _) in a.spans() {
                if seen.insert(n.clone())
                    && let Some(img) = doc.image(&n)
                {
                    image(img, &mut c);
                }
            }
            let (f, mean) = frame_change(doc, a);
            c.scores.frame_change = mean;
            c.findings.extend(f);
        }
        Item::Tiles(t) => {
            for (k, tile) in t.tiles.iter().enumerate() {
                let mut img = ImageItem::from_sprite(&format!("{}_{k}", t.name), tile.sprite.clone(), false);
                if let Some(a) = &tile.sprite.attrs {
                    img.attrs = Some(AttrPlane { cell_h: 8, cols: tile.sprite.cell_columns(), rows: tile.sprite.cell_rows(), bytes: a.clone() });
                }
                image(&img, &mut c);
            }
        }
        Item::Screen(s) => {
            let mut img = ImageItem::from_sprite(&s.name, zx_gfx::Sprite::from_bitmap(&s.bitmap, 0, 0, s.bitmap.width, s.bitmap.height).map_err(|e| e.to_string())?, false);
            img.attrs = Some(crate::text::plane_of(&s.bitmap));
            let (f, cells) = clash(&img, target, ink, paper, 0);
            c.scores.clash_cells = f.len();
            c.scores.cells = cells;
            c.findings.extend(f);
        }
        Item::Font(f) => {
            for (k, g) in f.font.glyphs.iter().enumerate() {
                let mut s = zx_gfx::Sprite::new(8, 8);
                for (y, b) in g.iter().enumerate() {
                    for x in 0..8 {
                        s.set_pixel(x, y, b & (0x80 >> x) != 0);
                    }
                }
                let img = ImageItem::from_sprite(&format!("{}_{}", f.name, k + f.font.first as usize), s, false);
                let (fs, _) = legibility(&img, ink, paper);
                c.scores.lone_pixels += fs.iter().filter(|x| x.check == "lone-pixel").count();
                c.findings.extend(fs.into_iter().filter(|x| x.check == "lone-pixel"));
            }
            c.scores.contrast = contrast(ink, paper);
        }
        Item::Stub(_) => {}
    }
    c.findings.sort_by_key(|f| std::cmp::Reverse(f.severity));
    Ok(c)
}

#[cfg(test)]
mod tests {
    use super::*;
    use zx_gfx::Sprite;

    #[test]
    fn clash_counts_cells() {
        // Two inks in one 8x8 cell clash on the 48K but not in 8x1 cells
        // when they are on different lines.
        let mut img = ImageItem::from_sprite("c", Sprite::from_ascii(&["########", "........", "########"]), false);
        let mut top = Layer::empty("red", 8, 3);
        for x in 0..8 {
            top.sprite.set_pixel(x, 0, true);
            top.sprite.set_opaque(x, 0, true);
        }
        top.ink = Some(2);
        img.layers.push(top);
        let (f, cells) = clash(&img, Target::Zx48, 7, 0, 0);
        assert_eq!((f.len(), cells), (1, 1));
        assert!(f[0].message.contains("2 inks"));
        let (f, cells) = clash(&img, Target::TimexHiColour, 7, 0, 0);
        assert_eq!((f.len(), cells), (0, 3));
        // Bright and normal colours in one cell.
        let mut b = img.clone();
        b.layers[1].ink = Some(15);
        b.layers[0].ink = Some(7);
        let (f, _) = clash(&b, Target::TimexHiColour, 7, 0, 0);
        assert!(f.is_empty(), "different lines");
        let (f, _) = clash(&b, Target::Zx48, 7, 0, 0);
        assert!(f[0].message.contains("BRIGHT"));
    }

    #[test]
    fn legibility_silhouette_and_mask() {
        let img = ImageItem::from_sprite("l", Sprite::from_ascii(&["#.......", "........", "...##...", "...##..."]), false);
        let (f, contrast) = legibility(&img, 7, 0);
        assert_eq!(f.iter().filter(|x| x.check == "lone-pixel").count(), 1);
        assert!(contrast > 10.0);
        let (f, _) = legibility(&img, 1, 0);
        assert!(f.iter().any(|x| x.check == "low-contrast"), "blue on black");
        // A ring: one hole.
        let ring = ImageItem::from_sprite("r", Sprite::from_ascii(&[" ### ", "#   #", "# # #", "#   #", " ### "]), false);
        let (_, _, holes, _) = silhouette(&ring);
        assert_eq!(holes, 1, "the inside of the ring (the dot splits nothing: it is 4-connected round)");
        let solid = ImageItem::from_sprite("s", Sprite::from_ascii(&["####", "####", "####", "####"]), false);
        assert_eq!(silhouette(&solid).0, 1.0);
        assert!((silhouette_overlap(&solid, &solid) - 1.0).abs() < 1e-6);
        // Ink where the mask is transparent leaks.
        let mut leak = ImageItem::from_sprite("m", Sprite::from_ascii(&["### ", "#.# ", "### "]), false);
        leak.layers[0].sprite.set_pixel(3, 1, true);
        let m = mask_errors(&leak, &StyleSheet::default());
        assert_eq!(m.iter().filter(|f| f.check == "mask-leak").count(), 1);
        let mut pin = ImageItem::from_sprite("p", Sprite::from_ascii(&["###", "# #", "###"]), false);
        pin.layers[0].sprite.set_opaque(1, 1, false);
        assert_eq!(mask_errors(&pin, &StyleSheet::default()).iter().filter(|f| f.check == "pinhole").count(), 1);
    }

    #[test]
    fn frames_change() {
        let a = ImageItem::from_sprite("a", Sprite::from_ascii(&["##..", "##.."]), false);
        let mut b = a.clone();
        b.name = "b".into();
        let mut c = ImageItem::from_sprite("c", Sprite::from_ascii(&["..##", "..##"]), false);
        c.geom.hot_x += 5;
        let mut doc = Document::default();
        doc.items.push(Item::Image(a));
        doc.items.push(Item::Image(b));
        doc.items.push(Item::Image(c));
        let anim = AnimItem::new("run", vec![zx_gfx::anim::Step::Show("a".into(), 4), zx_gfx::anim::Step::Show("b".into(), 4), zx_gfx::anim::Step::Show("c".into(), 4), zx_gfx::anim::Step::Goto(0)]);
        doc.items.push(Item::Anim(anim));
        let r = critique(&doc, "run", Target::Zx48, &StyleSheet::default()).unwrap();
        let checks: Vec<&str> = r.findings.iter().map(|f| f.check).collect();
        assert!(checks.contains(&"duplicate-frame"), "{checks:?}");
        assert!(checks.contains(&"frame-jump"), "{checks:?}");
        assert!(checks.contains(&"hotspot-drift"), "{checks:?}");
        assert!(r.scores.frame_change > 0.3);
        assert!(r.to_text(50).contains("duplicate-frame"));
    }
}
