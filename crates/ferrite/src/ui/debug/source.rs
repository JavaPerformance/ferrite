//! The Source tab (compilers milestone M5): compiled C and BASIC (and asm)
//! debugged by source line. The file with a breakpoint gutter (click), the
//! current line, a heat map of the source profile; a mixed view of the
//! current function (lines and the Z80 code they became, inlined routines
//! at their call sites); the call stack with arguments, typed locals and
//! watches (expandable), the value under the mouse; breakpoints with
//! conditions in the source language, data breakpoints on variables; the
//! profiler by function and line. Everything is browsed from the published
//! snapshot through `zxdb` (pure), so it never stops the machine; commands
//! go to the engine on the emulation thread.

use crate::ui::keys::{Command as Key, with_key};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use egui::{Color32, RichText, Sense};

use super::super::Action;
use crate::emu::{DebugCmd, DebugSnapshot, SourceCmd, SourceStatus, Status};
use zxc_debug::DebugInfo;
use zxdb::{Access, Engine, Shown, StepKind, StopKind};

// "Who last wrote this?" on variables (S4).
mod travel;

const CUR: Color32 = Color32::from_rgb(255, 225, 110);
const BP: Color32 = Color32::from_rgb(255, 110, 100);
const DIM: Color32 = Color32::from_rgb(140, 140, 140);
const NAME: Color32 = Color32::from_rgb(130, 200, 255);

#[derive(Default)]
pub struct SourceView {
    pub test_context: Option<(Arc<DebugInfo>, String, Vec<String>)>,
    /// Inspection only (the emulation thread's engine runs the machine).
    engine: Engine,
    info: Option<Arc<DebugInfo>>,
    file: Option<String>,
    files: HashMap<String, Vec<String>>,
    dir: Option<PathBuf>,
    /// The line clicked (run to cursor).
    cursor: Option<u32>,
    /// Stay on the file shown (don't follow the stops).
    stay: bool,
    /// The stop last followed (its instruction count).
    followed: Option<u64>,
    mixed: bool,
    /// The stop the mixed view last scrolled to.
    mixed_at: Option<u64>,
    frame: usize,
    watches: Vec<String>,
    watch_new: String,
    cond_edit: Option<(u32, String)>,
    data_new: String,
    bp_new: String,
    bp_cond_new: String,
    /// The line the view last scrolled to.
    scrolled: Option<(String, u32)>,
}

fn regs(d: &DebugSnapshot) -> zxc_debug::Regs {
    let c = &d.cpu;
    zxc_debug::Regs { af: c.af, bc: c.bc, de: c.de, hl: c.hl, ix: c.ix, iy: c.iy, sp: c.sp, pc: c.pc }
}

/// A source of the build: in the project, or a generated include
/// (`build/include`: `asm.bas`, `asm.h`).
fn read_source(dir: &std::path::Path, file: &str) -> Option<String> {
    std::fs::read_to_string(dir.join(file))
        .ok()
        .or_else(|| std::fs::read_to_string(dir.join("build").join("include").join(file)).ok())
}

fn hits(n: u32) -> String {
    if n == 1 { "1 hit".into() } else { format!("{n} hits") }
}

fn value_text(s: &Shown) -> (String, Color32) {
    match &s.value {
        Ok(v) => (v.clone(), Color32::LIGHT_GRAY),
        Err(e) => (format!("<{e}>"), DIM),
    }
}

fn source_setup(ui: &mut egui::Ui, have_project: bool, actions: &mut Vec<Action>) {
    ui.strong("Source debugging");
    if have_project {
        ui.label("Build and run the project to step through its assembly, C or BASIC source.");
        if ui.button("Build output").clicked() {
            actions.push(Action::ShowTab(crate::config::TabId::Output));
        }
    } else {
        ui.label("Open or create a game project, then build and run it to debug by source line.");
        ui.horizontal_wrapped(|ui| {
            if ui.button("Open project…").clicked() {
                actions.push(Action::ProjectOpen);
            }
            if ui.button("Project tab").clicked() {
                actions.push(Action::ShowTab(crate::config::TabId::Project));
            }
        });
    }
}

impl SourceView {
    /// The mixed view (source lines with their Z80 code) on or off.
    pub fn set_mixed(&mut self, on: bool) {
        self.mixed = on;
    }

    /// Watch an expression (the Watch list).
    pub fn add_watch(&mut self, expr: &str) {
        self.watches.push(expr.to_string());
    }

    /// Show a file and line (from the editor, a stack frame, a profile row).
    pub fn show_line(&mut self, file: &str, line: u32) {
        self.file = Some(file.to_string());
        self.cursor = Some(line);
        self.scrolled = None;
    }

    fn sync(&mut self, s: &SourceStatus, dir: Option<PathBuf>) {
        let same = match (&self.info, &s.info) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if !same || self.dir != dir {
            self.info = s.info.clone();
            self.engine.set_debug_info(s.info.clone());
            self.files.clear();
            self.dir = dir;
            if self.file.as_ref().is_none_or(|f| s.info.as_ref().is_some_and(|d| d.file_id(f).is_none())) {
                // Where it stopped, else the main program's file (with
                // `main`), else the first source.
                let at = s.stop.as_ref().and_then(|x| x.at.as_ref()).map(|l| l.file.clone());
                self.file = at.or_else(|| {
                    let d = s.info.as_ref()?;
                    d.function("main")
                        .and_then(|f| d.files.get(f.file as usize))
                        .or(d.files.iter().find(|f| f.lang != zxc_debug::Lang::Asm))
                        .map(|f| f.path.clone())
                });
            }
        }
    }

