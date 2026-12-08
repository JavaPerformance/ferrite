//! The checks panel: `zx_assets::critique` of the selected image and of
//! the animation it is a frame of (clash for the target, legibility at
//! 1×, silhouette, mask errors, frame change), the same checks the AI's
//! `gfx_critique` tool runs. Clicking a finding selects its item and
//! points at its cell or pixel on the canvas.

use egui::RichText;
use zx_assets::critique::{Critique, Finding, Place, Severity, critique};

use super::Session;
use crate::ui::studio::hash_of;
use crate::ui::theme::{self, Status};

#[derive(Default)]
pub struct Checks {
    key: u64,
    found: Vec<(String, Critique)>,
    open: bool,
}

fn status_of(s: Severity) -> Status {
    match s {
        Severity::Info => Status::Info,
        Severity::Warn => Status::Warn,
        Severity::Error => Status::Error,
    }
}

impl Checks {
    /// The critiques of the selected item and its context (cached).
    pub fn run(&mut self, s: &Session) -> &[(String, Critique)] {
        let names: Vec<String> = s.selected.iter().chain(s.context.iter()).cloned().collect();
        let key = hash_of(&(s.version, &names, s.target.word()));
        if key != self.key {
            self.key = key;
            self.found = names.into_iter().filter_map(|n| critique(&s.doc, &n, s.target, &s.style).ok().map(|c| (n, c))).collect();
        }
        &self.found
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, s: &mut Session) {
        let found = self.run(s).to_vec();
        let (errors, warnings) = found.iter().fold((0, 0), |(e, w), (_, c)| (e + c.errors(), w + c.warnings()));
        let head = match (errors, warnings) {
            (0, 0) => theme::status_text(Status::Ok, "Checks: nothing to fix"),
            (0, w) => theme::status_text(Status::Warn, format!("Checks: {w} warning{}", if w == 1 { "" } else { "s" })),
            (e, w) => theme::status_text(Status::Error, format!("Checks: {e} error{}, {w} warning{}", if e == 1 { "" } else { "s" }, if w == 1 { "" } else { "s" })),
        };
        let r = egui::CollapsingHeader::new(head.strong()).id_salt("gfx-checks").open(Some(self.open)).show(ui, |ui| {
            ui.label(RichText::new(format!("For the {}: clash, legibility at 1×, silhouette, masks, frame changes", s.target.label())).small().color(theme::TEXT_WEAK));
            let mut pick: Option<Finding> = None;
            for (name, c) in &found {
                let sc = &c.scores;
                ui.label(RichText::new(name).strong());
                let mut line = format!("clash {} of {} cells · contrast {:.1}:1 · lone pixels {}", sc.clash_cells, sc.cells, sc.contrast, sc.lone_pixels);
                if sc.frame_change > 0.0 {
                    line += &format!(" · frame change {:.0} %", 100.0 * sc.frame_change);
                }
                ui.label(RichText::new(line).small()).on_hover_text("Contrast: the WCAG ratio of the ink and paper colours, the lowest cell; frame change: the mean share of pixels that change from frame to frame");
                for f in c.findings.iter().filter(|f| f.severity != Severity::Info).chain(c.findings.iter().filter(|f| f.severity == Severity::Info)).take(40) {
                    let at = match &f.place {
                        Place::Item => String::new(),
                        Place::Cell { col, row, .. } => format!(" (cell {col},{row})"),
                        Place::Pixel { x, y } => format!(" (x {x} y {y})"),
                        Place::Frames { from, to } => format!(" ({from} to {to})"),
                    };
                    let text = theme::status_text(status_of(f.severity), format!("{}{at}: {}", f.check, f.message));
                    if ui.add(egui::Label::new(text).sense(egui::Sense::click())).on_hover_text(format!("{} in {}: click to show it", f.severity.word(), f.item)).clicked() {
                        pick = Some(f.clone());
                    }
                }
                if c.findings.len() > 40 {
                    ui.label(format!("… and {} more", c.findings.len() - 40));
                }
            }
            if let Some(f) = pick {
                let item = match &f.place {
                    Place::Frames { to, .. } => to.clone(),
                    _ => f.item.clone(),
                };
                if s.doc.image(&item).is_some() {
                    s.select(&item);
                }
                s.highlight = Some(f.place.clone());
            }
        });
        if r.header_response.clicked() {
            self.open = !self.open;
        }
    }
}
