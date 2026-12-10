//! The egui user interface: the menu bar, the studio's docks (every tool
//! is a dockable tab around the picture), the status bar, the start
//! screen, toasts and the few overlays play mode keeps.
//!
//! Settings widgets edit a copy of the configuration; the app compares it
//! with the previous one after each frame and applies what changed (the
//! dock layout is part of it, so it is saved too). Actions that are not
//! settings (open a file, reset, ...) are returned as [`Action`]s.

pub mod assembler;
pub mod code;
mod cheats;
pub mod controls;
/// S8: "Why did it crash?", the banner and the walk-back's window.
pub mod crash;
/// S8: the play report's window.
pub mod play_report;
/// S7: the Study panel (learning from the masters).
pub mod study;
mod debug;
mod display;
#[cfg(feature = "ai")]
pub mod designer;
pub mod disks;
pub mod dock;
pub mod diff;
pub mod focus;
pub mod fmt;
pub mod help;
pub mod palette;
pub mod release;
/// The graphics editors' common frame (U5.0).
pub mod gfx;
mod hardware;
pub mod messages;
pub mod keys;
#[cfg(feature = "library")]
pub mod library;
pub mod machine;
pub mod model_preview;
pub mod music;
pub const STUDIO_AI_REFERENCE: &str = include_str!("../../../../docs/studio/AI-REFERENCE.md");

pub mod netplay;
mod overlay;
// S1 phases 2-3: the Statistics tab's lab sections.
pub mod perf_lab;
pub mod periph;
pub mod project;
mod project_files;
mod project_assets;
mod project_tests;
pub mod start;
/// U3: the lessons, "one line, three ways", the settings (F15).
pub mod learn;
pub mod settings;
pub mod three_ways;
pub mod status;
pub mod studio;
mod workspace;
pub mod swap;
mod tape;
pub mod theme;
// The robot playtester (S5).
pub mod playtest;
// Time travel: the timeline and its tab (docs/studio/S4.md).
pub mod travel;
/// S6: the Memory budget tab.
pub mod memmap;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use egui::{Color32, RichText};

use crate::config::{
    Aspect, AyChipCfg, Border, Config, CpuSpeed, DisplaySync, DockSide, FastAudio, Filter, Joystick,
    KeyboardMode, LayoutCfg, PresentMode, Speed, StereoCfg, TabId, UiMode,
};
use crate::emu::{DebugCmd, DebugView, Level, RecKind, Status, TapeCmd};
use crate::input::keyboard::FIRE_KEYS;
use crate::video::{DisplaySettings, PxRect};

use debug::DebugTab;
use keys::Command as Key;
pub use debug::DebugTools;
use dock::Request;

/// egui may repeat layout after a dock opens. A one-shot command can be consumed on
/// the first pass while an input-driven command may appear again on the next one.
pub fn run_frame_with_actions(
    ctx: &egui::Context,
    raw: egui::RawInput,
    mut draw: impl FnMut(&mut egui::Ui) -> Vec<Action>,
) -> (egui::FullOutput, Vec<Action>) {
    let mut actions = Vec::new();
    let output = ctx.run_ui(raw, |root| {
        let mut pass = draw(root);
        // Match occurrences individually: two commands in a single pass are intentional.
        for delivered in &actions {
            if let Some(index) = pass.iter().position(|action| action == delivered) {
                pass.remove(index);
            }
        }
        actions.extend(pass);
    });
    (output, actions)
}

/// Wakes the event loop from a worker thread.
pub type Waker = std::sync::Arc<dyn Fn() + Send + Sync>;

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// Show a tab (a message's button).
    ShowTab(TabId),
    EditMusicFile(PathBuf),
    AssetSettings(PathBuf),
    SaveMusicAs { name: String, data: Vec<u8> },
    ChooseGameAsset,
    UseMusicAsset,
    UseGraphicsAsset(std::path::PathBuf),
    UseExportAsset { name: String, data: Vec<u8> },
    /// Time travel: the timeline, the Time travel tab, replays.
    Travel(travel::TravelAct),
    /// The Playtest tab's "Open replay": the replay, paused at this frame.
    OpenReplayAt { path: PathBuf, frame: u64 },
    DebugTest { name: String, failures: Vec<String>, state: std::sync::Arc<Vec<u8>>, info: Option<std::sync::Arc<zxc_debug::DebugInfo>> },
    Open,
    OpenRecent(PathBuf),
    ClearRecent,
    SaveSnapshot,
    QuickSave,
    QuickLoad,
    SaveRecordedTape,
    ClearRecordedTape,
    RzxRecord,
    RzxSave,
    RzxStop,
    LoadPok,
    DiskInsert(usize),
    DiskInsertBlank(usize),
    DiskSave(usize),
    DiskEject(usize),
    DiskWriteProtect(usize, bool),
    SetCheat {
        index: usize,
        on: bool,
        value: u8,
    },
    SaveScreen,
    /// File > Export > Tape as audio: the inserted tape, or (`project`)
    /// the game project's, as a WAV file.
    ExportWav {
        project: bool,
        options: zx_tape::WavOptions,
    },
    /// Help > Hardware test tape: run it, or (`wav`) write it as audio.
    HwTest {
        wav: bool,
    },
    /// A command of the key registry, as its key runs it (the palette).
    Shortcut(keys::Command),
    Screenshot,
    #[cfg(target_os = "linux")]
    InstallDesktopLauncher,
    Quit,
    Model(zx::Model),
    Reset {
        hard: bool,
    },
    /// Load the tape in the deck again, in this mode (128K models).
    RestartTape(zx::Tape128Mode),
    /// The answer to the machine question for a tape.
    MachineAnswer(machine::Answer),
    /// Machine > Detect machine for this tape.
    DetectMachine,
    Nmi,
    TogglePause,
    Speed(Speed),
    ToggleFastForward,
    Tape(TapeCmd),
    Debug(DebugCmd),
    ToggleFullscreen,
    ToggleTurbo,
    SetPaused(bool),
    StartRecording(RecKind),
    StopRecording(RecKind),
    LoadSymbols,
    ClearSymbols,
    RemoveCustomRom,
    /// The assembler opened or saved another file.
    AsmFileChanged,
    Disk(disks::DiskAction),
    Periph(periph::PeriphAction),
    Net(netplay::NetAction),
    CaptureMouse,
    /// A game from the library, with the settings to apply first.
    #[cfg(feature = "library")]
    LibraryPlay(Box<library::PlayRequest>),
    /// The Library's "Add folder…": pick a folder of games.
    #[cfg(feature = "library")]
    LibraryAddFolder,
    /// Open a file of the Library's folders (a zip's member when given)
    /// as File > Open does: machine detection, recent files.
    #[cfg(feature = "library")]
    OpenLocal { path: PathBuf, member: Option<String> },
    /// Load a file's bytes (library downloads).
    #[cfg_attr(not(feature = "library"), allow(dead_code))]
    LoadBytes {
        name: String,
        data: Vec<u8>,
    },
    /// Ask where to save these bytes.
    SaveBytes {
        name: String,
        data: Vec<u8>,
    },
    #[cfg_attr(not(feature = "library"), allow(dead_code))]
    LoadCheatsData {
        name: String,
        data: Vec<u8>,
    },
    /// Pick a file for the graphics studio.
    StudioOpen(studio::OpenTarget),
    /// Open this file in the graphics studio (the project's file tree).
    StudioOpenFile(studio::OpenTarget, PathBuf),
    /// Show the graphics studio's sprite editor.
    StudioSprites,
    /// Put back a setting Ferrite changed for this game (`scope.rs`).
    ScopeUndo(crate::scope::Setting),
    /// Everything Ferrite changed for this game back ("Reset to my
    /// defaults").
    ScopeReset,
    /// Turn on an add-on detection found, for this game.
    TurnOnOption(zx::Peripheral),
    /// Machine > Hardware > Load custom ROM…
    LoadCustomRom,
    /// Pick a song for the music studio.
    MusicOpen,
    StudioMonitor,
    /// Pick a game project to open.
    ProjectOpen,
    /// Open this game project (a manifest or its folder).
    ProjectOpenPath(PathBuf),
    ProjectClose,
    ProjectCloseAnswer(ConfirmAnswer),
    /// The New project form's Change…: pick the folder to put it in.
    ProjectPickFolder,
    /// Make a new game project (the New project form).
    ProjectCreate {
        dir: PathBuf,
        name: String,
        template: crate::project::Template,
        model: zx_pack::Target,
    },
    /// Show a file at a line in the assembler window.
    AsmOpenAt {
        path: PathBuf,
        line: usize,
    },
    /// Show a wireframe model (Kit text model or OBJ) in the 3D preview.
    ModelPreview(PathBuf),
    /// Load a tape (switching model first when given).
    RunTape {
        name: String,
        data: Vec<u8>,
        model: Option<zx::Model>,
    },
    PutScreen(crate::emu::ScreenPut),
    /// Help > Play Glimmerwood: power on the 128K and load the built-in
    /// demo game's tape (the tape settings are already in the config).
    PlayDemo,
    /// A library title's instructions, in their tab.
    #[cfg_attr(not(feature = "library"), allow(dead_code))]
    ShowInstructions(String),
    /// The answer to the unsaved-media question.
    Confirm(ConfirmAnswer),
    /// The performance view's settings (target, start again).
    Perf(crate::emu::PerfCmd),
    /// Source-level debugging (the Source tab).
    Source(crate::emu::SourceCmd),
}

/// Answers to "these disks were written to: save them first?".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfirmAnswer {
    SaveAll,
    Discard,
    Cancel,
}

/// A question before something replaces media with unsaved changes (a
/// model change, quitting, ejecting...): shown centred, above everything.
#[derive(Clone, Debug, PartialEq)]
pub struct Confirm {
    /// What is about to happen ("quitting", "ejecting the disk"...).
    pub what: String,
    /// The media with changes ("The disk in drive A: (game.dsk)").
    pub items: Vec<String>,
}

/// Read-only information for drawing.
pub struct UiInput<'a> {
    pub status: &'a Status,
    pub gpu: &'a str,
    pub present_mode: String,
    pub validation: bool,
    pub audio: Option<&'a str>,
    pub file_name: Option<&'a str>,
    pub render_ms: f32,
    pub display_fps: f32,
    pub mouse_captured: bool,
    pub fullscreen: bool,
    /// Display refresh rate (Hz) if known.
    pub refresh_hz: Option<f32>,
    /// How the picture is shown (its shape: the picture's rectangle in the
    /// area the docks leave is worked out from it).
    pub display: &'a DisplaySettings,
}

pub struct Ui {
    /// Play mode: keep the menu bar visible (View menu).
    pub menu_pinned: bool,
    pub show_tape: bool,
    pub show_keys: bool,
    pub show_messages: bool,
    pub show_about: bool,
    pub show_cheats: bool,
    pub show_netplay: bool,
    pub show_stats: bool,
    pub disks: disks::DiskWindows,
    pub periph: periph::PeriphWindows,
    cheats: cheats::CheatsState,
    /// The session's messages and the toasts (UX.md §12.7).
    pub messages: messages::Messages,
    /// What Ferrite set for the game loaded now (`scope.rs`).
    pub scope: crate::scope::GameScope,
    /// The Hardware tab (U1-16).
    show_hardware: bool,
    /// The timeline and the Time travel tab (S4).
    pub travel: travel::TravelUi,
    /// "Why did it crash?" (docs/studio/S8.md).
    pub crash: crash::CrashUi,
    /// The play report (S8).
    pub play_report: play_report::PlayReportUi,
    /// S7: the Study panel.
    pub study: study::StudyUi,
    /// U3: the Learn tab, "one line, three ways", the Settings tab.
    pub learn: learn::LearnUi,
    pub three: three_ways::ThreeWaysUi,
    pub settings: settings::SettingsUi,
    /// The Playtest tab (S5).
    pub playtest: playtest::PlaytestUi,
    /// S6: the Memory budget tab.
    pub mem_budget: memmap::MemBudget,
    pub debug: DebugTools,
    pub assembler: assembler::Assembler,
    /// The Help tab's page (Documentation, What's new, About).
    pub help: help::Help,
    /// The command palette (Alt+P, Ctrl+Shift+P in a tool).
    pub palette: palette::Palette,
    #[cfg(feature = "library")]
    pub library: library::LibraryWindow,
    pub studio: studio::GraphicsStudio,
    /// The 3D model preview window (Files tree: a model's context menu).
    pub model_preview: model_preview::ModelPreview,
    pub music: music::MusicStudio,
    asset_form: Option<project_assets::Form>,
    creative_tabs: std::collections::HashMap<TabId, bool>,
    pub monitor_detached: bool,
    pub project: project::ProjectWindow,
    #[cfg(feature = "ai")]
    pub designer: designer::DesignerPanel,
    pub controls: controls::ControlsPanel,
    /// The start screen is up.
    pub start: bool,
    /// The unsaved-media question, while it waits for an answer.
    pub confirm: Option<Confirm>,
    /// Machine choice for tapes: the Machine line and its question.
    pub machine: machine::MachinePanel,
    pub dock: dock::DockState,
    /// For the docks, applied at the next frame (keys, menus, the app).
    pub requests: Vec<Request>,
    /// A tab opened in play mode switched to the studio: loading a game
    /// goes back to play mode.
    pub return_to_play: bool,
    /// This frame's area for the picture (points) and the picture in it.
    pub central: Option<egui::Rect>,
    pub picture: Option<egui::Rect>,
    menu_visible: bool,
    /// The menu bar's rectangle when it was shown last frame.
    menu_rect: Option<egui::Rect>,
    /// Play mode: the menu bar stays until this time (egui's clock): a
    /// grace period after the pointer leaves the top edge or the bar.
    menu_until: f64,
    /// Open the first menu at the next draw (Alt or the Menu key).
    open_first_menu: bool,
    /// The top-level menus' popups, left to right (keyboard: Left and
    /// Right move between them).
    menu_ids: Vec<egui::Id>,
    /// The picture's context menu: where it opened (play mode).
    context_at: Option<egui::Pos2>,
    /// The "Ctrl+right-click opens the menus" hint was shown.
    context_hint: bool,
    /// The game gets no mouse input: a menu or popup is open, or the
    /// pointer is over the menu bar (end of the last frame).
    pub mouse_blocked: bool,
    /// Something in egui is open (menu, popup) or hovered.
    pub busy: bool,
    /// `--play-glimmerwood`: do what Help > Play Glimmerwood does at the
    /// next draw.
    pub play_demo_pending: bool,
    /// `--open-window help-menu`: open the Help menu (visual tests).
    pub open_help_menu: bool,
    /// Stand-in open flag of tabs this build does not have.
    absent: bool,
    /// The Statistics tab's settings (the target, the race overlay).
    perf_ui: overlay::PerfUi,
    /// The telemetry found in the symbols and debug info, and the symbols'
    /// generation it was found in.
    perf_tel: (u64, Option<crate::perf::Telemetry>),
    /// File > Export > Tape as audio: the rate and sample size chosen.
    pub wav: zx_tape::WavOptions,
    /// Who has the keyboard: the Spectrum or a tool (U1-1).
    pub focus: focus::KeyFocus,
    /// U1.3: the screen and the Editor swapped.
    pub swap: swap::SwapUi,
}


/// A tab's contents need this much width; narrower, they say so and offer
/// the bottom dock.
fn min_width(t: TabId) -> f32 {
    match t {
        TabId::Studio => 780.0,
        TabId::Music => 760.0,
        TabId::Debugger => 600.0,
        TabId::Trace | TabId::Profiler => 520.0,
        TabId::Source => 560.0,
        // U3: three columns of code side by side.
        TabId::ThreeWays => 640.0,
        TabId::Learn | TabId::Settings => 300.0,
        _ => 0.0,
    }
}

/// The dock's view of the tabs: the UI, the settings, this frame's input.
struct TabCtx<'a, 'b> {
    ui: &'a mut Ui,
    cfg: &'a mut Config,
    input: &'a UiInput<'b>,
    actions: &'a mut Vec<Action>,
    /// The current Studio context for the docked co-composer.
    overview: &'a str,
    /// The dock being drawn.
    side: DockSide,
}

impl dock::Tabs for TabCtx<'_, '_> {
    fn title(&self, tab: TabId) -> String {
        match tab {
            TabId::Assembler => self.ui.assembler.title(),
            TabId::Export => self.ui.studio.export_title(),
            #[cfg(feature = "library")]
            TabId::Instructions => self.ui.library.text_title(),
            t => t.info().title.to_string(),
        }
    }

    fn attention(&self, tab: TabId) -> bool {
        match tab {
            #[cfg(feature = "ai")]
            TabId::Designer => self.ui.designer.waiting_for_approval(),
            _ => false,
        }
    }

    fn show(&mut self, tab: TabId, ui: &mut egui::Ui) {
        if ui.rect_contains_pointer(ui.clip_rect()) && ui.input(|i| i.pointer.any_pressed()) {
            self.ui.select_editor(tab);
        }
        let need = min_width(tab);
        if need > 0.0 && ui.available_width() < need * 0.8 {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("This tool needs more room.").weak());
                // In the bottom dock already: only a wider window helps.
                if self.side != DockSide::Bottom && ui.small_button("Move it to the bottom dock").clicked() {
                    self.ui.requests.push(Request::Move(tab, DockSide::Bottom));
                }
            });
        }
        self.ui.tab_ui(tab, ui, self.cfg, self.input, self.actions, self.overview);
    }
}

