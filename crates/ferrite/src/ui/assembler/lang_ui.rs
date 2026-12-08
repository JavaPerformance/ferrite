//! The language service in the Editor (U7.3b): the tabs' texts to the
//! service (`ui::code::lang`) each frame, its answers into the tabs (F12
//! opens the definition, Shift+F12 lists the references, F2 renames with a
//! preview), the problems count, the T-states toggle and Ctrl+Shift+O's
//! symbols from the service.

use std::collections::HashMap;
use std::path::PathBuf;

use egui::{Key, Modifiers, RichText};
use zx_lang as zl;

use super::nav::{self, Change, FileChanges, Hit};
use super::{Assembler, Lang, change_job, clock, file_name};
use crate::ui::code::lang::{FLOOD_SHOWN, Fix, Nav, Place, RenameEdit, problems_color};
use crate::ui::code::{self, Pos};
use crate::ui::theme;

/// Shift+F12's list (also F12's when there are several definitions).
pub(super) struct RefList {
    pub title: String,
    pub hits: Vec<Hit>,
}

/// F2: the new name, the preview (or why not) and what it is for.
pub(super) struct RenameDialog {
    pub doc: u64,
    /// Where the name is (the tab's byte position) and the name.
    pub at: Pos,
    pub old: String,
    pub name: String,
    pub focus: bool,
    /// The request the preview is for, and its name.
    pub seq: Option<u64>,
    pub asked: String,
    pub result: Option<Result<Vec<FileChanges>, String>>,
    pub status: String,
}

/// Ctrl+. or the lightbulb (U7.4): the quick fixes of a line and the
/// chosen one's diff.
pub(super) struct FixMenu {
    pub doc: u64,
    pub line: usize,
    pub fixes: Vec<Fix>,
    pub selected: usize,
    pub status: String,
}

/// One file's lines before and after a fix: (first line, old lines, new
/// lines) (U7.4's preview).
pub(super) fn fix_diff(text: &str, edits: &[&RenameEdit]) -> Option<(usize, Vec<String>, Vec<String>)> {
    let first = edits.iter().map(|e| e.start).min()?;
    let last = edits.iter().map(|e| e.end).max()?;
    if last > text.len() {
        return None;
    }
    let ls = text[..first].rfind('\n').map_or(0, |i| i + 1);
    let le = text[last..].find('\n').map_or(text.len(), |i| last + i);
    let mut new = text[ls..le].to_string();
    let mut es: Vec<&&RenameEdit> = edits.iter().collect();
    es.sort_by_key(|e| std::cmp::Reverse(e.start));
    for e in es {
        if text.get(e.start..e.end) != Some(e.old.as_str()) {
            return None;
        }
        new.replace_range(e.start - ls..e.end - ls, &e.new);
    }
    let line = text[..ls].matches('\n').count();
    let old: Vec<String> = text[ls..le].split('\n').map(str::to_string).collect();
    let new: Vec<String> = if new.is_empty() && le < text.len() && edits.iter().any(|e| e.new.is_empty() && e.old.ends_with('\n')) {
        Vec::new()
    } else {
        new.split('\n').map(str::to_string).collect()
    };
    Some((line, old, new))
}

#[derive(Default)]
pub(super) struct LangUi {
    pub refs: Option<RefList>,
    pub rename: Option<RenameDialog>,
    /// U7.4: the quick fixes shown.
    pub fixes: Option<FixMenu>,
    /// The text of the tab in front had the keyboard last frame (the
    /// Editor's F12, Shift+F12, F2 and Ctrl+Space act then).
    pub has_keys: bool,
    /// The service's symbols of a tab: (tab, version, symbols).
    pub symbols: Option<(u64, u64, Vec<zl::Symbol>)>,
    /// Open the status line's language menu (the flood hint was clicked).
    pub lang_menu: bool,
}

/// A file as the lists show it: in the project's folder relative to it,
/// beside it (the Kit) as `../kit/x.asm`, else the whole path.
fn shown_path(root: Option<&std::path::Path>, p: &std::path::Path) -> String {
    if let Some(r) = root {
        if let Ok(x) = p.strip_prefix(r) {
            return x.display().to_string();
        }
        if let Some(x) = crate::ui::code::lang::relative(r, p).filter(|x| x.matches("../").count() <= 2) {
            return x;
        }
    }
    p.display().to_string()
}

/// A rename's edits as replace in files' preview (U7.1), a file each.
fn as_changes(edits: Vec<RenameEdit>) -> Vec<FileChanges> {
    let mut out: Vec<FileChanges> = Vec::new();
    for e in edits {
        let c = Change { line: e.line + 1, start: e.start, end: e.end, col: e.col, old: e.old, new: e.new, text: e.line_text, on: true };
        match out.last_mut() {
            Some(f) if f.path == e.path => f.changes.push(c),
            _ => out.push(FileChanges { path: e.path, changes: vec![c] }),
        }
    }
    out
}

/// A place as a row of the list: its line trimmed, the name's bytes in it.
fn hit_of(p: &Place) -> Hit {
    let t = &p.line_text;
    let byte = |c: usize| t.char_indices().nth(c).map_or(t.len(), |x| x.0);
    let lead = t.len() - t.trim_start().len();
    let (a, b) = (byte(p.col).saturating_sub(lead), byte(p.end_col).saturating_sub(lead));
    Hit { path: p.path.clone(), line: p.line + 1, start: a, end: b.max(a), text: t.trim().to_string() }
}

fn symbol_kind(k: zl::SymbolKind) -> &'static str {
    use zl::SymbolKind as K;
    match k {
        K::Label => "label",
        K::LocalLabel => "local",
        K::Equ | K::Const | K::EnumConst => "constant",
        K::Function => "function",
        K::Variable => "variable",
        K::Parameter => "parameter",
        K::Field => "field",
        K::Struct | K::Record => "struct",
        K::Typedef => "type",
        K::Macro => "macro",
        K::LineLabel => "line",
        K::File => "file",
    }
}

impl Assembler {
    /// Each frame, before the tabs are drawn: every tab's text to the
    /// service (debounced there), its answers acted on.
    pub(super) fn lang_frame(&mut self, ctx: &egui::Context) {
        if self.demo_provider {
            return;
        }
        self.lang.set_ctx(ctx);
        let project = self.project_dir.clone();
        for d in &self.docs {
            self.lang.sync(d.id, d.path.as_deref(), project.as_deref(), d.lang().service(), &d.code.buf, d.dirty());
        }
        for n in self.lang.take_nav() {
            self.on_nav(n);
        }
    }

