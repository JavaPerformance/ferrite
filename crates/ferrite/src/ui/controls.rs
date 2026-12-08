//! The Controls tab (Shift+F1): how to play what is running.
//!
//! 1. *This game*: the controls the game's project manifest lists
//!    (`[controls]` in ferrite-game.toml), or what the library knows about
//!    a library title (ZXDB: "Kempston Joystick", "Redefineable keys"...).
//! 2. *What it reads*, live: the keyboard half-rows and joystick ports the
//!    program has read in the last seconds of play (zx's input probe),
//!    drawn on a Spectrum keyboard, with a one-click joystick mapping.
//! 3. *Your keyboard*: how the PC's keys reach the Spectrum in the current
//!    keyboard mode, lighting up as they are pressed.
//!
//! When a game starts in play mode a short hint names its controls for a
//! few seconds (from the manifest or the library at once, otherwise from
//! the probe after a few seconds of play).

use std::time::Duration;

use egui::{Align2, Color32, FontId, Rect, RichText, Sense, Stroke, StrokeKind, pos2, vec2};

use super::Action;
use crate::config::{Config, Joystick, KeyboardMode};
use crate::emu::{InputSeen, Status};
use crate::input::keyboard::FIRE_KEYS;

/// What is known about the game that is running.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Game {
    #[default]
    Nothing,
    /// A file the user opened (nothing known but its name).
    File(String),
    /// A game project's (or the built-in demo's) manifest controls.
    Manifest { title: String, controls: Vec<(String, String)> },
    /// A library title: ZXDB's controls, the recommended joystick, and
    /// whether its instructions were fetched.
    #[cfg_attr(not(feature = "library"), allow(dead_code))]
    Library { id: String, title: String, controls: Vec<String>, joystick: Option<Joystick>, instructions: bool },
}

/// How long the hint stays, and how long it fades.
const HINT_TIME: f64 = 9.0;
const HINT_FADE: f64 = 1.5;

#[derive(Default)]
pub struct ControlsPanel {
    pub open: bool,
    pub game: Game,
    /// A game started: show the hint once its controls are known.
    /// (egui's clock, seconds: stamped at the first frame after the start.)
    pending: Option<Option<f64>>,
    /// A tape was loaded: wait until it has played (and stopped).
    tape: Tape,
    hint: Option<(String, f64)>,
}

/// Where a loaded tape is (the hint waits for it to finish).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Tape {
    #[default]
    Done,
    NotYet,
    Playing,
}

/// Half-rows of the Spectrum keyboard: names and keys (bit 0 first, from
/// the outside of the keyboard in).
pub const ROWS: [(&str, [&str; 5]); 8] = [
    ("CAPS SHIFT-V", ["CAPS", "Z", "X", "C", "V"]),
    ("A-G", ["A", "S", "D", "F", "G"]),
    ("Q-T", ["Q", "W", "E", "R", "T"]),
    ("1-5", ["1", "2", "3", "4", "5"]),
    ("0-6", ["0", "9", "8", "7", "6"]),
    ("P-Y", ["P", "O", "I", "U", "Y"]),
    ("ENTER-H", ["ENTER", "L", "K", "J", "H"]),
    ("SPACE-B", ["SPACE", "SYM", "M", "N", "B"]),
];

/// The keyboard as it looks: four rows of ten keys, each (half-row, bit).
const LAYOUT: [[(usize, usize); 10]; 4] = [
    [(3, 0), (3, 1), (3, 2), (3, 3), (3, 4), (4, 4), (4, 3), (4, 2), (4, 1), (4, 0)],
    [(2, 0), (2, 1), (2, 2), (2, 3), (2, 4), (5, 4), (5, 3), (5, 2), (5, 1), (5, 0)],
    [(1, 0), (1, 1), (1, 2), (1, 3), (1, 4), (6, 4), (6, 3), (6, 2), (6, 1), (6, 0)],
    [(0, 0), (0, 1), (0, 2), (0, 3), (0, 4), (7, 4), (7, 3), (7, 2), (7, 1), (7, 0)],
];

/// The program is in the ROM (BASIC, its editor): it scans every row.
fn in_rom(seen: &InputSeen) -> bool {
    seen.rom_share > 0.9 && seen.rows == 0xFF
}

