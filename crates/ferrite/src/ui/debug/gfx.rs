//! Graphics viewer / ripper: memory as 1-bit graphics (sprite finder), in
//! linear rows or the Spectrum's screen layout; export as PNG.

use egui::{Color32, RichText};

use crate::emu::DebugSnapshot;
use crate::symbols::Symbols;

type ViewKey = (u64, u16, u32, u32, bool, bool, bool, Option<u8>);

pub struct GfxView {
    bank: Option<u8>,
    addr: u16,
    addr_text: String,
    /// Width in bytes (8 pixels each), height in rows.
    width: u32,
    height: u32,
    zoom: u32,
    screen_layout: bool,
    invert: bool,
    grid: bool,
    texture: Option<egui::TextureHandle>,
    scroll_acc: f32,
    /// What the texture shows (memory version and view settings).
    key: Option<ViewKey>,
}

impl Default for GfxView {
    fn default() -> Self {
        GfxView {
            bank: None,
            addr: 0x4000,
            addr_text: String::new(),
            width: 2,
            height: 64,
            zoom: 4,
            screen_layout: false,
            invert: false,
            grid: true,
            texture: None,
            scroll_acc: 0.0,
            key: None,
        }
    }
}

impl GfxView {
    pub fn bank(&self) -> Option<u8> {
        self.bank
    }

