//! S7: the Study panel (docs/studio/S7.md). Learning from the masters:
//! the session the history recorded is studied (crate zx-study) into the
//! user's data folder: coverage, the code/data split, the labelled
//! listing (rename labels and add comments in place; they live in a side
//! file a re-analysis keeps), the reassembly proof, hot loops and the
//! cheat finder's POKEs, proved by replay. Alt+M marks a moment ("I just
//! died") for the cheat finder. Studies stay on this machine and the
//! user is responsible for owning what they study: the panel says so.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};

use egui::{Color32, RichText};

use super::Action;
use super::theme;
use super::travel::TravelAct;
use crate::emu::{Status, TravelCmd};
use zx_study::analyse::Class;
use zx_study::listing::LineKind;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
enum Tab {
    #[default]
    Overview,
    Listing,
    Hot,
    Cheats,
}

#[derive(Default)]
pub struct StudyUi {
    pub open: bool,
    /// Alt+M was pressed: mark the moment on the next draw.
    pub mark_requested: bool,
    tab: Tab,
    job: Option<(String, Receiver<Result<PathBuf, String>>)>,
    saved: Option<zx_study::Saved>,
    looked: bool,
    error: Option<String>,
    info: Option<String>,
    filter: String,
    selected: Option<usize>,
    edit_label: String,
    edit_comment: String,
    marks: u32,
    /// A line to select once a study is loaded (scripts).
    pending_select: Option<u16>,
    scroll_pending: bool,
}

fn class_colour(c: Class) -> Color32 {
    match c {
        Class::Code => theme::BLUE,
        Class::Smc => theme::VERMILION,
        Class::Data => theme::BLUISH_GREEN,
        Class::Var => theme::ORANGE,
        Class::Buffer => theme::PURPLE,
        Class::Unknown => theme::BG_CONTROL,
    }
}

fn class_letter(c: Class) -> &'static str {
    match c {
        Class::Code => "C",
        Class::Smc => "S",
        Class::Data => "D",
        Class::Var => "V",
        Class::Buffer => "B",
        Class::Unknown => "?",
    }
}

impl StudyUi {
    fn load(&mut self, dir: &std::path::Path) {
        match zx_study::load_saved(dir) {
            Ok(s) => {
                self.saved = Some(s);
                self.selected = None;
                self.error = None;
            }
            Err(e) => self.error = Some(e),
        }
    }

