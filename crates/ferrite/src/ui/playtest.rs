//! The Playtest tab (docs/studio/S5.md): start a robot playtest of the
//! project (or the last file opened), watch it run, and read the results:
//! the findings grouped and ranked, each with "Open replay" at the moment
//! (paused); the clash heat map over the screen; the rooms the runs
//! reached. Results are local files (findings.json, report.html, replays)
//! in the project's build/playtest folder.

use std::path::{Path, PathBuf};

use egui::{RichText, vec2};
use zx::Model;
use zx_playtest::policy::Policy;
use zx_playtest::session::{Group, Phase, Session};

use super::{Action, theme};
use crate::playtest::{Ask, Job};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum View {
    #[default]
    Findings,
    Clash,
    Rooms,
    Runs,
}

pub struct PlaytestUi {
    pub open: bool,
    /// The game: a project folder or a tape or snapshot.
    path: String,
    /// The path follows the open project (until edited).
    path_edited: bool,
    runs: usize,
    minutes: f64,
    m48: bool,
    m128: bool,
    /// In `Policy::ALL` order.
    policies: [bool; 4],
    seed: u64,
    job: Option<Job>,
    session: Option<(Session, PathBuf)>,
    view: View,
    error: Option<String>,
    /// Which machine's heat map and rooms.
    machine: usize,
    heat: Option<(String, egui::TextureHandle)>,
    rooms: Option<(String, egui::TextureHandle)>,
    earlier: Vec<PathBuf>,
    earlier_for: String,
}

impl Default for PlaytestUi {
    fn default() -> Self {
        PlaytestUi {
            open: false,
            path: String::new(),
            path_edited: false,
            runs: 10,
            minutes: 2.0,
            m48: true,
            m128: true,
            policies: [true; 4],
            seed: 1,
            job: None,
            session: None,
            view: View::Findings,
            error: None,
            machine: 0,
            heat: None,
            rooms: None,
            earlier: Vec::new(),
            earlier_for: String::new(),
        }
    }
}

/// Where a game's results go (as `crate::playtest::load` decides).
fn out_of(path: &Path) -> PathBuf {
    let dir = if path.is_file() && path.file_name().is_some_and(|n| n == crate::project::MANIFEST) { path.parent().unwrap_or(path) } else { path };
    if dir.join(crate::project::MANIFEST).is_file() {
        dir.join("build").join("playtest")
    } else {
        let stem = path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "game".into());
        std::env::current_dir().unwrap_or_default().join(format!("{stem}-playtest"))
    }
}

fn severity(g: &Group) -> theme::Status {
    match g.severity.as_str() {
        "error" => theme::Status::Error,
        "warning" => theme::Status::Warn,
        _ => theme::Status::Info,
    }
}

fn machine_name(id: &str) -> String {
    Model::from_id(id).map_or_else(|| id.to_string(), |m| m.name().replace("ZX Spectrum ", ""))
}

impl PlaytestUi {
    /// Show a session's results (a folder with findings.json).
    pub fn load_results(&mut self, dir: &Path) -> Result<(), String> {
        let s = zx_playtest::session::read(&dir.join("findings.json"))?;
        self.session = Some((s, dir.to_path_buf()));
        self.heat = None;
        self.rooms = None;
        self.machine = 0;
        self.error = None;
        Ok(())
    }

    /// Start a playtest (the script hook and the Start button).
    pub fn start(&mut self, path: PathBuf) {
        let policies: Vec<Policy> = Policy::ALL.into_iter().zip(self.policies).filter(|(_, on)| *on).map(|(p, _)| p).collect();
        let mut machines = Vec::new();
        if self.m48 {
            machines.push(Model::Spectrum48k);
        }
        if self.m128 {
            machines.push(Model::Spectrum128k);
        }
        // A light load on the desktop: at most 4 threads, one core left.
        let cores = std::thread::available_parallelism().map_or(2, |n| n.get());
        let threads = cores.saturating_sub(1).clamp(1, 4);
        let ask = Ask { runs: self.runs, minutes: self.minutes, machines, policies, seed: self.seed, threads };
        self.error = None;
        self.job = Some(Job::start(path, ask));
    }