    fn lines(&mut self, file: &str) -> &[String] {
        if !self.files.contains_key(file) {
            let text = self.dir.as_ref().and_then(|d| read_source(d, file));
            let lines = match text {
                Some(t) => t.lines().map(str::to_string).collect(),
                None => vec![format!("({file}: not found next to the project)")],
            };
            self.files.insert(file.to_string(), lines);
        }
        &self.files[file]
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, st: &Status, actions: &mut Vec<Action>, dir: Option<PathBuf>) {
        let have_project = dir.is_some();
        let Some(s) = st.source.clone() else {
            source_setup(ui, have_project, actions);
            return;
        };
        self.sync(&s, dir);
        let Some(info) = self.info.clone() else {
            if let Some(e) = &s.error {
                ui.colored_label(BP, e);
            }
            source_setup(ui, have_project, actions);
            return;
        };
        let stopped = st.debug_stopped || st.paused;
        if let Some((map, name, failures)) = &self.test_context
            && Arc::ptr_eq(map, &info)
        {
            ui.strong(format!("Recorded test · {name}"));
            for failure in failures { ui.colored_label(BP, failure); }
        }
        self.toolbar(ui, st, &s, stopped, actions);
        if let Some(e) = &s.error {
            ui.colored_label(BP, e);
        }
        let d = st.debug.as_ref();
        let pc = d.map(|d| d.cpu.pc);
        // A new stop: show its file and line (once: other files can be
        // browsed while stopped).
        if stopped
            && !self.stay
            && let Some(d) = d
            && self.followed != Some(d.instructions)
        {
            self.followed = Some(d.instructions);
            if let Some(loc) = pc.and_then(|pc| self.engine.location(pc)) {
                self.file = Some(loc.file.clone());
                self.cursor = None;
                self.scrolled = None;
            }
        }
        let avail = ui.available_size();
        ui.horizontal_top(|ui| {
            let left = (avail.x * 0.58).max(300.0);
            ui.allocate_ui_with_layout(egui::vec2(left, avail.y), egui::Layout::top_down(egui::Align::Min), |ui| {
                if self.mixed {
                    self.mixed_ui(ui, &info, d);
                } else {
                    self.source_ui(ui, &s, d, stopped, actions);
                }
            });
            ui.separator();
            ui.vertical(|ui| {
                egui::ScrollArea::vertical().id_salt("src-side").auto_shrink([false, false]).show(ui, |ui| {
                    if let Some(d) = d.filter(|_| stopped) {
                        self.stack_ui(ui, d);
                        self.vars_ui(ui, d);
                        self.who_wrote_requests(d, actions, ui.ctx());
                    } else {
                        ui.label(
                            RichText::new(
                                "Running: stop (a breakpoint, Pause, a step) to see the call stack and variables.",
                            )
                            .color(DIM),
                        );
                    }
                    self.breakpoints_ui(ui, &s, actions);
                    self.profile_ui(ui, &s, actions);
                });
            });
        });
    }