    /// Before the views are drawn: whether the text had the keys last
    /// frame, the service's errors into the gutter marks of the tabs on
    /// screen, and a hover or completion popup that arrived.
    pub(super) fn lang_view(&mut self, ctx: &egui::Context) {
        let Some(d) = self.docs.get(self.active) else { return };
        self.lang_ui.has_keys = ctx.memory(|m| m.has_focus(d.edit_id()));
        if self.demo_provider {
            return;
        }
        // The tab in front and those of the other views (U7.4: up to four).
        let mut shown = vec![self.active];
        for p in self.split.iter().flat_map(|s| s.panes.iter()) {
            if let Some(i) = self.index_of(p.tab)
                && !shown.contains(&i)
            {
                shown.push(i);
            }
        }
        for i in shown {
            let d = &mut self.docs[i];
            let mut errors: HashMap<usize, Vec<String>> = HashMap::new();
            let mut diags = self.lang.diagnostics(d.id, d.code.buf.version());
            if self.lang.flood(d.id, d.code.buf.version()) {
                // (Not a ✖ on every row: the first few.)
                diags.truncate(FLOOD_SHOWN);
            }
            for x in diags.iter().filter(|x| x.error) {
                errors.entry(x.line).or_default().push(format!("{} ({})", x.message, x.source));
            }
            d.lang_errors = errors;
        }
        let d = &mut self.docs[self.active];
        self.lang.apply(d.id, &mut d.code);
    }

    /// The Editor's language settings (Settings > Studio).
    pub fn set_lang_settings(&mut self, tstates: bool, auto_complete: bool) {
        self.lang.settings.tstates = tstates;
        self.lang.settings.auto_complete = auto_complete;
    }

    /// The T-states column is on (the toolbar toggles it).
    pub fn lang_tstates(&self) -> bool {
        self.lang.settings.tstates
    }

    /// S6: the bytes column alone (Settings, and the toolbar's toggle).
    pub fn set_lang_bytes(&mut self, on: bool) {
        self.lang.settings.bytes = on;
    }

    pub fn lang_bytes(&self) -> bool {
        self.lang.settings.bytes
    }

    /// The text of the tab in front has the keyboard (the Editor's own
    /// keys act: F12, Shift+F12, F2, Ctrl+Space).
    pub fn text_has_keys(&self) -> bool {
        self.lang_ui.has_keys || self.lang_ui.rename.is_some()
    }

    /// The studio builds the game project: the service builds it too (its
    /// diagnostics in the tabs, C and BASIC T-states).
    pub fn lang_studio_build(&mut self) {
        if let Some(dir) = self.project_dir.clone()
            && !self.demo_provider
        {
            self.lang.studio_built(&dir);
        }
    }

    fn on_nav(&mut self, n: Nav) {
        match n {
            Nav::Definition { doc, places } => {
                if places.is_empty() {
                    if let Some(i) = self.index_of(doc) {
                        self.docs[i].status = "No definition found here (F12 goes to the definition of the name under the cursor)".into();
                    }
                    return;
                }
                // Several real definitions (not a generated binding's): a list too.
                let real: Vec<&Place> = places.iter().filter(|p| p.generated.is_none() && !p.path.components().any(|c| c.as_os_str() == "build")).collect();
                if real.len() > 1 {
                    self.lang_ui.refs = Some(RefList { title: format!("{} definitions", real.len()), hits: real.iter().map(|p| hit_of(p)).collect() });
                }
                self.open_place(&places[0]);
            }
            Nav::References { doc, name, places } => {
                if places.is_empty() {
                    if let Some(i) = self.index_of(doc) {
                        self.docs[i].status = format!("No references found for '{name}'");
                    }
                    return;
                }
                let mut files: Vec<&PathBuf> = places.iter().map(|p| &p.path).collect();
                files.sort();
                files.dedup();
                let title = format!(
                    "References to '{name}': {} in {} file{}",
                    places.len(),
                    files.len(),
                    if files.len() == 1 { "" } else { "s" }
                );
                self.lang_ui.refs = Some(RefList { title, hits: places.iter().map(hit_of).collect() });
                self.show();
            }
            Nav::Rename { seq, result, .. } => {
                if let Some(r) = &mut self.lang_ui.rename
                    && r.seq == Some(seq)
                {
                    r.result = Some(result.map(as_changes));
                }
            }
            Nav::Symbols { doc, version, symbols } => self.lang_ui.symbols = Some((doc, version, symbols)),
            Nav::Actions { doc, version, line, fixes } => {
                let Some(i) = self.index_of(doc) else { return };
                if self.docs[i].code.buf.version() != version {
                    return;
                }
                if fixes.is_empty() {
                    self.docs[i].status = format!("No quick fixes for line {} (they answer its errors and warnings, and unused local labels)", line + 1);
                    return;
                }
                let selected = fixes.iter().position(|f| f.preferred).unwrap_or(0);
                self.lang_ui.fixes = Some(FixMenu { doc, line, fixes, selected, status: String::new() });
            }
        }
    }

    /// Show a place: its file's tab (opened when need be; a generated file
    /// in a tab of its own), the name selected. Joins the history.
    pub(super) fn open_place(&mut self, p: &Place) {
        self.push_history();
        if let Some(text) = &p.generated {
            let label = format!("{} (generated)", file_name(&p.path));
            let i = match self.docs.iter().position(|d| d.path.is_none() && d.label == label) {
                Some(i) => i,
                None => self.push_doc(None, text.clone(), text.clone(), label),
            };
            self.activate(i);
            self.show();
        } else if let Err(e) = self.open_at(&p.path, p.line + 1) {
            if let Some(d) = self.doc_mut() {
                d.status = e;
            }
            return;
        }
        if let Some(d) = self.doc_mut() {
            d.jump_to = None;
            let line = p.line.min(d.code.buf.line_count().saturating_sub(1));
            let a = d.code.buf.offset(Pos::new(line, d.code.buf.col_of_char(line, p.col)));
            let b = d.code.buf.offset(Pos::new(line, d.code.buf.col_of_char(line, p.end_col)));
            d.select = Some((a, b.max(a)));
        }
        self.focus_code = true;
    }

    /// F12: go to the definition of the name at the cursor.
    pub fn goto_definition(&mut self) {
        let Some(d) = self.docs.get(self.active) else { return };
        if !self.lang.goto_definition(d.id, &d.code.buf, d.code.caret()) {
            self.docs[self.active].status = "Go to definition works in asm, C and BASIC files".into();
        }
    }

    /// Shift+F12: every reference to the name at the cursor, in a list.
    pub fn find_references(&mut self) {
        let Some(d) = self.docs.get(self.active) else { return };
        let (id, caret) = (d.id, d.code.caret());
        self.lang.flush_all(self.docs.iter().map(|d| (d.id, &d.code.buf)));
        let d = &self.docs[self.active];
        if !self.lang.find_references(id, &d.code.buf, caret) {
            self.docs[self.active].status = "Find references works in asm, C and BASIC files".into();
        }
    }

