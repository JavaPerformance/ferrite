//! The windowed application: winit event loop, input routing, UI glue.
//!
//! The emulation runs on its own thread (see `emu`). This thread handles
//! window events and renders: every time the emulation thread publishes a
//! frame it wakes the event loop, and the newest frame is drawn right away
//! (with FIFO the present then waits for the next vertical blank). Input
//! events are forwarded to the emulation thread immediately; it applies them
//! before the next emulated frame.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalSize};
use winit::event::{DeviceEvent, ElementState, KeyEvent, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{KeyCode, ModifiersState, PhysicalKey};
use winit::window::{CursorGrabMode, Fullscreen, Window, WindowId};

use crate::audio::{self, AudioOutput};
use crate::cli::{Cli, Overrides};
use crate::config::{self, Config, CpuSpeed, DisplaySync, Joystick, Speed, TabId, UiMode};
use crate::emu::{
    BetaFormat, Command, DebugCmd, EmuHandle, EmuSettings, Event, Level, NetCmd, NetConfig, PeriphCmd, RecKind, Status, TapeCmd,
    lock,
};
use crate::input::keyboard::{Change, Keyboard, fire_key};
use crate::screenshot;
use crate::ui::disks::DiskAction;
use crate::ui::netplay::NetAction;
use crate::ui::periph::PeriphAction;
use crate::ui::focus::KeyRoute;
use crate::ui::messages::Note;
use crate::ui::keys::{Chord, Command as Shortcut, Mods};
use crate::ui::{Action, ConfirmAnswer, Ui, UiInput};
use crate::video::{self, FrameInput, Outcome, PxRect, Renderer};

pub(crate) mod automodel;
// Time travel: replay files, who-wrote questions (docs/studio/S4.md).
mod travel;
// The Playtest tab's replays (S5).
mod playtest;

#[derive(Debug, Clone, Copy)]
pub enum UserEvent {
    /// The emulation thread has a new frame or event.
    Wake,
}

const FILE_EXTENSIONS: &[&str] = &[
    "sna", "z80", "slt", "szx", "rzx", "tap", "tzx", "pzx", "csw", "wav", "dsk", "trd", "scl", "fdi", "udi", "mdr", "img",
    "mmc", "hdf", "vhd", "rom", "scr", "pok", "fzr",
];

pub fn run(cli: Cli, cfg: Config, cfg_path: Option<PathBuf>, overrides: Overrides) -> ExitCode {
    let event_loop = match EventLoop::<UserEvent>::with_user_event().build() {
        Ok(e) => e,
        Err(e) => {
            log::error!("cannot open a window: {e}");
            return ExitCode::FAILURE;
        }
    };
    let proxy = event_loop.create_proxy();
    let mut app = App::new(cli, cfg, cfg_path, overrides, proxy);
    if let Err(e) = event_loop.run_app(&mut app) {
        log::error!("event loop: {e}");
        app.exit_code = 1;
    }
    app.shutdown();
    ExitCode::from(app.exit_code)
}

struct TestState {
    /// --frames N (with a window).
    frames: Option<u64>,
    screenshot: Option<PathBuf>,
    exit_after: Option<u64>,
    resize: bool,
    resize_step: u32,
    capture_pending: bool,
    presented: u64,
    /// Presents that showed a newer emulator frame than the previous one.
    presented_new: u64,
    render_ms_total: f64,
    started: Instant,
}

struct App {
    cli: Cli,
    cfg: Config,
    cfg_path: Option<PathBuf>,
    overrides: Overrides,
    cfg_dirty: Option<Instant>,

    window: Option<Arc<Window>>,
    #[cfg(target_os = "linux")]
    wayland_icon: Option<crate::app_icon::wayland::WindowIcon>,
    renderer: Option<Renderer>,
    studio_monitor: Option<(Renderer, Arc<Window>)>,
    renderer_failures: u32,
    egui_ctx: egui::Context,
    egui_state: Option<egui_winit::State>,
    ui: Ui,

    emu: EmuHandle,
    audio: Option<AudioOutput>,
    audio_retry: Instant,
    keyboard: Keyboard,
    mods: ModifiersState,

    mouse_captured: bool,
    mouse_buttons: u8,
    /// Buttons whose press went to a menu (their release goes there too).
    swallowed_buttons: u8,
    /// The mouse as a joystick (U1-17): its stick and bound buttons.
    mouse_ctl: crate::input::mouse_joy::MouseControl,
    /// What was last sent for it (interface, bits, keys).
    mouse_joy_sent: (Option<config::Joystick>, u8, u64),
    /// The clock the mouse joystick runs on.
    mouse_clock: Instant,
    /// "Ctrl+Alt lets go of the pointer" was shown.
    mouse_joy_hint: bool,
    /// Commands from gamepad buttons, run on the next redraw.
    pad_commands: Vec<(Shortcut, bool)>,
    /// The per-game memory (`scope.rs`; not in test runs).
    memory: crate::scope::GameMemory,
    /// Where it is kept (looked up once; none in test runs).
    memory_path: Option<Option<PathBuf>>,
    mouse_accum: (f64, f64),
    cursor_hidden: bool,
    last_cursor_move: Instant,

    fullscreen: bool,
    /// Display sync: frames every `sync_k` vertical blanks (None = off).
    sync_k: Option<u32>,
    watch_printer: bool,
    /// The performance view is watched; the telemetry sent for it.
    watch_perf: bool,
    perf_tel: Option<Option<crate::perf::Telemetry>>,
    /// Pointer position (physical pixels) and trigger, for the light gun.
    pointer: Option<(f64, f64)>,
    gun_trigger: bool,
    sync_check: Instant,
    refresh_hz: Option<f32>,
    /// Refresh rate measured from FIFO-paced presents, and the measurement
    /// in progress (start, presents so far).
    measured_hz: Option<f32>,
    probe: Option<(Instant, u32)>,
    vblanks: u64,
    /// Black frame insertion and the rolling scan (CRT.md 11.8, D9).
    motion: video::motion::Motion,
    motion_epoch: Instant,
    /// The last UI pass's meshes, reused by the presents between frames
    /// under motion (D9), and whether a window event arrived since.
    ui_meshes: Option<(Vec<egui::ClippedPrimitive>, f32)>,
    ui_dirty: bool,
    paused_by_focus: bool,
    occluded: bool,
    title: String,
    file_name: Option<String>,
    /// The file being loaded from the library (or the built-in demo) and its title.
    library_title: Option<(String, String)>,
    /// Machine choice for tapes (app/automodel.rs).
    automodel: automodel::AutoModel,
    /// The library asked for USR 0 mode for the game being loaded (its
    /// ZXDB entry says "load in USR0 mode"), for the toast.
    library_usr0: bool,
    watch: (bool, Option<crate::emu::DebugView>),
    repaint_at: Option<Instant>,
    last_seq: u64,
    fps_count: u32,
    fps_start: Instant,
    display_fps: f32,
    test: TestState,
    /// `--test-pattern`: shown instead of the emulator's framebuffer.
    test_pattern: Option<Vec<u32>>,
    /// The part of the window the picture is laid out in (physical pixels;
    /// the studio's docks have the rest). `None` = the whole window.
    picture_area: Option<PxRect>,
    /// What waits for the answer to the unsaved-media question, and the
    /// media in question.
    confirm_then: Option<(Media, Action)>,
    /// The question was answered: the next check lets the action through.
    confirmed: bool,
    /// The mode at the last frame (entering the studio may enlarge a small window).
    last_mode: UiMode,
    exit_code: u8,
    shut_down: bool,
}

/// Which media an action would take away (unsaved changes are asked about).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Media {
    /// Everything (model change, quit, a new game).
    All,
    Disk(usize),
    Card(usize),
    AllCards,
    Beta(usize),
    AllBeta,
    Mdr(usize),
    AllMdr,
    /// Everything and the editors' unsaved files (quit; U5.0).
    Quit,
    /// The graphics studio's open file (U5.0).
    Graphics,
}