/// "Q-T, A-G and SPACE-B" for the rows read; None when it is all of them.
pub fn rows_text(rows: u8) -> Option<String> {
    if rows == 0xFF || rows == 0 {
        return None;
    }
    let names: Vec<&str> = (0..8).filter(|r| rows & (1 << r) != 0).map(|r| ROWS[r].0).collect();
    Some(match names.as_slice() {
        [one] => one.to_string(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
        [] => String::new(),
    })
}

/// A one-line summary of a game's controls for the hint, if anything is
/// known.
pub fn summary(game: &Game, seen: Option<&InputSeen>, fire: &str) -> Option<String> {
    let cut = |s: String| {
        if s.chars().count() > 96 { format!("{}…", s.chars().take(95).collect::<String>()) } else { s }
    };
    match game {
        Game::Manifest { controls, .. } if !controls.is_empty() => Some(cut(controls
            .iter()
            .take(3)
            // "SPACE (costs glow...)": the key is enough here.
            .map(|(a, k)| format!("{a} {}", k.split(" (").next().unwrap_or(k).trim()))
            .collect::<Vec<_>>()
            .join(" · "))),
        Game::Library { controls, joystick, .. } if !controls.is_empty() || joystick.is_some() => {
            let mut parts: Vec<String> = controls.iter().map(|c| c.to_lowercase()).collect();
            if let Some(j) = joystick {
                parts
                    .push(format!("{} on the arrow keys + {fire}", j.label().split(" (").next().unwrap_or("joystick")));
            }
            Some(cut(parts.join(", ")))
        }
        _ => {
            let s = seen?;
            if in_rom(s) || s.seconds < 2.0 {
                return None;
            }
            let mut parts = Vec::new();
            if s.kempston {
                parts.push(format!("Kempston joystick: arrow keys + {fire}"));
            }
            if s.fuller {
                parts.push(format!("Fuller joystick: arrow keys + {fire}"));
            }
            if let Some(r) = rows_text(s.rows) {
                parts.push(format!("keys {r}"));
            } else if s.rows == 0xFF && parts.is_empty() {
                parts.push("any key (it reads the whole keyboard)".into());
            }
            (!parts.is_empty()).then(|| cut(parts.join(", ")))
        }
    }
}

impl ControlsPanel {
    /// A game was loaded: watch for its controls. A tape has to play
    /// first (the game starts once it has loaded).
    pub fn game_started(&mut self, tape: bool) {
        self.pending = Some(None);
        self.tape = if tape { Tape::NotYet } else { Tape::Done };
        self.hint = None;
    }

    /// The hint to show now (text, opacity), if any; `now` is egui's clock.
    pub fn hint(&mut self, st: &Status, cfg: &Config, now: f64) -> Option<(String, f32)> {
        if let Some(stamp) = self.pending {
            let at = stamp.unwrap_or(now);
            self.pending = Some(Some(at));
            let elapsed = (now - at) as f32;
            let known = matches!(&self.game, Game::Manifest { controls, .. } if !controls.is_empty())
                || matches!(&self.game, Game::Library { controls, joystick, .. } if !controls.is_empty() || joystick.is_some());
            // Seconds of play after the load (the probe starts again with a
            // load and while a tape loads): the game is running.
            let need = if known { 1.0 } else { 3.0 };
            // A tape: it has to start playing, then stop (its pauses are
            // still loading). One that never starts, or plays on and on
            // (auto play off), is given up on after a while.
            let busy = st.tape_playing || st.tape_loading;
            self.tape = match self.tape {
                Tape::NotYet if busy => Tape::Playing,
                Tape::NotYet if elapsed > 20.0 => Tape::Done,
                Tape::Playing if !busy || elapsed > 90.0 => Tape::Done,
                t => t,
            };
            let ready = elapsed >= need && st.input.seconds >= need && !st.tape_loading && self.tape == Tape::Done;
            if ready {
                self.pending = None;
                if let Some(s) = summary(&self.game, Some(&st.input), &cfg.input.fire_key) {
                    self.hint = Some((s, now));
                }
            } else if elapsed > 120.0 {
                self.pending = None;
            }
        }
        let (text, at) = self.hint.as_ref()?;
        let t = now - at;
        if t > HINT_TIME {
            self.hint = None;
            return None;
        }
        Some((text.clone(), ((HINT_TIME - t) / HINT_FADE).min(1.0) as f32))
    }

    /// The Controls tab.
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        cfg: &mut Config,
        st: &Status,
        actions: &mut Vec<Action>,
        scope: &mut crate::scope::GameScope,
    ) {
        // 1. This game.
        section(ui, "This game");
        match &self.game {
            Game::Nothing => {
                ui.label(RichText::new("Nothing loaded yet: the Spectrum's own start-up screen.").weak());
            }
            Game::File(name) => {
                ui.label(RichText::new(name).strong());
                ui.label(
                    RichText::new(
                        "Ferrite does not know this game's controls; what it reads (below) is the best hint.",
                    )
                    .weak(),
                );
            }
            Game::Manifest { title, controls } => {
                ui.label(RichText::new(title).strong());
                if controls.is_empty() {
                    ui.label(RichText::new("The project lists no controls ([controls] in ferrite-game.toml).").weak());
                } else {
                    egui::Grid::new("ctl-manifest").num_columns(2).spacing([12.0, 4.0]).show(ui, |ui| {
                        for (action, keys) in controls {
                            ui.label(RichText::new(action).color(ui.visuals().strong_text_color()));
                            ui.add(egui::Label::new(keys).wrap());
                            ui.end_row();
                        }
                    });
                }
            }
            Game::Library { id, title, controls, joystick, instructions } => {
                ui.label(RichText::new(title).strong());
                if controls.is_empty() {
                    ui.label(RichText::new("ZXDB lists no controls for it.").weak());
                } else {
                    ui.label(format!("ZXDB: {}", controls.join(", ")));
                }
                if let Some(j) = joystick {
                    ui.label(format!("Joystick: {} (arrow keys + {}, gamepads)", j.label(), cfg.input.fire_key));
                }
                if *instructions && ui.button("📄 Instructions").clicked() {
                    actions.push(Action::ShowInstructions(id.clone()));
                }
            }
        }

        // 2. What it reads.
        ui.add_space(10.0);
        section(ui, "What it reads now");
        let seen = &st.input;
        let rom = in_rom(seen);
        if rom {
            ui.label(RichText::new("BASIC (or its editor) is running: the ROM reads the whole keyboard.").weak());
        } else if seen.seconds < 1.0 && seen.rows == 0 && !seen.kempston && !seen.fuller {
            ui.label(RichText::new("Watching… play for a moment.").weak());
        } else {
            match rows_text(seen.rows) {
                Some(r) => ui.label(format!("Keys in the rows {r}")),
                None if seen.rows == 0xFF => ui.label("The whole keyboard (any key, or keys you choose)"),
                None => ui.label(RichText::new("No keys right now").weak()),
            };
            for (on, kind, j) in
                [(seen.kempston, "Kempston", Joystick::Kempston), (seen.fuller, "Fuller", Joystick::Fuller)]
            {
                if !on {
                    continue;
                }
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(format!("🎮 A {kind} joystick:")).strong());
                    ui.label(format!("the arrow keys + {} or a gamepad", cfg.input.fire_key));
                    if cfg.input.keyboard_joystick != j {
                        if ui.button(format!("Use the arrow keys as {kind}")).clicked() {
                            cfg.input.keyboard_joystick = j;
                            cfg.input.gamepad_default = j;
                        }
                    } else {
                        ui.label(RichText::new("(on)").weak());
                    }
                });
            }
            let sinclair = seen.rows & 0x18 != 0 && seen.rows != 0xFF;
            if sinclair && !seen.kempston && cfg.input.keyboard_joystick == Joystick::None {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Rows 1-5 / 0-6 are also the Sinclair joysticks.").weak());
                    let j = if seen.rows & 0x10 != 0 { Joystick::Sinclair1 } else { Joystick::Sinclair2 };
                    if ui
                        .small_button(format!("Arrow keys as {}", j.label().split(" (").next().unwrap_or("")))
                        .clicked()
                    {
                        cfg.input.keyboard_joystick = j;
                    }
                });
            }
        }
        spectrum_keyboard(ui, if rom { 0 } else { seen.rows }, &seen.keys);
        ui.label(RichText::new("Highlighted: the rows the program reads; bright: keys held now.").small().weak());

        // 3. Your keyboard.
        ui.add_space(10.0);
        section(ui, "Your keyboard");
        ui.horizontal(|ui| {
            ui.label("Mode:");
            ui.radio_value(&mut cfg.input.keyboard_mode, KeyboardMode::Symbolic, "Symbolic (type)");
            ui.radio_value(&mut cfg.input.keyboard_mode, KeyboardMode::Positional, "Positional (games)");
        });
        ui.horizontal(|ui| {
            ui.label("Arrow keys:");
            egui::ComboBox::from_id_salt("ctl-joy").selected_text(cfg.input.keyboard_joystick.label()).show_ui(
                ui,
                |ui| {
                    for j in Joystick::ALL {
                        ui.selectable_value(&mut cfg.input.keyboard_joystick, j, j.label());
                    }
                },
            );
        });
        if cfg.input.keyboard_joystick != Joystick::None {
            ui.horizontal(|ui| {
                ui.label("Fire:");
                egui::ComboBox::from_id_salt("ctl-fire").selected_text(cfg.input.fire_key.clone()).show_ui(ui, |ui| {
                    for (name, _) in FIRE_KEYS {
                        ui.selectable_value(&mut cfg.input.fire_key, name.to_string(), name);
                    }
                });
            });
        }
        ui.add_space(4.0);
        mapping(ui, cfg);
        if !st.gamepads.is_empty() {
            ui.add_space(4.0);
            for pad in &st.gamepads {
                let j = cfg.input.gamepads.get(&pad.name).copied().unwrap_or(cfg.input.gamepad_default);
                let lit = pad.bits != 0;
                ui.label(RichText::new(format!("🎮 {}: {}", pad.name, j.label())).color(if lit {
                    lit_color()
                } else {
                    ui.visuals().text_color()
                }));
            }
        }

        // 4. Mouse and gamepads.
        ui.add_space(10.0);
        section(ui, "Mouse and gamepads");
        // Per game (`scope.rs`): with Remember on, changes here are the
        // game's and come back with it.
        if let Some(game) = scope.game.clone().filter(|_| scope.key.is_some()) {
            ui.checkbox(&mut scope.remember, format!("📌 Remember for this game ({game})")).on_hover_text(
                "Your changes here (and to the machine and its add-ons) are for this game only while it is loaded, \
                 and come back when you open it again. Off: they are your settings for every game.",
            );
        }
        mouse_and_pads_ui(ui, cfg, st);
    }
}

