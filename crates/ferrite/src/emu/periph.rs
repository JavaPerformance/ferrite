//! Disk interfaces on the emulation thread: DivMMC (esxDOS, SD cards) and
//! Beta 128 (TR-DOS). Firmware and ROMs are supplied by the user.

use std::path::PathBuf;

use super::{Emu, Level};

#[derive(Clone, Debug, PartialEq)]
pub struct CardInfo {
    pub name: String,
    pub size: u64,
    pub modified: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DivmmcStatus {
    pub basic_rom_only: bool,
    pub cards: [Option<CardInfo>; 2],
}

#[derive(Clone, Debug, PartialEq)]
pub struct BetaDrive {
    pub name: String,
    pub modified: bool,
    pub files: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BetaStatus {
    pub drives: [Option<BetaDrive>; 4],
    /// Drive whose light is on.
    pub activity: Option<usize>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct If1Status {
    /// Microdrives 1-8 (index 0 = drive 1): name and modified.
    pub drives: [Option<(String, bool)>; 8],
}

/// The printer's paper so far.
#[derive(Clone, Debug, PartialEq)]
pub struct PrinterStatus {
    pub alphacom: bool,
    /// PNG (256 pixels wide) and its height in rows; refreshed while the
    /// printer window is open.
    pub png: Option<std::sync::Arc<(Vec<u8>, usize)>>,
}

pub enum PeriphCmd {
    AttachIf1(Vec<u8>),
    DetachIf1,
    /// Insert a cartridge in drive 1-8 (`None` = blank).
    MdrInsert {
        drive: usize,
        name: String,
        data: Option<Vec<u8>>,
    },
    MdrSave {
        drive: usize,
        path: PathBuf,
    },
    MdrEject(usize),
    Rs232Send(Vec<u8>),
    AttachPrinter {
        alphacom: bool,
    },
    DetachPrinter,
    PrinterClear,
    LightGun(Option<zx::peripherals::LightGunKind>),
    /// Aim (framebuffer pixels of the 352x296 picture) and trigger.
    AimGun {
        x: i32,
        y: i32,
        trigger: bool,
    },
    AttachDivmmc {
        firmware: Vec<u8>,
        ram_kb: usize,
    },
    DetachDivmmc,
    /// Insert a card image (`name` for the UI).
    InsertCard {
        slot: usize,
        name: String,
        image: Vec<u8>,
    },
    /// Write the card image to `path` and mark it saved.
    SaveCard {
        slot: usize,
        path: PathBuf,
    },
    EjectCard(usize),
    DivmmcNmi,
    BasicRomOnly(bool),
    AttachBeta {
        rom: Vec<u8>,
        autoboot: bool,
    },
    DetachBeta,
    BetaInsert {
        drive: usize,
        name: String,
        data: Vec<u8>,
    },
    BetaSave {
        drive: usize,
        path: PathBuf,
    },
    BetaEject(usize),
    BetaMagic,
}

/// Write a (possibly large) image in the background so the emulation does
/// not stall; report through `done`.
fn write_in_background(path: PathBuf, data: Vec<u8>, done: impl FnOnce(Result<PathBuf, String>) + Send + 'static) {
    let _ = std::thread::Builder::new().name("image writer".into()).spawn(move || {
        let r = std::fs::write(&path, &data).map(|_| path.clone()).map_err(|e| format!("{}: {e}", path.display()));
        done(r);
    });
}

impl Emu {
    fn notify_writer(&self) -> impl FnOnce(Result<PathBuf, String>) + Send + 'static {
        let shared = self.shared.clone();
        move |r| {
            let (level, text) = match r {
                Ok(p) => (Level::Info, format!("Saved {}", p.display())),
                Err(e) => (Level::Error, e),
            };
            shared.event(super::Event::Message(level, text));
        }
    }

    pub(super) fn periph(&mut self, c: PeriphCmd) {
        if self.net_active()
            && !matches!(c, PeriphCmd::SaveCard { .. } | PeriphCmd::BetaSave { .. } | PeriphCmd::MdrSave { .. })
        {
            if matches!(c, PeriphCmd::AimGun { .. }) {
                return;
            }
            self.msg(Level::Warning, "Disk interfaces cannot be changed during netplay");
            return;
        }
        match c {
            PeriphCmd::AttachDivmmc { firmware, ram_kb } => match self.machine.attach_divmmc(firmware, ram_kb) {
                Ok(()) => {
                    self.card_names = [None, None];
                    self.msg(Level::Info, format!("DivMMC attached ({ram_kb} KB RAM)"));
                    self.after_power_cycle();
                }
                Err(e) => self.msg(Level::Error, format!("DivMMC: {e}")),
            },
            PeriphCmd::DetachDivmmc => {
                // The UI offered to save modified cards first.
                let _ = self.machine.detach_divmmc();
                self.card_names = [None, None];
                self.msg(Level::Info, "DivMMC detached");
                self.after_power_cycle();
            }
            PeriphCmd::InsertCard { slot, name, image } => match self.machine.divmmc_insert_card(slot, image) {
                Ok(()) => {
                    self.msg(Level::Info, format!("{name} in SD slot {slot}"));
                    self.card_names[slot.min(1)] = Some(name);
                }
                Err(e) => self.msg(Level::Error, format!("{name}: {e}")),
            },
            PeriphCmd::SaveCard { slot, path } => match self.machine.divmmc_card(slot) {
                Some((image, _)) => {
                    let data = image.to_vec();
                    self.machine.divmmc_card_saved(slot);
                    self.card_names[slot.min(1)] = path.file_name().map(|n| n.to_string_lossy().into_owned());
                    write_in_background(path, data, self.notify_writer());
                }
                None => self.msg(Level::Warning, format!("No card in slot {slot}")),
            },
            PeriphCmd::EjectCard(slot) => {
                let _ = self.machine.divmmc_eject_card(slot);
                self.card_names[slot.min(1)] = None;
            }
            PeriphCmd::DivmmcNmi => {
                if self.machine.has_divmmc() {
                    self.machine.divmmc_nmi();
                } else if self.machine.has_beta128() {
                    self.machine.beta_magic();
                } else {
                    self.msg(Level::Warning, "No DivMMC or Beta 128 attached (Machine > Hardware)");
                }
            }
            PeriphCmd::BasicRomOnly(on) => self.machine.divmmc_set_basic_rom_only(on),
            PeriphCmd::AttachBeta { rom, autoboot } => match self.machine.attach_beta128(rom, autoboot) {
                Ok(()) => {
                    self.beta_names = Default::default();
                    self.msg(Level::Info, "Beta 128 attached");
                    self.after_power_cycle();
                }
                Err(e) => self.msg(Level::Error, format!("Beta 128: {e}")),
            },
            PeriphCmd::DetachBeta => {
                let _ = self.machine.detach_beta128();
                self.beta_names = Default::default();
                self.msg(Level::Info, "Beta 128 detached");
                self.after_power_cycle();
            }
            PeriphCmd::BetaInsert { drive, name, data } => match self.machine.beta_insert(drive, &data) {
                Ok(()) => {
                    self.msg(Level::Info, format!("{name} in drive {}", beta_drive_name(drive)));
                    self.beta_names[drive.min(3)] = Some(name);
                }
                Err(e) => self.msg(Level::Error, format!("{name}: {e}")),
            },
            PeriphCmd::BetaSave { drive, path } => match self.machine.beta_disk(drive) {
                Some((trd, _)) => {
                    // Saving clears "modified" only by ejecting and re-inserting
                    // the saved image, which keeps the drive's contents.
                    let reinsert = trd.clone();
                    let _ = self.machine.beta_eject(drive);
                    let _ = self.machine.beta_insert(drive, &reinsert);
                    self.beta_names[drive.min(3)] = path.file_name().map(|n| n.to_string_lossy().into_owned());
                    write_in_background(path, trd, self.notify_writer());
                }
                None => self.msg(Level::Warning, format!("No disk in drive {}", beta_drive_name(drive))),
            },
            PeriphCmd::BetaEject(drive) => {
                let _ = self.machine.beta_eject(drive);
                self.beta_names[drive.min(3)] = None;
            }
            PeriphCmd::BetaMagic => self.machine.beta_magic(),
            PeriphCmd::AttachIf1(rom) => match self.machine.attach_interface1(rom) {
                Ok(()) => {
                    self.mdr_names = Default::default();
                    self.msg(Level::Info, "Interface 1 attached (the CPU uses the interpreter while it is)");
                    self.after_power_cycle();
                }
                Err(e) => self.msg(Level::Error, e),
            },
            PeriphCmd::DetachIf1 => {
                let _ = self.machine.detach_interface1();
                self.mdr_names = Default::default();
                self.msg(Level::Info, "Interface 1 detached");
                self.after_power_cycle();
            }
            PeriphCmd::MdrInsert { drive, name, data } => {
                match self.machine.microdrive_insert(drive, data.as_deref()) {
                    Ok(()) => {
                        self.msg(Level::Info, format!("{name} in Microdrive {drive}"));
                        self.mdr_names[(drive.clamp(1, 8)) - 1] = Some(name);
                    }
                    Err(e) => self.msg(Level::Error, format!("Microdrive {drive}: {e}")),
                }
            }
            PeriphCmd::MdrSave { drive, path } => match self.machine.microdrive_image(drive) {
                Some((mdr, _)) => {
                    // Re-inserting the saved image clears "modified".
                    let _ = self.machine.microdrive_eject(drive);
                    let _ = self.machine.microdrive_insert(drive, Some(&mdr));
                    self.mdr_names[(drive.clamp(1, 8)) - 1] =
                        path.file_name().map(|n| n.to_string_lossy().into_owned());
                    write_in_background(path, mdr, self.notify_writer());
                }
                None => self.msg(Level::Warning, format!("No cartridge in Microdrive {drive}")),
            },
            PeriphCmd::MdrEject(drive) => {
                let _ = self.machine.microdrive_eject(drive);
                self.mdr_names[(drive.clamp(1, 8)) - 1] = None;
            }
            PeriphCmd::Rs232Send(bytes) => self.machine.rs232_send(&bytes),
            PeriphCmd::AttachPrinter { alphacom } => {
                self.machine.attach_printer(alphacom);
                self.printer_alphacom = alphacom;
                self.printer_rows = usize::MAX;
                self.msg(Level::Info, if alphacom { "Alphacom 32 attached" } else { "ZX Printer attached" });
            }
            PeriphCmd::DetachPrinter => self.machine.detach_printer(),
            PeriphCmd::PrinterClear => {
                self.machine.printer_clear();
                self.printer_rows = usize::MAX;
            }
            PeriphCmd::LightGun(kind) => {
                self.machine.set_light_gun(kind);
                self.light_gun = kind;
            }
            PeriphCmd::AimGun { x, y, trigger } => self.machine.aim_light_gun(x, y, trigger),
        }
        self.publish_status(true);
    }

    fn after_power_cycle(&mut self) {
        self.keys_applied = 0;
        self.joy_applied = [0; 6];
        self.debug_stopped = false;
        self.rewind.clear();
    }

    pub(super) fn divmmc_status(&self) -> Option<DivmmcStatus> {
        if !self.machine.has_divmmc() {
            return None;
        }
        let card = |slot: usize| {
            self.machine.divmmc_card(slot).map(|(img, modified)| CardInfo {
                name: self.card_names[slot].clone().unwrap_or_else(|| "card".into()),
                size: img.len() as u64,
                modified,
            })
        };
        Some(DivmmcStatus { basic_rom_only: self.basic_rom_only, cards: [card(0), card(1)] })
    }

    /// The Beta 128's drives (catalogues read at most twice a second).
    pub(super) fn beta_status(&mut self, refresh_catalogue: bool) -> Option<BetaStatus> {
        if !self.machine.has_beta128() {
            return None;
        }
        let old = self.status.beta.take();
        let drives = std::array::from_fn(|d| {
            let (trd, modified) = self.machine.beta_disk(d)?;
            let files = match (&old, refresh_catalogue) {
                (Some(o), false) => o.drives[d].as_ref().map(|x| x.files.clone()).unwrap_or_default(),
                // Read from the image: names with lengths, deleted files
                // left out (`Machine::beta_catalogue` gives names only).
                _ => zx::beta::Disk::from_trd(&trd)
                    .map(|disk| {
                        disk.catalogue()
                            .iter()
                            .filter(|f| !f.deleted)
                            .map(|f| format!("{}  {:>5} bytes", f.display_name(), f.length))
                            .collect()
                    })
                    .unwrap_or_default(),
            };
            Some(BetaDrive { name: self.beta_names[d].clone().unwrap_or_else(|| "disk".into()), modified, files })
        });
        Some(BetaStatus { drives, activity: self.machine.beta_activity() })
    }
}

impl Emu {
    pub(super) fn if1_status(&self) -> Option<If1Status> {
        if !self.machine.has_interface1() {
            return None;
        }
        let drives = std::array::from_fn(|i| {
            let (_, modified) = self.machine.microdrive_image(i + 1)?;
            Some((self.mdr_names[i].clone().unwrap_or_else(|| "cartridge".into()), modified))
        });
        Some(If1Status { drives })
    }

    /// The paper, re-encoded only when it grew (and the window wants it).
    pub(super) fn printer_status(&mut self, want_png: bool) -> Option<PrinterStatus> {
        if !self.machine.has_printer() {
            return None;
        }
        let mut png = self.status.printer.as_ref().and_then(|p| p.png.clone());
        if want_png
            && self.printer_at.elapsed() > std::time::Duration::from_millis(200)
            && let Some((data, rows)) = self.machine.printer_png()
        {
            self.printer_at = std::time::Instant::now();
            if rows != self.printer_rows || png.is_none() {
                self.printer_rows = rows;
                png = Some(std::sync::Arc::new((data, rows)));
            }
        }
        Some(PrinterStatus { alphacom: self.printer_alphacom, png })
    }

    /// Text the Spectrum sent out of the RS232 port.
    pub(super) fn collect_rs232(&mut self) {
        if self.machine.has_interface1() {
            let out = self.machine.rs232_take();
            if !out.is_empty() {
                self.shared.event(super::Event::Rs232(out));
            }
        }
    }
}

pub fn beta_drive_name(d: usize) -> &'static str {
    ["A:", "B:", "C:", "D:"][d.min(3)]
}
