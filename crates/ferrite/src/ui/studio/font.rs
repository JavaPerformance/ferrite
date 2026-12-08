//! Font editor: the 96 characters of a Spectrum font (from the ROM, a
//! 768-byte file or a picture), an 8×8 glyph editor and a text preview.

use egui::{Color32, RichText};
use zx_gfx::{Attr, Font, FontLayout, Image, PixelRules, Screen};

use super::{CachedTexture, ExportSource, OpenTarget, Request, hash_of};

pub struct FontEditor {
    font: Font,
    name: String,
    selected: u8,
    clipboard: Option<[u8; 8]>,
    sample: String,
    undo: Vec<Font>,
    stroke: Option<bool>,
    status: String,
    sheet: CachedTexture,
    sample_tex: CachedTexture,
}

/// The 48K ROM's character set.
fn rom_font() -> Font {
    let m = zx::Machine::new(zx::Model::Spectrum48k);
    let bytes: Vec<u8> = (0x3D00u16..0x4000).map(|a| m.peek(a)).collect();
    Font::from_bytes(32, &bytes)
}

impl Default for FontEditor {
    fn default() -> Self {
        FontEditor {
            font: rom_font(),
            name: "font".into(),
            selected: b'A',
            clipboard: None,
            sample: "The quick brown fox jumps over the lazy dog. 0123456789 (c) 1982".into(),
            undo: Vec::new(),
            stroke: None,
            status: String::new(),
            sheet: CachedTexture::default(),
            sample_tex: CachedTexture::default(),
        }
    }
}

impl FontEditor {
    pub fn load_bytes(&mut self, name: &str, bytes: &[u8]) -> Result<(), String> {
        // 768 bytes is the usual file; a full ROM has the font at 0x3D00.
        let font = match bytes.len() {
            768 => Font::from_bytes(32, bytes),
            n if n >= 0x4000 => Font::from_rom(bytes).map_err(|e| format!("{e:?}"))?,
            n if n % 8 == 0 && n > 0 && n <= 2048 => Font::from_bytes(32, &bytes[..n.min(768)]),
            n => return Err(format!("{n} bytes is not a font (768 bytes, 8 per character)")),
        };
        self.push_undo();
        self.font = font;
        self.name = zx_gfx::export::label(name.rsplit_once('.').map_or(name, |(s, _)| s));
        self.status = format!("Loaded {name}");
        Ok(())
    }

    /// A picture of the character set, 16 per row from the top-left.
    pub fn import_image(&mut self, img: &Image) {
        let layout = FontLayout::default();
        // Pictures twice the size (screenshots) are read at half size.
        let scale = if img.width >= 256 && img.height >= 96 { (img.width / 128).clamp(1, 4) } else { 1 };
        let rules = PixelRules::new().scale(scale);
        self.push_undo();
        self.font = Font::from_image(img, &layout, &rules);
        self.status = format!("Read {} characters from the picture ({scale}× pixels)", self.font.glyphs.len());
    }

    fn push_undo(&mut self) {
        self.undo.push(self.font.clone());
        if self.undo.len() > 100 {
            self.undo.remove(0);
        }
    }

    fn glyph(&self, c: u8) -> [u8; 8] {
        let i = c.wrapping_sub(self.font.first) as usize;
        self.font.glyphs.get(i).copied().unwrap_or([0; 8])
    }

