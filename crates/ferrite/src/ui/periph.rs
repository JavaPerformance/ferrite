//! Interface 1 (Microdrives, RS232 terminal) and printer tabs.

use egui::{Color32, RichText};

use super::Action;
use crate::config::Config;
use crate::emu::Status;

#[derive(Clone, Debug, PartialEq)]
pub enum PeriphAction {
    ChooseIf1Rom,
    AttachIf1,
    DetachIf1,
    MdrInsert(usize),
    MdrBlank(usize),
    MdrSave(usize),
    MdrEject(usize),
    Rs232Send(Vec<u8>),
    AttachPrinter { alphacom: bool },
    DetachPrinter,
    SavePaper,
    TearOff,
    LightGun(Option<zx::peripherals::LightGunKind>),
}

/// The printer's paper: PNG bytes and rows.
type Paper = std::sync::Arc<(Vec<u8>, usize)>;

#[derive(Default)]
pub struct PeriphWindows {
    pub if1_open: bool,
    pub printer_open: bool,
    terminal: String,
    line: String,
    /// The paper image shown, and its texture.
    paper: Option<(Paper, egui::TextureHandle)>,
}

impl PeriphWindows {
    /// Bytes from the Spectrum's RS232 port.
    pub fn rs232(&mut self, bytes: &[u8]) {
        for &b in bytes {
            match b {
                b'\r' => self.terminal.push('\n'),
                b'\n' => {}
                0x60 => self.terminal.push('£'),
                0x7F => self.terminal.push('©'),
                0x20..=0x7E => self.terminal.push(b as char),
                _ => {}
            }
        }
        // Keep the last 64 KB.
        if self.terminal.len() > 65536 {
            let cut = self.terminal.len() - 65536;
            let cut = (cut..self.terminal.len()).find(|&i| self.terminal.is_char_boundary(i)).unwrap_or(0);
            self.terminal.drain(..cut);
        }
    }

