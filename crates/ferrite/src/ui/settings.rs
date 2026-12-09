//! The Settings tab (U3, UX.md F15): the options from every menu in one
//! searchable place, grouped and explained. Each says where its value
//! comes from when something other than you set it (a game, the library,
//! detection: `scope.rs`), and offers ↺ when it is not the default. The
//! machine and its add-ons and the controls have tabs of their own
//! (Hardware, Controls): here they are shown with a link, not a second
//! copy of their editors.

use egui::RichText;

use super::Action;
use crate::config::{Border, Config, CpuSpeed, Filter, Joystick, PresentMode, Speed, SwitchMachine, TabId};
use crate::scope::{GameScope, Setting};

/// How a setting is edited.
enum Kind {
    Bool(fn(&mut Config) -> &mut bool),
    F32(fn(&mut Config) -> &mut f32, f32, f32, &'static str),
    U32(fn(&mut Config) -> &mut u32, u32, u32, &'static str),
    /// A choice of named values (its own widget; equal to the default?).
    Choice(fn(&mut egui::Ui, &mut Config), fn(&Config, &Config) -> bool),
    /// Edited in another tab: its button.
    Link(TabId, &'static str),
}

pub struct Entry {
    pub group: &'static str,
    pub label: &'static str,
    pub help: &'static str,
    /// More words search finds it by.
    pub words: &'static str,
    kind: Kind,
    /// The per-game setting it is, for its source.
    scope: Option<Setting>,
}

macro_rules! field {
    ($t:ty, $($p:ident).+) => {{
        fn f(c: &mut Config) -> &mut $t {
            &mut c.$($p).+
        }
        f as fn(&mut Config) -> &mut $t
    }};
}

macro_rules! choice {
    ($ty:ident, $($p:ident).+) => {{
        fn w(ui: &mut egui::Ui, c: &mut Config) {
            let v = &mut c.$($p).+;
            egui::ComboBox::from_id_salt(stringify!($($p).+)).selected_text(v.label()).show_ui(ui, |ui| {
                for x in $ty::ALL {
                    ui.selectable_value(v, x, x.label());
                }
            });
        }
        fn same(a: &Config, b: &Config) -> bool {
            a.$($p).+ == b.$($p).+
        }
        Kind::Choice(w, same)
    }};
}

fn e(group: &'static str, label: &'static str, help: &'static str, words: &'static str, kind: Kind) -> Entry {
    Entry { group, label, help, words, kind, scope: None }
}

fn scoped(group: &'static str, label: &'static str, help: &'static str, words: &'static str, kind: Kind, s: Setting) -> Entry {
    Entry { group, label, help, words, kind, scope: Some(s) }
}

/// Every setting, by group.
pub fn entries() -> Vec<Entry> {
    use Kind::*;
    let hw = |b| Link(TabId::Hardware, b);
    let ctl = |b| Link(TabId::Controls, b);
    vec![
        // The machine: the Hardware tab edits these.
        scoped("Machine", "Model", "The Spectrum emulated: 16K, 48K, 128K, +2, +2A, +3, Pentagon.", "machine 48k 128k plus2 plus3 pentagon", hw("Open in Hardware"), Setting::Model),
        scoped("Machine", "AY sound chip on the 48K", "The 128K's sound chip on a 48K (as add-on boards did).", "ay melodik sound", hw("Open in Hardware"), Setting::AyOn48k),
        scoped("Machine", "TurboSound", "Two AY chips: six channels.", "ay two chips", hw("Open in Hardware"), Setting::TurboSound),
        scoped("Machine", "SpecDrum and Covox", "Sample players (drums, speech).", "samples dac", hw("Open in Hardware"), Setting::Specdrum),
        scoped("Machine", "ULAplus", "64 colours on screen.", "palette colours", hw("Open in Hardware"), Setting::Ulaplus),
        scoped("Machine", "Issue 2 keyboard", "Older boards read the EAR bit differently: a few games need it.", "ear", hw("Open in Hardware"), Setting::Issue2),
        scoped("Machine", "Late timings", "Some boards draw the screen a T-state later: a few demos show it.", "ula timing", hw("Open in Hardware"), Setting::LateTimings),
        e("Machine", "CPU speed", "The Z80 faster than 3.5 MHz (games may run too fast).", "turbo mhz", choice!(CpuSpeed, machine.cpu_speed)),
        e("Machine", "Compile BASIC on RUN", "Run BASIC programs as native code (faster than the ROM).", "native basic llvm", Bool(field!(bool, machine.native_basic))),
        // Picture.
        e("Video", "Filter", "How the picture is drawn: sharp pixels, smooth, a CRT or a PAL signal.", "crt pal smooth sharp shader", choice!(Filter, video.filter)),
        e("Video", "Border", "How much of the border shows.", "border size", choice!(Border, video.border)),
        e("Video", "Whole-number scaling", "Only 1x, 2x, 3x...: every Spectrum pixel the same size.", "integer pixel perfect", Bool(field!(bool, video.integer_scaling))),
        e("Video", "Window size", "The window's size at start, in Spectrum pixels.", "scale zoom", U32(field!(u32, video.window_scale), 1, 8, "x")),
        e("Video", "Fullscreen", "Start in fullscreen (F11 switches).", "full screen", Bool(field!(bool, video.fullscreen))),
        e("Video", "Presentation", "Vsync: wait for the display (smooth), or not (lowest latency).", "vsync tearing latency fifo mailbox immediate", choice!(PresentMode, video.present_mode)),
        e("Video", "Statistics over the picture", "Frame rate and timing over the picture (play mode).", "fps stats", Bool(field!(bool, video.show_stats))),
        e("Video", "Frame budget beside the picture", "How much of each frame the game uses.", "performance budget", Bool(field!(bool, video.budget_overlay))),
        // Sound.
        e("Audio", "Sound", "Sound on or off.", "mute audio", Bool(field!(bool, audio.enabled))),
        e("Audio", "Volume", "Everything.", "loud", F32(field!(f32, audio.volume), 0.0, 1.0, "")),
        e("Audio", "Beeper volume", "The beeper (every Spectrum's speaker).", "beeper loud", F32(field!(f32, audio.beeper_volume), 0.0, 1.0, "")),
        e("Audio", "AY volume", "The 128K's sound chip.", "ay music loud", F32(field!(f32, audio.ay_volume), 0.0, 1.0, "")),
        e("Audio", "Latency", "Sound delay: lower is snappier, higher never crackles.", "buffer crackle delay", F32(field!(f32, audio.latency_ms), 20.0, 250.0, " ms")),
        // Tapes.
        e("Tape", "Fast loading", "Tapes load instantly where the loader allows it.", "flash load instant", Bool(field!(bool, tape.fast_load))),
        e("Tape", "Start the tape by itself", "Press play when a program asks for a tape.", "auto play", Bool(field!(bool, tape.auto_play))),
        e("Tape", "Speed up loaders", "Run custom loaders fast (turbo loaders, protection).", "accelerate", Bool(field!(bool, tape.accelerate))),
        e("Tape", "Fast-forward while loading", "Run the whole machine fast while a tape plays.", "turbo load", Bool(field!(bool, tape.auto_fast_forward))),
        e("Tape", "Tape sound", "Hear the tape while it loads.", "loading noise", Bool(field!(bool, tape.sound))),
        e("Tape", "Switch the machine for a tape", "A 128K tape on a 48K: switch, ask, or never.", "128k model", choice!(SwitchMachine, tape.switch_machine)),
        // Controls: the Controls tab edits these.
        scoped("Controls", "Arrow keys act as", "What the cursor keys are: a joystick or the Spectrum's cursor keys.", "joystick kempston sinclair cursor keys", choice!(Joystick, input.keyboard_joystick), Setting::KeyboardJoystick),
        scoped("Controls", "Gamepads act as", "What a gamepad is to the Spectrum.", "joystick pad controller", choice!(Joystick, input.gamepad_default), Setting::GamepadJoystick),
        scoped("Controls", "Mouse as a joystick", "Steer the joystick with the mouse.", "mouse", ctl("Open in Controls"), Setting::MouseJoystick),
        scoped("Controls", "Mouse buttons", "What each mouse button does.", "click bindings", ctl("Open in Controls"), Setting::MouseButtons),
        scoped("Controls", "Gamepad buttons", "What each gamepad button does.", "pad bindings", ctl("Open in Controls"), Setting::PadButtons),
        scoped("Controls", "Kempston mouse", "A mouse for the games that read one.", "amx mouse", hw("Open in Hardware"), Setting::KempstonMouse),
        e("Controls", "Gamepad dead zone", "How far a stick moves before it counts.", "stick drift", F32(field!(f32, input.gamepad_deadzone), 0.05, 0.95, "")),
        e("Controls", "Mouse sensitivity", "The Kempston mouse's speed.", "mouse speed", F32(field!(f32, input.mouse_sensitivity), 0.1, 10.0, "")),
        // Speed and time.
        e("Speed", "Fast-forward speed", "How fast fast-forward runs.", "turbo", choice!(Speed, speed.fast_forward)),
        e("Speed", "Rewind", "Keep the last seconds to rewind (hold F8).", "time travel back", Bool(field!(bool, speed.rewind))),
        e("Speed", "Rewind length", "How many seconds rewind keeps.", "history seconds", U32(field!(u32, speed.rewind_seconds), 1, 600, " s")),
        e("Speed", "Run-ahead", "Frames run ahead to hide input lag (0 off).", "latency lag", U32(field!(u32, speed.run_ahead), 0, 3, " frames")),
        // The studio.
        e("Studio", "Show the start page", "The start page when Ferrite starts with nothing to load (Help > Start page shows it any time).", "welcome start", Bool(field!(bool, ui.start_page))),
        e("Studio", "Text size", "The studio's text, in %.", "font zoom", U32(field!(u32, ui.text_size), 90, 150, " %")),
        e("Studio", "Pause in the background", "Pause while the window is not in front.", "focus", Bool(field!(bool, ui.pause_on_focus_loss))),
        e("Studio", "Always save before building", "Save the Editor's changed project files before every build, without asking.", "editor unsaved build save", Bool(field!(bool, studio.save_before_build))),
        e("Studio", "Editor: T-states column", "T-states and bytes of each line in the Editor's gutter (asm; C and BASIC after a build), hot lines coloured. Also the Editor's toolbar.", "cycles timing cost gutter language", Bool(field!(bool, studio.editor_tstates))),
        e("Studio", "Editor: bytes column", "The bytes each line compiled or assembled to, in the Editor's gutter (asm; C and BASIC after a build: a function's entry and exit on its first line, so its lines add up to its size), without the T-states. Also the Editor's toolbar.", "size bytes memory budget gutter", Bool(field!(bool, studio.editor_bytes))),
        e("Studio", "Editor: complete while typing", "The completion list opens by itself after '.', '->' and two letters (Ctrl+Space opens it any time).", "autocomplete suggestions intellisense language", Bool(field!(bool, studio.editor_auto_complete))),
        e("Studio", "Pause the game while the Editor has the keys", "With the screen and the Editor swapped (Ctrl+`), the game pauses while you type in the Editor and runs again when you click the screen.", "swap mini-view pause editing focus", Bool(field!(bool, studio.pause_while_editing))),
        e("Studio", "Budget in the status bar", "The frame budget of Kit games in the status bar.", "performance chip", Bool(field!(bool, ui.budget_chip))),
        e("Studio", "Music workspace", "Arrange a PT3 song, preview AY or beeper playback, and choose a provider or CLI beside the co-composer prompt.", "music tracker piano roll composer API key Codex Claude Ollama prompts workspace layout", Link(TabId::Music, "Open Music Studio")),
        e("Studio", "Graphics workspace", "Edit sprites, screens, tiles and animations with the Spectrum beside the artwork.", "graphics canvas art pixel workspace layout", Link(TabId::Studio, "Open Graphics Studio")),
        #[cfg(feature = "ai")]
        e("Studio", "AI Designer", "Choose the Claude API, Claude Code or Codex and manage the Designer’s key and model in its settings.", "API keys credentials CLI authentication model provider", Link(TabId::Designer, "Open AI Designer")),
        e("Studio", "Keyboard shortcuts", "Every shortcut, and changing them.", "keys hotkeys", Link(TabId::Keys, "Open Keyboard shortcuts")),
    ]
}

#[derive(Default)]
pub struct SettingsUi {
    pub open: bool,
    pub search: String,
    /// Focus the search box next frame.
    pub focus_search: bool,
}

impl SettingsUi {
    pub fn ui(&mut self, ui: &mut egui::Ui, cfg: &mut Config, scope: &GameScope, actions: &mut Vec<Action>) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Settings").heading().strong());
            ui.label(RichText::new("saved as you change them").weak().small());
        });
        ui.horizontal(|ui| {
            let filled = !self.search.is_empty();
            let width = if filled { (ui.available_width() - 55.0).max(60.0) } else { ui.available_width() };
            let r = ui.add(egui::TextEdit::singleline(&mut self.search)
                .hint_text("🔍 Search the settings (e.g. vsync, joystick, volume)").desired_width(width));
            if std::mem::take(&mut self.focus_search) {
                r.request_focus();
            }
            if filled && ui.small_button("Clear").on_hover_text("Clear the settings search").clicked() {
                self.search.clear();
                r.request_focus();
            }
        });
        let words: Vec<String> = self.search.to_lowercase().split_whitespace().map(str::to_string).collect();
        let all = entries();
        let shown: Vec<&Entry> = all
            .iter()
            .filter(|e| {
                let hay = format!("{} {} {} {}", e.group, e.label, e.help, e.words).to_lowercase();
                words.iter().all(|w| hay.contains(w.as_str()))
            })
            .collect();
        if shown.is_empty() {
            ui.label(RichText::new(format!("No setting matches \"{}\".", self.search.trim())).weak());
            return;
        }
        let defaults = Config::default();
        egui::ScrollArea::vertical().id_salt("settings-list").auto_shrink([false, false]).show(ui, |ui| {
            let mut group = "";
            for e in shown {
                if e.group != group {
                    group = e.group;
                    ui.add_space(8.0);
                    ui.label(RichText::new(group.to_uppercase()).small().strong().color(ui.visuals().weak_text_color()));
                    ui.separator();
                }
                row(ui, e, cfg, &defaults, scope, actions);
            }
        });
    }
}

