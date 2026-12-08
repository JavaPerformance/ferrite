//! The pixel editor (stage U5.1): tile sets, fonts and screens on the
//! common canvas, the sprite panel (masks and pre-shifts) the Animation
//! editor shows under an image, the loading-screen preview and the image
//! converter. Every change goes through `Session::apply` as
//! `zx_assets::pixel` operations, the same ones the AI tools use.
//!
//! * Tile sets: the tiles as a grid to pick from (the canvas paints the
//!   picked one), add, copy and remove tiles, duplicates found with flips
//!   (and removed in one step), colours per cell with the colour tool.
//! * Fonts: the 96 glyphs to pick from, a sample text (fixed 8-pixel
//!   cells as the Kit prints, or proportional widths), the bytes.
//! * Screens: SCREEN$ in and out byte for byte, the loading preview (the
//!   ROM's line order and border stripes at tape speed or faster, from the
//!   tape the emulator would load) and loading it in the emulator.
//! * The converter: a PNG, JPEG or GIF to a screen with clash-aware
//!   dithering chosen per cell, a brightness and contrast pre-step, the
//!   machine's colour rules (48K 8x8, Timex 8x1, ULAplus palette), before
//!   and after side by side; it runs on a worker and reduces huge pictures
//!   first, so it never blocks the editor.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::time::Instant;

use egui::{Color32, RichText, Sense, vec2};
use zx_assets::model::{FontItem, ImageItem, Item, Kind, ScreenItem, ScreenMode, Tile, TilesItem};
use zx_assets::pixel::{self, Convert, Flip, Mask};
use zx_assets::Op;
use zx_gfx::loading::{self, Loading};
use zx_gfx::{Dither, Fit, Image};

use super::{Plugin, Session, canvas};
use crate::ui::studio::{CachedTexture, hash_of};
use crate::ui::theme::{self, Status};

/// What the central view shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    /// The canvas on the selected tile, glyph or screen.
    Edit,
    /// The image converter.
    Convert,
    /// The selected screen loading as from tape.
    Loading,
}

/// The loading preview's state.
pub struct LoadPreview {
    /// For this screen's bytes.
    key: u64,
    sim: Option<Loading>,
    scr: Vec<u8>,
    /// T-states from the header's pilot.
    pub t: u64,
    pub playing: bool,
    pub speed: u32,
    last: Option<Instant>,
    tex: CachedTexture,
}

impl Default for LoadPreview {
    fn default() -> LoadPreview {
        LoadPreview { key: u64::MAX, sim: None, scr: Vec::new(), t: 0, playing: false, speed: 1, last: None, tex: CachedTexture::default() }
    }
}

/// A conversion the worker finished.
struct Done {
    generation: u64,
    before: Image,
    result: Option<pixel::Converted>,
    error: Option<String>,
}

/// The image converter's state.
pub struct Converter {
    /// The picture's name and its pixels (already reduced).
    source: Option<(String, Arc<Image>)>,
    /// Its original size.
    source_size: (usize, usize),
    pub settings: Convert,
    generation: u64,
    requested: Option<(u64, Convert)>,
    rx: Option<Receiver<Done>>,
    pub result: Option<pixel::Converted>,
    /// The result's cells over the machine's colour rules (0 expected).
    pub clash: usize,
    before: Option<Image>,
    busy: bool,
    error: Option<String>,
    tex_before: CachedTexture,
    tex_after: CachedTexture,
    /// Show which method each cell uses.
    methods: bool,
    name: String,
}

impl Default for Converter {
    fn default() -> Converter {
        Converter {
            source: None,
            source_size: (0, 0),
            settings: Convert::default(),
            generation: 0,
            requested: None,
            rx: None,
            result: None,
            clash: 0,
            before: None,
            busy: false,
            error: None,
            tex_before: CachedTexture::default(),
            tex_after: CachedTexture::default(),
            methods: false,
            name: "picture".into(),
        }
    }
}

impl Converter {
    /// A picture to convert (decoded bytes; reduced here so the worker's
    /// time is bounded).
    pub fn set_source(&mut self, name: &str, img: Image) {
        self.source_size = (img.width, img.height);
        let stem = Path::new(name).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "picture".into());
        let clean: String = stem.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' }).collect();
        self.name = if clean.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) { clean } else { format!("pic_{clean}") };
        self.source = Some((name.to_string(), Arc::new(img.reduced(pixel::CONVERT_MAX_SIDE))));
        self.result = None;
        self.before = None;
        self.requested = None;
    }

    /// Start a conversion when the settings changed since the last one.
    fn request(&mut self, ctx: &egui::Context) {
        let Some((_, img)) = &self.source else { return };
        if self.requested.as_ref().is_some_and(|(_, c)| *c == self.settings) {
            return;
        }
        self.generation += 1;
        let (generation, img, settings, name) = (self.generation, img.clone(), self.settings.clone(), self.name.clone());
        self.requested = Some((generation, settings.clone()));
        self.busy = true;
        let (tx, rx) = channel();
        self.rx = Some(rx);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let before = before_picture(&img, settings.fit);
                let result = pixel::convert(&name, &img, &settings);
                (before, result)
            }));
            let d = match done {
                Ok((before, result)) => Done { generation, before, result: Some(result), error: None },
                Err(_) => Done { generation, before: Image::new(1, 1), result: None, error: Some("the conversion failed".into()) },
            };
            let _ = tx.send(d);
            ctx.request_repaint();
        });
    }

    /// Take a finished conversion (the latest only).
    pub fn poll(&mut self) {
        let Some(rx) = &self.rx else { return };
        let mut got = false;
        while let Ok(d) = rx.try_recv() {
            if d.generation == self.generation {
                self.busy = false;
                self.before = Some(d.before);
                self.error = d.error;
                if d.result.is_some() {
                    self.result = d.result;
                    got = true;
                }
            }
        }
        if got {
            self.count_clash();
        }
    }

    fn count_clash(&mut self) {
        self.clash = self.result.as_ref().map_or(0, |r| {
            let t = match r.screen.mode {
                ScreenMode::HiColour => zx_assets::Target::TimexHiColour,
                ScreenMode::UlaPlus => zx_assets::Target::UlaPlus,
                _ => zx_assets::Target::Zx48,
            };
            pixel::clash_cells(&r.screen, t)
        });
    }

    /// Wait for the running conversion (tests).
    #[cfg(test)]
    pub fn wait(&mut self) {
        if let Some(rx) = self.rx.take() {
            while let Ok(d) = rx.recv() {
                if d.generation == self.generation {
                    self.busy = false;
                    self.before = Some(d.before);
                    self.error = d.error;
                    self.result = d.result;
                    self.count_clash();
                    break;
                }
            }
        }
    }
}

/// The source fitted to the screen as the converter sees it (before).
fn before_picture(img: &Image, fit: Fit) -> Image {
    let opts = zx_gfx::ConvertOptions { fit, ..Default::default() };
    let p = zx_gfx::Prepared::screen(img, &opts);
    let mut out = Image::new(p.width(), p.height());
    for (i, c) in p.linear().iter().enumerate() {
        let [r, g, b] = zx_gfx::colour::linear_to_rgb(*c);
        out.set(i % p.width(), i / p.width(), [r, g, b, 255]);
    }
    out
}