    pub fn draw(&mut self, ctx: &egui::Context, status: &Status, actions: &mut Vec<Action>) {
        if self.mark_requested {
            self.mark_requested = false;
            self.marks += 1;
            actions.push(Action::Travel(TravelAct::Cmd(TravelCmd::Mark(format!("I just died (marked {})", self.marks)))));
            self.info = Some("Marked this moment: the cheat finder takes it as a death.".into());
        }
        if let Some((_, rx)) = &self.job {
            match rx.try_recv() {
                Ok(r) => {
                    self.job = None;
                    match r {
                        Ok(dir) => {
                            self.load(&dir);
                            self.info = Some(format!("Studied into {}", dir.display()));
                        }
                        Err(e) => self.error = Some(e),
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => ctx.request_repaint_after(std::time::Duration::from_millis(150)),
                Err(_) => self.job = None,
            }
        }
        if !self.open {
            return;
        }
        if !self.looked {
            self.looked = true;
            if self.saved.is_none()
                && let Some(d) = crate::study::studies_dir().and_then(|s| zx_study::latest(&s))
            {
                self.load(&d);
            }
        }
        if let (Some(a), Some(s)) = (self.pending_select, &self.saved)
            && let Some(k) = s.listing.lines.iter().position(|l| l.addr == a && l.kind != LineKind::Note)
        {
            self.pending_select = None;
            self.selected = Some(k);
            self.edit_label = s.listing.lines[k].label.clone().unwrap_or_default();
            self.edit_comment = s.notes.comment(a).unwrap_or("").to_string();
            self.scroll_pending = true;
        }
        let mut open = self.open;
        egui::Window::new("Study")
            .open(&mut open)
            .default_pos(egui::pos2(380.0, 40.0))
            .default_size([1000.0, 760.0])
            .resizable(true)
            .show(ctx, |ui| self.ui(ui, status, actions));
        self.open = open;
    }

    fn ui(&mut self, ui: &mut egui::Ui, status: &Status, actions: &mut Vec<Action>) {
        let folder = crate::study::studies_dir();
        ui.label(RichText::new(zx_study::OWNERSHIP).color(theme::WARN));
        if let Some(f) = &folder {
            ui.label(RichText::new(format!("Studies folder: {}", f.display())).weak().small());
        }
        ui.add_space(4.0);
        // 1. Record.
        let hist = status.travel.as_ref().filter(|t| t.on).map(|t| &t.history);
        ui.horizontal(|ui| {
            match hist {
                Some(h) => {
                    let secs = (h.end.saturating_sub(h.start)) as f64 / h.frame_hz.max(1.0);
                    ui.label(format!("Session: {}:{:04.1} recorded. Play normally: the longer and more varied the play, the more of RAM is classified.", (secs / 60.0) as u64, secs % 60.0));
                }
                None => {
                    ui.label("The session history is off: turn Time travel on and play, then study the session.");
                }
            }
        });
        ui.horizontal(|ui| {
            let busy = self.job.is_some();
            if ui.add_enabled(hist.is_some(), egui::Button::new("I just died (Alt+M)")).on_hover_text("Mark this moment on the timeline: the cheat finder looks for what fell here").clicked() {
                self.mark_requested = true;
            }
            if ui.add_enabled(hist.is_some() && !busy, egui::Button::new("Study this session")).on_hover_text("Save the session to the studies folder and study it (a minute of play takes a few seconds)").clicked() {
                let name = hist.and_then(|h| h.segments.last().map(|s| s.1.clone())).filter(|n| !n.is_empty()).unwrap_or_else(|| "session".into());
                let name = std::path::Path::new(&name).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or(name);
                if let Some(dir) = crate::study::study_dir(&name) {
                    let _ = std::fs::create_dir_all(&dir);
                    let incoming = dir.join("incoming.fzr");
                    let _ = std::fs::remove_file(&incoming);
                    actions.push(Action::Travel(TravelAct::Cmd(TravelCmd::SaveReplay(incoming.clone()))));
                    let (tx, rx) = channel();
                    let n2 = name.clone();
                    std::thread::spawn(move || {
                        let _ = tx.send(crate::study::study_incoming(&incoming, &n2, &dir));
                    });
                    self.job = Some((format!("Studying {name}…"), rx));
                    self.error = None;
                }
            }
            let dir = self.saved.as_ref().map(|s| s.dir.clone());
            if ui.add_enabled(dir.is_some() && !busy, egui::Button::new("Re-analyse")).on_hover_text("Study the saved session again: your names and comments (notes.json) are kept").clicked()
                && let Some(d) = dir
            {
                let (tx, rx) = channel();
                std::thread::spawn(move || {
                    let _ = tx.send(crate::study::reanalyse(&d));
                });
                self.job = Some(("Re-analysing…".into(), rx));
            }
            if let Some((what, _)) = &self.job {
                ui.spinner();
                ui.label(what.as_str());
            }
        });
        if let Some(e) = &self.error {
            ui.colored_label(theme::ERROR, format!("✖ {e}"));
        }
        if let Some(i) = &self.info {
            ui.label(RichText::new(i).color(theme::TEXT_WEAK));
        }
        ui.separator();
        if self.saved.is_none() {
            ui.label("No study yet. Load a game you own, play it with the history on, then press Study this session.");
            return;
        }
        ui.horizontal(|ui| {
            for (t, name) in [(Tab::Overview, "Overview"), (Tab::Listing, "Listing"), (Tab::Hot, "Hot loops"), (Tab::Cheats, "Cheats")] {
                ui.selectable_value(&mut self.tab, t, name);
            }
        });
        ui.separator();
        match self.tab {
            Tab::Overview => self.overview(ui),
            Tab::Listing => self.listing(ui),
            Tab::Hot => self.hot(ui),
            Tab::Cheats => self.cheats(ui),
        }
    }

    fn overview(&mut self, ui: &mut egui::Ui) {
        let Some(s) = &self.saved else { return };
        let sm = &s.summary;
        ui.label(RichText::new(format!("{} ({})", sm.name, sm.model)).heading());
        ui.label(format!("{:.1} s studied (frames {}-{} of the session)", sm.seconds, sm.start_frame, sm.start_frame + sm.frames));
        ui.add_space(6.0);
        ui.label(RichText::new(format!("Coverage: {:.1}% of RAM classified ({:.1}% without the screen)", sm.split.ram_pct, sm.split.program_pct)).strong().size(16.0));
        // The map: $4000-$FFFF, 128 bytes a pixel column, by class.
        let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width().min(960.0), 26.0), egui::Sense::hover());
        let p = ui.painter_at(rect);
        let n = s.map.len().max(1);
        let cols = rect.width() as usize;
        for x in 0..cols {
            let a = x * n / cols;
            let b = ((x + 1) * n / cols).max(a + 1).min(n);
            let mut counts = [0u32; 6];
            for &ch in &s.map[a..b] {
                let k = match ch {
                    b'c' => 0,
                    b's' => 1,
                    b'd' => 2,
                    b'v' => 3,
                    b'b' => 4,
                    _ => 5,
                };
                counts[k] += 1;
            }
            let k = (0..6).max_by_key(|&k| (counts[k], 6 - k)).unwrap_or(5);
            let cls = [Class::Code, Class::Smc, Class::Data, Class::Var, Class::Buffer, Class::Unknown][k];
            p.rect_filled(egui::Rect::from_min_size(egui::pos2(rect.left() + x as f32, rect.top()), egui::vec2(1.0, rect.height())), 0.0, class_colour(cls));
        }
        ui.horizontal(|ui| {
            ui.label(RichText::new("$4000").small().weak());
            ui.add_space(ui.available_width() - 60.0);
            ui.label(RichText::new("$FFFF").small().weak());
        });
        egui::Grid::new("study-split").striped(true).show(ui, |ui| {
            for (cls, n, what) in [
                (Class::Code, sm.split.code, "executed (and the rest of its instructions)"),
                (Class::Smc, sm.split.smc, "code written while the program ran"),
                (Class::Data, sm.split.data, "only read"),
                (Class::Var, sm.split.var, "read and written"),
                (Class::Buffer, sm.split.buffer, "only written"),
                (Class::Unknown, sm.split.unknown, "never touched: left as db, honestly unknown"),
            ] {
                ui.label(RichText::new(format!(" {} ", class_letter(cls))).background_color(class_colour(cls)).color(Color32::WHITE).monospace());
                ui.label(cls.name());
                ui.label(format!("{n} bytes"));
                ui.label(RichText::new(what).weak());
                ui.end_row();
            }
        });
        ui.add_space(6.0);
        let labels: Vec<String> = sm.labels.iter().map(|(k, v)| format!("{v} {k}")).collect();
        ui.label(format!("Labels: {} ({} instructions)", labels.join(", "), sm.split.instructions));
        if !sm.rom_calls.is_empty() {
            ui.label(format!("ROM entry points used: {}", sm.rom_calls.join(", ")));
        }
        if let Some(isr) = sm.isr {
            ui.label(format!("Interrupt routine (IM 2): ${isr:04X}"));
        }
        let idioms: Vec<String> = sm.idioms.iter().map(|(k, v)| format!("{k} ×{v}")).collect();
        ui.label(format!("Idioms: {}", idioms.join(", ")));
        if sm.renamed + sm.commented > 0 {
            ui.label(format!("Your notes: {} names, {} comments (notes.json)", sm.renamed, sm.commented));
        }
        ui.add_space(8.0);
        let mut verify = false;
        ui.horizontal(|ui| {
            let p = &sm.proof;
            if p.identical {
                ui.label(RichText::new(format!("✔ Reassembly: {}", p.summary())).color(theme::OK));
            } else {
                ui.label(RichText::new(format!("✖ Reassembly: {}", p.summary())).color(theme::ERROR));
            }
            verify = ui.button("Verify").on_hover_text("Reassemble listing.asm with Ferrite's assembler and compare it byte for byte with the memory image").clicked();
        });
        if verify && let Some(s) = &mut self.saved {
            let proof = s.verify();
            self.info = Some(format!("Verified now: {}", proof.summary()));
            s.summary.proof = proof;
        }
        if let Some(s) = &self.saved {
            for d in s.summary.proof.diffs.iter().take(16) {
                ui.label(RichText::new(format!("${:04X}: image ${:02X}, assembly {}", d.addr, d.want, d.got.map(|g| format!("${g:02X}")).unwrap_or("none".into()))).monospace().color(theme::ERROR));
            }
            ui.label(RichText::new(format!("Analysis time: replay {} ms, analysis {} ms, cheat proofs {} ms", s.summary.replay_ms, s.summary.analysis_ms, s.summary.cheat_ms)).weak());
        }
    }

