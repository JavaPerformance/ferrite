//! The asset text format: one item a line, `#` comments, pixel rows
//! between bars. Saving an unchanged document writes the same text, so
//! files diff and merge well.
//!
//! Format 1 is K3's `.anim` format (`zx_gfx::anim`): images and step
//! lists. It is read by `AnimFile::parse` itself and, while a document
//! uses nothing newer, written as format 1 (`AnimFile::parse` reads what
//! the studio writes, so K3's build is unchanged). Every part of a file
//! that an edit did not change is written back as it was read
//! ([`Sources`]): comments, blank lines and hand-made rows survive, and
//! an unchanged file is written byte for byte. Format 2 adds:
//!
//! ```text
//! format 2
//! target 48k                    the machine the source is authored for
//! export gfx/hero.asm prefix gfx_   where save writes the assembler
//! bank 3                        the RAM bank the build puts it in
//!
//! image hero 16 16 hot 8 8 box -6 -7 12 15 shifts 8 outline paper 0 ink 7
//! |      ##        |            the base layer: # ink, . paper,
//! ...                            space transparent
//! layer cape ink 2 [hidden]     more layers over the base, each its colour
//! |      ...       |
//! attrs 8                       explicit attributes, cells 8 (2, 1) high
//! : 47 47                       one line a cell row, hex
//! ref sketch.png at -4 0 opacity 40 [hidden]   a reference picture
//!
//! anim walk fps 25              steps as format 1, then keyframe tracks
//! show hero 4
//! loop 0
//! track bob y
//! key 0 0 inout
//! key 8 -2 inout
//!
//! tiles hive 8 8                tile sets: each tile's rows, flags, attrs
//! tile flags solid
//! |########|  (8 rows)
//!
//! font digits first 48 count 10 glyph rows (blank glyphs left out)
//! glyph 48
//! |..####..|  (8 rows)
//!
//! screen title standard         standard, hicolour, hires (512 wide), ulaplus
//! |....|  (192 rows)
//! attrs 8
//! : ... (24 lines of 32)
//! palette                       ulaplus: 64 entries, GRB 3:3:2
//! : ...
//!
//! map level1 32 24              later editors' items (map, iso, vector):
//! ~ anything                    their `~` lines are kept as written
//! ```

use std::fmt::Write as _;

use zx_gfx::anim::{AnimFile, Step};
use zx_gfx::{Attr, Bitmap, Font, MaskKind, Sprite};

use crate::model::*;
use crate::target::Target;

fn num<T: std::str::FromStr>(w: Option<&str>, what: &str, line: usize) -> Result<T, String> {
    let w = w.ok_or_else(|| format!("line {line}: {what} missing"))?;
    w.parse().map_err(|_| format!("line {line}: {what}: '{w}' is not a number in range"))
}

/// Where pixel rows go.
#[derive(Clone, Copy)]
enum Rows {
    None,
    Layer(usize, usize),
    Tile(usize, usize),
    Glyph(usize, u8),
    Screen(usize),
}

/// Where hex lines go.
#[derive(Clone, Copy)]
enum Hex {
    None,
    ImageAttrs(usize, usize),
    TileAttrs(usize, usize),
    ScreenAttrs(usize, usize),
    Palette(usize),
}

struct Reader {
    doc: Document,
    rows: Vec<String>,
    rows_to: Rows,
    rows_line: usize,
    hex: Vec<u8>,
    hex_to: Hex,
    hex_line: usize,
    /// The item `~`, `layer`, `track`... lines belong to.
    open: Option<usize>,
}

