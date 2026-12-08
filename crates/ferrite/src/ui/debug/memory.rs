//! Memory: hex editor (CPU view or a RAM bank) and a 64K memory map.

use egui::{Color32, RichText};

use super::super::Action;
use crate::emu::{DebugCmd, DebugSnapshot};
use crate::symbols::Symbols;

/// The memory map's access colours (theme chart palette).
const MAP_WRITE: Color32 = crate::ui::theme::VERMILION;
const MAP_EXEC: Color32 = crate::ui::theme::BLUISH_GREEN;
const MAP_READ: Color32 = crate::ui::theme::SKY;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Hex,
    Map,
}

pub struct MemoryView {
    tab: Tab,
    /// `None` = what the CPU sees; `Some(n)` = RAM bank n.
    bank: Option<u8>,
    goto: String,
    scroll_to: Option<u16>,
    edit: Option<(u16, String)>,
    /// Memory map state: previous image, write heat, texture.
    read_heat: Vec<u8>,
    write_heat: Vec<u8>,
    exec_heat: Vec<u8>,
    version: u64,
    texture: Option<egui::TextureHandle>,
}

impl Default for MemoryView {
    fn default() -> Self {
        MemoryView {
            tab: Tab::Hex,
            bank: None,
            goto: String::new(),
            scroll_to: None,
            edit: None,
            read_heat: vec![0; 65536],
            write_heat: vec![0; 65536],
            exec_heat: vec![0; 65536],
            version: 0,
            texture: None,
        }
    }
}

const ROW_BYTES: usize = 16;

impl MemoryView {
    pub fn bank(&self) -> Option<u8> {
        self.bank
    }