impl Ui {
    pub fn new() -> Ui {
        Ui {
            menu_pinned: false,
            show_tape: false,
            show_keys: false,
            show_messages: false,
            show_about: false,
            show_cheats: false,
            show_netplay: false,
            show_stats: false,
            disks: disks::DiskWindows::default(),
            periph: periph::PeriphWindows::default(),
            cheats: cheats::CheatsState::default(),
            messages: Default::default(),
            scope: Default::default(),
            show_hardware: false,
            travel: travel::TravelUi::default(),
            crash: crash::CrashUi::default(),
            play_report: play_report::PlayReportUi::default(),
            study: study::StudyUi::default(),
            learn: learn::LearnUi::default(),
            three: three_ways::ThreeWaysUi::default(),
            settings: settings::SettingsUi::default(),
            playtest: playtest::PlaytestUi::default(),
            mem_budget: memmap::MemBudget::default(),
            debug: DebugTools::default(),
            assembler: assembler::Assembler::new(None, None),
            help: help::Help::default(),
            palette: palette::Palette::default(),
            #[cfg(feature = "library")]
            library: library::LibraryWindow::default(),
            studio: studio::GraphicsStudio::default(),
            model_preview: model_preview::ModelPreview::default(),
            music: music::MusicStudio::default(),
            asset_form: None,
            creative_tabs: Default::default(),
            monitor_detached: false,
            project: project::ProjectWindow::default(),
            #[cfg(feature = "ai")]
            designer: designer::DesignerPanel::default(),
            controls: controls::ControlsPanel::default(),
            start: false,
            confirm: None,
            machine: Default::default(),
            dock: dock::DockState::default(),
            requests: Vec::new(),
            return_to_play: false,
            central: None,
            picture: None,
            menu_visible: false,
            menu_rect: None,
            menu_until: 0.0,
            open_first_menu: false,
            menu_ids: Vec::new(),
            context_at: None,
            context_hint: false,
            mouse_blocked: false,
            busy: false,
            play_demo_pending: false,
            open_help_menu: false,
            absent: false,
            perf_ui: Default::default(),
            wav: Default::default(),
            perf_tel: (u64::MAX, None),
            focus: focus::KeyFocus::default(),
            swap: Default::default(),
        }
    }

