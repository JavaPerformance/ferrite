//! The Project tab's Tests section: the project's Z80 unit tests
//! (`tests/*.toml`, run by zx-unit, the same runner as `ferrite
//! --test-project` and the AI designer's run_tests). Run all builds the
//! current sources on a background thread and runs every test from the
//! same clean machine; the list shows ✔/✖, the name and the T-states;
//! clicking a test shows what did not match, with links to the test and
//! the routine. "New test for…" appends a skeleton test for a routine.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use egui::{Color32, RichText};
use zx_unit::{DirProject, Options, Report};

use super::Action;

/// Routines offered by "New test for…": scanned again after this long.
const ROUTINE_RESCAN: Duration = Duration::from_secs(3);

/// A routine of the project's sources: its name, file and header comment.
#[derive(Clone, Debug, PartialEq)]
struct RoutineRef {
    name: String,
    file: String,
    comment: Vec<String>,
}

#[derive(Default)]
pub struct TestsPanel {
    running: Option<(Receiver<Report>, Arc<AtomicBool>, Instant)>,
    pub last: Option<Report>,
    /// The test whose details are shown (index into the results).
    pub open: Option<usize>,
    routines: Vec<RoutineRef>,
    scanned: Option<(PathBuf, Instant)>,
    new_for: String,
    message: Option<String>,
}

impl TestsPanel {
    pub fn running(&self) -> bool {
        self.running.is_some()
    }

    /// Run the project's tests on a background thread.
    pub fn start(&mut self, dir: &Path) {
        if let Some((_, cancel, _)) = &self.running {
            cancel.store(true, Ordering::Relaxed);
        }
        let (tx, rx) = channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let opts = Options { debug_fixtures: true, cancel: Some(cancel.clone()), ..Default::default() };
        let project = DirProject::new(dir);
        let spawned = std::thread::Builder::new().name("unit-tests".into()).spawn(move || {
            let _ = tx.send(zx_unit::run_project(&project, &opts));
        });
        match spawned {
            Ok(_) => self.running = Some((rx, cancel, Instant::now())),
            Err(e) => self.message = Some(format!("cannot start the tests: {e}")),
        }
    }

    /// Run synchronously (visual tests): the first failure is opened.
    pub fn run_now(&mut self, dir: &Path) {
        let r = zx_unit::run_project(&DirProject::new(dir), &Options { debug_fixtures: true, ..Options::default() });
        self.finish(r);
    }

    fn finish(&mut self, r: Report) {
        self.open = r.results.iter().position(|t| !t.passed).filter(|_| r.failed() == 1);
        self.last = Some(r);
    }

    /// Every frame: collect a finished run.
    pub fn poll(&mut self, ctx: &egui::Context) {
        let Some((rx, _, _)) = &self.running else { return };
        match rx.try_recv() {
            Ok(r) => {
                self.running = None;
                self.finish(r);
                ctx.request_repaint();
            }
            Err(TryRecvError::Empty) => ctx.request_repaint_after(Duration::from_millis(100)),
            Err(TryRecvError::Disconnected) => {
                self.running = None;
                self.message = Some("the test run stopped unexpectedly".into());
            }
        }
    }

    /// A different project: forget the results.
    pub fn reset(&mut self) {
        if let Some((_, cancel, _)) = self.running.take() {
            cancel.store(true, Ordering::Relaxed);
        }
        *self = TestsPanel::default();
    }