fn row(ui: &mut egui::Ui, e: &Entry, cfg: &mut Config, defaults: &Config, scope: &GameScope, actions: &mut Vec<Action>) {
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(e.label).strong());
        let mut d = defaults.clone();
        let default_differs = match &e.kind {
            Kind::Bool(f) => {
                let dv = *f(&mut d);
                ui.checkbox(f(cfg), "");
                (*f(cfg) != dv).then(|| if dv { "on" } else { "off" }.to_string())
            }
            Kind::F32(f, lo, hi, unit) => {
                let dv = *f(&mut d);
                ui.add(egui::Slider::new(f(cfg), *lo..=*hi).suffix(*unit));
                ((*f(cfg) - dv).abs() > 1e-4).then(|| format!("{dv}{unit}"))
            }
            Kind::U32(f, lo, hi, unit) => {
                let dv = *f(&mut d);
                ui.add(egui::Slider::new(f(cfg), *lo..=*hi).suffix(*unit));
                (*f(cfg) != dv).then(|| format!("{dv}{unit}"))
            }
            Kind::Choice(w, same) => {
                w(ui, cfg);
                (!same(cfg, defaults)).then(String::new)
            }
            Kind::Link(tab, button) => {
                if let Some(s) = e.scope {
                    ui.label(RichText::new(s.get(cfg).text()).monospace());
                }
                if ui.small_button(*button).on_hover_text(format!("Set in the {} tab", tab.info().title)).clicked() {
                    actions.push(Action::ShowTab(*tab));
                }
                None
            }
        };
        if let Some(dv) = default_differs {
            let tip = if dv.is_empty() { "Back to the default".to_string() } else { format!("Back to the default: {dv}") };
            if ui.small_button("↺").on_hover_text(tip).clicked() {
                reset(e, cfg, defaults);
            }
        }
    });
    ui.add(egui::Label::new(RichText::new(format!("    {}", e.help)).small().weak()).wrap());
    // Where the value comes from, when not from you.
    if let Some(src) = e.scope.and_then(|s| scope.source_of(s)) {
        ui.label(RichText::new(format!("    {} set by {}", src.icon(), src.text())).small().color(ui.visuals().warn_fg_color));
    }
    ui.add_space(2.0);
}

