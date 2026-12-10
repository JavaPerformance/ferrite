//! Offline task help. Opening it leaves the creative workspace and recording in place.
use super::tasks::{self, Task, WORKSPACE};
use crate::config::TabId;
use egui::{Context, Rect, Ui};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

#[derive(Clone, Copy)]
struct Section {
    guide: &'static str,
    name: &'static str,
    text: &'static str,
}

fn sections() -> &'static [Section] {
    static INDEX: OnceLock<Vec<Section>> = OnceLock::new();
    INDEX.get_or_init(|| {
        let mut list = Vec::new();
        for &(guide, text) in super::GUIDES {
            let starts: Vec<_> = std::iter::once(0).chain(text.match_indices("\n## ").map(|(i, _)| i + 1)).collect();
            for (n, &start) in starts.iter().enumerate() {
                let body = &text[start..starts.get(n + 1).copied().unwrap_or(text.len())];
                let name = body.lines().find(|s| !s.trim().is_empty()).unwrap_or(guide).trim_start_matches('#').trim();
                list.push(Section { guide, name, text: body });
            }
        }
        list
    })
}

fn matching(words: &[&str], fields: &[&str]) -> bool {
    let haystack = fields.join(" ").to_lowercase();
    words.iter().all(|word| haystack.contains(word))
}

pub(in crate::ui) struct Browser {
    pub open: bool,
    pub last_tab: Option<TabId>,
    pub query: String,
    task: Task,
    section: Option<Section>,
    focus_search: bool,
    tips: bool,
}
impl Default for Browser {
    fn default() -> Self {
        Self {
            open: false,
            last_tab: None,
            query: String::new(),
            task: WORKSPACE,
            section: None,
            focus_search: false,
            tips: false,
        }
    }
}

impl Browser {
    pub fn show_task(&mut self, task: Task) {
        self.open = true;
        self.query.clear();
        self.section = None;
        self.focus_search = false;
        self.tips = false;
        self.task = task;
    }

    pub fn search(&mut self, task: Task) {
        self.show_task(task);
        self.focus_search = true;
    }

    pub fn show_tips(&mut self, task: Task) {
        self.show_task(task);
        self.tips = true;
    }

    pub fn context_button(&mut self, ui: &mut Ui, task: Task) {
        if ui.button("Help for this view").on_hover_text(task.tip).clicked() {
            self.show_task(task);
        }
    }

    pub fn draw(&mut self, ctx: &Context) -> Option<Rect> {
        if !self.open {
            return None;
        }
        let mut open = true;
        let window = egui::Window::new("Studio help")
            .id(egui::Id::unique("help-task-window"))
            .open(&mut open)
            .default_width(550.0)
            .default_height(420.0)
            .vscroll(true)
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if ui.selectable_label(!self.tips, "Task help").clicked() {
                        self.tips = false;
                    }
                    if ui.selectable_label(self.tips, "Hints and tips").clicked() {
                        self.tips = true;
                    }
                    manual_link(ui, "");
                });
                ui.separator();
                if self.tips {
                    ui.heading(self.task.title);
                    ui.label(self.task.tip);
                    ui.horizontal_wrapped(|ui| {
                        let at = tasks::ALL.iter().position(|t| *t == self.task).unwrap_or(0);
                        let n = tasks::ALL.len();
                        if ui.button("Previous tip").clicked() {
                            self.task = tasks::ALL[(at + n - 1) % n];
                        }
                        if ui.button("Next tip").clicked() {
                            self.task = tasks::ALL[(at + 1) % n];
                        }
                        if ui.button("Show steps").clicked() {
                            self.show_task(self.task);
                        }
                    });
                    return;
                }
                ui.horizontal_wrapped(|ui| {
                    ui.label("Search help");
                    let field = ui.add(
                        egui::TextEdit::singleline(&mut self.query)
                            .hint_text("Try drums, colour clash or disk save")
                            .desired_width(240.0),
                    );
                    if std::mem::take(&mut self.focus_search) {
                        field.request_focus();
                    }
                    if !self.query.is_empty() && ui.button("Clear").clicked() {
                        self.query.clear();
                    }
                });
                let query = self.query.trim().to_lowercase();
                if query.is_empty() {
                    egui::ComboBox::from_id_salt("help-task")
                        .selected_text(self.section.map_or(self.task.title, |s| s.name))
                        .show_ui(ui, |ui| {
                            for t in tasks::ALL {
                                if ui.selectable_label(self.section.is_none() && *t == self.task, t.title).clicked() {
                                    self.show_task(*t);
                                }
                            }
                        });
                } else {
                    let words: Vec<_> = query.split_whitespace().collect();
                    let mut found = false;
                    let mut first_task = None;
                    let mut first_section = None;
                    let mut active_matches = false;
                    egui::ScrollArea::vertical().id_salt("help-search-hits").max_height(165.0).show(ui, |ui| {
                        for t in tasks::ALL {
                            if matching(&words, &[t.title, t.tags, t.tip]) || matching(&words, t.steps) {
                                found = true;
                                first_task.get_or_insert(*t);
                                active_matches |= self.section.is_none() && self.task == *t;
                                if ui.selectable_label(self.section.is_none() && self.task == *t, t.title).clicked() {
                                    self.section = None;
                                    self.task = *t;
                                    active_matches = true;
                                }
                            }
                        }
                        for section in sections() {
                            if matching(&words, &[section.guide, section.name]) {
                                found = true;
                                first_section.get_or_insert(*section);
                                active_matches |= self.section.is_some_and(|s| s.text == section.text);
                                let label = format!("{} · {}", section.guide, section.name);
                                if ui
                                    .selectable_label(self.section.is_some_and(|s| s.text == section.text), label)
                                    .clicked()
                                {
                                    self.section = Some(*section);
                                    active_matches = true;
                                }
                            }
                        }
                    });
                    if !active_matches {
                        self.section = first_section;
                        if let Some(t) = first_task {
                            self.task = t;
                            self.section = None;
                        }
                    }
                    if !found {
                        ui.label("No matching task or reference heading. Try a shorter search.");
                        return;
                    }
                }
                ui.separator();
                if let Some(s) = self.section {
                    super::markdown(ui, s.text);
                } else {
                    ui.heading(self.task.title);
                    for (i, step) in self.task.steps.iter().enumerate() {
                        ui.horizontal_top(|ui| {
                            ui.strong(format!("{}.", i + 1));
                            ui.label(*step);
                        });
                    }
                    ui.add_space(6.0);
                    ui.label(egui::RichText::new(self.task.tip).italics());
                }
            });
        self.open = open;
        window.map(|w| w.response.rect)
    }
}