    /// The section, below the Files tree.
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        dir: &Path,
        source: &str,
        after_build: &mut bool,
        actions: &mut Vec<Action>,
    ) {
        let header = match (&self.last, self.running()) {
            (_, true) => "Tests (running…)".to_string(),
            (Some(r), _) if r.build_error.is_some() => "Tests (build failed)".to_string(),
            (Some(r), _) if !r.results.is_empty() => format!("Tests ({}/{} passed)", r.passed(), r.results.len()),
            _ => "Tests".to_string(),
        };
        egui::CollapsingHeader::new(RichText::new(header).strong()).id_salt("proj-tests").default_open(true).show(
            ui,
            |ui| {
                ui.horizontal_wrapped(|ui| {
                    let run = ui
                        .add_enabled(!self.running(), egui::Button::new("▶ Run all"))
                        .on_hover_text("Build the current sources and run tests/*.toml (each test from the same clean machine)");
                    if run.clicked() {
                        self.start(dir);
                    }
                    if let Some((_, cancel, t0)) = &self.running {
                        ui.spinner();
                        ui.label(RichText::new(format!("{:.1} s", t0.elapsed().as_secs_f64())).weak());
                        if ui.small_button("Stop").clicked() {
                            cancel.store(true, Ordering::Relaxed);
                        }
                    }
                    ui.checkbox(after_build, "after each build").on_hover_text("Run the tests after every successful Build");
                });
                if let Some(m) = &self.message {
                    ui.label(RichText::new(m).color(ui.visuals().warn_fg_color));
                }
                self.results_ui(ui, dir, actions);
                self.new_test_ui(ui, dir, source, actions);
            },
        );
    }

    fn results_ui(&mut self, ui: &mut egui::Ui, dir: &Path, actions: &mut Vec<Action>) {
        let Some(r) = &self.last else {
            ui.label(
                RichText::new("Unit tests call one routine with given registers and memory and check what it returns and costs (tests/*.toml).")
                    .small()
                    .weak(),
            );
            return;
        };
        let warn = ui.visuals().warn_fg_color;
        if let Some(e) = &r.build_error {
            ui.label(RichText::new(format!("The project does not build: {}", e.message)).color(warn));
            for x in e.errors.iter().take(8) {
                let text = format!("{}:{}: {}", x.file, x.line, x.message);
                if ui.link(RichText::new(text).monospace().small()).clicked() {
                    actions.push(Action::AsmOpenAt { path: dir.join(&x.file), line: x.line });
                }
            }
            return;
        }
        if r.results.is_empty() {
            ui.label(
                RichText::new("No tests yet: add tests/<name>.toml ([[test]] tables), or use New test for… below.")
                    .small()
                    .weak(),
            );
            return;
        }
        let summary = format!(
            "{} passed, {} failed{} · {:.0} ms",
            r.passed(),
            r.failed(),
            if r.cancelled { ", stopped" } else { "" },
            r.total_ms
        );
        ui.label(RichText::new(summary).color(if r.ok() { ui.visuals().weak_text_color() } else { warn }));
        let (green, red) = (Color32::from_rgb(90, 190, 110), Color32::from_rgb(230, 90, 80));
        let weak = ui.visuals().weak_text_color();
        let mut toggle = None;
        // One row per test: ✔/✖, the T-states (right-aligned), the name
        // (truncated to the tab's width); details below a clicked row.
        for (i, t) in r.results.iter().enumerate() {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.label(RichText::new(if t.passed { "✔" } else { "✖" }).color(if t.passed { green } else { red }));
                let cost = match (t.tstates, t.max_cost) {
                    (Some(n), Some(m)) => format!("{n}/{m} T"),
                    (Some(n), None) => format!("{n} T"),
                    _ => "—".into(),
                };
                let over = t.tstates.zip(t.max_cost).is_some_and(|(n, m)| n > m);
                let h = ui.spacing().interact_size.y;
                ui.allocate_ui_with_layout(egui::vec2(86.0, h), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new(cost).monospace().small().color(if over { red } else { weak }));
                });
                let name = RichText::new(&t.name);
                let name = if self.open == Some(i) { name.strong() } else { name };
                let hover = if t.passed { "Details" } else { "What did not match" };
                let r = ui.add(egui::Label::new(name).truncate().sense(egui::Sense::click()));
                if r.on_hover_text(format!("{} ({}:{})", hover, t.file, t.line)).clicked() {
                    toggle = Some(i);
                }
            });
            if self.open == Some(i) {
                ui.indent(("proj-test-detail", i), |ui| details(ui, dir, t, &r.debug_info, actions));
            }
        }
        if let Some(i) = toggle {
            self.open = if self.open == Some(i) { None } else { Some(i) };
        }
    }

    /// "New test for…": a routine of the sources and Write.
    fn new_test_ui(&mut self, ui: &mut egui::Ui, dir: &Path, source: &str, actions: &mut Vec<Action>) {
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("New test for").weak());
            let shown = if self.new_for.is_empty() { "a routine…".to_string() } else { self.new_for.clone() };
            let combo = egui::ComboBox::from_id_salt("proj-new-test").width(150.0).selected_text(shown).show_ui(ui, |ui| {
                self.scan(dir, source);
                if self.routines.is_empty() {
                    ui.label(RichText::new("no routines found").weak());
                }
                for r in &self.routines {
                    ui.selectable_value(&mut self.new_for, r.name.clone(), &r.name).on_hover_text(&r.file);
                }
            });
            combo.response.on_hover_text("The routines of the project's sources (global labels with code)");
            let ok = !self.new_for.is_empty();
            if ui.add_enabled(ok, egui::Button::new("Write")).on_hover_text("Append a skeleton test to tests/<source>.toml and open it").clicked() {
                self.scan(dir, source);
                match self.write_skeleton(dir) {
                    Ok((path, line)) => {
                        self.message = None;
                        actions.push(Action::AsmOpenAt { path, line });
                    }
                    Err(e) => self.message = Some(e),
                }
            }
        });
    }

    /// The routines of the main source and its includes (at most every
    /// few seconds: it reads the files).
    fn scan(&mut self, dir: &Path, source: &str) {
        if self.scanned.as_ref().is_some_and(|(d, t)| d == dir && t.elapsed() < ROUTINE_RESCAN) {
            return;
        }
        self.scanned = Some((dir.to_path_buf(), Instant::now()));
        self.routines = routines(dir, source);
    }

    /// Append a skeleton for the chosen routine: (file, line of its [[test]]).
    fn write_skeleton(&self, dir: &Path) -> Result<(PathBuf, usize), String> {
        let r = self.routines.iter().find(|r| r.name == self.new_for).ok_or("choose a routine")?;
        let stem = Path::new(&r.file).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "tests".into());
        let path = dir.join(zx_unit::project::TESTS_DIR).join(format!("{stem}.toml"));
        let mut text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let mut t = format!("# Unit tests of {} (zx-unit: [[test]] tables; see the docs).\n", r.file);
                // Kit routines need the kit's variables (scr_hi...).
                if self.routines.iter().any(|x| x.name == "kit_init") {
                    t.push_str("\n[setup]\ncall = \"kit_init\"\n");
                }
                t
            }
            Err(e) => return Err(format!("{}: {e}", path.display())),
        };
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        let line = text.lines().count() + 1 + r.comment.len().min(8) + 1;
        text.push_str(&zx_unit::skeleton(&r.name, &r.comment));
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
        }
        std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok((path, line))
    }
}