    /// A message: a toast, kept in the Messages list. A raw OS error in an
    /// error's text is put in plain words (the raw text in its details).
    pub fn toast(&mut self, level: Level, text: impl Into<String>) {
        let text = text.into();
        let note = match text.find(" (os error") {
            Some(_) if level == Level::Error => {
                // "path: raw error" → "name: plain reason".
                let (head, raw) = text.rsplit_once(": ").unwrap_or(("", text.as_str()));
                let name = std::path::Path::new(head)
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| head.to_string());
                let what = if name.is_empty() { messages::plain(raw) } else { format!("{name}: {}", messages::plain(raw)) };
                messages::Note::error(what).details(text.clone())
            }
            _ => messages::Note::new(level, text),
        };
        self.messages.push(note);
    }

    /// A message with details or a button (see [`messages::Note`]).
    pub fn note(&mut self, note: messages::Note) {
        self.messages.push(note);
    }

    /// Next time the UI changes by itself (toast expiry).
    pub fn next_deadline(&self) -> Option<Instant> {
        self.messages.next_deadline()
    }

    /// Show a tab (opening it, unfolding its dock; play mode switches to
    /// the studio).
    pub fn open_tab(&mut self, tab: TabId) {
        self.select_editor(tab);
        self.requests.push(Request::Focus(tab));
    }

    fn select_editor(&mut self, tab: TabId) {
        self.help.browser.last_tab = Some(tab);
        self.music.select_editor(tab);
        self.studio.select_editor(tab);
    }

    pub fn music_file_opened(&mut self, path: std::path::PathBuf, bytes: Vec<u8>) {
        self.music.file_opened(path, bytes);
        if !self.music.open { self.open_tab(self.music.selected_view()); }
    }

    pub fn graphics_file_opened(&mut self, target: studio::OpenTarget, path: std::path::PathBuf, bytes: Vec<u8>, cfg: &mut Config) {
        self.studio.file_opened(target, path, bytes, cfg);
        if !self.studio.open { self.open_tab(self.studio.selected_view()); }
    }

    fn help_topic(&self, layout: &LayoutCfg) -> help::tasks::Task {
        if layout.mode == UiMode::Play { return help::tasks::PLAY; }
        match layout.workspace_tab().or(self.help.browser.last_tab.filter(|&t| layout.visible(t))) {
            Some(TabId::Music) => self.music.help_task(),
            Some(TabId::Studio) => self.studio.help_task(),
            Some(tab) => help::tasks::for_tab(tab),
            None => help::tasks::PROJECT,
        }
    }

    /// Run what the command palette picked.
    fn run_palette(&mut self, run: palette::Run, cfg: &mut Config, layout: &mut LayoutCfg, actions: &mut Vec<Action>) {
        use palette::Run;
        match run {
            Run::Release => {
                self.project.start_release(cfg);
                self.open_tab(TabId::Project);
            }
            Run::Animation => {
                self.studio.show_animation();
                self.open_tab(TabId::AssetEditor);
            }
            Run::Tab(t) => self.open_tab(t),
            Run::Key(c) => {
                if !self.shortcut(c, layout) {
                    actions.push(Action::Shortcut(c));
                }
            }
            Run::Act(a) => actions.push(a),
            Run::TaskHelp => self.help.browser.search(self.help_topic(layout)),
            Run::ContextHelp => self.help.browser.show_task(self.help_topic(layout)),
            Run::Tips => self.help.browser.show_tips(self.help_topic(layout)),
            Run::Help(p) => {
                self.help.page = p;
                self.open_tab(TabId::About);
            }
            Run::Mode(m) => self.requests.push(Request::Mode(m)),
            Run::ResetLayout => self.requests.push(Request::ResetLayout),
            Run::StartScreen => self.start = true,
            Run::PlayDemo => self.play_demo(cfg, actions),
            Run::TextSize(p) => cfg.ui.text_size = p,
            Run::NewProject => {
                self.project.start_new();
                self.open_tab(TabId::Project);
            }
            Run::SaveAll => {
                self.assembler.save_all();
            }
        }
    }

    /// The machine chip's popover: each setting Ferrite changed for this
    /// game, where it came from and an undo; the user's own non-default
    /// settings; "Reset to my defaults".
    /// What is set for this game and why (each with an undo), what
    /// detection found but left off, and the user's own settings: the top
    /// of the Hardware tab.
    fn scope_summary(&mut self, ui: &mut egui::Ui, cfg: &Config, st: &crate::emu::Status, actions: &mut Vec<Action>) {
        use crate::scope::Setting;
        if self.scope.changes.is_empty() {
            ui.label(RichText::new("Nothing is set for this game: these are your settings.").weak());
        } else {
            ui.label(RichText::new("Set for this game only (your settings are kept):").strong());
            for c in &self.scope.changes {
                ui.horizontal_wrapped(|ui| {
                    ui.label(format!("{} {}: {}", c.source.icon(), c.setting.label(), c.setting.get(cfg).text()));
                    if ui.small_button("Undo").on_hover_text(format!("Back to yours: {}", c.mine.text())).clicked() {
                        actions.push(Action::ScopeUndo(c.setting));
                    }
                });
                ui.indent(("scope-why", c.setting), |ui| {
                    ui.add(egui::Label::new(RichText::new(c.source.text()).small().weak()).wrap());
                });
            }
        }
        // What detection found for the game but left off.
        let a = self.machine.line.as_ref().filter(|(n, _)| self.scope.is_this_game(n)).map(|(_, a)| a);
        let off = |s: Setting| s.get(cfg) == crate::scope::Value::Bool(false);
        let found: Vec<_> = Setting::ALL
            .into_iter()
            .filter(|s| off(*s) && hardware::not_here(*s, st.model, cfg).is_none())
            .filter_map(|s| hardware::found(s, a).map(|(head, why)| (s, head, why)))
            .collect();
        if !found.is_empty() {
            ui.add_space(4.0);
            ui.label(RichText::new("Detection found, left off:").strong());
            for (s, head, why) in found {
                ui.horizontal_wrapped(|ui| {
                    ui.label(format!("✨ {}: {}", s.label(), head.to_lowercase())).on_hover_text(&why);
                    if let Some(p) = hardware::peripheral(s)
                        && ui.small_button("Turn on").on_hover_text(format!("For this game: {why}")).clicked()
                    {
                        actions.push(Action::TurnOnOption(p));
                    }
                });
            }
        }
        // The user's own settings that differ from Ferrite's.
        let mine = self.scope.defaults(cfg);
        let plain = Config::default();
        let yours: Vec<Setting> = Setting::ALL
            .into_iter()
            .filter(|s| *s != Setting::Model && s.get(&mine) != s.get(&plain) && self.scope.source_of(*s).is_none())
            .collect();
        if !yours.is_empty() {
            ui.add_space(4.0);
            ui.label(RichText::new("Your settings:").strong());
            for s in yours {
                ui.label(format!("{}: {}", s.label(), s.get(cfg).text()));
            }
        }
        ui.add_space(4.0);
        if ui
            .add_enabled(!self.scope.changes.is_empty(), egui::Button::new("Reset to my defaults"))
            .on_hover_text("Undo everything set for this game")
            .clicked()
        {
            actions.push(Action::ScopeReset);
        }
    }

    /// The Hardware tab: the machine, whose settings
    /// these are, what is set for this game and why, then the sections,
    /// the CPU speed and the machine for a tape.
    fn hardware_tab(&mut self, ui: &mut egui::Ui, cfg: &mut Config, st: &crate::emu::Status, actions: &mut Vec<Action>) {
        ui.horizontal(|ui| {
            ui.label(RichText::new(st.model.name()).strong().size(16.0));
            ui.menu_button("Change ⏷", |ui| {
                for m in zx::Model::ALL {
                    let current = st.model == m;
                    if ui.add(egui::Button::new(m.name()).selected(current)).clicked() {
                        if !current {
                            actions.push(Action::Model(m));
                        }
                        ui.close();
                    }
                }
            })
            .response
            .on_hover_text("Another machine (a power cycle; Machine menu)");
        });
        match self.scope.game.clone().filter(|_| self.scope.key.is_some()) {
            Some(g) => {
                ui.horizontal_wrapped(|ui| {
                    ui.label("Settings for:");
                    ui.radio_value(&mut self.scope.remember, true, "📌 this game").on_hover_text(format!(
                        "Your changes here are for {g} only and come back when you open it again; \
                         your defaults stay as they are"
                    ));
                    ui.radio_value(&mut self.scope.remember, false, "my defaults")
                        .on_hover_text("Your changes here are your settings for every game");
                });
                ui.label(RichText::new(format!("Game: {g}")).weak());
            }
            None => {
                ui.label(RichText::new("Settings for: my defaults (no game loaded)").weak());
            }
        }
        let chip = crate::scope::chip_text(st.model, cfg, st.light_gun.is_some());
        ui.label(RichText::new(format!("Now: {chip}")).strong());
        self.scope_summary(ui, cfg, st, actions);
        ui.separator();
        let found = self.machine.line.as_ref().filter(|(n, _)| self.scope.is_this_game(n)).map(|(_, a)| a);
        hardware::sections(ui, cfg, st, &self.scope, found, actions);
        ui.horizontal_wrapped(|ui| {
            ui.label("CPU speed:");
            egui::ComboBox::from_id_salt("hw-cpu-speed").selected_text(cfg.machine.cpu_speed.label()).show_ui(ui, |ui| {
                for c in crate::config::CpuSpeed::ALL {
                    ui.selectable_value(&mut cfg.machine.cpu_speed, c, c.label());
                }
            });
            ui.label(RichText::new(format!("now {}", mhz(st.cpu_mhz))).weak());
        });
        ui.label(
            RichText::new("Joysticks, the mouse and gamepad buttons: Help > This game's controls, and the Input menu.")
                .small()
                .weak(),
        );
        ui.separator();
        ui.label(RichText::new("When a tape needs another machine").strong().size(15.0));
        tape::machine_choice(ui, cfg);
    }

    /// A game with settings Ferrite set for it (`--open-window
    /// game-scope`, `game-scope-open` for the chip's popover): the
    /// library's AY, a detected TurboSound and joystick, the tape's
    /// machine; detection found a ULAplus palette it left off.
    pub fn demo_game_scope(&mut self, cfg: &mut Config, open: bool) {
        use crate::scope::{Setting as S, Source, Value as V};
        self.scope.next_game(cfg, "Neon Run.tzx", Some(crate::scope::file_key("Neon Run.tzx")));
        self.scope.set(cfg, S::AyOn48k, V::Bool(true), Source::Library);
        self.scope.set(cfg, S::KempstonMouse, V::Bool(true), Source::Library);
        let why = "the game wrote the second AY's volume in 212 frames of a test run".to_string();
        self.scope.set(cfg, S::TurboSound, V::Bool(true), Source::Detected(why));
        let pads = "the game read keys 6 to 0 (Sinclair 1) 3,000 times in a test run".to_string();
        self.scope.set(cfg, S::GamepadJoystick, V::Joystick(Joystick::Sinclair1), Source::Detected(pads));
        let mut a = zx::Assessment::new(zx::Model::Spectrum48k, 0.9);
        a.options.push(zx::OptionHint {
            option: zx::Peripheral::Ulaplus,
            confidence: 0.0,
            firm: false,
            evidence: vec![zx::OptionEvidence {
                kind: zx::OptionReason::PortsWeak,
                detail: "the game wrote the ULAplus palette (port $FF3B) 64 times in a test run".into(),
                weight: 0.0,
            }],
        });
        self.machine.line = Some(("Neon Run.tzx".into(), a));
        if open {
            self.open_tab(TabId::Hardware);
        }
    }

    /// Open a file in the graphics studio (the project's file tree).
    pub fn open_in_studio(&mut self, target: studio::OpenTarget, path: PathBuf, cfg: &mut Config) {
        match std::fs::read(&path) {
            Ok(bytes) => {
                self.studio.file_opened(target, path, bytes, cfg);
                self.open_tab(self.studio.selected_view());
            }
            Err(e) => self.note(messages::Note::failed("open", &path, e)),
        }
    }

    /// Show the graphics studio's sprite editor ("Edit sprites").
    pub fn show_sprite_editor(&mut self) {
        self.studio.show_sprites();
        self.open_tab(TabId::Sprites);
    }

    /// Show a tab, or close it when it is the one showing (F-keys).
    pub fn toggle_tab(&mut self, tab: TabId) {
        self.requests.push(Request::Toggle(tab));
    }

    pub fn toggle_mode(&mut self) {
        self.requests.push(Request::ToggleMode);
    }

    pub fn set_mode(&mut self, mode: UiMode) {
        self.requests.push(Request::Mode(mode));
    }

    /// Called after the machine accepts the file, including deferred Library
    /// loads and project runs. A screen import or disk insertion is not a
    /// request to type into the guest.
    pub fn media_loaded(&mut self, ctx: &egui::Context, kind: zx::LoadKind) {
        if matches!(kind, zx::LoadKind::Tape | zx::LoadKind::Snapshot) {
            self.focus.set(ctx, focus::Owner::Spectrum);
        }
        if std::mem::take(&mut self.return_to_play) {
            self.requests.push(Request::Mode(UiMode::Play));
        }
        if std::mem::take(&mut self.start) {
            log::info!("start screen closed: a game was loaded");
        }
    }

    /// The open flag behind each tab.
    pub fn tab_flag(&mut self, tab: TabId) -> &mut bool {
        if tab.is_creative_view() { return self.creative_tabs.entry(tab).or_default(); }
        match tab {
            TabId::Project => &mut self.project.open,
            TabId::Output => &mut self.project.output_open,
            #[cfg(feature = "library")]
            TabId::Library => &mut self.library.open,
            #[cfg(feature = "library")]
            TabId::Instructions => &mut self.library.text_open,
            #[cfg(feature = "ai")]
            TabId::Designer => &mut self.designer.open,
            TabId::Assembler => &mut self.assembler.open,
            TabId::Controls => &mut self.controls.open,
            TabId::Debugger => &mut self.debug.cpu_open,
            TabId::Memory => &mut self.debug.memory_open,
            TabId::Trace => &mut self.debug.trace_open,
            TabId::Profiler => &mut self.debug.profiler_open,
            TabId::Graphics => &mut self.debug.gfx_open,
            TabId::SoundChip => &mut self.debug.sound_open,
            TabId::Budget => &mut self.debug.budget_open,
            TabId::Source => &mut self.debug.source_open,
            TabId::Studio => &mut self.studio.open,
            TabId::Export => self.studio.export_open(),
            TabId::SpriteImport => self.studio.import_open(),
            TabId::Music => &mut self.music.open,
            TabId::Tape => &mut self.show_tape,
            TabId::Cheats => &mut self.show_cheats,
            TabId::Netplay => &mut self.show_netplay,
            TabId::Divmmc => &mut self.disks.divmmc_open,
            TabId::Beta => &mut self.disks.beta_open,
            TabId::If1 => &mut self.periph.if1_open,
            TabId::Printer => &mut self.periph.printer_open,
            TabId::Stats => &mut self.show_stats,
            TabId::Keys => &mut self.show_keys,
            TabId::Messages => &mut self.show_messages,
            TabId::About => &mut self.show_about,
            TabId::Hardware => &mut self.show_hardware,
            TabId::History => &mut self.travel.open,
            TabId::Learn => &mut self.learn.open,
            TabId::ThreeWays => &mut self.three.open,
            TabId::Settings => &mut self.settings.open,
            TabId::Playtest => &mut self.playtest.open,
            TabId::MemBudget => &mut self.mem_budget.open,
            #[allow(unreachable_patterns)]
            _ => {
                self.absent = false;
                &mut self.absent
            }
        }
    }

    /// At start: the tabs the saved layout has are open again (those that
    /// make no sense without their context, like an export, are dropped).
    pub fn restore_layout(&mut self, layout: &mut LayoutCfg) {
        // Keep the dock, order and selection from layouts saved with grouped tabs.
        for (group, first_view) in [(TabId::Music, TabId::Tracker), (TabId::Studio, TabId::ImageConverter)] {
            if let Some(side) = layout.side_of(group) {
                if layout.side_of(first_view).is_some() {
                    layout.remove(group);
                } else {
                    let dock = layout.dock_mut(side);
                    for tab in dock.tabs.iter_mut().chain(dock.active.iter_mut()) {
                        if *tab == group { *tab = first_view; }
                    }
                }
            }
        }
        layout.sanitize();
        if let Some(tab) = layout.workspace_tab() { *self.tab_flag(tab) = true; }
        for t in layout.tabs().collect::<Vec<_>>() {
            if t.available() && t.info().restore {
                *self.tab_flag(t) = true;
            } else {
                layout.remove(t);
            }
        }
    }

    /// What the emulation thread should publish for the tabs on screen.
    pub fn watch(&self, layout: &LayoutCfg) -> (bool, Option<DebugView>) {
        let shown = |t: DebugTab| {
            layout.visible(match t {
                DebugTab::Cpu => TabId::Debugger,
                DebugTab::Memory => TabId::Memory,
                DebugTab::Trace => TabId::Trace,
                DebugTab::Profiler => TabId::Profiler,
                DebugTab::Graphics => TabId::Graphics,
                DebugTab::Sound => TabId::SoundChip,
                DebugTab::Budget => TabId::Budget,
                DebugTab::Source => TabId::Source,
            })
        };
        // U5.0: Grab from the emulator reads the published memory.
        let grab = ((layout.visible(TabId::Studio) && self.studio.wants_memory()) || (layout.visible(TabId::AssetEditor) && self.studio.gfx.wants_memory())).then(DebugView::default);
        // S6: the Memory budget: the memory, and the writes since load.
        let budget = layout.visible(TabId::MemBudget) && self.mem_budget.open;
        let view = self.debug.view(shown).or(grab).map(|mut v| {
            v.access |= budget;
            v
        });
        (layout.visible(TabId::Tape), view.or(budget.then(|| DebugView { access: true, ..DebugView::default() })))
    }

    /// The performance view is on screen (the Statistics tab, its play-mode
    /// overlay, the frame timeline): the machine records frames.
    pub fn perf_watched(&self, cfg: &Config) -> bool {
        let layout = &cfg.ui.layout;
        layout.visible(TabId::Stats)
            || layout.visible(TabId::Budget)
            || (layout.mode == UiMode::Play && cfg.video.show_stats)
            // The status bar's budget chip, for a Kit game (U1-11).
            || (layout.mode == UiMode::Studio && cfg.ui.budget_chip && self.perf_tel.1.is_some())
    }

    /// The running program's Kit telemetry: from the symbols (the
    /// project's build, or a symbol file) and the build's debug info.
    pub fn perf_telemetry(&mut self) -> Option<crate::perf::Telemetry> {
        let generation = self.debug.symbols.generation();
        if self.perf_tel.0 != generation {
            let syms = &self.debug.symbols;
            let tel = crate::perf::Telemetry::resolve(&|n| syms.exact(n), self.project.debug_info());
            self.perf_tel = (generation, tel);
        }
        self.perf_tel.1.clone()
    }

    /// Help > Play Glimmerwood: the tape settings the demo needs go into
    /// the config (the app applies them before the action), then the app
    /// powers on the 128K and loads the tape.
    pub fn play_demo(&mut self, cfg: &mut Config, actions: &mut Vec<Action>) {
        crate::demo::tape_settings(cfg);
        actions.push(Action::PlayDemo);
    }

    /// Open a game project (its manifest or folder): the studio with the
    /// Project tab, and the project in the recent list.
    pub fn open_project(&mut self, path: &std::path::Path, cfg: &mut Config) -> Result<(), String> {
        let m = crate::cli::project_path(path).unwrap_or_else(|| path.to_path_buf());
        self.project.set_project(&m, cfg)?;
        let manifest = self.project.project.as_ref().map_or(m, |p| p.manifest_path());
        cfg.add_recent_project(&manifest);
        if std::mem::take(&mut self.start) {
            log::info!("start screen closed: a project was opened");
        }
        self.requests.push(Request::Focus(TabId::Project));
        self.requests.push(Request::Mode(UiMode::Studio));
        Ok(())
    }

    /// Requests and open flags into the layout.
    fn sync_tabs(&mut self, layout: &mut LayoutCfg) {
        // Play mode becomes the studio to show a tab. For the library (and
        // the player's tabs) loading a game goes back to playing; making
        // games stays in the studio.
        let enter_studio = |layout: &mut LayoutCfg, back: &mut bool, t: TabId| {
            if layout.mode == UiMode::Play {
                layout.mode = UiMode::Studio;
                *back =
                    matches!(t, TabId::Library | TabId::Controls | TabId::Tape | TabId::Cheats | TabId::Instructions);
            }
        };
        for r in std::mem::take(&mut self.requests) {
            let active = layout.workspace_tab();
            let next = match r {
                Request::Focus(t @ (TabId::Music | TabId::Studio)) => Some(t),
                Request::Toggle(t @ (TabId::Music | TabId::Studio)) if active != Some(t) || !layout.visible(t) => Some(t),
                _ => None,
            };
            if let Some(t) = active {
                let close = matches!(r, Request::Close(x) | Request::Toggle(x) if x == t);
                let leave = close || matches!(r, Request::Focus(_) | Request::Toggle(_) | Request::ResetLayout |
                    Request::Mode(UiMode::Studio)) || matches!(r, Request::Move(x, _) if x == t);
                if leave && next != Some(t) {
                    layout.graphics_workspace = false;
                    layout.music_workspace = false;
                    *self.tab_flag(t) = layout.side_of(t).is_some();
                    if t == TabId::Studio {
                        for child in [TabId::Export, TabId::SpriteImport] {
                            *self.tab_flag(child) = layout.side_of(child).is_some();
                        }
                    }
                    if close { continue; }
                }
            }
            if let Some(t) = next {
                enter_studio(layout, &mut self.return_to_play, t);
                layout.music_workspace = t == TabId::Music;
                layout.graphics_workspace = t == TabId::Studio;
                if t == TabId::Studio && active != Some(t) {
                    // Docked auxiliaries belong to the saved layout. A fresh import/export action
                    // in this workspace opens its own window; leaving restores the docked flags.
                    for child in [TabId::Export, TabId::SpriteImport] {
                        if layout.side_of(child).is_some() { *self.tab_flag(child) = false; }
                    }
                }
                *self.tab_flag(t) = true;
                self.start = false;
                continue;
            }
            match r {
                Request::Focus(t) | Request::Toggle(t) if !t.available() => {}
                Request::Toggle(t) if layout.visible(t) => *self.tab_flag(t) = false,
                Request::Focus(t) | Request::Toggle(t) => {
                    *self.tab_flag(t) = true;
                    if t.is_creative_view() { self.start = false; }
                    if layout.side_of(t).is_none() {
                        layout.place(t, self.dock.home(t), None);
                    }
                    layout.focus(t);
                    enter_studio(layout, &mut self.return_to_play, t);
                }
                Request::Close(t) => *self.tab_flag(t) = false,
                Request::Move(t, side) => {
                    layout.place(t, side, None);
                    layout.dock_mut(side).expanded = true;
                    self.dock.remember(t, side);
                }
                Request::Mode(m) => {
                    layout.mode = m;
                    self.return_to_play = false;
                }
                Request::ToggleMode => {
                    layout.mode = if layout.mode == UiMode::Play { UiMode::Studio } else { UiMode::Play };
                    self.return_to_play = false;
                }
                Request::ResetLayout => {
                    let mode = layout.mode;
                    let open: Vec<TabId> = layout.tabs().collect();
                    *layout = LayoutCfg { mode, ..LayoutCfg::default() };
                    layout.left.tabs.retain(|t| t.available());
                    layout.right.tabs.retain(|t| t.available());
                    layout.sanitize();
                    for t in layout.tabs().collect::<Vec<_>>() {
                        *self.tab_flag(t) = true;
                    }
                    for t in open {
                        if layout.side_of(t).is_none() {
                            let side = t.info().home;
                            let active = layout.dock(side).active;
                            layout.place(t, side, None);
                            layout.dock_mut(side).active = active.or(Some(t));
                        }
                    }
                    self.dock.reset();
                }
            }
        }
        for t in TabId::all() {
            if layout.workspace_tab() == Some(t)
                || (layout.graphics_workspace && matches!(t, TabId::Export | TabId::SpriteImport))
                || !t.available() {
                continue;
            }
            match (*self.tab_flag(t), layout.side_of(t)) {
                (true, None) => {
                    // Opened by the program (a breakpoint, a build, a .pok).
                    layout.place(t, self.dock.home(t), None);
                    layout.focus(t);
                    enter_studio(layout, &mut self.return_to_play, t);
                }
                (false, Some(side)) => {
                    self.dock.remember(t, side);
                    layout.remove(t);
                }
                _ => {}
            }
        }
    }

    /// Every frame, shown or not: workers' replies, live reload, polls.
    fn update(&mut self, ctx: &egui::Context, cfg: &mut Config, actions: &mut Vec<Action>) {
        #[cfg(feature = "library")]
        self.library.update(ctx, cfg, actions);
        self.studio.update(ctx);
        self.project.update(ctx, &mut self.debug.symbols, actions);
        if let Some((text, failed)) = self.project.reloaded.take() {
            self.toast(if failed { Level::Warning } else { Level::Info }, text);
        }
        self.project.release.poll();
        if let Some((text, failed)) = self.project.release.finished.take() {
            self.toast(if failed { Level::Warning } else { Level::Info }, text);
        }
        // The Editor (U7.0): its Build buttons and answers; a build asks to
        // save the Editor's changed project files first (or saves them, by
        // the setting).
        if let Some(run) = self.assembler.want_build.take() {
            self.project.request_build(run);
        }
        if self.project.pending_build().is_some() {
            // The language service builds too (its diagnostics, C and
            // BASIC T-states, U7.3b).
            self.assembler.lang_studio_build();
        }
        if self.project.pending_build().is_some() && !std::mem::take(&mut self.assembler.build_unchecked) {
            let dirty = self.assembler.dirty_under(self.project.dir().as_deref());
            if !dirty.is_empty() {
                if cfg.studio.save_before_build {
                    let _ = self.assembler.save_ids(&dirty);
                } else if let Some(run) = self.project.take_pending_build() {
                    self.assembler.ask_before_build(run, dirty);
                }
            }
        }
        self.assembler.project_dir = self.project.dir();
        if std::mem::take(&mut self.assembler.want_focus) {
            self.requests.push(Request::Focus(TabId::Assembler));
        }
        self.project.run_pending(cfg, &mut self.debug.symbols, actions);
        #[cfg(feature = "ai")]
        {
            let dir = self.project.dir();
            self.designer.update(ctx, cfg, dir);
        }
        let _ = cfg;
    }

    fn tab_ui(
        &mut self,
        tab: TabId,
        ui: &mut egui::Ui,
        cfg: &mut Config,
        input: &UiInput<'_>,
        actions: &mut Vec<Action>,
        overview: &str,
    ) {
        let st = input.status;
        if matches!(tab, TabId::AssetEditor | TabId::Tracker | TabId::PianoRoll | TabId::Cues | TabId::MusicExport) {
            self.asset_bar(ui, tab, actions);
        }
        let dbg = |s: &mut Self, t: DebugTab, ui: &mut egui::Ui, cfg: &mut Config, actions: &mut Vec<Action>| {
            let project = &s.project;
            // (The frame timeline's point opens its source line too.)
            let open = |a: u16| perf_lab::source_line(project, a);
            s.debug.tab_ui(t, ui, st, actions, &mut cfg.video.budget_overlay, &|a| project.source_of(a), &open)
        };
        match tab {
            TabId::Project => {
                self.project.wav = self.wav;
                self.project.files_mut().marks = self.assembler.file_marks();
                self.project.ui(ui, cfg, &mut self.debug.symbols, actions)
            }
            TabId::Output => actions.extend(self.project.output_ui(ui)),
            #[cfg(feature = "library")]
            TabId::Library => self.library.ui(ui, cfg, actions),
            #[cfg(feature = "library")]
            TabId::Instructions => self.library.text_ui(ui),
            #[cfg(feature = "ai")]
            TabId::Designer => {
                let dir = self.project.dir();
                self.designer.tool_has_keys = !self.focus.spectrum_has_keys();
                self.designer.ui(ui, cfg, dir);
                if std::mem::take(&mut self.designer.want_new_project) {
                    self.project.start_new();
                    self.requests.push(Request::Focus(TabId::Project));
                }
                if std::mem::take(&mut self.designer.want_open_project) {
                    actions.push(Action::ProjectOpen);
                }
                if let Some((path, text)) = self.designer.want_edit.take() {
                    self.assembler.edit_proposal(&path, &text);
                    self.requests.push(Request::Focus(TabId::Assembler));
                }
            }
            TabId::Assembler => {
                let dir = self.project.dir();
                self.assembler.gutter = debug::source::gutter(st, dir.as_deref(), self.assembler.path());
                self.assembler.project_dir = dir;
                self.assembler.set_lang_settings(cfg.studio.editor_tstates, cfg.studio.editor_auto_complete);
                self.assembler.set_lang_bytes(cfg.studio.editor_bytes);
                self.assembler.ui(ui, actions, &mut self.debug.symbols, st.paused);
                // (The toolbar's T-states toggle.)
                cfg.studio.editor_tstates = self.assembler.lang_tstates();
                cfg.studio.editor_bytes = self.assembler.lang_bytes();
                // S6: "What would moving this save?" from the Editor's menu.
                if let Some((path, word, line)) = self.assembler.want_move.take() {
                    self.mem_budget.request_move(&word, path.as_deref(), line);
                    self.requests.push(Request::Focus(TabId::MemBudget));
                }
                if let Some(p) = self.assembler.want_reveal.take() {
                    self.project.files_mut().reveal(&p);
                    self.requests.push(Request::Focus(TabId::Project));
                }
            }
            TabId::Controls => self.controls.ui(ui, cfg, st, actions, &mut self.scope),
            TabId::Debugger => dbg(self, DebugTab::Cpu, ui, cfg, actions),
            TabId::Memory => dbg(self, DebugTab::Memory, ui, cfg, actions),
            TabId::Trace => dbg(self, DebugTab::Trace, ui, cfg, actions),
            TabId::Profiler => dbg(self, DebugTab::Profiler, ui, cfg, actions),
            TabId::Graphics => dbg(self, DebugTab::Graphics, ui, cfg, actions),
            TabId::SoundChip => dbg(self, DebugTab::Sound, ui, cfg, actions),
            TabId::Budget => dbg(self, DebugTab::Budget, ui, cfg, actions),
            TabId::Source => {
                let dir = self.project.dir();
                self.debug.source.ui(ui, st, actions, dir)
            }
            t if t == TabId::Studio || TabId::GRAPHICS_VIEWS.contains(&t) => {
                // U5.0: the Animation editor's project, grab and live reload.
                let dir = self.project.dir();
                let project = &self.project;
                let env = gfx::Env { project: dir.as_deref(), snapshot: st.debug.as_ref(), live_reads: &|f| project.live_reads(f) };
                if t == TabId::Studio { self.studio.ui_with(ui, actions, &env); }
                else { self.studio.view_ui(t, ui, actions, &env); }
            }
            TabId::Export => self.studio.export_ui(ui, &mut self.assembler, actions),
            TabId::SpriteImport => self.studio.import_ui(ui, actions),
            TabId::Music => self.music.ui(ui, &mut self.assembler, actions),
            TabId::Composer => {
                #[cfg(feature = "ai")]
                let designer_key = self.designer.session_key(cfg.ai.backend);
                #[cfg(not(feature = "ai"))]
                let designer_key = None;
                self.music.inspector(ui, &mut music::ComposerEnv { ai: &mut cfg.ai, overview, designer_key });
            }
            TabId::SignalMonitors => self.music.signal_strip(ui),
            t if TabId::MUSIC_VIEWS.contains(&t) => self.music.docked(t, ui, &mut self.assembler, actions),
            TabId::Tape => {
                machine::line(ui, &self.machine, st, actions);
                tape::ui(ui, cfg, st, actions, self.wav)
            }
            TabId::Cheats => self.cheats.ui(ui, st, actions),
            TabId::Netplay => netplay::ui(ui, cfg, st, actions),
            TabId::Divmmc => self.disks.divmmc_ui(ui, cfg, st, actions),
            TabId::Beta => self.disks.beta_ui(ui, cfg, st, actions),
            TabId::If1 => self.periph.if1_ui(ui, cfg, st, actions),
            TabId::Printer => self.periph.printer_ui(ui, st, actions),
            TabId::Stats => {
                // (The lab: the build's tape for A/B, where reports go.)
                let project = &self.project;
                let build = || project.built_tape().map(|(n, d, _)| (n, d));
                let source = |pc: u16| perf_lab::source_line(project, pc);
                let data = |a: u16, n: u16| project.built().and_then(|b| crate::perf_lab::data_name(&b.project.build.debug, a, n));
                let env = perf_lab::LabEnv {
                    symbols: &self.debug.symbols,
                    build: &build,
                    report_dir: project
                        .dir()
                        .map(|d| d.join("perf-report"))
                        .or_else(|| crate::config::project_dirs().map(|d| d.data_dir().join("perf-reports"))),
                    title: project
                        .dir()
                        .and_then(|d| d.file_name().map(|n| n.to_string_lossy().to_string()))
                        .unwrap_or_else(|| "the running program".into()),
                    source: &source,
                    data: &data,
                };
                overlay::stats_ui(ui, input, &env, &mut self.perf_ui, actions)
            }
            TabId::Keys => overlay::keys_ui(ui),
            TabId::Messages => self.messages.ui(ui, actions),
            TabId::About => self.help.ui(ui, input),
            TabId::Hardware => self.hardware_tab(ui, cfg, st, actions),
            TabId::History => self.travel.tab_ui(ui, st, &self.debug.symbols, actions),
            TabId::Learn => self.learn.ui(ui, cfg, actions),
            TabId::ThreeWays => self.three.ui(ui),
            TabId::Settings => self.settings.ui(ui, cfg, &self.scope, actions),
            TabId::MemBudget => {
                self.mem_budget.update(self.project.built(), self.project.manifest(), self.project.dir(), st);
                self.mem_budget.ui(ui);
                match self.mem_budget.want.take() {
                    Some(memmap::Want::Source(path, line)) => {
                        if self.assembler.open_at(&path, line).is_ok() {
                            self.requests.push(Request::Focus(TabId::Assembler));
                        }
                    }
                    Some(memmap::Want::Memory(a)) => {
                        self.debug.show_memory(a);
                        self.requests.push(Request::Focus(TabId::Memory));
                    }
                    None => {}
                }
            }
            TabId::Playtest => {
                let game = self.project.dir().or_else(|| cfg.ui.recent_files.first().cloned());
                self.playtest.ui(ui, game, actions)
            }
            #[allow(unreachable_patterns)]
            _ => {}
        }
    }

    pub fn ai_capture_requested(&self) -> bool {
        #[cfg(feature = "ai")]
        if self.designer.capture_pending() { return true; }
        self.music.capture_pending()
    }

    pub fn ai_capture_ready(&mut self, image: Result<Vec<u8>, String>) {
        #[cfg(feature = "ai")]
        if self.designer.capture_pending() {
            if self.music.capture_pending() { self.music.capture_ready(image.clone()); }
            self.designer.capture_ready(image);
            return;
        }
        self.music.capture_ready(image);
    }

    fn studio_overview(&self, layout: &LayoutCfg, input: &UiInput<'_>) -> String {
        let project = self.project.manifest().map(|p| serde_json::json!({
            "name": p.name, "title": p.title, "target": format!("{:?}", p.model),
            "source": p.source, "languages": p.source_languages(),
            "kit": p.kit.as_ref().map(|k| serde_json::json!({"path": k.path, "modules": k.modules.as_deref().map_or_else(|| serde_json::json!("all"), |m| serde_json::json!(m))}))
        }));
        let workspace = layout.workspace_tab().filter(|_| layout.mode == UiMode::Studio);
        let monitor = |left| if self.monitor_detached { "separate window" } else if left { "left" } else { "right" };
        let graphics_view = TabId::GRAPHICS_VIEWS.into_iter().find(|&tab| layout.visible(tab));
        let visible = |dock: &crate::config::DockCfg| dock.active.filter(|_| dock.expanded);
        serde_json::json!({
            "application": "Ferrite Studio",
            "workspace": match workspace { Some(TabId::Music) => "Music Studio".to_owned(), Some(TabId::Studio) => "Graphics Studio".to_owned(), _ => format!("{:?}", layout.mode) },
            "studio_docks": if workspace.is_some() { None } else { Some([visible(&layout.left), visible(&layout.right), visible(&layout.bottom)]) },
            "emulated_machine": input.status.model.name(), "emulator_paused": input.status.paused,
            "emulated_frame": input.status.frame, "project": project,
            "graphics": if layout.visible(TabId::Studio) { Some(self.studio.ai_overview(self.studio.selected_view())) } else { graphics_view.map(|tab| self.studio.ai_overview(tab)) },
            "music_tabs": TabId::MUSIC_VIEWS.into_iter().filter(|&tab| layout.visible(tab)).map(|t| t.info().title).collect::<Vec<_>>(),
            "graphics_tabs": TabId::GRAPHICS_VIEWS.into_iter().filter(|&tab| layout.visible(tab)).map(|t| self.studio.ai_overview(t)).collect::<Vec<_>>(),
            "source_editor_visible": layout.visible(TabId::Assembler),
            "source_editor_file": self.assembler.path().and_then(|path| {
                self.project.dir().and_then(|dir| path.strip_prefix(dir).ok().map(|p| p.display().to_string()))
                    .or_else(|| path.file_name().map(|s| s.to_string_lossy().into_owned()))
            }),
            "music_view": if workspace == Some(TabId::Music) { Some(self.music.view_name()) } else { None },
            "music_monitor": (workspace == Some(TabId::Music)).then(|| monitor(layout.music_preview_left)),
            "music_desk_preferences": (workspace == Some(TabId::Music)).then(|| serde_json::json!({
                "keyboard": layout.music_keyboard, "signal_monitors": layout.music_signals, "co_composer": layout.music_composer,
            })),
            "graphics_monitor": (workspace == Some(TabId::Studio)).then(|| monitor(layout.graphics_preview_left))
        }).to_string()
    }

    pub fn draw(&mut self, root: &mut egui::Ui, cfg: &mut Config, input: &UiInput<'_>) -> Vec<Action> {
        let ctx = root.ctx().clone();
        let mut actions = Vec::new();
        // U1-12: the saved UI text size (egui's own Ctrl+=/- zoom is off:
        // in positional mode Ctrl is SYMBOL SHIFT).
        let zoom = cfg.ui.text_size as f32 / 100.0;
        if (ctx.zoom_factor() - zoom).abs() > 0.001 {
            ctx.set_zoom_factor(zoom);
        }
        self.messages.expire(ctx.input(|i| i.time));
        if std::mem::take(&mut self.play_demo_pending) {
            self.play_demo(cfg, &mut actions);
        }
        let window = root.available_rect_before_wrap();
        // The layout is worked on outside the settings for the frame (the
        // tabs get the rest of the settings), and put back at the end.
        let mut layout = std::mem::take(&mut cfg.ui.layout);
        #[cfg(feature = "ai")]
        if self.designer.open || self.designer.capture_pending() {
            self.designer.set_studio_context(self.studio_overview(&layout, input));
        }
        self.update(&ctx, cfg, &mut actions);
        // A build shows its output; a question from the AI designer shows
        // its tab (in the studio; play mode has the badge).
        if std::mem::take(&mut self.project.show_output) && layout.mode == UiMode::Studio {
            self.requests.push(Request::Focus(TabId::Output));
        }
        if let Some((title, controls)) = self.project.ran.take() {
            // (The hint starts with the tape's Loaded event.)
            self.controls.game = controls::Game::Manifest { title, controls };
        }
        #[cfg(feature = "ai")]
        if std::mem::take(&mut self.designer.approval_arrived) && layout.mode == UiMode::Studio {
            self.requests.push(Request::Focus(TabId::Designer));
        }
        #[cfg(feature = "ai")]
        let approval = self.designer.waiting_for_approval();
        #[cfg(not(feature = "ai"))]
        let approval = false;
        let previous_workspace = layout.workspace_tab().filter(|_| layout.mode == UiMode::Studio);
        self.swap_requests(&ctx, &mut layout);
        self.sync_tabs(&mut layout);
        self.music.update(&ctx, TabId::MUSIC_VIEWS.iter().any(|&t| layout.side_of(t).is_some()), layout.visible(TabId::Scopes));
        if layout.mode == UiMode::Studio && layout.workspace_tab().is_some_and(|w| Some(w) != previous_workspace) {
            self.focus.set(&ctx, focus::Owner::Tool);
        }
        self.dock.begin();
        let studio = layout.mode == UiMode::Studio;
        self.swap_lift(&ctx, &mut layout, input);
        self.focus.swapped |= studio && layout.workspace_tab().is_some();

        // The menu bar: always in the studio; in play mode (over the
        // picture) when the pointer is near the top edge, while it is over
        // the bar, while one of its menus is open (egui's memory: the state
        // of the last frame; this pass has not drawn them yet), and for a
        // grace period after, so a diagonal move to a menu keeps it.
        let now = ctx.input(|i| i.time);
        if self.open_first_menu && egui::Popup::is_any_open(&ctx) {
            // Alt again: close the menus.
            self.open_first_menu = false;
            egui::Popup::close_all(&ctx);
        }
        let pointer = ctx.input(|i| i.pointer.has_pointer()).then(|| ctx.pointer_latest_pos()).flatten();
        let near_top = pointer.is_some_and(|p| p.y < MENU_EDGE);
        let over_bar = pointer.is_some_and(|p| self.menu_rect.is_some_and(|r| r.contains(p)));
        let context_open = egui::Popup::is_id_open(&ctx, context_menu_id());
        let menu_open = self.menu_visible && egui::Popup::is_any_open(&ctx) && !context_open;
        let keep = near_top || over_bar || menu_open || self.open_first_menu;
        if keep {
            self.menu_until = now + MENU_GRACE;
        }
        let show_menu = studio || self.menu_pinned || keep || (self.menu_visible && now < self.menu_until);
        if show_menu && !keep && !studio && !self.menu_pinned {
            ctx.request_repaint_after(Duration::from_secs_f64((self.menu_until - now).max(0.0) + 0.01));
        }
        self.menu_visible = show_menu;
        self.menu_rect = None;
        if show_menu {
            let r = egui::Panel::top("menu").show(root, |ui| {
                egui::MenuBar::new().ui(ui, |ui| self.menus(ui, cfg, &mut layout, input, &mut actions, true));
            });
            self.menu_rect = Some(r.response.rect);
            self.menu_keys(&ctx);
        }

        let hint = self.controls.hint(input.status, cfg, ctx.input(|i| i.time));
        let mut workspace_tools = Vec::new();
        let mut band = None;
        let central = if studio {
            let mut click = None;
            egui::Panel::bottom("status").exact_size(status::HEIGHT).show(root, |ui| {
                let chip = crate::scope::chip_text(input.status.model, cfg, input.status.light_gun.is_some());
                let auto = !self.scope.changes.is_empty();
                // Hovering lists each item and why (§10.3 rule 7).
                let mut tip: Vec<String> = self
                    .scope
                    .changes
                    .iter()
                    .map(|c| format!("{} {}: {} ({})", c.source.icon(), c.setting.label(), c.setting.get(cfg).text(), c.source.text()))
                    .collect();
                tip.insert(
                    0,
                    if auto {
                        format!("{}, set for this game:", input.status.model.name())
                    } else {
                        format!("{}: your settings", input.status.model.name())
                    },
                );
                tip.push("Click: the Hardware tab (why, undo, and the rest)".into());
                let tip = tip.join("\n");
                let turbo_warning = crate::turbo_warning::warning(
                    input.status.cpu_multiplier,
                    crate::turbo_warning::beam_racing(&self.debug.symbols, self.project.beam_racing()),
                );
                click = status::bar(
                    ui,
                    input.status,
                    input.file_name,
                    approval,
                    hint.as_ref(),
                    self.messages.counter(),
                    (&chip, auto, &tip),
                    self.focus.spectrum_has_keys(),
                    cfg.ui.budget_chip,
                    turbo_warning.as_deref(),
                );
            });
            match click {
                Some(status::Click::Approval) => self.requests.push(Request::Focus(TabId::Designer)),
                Some(status::Click::PlayMode) => self.requests.push(Request::Mode(UiMode::Play)),
                Some(status::Click::Tape) => self.requests.push(Request::Focus(TabId::Tape)),
                Some(status::Click::Controls) => self.requests.push(Request::Focus(TabId::Controls)),
            Some(status::Click::Messages) => self.requests.push(Request::Focus(TabId::Messages)),
                Some(status::Click::Machine) => self.requests.push(Request::Focus(TabId::Hardware)),
                Some(status::Click::Budget) => self.requests.push(Request::Focus(TabId::Budget)),
                None => {}
            }
            if layout.music_workspace {
                let overview = self.studio_overview(&layout, input);
                #[cfg(feature = "ai")]
                let designer_key = self.designer.session_key(cfg.ai.backend);
                #[cfg(not(feature = "ai"))]
                let designer_key = None;
                let env = music::ComposerEnv { ai: &mut cfg.ai, overview: &overview, designer_key };
                let (preview, editor, back) = self.music.workspace(root, &mut layout, &mut self.assembler, &mut actions, env, self.monitor_detached, &mut self.help.browser);
                workspace_tools.push(editor);
                if back { self.requests.push(Request::Close(TabId::Music)); }
                preview
            } else if layout.graphics_workspace {
                let dir = self.project.dir();
                let env = gfx::Env { project: dir.as_deref(), snapshot: input.status.debug.as_ref(),
                    live_reads: &|f| self.project.live_reads(f) };
                let (preview, back) = self.studio.workspace(root, &mut layout, self.monitor_detached,
                    &mut self.assembler, &mut actions, &env, &mut workspace_tools, &mut self.help.browser);
                if back { self.requests.push(Request::Close(TabId::Studio)); }
                preview
            } else {
                // The docks: the sides first (full height), then the bottom
                // (under the picture only).
                let overview = if layout.visible(TabId::Composer) { self.studio_overview(&layout, input) } else { String::new() };
                let mut dock = std::mem::take(&mut self.dock);
                for side in [DockSide::Left, DockSide::Right, DockSide::Bottom] {
                    let mut tabs = TabCtx { ui: self, cfg, input, actions: &mut actions, side, overview: &overview };
                    let ev = dock.show(root, window, &mut layout, side, &mut tabs);
                    if let Some(t) = ev.selected { self.select_editor(t); }
                    if let Some(t) = ev.help { self.help.browser.show_task(help::tasks::for_tab(t)); }
                    for t in ev.closed {
                        *self.tab_flag(t) = false;
                        dock.remember(t, side);
                        layout.remove(t);
                    }
                }
                let central = root.available_rect_before_wrap();
                dock.finish(&ctx, &mut layout, central);
                self.dock = dock;
                // U1.3: the Editor in the centre, the picture in the left dock.
                band = self.swap_frame(root, cfg, &mut layout, input, central, &mut actions);
                // The picture folded: its strip says so and unfolds it.
                if layout.picture_folded && layout.bottom.expanded && !layout.bottom.tabs.is_empty() {
                    egui::Area::new(egui::Id::unique("picture-folded"))
                        .order(egui::Order::Middle)
                        .fixed_pos(central.min + egui::vec2(6.0, 4.0))
                        .show(&ctx, |ui| {
                            if ui
                                .button(format!("{} Show the Spectrum picture", dock::FULL_HEIGHT_OFF))
                                .on_hover_text("The bottom dock goes back to its own height")
                                .clicked()
                            {
                                layout.picture_folded = false;
                            }
                        });
                }
                central
            }
        } else {
            window
        };
        // (The picture's area: the centre, or the swap's band.)
        let area = band.unwrap_or(central);
        self.central = Some(area);
        let ppp = ctx.pixels_per_point();
        let picture = crate::video::letterbox_in(PxRect::from_points(area, ppp), input.display).to_points(ppp);
        self.picture = Some(picture);

        let paused = input.status.paused || input.status.debug_stopped;
        if !self.start && (!studio || paused) && !self.monitor_detached && area.is_positive() {
            self.picture_menu(&ctx, cfg, &mut layout, input, if studio { picture } else { central }, &mut actions);
        }

        if self.start {
            let hardware = crate::scope::chip_text(input.status.model, cfg, input.status.light_gun.is_some());
            let out = start::show(&ctx, central, cfg, &hardware, &mut actions);
            if out.dismiss {
                log::info!("start screen closed by its own choice or a click beside it");
                self.start = false;
            }
            // U3: a template, a lesson.
            if let Some(t) = out.template {
                self.project.start_new_with(t);
                self.requests.push(Request::Focus(TabId::Project));
            }
            if let Some(l) = out.lesson {
                self.learn.select(l);
                self.requests.push(Request::Focus(TabId::Learn));
            }
            if out.focus == Some(TabId::About) {
                self.help.page = help::Page::WhatsNew;
            }
            if let Some(t) = out.focus {
                self.requests.push(Request::Focus(t));
            }
            if out.new_project {
                self.project.start_new();
                self.requests.push(Request::Focus(TabId::Project));
            }
            if out.demo {
                self.play_demo(cfg, &mut actions);
            }
        }

        // Light gun: a crosshair over the picture.
        if input.status.light_gun.is_some()
            && ctx.pointer_latest_pos().is_some_and(|p| picture.contains(p))
            && !ctx.is_pointer_over_egui()
        {
            ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
        }
        if self.perf_ui.races_overlay
            && let Some(p) = &input.status.perf
        {
            overlay::races_overlay(&ctx, &p.races, picture, input.display.crop);
        }
        if cfg.video.budget_overlay
            && let Some(u) = &input.status.usage
        {
            let [_, cy, _, ch] = input.display.crop;
            debug::budget::overlay_bar(&ctx, u, picture, cy, ch);
        }
        // Time travel: the timeline on the picture's bottom edge (S4).
        if !self.start {
            self.travel.timeline(&ctx, picture, studio, input.status, &mut actions);
            // S8: a crash the detector saw, and why; the play report.
            self.crash.draw(&ctx, picture, input.status, self.project.dir(), &mut actions);
            self.play_report.draw(&ctx, self.project.dir());
            // S7: the Study panel (and Alt+M's marks).
            self.study.draw(&ctx, input.status, &mut actions);
        }
        if !studio {
            if cfg.video.show_stats {
                overlay::stats(&ctx, input, central);
            }
            if overlay::status_badges(&ctx, input.status, central, approval) {
                self.requests.push(Request::Focus(TabId::Designer));
            }
            if let Some((text, alpha)) = &hint
                && !self.start
            {
                controls::hint_overlay(&ctx, picture, text, *alpha);
            }
        }
        self.model_preview.show(&ctx);
        let help_rect = self.help.browser.draw(&ctx);
        if self.messages.draw_toasts(&ctx, central, &mut actions) {
            self.requests.push(Request::Focus(TabId::Messages));
        }
        self.confirm_modal(&ctx, &mut actions);
        self.project.close_dialog(&ctx, &mut actions);
        self.asset_actions(&ctx, &mut actions);
        machine::question(&ctx, &mut self.machine, &mut actions);
        if self.palette.open {
            let entries = palette::entries(&zx::Model::ALL, self.wav, self.project.project.is_some());
            if let Some(run) = self.palette.ui(&ctx, &entries) {
                self.run_palette(run, cfg, &mut layout, &mut actions);
            }
            if !self.palette.open && self.palette.spectrum_had_keys {
                // The keys go back where they were.
                self.focus.set(&ctx, focus::Owner::Spectrum);
            }
        }

        // The keyboard: clicks in the docks or on the picture, Esc, focused
        // widgets and modal dialogs.
        let mut docks = if !workspace_tools.is_empty() { workspace_tools }
            else if studio { self.dock.rects().iter().map(|(_, r)| *r).collect() }
            else { Vec::new() };
        docks.extend(help_rect);
        let mut keys_area = central;
        self.swap_focus_areas(&mut docks, &mut keys_area);
        // The Editor's questions (closing a changed tab, saving before a
        // build), over everything.
        self.assembler.modals(&ctx, &mut cfg.studio.save_before_build);
        self.focus.editor_keys = studio && layout.visible(TabId::Assembler);
        let modal = (self.help.browser.open && !studio) || self.confirm.is_some() || self.project.confirming_close()
            || self.machine.question.as_ref().is_some_and(|q| q.blocking)
            || self.palette.open
            || self.assembler.modal_open();
        self.focus.after_frame(&ctx, &docks, keys_area, studio, modal);
        self.swap_end(&ctx, cfg, input, &mut actions);

        cfg.ui.layout = layout;
        if !self.requests.is_empty() {
            ctx.request_repaint();
        }
        // The game gets no mouse input while a menu is up or the pointer is
        // on the bar (the click that picks an item or closes a menu
        // included: the app checks this before passing a click on).
        let popup = ctx.any_popup_open() || egui::Popup::is_any_open(&ctx);
        let on_bar = self.menu_rect.zip(ctx.pointer_latest_pos()).is_some_and(|(r, p)| r.contains(p));
        self.mouse_blocked = popup || self.project.confirming_close() || (!studio && on_bar);
        self.busy = show_menu && (ctx.is_pointer_over_egui() || popup)
            || ctx.egui_wants_pointer_input()
            || ctx.is_pointer_over_egui()
            || self.mouse_blocked;
        actions
    }

    /// The unsaved-media question: centred over everything.
    fn confirm_modal(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        let Some(c) = &self.confirm else { return };
        let mut answer = None;
        egui::Modal::new(egui::Id::unique("ferrite-confirm")).show(ctx, |ui| {
            ui.set_max_width(460.0);
            ui.label(RichText::new("Unsaved changes").heading().strong());
            ui.add_space(4.0);
            ui.label(format!("Before {}: these were written to and are not saved.", c.what));
            for item in &c.items {
                ui.label(RichText::new(format!("•  {item}")).strong());
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button(RichText::new("Save…").strong()).clicked() {
                    answer = Some(ConfirmAnswer::SaveAll);
                }
                if ui.button("Don't save").clicked() {
                    answer = Some(ConfirmAnswer::Discard);
                }
                if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    answer = Some(ConfirmAnswer::Cancel);
                }
            });
        });
        if let Some(a) = answer {
            self.confirm = None;
            actions.push(Action::Confirm(a));
        }
    }

    /// File > Export: tapes as audio for a real Spectrum's EAR socket.
    fn export_menu(&mut self, ui: &mut egui::Ui, tape_inserted: bool, actions: &mut Vec<Action>) {
        let project = self.project.project.is_some();
        for (on, project, label, hover) in [
            (tape_inserted, false, "Tape as audio (WAV)…", "The inserted tape as a sound file to play into a real Spectrum's EAR socket"),
            (project, true, "Project's tape as audio (WAV)…", "Build the game project and write its tape as a sound file"),
        ] {
            if ui.add_enabled(on, egui::Button::new(label)).on_hover_text(hover).clicked() {
                actions.push(Action::ExportWav { project, options: self.wav });
                ui.close();
            }
        }
        ui.separator();
        ui.horizontal(|ui| {
            for r in crate::tape_export::RATES {
                ui.selectable_value(&mut self.wav.rate, r, format!("{:.1} kHz", r as f32 / 1000.0));
            }
        });
        ui.horizontal(|ui| {
            for b in crate::tape_export::BITS {
                ui.selectable_value(&mut self.wav.bits, b, format!("{b}-bit"));
            }
        });
    }

    fn menus(
        &mut self,
        ui: &mut egui::Ui,
        cfg: &mut Config,
        layout: &mut LayoutCfg,
        input: &UiInput<'_>,
        actions: &mut Vec<Action>,
        bar: bool,
    ) {
        let st = input.status;
        let mut ids = Vec::new();
        let file = ui.menu_button("File", |ui| {
            if item(ui, "Open…", &keys::hint(Key::Open)) {
                actions.push(Action::Open);
            }
            // U3 (F15): every setting in one searchable tab.
            if ui.button("Settings").clicked() {
                self.settings.focus_search = true;
                self.open_tab(TabId::Settings);
                ui.close();
            }
            #[cfg(feature = "library")]
            if item(ui, "Game library", &keys::hint(Key::Library)) {
                self.open_tab(TabId::Library);
            }
            ui.menu_button("Recent files", |ui| {
                if cfg.ui.recent_files.is_empty() {
                    ui.label(RichText::new("(none)").weak());
                }
                for p in cfg.ui.recent_files.clone() {
                    let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    if ui.button(name).on_hover_text(p.display().to_string()).clicked() {
                        actions.push(Action::OpenRecent(p.clone()));
                        ui.close();
                    }
                }
                if !cfg.ui.recent_files.is_empty() {
                    ui.separator();
                    if ui.button("Clear list").clicked() {
                        actions.push(Action::ClearRecent);
                        ui.close();
                    }
                }
            });
            ui.separator();
            if item(ui, "New project…", "") {
                self.project.start_new();
                self.open_tab(TabId::Project);
            }
            if item(ui, "Open project…", "") {
                actions.push(Action::ProjectOpen);
            }
            if ui
                .add_enabled(self.project.project.is_some(), egui::Button::new("Close project"))
                .on_disabled_hover_text("No project is open")
                .clicked()
            {
                actions.push(Action::ProjectClose);
                ui.close();
            }
            // The Editor's tabs (U7.0).
            if ui
                .add_enabled(self.assembler.any_dirty(), egui::Button::new("Save all"))
                .on_hover_text("Save every Editor tab with unsaved changes")
                .clicked()
            {
                self.assembler.save_all();
                ui.close();
            }
            ui.menu_button("Recent projects", |ui| {
                if cfg.ui.recent_projects.is_empty() {
                    ui.label(RichText::new("(none)").weak());
                }
                for p in cfg.ui.recent_projects.clone() {
                    let dir = p.parent().unwrap_or(&p);
                    let name = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    if ui.button(name).on_hover_text(p.display().to_string()).clicked() {
                        actions.push(Action::ProjectOpenPath(p.clone()));
                        ui.close();
                    }
                }
            });
            ui.separator();
            if item(ui, "Save snapshot…", &keys::hint(Key::SaveSnapshot)) {
                actions.push(Action::SaveSnapshot);
            }
            let slot = cfg.ui.quick_slot;
            if item(ui, &format!("Quick save (slot {slot})"), &keys::hint(Key::QuickSave)) {
                actions.push(Action::QuickSave);
            }
            if ui
                .add_enabled(
                    st.rzx.is_none(),
                    egui::Button::new(format!("Quick load (slot {slot})")).shortcut_text(keys::hint(Key::QuickLoad)),
                )
                .clicked()
            {
                actions.push(Action::QuickLoad);
                ui.close();
            }
            ui.horizontal(|ui| {
                ui.label("Slot:");
                for s in 1..=crate::config::QUICK_SLOTS {
                    ui.selectable_value(&mut cfg.ui.quick_slot, s, s.to_string());
                }
            });
            ui.separator();
            let rec = st.recorded_tape_bytes;
            let label =
                if rec > 0 { format!("Save recorded tape… ({rec} bytes)") } else { "Save recorded tape…".into() };
            if ui.add_enabled(rec > 0, egui::Button::new(label)).clicked() {
                actions.push(Action::SaveRecordedTape);
                ui.close();
            }
            if rec > 0 && ui.button("Discard recorded tape").clicked() {
                actions.push(Action::ClearRecordedTape);
                ui.close();
            }
            ui.separator();
            match st.rzx {
                Some(r) if r.recording => {
                    if item(ui, "Stop recording and save (RZX)…", "") {
                        actions.push(Action::RzxSave);
                    }
                    if item(ui, "Abandon recording", "") {
                        actions.push(Action::RzxStop);
                    }
                }
                Some(_) => {
                    ui.add_enabled(false, egui::Button::new("Record input (RZX)"))
                        .on_disabled_hover_text("An RZX is playing: stop it first (Machine menu)");
                }
                None => {
                    if item(ui, "Record input (RZX)", "") {
                        actions.push(Action::RzxRecord);
                    }
                }
            }
            // Time travel: the session as a replay file (S4).
            ui.separator();
            let history = st.travel.as_ref().is_some_and(|t| t.on && t.history.recording);
            if ui
                .add_enabled(history, egui::Button::new("Save replay…"))
                .on_disabled_hover_text("Needs Rewind on (Machine menu): the session history is what is saved")
                .clicked()
            {
                actions.push(Action::Travel(travel::TravelAct::SaveReplay));
                ui.close();
            }
            if item(ui, "Open replay…", "") {
                actions.push(Action::Travel(travel::TravelAct::OpenReplay));
            }
            if ui.add_enabled(history, egui::Button::new("Export session as RZX…")).clicked() {
                actions.push(Action::Travel(travel::TravelAct::ExportRzx));
                ui.close();
            }
            ui.separator();
            if item(ui, "Screenshot", &keys::hint(Key::Screenshot)) {
                actions.push(Action::Screenshot);
            }
            if item(ui, "Save screen as .scr…", "") {
                actions.push(Action::SaveScreen);
            }
            ui.menu_button("Export", |ui| self.export_menu(ui, st.tape_inserted, actions));
            ui.separator();
            #[cfg(target_os = "linux")]
            if ui.button("Install desktop launcher").on_hover_text("Add this copy of Ferrite Studio to your applications menu").clicked() {
                actions.push(Action::InstallDesktopLauncher);
                ui.close();
            }
            if item(ui, "Quit", &keys::hint(Key::Quit)) {
                actions.push(Action::Quit);
            }
        });

        ids.push(popup_of(&ui.menu_button("View", |ui| self.view_menu(ui, cfg, layout, actions)).response));

        ids.push(popup_of(&ui.menu_button("Machine", |ui| {
            for m in zx::Model::ALL {
                let current = st.model == m;
                if ui.add(egui::Button::new(m.name()).selected(current)).clicked() {
                    if !current {
                        actions.push(Action::Model(m));
                    }
                    ui.close();
                }
            }
            ui.separator();
            if item(ui, "Reset", &keys::hint(Key::Reset)) {
                actions.push(Action::Reset { hard: false });
            }
            if item(ui, "Hard reset (power cycle)", &keys::hint(Key::HardReset)) {
                actions.push(Action::Reset { hard: true });
            }
            if st.tape_inserted && !st.model.is_48k_class() {
                for mode in [zx::Tape128Mode::Basic128, zx::Tape128Mode::Usr0, zx::Tape128Mode::Basic48] {
                    if st.tape_start.is_some_and(|s| s.mode == mode) {
                        continue;
                    }
                    let label = match mode {
                        zx::Tape128Mode::Usr0 => "Reload in USR 0 mode",
                        zx::Tape128Mode::Basic48 => "Reload in 48 BASIC",
                        _ => "Reload in 128 BASIC",
                    };
                    let hint = match mode {
                        zx::Tape128Mode::Usr0 => "Reset and load the tape again from 48 BASIC entered with USR 0 \
                                                  (for 48K games that crash in 128 BASIC; paging and the AY still work)",
                        zx::Tape128Mode::Basic48 => "Load in 48 BASIC with memory paging locked until reset",
                        _ => "Reset and load the tape again with the 128K menu's tape loader",
                    };
                    if ui.button(label).on_hover_text(hint).clicked() {
                        actions.push(Action::RestartTape(mode));
                        ui.close();
                    }
                }
            }
            if st.tape_inserted
                && ui
                    .button("Detect machine for this tape")
                    .on_hover_text("Which machine the tape in the deck is best on, how sure, and why (Tape tab)")
                    .clicked()
            {
                actions.push(Action::DetectMachine);
                ui.close();
            }
            if ui.button("NMI").clicked() {
                actions.push(Action::Nmi);
                ui.close();
            }
            if st.rzx.is_some_and(|r| r.playing) && ui.button("Stop RZX playback (take control)").clicked() {
                actions.push(Action::RzxStop);
                ui.close();
            }
            ui.separator();
            if ui.add(egui::Button::new("Pause").selected(st.paused).shortcut_text(keys::hint(Key::Pause))).clicked() {
                actions.push(Action::TogglePause);
                ui.close();
            }
            ui.checkbox(&mut cfg.ui.pause_on_focus_loss, "Pause in the background");
            ui.menu_button("Speed", |ui| {
                for s in Speed::ALL {
                    if ui.add(egui::Button::new(s.label()).selected(st.speed == s)).clicked() {
                        actions.push(Action::Speed(s));
                        ui.close();
                    }
                }
                ui.separator();
                if ui
                    .add(egui::Button::new("Fast-forward").selected(st.fast_forward).shortcut_text(keys::hint(Key::FastForwardToggle)))
                    .clicked()
                {
                    actions.push(Action::ToggleFastForward);
                    ui.close();
                }
                ui.menu_button("Fast-forward speed", |ui| {
                    for s in Speed::ALL {
                        ui.radio_value(&mut cfg.speed.fast_forward, s, s.label());
                    }
                });
                ui.label("Sound while faster than 100%:");
                ui.radio_value(&mut cfg.speed.fast_audio, FastAudio::Mute, "Muted");
                ui.radio_value(&mut cfg.speed.fast_audio, FastAudio::Skip, "Fragments (normal pitch)");
            });
            ui.menu_button("CPU speed", |ui| {
                for c in CpuSpeed::ALL {
                    ui.radio_value(&mut cfg.machine.cpu_speed, c, c.label());
                }
                ui.label(
                    RichText::new(format!(
                        "Now {} ({}){}",
                        mhz(st.cpu_mhz),
                        fmt::times(u64::from(st.cpu_multiplier)),
                        if st.rzx.is_some() { ", ×1 during RZX" } else { "" }
                    ))
                    .weak(),
                );
                ui.label(RichText::new("Shift+F9 toggles turbo. Picture, sound and interrupts stay at 50 Hz.").weak());
                ui.separator();
                engine_menu(ui, cfg, st);
            });
            #[cfg(feature = "llvm")]
            {
                let busy = st.net.is_some() || st.rzx.is_some();
                ui.add_enabled(!busy, egui::Checkbox::new(&mut cfg.machine.native_basic, "Run BASIC natively (LLVM)"))
                    .on_hover_text(
                        "RUN in 48K BASIC compiles the program to native code and runs it on the Spectrum's \
                         screen (BREAK works). Programs the compiler does not take run on the ROM as usual. \
                         Not during netplay or RZX.",
                    );
                ui.add_enabled(
                    cfg.machine.native_basic && !busy,
                    egui::Checkbox::new(&mut cfg.machine.exact_arithmetic, "Exact ROM arithmetic"),
                )
                .on_hover_text("The ROM's 5-byte floating point: bit-identical results, slower than f64");
            }
            settings_menu_button(ui, "Rewind", |ui| {
                ui.checkbox(&mut cfg.speed.rewind, "Keep rewind history (hold F8)");
                if !st.rewind_available && cfg.speed.rewind {
                    ui.label(RichText::new("Not available: the machine cannot save its state yet").weak());
                } else {
                    ui.label(format!("History: {}, {}", fmt::duration(f64::from(st.rewind_seconds)), fmt::megabytes(f64::from(st.rewind_mb))));
                }
                ui.add(egui::Slider::new(&mut cfg.speed.rewind_seconds, 5..=120).text("seconds"));
                ui.add(egui::Slider::new(&mut cfg.speed.rewind_memory_mb, 32..=2048).text("MB at most"));
                ui.add(egui::Slider::new(&mut cfg.speed.rewind_speed, 1..=4).prefix("×").text("rewind speed"));
            });
            ui.menu_button("Run-ahead", |ui| {
                ui.label(RichText::new("Shows the future to hide a game's own input lag").weak());
                for n in 0..=3u32 {
                    let label =
                        if n == 0 { "Off".to_string() } else { format!("{n} frame{}", if n == 1 { "" } else { "s" }) };
                    ui.radio_value(&mut cfg.speed.run_ahead, n, label);
                }
                if cfg.speed.run_ahead > 0 {
                    let note = if st.runahead_active {
                        format!("Active: +{:.2} ms CPU per frame", st.runahead_ms)
                    } else if st.rzx.is_some() {
                        "Off during RZX".to_string()
                    } else {
                        "Inactive (debugger open, faster than 100 %, or too slow)".to_string()
                    };
                    ui.label(RichText::new(note).weak());
                }
            });
            ui.separator();
            ui.menu_button("Hardware", |ui| {
                let found = self.machine.line.as_ref().filter(|(n, _)| self.scope.is_this_game(n)).map(|(_, a)| a);
                hardware::menu(ui, cfg, st, &self.scope, found, actions);
            });
        }).response));

        ids.push(popup_of(&ui.menu_button("Tape", |ui| {
            if item(ui, "Tape", &keys::hint(Key::TapeTab)) {
                self.open_tab(TabId::Tape);
            }
            let playing = st.tape_playing;
            if item(ui, if playing { "Stop" } else { "Play" }, &keys::hint(Key::TapePlay)) {
                actions.push(Action::Tape(if playing { TapeCmd::Stop } else { TapeCmd::Play }));
            }
            if ui.button("Rewind tape").clicked() {
                actions.push(Action::Tape(TapeCmd::Rewind));
                ui.close();
            }
            if ui.button("Eject").clicked() {
                actions.push(Action::Tape(TapeCmd::Eject));
                ui.close();
            }
            ui.separator();
            tape::options(ui, cfg);
        }).response));

        if let Some(disks) = &st.disks {
            ids.push(popup_of(&ui.menu_button("Disk", |ui| {
                for (d, drive) in disks.iter().enumerate() {
                    let name = crate::emu::drive_name(d);
                    let label = match (&drive.name, drive.inserted) {
                        (Some(n), true) => format!("{name} {n}{}", if drive.modified { " (modified)" } else { "" }),
                        (None, true) => format!("{name} (untitled){}", if drive.modified { " (modified)" } else { "" }),
                        _ => format!("{name} empty"),
                    };
                    ui.label(RichText::new(label).strong());
                    ui.horizontal(|ui| {
                        if ui.button("Insert…").clicked() {
                            actions.push(Action::DiskInsert(d));
                            ui.close();
                        }
                        if ui.button("Blank").clicked() {
                            actions.push(Action::DiskInsertBlank(d));
                            ui.close();
                        }
                        if ui.add_enabled(drive.inserted, egui::Button::new("Save…")).clicked() {
                            actions.push(Action::DiskSave(d));
                            ui.close();
                        }
                        if ui.add_enabled(drive.inserted, egui::Button::new("Eject")).clicked() {
                            actions.push(Action::DiskEject(d));
                            ui.close();
                        }
                    });
                    let mut wp = drive.write_protected;
                    if ui.add_enabled(drive.inserted, egui::Checkbox::new(&mut wp, "Write protected")).changed() {
                        actions.push(Action::DiskWriteProtect(d, wp));
                    }
                    if d == 0 {
                        ui.separator();
                    }
                }
            }).response));
        }

        ids.push(popup_of(&ui.menu_button("Video", |ui| {
            ui.label(RichText::new("Filter").strong());
            for f in Filter::ALL {
                ui.radio_value(&mut cfg.video.filter, f, f.label());
            }
            ui.checkbox(&mut cfg.video.mono, "Black and white TV")
                .on_hover_text("The picture as a black-and-white set showed it: brightness only, with any filter");
            display::settings_menu(ui, &mut cfg.video);
            display::look_menu(ui, &mut cfg.video);
            ui.separator();
            ui.checkbox(&mut cfg.video.integer_scaling, "Integer scaling");
            ui.label(RichText::new("Pixel aspect").strong());
            ui.radio_value(&mut cfg.video.aspect, Aspect::Pal, "PAL TV");
            ui.radio_value(&mut cfg.video.aspect, Aspect::Square, "Square (1:1)");
            ui.label(RichText::new("Border").strong());
            for b in Border::ALL {
                ui.radio_value(&mut cfg.video.border, b, b.label());
            }
            ui.separator();
            if ui.add(egui::Button::new("Fullscreen").selected(input.fullscreen).shortcut_text(keys::hint(Key::Fullscreen))).clicked() {
                actions.push(Action::ToggleFullscreen);
                ui.close();
            }
            ui.menu_button("Vsync", |ui| {
                for p in PresentMode::ALL {
                    ui.radio_value(&mut cfg.video.present_mode, p, p.label());
                }
                ui.label(RichText::new(format!("Active: {}", input.present_mode)).weak());
                ui.separator();
                ui.label(RichText::new("Sync to display").strong());
                ui.radio_value(&mut cfg.video.sync_to_display, DisplaySync::Auto, "Automatic (50 / 100 Hz displays)");
                ui.radio_value(&mut cfg.video.sync_to_display, DisplaySync::Off, "Off (sound card paces)");
                let note = match (st.display_synced, input.refresh_hz) {
                    (true, Some(hz)) => format!("Locked to the display ({hz:.2} Hz)"),
                    (true, None) => "Locked to the display".to_string(),
                    (false, Some(hz)) => format!("Display {hz:.2} Hz: not locked"),
                    (false, None) => "Display rate unknown: not locked".to_string(),
                };
                ui.label(RichText::new(note).weak());
            });
            ui.label(RichText::new("Statistics and the frame budget: Tools > Performance").small().weak());
        }).response));

        ids.push(popup_of(&settings_menu_button(ui, "Audio", |ui| {
            if let Some(desc) = input.audio {
                ui.label(RichText::new(desc).weak());
            } else {
                ui.label(RichText::new("No sound device (timer pacing)").weak());
            }
            ui.add(egui::Slider::new(&mut cfg.audio.volume, 0.0..=1.0).text("master volume"));
            ui.add(egui::Slider::new(&mut cfg.audio.beeper_volume, 0.0..=1.0).text("beeper"));
            ui.add(egui::Slider::new(&mut cfg.audio.ay_volume, 0.0..=1.0).text("AY"));
            ui.horizontal(|ui| {
                ui.label("AY chip:");
                ui.radio_value(&mut cfg.audio.ay_chip, AyChipCfg::Ay, "AY-3-8912");
                ui.radio_value(&mut cfg.audio.ay_chip, AyChipCfg::Ym, "YM2149");
            });
            ui.horizontal(|ui| {
                ui.label("Stereo:");
                ui.radio_value(&mut cfg.audio.ay_stereo, StereoCfg::Mono, "Mono");
                ui.radio_value(&mut cfg.audio.ay_stereo, StereoCfg::Abc, "ABC");
                ui.radio_value(&mut cfg.audio.ay_stereo, StereoCfg::Acb, "ACB");
            });
            ui.add(egui::Slider::new(&mut cfg.audio.latency_ms, 20.0..=200.0).text("latency (ms)").integer());
            if let Some(a) = &st.audio {
                ui.label(RichText::new(format!("Measured: {:.0} ms, {} underruns", a.latency_ms, a.underruns)).weak());
            }
        }).response));

        ids.push(popup_of(&settings_menu_button(ui, "Input", |ui| {
            ui.label(RichText::new("Keyboard").strong());
            ui.radio_value(&mut cfg.input.keyboard_mode, KeyboardMode::Symbolic, "Symbolic (type characters)");
            ui.radio_value(&mut cfg.input.keyboard_mode, KeyboardMode::Positional, "Positional (Spectrum layout)");
            ui.separator();
            egui::ComboBox::from_label("Arrow keys + fire as joystick")
                .selected_text(cfg.input.keyboard_joystick.label())
                .show_ui(ui, |ui| {
                    for j in Joystick::ALL {
                        ui.selectable_value(&mut cfg.input.keyboard_joystick, j, j.label());
                    }
                });
            egui::ComboBox::from_label("Fire key").selected_text(cfg.input.fire_key.clone()).show_ui(ui, |ui| {
                for (name, _) in FIRE_KEYS {
                    ui.selectable_value(&mut cfg.input.fire_key, name.to_string(), name);
                }
            });
            ui.separator();
            ui.label(RichText::new("Gamepads").strong());
            egui::ComboBox::from_label("Default interface").selected_text(cfg.input.gamepad_default.label()).show_ui(
                ui,
                |ui| {
                    for j in Joystick::ALL {
                        ui.selectable_value(&mut cfg.input.gamepad_default, j, j.label());
                    }
                },
            );
            if st.gamepads.is_empty() {
                ui.label(RichText::new("No gamepads connected").weak());
            }
            for (i, pad) in st.gamepads.iter().enumerate() {
                let mut j = cfg.input.gamepads.get(&pad.name).copied().unwrap_or(cfg.input.gamepad_default);
                let before = j;
                ui.horizontal(|ui| {
                    let lit = if pad.bits != 0 { "⚫" } else { "○" };
                    ui.label(format!("{lit} {}", pad.name));
                    egui::ComboBox::from_id_salt(("pad", i)).selected_text(j.label()).show_ui(ui, |ui| {
                        for k in Joystick::ALL {
                            ui.selectable_value(&mut j, k, k.label());
                        }
                    });
                });
                if j != before {
                    cfg.input.gamepads.insert(pad.name.clone(), j);
                }
            }
            ui.add(egui::Slider::new(&mut cfg.input.gamepad_deadzone, 0.1..=0.9).text("stick dead zone"));
            ui.separator();
            ui.label(RichText::new("Mouse").weak());
            let mut mode = if cfg.input.mouse_joystick { 2 } else if cfg.input.kempston_mouse { 1 } else { 0 };
            let before = mode;
            ui.radio_value(&mut mode, 0, "Off (the pointer is for the menus)");
            ui.radio_value(&mut mode, 1, "Kempston mouse");
            ui.radio_value(&mut mode, 2, "Joystick (steer with the mouse)");
            if mode != before {
                cfg.input.kempston_mouse = mode == 1;
                cfg.input.mouse_joystick = mode == 2;
            }
            if st.light_gun.is_some() {
                ui.label(
                    RichText::new("⚠ The light gun has the mouse while attached (Machine > Hardware)")
                        .small()
                        .color(Color32::from_rgb(255, 190, 90)),
                );
            } else {
                ui.label(RichText::new("Light gun: Machine > Hardware").small().weak());
            }
            if (cfg.input.mouse_joystick || !st.gamepads.is_empty()) && ui.button("Mouse and gamepad buttons…").clicked() {
                self.open_tab(TabId::Controls);
                ui.close();
            }
            if cfg.input.mouse_joystick && !input.mouse_captured && ui.button("Capture the mouse (or click the picture)").clicked() {
                actions.push(Action::CaptureMouse);
                ui.close();
            }
            if cfg.input.kempston_mouse {
                let label = if input.mouse_captured {
                    "Mouse captured (Ctrl+Alt releases)"
                } else {
                    "Capture mouse (or click the picture)"
                };
                if ui.add_enabled(!input.mouse_captured, egui::Button::new(label)).clicked() {
                    actions.push(Action::CaptureMouse);
                    ui.close();
                }
                ui.add(egui::Slider::new(&mut cfg.input.mouse_sensitivity, 0.25..=4.0).text("sensitivity"));
            }
        }).response));

        ids.push(popup_of(&ui.menu_button("Tools", |ui| {
            if item(ui, "Project", "") {
                self.open_tab(TabId::Project);
            }
            #[cfg(feature = "ai")]
            if ui
                .button("AI designer")
                .on_hover_text("Work on this project with the Claude API, Claude Code CLI or Codex CLI")
                .clicked()
            {
                self.open_tab(TabId::Designer);
                ui.close();
            }
            for (tab, label) in [
                (TabId::Assembler, "Editor (asm, C, BASIC)"),
                (TabId::Output, "Build output"),
            ] {
                if ui.button(label).clicked() {
                    self.open_tab(tab);
                    ui.close();
                }
            }
            for (group, views) in [("Music", TabId::MUSIC_VIEWS.as_slice()), ("Graphics", TabId::GRAPHICS_VIEWS.as_slice())] {
                ui.menu_button(group, |ui| {
                    for &t in views {
                        if ui.selectable_label(layout.visible(t), t.info().title).on_hover_text(help::tasks::for_tab(t).tip).clicked() {
                            self.open_tab(t);
                            ui.close();
                        }
                    }
                });
            }
            if ui.button("Play report…").on_hover_text("Run automated players on the project’s game and read their findings").clicked() {
                self.play_report.open = true;
                ui.close();
            }
            if ui.button("Study…").on_hover_text("Analyse your recorded session and generate a labelled Z80 listing for a game you own").clicked() {
                self.study.open = true;
                ui.close();
            }
            ui.separator();
            if item(ui, "Debugger", &keys::hint(Key::DebuggerTab)) {
                self.open_tab(TabId::Debugger);
            }
            if ui.button("Break into the debugger").clicked() {
                actions.push(Action::Debug(DebugCmd::Break));
                self.open_tab(TabId::Debugger);
                ui.close();
            }
            for (tab, label) in [
                (TabId::Source, "Source"),
                (TabId::Memory, "Memory"),
                (TabId::Trace, "Trace"),
                (TabId::Profiler, "Profiler"),
                (TabId::Graphics, "Memory graphics"),
                (TabId::SoundChip, "AY registers"),
            ] {
                if ui.button(label).clicked() {
                    self.open_tab(tab);
                    ui.close();
                }
            }
            // §6: the performance view gets a name.
            ui.menu_button("Performance", |ui| {
                if item(ui, "Statistics", &keys::hint(Key::Statistics)) {
                    self.open_tab(TabId::Stats);
                }
                if ui
                    .button("Frame budget and timeline")
                    .on_hover_text("Where each frame's T-states go: the game's routines against the 50 Hz frame")
                    .clicked()
                {
                    self.open_tab(TabId::Budget);
                    ui.close();
                }
                ui.separator();
                ui.checkbox(&mut cfg.video.show_stats, "Statistics over the picture (play mode)");
                ui.checkbox(&mut cfg.video.budget_overlay, "Frame budget bar beside the picture");
                ui.checkbox(&mut cfg.ui.budget_chip, "Budget in the status bar (Kit games)");
            });
            ui.separator();
            if ui.button("Cheats").clicked() {
                self.open_tab(TabId::Cheats);
                ui.close();
            }
            ui.menu_button("Symbols", |ui| {
                ui.label(RichText::new(format!("{} symbols", self.debug.symbols.len())).weak());
                let mut remove = None;
                for (src, n) in self.debug.symbols.sources() {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(format!("{src}: {n}")).weak());
                        if ui.small_button("✖").clicked() {
                            remove = Some(src.to_string());
                        }
                    });
                }
                if let Some(src) = remove {
                    self.debug.symbols.remove_source(&src);
                }
                if ui.button("Load symbol file…").clicked() {
                    actions.push(Action::LoadSymbols);
                    ui.close();
                }
                if ui.button("Clear").clicked() {
                    actions.push(Action::ClearSymbols);
                    ui.close();
                }
            });
            if ui.button(if st.net.is_some() { "Netplay (active)" } else { "Netplay" }).clicked() {
                self.open_tab(TabId::Netplay);
                ui.close();
            }
            ui.separator();
            ui.menu_button("Record", |ui| {
                let active = |k: RecKind| st.recording.iter().any(|(r, _)| *r == k);
                for (k, start, stop) in [
                    (RecKind::Gif, "Record GIF…", "Stop GIF"),
                    (RecKind::Video, "Record video (ffmpeg)…", "Stop video"),
                    (RecKind::Wav, "Record audio (WAV)…", "Stop audio"),
                ] {
                    if active(k) {
                        if ui.button(stop).clicked() {
                            actions.push(Action::StopRecording(k));
                            ui.close();
                        }
                    } else if ui.button(start).clicked() {
                        actions.push(Action::StartRecording(k));
                        ui.close();
                    }
                }
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label("GIF rate:");
                    ui.radio_value(&mut cfg.ui.gif_fps, 50, "50 fps");
                    ui.radio_value(&mut cfg.ui.gif_fps, 25, "25 fps");
                });
            });
        }).response));

        let help = ui.menu_button("Help", |ui| {
            if item(ui, "Documentation", "") {
                self.help.page = help::Page::Documentation;
                self.open_tab(TabId::About);
            }
            if item(ui, "Keyboard shortcuts", "") {
                self.open_tab(TabId::Keys);
            }
            let topic = self.help_topic(layout);
            if ui.button("Help for this view").on_hover_text(topic.title).clicked() {
                self.help.browser.show_task(topic);
                ui.close();
            }
            if item(ui, "Search Studio help", "") { self.help.browser.search(topic); }
            if item(ui, "Hints and tips", "") { self.help.browser.show_tips(topic); }
            ui.separator();
            if item(ui, "This game's controls", &keys::hint(Key::Controls)) {
                self.open_tab(TabId::Controls);
            }
            ui.menu_button("Hardware test tape", |ui| {
                ui.label(
                    RichText::new("Tests a Spectrum's timing and reports on screen (docs/studio/HWTEST.md)").small().weak(),
                );
                if ui.button("Run it").on_hover_text("Load the test tape into this machine").clicked() {
                    actions.push(Action::HwTest { wav: false });
                    ui.close();
                }
                if ui
                    .button("Write it as audio (WAV)…")
                    .on_hover_text("For a real Spectrum: play the file into its EAR socket (Export rate and bits: File > Export)")
                    .clicked()
                {
                    actions.push(Action::HwTest { wav: true });
                    ui.close();
                }
                // S2.1: what a real machine's codes mean.
                ui.menu_button("Decode a result", |ui| self.help.hwtest_decode_ui(ui));
            });
            ui.separator();
            if item(ui, "What's new", "") {
                self.help.page = help::Page::WhatsNew;
                self.open_tab(TabId::About);
            }
            if ui.button("Start screen").clicked() {
                self.start = true;
                ui.close();
            }
            // U3.
            if ui.button("Learn (lessons)").on_hover_text("Lessons inside the studio: from a first PRINT to a release").clicked() {
                self.open_tab(TabId::Learn);
                ui.close();
            }
            if ui.button("One line, three ways").on_hover_text("A line of BASIC run by the ROM, compiled by zxbc and by zxc").clicked() {
                self.open_tab(TabId::ThreeWays);
                ui.close();
            }
            if item(ui, "About Ferrite", "") {
                self.help.page = help::Page::About;
                self.open_tab(TabId::About);
            }
            ui.separator();
            if ui.button("Play Glimmerwood (built-in demo game)").clicked() {
                self.play_demo(cfg, actions);
                ui.close();
            }
            ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.set_max_width(300.0);
                ui.add(egui::Label::new(RichText::new(crate::demo::ABOUT).weak()).wrap());
            });
        });
        if std::mem::take(&mut self.open_help_menu) {
            egui::Popup::open_id(ui.ctx(), egui::Popup::default_response_id(&help.response));
        }
        ids.insert(0, popup_of(&file.response));
        ids.push(popup_of(&help.response));
        if !bar {
            // The picture's context menu: the mode switch as an item.
            ui.separator();
            if ui.button("Studio mode (docks)").clicked() {
                self.requests.push(Request::Mode(UiMode::Studio));
                ui.close();
            }
            return;
        }
        self.menu_ids = ids;
        if std::mem::take(&mut self.open_first_menu) {
            egui::Popup::open_id(ui.ctx(), popup_of(&file.response));
        }

        // Right side: the mode switch and, in play mode, what is loaded.
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if layout.mode == UiMode::Play {
                if ui
                    .add(egui::Button::new(RichText::new("🔨 Studio").strong()).small())
                    .on_hover_text("Menus, docks and the status bar around the picture (F1)")
                    .clicked()
                {
                    self.requests.push(Request::Mode(UiMode::Studio));
                }
                if let Some(f) = input.file_name {
                    ui.label(RichText::new(f).weak());
                }
                ui.label(
                    RichText::new(format!("{}: menus by keyboard · right-click the picture: menus", keys::hint(Key::Menus)))
                        .small()
                        .weak(),
                );
            }
        });
    }

    /// Alt or the Menu key: the menu bar with its first menu open (play
    /// mode brings the bar up); again closes it.
    pub fn open_menus(&mut self) {
        self.open_first_menu = true;
    }

    /// Left and Right move between the bar's menus (egui moves within one
    /// and into and out of submenus).
    fn menu_keys(&mut self, ctx: &egui::Context) {
        let (left, right) = ctx.input(|i| (i.key_pressed(egui::Key::ArrowLeft), i.key_pressed(egui::Key::ArrowRight)));
        if !(left || right) {
            return;
        }
        let Some(at) = self.menu_ids.iter().position(|id| egui::Popup::is_id_open(ctx, *id)) else { return };
        // A submenu is open (Right opened it, Left goes back from it).
        let sub = egui::containers::menu::MenuState::from_id(ctx, self.menu_ids[at], |s| s.open_item.is_some());
        if sub {
            return;
        }
        let n = self.menu_ids.len();
        let next = if right { (at + 1) % n } else { (at + n - 1) % n };
        egui::Popup::open_id(ctx, self.menu_ids[next]);
        ctx.memory_mut(|m| {
            if let Some(f) = m.focused() {
                m.surrender_focus(f);
            }
        });
        ctx.request_repaint();
    }

    /// Play mode: a right-click on the picture opens the menus there. While
    /// the light gun or the Kempston mouse uses the mouse it takes
    /// Ctrl+right-click (a hint says so once).
    fn picture_menu(
        &mut self,
        ctx: &egui::Context,
        cfg: &mut Config,
        layout: &mut LayoutCfg,
        input: &UiInput<'_>,
        central: egui::Rect,
        actions: &mut Vec<Action>,
    ) {
        let click = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::PointerButton { pos, button: egui::PointerButton::Secondary, pressed: true, modifiers } => {
                    Some((*pos, modifiers.ctrl || modifiers.command))
                }
                _ => None,
            })
        });
        if let Some((pos, ctrl)) = click
            && central.contains(pos)
            && !self.menu_rect.is_some_and(|r| r.contains(pos))
            && ctx.layer_id_at(pos).is_none_or(|l| l == egui::LayerId::background())
        {
            let owned = input.status.light_gun.is_some() || cfg.input.kempston_mouse || cfg.input.mouse_joystick;
            if !owned || ctrl {
                self.context_at = Some(pos);
                egui::Popup::open_id(ctx, context_menu_id());
            } else if !self.context_hint {
                self.context_hint = true;
                let who = if input.status.light_gun.is_some() {
                    "light gun"
                } else if cfg.input.mouse_joystick {
                    "mouse joystick"
                } else {
                    "Kempston mouse"
                };
                self.toast(Level::Info, format!("Ctrl+right-click opens the menus while the {who} uses the mouse"));
            }
        }
        let Some(at) = self.context_at else { return };
        let shown = egui::Popup::new(context_menu_id(), ctx.clone(), egui::PopupAnchor::Position(at), egui::LayerId::background())
            .kind(egui::PopupKind::Menu)
            .layout(egui::Layout::top_down_justified(egui::Align::Min))
            .style(egui::containers::menu::menu_style)
            .gap(0.0)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClick)
            .open_memory(None)
            .show(|ui| {
                ui.set_min_width(160.0);
                if (input.status.paused || input.status.debug_stopped)
                    && let Some(r) = self.picture.filter(|r| r.contains(at) && r.is_positive())
                    && let Some((x, y)) = crate::video::paper_pixel((at.x - r.left()) / r.width(), (at.y - r.top()) / r.height(), input.display)
                {
                    ui.label(format!("Spectrum pixel ({x}, {y})"));
                    let offset = zx_unit::call::bitmap_offset(usize::from(x / 8), usize::from(y)) as u16;
                    let attr = 6144 + (y / 8) * 32 + x / 8;
                    let recording = input.status.travel.as_ref().is_some_and(|t| t.on && t.history.recording);
                    for (label, off) in [("Who drew this pixel?", offset), ("Who coloured this cell?", attr)] {
                        if ui.add_enabled(recording, egui::Button::new(label))
                            .on_hover_text("Find the last recorded write to this byte in the displayed screen bank")
                            .on_disabled_hover_text("Turn on Rewind and run the game to record some history first").clicked()
                        {
                            actions.push(Action::Travel(travel::TravelAct::Cmd(crate::emu::TravelCmd::ScreenWriter(off))));
                            ui.close();
                        }
                    }
                    ui.separator();
                }
                self.menus(ui, cfg, layout, input, actions, false)
            });
        if shown.is_none() {
            self.context_at = None;
        }
    }

    fn view_menu(&mut self, ui: &mut egui::Ui, cfg: &mut Config, layout: &mut LayoutCfg, actions: &mut Vec<Action>) {
        let studio = layout.mode == UiMode::Studio;
        if ui.add(egui::Button::new("Play mode (just the picture)").selected(!studio).shortcut_text(keys::hint(Key::ToggleMode))).clicked() {
            self.requests.push(Request::Mode(UiMode::Play));
            ui.close();
        }
        if ui.add(egui::Button::new("Studio mode (docks)").selected(studio && layout.workspace_tab().is_none()).shortcut_text(keys::hint(Key::ToggleMode))).clicked() {
            self.requests.push(Request::Mode(UiMode::Studio));
            ui.close();
        }
        if studio && ui.button(if self.monitor_detached { "Dock Spectrum" } else { "Spectrum in separate window" }).clicked() {
            actions.push(Action::StudioMonitor);
            ui.close();
        }
        ui.checkbox(&mut self.menu_pinned, "Keep the menu bar in play mode");
        // U1.3.
        if ui
            .add(egui::Button::new("Swap screen and Editor").selected(studio && layout.swap.is_some()).shortcut_text(keys::hint(Key::SwapEditor)))
            .on_hover_text("The Editor in the centre and the screen at the top of the left dock; again: back")
            .clicked()
        {
            self.swap.request();
            ui.close();
        }
        ui.separator();
        ui.horizontal(|ui| {
            ui.label("Text size:");
            for p in TEXT_SIZES {
                ui.selectable_value(&mut cfg.ui.text_size, p, format!("{p} %"));
            }
        })
        .response
        .on_hover_text("The size of the menus, tabs and text (saved)");
        ui.separator();
        ui.label(RichText::new("Docks").strong());
        for (side, name) in
            [(DockSide::Left, "Left dock"), (DockSide::Right, "Right dock"), (DockSide::Bottom, "Bottom dock")]
        {
            let d = layout.dock_mut(side);
            ui.add_enabled(!d.tabs.is_empty(), egui::Checkbox::new(&mut d.expanded, format!("{name} open")));
        }
        let can_fold = !layout.bottom.tabs.is_empty();
        ui.add_enabled(can_fold, egui::Checkbox::new(&mut layout.picture_folded, "Bottom dock full height (fold the picture)"))
            .on_hover_text("The Spectrum picture folds to a strip above the bottom dock: room for the editors");
        if layout.picture_folded {
            layout.bottom.expanded = true;
        }
        if ui.button("Reset layout").on_hover_text("The docks and tabs as they were at first").clicked() {
            self.requests.push(Request::ResetLayout);
            ui.close();
        }
        ui.separator();
        ui.menu_button("Tabs", |ui| {
            let mut toggle = |ui: &mut egui::Ui, t: TabId| {
                let open = layout.workspace_tab() == Some(t) || layout.side_of(t).is_some()
                    || (t == TabId::Assembler && self.swap.editor.is_some());
                let info = t.info();
                if ui.add(egui::Button::new(format!("{}  {}", info.icon, info.title)).selected(open)).clicked() {
                    self.requests.push(if open { Request::Close(t) } else { Request::Focus(t) });
                    ui.close();
                }
            };
            ui.menu_button("Music", |ui| {
                for t in TabId::MUSIC_VIEWS { toggle(ui, t); }
            });
            ui.menu_button("Graphics", |ui| {
                for t in TabId::GRAPHICS_VIEWS { toggle(ui, t); }
            });
            for t in TabId::all() {
                if t.available() && !t.is_creative_view() && !matches!(t, TabId::Export | TabId::SpriteImport | TabId::Instructions) {
                    toggle(ui, t);
                }
            }
        });
    }
}

