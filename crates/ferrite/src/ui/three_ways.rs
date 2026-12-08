//! The "One line, three ways" tab (U3): a line of BASIC as the ROM runs
//! it, as zxbc compiles it (optional) and as zxc compiles it, side by
//! side with the code and the T-states each takes (`three_ways.rs`).

use std::sync::{Arc, Mutex};

use egui::RichText;

use crate::three_ways::{self, Comparison, EXAMPLES};

type Pending = Arc<Mutex<Option<Comparison>>>;

pub struct ThreeWaysUi {
    pub open: bool,
    /// The example chosen (None: the line typed).
    pub example: Option<usize>,
    pub line: String,
    pub setup: String,
    pub decl: String,
    running: Option<Pending>,
    pub result: Option<Comparison>,
    /// Compare as soon as the tab is drawn (an example picked elsewhere).
    pub run_next: bool,
}

impl Default for ThreeWaysUi {
    fn default() -> ThreeWaysUi {
        let e = &EXAMPLES[1];
        ThreeWaysUi {
            open: false,
            example: Some(1),
            line: e.line.into(),
            setup: e.setup.into(),
            decl: e.decl.into(),
            running: None,
            result: None,
            run_next: false,
        }
    }
}

impl ThreeWaysUi {
    /// Pick an example (by number from 1, or a title's start) and compare.
    pub fn choose(&mut self, which: &str) {
        let i = which
            .parse::<usize>()
            .ok()
            .and_then(|n| n.checked_sub(1))
            .filter(|&i| i < EXAMPLES.len())
            .or_else(|| EXAMPLES.iter().position(|e| e.title.to_lowercase().starts_with(&which.to_lowercase())));
        if let Some(i) = i {
            self.set_example(i);
        }
        self.run_next = true;
    }

    fn set_example(&mut self, i: usize) {
        let e = &EXAMPLES[i];
        self.example = Some(i);
        self.line = e.line.into();
        self.setup = e.setup.into();
        self.decl = e.decl.into();
        self.result = None;
    }

    fn run(&mut self, ctx: egui::Context) {
        let pending: Pending = Arc::default();
        let out = pending.clone();
        let (line, setup, decl) = (self.line.clone(), self.setup.clone(), self.decl.clone());
        if std::thread::Builder::new()
            .name("three-ways".into())
            .spawn(move || {
                let zxbc = zxc::zxbc::find();
                *out.lock().unwrap() = Some(three_ways::compare(&line, &setup, &decl, zxbc.as_deref()));
                ctx.request_repaint();
            })
            .is_ok()
        {
            self.running = Some(pending);
        }
    }

    pub fn ui(&mut self, ui: &mut egui::Ui) {
        let finished = self.running.as_ref().map(|p| p.lock().unwrap().take());
        match finished {
            Some(Some(c)) => {
                self.result = Some(c);
                self.running = None;
            }
            Some(None) => ui.ctx().request_repaint_after(std::time::Duration::from_millis(100)),
            None => {}
        }
        if std::mem::take(&mut self.run_next) && self.running.is_none() {
            self.run(ui.ctx().clone());
        }
        let mut pick = None;
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("One line, three ways").heading().strong())
                .on_hover_text("The same BASIC run by the ROM, compiled by zxbc and by zxc: the code and the T-states");
            ui.add_space(8.0);
            for (i, e) in EXAMPLES.iter().enumerate() {
                if ui.selectable_label(self.example == Some(i), e.title).clicked() {
                    pick = Some(i);
                }
            }
        });
        if let Some(i) = pick {
            self.set_example(i);
            self.run(ui.ctx().clone());
        }
        let mut changed = false;
        let busy = self.running.is_some();
        ui.horizontal(|ui| {
            ui.label("Line").on_hover_text("Timed in all three (statements joined with :)");
            let w = (ui.available_width() - 190.0).max(120.0);
            changed |= ui.add(egui::TextEdit::singleline(&mut self.line).code_editor().desired_width(w)).changed();
            if ui.add_enabled(!busy && !self.line.trim().is_empty(), egui::Button::new(RichText::new("⚖ Compare").strong())).clicked() {
                self.run(ui.ctx().clone());
            }
            if let Some(c) = &self.result
                && ui.small_button("Copy").on_hover_text("The comparison as text").clicked()
            {
                ui.ctx().copy_text(c.text());
            }
        });
        egui::CollapsingHeader::new(RichText::new("Before the line, and the compilers' types").small())
            .id_salt("three-ways-more")
            .show(ui, |ui| {
                egui::Grid::new("three-ways-inputs").num_columns(2).show(ui, |ui| {
                    ui.label("Before it").on_hover_text("Run first, not timed (LET s = 0)");
                    changed |= ui.add(egui::TextEdit::singleline(&mut self.setup).code_editor().desired_width(f32::INFINITY)).changed();
                    ui.end_row();
                    ui.label("Types").on_hover_text(
                        "The compilers only: the variables' types (DIM i AS UByte). Left empty, they are floating point, as the ROM's",
                    );
                    changed |= ui.add(egui::TextEdit::singleline(&mut self.decl).code_editor().desired_width(f32::INFINITY)).changed();
                    ui.end_row();
                });
            });
        if changed {
            self.example = None;
        }
        if busy {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(RichText::new("Running on the emulated 48K…").weak());
            });
        }
        ui.horizontal_wrapped(|ui| {
            if let Some(e) = self.example.map(|i| &EXAMPLES[i]) {
                ui.label(RichText::new(e.note).small().weak());
            }
            ui.label(RichText::new("ℹ how it is measured").small().underline()).on_hover_text(
                "Measured on the emulated 48K between POKE 23728,1 and POKE 23728,2 around the line (their own cost \
                 taken off), after one untimed run of the line. zxbc is optional: Boriel's compiler, used when \
                 target/zxbc-venv or $ZXBC has it.",
            );
        });
        ui.separator();
        let Some(c) = &self.result else {
            ui.label(RichText::new("Compare runs the line on the emulated 48K three ways (a few seconds).").weak());
            return;
        };
        let rom = c.ways.first().and_then(|w| w.tstates);
        ui.columns(c.ways.len().max(1), |cols| {
            for (col, w) in cols.iter_mut().zip(&c.ways) {
                col.label(RichText::new(&w.name).strong().size(16.0));
                match (&w.problem, w.tstates) {
                    (Some(p), _) => {
                        col.add(egui::Label::new(RichText::new(p).color(col.visuals().warn_fg_color)).wrap());
                    }
                    (None, Some(t)) => {
                        col.label(RichText::new(format!("{t} T-states")).strong().monospace());
                        let frames = t as f64 / 69888.0;
                        let mut sub = format!("{:.2} frames, {} bytes", frames, w.bytes);
                        if let Some(r) = rom.filter(|_| w.name != "ROM BASIC" && t > 0) {
                            sub.push_str(&format!(", {:.0}x the ROM's speed", r as f64 / t as f64));
                        }
                        col.label(RichText::new(sub).small().weak());
                        let h = col.available_height().max(120.0);
                        egui::ScrollArea::both().id_salt(("three-ways-code", &w.name)).max_height(h).show(col, |ui| {
                            let text = w.code.join("\n");
                            ui.add(egui::Label::new(RichText::new(text).monospace()).wrap_mode(egui::TextWrapMode::Extend));
                        });
                    }
                    (None, None) => {
                        col.label("no result");
                    }
                }
            }
        });
    }
}