    pub fn goto(&mut self, addr: u16) {
        self.tab = Tab::Hex;
        self.bank = None;
        self.scroll_to = Some(addr);
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, d: &DebugSnapshot, symbols: &Symbols, actions: &mut Vec<Action>) {
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.tab, Tab::Hex, "Hex editor");
            ui.selectable_value(&mut self.tab, Tab::Map, "Memory map");
            ui.separator();
            let label = match self.bank {
                None => "CPU view (64K)".to_string(),
                Some(b) => format!("RAM bank {b}"),
            };
            egui::ComboBox::from_id_salt("membank").selected_text(label).show_ui(ui, |ui| {
                ui.selectable_value(&mut self.bank, None, "CPU view (64K)");
                if d.model.has_ay() || matches!(d.model, zx::Model::Pentagon128) {
                    for b in 0..8 {
                        ui.selectable_value(&mut self.bank, Some(b), format!("RAM bank {b}"));
                    }
                }
            });
        });
        if !d.paging.is_empty() {
            ui.label(RichText::new(&d.paging).small().color(Color32::GRAY));
        }
        match self.tab {
            Tab::Hex => self.hex(ui, d, symbols, actions),
            Tab::Map => self.map(ui, d),
        }
    }

    fn data<'a>(&self, d: &'a DebugSnapshot) -> &'a [u8] {
        match (self.bank, &d.bank) {
            (Some(b), Some((sb, data))) if *sb == b => data,
            (Some(_), _) => &[],
            (None, _) => &d.mem,
        }
    }

    fn hex(&mut self, ui: &mut egui::Ui, d: &DebugSnapshot, symbols: &Symbols, actions: &mut Vec<Action>) {
        ui.horizontal(|ui| {
            let r = ui
                .add(egui::TextEdit::singleline(&mut self.goto).hint_text("go to address/label").desired_width(140.0));
            if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                self.scroll_to = symbols.parse_address(&self.goto);
            }
            for (name, v) in
                [("PC", d.cpu.pc), ("SP", d.cpu.sp), ("HL", d.cpu.hl), ("IX", d.cpu.ix), ("Screen", 0x4000)]
            {
                if ui.small_button(name).clicked() {
                    self.scroll_to = Some(v);
                }
            }
        });
        let data = self.data(d);
        if data.is_empty() {
            ui.label("Waiting for the bank…");
            return;
        }
        let editable = true;
        ui.label(RichText::new("Click a byte to edit it (hex, Enter writes).").small().color(Color32::GRAY));
        let rows = data.len() / ROW_BYTES;
        let row_h = ui.text_style_height(&egui::TextStyle::Monospace) + 2.0;
        let mut area = egui::ScrollArea::vertical().auto_shrink([false, false]).id_salt("hexscroll");
        if let Some(a) = self.scroll_to.take() {
            let row = (a as usize % data.len().max(1)) / ROW_BYTES;
            area = area.vertical_scroll_offset((row as f32 * (row_h + ui.spacing().item_spacing.y) - 60.0).max(0.0));
        }
        let pc = d.cpu.pc as usize;
        area.show_rows(ui, row_h, rows, |ui, range| {
            for row in range {
                let base = row * ROW_BYTES;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 3.0;
                    let addr_text = match self.bank {
                        None => format!("{base:04X}"),
                        Some(b) => format!("{b}:{base:04X}"),
                    };
                    ui.label(RichText::new(addr_text).monospace().color(Color32::from_rgb(130, 200, 255)));
                    for i in 0..ROW_BYTES {
                        let a = base + i;
                        let v = data[a];
                        if editable && self.edit.as_ref().is_some_and(|(ea, _)| *ea as usize == a) {
                            let (_, text) = self.edit.as_mut().unwrap();
                            let r = ui.add(
                                egui::TextEdit::singleline(text).desired_width(18.0).font(egui::TextStyle::Monospace),
                            );
                            r.request_focus();
                            if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                                if let Ok(v) = u8::from_str_radix(text.trim(), 16) {
                                    let cmd = match self.bank {
                                        None => DebugCmd::Poke(a as u16, v),
                                        Some(b) => DebugCmd::PokeBank(b, a as u16, v),
                                    };
                                    actions.push(Action::Debug(cmd));
                                }
                                // Continue with the next byte.
                                self.edit = Some(((a + 1) as u16, String::new()));
                            } else if ui.input(|i| i.key_pressed(egui::Key::Escape)) || r.lost_focus() && !r.has_focus()
                            {
                                self.edit = None;
                            }
                            continue;
                        }
                        let mut rt = RichText::new(format!("{v:02X}")).monospace();
                        if self.bank.is_none() && a == pc {
                            rt = rt.color(super::PC_COLOR);
                        } else if v == 0 {
                            rt = rt.color(Color32::from_rgb(110, 110, 110));
                        }
                        let r = ui.add(egui::Label::new(rt).sense(egui::Sense::click()));
                        if editable && r.clicked() {
                            self.edit = Some((a as u16, String::new()));
                        }
                        if self.bank.is_none() {
                            crate::ui::travel::byte_menu(&r, a as u16, actions);
                            r.on_hover_text(symbols.describe(a as u16));
                        }
                    }
                    let ascii: String = data[base..base + ROW_BYTES]
                        .iter()
                        .map(|&b| if (0x20..0x7F).contains(&b) { b as char } else { '.' })
                        .collect();
                    ui.label(RichText::new(ascii).monospace().color(Color32::GRAY));
                });
            }
        });
    }

    /// The memory map tab is showing (the emulation then tracks accesses).
    pub fn map_shown(&self) -> bool {
        self.tab == Tab::Map
    }

    /// 64K as a 256x256 grid, one pixel per byte: brightness = contents;
    /// vermilion = written, bluish green = executed, blue = read recently
    /// (from the machine's access tracking), fading over about a second.
    fn map(&mut self, ui: &mut egui::Ui, d: &DebugSnapshot) {
        if d.mem_version != self.version || self.texture.is_none() {
            self.version = d.mem_version;
            for h in self.read_heat.iter_mut().chain(self.write_heat.iter_mut()).chain(self.exec_heat.iter_mut()) {
                *h = h.saturating_sub(24);
            }
            for (i, &a) in d.access.iter().enumerate() {
                if a & 1 != 0 {
                    self.read_heat[i] = 255;
                }
                if a & 2 != 0 {
                    self.write_heat[i] = 255;
                }
                if a & 4 != 0 {
                    self.exec_heat[i] = 255;
                }
            }
            // Okabe-Ito colours (apart under colour blindness), each blended
            // in by how recent the access was; writes on top.
            let mix = |c: [u8; 3], to: Color32, h: u8| -> [u8; 3] {
                let t = h as u32;
                let m = |a: u8, b: u8| ((a as u32 * (255 - t) + b as u32 * t) / 255) as u8;
                [m(c[0], to.r()), m(c[1], to.g()), m(c[2], to.b())]
            };
            let mut pixels = Vec::with_capacity(65536);
            for i in 0..65536 {
                let v = d.mem[i];
                let base = 20 + (v as u32 * 70 / 255) as u8;
                let mut c = [base, base, base];
                if i < 0x4000 {
                    c[2] = c[2].saturating_add(25);
                } else if i < 0x5B00 {
                    c[0] = c[0].saturating_add(15);
                    c[2] = c[2].saturating_add(15);
                }
                c = mix(c, MAP_READ, self.read_heat[i] / 4 * 3);
                c = mix(c, MAP_EXEC, self.exec_heat[i]);
                c = mix(c, MAP_WRITE, self.write_heat[i]);
                pixels.push(Color32::from_rgb(c[0], c[1], c[2]));
            }
            let image = egui::ColorImage::new([256, 256], pixels);
            match &mut self.texture {
                Some(t) => t.set(image, egui::TextureOptions::NEAREST),
                None => self.texture = Some(ui.ctx().load_texture("memmap", image, egui::TextureOptions::NEAREST)),
            }
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.label(RichText::new("Each pixel is a byte (rows of 256), lit when recently").small().weak());
            for (c, name) in [(MAP_WRITE, "written"), (MAP_EXEC, "executed"), (MAP_READ, "read")] {
                let (r, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
                ui.painter().rect_filled(r, 1.0, c);
                ui.label(RichText::new(name).small().weak());
            }
            ui.label(RichText::new("· ROM and screen tinted · hover a byte for what happened to it").small().weak());
        });
        if let Some(t) = &self.texture {
            let side = ui.available_width().min(ui.available_height() - 20.0).clamp(256.0, 768.0);
            let r = ui.add(egui::Image::from_texture((t.id(), egui::vec2(side, side))).sense(egui::Sense::click()));
            if let Some(p) = r.hover_pos() {
                let x = ((p.x - r.rect.min.x) / side * 256.0).clamp(0.0, 255.0) as u16;
                let y = ((p.y - r.rect.min.y) / side * 256.0).clamp(0.0, 255.0) as u16;
                let addr = y * 256 + x;
                let a = addr as usize;
                let seen: Vec<&str> = [(self.write_heat[a], "written"), (self.exec_heat[a], "executed"), (self.read_heat[a], "read")]
                    .into_iter()
                    .filter(|(h, _)| *h > 0)
                    .map(|(_, n)| n)
                    .collect();
                let seen = if seen.is_empty() { String::new() } else { format!(", recently {}", seen.join(" and ")) };
                r.clone().on_hover_text(format!(
                    "${addr:04X} = ${:02X}{seen} (click: open in the hex editor)",
                    d.mem[a]
                ));
                if r.clicked() {
                    self.goto(addr);
                }
            }
        }
    }
}