/// The look: egui's dark theme, a little calmer, with one accent colour
/// and room to breathe (all sizes in points: crisp at any scale). The
/// colours are the tokens of `theme.rs` (UX.md §12.4): body text 7.4:1,
/// weak text 5.6:1 on the panel.
pub fn style(ctx: &egui::Context) {
    ctx.options_mut(|o| o.zoom_with_keyboard = false);
    // Symbols the proportional fonts lack (● ⌄ ▾ ▼ ◉) from the monospace
    // font, last: no more tofu boxes (the Editor's ● for unsaved changes).
    let mut fonts = egui::FontDefinitions::default();
    let mono = fonts.families.get(&egui::FontFamily::Monospace).and_then(|f| f.first().cloned());
    if let (Some(mono), Some(prop)) = (mono, fonts.families.get_mut(&egui::FontFamily::Proportional))
        && !prop.contains(&mono)
    {
        prop.push(mono);
    }
    ctx.set_fonts(fonts);
    ctx.global_style_mut(|s| {
        use theme as t;
        let v = &mut s.visuals;
        v.panel_fill = t::BG_PANEL;
        v.window_fill = t::BG_WINDOW;
        v.faint_bg_color = t::BG_FAINT;
        v.extreme_bg_color = t::BG_FIELD;
        v.code_bg_color = t::BG_CODE;
        v.selection.bg_fill = t::ACCENT;
        v.selection.stroke = egui::Stroke::new(1.0, Color32::from_rgb(200, 225, 255));
        v.hyperlink_color = t::ACCENT_TEXT;
        v.warn_fg_color = t::WARN;
        v.error_fg_color = t::ERROR;
        v.weak_text_color = Some(t::TEXT_WEAK);
        v.disabled_alpha = 0.7;
        v.window_corner_radius = egui::CornerRadius::same(8);
        v.menu_corner_radius = egui::CornerRadius::same(6);
        let w = &mut v.widgets;
        w.noninteractive.bg_stroke = egui::Stroke::new(1.0, t::LINE);
        w.noninteractive.bg_fill = t::BG_PANEL;
        w.noninteractive.fg_stroke.color = t::TEXT_BODY;
        w.inactive.weak_bg_fill = t::BG_CONTROL;
        w.inactive.bg_fill = t::BG_CONTROL;
        w.hovered.weak_bg_fill = t::BG_CONTROL_HOVER;
        w.hovered.bg_fill = t::BG_CONTROL_HOVER;
        w.active.weak_bg_fill = t::ACCENT;
        for wv in [&mut w.noninteractive, &mut w.inactive, &mut w.hovered, &mut w.active, &mut w.open] {
            wv.corner_radius = egui::CornerRadius::same(4);
        }
        let sp = &mut s.spacing;
        sp.item_spacing = egui::vec2(8.0, 5.0);
        sp.button_padding = egui::vec2(8.0, 3.0);
        sp.interact_size.y = 22.0;
        sp.menu_margin = egui::Margin::same(8);
        use egui::{FontId, TextStyle};
        s.text_styles.insert(TextStyle::Body, FontId::proportional(13.5));
        s.text_styles.insert(TextStyle::Button, FontId::proportional(13.5));
        s.text_styles.insert(TextStyle::Small, FontId::proportional(11.0));
        s.text_styles.insert(TextStyle::Monospace, FontId::monospace(12.5));
        s.text_styles.insert(TextStyle::Heading, FontId::proportional(18.0));
    });
}

