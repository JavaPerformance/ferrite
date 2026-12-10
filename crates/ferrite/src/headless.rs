//! `--frames N --headless`: emulate and render off-screen, no window.
//!
//! Every frame goes through the same Vulkan path as the window (staging
//! upload, filter shader, egui overlay with `--test-ui`), two frames in
//! flight; the last one is read back.

use std::process::ExitCode;
use std::time::{Duration, Instant};

use crate::app::{gpu_png_path, report_write};
use crate::cli::Cli;
use crate::config::{Border, Config};
use crate::emu::Status;
use crate::screenshot;
use crate::ui::{Ui, UiInput};
use crate::video::{self, FrameInput, Outcome, Renderer};

/// Machine choice for a file given on the command line, on `model`: the
/// assessment (full trials: headless runs are deterministic) and the
/// machine to switch to, when `[tape] switch_machine = "auto"` would.
fn machine_choice(
    cfg: &Config,
    model: zx::Model,
    path: &std::path::Path,
    name: &str,
    data: &[u8],
) -> Option<(Option<zx::Model>, zx::Assessment)> {
    use crate::app::automodel::{plan, project_clue, Plan};
    let known = zx::Known { current: Some(model), project: project_clue(path), library: None };
    let a = zx::assess(name, data, &known, zx::Budget::FULL).ok().filter(|a| a.is_tape())?;
    let to = match plan(&a, &cfg.tape, model, cfg.machine.ay_on_48k) {
        Plan::Switch { model, .. } => Some(model),
        Plan::Ask { model, .. } => {
            log::info!("machine choice would ask: {} for {name} ({})", zx::short_name(model), a.summary());
            None
        }
        Plan::OfferAy => {
            log::info!("machine choice would offer the AY on the 48K for {name}");
            None
        }
        Plan::Load => None,
    };
    Some((to, a))
}

