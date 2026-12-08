//! The Learn tab (U3): the lessons (`lessons.rs`, data in
//! `crates/ferrite/lessons/`). A lesson's text says what to type or
//! change; *Start lesson* makes its project (in ~/ferrite-games/lessons/)
//! and opens it; *Check* builds and runs it against the lesson's checks
//! in the background and says "Done!" or what is wrong, in plain words.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use egui::{Color32, RichText};

use super::Action;
use crate::config::{Config, TabId};
use crate::lessons::{self, Lesson, Verdict};

type Pending = Arc<Mutex<Option<Verdict>>>;

#[derive(Default)]
pub struct LearnUi {
    pub open: bool,
    /// The lesson shown (its id).
    pub selected: Option<&'static str>,
    /// A check running: (lesson id, its result when done).
    checking: Option<(&'static str, Pending)>,
    /// The last result of each lesson's check.
    verdicts: Vec<(&'static str, Verdict)>,
    /// A problem making or opening the project.
    error: Option<String>,
}

impl LearnUi {
    /// Show a lesson (by id; the first not yet done when unknown).
    pub fn select(&mut self, id: &str) {
        self.selected = lessons::find(id).map(|l| l.id);
    }

    /// The lesson to go on with: the first not done.
    pub fn next_lesson(cfg: &Config) -> Option<&'static Lesson> {
        lessons::all().iter().find(|l| !cfg.ui.lessons_done.iter().any(|d| d == l.id)).or(lessons::all().first())
    }

    fn verdict(&self, id: &str) -> Option<&Verdict> {
        self.verdicts.iter().find(|(i, _)| *i == id).map(|(_, v)| v)
    }

    /// Start checking `lesson`'s project in the background.
    fn start_check(&mut self, lesson: &'static Lesson, dir: PathBuf, ctx: egui::Context) {
        let pending: Pending = Arc::default();
        let out = pending.clone();
        let spawned = std::thread::Builder::new().name("lesson-check".into()).spawn(move || {
            let v = lessons::check(lesson, &dir);
            *out.lock().unwrap() = Some(v);
            ctx.request_repaint();
        });
        match spawned {
            Ok(_) => self.checking = Some((lesson.id, pending)),
            Err(e) => self.error = Some(format!("Couldn't start the check: {e}")),
        }
    }

    /// A finished check: keep it (and the lesson as done).
    fn poll(&mut self, cfg: &mut Config) {
        let Some((id, pending)) = &self.checking else { return };
        let Some(v) = pending.lock().unwrap().take() else { return };
        let id = *id;
        self.checking = None;
        if v.done() && !cfg.ui.lessons_done.iter().any(|d| d == id) {
            cfg.ui.lessons_done.push(id.to_string());
        }
        self.verdicts.retain(|(i, _)| *i != id);
        self.verdicts.push((id, v));
    }

    /// The Learn tab.
    pub fn ui(&mut self, ui: &mut egui::Ui, cfg: &mut Config, actions: &mut Vec<Action>) {
        self.poll(cfg);
        if self.checking.is_some() {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
        }
        let all = lessons::all();
        if all.is_empty() {
            ui.label("This build of Ferrite has no lessons.");
            return;
        }
        let lesson = self.selected.and_then(lessons::find).or_else(|| Self::next_lesson(cfg)).unwrap_or(&all[0]);
        self.selected = Some(lesson.id);
        let done = |id: &str| cfg.ui.lessons_done.iter().any(|d| d == id);
        let n_done = all.iter().filter(|l| done(l.id)).count();
        ui.horizontal(|ui| {
            ui.label(RichText::new("Learn").heading().strong());
            ui.label(RichText::new(format!("{n_done} of {} lessons done", all.len())).weak());
        });
        let mut pick = None;
        egui::ComboBox::from_id_salt("learn-lesson")
            .width(ui.available_width().min(360.0))
            .selected_text(format!("{}. {}", lesson.number(), lesson.title))
            .show_ui(ui, |ui| {
                for l in all {
                    let mark = if done(l.id) { "✔" } else { "  " };
                    if ui.selectable_label(l.id == lesson.id, format!("{mark} {}. {}", l.number(), l.title)).clicked() {
                        pick = Some(l.id);
                    }
                }
            });
        if let Some(p) = pick {
            self.selected = Some(p);
            self.error = None;
        }
        ui.label(RichText::new(&lesson.summary).weak());
        ui.separator();

        // The lesson's project and the buttons.
        let dir = lesson.default_dir();
        let exists = dir.join(crate::project::MANIFEST).exists();
        ui.horizontal_wrapped(|ui| {
            let start = if exists { "📂 Open my lesson project" } else { "▶ Start lesson" };
            let tip = format!("{} (the lesson's starting code in {})", start.trim_start_matches(['▶', '📂', ' ']), dir.display());
            if ui.button(RichText::new(start).strong()).on_hover_text(tip).clicked() {
                self.error = None;
                match if exists { Ok(dir.join(&lesson.open)) } else { lessons::start(lesson, &dir, false) } {
                    Ok(file) => open(&dir, &file, actions),
                    Err(e) => self.error = Some(e),
                }
            }
            let busy = self.checking.is_some();
            let check = ui
                .add_enabled(exists && !busy, egui::Button::new(RichText::new("✔ Check").strong()))
                .on_hover_text("Build and run your project and check it against the lesson (save your files first)")
                .on_disabled_hover_text(if busy { "Checking…" } else { "Start the lesson first" });
            if check.clicked() {
                self.start_check(lesson, dir.clone(), ui.ctx().clone());
            }
            if busy {
                ui.spinner();
                ui.label(RichText::new("Checking…").weak());
            }
            ui.menu_button("More ⏷", |ui| {
                if ui.add_enabled(exists, egui::Button::new("Start again")).on_hover_text("Put the starting code back (your changes are lost)").clicked() {
                    match lessons::restart(lesson, &dir) {
                        Ok(file) => open(&dir, &file, actions),
                        Err(e) => self.error = Some(e),
                    }
                    self.verdicts.retain(|(i, _)| *i != lesson.id);
                    ui.close();
                }
                if ui.button("Show the answer").on_hover_text("The lesson's model answer, as a project of its own").clicked() {
                    let adir = dir.with_file_name(format!("{}-answer", lesson.id));
                    let r = if adir.join(crate::project::MANIFEST).exists() {
                        Ok(adir.join(&lesson.open))
                    } else {
                        lessons::start(lesson, &adir, true)
                    };
                    match r {
                        Ok(file) => open(&adir, &file, actions),
                        Err(e) => self.error = Some(e),
                    }
                    ui.close();
                }
                if ui.button("Mark as not done").clicked() {
                    cfg.ui.lessons_done.retain(|d| d != lesson.id);
                    ui.close();
                }
            });
        });
        if let Some(e) = &self.error {
            ui.label(RichText::new(format!("⚠ {e}")).color(ui.visuals().error_fg_color));
        }
        if let Some(v) = self.verdict(lesson.id).cloned() {
            verdict_ui(ui, &v);
            if v.done()
                && let Some(next) = lesson.next()
                && ui.button(RichText::new(format!("Next: {}. {}  ▶", next.number(), next.title)).strong()).clicked()
            {
                self.selected = Some(next.id);
                self.error = None;
            }
        }
        ui.separator();
        egui::ScrollArea::vertical().id_salt("learn-text").auto_shrink([false, false]).show(ui, |ui| {
            super::help::markdown(ui, &reflow(&lesson.text));
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Also:").small().weak());
                if ui.small_button("⚖ One line, three ways").on_hover_text("A line of BASIC: ROM, zxbc and zxc side by side").clicked() {
                    actions.push(Action::ShowTab(TabId::ThreeWays));
                }
                if ui.small_button("📄 Source").clicked() {
                    actions.push(Action::ShowTab(TabId::Source));
                }
                if ui.small_button("📁 Project").clicked() {
                    actions.push(Action::ShowTab(TabId::Project));
                }
            });
        });
    }
}