/// `--open-window` (visual tests and hooks): tabs to open, modes, forms.
pub fn open_windows(ui: &mut Ui, list: &[String]) {
    for w in list {
        match w.as_str() {
            #[cfg(feature = "library")]
            "library" => ui.open_tab(TabId::Library),
            "studio" => ui.open_tab(ui.studio.selected_view()),
            "graphics-workspace" => ui.open_tab(TabId::Studio),
            "music-workspace" => ui.open_tab(TabId::Music),
            // S5: the Playtest tab; `playtest:DIR` a session's results,
            // `playtest-game:PATH` the game, `playtest-run:PATH` a
            // playtest of it started (2 runs of 0.5 min).
            "playtest" => ui.open_tab(TabId::Playtest),
            // S8: the play report's window.
            "play-report" => ui.play_report.open = true,
            // S7: the Study panel; `study:TAB` (overview, listing, hot,
            // cheats) picks its tab, `study:select=ADDR` a listing line.
            w if w == "study" || w.starts_with("study:") => ui.study.open_from(w),
            // S6: the Memory budget tab; `mem-budget:bank=N`,
            // `mem-budget:move=NAME,NAME:BANK` (or `move=hot1:4`).
            "mem-budget" => ui.open_tab(TabId::MemBudget),
            s if s.starts_with("mem-budget:") => {
                ui.mem_budget.script(&s[11..]);
                ui.open_tab(TabId::MemBudget);
            }
            s if s.starts_with("playtest:") => {
                if let Err(e) = ui.playtest.load_results(std::path::Path::new(&s[9..])) {
                    eprintln!("playtest: {e}");
                }
                ui.open_tab(TabId::Playtest);
            }
            s if s.starts_with("playtest-game:") => {
                ui.playtest.set_game(&s[14..]);
                ui.open_tab(TabId::Playtest);
            }
            s if s.starts_with("playtest-run:") => {
                ui.playtest.set_game(&s[13..]);
                ui.playtest.start_small(std::path::PathBuf::from(&s[13..]));
                ui.open_tab(TabId::Playtest);
            }
            // The animation editor (the graphics studio's), with a file:
            // `anim:PATH`.
            // The clash studio (U5.2), on the graphics studio's frame.
            "clash" => {
                ui.studio.show_animation();
                ui.studio.gfx.clash.open = true;
                ui.open_tab(ui.studio.selected_view());
            }
            "anim" => {
                ui.studio.show_animation();
                ui.open_tab(ui.studio.selected_view());
            }
            // The animation studio (U5.3): `motion`, `motion:PATH` (with a
            // file), `motion-view:keys|paths|frames|rig`, `motion-seq:NAME`,
            // `motion-at:TICK` (the playhead, paused), `motion-key:TRACK:TICK`.
            "motion" => {
                ui.studio.show_animation();
                ui.studio.gfx.motion.open = true;
                ui.studio.gfx.clash.open = false;
                ui.open_tab(ui.studio.selected_view());
            }
            s if s.starts_with("motion:") => {
                ui.studio.open_asset(std::path::Path::new(&s[7..]));
                ui.studio.gfx.motion.open = true;
                ui.studio.gfx.clash.open = false;
                ui.open_tab(ui.studio.selected_view());
            }
            s if s.starts_with("motion-view:") => {
                let m = &mut ui.studio.gfx.motion;
                m.view = match &s[12..] {
                    "paths" => gfx::anim::View::Paths,
                    "frames" => gfx::anim::View::Frames,
                    "rig" => gfx::anim::View::Rig,
                    _ => gfx::anim::View::Keys,
                };
            }
            s if s.starts_with("motion-seq:") => ui.studio.gfx.motion.seq = Some(s[11..].to_string()),
            s if s.starts_with("motion-key:") => {
                if let Some((n, t)) = s[11..].rsplit_once(':') {
                    ui.studio.gfx.motion.key = Some((n.to_string(), t.parse().unwrap_or(0)));
                }
            }
            s if s.starts_with("motion-at:") => {
                let m = &mut ui.studio.gfx.motion;
                m.playing = false;
                m.go_to(s[10..].parse().unwrap_or(0));
                m.rig.go_to(s[10..].parse().unwrap_or(0));
            }
            s if s.starts_with("aseprite:") || s.starts_with("tiled:") => {
                let (kind, file) = s.split_once(':').unwrap();
                let target = if kind == "aseprite" {studio::OpenTarget::Aseprite} else {studio::OpenTarget::Tiled};
                let path = std::path::Path::new(file);
                ui.studio.show_animation();
                match std::fs::read(path) {
                    Ok(bytes) => ui.studio.gfx.import_external(target, path, &bytes),
                    Err(e) => ui.note(messages::Note::failed("open", path, e)),
                }
                ui.open_tab(ui.studio.selected_view());
            }
            s if s.starts_with("anim:") => {
                ui.studio.open_asset(std::path::Path::new(&s[5..]));
                ui.open_tab(ui.studio.selected_view());
            }
            "studio-export" => {
                ui.studio.show_sprite_export();
                ui.open_tab(TabId::Export);
            }
            "music" => ui.open_tab(ui.music.selected_view()),
            // U6.1: `music:VIEW` (tracker, roll, piano, machines, scopes)
            // and settings for screenshots (ui/music/mod.rs `open_view`).
            s if s.starts_with("music:") => {
                ui.music.open_view(&s[6..]);
                ui.open_tab(ui.music.selected_view());
            }
            "music-play" => {
                ui.music.open_playing();
                ui.open_tab(ui.music.selected_view());
            }
            "project" => ui.open_tab(TabId::Project),
            "project-build" => {
                ui.project.open_and_build(&mut ui.debug.symbols);
                ui.open_tab(TabId::Project);
            }
            // (--headless: build the project given and run its tape.)
            "project-run" => {}
            // The frame timeline with a point picked in the newest frame.
            "timeline-pick" => {
                ui.debug.budget.pick_soon();
                ui.open_tab(TabId::Budget);
            }
            // The Tests section after a run (its results, a failure opened).
            "project-tests" => {
                ui.project.open_and_test();
                ui.open_tab(TabId::Project);
            }
            "new-project" => {
                ui.project.start_new();
                ui.open_tab(TabId::Project);
            }
            // The form with a name too long for a tape (its warning).
            "new-project-long" => {
                ui.project.start_new();
                if let Some(f) = ui.project.new_form.as_mut() {
                    f.name = "Glimmerwood Returns".into();
                    f.location = crate::project::games_dir().join(crate::project::folder_name(&f.name));
                }
                ui.open_tab(TabId::Project);
            }
            #[cfg(feature = "ai")]
            "designer" => ui.open_tab(TabId::Designer),
            #[cfg(feature = "ai")]
            "designer-approval" => {
                ui.designer.demo_pending_approval();
                ui.open_tab(TabId::Designer);
            }
            // With a project given on the command line: a change to its
            // main.asm, the card measuring its cost.
            #[cfg(feature = "ai")]
            "designer-approval-project" => {
                ui.designer.demo_project_change = true;
                ui.open_tab(TabId::Designer);
            }
            "command-palette" => ui.palette.show(true),
            #[cfg(feature = "ai")]
            "designer-claude-code" => {
                ui.designer.demo_cli();
                ui.open_tab(TabId::Designer);
            }
            "help-menu" => ui.open_help_menu = true,
            // (With the settings: `demo_game_scope`.)
            "game-scope" | "game-scope-open" => {}
            // Visual tests of toasts and the Messages list.
            "messages-demo" => {
                ui.note(messages::Note::success("Saved snapshot.z80"));
                ui.note(
                    messages::Note::warning("Couldn't insert game.trd: TR-DOS disks need the Beta 128")
                        .action("Set up the Beta 128", Action::ShowTab(TabId::Beta)),
                );
                ui.toast(Level::Error, "/home/me/games/missing.tzx: No such file or directory (os error 2)");
            }
            "start" => ui.start = true,
            // U3: the Learn tab (`learn:ID` a lesson), "one line, three
            // ways" (`three-ways:N` an example, compared), the settings
            // (`settings:WORDS` searched).
            "learn" => ui.open_tab(TabId::Learn),
            s if s.starts_with("learn:") => {
                ui.learn.select(&s[6..]);
                ui.open_tab(TabId::Learn);
            }
            "three-ways" => ui.open_tab(TabId::ThreeWays),
            s if s.starts_with("three-ways:") => {
                ui.three.choose(&s[11..]);
                ui.open_tab(TabId::ThreeWays);
            }
            "settings" => ui.open_tab(TabId::Settings),
            s if s.starts_with("settings:") => {
                ui.settings.search = s[9..].replace('+', " ");
                ui.open_tab(TabId::Settings);
            }
            "play-mode" => ui.set_mode(UiMode::Play),
            "studio-mode" => ui.set_mode(UiMode::Studio),
            "reset-layout" => ui.requests.push(Request::ResetLayout),
            // (--headless: the Source tab's engine, see HeadlessSource.)
            s if s.starts_with("source-") => {
                if let Some(w) = s.strip_prefix("source-watch=") {
                    ui.debug.source.add_watch(w);
                }
                if s == "source-mixed" {
                    ui.debug.source.set_mixed(true);
                }
                ui.open_tab(TabId::Source)
            }
            other => {
                match other.strip_prefix("tab:").and_then(|t| toml::Value::try_from(t).ok()?.try_into::<TabId>().ok()) {
                    Some(t) if t != TabId::Unknown => ui.open_tab(t),
                    // (Read by the headless loop: the performance lab's B.)
                    _ if other.starts_with("perf-b=") => {}
                    _ => log::warn!("--open-window: unknown window {other:?}"),
                }
            }
        }
    }
}