pub fn run(cli: &Cli, cfg: &Config) -> ExitCode {
    // --play-glimmerwood: what Help > Play Glimmerwood does (its tape
    // settings, a 128K, then its tape after the files).
    let demo = cli.play_glimmerwood;
    let mut cfg = cfg.clone();
    if demo {
        crate::demo::tape_settings(&mut cfg);
        cfg.machine.model = crate::demo::MODEL.id().to_string();
    }
    let cfg = &cfg;
    let model = cfg.machine.model();
    if cli.frames.is_none() && cli.script.is_none() {
        log::error!("--headless needs --frames N or --script FILE");
        return ExitCode::from(2);
    }
    // --script: a UI script drives the run (the UI is shown; the run ends
    // with the script unless --frames ends it first).
    let mut script = match &cli.script {
        Some(p) => match crate::script::Runner::load(p) {
            Ok(r) => Some(r),
            Err(e) => {
                log::error!("{e}");
                return ExitCode::FAILURE;
            }
        },
        None => None,
    };
    let test_ui = cli.test_ui || script.is_some();
    let frames = cli.frames.unwrap_or(if script.is_some() { 1_000_000 } else { 1 }).max(1);
    let mut m = zx::Machine::new(model);
    m.set_options(cfg.machine_options());
    m.set_sample_rate(48_000.0);
    // Machine choice for the tapes (as the studio's: switches by itself
    // only; it cannot ask).
    let mut choice = None;
    // The file loaded (S7: the Study panel's session carries it).
    let mut loaded: Option<(String, Vec<u8>)> = None;
    for f in &crate::cli::split_files(&cli.files).1 {
        match std::fs::read(f) {
            Ok(data) => {
                let name = f.file_name().unwrap_or_default().to_string_lossy().to_string();
                if m.frame_count() < 150
                    && let Some((to, a)) = machine_choice(cfg, m.model(), f, &name, &data)
                {
                    if let Some(to) = to {
                        log::info!("{}", crate::app::automodel::message(&a));
                        m = zx::Machine::new(to);
                        // The 128K tape mode as set (Auto: zx's rule, as in
                        // the studio).
                        let options = cfg.machine_options();
                        m.set_options(options);
                        m.set_sample_rate(48_000.0);
                    }
                    choice = Some(a);
                }
                match m.load_file(&name, &data) {
                    Ok(info) => {
                        log::info!("loaded {}: {:?}", f.display(), info.kind);
                        loaded = Some((name.clone(), data.clone()));
                    }
                    Err(e) => log::error!("{}: {e}", f.display()),
                }
            }
            Err(e) => log::error!("{}: {e}", f.display()),
        }
    }
    // Frames with the AY audible (machine choice's check, for the summary).
    let mut ay_frames = 0u32;
    if demo {
        match m.load_file(crate::demo::NAME, crate::demo::TAPE) {
            Ok(info) => log::info!("loaded {}: {:?}", crate::demo::NAME, info.kind),
            Err(e) => log::error!("{}: {e}", crate::demo::NAME),
        }
    }

    let size = cli.size.unwrap_or_else(|| video::initial_window_size(cfg, model));
    let validation = cli.validation || cfg!(debug_assertions);
    let mut r = match Renderer::new_offscreen(size, &cfg.video.gpu, validation) {
        Ok(r) => r,
        Err(e) => {
            log::error!("Vulkan: {e}");
            return ExitCode::FAILURE;
        }
    };
    log::info!("headless: {}x{} on {}, filter {:?}", size.0, size.1, r.gpu_name(), cfg.video.filter);

    let egui_ctx = egui::Context::default();
    egui_ctx.set_visuals(egui::Visuals::dark());
    crate::ui::style(&egui_ctx);
    let mut ui = Ui::new();
    // The Editor's tabs as the app would start with them (read only: a
    // headless run saves no session).
    ui.assembler = crate::ui::assembler::Assembler::at_start(cfg);
    let mut ui_cfg = cfg.clone();
    ui.restore_layout(&mut ui_cfg.ui.layout);
    match cli.ui_mode.as_deref() {
        Some("studio") => ui_cfg.ui.layout.mode = crate::config::UiMode::Studio,
        Some("play") => ui_cfg.ui.layout.mode = crate::config::UiMode::Play,
        // The overlay test: menu bar and statistics over the picture.
        _ => {
            ui.menu_pinned = true;
            ui_cfg.video.show_stats = true;
        }
    }
    // The bezel (D12) shows in play mode: the display follows the mode.
    let display = video::display_settings(&ui_cfg, model);
    crate::ui::open_windows(&mut ui, &cli.open_window);
    if cli.open_window.iter().any(|w| w.starts_with("game-scope")) {
        ui.demo_game_scope(&mut ui_cfg, cli.open_window.iter().any(|w| w == "game-scope-open"));
    }
    let (project, _) = crate::cli::split_files(&cli.files);
    if let Some(p) = &project
        && let Err(e) = ui.open_project(p, &mut ui_cfg)
    {
        log::error!("{e}");
    }
    if project.is_some() && cli.open_window.last().is_some_and(|w| w == "music" || w.starts_with("music:") || w == "music-play") {
        ui.open_tab(ui.music.selected_view());
    }
    if demo {
        ui.controls.game = crate::demo::game();
        ui.controls.game_started(true);
    }
    // --open-window project-run: build the project and run its tape, as
    // the Project tab's Run does.
    let project_run = cli.open_window.iter().any(|w| w == "project-run");
    // The tape run (the session history's media, as the studio's: the
    // performance lab replays and compares it).
    let mut run_tape: Option<(String, Vec<u8>)> = demo.then(|| (crate::demo::NAME.to_string(), crate::demo::TAPE.to_vec()));
    if project_run {
        ui.project.open_and_build(&mut ui.debug.symbols);
        match ui.project.built_tape() {
            Some((name, data, model)) => {
                m = zx::Machine::new(model);
                m.set_options(cfg.machine_options());
                m.set_sample_rate(48_000.0);
                if let Err(e) = m.load_file(&name, &data) {
                    log::error!("{name}: {e}");
                }
                run_tape = Some((name, data));
            }
            None => log::error!("project-run: the project did not build"),
        }
    }
    // --open-window source-break=FILE:LINE (source-if, source-after,
    // source-profile): the Source tab's engine on this machine.
    let mut source = crate::emu::HeadlessSource::from_args(&cli.open_window);
    if let Some(s) = source.as_mut() {
        s.set_debug_info(ui.project.debug_info().map(|d| std::sync::Arc::new(d.clone())));
    }
    let ppp = cli.ui_scale.unwrap_or(1.0).clamp(0.5, 4.0);
    let mut status = Status { model: m.model(), ..Status::default() };
    let mut rom_frames = 0u32;
    // Frames since a tape last loaded (what the probe would cover).
    let mut playing = 0u32;
    let mut pattern = cli.test_pattern.then(screenshot::test_pattern);
    if let Some(name) = &cli.pattern
        && video::patterns::pattern(name, 0).is_none()
    {
        let names: Vec<&str> = video::patterns::NAMES.iter().map(|n| n.0).collect();
        log::error!("unknown --pattern {name}; choose one of {}", names.join(", "));
        return ExitCode::from(2);
    }
    let mut audio = Vec::new();
    let (mut emu_time, mut render_time) = (Duration::ZERO, Duration::ZERO);
    let mut readback = None;
    let mut title_frame = None;
    // The performance view (Statistics, its overlay, the frame timeline),
    // as the emulation thread feeds it.
    let mut perf = crate::perf::PerfTracker::new();
    let mut perf_on = false;
    // Its lab (S1 phases 2-3): jobs run at once here, for the scripts.
    // `--open-window perf-b=PROJECT`: Compare runs this project's build
    // as B (a changed copy, built here), named by its own symbols, in
    // place of the project's own build.
    let mut lab = crate::perf_lab::LabEngine::default();
    let perf_b = cli.open_window.iter().find_map(|w| w.strip_prefix("perf-b=")).and_then(|p| {
        let built = crate::project::Project::open(std::path::Path::new(p)).and_then(|pr| pr.build().map_err(|f| f.message));
        match built {
            Ok(b) => {
                let files = &b.project.output.files;
                let f = files.iter().find(|f| f.name.ends_with(".tap")).or_else(|| files.first())?;
                let mut syms = crate::symbols::Symbols::default();
                syms.set_source("project", b.project.output.symbols.clone());
                let names = crate::perf_lab::Names(std::sync::Arc::new(syms));
                Some(((f.name.clone(), std::sync::Arc::new(f.data.clone())), names))
            }
            Err(e) => {
                log::error!("perf-b: {p}: {e}");
                None
            }
        }
    });
    let mut usage_on = false;
    let mut access_on = false;
    let mut keyboard = crate::input::keyboard::Keyboard::new(
        cfg.input.keyboard_mode,
        cfg.input.keyboard_joystick != crate::config::Joystick::None,
        crate::input::keyboard::fire_key(&cfg.input.fire_key),
    );
    let mut keys_applied = 0u64;
    let mut frames_run = 0u64;
    // Scripts: the session history (S4: Rewind held, the timeline).
    let mut travel = (script.is_some() && cfg.speed.rewind).then(crate::script_travel::ScriptTravel::new);
    // S7: the Study panel studies the session, so it carries its tape as
    // the studio's does.
    if run_tape.is_none() && cli.open_window.iter().any(|w| w.starts_with("study")) {
        run_tape = loaded.take();
    }
    if let (Some(t), Some((name, data))) = (travel.as_mut(), run_tape) {
        let media = zx_history::Media { name: name.clone(), data: std::sync::Arc::new(data) };
        t.h.begin(&m, zx_history::Origin::load(name, Some(media)));
    }
    // S8: the crash detector beside the history, as the emulation thread's.
    let mut crash = crate::crash::CrashWatch::new();
    let mut crash_debug = ui.project.debug_info().map(|d| std::sync::Arc::new(d.clone()));
    crash.set_build(ui.project.build_facts(crash_debug.clone()));
    for i in 0..frames {
        frames_run = i + 1;
        // The script is done: one more frame shows its last step's effect.
        let script_done = script.as_ref().is_some_and(|r| r.done());
        if project_run && i == 2 {
            // The tabs (and the mode) asked for, in front of the build's
            // output.
            let tabs: Vec<String> = cli
                .open_window
                .iter()
                .filter(|w| {
                    w.starts_with("tab:")
                        || w.ends_with("-mode")
                        || (w.starts_with("source-") && !w.starts_with("source-watch="))
                })
                .cloned()
                .collect();
            crate::ui::open_windows(&mut ui, &tabs);
        }
        if let Some((p, entries)) = source.as_mut().and_then(|s| s.arm(i, &mut m)) {
            perf.source = Some(p);
            perf.source_entries = entries;
        }
        if test_ui {
            let on = ui.perf_watched(&ui_cfg) || perf.source.is_some();
            if on {
                // (No Kit telemetry: the loop the lab found, if any.)
                perf.set_telemetry(crate::perf_lab::with_loop(ui.perf_telemetry(), lab.detected()));
            } else if perf_on {
                perf.reset();
            }
            perf_on = on;
            m.set_perf(on.then(|| perf.config()));
            let usage = ui.watch(&ui_cfg.ui.layout).1.is_some_and(|v| v.frame_usage);
            if usage != usage_on {
                usage_on = usage;
                m.set_frame_usage(usage);
            }
            // The access map (the Memory budget's writes since load).
            let access = ui.watch(&ui_cfg.ui.layout).1.is_some_and(|v| v.access);
            if access != access_on {
                access_on = access;
                m.set_access_tracking(access);
            }
        }
        // The script's inputs for this frame, routed as the app routes them.
        let mut routed = crate::script::Routed::default();
        if let Some(r) = script.as_mut() {
            let inputs = r.begin_frame(&ui, &ui_cfg.ui.layout);
            let layout = ui_cfg.ui.layout.clone();
            routed = crate::script::route(inputs, &mut ui, &status, &layout, &mut keyboard);
            if let Some(k) = routed.keys {
                crate::script::apply_keys(&mut m, &mut keys_applied, k);
                r.note_keys(k);
            }
            if let Some(t) = travel.as_mut() {
                t.input(&routed, cfg, &mut m);
            }
            for c in std::mem::take(&mut routed.commands) {
                r.note_action(format!("shortcut:{c:?}"));
                if let Some(a) = ui.debugger_shortcut(c, &status, &layout) {
                    r.note_action(format!("{a:?}"));
                }
            }
        }
        let t = Instant::now();
        let frame_st = match (source.as_mut(), travel.as_mut()) {
            (Some(s), _) => s.run_frame(&mut m),
            (None, Some(t)) => {
                let mut st = zx::FrameStatus::default();
                t.frame(&mut m, |m| st = m.run_frame());
                crash.after_frame(&t.h, &m, crash_debug.as_ref());
                st
            }
            (None, None) => m.run_frame(),
        };
        if perf_on {
            perf.after_frame(&mut m);
        }
        if frame_st.tape_loading {
            playing = 0;
            rom_frames = 0;
            m.reset_input_probe();
        } else {
            playing += 1;
        }
        audio.clear();
        m.take_audio(&mut audio);
        if let Some(regs) = m.ay_registers() {
            let mixer = regs[7];
            ay_frames += (0..3).any(|c| regs[8 + c] & 0x1F != 0 && ((mixer >> c) & 1 == 0 || (mixer >> (c + 3)) & 1 == 0)) as u32;
        }
        emu_time += t.elapsed();
        if demo && title_frame.is_none() && crate::demo::title_up(|a| m.peek(a)) {
            title_frame = Some(m.frame_count());
        }

        let last = i + 1 == frames || script_done;
        let mut prims = Vec::new();
        let mut area = None;
        if m.cpu().pc < 0x4000 {
            rom_frames += 1;
        }
        let mut shot = None;
        if test_ui {
            // What the emulation thread would publish for the tabs shown.
            status.frame = m.frame_count();
            status.speed_pct = 100.0;
            status.tape_loading = frame_st.tape_loading;
            let tape = m.tape_summary();
            status.tape_inserted = tape.is_some();
            status.tape_playing = tape.is_some_and(|t| t.playing);
            status.debug = ui.watch(&ui_cfg.ui.layout).1.map(|v| {
                let mut d = crate::emu::DebugSnapshot::of(&m);
                if v.access {
                    d.access = std::sync::Arc::new(m.take_access_map());
                }
                d
            });
            if let Some(t) = travel.as_mut() {
                t.fill(&mut status);
            }
            status.crash = crash.status();
            status.usage = crate::emu::UsageInfo::of(&m);
            status.perf = perf_on.then(|| {
                let mut p = perf.status();
                p.lab = Some(lab.snapshot());
                std::sync::Arc::new(p)
            });
            if let Some(s) = &source {
                status.debug_stopped = s.stopped();
                let shown = status.source.as_ref().is_some_and(|x| x.stop.is_some());
                if i % 25 == 0 || last || (s.stopped() && !shown) {
                    let profile = perf.source.as_ref().map(|p| std::sync::Arc::new(p.report(ui.project.debug_info())));
                    status.source = Some(s.status(profile));
                }
            }
            let probe = m.input_probe();
            status.input = crate::emu::InputSeen {
                rows: probe.rows,
                kempston: probe.kempston,
                fuller: probe.fuller,
                reads: probe.keyboard_reads,
                rom_share: rom_frames as f32 / playing.max(1) as f32,
                seconds: playing as f32 / 50.0,
                keys: m.key_matrix(),
                generation: 1,
            };
            let window = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(size.0 as f32 / ppp, size.1 as f32 / ppp));
            let mut raw = egui::RawInput {
                screen_rect: Some(window),
                time: Some(i as f64 / 50.0),
                events: std::mem::take(&mut routed.events),
                ..Default::default()
            };
            raw.viewports.entry(egui::ViewportId::ROOT).or_default().native_pixels_per_point = Some(ppp);
            ui.focus.filter(&mut raw);
            let input = UiInput {
                status: &status,
                gpu: r.gpu_name(),
                present_mode: "offscreen".into(),
                validation: r.validation_enabled(),
                audio: None,
                file_name: None,
                render_ms: r.last_cpu_ms,
                display_fps: 50.0,
                mouse_captured: false,
                fullscreen: false,
                refresh_hz: None,
                display: &display,
            };
            // Motion (D9) never runs headless (no display sync): say why.
            let mv = &ui_cfg.video.motion;
            let mode = video::motion::effective(mv.mode, mv.warned);
            let why = video::motion::decide(mode, None, false, false);
            video::motion::set_status(video::motion::status_line(mode, why, None, &Default::default()));
            let (mut full, actions) = crate::ui::run_frame_with_actions(&egui_ctx, raw, |root| ui.draw(root, &mut ui_cfg, &input));
            if let Some(r) = script.as_mut() {
                for a in &actions {
                    r.note_action(format!("{a:?}"));
                }
                shot = r.end_frame(&full.shapes, crate::script::Areas::of(&ui, window));
            }
            // The few actions a script needs here: a built tape to run,
            // the graphics studio.
            for a in actions {
                if script.as_mut().is_some_and(|r| r.apply_dialog(&a, &mut ui, &mut ui_cfg)) {
                    continue;
                }
                if let Some(t) = travel.as_mut() {
                    t.action(&mut m, &a);
                    // S7: the Study panel's mark and its session (saved as
                    // the emulation thread does).
                    match &a {
                        crate::ui::Action::Travel(crate::ui::travel::TravelAct::Cmd(crate::emu::TravelCmd::Mark(label))) => {
                            t.h.mark(zx_history::MarkKind::Death, label.clone());
                        }
                        crate::ui::Action::Travel(crate::ui::travel::TravelAct::Cmd(crate::emu::TravelCmd::SaveReplay(path))) => {
                            match t.h.save_replay(&m, "Ferrite (headless)") {
                                Ok(data) => {
                                    if let Err(e) = std::fs::write(path, data) {
                                        log::error!("{}: {e}", path.display());
                                    }
                                }
                                Err(e) => log::error!("save replay: {e}"),
                            }
                        }
                        _ => {}
                    }
                    // S8: "Why did it crash?" and its moments.
                    if let crate::ui::Action::Travel(crate::ui::travel::TravelAct::Cmd(crate::emu::TravelCmd::Crash(c))) = &a {
                        match c {
                            crate::crash::CrashCmd::GoTo { frame, sub } => {
                                if let Err(e) = t.h.seek(&mut m, zx_history::Pos { frame: *frame, sub: *sub }) {
                                    log::warn!("crash: {e}");
                                }
                                t.fill(&mut status);
                            }
                            c => crash.command(&mut t.h, &mut m, crash_debug.as_ref(), c),
                        }
                    }
                }
                match a {
                    // The Statistics tab's lab, its target and reset.
                    crate::ui::Action::Perf(crate::emu::PerfCmd::Lab(c, names)) => {
                        let (c, names) = match (c, &perf_b) {
                            (crate::perf_lab::LabCmd::Compare(_), Some((tape, b_names))) => {
                                (crate::perf_lab::LabCmd::Compare(Some(tape.clone())), b_names.clone())
                            }
                            (c, _) => (c, names),
                        };
                        let st = perf.status();
                        let cx = crate::perf_lab::LabCtx {
                            h: travel.as_mut().map(|t| &mut t.h),
                            m: &mut m,
                            tel: perf.telemetry().cloned(),
                            status: Some(&st),
                            sync: true,
                        };
                        if let Some(t) = lab.command(c, names, cx)
                            && let Some(tel) = crate::perf_lab::with_loop(ui.perf_telemetry(), Some(t)).filter(|x| x.detected)
                        {
                            perf.set_telemetry(Some(tel));
                            m.set_perf(Some(perf.config()));
                        }
                    }
                    crate::ui::Action::Perf(crate::emu::PerfCmd::Target(t)) => perf.target = t,
                    crate::ui::Action::Perf(crate::emu::PerfCmd::Reset) => perf.reset(),
                    crate::ui::Action::StudioOpenFile(t, p) => ui.open_in_studio(t, p, &mut ui_cfg),
                    crate::ui::Action::StudioSprites => ui.show_sprite_editor(),
                    // U3: a new project from a template, a lesson's project
                    // and its file (as app.rs does).
                    crate::ui::Action::ProjectCreate { dir, name, template, model } => {
                        match crate::project::create_named(&dir, &name, template, model) {
                            Ok(manifest) => {
                                ui.project.created(Ok(()));
                                if let Err(e) = ui.open_project(&manifest, &mut ui_cfg) {
                                    log::error!("{e}");
                                }
                            }
                            Err(e) => ui.project.created(Err(e)),
                        }
                    }
                    crate::ui::Action::ProjectOpenPath(p) => {
                        if let Err(e) = ui.open_project(&p, &mut ui_cfg) {
                            log::error!("{e}");
                        }
                    }
                    crate::ui::Action::ProjectClose => {
                        ui.close_project(&mut ui_cfg, None);
                    }
                    crate::ui::Action::ProjectCloseAnswer(answer) => {
                        ui.close_project(&mut ui_cfg, Some(answer));
                    }
                    crate::ui::Action::Source(crate::emu::SourceCmd::SetDebugInfo(info)) => {
                        if let Some(s) = source.as_mut() {
                            s.set_debug_info(info.clone());
                        }
                        crash_debug = info;
                    }
                    crate::ui::Action::Source(crate::emu::SourceCmd::SetBuild(facts)) => crash.set_build(facts),
                    crate::ui::Action::ShowTab(t) => ui.open_tab(t),
                    // S5: a finding's replay, held at its moment.
                    crate::ui::Action::OpenReplayAt { path, frame } => {
                        if let Some(t) = travel.as_mut() {
                            t.open_replay_at(&mut m, &path, frame);
                        }
                    }
                    crate::ui::Action::AsmOpenAt { path, line } => {
                        if let Err(e) = ui.assembler.open_at(&path, line) {
                            log::error!("{e}");
                        }
                    }
                    crate::ui::Action::Tape(t) => {
                        if let Some(crate::emu::Event::TapePlaying) = t.apply(&mut m) {
                            ui.focus.set(&egui_ctx, crate::ui::focus::Owner::Spectrum);
                        }
                    }
                    crate::ui::Action::RunTape { name, data, model } => {
                        if let Some(model) = model {
                            m = zx::Machine::new(model);
                            m.set_options(cfg.machine_options());
                            m.set_sample_rate(48_000.0);
                            keys_applied = 0;
                        }
                        match m.load_file(&name, &data) {
                            Ok(info) => ui.media_loaded(&egui_ctx, info.kind),
                            Err(e) => log::error!("{name}: {e}"),
                        }
                    }
                    _ => {}
                }
            }
            let ppp = full.pixels_per_point;
            prims = egui_ctx.tessellate(std::mem::take(&mut full.shapes), ppp);
            r.queue_textures(&mut full.textures_delta);
            area = ui.central.map(|c| video::PxRect::from_points(c, ppp));
        }

        if let Some(name) = &cli.pattern {
            pattern = video::patterns::pattern(name, i);
        }
        let t = Instant::now();
        let (fb, fw, fh) = match &pattern {
            Some(p) => (p.as_slice(), zx::SCREEN_WIDTH as u32, zx::SCREEN_HEIGHT as u32),
            None => {
                let (w, h) = m.framebuffer_size();
                (m.framebuffer(), w as u32, h as u32)
            }
        };
        let ai_capture = ui.ai_capture_requested();
        let out = r.render(FrameInput {
            framebuffer: &mut |sink| sink(fb, fw, fh, i),
            display: &display,
            area,
            egui: test_ui.then_some((prims.as_slice(), egui_ctx.pixels_per_point())),
            readback: last || shot.is_some() || ai_capture,
            meta: video::FrameMeta { discontinuity: i == 0, time: Some(i as f64 * 0.02), ..Default::default() },
        });
        render_time += t.elapsed();
        match out {
            Ok(Outcome::Presented(rb)) => {
                if ai_capture {
                    ui.ai_capture_ready(screenshot::studio_png(rb.as_ref()));
                }
                if let (Some(s), Some(rb)) = (&shot, &rb) {
                    let mut path = cli.script_out.clone().unwrap_or_default().join(&s.name);
                    if path.extension().is_none() {
                        path.set_extension("png");
                    }
                    if let Some(dir) = path.parent() {
                        let _ = std::fs::create_dir_all(dir);
                    }
                    let ppp = egui_ctx.pixels_per_point();
                    let (w, h, rgba) = crate::script::crop_rgba(&rb.rgba, rb.width, rb.height, s.rect, ppp, s.half);
                    report_write(&path, screenshot::write_png(&path, w, h, &rgba));
                }
                if rb.is_some() && last {
                    readback = rb;
                }
            }
            Ok(Outcome::Skipped) => {
                if ai_capture {
                    ui.ai_capture_ready(Err("The Studio frame was skipped.".into()));
                }
            }
            Err(e) => {
                if ai_capture {
                    ui.ai_capture_ready(Err(format!("Could not capture the Studio window: {e}")));
                }
                log::error!("render: {e}");
                return ExitCode::FAILURE;
            }
        }
        if last {
            break;
        }
    }

    if let Some(path) = &cli.screenshot {
        let (fb, fw) = match &pattern {
            Some(p) => (p.as_slice(), zx::SCREEN_WIDTH as u32),
            None => (m.framebuffer(), m.framebuffer_size().0 as u32),
        };
        let (w, h, rgba) = screenshot::framebuffer_rgba(fb, fw, crate::emu::scale_crop(Border::Full.crop(), fw));
        report_write(path, screenshot::write_png(path, w, h, &rgba));
        if let Some(rb) = &readback {
            let gpu = gpu_png_path(path);
            report_write(&gpu, screenshot::write_png(&gpu, rb.width, rb.height, &rb.rgba));
        }
    }
    // The display's GPU time (CRT.md D0), averaged over the measured frames.
    let gpu_info = match r.gpu_totals().avg() {
        Some(t) => format!(
            " display_gpu_ms_avg={:.3} signal_gpu_ms_avg={:.3} tube_gpu_ms_avg={:.3}",
            t.display_ms(),
            t.signal_ms,
            t.tube_ms
        ),
        None => String::new(),
    };
    drop(r);
    let (errors, warnings) = crate::validation_counts();
    // The demo: the frame (since the tape started) the title came up, and
    // whether it is up at the end.
    let demo_info = if demo {
        format!(
            " model={} glimmerwood_title_frame={} glimmerwood_title={}",
            m.model().id(),
            title_frame.map_or_else(|| "none".to_string(), |f| f.to_string()),
            if crate::demo::title_up(|a| m.peek(a)) { "yes" } else { "no" },
        )
    } else {
        String::new()
    };
    // Machine choice: the machine at the end, the assessment, and the AY.
    let choice_info = match &choice {
        Some(a) => format!(
            " machine={} machine_choice={}@{} ay_audible_frames={ay_frames}",
            m.model().id(),
            a.best.id(),
            (a.confidence * 100.0).floor()
        ),
        None => String::new(),
    };
    let script_info = match &mut script {
        Some(r) => {
            r.finish_dialogs();
            for f in &r.failures {
                println!("script: {f}");
            }
            format!(" script_steps={} script_failures={}", r.done_steps, r.failures.len())
        }
        None => String::new(),
    };
    let frames = frames_run;
    println!(
        "ferrite-test: frames={frames} emu_ms_avg={:.3} render_ms_avg={:.3} size={}x{} validation={} validation_errors={errors} validation_warnings={warnings}{gpu_info}{demo_info}{choice_info}{script_info}",
        emu_time.as_secs_f64() * 1000.0 / frames as f64,
        render_time.as_secs_f64() * 1000.0 / frames as f64,
        size.0,
        size.1,
        if validation { "requested" } else { "off" },
    );
    if errors > 0 {
        ExitCode::from(2)
    } else if script.is_some_and(|r| !r.failures.is_empty()) {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}