    pub fn if1_ui(&mut self, ui: &mut egui::Ui, cfg: &mut Config, st: &Status, actions: &mut Vec<Action>) {
        let act = |a: PeriphAction| Action::Periph(a);
        ui.label("Microdrives and RS232. The Interface 1 needs its 8 KB ROM (edition 1 or 2), which Ferrite does not include. While it is attached the CPU uses the interpreter (turbo works, the LLVM engine does not).");
        ui.horizontal(|ui| {
            ui.label("ROM:");
            let name = cfg.if1.rom.as_ref().map_or("(none)".to_string(), |p| p.display().to_string());
            ui.label(RichText::new(name).monospace());
            if ui.button("Choose…").clicked() {
                actions.push(act(PeriphAction::ChooseIf1Rom));
            }
        });
        let Some(i) = &st.if1 else {
            if ui.add_enabled(cfg.if1.rom.is_some(), egui::Button::new("Attach (power cycle)")).clicked() {
                actions.push(act(PeriphAction::AttachIf1));
            }
            return;
        };
        ui.horizontal(|ui| {
            ui.label(RichText::new("Attached").color(Color32::from_rgb(120, 220, 120)));
            if ui.button("Detach").clicked() {
                actions.push(act(PeriphAction::DetachIf1));
            }
        });
        ui.separator();
        egui::Grid::new("mdr").striped(true).show(ui, |ui| {
            for d in 1..=8 {
                ui.label(RichText::new(format!("M{d}")).strong());
                match &i.drives[d - 1] {
                    Some((name, modified)) => {
                        ui.label(format!("{name}{}", if *modified { " (modified)" } else { "" }));
                        ui.horizontal(|ui| {
                            if ui.small_button("Save…").clicked() {
                                actions.push(act(PeriphAction::MdrSave(d)));
                            }
                            if ui.small_button("Eject").clicked() {
                                actions.push(act(PeriphAction::MdrEject(d)));
                            }
                        });
                    }
                    None => {
                        ui.label(RichText::new("empty").weak());
                        ui.horizontal(|ui| {
                            if ui.small_button("Insert…").clicked() {
                                actions.push(act(PeriphAction::MdrInsert(d)));
                            }
                            if ui
                                .small_button("Blank")
                                .on_hover_text("An unformatted cartridge (FORMAT \"m\";1;\"name\")")
                                .clicked()
                            {
                                actions.push(act(PeriphAction::MdrBlank(d)));
                            }
                        });
                    }
                }
                ui.end_row();
            }
        });
        ui.separator();
        ui.horizontal(|ui| {
            ui.label(RichText::new("RS232 terminal").strong());
            if ui.small_button("Clear").clicked() {
                self.terminal.clear();
            }
        });
        ui.label(
            RichText::new("Output of LPRINT/PRINT #n via the \"t\"/\"b\" channels; typed lines go to INPUT #4.")
                .small()
                .weak(),
        );
        egui::ScrollArea::vertical()
            .id_salt("rs232")
            .max_height(160.0)
            .stick_to_bottom(true)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.add(egui::Label::new(RichText::new(&self.terminal).monospace()).wrap());
            });
        ui.horizontal(|ui| {
            let r = ui.add(egui::TextEdit::singleline(&mut self.line).hint_text("type a line").desired_width(300.0));
            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if ui.button("Send").clicked() || enter {
                let mut bytes: Vec<u8> = self.line.chars().map(|c| if c.is_ascii() { c as u8 } else { b'?' }).collect();
                bytes.push(b'\r');
                actions.push(act(PeriphAction::Rs232Send(bytes)));
                self.line.clear();
            }
        });
    }

    pub fn printer_ui(&mut self, ui: &mut egui::Ui, st: &Status, actions: &mut Vec<Action>) {
        let act = |a: PeriphAction| Action::Periph(a);
        let Some(p) = &st.printer else {
            ui.label("No printer attached.");
            ui.horizontal(|ui| {
                if ui.button("Attach ZX Printer").clicked() {
                    actions.push(act(PeriphAction::AttachPrinter { alphacom: false }));
                }
                if ui.button("Attach Alphacom 32").clicked() {
                    actions.push(act(PeriphAction::AttachPrinter { alphacom: true }));
                }
            });
            return;
        };
        ui.horizontal(|ui| {
            ui.label(if p.alphacom { "Alphacom 32" } else { "ZX Printer" });
            if ui.button("Save paper…").clicked() {
                actions.push(act(PeriphAction::SavePaper));
            }
            if ui.button("Tear off").clicked() {
                actions.push(act(PeriphAction::TearOff));
                self.paper = None;
            }
            if ui.button("Detach").clicked() {
                actions.push(act(PeriphAction::DetachPrinter));
            }
        });
        ui.label(RichText::new("COPY, LPRINT and LLIST print here.").small().weak());
        let Some(png) = &p.png else {
            ui.label(RichText::new("The paper is empty.").weak());
            return;
        };
        let stale = self.paper.as_ref().is_none_or(|(old, _)| !std::sync::Arc::ptr_eq(old, png));
        if stale && let Some(image) = decode_png(&png.0) {
            let tex = ui.ctx().load_texture("paper", image, egui::TextureOptions::NEAREST);
            self.paper = Some((png.clone(), tex));
        }
        if let Some((data, tex)) = &self.paper {
            ui.label(RichText::new(format!("{} rows", data.1)).small().weak());
            let size = tex.size_vec2();
            let w = ui.available_width().min(size.x * 2.0);
            egui::ScrollArea::vertical().stick_to_bottom(true).show(ui, |ui| {
                ui.add(egui::Image::from_texture((tex.id(), egui::vec2(w, size.y * w / size.x))));
            });
        }
    }
}

fn decode_png(data: &[u8]) -> Option<egui::ColorImage> {
    let mut dec = png::Decoder::new(std::io::Cursor::new(data));
    dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = dec.read_info().ok()?;
    let mut buf = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    let (w, h) = (info.width as usize, info.height as usize);
    let px: Vec<egui::Color32> = match info.color_type {
        png::ColorType::Rgba => buf
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| egui::Color32::from_rgba_unmultiplied(p[0], p[1], p[2], p[3]))
            .collect(),
        png::ColorType::Rgb => {
            buf.as_chunks::<3>().0.iter().map(|p| egui::Color32::from_rgb(p[0], p[1], p[2])).collect()
        }
        png::ColorType::GrayscaleAlpha => {
            buf.as_chunks::<2>().0.iter().map(|p| egui::Color32::from_gray(p[0])).collect()
        }
        _ => buf.iter().map(|&g| egui::Color32::from_gray(g)).collect(),
    };
    (px.len() >= w * h).then(|| egui::ColorImage::new([w, h], px[..w * h].to_vec()))
}