impl Reader {
    fn flush(&mut self) -> Result<(), String> {
        let rows = std::mem::take(&mut self.rows);
        let line = self.rows_line;
        match self.rows_to {
            Rows::None => {}
            Rows::Layer(i, l) => {
                let Item::Image(img) = &mut self.doc.items[i] else { unreachable!() };
                let (w, h) = (img.layers[l].sprite.width, img.layers[l].sprite.height);
                let s = sprite_of(&rows, w, h, line, &format!("image {}", img.name))?;
                img.layers[l].sprite = s;
                if l == 0 && img.outline {
                    img.layers[0].sprite.generate_mask(MaskKind::Outline);
                }
            }
            Rows::Tile(i, k) => {
                let Item::Tiles(t) = &mut self.doc.items[i] else { unreachable!() };
                let mut s = sprite_of(&rows, t.w, t.h, line, &format!("tiles {} tile {k}", t.name))?;
                s.attrs = t.tiles[k].sprite.attrs.take();
                t.tiles[k].sprite = s;
            }
            Rows::Glyph(i, code) => {
                let Item::Font(f) = &mut self.doc.items[i] else { unreachable!() };
                let s = sprite_of(&rows, 8, 8, line, &format!("font {} glyph {code}", f.name))?;
                let g = f.font.glyph_mut(code).ok_or_else(|| format!("line {line}: glyph {code} is outside the font"))?;
                for (y, b) in g.iter_mut().enumerate() {
                    *b = s.data[y];
                }
            }
            Rows::Screen(i) => {
                let Item::Screen(sc) = &mut self.doc.items[i] else { unreachable!() };
                let (w, h) = (sc.bitmap.width, sc.bitmap.height);
                if rows.len() != h {
                    return Err(format!("line {line}: screen {}: {} rows, {h} expected", sc.name, rows.len()));
                }
                for (y, r) in rows.iter().enumerate() {
                    let chars: Vec<char> = r.chars().collect();
                    if chars.len() > w {
                        return Err(format!("line {}: screen {}: a row wider than {w}", line + y, sc.name));
                    }
                    for (x, c) in chars.iter().enumerate() {
                        sc.bitmap.set_pixel(x, y, matches!(c, '#' | 'X' | '1' | '*'));
                    }
                }
            }
        }
        self.rows_to = Rows::None;
        let hex = std::mem::take(&mut self.hex);
        let line = self.hex_line;
        match self.hex_to {
            Hex::None => {}
            Hex::ImageAttrs(i, cell_h) => {
                let Item::Image(img) = &mut self.doc.items[i] else { unreachable!() };
                let mut a = AttrPlane::new(img.width(), img.height(), cell_h, 0);
                if hex.len() != a.bytes.len() {
                    return Err(format!("line {line}: image {} attrs: {} bytes, {} expected", img.name, hex.len(), a.bytes.len()));
                }
                a.bytes = hex;
                img.attrs = Some(a);
            }
            Hex::TileAttrs(i, k) => {
                let Item::Tiles(t) = &mut self.doc.items[i] else { unreachable!() };
                let s = &mut t.tiles[k].sprite;
                let n = s.cell_columns() * s.cell_rows();
                if hex.len() != n {
                    return Err(format!("line {line}: tiles {} tile {k} attrs: {} bytes, {n} expected", t.name, hex.len()));
                }
                s.attrs = Some(hex);
            }
            Hex::ScreenAttrs(i, cell_h) => {
                let Item::Screen(sc) = &mut self.doc.items[i] else { unreachable!() };
                if cell_h != sc.bitmap.cell_height {
                    return Err(format!("line {line}: screen {}: attrs {cell_h}, the mode has cells {} high", sc.name, sc.bitmap.cell_height));
                }
                if hex.len() != sc.bitmap.attrs.len() {
                    return Err(format!("line {line}: screen {} attrs: {} bytes, {} expected", sc.name, hex.len(), sc.bitmap.attrs.len()));
                }
                sc.bitmap.attrs = hex;
            }
            Hex::Palette(i) => {
                let Item::Screen(sc) = &mut self.doc.items[i] else { unreachable!() };
                let p: [u8; 64] = hex.try_into().map_err(|v: Vec<u8>| format!("line {line}: palette: {} entries, 64 expected", v.len()))?;
                sc.palette = Some(p);
            }
        }
        self.hex_to = Hex::None;
        Ok(())
    }

    fn push(&mut self, it: Item, line: usize) -> Result<usize, String> {
        if self.doc.get(it.name()).is_some() {
            return Err(format!("line {line}: two items are called {}", it.name()));
        }
        if !valid_name(it.name()) {
            return Err(format!("line {line}: '{}': a name is letters, digits and _, not starting with a digit", it.name()));
        }
        self.doc.items.push(it);
        self.open = Some(self.doc.items.len() - 1);
        Ok(self.doc.items.len() - 1)
    }

    fn open_kind(&self, k: Kind) -> Option<usize> {
        self.open.filter(|&i| self.doc.items[i].kind() == k)
    }
}

/// Pixel rows to a `w` x `h` sprite (short rows padded transparent).
fn sprite_of(rows: &[String], w: usize, h: usize, line: usize, what: &str) -> Result<Sprite, String> {
    if rows.len() != h {
        return Err(format!("line {line}: {what}: {} rows, {h} expected", rows.len()));
    }
    let refs: Vec<&str> = rows.iter().map(String::as_str).collect();
    let mut s = Sprite::from_ascii(&refs);
    if s.width > w {
        return Err(format!("line {line}: {what}: rows are wider than {w}"));
    }
    if s.width < w {
        let had_mask = s.mask.is_some();
        s = s.padded(0, 0, w - s.width, 0);
        if !had_mask {
            // Padding adds transparent pixels only where rows were short.
            s.mask = None;
            for (y, r) in rows.iter().enumerate() {
                for x in r.chars().count()..w {
                    s.set_opaque(x, y, false);
                }
            }
        }
    }
    s.height = h;
    Ok(s)
}

fn hex_bytes(t: &str, line: usize) -> Result<Vec<u8>, String> {
    t.split_whitespace()
        .map(|w| u8::from_str_radix(w.trim_start_matches('$'), 16).map_err(|_| format!("line {line}: '{w}' is not a hex byte")))
        .collect()
}

/// Read an asset document (format 1 or 2).
pub fn parse(text: &str) -> Result<Document, String> {
    let declared = declared_format(text)?;
    let mut doc = match declared {
        Some(v) if v >= 2 => parse2(text),
        Some(_) => AnimFile::parse(text).map(|f| Document::from_anim_file(&f)),
        None => match AnimFile::parse(text) {
            Ok(f) => Ok(Document::from_anim_file(&f)),
            // No format line and not format 1: format 2 without its line?
            Err(e1) => parse2(text).map_err(|_| e1),
        },
    }?;
    doc.sources = Sources::of(&doc, text);
    Ok(doc)
}