/// The glyphs drawn outside the tab icons (checked against the fonts by
/// `dock::tests::icons_are_in_the_fonts`).
#[cfg(test)]
pub const ICONS: &[(&str, &str)] = &[
    ("dock buttons", "⏴⏵⏶⏷"),
    ("bottom dock full height", "⏫⏬"),
    ("status and sources", "✨📚📌📁⚠✔✖⚫○"),
    ("tape and play", "📼▶🔨"),
    ("controls", "🎮"),
    ("messages", "ℹ💬"),
    ("undo", "↩↪"),
    ("the approval card's Edit", "📝"),
    ("release", "📦📋"),
    ("the command palette", "·"),
    ("swap screen and Editor", swap::ICON),
    ("the memory budget (S6)", "🗺▦"),
];

pub use fmt::mhz;

/// The View menu's text sizes, in % (within `config::TEXT_SIZE`).
pub const TEXT_SIZES: [u32; 5] = [90, 100, 115, 130, 150];

/// CPU engine choice (only with the `llvm` feature; otherwise just shown).
fn engine_menu(ui: &mut egui::Ui, cfg: &mut Config, st: &Status) {
    #[cfg(feature = "llvm")]
    {
        use crate::config::Engine;
        ui.label(RichText::new("Engine (turbo)").strong());
        ui.radio_value(&mut cfg.machine.engine, Engine::Interpreter, "Interpreter");
        ui.radio_value(&mut cfg.machine.engine, Engine::Llvm, "LLVM (warp)");
    }
    #[cfg(not(feature = "llvm"))]
    let _ = &cfg;
    if !st.engine.is_empty() {
        ui.label(RichText::new(format!("Engine: {}", st.engine)).weak());
    }
    if st.if1.is_some() {
        ui.label(RichText::new("Interface 1 attached: the interpreter is used (no LLVM warp)").weak());
    }
}

