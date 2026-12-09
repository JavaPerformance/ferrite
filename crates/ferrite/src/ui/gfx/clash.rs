//! The clash studio (stage U5.2), the graphics studio's "🎯 Clash" view:
//!
//! * **Plan**: the project's colour plan (`colours.asm`, which the game
//!   assembles and reads: `zx_assets::clash::Plan`): the HUD and playfield
//!   regions, the playfield's PAPER and INK, each sprite class's INK and
//!   ownership (the Kit's Sprites 2 colour masks), and cell locks. Every
//!   edit is an undo step; Save writes the values in place in the file.
//!   **Live**: the running game's screen with its clashing cells outlined
//!   and counted, read from the Kit's sprite table in the machine's
//!   memory; click a cell to lock it to the colours it has.
//! * **Heat map**: a recorded session (S4's `.fzr`, recorded here headless
//!   in the attract mode or by a seeded bot, or any replay of the project)
//!   replayed headless with a probe that reads the sprite table each time
//!   the engine has drawn (a breakpoint at `spr2_xor_on`, the emulator's
//!   only: nothing in the game). Where clash happened and how often, who
//!   showed whose colour; click a hot cell to see its worst frame, and
//!   "Jump" opens the replay at that frame (S4 time travel).
//! * **Optimise**: "Minimise clash" searches colours, ownership and regions
//!   on the recorded frames (about 10 s at most) and proposes up to three
//!   plans, each with its score, what changes, and the worst frame before
//!   and after; Apply is one undo step.
//! * **Machines**: the same frame with 8x2 multicolour, the Timex 8x1,
//!   ULAplus and GigaScreen, each with its clash, extra bytes and T-states.
//! * **ULAplus**: the 64-entry palette editor (GRB 3:3:2, four colour
//!   sets), the standard colours beside it (the fallback), a preview on a
//!   recorded frame, "Show in the game" (the Kit's `up_pal`/`up_dirty`
//!   editor hook) and the export as the Kit's palette block.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::time::Duration;

use egui::{Color32, Rect, RichText, Sense, Stroke, StrokeKind, pos2, vec2};
use zx_assets::clash::{self, Frame, GAME_OWN, Heat, Lock, Optimised, Own, PLAN_FILE, Plan, Probe, SpritePlan};
use zx_assets::ulaplus::Palette;
use zx_gfx::Image;
use zx_gfx::palette::PALETTE;

use super::Env;
use crate::ui::studio::{CachedTexture, hash_of};
use crate::ui::theme::{self, Status};

/// Frames a headless recording takes (60 s at 50 Hz).
pub const RECORD_FRAMES: u64 = 3000;
/// The optimiser's time limit.
pub const BUDGET: Duration = Duration::from_secs(10);

// ------------------------------------------------- the engine side (no UI)

/// A built game the studio records and probes.
pub struct Game {
    pub symbols: Vec<(String, u16)>,
    pub tap_name: String,
    pub tap: Vec<u8>,
    pub model: zx::Model,
    pub probe: Probe,
    /// The colour plan the build read (sessions recorded with this build
    /// were recorded under it).
    pub plan: Plan,
}

/// Build the project (writing the generated files a Kit game of this
/// repository lacks), for the machine its manifest names.
pub fn build_game(dir: &Path) -> Result<Game, String> {
    if let Some(name) = crate::project::manifest_name(&dir.join("ferrite-game.toml")) {
        crate::project::ensure_generated(dir, &name)?;
    }
    let p = crate::project::Project::open(dir)?;
    let b = p.build().map_err(|e| e.to_string())?;
    let out = &b.project.output;
    let f = out.files.iter().find(|f| f.name.ends_with(".tap")).ok_or("the build made no .tap")?;
    let model = match p.manifest.model {
        zx_pack::Target::Spectrum128k => zx::Model::Spectrum128k,
        zx_pack::Target::Spectrum48k => zx::Model::Spectrum48k,
    };
    let probe = Probe::new(&out.symbols, "gfx_")?;
    let plan = match std::fs::read_to_string(dir.join(PLAN_FILE)) {
        Ok(t) => Plan::parse(&t).map_err(|e| format!("{PLAN_FILE}: {e}"))?,
        Err(_) => Plan::default(),
    };
    Ok(Game { symbols: out.symbols.clone(), tap_name: f.name.clone(), tap: f.data.clone(), model, probe, plan })
}

fn machine(model: zx::Model) -> zx::Machine {
    let mut m = zx::Machine::new(model);
    m.set_options(zx::Options { tape_sound: false, ..Default::default() });
    m
}

/// Record `frames` frames of the game from its tape with S4's history:
/// no keys (the attract mode plays itself) or a seeded bot from 25 s on.
/// Returns the replay file (`.fzr`).
pub fn record(g: &Game, frames: u64, bot: Option<u64>, cancel: &AtomicBool) -> Result<Vec<u8>, String> {
    let mut m = machine(g.model);
    m.load_file(&g.tap_name, &g.tap)?;
    let mut h = zx_history::History::new(zx_history::Settings::default());
    let media = zx_history::Media { name: g.tap_name.clone(), data: Arc::new(g.tap.clone()) };
    h.begin(&m, zx_history::Origin::load(g.tap_name.clone(), Some(media)));
    let mut bot = bot.map(zx_history::Bot::new);
    for _ in 0..frames {
        if cancel.load(Ordering::Relaxed) {
            return Err("cancelled".into());
        }
        if let Some(b) = &mut bot
            && h.position().frame > 50 * 25
        {
            b.frame(&mut m);
        }
        h.before_frame(&mut m);
        while m.run_frame().breakpoint {}
        h.after_run(&m);
    }
    h.save_replay(&m, "Ferrite clash studio")
}

/// Replay a recorded session headless and look at every frame the engine
/// drew: the probe stops at `spr2_xor_on` (just after the sprites are
/// drawn) when the program has it, else at each frame's end. Frame
/// numbers are the replay's (the frame the picture shows from), so the
/// time travel can open it there.
pub fn replay(fzr: &[u8], probe: &Probe, bitmap: bool, cancel: &AtomicBool) -> Result<(Vec<Frame>, f64), String> {
    let r = zx_history::file::parse(fzr)?;
    let mut m = machine(r.model);
    let mut h = zx_history::History::new(zx_history::Settings::default());
    h.play_replay(&mut m, &r)?;
    let hz = r.frame_hz;
    if let Some(at) = probe.at {
        m.set_breakpoints(&[at]);
    }
    let mut frames: Vec<Frame> = Vec::new();
    m.set_frame_skip(true);
    while h.mode() == zx_history::Mode::Replay {
        if cancel.load(Ordering::Relaxed) {
            return Err("cancelled".into());
        }
        h.before_frame(&mut m);
        let n = h.position().frame + 1;
        loop {
            let st = m.run_frame();
            if !st.breakpoint {
                break;
            }
            let f = probe.observe(&|a| m.peek(a), n, bitmap);
            match frames.last_mut() {
                Some(l) if l.n == n => *l = f,
                _ => frames.push(f),
            }
        }
        h.after_run(&m);
        let mut audio = Vec::new();
        m.take_audio(&mut audio);
        if probe.at.is_none() {
            frames.push(probe.observe(&|a| m.peek(a), h.position().frame, bitmap));
        }
    }
    Ok((frames, hz))
}