/// Open the lesson's project and its file.
fn open(dir: &Path, file: &Path, actions: &mut Vec<Action>) {
    actions.push(Action::ProjectOpenPath(dir.join(crate::project::MANIFEST)));
    actions.push(Action::AsmOpenAt { path: file.to_path_buf(), line: 1 });
    actions.push(Action::ShowTab(TabId::Assembler));
    // The lesson stays in view (the Project tab shares its dock).
    actions.push(Action::ShowTab(TabId::Learn));
}

/// A check's result: "Done!" or what is wrong, each with its hint.
fn verdict_ui(ui: &mut egui::Ui, v: &Verdict) {
    let (fill, stroke) = if v.done() {
        (Color32::from_rgba_unmultiplied(40, 140, 60, 40), Color32::from_rgb(60, 170, 80))
    } else {
        (Color32::from_rgba_unmultiplied(200, 140, 40, 30), Color32::from_rgb(200, 150, 50))
    };
    egui::Frame::new().fill(fill).stroke(egui::Stroke::new(1.0, stroke)).corner_radius(6.0).inner_margin(8.0).show(ui, |ui| {
        ui.set_width(ui.available_width());
        if let Some(e) = &v.build_error {
            ui.label(RichText::new("The program does not build yet").strong());
            ui.label(RichText::new(e).monospace().small());
            return;
        }
        if v.done() {
            ui.label(RichText::new("✔ Done! Every check passed.").strong().color(stroke));
        }
        for r in &v.results {
            ui.horizontal_wrapped(|ui| {
                let (mark, c) = if r.passed { ("✔", Color32::from_rgb(60, 170, 80)) } else { ("⚠", ui.visuals().warn_fg_color) };
                ui.label(RichText::new(mark).color(c).strong());
                ui.label(RichText::new(&r.name).strong());
            });
            if !r.passed {
                ui.add(egui::Label::new(format!("    {}", r.hint)).wrap());
                if !r.detail.is_empty() {
                    egui::CollapsingHeader::new(RichText::new("What the check saw").small())
                        .id_salt(("learn-detail", &r.name))
                        .show(ui, |ui| {
                            for d in &r.detail {
                                ui.label(RichText::new(d).small().monospace());
                            }
                        });
                }
            }
        }
    });
}