/// The text a document was read from, cut into its parts: what comes
/// before the first item, and each item's lines (with the blank and
/// comment lines before it). [`Document::to_text`] writes a part as it
/// was while what it says is unchanged, so hand-made layout and comments
/// survive a save and a diff shows only what changed.
///
/// Not part of a document's value: two documents that differ only in
/// their sources are equal.
#[derive(Clone, Debug, Default)]
pub struct Sources {
    prelude: Option<(Prelude, String)>,
    /// The item as read, the lines before it, its own lines.
    items: Vec<(Item, String, String)>,
    /// After the last item.
    tail: String,
}

impl PartialEq for Sources {
    fn eq(&self, _: &Sources) -> bool {
        true
    }
}

/// What the text before the first item says.
#[derive(Clone, Debug, PartialEq)]
struct Prelude {
    format: u32,
    header: Vec<String>,
    target: Option<Target>,
    export: Option<Export>,
    bank: Option<u8>,
}

impl Prelude {
    fn of(d: &Document) -> Prelude {
        Prelude { format: d.written_format(), header: d.header.clone(), target: d.target, export: d.export.clone(), bank: d.bank }
    }
}

/// The name of the item a line starts, if it starts one.
fn item_start(line: &str) -> Option<&str> {
    if line.starts_with(|c: char| c.is_whitespace() || c == '|' || c == '~' || c == ':' || c == '#') {
        return None;
    }
    let mut w = line.split_whitespace();
    Kind::from_word(w.next()?)?;
    w.next()
}

fn is_filler(line: &str) -> bool {
    let t = line.trim();
    t.is_empty() || t.starts_with('#')
}

impl Sources {
    fn of(doc: &Document, text: &str) -> Sources {
        let lines: Vec<&str> = text.split_inclusive('\n').collect();
        let starts: Vec<usize> = (0..lines.len()).filter(|&i| item_start(lines[i]).is_some()).collect();
        // Blank and comment lines just before `end` (a lead) start here.
        let lead_from = |lo: usize, end: usize| {
            let mut i = end;
            while i > lo && is_filler(lines[i - 1]) {
                i -= 1;
            }
            i
        };
        let Some(&first) = starts.first() else {
            return Sources { prelude: Some((Prelude::of(doc), text.to_string())), items: Vec::new(), tail: String::new() };
        };
        let mut lead_start = lead_from(0, first);
        // Without a format line, the comments before the first item are
        // the document's header: they belong to the prelude.
        if lines[..first].iter().all(|l| is_filler(l)) {
            lead_start = first;
        }
        let prelude = lines[..lead_start].concat();
        let mut items = Vec::new();
        let mut tail = String::new();
        for (k, &s) in starts.iter().enumerate() {
            let next = starts.get(k + 1).copied().unwrap_or(lines.len());
            let body_end = lead_from(s + 1, next);
            let lead = lines[lead_start..s].concat();
            let body = lines[s..body_end].concat();
            if let Some(name) = item_start(lines[s])
                && let Some(it) = doc.get(name)
            {
                items.push((it.clone(), lead, body));
            }
            lead_start = body_end;
            if k + 1 == starts.len() {
                tail = lines[body_end..].concat();
            }
        }
        Sources { prelude: Some((Prelude::of(doc), prelude)), items, tail }
    }
}

/// The `format N` line, if any (refusing versions this crate does not know).
fn declared_format(text: &str) -> Result<Option<u32>, String> {
    for (n, raw) in text.lines().enumerate() {
        let t = raw.split('#').next().unwrap_or("").trim();
        if t.is_empty() || raw.trim_start().starts_with('|') {
            continue;
        }
        let mut w = t.split_whitespace();
        if w.next() == Some("format") {
            let v: u32 = num(w.next(), "format", n + 1)?;
            if v == 0 || v > crate::FORMAT {
                return Err(format!("line {}: format {v}: this studio reads format 1 to {}", n + 1, crate::FORMAT));
            }
            return Ok(Some(v));
        }
        return Ok(None);
    }
    Ok(None)
}