    fn toolbar(&mut self, ui: &mut egui::Ui, st: &Status, s: &SourceStatus, stopped: bool, actions: &mut Vec<Action>) {
        ui.horizontal_wrapped(|ui| {
            if stopped {
                if ui.button("▶ Continue").on_hover_text(with_key("Run until a breakpoint", Key::Continue)).clicked() {
                    actions.push(Action::Debug(DebugCmd::Run));
                }
            } else if ui.button("⏸ Pause").on_hover_text(with_key("Stop the machine", Key::Break)).clicked() {
                actions.push(Action::Debug(DebugCmd::Break));
            }
            ui.add_enabled_ui(stopped, |ui| {
                for (label, tip, kind, key) in [
                    ("Step into", "The next source line, entering functions", StepKind::Into, Key::StepInto),
                    ("Step over", "The next line of this function (calls run through)", StepKind::Over, Key::StepOver),
                    ("Step out", "Return to the caller", StepKind::Out, Key::StepOut),
                ] {
                    if ui.button(label).on_hover_text(with_key(tip, key)).clicked() {
                        actions.push(Action::Source(SourceCmd::Step(kind)));
                    }
                }
                if ui
                    .button("Step back")
                    .on_hover_text(with_key("Back to the previous line (the debugger's history: about 3 seconds)", Key::StepBack))
                    .clicked()
                {
                    actions.push(Action::Source(SourceCmd::StepBack));
                }
                if let (Some(f), Some(l)) = (self.file.clone(), self.cursor)
                    && ui.button(format!("Run to line {l}")).clicked()
                {
                    actions.push(Action::Source(SourceCmd::RunToLine { file: f, line: l }));
                }
            });
            ui.separator();
            let mut follow = !self.stay;
            if ui.checkbox(&mut follow, "Follow").on_hover_text("Show the current line's file at each stop").changed() {
                self.stay = !follow;
            }
            ui.checkbox(&mut self.mixed, "Mixed").on_hover_text("Source lines with the Z80 code they became");
            let mut prof = s.profiling;
            if ui
                .checkbox(&mut prof, "Profile")
                .on_hover_text("Exact T-states per line and function (the heat map)")
                .changed()
            {
                actions.push(Action::Source(SourceCmd::Profile(prof)));
            }
            if s.profiling
                && ui
                    .small_button("Save for compiler")
                    .on_hover_text(
                        "Write this profile for profile-guided optimisation: release builds inline the hot calls \
                         first ([compile] profile in ferrite-game.toml; default profile.zxcprof)",
                    )
                    .clicked()
            {
                actions.push(Action::Source(SourceCmd::SaveCompilerProfile(Default::default())));
            }
        });
        // Where and why.
        let status = match (&s.stop, stopped) {
            (Some(stop), true) => {
                let why = match &stop.kind {
                    StopKind::Breakpoint { id } => {
                        let b = s.breakpoints.iter().find(|b| b.id == *id);
                        format!(
                            "Breakpoint{}",
                            b.and_then(|b| b.condition.clone()).map(|c| format!(" ({c})")).unwrap_or_default()
                        )
                    }
                    StopKind::Data { id, .. } => {
                        let b = s.data.iter().find(|b| b.id == *id);
                        format!("{} changed", b.map_or("A watched variable", |b| b.expr.as_str()))
                    }
                    StopKind::Step => "Step".into(),
                    StopKind::Other(r) => crate::emu::describe_stop(r),
                };
                match &stop.at {
                    Some(at) => format!(
                        "{why}: {}:{}{}",
                        at.file,
                        at.line,
                        at.function.as_ref().map(|f| format!(" in {f}")).unwrap_or_default()
                    ),
                    None => format!("{why} at ${:04X} (no source line)", stop.pc),
                }
            }
            (_, true) => "Stopped".into(),
            _ if s.stepping => "Stepping…".into(),
            _ => "Running".into(),
        };
        ui.label(RichText::new(status).strong().color(if stopped { CUR } else { DIM }));
        let _ = st;
    }

