//! Messages (UX.md §12.7, §12.8): every toast also goes into the session's
//! Messages list (the status-bar counter opens it). Toasts show their
//! level's icon; info goes after 5 s, warnings after 10 s, errors stay
//! until dismissed. A message can carry details (the raw error) and an
//! action button.
//!
//! [`Note::failed`] words file errors by the rules: the outcome first,
//! then the file, then a plain reason; the raw error goes in the details.

use std::collections::VecDeque;
use std::fmt::Display;
use std::path::Path;
use std::time::{Duration, Instant};

use egui::{Align2, RichText};

use super::Action;
use super::theme::{self, Status as Look};
use crate::emu::Level;

/// The most messages kept (the oldest go first).
const KEEP: usize = 500;
/// Toasts on screen at once.
const TOASTS: usize = 5;

/// A message: what to say, the raw details, and a button.
#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub level: Level,
    pub text: String,
    /// The raw error or the rest of a long text (a "Details" fold).
    pub details: Option<String>,
    /// A button: its label and what it does.
    pub action: Option<(String, Action)>,
    /// A success (✔ instead of ℹ).
    pub ok: bool,
}

impl Note {
    pub fn new(level: Level, text: impl Into<String>) -> Note {
        Note { level, text: text.into(), details: None, action: None, ok: false }
    }

    pub fn success(text: impl Into<String>) -> Note {
        Note { ok: true, ..Note::new(Level::Info, text) }
    }

    pub fn warning(text: impl Into<String>) -> Note {
        Note::new(Level::Warning, text)
    }

    pub fn error(text: impl Into<String>) -> Note {
        Note::new(Level::Error, text)
    }

    pub fn details(mut self, d: impl Into<String>) -> Note {
        self.details = Some(d.into());
        self
    }

    pub fn action(mut self, label: impl Into<String>, a: Action) -> Note {
        self.action = Some((label.into(), a));
        self
    }

    /// "Couldn't open game.tzx: the file doesn't exist", with the path and
    /// the raw error in the details. `what` is the verb phrase ("open",
    /// "save the screenshot as").
    pub fn failed(what: &str, path: &Path, e: impl Display) -> Note {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.display().to_string());
        let raw = e.to_string();
        Note::error(format!("Couldn't {what} {name}: {}", plain(&raw)))
            .details(format!("{}\n{raw}", path.display()))
    }

    /// Words a raw error (anything that is not a file's) by the rules:
    /// `what` failed, the plain reason, the raw text in the details.
    pub fn wrap(what: &str, e: impl Display) -> Note {
        let raw = e.to_string();
        let reason = plain(&raw);
        let note = Note::error(format!("{what}: {reason}"));
        if reason == raw { note } else { note.details(raw) }
    }

    fn look(&self) -> Look {
        match self.level {
            Level::Error => Look::Error,
            Level::Warning => Look::Warn,
            Level::Info if self.ok => Look::Ok,
            Level::Info => Look::Info,
        }
    }

    /// How long its toast stays (None: until dismissed).
    fn lifetime(&self) -> Option<Duration> {
        match self.level {
            Level::Error => None,
            Level::Warning => Some(Duration::from_secs(10)),
            Level::Info => Some(Duration::from_secs(5)),
        }
    }
}

impl From<(Level, String)> for Note {
    fn from((level, text): (Level, String)) -> Note {
        Note::new(level, text)
    }
}