fn parse2(text: &str) -> Result<Document, String> {
    let mut r = Reader {
        doc: Document { format: 2, ..Document::default() },
        rows: Vec::new(),
        rows_to: Rows::None,
        rows_line: 0,
        hex: Vec::new(),
        hex_to: Hex::None,
        hex_line: 0,
        open: None,
    };
    let mut seen_item = false;
    for (n, raw) in text.lines().enumerate() {
        let line = n + 1;
        if let Some(row) = raw.trim_start().strip_prefix('|') {
            if matches!(r.rows_to, Rows::None) {
                return Err(format!("line {line}: a pixel row outside an image, tile, glyph or screen"));
            }
            if r.rows.is_empty() {
                r.rows_line = line;
            }
            r.rows.push(row.strip_suffix('|').unwrap_or(row).to_string());
            continue;
        }
        if let Some(rest) = raw.trim_start().strip_prefix('~') {
            let Some(i) = r.open.filter(|&i| matches!(r.doc.items[i], Item::Stub(_))) else {
                return Err(format!("line {line}: a ~ line outside a map, iso or vector item"));
            };
            if let Item::Stub(s) = &mut r.doc.items[i] {
                s.lines.push(rest.strip_prefix(' ').unwrap_or(rest).to_string());
            }
            continue;
        }
        let t = raw.split('#').next().unwrap_or("").trim();
        if let Some(rest) = t.strip_prefix(':') {
            if matches!(r.hex_to, Hex::None) {
                return Err(format!("line {line}: a ':' line outside attrs or a palette"));
            }
            if r.hex.is_empty() {
                r.hex_line = line;
            }
            let b = hex_bytes(rest, line)?;
            r.hex.extend(b);
            continue;
        }
        if t.is_empty() {
            if !seen_item && (raw.trim_start().starts_with('#') || !r.doc.header.is_empty()) {
                r.doc.header.push(raw.trim_end().to_string());
            }
            continue;
        }
        r.flush()?;
        seen_item = true;
        let mut w = t.split_whitespace().peekable();
        let word = w.next().expect("a word");
        match word {
            "format" => {
                let v: u32 = num(w.next(), "format", line)?;
                r.doc.format = v;
            }
            "target" => {
                let v = w.next().ok_or(format!("line {line}: target: which"))?;
                r.doc.target = Some(Target::from_word(v).ok_or(format!("line {line}: target '{v}': {}", Target::words()))?);
            }
            "export" => {
                let path = w.next().ok_or(format!("line {line}: export: a path"))?.to_string();
                let mut prefix = "gfx_".to_string();
                if w.next() == Some("prefix") {
                    prefix = w.next().unwrap_or("").to_string();
                }
                r.doc.export = Some(Export { path, prefix });
            }
            "bank" => r.doc.bank = Some(num(w.next(), "bank", line)?),
            "image" => {
                let name = w.next().ok_or(format!("line {line}: image: a name"))?.to_string();
                if w.peek() == Some(&"mirror") {
                    w.next();
                    let of = w.next().ok_or(format!("line {line}: image {name} mirror: of which image"))?;
                    let src = r.doc.image(of).ok_or(format!("line {line}: image {name}: no image {of} above"))?;
                    let mut img = src.flipped_h();
                    img.name = name;
                    img.mirror_of = Some(of.to_string());
                    img.outline = false;
                    img.refs.clear();
                    r.push(Item::Image(img), line)?;
                    continue;
                }
                let iw: usize = num(w.next(), "width", line)?;
                let ih: usize = num(w.next(), "height", line)?;
                if !(1..=MAX_W).contains(&iw) || !(1..=MAX_H).contains(&ih) {
                    return Err(format!("line {line}: image {name}: {iw}x{ih} (1-{MAX_W} x 1-{MAX_H})"));
                }
                let mut img = ImageItem::from_sprite(&name, Sprite::new(iw, ih), false);
                img.geom = crate::model::centred(iw, ih);
                while let Some(k) = w.next() {
                    match k {
                        "hot" => {
                            img.geom.hot_x = num(w.next(), "hot x", line)?;
                            img.geom.hot_y = num(w.next(), "hot y", line)?;
                        }
                        "box" => {
                            img.geom.box_x = num(w.next(), "box x", line)?;
                            img.geom.box_y = num(w.next(), "box y", line)?;
                            img.geom.box_w = num(w.next(), "box width", line)?;
                            img.geom.box_h = num(w.next(), "box height", line)?;
                        }
                        "shifts" => {
                            img.shifts = num(w.next(), "shifts", line)?;
                            if ![2, 4, 8].contains(&img.shifts) {
                                return Err(format!("line {line}: shifts {} (2, 4 or 8)", img.shifts));
                            }
                        }
                        "outline" => img.outline = true,
                        "paper" => img.paper = Some(colour(w.next(), "paper", line, 7)?),
                        "ink" => img.layers[0].ink = Some(colour(w.next(), "ink", line, 15)?),
                        "base" => img.layers[0].name = w.next().ok_or(format!("line {line}: base: a layer name"))?.to_string(),
                        "hidden" => img.layers[0].visible = false,
                        _ => return Err(format!("line {line}: image: unknown word '{k}'")),
                    }
                }
                let i = r.push(Item::Image(img), line)?;
                r.rows_to = Rows::Layer(i, 0);
            }
            "layer" => {
                let i = r.open_kind(Kind::Image).ok_or(format!("line {line}: layer outside an image"))?;
                let name = w.next().ok_or(format!("line {line}: layer: a name"))?;
                let Item::Image(img) = &mut r.doc.items[i] else { unreachable!() };
                let mut l = Layer::empty(name, img.width(), img.height());
                while let Some(k) = w.next() {
                    match k {
                        "ink" => l.ink = Some(colour(w.next(), "ink", line, 15)?),
                        "hidden" => l.visible = false,
                        _ => return Err(format!("line {line}: layer: unknown word '{k}'")),
                    }
                }
                img.layers.push(l);
                r.rows_to = Rows::Layer(i, img.layers.len() - 1);
            }
            "ref" => {
                let i = r.open_kind(Kind::Image).ok_or(format!("line {line}: ref outside an image"))?;
                // The path runs to "at" (it may have spaces).
                let mut parts = Vec::new();
                while let Some(p) = w.next_if(|p| *p != "at") {
                    parts.push(p);
                }
                if parts.is_empty() {
                    return Err(format!("line {line}: ref: a path"));
                }
                let mut rf = RefImage { path: parts.join(" "), x: 0, y: 0, opacity: 50, visible: true };
                while let Some(k) = w.next() {
                    match k {
                        "at" => {
                            rf.x = num(w.next(), "ref x", line)?;
                            rf.y = num(w.next(), "ref y", line)?;
                        }
                        "opacity" => rf.opacity = num::<u8>(w.next(), "opacity", line)?.min(100),
                        "hidden" => rf.visible = false,
                        _ => return Err(format!("line {line}: ref: unknown word '{k}'")),
                    }
                }
                if let Item::Image(img) = &mut r.doc.items[i] {
                    img.refs.push(rf);
                }
            }
            "attrs" => {
                let cell_h: usize = num(w.next(), "cell height", line)?;
                if ![8, 2, 1].contains(&cell_h) {
                    return Err(format!("line {line}: attrs {cell_h}: cells are 8, 2 or 1 lines high"));
                }
                let i = r.open.ok_or(format!("line {line}: attrs outside an item"))?;
                r.hex_to = match &r.doc.items[i] {
                    Item::Image(_) => Hex::ImageAttrs(i, cell_h),
                    Item::Tiles(t) if !t.tiles.is_empty() && cell_h == 8 => Hex::TileAttrs(i, t.tiles.len() - 1),
                    Item::Screen(_) => Hex::ScreenAttrs(i, cell_h),
                    _ => return Err(format!("line {line}: attrs {cell_h} does not belong here")),
                };
                r.hex_line = line + 1;
            }
            "palette" => {
                let i = r.open_kind(Kind::Screen).ok_or(format!("line {line}: palette outside a screen"))?;
                r.hex_to = Hex::Palette(i);
                r.hex_line = line + 1;
            }
            "anim" => {
                let name = w.next().ok_or(format!("line {line}: anim: a name"))?;
                let mut a = AnimItem::new(name, Vec::new());
                while let Some(k) = w.next() {
                    match k {
                        "fps" => a.fps = num(w.next(), "fps", line)?,
                        _ => return Err(format!("line {line}: anim: unknown word '{k}'")),
                    }
                }
                r.push(Item::Anim(a), line)?;
            }
            "show" | "event" | "loop" | "goto" | "stop" | "hide" => {
                let i = r.open_kind(Kind::Anim).ok_or(format!("line {line}: {word} outside an anim"))?;
                let step = match word {
                    "show" => {
                        let img = w.next().ok_or(format!("line {line}: show: an image"))?.to_string();
                        let frames: u8 = num(w.next(), "frames", line)?;
                        if frames == 0 {
                            return Err(format!("line {line}: show {img} 0: at least 1 frame"));
                        }
                        Step::Show(img, frames)
                    }
                    "event" => Step::Event(num(w.next(), "event", line)?),
                    "loop" | "goto" => Step::Goto(num(w.next(), "step", line)?),
                    "stop" => Step::Stop,
                    _ => Step::Hide,
                };
                if let Item::Anim(a) = &mut r.doc.items[i] {
                    if !a.tracks.is_empty() {
                        return Err(format!("line {line}: {word} after a track: steps come first"));
                    }
                    a.steps.push(step);
                }
            }
            "track" => {
                let i = r.open_kind(Kind::Anim).ok_or(format!("line {line}: track outside an anim"))?;
                let name = w.next().ok_or(format!("line {line}: track: a name"))?.to_string();
                let kind = w.next().ok_or(format!("line {line}: track {name}: a kind (x, y, frame, colour...)"))?.to_string();
                if let Item::Anim(a) = &mut r.doc.items[i] {
                    a.tracks.push(Track { name, kind, keys: Vec::new() });
                }
            }
            "key" => {
                let i = r.open_kind(Kind::Anim).ok_or(format!("line {line}: key outside an anim"))?;
                let t: u32 = num(w.next(), "key time", line)?;
                let value = w.next().ok_or(format!("line {line}: key: a value"))?.to_string();
                let ease = match w.next() {
                    Some("cubic") => {
                        let mut h = [0i16; 4];
                        for v in &mut h {
                            *v = num(w.next(), "cubic handle (hundredths)", line)?;
                        }
                        Ease::Cubic(h[0], h[1], h[2], h[3])
                    }
                    Some(e) => Ease::from_word(e).ok_or(format!("line {line}: ease '{e}': hold, linear, in, out, inout or cubic X1 Y1 X2 Y2"))?,
                    None => Ease::Linear,
                };
                let Item::Anim(a) = &mut r.doc.items[i] else { unreachable!() };
                let tr = a.tracks.last_mut().ok_or(format!("line {line}: key before a track"))?;
                if tr.keys.last().is_some_and(|k| k.t >= t) {
                    return Err(format!("line {line}: key {t}: keys go in time order"));
                }
                tr.keys.push(Key { t, value, ease });
            }
            "tiles" => {
                let name = w.next().ok_or(format!("line {line}: tiles: a name"))?;
                let tw: usize = num(w.next(), "tile width", line)?;
                let th: usize = num(w.next(), "tile height", line)?;
                if !(1..=64).contains(&tw) || !(1..=64).contains(&th) {
                    return Err(format!("line {line}: tiles {name}: {tw}x{th} (1-64)"));
                }
                r.push(Item::Tiles(TilesItem { name: name.to_string(), w: tw, h: th, tiles: Vec::new() }), line)?;
            }
            "tile" => {
                let i = r.open_kind(Kind::Tiles).ok_or(format!("line {line}: tile outside tiles"))?;
                let mut flags = Vec::new();
                if w.next() == Some("flags") {
                    flags = w.next().unwrap_or("").split(',').filter(|s| !s.is_empty()).map(str::to_string).collect();
                }
                let Item::Tiles(t) = &mut r.doc.items[i] else { unreachable!() };
                t.tiles.push(Tile { sprite: Sprite::new(t.w, t.h), flags });
                r.rows_to = Rows::Tile(i, t.tiles.len() - 1);
            }
            "font" => {
                let name = w.next().ok_or(format!("line {line}: font: a name"))?;
                let (mut first, mut count) = (32u8, 96usize);
                while let Some(k) = w.next() {
                    match k {
                        "first" => first = num(w.next(), "first", line)?,
                        "count" => count = num(w.next(), "count", line)?,
                        _ => return Err(format!("line {line}: font: unknown word '{k}'")),
                    }
                }
                if count == 0 || first as usize + count > 256 {
                    return Err(format!("line {line}: font {name}: codes {first} + {count} go past 255"));
                }
                r.push(Item::Font(FontItem { name: name.to_string(), font: Font::blank(first, count) }), line)?;
            }
            "glyph" => {
                let i = r.open_kind(Kind::Font).ok_or(format!("line {line}: glyph outside a font"))?;
                let code: u8 = num(w.next(), "code", line)?;
                r.rows_to = Rows::Glyph(i, code);
            }
            "screen" => {
                let name = w.next().ok_or(format!("line {line}: screen: a name"))?;
                let m = w.next().unwrap_or("standard");
                let mode = ScreenMode::from_word(m).ok_or(format!("line {line}: screen mode '{m}': standard, hicolour, hires or ulaplus"))?;
                let mut sc = ScreenItem::new(name, mode);
                sc.palette = None;
                while let Some(k) = w.next() {
                    match k {
                        "ink" => sc.hires_ink = colour(w.next(), "ink", line, 7)?,
                        _ => return Err(format!("line {line}: screen: unknown word '{k}'")),
                    }
                }
                let i = r.push(Item::Screen(sc), line)?;
                r.rows_to = Rows::Screen(i);
            }
            w0 if Kind::from_word(w0).is_some_and(Kind::is_stub) => {
                let kind = Kind::from_word(w0).expect("a stub kind");
                let name = w.next().ok_or(format!("line {line}: {w0}: a name"))?;
                let args: Vec<&str> = w.collect();
                r.push(Item::Stub(StubItem { kind, name: name.to_string(), args: args.join(" "), lines: Vec::new() }), line)?;
            }
            _ => return Err(format!("line {line}: unknown word '{word}'")),
        }
    }
    r.flush()?;
    let mut doc = r.doc;
    while doc.header.last().is_some_and(|l| l.trim().is_empty()) {
        doc.header.pop();
    }
    // A UlaPlus screen without a palette line gets the default.
    for it in &mut doc.items {
        if let Item::Screen(s) = it
            && s.mode == ScreenMode::UlaPlus
            && s.palette.is_none()
        {
            s.palette = Some(crate::target::default_ulaplus_palette());
        }
        // An outline mask comes from every layer's ink.
        if let Item::Image(img) = it
            && img.outline
            && img.mirror_of.is_none()
        {
            img.fix_outline();
        }
    }
    doc.refresh_mirrors();
    doc.check()?;
    Ok(doc)
}

