//! "Why did it crash?" (docs/studio/S8.md): a banner on the picture when
//! the detector sees a crash, and the walk-back's answer in a window: what
//! happened, the line to blame, the evidence (each a moment in the history
//! and a line in the Editor) and the last instructions before it.

use std::path::{Path, PathBuf};

use egui::{Color32, Rect, RichText};
use zx_crash::{Report, SourceRef};
use zx_history::Pos;

use super::Action;
use super::travel::TravelAct;
use crate::crash::{CrashCmd, CrashStatus};
use crate::emu::{Status, TravelCmd};

const RED: Color32 = Color32::from_rgb(0xE0, 0x50, 0x48);

fn mono(s: impl Into<String>) -> RichText {
    RichText::new(s.into()).monospace()
}

fn send(actions: &mut Vec<Action>, c: CrashCmd) {
    actions.push(Action::Travel(TravelAct::Cmd(TravelCmd::Crash(c))));
}

#[derive(Default)]
pub struct CrashUi {
    /// The last instructions start open.
    pub show_trace: bool,
}

impl CrashUi {
    /// The banner over the picture, or the answer's window.
    pub fn draw(&mut self, ctx: &egui::Context, picture: Rect, st: &Status, dir: Option<PathBuf>, actions: &mut Vec<Action>) {
        let Some(c) = st.crash.as_deref() else { return };
        let hz = st.travel.as_ref().map_or(50.0, |t| t.history.frame_hz);
        match (&c.report, &c.error) {
            (Some(r), _) => self.window(ctx, picture, r, hz, dir.as_deref(), actions),
            (None, Some(e)) => {
                let mut open = true;
                egui::Window::new("Why did it crash?")
                    .id(egui::Id::unique("ferrite-crash"))
                    .open(&mut open)
                    .collapsible(false)
                    .show(ctx, |ui| {
                        ui.label(format!("The walk-back could not explain it: {e}"));
                    });
                if !open {
                    send(actions, CrashCmd::Dismiss);
                }
            }
            (None, None) => banner(ctx, picture, c, dir, actions),
        }
    }

    fn window(&mut self, ctx: &egui::Context, picture: Rect, r: &Report, hz: f64, dir: Option<&Path>, actions: &mut Vec<Action>) {
        let mut open = true;
        egui::Window::new("Why did it crash?")
            .id(egui::Id::unique("ferrite-crash"))
            .open(&mut open)
            .default_pos(picture.left_top() + egui::vec2(16.0, 16.0))
            .default_width(620.0)
            .resizable(false)
            .collapsible(false)
            .show(ctx, |ui| {
                ui.label(RichText::new(r.sign.words()).color(RED).strong());
                ui.add_space(4.0);
                ui.label(&r.summary);
                ui.add_space(6.0);
                if let Some(s) = &r.culprit {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("The line:").strong());
                        line_link(ui, s, dir, actions);
                        if let (Some(f), Some(sub)) = (r.culprit_frame, r.culprit_sub) {
                            ui.add_space(12.0);
                            moment_link(ui, "go to the moment", f, sub, hz, actions);
                        }
                    });
                }
                if let Some(n) = &r.near {
                    let idx = n.index.map_or(String::new(), |(i, of)| format!(", element {i} of {of}"));
                    ui.label(format!("Next to it in memory: {} ({}, ${:04X}, {} bytes{idx})", n.name, n.ty, n.addr, n.size));
                }
                ui.add_space(6.0);
                ui.label(RichText::new("Evidence").strong());
                egui::Grid::new("crash-evidence").striped(true).num_columns(3).show(ui, |ui| {
                    for e in &r.evidence {
                        moment_link(ui, &Pos { frame: e.frame, sub: e.sub }.describe(hz), e.frame, e.sub, hz, actions);
                        ui.label(&e.what);
                        match &e.source {
                            Some(s) => line_link(ui, s, dir, actions),
                            None => {
                                ui.label("");
                            }
                        }
                        ui.end_row();
                    }
                });
                ui.add_space(4.0);
                egui::CollapsingHeader::new(format!("The last {} instructions", r.last.len()))
                    .id_salt("crash-trace")
                    .default_open(self.show_trace)
                    .show(ui, |ui| {
                        egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                            egui::Grid::new("crash-trace-grid").striped(true).num_columns(4).show(ui, |ui| {
                                for h in ["Frame+instr", "Address, instruction", "SP (top word)", "Line"] {
                                    ui.label(RichText::new(h).weak());
                                }
                                ui.end_row();
                                for l in &r.last {
                                    moment_link(ui, &format!("{}+{}", l.frame, l.sub), l.frame, l.sub, hz, actions);
                                    ui.label(mono(format!("${:04X}  {}", l.pc, l.instruction)));
                                    ui.label(mono(format!("SP ${:04X} (${:04X})", l.sp, l.top)));
                                    ui.label(l.source.clone().unwrap_or_default());
                                    ui.end_row();
                                }
                            });
                        });
                    });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.button("Copy as Markdown").clicked() {
                        ui.ctx().copy_text(r.markdown());
                    }
                    if ui.button("Dismiss").on_hover_text("Forget this crash: the next one is reported").clicked() {
                        send(actions, CrashCmd::Dismiss);
                    }
                });
            });
        if !open {
            send(actions, CrashCmd::Dismiss);
        }
    }
}

/// "It crashed" over the top of the picture.
fn banner(ctx: &egui::Context, picture: Rect, c: &CrashStatus, dir: Option<PathBuf>, actions: &mut Vec<Action>) {
    let Some(s) = c.sign else { return };
    egui::Area::new(egui::Id::unique("ferrite-crash-banner"))
        .fixed_pos(picture.center_top() + egui::vec2(-210.0, 12.0))
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style()).fill(Color32::from_rgb(0x40, 0x14, 0x12)).show(ui, |ui| {
                ui.set_width(420.0);
                ui.label(RichText::new(format!("{} (PC ${:04X}).", s.kind.words(), s.pc)).color(Color32::WHITE).strong());
                ui.horizontal(|ui| {
                    if ui
                        .button("Why did it crash?")
                        .on_hover_text("Walk back through the history to the line that caused it")
                        .clicked()
                    {
                        send(actions, CrashCmd::Explain { root: dir.clone() });
                    }
                    if ui.button("Dismiss").clicked() {
                        send(actions, CrashCmd::Dismiss);
                    }
                });
            });
        });
}

/// A moment of the history: the time, a link that goes there.
fn moment_link(ui: &mut egui::Ui, text: &str, frame: u64, sub: u64, hz: f64, actions: &mut Vec<Action>) {
    let at = Pos { frame, sub }.describe(hz);
    if ui.link(mono(text)).on_hover_text(format!("Go to {at} in the history (frame {frame})")).clicked() {
        send(actions, CrashCmd::GoTo { frame, sub });
    }
}

/// A source line, a link to it in the Editor (when the project is known).
fn line_link(ui: &mut egui::Ui, s: &SourceRef, dir: Option<&Path>, actions: &mut Vec<Action>) {
    let text = match &s.text {
        Some(t) => format!("{}  {t}", s.at()),
        None => s.at(),
    };
    match dir {
        Some(d) => {
            if ui.link(mono(text)).on_hover_text(format!("Open {} in the Editor", s.at())).clicked() {
                actions.push(Action::AsmOpenAt { path: d.join(&s.file), line: s.line as usize });
            }
        }
        None => {
            ui.label(mono(text));
        }
    }
}