    /// A short playtest (the script hook: 2 runs of half a minute).
    pub fn start_small(&mut self, path: PathBuf) {
        self.runs = 2;
        self.minutes = 0.5;
        self.start(path);
    }

    /// Set the game (the script hook).
    pub fn set_game(&mut self, path: &str) {
        self.path = path.to_string();
        self.path_edited = true;
    }

    fn poll(&mut self, ctx: &egui::Context) {
        let Some(job) = self.job.as_mut() else { return };
        if !job.finished() {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
            return;
        }
        match job.take() {
            Some(Ok((s, dir))) => {
                self.session = Some((s, dir));
                self.heat = None;
                self.rooms = None;
                self.machine = 0;
                self.view = View::Findings;
                self.earlier_for.clear();
            }
            Some(Err(e)) => self.error = Some(e),
            None => {}
        }
        self.job = None;
    }

    /// `game`: the open project, else the last file opened.
    pub fn ui(&mut self, ui: &mut egui::Ui, game: Option<PathBuf>, actions: &mut Vec<Action>) {
        self.poll(ui.ctx());
        if !self.path_edited
            && let Some(g) = &game
        {
            self.path = g.display().to_string();
        }
        self.toolbar(ui);
        // The context line: what is played, where the results go.
        let path = PathBuf::from(self.path.trim());
        ui.horizontal(|ui| {
            ui.label("Game");
            let r = ui.add(
                egui::TextEdit::singleline(&mut self.path)
                    .hint_text("A project folder, or a tape or snapshot")
                    .desired_width(ui.available_width().min(520.0)),
            );
            if r.changed() {
                self.path_edited = true;
            }
        });
        if !self.path.trim().is_empty() {
            let out = out_of(&path);
            ui.label(RichText::new(format!("Results go to {}", out.display())).color(theme::TEXT_WEAK).small());
            let key = out.display().to_string();
            if key != self.earlier_for {
                self.earlier = crate::playtest::sessions_in(&out);
                self.earlier_for = key;
            }
        }
        if let Some(e) = &self.error {
            ui.label(theme::status_text(theme::Status::Error, e));
        }
        ui.add_space(theme::SPACE_S);
        if let Some(job) = &self.job {
            progress(ui, job);
            return;
        }
        if self.session.is_none() {
            self.empty(ui);
            return;
        }
        self.results(ui, actions);
    }