fn colour(w: Option<&str>, what: &str, line: usize, max: u8) -> Result<u8, String> {
    let v: u8 = num(w, what, line)?;
    if v > max {
        return Err(format!("line {line}: {what} {v}: 0-{max}"));
    }
    Ok(v)
}

fn hex_line(out: &mut String, bytes: &[u8]) {
    let v: Vec<String> = bytes.iter().map(|b| format!("{b:02X}")).collect();
    let _ = writeln!(out, ": {}", v.join(" "));
}

fn rows_text(out: &mut String, s: &Sprite) {
    for r in s.to_ascii() {
        let _ = writeln!(out, "|{r}|");
    }
}

/// An outline image's rows as people write them: `#` ink, `.` only for
/// paper the ink encloses, space elsewhere (reading makes the outline
/// mask again, so nothing is lost).
fn outline_rows_text(out: &mut String, s: &Sprite) {
    let mut filled = s.clone();
    filled.mask = None;
    filled.generate_mask(MaskKind::Filled);
    for y in 0..s.height {
        let r: String = (0..s.width)
            .map(|x| if s.pixel(x, y) { '#' } else if filled.opaque(x, y) { '.' } else { ' ' })
            .collect();
        let _ = writeln!(out, "|{r}|");
    }
}

impl Document {
    /// The format `to_text` writes: 1 while a format-1 document still fits.
    pub fn written_format(&self) -> u32 {
        if self.format == 1 && self.fits_format1() { 1 } else { crate::FORMAT }
    }

