//! The studio's status bar: the machine, its speed, tape and disk
//! activity, what is going on (recording, netplay, the AI designer...), a
//! badge for a question waiting for the user (it leads to it), and the
//! play / studio switch.

use egui::{Color32, RichText};

use crate::emu::Status;

/// Height of the status bar (points).
pub const HEIGHT: f32 = 24.0;

/// What was clicked in the status bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Click {
    /// The waiting question: show the AI designer's tab.
    Approval,
    /// Switch to play mode.
    PlayMode,
    /// The tape: show the tape browser.
    Tape,
    /// The controls hint: show the Controls tab.
    Controls,
    /// The messages counter: show the Messages tab.
    Messages,
    /// The machine chip: the Hardware tab (what is set for this game, and
    /// why).
    Machine,
    /// The budget chip (Kit games): the frame budget and timeline.
    Budget,
}

/// The budget chip's text and level: the Kit game's average update as a
/// share of its budget ("budget 41 %"); None without Kit telemetry.
pub fn budget_chip(st: &Status) -> Option<(String, crate::ui::theme::Status)> {
    let p = st.perf.as_ref().filter(|p| p.telemetry)?;
    let b = p.budget.as_ref().filter(|b| b.available > 0)?;
    let share = b.avg as f32 / b.available as f32;
    Some((format!("budget {}", super::fmt::percent((share * 100.0).round() as f64)), super::debug::budget::busy_level(share)))
}

/// The "a question waits for you" badge (status bar and play mode).
pub fn approval_badge(ui: &mut egui::Ui) -> egui::Response {
    let t = ui.input(|i| i.time) as f32;
    let warn = Color32::from_rgb(255, 170, 60);
    let pulse = 0.55 + 0.45 * (t * 3.0).sin().abs();
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(60));
    let text = RichText::new("⚠ The AI designer waits for your answer").strong().color(Color32::BLACK);
    ui.add(egui::Button::new(text).small().fill(warn.gamma_multiply(pulse.max(0.75))).corner_radius(4.0))
        .on_hover_text("Show the question in the AI designer tab")
}