/// Markdown paragraphs written over several lines, joined (the help's
/// renderer draws one line at a time): a line continues the one above
/// unless it starts a heading, an item, a table row or a code block.
pub fn reflow(text: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut in_code = false;
    for line in text.lines() {
        let t = line.trim_start();
        if t.starts_with("```") {
            in_code = !in_code;
            out.push(line.to_string());
            continue;
        }
        let starts = in_code
            || t.is_empty()
            || t.starts_with('#')
            || t.starts_with("- ")
            || t.starts_with("* ")
            || t.starts_with('|')
            || numbered(t);
        match out.last_mut() {
            Some(prev) if !starts && !prev.trim().is_empty() && !prev.trim_start().starts_with('#') && !prev.trim_start().starts_with('|') => {
                prev.push(' ');
                prev.push_str(t);
            }
            _ => out.push(line.to_string()),
        }
    }
    out.join("\n")
}

/// `12. ` at the start: a numbered item.
fn numbered(t: &str) -> bool {
    let digits = t.chars().take_while(|c| c.is_ascii_digit()).count();
    digits > 0 && t[digits..].starts_with(". ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paragraphs_are_joined() {
        assert_eq!(reflow("24 rows, and 256 by\n192 pixels. More"), "24 rows, and 256 by 192 pixels. More");
        let t = reflow("# Title\n\nOne\ntwo.\n\n- an item\n  that goes on\n1. first\n   more\n| a | b |\n| c | d |\n```\nx\ny\n```");
        assert_eq!(t, "# Title\n\nOne two.\n\n- an item that goes on\n1. first more\n| a | b |\n| c | d |\n```\nx\ny\n```");
    }
}