/// One test's details: what did not match, notes, links.
fn details(ui: &mut egui::Ui, dir: &Path, t: &zx_unit::TestResult, info: &Option<Arc<zxc_debug::DebugInfo>>, actions: &mut Vec<Action>) {
    let warn = ui.visuals().warn_fg_color;
    for f in &t.failures {
        ui.add(egui::Label::new(RichText::new(f).monospace().small().color(warn)).wrap());
    }
    for n in &t.notes {
        ui.add(egui::Label::new(RichText::new(n).small().weak()).wrap());
    }
    if t.passed && t.failures.is_empty() {
        let at = t.address.map(|a| format!(" at ${a:04X}")).unwrap_or_default();
        let end = t.end.map(|e| e.id()).unwrap_or("?");
        ui.label(RichText::new(format!("{}{at}: {end}", t.routine)).small().weak());
    }
    ui.horizontal_wrapped(|ui| {
        if let Some(fixture) = &t.fixture
            && ui.button("Debug this test").on_hover_text("Pause at the routine's first instruction with the setup, memory, registers and stack from this run").clicked()
        {
            let mut m = zx::Machine::new_boxed(zx::Model::Spectrum48k);
            match fixture.restore(&mut m) {
                Ok(()) => actions.push(Action::DebugTest {
                    name: t.name.clone(), failures: t.failures.clone(), state: Arc::new(m.save_state()), info: info.clone(),
                }),
                Err(e) => actions.push(Action::Travel(super::travel::TravelAct::Problem(e))),
            }
        }
        if ui.link(RichText::new(format!("Open test ({}:{})", t.file, t.line)).small()).clicked() {
            actions.push(Action::AsmOpenAt { path: dir.join(&t.file), line: t.line });
        }
        if let Some((file, line)) = &t.source
            && ui.link(RichText::new(format!("Open routine ({file}:{line})")).small()).clicked()
        {
            actions.push(Action::AsmOpenAt { path: dir.join(file), line: *line });
        }
    });
}

/// The routines of `source` and the files it includes, in order.
fn routines(dir: &Path, source: &str) -> Vec<RoutineRef> {
    let read = |p: &str| std::fs::read(dir.join(zx_pack::include::normalise(p)));
    let Ok(ex) = zx_pack::include::expand_includes(source, &read) else { return Vec::new() };
    let mut out: Vec<RoutineRef> = Vec::new();
    for r in zx_unit::routines::parse(&ex.text) {
        let Some((file, _)) = ex.origin(r.line) else { continue };
        // Generated files (gen/) are data, not routines to test.
        if file.starts_with("gen/") || out.iter().any(|x| x.name == r.name) {
            continue;
        }
        out.push(RoutineRef { name: r.name, file: file.to_string(), comment: r.comment });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A new kit project's own tests pass; a skeleton for a routine is
    /// appended (and runs: an empty expectation passes once it returns).
    #[test]
    fn kit_project_tests_and_a_skeleton() {
        if crate::project::kit_dir().is_none() {
            eprintln!("no Game Kit in this repository; skipped");
            return;
        }
        let dir = std::env::temp_dir().join(format!("ferrite-tests-panel-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        crate::project::create(&dir, crate::project::Template::GameKit).unwrap();
        let mut p = TestsPanel::default();
        p.run_now(&dir);
        let r = p.last.as_ref().unwrap();
        assert!(r.ok() && r.passed() >= 10, "{}", r.text(0));

        p.scan(&dir, "main.asm");
        assert!(p.routines.iter().any(|r| r.name == "cell_attr" && r.file == "kit/screen.asm"), "{:?}", p.routines);
        assert!(!p.routines.iter().any(|r| r.file.starts_with("gen/")));
        p.new_for = "cell_attr".into();
        let (path, line) = p.write_skeleton(&dir).unwrap();
        assert_eq!(path, dir.join("tests/screen.toml"));
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text.lines().nth(line - 1), Some("[[test]]"), "{text}");
        assert!(text.contains("call = \"kit_init\""), "{text}");
        p.run_now(&dir);
        let r = p.last.as_ref().unwrap();
        assert!(r.results.iter().any(|t| t.file == "tests/screen.toml" && t.passed), "{}", r.text(usize::MAX));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