    fn toolbar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            let running = self.job.is_some();
            if running {
                if ui.button("■ Stop").on_hover_text("Stop after the runs in progress; the report covers the runs done").clicked()
                    && let Some(j) = &self.job
                {
                    j.stop();
                }
            } else {
                let ready = !self.path.trim().is_empty() && (self.m48 || self.m128) && self.policies.iter().any(|p| *p);
                if ui.add_enabled(ready, egui::Button::new("▶ Start playtest")).on_hover_text("Play the game with robot players and report what they find").clicked() {
                    self.start(PathBuf::from(self.path.trim()));
                }
            }
            ui.add_enabled_ui(!running, |ui| {
                ui.separator();
                ui.label("Runs");
                ui.add(egui::DragValue::new(&mut self.runs).range(1..=1000)).on_hover_text("Runs on each machine");
                ui.label("Minutes");
                ui.add(egui::DragValue::new(&mut self.minutes).range(0.25..=120.0).speed(0.25).max_decimals(2))
                    .on_hover_text("Minutes of play per run");
                ui.separator();
                ui.checkbox(&mut self.m48, "48K");
                ui.checkbox(&mut self.m128, "128K");
                ui.separator();
                for (i, p) in Policy::ALL.into_iter().enumerate() {
                    let name = match p {
                        Policy::Random => "Random",
                        Policy::Joystick => "Joystick",
                        Policy::Explorer => "Explorer",
                        Policy::Kit => "Kit",
                    };
                    ui.checkbox(&mut self.policies[i], name).on_hover_text(p.describe());
                }
                ui.separator();
                ui.label("Seed");
                ui.add(egui::DragValue::new(&mut self.seed)).on_hover_text("The same seed plays the same runs");
            });
        });
    }

    fn empty(&mut self, ui: &mut egui::Ui) {
        ui.add_space(theme::SPACE_XL);
        ui.label("👾 The robot playtester plays the game many times with robot players (random keys, a joystick, an explorer that looks for new screens, and for Game Kit games a player that walks the map).");
        ui.label("It reports crashes, frame overruns, stack depth, writes into code, beam races, clash and rooms never reached, each with a replay that opens at the moment.");
        ui.add_space(theme::SPACE_M);
        if self.path.trim().is_empty() {
            ui.label(RichText::new("Open a project or a game first, or type its path above.").color(theme::TEXT_WEAK));
        } else if ui.button("▶ Start playtest").clicked() {
            self.start(PathBuf::from(self.path.trim()));
        }
        self.earlier_ui(ui);
    }

    fn earlier_ui(&mut self, ui: &mut egui::Ui) {
        if self.earlier.is_empty() {
            return;
        }
        ui.add_space(theme::SPACE_M);
        ui.label(RichText::new("Earlier results").strong());
        let mut pick = None;
        for d in self.earlier.iter().take(8) {
            let name = d.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            if ui.link(name).on_hover_text(d.display().to_string()).clicked() {
                pick = Some(d.clone());
            }
        }
        if let Some(d) = pick
            && let Err(e) = self.load_results(&d)
        {
            self.error = Some(e);
        }
    }

    fn results(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let Some((s, dir)) = &self.session else { return };
        let errors = s.groups.iter().filter(|g| g.severity == "error").count();
        let warnings = s.groups.iter().filter(|g| g.severity == "warning").count();
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(&s.target).strong());
            ui.label(format!(
                "{} runs of {} min on {} · {:.1} runs a minute per thread",
                s.runs.len(),
                s.minutes,
                s.machines.iter().map(|m| machine_name(m)).collect::<Vec<_>>().join(", "),
                s.runs_per_min_per_thread
            ));
            if errors > 0 {
                ui.label(theme::status_text(theme::Status::Error, format!("{errors} error{}", if errors == 1 { "" } else { "s" })));
            }
            if warnings > 0 {
                ui.label(theme::status_text(theme::Status::Warn, format!("{warnings} warning{}", if warnings == 1 { "" } else { "s" })));
            }
            if errors + warnings == 0 {
                ui.label(theme::status_text(theme::Status::Ok, "no errors or warnings"));
            }
            let report = dir.join("report.html");
            ui.hyperlink_to("Open report", format!("file://{}", report.display())).on_hover_text(report.display().to_string());
        });
        let n = s.groups.len();
        let has_rooms = !s.coverage.is_empty();
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.view, View::Findings, format!("Findings ({n})"));
            ui.selectable_value(&mut self.view, View::Clash, "Clash map");
            ui.add_enabled_ui(has_rooms, |ui| {
                ui.selectable_value(&mut self.view, View::Rooms, "Rooms").on_disabled_hover_text("The game has no Kit room map (room_cur and a map named \"world\")");
            });
            ui.selectable_value(&mut self.view, View::Runs, format!("Runs ({})", s.runs.len()));
        });
        ui.separator();
        match self.view {
            View::Findings => {
                findings(ui, s, dir, actions);
                if !s.notes.is_empty() {
                    ui.add_space(theme::SPACE_M);
                    for note in &s.notes {
                        ui.label(RichText::new(format!("ℹ {note}")).color(theme::TEXT_WEAK).small());
                    }
                }
            }
            View::Runs => runs(ui, s),
            View::Clash => self.clash(ui),
            View::Rooms => self.rooms_ui(ui),
        }
    }

    fn machine_pick(&mut self, ui: &mut egui::Ui, machines: &[String]) {
        if machines.len() < 2 {
            self.machine = 0;
            return;
        }
        ui.horizontal(|ui| {
            for (i, m) in machines.iter().enumerate() {
                ui.selectable_value(&mut self.machine, i, machine_name(m));
            }
        });
        self.machine = self.machine.min(machines.len() - 1);
    }

    fn clash(&mut self, ui: &mut egui::Ui) {
        let Some((s, _)) = &self.session else { return };
        if s.heat.is_empty() {
            ui.label("No screens were seen.");
            return;
        }
        let machines: Vec<String> = s.heat.iter().map(|h| h.machine.clone()).collect();
        self.machine_pick(ui, &machines);
        let Some((s, _)) = &self.session else { return };
        let h = &s.heat[self.machine];
        if self.heat.as_ref().is_none_or(|(m, _)| *m != h.machine) {
            let (w, hh, rgba) = zx_playtest::report::to_rgba(&zx_playtest::report::heat_image(h));
            let tex = ui.ctx().load_texture("playtest-heat", egui::ColorImage::from_rgba_unmultiplied([w, hh], &rgba), egui::TextureOptions::NEAREST);
            self.heat = Some((h.machine.clone(), tex));
        }
        let pct = if h.frames > 0 { h.clash_frames as f64 * 100.0 / h.frames as f64 } else { 0.0 };
        ui.label(format!(
            "Clash in {} of {} frames ({pct:.1} %): moving graphics crossing into a cell of another ink. Brighter is more often; the hottest cells are framed.",
            h.clash_frames, h.frames
        ));
        if let Some((_, tex)) = &self.heat {
            image(ui, tex);
        }
    }

    fn rooms_ui(&mut self, ui: &mut egui::Ui) {
        let Some((s, _)) = &self.session else { return };
        if s.coverage.is_empty() {
            ui.label("The game has no Kit room map (room_cur and a map named \"world\"): rooms are not tracked.");
            return;
        }
        let machines: Vec<String> = s.coverage.iter().map(|c| c.machine.clone()).collect();
        self.machine_pick(ui, &machines);
        let Some((s, _)) = &self.session else { return };
        let c = &s.coverage[self.machine];
        if self.rooms.as_ref().is_none_or(|(m, _)| *m != c.machine) {
            let (w, h, rgba) = zx_playtest::report::to_rgba(&zx_playtest::report::coverage_image(c));
            let tex = ui.ctx().load_texture("playtest-rooms", egui::ColorImage::from_rgba_unmultiplied([w, h], &rgba), egui::TextureOptions::NEAREST);
            self.rooms = Some((c.machine.clone(), tex));
        }
        let present = c.present.iter().filter(|p| **p).count();
        let entered = (0..c.names.len()).filter(|&r| c.present[r] && c.runs[r] > 0).count();
        ui.label(format!("{entered} of {present} rooms entered; hatched with NEVER: no run got there."));
        if let Some((_, tex)) = &self.rooms {
            image(ui, tex);
        }
    }
}