/// A raw error in plain words: the common OS errors by name, the rest
/// without their "(os error N)" tail.
pub fn plain(raw: &str) -> String {
    let lower = raw.to_ascii_lowercase();
    let known = [
        ("no such file or directory", "the file doesn't exist (moved or deleted?)"),
        ("cannot find the path", "the file doesn't exist (moved or deleted?)"),
        ("cannot find the file", "the file doesn't exist (moved or deleted?)"),
        ("permission denied", "no permission to use it"),
        ("access is denied", "no permission to use it"),
        ("is a directory", "it is a folder, not a file"),
        ("not a directory", "a part of the path is a file, not a folder"),
        ("no space left on device", "the disk is full"),
        ("read-only file system", "the disk is read-only"),
        ("file exists", "a file of that name exists"),
        ("stream did not contain valid utf-8", "it is not a text file"),
        ("invalid utf-8", "it is not a text file"),
        ("unexpected end of file", "the file is cut short"),
        ("failed to fill whole buffer", "the file is cut short"),
        ("connection refused", "nothing answers at that address"),
        ("timed out", "no answer in time"),
    ];
    if let Some((_, words)) = known.iter().find(|(k, _)| lower.contains(k)) {
        return (*words).to_string();
    }
    match raw.find(" (os error") {
        Some(i) => raw[..i].to_string(),
        None => raw.to_string(),
    }
}

struct Entry {
    note: Note,
    /// The time since start, "12:04".
    clock: String,
    /// The same message again (shown as "×N" instead of a new row).
    repeats: u32,
}

struct Toast {
    /// The entry's serial number.
    id: u64,
    /// When it came (egui's clock, seconds).
    at: f64,
}

/// The session's messages and the toasts on screen.
pub struct Messages {
    list: VecDeque<(u64, Entry)>,
    next: u64,
    toasts: VecDeque<Toast>,
    /// Not yet seen in the Messages tab, by level.
    unseen: [u32; 3],
    /// Show the details of these entries.
    open: std::collections::HashSet<u64>,
    /// The Messages tab is showing (new messages count as seen).
    pub showing: bool,
    /// egui's clock at the last frame (toasts time out by it: tests and
    /// headless runs have their own clock).
    now: f64,
}

impl Default for Messages {
    fn default() -> Messages {
        Messages {
            list: VecDeque::new(),
            next: 0,
            toasts: VecDeque::new(),
            unseen: [0; 3],
            open: Default::default(),
            showing: false,
            now: 0.0,
        }
    }
}

fn rank(l: Level) -> usize {
    match l {
        Level::Info => 0,
        Level::Warning => 1,
        Level::Error => 2,
    }
}

impl Messages {
    /// Add a message and show it as a toast.
    pub fn push(&mut self, note: Note) {
        if !self.showing {
            self.unseen[rank(note.level)] += 1;
        }
        // The same text again: count it on the last row, and show its toast
        // again.
        if let Some((id, e)) = self.list.back_mut()
            && e.note == note
        {
            e.repeats += 1;
            e.clock = clock();
            let id = *id;
            self.toasts.retain(|t| t.id != id);
            self.toasts.push_back(Toast { id, at: self.now });
            return;
        }
        let id = self.next;
        self.next += 1;
        self.list.push_back((id, Entry { note, clock: clock(), repeats: 1 }));
        while self.list.len() > KEEP {
            if let Some((old, _)) = self.list.pop_front() {
                self.toasts.retain(|t| t.id != old);
            }
        }
        self.toasts.push_back(Toast { id, at: self.now });
        while self.toasts.len() > TOASTS {
            self.toasts.pop_front();
        }
    }

    fn entry(&self, id: u64) -> Option<&Entry> {
        self.list.iter().find(|(i, _)| *i == id).map(|(_, e)| e)
    }

    /// Drop the toasts whose time is up; `now` is egui's clock.
    pub fn expire(&mut self, now: f64) {
        self.now = now;
        let list = &self.list;
        self.toasts.retain(|t| {
            let life = list.iter().find(|(i, _)| *i == t.id).and_then(|(_, e)| e.note.lifetime());
            life.is_none_or(|l| now - t.at < l.as_secs_f64())
        });
    }

    /// When a toast goes by itself.
    pub fn next_deadline(&self) -> Option<Instant> {
        self.toasts
            .iter()
            .filter_map(|t| self.entry(t.id).and_then(|e| e.note.lifetime()).map(|l| t.at + l.as_secs_f64()))
            .min_by(f64::total_cmp)
            .map(|at| Instant::now() + Duration::from_secs_f64((at - self.now).max(0.0)))
    }

