//! DivMMC and Beta 128 tabs.

use egui::{Color32, RichText};

use super::Action;
use crate::config::Config;
use crate::emu::{Status, beta_drive_name};

#[derive(Clone, Debug, PartialEq)]
pub enum DiskAction {
    ChooseFirmware,
    AttachDivmmc,
    DetachDivmmc,
    InsertCard(usize),
    CardFromFolder { slot: usize, size_mb: u64 },
    SaveCard(usize),
    EjectCard(usize),
    Nmi,
    ChooseTrdosRom,
    AttachBeta,
    DetachBeta,
    BetaInsert(usize),
    BetaSave(usize),
    BetaExportTrd(usize),
    BetaEject(usize),
    BetaMagic,
}

const CARD_SIZES: [u64; 6] = [32, 64, 128, 256, 512, 1024];

#[derive(Default)]
pub struct DiskWindows {
    pub divmmc_open: bool,
    pub beta_open: bool,
    card_mb: Option<u64>,
}

impl DiskWindows {
    pub fn beta_ui(&mut self, ui: &mut egui::Ui, cfg: &mut Config, st: &Status, actions: &mut Vec<Action>) {
        beta(ui, cfg, st, actions);
    }

    pub fn divmmc_ui(&mut self, ui: &mut egui::Ui, cfg: &mut Config, st: &Status, actions: &mut Vec<Action>) {
        let act = |a: DiskAction| Action::Disk(a);
        ui.horizontal_wrapped(|ui| {
            ui.label("An SD card interface; it needs the esxDOS firmware, which Ferrite does not include. Get it from");
            ui.hyperlink_to("esxdos.org", "https://esxdos.org");
            ui.label("(the file ESXMMC.BIN).");
        });
        ui.separator();
        ui.horizontal(|ui| {
            ui.label("Firmware:");
            let name = cfg.divmmc.firmware.as_ref().map_or("(none)".to_string(), |p| p.display().to_string());
            ui.label(RichText::new(name).monospace());
            if ui.button("Choose…").clicked() {
                actions.push(act(DiskAction::ChooseFirmware));
            }
        });
        ui.horizontal(|ui| {
            ui.label("RAM:");
            ui.radio_value(&mut cfg.divmmc.ram_kb, 128, "128 KB");
            ui.radio_value(&mut cfg.divmmc.ram_kb, 512, "512 KB");
        });
        ui.checkbox(&mut cfg.divmmc.basic_rom_only, "Next / ZX-Uno style automap (48K BASIC ROM only)");
        let attached = st.divmmc.is_some();
        ui.horizontal(|ui| {
            if attached {
                ui.label(RichText::new("Attached").color(Color32::from_rgb(120, 220, 120)));
                if ui.button("Detach").clicked() {
                    actions.push(act(DiskAction::DetachDivmmc));
                }
                if ui.button("NMI").on_hover_text("The DivMMC's NMI button (esxDOS file browser) — Shift+F6").clicked()
                {
                    actions.push(act(DiskAction::Nmi));
                }
            } else if ui.add_enabled(cfg.divmmc.firmware.is_some(), egui::Button::new("Attach (power cycle)")).clicked()
            {
                actions.push(act(DiskAction::AttachDivmmc));
            }
        });
        let Some(d) = &st.divmmc else { return };
        ui.separator();
        for slot in 0..2 {
            ui.label(RichText::new(format!("SD slot {slot}")).strong());
            match &d.cards[slot] {
                Some(c) => {
                    ui.label(format!(
                        "{} — {} MB{}",
                        c.name,
                        c.size / (1024 * 1024),
                        if c.modified { " (modified)" } else { "" }
                    ));
                    ui.horizontal(|ui| {
                        if ui.button("Save image…").clicked() {
                            actions.push(act(DiskAction::SaveCard(slot)));
                        }
                        if ui.button("Eject").clicked() {
                            actions.push(act(DiskAction::EjectCard(slot)));
                        }
                    });
                }
                None => {
                    ui.horizontal(|ui| {
                        if ui.button("Insert image…").on_hover_text(".img, .mmc, .hdf, .vhd (raw)").clicked() {
                            actions.push(act(DiskAction::InsertCard(slot)));
                        }
                        let mb = self.card_mb.get_or_insert(128);
                        egui::ComboBox::from_id_salt(("cardsize", slot))
                            .selected_text(format!("{mb} MB"))
                            .width(80.0)
                            .show_ui(ui, |ui| {
                                for s in CARD_SIZES {
                                    ui.selectable_value(mb, s, format!("{s} MB"));
                                }
                            });
                        if ui
                            .button("Make card from folder…")
                            .on_hover_text("A FAT card with the folder's files (put esxDOS's BIN and SYS in it)")
                            .clicked()
                        {
                            actions.push(act(DiskAction::CardFromFolder { slot, size_mb: *mb }));
                        }
                    });
                }
            }
        }
    }
}