    fn source_ui(
        &mut self,
        ui: &mut egui::Ui,
        s: &SourceStatus,
        d: Option<&DebugSnapshot>,
        stopped: bool,
        actions: &mut Vec<Action>,
    ) {
        let Some(info) = self.info.clone() else { return };
        let mut file = self.file.clone().unwrap_or_default();
        egui::ComboBox::from_id_salt("src-file").selected_text(file.clone()).show_ui(ui, |ui| {
            for f in info.files.iter() {
                ui.selectable_value(&mut file, f.path.clone(), &f.path);
            }
        });
        if Some(&file) != self.file.as_ref() {
            self.file = Some(file.clone());
            self.scrolled = None;
        }
        let cur = d
            .filter(|_| stopped)
            .and_then(|d| self.engine.location(d.cpu.pc))
            .filter(|l| l.file == file)
            .map(|l| l.line);
        let lines = self.lines(&file).to_vec();
        let profile = s.profile.clone();
        let heat: HashMap<u32, (f64, u64, u64)> = profile
            .as_ref()
            .map(|p| {
                // A log scale: the idle loop (HALT) would wash out the rest.
                let max = (p.lines.first().map_or(1, |l| l.t.max(1)) as f64).ln_1p();
                let n = p.frames.max(1) as u64;
                p.lines
                    .iter()
                    .filter(|l| l.file == file)
                    .map(|l| (l.line, ((l.t as f64).ln_1p() / max, l.t / n, l.count / n)))
                    .collect()
            })
            .unwrap_or_default();
        let has_code = |l: u32| !info.breakpoints(&file, l).is_empty();
        let row_h = ui.text_style_height(&egui::TextStyle::Monospace) + 2.0;
        let scroll_to = cur.or(self.cursor).filter(|l| self.scrolled.as_ref() != Some(&(file.clone(), *l)));
        egui::ScrollArea::both().id_salt("src-lines").auto_shrink([false, false]).show(ui, |ui| {
            for (i, text) in lines.iter().enumerate() {
                let n = i as u32 + 1;
                let bp = s.breakpoints.iter().find(|b| b.file == file && b.line == n);
                let resp = ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    // Gutter: the breakpoint dot (click toggles).
                    let (r, g) = ui.allocate_exact_size(egui::vec2(14.0, row_h), Sense::click());
                    let c = r.center();
                    match bp {
                        Some(b) if b.enabled => {
                            ui.painter().circle_filled(
                                c,
                                5.0,
                                if b.condition.is_some() { Color32::from_rgb(255, 160, 60) } else { BP },
                            );
                        }
                        Some(_) => {
                            ui.painter().circle_stroke(c, 5.0, egui::Stroke::new(1.0, BP));
                        }
                        None if g.hovered() && has_code(n) => {
                            ui.painter().circle_stroke(c, 5.0, egui::Stroke::new(1.0, DIM));
                        }
                        None => {}
                    }
                    if g.clicked() {
                        actions.push(Action::Source(SourceCmd::Toggle { file: file.clone(), line: n }));
                    }
                    let g = g.on_hover_text(match bp {
                        Some(b) => format!(
                            "Breakpoint{}{}: click to remove",
                            b.condition.as_ref().map(|c| format!(" if {c}")).unwrap_or_default(),
                            if b.hits > 0 { format!(", hit {} times", b.hits) } else { String::new() }
                        ),
                        None => "Click: breakpoint".into(),
                    });
                    let _ = g;
                    // The current line's arrow.
                    let arrow = if cur == Some(n) { "▶" } else { " " };
                    ui.label(RichText::new(format!("{arrow}{n:>5}")).monospace().color(if cur == Some(n) {
                        CUR
                    } else {
                        DIM
                    }));
                    // Profile: T-states and executions per frame.
                    if !heat.is_empty() {
                        let t = heat
                            .get(&n)
                            .map(|h| {
                                format!("{:>6} T {:<5}", h.1, if h.2 > 0 { format!("x{}", h.2) } else { String::new() })
                            })
                            .unwrap_or_else(|| " ".repeat(14));
                        ui.label(RichText::new(t).monospace().small().color(DIM));
                    }
                    let mut rt = RichText::new(if text.is_empty() { " " } else { text.as_str() }).monospace();
                    if cur == Some(n) {
                        rt = rt.background_color(Color32::from_rgba_unmultiplied(255, 225, 110, 40));
                    } else if let Some(h) = heat.get(&n) {
                        let a = (h.0 * 120.0) as u8;
                        rt = rt.background_color(Color32::from_rgba_unmultiplied(230, 90, 40, a));
                    } else if self.cursor == Some(n) {
                        rt = rt.background_color(Color32::from_gray(60));
                    }
                    let lr = ui.add(egui::Label::new(rt).sense(Sense::click()));
                    if lr.clicked() {
                        self.cursor = Some(n);
                    }
                    // The value under the mouse (stopped).
                    if let (Some(d), true) = (d, stopped)
                        && let Some(p) = lr.hover_pos()
                    {
                        let w = ui.fonts_mut(|f| f.glyph_width(&egui::TextStyle::Monospace.resolve(ui.style()), 'x'));
                        let col = ((p.x - lr.rect.min.x) / w.max(1.0)) as usize;
                        let regs = regs(d);
                        let mem = |a: u16| d.mem[a as usize];
                        if let Some(v) = self.engine.hover(text, col, &regs, &mem, self.frame) {
                            let (t, _) = value_text(&v);
                            crate::ui::travel::hovered_var(&lr, &v.name);
                            lr.clone().on_hover_text(format!("{} = {t}  ({})", v.name, v.type_name));
                        }
                    }
                    crate::ui::travel::line_menu(&lr);
                });
                if scroll_to == Some(n) {
                    resp.response.scroll_to_me(Some(egui::Align::Center));
                    self.scrolled = Some((file.clone(), n));
                }
            }
        });
    }

    fn mixed_ui(&mut self, ui: &mut egui::Ui, info: &DebugInfo, d: Option<&DebugSnapshot>) {
        let Some(d) = d else {
            ui.label(RichText::new("Waiting for the machine…").color(DIM));
            return;
        };
        let mem = |a: u16| d.mem[a as usize];
        // The current function, or the cursor line's.
        let at = match (self.file.clone(), self.cursor) {
            (Some(f), Some(l)) if self.engine.location(d.cpu.pc).is_none_or(|x| x.file != f || x.line != l) => {
                info.breakpoints(&f, l).first().map_or(d.cpu.pc, |a| a.addr)
            }
            _ => d.cpu.pc,
        };
        let files = &mut self.files;
        let dir = self.dir.clone();
        let src = |p: &str| {
            if !files.contains_key(p) {
                return dir.as_ref().and_then(|d| read_source(d, p));
            }
            Some(files[p].join("\n"))
        };
        let rows = zxdb::mixed::mixed_function(info, at, &mem, &src);
        egui::ScrollArea::both().id_salt("src-mixed").auto_shrink([false, false]).show(ui, |ui| {
            for r in rows {
                match r {
                    zxdb::mixed::MixedRow::Source { file, line, text } => {
                        ui.label(
                            RichText::new(format!("{file}:{line}  {}", text.unwrap_or_default().trim_end()))
                                .monospace()
                                .color(NAME),
                        );
                    }
                    zxdb::mixed::MixedRow::Inline { callee, file, line, depth } => {
                        ui.label(
                            RichText::new(format!(
                                "{}↳ inlined {callee} (called at {file}:{line})",
                                "  ".repeat(depth as usize)
                            ))
                            .monospace()
                            .italics()
                            .color(Color32::from_rgb(180, 160, 255)),
                        );
                    }
                    zxdb::mixed::MixedRow::Instr { addr, bytes, text, stmt, depth } => {
                        let hex: Vec<String> = bytes.iter().map(|b| format!("{b:02X}")).collect();
                        let mark = if addr == d.cpu.pc {
                            "▶"
                        } else if stmt {
                            "•"
                        } else {
                            " "
                        };
                        let rt = RichText::new(format!(
                            "{}{mark} {addr:04X}  {:<12} {text}",
                            "  ".repeat(depth as usize),
                            hex.join(" ")
                        ))
                        .monospace();
                        let r = ui.label(if addr == d.cpu.pc { rt.color(CUR) } else { rt });
                        // Bring the PC into view (once per stop).
                        if addr == d.cpu.pc && self.mixed_at != Some(d.instructions) {
                            r.scroll_to_me(Some(egui::Align::Center));
                            self.mixed_at = Some(d.instructions);
                        }
                    }
                }
            }
        });
    }

    fn stack_ui(&mut self, ui: &mut egui::Ui, d: &DebugSnapshot) {
        let r = regs(d);
        let mem = |a: u16| d.mem[a as usize];
        let stack = self.engine.stack(&r, &mem);
        egui::CollapsingHeader::new(RichText::new("Call stack").strong()).default_open(true).id_salt("src-stack").show(
            ui,
            |ui| {
                for f in &stack {
                    let sel = self.frame == f.index;
                    let text = RichText::new(format!("#{} {}", f.index, f.describe())).monospace();
                    if ui.selectable_label(sel, if f.exact { text } else { text.color(DIM) }).clicked() {
                        self.frame = f.index;
                        if let Some(file) = &f.file {
                            self.show_line(&file.clone(), f.line);
                        }
                    }
                }
            },
        );
        if self.frame >= stack.len() {
            self.frame = 0;
        }
    }

    fn vars_ui(&mut self, ui: &mut egui::Ui, d: &DebugSnapshot) {
        let r = regs(d);
        let mem = |a: u16| d.mem[a as usize];
        let frame = self.frame;
        let locals = self.engine.locals(&r, &mem, frame);
        let engine = &self.engine;
        let tree = |ui: &mut egui::Ui, vals: &[Shown], salt: &str| {
            fn node(ui: &mut egui::Ui, e: &Engine, v: &Shown, mem: &dyn Fn(u16) -> u8, id: String, depth: usize) {
                let (t, c) = value_text(v);
                let head = RichText::new(format!("{} = {t}", v.name)).monospace().color(c);
                match (&v.children, depth < 6) {
                    (Some((ty, place)), true) => {
                        egui::CollapsingHeader::new(head).id_salt(&id).show(ui, |ui| {
                            for (k, ch) in e.expand(ty, place, mem).iter().enumerate() {
                                node(ui, e, ch, mem, format!("{id}/{k}"), depth + 1);
                            }
                        });
                    }
                    _ => {
                        let r = ui.label(head).on_hover_text(&v.type_name);
                        if depth == 0 {
                            crate::ui::travel::var_menu(&r, &v.name);
                        }
                    }
                }
            }
            for (k, v) in vals.iter().enumerate() {
                node(ui, engine, v, &mem, format!("{salt}{k}"), 0);
            }
        };
        egui::CollapsingHeader::new(RichText::new("Locals").strong()).default_open(true).id_salt("src-locals").show(
            ui,
            |ui| {
                if locals.is_empty() {
                    ui.label(RichText::new("(none)").color(DIM));
                }
                tree(ui, &locals, "l");
            },
        );
        egui::CollapsingHeader::new(RichText::new("Globals").strong()).id_salt("src-globals").show(ui, |ui| {
            let g = engine.globals(&r, &mem);
            tree(ui, &g, "g");
        });
        egui::CollapsingHeader::new(RichText::new("Watch").strong()).default_open(true).id_salt("src-watch").show(
            ui,
            |ui| {
                let vals: Vec<Shown> = self.watches.iter().map(|w| engine.evaluate(w, &r, &mem, frame)).collect();
                let mut remove = None;
                for (k, v) in vals.iter().enumerate() {
                    ui.horizontal(|ui| {
                        if ui.small_button("✖").clicked() {
                            remove = Some(k);
                        }
                        tree(ui, std::slice::from_ref(v), &format!("w{k}"));
                    });
                }
                if let Some(k) = remove {
                    self.watches.remove(k);
                }
                ui.horizontal(|ui| {
                    let r = ui.add(
                        egui::TextEdit::singleline(&mut self.watch_new)
                            .hint_text("expression: hero.lives, p->x, grid(3, 4)")
                            .desired_width(220.0),
                    );
                    if (ui.button("Add").clicked() || (r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))))
                        && !self.watch_new.trim().is_empty()
                    {
                        self.watches.push(std::mem::take(&mut self.watch_new));
                    }
                });
            },
        );
    }

    fn breakpoints_ui(&mut self, ui: &mut egui::Ui, s: &SourceStatus, actions: &mut Vec<Action>) {
        egui::CollapsingHeader::new(
            RichText::new(format!("Breakpoints ({})", s.breakpoints.len() + s.data.len())).strong(),
        )
        .default_open(true)
        .id_salt("src-bps")
        .show(ui, |ui| {
            for b in &s.breakpoints {
                ui.horizontal(|ui| {
                    let mut on = b.enabled;
                    if ui.checkbox(&mut on, "").changed() {
                        actions.push(Action::Source(SourceCmd::Enable { id: b.id, on }));
                    }
                    if ui.link(RichText::new(format!("{}:{}", b.file, b.line)).monospace()).clicked() {
                        self.show_line(&b.file, b.line);
                    }
                    let editing = self.cond_edit.as_ref().is_some_and(|(id, _)| *id == b.id);
                    if editing {
                        let (_, text) = self.cond_edit.as_mut().unwrap();
                        let r = ui.add(egui::TextEdit::singleline(text).desired_width(160.0).hint_text("condition"));
                        if r.lost_focus() {
                            let (id, text) = self.cond_edit.take().unwrap();
                            actions.push(Action::Source(SourceCmd::SetCondition { id, condition: Some(text) }));
                        }
                    } else {
                        let c = b.condition.clone().unwrap_or_else(|| "always".into());
                        if ui
                            .link(RichText::new(c).color(DIM))
                            .on_hover_text("Edit the condition (the file's language)")
                            .clicked()
                        {
                            self.cond_edit = Some((b.id, b.condition.clone().unwrap_or_default()));
                        }
                    }
                    if let Some(zxdb::Site { test: zxdb::Test::Host(_, why), .. }) = b.sites.first() {
                        ui.label(RichText::new("(tested by the debugger)").small().color(DIM)).on_hover_text(why);
                    }
                    if b.hits > 0 {
                        ui.label(RichText::new(hits(b.hits)).small());
                    }
                    if ui.small_button("✖").clicked() {
                        actions.push(Action::Source(SourceCmd::Remove(b.id)));
                    }
                });
            }
            for b in &s.data {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("{} ({} bytes at ${:04X})", b.expr, b.len, b.addr)).monospace());
                    if b.hits > 0 {
                        ui.label(RichText::new(hits(b.hits)).small());
                    }
                    if ui.small_button("✖").clicked() {
                        actions.push(Action::Source(SourceCmd::Remove(b.id)));
                    }
                });
            }
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut self.bp_new).hint_text("file:line").desired_width(110.0));
                ui.add(
                    egui::TextEdit::singleline(&mut self.bp_cond_new)
                        .hint_text("condition (optional)")
                        .desired_width(170.0),
                );
                if ui.button("Breakpoint").clicked() {
                    match self
                        .bp_new
                        .trim()
                        .rsplit_once(':')
                        .and_then(|(f, l)| Some((f.to_string(), l.trim().parse::<u32>().ok()?)))
                    {
                        Some((file, line)) => {
                            let c = self.bp_cond_new.trim();
                            let condition = (!c.is_empty()).then(|| c.to_string());
                            actions.push(Action::Source(SourceCmd::Add { file, line, condition }));
                            self.bp_new.clear();
                            self.bp_cond_new.clear();
                        }
                        None => self.bp_new = format!("{}:", self.file.clone().unwrap_or_default()),
                    }
                }
            });
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.data_new)
                        .hint_text("variable to watch for writes")
                        .desired_width(180.0),
                );
                if ui.button("Data breakpoint").clicked() && !self.data_new.trim().is_empty() {
                    actions.push(Action::Source(SourceCmd::Watch {
                        expr: std::mem::take(&mut self.data_new),
                        access: Access::Write,
                    }));
                }
            });
        });
    }

    fn profile_ui(&mut self, ui: &mut egui::Ui, s: &SourceStatus, actions: &mut Vec<Action>) {
        if !s.profiling {
            return;
        }
        egui::CollapsingHeader::new(RichText::new("Profile").strong()).default_open(true).id_salt("src-prof").show(ui, |ui| {
            let Some(p) = &s.profile else {
                ui.label(RichText::new("Recording…").color(DIM));
                return;
            };
            let n = p.frames.max(1) as f64;
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("{} frames, {} per frame", p.frames, crate::ui::fmt::tstates((p.total_t as f64 / n).round() as u64))).small());
                if ui.small_button("Reset").clicked() {
                    actions.push(Action::Source(SourceCmd::ResetProfile));
                }
            });
            egui::Grid::new("src-prof-fn").striped(true).show(ui, |ui| {
                for h in ["function", "total T/frame", "self T/frame", "calls/frame"] {
                    ui.label(RichText::new(h).small().color(DIM));
                }
                ui.end_row();
                for f in p.functions.iter().take(12) {
                    let name = RichText::new(&f.name).monospace().color(if f.interrupt { Color32::from_rgb(180, 160, 255) } else { NAME });
                    if ui.link(name).clicked()
                        && let Some(file) = &f.file
                    {
                        self.show_line(&file.clone(), f.line);
                    }
                    if f.entered {
                        ui.label(RichText::new(format!("{:.0}", f.total_t as f64 / n)).monospace());
                    } else {
                        ui.label(RichText::new("?").monospace().color(DIM))
                            .on_hover_text("Running when recording began (the main loop): what it calls is counted in the callees' rows");
                    }
                    ui.label(RichText::new(format!("{:.0}", f.self_t as f64 / n)).monospace());
                    ui.label(RichText::new(format!("{:.1}", f.calls as f64 / n)).monospace());
                    ui.end_row();
                }
            });
            ui.label(RichText::new("Hottest lines").small().color(DIM));
            for l in p.lines.iter().take(8) {
                if ui
                    .link(RichText::new(format!("{:>5.1}%  {}:{}  {:.0} T x{:.1}", l.share * 100.0, l.file, l.line, l.t as f64 / n, l.count as f64 / n)).monospace())
                    .clicked()
                {
                    self.show_line(&l.file.clone(), l.line);
                }
            }
            // The per-frame strip: each frame's busy share.
            let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width().min(360.0), 28.0), Sense::hover());
            let frames = &p.per_frame;
            if !frames.is_empty() {
                let w = rect.width() / frames.len().max(1) as f32;
                for (i, f) in frames.iter().enumerate() {
                    let share = f.busy as f32 / f.total.max(1) as f32;
                    let x = rect.min.x + i as f32 * w;
                    let h = rect.height() * share.min(1.0);
                    let c = Color32::from_rgb((120.0 + 135.0 * share) as u8, (200.0 - 120.0 * share) as u8, 70);
                    ui.painter().rect_filled(egui::Rect::from_min_max(egui::pos2(x, rect.max.y - h), egui::pos2(x + w.max(1.0), rect.max.y)), 0.0, c);
                }
            }
        });
    }
}