    fn set_glyph(&mut self, c: u8, g: [u8; 8]) {
        let i = c.wrapping_sub(self.font.first) as usize;
        if let Some(slot) = self.font.glyphs.get_mut(i) {
            *slot = g;
        }
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, requests: &mut Vec<Request>) {
        ui.horizontal_wrapped(|ui| {
            if ui.button("ROM font").clicked() {
                self.push_undo();
                self.font = rom_font();
                self.name = "font".into();
            }
            if ui
                .button("📂 Open font file…")
                .on_hover_text("768 bytes (.ch8, .chr, .fnt, .bin) or a 16K ROM")
                .clicked()
            {
                requests.push(Request::Open(OpenTarget::FontFile));
            }
            if ui.button("🖼 Read from a picture…").on_hover_text("16 characters per row, starting with space").clicked()
            {
                requests.push(Request::Open(OpenTarget::FontImage));
            }
            if ui.add_enabled(!self.undo.is_empty(), egui::Button::new("↩ Undo")).clicked()
                && let Some(f) = self.undo.pop()
            {
                self.font = f;
            }
            ui.separator();
            ui.label("Label");
            ui.add(egui::TextEdit::singleline(&mut self.name).desired_width(100.0));
            if ui.button("📝 Export…").clicked() {
                requests
                    .push(Request::Export(ExportSource::Font(zx_gfx::export::label(&self.name), self.font.clone())));
            }
            if !self.status.is_empty() {
                ui.label(RichText::new(&self.status).weak());
            }
        });
        ui.separator();
        ui.horizontal_top(|ui| {
            self.sheet_ui(ui);
            ui.add_space(16.0);
            ui.vertical(|ui| self.editor(ui));
        });
        ui.separator();
        ui.label("Preview");
        ui.add(egui::TextEdit::singleline(&mut self.sample).desired_width(f32::INFINITY));
        let mut screen = Screen::default();
        let text: Vec<u8> =
            self.sample.chars().map(|c| if (' '..='\u{7F}').contains(&c) { c as u8 } else { b'?' }).collect();
        self.font.print(&mut screen, 0, 0, &text[..text.len().min(32 * 4)], Attr::new(0, 7, false, false));
        let key = hash_of(&(&self.font.glyphs, &self.sample));
        let ctx = ui.ctx().clone();
        let tex = self
            .sample_tex
            .get(&ctx, "font-sample", key, || screen.render(false).crop(0, 0, 256, 32).scaled(2))
            .clone();
        let ppp = ui.ctx().pixels_per_point();
        super::show_image(ui, &tex, 1.0 / ppp, egui::Sense::hover());
    }

    fn sheet_ui(&mut self, ui: &mut egui::Ui) {
        let scale = 3usize;
        let key = hash_of(&(&self.font.glyphs, self.selected));
        let ctx = ui.ctx().clone();
        let (font, sel) = (&self.font, self.selected);
        let tex = self
            .sheet
            .get(&ctx, "font-sheet", key, || {
                let layout = FontLayout { gap_x: 1, gap_y: 1, ..FontLayout::default() };
                let mut img = font.render_sheet(&layout, 1, [0, 0, 0, 255], [215, 215, 215, 255]);
                // Highlight the selected character.
                let i = sel.wrapping_sub(32) as usize;
                if i < 96 {
                    let (x0, y0) = ((i % 16) * 9, (i / 16) * 9);
                    for y in 0..8 {
                        for x in 0..8 {
                            img.blend(x0 + x, y0 + y, [255, 0, 200, 110]);
                        }
                    }
                }
                img.scaled(scale)
            })
            .clone();
        let ppp = ui.ctx().pixels_per_point();
        let r = super::show_image(ui, &tex, 1.0 / ppp, egui::Sense::click());
        if let Some(p) = r.interact_pointer_pos()
            && r.clicked()
        {
            let d = (p - r.rect.min) * ppp / scale as f32;
            let (cx, cy) = ((d.x / 9.0) as usize, (d.y / 9.0) as usize);
            if cx < 16 && cy < 6 {
                self.selected = 32 + (cy * 16 + cx) as u8;
            }
        }
        if let Some(p) = r.hover_pos() {
            let d = (p - r.rect.min) * ppp / scale as f32;
            let c = 32 + ((d.y / 9.0) as usize * 16 + (d.x / 9.0) as usize).min(95) as u8;
            r.on_hover_text_at_pointer(format!("{} (code {c})", char_name(c)));
        }
    }