    /// F2: rename the name at the cursor (a dialog with a preview).
    pub fn rename_symbol(&mut self) {
        let Some(d) = self.docs.get(self.active) else { return };
        if !self.lang.covers(d.id) {
            self.docs[self.active].status = "Rename works in asm, C and BASIC files".into();
            return;
        }
        let caret = d.code.caret();
        let (a, b) = d.code.buf.word_at(caret);
        let old = d.code.buf.slice(a, b);
        if old.is_empty() || !old.chars().all(code::buffer::is_word) {
            self.docs[self.active].status = "Put the cursor on a name to rename it (F2)".into();
            return;
        }
        self.lang_ui.rename = Some(RenameDialog {
            doc: d.id,
            at: a,
            old: old.clone(),
            name: old,
            focus: true,
            seq: None,
            asked: String::new(),
            result: None,
            status: String::new(),
        });
        self.show();
    }

    /// Ctrl+Space (the key registry has it): the completion list.
    pub fn complete_now(&mut self) {
        if let Some(d) = self.docs.get_mut(self.active) {
            d.code.key(Key::Space, Modifiers::CTRL, clock());
            self.focus_code = true;
        }
    }

    /// The service's symbols for Ctrl+Shift+O (asked for when it opens):
    /// globals, functions, types, fields, constants, labels; locals and
    /// parameters left out. None until they come (U7.0's own list then).
    pub(super) fn service_symbols(&self, id: u64, version: u64) -> Option<Vec<nav::Symbol>> {
        let (doc, v, syms) = self.lang_ui.symbols.as_ref()?;
        if *doc != id || *v != version || syms.is_empty() {
            return None;
        }
        let mut out: Vec<nav::Symbol> = syms
            .iter()
            .filter(|s| !matches!(s.kind, zl::SymbolKind::Parameter | zl::SymbolKind::File))
            .filter(|s| !(s.kind == zl::SymbolKind::Variable && s.container.is_some()))
            .map(|s| nav::Symbol {
                name: match (&s.container, s.kind) {
                    (Some(c), zl::SymbolKind::Field | zl::SymbolKind::LocalLabel) if !s.name.contains('.') => format!("{c}.{}", s.name),
                    _ => s.name.clone(),
                },
                kind: symbol_kind(s.kind),
                line: s.location.span.start.line as usize + 1,
            })
            .collect();
        out.sort_by_key(|s| s.line);
        out.dedup_by(|a, b| a.name == b.name && a.line == b.line);
        Some(out)
    }

    /// Ctrl+Shift+O opened: ask the service for the file's symbols.
    pub(super) fn ask_symbols(&mut self) {
        if let Some(d) = self.docs.get(self.active) {
            self.lang.symbols(d.id, &d.code.buf);
        }
    }

    /// The problems of the tab in front, in the status line: "✖ 2 ⚠ 1";
    /// a click goes to the next one after the cursor.
    pub(super) fn problems_chip(&mut self, ui: &mut egui::Ui) {
        let Some(d) = self.docs.get(self.active) else { return };
        if self.demo_provider || !self.lang.covers(d.id) {
            return;
        }
        let diags = self.lang.diagnostics(d.id, d.code.buf.version());
        let (e, w) = self.lang.problems(d.id, d.code.buf.version());
        let text = if e + w == 0 { "✔ no problems".to_string() } else { format!("✖ {e}  ⚠ {w}") };
        let mut tip: Vec<String> = diags.iter().take(12).map(|x| format!("{}: {}", x.line + 1, x.text())).collect();
        if diags.len() > 12 {
            tip.push(format!("… and {} more", diags.len() - 12));
        }
        if e + w > 0 {
            tip.push("Click: the next problem after the cursor".into());
        } else {
            tip.push("The language service checks the file while you type".into());
        }
        let r = ui
            .add(egui::Label::new(RichText::new(text).small().color(problems_color(e, w))).sense(egui::Sense::click()))
            .on_hover_text(tip.join("\n"));
        // U7.3c: errors everywhere: the wrong language, probably.
        if self.lang.flood(d.id, d.code.buf.version()) {
            let only = format!("Only the first {FLOOD_SHOWN} are marked in the text.");
            if d.path.is_none() {
                let hint = format!("Many errors: is this {}? Choose the language", d.lang().name());
                let h = ui
                    .add(egui::Label::new(RichText::new(hint).small().color(theme::WARN)).sense(egui::Sense::click()))
                    .on_hover_text(format!("{only}\nClick: choose the language of this untitled text"));
                if h.clicked() {
                    self.lang_ui.lang_menu = true;
                }
            } else {
                ui.label(RichText::new("Many errors").small().color(theme::WARN)).on_hover_text(only);
            }
        }
        if r.clicked() && !diags.is_empty() {
            let caret = d.code.caret();
            let next = diags.iter().find(|x| x.line > caret.line).unwrap_or(&diags[0]);
            let (line, col) = (next.line, next.col);
            self.push_history();
            let d = &mut self.docs[self.active];
            let l = line.min(d.code.buf.line_count().saturating_sub(1));
            let off = d.code.buf.offset(Pos::new(l, d.code.buf.col_of_char(l, col)));
            d.select = Some((off, off));
            self.focus_code = true;
        }
    }

    /// The toolbar's T-states toggle (also Settings > Studio).
    pub(super) fn lang_toolbar(&mut self, ui: &mut egui::Ui, lang: Lang) {
        if self.demo_provider || lang == Lang::Text {
            return;
        }
        ui.toggle_value(&mut self.lang.settings.tstates, "⏱ T-states").on_hover_text(
            "T-states and bytes of each line in the gutter: asm from the Z80's timing (taken/not taken, * in contended memory), \
             C and BASIC from the last build. Hot lines are coloured (also Settings > Studio)",
        );
        // S6: the bytes column on its own.
        if !self.lang.settings.tstates {
            ui.toggle_value(&mut self.lang.settings.bytes, "▦ Bytes").on_hover_text(
                "The bytes each line came to, in the gutter: asm as assembled, C and BASIC from the last build (a function's \
                 entry and exit on its first line, so its lines add up to its size; hover a function's first line for its total). \
                 The column header has the file's total (also Settings > Studio)",
            );
        }
    }