/// A picture at its size (or the width there is), without blur.
fn image(ui: &mut egui::Ui, tex: &egui::TextureHandle) {
    let size = tex.size_vec2();
    let scale = (ui.available_width() / size.x).min(1.5).max(0.25);
    egui::ScrollArea::both().id_salt("playtest-image").show(ui, |ui| {
        ui.add(egui::Image::new((tex.id(), size * scale)));
    });
}

fn progress(ui: &mut egui::Ui, job: &Job) {
    let p = job.progress.lock().unwrap().clone();
    let game = job.game.lock().unwrap().clone();
    let (what, frac) = match p.phase {
        Phase::Loading => (if game.is_some() { "Loading the game on each machine".to_string() } else { "Building the game".to_string() }, 0.0),
        Phase::Running => (
            format!("Runs {} of {} · {} finding{}", p.done, p.total, p.findings, if p.findings == 1 { "" } else { "s" }),
            p.done as f32 / p.total.max(1) as f32,
        ),
        Phase::Replays => (format!("Replays for the findings: {} of {}", p.done, p.total), p.done as f32 / p.total.max(1) as f32),
        Phase::Writing | Phase::Done => ("Writing the report".to_string(), 1.0),
    };
    if let Some(g) = game {
        ui.label(RichText::new(g).strong());
    }
    ui.horizontal(|ui| {
        ui.spinner();
        ui.add(egui::ProgressBar::new(frac).text(what).desired_width(ui.available_width().min(480.0)));
    });
    if !p.last.is_empty() {
        ui.label(RichText::new(&p.last).color(theme::TEXT_WEAK).small());
    }
}