    fn editor(&mut self, ui: &mut egui::Ui) {
        let c = self.selected;
        ui.label(RichText::new(format!("{} — code {c}", char_name(c))).strong());
        let g = self.glyph(c);
        let cell = 22.0;
        let (rect, resp) = ui.allocate_exact_size(egui::vec2(8.0 * cell, 8.0 * cell), egui::Sense::click_and_drag());
        let p = ui.painter();
        for (y, row) in g.iter().enumerate() {
            for x in 0..8 {
                let on = row & (0x80 >> x) != 0;
                let r = egui::Rect::from_min_size(
                    rect.min + egui::vec2(x as f32 * cell, y as f32 * cell),
                    egui::vec2(cell, cell),
                );
                p.rect_filled(r, 0.0, if on { Color32::BLACK } else { Color32::from_gray(215) });
                p.rect_stroke(r, 0.0, egui::Stroke::new(1.0, Color32::from_black_alpha(40)), egui::StrokeKind::Inside);
            }
        }
        let (primary, secondary) = ui.input(|i| (i.pointer.primary_down(), i.pointer.secondary_down()));
        if !(primary || secondary) {
            self.stroke = None;
        }
        if resp.is_pointer_button_down_on()
            && let Some(pos) = ui.input(|i| i.pointer.interact_pos())
        {
            let (x, y) = (((pos.x - rect.left()) / cell).floor(), ((pos.y - rect.top()) / cell).floor());
            if (0.0..8.0).contains(&x) && (0.0..8.0).contains(&y) {
                if self.stroke.is_none() {
                    self.push_undo();
                    self.stroke = Some(primary);
                }
                let on = self.stroke.unwrap_or(true);
                let mut g = self.glyph(c);
                let bit = 0x80u8 >> x as u8;
                if on {
                    g[y as usize] |= bit;
                } else {
                    g[y as usize] &= !bit;
                }
                self.set_glyph(c, g);
            }
        }
        ui.horizontal_wrapped(|ui| {
            let mut op = |ui: &mut egui::Ui, label: &str, f: &dyn Fn([u8; 8]) -> [u8; 8]| {
                if ui.button(label).clicked() {
                    let g = self.glyph(c);
                    let n = f(g);
                    if n != g {
                        self.push_undo();
                        self.set_glyph(c, n);
                    }
                }
            };
            op(ui, "Clear", &|_| [0; 8]);
            op(ui, "Invert", &|g| g.map(|b| !b));
            op(ui, "⬌", &|g| g.map(zx_gfx::mirror_byte));
            op(ui, "⬍", &|mut g| {
                g.reverse();
                g
            });
            op(ui, "⬅", &|g| g.map(|b| b.rotate_left(1)));
            op(ui, "➡", &|g| g.map(|b| b.rotate_right(1)));
            op(ui, "⬆", &|mut g| {
                g.rotate_left(1);
                g
            });
            op(ui, "⬇", &|mut g| {
                g.rotate_right(1);
                g
            });
            op(ui, "Bold", &|g| g.map(|b| b | (b >> 1)));
        });
        ui.horizontal(|ui| {
            if ui.button("Copy").clicked() {
                self.clipboard = Some(self.glyph(c));
            }
            if ui.add_enabled(self.clipboard.is_some(), egui::Button::new("Paste")).clicked()
                && let Some(g) = self.clipboard
            {
                self.push_undo();
                self.set_glyph(c, g);
            }
            if ui.button("◀").clicked() {
                self.selected = if c <= 32 { 127 } else { c - 1 };
            }
            if ui.button("▶").clicked() {
                self.selected = if c >= 127 { 32 } else { c + 1 };
            }
        });
    }
}

fn char_name(c: u8) -> String {
    match c {
        32 => "Space".into(),
        96 => "£".into(),
        127 => "©".into(),
        c => (c as char).to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rom_font_and_files() {
        let mut f = FontEditor::default();
        // ROM 'A' (0x3D00 + 33*8).
        assert_eq!(f.glyph(b'A'), [0x00, 0x3C, 0x42, 0x42, 0x7E, 0x42, 0x42, 0x00]);
        let bytes = f.font.to_bytes();
        assert_eq!(bytes.len(), 768);
        f.set_glyph(b'A', [0xFF; 8]);
        f.load_bytes("rom.ch8", &bytes).unwrap();
        assert_eq!(f.glyph(b'A')[1], 0x3C);
        assert!(f.load_bytes("x.bin", &[0; 13]).is_err());
        // A picture of the font reads back the same glyphs.
        let sheet = f.font.render_sheet(&FontLayout::default(), 2, [0, 0, 0, 255], [255, 255, 255, 255]);
        let mut g = FontEditor::default();
        g.font.glyphs[33] = [0; 8];
        g.import_image(&sheet);
        assert_eq!(g.font.to_bytes(), bytes);
    }
}