/// The joystick pads and the mouse joystick drive: automatic (what the
/// game reads) or chosen.
pub fn game_joystick_text(cfg: &Config, st: &Status) -> String {
    match st.auto_joystick {
        Some(j) if cfg.input.joystick_auto => {
            format!("automatic ({}, from what the game reads)", j.label().split(" (").next().unwrap_or(""))
        }
        _ if cfg.input.joystick_auto => format!(
            "automatic (nothing read yet: {})",
            cfg.input.gamepad_default.label().split(" (").next().unwrap_or("")
        ),
        _ => cfg.input.gamepad_default.label().to_string(),
    }
}

/// The mouse's mode (off, Kempston mouse, joystick), the joystick's style
/// and buttons, and the gamepads' buttons (UX.md §11 U1-17).
pub fn mouse_and_pads_ui(ui: &mut egui::Ui, cfg: &mut Config, st: &Status) {
    use crate::input::bindings::{self, MouseButton, Target};
    use crate::input::mouse_joy::Style;
    ui.horizontal_wrapped(|ui| {
        ui.label("Game joystick:");
        ui.label(RichText::new(game_joystick_text(cfg, st)).strong());
    });
    ui.horizontal_wrapped(|ui| {
        ui.checkbox(&mut cfg.input.joystick_auto, "Automatic")
            .on_hover_text("Gamepads (without their own choice) and the mouse joystick drive the joystick the game is seen reading: Kempston or Fuller, or Sinclair when it reads only those keys");
        let label = if cfg.input.joystick_auto { "otherwise" } else { "use" };
        egui::ComboBox::from_id_salt("ctl-pad-default")
            .selected_text(format!("{label} {}", cfg.input.gamepad_default.label()))
            .show_ui(ui, |ui| {
                for j in Joystick::ALL {
                    ui.selectable_value(&mut cfg.input.gamepad_default, j, j.label());
                }
            });
    });
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        ui.label("Mouse:");
        let mut mode = if cfg.input.mouse_joystick { 2 } else if cfg.input.kempston_mouse { 1 } else { 0 };
        let before = mode;
        ui.radio_value(&mut mode, 0, "Off").on_hover_text("The pointer is for Ferrite's windows and menus");
        ui.radio_value(&mut mode, 1, "Kempston mouse").on_hover_text("For games and art programs that read a Kempston mouse");
        ui.radio_value(&mut mode, 2, "Joystick").on_hover_text("The mouse steers the game's joystick; its buttons fire, press keys or run commands (below). Click the picture to start");
        if mode != before {
            cfg.input.kempston_mouse = mode == 1;
            cfg.input.mouse_joystick = mode == 2;
        }
    });
    if st.light_gun.is_some() {
        ui.label(RichText::new("A light gun is attached (Hardware menu): it takes the mouse first.").small().weak());
    }
    if cfg.input.mouse_joystick {
        ui.horizontal_wrapped(|ui| {
            ui.label("Style:");
            for s in [Style::Relative, Style::Position] {
                ui.radio_value(&mut cfg.input.mouse_joy_style, s, s.label());
            }
        });
        ui.add(egui::Slider::new(&mut cfg.input.mouse_joy_sensitivity, 0.25..=4.0).text("sensitivity"));
        ui.add(egui::Slider::new(&mut cfg.input.mouse_joy_deadzone, 0.0..=0.6).text("dead zone"));
        ui.horizontal(|ui| {
            ui.label("Drives:");
            let text = match cfg.input.mouse_joy_interface {
                None => "the game joystick (as the gamepads)".to_string(),
                Some(j) => j.label().to_string(),
            };
            egui::ComboBox::from_id_salt("ctl-mouse-iface").selected_text(text).show_ui(ui, |ui| {
                ui.selectable_value(&mut cfg.input.mouse_joy_interface, None, "the game joystick (as the gamepads)");
                for j in Joystick::ALL.into_iter().filter(|j| *j != Joystick::None) {
                    ui.selectable_value(&mut cfg.input.mouse_joy_interface, Some(j), j.label());
                }
            });
        });
        ui.label(RichText::new("Mouse buttons").strong());
        egui::Grid::new("ctl-mouse-buttons").num_columns(2).spacing([12.0, 3.0]).show(ui, |ui| {
            for b in MouseButton::ALL {
                ui.label(b.label());
                let t = bindings::mouse_target(&cfg.input.mouse_buttons, b);
                if let Some(n) = binding_combo(ui, ("mb", b.name()), t) {
                    cfg.input.mouse_buttons.insert(b.name().to_string(), n.name());
                }
                ui.end_row();
            }
        });
        ui.label(
            RichText::new("Ctrl+right-click or Alt opens the menus; Ctrl+Alt lets go of the pointer.").small().weak(),
        );
    }
    ui.add_space(4.0);
    egui::CollapsingHeader::new(RichText::new("Gamepad buttons").strong()).id_salt("ctl-pad-buttons").show(ui, |ui| {
        ui.label(
            RichText::new("The d-pad and both sticks steer. Each button can fire, press a key or run a command.").small().weak(),
        );
        egui::Grid::new("ctl-pad-grid").num_columns(2).spacing([12.0, 3.0]).show(ui, |ui| {
            for (name, label) in bindings::PAD_BUTTONS {
                ui.label(*label);
                let t = bindings::pad_target(&cfg.input.pad_buttons, name);
                if let Some(n) = binding_combo(ui, ("pb", *name), t) {
                    if n == bindings::default_pad_target(name) {
                        cfg.input.pad_buttons.remove(*name);
                    } else {
                        cfg.input.pad_buttons.insert(name.to_string(), n.name());
                    }
                }
                ui.end_row();
            }
        });
        if !cfg.input.pad_buttons.is_empty() && ui.small_button("Back to the defaults").clicked() {
            cfg.input.pad_buttons.clear();
        }
    });
    let _ = Target::None;
}