impl App {
    fn new(
        cli: Cli,
        cfg: Config,
        cfg_path: Option<PathBuf>,
        overrides: Overrides,
        proxy: EventLoopProxy<UserEvent>,
    ) -> App {
        let mut cfg = cfg;
        let model = cfg.machine.model();
        let mut ui = Ui::new();
        ui.restore_layout(&mut cfg.ui.layout);
        match cli.ui_mode.as_deref() {
            Some("studio") => cfg.ui.layout.mode = UiMode::Studio,
            Some("play") => cfg.ui.layout.mode = UiMode::Play,
            _ => {}
        }
        let (audio, sink) = if cfg.audio.enabled {
            match audio::open(cfg.audio.volume) {
                Ok((out, sink)) => (Some(out), Some(sink)),
                Err(e) => {
                    log::warn!("no sound: {e}");
                    ui.toast(Level::Warning, format!("No sound ({e}); running on a timer"));
                    (None, None)
                }
            }
        } else {
            log::info!("sound disabled; pacing by timer");
            (None, None)
        };
        let ui_proxy = Mutex::new(proxy.clone());
        let ui_waker: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            let _ = lock(&ui_proxy).send_event(UserEvent::Wake);
        });
        let proxy = Mutex::new(proxy);
        let wake = Box::new(move || {
            let _ = lock(&proxy).send_event(UserEvent::Wake);
        });
        let emu = EmuHandle::spawn(model, cfg.machine_options(), EmuSettings::from_config(&cfg), sink, wake);
        #[cfg(feature = "ai")]
        {
            ui.designer.connect(emu.sender(), ui_waker.clone());
            ui.designer.base_url = cli.ai_base_url.clone();
            ui.designer.autosend = cli.ai_test_send.clone();
        }
        let keyboard = Keyboard::new(
            cfg.input.keyboard_mode,
            cfg.input.keyboard_joystick != Joystick::None,
            fire_key(&cfg.input.fire_key),
        );
        if let Some(n) = cli.frames {
            emu.send(Command::StopAtFrame(n));
        }
        let test = TestState {
            frames: cli.frames,
            screenshot: cli.screenshot.clone(),
            exit_after: cli.exit_after,
            resize: cli.resize_test,
            resize_step: 0,
            capture_pending: false,
            presented: 0,
            presented_new: 0,
            render_ms_total: 0.0,
            started: Instant::now(),
        };
        let test_pattern = cli.test_pattern.then(screenshot::test_pattern);
        if cli.test_ui {
            ui.menu_pinned = true;
        }
        // The Editor's last session (its tabs, U7.0; before tabs: the
        // assembler's file and autosaved buffer) and the symbol files.
        ui.assembler = crate::ui::assembler::Assembler::at_start(&cfg);
        if cli.open_tools {
            ui.open_tab(TabId::Debugger);
            ui.open_tab(TabId::SoundChip);
        }
        #[cfg(feature = "library")]
        {
            ui.library.set_waker(ui_waker.clone());
            ui.library.autoplay = cli.test_library.clone();
            if let Some(d) = &cli.library_cache {
                ui.library.set_cache_dir(d.clone());
            }
        }
        let automodel = automodel::AutoModel::new(ui_waker.clone());
        ui.studio.set_waker(ui_waker);
        ui.music.set_audio(audio.as_ref().map(|a| a.preview.clone()));
        if let Some(p) = cfg.studio.project.clone() {
            let mut c = cfg.clone();
            let _ = ui.project.set_project(&p, &mut c);
        }
        for spec in &cli.studio_image {
            use crate::ui::studio::OpenTarget;
            let (target, p) = match spec.split_once('=') {
                Some(("sprites", p)) => (OpenTarget::SpriteImport, p),
                Some(("tiles", p)) => (OpenTarget::Tiles, p),
                Some(("font", p)) => (OpenTarget::FontImage, p),
                _ => (OpenTarget::Converter, spec.as_str()),
            };
            match std::fs::read(p) {
                Ok(b) => {
                    let mut c = cfg.clone();
                    ui.graphics_file_opened(target, PathBuf::from(p), b, &mut c);
                }
                Err(e) => log::warn!("{p}: {e}"),
            }
        }
        ui.play_demo_pending = cli.play_glimmerwood;
        crate::ui::open_windows(&mut ui, &cli.open_window);
        // Nothing to load: the start screen (Play / Make).
        let (project, _) = crate::cli::split_files(&cli.files);
        // U3: always the first time (no settings file yet), then as the
        // user chose ("Show at start").
        let first_launch = cfg_path.as_ref().is_some_and(|p| !p.exists());
        ui.start = (cli.files.is_empty()
            && !cli.play_glimmerwood
            && cli.host.is_none()
            && cli.join.is_none()
            && !cli.is_test_run()
            && (cfg.ui.start_page || first_launch))
            || cli.open_window.iter().any(|w| w == "start");
        log::info!("start screen at launch: {}", if ui.start { "shown" } else { "not shown (a file, a project, a test run or Show at start off)" });
        if let Some(m) = &project
            && let Err(e) = ui.open_project(m, &mut cfg)
        {
            ui.note(Note::wrap("Couldn't open the project", e));
        }
        if project.is_some() && cli.open_window.last().is_some_and(|w| w == "music" || w.starts_with("music:") || w == "music-play") {
            ui.open_tab(ui.music.selected_view());
        }
        for p in &cfg.ui.symbol_files {
            match std::fs::read_to_string(p)
                .map_err(|e| e.to_string())
                .and_then(|t| crate::symbols::parse_symbol_file(&t))
            {
                Ok(syms) => ui.debug.symbols.set_source(&p.display().to_string(), syms),
                Err(e) => log::warn!("{}: {e}", p.display()),
            }
        }
        let mut app = App {
            fullscreen: cfg.video.fullscreen,
            cli,
            cfg,
            cfg_path,
            overrides,
            cfg_dirty: None,
            window: None,
            #[cfg(target_os = "linux")]
            wayland_icon: None,
            renderer: None,
            studio_monitor: None,
            renderer_failures: 0,
            egui_ctx: egui::Context::default(),
            egui_state: None,
            ui,
            emu,
            audio,
            audio_retry: Instant::now(),
            keyboard,
            mods: ModifiersState::empty(),
            mouse_captured: false,
            mouse_buttons: 0,
            swallowed_buttons: 0,
            mouse_ctl: Default::default(),
            mouse_joy_sent: (None, 0, 0),
            mouse_clock: Instant::now(),
            mouse_joy_hint: false,
            pad_commands: Vec::new(),
            memory: Default::default(),
            memory_path: None,
            mouse_accum: (0.0, 0.0),
            cursor_hidden: false,
            last_cursor_move: Instant::now(),
            occluded: false,
            paused_by_focus: false,
            sync_k: None,
            watch_printer: false,
            watch_perf: false,
            perf_tel: None,
            pointer: None,
            gun_trigger: false,
            sync_check: Instant::now(),
            refresh_hz: None,
            measured_hz: None,
            probe: None,
            vblanks: 0,
            motion: Default::default(),
            motion_epoch: Instant::now(),
            ui_meshes: None,
            ui_dirty: true,
            title: String::new(),
            file_name: None,
            library_title: None,
            automodel,
            library_usr0: false,
            watch: (false, None),
            repaint_at: None,
            last_seq: 0,
            fps_count: 0,
            fps_start: Instant::now(),
            display_fps: 0.0,
            test_pattern,
            test,
            picture_area: None,
            confirm_then: None,
            confirmed: false,
            last_mode: UiMode::Play,
            exit_code: 0,
            shut_down: false,
        };
        app.last_mode = app.cfg.ui.layout.mode;
        app.restore_interfaces();
        let (_, files) = crate::cli::split_files(&app.cli.files);
        for f in files {
            app.open_path(&f);
        }
        if let Some(port) = app.cli.host {
            app.cfg.netplay.port = port;
            app.start_netplay(true, &format!("0.0.0.0:{port}"));
        }
        if let Some(addr) = app.cli.join.clone() {
            app.start_netplay(false, &addr);
        }
        app
    }

    fn is_test(&self) -> bool {
        self.cli.is_test_run()
    }

    /// A game is loading: what was set for the last one goes, and what
    /// the user kept for this one comes back (`scope.rs`). The remembered
    /// machine, if any.
    fn enter_game(&mut self, name: &str, key: String, aliases: Vec<String>) -> Option<zx::Model> {
        let mut cfg = self.cfg.clone();
        let mut model = None;
        if self.ui.scope.next_game(&mut cfg, name, Some(key.clone())) {
            self.ui.scope.aliases = aliases;
            let keys: Vec<String> = std::iter::once(key).chain(self.ui.scope.aliases.iter().cloned()).collect();
            if let Some(p) = self.memory.find(&keys).cloned() {
                model = self.ui.scope.recall(&mut cfg, &p);
            }
        }
        self.apply_config(cfg);
        model
    }

    /// Keep the game's settings in the per-game memory when they changed
    /// (with "Remember for this game" on; forgotten when turned off).
    fn keep_game_memory(&mut self) {
        if self.memory_path.is_none() {
            let path = if self.is_test() { None } else { crate::scope::GameMemory::path() };
            if let Some(p) = &path {
                self.memory = crate::scope::GameMemory::load(p);
            }
            self.memory_path = Some(path);
        }
        if self.memory.keep(&self.ui.scope, &self.cfg)
            && let Some(Some(p)) = &self.memory_path
            && let Err(e) = self.memory.save(p)
        {
            log::warn!("cannot save the per-game memory: {e}");
        }
    }

    fn close_project(&mut self, answer: Option<crate::ui::ConfirmAnswer>) {
        if !self.ui.close_project(&mut self.cfg, answer) {
            return;
        }
        if self.ui.scope.key.as_deref().is_some_and(|key| key.starts_with("project:")) {
            self.keep_game_memory();
            let mut cfg = self.cfg.clone();
            self.ui.scope.reset(&mut cfg);
            self.ui.scope = Default::default();
            self.apply_config(cfg);
        }
        self.save_editor_session();
        self.mark_dirty();
    }

    // ---- window and renderer ----

    fn create_window(&mut self, el: &ActiveEventLoop) -> Result<(), String> {
        let model = self.cfg.machine.model();
        let (mut w, mut h) = video::initial_window_size(&self.cfg, model);
        if self.cfg.ui.layout.mode == UiMode::Studio {
            // Room for the docks, within the screen.
            let (sw, sh) = el
                .primary_monitor()
                .map(|m| {
                    let s = m.size().to_logical::<f64>(m.scale_factor());
                    (s.width as u32, s.height as u32)
                })
                .unwrap_or((1600, 1000));
            w = w.max(1440).min(sw * 9 / 10);
            h = h.max(900).min(sh * 9 / 10);
        }
        let mut attrs = crate::app_icon::window_attributes()
            .with_title("Ferrite")
            .with_inner_size(LogicalSize::new(w as f64, h as f64))
            .with_min_inner_size(LogicalSize::new(176.0, 148.0));
        if self.fullscreen {
            attrs = attrs.with_fullscreen(Some(Fullscreen::Borderless(None)));
        }
        let window = Arc::new(el.create_window(attrs).map_err(|e| format!("cannot create the window: {e}"))?);
        #[cfg(target_os = "linux")]
        {
            self.wayland_icon = crate::app_icon::wayland::WindowIcon::new(el.owned_display_handle());
            if let Some(icon) = &self.wayland_icon { icon.apply(&window); }
        }
        let renderer = self.create_renderer(&window)?;
        let max_tex = 8192;
        let state = egui_winit::State::new(
            self.egui_ctx.clone(),
            egui::ViewportId::ROOT,
            &window,
            Some(window.scale_factor() as f32),
            window.theme(),
            Some(max_tex),
        );
        self.egui_ctx.set_visuals(egui::Visuals::dark());
        crate::ui::style(&self.egui_ctx);
        self.egui_state = Some(state);
        self.renderer = Some(renderer);
        window.request_redraw();
        self.window = Some(window);
        Ok(())
    }

    fn pause_for_window_focus(&mut self, focused: bool) {
        if self.cfg.ui.pause_on_focus_loss && !self.is_test() {
            // Only undo a pause we made ourselves.
            if !focused && !self.emu.status().paused {
                self.paused_by_focus = true;
                self.emu.send(Command::SetPaused(true));
            } else if focused && self.paused_by_focus {
                self.paused_by_focus = false;
                self.emu.send(Command::SetPaused(false));
            }
        }
    }

    fn close_studio_monitor(&mut self) {
        self.studio_monitor = None;
        self.ui.monitor_detached = false;
        self.ui_dirty = true;
        if let Some(w) = &self.window { w.request_redraw(); }
    }

    fn toggle_studio_monitor(&mut self, el: &ActiveEventLoop) {
        if self.studio_monitor.is_some() {
            self.close_studio_monitor();
            return;
        }
        let attrs = crate::app_icon::window_attributes().with_title("Ferrite · Spectrum monitor")
            .with_inner_size(LogicalSize::new(704.0, 592.0)).with_active(false);
        let result = el.create_window(attrs).map_err(|e| e.to_string()).and_then(|w| {
            #[cfg(target_os = "linux")]
            if let Some(icon) = &self.wayland_icon { icon.apply(&w); }
            let renderer = self.create_renderer(&w)?;
            Ok((renderer, Arc::new(w)))
        });
        match result {
            Ok(pair) => {
                pair.1.request_redraw();
                self.studio_monitor = Some(pair);
                self.ui.monitor_detached = true;
                self.ui_dirty = true;
            }
            Err(e) => self.ui.toast(Level::Warning, format!("Cannot open the Spectrum monitor: {e}")),
        }
    }

    fn studio_monitor_event(&mut self, event: WindowEvent) {
        let Some((renderer, window)) = &mut self.studio_monitor else { return };
        match event {
            WindowEvent::CloseRequested => self.close_studio_monitor(),
            WindowEvent::KeyboardInput { event, is_synthetic, .. } => {
                if !is_synthetic || event.state == ElementState::Released {
                    let change = self.keyboard.event(event.physical_key, &event.logical_key, event.state == ElementState::Pressed);
                    self.send_change(change);
                }
            }
            WindowEvent::Focused(focused) => {
                if !focused { self.release_keys(); }
                let app_focused = focused || self.window.as_ref().is_some_and(|w| w.has_focus());
                self.pause_for_window_focus(app_focused);
            }
            WindowEvent::Resized(size) => {
                renderer.resize(size.width, size.height);
                window.request_redraw();
            }
            WindowEvent::RedrawRequested => {
                let display = video::display_settings(&self.cfg, self.emu.status().model);
                let mut framebuffer = |sink: &mut video::FrameSink<'_>| {
                    let frame = lock(&self.emu.shared.frame);
                    sink(&frame.pixels, frame.width, frame.height, frame.seq);
                };
                window.pre_present_notify();
                if let Err(e) = renderer.render(FrameInput {
                    framebuffer: &mut framebuffer, display: &display, area: None, egui: None,
                    readback: false, meta: Default::default(),
                }) {
                    self.close_studio_monitor();
                    self.ui.toast(Level::Warning, format!("Spectrum monitor closed: {e}"));
                }
            }
            _ => {}
        }
    }

    fn create_renderer(&self, window: &Window) -> Result<Renderer, String> {
        use raw_window_handle::{HasDisplayHandle, HasWindowHandle};
        let display = window.display_handle().map_err(|e| e.to_string())?.as_raw();
        let handle = window.window_handle().map_err(|e| e.to_string())?.as_raw();
        let size = window.inner_size();
        let validation = self.cli.validation || cfg!(debug_assertions);
        Renderer::new_window(
            display,
            handle,
            (size.width, size.height),
            self.cfg.video.present_mode,
            &self.cfg.video.gpu,
            validation,
        )
        .map_err(|e| format!("Vulkan: {e}"))
    }

    fn fatal(&mut self, el: &ActiveEventLoop, msg: &str) {
        log::error!("{msg}");
        if !self.is_test() {
            rfd::MessageDialog::new()
                .set_level(rfd::MessageLevel::Error)
                .set_title("Ferrite")
                .set_description(msg)
                .show();
        }
        self.exit_code = 1;
        el.exit();
    }

    // ---- input ----

    fn send_change(&mut self, c: Change) {
        if let Some(k) = c.keys {
            self.emu.send(Command::Keys(k));
        }
        if let Some(j) = c.joy {
            self.emu.send(Command::KeyJoystick(self.cfg.input.keyboard_joystick, j));
        }
    }

    fn release_keys(&mut self) {
        let c = self.keyboard.release_all();
        self.send_change(c);
        self.emu.send(Command::FastForward(false));
        self.emu.send(Command::Rewind(false));
    }

    /// A key from the window: a shortcut, the Spectrum's, or a tool's
    /// (egui has it already). Who gets it is decided by the keyboard
    /// focus model (`ui/focus.rs`) and the shortcut table (`ui/keys.rs`).
    fn key(&mut self, el: &ActiveEventLoop, window: &Window, ke: &KeyEvent) {
        let pressed = ke.state == ElementState::Pressed;
        let PhysicalKey::Code(code) = ke.physical_key else { return };
        if !pressed {
            match code {
                KeyCode::F7 => self.emu.send(Command::FastForward(false)),
                KeyCode::F8 => self.emu.send(Command::Rewind(false)),
                _ => {}
            }
        }
        let chord = Chord::new(code, Mods::from_winit(self.mods));
        let mut cx = {
            let st = self.emu.status();
            self.ui.key_context(&st, &self.cfg.ui.layout)
        };
        cx.alt_is_fire = self.keyboard.joystick && self.keyboard.fire == KeyCode::AltLeft;
        match self.ui.route_key(chord, pressed, ke.repeat, &cx) {
            KeyRoute::Shortcut(c) => {
                if !pressed {
                    // A tap (Alt alone): the key went down to the Spectrum.
                    let change = self.keyboard.event(ke.physical_key, &ke.logical_key, false);
                    self.send_change(change);
                }
                if !self.ui.shortcut(c, &self.cfg.ui.layout) {
                    self.shortcut(el, window, c);
                }
                window.request_redraw();
            }
            KeyRoute::DismissStart => {
                log::info!("start screen closed by a key ({code:?})");
                self.ui.start = false;
                window.request_redraw();
            }
            KeyRoute::Spectrum => {
                let change = self.keyboard.event(ke.physical_key, &ke.logical_key, pressed);
                self.send_change(change);
            }
            KeyRoute::Ui | KeyRoute::Nowhere => {}
        }
    }

    /// A shortcut the UI does not run itself (`Ui::shortcut`).
    fn shortcut(&mut self, el: &ActiveEventLoop, window: &Window, c: Shortcut) {
        let debug = {
            let st = self.emu.status();
            self.ui.debugger_shortcut(c, &st, &self.cfg.ui.layout)
        };
        if let Some(a) = debug {
            self.action(el, window, a);
            return;
        }
        match c {
            Shortcut::NextSlot => {
                self.cfg.ui.quick_slot = self.cfg.ui.quick_slot % config::QUICK_SLOTS + 1;
                self.ui.toast(Level::Info, format!("Quick-save slot {}", self.cfg.ui.quick_slot));
                self.mark_dirty();
            }
            Shortcut::QuickSave => self.action(el, window, Action::QuickSave),
            Shortcut::QuickLoad => self.action(el, window, Action::QuickLoad),
            Shortcut::TapePlay => {
                let (inserted, playing) = {
                    let st = self.emu.status();
                    (st.tape_inserted, st.tape_playing)
                };
                if inserted {
                    self.emu.send(Command::Tape(if playing { TapeCmd::Stop } else { TapeCmd::Play }));
                    self.ui.toast(Level::Info, if playing { "Tape stopped" } else { "Tape playing" });
                } else {
                    self.ui.toast(Level::Info, "No tape inserted");
                }
            }
            Shortcut::Nmi => self.emu.send(Command::Periph(PeriphCmd::DivmmcNmi)),
            Shortcut::FastForwardToggle => self.emu.send(Command::ToggleFastForward),
            Shortcut::FastForward => self.emu.send(Command::FastForward(true)),
            Shortcut::Rewind => self.emu.send(Command::Rewind(true)),
            Shortcut::RewindFrame => self.emu.send(Command::RewindFrame),
            Shortcut::Turbo => self.action(el, window, Action::ToggleTurbo),
            Shortcut::Pause => self.emu.send(Command::TogglePause),
            Shortcut::Reset => self.action(el, window, Action::Reset { hard: false }),
            Shortcut::HardReset => self.action(el, window, Action::Reset { hard: true }),
            Shortcut::Fullscreen => self.toggle_fullscreen(window),
            Shortcut::Statistics => {
                self.cfg.video.show_stats = !self.cfg.video.show_stats;
                self.mark_dirty();
            }
            Shortcut::Screenshot => self.action(el, window, Action::Screenshot),
            Shortcut::Open => self.action(el, window, Action::Open),
            Shortcut::SaveSnapshot => self.action(el, window, Action::SaveSnapshot),
            // macOS: ⌘S without the assembler on screen.
            Shortcut::Save if cfg!(target_os = "macos") => self.action(el, window, Action::SaveSnapshot),
            Shortcut::Quit => self.action(el, window, Action::Quit),
            _ => {}
        }
    }

    /// Turbo on/off: between real speed and the last turbo speed used.
    fn toggle_turbo(&mut self) {
        let mut cfg = self.cfg.clone();
        cfg.machine.cpu_speed =
            if cfg.machine.cpu_speed == CpuSpeed::Real { cfg.machine.turbo_speed } else { CpuSpeed::Real };
        let label = cfg.machine.cpu_speed.label();
        let multiplier = cfg.machine.cpu_speed.multiplier().unwrap_or(2);
        self.apply_config(cfg);
        self.ui.toast(Level::Info, format!("CPU speed: {label}"));
        // S2.1: a beam-racing program says so.
        let why = crate::turbo_warning::beam_racing(&self.ui.debug.symbols, self.ui.project.beam_racing());
        if let Some(w) = crate::turbo_warning::warning(multiplier, why) {
            self.ui.toast(Level::Warning, w);
        }
    }

    /// Decide whether frames follow the display's vertical blank: FIFO,
    /// visible, and a refresh of 49-51 Hz or a multiple (one frame every
    /// `k` blanks). Re-checked every second (the window may change monitor).
    fn update_display_sync(&mut self, window: &Window) {
        let now = Instant::now();
        if now < self.sync_check {
            return;
        }
        self.sync_check = now + Duration::from_secs(1);
        let reported = window.current_monitor().and_then(|m| m.refresh_rate_millihertz()).map(|m| m as f32 / 1000.0);
        let fifo = self.renderer.as_ref().and_then(|r| r.present_mode()) == Some(ash::vk::PresentModeKHR::FIFO);
        // Some platforms (e.g. Wayland) do not report the rate: measure it
        // by presenting continuously for a moment (FIFO paces the loop).
        if reported.is_none() && self.measured_hz.is_none() && self.probe.is_none() && fifo && !self.occluded {
            self.probe = Some((now, 0));
            window.request_redraw();
        }
        self.refresh_hz = reported.or(self.measured_hz);
        let k = match self.cli.force_display_sync {
            Some(k) => Some(k),
            None if self.cfg.video.sync_to_display == DisplaySync::Auto => self.refresh_hz.and_then(sync_divider),
            None => None,
        };
        let k = k.filter(|_| fifo && !self.occluded);
        if k != self.sync_k {
            match k {
                Some(k) => log::info!(
                    "display sync on: one frame every {k} vertical blank(s) ({} Hz)",
                    self.refresh_hz.map_or("?".into(), |r| format!("{r:.2}"))
                ),
                None if self.sync_k.is_some() => log::info!("display sync off"),
                None => {}
            }
            self.sync_k = k;
            self.emu.send(Command::DisplaySync(k));
        }
    }

    /// Entering the studio in a small window: make room for the docks
    /// (within the screen; not when maximised or fullscreen).
    fn fit_studio(&mut self, window: &Window) {
        if self.fullscreen || window.is_maximized() || self.is_test() {
            return;
        }
        let scale = window.scale_factor();
        let now = window.inner_size().to_logical::<f64>(scale);
        let (sw, sh) = window
            .current_monitor()
            .map(|m| {
                let s = m.size().to_logical::<f64>(m.scale_factor());
                (s.width, s.height)
            })
            .unwrap_or((1600.0, 1000.0));
        let want_w = now.width.max(1440.0).min(sw * 0.9);
        let want_h = now.height.max(900.0).min(sh * 0.9);
        if (want_w > now.width + 1.0 || want_h > now.height + 1.0)
            && let Some(size) = window.request_inner_size(LogicalSize::new(want_w, want_h))
            && let Some(r) = &mut self.renderer
        {
            r.resize(size.width, size.height);
        }
    }

    fn toggle_fullscreen(&mut self, window: &Window) {
        self.fullscreen = !self.fullscreen;
        window.set_fullscreen(self.fullscreen.then_some(Fullscreen::Borderless(None)));
        self.cfg.video.fullscreen = self.fullscreen;
        self.mark_dirty();
    }

    fn capture_mouse(&mut self, window: &Window) {
        if self.mouse_captured {
            return;
        }
        let ok = window
            .set_cursor_grab(CursorGrabMode::Locked)
            .or_else(|_| window.set_cursor_grab(CursorGrabMode::Confined))
            .is_ok();
        if ok {
            let joystick = self.cfg.input.mouse_joystick;
            let position = joystick && self.cfg.input.mouse_joy_style == crate::input::mouse_joy::Style::Position;
            if position {
                // The pointer is the stick: it stays in the window and in view.
                let _ = window.set_cursor_grab(CursorGrabMode::Confined);
            } else {
                window.set_cursor_visible(false);
            }
            self.mouse_captured = true;
            self.mouse_accum = (0.0, 0.0);
            self.mouse_ctl.joy.centre();
            if !joystick {
                self.ui.toast(Level::Info, "Mouse captured for the Kempston mouse (Ctrl+Alt releases)");
            } else if !self.mouse_joy_hint {
                self.mouse_joy_hint = true;
                self.ui.toast(
                    Level::Info,
                    "The mouse is the joystick now. Ctrl+Alt lets go of the pointer; Alt or Ctrl+right-click opens the menus",
                );
            }
        } else {
            self.ui.toast(Level::Warning, "Cannot capture the mouse on this system");
        }
    }

    fn release_mouse(&mut self, window: &Window) {
        if self.mouse_captured {
            let _ = window.set_cursor_grab(CursorGrabMode::None);
            window.set_cursor_visible(true);
            self.mouse_captured = false;
            self.mouse_buttons = 0;
            self.emu.send(Command::Mouse { dx: 0, dy: 0, buttons: 0 });
            // The mouse joystick lets go: centred, nothing held.
            for (c, _) in self.mouse_ctl.release() {
                self.held_command(c, false);
            }
        }
    }

    /// A held command (Rewind, Fast-forward) from a bound button.
    fn held_command(&mut self, c: Shortcut, on: bool) {
        match c {
            Shortcut::Rewind => self.emu.send(Command::Rewind(on)),
            Shortcut::FastForward => self.emu.send(Command::FastForward(on)),
            _ => {}
        }
    }

    /// A command from a bound mouse or pad button: a held one lasts while
    /// the button is down; others run on the press.
    fn bound_command(&mut self, el: &ActiveEventLoop, window: &Window, c: Shortcut, pressed: bool) {
        if crate::input::bindings::held(c) {
            self.held_command(c, pressed);
        } else if pressed && !self.ui.shortcut(c, &self.cfg.ui.layout) {
            self.shortcut(el, window, c);
        }
        window.request_redraw();
    }

    /// The mouse joystick's state to the machine, when it changed.
    fn send_mouse_joystick(&mut self) {
        let input = &self.cfg.input;
        let st = if input.mouse_joystick && self.mouse_captured && !self.ui.mouse_blocked {
            self.mouse_ctl.configure(input);
            self.mouse_ctl.tick(self.mouse_clock.elapsed().as_secs_f64())
        } else {
            Default::default()
        };
        let now = (input.mouse_joy_interface, st.joy, st.keys);
        if now != self.mouse_joy_sent {
            self.mouse_joy_sent = now;
            self.emu.send(Command::MouseJoystick { joystick: now.0, bits: now.1, keys: now.2 });
        }
    }

    fn display_scale(&self) -> f64 {
        let Some(pic) = self.picture_px(self.cfg.machine.model()) else { return 1.0 };
        let ch = video::display_settings(&self.cfg, self.cfg.machine.model()).crop[3];
        (pic.h as f64 / ch as f64).max(0.1)
    }

    /// The picture's rectangle in the window (physical pixels): letterboxed
    /// in the area the docks leave (all of it in play mode). The Vulkan
    /// viewport, the light gun, the mouse and the overlays all use this.
    fn picture_px(&self, model: zx::Model) -> Option<PxRect> {
        let (w, h) = self.renderer.as_ref()?.extent()?;
        let area = self.picture_area.map_or(PxRect::full(w, h), |a| a.clamp_to(w, h));
        let area = if area.w == 0 || area.h == 0 { PxRect::full(w, h) } else { area };
        Some(video::letterbox_in(area, &video::display_settings(&self.cfg, model)))
    }

    /// The pointer is over the picture.
    fn pointer_on_picture(&self) -> bool {
        match (self.pointer, self.picture_px(self.cfg.machine.model())) {
            (Some((x, y)), Some(p)) => p.contains(x, y),
            _ => false,
        }
    }

    // ---- files and actions ----

    fn mark_dirty(&mut self) {
        self.cfg_dirty.get_or_insert_with(Instant::now);
    }

    /// Load bytes that did not come from a file the user picked (library
    /// downloads, the built-in demo): disks of the Beta 128 go to drive A, the rest to the machine.
    fn load_bytes(&mut self, name: String, data: Vec<u8>) {
        let lower = name.to_lowercase();
        if lower.ends_with(".pok") {
            self.emu.send(Command::LoadCheats { name, data });
            self.ui.open_tab(TabId::Cheats);
        } else if lower.ends_with(".trd") || lower.ends_with(".scl") {
            if self.emu.status().beta.is_some() {
                self.emu.send(Command::Periph(PeriphCmd::BetaInsert { drive: 0, name, data }));
            } else {
                self.ui.note(
                    Note::warning(format!("Couldn't insert {name}: TR-DOS disks need the Beta 128"))
                        .action("Set up the Beta 128", Action::ShowTab(TabId::Beta)),
                );
            }
        } else {
            self.file_name = Some(name.clone());
            self.emu.send(Command::LoadFile { name, data });
        }
    }

    /// Set the machine up as the library recommends, then load the game.
    /// What the library sets is for this game only (`scope.rs`): the saved
    /// settings keep the user's values.
    #[cfg(feature = "library")]
    fn library_play(&mut self, el: &ActiveEventLoop, window: &Window, req: crate::ui::library::PlayRequest) {
        use crate::library::Fix;
        use crate::scope::{Setting as S, Source, Value as V};
        let mut cfg = self.cfg.clone();
        if let Some(m) = req.model
            && m != self.emu.status().model
        {
            if !self.confirm(Media::All, "switching the machine", Action::LibraryPlay(Box::new(req.clone()))) {
                return;
            }
            self.emu.send(Command::SetModel(m));
        }
        let key = if req.item.id.is_empty() { crate::scope::file_key(&req.name) } else { format!("zxdb:{}", req.item.id) };
        self.keep_game_memory();
        self.ui.scope.next_game(&mut cfg, &req.name, Some(key.clone()));
        if let Some(m) = req.model {
            self.ui.scope.set(&mut cfg, S::Model, V::Model(m.id().to_string()), Source::Library);
        }
        let (controls, instructions) = self.ui.library.controls_of(&req.item.id);
        self.ui.controls.game = crate::ui::controls::Game::Library {
            id: req.item.id.clone(),
            title: req.item.title.clone(),
            controls,
            joystick: req.joystick,
            instructions,
        };
        // The per-gamepad choices are the user's: kept (H4).
        if let Some(j) = req.joystick {
            self.ui.scope.set(&mut cfg, S::GamepadJoystick, V::Joystick(j), Source::Library);
            self.ui.scope.set(&mut cfg, S::KeyboardJoystick, V::Joystick(j), Source::Library);
        }
        let mut later = Vec::new();
        for f in &req.fixes {
            let on = match f {
                Fix::KempstonMouse => Some(S::KempstonMouse),
                Fix::AyOn48k => Some(S::AyOn48k),
                Fix::TurboSound => Some(S::TurboSound),
                Fix::Specdrum => Some(S::Specdrum),
                Fix::UlaPlus => Some(S::Ulaplus),
                _ => None,
            };
            if let Some(s) = on {
                self.ui.scope.set(&mut cfg, s, V::Bool(true), Source::Library);
            }
            match f {
                Fix::KempstonMouse | Fix::AyOn48k | Fix::TurboSound | Fix::Specdrum | Fix::UlaPlus => {}
                Fix::Interface1 if self.emu.status().if1.is_none() => {
                    if cfg.if1.rom.is_some() {
                        later.push(Action::Periph(PeriphAction::AttachIf1));
                    } else {
                        self.ui.periph.if1_open = true;
                        self.ui.toast(Level::Warning, "This game needs an Interface 1: choose its ROM first");
                    }
                }
                Fix::Printer if self.emu.status().printer.is_none() => {
                    later.push(Action::Periph(PeriphAction::AttachPrinter { alphacom: false }))
                }
                Fix::LightGun if self.emu.status().light_gun.is_none() => {
                    later.push(Action::Periph(PeriphAction::LightGun(Some(zx::peripherals::LightGunKind::ALL[0]))))
                }
                Fix::BetaDisk if self.emu.status().beta.is_none() => {
                    if cfg.beta.rom.is_some() {
                        later.push(Action::Disk(DiskAction::AttachBeta));
                    } else {
                        self.ui.disks.beta_open = true;
                        self.ui.toast(Level::Warning, "This game needs the Beta 128: choose a TR-DOS ROM first");
                    }
                }
                _ => {}
            }
        }
        // What the user kept for the game wins over the record.
        if let Some(p) = self.memory.games.get(&key).cloned()
            && let Some(m) = self.ui.scope.recall(&mut cfg, &p)
            && Some(m) != req.model
        {
            self.emu.send(Command::SetModel(m));
        }
        self.apply_config(cfg);
        for a in later {
            self.action(el, window, a);
        }
        let lower = req.name.to_lowercase();
        if (lower.ends_with(".trd") || lower.ends_with(".scl")) && self.emu.status().beta.is_none() {
            // Attached just now: the status follows a moment later.
            if self.cfg.beta.rom.is_some() && req.fixes.contains(&Fix::BetaDisk) {
                self.emu.send(Command::Periph(PeriphCmd::BetaInsert { drive: 0, name: req.name, data: req.data }));
                self.file_name = Some(req.item.title.clone());
                return;
            }
        }
        self.library_title = Some((req.name.clone(), req.item.title.clone()));
        self.library_usr0 = req.fixes.contains(&Fix::Usr0);
        if self.library_usr0 {
            self.emu.send(Command::TapeModeOnce(zx::Tape128Mode::Usr0));
        }
        self.automodel_note(&req.name, &req.data, req.model);
        self.load_bytes(req.name, req.data);
        self.ui.toast(Level::Info, format!("Playing {}", req.item.title));
    }

    /// A file of the Library's folders: as File > Open, or for a zip's
    /// member, its bytes through the same detection and game memory.
    #[cfg(feature = "library")]
    fn open_local(&mut self, path: &Path, member: Option<&str>) {
        let Some(member) = member.filter(|m| !m.is_empty()) else {
            self.open_path(path);
            return;
        };
        let file = crate::folders::LocalFile {
            rel: path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
            member: Some(member.to_string()),
            size: 0,
            mtime: 0,
            unpacked: None,
        };
        let dir = path.parent().unwrap_or(Path::new("."));
        match crate::folders::read_file(dir, &file) {
            Ok((name, data)) => {
                let lower = name.to_lowercase();
                if lower.ends_with(".trd") || lower.ends_with(".scl") || lower.ends_with(".mdr") {
                    self.load_bytes(name, data);
                    return;
                }
                self.ui.controls.game = crate::ui::controls::Game::File(name.clone());
                self.keep_game_memory();
                let remembered =
                    self.enter_game(&name, crate::scope::content_key(&data), vec![crate::scope::file_key(&name)]);
                if let Some(m) = remembered {
                    if m != self.emu.status().model {
                        self.emu.send(Command::SetModel(m));
                    }
                    self.automodel_note(&name, &data, Some(m));
                    self.file_name = Some(name.clone());
                    self.emu.send(Command::LoadFile { name, data });
                } else if let Some((name, data)) = self.automodel_load(name, data, Some(path)) {
                    self.file_name = Some(name.clone());
                    self.emu.send(Command::LoadFile { name, data });
                }
                self.cfg.add_recent(path);
                self.mark_dirty();
            }
            Err(e) => self.ui.toast(Level::Error, e),
        }
    }

    fn open_path(&mut self, path: &Path) {
        let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase());
        // Session replays (S4).
        if ext.as_deref() == Some(zx_history::file::EXTENSION) {
            self.open_replay(path);
            return;
        }
        if ext.as_deref() == Some("pok") {
            self.load_cheats(path);
            self.ui.open_tab(TabId::Cheats);
            return;
        }
        if let Some(m) = crate::cli::project_path(path) {
            if let Err(e) = self.ui.open_project(&m, &mut self.cfg) {
                self.ui.note(Note::wrap("Couldn't open the project", e));
            }
            self.mark_dirty();
            return;
        }
        // Microdrive cartridges go into drive 1 of the Interface 1.
        if ext.as_deref() == Some("mdr") {
            if self.emu.status().if1.is_some() {
                self.insert_mdr(1, path);
            } else {
                self.ui.toast(
                    Level::Warning,
                    "Microdrive cartridges need an Interface 1 (Machine > Hardware > Interface 1…)",
                );
            }
            return;
        }
        // SD card images go into the DivMMC.
        if matches!(ext.as_deref(), Some("img" | "mmc" | "hdf" | "vhd")) {
            if self.emu.status().divmmc.is_some() {
                self.insert_card(0, path);
            } else {
                self.ui.note(
                    Note::warning("Couldn't insert the SD card image: it needs a DivMMC")
                        .action("Set up the DivMMC", Action::ShowTab(TabId::Divmmc)),
                );
            }
            return;
        }
        match std::fs::read(path) {
            Ok(data) => {
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                if !matches!(ext.as_deref(), Some("scr" | "rom")) {
                    self.ui.controls.game = crate::ui::controls::Game::File(name.clone());
                }
                // Another game: what was set for the last one goes; what
                // the user kept for this one comes back, its machine too
                // (it decides, as a library record does).
                let remembered = if matches!(ext.as_deref(), Some("scr" | "rom")) {
                    None
                } else {
                    self.keep_game_memory();
                    // By its contents (a renamed copy too), then its name
                    // (the other side of a tape, older profiles).
                    self.enter_game(&name, crate::scope::content_key(&data), vec![crate::scope::file_key(&name)])
                };
                if let Some(m) = remembered {
                    if m != self.emu.status().model {
                        self.emu.send(Command::SetModel(m));
                    }
                    self.automodel_note(&name, &data, Some(m));
                    self.emu.send(Command::LoadFile { name, data });
                } else if let Some((name, data)) = self.automodel_load(name, data, Some(path)) {
                    // A tape may wait for machine choice (app/automodel.rs).
                    self.emu.send(Command::LoadFile { name, data });
                }
                self.cfg.add_recent(path);
                self.mark_dirty();
                // Cheats with the same name next to the game.
                for e in ["pok", "POK", "Pok"] {
                    let pok = path.with_extension(e);
                    if pok.is_file() {
                        self.load_cheats(&pok);
                        break;
                    }
                }
            }
            Err(e) => self.ui.note(Note::failed("open", path, e)),
        }
    }

    /// Save dialog for a drive's image; true if a save was requested.
    fn save_disk_dialog(&mut self, window: &Window, drive: usize) -> bool {
        let name = self.emu.status().disks.as_ref().and_then(|d| d[drive].name.clone());
        let picked = self
            .file_dialog(window)
            .set_file_name(name.unwrap_or_else(|| "disk.dsk".into()))
            .add_filter("+3 disk image", &["dsk"])
            .save_file();
        match picked {
            Some(mut p) => {
                if p.extension().is_none() {
                    p.set_extension("dsk");
                }
                self.emu.send(Command::DiskSave { drive, path: p });
                true
            }
            None => false,
        }
    }

    /// The media among `which` with changes nobody saved: how to call them,
    /// and which one each is.
    fn unsaved(&self, which: Media) -> Vec<(String, Media)> {
        let st = self.emu.status();
        let all = which == Media::All || which == Media::Quit;
        let mut out = Vec::new();
        // U5.0: the graphics studio's file, when quitting.
        if which == Media::Quit
            && let Some(name) = self.ui.studio.gfx.unsaved()
        {
            out.push((format!("The graphics file {name}"), Media::Graphics));
        }
        if let Some(d) = &st.disks {
            for (drive, disk) in d.iter().enumerate() {
                if (all || which == Media::Disk(drive)) && disk.inserted && disk.modified {
                    let name = disk.name.clone().unwrap_or_else(|| "untitled".into());
                    out.push((
                        format!("The disk in drive {} ({name})", crate::emu::drive_name(drive)),
                        Media::Disk(drive),
                    ));
                }
            }
        }
        if let Some(d) = &st.divmmc {
            for slot in 0..2 {
                if (all || which == Media::AllCards || which == Media::Card(slot))
                    && let Some(c) = d.cards[slot].as_ref().filter(|c| c.modified)
                {
                    out.push((format!("The SD card in slot {slot} ({})", c.name), Media::Card(slot)));
                }
            }
        }
        if let Some(b) = &st.beta {
            for drive in 0..4 {
                if (all || which == Media::AllBeta || which == Media::Beta(drive))
                    && let Some(d) = b.drives[drive].as_ref().filter(|d| d.modified)
                {
                    let n = crate::emu::beta_drive_name(drive);
                    out.push((format!("The disk in drive {n} ({})", d.name), Media::Beta(drive)));
                }
            }
        }
        if let Some(i) = &st.if1 {
            for drive in 1..=8 {
                if (all || which == Media::AllMdr || which == Media::Mdr(drive))
                    && let Some((name, true)) = &i.drives[drive - 1]
                {
                    out.push((format!("The cartridge in Microdrive {drive} ({name})"), Media::Mdr(drive)));
                }
            }
        }
        out
    }

    /// Before `then` takes media away: true when none of them has unsaved
    /// changes (or the question was just answered). Otherwise the question
    /// goes up (centred, above everything; the app keeps running) and
    /// `then` runs once it is answered.
    fn confirm(&mut self, which: Media, what: &str, then: Action) -> bool {
        if self.is_test() || std::mem::take(&mut self.confirmed) {
            return true;
        }
        let items = self.unsaved(which);
        if items.is_empty() {
            return true;
        }
        self.ui.confirm =
            Some(crate::ui::Confirm { what: what.to_string(), items: items.into_iter().map(|(t, _)| t).collect() });
        self.confirm_then = Some((which, then));
        false
    }

    fn answer_confirm(&mut self, el: &ActiveEventLoop, window: &Window, answer: ConfirmAnswer) {
        let Some((which, then)) = self.confirm_then.take() else { return };
        let _beta_hold;
        match answer {
            ConfirmAnswer::Cancel => return,
            ConfirmAnswer::Discard => {}
            ConfirmAnswer::SaveAll => {
                if matches!(which, Media::All | Media::Quit | Media::AllBeta | Media::Beta(_))
                    && self.emu.status().beta.is_some()
                {
                    let Some(hold) = self.emu.hold_for_beta_save() else { return };
                    _beta_hold = hold;
                }
                for (_, m) in self.unsaved(which) {
                    let saved = match m {
                        Media::Disk(d) => self.save_disk_dialog(window, d),
                        Media::Card(s) => {
                            let name = self.card_name(s);
                            self.save_card(window, s, &name)
                        }
                        Media::Beta(d) => {
                            let name = self.beta_name(d);
                            self.beta_save_dialog(window, d, &name, BetaFormat::Udi)
                                .is_some_and(|done| done.recv() == Ok(true))
                        }
                        Media::Mdr(d) => {
                            let name = self.mdr_name(d);
                            self.save_mdr(window, d, &name)
                        }
                        Media::Graphics => self.ui.studio.gfx.save_now(),
                        _ => true,
                    };
                    // A save dialog cancelled: so is the action.
                    if !saved {
                        return;
                    }
                }
            }
        }
        self.confirmed = true;
        self.action(el, window, then);
        self.confirmed = false;
    }

    fn card_name(&self, slot: usize) -> String {
        let st = self.emu.status();
        st.divmmc
            .as_ref()
            .and_then(|d| d.cards[slot].as_ref().map(|c| c.name.clone()))
            .unwrap_or_else(|| "card.img".into())
    }

    fn beta_name(&self, drive: usize) -> String {
        let st = self.emu.status();
        st.beta
            .as_ref()
            .and_then(|b| b.drives[drive].as_ref().map(|d| d.name.clone()))
            .unwrap_or_else(|| "disk.trd".into())
    }

    fn save_dialog(&self, window: &Window, name: &str, filter: &str, exts: &[&str]) -> Option<PathBuf> {
        self.file_dialog(window).set_file_name(name).add_filter(filter, exts).save_file()
    }

    fn save_card(&mut self, window: &Window, slot: usize, name: &str) -> bool {
        match self.save_dialog(window, name, "SD card image", &["img", "mmc", "hdf", "vhd"]) {
            Some(path) => {
                self.emu.send(Command::Periph(PeriphCmd::SaveCard { slot, path }));
                true
            }
            None => false,
        }
    }

    fn beta_save_dialog(&mut self, window: &Window, drive: usize, name: &str, format: BetaFormat) -> Option<std::sync::mpsc::Receiver<bool>> {
        let ext = format.extension();
        let label = match format {
            BetaFormat::Udi => "UDI disk with track data",
            BetaFormat::Trd => "TR-DOS sectors",
        };
        let name = Path::new(name).with_extension(ext).display().to_string();
        let selected = self.save_dialog(window, &name, label, &[ext])?;
        match format.destination(selected) {
            Ok(path) => Some(self.emu.save_beta(drive, path, format)),
            Err(error) => {
                self.ui.toast(Level::Error, error);
                None
            }
        }
    }

    /// Attach the DivMMC / Beta 128 as configured (at start).
    fn restore_interfaces(&mut self) {
        let d = self.cfg.divmmc.clone();
        if d.enabled
            && let Some(fw) = &d.firmware
        {
            match std::fs::read(fw) {
                Ok(firmware) => {
                    self.emu.send(Command::Periph(PeriphCmd::AttachDivmmc { firmware, ram_kb: d.ram_kb }));
                    self.emu.send(Command::Periph(PeriphCmd::BasicRomOnly(d.basic_rom_only)));
                    if let Some(card) = &d.card {
                        match std::fs::read(card) {
                            Ok(image) => {
                                let name =
                                    card.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                                self.emu.send(Command::Periph(PeriphCmd::InsertCard { slot: 0, name, image }));
                            }
                            Err(e) => log::warn!("{}: {e}", card.display()),
                        }
                    }
                }
                Err(e) => self.ui.toast(Level::Warning, format!("DivMMC firmware {}: {e}", fw.display())),
            }
        }
        let i = self.cfg.if1.clone();
        if i.enabled
            && let Some(rom) = &i.rom
        {
            match std::fs::read(rom) {
                Ok(rom) => self.emu.send(Command::Periph(PeriphCmd::AttachIf1(rom))),
                Err(e) => self.ui.toast(Level::Warning, format!("Interface 1 ROM {}: {e}", rom.display())),
            }
        }
        if self.cfg.printer.enabled {
            self.emu.send(Command::Periph(PeriphCmd::AttachPrinter { alphacom: self.cfg.printer.alphacom }));
        }
        if let Some(name) = &self.cfg.light_gun
            && let Some(k) = zx::peripherals::LightGunKind::ALL.into_iter().find(|k| k.name() == name)
        {
            self.emu.send(Command::Periph(PeriphCmd::LightGun(Some(k))));
        }
        let b = self.cfg.beta.clone();
        if b.enabled
            && let Some(rom) = &b.rom
        {
            match std::fs::read(rom) {
                Ok(rom) => self.emu.send(Command::Periph(PeriphCmd::AttachBeta { rom, autoboot: b.autoboot })),
                Err(e) => self.ui.toast(Level::Warning, format!("TR-DOS ROM {}: {e}", rom.display())),
            }
        }
    }

    fn disk_action(&mut self, window: &Window, a: DiskAction) {
        let periph = |c: PeriphCmd| Command::Periph(c);
        match a {
            DiskAction::ChooseFirmware => {
                if let Some(p) =
                    self.file_dialog(window).add_filter("esxDOS firmware (ESXMMC.BIN)", &["bin", "rom"]).pick_file()
                {
                    self.cfg.divmmc.firmware = Some(p);
                    self.mark_dirty();
                }
            }
            DiskAction::AttachDivmmc => {
                let Some(fw) = self.cfg.divmmc.firmware.clone() else { return };
                match std::fs::read(&fw) {
                    Ok(firmware) => {
                        self.emu.send(periph(PeriphCmd::AttachDivmmc { firmware, ram_kb: self.cfg.divmmc.ram_kb }));
                        self.emu.send(periph(PeriphCmd::BasicRomOnly(self.cfg.divmmc.basic_rom_only)));
                        self.cfg.divmmc.enabled = true;
                        self.mark_dirty();
                    }
                    Err(e) => self.ui.note(Note::failed("load the DivMMC firmware", &fw, e)),
                }
            }
            DiskAction::DetachDivmmc => {
                if self.confirm(Media::AllCards, "detaching the DivMMC", Action::Disk(DiskAction::DetachDivmmc)) {
                    self.emu.send(periph(PeriphCmd::DetachDivmmc));
                    self.cfg.divmmc.enabled = false;
                    self.mark_dirty();
                }
            }
            DiskAction::InsertCard(slot) => {
                let picked = self
                    .file_dialog(window)
                    .add_filter("SD card images", &["img", "mmc", "hdf", "vhd", "bin"])
                    .add_filter("All files", &["*"])
                    .pick_file();
                if let Some(p) = picked {
                    self.insert_card(slot, &p);
                }
            }
            DiskAction::CardFromFolder { slot, size_mb } => {
                let Some(dir) = rfd::FileDialog::new().set_parent(window).pick_folder() else { return };
                // Reading and formatting can take a while: do it off the UI thread.
                let tx = self.emu.sender();
                let shared = self.emu.shared.clone();
                self.ui.toast(Level::Info, format!("Making a {size_mb} MB card from {}…", dir.display()));
                std::thread::spawn(move || {
                    let mut files = Vec::new();
                    collect_files(&dir, &dir, &mut files);
                    let name = format!(
                        "{}.img",
                        dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "card".into())
                    );
                    match zx::divmmc::fat::card_image(&files, size_mb) {
                        Ok(image) => {
                            let _ = tx.send(Command::Periph(PeriphCmd::InsertCard { slot, name, image }));
                        }
                        Err(e) => crate::emu::post_message(&shared, Level::Error, format!("Cannot make the card: {e}")),
                    }
                });
            }
            DiskAction::SaveCard(slot) => {
                let name = self.card_name(slot);
                self.save_card(window, slot, &name);
            }
            DiskAction::EjectCard(slot) => {
                if self.confirm(Media::Card(slot), "ejecting the card", Action::Disk(DiskAction::EjectCard(slot))) {
                    self.emu.send(periph(PeriphCmd::EjectCard(slot)));
                    if slot == 0 {
                        self.cfg.divmmc.card = None;
                        self.mark_dirty();
                    }
                }
            }
            DiskAction::Nmi => self.emu.send(periph(PeriphCmd::DivmmcNmi)),
            DiskAction::ChooseTrdosRom => {
                if let Some(p) = self.file_dialog(window).add_filter("TR-DOS ROM (16 KB)", &["rom", "bin"]).pick_file()
                {
                    self.cfg.beta.rom = Some(p);
                    self.mark_dirty();
                }
            }
            DiskAction::AttachBeta => {
                let Some(rom) = self.cfg.beta.rom.clone() else { return };
                match std::fs::read(&rom) {
                    Ok(data) => {
                        self.emu.send(periph(PeriphCmd::AttachBeta { rom: data, autoboot: self.cfg.beta.autoboot }));
                        self.cfg.beta.enabled = true;
                        self.mark_dirty();
                    }
                    Err(e) => self.ui.note(Note::failed("load the Beta 128 ROM", &rom, e)),
                }
            }
            DiskAction::DetachBeta => {
                if self.confirm(Media::AllBeta, "detaching the Beta 128", Action::Disk(DiskAction::DetachBeta)) {
                    self.emu.send(periph(PeriphCmd::DetachBeta));
                    self.cfg.beta.enabled = false;
                    self.mark_dirty();
                }
            }
            DiskAction::BetaInsert(drive) => {
                let picked =
                    self.file_dialog(window).add_filter("TR-DOS disks", &["trd", "scl", "fdi", "udi"]).pick_file();
                if let Some(p) = picked {
                    match std::fs::read(&p) {
                        Ok(data) => {
                            let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                            self.emu.send(periph(PeriphCmd::BetaInsert { drive, name, data }));
                        }
                        Err(e) => self.ui.note(Note::failed("open the disk", &p, e)),
                    }
                }
            }
            DiskAction::BetaSave(drive) | DiskAction::BetaExportTrd(drive) => {
                let format = if matches!(a, DiskAction::BetaExportTrd(_)) { BetaFormat::Trd } else { BetaFormat::Udi };
                let name = self.beta_name(drive);
                self.beta_save_dialog(window, drive, &name, format);
            }
            DiskAction::BetaEject(drive) => {
                if self.confirm(Media::Beta(drive), "ejecting the disk", Action::Disk(DiskAction::BetaEject(drive))) {
                    self.emu.send(periph(PeriphCmd::BetaEject(drive)));
                }
            }
            DiskAction::BetaMagic => self.emu.send(periph(PeriphCmd::BetaMagic)),
        }
    }

    fn periph_action(&mut self, window: &Window, a: PeriphAction) {
        let periph = |c: PeriphCmd| Command::Periph(c);
        match a {
            PeriphAction::ChooseIf1Rom => {
                if let Some(p) =
                    self.file_dialog(window).add_filter("Interface 1 ROM (8 KB)", &["rom", "bin"]).pick_file()
                {
                    self.cfg.if1.rom = Some(p);
                    self.mark_dirty();
                }
            }
            PeriphAction::AttachIf1 => {
                let Some(rom) = self.cfg.if1.rom.clone() else { return };
                match std::fs::read(&rom) {
                    Ok(data) => {
                        self.emu.send(periph(PeriphCmd::AttachIf1(data)));
                        self.cfg.if1.enabled = true;
                        self.mark_dirty();
                    }
                    Err(e) => self.ui.note(Note::failed("load the Interface 1 ROM", &rom, e)),
                }
            }
            PeriphAction::DetachIf1 => {
                if self.confirm(Media::AllMdr, "detaching the Interface 1", Action::Periph(PeriphAction::DetachIf1)) {
                    self.emu.send(periph(PeriphCmd::DetachIf1));
                    self.cfg.if1.enabled = false;
                    self.mark_dirty();
                }
            }
            PeriphAction::MdrInsert(drive) => {
                let picked = self.file_dialog(window).add_filter("Microdrive cartridges", &["mdr"]).pick_file();
                if let Some(p) = picked {
                    self.insert_mdr(drive, &p);
                }
            }
            PeriphAction::MdrBlank(drive) => {
                self.emu.send(periph(PeriphCmd::MdrInsert { drive, name: "blank".into(), data: None }));
            }
            PeriphAction::MdrSave(drive) => {
                let name = self.mdr_name(drive);
                self.save_mdr(window, drive, &name);
            }
            PeriphAction::MdrEject(drive) => {
                if self.confirm(
                    Media::Mdr(drive),
                    "ejecting the cartridge",
                    Action::Periph(PeriphAction::MdrEject(drive)),
                ) {
                    self.emu.send(periph(PeriphCmd::MdrEject(drive)));
                }
            }
            PeriphAction::Rs232Send(bytes) => self.emu.send(periph(PeriphCmd::Rs232Send(bytes))),
            PeriphAction::AttachPrinter { alphacom } => {
                self.emu.send(periph(PeriphCmd::AttachPrinter { alphacom }));
                self.cfg.printer = config::PrinterCfg { enabled: true, alphacom };
                self.mark_dirty();
            }
            PeriphAction::DetachPrinter => {
                self.emu.send(periph(PeriphCmd::DetachPrinter));
                self.cfg.printer.enabled = false;
                self.mark_dirty();
            }
            PeriphAction::SavePaper => {
                let png = self.emu.status().printer.as_ref().and_then(|p| p.png.clone());
                match png {
                    Some(png) => {
                        if let Some(p) = self.save_dialog(window, "printout.png", "PNG", &["png"]) {
                            match std::fs::write(&p, &png.0) {
                                Ok(()) => self.ui.note(Note::success(format!("Printout saved as {}", p.display()))),
                                Err(e) => self.ui.note(Note::failed("save the printout as", &p, e)),
                            }
                        }
                    }
                    None => self.ui.toast(Level::Info, "Nothing printed yet"),
                }
            }
            PeriphAction::TearOff => self.emu.send(periph(PeriphCmd::PrinterClear)),
            PeriphAction::LightGun(kind) => {
                self.emu.send(periph(PeriphCmd::LightGun(kind)));
                self.cfg.light_gun = kind.map(|k| k.name().to_string());
                self.mark_dirty();
                if kind.is_some()
                    && let Some(w) = self.window.clone()
                {
                    self.release_mouse(&w);
                }
            }
        }
    }

    fn mdr_name(&self, drive: usize) -> String {
        self.emu
            .status()
            .if1
            .as_ref()
            .and_then(|i| i.drives[drive - 1].as_ref().map(|(n, _)| n.clone()))
            .unwrap_or_else(|| "cartridge".into())
    }

    fn insert_mdr(&mut self, drive: usize, path: &Path) {
        match std::fs::read(path) {
            Ok(data) => {
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                self.emu.send(Command::Periph(PeriphCmd::MdrInsert { drive, name, data: Some(data) }));
            }
            Err(e) => self.ui.note(Note::failed("open the cartridge", path, e)),
        }
    }

    fn save_mdr(&mut self, window: &Window, drive: usize, name: &str) -> bool {
        let name = Path::new(name).with_extension("mdr").display().to_string();
        match self.save_dialog(window, &name, "Microdrive cartridge", &["mdr"]) {
            Some(path) => {
                self.emu.send(Command::Periph(PeriphCmd::MdrSave { drive, path }));
                true
            }
            None => false,
        }
    }

    /// Light gun: aim at the pointer, in framebuffer pixels of the 352x296 picture.
    fn aim_gun(&mut self) {
        let Some((px, py)) = self.pointer else { return };
        let model = self.emu.status().model;
        let Some(pic) = self.picture_px(model) else { return };
        let crop = video::display_settings(&self.cfg, model).crop;
        let (x, y) = video::window_to_framebuffer(px, py, pic, crop);
        let trigger = self.gun_trigger;
        self.emu.send(Command::Periph(PeriphCmd::AimGun { x: x.floor() as i32, y: y.floor() as i32, trigger }));
    }

    fn insert_card(&mut self, slot: usize, path: &Path) {
        match std::fs::read(path) {
            Ok(image) => {
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                self.emu.send(Command::Periph(PeriphCmd::InsertCard { slot, name, image }));
                if slot == 0 {
                    self.cfg.divmmc.card = Some(path.to_path_buf());
                    self.mark_dirty();
                }
            }
            Err(e) => self.ui.note(Note::failed("open the SD card image", path, e)),
        }
    }

    fn net_action(&mut self, a: NetAction) {
        let n = self.cfg.netplay.clone();
        match a {
            NetAction::Host => self.start_netplay(true, &format!("0.0.0.0:{}", n.port)),
            NetAction::Join => self.start_netplay(false, &n.address),
            NetAction::Leave => self.emu.send(Command::Net(NetCmd::Stop)),
            NetAction::Suspend => self.emu.send(Command::Net(NetCmd::Suspend)),
            NetAction::Resync => self.emu.send(Command::Net(NetCmd::Resync)),
            NetAction::Delay(d) => self.emu.send(Command::Net(NetCmd::InputDelay(d))),
        }
    }

    fn start_netplay(&mut self, host: bool, address: &str) {
        let n = &self.cfg.netplay;
        let text = address.trim();
        // "host" alone means the default port; names are resolved here.
        let with_port = if text.rsplit_once(':').is_some_and(|(_, p)| p.parse::<u16>().is_ok()) && !text.ends_with(']')
        {
            text.to_string()
        } else {
            format!("{text}:{}", zx_netplay::DEFAULT_PORT)
        };
        use std::net::ToSocketAddrs;
        let addr = match with_port.to_socket_addrs().map(|mut a| a.next()) {
            Ok(Some(a)) => a,
            Ok(None) => {
                self.ui.note(Note::error(format!("Couldn't connect: {text} is not an address (host:port)")));
                return;
            }
            Err(e) => {
                self.ui.note(Note::wrap(&format!("Couldn't connect to {text}"), e));
                return;
            }
        };
        self.emu.send(Command::Net(NetCmd::Start(NetConfig {
            addr,
            host,
            input_delay: n.input_delay,
            max_rollback: n.max_rollback,
            ports: [n.p1_joystick, n.p2_joystick],
        })));
        self.ui.show_netplay = true;
    }

    fn load_cheats(&mut self, path: &Path) {
        match std::fs::read(path) {
            Ok(data) => {
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                self.emu.send(Command::LoadCheats { name, data });
            }
            Err(e) => self.ui.note(Note::failed("open the cheats file", path, e)),
        }
    }

    fn file_dialog(&self, window: &Window) -> rfd::FileDialog {
        let mut d = rfd::FileDialog::new().set_parent(window);
        if let Some(dir) = &self.cfg.ui.last_dir {
            d = d.set_directory(dir);
        }
        d
    }

    fn quick_path(&self) -> Option<PathBuf> {
        config::state_dir().map(|d| d.join(format!("slot{}.state", self.cfg.ui.quick_slot)))
    }

    fn action(&mut self, el: &ActiveEventLoop, window: &Window, a: Action) {
        match a {
            Action::ShowTab(t) => self.ui.open_tab(t),
            Action::Travel(t) => self.travel_action(window, t),
            Action::OpenReplayAt { path, frame } => self.open_replay_at(&path, frame),
            Action::Open => {
                let picked = self
                    .file_dialog(window)
                    .add_filter("Spectrum files", FILE_EXTENSIONS)
                    .add_filter("All files", &["*"])
                    .pick_file();
                if let Some(p) = picked {
                    self.open_path(&p);
                }
            }
            Action::OpenRecent(p) => self.open_path(&p),
            #[cfg(feature = "library")]
            Action::LibraryPlay(req) => self.library_play(el, window, *req),
            #[cfg(feature = "library")]
            Action::LibraryAddFolder => {
                if let Some(dir) = self.file_dialog(window).set_title("Add a folder of games").pick_folder() {
                    self.ui.library.add_folder(dir, &mut self.cfg);
                    self.mark_dirty();
                }
            }
            #[cfg(feature = "library")]
            Action::OpenLocal { path, member } => self.open_local(&path, member.as_deref()),
            Action::LoadBytes { name, data } => self.load_bytes(name, data),
            Action::ChooseGameAsset => {
                let mut dialog = self.file_dialog(window).set_title("Add a game asset");
                if let Some(dir) = self.ui.project.dir() { dialog = dialog.set_directory(dir); }
                if let Some(path) = dialog.add_filter("Game assets", &["zxa", "anim", "pt3", "fcues", "scr", "bin"]).pick_file()
                    && let Err(error) = self.ui.choose_game_asset(&path)
                { self.ui.note(Note::wrap("Add game asset", error)); }
            }
            Action::AssetSettings(_) | Action::UseGraphicsAsset(_) | Action::UseMusicAsset | Action::UseExportAsset {..} | Action::EditMusicFile(_) => {}
            action @ (Action::SaveMusicAs { .. } | Action::SaveBytes { .. }) => {
                let saving_music = matches!(action,Action::SaveMusicAs {..});
                let (name,data) = match action { Action::SaveMusicAs {name,data} | Action::SaveBytes {name,data} => (name,data), _ => unreachable!() };
                let ext = name.rsplit_once('.').map(|(_, e)| e.to_string()).unwrap_or_default();
                let mut d = self.file_dialog(window).set_file_name(&name);
                if saving_music && let Some(dir) = self.ui.project.dir() { d = d.set_directory(dir); }
                if !ext.is_empty() {
                    d = d.add_filter(ext.to_uppercase(), &[ext.as_str()]);
                }
                if let Some(p) = d.add_filter("All files", &["*"]).save_file() {
                    match std::fs::write(&p, &data) {
                        Ok(()) => {
                            self.ui.note(Note::success(format!("Saved {}", p.display())));
                            if saving_music { self.ui.music_saved(p,data); }
                        }
                        Err(e) => self.ui.note(Note::failed("save", &p, e)),
                    }
                }
            }
            Action::StudioOpen(target) => {
                let mut d = rfd::FileDialog::new().set_parent(window).set_title(target.title());
                if let Some(dir) = self.cfg.studio.last_dir.as_ref().or(self.cfg.ui.last_dir.as_ref()) {
                    d = d.set_directory(dir);
                }
                if let Some(p) =
                    d.add_filter("Pictures", target.extensions()).add_filter("All files", &["*"]).pick_file()
                {
                    match std::fs::read(&p) {
                        Ok(bytes) => {
                            self.ui.graphics_file_opened(target, p, bytes, &mut self.cfg);
                            self.mark_dirty();
                        }
                        Err(e) => self.ui.note(Note::failed("open", &p, e)),
                    }
                }
            }
            Action::StudioOpenFile(target, p) => {
                self.ui.open_in_studio(target, p, &mut self.cfg);
                self.mark_dirty();
            }
            Action::StudioSprites => self.ui.show_sprite_editor(),
            Action::ScopeUndo(s) => self.scope_undo(el, window, Some(s)),
            Action::ScopeReset => self.scope_undo(el, window, None),
            Action::TurnOnOption(p) => {
                let why = (self.ui.machine.line.as_ref())
                    .and_then(|(_, a)| a.options.iter().find(|o| o.option == p))
                    .map_or(String::new(), |o| format!("detected: {}", o.why()));
                self.turn_on_option(p, crate::scope::Source::Accepted(why));
                self.ui.toast(Level::Info, format!("Turned on the {} for this game", p.name()));
            }
            Action::LoadCustomRom => {
                let picked = self
                    .file_dialog(window)
                    .set_title("A ROM for this machine")
                    .add_filter("ROM", &["rom", "ROM", "bin"])
                    .add_filter("All files", &["*"])
                    .pick_file();
                if let Some(p) = picked {
                    self.open_path(&p);
                }
            }
            Action::PutScreen(p) => self.emu.send(Command::PutScreen(p)),
            Action::ProjectOpen => {
                let mut d = rfd::FileDialog::new().set_parent(window).set_title("Open a game project");
                if let Some(dir) = self.cfg.studio.project.as_ref().and_then(|p| p.parent()) {
                    d = d.set_directory(dir);
                }
                if let Some(p) = d.add_filter("Game project", &["toml"]).pick_file() {
                    self.action(el, window, Action::ProjectOpenPath(p));
                }
            }
            Action::ProjectOpenPath(p) => {
                if let Err(e) = self.ui.open_project(&p, &mut self.cfg) {
                    self.ui.note(Note::wrap("Couldn't open the project", e));
                } else {
                    self.keep_game_memory();
                    self.enter_game(&p.display().to_string(), format!("project:{}", p.display()), Vec::new());
                }
                self.mark_dirty();
            }
            Action::ProjectClose => self.close_project(None),
            Action::ProjectCloseAnswer(a) => self.close_project(Some(a)),
            Action::ProjectPickFolder => {
                let mut d =
                    rfd::FileDialog::new().set_parent(window).set_title("Where to put the new project's folder");
                let games = crate::project::games_dir();
                if games.is_dir() {
                    d = d.set_directory(&games);
                }
                if let Some(dir) = d.pick_folder() {
                    self.ui.project.set_new_parent(&dir);
                }
            }
            Action::ProjectCreate { dir, name, template, model } => {
                match crate::project::create_named(&dir, &name, template, model) {
                    Ok(m) => {
                        self.ui.project.created(Ok(()));
                        if let Err(e) = self.ui.open_project(&m, &mut self.cfg) {
                            self.ui.note(Note::wrap("Couldn't open the project", e));
                        } else {
                            self.ui.note(Note::success(format!("Created {name} in {}", dir.display())));
                        }
                        self.mark_dirty();
                    }
                    Err(e) => self.ui.project.created(Err(e)),
                }
            }
            Action::ShowInstructions(id) => {
                #[cfg(feature = "library")]
                if self.ui.library.show_instructions(&id) {
                    self.ui.open_tab(TabId::Instructions);
                }
                #[cfg(not(feature = "library"))]
                let _ = id;
            }
            Action::Confirm(answer) => self.answer_confirm(el, window, answer),
            Action::DebugTest { name, failures, state, info } => {
                if !self.confirm(Media::All, "starting the recorded unit test", Action::DebugTest {
                    name: name.clone(), failures: failures.clone(), state: state.clone(), info: info.clone(),
                }) {
                    return;
                }
                self.ui.debug.source.test_context = info.clone().map(|map| (map, name.clone(), failures));
                self.ui.open_tab(if info.is_some() { TabId::Source } else { TabId::Debugger });
                self.emu.send(Command::DebugTest { name, state, info });
            }
            Action::AsmOpenAt { path, line } => {
                if let Err(e) = self.ui.assembler.open_at(&path, line) {
                    self.ui.toast(Level::Warning, e);
                }
            }
            Action::ModelPreview(path) => self.ui.model_preview.open(&path),
            Action::StudioMonitor => self.toggle_studio_monitor(el),
            Action::MusicOpen => {
                let mut d = rfd::FileDialog::new().set_parent(window).set_title("Open a song or cue bank");
                if let Some(dir) = self.cfg.studio.last_dir.as_ref().or(self.cfg.ui.last_dir.as_ref()) {
                    d = d.set_directory(dir);
                }
                let picked = d
                    .add_filter("Songs and cue banks", &["fcues", "pt3", "txt", "mid", "midi"])
                    .add_filter("Ferrite cue bank", &["fcues"])
                    .add_filter("Pro Tracker 3 module", &["pt3"])
                    .add_filter("All files", &["*"])
                    .pick_file();
                if let Some(p) = picked {
                    match std::fs::read(&p) {
                        Ok(bytes) => {
                            self.cfg.studio.last_dir = p.parent().map(Path::to_path_buf);
                            self.mark_dirty();
                            self.ui.music_file_opened(p, bytes);
                        }
                        Err(e) => self.ui.note(Note::failed("open", &p, e)),
                    }
                }
            }
            Action::RunTape { name, data, model } => {
                if let Some(m) = model
                    && m != self.emu.status().model
                {
                    let again = Action::RunTape { name: name.clone(), data: data.clone(), model };
                    if !self.confirm(Media::All, "switching the machine", again) {
                        return;
                    }
                    self.game_model(m, "the project's manifest");
                }
                self.load_bytes(name, data);
            }
            Action::LoadCheatsData { name, data } => {
                self.emu.send(Command::LoadCheats { name, data });
                self.ui.open_tab(TabId::Cheats);
            }
            Action::ClearRecent => {
                self.cfg.ui.recent_files.clear();
                self.mark_dirty();
            }
            Action::SaveSnapshot => {
                let stem = self
                    .file_name
                    .as_deref()
                    .and_then(|f| Path::new(f).file_stem())
                    .map(|s| s.to_string_lossy().into_owned());
                let picked = self
                    .file_dialog(window)
                    .set_file_name(format!("{}.szx", stem.unwrap_or_else(|| "snapshot".into())))
                    .add_filter("SZX (zx-state, most complete)", &["szx"])
                    .add_filter("Z80", &["z80"])
                    .add_filter("SNA", &["sna"])
                    .save_file();
                if let Some(mut p) = picked {
                    let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase());
                    let format = match ext.as_deref() {
                        Some("z80") => zx::SnapshotFormat::Z80,
                        Some("sna") => zx::SnapshotFormat::Sna,
                        Some("szx") => zx::SnapshotFormat::Szx,
                        _ => {
                            p.set_extension("szx");
                            zx::SnapshotFormat::Szx
                        }
                    };
                    self.emu.send(Command::SaveSnapshot { path: p, format });
                }
            }
            Action::QuickSave => {
                self.emu.send(Command::QuickSave { slot: self.cfg.ui.quick_slot, path: self.quick_path() })
            }
            Action::QuickLoad => {
                self.emu.send(Command::QuickLoad { slot: self.cfg.ui.quick_slot, path: self.quick_path() })
            }
            Action::SaveRecordedTape => {
                let picked =
                    self.file_dialog(window).set_file_name("saved.tap").add_filter("TAP", &["tap"]).save_file();
                if let Some(p) = picked {
                    self.emu.send(Command::SaveRecordedTape { path: p });
                }
            }
            Action::ClearRecordedTape => self.emu.send(Command::ClearRecordedTape),
            Action::RzxRecord => self.emu.send(Command::RzxRecord),
            Action::LoadPok => {
                let picked = self.file_dialog(window).add_filter("POKE files", &["pok"]).pick_file();
                if let Some(p) = picked {
                    self.load_cheats(&p);
                    self.ui.open_tab(TabId::Cheats);
                }
            }
            Action::DiskInsert(drive) => {
                if !self.confirm(Media::Disk(drive), "inserting another disk", Action::DiskInsert(drive)) {
                    return;
                }
                let picked = self.file_dialog(window).add_filter("+3 disk images", &["dsk"]).pick_file();
                if let Some(p) = picked {
                    match std::fs::read(&p) {
                        Ok(data) => {
                            let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                            self.emu.send(Command::DiskInsert { drive, name, data });
                        }
                        Err(e) => self.ui.note(Note::failed("open the disk", &p, e)),
                    }
                }
            }
            Action::DiskInsertBlank(drive) => {
                if self.confirm(Media::Disk(drive), "inserting a blank disk", Action::DiskInsertBlank(drive)) {
                    self.emu.send(Command::DiskInsertBlank(drive));
                }
            }
            Action::DiskSave(drive) => {
                self.save_disk_dialog(window, drive);
            }
            Action::DiskEject(drive) => {
                if self.confirm(Media::Disk(drive), "ejecting the disk", Action::DiskEject(drive)) {
                    self.emu.send(Command::DiskEject(drive));
                }
            }
            Action::DiskWriteProtect(drive, on) => self.emu.send(Command::DiskWriteProtect(drive, on)),
            Action::SetCheat { index, on, value } => self.emu.send(Command::SetCheat { index, on, value }),
            Action::SaveScreen => {
                let stem = self
                    .file_name
                    .as_deref()
                    .and_then(|f| Path::new(f).file_stem())
                    .map(|s| s.to_string_lossy().into_owned());
                let picked = self
                    .file_dialog(window)
                    .set_file_name(format!("{}.scr", stem.unwrap_or_else(|| "screen".into())))
                    .add_filter("Spectrum screen", &["scr"])
                    .save_file();
                if let Some(mut p) = picked {
                    if p.extension().is_none() {
                        p.set_extension("scr");
                    }
                    self.emu.send(Command::SaveScreen { path: p });
                }
            }
            Action::ExportWav { project, options } => {
                // The project's tape is built here; the inserted one is
                // rendered by the emulation thread, which holds it.
                let built = match self.ui.project.project.as_ref().filter(|_| project) {
                    Some(p) => match crate::tape_export::project_wav(p, &options) {
                        Ok(b) => Some(b),
                        Err(e) => return self.ui.note(Note::wrap("Couldn't build the project's tape", e)),
                    },
                    None => None,
                };
                let stem = self.file_name.as_deref().and_then(|f| Path::new(f).file_stem()).map(|s| s.to_string_lossy().into_owned());
                let name = built.as_ref().map_or_else(|| format!("{}.wav", stem.unwrap_or_else(|| "tape".into())), |b| b.0.clone());
                if let Some(mut p) = self.save_dialog(window, &name, "WAV audio", &["wav"]) {
                    if p.extension().is_none() {
                        p.set_extension("wav");
                    }
                    match built {
                        Some((_, data)) => match std::fs::write(&p, data) {
                            Ok(()) => self.ui.note(Note::success(format!("Project's tape written as audio to {}", p.display()))),
                            Err(e) => self.ui.note(Note::failed("write the tape's audio to", &p, e)),
                        },
                        None => self.emu.send(Command::ExportTapeWav { path: p, options }),
                    }
                }
            }
            Action::Shortcut(c) => {
                if !self.ui.shortcut(c, &self.cfg.ui.layout) {
                    self.shortcut(el, window, c);
                }
            }
            Action::HwTest { wav: false } => {
                use crate::ui::help::{HWTEST_NAME, HWTEST_TAPE};
                if !self.confirm(Media::All, "loading the hardware test tape", Action::HwTest { wav: false }) {
                    return;
                }
                self.load_bytes(HWTEST_NAME.into(), HWTEST_TAPE.to_vec());
                self.ui.toast(Level::Info, "The hardware test tape: it reports on screen as it runs".to_string());
            }
            Action::HwTest { wav: true } => {
                use crate::ui::help::{HWTEST_NAME, HWTEST_TAPE};
                let options = self.ui.wav;
                match crate::tape_export::tape_file_wav(HWTEST_NAME, HWTEST_TAPE, &options) {
                    Ok(data) => {
                        if let Some(mut p) = self.save_dialog(window, "hwtest.wav", "WAV audio", &["wav"]) {
                            if p.extension().is_none() {
                                p.set_extension("wav");
                            }
                            match std::fs::write(&p, data) {
                                Ok(()) => self.ui.note(Note::success(format!(
                                    "The hardware test tape written as audio to {} (play it into the Spectrum's EAR socket)",
                                    p.display()
                                ))),
                                Err(e) => self.ui.note(Note::failed("write the test tape's audio to", &p, e)),
                            }
                        }
                    }
                    Err(e) => self.ui.note(Note::wrap("Couldn't make the test tape's audio", e)),
                }
            }
            Action::RzxStop => self.emu.send(Command::RzxStop),
            Action::RzxSave => {
                let stem = self
                    .file_name
                    .as_deref()
                    .and_then(|f| Path::new(f).file_stem())
                    .map(|s| s.to_string_lossy().into_owned());
                let picked = self
                    .file_dialog(window)
                    .set_file_name(format!("{}.rzx", stem.unwrap_or_else(|| "recording".into())))
                    .add_filter("RZX input recording", &["rzx"])
                    .save_file();
                if let Some(mut p) = picked {
                    if p.extension().is_none() {
                        p.set_extension("rzx");
                    }
                    self.emu.send(Command::RzxSave { path: p });
                }
            }
            Action::Screenshot => self.screenshot(),
            #[cfg(target_os = "linux")]
            Action::InstallDesktopLauncher => match crate::app_icon::launcher::install() {
                Ok(_) => self.ui.toast(Level::Info, "Ferrite Studio is in your applications menu"),
                Err(e) => self.ui.toast(Level::Warning, format!("Could not install the desktop launcher: {e}")),
            },
            Action::Quit => {
                if self.confirm(Media::Quit, "quitting", Action::Quit) {
                    el.exit();
                }
            }
            Action::Model(m) => {
                if self.confirm(Media::All, "switching the machine", Action::Model(m)) {
                    self.automodel_model_chosen(m);
                    self.power_on(m);
                }
            }
            Action::PlayDemo => {
                // Always a power cycle, so a running program makes way and
                // the 128K menu's tape loader starts the tape.
                if !self.confirm(Media::All, "starting the demo game", Action::PlayDemo) {
                    return;
                }
                self.game_model(crate::demo::MODEL, "the demo game");
                self.library_title = Some((crate::demo::NAME.into(), crate::demo::TITLE.into()));
                self.ui.controls.game = crate::demo::game();
                self.load_bytes(crate::demo::NAME.into(), crate::demo::TAPE.to_vec());
                // A game to play: play mode, whatever opened it.
                self.ui.set_mode(UiMode::Play);
                self.ui.start = false;
                self.ui.toast(Level::Info, format!("Playing {}, the built-in demo game", crate::demo::TITLE));
            }
            Action::Reset { hard } => self.emu.send(Command::Reset { hard }),
            Action::RestartTape(mode) => self.emu.send(Command::RestartTape(mode)),
            Action::MachineAnswer(a) => self.machine_answer(a),
            Action::DetectMachine => self.detect_machine(),
            Action::Nmi => self.emu.send(Command::Nmi),
            Action::TogglePause => self.emu.send(Command::TogglePause),
            Action::Speed(s) => self.emu.send(Command::SetSpeed(s)),
            Action::Perf(c) => self.emu.send(Command::Perf(c)),
            Action::Source(c) => {
                if matches!(c, crate::emu::SourceCmd::Toggle { .. } | crate::emu::SourceCmd::RunToLine { .. }) {
                    self.ui.open_tab(crate::config::TabId::Source);
                }
                // The compiler's profile goes to the project's `[compile]
                // profile` file (or profile.zxcprof beside the manifest).
                let c = match c {
                    crate::emu::SourceCmd::SaveCompilerProfile(p) if p.as_os_str().is_empty() => {
                        match self.ui.project.project.as_ref() {
                            Some(pr) => crate::emu::SourceCmd::SaveCompilerProfile(
                                pr.dir.join(pr.manifest.compile.profile.as_deref().unwrap_or("profile.zxcprof")),
                            ),
                            None => {
                                self.ui.toast(crate::emu::Level::Warning, "Open a project to save a profile for its compiler");
                                return;
                            }
                        }
                    }
                    c => c,
                };
                self.emu.send(Command::Source(c));
            }
            Action::ToggleFastForward => self.emu.send(Command::ToggleFastForward),
            Action::Tape(t) => self.emu.send(Command::Tape(t)),
            Action::Debug(d) => {
                if d == DebugCmd::Break {
                    self.ui.open_tab(TabId::Debugger);
                }
                self.emu.send(Command::Debug(d));
            }
            Action::SetPaused(p) => self.emu.send(Command::SetPaused(p)),
            Action::StartRecording(kind) => self.start_recording(window, kind),
            Action::StopRecording(kind) => self.emu.send(Command::StopRecording(kind)),
            Action::LoadSymbols => {
                let picked = self
                    .file_dialog(window)
                    .add_filter("Symbol files", &["sym", "map", "lbl", "labels", "txt", "exp"])
                    .add_filter("All files", &["*"])
                    .pick_file();
                if let Some(p) = picked
                    && self.load_symbols(&p)
                    && !self.cfg.ui.symbol_files.contains(&p)
                {
                    self.cfg.ui.symbol_files.push(p);
                    self.mark_dirty();
                }
            }
            Action::ClearSymbols => {
                self.ui.debug.symbols.clear();
                self.cfg.ui.symbol_files.clear();
                self.mark_dirty();
            }
            Action::RemoveCustomRom => self.emu.send(Command::RemoveCustomRom),
            Action::Disk(d) => self.disk_action(window, d),
            Action::Periph(p) => self.periph_action(window, p),
            Action::Net(n) => self.net_action(n),
            Action::AsmFileChanged => {
                self.cfg.ui.asm_file = self.ui.assembler.path().map(Path::to_path_buf);
                self.mark_dirty();
            }
            Action::ToggleFullscreen => self.toggle_fullscreen(window),
            Action::ToggleTurbo => self.toggle_turbo(),
            Action::CaptureMouse => self.capture_mouse(window),
        }
    }

    fn load_symbols(&mut self, path: &Path) -> bool {
        match std::fs::read_to_string(path)
            .map_err(|e| e.to_string())
            .and_then(|t| crate::symbols::parse_symbol_file(&t))
        {
            Ok(syms) => {
                let n = syms.len();
                self.ui.debug.symbols.set_source(&path.display().to_string(), syms);
                self.ui.toast(Level::Info, format!("{n} symbols from {}", path.display()));
                true
            }
            Err(e) => {
                self.ui.note(Note::failed("load symbols from", path, e));
                false
            }
        }
    }

    fn start_recording(&mut self, window: &Window, kind: RecKind) {
        if kind == RecKind::Video && !crate::emu::ffmpeg_available() {
            self.ui
                .note(Note::error("Couldn't start recording: ffmpeg was not found").details(
                    "Video recording runs ffmpeg. Install it (https://ffmpeg.org) so that it is on the PATH, then record again.",
                ));
            return;
        }
        let stem = self
            .file_name
            .as_deref()
            .and_then(|f| Path::new(f).file_stem())
            .map_or("ferrite".into(), |s| s.to_string_lossy().into_owned());
        let (ext, filter) = match kind {
            RecKind::Gif => ("gif", "Animated GIF"),
            RecKind::Video => ("mp4", "MP4 video"),
            RecKind::Wav => ("wav", "WAV audio"),
        };
        let mut d = self.file_dialog(window).set_file_name(format!("{stem}.{ext}")).add_filter(filter, &[ext]);
        if kind == RecKind::Video {
            d = d.add_filter("Matroska video", &["mkv"]);
        }
        if let Some(mut p) = d.save_file() {
            if p.extension().is_none() {
                p.set_extension(ext);
            }
            let gif_every = if self.cfg.ui.gif_fps == 25 { 2 } else { 1 };
            self.emu.send(Command::StartRecording { kind, path: p, gif_every, crop: self.cfg.video.border.crop() });
        }
    }

    fn screenshot(&mut self) {
        let crop = self.cfg.video.border.crop();
        let (w, h, rgba) = {
            let f = lock(&self.emu.shared.frame);
            screenshot::framebuffer_rgba(&f.pixels, f.width, crate::emu::scale_crop(crop, f.width))
        };
        let path = screenshot::new_path();
        match screenshot::write_png(&path, w, h, &rgba) {
            Ok(()) => self.ui.toast(Level::Info, format!("Screenshot saved: {}", path.display())),
            Err(e) => self.ui.note(Note::wrap("Couldn't save the screenshot", e)),
        }
    }

    /// Undo what Ferrite set for this game: one setting, or all of them
    /// ("Reset to my defaults"). The machine goes back by switching.
    fn scope_undo(&mut self, el: &ActiveEventLoop, window: &Window, s: Option<crate::scope::Setting>) {
        use crate::scope::{Setting, Value};
        let mut cfg = self.cfg.clone();
        let mine = self.ui.scope.defaults(&cfg);
        // The machine goes back only when it was set for the game.
        let model_back = s.is_none_or(|s| s == Setting::Model) && self.ui.scope.source_of(Setting::Model).is_some();
        match s {
            Some(s) => self.ui.scope.undo(&mut cfg, s),
            None => self.ui.scope.reset(&mut cfg),
        }
        self.apply_config(cfg);
        if model_back
            && let Value::Model(id) = Setting::Model.get(&mine)
            && let Some(m) = zx::Model::from_id(&id)
            && m != self.emu.status().model
        {
            self.action(el, window, Action::Model(m));
        }
    }

    /// Switch to model `m` for the game now loading (a project, the demo):
    /// the start-up machine stays the user's.
    fn game_model(&mut self, m: zx::Model, why: &str) {
        use crate::scope::{Setting, Source, Value};
        self.emu.send(Command::SetModel(m));
        let mut cfg = self.cfg.clone();
        self.ui.scope.set(&mut cfg, Setting::Model, Value::Model(m.id().to_string()), Source::Game(why.to_string()));
        self.apply_config(cfg);
    }

    /// Switch to (or power cycle) model `m`; disks were confirmed.
    fn power_on(&mut self, m: zx::Model) {
        use crate::scope::{Setting, Source, Value};
        self.emu.send(Command::SetModel(m));
        if self.ui.scope.remember && self.ui.scope.game.is_some() {
            // "Remember for this game": the game's machine.
            let mut cfg = self.cfg.clone();
            self.ui.scope.set(&mut cfg, Setting::Model, Value::Model(m.id().to_string()), Source::Yours);
            self.apply_config(cfg);
        } else {
            // The user's choice: the start-up machine.
            self.cfg.machine.model = m.id().to_string();
            self.ui.scope.forget(Setting::Model);
        }
        self.mark_dirty();
    }

    /// Apply the settings the UI changed.
    fn apply_config(&mut self, new: Config) {
        if new == self.cfg {
            return;
        }
        let mut new = new;
        if new.machine.cpu_speed != CpuSpeed::Real && new.machine.cpu_speed != self.cfg.machine.cpu_speed {
            new.machine.turbo_speed = new.machine.cpu_speed;
        }
        if new.video.sync_to_display != self.cfg.video.sync_to_display {
            self.sync_check = Instant::now();
        }
        let old = std::mem::replace(&mut self.cfg, new);
        let cfg = self.cfg.clone();
        if old.machine_options() != cfg.machine_options() {
            self.emu.send(Command::SetOptions(cfg.machine_options()));
        }
        if EmuSettings::from_config(&old) != EmuSettings::from_config(&cfg) {
            self.emu.send(Command::SetSettings(EmuSettings::from_config(&cfg)));
        }
        if old.audio.volume != cfg.audio.volume
            && let Some(a) = &self.audio
        {
            a.stats.set_volume(cfg.audio.volume);
        }
        if old.video.present_mode != cfg.video.present_mode
            && let Some(r) = &mut self.renderer
        {
            r.set_present_mode(cfg.video.present_mode);
            self.sync_check = Instant::now() + Duration::from_millis(200);
        }
        if old.input.keyboard_mode != cfg.input.keyboard_mode
            || old.input.keyboard_joystick != cfg.input.keyboard_joystick
            || old.input.fire_key != cfg.input.fire_key
        {
            let c = self.keyboard.release_all();
            self.send_change(c);
            if old.input.keyboard_joystick != cfg.input.keyboard_joystick {
                self.emu.send(Command::KeyJoystick(Joystick::None, 0));
            }
            self.keyboard.mode = self.cfg.input.keyboard_mode;
            self.keyboard.joystick = self.cfg.input.keyboard_joystick != Joystick::None;
            self.keyboard.fire = fire_key(&self.cfg.input.fire_key);
        }
        if old.divmmc.basic_rom_only != self.cfg.divmmc.basic_rom_only {
            self.emu.send(Command::Periph(PeriphCmd::BasicRomOnly(self.cfg.divmmc.basic_rom_only)));
        }
        // One mouse mode at a time: the one just turned on wins.
        if self.cfg.input.kempston_mouse && self.cfg.input.mouse_joystick {
            if old.input.mouse_joystick {
                self.cfg.input.mouse_joystick = false;
            } else {
                self.cfg.input.kempston_mouse = false;
            }
        }
        let mouse_mode = |c: &Config| (c.input.kempston_mouse, c.input.mouse_joystick, c.input.mouse_joy_style);
        if mouse_mode(&old) != mouse_mode(&self.cfg)
            && let Some(w) = self.window.clone()
        {
            self.release_mouse(&w);
        }
        self.mark_dirty();
    }

    /// The Editor's tabs and unsaved text (autosave files in the data
    /// folder; the user's files are not written), and the text in front as
    /// before tabs. At quit and every 30 s while the text changes (U7.1).
    fn save_editor_session(&mut self) {
        if !self.is_test()
            && let Some(dir) = config::project_dirs().map(|d| d.data_dir().to_path_buf())
        {
            let _ = std::fs::create_dir_all(&dir);
            self.cfg.ui.editor = self.ui.assembler.session(&dir);
            let _ = std::fs::write(dir.join("assembler.asm"), self.ui.assembler.text());
        }
    }

    fn save_config(&mut self) {
        self.cfg_dirty = None;
        if self.is_test() {
            return;
        }
        if let Some(path) = &self.cfg_path {
            // The user's own values: not what Ferrite set for the game
            // (scope.rs), nor the command line's.
            let cfg = self.overrides.restore_for_save(&self.ui.scope.defaults(&self.cfg));
            if let Err(e) = config::save(path, &cfg) {
                log::warn!("cannot save settings: {e}");
            }
        }
    }

    fn process_emu_events(&mut self) {
        for ev in self.emu.take_events() {
            match ev {
                Event::Message(level, text) => self.ui.toast(level, text),
                Event::Command(c, pressed) => self.pad_commands.push((c, pressed)),
                Event::Loaded { name, info } => {
                    self.ui.media_loaded(&self.egui_ctx, info.kind);
                    let kind = match info.kind {
                        zx::LoadKind::Snapshot => "snapshot",
                        zx::LoadKind::Tape => "tape",
                        zx::LoadKind::Screen => "screen",
                        zx::LoadKind::Recording => "input recording",
                        zx::LoadKind::Disk => "disk",
                        zx::LoadKind::Rom => "custom ROM",
                        _ => "file",
                    };
                    let mut text = format!("Loaded {kind} {name}");
                    if let Some(m) = info.model_changed {
                        text.push_str(&format!(" (switched to {})", m.name()));
                    }
                    let library_usr0 = std::mem::take(&mut self.library_usr0);
                    match (info.tape_start, info.message) {
                        // The mode a 128K started the tape in says more
                        // than the block count.
                        (Some(start), _) => text.push_str(&format!(" {}", tape_start_note(start, library_usr0))),
                        (None, Some(msg)) => text.push_str(&format!(": {msg}")),
                        (None, None) => {}
                    }
                    self.ui.toast(Level::Info, text);
                    if !matches!(info.kind, zx::LoadKind::Screen | zx::LoadKind::Rom) {
                        self.ui.controls.game_started(info.kind == zx::LoadKind::Tape);
                    }
                    // A library game is called by its title.
                    self.file_name = match self.library_title.take() {
                        Some((file, title)) if file == name => Some(title),
                        _ => Some(name),
                    };
                }
                Event::DebugStop(reason) => {
                    self.ui.open_tab(TabId::Debugger);
                    let text = reason.as_ref().map_or_else(|| "Stopped".to_string(), crate::emu::describe_stop);
                    self.ui.toast(Level::Info, text);
                }
                Event::Rs232(bytes) => self.ui.periph.rs232(&bytes),
                Event::TapePlaying => self.ui.focus.set(&self.egui_ctx, crate::ui::focus::Owner::Spectrum),
                Event::TapeRestarted(start) => {
                    self.ui.focus.set(&self.egui_ctx, crate::ui::focus::Owner::Spectrum);
                    let text = match start {
                        Some(s) => format!("Reloading the tape in {}", mode_name(s.mode)),
                        None => "Reloading the tape".to_string(),
                    };
                    self.ui.toast(Level::Info, text);
                    self.ui.controls.game_started(true);
                }
                Event::Stopped(n) => {
                    log::info!("test: emulation stopped at frame {n}");
                    if self.test.frames.is_some() {
                        self.test.capture_pending = true;
                    }
                }
            }
        }
    }

    fn update_title(&mut self, window: &Window, st: &Status) {
        let mut t = format!("Ferrite — {}", st.model.name());
        if let Some(f) = &self.file_name {
            t.push_str(" — ");
            t.push_str(f);
        }
        if let Some(r) = st.rzx {
            t.push_str(if r.recording { " — recording" } else { " — RZX playback" });
        }
        if st.debug_stopped {
            t.push_str(" — stopped");
        } else if st.paused {
            t.push_str(" — paused");
        } else if st.rewinding {
            t.push_str(" — rewinding");
        } else if st.speed_pct > 0.0 && st.cpu_multiplier > 1 {
            t.push_str(&format!(" — {} % — turbo {}", st.speed_pct.round() as i32, crate::ui::mhz(st.cpu_mhz)));
        } else if st.speed_pct > 0.0 {
            // Round to a stable number so the title does not flicker.
            let pct = st.speed_pct.round() as i32;
            let pct = if (pct - 100).abs() <= 1 && !st.fast_forward && st.speed == Speed::Normal { 100 } else { pct };
            t.push_str(&format!(" — {pct} %"));
        }
        if t != self.title {
            window.set_title(&t);
            self.title = t;
        }
    }

    fn check_tests(&mut self, el: &ActiveEventLoop, window: &Window, st: &Status) {
        if let Some(n) = self.test.exit_after {
            if self.test.resize {
                let step = if st.frame >= n * 2 / 3 {
                    2
                } else if st.frame >= n / 3 {
                    1
                } else {
                    0
                };
                if step != self.test.resize_step {
                    self.test.resize_step = step;
                    let size = if step == 1 { PhysicalSize::new(800, 600) } else { PhysicalSize::new(1300, 1000) };
                    log::info!("test: resizing to {}x{}", size.width, size.height);
                    // Applied at once (Wayland) means no Resized event follows.
                    if let Some(now) = window.request_inner_size(size)
                        && let Some(r) = &mut self.renderer
                    {
                        r.resize(now.width, now.height);
                    }
                }
            }
            if st.frame >= n && self.test.presented > 0 {
                log::info!("test: {n} frames emulated; exiting");
                el.exit();
            }
        }
    }

    /// The UI pass: egui's input, the UI, its meshes (kept in
    /// `ui_meshes`), the config it changed and its actions. Returns egui's
    /// repaint delay.
    fn ui_pass(&mut self, el: &ActiveEventLoop, window: &Window, status: &crate::emu::Status) -> Option<Duration> {
        let display_settings = video::display_settings(&self.cfg, status.model);
        let Some(egui_state) = self.egui_state.as_mut() else { return None };
        let mut raw = egui_state.take_egui_input(&window);
        // While the Spectrum has the keyboard, egui does not get its keys.
        self.ui.focus.filter(&mut raw);
        let mut cfg = self.cfg.clone();
        let present_mode =
            self.renderer.as_ref().and_then(|r| r.present_mode()).map_or_else(|| "-".into(), |m| format!("{m:?}"));
        let audio_desc = self.audio.as_ref().map(|a| a.description.clone());
        let gpu_name = self.renderer.as_ref().map(|r| r.gpu_name().to_string()).unwrap_or_default();
        let input = UiInput {
            status,
            gpu: &gpu_name,
            present_mode,
            validation: self.renderer.as_ref().is_some_and(|r| r.validation_enabled()),
            audio: audio_desc.as_deref(),
            file_name: self.file_name.as_deref(),
            render_ms: self.renderer.as_ref().map_or(0.0, |r| r.last_cpu_ms),
            display_fps: self.display_fps,
            mouse_captured: self.mouse_captured,
            fullscreen: self.fullscreen,
            refresh_hz: self.refresh_hz,
            display: &display_settings,
        };
        let ui = &mut self.ui;
        let (mut full, actions) = crate::ui::run_frame_with_actions(&self.egui_ctx, raw, |root| ui.draw(root, &mut cfg, &input));
        egui_state.handle_platform_output(&window, std::mem::take(&mut full.platform_output));
        let ppp = full.pixels_per_point;
        let prims = self.egui_ctx.tessellate(std::mem::take(&mut full.shapes), ppp);
        let repaint = full.viewport_output.get(&egui::ViewportId::ROOT).map(|v| v.repaint_delay);
        self.ui_meshes = Some((prims, ppp));
        // (An animation asks for the next present at once: no reuse then.)
        self.ui_dirty = repaint.is_some_and(|d| d.is_zero());
        if let Some(r) = &mut self.renderer {
            r.queue_textures(&mut full.textures_delta);
        } else {
            full.textures_delta.clear();
        }
        // The picture goes where the docks leave room (in physical pixels,
        // rounded the same way everything else maps it).
        self.picture_area = self.ui.central.map(|r| PxRect::from_points(r, ppp));
        // Settings the user changed are theirs, not the game's (or the
        // game's, with "Remember for this game").
        self.ui.scope.user_changed(&self.cfg, &cfg);
        self.apply_config(cfg);
        self.keep_game_memory();
        // A tool took the keyboard: let go of the keys the Spectrum held.
        // A menu opened (it has the keys) does the same.
        if self.ui.focus.take_changed() && !self.ui.focus.spectrum_has_keys() {
            self.release_keys();
        }
        // A menu opened from the keyboard while the Kempston mouse had the
        // pointer: let it go, so the mouse can use the menu.
        if self.mouse_captured && self.ui.mouse_blocked {
            self.release_mouse(&window);
        }
        for a in actions {
            self.action(el, &window, a);
        }
        let mode = self.cfg.ui.layout.mode;
        if mode != self.last_mode {
            self.last_mode = mode;
            if mode == UiMode::Studio {
                self.fit_studio(&window);
            }
            window.request_redraw();
        }

        repaint
    }

    fn redraw(&mut self, el: &ActiveEventLoop) {
        if let Some((_, monitor)) = &self.studio_monitor {
            if self.cfg.ui.layout.mode == crate::config::UiMode::Studio {
                monitor.request_redraw();
            } else {
                self.close_studio_monitor();
            }
        }
        let Some(window) = self.window.clone() else { return };
        self.emu.clear_wake();
        self.process_emu_events();
        for (c, pressed) in std::mem::take(&mut self.pad_commands) {
            self.bound_command(el, &window, c, pressed);
        }
        self.send_mouse_joystick();
        self.automodel_poll();
        let status = self.emu.status().clone();
        self.update_title(&window, &status);
        self.check_tests(el, &window, &status);

        if self.ui.periph.printer_open != self.watch_printer {
            self.watch_printer = self.ui.periph.printer_open;
            self.emu.send(Command::WatchPrinter(self.watch_printer));
        }
        let watch = self.ui.watch(&self.cfg.ui.layout);
        if watch != self.watch {
            self.watch = watch;
            self.emu.send(Command::Watch { tape: watch.0, debug: watch.1 });
        }
        let perf = self.ui.perf_watched(&self.cfg);
        if perf {
            let tel = self.ui.perf_telemetry();
            if self.perf_tel.as_ref() != Some(&tel) {
                self.emu.send(Command::Perf(crate::emu::PerfCmd::Telemetry(tel.clone())));
                self.perf_tel = Some(tel);
            }
        }
        if perf != self.watch_perf {
            self.watch_perf = perf;
            self.emu.send(Command::WatchPerf(perf));
        }

        // UI pass. Under motion (D9) the presents between frames reuse the
        // last pass's meshes, unless an event came in.
        let reuse = self.motion.reuse_ui(
            self.vblanks + 1,
            self.ui_dirty || self.test.capture_pending || self.ui.ai_capture_requested(),
            self.ui_meshes.is_some(),
        );
        let mut repaint = None;
        if !reuse {
            repaint = self.ui_pass(el, &window, &status);
            if self.egui_state.is_none() {
                return;
            }
        }

        // Cursor: hide over the picture after a while.
        let idle = self.last_cursor_move.elapsed() > Duration::from_secs(2);
        let position_joy = self.cfg.input.mouse_joystick
            && self.cfg.input.mouse_joy_style == crate::input::mouse_joy::Style::Position;
        let hide = (self.mouse_captured && !position_joy)
            || (idle && !(self.mouse_captured && position_joy) && !self.ui.busy && !self.ui.menu_pinned && !self.ui.start && self.pointer_on_picture());
        if hide != self.cursor_hidden {
            window.set_cursor_visible(!hide);
            self.cursor_hidden = hide;
        }

        // Render.
        let ai_capture = self.ui.ai_capture_requested();
        if self.occluded && !self.test.capture_pending {
            if ai_capture {
                self.ui.ai_capture_ready(Err("Restore the Studio window and try capturing it again.".into()));
                self.ui_dirty = true;
            }
            return;
        }
        self.update_display_sync(&window);
        // Display sync: this redraw is (about) one vertical blank. Tell the
        // emulation, and when a frame is due wait briefly for it so it is
        // the one presented at this blank.
        let mut expect_new = None;
        if let Some(k) = self.sync_k
            && !status.paused
            && !status.debug_stopped
        {
            self.emu.send(Command::Vblank);
            self.vblanks += 1;
            if self.vblanks.is_multiple_of(k as u64) {
                expect_new = Some(self.last_seq);
            }
        }
        // Motion (D9): which refresh of the frame this present is, or off
        // by the rules (no display sync, 50 Hz, paused).
        let mv = &self.cfg.video.motion;
        let motion = self.motion.frame(
            video::motion::effective(mv.mode, mv.warned),
            mv.gain,
            self.sync_k,
            self.refresh_hz,
            false,
            status.paused || status.debug_stopped,
            self.vblanks,
            self.motion_epoch.elapsed().as_secs_f64(),
        );
        video::motion::set_status(self.motion.line.clone());
        let Some(renderer) = self.renderer.as_mut() else {
            if ai_capture {
                self.ui.ai_capture_ready(Err("The Studio renderer is unavailable.".into()));
                self.ui_dirty = true;
            }
            return;
        };
        let display = video::display_settings(&self.cfg, status.model);
        let test_capture = self.test.capture_pending;
        let shared = self.emu.shared.clone();
        let mut seq = 0;
        let mut fb_copy: Option<(Vec<u32>, u32)> = None;
        let pattern = self.test_pattern.as_deref();
        let mut copy_fb = |sink: &mut video::FrameSink<'_>| {
            let mut f = lock(&shared.frame);
            if let Some(old) = expect_new {
                let until = Instant::now() + Duration::from_millis(5);
                while f.seq == old {
                    let left = until.saturating_duration_since(Instant::now());
                    if left.is_zero() {
                        break;
                    }
                    f = shared.frame_cv.wait_timeout(f, left).map(|(g, _)| g).unwrap_or_else(|e| e.into_inner().0);
                }
            }
            let (px, w, h) = match pattern {
                Some(p) => (p, zx::SCREEN_WIDTH as u32, zx::SCREEN_HEIGHT as u32),
                None => (f.pixels.as_slice(), f.width, f.height),
            };
            sink(px, w, h, f.seq);
            seq = f.seq;
            if test_capture {
                fb_copy = Some((px.to_vec(), w));
            }
        };
        window.pre_present_notify();
        // Test captures show the bare picture unless the UI is under test.
        let show_ui = self.test.frames.is_none() || self.cli.test_ui || ai_capture;
        let result = renderer.render(FrameInput {
            framebuffer: &mut copy_fb,
            display: &display,
            area: if show_ui { self.picture_area } else { None },
            egui: if show_ui { self.ui_meshes.as_ref().map(|(p, ppp)| (p.as_slice(), *ppp)) } else { None },
            readback: test_capture || ai_capture,
            meta: video::FrameMeta { motion, ..Default::default() },
        });
        match result {
            Ok(Outcome::Presented(rb)) => {
                self.renderer_failures = 0;
                if seq != self.last_seq {
                    self.test.presented_new += 1;
                }
                self.last_seq = seq;
                self.test.presented += 1;
                self.test.render_ms_total += renderer.last_cpu_ms as f64;
                self.fps_count += 1;
                if let Some((start, n)) = &mut self.probe {
                    const WARMUP: u32 = 10;
                    const SAMPLES: u32 = 60;
                    *n += 1;
                    if *n == WARMUP {
                        *start = Instant::now();
                    } else if *n == WARMUP + SAMPLES {
                        let hz = SAMPLES as f32 / start.elapsed().as_secs_f32();
                        // Faster than any display: the presents were not paced.
                        if hz < 400.0 {
                            log::info!("display refresh measured: {hz:.2} Hz");
                            self.measured_hz = Some(hz);
                        }
                        self.probe = None;
                        self.sync_check = Instant::now();
                    }
                }
                if ai_capture {
                    self.ui.ai_capture_ready(screenshot::studio_png(rb.as_ref()));
                    self.ui_dirty = true;
                    window.request_redraw();
                }
                if test_capture && let Some(rb) = rb {
                    self.finish_capture(el, fb_copy.as_ref().map(|(p, w)| (p.as_slice(), *w)), &rb);
                }
            }
            Ok(Outcome::Skipped) => {
                if ai_capture {
                    self.ui.ai_capture_ready(Err("The Studio frame was skipped. Try again when the window is visible.".into()));
                    self.ui_dirty = true;
                }
                self.repaint_at = Some(Instant::now() + Duration::from_millis(16));
            }
            Err(e) => {
                if ai_capture {
                    self.ui.ai_capture_ready(Err(format!("Could not capture the Studio window: {e}")));
                    self.ui_dirty = true;
                }
                if e.is_device_lost() {
                    log::error!("the GPU device was lost; restarting the renderer");
                } else {
                    log::error!("render: {e}");
                }
                self.renderer = None;
                // (A new renderer: build the UI again, not the old meshes.)
                self.ui_meshes = None;
                self.renderer_failures += 1;
                if self.renderer_failures > 3 {
                    self.fatal(el, &format!("The GPU stopped working: {e}"));
                    return;
                }
                match self.create_renderer(&window) {
                    Ok(r) => {
                        self.ui.toast(Level::Warning, format!("Graphics restarted after: {e}"));
                        self.renderer = Some(r);
                        window.request_redraw();
                    }
                    Err(e2) => self.fatal(el, &e2),
                }
            }
        }
        let now = Instant::now();
        let el_s = now.duration_since(self.fps_start).as_secs_f32();
        if el_s >= 0.5 {
            self.display_fps = self.fps_count as f32 / el_s;
            self.fps_count = 0;
            self.fps_start = now;
        }
        // Display sync (and measuring the refresh rate): present at every
        // vertical blank, FIFO paces the loop.
        if (self.sync_k.is_some() && !status.paused) || self.probe.is_some() {
            window.request_redraw();
        }
        if let Some(d) = repaint {
            if d.is_zero() {
                window.request_redraw();
            } else if d < Duration::from_secs(3600) {
                let at = now + d;
                self.repaint_at = Some(self.repaint_at.map_or(at, |t| t.min(at)));
            }
        }
    }

    fn finish_capture(&mut self, el: &ActiveEventLoop, fb: Option<(&[u32], u32)>, rb: &video::Readback) {
        self.test.capture_pending = false;
        if let Some(path) = self.test.screenshot.clone() {
            if let Some((fb, fb_w)) = fb {
                let crop = crate::emu::scale_crop(crate::config::Border::Full.crop(), fb_w);
                let (w, h, rgba) = screenshot::framebuffer_rgba(fb, fb_w, crop);
                report_write(&path, screenshot::write_png(&path, w, h, &rgba));
            }
            let gpu_path = gpu_png_path(&path);
            report_write(&gpu_path, screenshot::write_png(&gpu_path, rb.width, rb.height, &rb.rgba));
        }
        log::info!(
            "test: captured frame {} ({}x{} read back from the swapchain)",
            self.emu.status().frame,
            rb.width,
            rb.height
        );
        el.exit();
    }

    fn shutdown(&mut self) {
        if self.shut_down {
            return;
        }
        self.shut_down = true;
        // An AI CLI the designer is running must not outlive the app.
        #[cfg(feature = "ai")]
        ferrite_ai::designer::cli::stop_all();
        // Keep the Editor's tabs and unsaved text for next time (autosave
        // files in the data folder; the user's files are not written), and
        // the text in front as before tabs.
        self.save_editor_session();
        self.save_config();
        let st = self.emu.status().clone();
        let recreations = self.renderer.as_ref().map_or(0, |r| r.swapchain_count);
        self.emu.shutdown();
        if let Some(w) = self.window.clone() {
            self.release_mouse(&w);
        }
        // The renderer (surface) must go before the window.
        self.renderer = None;
        self.egui_state = None;
        self.window = None;
        self.audio = None;
        if self.is_test() {
            let t = &self.test;
            let avg = if t.presented > 0 { t.render_ms_total / t.presented as f64 } else { 0.0 };
            let (errors, warnings) = crate::validation_counts();
            let net = st.net.as_ref().map_or_else(String::new, |n| {
                format!(
                    " net_phase={} net_ping_ms={:.0} net_checks={} net_desyncs={} net_rollbacks={} net_transfers={}",
                    n.phase.replace(' ', "_"),
                    n.stats.ping_ms.unwrap_or(-1.0),
                    n.stats.checks,
                    n.stats.desyncs,
                    n.stats.rollbacks,
                    n.stats.transfers
                )
            });
            let audio = st.audio.as_ref().map_or_else(
                || "audio=none".to_string(),
                |a| {
                    format!(
                        "audio_latency_ms={:.1} audio_queue_ms={:.1} audio_target_ms={:.0} rate_correction_ppm={:.0} underruns={}",
                        a.latency_ms, a.queue_ms, a.target_ms, a.correction_ppm, a.underruns
                    )
                },
            );
            println!(
                "ferrite-test: frames={} speed_pct={:.1} emu_frame_ms={:.3} cpu_mhz={:.1} display_synced={} presented={} new_frames_presented={} render_cpu_ms_avg={:.3} swapchains={} seconds={:.2} {} validation_errors={} validation_warnings={}",
                st.frame,
                st.speed_pct,
                st.frame_ms,
                st.cpu_mhz,
                st.display_synced,
                t.presented,
                t.presented_new,
                avg,
                recreations,
                t.started.elapsed().as_secs_f64(),
                audio,
                errors,
                warnings
            );
            if !net.is_empty() {
                println!("ferrite-net:{net}");
            }
            if errors > 0 && self.exit_code == 0 {
                self.exit_code = 2;
            }
        }
    }
}