/// The pixel editor plug-in.
pub struct Pixel {
    pub view: View,
    /// Duplicates count flipped tiles (engines that can flip).
    flips: bool,
    pub sample: String,
    proportional: bool,
    pub conv: Converter,
    pub load: LoadPreview,
    status: Option<(Status, String)>,
    tex_tiles: CachedTexture,
    tex_sample: CachedTexture,
    /// The font last shown (a newly picked one starts on a drawn glyph).
    font_seen: Option<String>,
}

impl Default for Pixel {
    fn default() -> Pixel {
        Pixel {
            view: View::Edit,
            flips: true,
            sample: "THE QUICK BROWN FOX 0123".into(),
            proportional: false,
            conv: Converter::default(),
            load: LoadPreview::default(),
            status: None,
            tex_tiles: CachedTexture::default(),
            tex_sample: CachedTexture::default(),
            font_seen: None,
        }
    }
}

/// Picture files under the project (to convert), sorted.
fn picture_files(dir: &Path) -> Vec<PathBuf> {
    files_with(dir, &["png", "jpg", "jpeg", "gif"])
}

fn files_with(dir: &Path, exts: &[&str]) -> Vec<PathBuf> {
    fn walk(d: &Path, depth: usize, exts: &[&str], out: &mut Vec<PathBuf>) {
        let Ok(rd) = std::fs::read_dir(d) else { return };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let Ok(ft) = e.file_type() else { continue };
            if name.starts_with('.') || ft.is_symlink() {
                continue;
            }
            if ft.is_dir() {
                if depth < 4 && name != "target" && name != "build" {
                    walk(&e.path(), depth + 1, exts, out);
                }
            } else if let Some((_, ext)) = name.rsplit_once('.')
                && exts.contains(&ext.to_ascii_lowercase().as_str())
            {
                out.push(e.path());
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, 0, exts, &mut out);
    out.sort();
    out.truncate(200);
    out
}

fn rel(s: &Session, p: &Path) -> String {
    s.project().and_then(|d| p.strip_prefix(d).ok()).unwrap_or(p).to_string_lossy().replace('\\', "/")
}

impl Pixel {
    /// The items list by kind, with New buttons.
    fn items_ui(&mut self, ui: &mut egui::Ui, s: &mut Session) {
        let mut pick = None;
        for kind in [Kind::Tiles, Kind::Font, Kind::Screen] {
            let names = s.doc.names(kind);
            if names.is_empty() {
                continue;
            }
            ui.label(RichText::new(kind.title()).strong());
            ui.horizontal_wrapped(|ui| {
                for n in names {
                    let size = s.doc.get(&n).and_then(Item::size_px).map(|(w, h)| format!("{w}×{h} px")).unwrap_or_default();
                    if ui.selectable_label(s.selected.as_deref() == Some(n.as_str()), &n).on_hover_text(size).clicked() {
                        pick = Some(n);
                    }
                }
            });
        }
        // Sprites and animations open the Animation editor.
        let others: Vec<String> = s.doc.items.iter().filter(|i| matches!(i.kind(), Kind::Image | Kind::Anim)).map(|i| i.name().to_string()).collect();
        if !others.is_empty() {
            egui::ComboBox::from_id_salt("gfx-pixel-others").selected_text("Sprites and animations…").width(200.0).show_ui(ui, |ui| {
                for n in others {
                    if ui.selectable_label(false, &n).clicked() {
                        pick = Some(n);
                    }
                }
            });
        }
        if let Some(n) = pick {
            s.select(&n);
            self.view = View::Edit;
        }
        ui.horizontal_wrapped(|ui| {
            ui.label("New");
            if ui.button("Tile set").on_hover_text("8×8 tiles (change the size below for meta-tiles)").clicked() {
                let name = s.doc.unique_name("tiles");
                let t = TilesItem { name: name.clone(), w: 8, h: 8, tiles: vec![Tile { sprite: zx_gfx::Sprite::new(8, 8), flags: Vec::new() }] };
                if s.apply(&format!("New tile set {name}"), Op::Put { item: Item::Tiles(t), at: None }) {
                    s.select(&name);
                }
            }
            if ui.button("Font").on_hover_text("96 characters from space, blank").clicked() {
                let name = s.doc.unique_name("font");
                let f = FontItem { name: name.clone(), font: zx_gfx::Font::blank(32, 96) };
                if s.apply(&format!("New font {name}"), Op::Put { item: Item::Font(f), at: None }) {
                    s.select(&name);
                    s.layer = 33;
                }
            }
            if ui.button("Screen").on_hover_text("A 256×192 screen (a loading screen, a title)").clicked() {
                let name = s.doc.unique_name("screen");
                if s.apply(&format!("New screen {name}"), Op::Put { item: Item::Screen(ScreenItem::new(&name, ScreenMode::Standard)), at: None }) {
                    s.select(&name);
                }
            }
        });
        let conv = self.view == View::Convert;
        if ui.selectable_label(conv, "🖼 Convert a picture…").on_hover_text("PNG, JPEG or GIF to a Spectrum screen with clash-aware dithering").clicked() {
            self.view = if conv { View::Edit } else { View::Convert };
        }
    }

    fn tiles_ui(&mut self, ui: &mut egui::Ui, s: &mut Session, t: &TilesItem) {
        let name = t.name.clone();
        ui.horizontal_wrapped(|ui| {
            ui.label(format!("{} tiles of {}×{}", t.tiles.len(), t.w, t.h));
            for (w, h) in [(8usize, 8usize), (16, 16), (24, 24), (32, 32)] {
                if ui.selectable_label((t.w, t.h) == (w, h), format!("{w}×{h}")).on_hover_text("The tile size (8×8 tiles or larger meta-tiles); pixels kept from the top left").clicked() && (t.w, t.h) != (w, h) {
                    let mut n = t.clone();
                    n.w = w;
                    n.h = h;
                    for tile in &mut n.tiles {
                        let img = ImageItem::from_sprite("t", tile.sprite.clone(), false).resized(w, h);
                        let mut sp = img.layers[0].sprite.clone();
                        sp.attrs = img.attrs.map(|a| a.bytes).or_else(|| tile.sprite.attrs.as_ref().map(|_| vec![0x38; sp.cell_columns() * sp.cell_rows()]));
                        tile.sprite = sp;
                    }
                    s.apply(&format!("Tiles of {name} {w}×{h}"), Op::Put { item: Item::Tiles(n), at: None });
                }
            }
        });
        // The tiles as a grid: click picks the one the canvas paints.
        let cur = s.layer.min(t.tiles.len().saturating_sub(1));
        let scale = if t.w <= 8 { 4.0 } else { 2.0 };
        let cols = ((ui.available_width() / (t.w as f32 * scale + 6.0)).floor() as usize).max(1);
        let key = hash_of(&(s.version, &name, "tiles"));
        let sheet = self.tex_tiles.get(ui.ctx(), "gfx-pixel-tiles", key, || {
            let it = Item::Tiles(t.clone());
            let look = zx_assets::render::Look::spectrum(1, 0, 7);
            let parts: Vec<Image> = (0..t.tiles.len()).filter_map(|i| pixel::plane_image(&it, i)).map(|img| zx_assets::render::image(&img, look)).collect();
            zx_assets::render::sheet(&parts, 0)
        });
        let tex = sheet.clone();
        let dups = pixel::tile_duplicates(t, self.flips);
        let mut pick = None;
        // A big set (a screen cut into tiles) scrolls in its own box.
        egui::ScrollArea::vertical().id_salt("gfx-pixel-tile-scroll").max_height(240.0).show(ui, |ui| {
        egui::Grid::new("gfx-pixel-tile-grid").spacing(vec2(6.0, 6.0)).min_col_width(0.0).show(ui, |ui| {
            for (i, _) in t.tiles.iter().enumerate() {
                let size = vec2(t.w as f32 * scale, t.h as f32 * scale);
                let (r, p) = ui.allocate_painter(size, Sense::click());
                let u0 = (i * t.w) as f32 / tex.size()[0] as f32;
                let u1 = ((i + 1) * t.w) as f32 / tex.size()[0] as f32;
                p.image(tex.id(), r.rect, egui::Rect::from_min_max(egui::pos2(u0, 0.0), egui::pos2(u1, 1.0)), Color32::WHITE);
                let dup = dups.iter().find(|d| d.tile == i);
                if dup.is_some() {
                    canvas::hatch(&p, r.rect, theme::WARN, 6.0);
                }
                if i == cur {
                    p.rect_stroke(r.rect.expand(2.0), 2.0, egui::Stroke::new(2.0, theme::ACCENT_TEXT), egui::StrokeKind::Outside);
                }
                let tip = match dup {
                    Some(d) => format!("Tile {i}: tile {} {}", d.of, d.flip.word()),
                    None => format!("Tile {i}"),
                };
                let r = r.on_hover_text(tip.clone());
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &tip));
                if r.clicked() {
                    pick = Some(i);
                }
                if (i + 1) % cols == 0 {
                    ui.end_row();
                }
            }
        });
        });
        if let Some(i) = pick {
            s.layer = i;
            s.highlight = None;
        }
        ui.horizontal_wrapped(|ui| {
            let mut n = t.clone();
            if ui.button("➕ Tile").on_hover_text("A blank tile at the end").clicked() {
                n.tiles.push(pixel::blank_tile(t));
                let k = n.tiles.len() - 1;
                if s.apply(&format!("New tile in {name}"), Op::Put { item: Item::Tiles(n.clone()), at: None }) {
                    s.layer = k;
                }
            }
            if ui.button("⎘ Copy").on_hover_text("A copy of this tile after it").clicked() && cur < t.tiles.len() {
                let mut n = t.clone();
                n.tiles.insert(cur + 1, t.tiles[cur].clone());
                if s.apply(&format!("Copy tile {cur} of {name}"), Op::Put { item: Item::Tiles(n), at: None }) {
                    s.layer = cur + 1;
                }
            }
            if ui.add_enabled(t.tiles.len() > 1, egui::Button::new("🗑 Remove")).on_hover_text("Remove this tile (maps that use later tiles by number shift)").on_disabled_hover_text("A tile set keeps one tile at least").clicked() {
                let mut n = t.clone();
                n.tiles.remove(cur);
                s.apply(&format!("Remove tile {cur} of {name}"), Op::Put { item: Item::Tiles(n), at: None });
            }
            export_button(ui, s);
        });
        ui.separator();
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("Duplicates ({})", dups.len())).strong());
            ui.checkbox(&mut self.flips, "flips count").on_hover_text("A tile that is another one mirrored or turned is a duplicate (for engines that draw tiles flipped)");
        });
        if dups.is_empty() {
            ui.label(theme::status_text(Status::Ok, "No tile repeats another"));
        } else {
            for d in dups.iter().take(12) {
                if ui.link(format!("Tile {} is tile {} {}", d.tile, d.of, d.flip.word())).on_hover_text("Show it").clicked() {
                    s.layer = d.tile;
                }
            }
            if ui.button("Remove the duplicates").on_hover_text("One step; a map that numbers tiles needs the new numbers (the History can undo it)").clicked() {
                let (op, remap) = pixel::dedupe_op(t, self.flips);
                let flipped = remap.iter().filter(|(_, f)| *f != Flip::Same).count();
                if s.apply(&format!("Remove {} duplicate tiles of {name}", dups.len()), op) {
                    s.note(Status::Ok, format!("{} tiles left; {flipped} were flipped copies", t.tiles.len() - dups.len()));
                }
            }
        }
        ui.label(RichText::new("Colours: the 🎨 tool (A) sets INK, PAPER, BRIGHT and FLASH per 8×8 cell of the tile.").small().color(theme::TEXT_WEAK));
        let bytes = t.tiles.len() * t.w.div_ceil(8) * t.h;
        let attrs = t.tiles.iter().filter_map(|x| x.sprite.attrs.as_ref()).map(Vec::len).sum::<usize>();
        ui.label(format!("{} bytes of pixels, {} of colours", zx_assets::cost::fmt_thousands(bytes as u64), attrs));
    }

    fn font_ui(&mut self, ui: &mut egui::Ui, s: &mut Session, f: &FontItem) {
        // A font just picked starts on its first drawn glyph.
        if self.font_seen.as_deref() != Some(f.name.as_str()) {
            self.font_seen = Some(f.name.clone());
            if f.font.glyphs.get(s.layer).is_none_or(|g| g.iter().all(|&b| b == 0)) {
                s.layer = f.font.glyphs.iter().position(|g| g.iter().any(|&b| b != 0)).unwrap_or(0);
            }
        }
        let cur = s.layer.min(f.font.glyphs.len().saturating_sub(1));
        ui.label(format!("{} characters from code {}; editing {}", f.font.glyphs.len(), f.font.first, pixel::plane_name(&Item::Font(f.clone()), cur)));
        let mut pick = None;
        // 16 glyphs a row, as big as the panel allows (1 or 2 points a pixel).
        let dot = ((ui.available_width() - 40.0) / 16.0 / 8.0).floor().clamp(1.0, 2.0);
        let side = dot * 8.0 + 1.0;
        egui::Grid::new("gfx-pixel-glyphs").spacing(vec2(2.0, 2.0)).min_col_width(0.0).show(ui, |ui| {
            for (i, g) in f.font.glyphs.iter().enumerate() {
                let (r, p) = ui.allocate_painter(vec2(side, side), Sense::click());
                p.rect_filled(r.rect, 0.0, Color32::from_gray(215));
                for (y, b) in g.iter().enumerate() {
                    for x in 0..8 {
                        if b & (0x80 >> x) != 0 {
                            let o = r.rect.min + vec2(0.5 + x as f32 * dot, 0.5 + y as f32 * dot);
                            p.rect_filled(egui::Rect::from_min_size(o, vec2(dot, dot)), 0.0, Color32::BLACK);
                        }
                    }
                }
                if i == cur {
                    p.rect_stroke(r.rect, 0.0, egui::Stroke::new(2.0, theme::ACCENT_TEXT), egui::StrokeKind::Outside);
                }
                let code = f.font.first as usize + i;
                let label = if (33..127).contains(&code) { format!("'{}'", code as u8 as char) } else { format!("code {code}") };
                let r = r.on_hover_text(&label);
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("glyph {label}")));
                if r.clicked() {
                    pick = Some(i);
                }
                if (i + 1) % 16 == 0 {
                    ui.end_row();
                }
            }
        });
        if let Some(i) = pick {
            s.layer = i;
        }
        ui.separator();
        ui.horizontal(|ui| {
            ui.label("Sample");
            ui.add(egui::TextEdit::singleline(&mut self.sample).desired_width(170.0));
        });
        ui.checkbox(&mut self.proportional, "Proportional").on_hover_text("Each character as wide as its ink plus a column. The Kit prints 8-pixel cells (print_glyph), so this is a preview for a proportional printer of your own.");
        // Shown twice the size, the words wrapped to the panel's width.
        let per_line = ((ui.available_width() / 2.0 / 8.0).floor() as usize).max(4);
        let mut lines: Vec<String> = vec![];
        for w in self.sample.split(' ') {
            match lines.last_mut() {
                Some(l) if l.chars().count() + 1 + w.chars().count() <= per_line => {
                    l.push(' ');
                    l.push_str(w);
                }
                _ => lines.push(w.to_string()),
            }
        }
        let key = hash_of(&(s.version, &f.name, &self.sample, self.proportional, per_line));
        let tex = self.tex_sample.get(ui.ctx(), "gfx-pixel-sample", key, || {
            let look = zx_assets::render::Look::spectrum(1, 0, 7);
            let parts: Vec<Image> = lines.iter().map(|l| zx_assets::render::sprite(&pixel::sample(f, l, self.proportional), look)).collect();
            let w = parts.iter().map(|p| p.width).max().unwrap_or(1).max(1);
            let mut img = Image::filled(w, parts.len().max(1) * 10, [215, 215, 215, 255]);
            for (i, p) in parts.iter().enumerate() {
                img.blit(p, 0, i * 10 + 1);
            }
            img
        });
        let size = tex.size_vec2() * 2.0;
        ui.add(egui::Image::new((tex.id(), size)));
        self.font_sources(ui, s, f);
        export_button(ui, s);
        let widths = pixel::glyph_widths(f);
        ui.label(RichText::new(format!("{} bytes (8 a character, the ROM's layout); this glyph is {} pixels wide proportionally", pixel::font_bytes(f).len(), widths.get(cur).copied().unwrap_or(8))).small().color(theme::TEXT_WEAK));
    }

    /// Where a font's characters can come from (the old Font tab's): the
    /// 48K ROM's, a font file (768 bytes, or a ROM image) or a picture of
    /// 16 characters a row. Each replaces the glyphs as one undo step.
    fn font_sources(&mut self, ui: &mut egui::Ui, s: &mut Session, f: &FontItem) {
        let put = |s: &mut Session, what: &str, font: zx_gfx::Font| {
            let mut n = f.clone();
            n.font = font;
            s.apply(&format!("{what} into {}", f.name), Op::Put { item: Item::Font(n), at: None });
        };
        egui::CollapsingHeader::new("Characters from…").id_salt("gfx-pixel-font-from").show(ui, |ui| {
            if ui.button("The 48K ROM's").on_hover_text("The Spectrum's own character set (0x3D00)").clicked() {
                let m = zx::Machine::new(zx::Model::Spectrum48k);
                let bytes: Vec<u8> = (0x3D00u16..0x4000).map(|a| m.peek(a)).collect();
                put(s, "The ROM font", zx_gfx::Font::from_bytes(32, &bytes));
            }
            let Some(dir) = s.project().map(Path::to_path_buf) else { return };
            for p in files_with(&dir, &["ch8", "chr", "fnt", "font"]).iter().take(20) {
                let r = rel(s, p);
                if ui.button(format!("📂 {r}")).on_hover_text("768 bytes, 8 a character from space").clicked() {
                    match std::fs::read(p).map_err(|e| e.to_string()).and_then(|b| font_from_file(&b)) {
                        Ok(font) => put(s, &format!("Read {r}"), font),
                        Err(e) => s.note(Status::Error, format!("{r}: {e}")),
                    }
                }
            }
            for p in picture_files(&dir).iter().take(20) {
                let r = rel(s, p);
                if ui.button(format!("🖼 {r}")).on_hover_text("A picture of the characters, 16 a row from space").clicked() {
                    match std::fs::read(p).map_err(|e| e.to_string()).and_then(|b| crate::imageio::decode(&b)) {
                        Ok(img) => {
                            let scale = if img.width >= 256 && img.height >= 96 { (img.width / 128).clamp(1, 4) } else { 1 };
                            let rules = zx_gfx::PixelRules::new().scale(scale);
                            put(s, &format!("Read {r}"), zx_gfx::Font::from_image(&img, &zx_gfx::FontLayout::default(), &rules));
                        }
                        Err(e) => s.note(Status::Error, format!("{r}: {e}")),
                    }
                }
            }
        });
    }

    fn screen_ui(&mut self, ui: &mut egui::Ui, s: &mut Session, sc: &ScreenItem) {
        let mode = match sc.mode {
            ScreenMode::Standard => "256×192, 8×8 colour cells (SCREEN$)",
            ScreenMode::HiColour => "Timex hi-colour, 8×1 colour cells",
            ScreenMode::HiRes => "Timex hi-res 512×192, two colours",
            ScreenMode::UlaPlus => "ULAplus: 64 colours from a palette",
        };
        ui.label(mode);
        let bytes = pixel::screen_to_bytes(sc);
        ui.horizontal_wrapped(|ui| {
            let loading = self.view == View::Loading;
            if ui.add_enabled(sc.mode == ScreenMode::Standard, egui::Button::selectable(loading, "📼 Loading preview")).on_hover_text("Play the screen loading from tape: the ROM's line order, the border stripes, at tape speed or faster").on_disabled_hover_text("Loading screens are standard SCREEN$ files").clicked() {
                self.view = if loading { View::Edit } else { View::Loading };
            }
            if let Ok(b) = &bytes
                && ui.button("💾 Save SCREEN$").on_hover_text("Write gfx/NAME.scr next to the file (6,912 bytes: memory 0x4000-0x5AFF)").clicked()
            {
                let dir = s.path.as_ref().and_then(|p| p.parent().map(Path::to_path_buf)).or_else(|| s.project().map(Path::to_path_buf));
                if let Some(dir) = dir {
                    let p = dir.join(format!("{}.scr", sc.name));
                    match std::fs::write(&p, b) {
                        Ok(()) => s.note(Status::Ok, format!("Wrote {} ({} bytes)", rel(s, &p), b.len())),
                        Err(e) => s.note(Status::Error, format!("{}: {e}", p.display())),
                    }
                }
            }
            if sc.mode == ScreenMode::Standard
                && let Ok(b) = &bytes
                && ui.button("▶ Load in the emulator").on_hover_text("A tape of LOAD \"\" SCREEN$ and this picture, run in the machine (its own ROM, ULA and tape timing; turn fast loading off to watch it)").clicked()
            {
                s.play = Some((format!("{}.tap", sc.name), loading::screen_tap(&sc.name, b), zx::Model::Spectrum48k));
            }
            export_button(ui, s);
        });
        // Cut into tiles: a new tile set of the screen's distinct cells.
        ui.horizontal_wrapped(|ui| {
            for size in [8usize, 16] {
                if ui.button(format!("✂ Cut into {size}×{size} tiles")).on_hover_text("A new tile set: one copy of each tile (the same picture, or flipped, counts once)").clicked() {
                    let name = s.doc.unique_name(&format!("{}_tiles", sc.name));
                    match pixel::tiles_from_screen(&name, sc, size, true) {
                        Ok((t, map)) => {
                            let n = t.tiles.len();
                            if s.apply(&format!("Cut {} into tiles", sc.name), Op::Put { item: Item::Tiles(t), at: None }) {
                                s.note(Status::Ok, format!("{name}: {n} tiles for {} map cells", map.cells.len()));
                                s.select(&name);
                                s.layer = 0;
                            }
                        }
                        Err(e) => s.note(Status::Error, e),
                    }
                }
            }
        });
        // SCREEN$ files in the project to read in.
        if let Some(dir) = s.project().map(Path::to_path_buf) {
            let scrs = files_with(&dir, &["scr"]);
            if !scrs.is_empty() {
                egui::CollapsingHeader::new(format!("Read a SCREEN$ ({})", scrs.len())).id_salt("gfx-pixel-scr").show(ui, |ui| {
                    for p in scrs.iter().take(20) {
                        let r = rel(s, p);
                        if ui.button(&r).on_hover_text("Replace this screen's pixels and colours (one step)").clicked() {
                            match std::fs::read(p).map_err(|e| e.to_string()).and_then(|b| pixel::screen_from_bytes(&sc.name, &b)) {
                                Ok(n) => {
                                    s.apply(&format!("Read {r} into {}", sc.name), Op::Put { item: Item::Screen(n), at: None });
                                }
                                Err(e) => s.note(Status::Error, format!("{r}: {e}")),
                            }
                        }
                    }
                });
            }
        }
        match &bytes {
            Ok(b) => ui.label(RichText::new(format!("{} bytes as a file", zx_assets::cost::fmt_thousands(b.len() as u64))).small().color(theme::TEXT_WEAK)),
            Err(e) => ui.label(RichText::new(e).small().color(theme::TEXT_WEAK)),
        };
        ui.label(RichText::new("Colours: the 🎨 tool (A) paints INK, PAPER, BRIGHT and FLASH per cell; ▣ Clash shows the cells.").small().color(theme::TEXT_WEAK));
    }

    // ------------------------------------------------------------ loading

    fn loading_view(&mut self, ui: &mut egui::Ui, s: &mut Session) {
        let Some(Item::Screen(sc)) = s.selected_item().cloned() else {
            self.view = View::Edit;
            return;
        };
        let Ok(scr) = pixel::screen_to_bytes(&sc) else {
            ui.label(theme::status_text(Status::Warn, "Only standard screens load as a SCREEN$"));
            return;
        };
        let key = hash_of(&(&sc.name, &scr));
        let lp = &mut self.load;
        if lp.key != key {
            lp.key = key;
            lp.sim = Some(Loading::new(&sc.name, &scr));
            lp.scr = scr.clone();
            lp.t = lp.t.min(lp.sim.as_ref().map_or(0, Loading::total_t));
        }
        let Some(sim) = lp.sim.as_ref() else { return };
        let total = sim.total_t();
        let secs = |t: u64| t as f64 / 3_500_000.0;
        ui.horizontal_wrapped(|ui| {
            let play = if lp.playing { "⏸ Pause" } else { "▶ Play" };
            if ui.button(play).on_hover_text("Play the load in real time (times the speed)").clicked() {
                lp.playing = !lp.playing;
                if lp.t >= total {
                    lp.t = 0;
                }
                lp.last = None;
            }
            if ui.button("⏮ Start").on_hover_text("Back to the header's pilot tone").clicked() {
                lp.t = 0;
            }
            ui.label("speed");
            for k in [1u32, 2, 4, 8, 16] {
                ui.selectable_value(&mut lp.speed, k, format!("×{k}")).on_hover_text(if k == 1 { "Real tape speed (1,500 baud on average)".to_string() } else { format!("{k} times tape speed") });
            }
            ui.separator();
            ui.label("jump to");
            let marks = [("the picture", sim.data_start_t()), ("middle third", sim.byte_time(2047).unwrap_or(0)), ("bottom third", sim.byte_time(4095).unwrap_or(0)), ("colours", sim.byte_time(6143).unwrap_or(0)), ("the end", total)];
            for (label, t) in marks {
                if ui.button(label).clicked() {
                    lp.t = t;
                    lp.playing = false;
                }
            }
        });
        let mut t = lp.t as f64;
        let r = ui.add(egui::Slider::new(&mut t, 0.0..=total as f64).show_value(false).text("tape position"));
        if r.changed() {
            lp.t = t as u64;
        }
        let n = sim.bytes_at(lp.t);
        let what = if lp.t < sim.data_start_t() {
            "the header (pilot tone: red and cyan stripes)".to_string()
        } else if n == 0 {
            "the picture's pilot tone".to_string()
        } else if n < 6144 {
            let (_, y) = zx_gfx::offset_to_xy(n - 1);
            format!("bitmap: third {}, pixel line {} of each character row (screen line {y})", n / 2048 + 1, (n % 2048) / 256 + 1)
        } else if n < 6912 {
            format!("attributes: character row {} of 24", (n - 6144) / 32 + 1)
        } else {
            "loaded".to_string()
        };
        ui.label(format!(
            "{:.1} s of {:.1} s · {} of 6,912 bytes · {}",
            secs(lp.t),
            secs(total),
            zx_assets::cost::fmt_thousands(n as u64),
            what
        ));
        // The frame at the beam's time (whole frames), with its border.
        let frame0 = lp.t / loading::FRAME_T * loading::FRAME_T;
        let fkey = hash_of(&(key, frame0));
        let before = loading::cls_memory();
        let tex = lp.tex.get(ui.ctx(), "gfx-pixel-loading", fkey, || sim.frame(frame0, &lp.scr, &before, 32, 24));
        let room = ui.available_size();
        let scale = ((room.x / 320.0).min(room.y / 240.0)).floor().clamp(1.0, 4.0);
        let resp = ui.add(egui::Image::new((tex.id(), tex.size_vec2() * scale)));
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, "Loading preview"));
    }

    // ------------------------------------------------------------ converter

    fn converter_view(&mut self, ui: &mut egui::Ui, s: &mut Session) {
        let ctx = ui.ctx().clone();
        let c = &mut self.conv;
        c.poll();
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Image converter").heading());
            if ui.button("Open a picture…").on_hover_text("PNG, JPEG or GIF from anywhere").clicked() {
                s.want_picture = true;
            }
            if let Some(dir) = s.project().map(Path::to_path_buf) {
                let files = picture_files(&dir);
                egui::ComboBox::from_id_salt("gfx-pixel-conv-file")
                    .selected_text(c.source.as_ref().map_or("A picture in the project".to_string(), |(n, _)| n.clone()))
                    .width(220.0)
                    .show_ui(ui, |ui| {
                        if files.is_empty() {
                            ui.label("No PNG, JPEG or GIF in the project");
                        }
                        for f in files {
                            let r = rel(s, &f);
                            if ui.selectable_label(false, &r).clicked() {
                                match std::fs::read(&f).map_err(|e| e.to_string()).and_then(|b| crate::imageio::decode(&b)) {
                                    Ok(img) => c.set_source(&r, img),
                                    Err(e) => c.error = Some(format!("{r}: {e}")),
                                }
                            }
                        }
                    });
            }
            if ui.button("✖ Close").clicked() {
                self.view = View::Edit;
            }
        });
        let c = &mut self.conv;
        if c.source.is_none() {
            ui.add_space(theme::SPACE_M);
            ui.label("Pick a picture (PNG, JPEG or GIF) to turn into a Spectrum screen. Every 8×8 cell gets the two colours that fit it best, and each cell is drawn plainly, with an ordered pattern or with error diffusion, whichever is closest: no attribute clash.");
            if let Some(e) = &c.error {
                ui.label(theme::status_text(Status::Error, e));
            }
            return;
        }
        // Settings.
        ui.horizontal_wrapped(|ui| {
            let st = &mut c.settings;
            ui.label("Machine");
            for (m, label, tip) in [
                (ScreenMode::Standard, "48K attributes", "8×8 colour cells: every Spectrum"),
                (ScreenMode::HiColour, "Timex 8×1", "Timex hi-colour: a colour pair for every 8×1 pixels"),
                (ScreenMode::UlaPlus, "ULAplus", "64 colours chosen for the picture (4 palettes of 16)"),
            ] {
                ui.selectable_value(&mut st.mode, m, label).on_hover_text(tip);
            }
            ui.separator();
            ui.label("Dither");
            for (d, label, tip) in [
                (None, "Auto per cell", "Each cell plain, ordered or error-diffused, whichever is closest"),
                (Some(Dither::None), "None", "Each pixel the nearer of its cell's two colours"),
                (Some(Dither::Bayer4), "Ordered", "A 4×4 Bayer pattern between the cell's two colours"),
                (Some(Dither::FloydSteinberg), "Diffusion", "Floyd–Steinberg error diffusion within each cell's pair"),
            ] {
                ui.selectable_value(&mut st.dither, d, label).on_hover_text(tip);
            }
        });
        ui.horizontal_wrapped(|ui| {
            let st = &mut c.settings;
            ui.add(egui::Slider::new(&mut st.brightness, -0.5..=0.5).text("brightness").fixed_decimals(2));
            ui.add(egui::Slider::new(&mut st.contrast, 0.5..=2.0).text("contrast").fixed_decimals(2));
            egui::ComboBox::from_id_salt("gfx-pixel-conv-fit")
                .selected_text(match st.fit {
                    Fit::Cover => "Fill (crop)",
                    Fit::Stretch => "Stretch",
                    _ => "Fit (borders)",
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut st.fit, Fit::Contain, "Fit (borders)");
                    ui.selectable_value(&mut st.fit, Fit::Cover, "Fill (crop)");
                    ui.selectable_value(&mut st.fit, Fit::Stretch, "Stretch");
                });
            let mut black = st.paper == Some(0);
            if ui.checkbox(&mut black, "black paper").on_hover_text("Every cell's paper black (game screens)").changed() {
                st.paper = black.then_some(0);
            }
            ui.checkbox(&mut c.methods, "show methods").on_hover_text("Tint each cell by its method: amber ordered, cyan error diffusion, plain cells as they are");
        });
        c.request(&ctx);
        let (w0, h0) = c.source_size;
        let status = if c.busy {
            "Converting…".to_string()
        } else if let Some(r) = &c.result {
            let plain = r.methods.iter().filter(|&&m| m == Dither::None).count();
            let ordered = r.methods.iter().filter(|&&m| matches!(m, Dither::Bayer2 | Dither::Bayer4 | Dither::Bayer8)).count();
            let diffused = r.methods.len() - plain - ordered;
            let clash = if c.clash == 0 { "no clash".to_string() } else { format!("{} cells clash", c.clash) };
            format!("{w0}×{h0} → 256×192 · error {:.1} · cells: {plain} plain, {ordered} ordered, {diffused} diffused · {clash}", r.error)
        } else {
            String::new()
        };
        ui.label(RichText::new(status).color(theme::TEXT_WEAK));
        if let Some(e) = &c.error {
            ui.label(theme::status_text(Status::Error, e));
        }
        // Before and after, side by side.
        let room = ui.available_width() - 24.0;
        let scale = ((room / 2.0) / 256.0).floor().clamp(1.0, 3.0);
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(RichText::new("Before").strong());
                if let Some(b) = &c.before {
                    let key = hash_of(&(c.generation, "before", c.settings.fit == Fit::Cover, c.settings.fit == Fit::Stretch));
                    let tex = c.tex_before.get(ui.ctx(), "gfx-conv-before", key, || b.clone());
                    ui.add(egui::Image::new((tex.id(), vec2(256.0, 192.0) * scale)));
                }
            });
            ui.vertical(|ui| {
                ui.label(RichText::new(if c.methods { "After (amber: ordered, cyan: error diffusion, untinted: plain)" } else { "After" }).strong());
                if let Some(r) = &c.result {
                    let key = hash_of(&(c.generation, "after", c.methods, r.error.to_bits()));
                    let methods = c.methods;
                    let tex = c.tex_after.get(ui.ctx(), "gfx-conv-after", key, || {
                        let mut img = zx_assets::render::item(&Default::default(), &Item::Screen(r.screen.clone()), zx_assets::render::Look::editor(1));
                        if methods && !r.methods.is_empty() {
                            mark_methods(&mut img, &r.methods, r.screen.bitmap.cell_height);
                        }
                        img
                    });
                    let resp = ui.add(egui::Image::new((tex.id(), vec2(256.0, 192.0) * scale)));
                    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, "Converted screen"));
                }
            });
        });
        let c = &mut self.conv;
        if let Some(r) = c.result.clone() {
            ui.horizontal(|ui| {
                ui.label("Name");
                ui.add(egui::TextEdit::singleline(&mut c.name).desired_width(120.0));
                if ui.button("➕ Add as a screen").on_hover_text("A screen item in this file (one step): edit it, preview its loading, save it as a SCREEN$").clicked() {
                    let mut sc = r.screen.clone();
                    sc.name = s.doc.unique_name(c.name.trim());
                    let name = sc.name.clone();
                    if s.apply(&format!("Convert a picture to {name}"), Op::Put { item: Item::Screen(sc), at: None }) {
                        s.select(&name);
                        self.view = View::Edit;
                    }
                }
            });
        }
    }
}