/// A button's binding: fire, a command, or a Spectrum key. The new one
/// when it changed.
fn binding_combo(
    ui: &mut egui::Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    current: crate::input::bindings::Target,
) -> Option<crate::input::bindings::Target> {
    use crate::input::bindings::Target;
    let mut picked = None;
    egui::ComboBox::from_id_salt(id).selected_text(current.label()).height(320.0).show_ui(ui, |ui| {
        let mut keys = false;
        for t in Target::choices() {
            if matches!(t, Target::Key(_)) && !keys {
                keys = true;
                ui.separator();
                ui.label(RichText::new("Spectrum keys").small().weak());
            }
            if ui.selectable_label(t == current, t.label()).clicked() {
                picked = Some(t);
            }
        }
    });
    picked.filter(|t| *t != current)
}

fn lit_color() -> Color32 {
    Color32::from_rgb(255, 210, 90)
}

fn section(ui: &mut egui::Ui, title: &str) {
    ui.label(RichText::new(title).strong().size(15.0).color(ui.visuals().strong_text_color()));
    ui.add_space(2.0);
}

/// The drawn keyboard in words: the keys held, and the rows the game
/// reads ("Spectrum keyboard: held Q, SPACE; the game reads 1-5, Q-T").
pub fn keyboard_text(rows: u8, keys: &[u8; 8]) -> String {
    let mut held = Vec::new();
    let mut read = Vec::new();
    for (half, (name, labels)) in ROWS.iter().enumerate() {
        for (bit, l) in labels.iter().enumerate() {
            if keys[half] & (1 << bit) != 0 {
                held.push(*l);
            }
        }
        if rows & (1 << half) != 0 {
            read.push(*name);
        }
    }
    let held = if held.is_empty() { "no keys held".to_string() } else { format!("held {}", held.join(", ")) };
    let read = if read.is_empty() { String::new() } else { format!("; the game reads {}", read.join(", ")) };
    format!("Spectrum keyboard: {held}{read}")
}