    /// The document as text (what [`parse`] reads back). Unchanged
    /// documents write the same text.
    pub fn to_text(&self) -> String {
        let format = self.written_format();
        let mut out = String::new();
        match &self.sources.prelude {
            Some((p, text)) if *p == Prelude::of(self) => out += text,
            _ => {
                for l in &self.header {
                    let _ = writeln!(out, "{l}");
                }
                if !self.header.is_empty() {
                    out.push('\n');
                }
                let _ = writeln!(out, "format {format}");
                if let Some(t) = self.target {
                    let _ = writeln!(out, "target {}", t.word());
                }
                if let Some(e) = &self.export {
                    let _ = writeln!(out, "export {} prefix {}", e.path, e.prefix);
                }
                if let Some(b) = self.bank {
                    let _ = writeln!(out, "bank {b}");
                }
            }
        }
        for it in &self.items {
            match self.sources.items.iter().find(|(i, _, _)| i.name() == it.name()) {
                Some((was, lead, body)) => {
                    if !out.is_empty() && !out.ends_with('\n') {
                        out.push('\n');
                    }
                    out += lead;
                    if was == it {
                        out += body;
                    } else {
                        out += &item_text(it);
                    }
                }
                None => {
                    if !out.is_empty() && !out.ends_with('\n') {
                        out.push('\n');
                    }
                    if !out.is_empty() && !out.ends_with("\n\n") {
                        out.push('\n');
                    }
                    out += &item_text(it);
                }
            }
        }
        out += &self.sources.tail;
        out
    }
}