/// Vertical blanks per emulated frame for a display refreshing at `hz`:
/// the `k` (1-4) that brings it to 49-51 Hz, if any.
pub fn sync_divider(hz: f32) -> Option<u32> {
    (1..=4u32).find(|&k| (49.0..=51.0).contains(&(hz / k as f32)))
}

pub fn gpu_png_path(path: &Path) -> PathBuf {
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "screenshot".into());
    path.with_file_name(format!("{stem}-gpu.png"))
}

pub fn report_write(path: &Path, r: Result<(), String>) {
    match r {
        Ok(()) => println!("wrote {}", path.display()),
        Err(e) => log::error!("{e}"),
    }
}

impl ApplicationHandler<UserEvent> for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        if let Err(e) = self.create_window(el) {
            self.fatal(el, &e);
        }
    }

    fn user_event(&mut self, _el: &ActiveEventLoop, _event: UserEvent) {
        self.emu.clear_wake();
        if let Some(w) = &self.window {
            w.request_redraw();
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        if self.studio_monitor.as_ref().is_some_and(|(_, w)| w.id() == id) {
            self.studio_monitor_event(event);
            return;
        }
        if self.window.as_ref().is_none_or(|w| w.id() != id) { return; }
        let Some(window) = self.window.clone() else { return };
        if !matches!(event, WindowEvent::RedrawRequested) {
            self.ui_dirty = true;
        }
        if let Some(state) = self.egui_state.as_mut() {
            let r = state.on_window_event(&window, &event);
            // (egui-winit also says "repaint" for RedrawRequested itself;
            // following that would redraw at the display rate forever.)
            if r.repaint && !matches!(event, WindowEvent::RedrawRequested) {
                window.request_redraw();
            }
        }
        match event {
            WindowEvent::CloseRequested => {
                if self.confirm(Media::Quit, "quitting", Action::Quit) {
                    el.exit();
                }
                window.request_redraw();
            }
            WindowEvent::Resized(size) => {
                log::debug!("resized to {}x{}", size.width, size.height);
                if let Some(r) = &mut self.renderer {
                    r.resize(size.width, size.height);
                }
                window.request_redraw();
            }
            WindowEvent::Focused(focused) => {
                if !focused {
                    self.release_keys();
                    self.release_mouse(&window);
                }
                let app_focused = focused || self.studio_monitor.as_ref().is_some_and(|(_, w)| w.has_focus());
                self.pause_for_window_focus(app_focused);
            }
            WindowEvent::Occluded(o) => {
                self.occluded = o;
                self.sync_check = Instant::now();
            }
            // Possibly another monitor: measure again.
            WindowEvent::Moved(_) | WindowEvent::ScaleFactorChanged { .. } => {
                self.measured_hz = None;
                self.sync_check = Instant::now();
            }
            WindowEvent::ModifiersChanged(m) => {
                self.mods = m.state();
                if self.mouse_captured && self.mods.control_key() && self.mods.alt_key() {
                    self.release_mouse(&window);
                    self.ui.toast(Level::Info, "Mouse released");
                }
            }
            WindowEvent::KeyboardInput { event, is_synthetic, .. } => {
                // X11 synthesises presses for keys held when focus arrives.
                if !(is_synthetic && event.state == ElementState::Pressed) {
                    self.key(el, &window, &event);
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.pointer = Some((position.x, position.y));
                // The mouse joystick, position style: the pointer from the
                // picture's middle.
                if self.mouse_captured
                    && self.cfg.input.mouse_joystick
                    && self.cfg.input.mouse_joy_style == crate::input::mouse_joy::Style::Position
                    && let Some(p) = self.picture_px(self.cfg.machine.model())
                {
                    let (hw, hh) = (p.w as f64 / 2.0, p.h as f64 / 2.0);
                    let x = (position.x - p.x as f64 - hw) / hw.max(1.0);
                    let y = (position.y - p.y as f64 - hh) / hh.max(1.0);
                    self.mouse_ctl.joy.set_position(x as f32, y as f32);
                }
                // The gun keeps its aim while the pointer is in a menu.
                if self.emu.status().light_gun.is_some() && !self.ui.mouse_blocked {
                    self.aim_gun();
                }
                self.last_cursor_move = Instant::now();
                if self.cursor_hidden && !self.mouse_captured {
                    window.set_cursor_visible(true);
                    self.cursor_hidden = false;
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let bit = match button {
                    MouseButton::Left => 1,
                    MouseButton::Right => 2,
                    MouseButton::Middle => 4,
                    _ => 0,
                };
                self.ui.focus.cancel_tap();
                // A menu is up or the pointer is on the menu bar: the click
                // is the menu's (it picks an item or closes the menu), and
                // so is its release.
                if state == ElementState::Pressed && self.ui.mouse_blocked && !self.mouse_captured {
                    self.swallowed_buttons |= bit;
                    return;
                }
                if state == ElementState::Released && self.swallowed_buttons & bit != 0 {
                    self.swallowed_buttons &= !bit;
                    return;
                }
                let gun = self.emu.status().light_gun.is_some();
                let on_picture = self.pointer_on_picture() && !self.ui.start;
                if self.cfg.input.mouse_joystick && !gun {
                    use crate::input::bindings::MouseButton as B;
                    use crate::input::mouse_joy::Press;
                    let b = match button {
                        MouseButton::Left => B::Left,
                        MouseButton::Right => B::Right,
                        MouseButton::Middle => B::Middle,
                        MouseButton::Back => B::Back,
                        MouseButton::Forward => B::Forward,
                        MouseButton::Other(_) => return,
                    };
                    let pressed = state == ElementState::Pressed;
                    let free = on_picture && !self.ui.busy && !self.egui_ctx.is_pointer_over_egui();
                    self.mouse_ctl.configure(&self.cfg.input);
                    match self.mouse_ctl.button_event(self.mouse_captured, b, pressed, self.mods.control_key(), free) {
                        Press::Capture => self.capture_mouse(&window),
                        Press::Menus => {
                            self.release_mouse(&window);
                            self.ui.open_menus();
                            window.request_redraw();
                        }
                        Press::Command(c, p) => self.bound_command(el, &window, c, p),
                        Press::None => {}
                    }
                    self.send_mouse_joystick();
                } else if gun && button == MouseButton::Left && !self.egui_ctx.is_pointer_over_egui() && on_picture {
                    self.gun_trigger = state == ElementState::Pressed;
                    self.aim_gun();
                } else if self.mouse_captured {
                    if state == ElementState::Pressed {
                        self.mouse_buttons |= bit;
                    } else {
                        self.mouse_buttons &= !bit;
                    }
                    self.emu.send(Command::Mouse { dx: 0, dy: 0, buttons: self.mouse_buttons });
                } else if self.cfg.input.kempston_mouse
                    && state == ElementState::Pressed
                    && button == MouseButton::Left
                    && !self.ui.busy
                    && !self.egui_ctx.is_pointer_over_egui()
                    && on_picture
                {
                    self.capture_mouse(&window);
                }
            }
            WindowEvent::MouseWheel { delta, .. } if self.mouse_captured && self.cfg.input.mouse_joystick => {
                use crate::input::bindings::MouseButton as B;
                let y = match delta {
                    winit::event::MouseScrollDelta::LineDelta(_, y) => y as f64,
                    winit::event::MouseScrollDelta::PixelDelta(p) => p.y,
                };
                if y != 0.0 {
                    self.mouse_ctl.configure(&self.cfg.input);
                    let b = if y > 0.0 { B::WheelUp } else { B::WheelDown };
                    let now = self.mouse_clock.elapsed().as_secs_f64();
                    for (c, p) in self.mouse_ctl.wheel(b, now) {
                        self.bound_command(el, &window, c, p);
                    }
                    self.send_mouse_joystick();
                }
            }
            WindowEvent::DroppedFile(path) => {
                self.open_path(&path);
                window.focus_window();
            }
            WindowEvent::RedrawRequested => self.redraw(el),
            _ => {}
        }
    }

    fn device_event(&mut self, _el: &ActiveEventLoop, _id: winit::event::DeviceId, event: DeviceEvent) {
        if let DeviceEvent::MouseMotion { delta } = event
            && self.mouse_captured
            && !self.ui.mouse_blocked
            && self.cfg.input.mouse_joystick
        {
            if self.cfg.input.mouse_joy_style == crate::input::mouse_joy::Style::Relative {
                self.mouse_ctl.joy.style = crate::input::mouse_joy::Style::Relative;
                self.mouse_ctl.joy.motion(delta.0 as f32, delta.1 as f32);
            }
        } else if let DeviceEvent::MouseMotion { delta } = event
            && self.mouse_captured
            && !self.ui.mouse_blocked
        {
            let k = self.cfg.input.mouse_sensitivity as f64 / self.display_scale();
            self.mouse_accum.0 += delta.0 * k;
            self.mouse_accum.1 += delta.1 * k;
            let dx = self.mouse_accum.0.trunc();
            let dy = self.mouse_accum.1.trunc();
            if dx != 0.0 || dy != 0.0 {
                self.mouse_accum.0 -= dx;
                self.mouse_accum.1 -= dy;
                self.emu.send(Command::Mouse { dx: dx as i32, dy: dy as i32, buttons: self.mouse_buttons });
            }
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        let now = Instant::now();
        if !self.emu.is_running() && !self.shut_down {
            self.fatal(el, "The emulation thread stopped unexpectedly (see the log)");
            return;
        }
        // Lost sound device: try to reopen it now and then.
        if now >= self.audio_retry {
            self.audio_retry = now + Duration::from_secs(3);
            let failed = self.audio.as_ref().is_some_and(|a| a.stats.failed.load(std::sync::atomic::Ordering::Relaxed));
            if failed {
                self.audio = None;
                match audio::open(self.cfg.audio.volume) {
                    Ok((out, sink)) => {
                        self.ui.toast(Level::Info, format!("Sound restored: {}", out.description));
                        self.ui.music.set_audio(Some(out.preview.clone()));
                        self.audio = Some(out);
                        self.emu.send(Command::SetAudio(Some(sink)));
                    }
                    Err(e) => log::warn!("sound device still unavailable: {e}"),
                }
            }
        }
        if let Some(t) = self.cfg_dirty
            && now.duration_since(t) > Duration::from_secs(3)
        {
            self.save_config();
        }
        // The Editor's unsaved text: autosaved every 30 s while it changes.
        if !self.is_test() && !self.shut_down && self.ui.assembler.autosave_due(crate::ui::assembler::clock()) {
            self.save_editor_session();
            self.save_config();
        }
        let mut next = now + Duration::from_millis(250);
        if let Some(t) = self.repaint_at {
            if t <= now {
                self.repaint_at = None;
                if let Some(w) = &self.window {
                    w.request_redraw();
                }
            } else {
                next = next.min(t);
            }
        }
        if let Some(t) = self.ui.next_deadline() {
            if t <= now {
                if let Some(w) = &self.window {
                    w.request_redraw();
                }
            } else {
                next = next.min(t);
            }
        }
        // Periodic redraw while idle (paused): keeps the title and overlay fresh.
        if now.duration_since(self.fps_start) > Duration::from_millis(500)
            && let Some(w) = &self.window
        {
            w.request_redraw();
        }
        el.set_control_flow(ControlFlow::WaitUntil(next));
    }

    fn exiting(&mut self, _el: &ActiveEventLoop) {
        self.shutdown();
    }
}

/// Every file under `dir` with its path relative to `root` ('/'-separated).
pub(crate) fn collect_files(root: &Path, dir: &Path, out: &mut Vec<(String, Vec<u8>)>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            let before = out.len();
            collect_files(root, &p, out);
            if out.len() == before {
                // An empty folder (e.g. esxDOS's TMP): a path ending in '/'.
                let rel = p
                    .strip_prefix(root)
                    .unwrap_or(&p)
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
                    .join("/");
                out.push((format!("{rel}/"), Vec::new()));
            }
        } else if let Ok(data) = std::fs::read(&p) {
            let rel = p
                .strip_prefix(root)
                .unwrap_or(&p)
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/");
            out.push((rel, data));
        }
    }
}


/// "USR 0 mode" / "128 BASIC".
fn mode_name(mode: zx::Tape128Mode) -> &'static str {
    match mode {
        zx::Tape128Mode::Usr0 => "USR 0 mode",
        zx::Tape128Mode::Basic48 => "48 BASIC",
        _ => "128 BASIC",
    }
}