/// How near the top edge the pointer brings up the menu bar in play mode
/// (points).
const MENU_EDGE: f32 = 36.0;
/// How long the bar stays after the pointer leaves it (seconds).
const MENU_GRACE: f64 = 0.5;

/// The popup of a menu button.
/// `ui.menu_button` for a menu that is a settings panel (sliders, drop-downs,
/// sections that open and close) rather than a list of commands: a click
/// inside does not close it, only a click outside does. Without this, egui
/// closes the whole menu on any click inside, so opening a section such as
/// "Beam and light" closed Video > Picture settings and the user had to open
/// it again to see the section (found by the user, 2026-12-08). Commands in
/// such a menu close it themselves with `ui.close()`.
pub(crate) fn settings_menu_button<'a, R>(
    ui: &mut egui::Ui,
    atoms: impl egui::IntoAtoms<'a>,
    add_contents: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<Option<R>> {
    use egui::containers::menu;
    let keep_open = menu::MenuConfig::new().close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
    let (response, inner) = if menu::is_in_menu(ui) {
        menu::SubMenuButton::new(atoms).config(keep_open).ui(ui, add_contents)
    } else {
        menu::MenuButton::new(atoms).config(keep_open).ui(ui, add_contents)
    };
    egui::InnerResponse::new(inner.map(|i| i.inner), response)
}