/// One item as text (what a proposal carries, and what the AI writes).
pub fn item_text(it: &Item) -> String {
    let mut out = String::new();
    match it {
        Item::Image(i) => {
            if let Some(of) = &i.mirror_of {
                let _ = writeln!(out, "image {} mirror {of}", i.name);
                return out;
            }
            let g = i.geom;
            let _ = write!(
                out,
                "image {} {} {} hot {} {} box {} {} {} {} shifts {}",
                i.name,
                i.width(),
                i.height(),
                g.hot_x,
                g.hot_y,
                g.box_x,
                g.box_y,
                g.box_w,
                g.box_h,
                i.shifts
            );
            if i.outline {
                out += " outline";
            }
            if let Some(p) = i.paper {
                let _ = write!(out, " paper {p}");
            }
            let base = &i.layers[0];
            if let Some(c) = base.ink {
                let _ = write!(out, " ink {c}");
            }
            if base.name != "base" {
                let _ = write!(out, " base {}", base.name);
            }
            if !base.visible {
                out += " hidden";
            }
            out.push('\n');
            if i.outline && i.layers.len() == 1 {
                outline_rows_text(&mut out, &base.sprite);
            } else {
                rows_text(&mut out, &base.sprite);
            }
            for l in &i.layers[1..] {
                let _ = write!(out, "layer {}", l.name);
                if let Some(c) = l.ink {
                    let _ = write!(out, " ink {c}");
                }
                if !l.visible {
                    out += " hidden";
                }
                out.push('\n');
                rows_text(&mut out, &l.sprite);
            }
            if let Some(a) = &i.attrs {
                let _ = writeln!(out, "attrs {}", a.cell_h);
                for row in a.bytes.chunks(a.cols.max(1)) {
                    hex_line(&mut out, row);
                }
            }
            for r in &i.refs {
                let _ = writeln!(out, "ref {} at {} {} opacity {}{}", r.path, r.x, r.y, r.opacity, if r.visible { "" } else { " hidden" });
            }
        }
        Item::Anim(a) => {
            let _ = write!(out, "anim {}", a.name);
            if a.fps != 50 {
                let _ = write!(out, " fps {}", a.fps);
            }
            out.push('\n');
            for s in &a.steps {
                let _ = match s {
                    Step::Show(n, f) => writeln!(out, "show {n} {f}"),
                    Step::Event(e) => writeln!(out, "event {e}"),
                    Step::Goto(n) => writeln!(out, "loop {n}"),
                    Step::Stop => writeln!(out, "stop"),
                    Step::Hide => writeln!(out, "hide"),
                };
            }
            for t in &a.tracks {
                let _ = writeln!(out, "track {} {}", t.name, t.kind);
                for k in &t.keys {
                    let _ = writeln!(out, "key {} {} {}", k.t, k.value, k.ease.text());
                }
            }
        }
        Item::Tiles(t) => {
            let _ = writeln!(out, "tiles {} {} {}", t.name, t.w, t.h);
            for tile in &t.tiles {
                if tile.flags.is_empty() {
                    out += "tile\n";
                } else {
                    let _ = writeln!(out, "tile flags {}", tile.flags.join(","));
                }
                rows_text(&mut out, &tile.sprite);
                if let Some(a) = &tile.sprite.attrs {
                    out += "attrs 8\n";
                    for row in a.chunks(tile.sprite.cell_columns().max(1)) {
                        hex_line(&mut out, row);
                    }
                }
            }
        }
        Item::Font(f) => {
            let _ = writeln!(out, "font {} first {} count {}", f.name, f.font.first, f.font.glyphs.len());
            for (k, g) in f.font.glyphs.iter().enumerate() {
                if g.iter().all(|b| *b == 0) {
                    continue;
                }
                let _ = writeln!(out, "glyph {}", f.font.first as usize + k);
                for b in g {
                    let r: String = (0..8).map(|x| if b & (0x80 >> x) != 0 { '#' } else { '.' }).collect();
                    let _ = writeln!(out, "|{r}|");
                }
            }
        }
        Item::Screen(s) => {
            let _ = write!(out, "screen {} {}", s.name, s.mode.word());
            if s.mode == ScreenMode::HiRes {
                let _ = write!(out, " ink {}", s.hires_ink);
            }
            out.push('\n');
            let b = &s.bitmap;
            for y in 0..b.height {
                let r: String = (0..b.width).map(|x| if b.pixel(x, y) { '#' } else { '.' }).collect();
                let _ = writeln!(out, "|{r}|");
            }
            if s.mode != ScreenMode::HiRes {
                let _ = writeln!(out, "attrs {}", b.cell_height);
                for row in b.attrs.chunks(b.stride().max(1)) {
                    hex_line(&mut out, row);
                }
            }
            if let Some(p) = &s.palette {
                out += "palette\n";
                for row in p.chunks(16) {
                    hex_line(&mut out, row);
                }
            }
        }
        Item::Stub(s) => {
            let _ = writeln!(out, "{} {}{}{}", s.kind.word(), s.name, if s.args.is_empty() { "" } else { " " }, s.args);
            for l in &s.lines {
                let _ = writeln!(out, "~ {l}");
            }
        }
    }
    out
}