    /// The messages (oldest first): level, text (tests).
    #[cfg(test)]
    pub fn texts(&self) -> Vec<(Level, String)> {
        self.list.iter().map(|(_, e)| (e.note.level, e.note.text.clone())).collect()
    }

    /// The toasts on screen (tests).
    #[cfg(test)]
    pub fn toast_count(&self) -> usize {
        self.toasts.len()
    }

    /// The status bar's counter: the worst unseen level and how many are
    /// unseen; or None when everything was seen.
    pub fn counter(&self) -> Option<(Level, u32)> {
        let total: u32 = self.unseen.iter().sum();
        if total == 0 {
            return None;
        }
        let worst = if self.unseen[2] > 0 {
            Level::Error
        } else if self.unseen[1] > 0 {
            Level::Warning
        } else {
            Level::Info
        };
        Some((worst, total))
    }

    pub fn mark_seen(&mut self) {
        self.unseen = [0; 3];
    }

    /// The toasts, at the bottom left of `area` (their buttons' actions go
    /// to `actions`). True when "Details" was clicked: show Messages.
    pub fn draw_toasts(&mut self, ctx: &egui::Context, area: egui::Rect, actions: &mut Vec<Action>) -> bool {
        if self.toasts.is_empty() {
            return false;
        }
        let mut dismiss = Vec::new();
        let mut open = false;
        egui::Area::new(egui::Id::unique("ferrite-toasts"))
            .fixed_pos(area.left_bottom() + egui::vec2(10.0, -10.0))
            .pivot(Align2::LEFT_BOTTOM)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                ui.set_max_width((area.width() - 20.0).clamp(200.0, 640.0));
                for t in &self.toasts {
                    let Some(e) = self.entry(t.id) else { continue };
                    let look = e.note.look();
                    egui::Frame::popup(ui.style()).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(look.icon()).color(look.color()).strong());
                            let text = if e.repeats > 1 {
                                format!("{} (×{})", e.note.text, e.repeats)
                            } else {
                                e.note.text.clone()
                            };
                            let color = if e.note.level == Level::Info { theme::TEXT_STRONG } else { look.color() };
                            ui.add(egui::Label::new(RichText::new(text).color(color)).wrap());
                            if let Some((label, a)) = &e.note.action
                                && ui.small_button(label).clicked()
                            {
                                actions.push(a.clone());
                                dismiss.push(t.id);
                            }
                            if e.note.details.is_some() && ui.small_button("Details").clicked() {
                                open = true;
                            }
                            if ui.small_button("✖").on_hover_text("Dismiss (it stays in Messages)").clicked() {
                                dismiss.push(t.id);
                            }
                        });
                    });
                }
            });
        self.toasts.retain(|t| !dismiss.contains(&t.id));
        open
    }

    /// The Messages tab.
    pub fn ui(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        self.mark_seen();
        ui.horizontal(|ui| {
            let n = self.list.len();
            ui.label(RichText::new(if n == 1 { "1 message".to_string() } else { format!("{n} messages") }).weak());
            if n > 0 && ui.button("Clear").on_hover_text("Empty the list (and the toasts)").clicked() {
                self.list.clear();
                self.toasts.clear();
                self.open.clear();
            }
        });
        ui.separator();
        if self.list.is_empty() {
            ui.label(
                RichText::new(
                    "Results, warnings and errors of this session gather here; the toasts \
                     at the bottom of the picture go, these stay.",
                )
                .weak(),
            );
            return;
        }
        egui::ScrollArea::vertical().auto_shrink([false, false]).stick_to_bottom(true).show(ui, |ui| {
            egui::Grid::new("messages").num_columns(3).striped(true).show(ui, |ui| {
                for (id, e) in &self.list {
                    let look = e.note.look();
                    ui.label(RichText::new(&e.clock).monospace().weak()).on_hover_text("Time since Ferrite started");
                    ui.label(RichText::new(look.icon()).color(look.color()));
                    ui.vertical(|ui| {
                        let text = if e.repeats > 1 {
                            format!("{} (×{})", e.note.text, e.repeats)
                        } else {
                            e.note.text.clone()
                        };
                        let color = if e.note.level == Level::Info { theme::TEXT_BODY } else { look.color() };
                        ui.add(egui::Label::new(RichText::new(text).color(color)).wrap());
                        let shown = self.open.contains(id);
                        if e.note.action.is_some() || e.note.details.is_some() {
                            ui.horizontal(|ui| {
                                if let Some((label, a)) = &e.note.action
                                    && ui.small_button(label).clicked()
                                {
                                    actions.push(a.clone());
                                }
                                if e.note.details.is_some()
                                    && ui.small_button(if shown { "Hide details" } else { "Details" }).clicked()
                                {
                                    if shown {
                                        self.open.remove(id);
                                    } else {
                                        self.open.insert(*id);
                                    }
                                }
                            });
                        }
                        if shown && let Some(d) = &e.note.details {
                            ui.add(egui::Label::new(RichText::new(d).monospace().weak()).wrap());
                        }
                    });
                    ui.end_row();
                }
            });
        });
    }
}