/// A small Spectrum keyboard: the rows in `rows` tinted, the keys held in
/// `keys` lit.
fn spectrum_keyboard(ui: &mut egui::Ui, rows: u8, keys: &[u8; 8]) {
    let w = ui.available_width().clamp(260.0, 520.0);
    let key = w / 10.75;
    let h = key * 0.8;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 4.0 * (h + 4.0)), Sense::hover());
    // U1-12: what the picture shows, for a screen reader.
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, keyboard_text(rows, keys)));
    let v = ui.visuals();
    let accent = v.selection.bg_fill;
    for (r, row) in LAYOUT.iter().enumerate() {
        let off = [0.0, 0.4, 0.6, 0.0][r] * key;
        for (c, &(half, bit)) in row.iter().enumerate() {
            let k = Rect::from_min_size(
                pos2(rect.min.x + off + c as f32 * key, rect.min.y + r as f32 * (h + 4.0)),
                vec2(key - 4.0, h),
            );
            let read = rows & (1 << half) != 0;
            let held = keys[half] & (1 << bit) != 0;
            let fill = if held {
                lit_color()
            } else if read {
                accent.gamma_multiply(0.75)
            } else {
                v.extreme_bg_color
            };
            ui.painter().rect_filled(k, 3.0, fill);
            ui.painter().rect_stroke(
                k,
                3.0,
                Stroke::new(1.0, v.widgets.noninteractive.bg_stroke.color),
                StrokeKind::Inside,
            );
            let label = ROWS[half].1[bit];
            // Never below the 11-pt minimum (UX.md §12.3).
            let size = if label.len() > 2 { (key * 0.24).clamp(super::theme::MIN_TEXT, 12.0) } else { (key * 0.36).clamp(super::theme::MIN_TEXT, 14.0) };
            let color = if held {
                Color32::BLACK
            } else if read {
                v.strong_text_color()
            } else {
                v.weak_text_color()
            };
            ui.painter().text(k.center(), Align2::CENTER_CENTER, label, FontId::monospace(size), color);
        }
    }
}