    fn listing(&mut self, ui: &mut egui::Ui) {
        let Some(s) = &mut self.saved else { return };
        // The line being edited.
        if let Some(k) = self.selected
            && let Some(l) = s.listing.lines.get(k).cloned()
        {
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("${:04X}", l.addr)).monospace().strong());
                ui.label("Label");
                ui.add(egui::TextEdit::singleline(&mut self.edit_label).desired_width(180.0).id_salt("study-label"));
                ui.label("Comment");
                ui.add(egui::TextEdit::singleline(&mut self.edit_comment).desired_width(360.0).id_salt("study-comment"));
                if ui.button("Save note").clicked() {
                    let taken = |n: &str| {
                        s.listing.lines.iter().find(|x| x.label.as_deref() == Some(n)).map(|x| x.addr).or_else(|| s.notes.renames().into_iter().find(|(_, m)| m == n).map(|(a, _)| a))
                    };
                    let label_changed = l.label.as_deref().unwrap_or("") != self.edit_label.trim();
                    let mut notes = s.notes.clone();
                    let r = if label_changed { notes.rename(l.addr, &self.edit_label, &taken) } else { Ok(()) };
                    match r {
                        Ok(()) => {
                            notes.set_comment(l.addr, &self.edit_comment);
                            match notes.save(&s.dir) {
                                Ok(()) => {
                                    s.notes = notes;
                                    if label_changed {
                                        let new = self.edit_label.trim().to_string();
                                        s.listing.lines[k].label = (!new.is_empty()).then_some(new);
                                    }
                                    let c = self.edit_comment.trim();
                                    if !c.is_empty() && !s.listing.lines[k].comment.contains(c) {
                                        let line = &mut s.listing.lines[k];
                                        line.comment = if line.comment.is_empty() { c.to_string() } else { format!("{}; {c}", line.comment) };
                                    }
                                    self.error = None;
                                    self.info = Some("Saved in notes.json. Re-analyse rebuilds the listing with your names (and keeps them).".into());
                                }
                                Err(e) => self.error = Some(e),
                            }
                        }
                        Err(e) => self.error = Some(e),
                    }
                }
            });
        } else {
            ui.label(RichText::new("Click a line to name its label or add a comment. They are kept in a side file, so a re-analysis keeps them.").weak());
        }
        ui.horizontal(|ui| {
            ui.label("Find");
            ui.add(egui::TextEdit::singleline(&mut self.filter).desired_width(220.0).hint_text("label, mnemonic or $address").id_salt("study-find"));
            ui.label(RichText::new(format!("{} lines", s.listing.lines.len())).weak());
        });
        let f = self.filter.trim().to_ascii_lowercase();
        let rows: Vec<usize> = (0..s.listing.lines.len())
            .filter(|&k| {
                let l = &s.listing.lines[k];
                f.is_empty()
                    || l.text.to_ascii_lowercase().contains(&f)
                    || l.label.as_ref().is_some_and(|n| n.to_ascii_lowercase().contains(&f))
                    || l.comment.to_ascii_lowercase().contains(&f)
                    || format!("${:04x}", l.addr).contains(&f)
            })
            .collect();
        let row_h = 18.0;
        let mut clicked = None;
        let mut area = egui::ScrollArea::both().auto_shrink([false, false]).max_height(ui.available_height() - 4.0);
        if self.scroll_pending {
            self.scroll_pending = false;
            if let Some(pos) = self.selected.and_then(|k| rows.iter().position(|&r| r == k)) {
                area = area.vertical_scroll_offset((pos.saturating_sub(4)) as f32 * (row_h + ui.spacing().item_spacing.y));
            }
        }
        area.show_rows(ui, row_h, rows.len(), |ui, range| {
            for &k in &rows[range] {
                let l = &s.listing.lines[k];
                let sel = self.selected == Some(k);
                let fill = if sel { theme::CODE_SELECTION } else { Color32::TRANSPARENT };
                let r = egui::Frame::new().fill(fill).show(ui, |ui| ui.horizontal(|ui| {
                    ui.set_min_height(row_h);
                    if l.kind == LineKind::Note {
                        ui.label(RichText::new(format!("; {}", l.comment)).monospace().color(theme::SYN_COMMENT));
                        return;
                    }
                    let cls = l.class.unwrap_or(Class::Unknown);
                    ui.label(RichText::new(class_letter(cls)).monospace().background_color(class_colour(cls)).color(Color32::WHITE));
                    ui.label(RichText::new(format!("${:04X}", l.addr)).monospace().color(theme::CODE_GUTTER));
                    let lab = l.label.as_ref().map(|n| format!("{n}:")).unwrap_or_default();
                    ui.label(RichText::new(format!("{lab:<16}")).monospace().color(theme::SYN_LABEL));
                    let col = if l.kind == LineKind::Data || l.kind == LineKind::CodeBytes { theme::SYN_NUMBER } else { theme::SYN_TEXT };
                    ui.label(RichText::new(format!("{:<28}", l.text)).monospace().color(col));
                    if !l.comment.is_empty() {
                        ui.label(RichText::new(format!("; {}", l.comment)).monospace().color(theme::SYN_COMMENT));
                    }
                }));
                let resp = r.response.interact(egui::Sense::click());
                if resp.clicked() && l.kind != LineKind::Note {
                    clicked = Some(k);
                }
            }
        });
        if let Some(k) = clicked {
            self.selected = Some(k);
            let l = &s.listing.lines[k];
            self.edit_label = l.label.clone().unwrap_or_default();
            self.edit_comment = s.notes.comment(l.addr).unwrap_or("").to_string();
        }
    }

    fn hot(&mut self, ui: &mut egui::Ui) {
        let Some(s) = &self.saved else { return };
        ui.label("The profiler's top routines in the session: T-states a call include contention; the inner loop is the hottest backward jump.");
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            egui::Grid::new("study-hot").striped(true).num_columns(6).show(ui, |ui| {
                for h in ["Routine", "T-states a call", "Calls a frame", "Share", "Inner loop", "Why is this fast?"] {
                    ui.label(RichText::new(h).strong());
                }
                ui.end_row();
                for h in &s.summary.hot {
                    ui.label(RichText::new(format!("{} (${:04X})", h.name, h.entry)).monospace());
                    ui.label(format!("{:.0}", h.t_per_call));
                    ui.label(format!("{:.2}", h.per_frame));
                    ui.label(format!("{:.1}%", h.share * 100.0));
                    ui.label(h.inner.map(|(a, b, f)| format!("${a:04X}-${b:04X} ({:.0}%)", f * 100.0)).unwrap_or_else(|| "-".into()));
                    ui.scope(|ui| {
                        ui.set_max_width(420.0);
                        ui.add(egui::Label::new(if h.why.is_empty() { "-".to_string() } else { h.why.join("; ") }).wrap());
                    });
                    ui.end_row();
                }
            });
        });
    }

    fn cheats(&mut self, ui: &mut egui::Ui) {
        let Some(s) = &self.saved else { return };
        ui.label("Values that change on events: falling on deaths, counting down with time, rising with score. A lives candidate is proved by replaying the session with its POKE.");
        let proved = s.summary.cheats.iter().filter(|c| c.proved).count();
        ui.horizontal(|ui| {
            ui.label(format!("{proved} POKE{} proved by replay, exported to", if proved == 1 { "" } else { "s" }));
            ui.label(RichText::new(s.dir.join("cheats.pok").display().to_string()).monospace());
        });
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            egui::Grid::new("study-cheats").striped(true).num_columns(5).show(ui, |ui| {
                for h in ["Address", "What", "Evidence", "POKE", "Replay"] {
                    ui.label(RichText::new(h).strong());
                }
                ui.end_row();
                for c in &s.summary.cheats {
                    ui.label(RichText::new(format!("${:04X} ({})", c.addr, c.addr)).monospace());
                    ui.label(c.event.what());
                    ui.scope(|ui| {
                        ui.set_max_width(360.0);
                        ui.add(egui::Label::new(&c.evidence).wrap());
                    });
                    let poke: Vec<String> = c.poke.iter().map(|p| format!("POKE {},{}", p.addr, p.value)).collect();
                    ui.label(RichText::new(if poke.is_empty() { "-".into() } else { poke.join(": ") }).monospace());
                    match (&c.proof, c.proved) {
                        (Some(p), true) => {
                            ui.scope(|ui| {
                                ui.set_max_width(380.0);
                                ui.add(egui::Label::new(RichText::new(format!("✔ {p}")).color(theme::OK)).wrap());
                            });
                        }
                        (Some(p), false) => {
                            ui.scope(|ui| {
                                ui.set_max_width(380.0);
                                ui.add(egui::Label::new(RichText::new(format!("✖ {p}")).color(theme::WARN)).wrap());
                            });
                        }
                        _ => {
                            ui.label("-");
                        }
                    }
                    ui.end_row();
                }
            });
        });
    }
}

impl StudyUi {
    /// `--open-window study[:overview|listing|hot|cheats][,select=$ADDR]`
    /// (headless scripts and screenshots).
    pub fn open_from(&mut self, w: &str) {
        self.open = true;
        for part in w.trim_start_matches("study").trim_start_matches(':').split(',') {
            match part {
                "overview" => self.tab = Tab::Overview,
                "listing" => self.tab = Tab::Listing,
                "hot" => self.tab = Tab::Hot,
                "cheats" => self.tab = Tab::Cheats,
                p if p.starts_with("select=") => {
                    let a = p.trim_start_matches("select=").trim_start_matches('$');
                    if let Ok(addr) = u16::from_str_radix(a, 16) {
                        self.pending_select = Some(addr);
                    }
                }
                p if p.starts_with("find=") => self.filter = p.trim_start_matches("find=").to_string(),
                _ => {}
            }
        }
    }
}