/// The sprite classes a game's frames suggest: each frame name up to its
/// first `_` ("mite_a" → "mite").
pub fn classes(images: &[String]) -> Vec<String> {
    let mut v: Vec<String> = images.iter().map(|i| i.split('_').next().unwrap_or(i).to_ascii_lowercase()).filter(|c| !c.is_empty()).collect();
    v.sort();
    v.dedup();
    v
}

/// A frame drawn with attributes on cells of `cell_h` lines, in the
/// standard colours or a ULAplus palette.
pub fn render_cells(f: &Frame, attrs: &[u8], cell_h: usize, pal: Option<&Palette>) -> Image {
    let mut img = Image::new(256, 192);
    for y in 0..192 {
        for x in 0..256 {
            let on = f.bitmap.len() == 6144 && {
                let o = ((y & 0xC0) << 5) | ((y & 7) << 8) | ((y & 0x38) << 2) | (x >> 3);
                f.bitmap[o] & (0x80 >> (x & 7)) != 0
            };
            let a = attrs[(y / cell_h) * 32 + x / 8];
            let bright = (a >> 6) & 1;
            let rgb = match pal {
                Some(p) => {
                    let set = (((a >> 7) & 1) << 1 | bright) as usize;
                    let c = if on { (a & 7) as usize } else { ((a >> 3) & 7) as usize };
                    p.rgb(Palette::index(set, !on, c))
                }
                None => {
                    let c = if on { a & 7 } else { (a >> 3) & 7 };
                    PALETTE[(c + 8 * bright) as usize]
                }
            };
            let o = (y * 256 + x) * 4;
            img.data[o..o + 4].copy_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
        }
    }
    img
}

/// Two pictures blended half and half (GigaScreen's two frames).
fn blend(a: &Image, b: &Image) -> Image {
    let mut out = a.clone();
    for (o, (x, y)) in out.data.iter_mut().zip(a.data.iter().zip(b.data.iter())) {
        *o = ((*x as u16 + *y as u16) / 2) as u8;
    }
    out
}

// ------------------------------------------------------------- the view

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Plan,
    Heat,
    Optimise,
    Machines,
    Palette,
}

/// A recorded session, replayed.
pub struct Session {
    pub frames: Vec<Frame>,
    pub hz: f64,
    /// The replay file (the jump opens it).
    pub fzr: PathBuf,
    /// The plan it was recorded under.
    pub base: Plan,
}

enum Done {
    Built(Result<Game, String>),
    Session(Result<Session, String>),
    Optimised(Optimised),
}

struct Job {
    what: String,
    rx: mpsc::Receiver<Done>,
    cancel: Arc<AtomicBool>,
}

pub struct ClashStudio {
    pub open: bool,
    pub page: Page,
    dir: Option<PathBuf>,
    /// The plan file as read (kept lines come from it) and whether it exists.
    text: String,
    exists: bool,
    pub plan: Plan,
    saved: Plan,
    undo: Vec<(String, Plan)>,
    redo: Vec<(String, Plan)>,
    pub game: Option<Arc<Game>>,
    pub session: Option<Arc<Session>>,
    pub heat: Option<Heat>,
    /// The hot cell picked (its worst frame shows).
    pub cell: Option<usize>,
    pub found: Option<Optimised>,
    /// Show the running game with its clash (Plan page).
    pub live: bool,
    pub palette: Palette,
    pub entry: usize,
    job: Option<Job>,
    pub status: Option<(Status, String)>,
    actions: Vec<crate::ui::Action>,
    tex: Vec<CachedTexture>,
    bot: bool,
}

impl Default for ClashStudio {
    fn default() -> ClashStudio {
        ClashStudio {
            open: false,
            page: Page::Plan,
            dir: None,
            text: String::new(),
            exists: false,
            plan: Plan::default(),
            saved: Plan::default(),
            undo: Vec::new(),
            redo: Vec::new(),
            game: None,
            session: None,
            heat: None,
            cell: None,
            found: None,
            live: false,
            palette: Palette::default(),
            entry: 0,
            job: None,
            status: None,
            actions: Vec::new(),
            tex: (0..12).map(|_| CachedTexture::default()).collect(),
            bot: false,
        }
    }
}

fn swatch(ui: &mut egui::Ui, rgb: [u8; 3], selected: bool, size: f32) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(size, size), Sense::click());
    ui.painter().rect_filled(r, 2.0, Color32::from_rgb(rgb[0], rgb[1], rgb[2]));
    ui.painter().rect_stroke(r, 2.0, Stroke::new(if selected { 2.0 } else { 1.0 }, if selected { theme::TEXT_STRONG } else { theme::LINE }), StrokeKind::Inside);
    resp
}

fn spectrum_rgb(c: u8) -> [u8; 3] {
    PALETTE[(c & 15) as usize]
}

impl ClashStudio {
    /// The machine's memory is wanted (the live view is on).
    pub fn wants_memory(&self) -> bool {
        self.open && self.live && self.page == Page::Plan
    }

    /// Actions for the app: the jump to a frame (time travel), the live
    /// palette's pokes.
    pub fn take_actions(&mut self) -> Vec<crate::ui::Action> {
        std::mem::take(&mut self.actions)
    }

    pub fn dirty(&self) -> bool {
        self.plan != self.saved || (!self.exists && !self.plan.sprites.is_empty())
    }

    /// The source file for the pending colour-plan edits.
    pub fn dirty_path(&self) -> Option<PathBuf> {
        self.dir.as_ref().filter(|_| self.dirty()).map(|dir| dir.join(PLAN_FILE))
    }

    fn note(&mut self, s: Status, t: impl Into<String>) {
        self.status = Some((s, t.into()));
    }

