//! The Project tab: a `ferrite-game.toml` project (zx-pack): build with a
//! report (the Build output tab), build & run in the machine, and live
//! reload (on save the source is assembled again and the changed bytes are
//! written into the running machine, keeping its state). New projects are
//! made with an inline form: name (a tape name: 10 characters at most),
//! folder (`~/ferrite-games/<name>` by default), template and model.
//! Below the Files tree, the Tests section runs the project's Z80 unit
//! tests (`tests/*.toml`, see project_tests.rs).

use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime};

use egui::RichText;

use super::Action;
use crate::config::Config;
use crate::emu::DebugCmd;
use crate::project::{self, Built, Image, Project, Template};
use crate::symbols::Symbols;

/// The New project form.
#[derive(Clone, Debug, PartialEq)]
pub struct NewProject {
    pub name: String,
    /// The folder; it follows the name until it is changed by hand.
    pub location: PathBuf,
    pub custom_location: bool,
    pub template: Template,
    pub model_128k: bool,
    pub error: Option<String>,
}

impl NewProject {
    pub fn new() -> NewProject {
        let name = "My Game".to_string();
        NewProject {
            location: project::games_dir().join(project::folder_name(&name)),
            name,
            custom_location: false,
            template: if project::kit_available() { Template::GameKit } else { Template::Minimal },
            model_128k: false,
            error: None,
        }
    }

    /// The folder for the current name (unless chosen by hand).
    fn follow_name(&mut self) {
        if !self.custom_location {
            self.location = project::games_dir().join(project::folder_name(&self.name));
        } else if let Some(parent) = self.location.parent() {
            self.location = parent.join(project::folder_name(&self.name));
        }
    }

    /// Ready to create: the name and the folder are fine.
    pub fn problems(&self) -> (Option<String>, Option<String>) {
        (project::check_name(&self.name).err(), project::check_location(&self.location).err())
    }
}

impl Default for NewProject {
    fn default() -> Self {
        NewProject::new()
    }
}

pub struct ProjectWindow {
    pub open: bool,
    /// The Build output tab is open.
    pub output_open: bool,
    /// The New project form (in the Project tab).
    pub new_form: Option<NewProject>,
    /// A build finished: show the output.
    pub show_output: bool,
    /// Build & Run started the game: its title and controls.
    pub ran: Option<(String, Vec<(String, String)>)>,
    pub project: Option<Project>,
    error: Option<String>,
    built: Option<Built>,
    failure: Option<zx_pack::ProjectFailure>,
    pub live: bool,
    restart: bool,
    baseline: Option<Image>,
    watched: Vec<(String, Option<SystemTime>)>,
    last_check: Instant,
    status: String,
    show_basic: bool,
    /// A live reload just happened: its notice (U1-11), and whether it
    /// failed. The studio shows it as a toast.
    pub reloaded: Option<(String, bool)>,
    /// The WAV export's rate and bits (File > Export's, copied in).
    pub wav: zx_tape::WavOptions,
    /// The Release button's work (U2).
    pub release: super::release::ReleasePanel,
    files: super::project_files::FileTree,
    tests: super::project_tests::TestsPanel,
    /// From the config (Tests: "after each build").
    tests_after_build: bool,
    /// Run the tests once a project is open (--open-window project-tests).
    test_soon: bool,
    /// The build changed: its debug info goes to the source debugger.
    debug_dirty: bool,
    /// A shortcut asked for a build (true: Build & Run), done at the
    /// next frame.
    pending: Option<bool>,
    close_prompt: Option<ClosePrompt>,
}

struct ClosePrompt {
    files: Vec<PathBuf>,
    error: Option<String>,
}

impl Default for ProjectWindow {
    fn default() -> Self {
        ProjectWindow {
            open: false,
            output_open: false,
            new_form: None,
            show_output: false,
            ran: None,
            project: None,
            error: None,
            built: None,
            failure: None,
            live: true,
            restart: false,
            baseline: None,
            watched: Vec::new(),
            last_check: Instant::now(),
            status: String::new(),
            show_basic: false,
            wav: Default::default(),
            reloaded: None,
            release: Default::default(),
            files: Default::default(),
            tests: Default::default(),
            tests_after_build: false,
            test_soon: false,
            debug_dirty: false,
            pending: None,
            close_prompt: None,
        }
    }
}

fn now_text() -> String {
    let s = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    format!("{:02}:{:02}:{:02} UTC", s / 3600 % 24, s / 60 % 60, s % 60)
}

impl super::Ui {
    /// True once the project has closed. A cancelled or failed save leaves
    /// the project and its editor tabs available.
    pub fn close_project(&mut self, cfg: &mut Config, answer: Option<super::ConfirmAnswer>) -> bool {
        use super::ConfirmAnswer::{Cancel, Discard, SaveAll};
        let Some(dir) = self.project.dir() else { return false };
        if answer.is_some() && self.project.close_prompt.take().is_none() {
            return false;
        }
        if answer == Some(Cancel) {
            return false;
        }
        let ids = self.assembler.dirty_under(Some(&dir));
        let mut files = self.assembler.paths_for(&ids);
        let plan = self.studio.gfx.clash.dirty_path();
        let conflict = plan.as_ref().is_some_and(|p| files.iter().any(|f| super::assembler::same_file(f, p)));
        if let Some(p) = &plan && !conflict {
            files.push(p.clone());
        }
        if !files.is_empty() && answer != Some(Discard) {
            let error = match answer {
                None => None,
                Some(SaveAll) if conflict => Some(
                    "The Editor and Clash Studio both changed the colour plan. Cancel and resolve the two versions before saving.".into()
                ),
                Some(SaveAll) => self.assembler.save_ids(&ids).and_then(|_| {
                    if plan.is_some() { self.studio.gfx.clash.save().map(|_| ()) } else { Ok(()) }
                }).err(),
                _ => unreachable!(),
            };
            if answer.is_none() || error.is_some() {
                self.project.close_prompt = Some(ClosePrompt { files, error });
                return false;
            }
        }
        let title = self.project.controls().map(|(title, _)| title).unwrap_or_default();
        self.assembler.project_closed(&dir);
        self.studio.project_closed();
        #[cfg(feature = "ai")]
        self.designer.project_closed();
        self.debug.symbols.remove_source("project");
        self.debug.source.test_context = None;
        self.project.detach();
        cfg.studio.project = None;
        self.toast(super::Level::Info, format!("Closed {title}"));
        true
    }
}