/// The PC keys and what the Spectrum gets, lit while held.
fn mapping(ui: &mut egui::Ui, cfg: &Config) {
    use egui::Key;
    let joy = cfg.input.keyboard_joystick;
    let positional = cfg.input.keyboard_mode == KeyboardMode::Positional;
    let (shift, ctrl) = ui.input(|i| (i.modifiers.shift, i.modifiers.ctrl));
    let down = |k: Key| ui.input(|i| i.key_down(k));
    let arrows = down(Key::ArrowLeft) || down(Key::ArrowRight) || down(Key::ArrowUp) || down(Key::ArrowDown);
    let mut rows: Vec<(String, String, bool)> = vec![
        ("Letters, digits".into(), "the same keys".into(), false),
        ("Enter, Space".into(), "ENTER, SPACE".into(), down(Key::Enter) || down(Key::Space)),
        (
            "Shift".into(),
            if positional { "CAPS SHIFT (Left Shift)".into() } else { "capitals: CAPS SHIFT + letter".into() },
            shift,
        ),
        (
            "Ctrl".into(),
            if positional { "SYMBOL SHIFT (also Right Shift)".into() } else { "SYMBOL SHIFT".into() },
            ctrl,
        ),
        ("Backspace".into(), "DELETE (CAPS SHIFT + 0)".into(), down(Key::Backspace)),
        ("Esc".into(), "BREAK (CAPS SHIFT + SPACE)".into(), down(Key::Escape)),
        ("Tab".into(), "EXTENDED MODE (CAPS + SYMBOL SHIFT)".into(), down(Key::Tab)),
        (
            "Arrows".into(),
            if joy == Joystick::None {
                "cursor keys (CAPS SHIFT + 5-8)".into()
            } else {
                format!("{} joystick, fire: {}", joy.label().split(" (").next().unwrap_or(""), cfg.input.fire_key)
            },
            arrows,
        ),
    ];
    if !positional {
        rows.push(("Symbols".into(), "as printed: \" is SYMBOL SHIFT + P, + is SYMBOL SHIFT + K".into(), false));
    }
    let key_w = 118.0;
    for (pc, zx, lit) in rows {
        ui.horizontal_top(|ui| {
            let c = if lit { lit_color() } else { ui.visuals().text_color() };
            ui.add_sized(
                [key_w, 16.0],
                egui::Label::new(RichText::new(pc).monospace().color(c)).halign(egui::Align::Min),
            );
            let zc = if lit { lit_color() } else { ui.visuals().weak_text_color() };
            ui.add(egui::Label::new(RichText::new(zx).color(zc)).wrap());
        });
    }
}