const MANUAL: &str = "Ferrite-Studio-Manual.pdf";

fn locate_manual(bin: &Path, source: &Path, filename: &str) -> Option<PathBuf> {
    [
        bin.join(filename),
        bin.join("../share/ferrite").join(filename),
        bin.join("../Resources").join(filename),
        source.join("dist/docs").join(filename),
    ]
    .into_iter()
    .find(|p| p.is_file())
}

pub(super) fn manual_link(ui: &mut Ui, guide: &str) {
    let filenames = [MANUAL, "Programming-Guides/Ferrite-C-Guide.pdf",
        "Programming-Guides/Ferrite-BASIC-Guide.pdf", "Programming-Guides/Ferrite-Game-Kit-Guide.pdf"];
    let (index, title) = match guide {
        "C user guide" | "C reference" => (1, "C guide"),
        "BASIC user guide" | "BASIC reference" => (2, "BASIC guide"),
        "Game Kit user guide" | "Game Kit reference" => (3, "Game Kit guide"),
        _ => (0, "Studio manual"),
    };
    static PDFS: OnceLock<[Option<PathBuf>; 4]> = OnceLock::new();
    let paths = PDFS.get_or_init(|| {
        let exe = std::env::current_exe().ok();
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        filenames.map(|f| locate_manual(exe.as_ref()?.parent()?, &root, f))
    });
    if let Some(path) = &paths[index]
        && let Ok(url) = url::Url::from_file_path(path)
    {
        ui.hyperlink_to(format!("Open {title} (PDF)"), url.as_str()).on_hover_text(path.display().to_string());
    } else {
        ui.add_enabled(false, egui::Button::new(format!("{title} (PDF)"))).on_disabled_hover_text(
            "The PDF is missing from this installation. Read the searchable guide here.",
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn searches_tasks_and_locates_the_packaged_manual() {
        assert!(matching(&["beta", "disk"], &[tasks::DISK.title, tasks::DISK.tags]));
        assert!(!matching(&["bananas"], &[tasks::DISK.title]));
        assert!(sections().iter().any(|s| s.name.starts_with("PT3 files")));
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("Example.app/Contents/MacOS");
        let resources = dir.path().join("Example.app/Contents/Resources");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::create_dir_all(&resources).unwrap();
        std::fs::write(resources.join(MANUAL), b"%PDF-test").unwrap();
        assert_eq!(
            locate_manual(&bin, dir.path(), MANUAL).unwrap().canonicalize().unwrap(),
            resources.join(MANUAL).canonicalize().unwrap()
        );
    }
}