    /// Pixels (true = ink) of the current view.
    fn render(&self, data: &[u8]) -> (u32, u32, Vec<bool>) {
        let get = |a: usize| if data.is_empty() { 0 } else { data[a % data.len()] };
        if self.screen_layout {
            // 256x192 from a Spectrum screen at `addr`.
            let mut px = Vec::with_capacity(256 * 192);
            for y in 0..192u32 {
                let off = ((y & 0xC0) << 5) | ((y & 0x07) << 8) | ((y & 0x38) << 2);
                for x in 0..32u32 {
                    let b = get(self.addr as usize + (off + x) as usize);
                    for bit in (0..8).rev() {
                        px.push((b >> bit) & 1 != 0);
                    }
                }
            }
            return (256, 192, px);
        }
        let (w, h) = (self.width * 8, self.height);
        let mut px = Vec::with_capacity((w * h) as usize);
        for y in 0..h {
            for x in 0..self.width {
                let b = get(self.addr as usize + (y * self.width + x) as usize);
                for bit in (0..8).rev() {
                    px.push((b >> bit) & 1 != 0);
                }
            }
        }
        (w, h, px)
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, d: &DebugSnapshot, symbols: &Symbols) {
        let data: &[u8] = match (self.bank, &d.bank) {
            (Some(b), Some((sb, data))) if *sb == b => data,
            (Some(_), _) => &[],
            (None, _) => &d.mem,
        };
        ui.horizontal(|ui| {
            let label = self.bank.map_or("CPU view".to_string(), |b| format!("bank {b}"));
            egui::ComboBox::from_id_salt("gfxbank").selected_text(label).width(90.0).show_ui(ui, |ui| {
                ui.selectable_value(&mut self.bank, None, "CPU view");
                for b in 0..8 {
                    ui.selectable_value(&mut self.bank, Some(b), format!("bank {b}"));
                }
            });
            let r = ui.add(
                egui::TextEdit::singleline(&mut self.addr_text)
                    .hint_text(format!("${:04X}", self.addr))
                    .desired_width(90.0),
            );
            if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                if let Some(a) = symbols.parse_address(&self.addr_text) {
                    self.addr = a;
                }
                self.addr_text.clear();
            }
            ui.checkbox(&mut self.screen_layout, "screen layout");
        });
        ui.horizontal(|ui| {
            ui.add_enabled(
                !self.screen_layout,
                egui::DragValue::new(&mut self.width).range(1..=32).prefix("width ").suffix(" B"),
            );
            ui.add_enabled(
                !self.screen_layout,
                egui::DragValue::new(&mut self.height).range(1..=256).prefix("height "),
            );
            ui.add(egui::DragValue::new(&mut self.zoom).range(1..=8).prefix("zoom ").suffix("x"));
            ui.checkbox(&mut self.invert, "invert");
            ui.checkbox(&mut self.grid, "8x8 grid");
        });
        let step_row = if self.screen_layout { 32 } else { self.width as u16 };
        let page = if self.screen_layout { 6144 } else { (self.width * self.height) as u16 };
        ui.horizontal(|ui| {
            for (label, delta) in [
                ("−page", -(page as i32)),
                ("−row", -(step_row as i32)),
                ("−1", -1),
                ("+1", 1),
                ("+row", step_row as i32),
                ("+page", page as i32),
            ] {
                if ui.small_button(label).clicked() {
                    self.addr = self.addr.wrapping_add(delta as u16);
                }
            }
            ui.label(
                RichText::new(format!("${:04X} {}", self.addr, symbols.label(self.addr).unwrap_or(""))).monospace(),
            );
            if ui.button("Export PNG…").clicked() {
                let (w, h, px) = self.render(data);
                let rgba: Vec<u8> = px
                    .iter()
                    .flat_map(|&on| if on != self.invert { [0, 0, 0, 255] } else { [255, 255, 255, 255] })
                    .collect();
                if let Some(p) = rfd::FileDialog::new()
                    .set_file_name(format!("gfx-{:04X}.png", self.addr))
                    .add_filter("PNG", &["png"])
                    .save_file()
                    && let Err(e) = crate::screenshot::write_png(&p, w, h, &rgba)
                {
                    log::error!("{e}");
                }
            }
        });
        let key =
            (d.mem_version, self.addr, self.width, self.height, self.screen_layout, self.invert, self.grid, self.bank);
        if self.key != Some(key) || self.texture.is_none() {
            self.key = Some(key);
            let (w, h, px) = self.render(data);
            let mut pixels: Vec<Color32> =
                px.iter()
                    .map(|&on| {
                        if on != self.invert { Color32::from_rgb(20, 20, 30) } else { Color32::from_rgb(225, 225, 210) }
                    })
                    .collect();
            if self.grid {
                for y in 0..h {
                    for x in 0..w {
                        if (x % 8 == 7 || y % 8 == 7) && !(px[(y * w + x) as usize] != self.invert) {
                            pixels[(y * w + x) as usize] = Color32::from_rgb(200, 205, 225);
                        }
                    }
                }
            }
            let image = egui::ColorImage::new([w as usize, h as usize], pixels);
            match &mut self.texture {
                Some(t) => t.set(image, egui::TextureOptions::NEAREST),
                None => self.texture = Some(ui.ctx().load_texture("gfxview", image, egui::TextureOptions::NEAREST)),
            }
        }
        if let Some(t) = &self.texture {
            let size = t.size_vec2() * self.zoom as f32;
            egui::ScrollArea::both().show(ui, |ui| {
                let r = ui.add(egui::Image::from_texture((t.id(), size)).sense(egui::Sense::hover()));
                // Mouse wheel over the picture steps through memory by rows.
                if r.hovered() {
                    self.scroll_acc += ui.input(|i| i.smooth_scroll_delta.y);
                    while self.scroll_acc.abs() >= 12.0 {
                        let rows = if self.scroll_acc > 0.0 { -1i32 } else { 1 };
                        self.scroll_acc -= 12.0 * self.scroll_acc.signum();
                        self.addr = self.addr.wrapping_add((rows * step_row as i32) as u16);
                    }
                    if let Some(p) = r.hover_pos() {
                        let x = ((p.x - r.rect.min.x) / self.zoom as f32) as u32;
                        let y = ((p.y - r.rect.min.y) / self.zoom as f32) as u32;
                        let a = if self.screen_layout {
                            let off = ((y & 0xC0) << 5) | ((y & 0x07) << 8) | ((y & 0x38) << 2);
                            self.addr.wrapping_add((off + x / 8) as u16)
                        } else {
                            self.addr.wrapping_add((y * self.width + x / 8) as u16)
                        };
                        r.on_hover_text(format!("${a:04X}"));
                    }
                }
            });
        }
    }
}