    /// Follow the studio's project: read its plan.
    pub fn set_project(&mut self, dir: Option<&Path>) {
        if self.dir.as_deref() == dir {
            return;
        }
        if let Some(job) = self.job.take() {
            job.cancel.store(true, Ordering::Relaxed);
        }
        self.dir = dir.map(Path::to_path_buf);
        self.actions.clear();
        self.status = None;
        self.game = None;
        self.session = None;
        self.heat = None;
        self.found = None;
        self.cell = None;
        self.undo.clear();
        self.redo.clear();
        self.text.clear();
        self.exists = false;
        self.plan = Plan::default();
        self.saved = Plan::default();
        self.reload();
    }

    /// Read the plan file again.
    pub fn reload(&mut self) {
        let Some(dir) = &self.dir else { return };
        match std::fs::read_to_string(dir.join(PLAN_FILE)) {
            Ok(t) => match Plan::parse(&t) {
                Ok(p) => {
                    self.text = t;
                    self.exists = true;
                    self.plan = p.clone();
                    self.saved = p;
                }
                Err(e) => self.note(Status::Error, format!("{PLAN_FILE}: {e}")),
            },
            Err(_) => {
                self.text.clear();
                self.exists = false;
                self.plan = Plan::default();
                self.saved = Plan::default();
            }
        }
    }

    /// Change the plan as one undo step.
    pub fn apply(&mut self, label: &str, plan: Plan) {
        if plan == self.plan {
            return;
        }
        self.undo.push((label.to_string(), std::mem::replace(&mut self.plan, plan)));
        self.redo.clear();
    }

    pub fn undo(&mut self) {
        if let Some((l, p)) = self.undo.pop() {
            self.redo.push((l, std::mem::replace(&mut self.plan, p)));
        }
    }

    pub fn redo(&mut self) {
        if let Some((l, p)) = self.redo.pop() {
            self.undo.push((l, std::mem::replace(&mut self.plan, p)));
        }
    }

    pub fn undo_label(&self) -> Option<&str> {
        self.undo.last().map(|u| u.0.as_str())
    }

    /// Write the plan into `colours.asm` (values in place, other lines kept).
    pub fn save(&mut self) -> Result<PathBuf, String> {
        let dir = self.dir.clone().ok_or("no project")?;
        let path = dir.join(PLAN_FILE);
        let name = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let text = if self.exists { self.plan.write(&self.text) } else { self.plan.new_file(&name) };
        std::fs::write(&path, &text).map_err(|e| format!("{}: {e}", path.display()))?;
        self.text = text;
        self.exists = true;
        self.saved = self.plan.clone();
        Ok(path)
    }

    /// A first plan from the game's frames: each class colours its INK in
    /// bright white (edit them after).
    pub fn new_plan(&mut self) {
        let Some(g) = &self.game else {
            self.note(Status::Warn, "Build the game first: the plan's sprite classes come from its frames");
            return;
        };
        let mut p = self.plan.clone();
        for c in classes(&g.probe.images()) {
            if !p.sprites.iter().any(|s| s.class == c) {
                p.sprites.push(SpritePlan { class: c, ink: 0x47, own: Own::Ink });
            }
        }
        self.apply("New colour plan", p);
    }

    fn start(&mut self, what: &str, f: impl FnOnce(&AtomicBool) -> Done + Send + 'static) {
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let c = cancel.clone();
        std::thread::spawn(move || {
            let _ = tx.send(f(&c));
        });
        self.job = Some(Job { what: what.to_string(), rx, cancel });
    }

    pub fn busy(&self) -> bool {
        self.job.is_some()
    }

    /// Build the game (a worker thread).
    pub fn build(&mut self) {
        let Some(dir) = self.dir.clone() else { return };
        self.start("Building the game…", move |_| Done::Built(build_game(&dir)));
    }

    /// Record a session headless and replay it with the probe.
    pub fn record(&mut self) {
        let (Some(dir), Some(g)) = (self.dir.clone(), self.game.clone()) else {
            self.note(Status::Warn, "Build the game first");
            return;
        };
        let base = g.plan.clone();
        let bot = self.bot.then_some(1);
        self.start("Recording 60 s and replaying it…", move |cancel| {
            Done::Session((|| {
                let fzr = record(&g, RECORD_FRAMES, bot, cancel)?;
                let path = dir.join("build/clash/session.fzr");
                if let Some(d) = path.parent() {
                    std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
                }
                std::fs::write(&path, &fzr).map_err(|e| format!("{}: {e}", path.display()))?;
                let (frames, hz) = replay(&fzr, &g.probe, true, cancel)?;
                Ok(Session { frames, hz, fzr: path, base })
            })())
        });
    }

    /// Replay a replay file of the project.
    pub fn replay_file(&mut self, path: PathBuf) {
        let Some(g) = self.game.clone() else {
            self.note(Status::Warn, "Build the game first");
            return;
        };
        let base = g.plan.clone();
        self.start("Replaying…", move |cancel| {
            Done::Session((|| {
                let data = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
                let (frames, hz) = replay(&data, &g.probe, true, cancel)?;
                Ok(Session { frames, hz, fzr: path, base })
            })())
        });
    }

    /// Minimise clash on the recorded frames (a worker thread).
    pub fn optimise(&mut self) {
        let Some(s) = self.session.clone() else {
            self.note(Status::Warn, "Record a session first: plans are scored on its frames");
            return;
        };
        let mut base = s.base.clone();
        base.locks = self.plan.locks.clone();
        self.start("Minimising clash…", move |_| Done::Optimised(clash::optimise(&base, &s.frames, BUDGET)));
    }

    /// Wait for the running job (tests).
    #[cfg(test)]
    pub fn wait(&mut self) {
        while self.job.is_some() {
            self.poll_blocking(true);
        }
    }

    fn poll_blocking(&mut self, block: bool) {
        let Some(job) = &self.job else { return };
        let got = if block { job.rx.recv().ok() } else { job.rx.try_recv().ok() };
        let gone = !block && matches!(job.rx.try_recv(), Err(mpsc::TryRecvError::Disconnected));
        let Some(done) = got else {
            if gone || block {
                self.job = None;
            }
            return;
        };
        self.job = None;
        match done {
            Done::Built(Ok(g)) => {
                let n = g.probe.images().len();
                self.note(Status::Ok, format!("Built {} ({n} sprite frames)", g.tap_name));
                self.game = Some(Arc::new(g));
            }
            Done::Built(Err(e)) => self.note(Status::Error, format!("The build failed: {e}")),
            Done::Session(Ok(s)) => {
                let heat = Heat::of_session(&s.frames, &s.base);
                self.note(Status::Ok, format!("Replayed {} frames: clash in {} of them", heat.frames, heat.clash_frames));
                self.cell = heat.hottest(1).first().map(|h| h.0);
                self.heat = Some(heat);
                self.session = Some(Arc::new(s));
                self.found = None;
                self.page = Page::Heat;
            }
            Done::Session(Err(e)) => self.note(Status::Error, e),
            Done::Optimised(o) => {
                self.note(Status::Ok, format!("{} plans scored in {:.1} s", o.tried, o.millis as f64 / 1000.0));
                self.found = Some(o);
            }
        }
    }