fn popup_of(r: &egui::Response) -> egui::Id {
    egui::Popup::default_response_id(r)
}

/// The picture's context menu (play mode).
fn context_menu_id() -> egui::Id {
    egui::Id::unique("ferrite-picture-menu")
}

/// A menu entry with a shortcut hint; closes the menu when clicked.
fn item(ui: &mut egui::Ui, text: &str, shortcut: &str) -> bool {
    let clicked = ui.add(egui::Button::new(text).shortcut_text(shortcut)).clicked();
    if clicked {
        ui.close();
    }
    clicked
}

#[cfg(test)]
mod tests {
    #[test]
    fn layout_retry_delivers_each_action_once() {
        let ctx = egui::Context::default();
        let mut passes = 0;
        let (mut output, actions) = super::run_frame_with_actions(&ctx, Default::default(), |root| {
            passes += 1;
            if passes == 1 {
                root.ctx().request_discard("opening the build output");
                vec![super::Action::Open, super::Action::TogglePause, super::Action::TogglePause]
            } else {
                vec![super::Action::TogglePause, super::Action::TogglePause, super::Action::Screenshot]
            }
        });
        output.textures_delta.clear();
        assert_eq!(passes, 2);
        assert_eq!(
            actions,
            [super::Action::Open, super::Action::TogglePause, super::Action::TogglePause, super::Action::Screenshot]
        );
    }

    use super::*;
    use crate::video::{self, PxRect};

    /// One UI frame of a `w` x `h` pixel window at `ppp` pixels per point.
    fn frame(ctx: &egui::Context, ui: &mut Ui, cfg: &mut Config, w: u32, h: u32, ppp: f32, t: f64) -> Vec<Action> {
        frame_with(ctx, ui, cfg, (w, h, ppp), t, Vec::new())
    }

    fn frame_with(
        ctx: &egui::Context,
        ui: &mut Ui,
        cfg: &mut Config,
        (w, h, ppp): (u32, u32, f32),
        t: f64,
        events: Vec<egui::Event>,
    ) -> Vec<Action> {
        let mut raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w as f32 / ppp, h as f32 / ppp))),
            time: Some(t),
            events,
            ..Default::default()
        };
        raw.viewports.entry(egui::ViewportId::ROOT).or_default().native_pixels_per_point = Some(ppp);
        let status = Status::default();
        let display = video::display_settings(cfg, status.model);
        let input = UiInput {
            status: &status,
            gpu: "test",
            present_mode: "test".into(),
            validation: false,
            audio: None,
            file_name: None,
            render_ms: 0.0,
            display_fps: 50.0,
            mouse_captured: false,
            fullscreen: false,
            refresh_hz: None,
            display: &display,
        };
        let (mut out, actions) = super::run_frame_with_actions(ctx, raw, |root| ui.draw(root, cfg, &input));
        out.textures_delta.clear();
        actions
    }

    fn settle(ctx: &egui::Context, ui: &mut Ui, cfg: &mut Config, w: u32, h: u32, ppp: f32) {
        // Docks slide open: a second of frames.
        for i in 0..60 {
            frame(ctx, ui, cfg, w, h, ppp, i as f64 / 60.0);
        }
    }

    /// `ferrite path/to/project` opens the project in the studio: the
    /// Project tab is shown and the project is in the recent list.
    #[test]
    fn cli_project_opens_in_the_studio() {
        let dir = std::env::temp_dir().join(format!("ferrite-cli-project-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let m = crate::project::create_named(
            &dir.join("snake"),
            "Snake",
            crate::project::Template::Minimal,
            zx_pack::Target::Spectrum48k,
        )
        .unwrap();
        let tap = dir.join("game.tap");
        std::fs::write(&tap, b"x").unwrap();
        // The folder or the manifest; other files still load.
        for arg in [dir.join("snake"), m.clone()] {
            let (project, rest) = crate::cli::split_files(&[arg.clone(), tap.clone()]);
            assert_eq!(project.as_deref(), Some(m.as_path()), "{}", arg.display());
            assert_eq!(rest, std::slice::from_ref(&tap));
        }
        assert_eq!(crate::cli::project_path(&tap), None);
        assert_eq!(crate::cli::project_path(&dir), None, "a folder without a manifest");

        let ctx = egui::Context::default();
        let mut ui = Ui::new();
        let mut cfg = Config::default();
        assert_eq!(cfg.ui.layout.mode, UiMode::Play);
        ui.restore_layout(&mut cfg.ui.layout);
        ui.open_project(&dir.join("snake"), &mut cfg).unwrap();
        settle(&ctx, &mut ui, &mut cfg, 1600, 1000, 1.0);
        assert_eq!(cfg.ui.layout.mode, UiMode::Studio);
        assert!(cfg.ui.layout.visible(TabId::Project));
        assert_eq!(ui.project.dir().as_deref(), Some(dir.join("snake").as_path()));
        assert_eq!(cfg.ui.recent_projects.first().map(|p| p.ends_with("snake/ferrite-game.toml")), Some(true));
        assert!(!ui.return_to_play, "making games stays in the studio");
        // A broken one says why and changes nothing.
        assert!(ui.open_project(&tap, &mut cfg).is_err());
        assert_eq!(ui.project.dir().as_deref(), Some(dir.join("snake").as_path()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The picture is laid out in what the docks leave (at a fractional
    /// scale too); play mode gives it the whole window.
    #[test]
    fn picture_rect_inside_the_central_area() {
        for (w, h, ppp) in [(3840u32, 2160u32, 1.2f32), (1280, 900, 1.0), (2560, 1440, 1.5)] {
            let ctx = egui::Context::default();
            let mut ui = Ui::new();
            let mut cfg = Config::default();
            // Both side docks open (the right one starts folded).
            cfg.ui.layout.right.expanded = true;
            ui.restore_layout(&mut cfg.ui.layout);
            ui.set_mode(UiMode::Studio);
            ui.open_tab(TabId::Debugger);
            settle(&ctx, &mut ui, &mut cfg, w, h, ppp);
            let window = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w as f32 / ppp, h as f32 / ppp));
            let central = ui.central.unwrap();
            let picture = ui.picture.unwrap();
            assert!(window.contains_rect(central) && central.area() < window.area() * 0.8, "{central:?} in {window:?}");
            // The docks are around it: left, right, the menu above and the
            // debugger and the status bar below.
            assert!(central.min.x > 100.0 && central.max.x < window.max.x - 100.0, "{central:?}");
            assert!(central.min.y >= 20.0 && central.max.y < window.max.y - 150.0, "{central:?}");
            assert!(cfg.ui.layout.visible(TabId::Debugger) && cfg.ui.layout.bottom.expanded);
            // The picture: in it, centred, the Spectrum's shape.
            let area = PxRect::from_points(central, ppp);
            let pic = PxRect::from_points(picture, ppp);
            assert_eq!(pic, video::letterbox_in(area, &video::display_settings(&cfg, zx::Model::Spectrum48k)));
            assert!(central.expand(0.5).contains_rect(picture), "{picture:?} in {central:?}");
            assert!((picture.center().x - central.center().x).abs() <= 1.0);
            assert!((picture.center().y - central.center().y).abs() <= 1.0);

            // Play mode: the whole window, as before the docks.
            ui.set_mode(UiMode::Play);
            settle(&ctx, &mut ui, &mut cfg, w, h, ppp);
            let central = ui.central.unwrap();
            assert!(
                (central.width() - window.width()).abs() < 1.0 && (central.height() - window.height()).abs() < 1.0,
                "{central:?} vs {window:?}"
            );
            assert!(cfg.ui.layout.bottom.tabs.contains(&TabId::Debugger), "play mode keeps the layout");
        }
    }

    /// A tab dragged by its title from the left dock onto the right dock's
    /// tab strip lands there, before the tab it was dropped on; dropped on
    /// the empty bottom edge it opens the bottom dock.
    #[test]
    fn drag_a_tab_to_another_dock() {
        let ctx = egui::Context::default();
        let mut ui = Ui::new();
        let mut cfg = Config::default();
        // The layout before U1-5 (fixed sizes, the library on the left,
        // both side docks open): the drags below are measured on it.
        let l = &mut cfg.ui.layout;
        l.left = crate::config::DockCfg {
            tabs: vec![TabId::Project, TabId::Library],
            active: Some(TabId::Project),
            size: 360.0,
            expanded: true,
        };
        l.right.size = 500.0;
        l.right.expanded = true;
        l.bottom.tabs = vec![TabId::Output, TabId::Debugger];
        ui.restore_layout(&mut cfg.ui.layout);
        ui.set_mode(UiMode::Studio);
        let win = (1600, 1000, 1.0);
        let mut t = 0.0;
        let mut step = |ui: &mut Ui, cfg: &mut Config, events: Vec<egui::Event>| {
            t += 1.0 / 60.0;
            frame_with(&ctx, ui, cfg, win, t, events);
        };
        for _ in 0..60 {
            step(&mut ui, &mut cfg, Vec::new());
        }
        let central = ui.central.unwrap();
        let strip_y = central.min.y + dock::STRIP / 2.0;
        let drag = |ui: &mut Ui,
                    cfg: &mut Config,
                    step: &mut dyn FnMut(&mut Ui, &mut Config, Vec<egui::Event>),
                    from: egui::Pos2,
                    to: egui::Pos2| {
            let button = |pos, pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            step(ui, cfg, vec![egui::Event::PointerMoved(from)]);
            step(ui, cfg, vec![button(from, true)]);
            for i in 1..=12 {
                let p = from + (to - from) * (i as f32 / 12.0);
                step(ui, cfg, vec![egui::Event::PointerMoved(p)]);
            }
            step(ui, cfg, vec![button(to, false)]);
            step(ui, cfg, Vec::new());
        };
        // Project (the left dock's first tab) onto the right dock's first tab.
        let from = egui::pos2(24.0, strip_y);
        let to = egui::pos2(central.max.x + 20.0, strip_y);
        drag(&mut ui, &mut cfg, &mut step, from, to);
        let l = &cfg.ui.layout;
        assert_eq!(l.side_of(TabId::Project), Some(DockSide::Right), "{l:?}");
        assert_eq!(l.right.tabs.first(), Some(&TabId::Project), "{:?}", l.right.tabs);
        assert_eq!(l.right.active, Some(TabId::Project));
        assert_eq!(l.left.tabs, [TabId::Library]);
        assert!(ui.project.open, "moving is not closing");

        // Empty the bottom dock, then drop the library on the picture's
        // bottom edge.
        ui.project.output_open = false;
        ui.debug.cpu_open = false;
        for _ in 0..30 {
            step(&mut ui, &mut cfg, Vec::new());
        }
        assert!(cfg.ui.layout.bottom.tabs.is_empty());
        let central = ui.central.unwrap();
        let strip_y = central.min.y + dock::STRIP / 2.0;
        drag(
            &mut ui,
            &mut cfg,
            &mut step,
            egui::pos2(24.0, strip_y),
            egui::pos2(central.center().x, central.max.y - 10.0),
        );
        let l = &cfg.ui.layout;
        assert_eq!(l.bottom.tabs, [TabId::Library], "{l:?}");
        assert!(l.bottom.expanded);
    }

    /// Tabs opened in play mode bring the studio up; for the library,
    /// loading a game goes back to playing. F-keys toggle, the layout
    /// resets, closing a tab clears its open flag and it returns to its
    /// dock.
    #[test]
    fn modes_and_tab_requests() {
        let ctx = egui::Context::default();
        let mut ui = Ui::new();
        let mut cfg = Config::default();
        ui.restore_layout(&mut cfg.ui.layout);
        assert!(ui.project.open && ui.assembler.open && ui.debug.cpu_open, "the default layout's tabs are open");
        frame(&ctx, &mut ui, &mut cfg, 1600, 1000, 1.0, 0.0);
        assert_eq!(cfg.ui.layout.mode, UiMode::Play);

        #[cfg(feature = "library")]
        {
            ui.open_tab(TabId::Library);
            frame(&ctx, &mut ui, &mut cfg, 1600, 1000, 1.0, 0.1);
            assert_eq!(cfg.ui.layout.mode, UiMode::Studio);
            assert!(cfg.ui.layout.visible(TabId::Library));
            ui.media_loaded(&ctx, zx::LoadKind::Tape);
            frame(&ctx, &mut ui, &mut cfg, 1600, 1000, 1.0, 0.2);
            assert_eq!(cfg.ui.layout.mode, UiMode::Play, "back to playing");
        }

        // F4: the tape browser opens (studio), F4 again closes it.
        ui.toggle_tab(TabId::Tape);
        frame(&ctx, &mut ui, &mut cfg, 1600, 1000, 1.0, 0.3);
        assert!(cfg.ui.layout.visible(TabId::Tape) && ui.show_tape);
        assert_eq!(cfg.ui.layout.side_of(TabId::Tape), Some(DockSide::Left));
        ui.toggle_tab(TabId::Tape);
        frame(&ctx, &mut ui, &mut cfg, 1600, 1000, 1.0, 0.4);
        assert!(!ui.show_tape && cfg.ui.layout.side_of(TabId::Tape).is_none());

        // Moved to the right and closed: it reopens on the right.
        ui.open_tab(TabId::Cheats);
        ui.requests.push(Request::Move(TabId::Cheats, DockSide::Right));
        frame(&ctx, &mut ui, &mut cfg, 1600, 1000, 1.0, 0.5);
        assert_eq!(cfg.ui.layout.side_of(TabId::Cheats), Some(DockSide::Right));
        ui.show_cheats = false;
        frame(&ctx, &mut ui, &mut cfg, 1600, 1000, 1.0, 0.6);
        assert_eq!(cfg.ui.layout.side_of(TabId::Cheats), None);
        ui.open_tab(TabId::Cheats);
        frame(&ctx, &mut ui, &mut cfg, 1600, 1000, 1.0, 0.7);
        assert_eq!(cfg.ui.layout.side_of(TabId::Cheats), Some(DockSide::Right));

        // Reset layout: the default docks, other open tabs at their homes.
        cfg.ui.layout.left.size = 700.0;
        ui.requests.push(Request::ResetLayout);
        frame(&ctx, &mut ui, &mut cfg, 1600, 1000, 1.0, 0.8);
        let l = &cfg.ui.layout;
        assert_eq!(l.mode, UiMode::Studio, "the mode stays");
        assert_eq!(l.left.size, LayoutCfg::default().left.size);
        assert_eq!(l.side_of(TabId::Cheats), Some(DockSide::Left));
        assert_eq!(l.side_of(TabId::Project), Some(DockSide::Left));
        assert_eq!(l.left.active, Some(TabId::Project));

        // F1.
        ui.toggle_mode();
        frame(&ctx, &mut ui, &mut cfg, 1600, 1000, 1.0, 0.9);
        assert_eq!(cfg.ui.layout.mode, UiMode::Play);
    }
}