/// The toast's note on how a 128K started a tape: "in USR 0 mode: the tape
/// has no 128K-only BASIC. Machine > Reload in 128 BASIC to change."
/// "in USR 0 mode: nothing on the tape needs 128 BASIC. Machine > Reload in
/// 128 BASIC to change." `library_usr0`: the library asked for USR 0 mode.
fn tape_start_note(start: zx::TapeStart, library_usr0: bool) -> String {
    let other = if start.mode == zx::Tape128Mode::Usr0 { zx::Tape128Mode::Basic128 } else { zx::Tape128Mode::Usr0 };
    let why = if library_usr0 && start.reason == zx::TapeStartReason::Chosen {
        "the library says to load it that way".to_string()
    } else {
        start.reason_text()
    };
    format!("in {}: {why}. Machine > Reload in {} to change.", mode_name(start.mode), mode_name(other))
}

#[cfg(test)]
mod tests {
    use super::{sync_divider, tape_start_note};

    #[test]
    fn tape_start_toast() {
        use zx::{Tape128Mode, TapeStart, TapeStartReason};
        let usr0 = TapeStart { mode: Tape128Mode::Usr0, reason: TapeStartReason::No128Basic };
        assert_eq!(
            tape_start_note(usr0, false),
            "in USR 0 mode: nothing on the tape needs 128 BASIC. Machine > Reload in 128 BASIC to change."
        );
        let pages = TapeStart { mode: Tape128Mode::Basic128, reason: TapeStartReason::Pages128k };
        assert_eq!(
            tape_start_note(pages, false),
            "in 128 BASIC: its code pages the 128K's memory. Machine > Reload in USR 0 mode to change."
        );
        let chosen = TapeStart { mode: Tape128Mode::Usr0, reason: TapeStartReason::Chosen };
        assert!(tape_start_note(chosen, true).contains("the library says"));
        assert!(tape_start_note(chosen, false).contains("chosen in the settings"));
    }

    #[test]
    fn display_sync_divider() {
        assert_eq!(sync_divider(50.0), Some(1));
        assert_eq!(sync_divider(49.92), Some(1));
        assert_eq!(sync_divider(100.0), Some(2));
        assert_eq!(sync_divider(150.0), Some(3));
        assert_eq!(sync_divider(200.0), Some(4));
        for hz in [59.94, 60.0, 75.0, 120.0, 144.0, 165.0, 240.0] {
            assert_eq!(sync_divider(hz), None, "{hz}");
        }
    }
}