    /// Every frame: the worker's answer.
    pub fn update(&mut self) {
        self.poll_blocking(false);
    }

    /// The frame shown: the picked cell's worst, else the session's worst.
    pub fn shown_frame(&self) -> Option<&Frame> {
        let (s, h) = (self.session.as_ref()?, self.heat.as_ref()?);
        let n = match self.cell {
            Some(c) if h.best[c].0 != u64::MAX => h.best[c].0,
            _ => h.worst_frame().map(|w| w.0).or_else(|| s.frames.first().map(|f| f.n))?,
        };
        s.frames.iter().find(|f| f.n == n)
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, env: &Env<'_>) {
        self.set_project(env.project);
        self.update();
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("🎯 Clash studio").strong());
            for (p, name, tip) in [
                (Page::Plan, "Plan", "The colour plan the game reads (colours.asm), and the running game's clash"),
                (Page::Heat, "Heat map", "Where and how often clash happened in a recorded session, and who caused it"),
                (Page::Optimise, "Optimise", "Plans with less clash, scored on the recorded frames"),
                (Page::Machines, "Machines", "The same frame with each model's colour hardware"),
                (Page::Palette, "ULAplus", "The 64-colour palette editor"),
            ] {
                if ui.selectable_label(self.page == p, name).on_hover_text(tip).clicked() {
                    self.page = p;
                }
            }
            ui.separator();
            let can = self.dir.is_some() && !self.busy();
            if ui.add_enabled(can, egui::Button::new("🔨 Build")).on_hover_text("Build the game to read its sprite table's symbols").clicked() {
                self.build();
            }
            if ui
                .add_enabled(can && self.game.is_some(), egui::Button::new("⏺ Record 60 s"))
                .on_hover_text("Run the game headless for 60 s (the attract mode, or the bot), save the session as build/clash/session.fzr and replay it with the probe")
                .on_disabled_hover_text("Build the game first")
                .clicked()
            {
                self.record();
            }
            ui.checkbox(&mut self.bot, "bot").on_hover_text("Press keys like an impatient player (a seeded bot) instead of leaving the attract mode to play itself");
            if let Some(dir) = self.dir.clone() {
                let files = replay_files(&dir);
                let mut pick = None;
                ui.add_enabled_ui(can && self.game.is_some() && !files.is_empty(), |ui| {
                    ui.menu_button("📂 Replay…", |ui| {
                        for f in &files {
                            let n = f.strip_prefix(&dir).unwrap_or(f).to_string_lossy().into_owned();
                            if ui.button(n).clicked() {
                                pick = Some(f.clone());
                                ui.close();
                            }
                        }
                    })
                    .response
                    .on_hover_text("Replay a recorded session of this game (.fzr: Time travel's Save replay, or the robot playtester's)");
                });
                if let Some(f) = pick {
                    self.replay_file(f);
                }
            }
            if let Some(j) = &self.job {
                ui.spinner();
                ui.label(&j.what);
                if ui.button("Cancel").clicked() {
                    j.cancel.store(true, Ordering::Relaxed);
                }
                ui.ctx().request_repaint_after(Duration::from_millis(50));
            }
            if let Some((st, t)) = &self.status {
                ui.label(theme::status_text(*st, t));
            }
        });
        ui.separator();
        if self.dir.is_none() {
            ui.label("Open a game project (Project > Open…): the clash studio works on its colour plan and its sprites.");
            return;
        }
        egui::ScrollArea::vertical().id_salt("clash-page").auto_shrink([false, false]).show(ui, |ui| match self.page {
            Page::Plan => self.plan_page(ui, env),
            Page::Heat => self.heat_page(ui),
            Page::Optimise => self.optimise_page(ui),
            Page::Machines => self.machines_page(ui),
            Page::Palette => self.palette_page(ui, env),
        });
    }

    // ---------------------------------------------------------- the plan

    fn plan_page(&mut self, ui: &mut egui::Ui, env: &Env<'_>) {
        ui.horizontal_wrapped(|ui| {
            let dirty = self.dirty();
            let name = format!("{PLAN_FILE}{}", if dirty { " •" } else { "" });
            ui.label(RichText::new(name).strong()).on_hover_text("The game assembles this file and reads its names: the plan is what the engine uses");
            if ui.add_enabled(dirty, egui::Button::new("💾 Save")).on_hover_text("Write the values into the file (other lines are kept); build to see them in the game").clicked() {
                match self.save() {
                    Ok(p) => self.note(Status::Ok, format!("Wrote {}", p.display())),
                    Err(e) => self.note(Status::Error, e),
                }
            }
            if ui.add_enabled(self.exists, egui::Button::new("⟲ Revert")).on_hover_text("Read the file again").clicked() {
                self.reload();
            }
            let u = self.undo_label().map(|l| format!("Undo: {l}")).unwrap_or_else(|| "Nothing to undo".into());
            if ui.add_enabled(!self.undo.is_empty(), egui::Button::new("↩")).on_hover_text(u).clicked() {
                self.undo();
            }
            if ui.add_enabled(!self.redo.is_empty(), egui::Button::new("↪")).on_hover_text("Redo").clicked() {
                self.redo();
            }
            ui.separator();
            ui.toggle_value(&mut self.live, "📺 Live").on_hover_text("The running game's screen with its clash outlined (read from the Kit's sprite table)");
        });
        if !self.exists && self.plan.sprites.is_empty() {
            ui.label(theme::status_text(Status::Warn, format!("No {PLAN_FILE} in this project yet.")));
            ui.label("A colour plan is a source file the game includes: its CP_ names set the HUD and playfield colours and each sprite class's INK and ownership.");
            if ui.add_enabled(self.game.is_some(), egui::Button::new("✚ New plan from the game's sprites")).on_disabled_hover_text("Build the game first").clicked() {
                self.new_plan();
            }
            return;
        }
        let mut p = self.plan.clone();
        let mut label = String::new();
        ui.columns(2, |cols| {
            let ui = &mut cols[0];
            ui.label(RichText::new("Regions").strong());
            egui::Grid::new("clash-regions").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
                ui.label("Top HUD rows");
                if ui.add(egui::DragValue::new(&mut p.hud_top).range(0..=24)).on_hover_text("Rows 0 to this-1 are the HUD (0: none)").changed() {
                    p.hud_top = p.hud_top.min(p.hud_bottom);
                    label = "HUD rows".into();
                }
                ui.end_row();
                ui.label("Bottom HUD from row");
                if ui.add(egui::DragValue::new(&mut p.hud_bottom).range(0..=24)).on_hover_text("Rows from this to 23 are the HUD (24: none)").changed() {
                    p.hud_bottom = p.hud_bottom.max(p.hud_top);
                    label = "HUD rows".into();
                }
                ui.end_row();
                ui.label("HUD colours");
                if attr_picker(ui, "clash-hud", &mut p.hud) {
                    label = "HUD colours".into();
                }
                ui.end_row();
                ui.label("Playfield PAPER");
                ui.horizontal(|ui| {
                    for c in 0..8u8 {
                        if swatch(ui, spectrum_rgb(c), p.field_paper == c, 18.0).on_hover_text(zx_gfx::palette::COLOUR_NAMES[c as usize]).clicked() {
                            p.field_paper = c;
                            label = "Playfield PAPER".into();
                        }
                    }
                });
                ui.end_row();
                ui.label("Playfield INK");
                ui.horizontal(|ui| {
                    if ui.selectable_label(p.field_ink == GAME_OWN, "the game's").on_hover_text("Each cell keeps the INK the game gives it").clicked() {
                        p.field_ink = GAME_OWN;
                        label = "Playfield INK".into();
                    }
                    if p.field_ink != GAME_OWN {
                        ui.label("one INK:");
                    }
                    if ink_picker(ui, "clash-field-ink", &mut p.field_ink, false) {
                        label = "Monochrome playfield".into();
                    }
                });
                ui.end_row();
            });
            ui.add_space(theme::SPACE_M);
            ui.label(RichText::new("Locked cells").strong());
            if p.locks.is_empty() {
                ui.label(RichText::new("None. Click a cell in the live view to lock it to its colours.").color(theme::TEXT_WEAK));
            }
            let mut gone = None;
            for (i, l) in p.locks.iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.label(format!("🔒 {},{}: {}", l.col, l.row, clash::attr_name(l.attr)));
                    if ui.small_button("✖").on_hover_text("Unlock").clicked() {
                        gone = Some(i);
                    }
                });
            }
            if let Some(i) = gone {
                p.locks.remove(i);
                label = "Unlock a cell".into();
            }
            let ui = &mut cols[1];
            ui.label(RichText::new("Sprites (Sprites 2 colours)").strong());
            ui.label(RichText::new("Who colours a shared cell: the sprite the engine draws last (lower on the screen). Make a class \"never\" to give its cells to the others.").small().color(theme::TEXT_WEAK));
            egui::Grid::new("clash-sprites").num_columns(3).spacing([10.0, 6.0]).striped(true).show(ui, |ui| {
                ui.label(RichText::new("Class").strong());
                ui.label(RichText::new("INK").strong());
                ui.label(RichText::new("Colours its cells").strong());
                ui.end_row();
                for (i, s) in p.sprites.iter_mut().enumerate() {
                    ui.label(&s.class);
                    ui.horizontal(|ui| {
                        if ui.selectable_label(s.ink == GAME_OWN, "game's").on_hover_text("The INK the game's code chooses").clicked() {
                            s.ink = GAME_OWN;
                            label = format!("{} INK", s.class);
                        }
                        if ink_picker(ui, &format!("clash-ink-{i}"), &mut s.ink, true) {
                            label = format!("Re-colour the {}", s.class);
                        }
                    });
                    egui::ComboBox::from_id_salt(("clash-own", i)).selected_text(s.own.word()).width(70.0).show_ui(ui, |ui| {
                        for o in Own::ALL {
                            if ui.selectable_label(s.own == o, o.word()).on_hover_text(o.describe()).clicked() {
                                s.own = o;
                                label = format!("{} ownership", s.class);
                            }
                        }
                    });
                    ui.end_row();
                }
            });
            if let Some(g) = &self.game {
                let have: Vec<String> = p.sprites.iter().map(|s| s.class.clone()).collect();
                let missing: Vec<String> = classes(&g.probe.images()).into_iter().filter(|c| !have.contains(c)).collect();
                if !missing.is_empty() {
                    ui.label(RichText::new(format!("Not in the plan (the game colours them itself): {}", missing.join(", "))).small().color(theme::TEXT_WEAK));
                }
            }
        });
        if !label.is_empty() {
            self.apply(&label, p);
        }
        if self.live {
            ui.separator();
            self.live_view(ui, env);
        }
    }

    fn live_view(&mut self, ui: &mut egui::Ui, env: &Env<'_>) {
        let Some(g) = self.game.clone() else {
            ui.label(theme::status_text(Status::Warn, "Build the game first: the live view reads its sprite table."));
            return;
        };
        let Some(snap) = env.snapshot else {
            ui.label(theme::status_text(Status::Warn, "No picture from the machine yet: run the game (Build & Run), then look here."));
            ui.ctx().request_repaint_after(Duration::from_millis(250));
            return;
        };
        let mem = snap.mem.clone();
        let f = g.probe.observe(&|a| mem[a as usize], snap.frame, true);
        let hits = match clash::observed(&f) {
            Some(c) => clash::hits(&f, &c, &self.plan.locks, &|o| self.plan.name_of(o)),
            None => Vec::new(),
        };
        ui.label(RichText::new(format!("Live: {} clash cells this frame · {} sprites shown", hits.len(), f.objs.len())).strong());
        let clicked = self.screen(ui, 0, &f, &f.attrs, 8, &hits, None, "The running game: clashing cells outlined; click a cell to lock it to its colours");
        if let Some(c) = clicked {
            let (col, row) = ((c % 32) as u8, (c / 32) as u8);
            let mut p = self.plan.clone();
            if let Some(i) = p.locks.iter().position(|l| l.col == col && l.row == row) {
                p.locks.remove(i);
                self.apply(&format!("Unlock cell {col},{row}"), p);
            } else {
                p.locks.push(Lock { col, row, attr: f.attrs[c] });
                self.apply(&format!("Lock cell {col},{row}"), p);
            }
        }
        ui.ctx().request_repaint_after(Duration::from_millis(100));
    }

    /// A frame at 2× with clash outlined (and heat when given): the
    /// clicked cell.
    #[allow(clippy::too_many_arguments)]
    fn screen(&mut self, ui: &mut egui::Ui, slot: usize, f: &Frame, attrs: &[u8], cell_h: usize, hits: &[clash::Hit], heat: Option<&Heat>, what: &str) -> Option<usize> {
        let z = ((ui.available_width() - 8.0) / 256.0).floor().clamp(1.0, 2.0);
        let key = hash_of(&(f.n, &f.bitmap, attrs, cell_h));
        let tex = self.tex[slot].get(ui.ctx(), &format!("clash-{slot}"), key, || render_cells(f, attrs, cell_h, None));
        let (rect, resp) = ui.allocate_exact_size(vec2(256.0 * z, 192.0 * z), Sense::click());
        let p = ui.painter_at(rect);
        p.image(tex.id(), rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        let cell_rect = |c: usize| {
            let (col, row) = (c % 32, c / 32);
            Rect::from_min_size(rect.min + vec2(col as f32 * 8.0 * z, row as f32 * cell_h as f32 * z), vec2(8.0 * z, cell_h as f32 * z))
        };
        if let Some(h) = heat {
            let max = h.cells.iter().copied().max().unwrap_or(0).max(1) as f32;
            for (c, n) in h.cells.iter().enumerate() {
                if *n > 0 {
                    let t = (*n as f32 / max).sqrt();
                    p.rect_filled(cell_rect(c), 0.0, Color32::from_rgba_unmultiplied(255, (200.0 * (1.0 - t)) as u8, 0, (60.0 + 150.0 * t) as u8));
                }
            }
        }
        for hit in hits {
            let r = cell_rect(hit.cell);
            p.rect_stroke(r, 0.0, Stroke::new(1.0, Color32::BLACK), StrokeKind::Outside);
            p.rect_stroke(r, 0.0, Stroke::new(1.5, theme::WARN), StrokeKind::Inside);
            p.line_segment([r.left_top(), r.right_bottom()], Stroke::new(1.0, theme::WARN));
        }
        for l in &self.plan.locks {
            let r = cell_rect(l.row as usize * 32 * 8 / cell_h + l.col as usize);
            p.rect_stroke(r.shrink(1.0), 0.0, Stroke::new(1.0, theme::ACCENT_TEXT), StrokeKind::Inside);
        }
        if let Some(c) = self.cell
            && heat.is_some()
        {
            p.rect_stroke(cell_rect(c), 0.0, Stroke::new(2.0, theme::TEXT_STRONG), StrokeKind::Outside);
        }
        let n = hits.len();
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, format!("{what}; {n} clash cells")));
        let resp = resp.on_hover_text(what);
        if resp.clicked()
            && let Some(pos) = resp.interact_pointer_pos()
        {
            let (x, y) = (((pos.x - rect.left()) / z).clamp(0.0, 255.0) as usize, ((pos.y - rect.top()) / z).clamp(0.0, 191.0) as usize);
            return Some((y / cell_h) * 32 + x / 8);
        }
        None
    }

    // ------------------------------------------------------- heat map

    fn heat_page(&mut self, ui: &mut egui::Ui) {
        let (Some(s), Some(h)) = (self.session.clone(), self.heat.clone()) else {
            ui.label(RichText::new("No session yet").heading());
            ui.label("Record 60 s of the game (⏺ Record: the attract mode plays itself, or the bot plays), or replay a session of it (📂 Replay…).");
            ui.label("The replay runs headless; each time the engine has drawn, the Kit's sprite table is read: which sprite is where, which cells it colours, with what.");
            return;
        };
        let pct = 100.0 * h.clash_frames as f64 / h.frames.max(1) as f64;
        let secs = s.frames.last().map_or(0.0, |f| f.n as f64 / s.hz);
        ui.label(
            RichText::new(format!(
                "{} ({secs:.0} s): {} frames drawn, clash in {} ({pct:.1} %), score {} (clashing cell-frames)",
                s.fzr.file_name().map(|n| n.to_string_lossy()).unwrap_or_default(),
                h.frames,
                h.clash_frames,
                h.total
            ))
            .strong(),
        );
        let frame = self.shown_frame().cloned();
        ui.columns(2, |cols| {
            let ui = &mut cols[0];
            ui.label(RichText::new("Where (frames with clash per cell)").strong());
            let blank = Frame { bitmap: frame.as_ref().map(|f| f.bitmap.clone()).unwrap_or_default(), ..Default::default() };
            let dim: Vec<u8> = vec![0x01; 768];
            if let Some(c) = self.screen(ui, 1, &blank, &dim, 8, &[], Some(&h), "Clash heat map: hotter cells clashed in more frames; click one") {
                self.cell = Some(c);
            }
            if let Some(c) = self.cell {
                let n = h.cells[c];
                if n == 0 {
                    ui.label(format!("Cell {},{}: no clash", c % 32, c / 32));
                } else {
                    let (bf, bn) = h.best[c];
                    ui.label(format!("Cell {},{}: clash in {n} frames, first at frame {} ({:.2} s)", c % 32, c / 32, h.first[c], h.first[c] as f64 / s.hz));
                    ui.horizontal(|ui| {
                        ui.label(format!("Its worst moment: frame {bf} ({bn} clash cells)"));
                        if ui.button("⏩ Jump there").on_hover_text("Open the session at that frame (time travel); the debugger can step from there").clicked() {
                            self.actions.push(crate::ui::Action::OpenReplayAt { path: s.fzr.clone(), frame: bf });
                        }
                    });
                }
            }
            let ui = &mut cols[1];
            if let Some(f) = &frame {
                let hits = match clash::observed(f) {
                    Some(c) => clash::hits(f, &c, &s.base.locks, &|o| s.base.name_of(o)),
                    None => Vec::new(),
                };
                ui.label(RichText::new(format!("Frame {} ({:.2} s): {} clash cells", f.n, f.n as f64 / s.hz, hits.len())).strong());
                let attrs = if f.attrs.len() == 768 { f.attrs.clone() } else { s.base.colour(&s.base, f, 8).attrs };
                self.screen(ui, 2, f, &attrs, 8, &hits, None, "The frame as the machine showed it, clashing cells outlined");
            }
        });
        ui.add_space(theme::SPACE_M);
        ui.label(RichText::new("Who (a victim showing a culprit's colour: cell-frames)").strong());
        egui::Grid::new("clash-pairs").num_columns(3).striped(true).show(ui, |ui| {
            ui.label(RichText::new("Shows the wrong colour").strong());
            ui.label(RichText::new("In the colour of").strong());
            ui.label(RichText::new("Cell-frames").strong());
            ui.end_row();
            for ((v, c), n) in h.top_pairs(12) {
                ui.label(v);
                ui.label(c);
                ui.label(n.to_string());
                ui.end_row();
            }
        });
    }

    // -------------------------------------------------------- optimise

    fn optimise_page(&mut self, ui: &mut egui::Ui) {
        let Some(s) = self.session.clone() else {
            ui.label(RichText::new("No session yet").heading());
            ui.label("The optimiser scores plans on a recorded session's frames: record one first (⏺ Record).");
            return;
        };
        ui.horizontal(|ui| {
            if ui.add_enabled(!self.busy(), egui::Button::new("✨ Minimise clash")).on_hover_text("Search each sprite class's INK and ownership, the playfield's PAPER and INK, and the HUD's rows (10 s at most)").clicked() {
                self.optimise();
            }
            ui.label(format!("on {} recorded frames", s.frames.len()));
        });
        let Some(o) = self.found.clone() else { return };
        ui.label(format!("Current plan: score {} (clashing cell-frames). {} plans scored in {:.1} s.", o.current, o.tried, o.millis as f64 / 1000.0));
        if o.plans.is_empty() {
            ui.label(theme::status_text(Status::Ok, "No plan clashes less than the current one."));
        }
        let worst = Heat::of_plan(&s.base, &s.base, &s.frames).worst_frame().map(|w| w.0);
        let f = worst.and_then(|n| s.frames.iter().find(|f| f.n == n)).cloned();
        let mut apply = None;
        for (i, c) in o.plans.iter().enumerate() {
            ui.separator();
            let less = if o.current > 0 { 100.0 * (o.current - c.score) as f64 / o.current as f64 } else { 0.0 };
            ui.label(RichText::new(format!("{}. {}: score {} ({less:.1} % less clash)", i + 1, c.title, c.score)).strong());
            for ch in &c.changes {
                ui.label(format!("  • {ch}"));
            }
            if let Some(f) = &f {
                ui.horizontal(|ui| {
                    let before = s.base.colour(&s.base, f, 8);
                    let after = c.plan.colour(&s.base, f, 8);
                    let hb = clash::hits(f, &before, &s.base.locks, &|o| s.base.name_of(o));
                    let ha = clash::hits(f, &after, &c.plan.locks, &|o| c.plan.name_of(o));
                    ui.vertical(|ui| {
                        ui.label(format!("Before: frame {}, {} cells", f.n, hb.len()));
                        self.screen(ui, 3 + 2 * (i % 3), f, &before.attrs, 8, &hb, None, "The worst frame under the current plan");
                    });
                    ui.vertical(|ui| {
                        ui.label(format!("After: {} cells", ha.len()));
                        self.screen(ui, 4 + 2 * (i % 3), f, &after.attrs, 8, &ha, None, "The same frame under this plan");
                    });
                });
            }
            if ui.button(format!("✔ Apply plan {}", i + 1)).on_hover_text("Change the plan (one undo step); Save writes colours.asm").clicked() {
                apply = Some(c.clone());
            }
        }
        if let Some(c) = apply {
            let mut p = c.plan.clone();
            p.locks = self.plan.locks.clone();
            self.apply(&format!("Plan: {}", c.title), p);
            self.page = Page::Plan;
        }
    }

    // -------------------------------------------------------- machines

    fn machines_page(&mut self, ui: &mut egui::Ui) {
        let (Some(s), Some(f)) = (self.session.clone(), self.shown_frame().cloned()) else {
            ui.label("Record a session first: the machines show its worst frame (or the hot cell's).");
            return;
        };
        ui.label(RichText::new(format!("Frame {} under the current plan, on each machine's colour hardware", f.n)).strong());
        let ups = clash::upgrades(&self.plan, &s.base, &f);
        let next = s.frames.iter().find(|g| g.n > f.n).cloned().unwrap_or_else(|| f.clone());
        ui.horizontal_wrapped(|ui| {
            for (i, u) in ups.iter().enumerate() {
                ui.vertical(|ui| {
                    ui.set_width(270.0);
                    ui.label(RichText::new(u.name).strong());
                    let col = self.plan.colour(&s.base, &f, u.cell_h);
                    let img = match u.name {
                        "ULAplus" => render_cells(&f, &col.attrs, 8, Some(&self.palette)),
                        "GigaScreen" => {
                            let c2 = self.plan.colour(&s.base, &next, 8);
                            blend(&render_cells(&f, &col.attrs, 8, None), &render_cells(&next, &c2.attrs, 8, None))
                        }
                        _ => render_cells(&f, &col.attrs, u.cell_h, None),
                    };
                    let key = hash_of(&(f.n, u.name, &col.attrs, self.palette.0));
                    let tex = self.tex[9 + (i % 3)].get(ui.ctx(), &format!("clash-m{i}"), key, || img);
                    let id = tex.id();
                    let (r, resp) = ui.allocate_exact_size(vec2(256.0, 192.0), Sense::hover());
                    ui.painter().image(id, r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, format!("{}: {:.1} cells of clash", u.name, u.clash)));
                    ui.label(format!("{:.1} cells of clash (8×8 cells' worth)", u.clash));
                    ui.label(RichText::new(format!("+{} bytes: {}", zx_assets::cost::fmt_thousands(u.bytes as u64), u.bytes_note)).small());
                    ui.label(RichText::new(format!("+{} T: {}", zx_assets::cost::fmt_thousands(u.tstates as u64), u.t_note)).small());
                    if let Some(w) = u.warning {
                        ui.label(theme::status_text(Status::Warn, w));
                    }
                });
            }
        });
    }

    // --------------------------------------------------------- ULAplus

    fn palette_page(&mut self, ui: &mut egui::Ui, env: &Env<'_>) {
        ui.label(RichText::new("ULAplus palette: 64 entries from 256 colours (GRB 3:3:2), four colour sets").strong());
        ui.label(RichText::new("An attribute's FLASH and BRIGHT pick the set; INK 0-7 and PAPER 0-7 the entry. Without ULAplus the standard colours show (right).").small().color(theme::TEXT_WEAK));
        let mut changed = false;
        egui::Grid::new("clash-pal").num_columns(3).spacing([8.0, 4.0]).show(ui, |ui| {
            for set in 0..4 {
                ui.label(zx_assets::ulaplus::SETS[set]);
                ui.horizontal(|ui| {
                    for k in 0..16 {
                        let i = set * 16 + k;
                        if k == 8 {
                            ui.add_space(6.0);
                        }
                        if swatch(ui, self.palette.rgb(i), self.entry == i, 18.0).on_hover_text(Palette::describe(i)).clicked() {
                            self.entry = i;
                        }
                    }
                });
                ui.horizontal(|ui| {
                    for k in 0..16 {
                        if k == 8 {
                            ui.add_space(6.0);
                        }
                        swatch(ui, Palette::fallback_rgb(set * 16 + k), false, 12.0).on_hover_text("Without ULAplus");
                    }
                });
                ui.end_row();
            }
        });
        let i = self.entry;
        let (mut g, mut r, mut b) = Palette::grb(self.palette.0[i]);
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("Entry {i}: {}", Palette::describe(i))).strong());
            ui.label("G");
            changed |= ui.add(egui::Slider::new(&mut g, 0..=7)).changed();
            ui.label("R");
            changed |= ui.add(egui::Slider::new(&mut r, 0..=7)).changed();
            ui.label("B");
            changed |= ui.add(egui::Slider::new(&mut b, 0..=3)).changed();
            ui.label(format!("${:02X}", Palette::from_grb(g, r, b)));
        });
        if changed {
            self.palette.0[i] = Palette::from_grb(g, r, b);
        }
        // All 256 colours: click one for the entry.
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(1.0, 1.0);
            ui.set_max_width(32.0 * 13.0);
            for v in 0..=255u8 {
                if swatch(ui, zx_gfx::palette::ulaplus_rgb(v), self.palette.0[i] == v, 12.0).on_hover_text(format!("${v:02X}")).clicked() {
                    self.palette.0[i] = v;
                }
            }
        });
        ui.horizontal(|ui| {
            if ui.button("Standard colours").on_hover_text("Start again from the nearest ULAplus colours to the standard ones").clicked() {
                self.palette = Palette::default();
            }
            let pal_sym = self.game.as_ref().and_then(|g| g.symbols.iter().find(|s| s.0 == "up_pal").map(|s| s.1));
            let dirty_sym = self.game.as_ref().and_then(|g| g.symbols.iter().find(|s| s.0 == "up_dirty").map(|s| s.1));
            let live = env.snapshot.is_some() && pal_sym.is_some() && dirty_sym.is_some();
            if ui
                .add_enabled(live, egui::Button::new("📺 Show in the game"))
                .on_hover_text("Write the palette into the running game's up_pal and set up_dirty: its frame loop (up_frame) loads it")
                .on_disabled_hover_text("Needs the game running, linked with the Kit's ulaplus module (up_pal, up_dirty)")
                .clicked()
                && let (Some(a), Some(d)) = (pal_sym, dirty_sym)
            {
                for (k, v) in self.palette.0.iter().enumerate() {
                    self.actions.push(crate::ui::Action::Debug(crate::emu::DebugCmd::Poke(a.wrapping_add(k as u16), *v)));
                }
                self.actions.push(crate::ui::Action::Debug(crate::emu::DebugCmd::Poke(d, 1)));
            }
            if ui.button("📝 Export palette.asm").on_hover_text("The Kit's palette block (label up_palette): ld hl,up_palette : call up_load").clicked() {
                match self.export_palette() {
                    Ok(p) => self.note(Status::Ok, format!("Wrote {}", p.display())),
                    Err(e) => self.note(Status::Error, e),
                }
            }
        });
        if let (Some(s), Some(f)) = (self.session.clone(), self.shown_frame().cloned()) {
            let col = self.plan.colour(&s.base, &f, 8);
            ui.horizontal(|ui| {
                for (k, (name, pal)) in [("ULAplus", Some(&self.palette)), ("Without ULAplus", None)].into_iter().enumerate() {
                    ui.vertical(|ui| {
                        ui.label(name);
                        let key = hash_of(&(f.n, &col.attrs, pal.map(|p| p.0)));
                        let img = render_cells(&f, &col.attrs, 8, pal);
                        let tex = self.tex[7 + k].get(ui.ctx(), &format!("clash-pal{k}"), key, || img);
                        let id = tex.id();
                        let (r, _) = ui.allocate_exact_size(vec2(256.0, 192.0), Sense::hover());
                        ui.painter().image(id, r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                    });
                }
            });
        }
    }

    /// Write the palette as `palette.asm` (the Kit's block, `up_palette`).
    pub fn export_palette(&mut self) -> Result<PathBuf, String> {
        let dir = self.dir.clone().ok_or("no project")?;
        let path = dir.join("palette.asm");
        std::fs::write(&path, self.palette.to_asm("up_palette")).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(path)
    }
}