impl ProjectWindow {
    pub(super) fn confirming_close(&self) -> bool {
        self.close_prompt.is_some()
    }

    pub(super) fn close_dialog(&self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        let Some(prompt) = &self.close_prompt else { return };
        let Some(project) = &self.project else { return };
        egui::Modal::new(egui::Id::unique("close-game-project")).show(ctx, |ui| {
            ui.set_max_width(480.0);
            ui.heading(format!("Close {}?", project.manifest.title.as_deref().unwrap_or(&project.manifest.name)));
            ui.label("Save your changes before closing this project?");
            egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                for path in &prompt.files {
                    ui.label(path.strip_prefix(&project.dir).unwrap_or(path).display().to_string());
                }
            });
            if let Some(e) = &prompt.error {
                ui.colored_label(ui.visuals().error_fg_color, e);
            }
            ui.horizontal_wrapped(|ui| {
                use super::ConfirmAnswer::*;
                for (label, answer) in [("Save and close", SaveAll), ("Discard and close", Discard), ("Cancel", Cancel)] {
                    if ui.button(label).clicked() || (answer == Cancel && ui.input(|i| i.key_pressed(egui::Key::Escape))) {
                        actions.push(Action::ProjectCloseAnswer(answer));
                    }
                }
            });
        });
    }

    fn detach(&mut self) {
        self.tests.reset();
        self.release.project_closed();
        *self = Self {
            open: self.open,
            output_open: self.output_open,
            live: self.live,
            restart: self.restart,
            wav: self.wav,
            release: std::mem::take(&mut self.release),
            debug_dirty: true,
            ..Self::default()
        };
    }

    /// Open the project at `path` (manifest or its directory).
    pub fn set_project(&mut self, path: &Path, cfg: &mut Config) -> Result<(), String> {
        // A Kit game of this repository without its generated gen/ (the
        // demos, Swarm): make it first, so the project opens and builds.
        let manifest = crate::cli::project_path(path).unwrap_or_else(|| path.to_path_buf());
        let generated = match (manifest.parent(), crate::project::manifest_name(&manifest)) {
            (Some(dir), Some(name)) => crate::project::ensure_generated(dir, &name).unwrap_or(0),
            _ => 0,
        };
        match Project::open(path) {
            Ok(p) => {
                cfg.studio.project = Some(p.manifest_path());
                self.status = if generated > 0 {
                    format!("Opened {} (made {generated} generated files in gen/)", p.manifest_path().display())
                } else {
                    format!("Opened {}", p.manifest_path().display())
                };
                self.project = Some(p);
                self.close_prompt = None;
                self.error = None;
                self.built = None;
                self.debug_dirty = true;
                self.failure = None;
                self.baseline = None;
                self.watched.clear();
                self.new_form = None;
                self.tests.reset();
                self.tests_after_build = cfg.studio.run_tests_after_build;
                Ok(())
            }
            Err(e) => {
                self.error = Some(e.clone());
                Err(e)
            }
        }
    }

    /// The last build's debug info (`.fdbg`).
    pub fn debug_info(&self) -> Option<&zxc_debug::DebugInfo> {
        self.built.as_ref().map(|b| &b.project.build.debug)
    }

    /// What the crash watch needs of the last build, with its debug info
    /// `d` (the same `Arc` the emulation thread is given).
    pub fn build_facts(&self, d: Option<std::sync::Arc<zxc_debug::DebugInfo>>) -> Option<std::sync::Arc<crate::crash::BuildFacts>> {
        Some(std::sync::Arc::new(crate::crash::BuildFacts::of(self.built.as_ref()?, d?)))
    }

    /// `file:line` of an address in the last build.
    pub fn source_of(&self, addr: u16) -> Option<String> {
        self.debug_info()?.describe(zxc_debug::Addr::flat(addr))
    }

    /// The project's directory (for the AI designer and dialogs).
    #[cfg_attr(not(feature = "ai"), allow(dead_code))]
    pub fn dir(&self) -> Option<PathBuf> {
        self.project.as_ref().map(|p| p.dir.clone())
    }

    /// Live reload is on and the running build reads this
    /// project-relative file (the graphics studio says so, U5.0).
    pub fn live_reads(&self, rel: &str) -> bool {
        self.live && self.baseline.is_some() && self.watched.iter().any(|(f, _)| f == rel)
    }

    fn reload_manifest(&mut self) -> Result<(), zx_pack::ProjectFailure> {
        if let Some(p) = self.project.as_mut() {
            p.manifest = zx_pack::read_manifest(&|name| p.read(name))?;
            self.error = None;
        }
        Ok(())
    }

    /// Open the window and build (visual tests).
    pub fn open_and_build(&mut self, symbols: &mut Symbols) {
        self.open = true;
        self.build(symbols);
    }

    /// Open the window and run the unit tests now (visual tests): the
    /// results, with a single failure opened.
    pub fn open_and_test(&mut self) {
        self.open = true;
        self.test_soon = true;
    }

    /// The open project's ferrite-game.toml says `beam_racing = true`
    /// (the turbo-CPU warning).
    pub fn beam_racing(&self) -> bool {
        self.project.as_ref().is_some_and(|p| p.manifest.hardware.beam_racing)
    }

    /// The open project's title and its controls (from the manifest).
    pub fn controls(&self) -> Option<(String, Vec<(String, String)>)> {
        let m = &self.project.as_ref()?.manifest;
        Some((m.title.clone().unwrap_or_else(|| m.name.clone()), m.controls.clone()))
    }

    /// Build; true on success.
    fn build(&mut self, symbols: &mut Symbols) -> bool {
        self.show_output = true;
        if let Err(failure) = self.reload_manifest() {
            self.status = failure.message.clone();
            self.failure = Some(failure);
            return false;
        }
        let Some(p) = &self.project else { return false };
        match p.build() {
            Ok(b) => {
                let written = p.write_outputs(&b.project);
                self.status = match written {
                    Ok((dir, names)) => format!("Built in {:.0} ms: {} in {}", b.millis, names.join(", "), dir.display()),
                    Err(e) => format!("Built, but cannot write the files: {e}"),
                };
                symbols.set_source("project", b.project.output.symbols.clone());
                let mut files = b.files.clone();
                files.push(project::MANIFEST.into());
                self.watched = project::stamps(&p.dir, &files);
                if self.tests_after_build {
                    self.tests.start(&p.dir);
                }
                self.failure = None;
                self.built = Some(b);
                self.debug_dirty = true;
                true
            }
            Err(f) => {
                self.status = f.message.clone();
                self.failure = Some(f);
                false
            }
        }
    }

    /// The last build's tape (its file name, bytes) and the model to run
    /// it on: the project's `best` machine when it names one Ferrite has
    /// (a 48K game that double-buffers on the 128K runs there), else the
    /// model it is built for. The .tap loads through the ROM (instant with
    /// fast loading); a turbo .tzx needs the real signal.
    /// The last successful build (S6: the memory budget's map).
    pub fn asset_size(&self, label: &str) -> Option<usize> {
        let build = &self.built.as_ref()?.project.build.assembly;
        let start = build.symbol(label)?;
        let end = build.symbol(&format!("__ferrite_asset_end_{label}"))?;
        Some(usize::from(end.wrapping_sub(start)))
    }

    pub fn built(&self) -> Option<&Built> {
        self.built.as_ref()
    }

    /// The open project's manifest.
    pub fn manifest(&self) -> Option<&zx_pack::Manifest> {
        self.project.as_ref().map(|p| &p.manifest)
    }

    pub fn built_tape(&self) -> Option<(String, Vec<u8>, zx::Model)> {
        let (p, b) = (self.project.as_ref()?, self.built.as_ref()?);
        let files = &b.project.output.files;
        let f = files.iter().find(|f| f.name.ends_with(".tap")).or_else(|| files.first())?;
        let built_for = match p.manifest.model {
            zx_pack::Target::Spectrum128k => zx::Model::Spectrum128k,
            zx_pack::Target::Spectrum48k => zx::Model::Spectrum48k,
        };
        let model = p.manifest.best.and_then(|b| zx::Model::from_id(b.id())).unwrap_or(built_for);
        Some((f.name.clone(), f.data.clone(), model))
    }

    /// The Release button (and the command palette's Project > Release):
    /// release the open project on a worker thread.
    pub fn start_release(&mut self, cfg: &Config) {
        match &self.project {
            // The WAV as the manifest says (wav_rate, wav_bits).
            Some(p) => self.release.start(p, super::release::options(cfg, p.manifest.wav)),
            None => self.status = "Open a project to release it.".into(),
        }
    }

    fn build_and_run(&mut self, cfg: &mut Config, symbols: &mut Symbols, actions: &mut Vec<Action>) {
        if !self.build(symbols) {
            return;
        }
        let (Some(p), Some(b)) = (&self.project, &self.built) else { return };
        let name = p.manifest.output_name().to_string();
        let Some((fname, data, model)) = self.built_tape() else {
            self.status = format!("{name}: no tape was built");
            return;
        };
        // The machine chosen in the studio wins when the game runs on it
        // (Machine > 48K then Build & Run tries the 48K); otherwise the
        // project's best machine or the one it is built for.
        let chosen = cfg.machine.model.as_str();
        let model = if p.manifest.machines().iter().any(|m| m.id() == chosen) {
            zx::Model::from_id(chosen).unwrap_or(model)
        } else {
            model
        };
        cfg.tape.fast_load = true;
        actions.push(Action::RunTape { name: fname.clone(), data, model: Some(model) });
        self.ran = Some((p.manifest.title.clone().unwrap_or_else(|| name.clone()), p.manifest.controls.clone()));
        self.baseline = Some(b.image.clone());
        self.status = format!("Running {fname} on the {}", model.name());
    }

    /// Live reload: look at the watched files about twice a second.
    fn poll(&mut self, symbols: &mut Symbols, actions: &mut Vec<Action>) {
        if !self.live || self.baseline.is_none() || self.last_check.elapsed().as_millis() < 400 {
            return;
        }
        self.last_check = Instant::now();
        let Some(p) = &self.project else { return };
        let files: Vec<String> = self.watched.iter().map(|(f, _)| f.clone()).collect();
        let now = project::stamps(&p.dir, &files);
        if now == self.watched {
            return;
        }
        self.watched = now;
        if files.iter().any(|f| f == project::MANIFEST)
            && let Err(failure) = self.reload_manifest()
        {
            self.status = format!("Live reload: {}", failure.message);
            self.reloaded = Some((format!("Live reload failed: {} (Build output)", failure.message), true));
            self.failure = Some(failure);
            return;
        }
        let Some(p) = &self.project else { return };
        match p.assemble() {
            Ok(Built { image: img, mut files, .. }) => {
                let old = self.baseline.as_ref().expect("baseline");
                let patch = project::patches(old, &img);
                let bytes: usize = patch.iter().map(|(_, b)| b.len()).sum();
                let runs = patch.len();
                if !patch.is_empty() {
                    actions.push(Action::Debug(DebugCmd::Write(patch)));
                }
                if self.restart
                    && let Some(e) = img.entry
                {
                    actions.push(Action::Debug(DebugCmd::SetPc(e)));
                }
                symbols.set_source("project", img.symbols.clone());
                files.push(project::MANIFEST.into());
                // New includes are watched too.
                self.watched = project::stamps(&p.dir, &files);
                self.status = format!(
                    "Live reload {}: {bytes} bytes in {runs} run{} written{}",
                    now_text(),
                    if runs == 1 { "" } else { "s" },
                    if self.restart { ", restarted at the entry point" } else { "" }
                );
                self.failure = None;
                self.baseline = Some(img);
                let notice = if bytes == 0 {
                    "Live reload: saved, no bytes changed".to_string()
                } else {
                    format!("Live reload: {bytes} byte{} patched", if bytes == 1 { "" } else { "s" })
                };
                self.reloaded = Some((notice, false));
            }
            Err(f) => {
                self.status = format!("Live reload: {}", f.message);
                self.reloaded = Some((format!("Live reload failed: {} (Build output)", f.message), true));
                self.failure = Some(f);
            }
        }
    }

    /// Every frame, shown or not: live reload.
    pub fn update(&mut self, ctx: &egui::Context, symbols: &mut Symbols, actions: &mut Vec<Action>) {
        self.poll(symbols, actions);
        self.tests.poll(ctx);
        if std::mem::take(&mut self.debug_dirty) {
            let d = self.debug_info().map(|d| std::sync::Arc::new(d.clone()));
            let facts = self.build_facts(d.clone());
            actions.push(Action::Source(crate::emu::SourceCmd::SetDebugInfo(d)));
            actions.push(Action::Source(crate::emu::SourceCmd::SetBuild(facts)));
        }
        if self.test_soon
            && let Some(p) = &self.project
        {
            self.test_soon = false;
            let dir = p.dir.clone();
            self.tests.run_now(&dir);
        }
        if self.live && self.baseline.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(450));
        }
    }

    /// Ctrl+B / Ctrl+R: build (and run) at the next frame.
    pub fn request_build(&mut self, run: bool) {
        self.pending = Some(run);
    }

    /// A build is waiting for the next frame (true: and run): the Editor
    /// may ask to save first (U7.0).
    pub fn pending_build(&self) -> Option<bool> {
        self.pending
    }

    pub fn take_pending_build(&mut self) -> Option<bool> {
        self.pending.take()
    }

    /// The Files tree (the Editor marks its open files, reveals one).
    pub fn files_mut(&mut self) -> &mut super::project_files::FileTree {
        &mut self.files
    }

    /// A build a shortcut asked for.
    pub fn run_pending(&mut self, cfg: &mut Config, symbols: &mut Symbols, actions: &mut Vec<Action>) {
        let Some(run) = self.pending.take() else { return };
        if self.project.is_none() {
            self.status = "No project is open: open or create one to build it.".into();
            self.show_output = true;
            return;
        }
        if run {
            self.build_and_run(cfg, symbols, actions);
        } else {
            self.build(symbols);
        }
    }

    /// Show the New project form.
    pub fn start_new(&mut self) {
        self.open = true;
        if self.new_form.is_none() {
            self.new_form = Some(NewProject::new());
        }
    }

    /// The New project form with a template chosen (the start page's Make
    /// a game, U3).
    pub fn start_new_with(&mut self, template: Template) {
        self.start_new();
        if let Some(f) = self.new_form.as_mut() {
            f.template = template;
        }
    }

    /// The Project tab.
    pub fn ui(&mut self, ui: &mut egui::Ui, cfg: &mut Config, _symbols: &mut Symbols, actions: &mut Vec<Action>) {
        if self.new_form.is_some() {
            self.new_form_ui(ui, actions);
            return;
        }
        ui.horizontal_wrapped(|ui| {
            if ui.button("✚ New…").on_hover_text("A new game project").clicked() {
                self.start_new();
            }
            if ui.button("📂 Open…").on_hover_text("A ferrite-game.toml, or its folder").clicked() {
                actions.push(Action::ProjectOpen);
            }
            if self.project.is_some()
                && ui.button("Close project").on_hover_text("Close the current game project and return to Recent projects").clicked()
            {
                actions.push(Action::ProjectClose);
            }
        });
        if let Some(e) = &self.error {
            ui.label(RichText::new(e).color(ui.visuals().warn_fg_color));
        }
        let Some(p) = &self.project else {
            ui.add_space(6.0);
            ui.label(RichText::new("No game project is open. A project is a folder with a ferrite-game.toml next to its sources; Ferrite builds it into a tape and runs it.").weak());
            ui.add_space(6.0);
            recent_projects(ui, cfg, actions);
            return;
        };
        ui.add_space(4.0);
        ui.label(RichText::new(p.manifest.title.as_deref().unwrap_or(&p.manifest.name)).heading().strong());
        ui.label(RichText::new(p.dir.display().to_string()).small().weak());
        let m = &p.manifest;
        let by: Vec<&str> =
            [m.author.as_deref(), m.year.as_deref()].into_iter().flatten().filter(|s| !s.is_empty()).collect();
        let summary = format!(
            "{}{}, {}, source {}, {}{}{}",
            m.title.as_deref().unwrap_or(&m.name),
            if by.is_empty() { String::new() } else { format!(" ({})", by.join(", ")) },
            if m.model == zx_pack::Target::Spectrum128k { "128K" } else { "48K" },
            m.source,
            m.formats.iter().map(|f| format!("{f:?}").to_lowercase()).collect::<Vec<_>>().join("+"),
            m.turbo.map(|_| ", turbo").unwrap_or_default(),
            if m.compress { ", compressed" } else { "" },
        );
        let source = p.path_of(&m.source);
        ui.add(egui::Label::new(summary).wrap());
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            // (At the next frame, as Ctrl+B: the Editor's unsaved files
            // are saved or asked about first.)
            if ui.button(RichText::new("🔨 Build").strong()).clicked() {
                self.request_build(false);
            }
            if ui
                .button(RichText::new("▶ Build & Run").strong())
                .on_hover_text("Load the tape into the machine (fast loading on)")
                .clicked()
            {
                self.request_build(true);
            }
            if ui.button("📝 Edit source").on_hover_text("Open the main source in the Editor").clicked() {
                actions.push(Action::AsmOpenAt { path: source.clone(), line: 1 });
            }
            // U1-11: the tape as audio, one click from the project.
            if ui
                .button("Export WAV…")
                .on_hover_text("Build and write the game's tape as audio for a real Spectrum's EAR socket (rate and bits: File > Export)")
                .clicked()
            {
                actions.push(Action::ExportWav { project: true, options: self.wav });
            }
            // U2: every format, checked, in a dated folder.
            if ui
                .add_enabled(!self.release.busy(), egui::Button::new("📦 Release"))
                .on_hover_text(
                    "Make the tape (TAP), the turbo tape (TZX), the tape as audio (WAV) and disks for the +3 and \
                     TR-DOS; load each one in the emulator to check that the game starts; put them with a README \
                     in the project's release/<date> folder",
                )
                .clicked()
            {
                self.start_release(cfg);
            }
        });
        self.release.ui(ui, cfg);
        ui.checkbox(&mut self.live, "Live reload")
            .on_hover_text("After Build & Run: on saving a source file, assemble it again and write the changed bytes into the running machine");
        ui.checkbox(&mut self.restart, "Restart from the entry point after a reload");
        if !self.status.is_empty() {
            let color =
                if self.failure.is_some() { ui.visuals().warn_fg_color } else { ui.visuals().weak_text_color() };
            ui.add(egui::Label::new(RichText::new(&self.status).color(color)).wrap());
        }
        if let Some(p) = &self.project {
            let (dir, source) = (p.dir.clone(), p.path_of(&p.manifest.source));
            let main = p.manifest.source.clone();
            ui.add_space(6.0);
            egui::CollapsingHeader::new("Game assets").default_open(true).show(ui, |ui| {
                    if ui.small_button("Add asset…").on_hover_text("Choose editable graphics, song data, a Spectrum screen or a binary file").clicked() {
                        actions.push(Action::ChooseGameAsset);
                    }
                    for (label,path) in &p.manifest.assets {
                        ui.horizontal_wrapped(|ui| {
                            if ui.link(label).on_hover_text(path).clicked() { actions.push(Action::AssetSettings(dir.join(path))); }
                            if let Some(size) = self.asset_size(label) { ui.small(format!("{size} bytes")); }
                            ui.small(path);
                        });
                    }
            });
            self.files.ui(ui, &dir, &source, actions);
            self.tests.ui(ui, &dir, &main, &mut cfg.studio.run_tests_after_build, actions);
            self.tests_after_build = cfg.studio.run_tests_after_build;
        }
        if let Some(c) = self.controls().filter(|(_, c)| !c.is_empty()) {
            ui.add_space(6.0);
            ui.label(RichText::new("Controls").strong());
            egui::Grid::new("proj-controls").num_columns(2).spacing([10.0, 2.0]).show(ui, |ui| {
                for (action, keys) in &c.1 {
                    ui.label(RichText::new(action).weak());
                    ui.label(keys);
                    ui.end_row();
                }
            });
        }
        ui.add_space(8.0);
        ui.separator();
        recent_projects(ui, cfg, actions);
    }

    /// The Build output tab: the last build's errors and report.
    pub fn output_ui(&mut self, ui: &mut egui::Ui) -> Vec<Action> {
        let mut actions = Vec::new();
        let Some(p) = &self.project else {
            // Empty state (F30): say what goes here, and offer the way there.
            ui.label(RichText::new("No project is open. A project's build report and errors show here.").weak());
            ui.horizontal(|ui| {
                if ui.button("New project…").clicked() {
                    self.start_new();
                    actions.push(Action::ShowTab(crate::config::TabId::Project));
                }
                if ui.button("Open project…").clicked() {
                    actions.push(Action::ProjectOpen);
                }
            });
            return actions;
        };
        let dir = p.dir.clone();
        let source = p.path_of(&p.manifest.source);
        let first = self.failure.as_ref().and_then(|f| f.errors.first()).map(|e| (dir.join(&e.file), e.line));
        ui.horizontal_wrapped(|ui| {
            if ui.button("🔨 Build").on_hover_text(super::keys::with_key("Build the project", super::keys::Command::Build)).clicked() {
                self.request_build(false);
            }
            if ui.button("▶ Build & Run").on_hover_text(super::keys::with_key("Run the project on the Spectrum", super::keys::Command::BuildRun)).clicked() {
                self.request_build(true);
            }
            if let Some((path, line)) = first {
                if ui.button("Open first error").clicked() {
                    actions.push(Action::AsmOpenAt { path, line });
                }
            } else if ui.button("Edit source").clicked() {
                actions.push(Action::AsmOpenAt { path: source, line: 1 });
            }
        });
        if let Some(f) = &self.failure {
            ui.label(RichText::new(&self.status).color(ui.visuals().warn_fg_color));
            egui::ScrollArea::vertical().id_salt("proj-errors").max_height(160.0).show(ui, |ui| {
                for e in &f.errors {
                    let text = format!("{}:{}:{}: {}", e.file, e.line, e.column, e.message);
                    if ui.link(RichText::new(text).monospace()).on_hover_text("Open this line in the Editor").clicked() {
                        actions.push(Action::AsmOpenAt { path: dir.join(&e.file), line: e.line });
                    }
                }
            });
        } else if self.built.is_some() {
            ui.label(&self.status);
        } else {
            ui.label("Ready to build.");
        }
        if let Some(b) = &self.built {
            ui.separator();
            if self.failure.is_some() {
                ui.collapsing("Last successful build", |ui| {
                    egui::ScrollArea::horizontal().id_salt("previous-report").show(ui, |ui| {
                        report(ui, &b.project.output.report, &mut self.show_basic);
                    });
                });
            } else {
                egui::ScrollArea::horizontal().id_salt("proj-report-h").show(ui, |ui| {
                    report(ui, &b.project.output.report, &mut self.show_basic);
                });
            }
        }
        actions
    }

    fn new_form_ui(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let Some(f) = self.new_form.as_mut() else { return };
        let mut cancel = false;
        ui.label(RichText::new("New project").heading().strong());
        ui.add_space(6.0);
        let (name_problem, place_problem) = f.problems();
        let label = |ui: &mut egui::Ui, t: &str| {
            ui.add_space(6.0);
            ui.label(RichText::new(t).small().strong().color(ui.visuals().weak_text_color()));
        };
        label(ui, "NAME");
        ui.horizontal(|ui| {
            let r = ui.add(
                egui::TextEdit::singleline(&mut f.name).char_limit(32).desired_width(200.0).hint_text("e.g. Snake"),
            );
            if r.changed() {
                f.follow_name();
                f.error = None;
            }
            let n = f.name.chars().count();
            let c = if n > project::NAME_MAX { ui.visuals().warn_fg_color } else { ui.visuals().weak_text_color() };
            ui.label(RichText::new(format!("{n}/{}", project::NAME_MAX)).color(c).small());
        });
        ui.add(
            egui::Label::new(
                RichText::new("The program's name on tape (what LOAD \"\" shows): at most 10 characters.")
                    .small()
                    .weak(),
            )
            .wrap(),
        );
        if let Some(p) = &name_problem {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(format!("⚠ {p}")).color(ui.visuals().warn_fg_color));
                let s = project::suggest_name(&f.name);
                if s != f.name && ui.button(format!("Use \"{s}\"")).clicked() {
                    f.name = s;
                    f.follow_name();
                }
            });
        }
        label(ui, "FOLDER");
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(tilde(&f.location)).monospace()).on_hover_text(f.location.display().to_string());
            if ui.small_button("Change…").on_hover_text("Choose the folder to put the project folder in").clicked() {
                actions.push(Action::ProjectPickFolder);
            }
        });
        match &place_problem {
            Some(p) => {
                ui.add(egui::Label::new(RichText::new(format!("⚠ {p}")).color(ui.visuals().warn_fg_color)).wrap())
            }
            None => ui.label(RichText::new("Made for you when the project is created.").small().weak()),
        };
        // U3: the template gallery (templates/: one per working style, in
        // the languages each has).
        label(ui, "START FROM");
        for t in crate::templates::all() {
            // The title on its own line and the languages on an indented row
            // below it, so a narrow dock never wraps one language alone onto
            // the next line.
            ui.horizontal_wrapped(|ui| {
                let chosen = matches!(f.template, Template::Gallery(p) if p.id == t.id);
                ui.label(RichText::new(&t.title).strong().color(if chosen {
                    ui.visuals().strong_text_color()
                } else {
                    ui.visuals().text_color()
                }))
                .on_hover_text(&t.summary);
                if let Some(p) = &t.pending {
                    ui.label(RichText::new(format!("(coming: {p})")).small().weak());
                }
            });
            if t.pending.is_none() {
                ui.horizontal_wrapped(|ui| {
                    ui.add_space(12.0);
                    for &lang in &t.langs {
                        let r = ui.radio_value(&mut f.template, Template::Gallery(crate::templates::Pick { id: t.id, lang }), lang.label());
                        if let Some(n) = t.notes.get(&lang) {
                            r.on_hover_text(n);
                        }
                    }
                });
            }
            // The chosen one's summary.
            if let Template::Gallery(p) = f.template
                && p.id == t.id
            {
                ui.add(egui::Label::new(RichText::new(format!("    {}", t.summary)).small().weak()).wrap());
                // (what this language's version is, and how it differs)
                if let Some(n) = t.notes.get(&p.lang) {
                    ui.add(egui::Label::new(RichText::new(format!("    {}: {n}", p.lang.label())).small().weak()).wrap());
                }
            }
        }
        label(ui, "TEMPLATE");
        let kit = project::kit_available();
        for (t, name, what) in [
            (Template::GameKit, "Game Kit demo (assembly)", "Tile map, sprites, input and sound to build on"),
            (Template::KitC, "Game Kit demo in C", "The same demo in C, through the Kit's kit.h"),
            (Template::KitBasic, "Game Kit demo in BASIC", "The same demo in compiled BASIC, through kit.bas"),
        ] {
            ui.add_enabled_ui(kit, |ui| {
                ui.radio_value(&mut f.template, t, name);
            });
            ui.label(RichText::new(format!("    {what}")).small().weak());
        }
        if !kit {
            ui.label(RichText::new("    (this build of Ferrite has no Game Kit)").small().weak());
        }
        ui.radio_value(&mut f.template, Template::Minimal, "Minimal");
        ui.label(RichText::new("    One small source file: a message and a bar that moves").small().weak());
        label(ui, "MACHINE");
        ui.horizontal(|ui| {
            ui.radio_value(&mut f.model_128k, false, "48K");
            ui.radio_value(&mut f.model_128k, true, "128K (AY music)");
        });
        if let Some(e) = &f.error {
            ui.label(RichText::new(format!("⚠ {e}")).color(ui.visuals().error_fg_color));
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let ok = name_problem.is_none() && place_problem.is_none();
            let create = egui::Button::new(RichText::new("Create project").strong().color(egui::Color32::WHITE))
                .fill(ui.visuals().selection.bg_fill)
                .min_size(egui::vec2(120.0, 26.0));
            if ui.add_enabled(ok, create).clicked() {
                actions.push(Action::ProjectCreate {
                    dir: f.location.clone(),
                    name: f.name.clone(),
                    template: f.template,
                    model: if f.model_128k { zx_pack::Target::Spectrum128k } else { zx_pack::Target::Spectrum48k },
                });
            }
            if ui.button("Cancel").clicked() {
                cancel = true;
            }
        });
        if cancel {
            self.new_form = None;
        }
    }

    /// The folder picked with Change… (the project folder goes inside it).
    pub fn set_new_parent(&mut self, parent: &Path) {
        if let Some(f) = self.new_form.as_mut() {
            f.location = parent.join(project::folder_name(&f.name));
            f.custom_location = true;
        }
    }

    /// The form's project was made (or not).
    pub fn created(&mut self, result: Result<(), String>) {
        match result {
            Ok(()) => self.new_form = None,
            Err(e) => {
                if let Some(f) = self.new_form.as_mut() {
                    f.error = Some(e);
                }
            }
        }
    }
}