/// Mark the method of each cell on a picture: ordered cells dotted,
/// diffused cells with a diagonal (plain cells as they are).
fn mark_methods(img: &mut Image, methods: &[Dither], cell_h: usize) {
    // Each cell tinted by its method: amber ordered, cyan diffusion,
    // plain cells left as they are.
    let cols = img.width / 8;
    for (i, m) in methods.iter().enumerate() {
        let tint = match m {
            Dither::None => continue,
            Dither::Bayer2 | Dither::Bayer4 | Dither::Bayer8 => [255, 190, 0],
            _ => [0, 210, 255],
        };
        let (cx, cy) = (i % cols * 8, i / cols * cell_h);
        for y in cy..(cy + cell_h).min(img.height) {
            for x in cx..(cx + 8).min(img.width) {
                let c = img.get(x, y);
                let mix = |a: u8, b: u8| ((a as u16 * 2 + b as u16 * 3) / 5) as u8;
                img.set(x, y, [mix(c[0], tint[0]), mix(c[1], tint[1]), mix(c[2], tint[2]), 255]);
            }
        }
    }
}

/// The sprite panel under an image in the Animation editor: its mask
/// (generated four ways or edited by hand) and the pre-shifted copies the
/// Kit's sprite engines take, with their bytes.
pub fn sprite_panel(ui: &mut egui::Ui, s: &mut Session, img: &ImageItem, tex: &mut [CachedTexture; 2]) {
    egui::CollapsingHeader::new("Mask and pre-shifts").id_salt("gfx-pixel-sprite").default_open(true).show(ui, |ui| {
        let base = &img.layers[0].sprite;
        let current = if img.outline {
            Mask::AutoOutline
        } else if base.mask.is_none() {
            Mask::None
        } else {
            let mut probe = base.clone();
            [Mask::Outline, Mask::Filled, Mask::Ink]
                .into_iter()
                .find(|m| {
                    probe.generate_mask(match m {
                        Mask::Ink => zx_gfx::MaskKind::Ink,
                        Mask::Filled => zx_gfx::MaskKind::Filled,
                        _ => zx_gfx::MaskKind::Outline,
                    });
                    probe.mask == base.mask
                })
                .unwrap_or(Mask::None)
        };
        let hand = !img.outline && base.mask.is_some() && current == Mask::None;
        ui.horizontal_wrapped(|ui| {
            ui.label("Mask");
            for m in Mask::ALL {
                let on = !hand && current == m;
                let tip = match m {
                    Mask::None => "No mask: the sprite is drawn as it is (XOR or OR)",
                    Mask::Ink => "Opaque only where the ink is",
                    Mask::Filled => "The ink and the paper it encloses",
                    Mask::Outline => "Filled, grown by a pixel: a paper outline keeps the sprite readable; then edit it by hand (transparent or paper paint)",
                    Mask::AutoOutline => "The outline mask follows the ink as you draw (K3's outline images)",
                };
                if ui.selectable_label(on, m.label()).on_hover_text(tip).clicked() && !on {
                    s.apply(&format!("Mask of {}: {}", img.name, m.label().to_lowercase()), pixel::mask_op(img, m));
                }
            }
            if hand {
                ui.label(RichText::new("(edited by hand)").color(theme::TEXT_WEAK));
            }
        });
        // The sprite and its mask (black = opaque), big; the copies below.
        let copies = pixel::preshifts(img);
        let key = hash_of(&(s.version, &img.name, "sprite-panel"));
        let look = zx_assets::render::Look::editor(1);
        let t = tex[0].get(ui.ctx(), "gfx-pixel-sprite", key, || {
            let sprite = zx_assets::render::image(img, look);
            let mut m = zx_gfx::Sprite::new(img.width(), img.height());
            let flat = img.flattened();
            for y in 0..m.height {
                for x in 0..m.width {
                    m.set_pixel(x, y, flat.opaque(x, y));
                }
            }
            zx_assets::render::sheet(&[sprite, zx_assets::render::sprite(&m, look)], 2)
        });
        let scale = ((ui.available_width() * 0.6 / t.size()[0].max(1) as f32).floor()).clamp(1.0, 6.0);
        ui.add(egui::Image::new((t.id(), t.size_vec2() * scale))).on_hover_text("The sprite and its mask (black: opaque, where the sprite hides the background)");
        let t = tex[1].get(ui.ctx(), "gfx-pixel-copies", key, || {
            let parts: Vec<Image> = copies.iter().map(|c| zx_assets::render::sprite(c, look)).collect();
            zx_assets::render::sheet(&parts, 2)
        });
        let scale = ((ui.available_width() / t.size()[0].max(1) as f32).floor()).clamp(1.0, 4.0);
        ui.add(egui::Image::new((t.id(), t.size_vec2() * scale))).on_hover_text("Each pre-shifted copy (one byte wider), as the build makes them");
        ui.label(RichText::new(format!("{} pre-shifted copies (shifts {})", copies.len(), (0..copies.len()).map(|i| (i * 8 / copies.len()).to_string()).collect::<Vec<_>>().join(", "))).small().color(theme::TEXT_WEAK));
        for e in pixel::engine_costs(img) {
            let text = match e.bytes {
                Some(b) => format!("{}: {} bytes ({})", e.engine, zx_assets::cost::fmt_thousands(b as u64), e.note),
                None => format!("{}: — ({})", e.engine, e.note),
            };
            ui.label(RichText::new(text).small());
        }
        export_button(ui, s);
    });
}