pub fn bar(
    ui: &mut egui::Ui,
    st: &Status,
    file_name: Option<&str>,
    approval: bool,
    hint: Option<&(String, f32)>,
    messages: Option<(crate::emu::Level, u32)>,
    chip: (&str, bool, &str),
    spectrum_keys: bool,
    show_budget: bool,
    turbo_warning: Option<&str>,
) -> Option<Click> {
    let mut click = None;
    ui.horizontal_centered(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        // The machine and its add-ons; ✨ when Ferrite set something for
        // this game.
        let (text, auto, tip) = chip;
        let label = if auto { format!("✨ {text}") } else { text.to_string() };
        if ui
            .add(egui::Button::new(RichText::new(label).strong().color(ui.visuals().strong_text_color())).small().frame(false))
            .on_hover_text(tip)
            .clicked()
        {
            click = Some(Click::Machine);
        }
        sep(ui);
        let owner = if spectrum_keys { "⌨ Spectrum" } else { "⌨ Studio" };
        ui.label(owner).on_hover_text("Keyboard input goes here. Click the picture to play or a Studio tool to edit.");
        sep(ui);
        // Speed.
        let speed = if st.debug_stopped {
            RichText::new("stopped").color(Color32::from_rgb(255, 150, 70))
        } else if st.paused {
            RichText::new("paused").color(Color32::from_rgb(255, 210, 90))
        } else if st.speed_pct > 0.0 {
            let pct = st.speed_pct.round() as i32;
            let pct = if (pct - 100).abs() <= 1 && !st.fast_forward { 100 } else { pct };
            RichText::new(format!("{pct} %")).monospace()
        } else {
            RichText::new("—").weak()
        };
        ui.label(speed).on_hover_text("Emulation speed (F9 pauses)");
        // U1-11: the Kit game's frame budget, a click from the timeline.
        if show_budget && let Some((text, level)) = budget_chip(st) {
            let r = ui.add(
                egui::Label::new(RichText::new(format!("{} {text}", level.icon())).monospace().color(level.color()))
                    .sense(egui::Sense::click()),
            );
            if r.on_hover_text("The game's average update against its time budget: click for the frame budget and timeline (Tools > Performance)").clicked() {
                click = Some(Click::Budget);
            }
        }
        if st.cpu_multiplier > 1 {
            ui.label(RichText::new(super::mhz(st.cpu_mhz)).monospace().color(Color32::from_rgb(255, 200, 120)))
                .on_hover_text("CPU speed (Shift+F9: turbo on / off)");
        }
        // S2.1: a beam-racing program at a turbo CPU speed.
        if let Some(w) = turbo_warning {
            ui.label(RichText::new(crate::turbo_warning::SHORT).strong().color(Color32::from_rgb(255, 170, 60))).on_hover_text(w);
        }
        sep(ui);
        // Tape.
        let tape = if st.tape_loading {
            RichText::new("📼 loading").color(Color32::from_rgb(140, 230, 140))
        } else if st.tape_playing {
            RichText::new("📼 playing").color(Color32::from_rgb(140, 230, 140))
        } else if st.tape_inserted {
            RichText::new("📼 tape in").weak()
        } else {
            RichText::new("📼 no tape").weak()
        };
        if ui.add(egui::Label::new(tape).sense(egui::Sense::click())).on_hover_text("The Tape tab (F4)").clicked() {
            click = Some(Click::Tape);
        }
        // Drive lights and the rest of the state.
        for (text, color) in super::overlay::badges(st) {
            if text == "PAUSED" || text == "STOPPED" || text.starts_with("TURBO") || text.starts_with("WARP") {
                continue;
            }
            ui.label(RichText::new(text).color(color).strong());
        }
        if let Some((text, alpha)) = hint {
            sep(ui);
            let c = Color32::from_rgb(255, 225, 140).gamma_multiply(*alpha);
            let r = ui.add(
                egui::Label::new(RichText::new(format!("🎮 {text}")).color(c)).truncate().sense(egui::Sense::click()),
            );
            if r.on_hover_text("The game's controls (Shift+F1: the Controls tab)").clicked() {
                click = Some(Click::Controls);
            }
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui
                .add(egui::Button::new(RichText::new("▶ Play mode").strong()).small())
                .on_hover_text("Just the picture: hide the docks and the status bar (F1 switches back)")
                .clicked()
            {
                click = Some(Click::PlayMode);
            }
            if approval && approval_badge(ui).clicked() {
                click = Some(Click::Approval);
            }
            // New messages: the worst level's icon and how many.
            if let Some((level, n)) = messages {
                use super::theme::Status as Look;
                let look = match level {
                    crate::emu::Level::Error => Look::Error,
                    crate::emu::Level::Warning => Look::Warn,
                    crate::emu::Level::Info => Look::Info,
                };
                let what = if n == 1 { "1 new message".to_string() } else { format!("{n} new messages") };
                let text = RichText::new(format!("{} {n}", look.icon())).color(look.color());
                if ui.add(egui::Button::new(text).small()).on_hover_text(format!("{what}: show Messages")).clicked() {
                    click = Some(Click::Messages);
                }
            }
            if let Some(f) = file_name {
                ui.add(egui::Label::new(RichText::new(f).weak()).truncate());
            }
        });
    });
    click
}

fn sep(ui: &mut egui::Ui) {
    ui.add(egui::Separator::default().vertical().spacing(4.0));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::perf::{Budget, PerfStatus};
    use std::sync::Arc;

    /// U1-11: the budget chip shows a Kit game's average update against
    /// its budget, coloured by how full it is; nothing without telemetry.
    #[test]
    fn budget_chip_for_kit_games() {
        let mut st = Status::default();
        assert!(budget_chip(&st).is_none());
        let budget = Budget { available: 69_888, avg: 28_655, ..Default::default() };
        st.perf = Some(Arc::new(PerfStatus { telemetry: false, budget: Some(budget.clone()), ..Default::default() }));
        assert!(budget_chip(&st).is_none(), "not a Kit game");
        st.perf = Some(Arc::new(PerfStatus { telemetry: true, budget: Some(budget), ..Default::default() }));
        let (text, level) = budget_chip(&st).unwrap();
        assert_eq!(text, "budget 41 %");
        assert_eq!(level, crate::ui::theme::Status::Ok);
        let full = Budget { available: 69_888, avg: 66_000, ..Default::default() };
        st.perf = Some(Arc::new(PerfStatus { telemetry: true, budget: Some(full), ..Default::default() }));
        assert_eq!(budget_chip(&st).unwrap().1, crate::ui::theme::Status::Error);
    }
}