fn reset(e: &Entry, cfg: &mut Config, defaults: &Config) {
    let mut d = defaults.clone();
    match &e.kind {
        Kind::Bool(f) => *f(cfg) = *f(&mut d),
        Kind::F32(f, ..) => *f(cfg) = *f(&mut d),
        Kind::U32(f, ..) => *f(cfg) = *f(&mut d),
        // A choice: every field the widget may change is in one place;
        // copy the defaults' through the widget's own path.
        Kind::Choice(..) => match e.label {
            "CPU speed" => cfg.machine.cpu_speed = d.machine.cpu_speed,
            "Filter" => cfg.video.filter = d.video.filter,
            "Border" => cfg.video.border = d.video.border,
            "Presentation" => cfg.video.present_mode = d.video.present_mode,
            "Switch the machine for a tape" => cfg.tape.switch_machine = d.tape.switch_machine,
            "Arrow keys act as" => cfg.input.keyboard_joystick = d.input.keyboard_joystick,
            "Gamepads act as" => cfg.input.gamepad_default = d.input.gamepad_default,
            "Fast-forward speed" => cfg.speed.fast_forward = d.speed.fast_forward,
            _ => {}
        },
        Kind::Link(..) => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every choice can be put back to its default, and labels are unique
    /// (search and reset go by them).
    #[test]
    fn entries_are_whole() {
        let all = entries();
        let mut labels: Vec<&str> = all.iter().map(|e| e.label).collect();
        labels.sort();
        labels.dedup();
        assert_eq!(labels.len(), all.len());
        let d = Config::default();
        let mut c = Config::default();
        c.machine.cpu_speed = CpuSpeed::ALL[CpuSpeed::ALL.len() - 1];
        c.video.filter = Filter::Crt;
        c.video.border = Border::None;
        c.video.present_mode = PresentMode::Immediate;
        c.tape.switch_machine = SwitchMachine::Never;
        c.input.keyboard_joystick = Joystick::ALL[Joystick::ALL.len() - 1];
        c.input.gamepad_default = Joystick::ALL[Joystick::ALL.len() - 1];
        c.speed.fast_forward = Speed::Unlimited;
        for e in &all {
            if let Kind::Choice(_, same) = e.kind {
                reset(e, &mut c, &d);
                assert!(same(&c, &d), "{}", e.label);
            }
        }
    }
}