    /// Shift+F12's list: a row a reference; a click opens it with the name
    /// selected.
    pub(super) fn refs_ui(&mut self, ui: &mut egui::Ui) {
        let Some(list) = &self.lang_ui.refs else { return };
        let mut open = None;
        let mut close = false;
        let root = self.project_dir.clone();
        let rel = |p: &std::path::Path| shown_path(root.as_deref(), p);
        // At most a third of a short pane (the bottom dock): the code stays.
        let most = (ui.available_height() * 0.3).clamp(48.0, 200.0);
        egui::Frame::group(ui.style()).fill(theme::BG_FIELD).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                if ui.small_button("✖").on_hover_text("Close the list").clicked() {
                    close = true;
                }
                ui.add(egui::Label::new(RichText::new(&list.title).strong()).truncate());
            });
            egui::ScrollArea::vertical().id_salt("editor-references").max_height(most).auto_shrink([false, true]).show(ui, |ui| {
                let mut last: Option<&std::path::Path> = None;
                for h in &list.hits {
                    if last != Some(h.path.as_path()) {
                        ui.add(egui::Label::new(RichText::new(rel(&h.path)).strong()).truncate());
                        last = Some(h.path.as_path());
                    }
                    let b = egui::Button::new(RichText::new(format!("{:>5}  {}", h.line, h.text)).monospace().size(12.0))
                        .frame(false)
                        .truncate()
                        .min_size(egui::vec2(ui.available_width(), 0.0));
                    if ui.add(b).on_hover_text("Open at this line").clicked() {
                        open = Some(h.clone());
                    }
                }
            });
        });
        if close {
            self.lang_ui.refs = None;
        }
        if let Some(h) = open {
            self.push_history();
            if let Err(e) = self.open_hit(&h)
                && let Some(d) = self.doc_mut()
            {
                d.status = e;
            }
            self.focus_code = true;
        }
    }

    /// F2's dialog: the new name, the edits it makes in each file (as
    /// replace in files previews them), Rename or the reason it cannot.
    pub(super) fn rename_ui(&mut self, ctx: &egui::Context) {
        let Some(mut r) = self.lang_ui.rename.take() else { return };
        let Some(i) = self.index_of(r.doc) else { return };
        // A new preview for a new name (the service answers in a moment).
        if r.name != r.asked && !r.name.trim().is_empty() && r.name != r.old {
            self.lang.flush_all(self.docs.iter().map(|d| (d.id, &d.code.buf)));
            r.seq = self.lang.rename(r.doc, &self.docs[i].code.buf, r.at, r.name.trim());
            r.asked = r.name.clone();
            r.result = None;
        }
        let (mut apply, mut cancel) = (false, false);
        let root = self.project_dir.clone();
        let rel = |p: &std::path::Path| shown_path(root.as_deref(), p);
        egui::Modal::new(egui::Id::unique("ferrite-editor-rename")).show(ctx, |ui| {
            ui.set_max_width(560.0f32.min(ctx.content_rect().width() - 40.0));
            ui.label(RichText::new(format!("Rename '{}'", r.old)).heading().strong());
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.label("New name:");
                let f = ui.add(egui::TextEdit::singleline(&mut r.name).id(egui::Id::unique("editor-rename-field")).desired_width(220.0));
                if std::mem::take(&mut r.focus) {
                    f.request_focus();
                }
            });
            ui.add_space(4.0);
            let ok = match &r.result {
                _ if r.name == r.old || r.name.trim().is_empty() => {
                    ui.label(RichText::new("Type the new name: every use in the project's files changes (asm, C and BASIC).").weak());
                    false
                }
                None => {
                    ui.label(RichText::new("Finding every use…").weak());
                    false
                }
                Some(Err(e)) => {
                    ui.add(egui::Label::new(RichText::new(format!("✖ Cannot rename: {e}")).color(theme::ERROR)).wrap());
                    false
                }
                Some(Ok(files)) => {
                    let n: usize = files.iter().map(|f| f.changes.len()).sum();
                    ui.label(RichText::new(format!("{n} edit{} in {} file{}:", if n == 1 { "" } else { "s" }, files.len(), if files.len() == 1 { "" } else { "s" })).weak());
                    egui::ScrollArea::vertical().id_salt("editor-rename-preview").max_height(280.0).auto_shrink([false, true]).show(ui, |ui| {
                        for f in files {
                            ui.add(egui::Label::new(RichText::new(format!("{}  ({})", rel(&f.path), f.changes.len())).strong()).truncate());
                            for c in &f.changes {
                                ui.horizontal(|ui| {
                                    ui.add_space(theme::SPACE_L);
                                    ui.add(egui::Label::new(change_job(c)).truncate());
                                });
                            }
                        }
                    });
                    n > 0
                }
            };
            if !r.status.is_empty() {
                ui.add(egui::Label::new(RichText::new(&r.status).color(theme::WARN)).wrap());
            }
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                let enter = ui.input(|i| i.key_pressed(Key::Enter));
                if ui
                    .add_enabled(ok, egui::Button::new(RichText::new("Rename").strong()))
                    .on_hover_text("Make the edits in the files' tabs (unsaved: Save all writes them; Ctrl+Z in a tab takes them back)")
                    .clicked()
                    || (ok && enter)
                {
                    apply = true;
                }
                if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                    cancel = true;
                }
            });
        });
        if apply {
            match self.apply_rename(&r) {
                Ok(()) => return,
                Err(e) => {
                    r.status = e;
                    r.asked.clear();
                }
            }
        }
        if !cancel {
            self.lang_ui.rename = Some(r);
        }
    }

    /// The rename's edits made in the files' tabs (opened as needed),
    /// unsaved, one undo step a tab. Refused when a file changed since the
    /// preview.
    pub(super) fn apply_rename(&mut self, r: &RenameDialog) -> Result<(), String> {
        let Some(Ok(files)) = &r.result else { return Err("No preview yet".into()) };
        let front = self.docs.get(self.active).map(|d| d.id);
        // Every edit still where the preview found it.
        for f in files {
            let text = match self.find_doc(&f.path) {
                Some(i) => self.docs[i].text().to_string(),
                None => std::fs::read_to_string(&f.path).map_err(|e| format!("{}: {e}", f.path.display()))?,
            };
            if f.changes.iter().any(|c| text.get(c.start..c.end) != Some(c.old.as_str())) {
                return Err(format!("{} changed since the preview: it is made again", file_name(&f.path)));
            }
        }
        let (mut n, mut tabs) = (0, 0);
        for f in files {
            let i = match self.find_doc(&f.path) {
                Some(i) => i,
                None => {
                    let t = std::fs::read_to_string(&f.path).map_err(|e| format!("{}: {e}", f.path.display()))?;
                    self.push_doc(Some(f.path.clone()), t.clone(), t, String::new())
                }
            };
            let d = &mut self.docs[i];
            let changes: Vec<(Pos, Pos, String)> =
                f.changes.iter().map(|c| (d.code.buf.pos_at(c.start), d.code.buf.pos_at(c.end), c.new.clone())).collect();
            let keep = d.code.cursors.clone();
            d.code.change(&changes, code::Kind::Other, clock(), Some(keep));
            d.code.history.seal();
            d.find.cache = None;
            n += changes.len();
            tabs += 1;
        }
        if let Some(i) = front.and_then(|id| self.index_of(id)) {
            self.activate(i);
            self.docs[i].status = format!(
                "Renamed '{}' to '{}': {n} edit{} in {tabs} file{} (unsaved: Save all writes them; Ctrl+Z in a tab takes them back)",
                r.old,
                r.name.trim(),
                if n == 1 { "" } else { "s" },
                if tabs == 1 { "" } else { "s" }
            );
        }
        self.focus_code = true;
        Ok(())
    }
}