/// INK swatches (BRIGHT with Shift-click or the ☀ toggle): true when changed.
fn ink_picker(ui: &mut egui::Ui, id: &str, ink: &mut u8, colours_only: bool) -> bool {
    let _ = colours_only;
    let mut changed = false;
    let cur = if *ink == GAME_OWN { None } else { Some(*ink) };
    let bright = cur.is_some_and(|i| i & 0x40 != 0);
    for c in 0..8u8 {
        let sel = cur.is_some_and(|i| i & 7 == c);
        if swatch(ui, spectrum_rgb(c + if bright { 8 } else { 0 }), sel, 16.0).on_hover_text(zx_gfx::palette::COLOUR_NAMES[c as usize]).clicked() {
            *ink = c | if bright { 0x40 } else { 0 };
            changed = true;
        }
    }
    let mut b = bright;
    if ui.add_enabled(cur.is_some(), egui::Checkbox::new(&mut b, "☀")).on_hover_text("BRIGHT").changed() {
        *ink = (*ink & 7) | if b { 0x40 } else { 0 };
        changed = true;
    }
    let _ = id;
    changed
}

/// INK and PAPER for an attribute (the HUD's).
fn attr_picker(ui: &mut egui::Ui, id: &str, a: &mut u8) -> bool {
    let mut changed = false;
    ui.vertical(|ui| {
        ui.horizontal(|ui| {
            ui.label("INK");
            let mut ink = *a & 0x47;
            if ink_picker(ui, id, &mut ink, true) {
                *a = (*a & 0xB8) | ink;
                changed = true;
            }
        });
        ui.horizontal(|ui| {
            ui.label("PAPER");
            for c in 0..8u8 {
                if swatch(ui, spectrum_rgb(c), (*a >> 3) & 7 == c, 16.0).on_hover_text(zx_gfx::palette::COLOUR_NAMES[c as usize]).clicked() {
                    *a = (*a & 0xC7) | (c << 3);
                    changed = true;
                }
            }
        });
    });
    changed
}

/// Replay files of a project (`.fzr`, three folders deep).
pub fn replay_files(dir: &Path) -> Vec<PathBuf> {
    fn walk(d: &Path, depth: usize, out: &mut Vec<PathBuf>) {
        let Ok(rd) = std::fs::read_dir(d) else { return };
        let mut v: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
        v.sort();
        for p in v {
            if p.is_dir() && depth > 0 {
                walk(&p, depth - 1, out);
            } else if p.extension().is_some_and(|e| e == "fzr") {
                out.push(p);
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, 3, &mut out);
    out.truncate(40);
    out
}

#[cfg(test)]
#[path = "clash_tests.rs"]
mod tests;