impl Plugin for Pixel {
    fn name(&self) -> &'static str {
        "Pixel"
    }

    fn edits(&self, kind: Kind) -> bool {
        matches!(kind, Kind::Tiles | Kind::Font | Kind::Screen)
    }

    fn properties(&mut self, ui: &mut egui::Ui, s: &mut Session) {
        self.items_ui(ui, s);
        ui.separator();
        match s.selected_item().cloned() {
            Some(Item::Tiles(t)) => self.tiles_ui(ui, s, &t),
            Some(Item::Font(f)) => self.font_ui(ui, s, &f),
            Some(Item::Screen(sc)) => self.screen_ui(ui, s, &sc),
            _ => {
                ui.label("Pick a tile set, font or screen, or make one.");
            }
        }
        if let Some((st, text)) = &self.status {
            ui.label(theme::status_text(*st, text));
        }
    }

    fn tick(&mut self, ctx: &egui::Context, s: &mut Session) {
        if let Some((name, img)) = s.picture.take() {
            self.convert_picture(&name, img);
        }
        if std::mem::take(&mut s.open_converter) {
            self.view = View::Convert;
        }
        self.conv.poll();
        let lp = &mut self.load;
        if lp.playing {
            let now = Instant::now();
            if let Some(last) = lp.last {
                let dt = now.duration_since(last).as_secs_f64().min(0.1);
                lp.t += (dt * 3_500_000.0 * lp.speed as f64) as u64;
            }
            lp.last = Some(now);
            let total = lp.sim.as_ref().map_or(0, Loading::total_t);
            if lp.t >= total {
                lp.t = total;
                lp.playing = false;
            }
            ctx.request_repaint();
        } else {
            lp.last = None;
        }
    }

    fn central(&mut self, ui: &mut egui::Ui, s: &mut Session, _canvas: &mut canvas::CanvasState) -> bool {
        match self.view {
            View::Edit => false,
            View::Convert => {
                egui::ScrollArea::vertical().id_salt("gfx-pixel-conv-scroll").show(ui, |ui| self.converter_view(ui, s));
                true
            }
            View::Loading => {
                self.loading_view(ui, s);
                true
            }
        }
    }

    fn own_view(&self, _s: &Session) -> bool {
        self.view != View::Edit
    }

    fn claims(&self, _s: &Session) -> bool {
        self.view == View::Convert
    }
}