/// The editor's gutter for the file it shows, when the build has it.
pub fn gutter(
    st: &Status,
    dir: Option<&std::path::Path>,
    path: Option<&std::path::Path>,
) -> Option<crate::ui::assembler::Gutter> {
    let s = st.source.as_ref()?;
    let info = s.info.as_ref()?;
    let rel = path?.strip_prefix(dir?).ok()?.to_str()?.replace('\\', "/");
    info.file_id(&rel)?;
    let breakpoints =
        s.breakpoints.iter().filter(|b| b.file == rel).map(|b| (b.line, (b.enabled, b.condition.is_some()))).collect();
    let current = s.stop.as_ref().and_then(|x| x.at.as_ref()).filter(|l| l.file == rel).map(|l| l.line);
    Some(crate::ui::assembler::Gutter { file: rel, breakpoints, current })
}

#[cfg(test)]
mod tests {
    //! The Source tab drawn (egui, no window) over a C program stopped by
    //! the engine on a real machine: the stop, the call stack with
    //! arguments, typed locals, the heat map and profile, the mixed view;
    //! clicks become commands for the emulation thread (a breakpoint by a
    //! click in the gutter, a step).

    use super::*;
    use crate::emu::{DebugSnapshot, SourceStatus, Status};
    use egui::epaint::{ClippedShape, Shape};