fn findings(ui: &mut egui::Ui, s: &Session, dir: &Path, actions: &mut Vec<Action>) {
    if s.groups.is_empty() {
        ui.add_space(theme::SPACE_M);
        ui.label(theme::status_text(theme::Status::Ok, "Nothing found in these runs."));
        return;
    }
    egui::ScrollArea::vertical().id_salt("playtest-findings").auto_shrink([false, true]).show(ui, |ui| {
        for (i, g) in s.groups.iter().enumerate() {
            let st = severity(g);
            let runs = if g.kind == "unreached-room" {
                format!("in none of {} runs", g.of_runs)
            } else {
                format!("{} of {} runs · {} time{}", g.runs, g.of_runs, g.count, if g.count == 1 { "" } else { "s" })
            };
            let machines = g.machines.iter().map(|m| machine_name(m)).collect::<Vec<_>>().join(", ");
            let head = RichText::new(format!("{} {}: {}", st.icon(), g.title, g.key)).color(st.color());
            egui::CollapsingHeader::new(head).id_salt(("playtest-group", i)).default_open(i == 0).show(ui, |ui| {
                ui.label(RichText::new(format!("{runs} · {machines}")).color(theme::TEXT_WEAK));
                ui.label(&g.summary);
                for e in &g.examples {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(format!("Run {} ({}, {}) at {}", e.run + 1, machine_name(&e.machine), e.policy, e.time)).strong());
                        match (&e.replay, &e.replay_error) {
                            (Some(r), _) => {
                                let at = e.replay_at as f64 / 50.0;
                                if ui
                                    .button("▶ Open replay")
                                    .on_hover_text(format!("{r}: opens paused at the moment, {}:{:05.2} into it", (at / 60.0) as u64, at % 60.0))
                                    .clicked()
                                {
                                    actions.push(Action::OpenReplayAt { path: dir.join(r), frame: e.replay_at });
                                }
                            }
                            (None, Some(err)) => {
                                ui.label(theme::status_text(theme::Status::Warn, format!("no replay: {err}")));
                            }
                            _ => {}
                        }
                    });
                    if e.evidence != g.summary {
                        ui.label(RichText::new(&e.evidence).color(theme::TEXT_WEAK).small());
                    }
                }
            });
        }
    });
}

fn runs(ui: &mut egui::Ui, s: &Session) {
    egui::ScrollArea::vertical().id_salt("playtest-runs").auto_shrink([false, true]).show(ui, |ui| {
        egui::Grid::new("playtest-runs-grid").striped(true).spacing(vec2(theme::SPACE_L, theme::SPACE_XS)).show(ui, |ui| {
            for h in ["Run", "Machine", "Player", "Outcome", "Findings", "Overruns", "Deepest stack", "Rooms", "Seed"] {
                ui.label(RichText::new(h).strong());
            }
            ui.end_row();
            for r in &s.runs {
                ui.label(format!("{}", r.index + 1));
                ui.label(machine_name(&r.machine));
                ui.label(&r.policy);
                let st = if r.outcome == "ok" { theme::Status::Ok } else { theme::Status::Error };
                ui.label(theme::status_text(st, &r.outcome)).on_hover_text(&r.verdict);
                ui.label(format!("{}", r.findings));
                ui.label(format!("{}", r.overruns));
                ui.label(format!("{} bytes", r.max_depth));
                ui.label(format!("{}", r.rooms_entered));
                ui.label(RichText::new(&r.seed).monospace().small());
                ui.end_row();
            }
        });
    });
}