/// A path with the home folder as `~`.
fn tilde(p: &Path) -> String {
    match directories::UserDirs::new().and_then(|u| p.strip_prefix(u.home_dir()).ok().map(Path::to_path_buf)) {
        Some(rest) => format!("~/{}", rest.display()),
        None => p.display().to_string(),
    }
}

/// Recently opened projects, to open again with one click.
fn recent_projects(ui: &mut egui::Ui, cfg: &Config, actions: &mut Vec<Action>) {
    if cfg.ui.recent_projects.is_empty() {
        return;
    }
    ui.label(RichText::new("Recent projects").strong());
    for p in &cfg.ui.recent_projects {
        let dir = p.parent().unwrap_or(p);
        let name = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if ui.link(name).on_hover_text(p.display().to_string()).clicked() {
            actions.push(Action::ProjectOpenPath(p.clone()));
        }
    }
}

fn report(ui: &mut egui::Ui, r: &zx_pack::Report, show_basic: &mut bool) {
    egui::Grid::new("proj-report").striped(true).spacing([12.0, 3.0]).show(ui, |ui| {
        for h in ["block", "address", "bytes", "on tape", "", "packing", "loaded at", "decompression"] {
            ui.label(RichText::new(h).small().weak());
        }
        ui.end_row();
        let (mut total, mut stored) = (0, 0);
        for b in &r.blocks {
            total += b.len;
            stored += b.stored;
            ui.label(&b.name);
            ui.label(RichText::new(super::fmt::addr(b.addr)).monospace());
            ui.label(b.len.to_string());
            ui.label(b.stored.to_string());
            ui.label(format!("{:.0} %", 100.0 * b.stored as f64 / b.len.max(1) as f64));
            ui.label(format!("{:?}", b.packing)).on_hover_text(b.note.clone().unwrap_or_default());
            ui.label(RichText::new(super::fmt::addr(b.load_addr)).monospace());
            ui.label(if b.decompress_tstates > 0 {
                format!("{} ({:.2} frames)", super::fmt::tstates(b.decompress_tstates), b.decompress_tstates as f64 / 69_888.0)
            } else {
                "—".into()
            });
            ui.end_row();
        }
        ui.label(RichText::new("total").strong());
        ui.label("");
        ui.label(total.to_string());
        ui.label(stored.to_string());
        ui.label(format!("{:.0} %", 100.0 * stored as f64 / total.max(1) as f64));
        ui.end_row();
    });
    let mut facts = Vec::new();
    if let Some(e) = r.entry {
        facts.push(format!("entry ${e:04X}"));
    }
    if let Some(c) = r.clear {
        facts.push(format!("CLEAR {c}"));
    }
    if let Some((a, n)) = r.boot {
        facts.push(format!("boot code {n} bytes at ${a:04X}"));
    }
    if let Some((a, n)) = r.turbo_boot {
        facts.push(format!("turbo boot {n} bytes at ${a:04X}"));
    }
    let time = |s: f64| format!("{}:{:04.1}", (s / 60.0) as u32, s % 60.0);
    if let Some(s) = r.tap_seconds {
        facts.push(format!(".tap plays {}", time(s)));
    }
    if let Some(s) = r.tzx_seconds {
        facts.push(format!(".tzx plays {}", time(s)));
    }
    ui.label(facts.join(" · "));
    egui::CollapsingHeader::new("BASIC loader").default_open(*show_basic).show(ui, |ui| {
        *show_basic = true;
        ui.label(RichText::new(&r.basic).monospace());
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::emu::tests::{spawn, wait_for};
    use crate::emu::{Command, DebugView};

    /// Build & Run's machine: the one chosen in the studio when the game
    /// runs on it, else the project's `best`, else its build target
    /// (user, 2026-12-07: Machine > 48K must show the 48K).
    #[test]
    fn build_run_uses_the_chosen_machine_when_the_game_runs_on_it() {
        let dir = std::env::temp_dir().join(format!("ferrite-best-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let m = project::create(&dir, Template::Minimal).unwrap();
        let text = std::fs::read_to_string(&m).unwrap();
        let text = text.replacen(
            "model    = \"48k\"",
            "model    = \"48k\"\nmodels   = [\"48k\", \"128k\"]\nbest     = \"128k\"",
            1,
        );
        assert!(text.contains("best"), "{text}");
        std::fs::write(&m, text).unwrap();
        for (chosen, runs_on) in [
            ("48k", zx::Model::Spectrum48k),
            ("128k", zx::Model::Spectrum128k),
            ("plus3", zx::Model::Spectrum128k),
        ] {
            let mut cfg = Config::default();
            cfg.machine.model = chosen.into();
            let mut w = ProjectWindow::default();
            w.set_project(&m, &mut cfg).unwrap();
            let mut actions = Vec::new();
            w.build_and_run(&mut cfg, &mut Symbols::default(), &mut actions);
            let Some(Action::RunTape { model, .. }) = actions.pop() else { panic!("no RunTape: {}", w.status) };
            assert_eq!(model, Some(runs_on), "chosen {chosen}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn invalid_manifest_stops_build_and_run_and_preserves_the_previous_report() {
        let dir = std::env::temp_dir().join(format!("ferrite-broken-manifest-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let manifest = project::create(&dir, Template::Minimal).unwrap();
        let mut cfg = Config::default();
        let mut project = ProjectWindow::default();
        project.set_project(&manifest, &mut cfg).unwrap();
        let mut symbols = Symbols::default();
        assert!(project.build(&mut symbols));
        let original = std::fs::read(&manifest).unwrap();
        std::fs::write(&manifest, "name = [").unwrap();
        let mut actions = Vec::new();
        project.build_and_run(&mut cfg, &mut symbols, &mut actions);
        assert!(actions.is_empty());
        assert!(project.built.is_some());
        assert_eq!(project.failure.as_ref().unwrap().errors.first().unwrap().file, project::MANIFEST);
        std::fs::write(&manifest, original).unwrap();
        assert!(project.build(&mut symbols));
        assert!(project.failure.is_none());
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// Build & Run a new project in the machine, then edit the source:
    /// live reload writes just the changed byte and the running program
    /// shows it, with its state (the bar position) kept.
    #[test]
    fn build_run_and_live_reload() {
        let dir = std::env::temp_dir().join(format!("ferrite-live-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let m = project::create(&dir, Template::Minimal).unwrap();
        let mut cfg = Config::default();
        let mut w = ProjectWindow::default();
        w.set_project(&m, &mut cfg).unwrap();
        let mut symbols = Symbols::default();
        let mut actions = Vec::new();
        w.build_and_run(&mut cfg, &mut symbols, &mut actions);
        assert!(cfg.tape.fast_load);
        assert!(symbols.len() > 3, "symbols reach the debugger");
        let Some(Action::RunTape { name, data, model }) = actions.pop() else { panic!("no RunTape: {}", w.status) };
        assert_eq!(model, Some(zx::Model::Spectrum48k));

        let h = spawn(&cfg);
        h.send(Command::Watch { tape: false, debug: Some(DebugView::default()) });
        wait_for(&h, "boot", 20.0, |s| s.frame > 60);
        h.send(Command::LoadFile { name, data });
        let bar = 0x5800 + 12 * 32 + 15;
        let attr = |s: &crate::emu::Status| s.debug.as_ref().map_or(0, |d| d.mem[bar]);
        wait_for(&h, "the program", 30.0, |s| attr(s) == 0x50);

        // Edit: another bar colour.
        let src = std::fs::read_to_string(dir.join("main.asm")).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(dir.join("main.asm"), src.replace("barcol  equ $50", "barcol  equ $60")).unwrap();
        w.last_check = Instant::now() - std::time::Duration::from_secs(1);
        w.poll(&mut symbols, &mut actions);
        let Some(Action::Debug(DebugCmd::Write(patch))) = actions.pop() else { panic!("no patch: {}", w.status) };
        assert_eq!(patch.iter().map(|(_, b)| b.len()).sum::<usize>(), 1, "{patch:?}");
        h.send(Command::Debug(DebugCmd::Write(patch)));
        wait_for(&h, "the new colour", 10.0, |s| attr(s) == 0x60);
        assert!(w.status.contains("1 bytes in 1 run"), "{}", w.status);
        // U1-11: the studio's notice for it.
        assert_eq!(w.reloaded.take(), Some(("Live reload: 1 byte patched".to_string(), false)));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
#[path = "project/close_tests.rs"]
mod close_tests;