impl Assembler {
    /// Ctrl+. (U7.4): ask the service for the caret line's quick fixes.
    pub fn quick_fix(&mut self) {
        if let Some(d) = self.docs.get_mut(self.active) {
            d.code.key(Key::Period, Modifiers::COMMAND, clock());
            self.focus_code = true;
        }
    }

    /// Ctrl+Shift+Space (U7.4): signature help at the caret.
    pub fn signature_help(&mut self) {
        if let Some(d) = self.docs.get_mut(self.active) {
            d.code.key(Key::Space, Modifiers::CTRL | Modifiers::SHIFT, clock());
            self.focus_code = true;
        }
    }

    /// The quick fixes' window: the list (Up / Down, a click), the chosen
    /// fix's lines before (struck, red) and after (green), Apply (Enter)
    /// makes it as one undo step; Esc closes.
    pub(super) fn fixes_ui(&mut self, ctx: &egui::Context) {
        let Some(mut m) = self.lang_ui.fixes.take() else { return };
        let Some(i) = self.index_of(m.doc) else { return };
        let (mut apply, mut cancel) = (false, false);
        let (up, down, enter, esc) = ctx.input(|x| (x.key_pressed(Key::ArrowUp), x.key_pressed(Key::ArrowDown), x.key_pressed(Key::Enter), x.key_pressed(Key::Escape)));
        if up {
            m.selected = (m.selected + m.fixes.len() - 1) % m.fixes.len();
        }
        if down {
            m.selected = (m.selected + 1) % m.fixes.len();
        }
        let root = self.project_dir.clone();
        let tab_text = self.docs[i].text().to_string();
        let tab_path = self.docs[i].path.clone();
        egui::Modal::new(egui::Id::unique("ferrite-editor-fixes")).show(ctx, |ui| {
            ui.set_max_width(600.0f32.min(ctx.content_rect().width() - 40.0));
            ui.label(RichText::new(format!("Quick fixes: line {}", m.line + 1)).heading().strong());
            ui.add_space(4.0);
            for (k, f) in m.fixes.iter().enumerate() {
                let t = if f.preferred { format!("★ {}", f.title) } else { format!("   {}", f.title) };
                if ui.selectable_label(k == m.selected, RichText::new(t)).clicked() {
                    m.selected = k;
                }
            }
            ui.separator();
            let f = &m.fixes[m.selected];
            let mut files: Vec<&PathBuf> = f.edits.iter().map(|e| &e.path).collect();
            files.dedup();
            egui::ScrollArea::vertical().id_salt("editor-fix-preview").max_height(260.0).auto_shrink([false, true]).show(ui, |ui| {
                for path in files {
                    let text = if tab_path.as_deref() == Some(path.as_path()) {
                        Some(tab_text.clone())
                    } else {
                        self.find_doc(path).map(|j| self.docs[j].text().to_string()).or_else(|| std::fs::read_to_string(path).ok())
                    };
                    ui.add(egui::Label::new(RichText::new(shown_path(root.as_deref(), path)).strong()).truncate());
                    let es: Vec<&RenameEdit> = f.edits.iter().filter(|e| &e.path == path).collect();
                    match text.as_deref().and_then(|t| fix_diff(t, &es)) {
                        Some((line, old, new)) => {
                            let mono = |s: String| RichText::new(s).monospace();
                            for (k, l) in old.iter().enumerate() {
                                ui.add(egui::Label::new(mono(format!("{:>5} - {l}", line + k + 1)).color(theme::ERROR).strikethrough()).truncate());
                            }
                            for (k, l) in new.iter().enumerate() {
                                ui.add(egui::Label::new(mono(format!("{:>5} + {l}", line + k + 1)).color(theme::OK)).truncate());
                            }
                        }
                        None => {
                            ui.label(RichText::new("The text changed since: ask again (Ctrl+.)").color(theme::WARN));
                        }
                    }
                }
            });
            if !m.status.is_empty() {
                ui.add(egui::Label::new(RichText::new(&m.status).color(theme::WARN)).wrap());
            }
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                if ui.add(egui::Button::new(RichText::new("Apply").strong())).on_hover_text("Make the change (one undo step: Ctrl+Z takes it back)").clicked() || enter {
                    apply = true;
                }
                if ui.button("Cancel").clicked() || esc {
                    cancel = true;
                }
                ui.label(RichText::new("↑ ↓ choose · Enter applies · Esc closes").small().color(theme::TEXT_WEAK));
            });
        });
        if apply {
            match self.apply_fix(&m.fixes[m.selected].clone()) {
                Ok(()) => return,
                Err(e) => m.status = e,
            }
        }
        if !cancel {
            self.lang_ui.fixes = Some(m);
        } else {
            self.focus_code = true;
        }
    }

    /// A quick fix's edits made in the files' tabs (opened as needed),
    /// one undo step a tab; refused when a file changed since.
    pub(super) fn apply_fix(&mut self, f: &Fix) -> Result<(), String> {
        let front = self.docs.get(self.active).map(|d| d.id);
        let files = as_changes(f.edits.clone());
        for fc in &files {
            let text = match self.find_doc(&fc.path) {
                Some(i) => self.docs[i].text().to_string(),
                None => std::fs::read_to_string(&fc.path).map_err(|e| format!("{}: {e}", fc.path.display()))?,
            };
            if fc.changes.iter().any(|c| text.get(c.start..c.end) != Some(c.old.as_str())) {
                return Err(format!("{} changed since: ask again (Ctrl+.)", file_name(&fc.path)));
            }
        }
        for fc in &files {
            let i = match self.find_doc(&fc.path) {
                Some(i) => i,
                None => {
                    let t = std::fs::read_to_string(&fc.path).map_err(|e| format!("{}: {e}", fc.path.display()))?;
                    self.push_doc(Some(fc.path.clone()), t.clone(), t, String::new())
                }
            };
            let d = &mut self.docs[i];
            let changes: Vec<(Pos, Pos, String)> = fc.changes.iter().map(|c| (d.code.buf.pos_at(c.start), d.code.buf.pos_at(c.end), c.new.clone())).collect();
            d.code.history.seal();
            d.code.change(&changes, code::Kind::Other, clock(), None);
            d.code.cursors.collapse();
            d.code.history.seal();
            d.find.cache = None;
        }
        if let Some(i) = front.and_then(|id| self.index_of(id)) {
            self.activate(i);
            self.docs[i].status = format!("Fixed: {} (Ctrl+Z takes it back)", f.title);
        }
        self.focus_code = true;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    //! The Editor with the language service, on copies of the real games:
    //! F12 opens the definition's file at its line (and Alt+Left comes
    //! back), F2's preview then its edits through the tabs (one undo each)
    //! build to the same program, and the pane at 320, 560 and 1200 px
    //! with the popups, the references list and the T-states column.

    use std::path::Path;
    use std::time::{Duration, Instant};

    use super::*;
    use crate::ui::code::lang::tests::game_copy;
    use crate::ui::code::{CodeEvent, CodeProvider, PopupKind};

    fn frame(ctx: &egui::Context, a: &mut Assembler, width: f32, time: &mut f64) -> egui::FullOutput {
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width + 300.0, 760.0))),
            time: Some(*time),
            ..Default::default()
        };
        *time += 1.0 / 60.0;
        let mut out = ctx.run_ui(raw, |ui| {
            let pane = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 760.0));
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(pane).layout(egui::Layout::top_down(egui::Align::Min)));
            child.set_clip_rect(pane);
            let mut actions = Vec::new();
            let mut syms = crate::symbols::Symbols::default();
            a.ui(&mut child, &mut actions, &mut syms, false);
            a.modals(ui.ctx(), &mut false);
        });
        out.textures_delta.clear();
        out
    }

    /// Frames until `f` holds (the worker answers meanwhile).
    fn pump(ctx: &egui::Context, a: &mut Assembler, width: f32, t: &mut f64, what: &str, f: impl Fn(&Assembler) -> bool) -> egui::FullOutput {
        let t0 = Instant::now();
        loop {
            let out = frame(ctx, a, width, t);
            if f(a) {
                return out;
            }
            assert!(t0.elapsed() < Duration::from_secs(120), "timed out: {what}");
            std::thread::sleep(Duration::from_millis(3));
        }
    }

    fn editor(dir: &Path, file: &str) -> (Assembler, egui::Context, f64) {
        let mut a = Assembler::empty();
        a.project_dir = Some(dir.to_path_buf());
        a.open_at(&dir.join(file), 1).unwrap();
        let ctx = egui::Context::default();
        let mut t = 0.0;
        frame(&ctx, &mut a, 900.0, &mut t);
        (a, ctx, t)
    }

    fn caret_at(a: &mut Assembler, needle: &str, delta: usize) -> Pos {
        let d = &mut a.docs[a.active];
        let off = d.text().find(needle).unwrap_or_else(|| panic!("{needle:?}")) + delta;
        let p = d.code.buf.pos_at(off);
        d.code.set_caret(p);
        d.cursor = off;
        p
    }

    /// F12 on a Kit routine called from C opens the Kit's asm file at the
    /// routine; Alt+Left comes back to the call.
    #[test]
    fn f12_opens_the_definition() {
        let dir = game_copy("f12", "kit/demo-c", &[]);
        let (mut a, ctx, mut t) = editor(&dir, "main.c");
        let call = caret_at(&mut a, "kit_spr_set(SHIP", 5);
        a.goto_definition();
        pump(&ctx, &mut a, 900.0, &mut t, "the definition", |a| a.path().is_some_and(|p| p.ends_with("kit/sprites.asm")));
        frame(&ctx, &mut a, 900.0, &mut t);
        let d = &a.docs[a.active];
        let want = d.text().lines().position(|l| l.starts_with("spr_set:")).expect("spr_set:");
        let sel = d.code.cursors.primary();
        assert_eq!((sel.start().line, d.code.buf.slice(sel.start(), sel.end())), (want, "spr_set".to_string()), "the routine's name selected");
        a.nav_back();
        frame(&ctx, &mut a, 900.0, &mut t);
        assert!(a.path().is_some_and(|p| p.ends_with("main.c")));
        assert_eq!(a.docs[a.active].code.caret().line, call.line, "back at the call");
        // Shift+F12: the references, in a list; a row opens its place.
        a.lang_ui.refs = None;
        a.find_references();
        pump(&ctx, &mut a, 900.0, &mut t, "the references", |a| a.lang_ui.refs.is_some());
        let refs = a.lang_ui.refs.as_ref().unwrap();
        assert!(refs.title.starts_with("References to 'kit_spr_set'"), "{}", refs.title);
        assert!(refs.hits.iter().any(|h| h.path.ends_with("main.c")) && refs.hits.iter().any(|h| h.path.ends_with("kit/sprites.asm")), "{:?}", refs.hits);
        let h = refs.hits.iter().find(|h| h.path.ends_with("main.c")).unwrap();
        assert_eq!(&h.text[h.start..h.end], "kit_spr_set", "{h:?}");
        let _ = std::fs::remove_dir_all(dir.parent().unwrap().parent().unwrap_or(&dir));
    }

    /// U7.4 (3): Ctrl+. on a misspelt call: the fixes' window with the
    /// closest name first and its diff (the line struck, the fixed line);
    /// Apply makes it, one Ctrl+Z takes it back. The missing kit.h too.
    #[test]
    fn quick_fix_preview_apply_undo() {
        let dir = game_copy("qfix", "kit/demo-c", &[]);
        let (mut a, ctx, mut t) = editor(&dir, "main.c");
        let orig = a.docs[a.active].text().to_string();
        caret_at(&mut a, "move_ship(k);", 8);
        a.docs[a.active].code.backspace(false, clock());
        let bad = a.docs[a.active].text().to_string();
        let v = a.docs[a.active].code.buf.version();
        pump(&ctx, &mut a, 900.0, &mut t, "the check", |a| a.lang.checked(a.docs[a.active].id, v));
        a.quick_fix();
        pump(&ctx, &mut a, 900.0, &mut t, "the fixes", |a| a.lang_ui.fixes.is_some());
        let m = a.lang_ui.fixes.as_ref().unwrap();
        assert!(m.fixes[m.selected].title.starts_with("Did you mean move_ship?"), "{:?}", m.fixes);
        // The preview: the line before (struck) and after.
        let out = frame(&ctx, &mut a, 900.0, &mut t);
        let shown: Vec<String> = texts(&out).into_iter().map(|x| x.0).collect();
        assert!(shown.iter().any(|x| x.contains(" - ") && x.contains("move_shp(k);")), "{shown:?}");
        assert!(shown.iter().any(|x| x.contains(" + ") && x.contains("move_ship(k);")), "{shown:?}");
        let _ = out;
        let f = a.lang_ui.fixes.take().unwrap();
        a.apply_fix(&f.fixes[f.selected]).unwrap();
        assert_eq!(a.docs[a.active].text(), orig);
        assert!(a.docs[a.active].code.undo());
        assert_eq!(a.docs[a.active].text(), bad, "one undo step");
        // kit.h left out: the fix adds the include.
        let no_kit = orig.replacen("#include \"kit.h\"\n", "", 1);
        a.docs[a.active].code.set_text(&no_kit, clock());
        let v = a.docs[a.active].code.buf.version();
        pump(&ctx, &mut a, 900.0, &mut t, "the check", |a| a.lang.checked(a.docs[a.active].id, v));
        let line = a.lang.diagnostics(a.docs[a.active].id, v).into_iter().find(|d| d.message.contains("add #include")).expect("the hint").line;
        a.docs[a.active].code.set_caret(Pos::new(line, 0));
        a.quick_fix();
        pump(&ctx, &mut a, 900.0, &mut t, "the include fix", |a| a.lang_ui.fixes.is_some());
        let f = a.lang_ui.fixes.take().unwrap();
        let fix = f.fixes.iter().find(|x| x.title == "Add #include \"kit.h\"").unwrap_or_else(|| panic!("{:?}", f.fixes));
        a.apply_fix(fix).unwrap();
        assert!(a.docs[a.active].text().contains("#include \"kit.h\""));
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    /// F2: the preview (U7.1's replace-across-files rows), a refused name
    /// with its reason, then Rename through the tab (one undo step); saved,
    /// the project builds to the same program.
    #[test]
    fn rename_preview_apply_and_build_is_identical() {
        let dir = game_copy("rename", "kit/demo-c", &[]);
        let before = crate::project::Project::open(&dir).unwrap().build().unwrap_or_else(|e| panic!("{}", e.message));
        let (mut a, ctx, mut t) = editor(&dir, "main.c");
        let original = a.text().to_string();
        caret_at(&mut a, "random_dir();", 2);
        a.rename_symbol();
        assert_eq!(a.lang_ui.rename.as_ref().map(|r| r.old.as_str()), Some("random_dir"));
        assert!(a.modal_open());
        // A name in use: refused, with the reason.
        a.lang_ui.rename.as_mut().unwrap().name = "move_balls".into();
        pump(&ctx, &mut a, 900.0, &mut t, "the refusal", |a| a.lang_ui.rename.as_ref().is_some_and(|r| r.result.is_some()));
        let e = a.lang_ui.rename.as_ref().unwrap().result.clone().unwrap().unwrap_err();
        assert!(e.contains("already defined"), "{e}");
        // A new name: the preview.
        a.lang_ui.rename.as_mut().unwrap().name = "pick_dir".into();
        pump(&ctx, &mut a, 900.0, &mut t, "the preview", |a| a.lang_ui.rename.as_ref().is_some_and(|r| r.result.is_some()));
        let files = a.lang_ui.rename.as_ref().unwrap().result.clone().unwrap().unwrap();
        assert_eq!(files.len(), 1, "{files:?}");
        assert_eq!(files[0].changes.len(), 3, "{files:?}");
        assert!(files[0].changes.iter().all(|c| c.old == "random_dir" && c.new == "pick_dir" && c.text.contains("random_dir")));
        let r = a.lang_ui.rename.take().unwrap();
        a.apply_rename(&r).unwrap();
        let text = a.text().to_string();
        assert!(text.contains("pick_dir();") && !text.contains("random_dir"), "renamed");
        assert!(a.docs[a.active].status.starts_with("Renamed 'random_dir' to 'pick_dir': 3 edits in 1 file"), "{}", a.docs[a.active].status);
        // One undo step takes the whole rename back.
        assert!(a.docs[a.active].code.undo());
        assert_eq!(a.text(), original);
        assert!(a.docs[a.active].code.redo());
        assert_eq!(a.save_all(), 1);
        let after = crate::project::Project::open(&dir).unwrap().build().unwrap_or_else(|e| panic!("{}", e.message));
        assert_eq!(before.image.chunks, after.image.chunks, "the same program");
        let names = |b: &crate::project::Built| {
            let mut v: Vec<(String, u16)> = b.image.symbols.iter().map(|(n, a)| (n.replace("random_dir", "pick_dir"), *a)).collect();
            v.sort();
            v
        };
        assert_eq!(names(&before), names(&after), "the same symbols, modulo the name");
        let _ = std::fs::remove_dir_all(dir.parent().unwrap().parent().unwrap_or(&dir));
    }

    fn texts(out: &egui::FullOutput) -> Vec<(String, egui::Rect)> {
        fn walk(shape: &egui::Shape, clip: egui::Rect, out: &mut Vec<(String, egui::Rect)>) {
            match shape {
                egui::Shape::Text(t) => {
                    let text = t.galley.text().trim().to_string();
                    for r in t.galley.rows.iter().filter(|r| !r.row.glyphs.is_empty()) {
                        let shown = r.rect_without_leading_space().translate(t.pos.to_vec2()).intersect(clip);
                        if shown.is_positive() && t.opacity_factor > 0.05 && !text.is_empty() {
                            out.push((text.clone(), shown));
                        }
                    }
                }
                egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, clip, out)),
                _ => {}
            }
        }
        let mut v = Vec::new();
        for s in &out.shapes {
            walk(&s.shape, s.clip_rect, &mut v);
        }
        v
    }

    /// No text past the pane, no two overlapping (the code's own lines left
    /// out; the popup floats over the text: its texts are checked among
    /// themselves and against the pane).
    fn check(a: &Assembler, ctx: &egui::Context, out: &egui::FullOutput, width: f32, state: &str) -> Vec<String> {
        let code: Vec<&str> = a.docs.iter().flat_map(|d| d.text().lines()).map(str::trim).collect();
        let popup = ctx.memory(|m| m.area_rect(a.docs[a.active].edit_id().with("code-popup")));
        let mut bad = Vec::new();
        let all: Vec<(String, egui::Rect)> = texts(out).into_iter().filter(|(s, _)| !code.contains(&s.as_str())).collect();
        // The popup's own texts: its items, its hint, its hover text.
        let mut own: Vec<String> = vec!["Enter or Tab inserts · Esc closes".into()];
        if let Some(p) = &a.docs[a.active].code.popup {
            own.extend(p.items.iter().map(|i| format!("{:<8} {}", i.label, i.detail).trim().to_string()));
            own.push(p.text.trim().to_string());
        }
        // (By content: the text under the popup is in its rect too.)
        let in_popup = |s: &str, _: &egui::Rect| own.iter().any(|o| o == s);
        if let Some(p) = popup
            && a.docs[a.active].code.popup.is_some()
            && (p.left() < -0.5 || p.right() > width + 0.5)
        {
            bad.push(format!("{state} @ {width}: the popup ({:.0}..{:.0}) is past the pane", p.left(), p.right()));
        }
        for (s, r) in &all {
            if r.left() < -0.5 || r.right() > width + 0.5 {
                bad.push(format!("{state} @ {width}: \"{s}\" past the pane ({:.0}..{:.0})", r.left(), r.right()));
            }
        }
        for i in 0..all.len() {
            for j in i + 1..all.len() {
                let (a, b) = (all[i].1.shrink(1.5), all[j].1.shrink(1.5));
                if in_popup(&all[i].0, &all[i].1) != in_popup(&all[j].0, &all[j].1) {
                    continue;
                }
                if a.is_positive() && b.is_positive() && a.intersects(b) {
                    bad.push(format!("{state} @ {width}: \"{}\" overlaps \"{}\"", all[i].0, all[j].0));
                }
            }
        }
        bad
    }

    /// The pane at 320, 560 and 1200 px with the T-states column (after a
    /// build: C lines), the completion list, a hover and the references
    /// list: nothing overlaps or leaves the pane.
    #[test]
    fn pane_with_popups_and_the_column() {
        let dir = game_copy("pane", "kit/demo-c", &[]);
        let (mut a, ctx, mut t) = editor(&dir, "main.c");
        a.lang.settings.tstates = true;
        a.lang.build(&dir);
        let id = a.docs[a.active].id;
        let line = a.text().lines().position(|l| l.contains("kit_spr_set(SHIP")).unwrap();
        pump(&ctx, &mut a, 900.0, &mut t, "the build's line costs", |a| a.lang.cost(id, line).is_some());
        assert!(a.lang.gutter_columns(id).len() == 2);
        caret_at(&mut a, "kit_spr_set(SHIP", 5);
        a.find_references();
        pump(&ctx, &mut a, 900.0, &mut t, "the references", |a| a.lang_ui.refs.is_some());
        let mut bad = Vec::new();
        for width in [320.0, 560.0, 1200.0] {
            // The completion list after "s->".
            let p = caret_at(&mut a, "s->x = x;", 3);
            a.docs[a.active].code.reveal(true);
            a.complete_now();
            let out = pump(&ctx, &mut a, width, &mut t, "the completion list", |a| {
                a.docs[a.active].code.popup.as_ref().is_some_and(|p| p.kind == PopupKind::Completion)
            });
            let out2 = frame(&ctx, &mut a, width, &mut t);
            bad.extend(check(&a, &ctx, &out, width, "completion"));
            bad.extend(check(&a, &ctx, &out2, width, "completion"));
            a.docs[a.active].code.popup = None;
            // A hover on the Kit call.
            let q = caret_at(&mut a, "kit_spr_set(SHIP", 5);
            let d = &a.docs[a.active];
            a.lang.event(d.id, &d.code.buf, &CodeEvent::Hovered(q));
            let out = pump(&ctx, &mut a, width, &mut t, "the hover", |a| a.docs[a.active].code.popup.as_ref().is_some_and(|p| p.kind == PopupKind::Hover));
            let out2 = frame(&ctx, &mut a, width, &mut t);
            bad.extend(check(&a, &ctx, &out, width, "hover"));
            bad.extend(check(&a, &ctx, &out2, width, "hover"));
            a.docs[a.active].code.popup = None;
            let _ = p;
        }
        assert!(bad.is_empty(), "{}", bad.join("\n"));
        let _ = std::fs::remove_dir_all(dir.parent().unwrap().parent().unwrap_or(&dir));
    }

    /// S6: the bytes column alone (no T-states), C after a build: each
    /// line's bytes over every function, each function's size on its
    /// first line, all as the build has them (`zxc::memmap`), so the
    /// lines of a function add up to its size.
    #[test]
    fn bytes_column_adds_up_to_the_functions() {
        let dir = game_copy("s6bytes", "kit/demo-c", &[]);
        let (mut a, ctx, mut t) = editor(&dir, "main.c");
        a.lang.settings.bytes = true;
        a.lang.build(&dir);
        let id = a.docs[a.active].id;
        pump(&ctx, &mut a, 900.0, &mut t, "the build's bytes", |a| a.lang.bytes_of(id).is_some_and(|(_, f)| !f.is_empty()));
        let cols = a.lang.gutter_columns(id);
        assert_eq!(cols.len(), 1, "{cols:?}");
        assert!(cols[0].name.starts_with("Bytes (this file: "), "{}", cols[0].name);
        let built = crate::project::Project::open(&dir).unwrap().build().unwrap_or_else(|e| panic!("{}", e.message));
        let (lines, fns) = zxc::memmap::source_bytes(&built.project.build);
        let mine: Vec<&zxc::memmap::FunctionBytes> = fns.iter().filter(|f| f.file == "main.c").collect();
        // (The demo's static functions are inlined into main.)
        assert!(!mine.is_empty() && mine.iter().any(|f| f.name == "main"), "{mine:?}");
        for f in &mine {
            let by_owner: u32 = lines.iter().filter(|l| l.function == f.name).map(|l| l.bytes).sum();
            assert_eq!(by_owner, f.bytes, "{}", f.name);
            let d = &a.docs[a.active];
            let cell = a.lang.gutter_cell(id, &d.code.buf, 0, f.line as usize - 1).unwrap_or_else(|| panic!("{}: no cell", f.name));
            let tip = cell.tooltip.unwrap();
            assert!(tip.contains(&format!("function {}: {} bytes", f.name, f.bytes)), "{tip}");
        }
        let mut total = 0;
        for l in lines.iter().filter(|l| l.file == "main.c") {
            let want: u32 = lines.iter().filter(|x| x.file == l.file && x.line == l.line).map(|x| x.bytes).sum();
            let d = &a.docs[a.active];
            let cell = a.lang.gutter_cell(id, &d.code.buf, 0, l.line as usize - 1).unwrap();
            assert_eq!(cell.text, want.to_string(), "main.c:{}", l.line);
            total += l.bytes;
        }
        assert!(cols[0].name.contains(&format!("this file: {total} bytes")), "{}", cols[0].name);
        // With the T-states column too: the bytes are its second column.
        a.lang.settings.tstates = true;
        assert_eq!(a.lang.gutter_columns(id).len(), 2);
        let f = mine[0];
        let d = &a.docs[a.active];
        let cell = a.lang.gutter_cell(id, &d.code.buf, 1, f.line as usize - 1).unwrap();
        assert!(cell.tooltip.unwrap().contains(&format!("function {}: {} bytes", f.name, f.bytes)));
        // Drawn at 320 and 900 px.
        for w in [320.0, 900.0] {
            let out = frame(&ctx, &mut a, w, &mut t);
            assert!(!out.shapes.is_empty());
        }
        remove_copy(&dir);
    }

    /// S6: the right-click menu's "What would moving this to a bank
    /// save?" gives the studio the word clicked and its line.
    #[test]
    fn move_menu_asks_the_memory_budget() {
        let dir = game_copy("s6menu", "kit/demo-c", &[]);
        let (mut a, ctx, mut t) = editor(&dir, "main.c");
        let p = caret_at(&mut a, "move_balls(void)", 3);
        assert!(a.docs[a.active].code.menu_extra.iter().any(|m| m == crate::ui::assembler::MOVE_ITEM));
        a.docs[a.active].code.menu_chosen = Some((crate::ui::assembler::MOVE_ITEM.into(), p));
        frame(&ctx, &mut a, 900.0, &mut t);
        assert_eq!(a.want_move, Some((Some(dir.join("main.c")), "move_balls".to_string(), p.line)));
        remove_copy(&dir);
    }

    /// Remove a `game_copy` (its own folder in the temp dir, only).
    fn remove_copy(dir: &Path) {
        if let Some(root) = dir.ancestors().find(|a| a.file_name().is_some_and(|n| n.to_string_lossy().starts_with("ferrite-u73b-s6"))) {
            let _ = std::fs::remove_dir_all(root);
        }
    }
}