/// New tile sets, fonts and screens and the converter, from any editor
/// (the host shows it under the other editors' properties).
pub fn new_kinds_row(ui: &mut egui::Ui, s: &mut Session) {
    // The file's tile sets, fonts and screens (they open the pixel editor).
    let mut pick = None;
    let names: Vec<(Kind, String)> = s.doc.items.iter().filter(|i| matches!(i.kind(), Kind::Tiles | Kind::Font | Kind::Screen)).map(|i| (i.kind(), i.name().to_string())).collect();
    if !names.is_empty() {
        ui.horizontal_wrapped(|ui| {
            ui.label("Tile sets, fonts, screens:");
            for (k, n) in &names {
                if ui.selectable_label(false, n).on_hover_text(format!("Edit the {} {n} in the pixel editor", k.title().to_lowercase())).clicked() {
                    pick = Some(n.clone());
                }
            }
        });
    }
    if let Some(n) = pick {
        s.select(&n);
    }
    ui.horizontal_wrapped(|ui| {
        ui.label("Pixel editor:");
        let mut made = None;
        if ui.small_button("New tile set").clicked() {
            let name = s.doc.unique_name("tiles");
            let t = TilesItem { name: name.clone(), w: 8, h: 8, tiles: vec![Tile { sprite: zx_gfx::Sprite::new(8, 8), flags: Vec::new() }] };
            made = s.apply(&format!("New tile set {name}"), Op::Put { item: Item::Tiles(t), at: None }).then_some((name, 0));
        }
        if ui.small_button("New font").clicked() {
            let name = s.doc.unique_name("font");
            let f = FontItem { name: name.clone(), font: zx_gfx::Font::blank(32, 96) };
            made = s.apply(&format!("New font {name}"), Op::Put { item: Item::Font(f), at: None }).then_some((name, 33));
        }
        if ui.small_button("New screen").clicked() {
            let name = s.doc.unique_name("screen");
            made = s.apply(&format!("New screen {name}"), Op::Put { item: Item::Screen(ScreenItem::new(&name, ScreenMode::Standard)), at: None }).then_some((name, 0));
        }
        if let Some((name, plane)) = made {
            s.select(&name);
            s.layer = plane;
        }
        if ui.small_button("🖼 Convert a picture…").on_hover_text("PNG, JPEG or GIF to a Spectrum screen with clash-aware dithering").clicked() {
            s.open_converter = true;
        }
    });
}

