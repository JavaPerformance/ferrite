//! The Project tab's Release button (U2): `crate::release` on a worker
//! thread, its steps while it runs, then where the files went, each check
//! with ✔ or ✖, and what was not made. The optional outputs (web page,
//! DivMMC folder, cassette inlay) are checkboxes kept in the settings
//! (`[release]`), and "Copy to The Spectrum's USB stick…" opens a dialog:
//! the removable drives, then a confirmation naming the drive and every
//! file; nothing is written before Copy.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};
use std::time::Instant;

use egui::RichText;

use crate::config::Config;
use crate::project::Project;
use crate::release::usb::{self, Device, Plan};
use crate::release::{self, Release};

enum Msg {
    Step(String),
    Done(Result<Release, String>),
}

struct Job {
    rx: Receiver<Msg>,
    step: String,
    started: Instant,
    project_closed: bool,
}

pub struct ReleasePanel {
    job: Option<Job>,
    /// The last release (or why it failed).
    pub last: Option<Result<Release, String>>,
    /// A release just finished: its one-line notice (the studio's toast)
    /// and whether something failed.
    pub finished: Option<(String, bool)>,
    /// "Copy to The Spectrum's USB stick" while its dialog is open.
    pub usb: Option<UsbDialog>,
    /// Where the dialog finds drives (the tests give a stand-in folder).
    pub find_devices: fn() -> Vec<Device>,
    /// Open the USB dialog when the running release is done.
    usb_after: bool,
}

impl Default for ReleasePanel {
    fn default() -> Self {
        ReleasePanel { job: None, last: None, finished: None, usb: None, find_devices: usb::devices, usb_after: false }
    }
}

/// The USB dialog's state.
pub struct UsbDialog {
    /// The release's folder and files.
    dir: PathBuf,
    files: Vec<release::File>,
    devices: Vec<Device>,
    chosen: Option<usize>,
    step: UsbStep,
    /// Why the chosen drive cannot take the files.
    error: Option<String>,
}

enum UsbStep {
    Choose,
    Confirm(Plan),
    Done(Result<Vec<String>, String>, String),
}

/// The usable drive when there is exactly one (with more, the user
/// chooses).
fn only_usable(devices: &[Device]) -> Option<usize> {
    let mut usable = devices.iter().enumerate().filter(|(_, d)| d.problem().is_none());
    match (usable.next(), usable.next()) {
        (Some((i, _)), None) => Some(i),
        _ => None,
    }
}

/// The release's options from the settings: today's date (UTC), the
/// user's TR-DOS ROM (to boot the `.trd`), the WAV's rate and bits, the
/// optional outputs, the user's esxDOS (to boot the DivMMC folder).
pub fn options(cfg: &Config, wav: zx_tape::WavOptions) -> release::Options {
    let trdos_rom = cfg.beta.rom.as_ref().and_then(|p| std::fs::read(p).ok()).filter(|r| r.len() == 0x4000);
    let esxdos = if cfg.release.divmmc {
        release::divmmc::esxdos(cfg.divmmc.firmware.as_deref(), cfg.divmmc.card.as_deref())
    } else {
        None
    };
    release::Options {
        date: super::fmt::date(std::time::SystemTime::now()),
        trdos_rom,
        wav,
        check: true,
        outputs: cfg.release,
        esxdos,
    }
}

impl ReleasePanel {
    /// An already-started release finishes in its own directory. Its files
    /// and USB prompt belong to that project only.
    pub(super) fn project_closed(&mut self) {
        self.last = None;
        self.usb = None;
        self.finished = None;
        if let Some(job) = &mut self.job {
            job.project_closed = true;
        }
    }

    pub fn busy(&self) -> bool {
        self.job.is_some()
    }

    /// Start releasing `project` (nothing while one runs).
    pub fn start(&mut self, project: &Project, o: release::Options) {
        if self.busy() {
            return;
        }
        let o_usb_after = o.outputs.usb_after;
        let (tx, rx) = channel();
        let p = Project { dir: project.dir.clone(), manifest: project.manifest.clone() };
        std::thread::Builder::new()
            .name("release".into())
            .spawn(move || {
                let step = tx.clone();
                let r = release::release(&p, &o, &|s| {
                    let _ = step.send(Msg::Step(s.to_string()));
                });
                let _ = tx.send(Msg::Done(r));
            })
            .expect("a thread for the release");
        self.usb_after = o_usb_after;
        self.job = Some(Job { rx, step: "Starting".into(), started: Instant::now(), project_closed: false });
        self.last = None;
        self.usb = None;
    }