    const GAME_C: &str = "\
struct pt { int x; int y; };
struct pt pts[4];
int total;

int add(int a, int b)
{
    int s = a + b;
    return s;
}

void move(struct pt *p, int dx)
{
    p->x = p->x + dx;
    p->y = add(p->y, 1);
}

int main(void)
{
    int i;
    for (i = 0; i < 4; i++) {
        pts[i].x = i * 10;
        pts[i].y = i;
    }
    for (;;) {
        for (i = 0; i < 40; i++) {
            move(&pts[i & 3], i);
            total = total + pts[i & 3].x;
        }
        __builtin_halt();
    }
    return total;
}
";

    fn texts(shapes: &[ClippedShape]) -> Vec<(String, egui::Pos2)> {
        fn walk(s: &Shape, out: &mut Vec<(String, egui::Pos2)>) {
            match s {
                Shape::Text(t) => out.push((t.galley.text().to_string(), t.pos)),
                Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
                _ => {}
            }
        }
        let mut out = Vec::new();
        for c in shapes {
            walk(&c.shape, &mut out);
        }
        out
    }

    struct Harness {
        ctx: egui::Context,
        view: SourceView,
        dir: PathBuf,
        t: f64,
        size: egui::Vec2,
    }

    impl Harness {
        fn frame(&mut self, st: &Status, events: Vec<egui::Event>) -> (Vec<Action>, Vec<(String, egui::Pos2)>) {
            self.t += 1.0 / 60.0;
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, self.size)),
                time: Some(self.t),
                events,
                ..Default::default()
            };
            let mut actions = Vec::new();
            let dir = self.dir.clone();
            let view = &mut self.view;
            let mut out = self.ctx.run_ui(raw, |root| view.ui(root, st, &mut actions, Some(dir.clone())));
            out.textures_delta.clear();
            (actions, texts(&out.shapes))
        }

        fn click(&mut self, st: &Status, pos: egui::Pos2) -> Vec<Action> {
            let button = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            let mut all = self.frame(st, vec![egui::Event::PointerMoved(pos), button(true)]).0;
            all.extend(self.frame(st, vec![button(false)]).0);
            all.extend(self.frame(st, vec![]).0);
            all
        }
    }

    fn find(t: &[(String, egui::Pos2)], f: impl Fn(&str) -> bool) -> &(String, egui::Pos2) {
        t.iter()
            .find(|(s, _)| f(s))
            .unwrap_or_else(|| panic!("not drawn; texts: {:?}", t.iter().map(|x| &x.0).collect::<Vec<_>>()))
    }

    #[test]
    fn source_tab_stopped_on_a_c_line() {
        let b = zxc::build_c(
            &[zxc::SourceFile::new("game.c", GAME_C)],
            &[],
            &|_, _| None,
            &zxc::Options { profile: zxc::Profile::Debug, ..Default::default() },
        )
        .unwrap_or_else(|e| panic!("{}", e.join("\n")));
        let dir = std::env::temp_dir().join(format!("ferrite-source-tab-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("game.c"), GAME_C).unwrap();
        let info = Arc::new(b.debug.clone());
        let mut engine = Engine::new();
        engine.set_debug_info(Some(info.clone()));

        // The program on a machine: IM 2 with an EI; RET handler (no ROM
        // needed), the call set up as RANDOMIZE USR does.
        let mut m = zx::Machine::new_boxed(zx::Model::Spectrum48k);
        for (a, bytes) in b.image() {
            for (i, x) in bytes.iter().enumerate() {
                m.poke(a.wrapping_add(i as u16), *x);
            }
        }
        for a in 0xFE00u16..=0xFF00 {
            m.poke(a, 0xFD);
        }
        m.poke(0xFDFD, 0xFB);
        m.poke(0xFDFE, 0xC9);
        {
            let c = m.cpu_mut();
            c.pc = b.entry;
            c.sp = 0xFC00;
            c.i = 0xFE;
            c.im = 2;
            c.iff1 = true;
            c.iff2 = true;
        }
        // Profile a few frames, then stop on a C condition.
        m.set_perf(Some(zx::PerfConfig { profile: true, entries: engine.entries(), ..Default::default() }));
        let mut prof = zxdb::profile::Profiler::new();
        for _ in 0..6 {
            m.run_frame();
            for f in m.take_perf_frames() {
                prof.add(&f);
            }
        }
        let id = engine.add_breakpoint("game.c", 13, Some("dx == 5")).unwrap();
        engine.install(&mut m);
        let stop = engine.run(&mut m, 5).expect("the breakpoint");
        assert_eq!(stop.kind, zxdb::StopKind::Breakpoint { id });
        let profile = Arc::new(prof.report(Some(&info)));
        let source = SourceStatus {
            info: Some(info.clone()),
            breakpoints: engine.breakpoints().to_vec(),
            stop: Some(stop),
            profiling: true,
            profile: Some(profile),
            ..Default::default()
        };
        let st = Status {
            debug_stopped: true,
            debug: Some(DebugSnapshot::of(&m)),
            source: Some(Arc::new(source)),
            ..Default::default()
        };

        let mut h = Harness {
            ctx: egui::Context::default(),
            view: SourceView::default(),
            dir: dir.clone(),
            t: 0.0,
            size: egui::vec2(1400.0, 900.0),
        };
        let mut t = Vec::new();
        for _ in 0..4 {
            t = h.frame(&st, vec![]).1;
        }
        find(&t, |s| s == "Breakpoint (dx == 5): game.c:13 in move");
        find(&t, |s| s.starts_with("#0 move(p = $") && s.contains("dx = 5) at game.c:13"));
        find(&t, |s| s == "#1 main() at game.c:26");
        find(&t, |s| s == "dx = 5");
        find(&t, |s| s.starts_with("p = $"));
        // The current line, and the heat map's T-states per frame.
        find(&t, |s| s.trim() == "▶   13");
        find(&t, |s| s.contains(" T ") && s.contains("x40"));
        find(&t, |s| s == "move");

        // A click in the gutter of line 7: a breakpoint there.
        let seven = find(&t, |s| s.trim() == "7").1;
        let a = h.click(&st, egui::pos2(seven.x - 11.0, seven.y + 6.0));
        assert!(a.contains(&Action::Source(SourceCmd::Toggle { file: "game.c".into(), line: 7 })), "{a:?}");
        // Step over.
        let over = find(&t, |s| s == "Step over").1;
        let a = h.click(&st, egui::pos2(over.x + 4.0, over.y + 4.0));
        assert!(a.contains(&Action::Source(SourceCmd::Step(StepKind::Over))), "{a:?}");
        // The caller's frame: main's locals.
        let main = find(&t, |s| s == "#1 main() at game.c:26").1;
        h.click(&st, egui::pos2(main.x + 4.0, main.y + 4.0));
        let t = h.frame(&st, vec![]).1;
        find(&t, |s| s == "i = 5");
        // The mixed view: the lines with their code, the PC marked.
        h.view.frame = 0;
        h.view.cursor = None;
        h.view.mixed = true;
        let t = h.frame(&st, vec![]).1;
        let t = if t.iter().any(|x| x.0.starts_with("game.c:13")) { t } else { h.frame(&st, vec![]).1 };
        find(&t, |s| s.starts_with("game.c:13  ") && s.contains("p->x = p->x + dx;"));
        find(&t, |s| s.starts_with('▶') && s.contains(&format!("{:04X}", m.cpu().pc)));
        // In a short dock the PC's row is scrolled into view.
        h.size = egui::vec2(1400.0, 260.0);
        h.view.mixed_at = None;
        let mut t = Vec::new();
        for _ in 0..40 {
            t = h.frame(&st, vec![]).1;
        }
        let pc_row = find(&t, |s| s.starts_with('▶') && s.contains(&format!("{:04X}", m.cpu().pc))).1;
        assert!(pc_row.y > 0.0 && pc_row.y < 260.0, "the PC's row at {pc_row:?}");
        h.size = egui::vec2(1400.0, 900.0);

        // Running: no stack, Pause offered.
        let running = Status { source: st.source.clone(), debug: st.debug.clone(), ..Default::default() };
        let mut t = h.frame(&running, vec![]).1;
        t.extend(h.frame(&running, vec![]).1);
        find(&t, |s| s == "Running");
        find(&t, |s| s.contains("Pause"));
        assert!(!t.iter().any(|x| x.0.starts_with("#0 ")));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
