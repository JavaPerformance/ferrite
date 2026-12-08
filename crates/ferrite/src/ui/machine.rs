//! Machine choice for tapes (`zx::assess`, driven by app/automodel.rs):
//! the question before a tape loads, the offer of the AY on a 48K and of
//! the hardware options the tape uses (TurboSound, Specdrum, ULAplus...),
//! and the Machine line at the top of the Tape tab with the score and its
//! evidence.

use egui::{Color32, RichText};

use super::Action;
use crate::emu::Status;

/// The user's answer to a [`Question`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    /// Switch to this machine, then load the tape.
    Switch(zx::Model),
    /// Stay, with the AY on the 48K (like a Melodik-style interface).
    AyOn48k,
    /// Turn on a hardware option the tape uses (the question stays open
    /// for the rest).
    Option(zx::Peripheral),
    /// Stay as it is.
    Keep,
}

/// A question about the machine for a tape.
#[derive(Clone, Debug, PartialEq)]
pub struct Question {
    /// The tape's file name.
    pub name: String,
    /// The machine offered (None: only the AY offer).
    pub switch_to: Option<zx::Model>,
    /// Offer "Turn on AY for the 48K".
    pub offer_ay: bool,
    /// Hardware options offered, with what was seen ("This game drives a
    /// Specdrum: turn it on?").
    pub options: Vec<(zx::Peripheral, String)>,
    /// "128K, 72 %: ..." (the assessment's summary).
    pub text: String,
    /// The tape waits for the answer (a modal); else it is loading
    /// already (a small window that does not block).
    pub blocking: bool,
}

/// The machine-choice state the UI shows.
#[derive(Debug, Default)]
pub struct MachinePanel {
    /// The last tape assessed: its name and the assessment.
    pub line: Option<(String, zx::Assessment)>,
    pub question: Option<Question>,
    /// An assessment is running (for the last tape).
    pub busy: bool,
}

/// The question (when there is one): a modal while the tape waits, a
/// window in the corner while it loads.
pub fn question(ctx: &egui::Context, panel: &mut MachinePanel, actions: &mut Vec<Action>) {
    let Some(q) = &panel.question else { return };
    let mut answer = None;
    let body = |ui: &mut egui::Ui, answer: &mut Option<Answer>| {
        ui.set_max_width(460.0);
        ui.label(RichText::new(&q.name).strong());
        if !q.text.is_empty() {
            ui.label(&q.text);
        }
        for (option, text) in &q.options {
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(text);
                let verb = if option.is_joystick() { "Choose" } else { "Turn on" };
                if ui.button(format!("{verb} {}", option.name())).clicked() {
                    *answer = Some(Answer::Option(*option));
                }
            });
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if let Some(m) = q.switch_to
                && ui.button(RichText::new(format!("Switch to {}", zx::short_name(m))).strong()).clicked()
            {
                *answer = Some(Answer::Switch(m));
            }
            if q.offer_ay
                && ui
                    .button("Turn on AY for the 48K")
                    .on_hover_text(
                        "Keep the 48K and add the 128K's AY sound chip at its ports, \
                         like a Melodik-style interface (Machine > Hardware)",
                    )
                    .clicked()
            {
                *answer = Some(Answer::AyOn48k);
            }
            let keep = if q.switch_to.is_some() { "Keep this machine" } else { "Not now" };
            if ui.button(keep).clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                *answer = Some(Answer::Keep);
            }
        });
    };
    if q.blocking {
        egui::Modal::new(egui::Id::unique("ferrite-machine-question")).show(ctx, |ui| {
            ui.label(RichText::new("Which machine for this tape?").heading().strong());
            ui.add_space(4.0);
            body(ui, &mut answer);
        });
    } else {
        let title = if q.options.is_empty() { "Sound for this tape" } else { "Hardware for this tape" };
        egui::Window::new(title)
            .id(egui::Id::unique("ferrite-machine-offer"))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-12.0, -12.0))
            .show(ctx, |ui| body(ui, &mut answer));
    }
    if let Some(a) = answer {
        // An option turned on: the question stays for the rest.
        let rest = match (a, &mut panel.question) {
            (Answer::Option(o), Some(q)) => {
                q.options.retain(|x| x.0 != o);
                q.switch_to.is_some() || q.offer_ay || !q.options.is_empty()
            }
            _ => false,
        };
        if !rest {
            panel.question = None;
        }
        actions.push(Action::MachineAnswer(a));
    }
}

/// The Machine line: the best machine for the tape in the deck, its score
/// and (on hover) the evidence; a button to (re)detect it.
pub fn line(ui: &mut egui::Ui, panel: &MachinePanel, st: &Status, actions: &mut Vec<Action>) {
    ui.horizontal(|ui| {
        ui.label("Machine:");
        match &panel.line {
            _ if panel.busy => {
                ui.label(RichText::new("detecting…").weak());
            }
            Some((name, a)) => {
                let color = if a.best.is_48k_class() && a.best != zx::Model::TimexTc2048 {
                    ui.visuals().text_color()
                } else {
                    Color32::from_rgb(120, 200, 255)
                };
                ui.label(RichText::new(a.headline()).color(color).strong()).on_hover_ui(|ui| evidence(ui, name, a));
            }
            None => {
                ui.label(RichText::new("not assessed").weak());
            }
        }
        let tip = "Work out which machine the tape in the deck is best on: its TZX hardware info, \
                   the game project, its name, a test run on a 128K and on a 48K, and its code";
        if ui.add_enabled(st.tape_inserted && !panel.busy, egui::Button::new("Detect")).on_hover_text(tip).clicked() {
            actions.push(Action::DetectMachine);
        }
    });
}

/// The evidence, one line each, with its weight.
pub fn evidence(ui: &mut egui::Ui, name: &str, a: &zx::Assessment) {
    ui.set_max_width(520.0);
    ui.label(RichText::new(name).strong());
    ui.label(format!("Best machine: {}{}", a.headline(), if a.certain { " (certain)" } else { "" }));
    let scores: Vec<String> = a
        .scores
        .iter()
        .filter(|s| s.1 > 0.0)
        .map(|s| format!("{} {} %", zx::short_name(s.0), (s.1 * 100.0).floor()))
        .collect();
    ui.label(RichText::new(scores.join(" · ")).weak());
    ui.label(format!("AY: {}", a.ay.id()));
    for e in &a.evidence {
        let weight = if e.weight > 0.0 { format!("{} {} %", zx::short_name(e.machine), (e.weight * 100.0).floor()) } else { "note".into() };
        ui.label(format!("•  {}  ({weight})", e.detail));
    }
    if !a.options.is_empty() {
        ui.add_space(4.0);
        ui.label(RichText::new("Hardware options").strong());
        for o in &a.options {
            let head = if o.confidence > 0.0 { o.headline() } else { format!("{}, note", o.option.name()) };
            ui.label(format!("{head}{}", if o.firm { " (firm)" } else { "" }));
            for e in &o.evidence {
                let weight = if e.weight > 0.0 { format!("{} %", (e.weight * 100.0).floor()) } else { "note".into() };
                ui.label(format!("    •  {}  ({weight})", e.detail));
            }
        }
    }
}