/// When a message came: the time since Ferrite started, "12:04" (or
/// "1:02:31" after an hour).
fn clock() -> String {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    let s = START.get_or_init(Instant::now).elapsed().as_secs();
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{:02}:{:02}", s / 60, s % 60) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::UiMode;
    use crate::script::Harness;

    /// Toasts show their icon; the error stays; the status bar counts the
    /// new messages and opens the list, where the raw error is a detail.
    #[test]
    fn messages_list_and_counter() {
        let mut h = Harness::new(UiMode::Studio);
        h.ui.note(Note::success("Saved snapshot.z80"));
        h.ui.toast(Level::Error, "/games/missing.tzx: No such file or directory (os error 2)");
        let failures = h.run(
            "wait 5\nexpect text \"missing.tzx: the file doesn't exist\"\nexpect no-text \"os error\"\n\
             expect text \"✔\"\nwait 300\nexpect no-text \"Saved snapshot.z80\"\n\
             expect text \"missing.tzx: the file doesn't exist\"\nclick \"✖ 2\"\nwait 5\nexpect visible messages\n\
             click \"Details\" 1\nwait 3\nexpect text \"os error 2\"\nexpect text \"Saved snapshot.z80\"",
            2000,
        );
        assert!(failures.is_empty(), "{failures:?}");
        assert_eq!(h.ui.messages.counter(), None, "seen in the tab");
    }

    #[test]
    fn errors_are_worded() {
        let n = Note::failed("open", Path::new("/games/x.tzx"), "No such file or directory (os error 2)");
        assert_eq!(n.text, "Couldn't open x.tzx: the file doesn't exist (moved or deleted?)");
        assert!(n.details.as_deref().unwrap().contains("os error 2"));
        assert!(!n.text.contains("os error"));
        assert_eq!(plain("Something odd (os error 99)"), "Something odd");
        assert_eq!(plain("bad header"), "bad header");
    }

    #[test]
    fn errors_stay_until_dismissed() {
        let mut m = Messages::default();
        m.push(Note::new(Level::Info, "Saved"));
        m.push(Note::warning("Slow"));
        m.push(Note::error("Broke"));
        assert_eq!(m.toast_count(), 3);
        m.expire(6.0);
        assert_eq!(m.toast_count(), 2, "info goes after 5 s");
        m.expire(3600.0);
        assert_eq!(m.toast_count(), 1, "the error stays");
        assert_eq!(m.texts().len(), 3, "all three stay in Messages");
        assert_eq!(m.counter(), Some((Level::Error, 3)));
        m.mark_seen();
        assert_eq!(m.counter(), None);
    }

    #[test]
    fn repeats_count_on_one_row() {
        let mut m = Messages::default();
        m.push(Note::error("Broke"));
        m.push(Note::error("Broke"));
        assert_eq!(m.texts().len(), 1);
        assert_eq!(m.toast_count(), 1);
        assert_eq!(m.counter(), Some((Level::Error, 2)));
    }
}