fn beta(ui: &mut egui::Ui, cfg: &mut Config, st: &Status, actions: &mut Vec<Action>) {
    let act = |a: DiskAction| Action::Disk(a);
    ui.label("The Beta 128 disk interface needs a 16 KB TR-DOS ROM, which Ferrite does not include (version 5.03 or 5.04T is a good choice).");
    ui.separator();
    ui.horizontal(|ui| {
        ui.label("TR-DOS ROM:");
        let name = cfg.beta.rom.as_ref().map_or("(none)".to_string(), |p| p.display().to_string());
        ui.label(RichText::new(name).monospace());
        if ui.button("Choose…").clicked() {
            actions.push(act(DiskAction::ChooseTrdosRom));
        }
    });
    ui.checkbox(&mut cfg.beta.autoboot, "Boot into TR-DOS at power-on");
    let attached = st.beta.is_some();
    ui.horizontal(|ui| {
        if attached {
            ui.label(RichText::new("Attached").color(Color32::from_rgb(120, 220, 120)));
            if ui.button("Detach").clicked() {
                actions.push(act(DiskAction::DetachBeta));
            }
            if ui.button("Magic").on_hover_text("The magic button (NMI into TR-DOS) — Shift+F6").clicked() {
                actions.push(act(DiskAction::BetaMagic));
            }
        } else if ui.add_enabled(cfg.beta.rom.is_some(), egui::Button::new("Attach (power cycle)")).clicked() {
            actions.push(act(DiskAction::AttachBeta));
        }
    });
    let Some(b) = &st.beta else { return };
    ui.label(RichText::new("Opening a TRD, SCL, FDI or UDI disk boots it from drive A:.").weak());
    ui.separator();
    for d in 0..4 {
        ui.horizontal(|ui| {
            let light = if b.activity == Some(d) {
                RichText::new("⚫").color(Color32::from_rgb(255, 80, 60))
            } else {
                RichText::new("○").color(Color32::GRAY)
            };
            ui.label(light);
            ui.label(RichText::new(beta_drive_name(d)).strong());
            match &b.drives[d] {
                Some(disk) => {
                    ui.label(format!("{}{}", disk.name, if disk.modified { " (modified)" } else { "" }));
                    if ui.small_button("Save UDI…").on_hover_text("Save a working copy with the mounted track data").clicked() {
                        actions.push(act(DiskAction::BetaSave(d)));
                    }
                    if ui.small_button("Export TRD…").on_hover_text("Export standard 256-byte sectors. Custom track data stays on the mounted disk.").clicked() {
                        actions.push(act(DiskAction::BetaExportTrd(d)));
                    }
                    if ui.small_button("Eject").clicked() {
                        actions.push(act(DiskAction::BetaEject(d)));
                    }
                }
                None => {
                    ui.label(RichText::new("empty").weak());
                    if ui.small_button("Insert…").clicked() {
                        actions.push(act(DiskAction::BetaInsert(d)));
                    }
                }
            }
        });
        if let Some(disk) = &b.drives[d]
            && !disk.files.is_empty()
        {
            egui::CollapsingHeader::new(format!("Catalogue of {} ({} files)", beta_drive_name(d), disk.files.len()))
                .id_salt(("cat", d))
                .show(ui, |ui| {
                    egui::ScrollArea::vertical().max_height(140.0).id_salt(("catscroll", d)).show(ui, |ui| {
                        for f in &disk.files {
                            ui.label(RichText::new(f).monospace());
                        }
                    });
                });
        }
    }
}