/// The hint, at the bottom of the picture (play mode).
pub fn hint_overlay(ctx: &egui::Context, picture: Rect, text: &str, alpha: f32) {
    let text = format!("🎮  {text}     Shift+F1: Controls");
    egui::Area::new(egui::Id::unique("ferrite-controls-hint"))
        .fixed_pos(pos2(picture.center().x, picture.max.y - 14.0))
        .pivot(Align2::CENTER_BOTTOM)
        .interactable(false)
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            ui.set_opacity(alpha);
            egui::Frame::popup(ui.style()).corner_radius(14.0).inner_margin(egui::Margin::symmetric(14, 6)).show(
                ui,
                |ui| {
                    ui.label(RichText::new(text).color(ui.visuals().strong_text_color()));
                },
            );
        });
    ctx.request_repaint_after(Duration::from_millis(50));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_and_summaries() {
        assert_eq!(rows_text(0b0000_0100).as_deref(), Some("Q-T"));
        assert_eq!(rows_text(0b1000_0110).as_deref(), Some("A-G, Q-T and SPACE-B"));
        assert_eq!(rows_text(0xFF), None);
        let manifest = Game::Manifest {
            title: "Glimmerwood".into(),
            controls: vec![("move".into(), "O P Q A".into()), ("flare".into(), "SPACE".into())],
        };
        assert_eq!(summary(&manifest, None, "Space").as_deref(), Some("move O P Q A · flare SPACE"));
        let lib = Game::Library {
            id: "1".into(),
            title: "X".into(),
            controls: vec!["Redefineable keys".into()],
            joystick: Some(Joystick::Kempston),
            instructions: false,
        };
        assert_eq!(
            summary(&lib, None, "AltRight").as_deref(),
            Some("redefineable keys, Kempston on the arrow keys + AltRight")
        );
        // Unknown game: the probe after a few seconds of play.
        let mut seen = InputSeen { rows: 0b0010_0110, kempston: true, seconds: 3.0, ..Default::default() };
        let s = summary(&Game::File("game.tap".into()), Some(&seen), "Space").unwrap();
        assert!(s.contains("Kempston") && s.contains("Q-T") && s.contains("P-Y"), "{s}");
        seen.seconds = 0.5;
        assert_eq!(summary(&Game::Nothing, Some(&seen), "Space"), None, "too early");
        // The ROM's editor scans everything: no hint.
        let editor = InputSeen { rows: 0xFF, rom_share: 1.0, seconds: 3.0, ..Default::default() };
        assert_eq!(summary(&Game::Nothing, Some(&editor), "Space"), None);
    }
}