/// Items written as text (format 2 item blocks, as `gfx_propose` takes
/// them) read in the context of a document: mirrors and shown images may
/// name the document's items.
pub fn parse_items(text: &str, context: &Document) -> Result<Vec<Item>, String> {
    let defined: Vec<String> = text
        .lines()
        .filter_map(|l| {
            let mut w = l.split('#').next().unwrap_or("").split_whitespace();
            let k = w.next()?;
            Kind::from_word(k).and(w.next()).map(str::to_string)
        })
        .collect();
    if defined.is_empty() {
        return Err("no items in the text (an item starts with image, anim, tiles, font or screen)".into());
    }
    // The document's images that the text's mirrors are made from.
    let mut pre = String::from("format 2\n");
    for l in text.lines() {
        let w: Vec<&str> = l.split('#').next().unwrap_or("").split_whitespace().collect();
        if let ["image", _, "mirror", of] = w[..]
            && !defined.iter().any(|d| d == of)
            && let Some(src) = context.image(of).filter(|s| s.mirror_of.is_none())
        {
            pre += "\n";
            pre += &item_text(&Item::Image(src.clone()));
        }
    }
    let skip = pre.lines().count();
    let mut d = parse2_unchecked(&format!("{pre}\n{text}")).map_err(|e| shift_line(&e, skip + 1))?;
    d.items.retain(|it| defined.iter().any(|n| n == it.name()));
    Ok(d.items)
}

fn parse2_unchecked(text: &str) -> Result<Document, String> {
    // Anim steps may show images of the target document that are not in
    // this text: add placeholders for every shown name, parse, drop them.
    let mut shown = Vec::new();
    for l in text.lines() {
        let mut w = l.split('#').next().unwrap_or("").split_whitespace();
        if w.next() == Some("show")
            && let Some(n) = w.next()
            && !shown.iter().any(|s: &String| s == n)
        {
            shown.push(n.to_string());
        }
    }
    let defined: std::collections::HashSet<String> = text
        .lines()
        .filter_map(|l| {
            let mut w = l.split_whitespace();
            (w.next() == Some("image")).then(|| w.next().map(str::to_string)).flatten()
        })
        .collect();
    let mut extra = String::new();
    let mut placeholders = Vec::new();
    for n in shown.iter().filter(|n| !defined.contains(*n) && valid_name(n)) {
        extra += &format!("\nimage {n} 1 1\n|.|\n");
        placeholders.push(n.clone());
    }
    let mut d = parse2(&format!("{text}{extra}"))?;
    d.items.retain(|it| !placeholders.iter().any(|p| p == it.name()));
    Ok(d)
}

fn shift_line(e: &str, by: usize) -> String {
    if let Some(rest) = e.strip_prefix("line ")
        && let Some((n, tail)) = rest.split_once(':')
        && let Ok(n) = n.parse::<usize>()
    {
        return format!("line {}:{tail}", n.saturating_sub(by).max(1));
    }
    e.to_string()
}

/// An attribute byte as words ("ink 2 paper 7 bright").
pub fn attr_words(a: u8) -> String {
    let at = Attr(a);
    format!("ink {} paper {}{}{}", at.ink(), at.paper(), if at.bright() { " bright" } else { "" }, if at.flash() { " flash" } else { "" })
}

/// A bitmap's attributes as a plane (for screens).
pub fn plane_of(b: &Bitmap) -> AttrPlane {
    AttrPlane { cell_h: b.cell_height, cols: b.stride(), rows: b.cell_rows(), bytes: b.attrs.clone() }
}