impl Pixel {
    /// A picture for the converter (opened from a file dialog).
    pub fn convert_picture(&mut self, name: &str, img: Image) {
        self.conv.set_source(name, img);
        self.view = View::Convert;
    }
}

/// A font file: 768 bytes (8 a character from space), a 16 KB ROM image
/// (the font at 0x3D00) or up to 2 KB of 8-byte characters.
pub fn font_from_file(bytes: &[u8]) -> Result<zx_gfx::Font, String> {
    match bytes.len() {
        768 => Ok(zx_gfx::Font::from_bytes(32, bytes)),
        n if n >= 0x4000 => zx_gfx::Font::from_rom(bytes).map_err(|e| e.to_string()),
        n if n % 8 == 0 && n > 0 && n <= 2048 => Ok(zx_gfx::Font::from_bytes(32, &bytes[..n.min(768)])),
        n => Err(format!("{n} bytes is not a font (768 bytes, 8 a character)")),
    }
}

/// What the export dialog (the old studio's: layouts, radix, binaries,
/// the asm checked by the assembler) gets for an item.
pub fn export_source(doc: &zx_assets::Document, it: &Item) -> Option<crate::ui::studio::ExportSource> {
    use crate::ui::studio::ExportSource as E;
    Some(match it {
        Item::Image(img) => E::Sprites(vec![(img.name.clone(), img.flattened())]),
        Item::Anim(a) => {
            let mut seen = Vec::new();
            for (_, n, ..) in a.spans() {
                if !seen.iter().any(|(m, _): &(String, zx_gfx::Sprite)| *m == n)
                    && let Some(i) = doc.image(&n)
                {
                    seen.push((n.clone(), i.flattened()));
                }
            }
            E::Sprites(seen)
        }
        Item::Tiles(t) => {
            let set = zx_gfx::TileSet { tile_width: t.w, tile_height: t.h, tiles: t.tiles.iter().map(|x| x.sprite.clone()).collect() };
            let cells = (0..t.tiles.len()).map(|i| zx_gfx::TileRef { index: i as u16, flip_h: false, flip_v: false }).collect();
            E::Tiles(t.name.clone(), set, zx_gfx::TileMap { width: t.tiles.len().max(1), height: 1, cells })
        }
        Item::Font(f) => E::Font(f.name.clone(), f.font.clone()),
        Item::Screen(sc) => {
            let bytes = pixel::screen_to_bytes(sc).ok()?;
            match (sc.mode, zx_gfx::Screen::from_scr(&bytes)) {
                (ScreenMode::Standard, Ok(scr)) => E::Screen(sc.name.clone(), scr),
                _ => E::Bytes(sc.name.clone(), bytes),
            }
        }
        _ => return None,
    })
}

/// "📝 Export…": the export dialog on the selected item.
pub fn export_button(ui: &mut egui::Ui, s: &mut Session) {
    let Some(it) = s.selected_item().cloned() else { return };
    if ui.button("📝 Export…").on_hover_text("Assembler source or raw bytes, the layout chosen for your drawing routine (the source is checked with the assembler). Save also writes the file's export.").clicked() {
        s.want_export = export_source(&s.doc, &it);
    }
}