    /// Open "Copy to The Spectrum's USB stick" for the last release.
    pub fn open_usb(&mut self) {
        let Some(Ok(r)) = &self.last else { return };
        let devices = (self.find_devices)();
        let chosen = only_usable(&devices);
        self.usb = Some(UsbDialog { dir: r.dir.clone(), files: r.files.clone(), devices, chosen, step: UsbStep::Choose, error: None });
    }

    /// Take the worker's news.
    pub fn poll(&mut self) {
        let Some(job) = &mut self.job else { return };
        while let Ok(m) = job.rx.try_recv() {
            match m {
                Msg::Step(s) => job.step = s,
                Msg::Done(r) => {
                    self.finished = Some(match &r {
                        Ok(rel) => (format!("Released: {}", rel.summary()), rel.failed() > 0),
                        Err(e) => (format!("Release failed: {e}"), true),
                    });
                    let ok = r.is_ok();
                    let attached = !job.project_closed;
                    self.last = attached.then_some(r);
                    self.job = None;
                    if ok && attached && self.usb_after {
                        self.open_usb();
                    }
                    return;
                }
            }
        }
    }

    /// The optional outputs' checkboxes, then the running release's step,
    /// or the last one's result.
    pub fn ui(&mut self, ui: &mut egui::Ui, cfg: &mut Config) {
        self.poll();
        ui.collapsing("Release options", |ui| {
            ui.horizontal_wrapped(|ui| {
                let o = &mut cfg.release;
                ui.checkbox(&mut o.web, "Web page")
                    .on_hover_text("web/: a page with the picture, the description, the controls and the files to download. It works offline and uses nothing from other sites; Ferrite never puts it online");
                ui.add_enabled(o.web, egui::Checkbox::new(&mut o.play, "Playable"))
                    .on_hover_text("web/play/: the page plays the game in the browser (Ferrite's web port, offline, started by a click). Needs the web port built (ports/web/build.sh)");
                ui.checkbox(&mut o.divmmc, "DivMMC folder")
                    .on_hover_text("divmmc/: the tape under 8.3 names for an SD card and esxDOS (checked through esxDOS when you have chosen its firmware)");
                ui.checkbox(&mut o.inlay, "Cassette inlay")
                    .on_hover_text("inlay/: a J-card to print (PDF, 300 dpi PNG, SVG) with cut and fold marks");
                ui.checkbox(&mut o.usb_after, "Then copy to the USB stick")
                    .on_hover_text("When the release is made, open \"Copy to The Spectrum's USB stick\" (you choose the drive and confirm)");
            });
        });
        self.usb_dialog(ui.ctx());
        if let Some(job) = &self.job {
            ui.horizontal_wrapped(|ui| {
                ui.spinner();
                ui.label(format!("Releasing: {}… ({})", job.step, super::fmt::duration(job.started.elapsed().as_secs_f64())));
            });
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
            return;
        }
        let Some(last) = &self.last else { return };
        let mut open = false;
        match last {
            Err(e) => {
                ui.add(egui::Label::new(RichText::new(format!("Release failed: {e}")).color(ui.visuals().warn_fg_color)).wrap());
            }
            Ok(r) => {
                let (icon, color) = if r.failed() == 0 {
                    ("✔", super::theme::OK)
                } else {
                    ("✖", ui.visuals().warn_fg_color)
                };
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(icon).color(color));
                    ui.label(RichText::new(format!("Released: {}", r.summary())).strong());
                });
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(r.dir.display().to_string()).monospace().small());
                    if ui.small_button("📋 Copy the path").clicked() {
                        ui.ctx().copy_text(r.dir.display().to_string());
                    }
                });
                if ui
                    .button("🔌 Copy to The Spectrum's USB stick…")
                    .on_hover_text("The .tap and the .tzx onto a FAT32 USB stick for The Spectrum (2024): you choose the drive and see every file before anything is written")
                    .clicked()
                {
                    open = true;
                }
                egui::CollapsingHeader::new(format!("Files and checks ({})", r.files.len()))
                    .id_salt("release-details")
                    .default_open(r.failed() > 0)
                    .show(ui, |ui| {
                        for f in &r.files {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(RichText::new(&f.name).monospace());
                                ui.label(RichText::new(super::fmt::size(f.bytes as u64)).weak());
                            })
                            .response
                            .on_hover_text(&f.what);
                        }
                        ui.add_space(4.0);
                        for c in &r.checks {
                            ui.horizontal_wrapped(|ui| {
                                if c.ok {
                                    ui.label(RichText::new("✔").color(super::theme::OK));
                                } else {
                                    ui.label(RichText::new("✖").color(super::theme::ERROR));
                                }
                                ui.label(format!("{}: {}", c.what, c.detail));
                            });
                        }
                        for n in &r.notes {
                            ui.add(egui::Label::new(RichText::new(n).weak()).wrap());
                        }
                    });
            }
        }
        if open {
            self.open_usb();
        }
    }

    /// The USB dialog: choose the drive, confirm the files, the result.
    fn usb_dialog(&mut self, ctx: &egui::Context) {
        let find = self.find_devices;
        let Some(d) = &mut self.usb else { return };
        let mut close = false;
        egui::Modal::new(egui::Id::unique("ferrite-release-usb")).show(ctx, |ui| {
            ui.set_max_width(560.0);
            let esc = ui.input(|i| i.key_pressed(egui::Key::Escape));
            match &d.step {
                UsbStep::Choose => {
                    ui.label(RichText::new("Copy to The Spectrum's USB stick").heading().strong());
                    ui.add_space(4.0);
                    ui.add(
                        egui::Label::new(
                            "The release's .tap and .tzx go to the top level of a FAT32 USB stick, under 8.3 names, \
                             for The Spectrum (2024) to load. Choose the drive:",
                        )
                        .wrap(),
                    );
                    ui.add_space(4.0);
                    if d.devices.is_empty() {
                        ui.label(RichText::new("No removable drive is mounted. Plug in the stick, wait until your system has mounted it, then Refresh.").weak());
                    }
                    for (i, dev) in d.devices.iter().enumerate() {
                        let problem = dev.problem();
                        ui.add_enabled_ui(problem.is_none(), |ui| {
                            ui.radio_value(&mut d.chosen, Some(i), dev.describe());
                        });
                        if let Some(p) = problem {
                            ui.add(egui::Label::new(RichText::new(format!("    Not usable: {p}.")).color(ui.visuals().warn_fg_color)).wrap());
                        }
                    }
                    if let Some(e) = &d.error {
                        ui.add(egui::Label::new(RichText::new(e).color(super::theme::ERROR)).wrap());
                    }
                    ui.add_space(8.0);
                    let mut next = false;
                    ui.horizontal(|ui| {
                        let usable = d.chosen.and_then(|i| d.devices.get(i)).is_some_and(|x| x.problem().is_none());
                        if ui.add_enabled(usable, egui::Button::new(RichText::new("Next…").strong())).clicked() {
                            next = true;
                        }
                        if ui.button("Refresh").clicked() {
                            d.devices = find();
                            d.chosen = only_usable(&d.devices);
                            d.error = None;
                        }
                        if ui.button("Cancel").clicked() || esc {
                            close = true;
                        }
                    });
                    if next && let Some(dev) = d.chosen.and_then(|i| d.devices.get(i)) {
                        match usb::stick_files(&d.dir, &d.files).and_then(|f| usb::plan(dev, f)) {
                            Ok(p) => d.step = UsbStep::Confirm(p),
                            Err(e) => d.error = Some(e),
                        }
                    }
                }
                UsbStep::Confirm(plan) => {
                    let label = if plan.device.label.is_empty() { "the drive".to_string() } else { plan.device.label.clone() };
                    ui.label(RichText::new(format!("Write {} files to {label}?", plan.files.len())).heading().strong());
                    ui.add_space(4.0);
                    ui.label("Drive:");
                    ui.label(RichText::new(format!("    {}", plan.device.describe())).strong());
                    if !plan.device.model.is_empty() {
                        ui.label(RichText::new(format!("    {} ({})", plan.device.model, plan.device.dev)).weak());
                    }
                    ui.add_space(4.0);
                    ui.label("Files, at the drive's top level:");
                    for f in &plan.files {
                        let replaces = f.replaces.map(|b| format!("  (replaces the file there, {})", super::fmt::size(b))).unwrap_or_default();
                        ui.label(RichText::new(format!("    {}  {}{replaces}", f.name, super::fmt::size(f.data.len() as u64))).monospace());
                    }
                    ui.add_space(4.0);
                    ui.label(RichText::new("Nothing else on the drive changes.").weak());
                    ui.add_space(8.0);
                    let mut go = false;
                    let mut back = false;
                    ui.horizontal(|ui| {
                        if ui.button(RichText::new(format!("Copy {} files", plan.files.len())).strong()).clicked() {
                            go = true;
                        }
                        if ui.button("Back").clicked() {
                            back = true;
                        }
                        if ui.button("Cancel").clicked() || esc {
                            close = true;
                        }
                    });
                    if go {
                        // The user's yes to this dialog: the confirmation.
                        let r = usb::write(plan, true);
                        d.step = UsbStep::Done(r, label);
                    } else if back {
                        d.step = UsbStep::Choose;
                    }
                }
                UsbStep::Done(r, label) => {
                    match r {
                        Ok(lines) => {
                            ui.label(RichText::new(format!("Copied to {label}")).heading().strong());
                            for l in lines {
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new("✔").color(super::theme::OK));
                                    ui.label(l);
                                });
                            }
                            ui.label(RichText::new("Eject the drive in your system before you unplug it.").weak());
                        }
                        Err(e) => {
                            ui.label(RichText::new("Not copied").heading().strong());
                            ui.add(egui::Label::new(RichText::new(e).color(super::theme::ERROR)).wrap());
                        }
                    }
                    ui.add_space(8.0);
                    if ui.button("Close").clicked() || esc {
                        close = true;
                    }
                }
            }
        });
        if close {
            self.usb = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::config::{TabId, UiMode};
    use crate::release::usb;
    use crate::script::Harness;

    thread_local! {
        static STICK: std::cell::RefCell<Option<std::path::PathBuf>> = const { std::cell::RefCell::new(None) };
    }

    /// The Project tab's Release button: the steps, then the folder, the
    /// files and every check passed (a Minimal project).
    #[test]
    fn release_button() {
        let dir = std::env::temp_dir().join(format!("ferrite-release-ui-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        crate::project::create(&dir, crate::project::Template::Minimal).unwrap();
        let mut h = Harness::new(UiMode::Studio);
        h.size = (1400.0, 1000.0);
        h.ui.project.set_project(&dir, &mut h.cfg).unwrap();
        h.ui.open_tab(TabId::Project);
        let failures = h.run("wait 3\nclick \"📦 Release\"\nwait 2\nexpect text \"Releasing:\"", 100);
        assert!(failures.is_empty(), "{failures:?}");
        let t0 = std::time::Instant::now();
        while h.ui.project.release.busy() {
            assert!(t0.elapsed().as_secs() < 300, "the release takes too long");
            std::thread::sleep(std::time::Duration::from_millis(50));
            let _ = h.run("wait 1", 10);
        }
        // Every file: the five, the DivMMC folder, the inlay's three, the
        // web page and the README.
        let failures = h.run(
            "wait 3\nexpect text \"checks passed\"\nclick \"Release options\"\nwait 3\nexpect text \"Cassette inlay\"\nclick \"Files and checks (11)\"\nwait 3\nexpect text \"README.txt\"\nexpect text \"web/index.html\"",
            100,
        );
        assert!(failures.is_empty(), "{failures:?}");
        let r = h.ui.project.release.last.as_ref().unwrap().as_ref().unwrap();
        assert_eq!(r.failed(), 0, "{:#?}", r.checks);
        assert!(r.dir.starts_with(dir.join("release")));
        for f in ["web/index.html", "web/picture.png"] {
            assert!(r.dir.join(f).is_file(), "{f}");
        }
        for (prefix, suffix) in [("divmmc/", ".TAP"), ("inlay/", "-inlay.pdf"), ("inlay/", "-inlay.png"), ("inlay/", "-inlay.svg")] {
            let f = r.files.iter().find(|f| f.name.starts_with(prefix) && f.name.ends_with(suffix)).expect(suffix);
            assert!(r.dir.join(&f.name).is_file(), "{}", f.name);
        }
        let release_dir = r.dir.clone();

        // The USB dialog, with a folder standing in for a stick: choose,
        // see every file, and nothing is written before Copy.
        let stick = dir.join("stick");
        std::fs::create_dir_all(&stick).unwrap();
        STICK.with(|s| *s.borrow_mut() = Some(stick.clone()));
        h.ui.project.release.find_devices = || STICK.with(|s| vec![usb::standin_device(s.borrow().as_ref().unwrap(), 64 << 20, 32 << 20)]);
        let failures = h.run(
            "wait 3\nclick \"Copy to The Spectrum's USB stick\"\nwait 3\nexpect text \"STANDIN (64 MB, FAT32, 32 MB free)\"\nclick \"Next…\"\nwait 3\n\
             expect text \"Write 2 files to STANDIN?\"\nexpect text \".TAP\"\nexpect text \".TZX\"",
            100,
        );
        assert!(failures.is_empty(), "{failures:?}");
        assert_eq!(std::fs::read_dir(&stick).unwrap().count(), 0, "nothing written before Copy");
        let failures = h.run("wait 3\nclick \"Copy 2 files\"\nwait 3\nexpect text \"Copied to STANDIN\"\nclick \"Close\"\nwait 2", 100);
        assert!(failures.is_empty(), "{failures:?}");
        let mut names: Vec<String> = std::fs::read_dir(&stick).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        assert_eq!(names.len(), 2, "{names:?}");
        assert!(names.iter().all(|n| crate::release::divmmc::safe_83(n)), "{names:?}");
        let tap = std::fs::read(stick.join(&names[0])).unwrap();
        assert!(names[0].ends_with(".TAP") && release_dir.read_dir().unwrap().flatten().any(|e| std::fs::read(e.path()).is_ok_and(|d| d == tap)));
        assert!(h.ui.project.release.usb.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
