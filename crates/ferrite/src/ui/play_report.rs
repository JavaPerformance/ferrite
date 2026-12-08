//! "Play it and tell me" (docs/studio/S8.md): the play report's window.
//! Robot players (S5's playtester) play the project's last build with
//! seeded runs in a worker thread; the report (crate zx-playreport) is
//! written to the project's `tmp/play-report/report.md` and shown here.
//! The AI designer's `play_report` tool writes the same report and can
//! add the player's view; without a model only that paragraph is missing.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};

use egui::RichText;

const DIR: &str = "tmp/play-report";

pub struct PlayReportUi {
    pub open: bool,
    pub runs: usize,
    pub minutes: f64,
    pub seed: u64,
    job: Option<Receiver<Result<String, String>>>,
    /// The report shown (report.md) and where it is.
    text: Option<(PathBuf, String)>,
    error: Option<String>,
}

impl Default for PlayReportUi {
    fn default() -> Self {
        PlayReportUi { open: false, runs: 2, minutes: 1.0, seed: 1, job: None, text: None, error: None }
    }
}

/// Play the project and write its report: report.md's text.
pub fn write_report(dir: &Path, runs: usize, minutes: f64, seed: u64) -> Result<String, String> {
    let loaded = crate::playtest::load(dir)?;
    let t = loaded.target;
    let p = crate::project::Project::open(dir)?;
    let generated = crate::project::known_generated(&p.manifest.name).unwrap_or_default();
    let built = p.build_replacing(&generated).map_err(|e| format!("the build failed: {e}"))?;
    let cfg = zx_playtest::session::Config {
        runs,
        minutes,
        machines: t.machines.clone(),
        policies: crate::playtest::default_policies(&t),
        seed,
        threads: 2,
        examples: 1,
    };
    let out = dir.join(DIR);
    let r = zx_playreport::play(&t, Some(&built.project.build.debug), &cfg, &out)?;
    r.write(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    Ok(r.markdown())
}

impl PlayReportUi {
    pub fn draw(&mut self, ctx: &egui::Context, dir: Option<PathBuf>) {
        if !self.open {
            return;
        }
        if let Some(rx) = &self.job {
            match rx.try_recv() {
                Ok(r) => {
                    self.job = None;
                    match (r, &dir) {
                        (Ok(md), Some(d)) => {
                            self.text = Some((d.join(DIR).join("report.md"), md));
                            self.error = None;
                        }
                        (Ok(_), None) => {}
                        (Err(e), _) => self.error = Some(e),
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => ctx.request_repaint_after(std::time::Duration::from_millis(100)),
                Err(_) => self.job = None,
            }
        }
        // The report already written for this project.
        if self.text.is_none()
            && let Some(d) = &dir
        {
            let path = d.join(DIR).join("report.md");
            if let Ok(md) = std::fs::read_to_string(&path) {
                self.text = Some((path, md));
            }
        }
        let mut open = self.open;
        egui::Window::new("Play report")
            .open(&mut open)
            .default_pos(egui::pos2(440.0, 40.0))
            .fixed_size([820.0, 700.0])
            .show(ctx, |ui| self.ui(ui, dir.as_deref()));
        self.open = open;
    }

    fn ui(&mut self, ui: &mut egui::Ui, dir: Option<&Path>) {
        let Some(dir) = dir else {
            ui.label("Open a game project first: the robot players play its last build.");
            return;
        };
        ui.label("Robot players (the playtester) play the game with seeded runs; the same seed writes the same report.");
        ui.horizontal(|ui| {
            ui.label("Runs per machine");
            ui.add(egui::DragValue::new(&mut self.runs).range(1..=20));
            ui.label("minutes each");
            ui.add(egui::DragValue::new(&mut self.minutes).range(0.1..=10.0).speed(0.1).fixed_decimals(1));
            ui.label("seed");
            ui.add(egui::DragValue::new(&mut self.seed));
            let busy = self.job.is_some();
            if ui.add_enabled(!busy, egui::Button::new("Play and write the report")).clicked() {
                let (tx, rx) = channel();
                let (d, runs, minutes, seed) = (dir.to_path_buf(), self.runs, self.minutes, self.seed);
                std::thread::spawn(move || {
                    let _ = tx.send(write_report(&d, runs, minutes, seed));
                });
                self.job = Some(rx);
                self.error = None;
            }
            if busy {
                ui.spinner();
                ui.label("Playing…");
            }
        });
        if let Some(e) = &self.error {
            ui.colored_label(egui::Color32::from_rgb(0xE0, 0x50, 0x48), e);
        }
        ui.separator();
        match &self.text {
            Some((path, md)) => {
                ui.label(RichText::new(format!("{}", path.display())).weak().small());
                egui::ScrollArea::both().max_height(600.0).auto_shrink([false, true]).show(ui, |ui| markdown(ui, md));
            }
            None => {
                ui.label(format!("No report yet: it is written to {DIR}/report.md in the project."));
            }
        }
    }
}

/// The report's Markdown, plainly: headings, tables, bullets, paragraphs.
fn markdown(ui: &mut egui::Ui, md: &str) {
    let mut lines = md.lines().peekable();
    let mut n = 0;
    while let Some(l) = lines.next() {
        if let Some(h) = l.strip_prefix("# ") {
            ui.label(RichText::new(h).heading());
        } else if let Some(h) = l.strip_prefix("## ").or_else(|| l.strip_prefix("### ")) {
            ui.add_space(6.0);
            ui.label(RichText::new(h).strong().size(16.0));
        } else if l.starts_with('|') {
            let mut rows = vec![l];
            while let Some(r) = lines.peek().filter(|r| r.starts_with('|')) {
                rows.push(r);
                lines.next();
            }
            n += 1;
            egui::Grid::new(("play-report-table", n)).striped(true).show(ui, |ui| {
                for r in rows {
                    // (The header's |---|---| line.)
                    if r.chars().all(|c| matches!(c, '|' | '-' | ':' | ' ')) {
                        continue;
                    }
                    let cells: Vec<&str> = r.trim().trim_matches('|').split(" | ").map(|c| c.trim().trim_matches('|').trim()).collect();
                    for c in cells {
                        // Long cells (a finding's evidence) wrap.
                        let text = c.replace("\\|", "|");
                        if text.len() > 48 {
                            ui.scope(|ui| {
                                ui.set_max_width(320.0);
                                ui.add(egui::Label::new(text).wrap());
                            });
                        } else {
                            ui.label(text);
                        }
                    }
                    ui.end_row();
                }
            });
        } else if let Some(b) = l.strip_prefix("* ") {
            ui.label(format!("• {b}"));
        } else if !l.trim().is_empty() {
            ui.label(l);
        }
    }
}
