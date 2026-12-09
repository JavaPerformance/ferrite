//! Time travel in the UI (docs/studio/S4.md): the timeline bar under the
//! picture and the Time travel tab (who changed a byte, replays).
//!
//! The timeline is thin and stays out of the way: in play mode it shows
//! only while Rewind is held, or when the pointer is at the bottom edge of
//! the picture; in the studio it sits on the picture's bottom edge. It has
//! a tick per keyframe and a shaped marker for loads (▲), resets and edits
//! (■), breakpoint hits (●), deaths (✖) and gaps or divergences (◆), each
//! with its words in the tooltip. Click or drag to go there.

use egui::{Align2, Color32, FontId, Rect, RichText, Sense, Stroke, StrokeKind, pos2, vec2};
use zx_history::{MarkKind, SearchKind};

use super::Action;
use super::theme;
use crate::emu::{Status, TravelCmd, TravelStatus};
use crate::symbols::Symbols;

/// What the time travel UI asks the app to do.
#[derive(Clone, Debug, PartialEq)]
pub enum TravelAct {
    Cmd(TravelCmd),
    /// File > Save replay… (a file dialog first).
    SaveReplay,
    /// File > Open replay…
    OpenReplay,
    /// File > Export > RZX from the history…
    ExportRzx,
    /// "Who last wrote this byte?" from a memory or source view: the
    /// search runs and the Time travel tab shows the answer.
    WhoWrote(u16),
    OpenWriterSource(std::path::PathBuf, usize),
    /// Something to tell the user (a variable that is not in memory...).
    Problem(String),
}

/// The timeline's height: thin, and when pointed at or dragged.
const THIN: f32 = 5.0;
const TALL: f32 = 16.0;
/// Play mode: the bar shows when the pointer is this close to the bottom.
const EDGE: f32 = 36.0;
/// ... and stays this long after.
const GRACE: f64 = 1.0;

#[derive(Default)]
pub struct TravelUi {
    pub open: bool,
    addr: String,
    kind: usize,
    count: String,
    value: String,
    error: Option<String>,
    visible_until: f64,
    dragging: bool,
    sent: Option<u64>,
}

/// A marker's shape (never colour alone, UX.md §12) and colour.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Shape {
    Triangle,
    Square,
    Circle,
    Cross,
    Diamond,
}

fn shape_of(kind: MarkKind) -> (Shape, Color32) {
    match kind {
        MarkKind::Load => (Shape::Triangle, theme::SKY),
        MarkKind::Reset | MarkKind::Edit | MarkKind::Restore | MarkKind::Model | MarkKind::Note => {
            (Shape::Square, theme::ORANGE)
        }
        MarkKind::BreakpointHit => (Shape::Circle, theme::VERMILION),
        MarkKind::Death => (Shape::Cross, theme::VERMILION),
        MarkKind::Gap | MarkKind::Diverged => (Shape::Diamond, theme::YELLOW),
    }
}

/// Paint a marker's shape, `r` its half size.
fn paint_marker(p: &egui::Painter, c: egui::Pos2, r: f32, kind: MarkKind) {
    let (shape, color) = shape_of(kind);
    let edge = Stroke::new(1.0, theme::BG_FIELD);
    match shape {
        Shape::Triangle => {
            let pts = vec![pos2(c.x, c.y - r), pos2(c.x + r, c.y + r), pos2(c.x - r, c.y + r)];
            p.add(egui::Shape::convex_polygon(pts, color, edge));
        }
        Shape::Square => {
            p.rect(Rect::from_center_size(c, vec2(1.6 * r, 1.6 * r)), 0.0, color, edge, StrokeKind::Outside);
        }
        Shape::Circle => {
            p.circle(c, r * 0.9, color, edge);
        }
        Shape::Cross => {
            let s = Stroke::new(2.0, color);
            p.line_segment([pos2(c.x - r, c.y - r), pos2(c.x + r, c.y + r)], s);
            p.line_segment([pos2(c.x - r, c.y + r), pos2(c.x + r, c.y - r)], s);
        }
        Shape::Diamond => {
            let pts = vec![pos2(c.x, c.y - r), pos2(c.x + r, c.y), pos2(c.x, c.y + r), pos2(c.x - r, c.y)];
            p.add(egui::Shape::convex_polygon(pts, color, edge));
        }
    }
}

/// A label on a dark chip (readable over any picture).
fn chip(p: &egui::Painter, at: egui::Pos2, align: Align2, text: String, font: &FontId) {
    let galley = p.layout_no_wrap(text, font.clone(), theme::TEXT_STRONG);
    let rect = align.anchor_size(at, galley.size()).expand2(vec2(4.0, 1.0));
    p.rect_filled(rect, 3.0, theme::BG_WINDOW.gamma_multiply(0.9));
    p.galley(rect.min + vec2(4.0, 1.0), galley, theme::TEXT_STRONG);
}

/// "1:02.4" from frames.
pub fn clock(frames: u64, hz: f64) -> String {
    let s = frames as f64 / hz.max(1.0);
    let m = (s / 60.0).floor();
    format!("{}:{:04.1}", m as u64, s - m * 60.0)
}

impl TravelUi {
    /// The timeline over the bottom of the picture.
    pub fn timeline(
        &mut self,
        ctx: &egui::Context,
        picture: Rect,
        studio: bool,
        st: &Status,
        actions: &mut Vec<Action>,
    ) {
        let Some(t) = st.travel.as_deref() else { return };
        let h = &t.history;
        if !h.recording || h.end <= h.start + 1 {
            return;
        }
        let now = ctx.input(|i| i.time);
        let pointer = ctx.pointer_latest_pos();
        let near = pointer.is_some_and(|p| {
            p.x >= picture.left() && p.x <= picture.right() && p.y <= picture.bottom() && p.y >= picture.bottom() - EDGE
        });
        if st.rewinding || near || self.dragging || t.scrubbing || h.replaying {
            self.visible_until = now + GRACE;
        }
        let show = studio || now < self.visible_until;
        if !show {
            return;
        }
        if !studio {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64((self.visible_until - now).max(0.0) + 0.02));
        }
        let tall = near || self.dragging || st.rewinding;
        let height = if tall { TALL } else { THIN };
        let left = picture.left() + 10.0;
        let right = picture.right() - 10.0;
        if right - left < 60.0 {
            return;
        }
        let bottom = picture.bottom() - 6.0;
        let bar = Rect::from_min_max(pos2(left, bottom - height), pos2(right, bottom));
        // The range shown: the history, and a dropped future after it.
        let last = h.dropped.map_or(h.end, |d| d.1.max(h.end));
        let span = (last - h.start).max(1) as f32;
        let x_of = |f: u64| left + (f.saturating_sub(h.start) as f32 / span) * (right - left);
        let f_of = |x: f32| h.start + (((x - left) / (right - left)).clamp(0.0, 1.0) * span).round() as u64;

        egui::Area::new(egui::Id::unique("time-travel-timeline"))
            .order(egui::Order::Foreground)
            .fixed_pos(pos2(left, bar.top() - 18.0))
            .show(ctx, |ui| {
                let hit = Rect::from_min_max(pos2(left, bar.top() - 14.0), pos2(right, bottom + 2.0));
                ui.set_min_size(hit.size() + vec2(0.0, 4.0));
                let r = ui.interact(hit, egui::Id::unique("time-travel-bar"), Sense::click_and_drag());
                r.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::Role::Slider, true, "Session timeline: click or drag to go back")
                });
                let p = ui.painter();
                p.rect_filled(bar.expand(1.0), 3.0, theme::BG_WINDOW.gamma_multiply(0.85));
                // Played so far (to the position).
                let x_pos = x_of(h.pos.frame);
                p.rect_filled(Rect::from_min_max(bar.min, pos2(x_pos, bar.bottom())), 2.0, theme::ACCENT);
                // Recorded beyond the position (the machine is in the past).
                if h.end > h.pos.frame {
                    p.rect_filled(
                        Rect::from_min_max(pos2(x_pos, bar.top()), pos2(x_of(h.end), bar.bottom())),
                        0.0,
                        theme::ACCENT.gamma_multiply(0.45),
                    );
                }
                // A dropped future: hatched.
                if let Some((a, b)) = h.dropped {
                    let (xa, xb) = (x_of(a), x_of(b));
                    let mut x = xa;
                    while x < xb {
                        p.line_segment(
                            [pos2(x, bar.bottom()), pos2((x + bar.height()).min(xb), bar.top())],
                            Stroke::new(1.0, theme::TEXT_WEAK),
                        );
                        x += 4.0;
                    }
                    p.rect_stroke(
                        Rect::from_min_max(pos2(xa, bar.top()), pos2(xb, bar.bottom())),
                        0.0,
                        Stroke::new(1.0, theme::TEXT_WEAK),
                        StrokeKind::Inside,
                    );
                }
                if tall {
                    // Keyframe ticks, when they do not merge.
                    let n = h.keyframes.len().max(1) as f32;
                    if (right - left) / n >= 3.0 {
                        for &k in &h.keyframes {
                            let x = x_of(k);
                            p.line_segment(
                                [pos2(x, bar.bottom() - 4.0), pos2(x, bar.bottom())],
                                Stroke::new(1.0, theme::TEXT_WEAK.gamma_multiply(0.7)),
                            );
                        }
                    }
                }
                // Segment starts (a load): a full-height line.
                for (f, _) in &h.segments {
                    if *f > h.start {
                        let x = x_of(*f);
                        p.line_segment([pos2(x, bar.top() - 2.0), pos2(x, bar.bottom())], Stroke::new(1.5, theme::SKY));
                    }
                }
                // Markers above the bar.
                let font = FontId::proportional(11.0);
                let mut last_x = f32::NEG_INFINITY;
                for m in &h.markers {
                    let x = x_of(m.frame);
                    if x - last_x < 6.0 {
                        continue;
                    }
                    last_x = x;
                    paint_marker(p, pos2(x, bar.top() - 5.0), 4.0, m.kind);
                }
                // The position.
                p.line_segment(
                    [pos2(x_pos, bar.top() - 3.0), pos2(x_pos, bar.bottom() + 2.0)],
                    Stroke::new(2.0, theme::TEXT_STRONG),
                );
                if tall {
                    let label = format!("{} / {}", clock(h.pos.frame - h.start.min(h.pos.frame), h.frame_hz), clock(h.end - h.start, h.frame_hz));
                    chip(p, pos2(right, bar.top() - 3.0), Align2::RIGHT_BOTTOM, label, &font);
                }
                if let Some(name) = &t.replay_file {
                    chip(p, pos2(left, bar.top() - 3.0), Align2::LEFT_BOTTOM, format!("▶ Replay {name}: your input is ignored"), &font);
                }

                // Hover: where, and the nearest marker.
                if let Some(pp) = r.hover_pos() {
                    let f = f_of(pp.x);
                    let mut tip = format!("{} (frame {f})", clock(f - h.start.min(f), h.frame_hz));
                    if let Some(m) = h.markers.iter().filter(|m| (x_of(m.frame) - pp.x).abs() <= 5.0).last() {
                        tip.push_str(&format!("\n{}: {}", m.kind.label(), m.label));
                    }
                    if let Some((a, b)) = h.dropped
                        && f >= a
                        && f <= b
                    {
                        tip.push_str("\nDropped when you played on from the past (Time travel tab: Undo the drop)");
                    } else {
                        tip.push_str("\nClick or drag to go there");
                    }
                    r.clone().on_hover_text(tip);
                }
                // Click or drag: go there (once per position).
                if r.dragged() || r.clicked() || r.drag_started() {
                    self.dragging = r.dragged();
                    if let Some(pp) = r.interact_pointer_pos() {
                        let f = f_of(pp.x).min(h.end);
                        if self.sent != Some(f) {
                            self.sent = Some(f);
                            actions.push(Action::Travel(TravelAct::Cmd(TravelCmd::Seek(f))));
                        }
                    }
                }
                if r.drag_stopped() || r.clicked() {
                    self.dragging = false;
                    self.sent = None;
                    actions.push(Action::Travel(TravelAct::Cmd(TravelCmd::ScrubEnd)));
                }
            });
    }

    /// The Time travel tab.
    pub fn tab_ui(&mut self, ui: &mut egui::Ui, st: &Status, symbols: &Symbols, actions: &mut Vec<Action>) {
        let Some(t) = st.travel.as_deref() else {
            empty(ui, actions);
            return;
        };
        if !t.on || !t.history.recording {
            empty(ui, actions);
            return;
        }
        let h = &t.history;
        let cmd = |a: &mut Vec<Action>, c: TravelCmd| a.push(Action::Travel(TravelAct::Cmd(c)));
        // Toolbar: going back, taking over, files.
        ui.horizontal_wrapped(|ui| {
            let stopped = st.debug_stopped || st.paused;
            if ui
                .add_enabled(h.end > h.start, egui::Button::new("⏪ Reverse continue"))
                .on_hover_text("Back to the previous breakpoint or watchpoint hit (Alt+F5)")
                .clicked()
            {
                cmd(actions, TravelCmd::ReverseContinue);
            }
            if ui.add_enabled(stopped, egui::Button::new("◀ Back")).on_hover_text("Back one instruction (Alt+F11)").clicked() {
                cmd(actions, TravelCmd::StepBack);
            }
            if ui
                .add_enabled(stopped, egui::Button::new("◀ Back over"))
                .on_hover_text("Back one instruction, over calls and interrupts (Alt+F10)")
                .clicked()
            {
                cmd(actions, TravelCmd::StepBackOver);
            }
            ui.add_space(theme::SPACE_L);
            if h.replaying || t.replay_file.is_some() {
                if ui
                    .button(RichText::new("▶ Take over").strong())
                    .on_hover_text("Play on from here with your input; the rest of the recording is kept for one undo")
                    .clicked()
                {
                    cmd(actions, TravelCmd::TakeOver);
                }
            }
            if let Some((a, b)) = h.dropped
                && ui
                    .button("↩ Undo the drop")
                    .on_hover_text(format!(
                        "Put back what was dropped when you played on from {} ({} of play)",
                        clock(a - h.start.min(a), h.frame_hz),
                        clock(b - a, h.frame_hz)
                    ))
                    .clicked()
            {
                cmd(actions, TravelCmd::UndoDrop);
            }
            ui.add_space(theme::SPACE_L);
            if ui.button("💾 Save replay…").on_hover_text("This program's session as a small replay file (.fzr)").clicked() {
                actions.push(Action::Travel(TravelAct::SaveReplay));
            }
            if ui.button("📂 Open replay…").clicked() {
                actions.push(Action::Travel(TravelAct::OpenReplay));
            }
            if ui.button("📤 Export RZX…").on_hover_text("This program's session as an RZX input recording").clicked() {
                actions.push(Action::Travel(TravelAct::ExportRzx));
            }
            if ui
                .button("🗑 Forget")
                .on_hover_text("Forget the history: it starts again from here (frees its memory)")
                .clicked()
            {
                cmd(actions, TravelCmd::Clear);
            }
        });
        // Context line.
        let mb = |b: usize| b as f64 / (1024.0 * 1024.0);
        let mut line = format!(
            "At {} of {} · {} keyframes · {:.1} MB of {:.0} MB",
            clock(h.pos.frame - h.start.min(h.pos.frame), h.frame_hz),
            clock(h.end - h.start, h.frame_hz),
            h.keyframes.len(),
            mb(h.bytes),
            mb(h.budget)
        );
        if h.segments.len() > 1 {
            line.push_str(&format!(" · {} programs", h.segments.len()));
        }
        if h.replaying {
            line.push_str(" · following the recording");
        }
        ui.label(RichText::new(line).small().color(theme::TEXT_WEAK));
        if let Some(f) = h.diverged {
            ui.label(theme::status_text(
                theme::Status::Warn,
                format!("The replay differs from the recording from frame {f} ({})", clock(f, h.frame_hz)),
            ));
        }
        if let Some((what, p)) = &t.busy {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.add(egui::ProgressBar::new(*p).desired_width(200.0).text(what.as_str()));
                if ui.button("Cancel").clicked() {
                    cmd(actions, TravelCmd::CancelSearch);
                }
            });
        }
        ui.add_space(theme::SPACE_M);

        // Who changed a byte?
        ui.label(RichText::new("Who changed a byte?").strong());
        ui.horizontal_wrapped(|ui| {
            ui.label("Address");
            let r = ui.add(egui::TextEdit::singleline(&mut self.addr).hint_text("$5C78, 23672 or a label").desired_width(150.0));
            egui::ComboBox::from_id_salt("travel-kind").selected_text(["Last write", "Last writes", "Became"][self.kind.min(2)]).show_ui(
                ui,
                |ui| {
                    ui.selectable_value(&mut self.kind, 0, "Last write");
                    ui.selectable_value(&mut self.kind, 1, "Last writes");
                    ui.selectable_value(&mut self.kind, 2, "Became");
                },
            );
            match self.kind {
                1 => {
                    ui.add(egui::TextEdit::singleline(&mut self.count).hint_text("10").desired_width(40.0));
                }
                2 => {
                    ui.add(egui::TextEdit::singleline(&mut self.value).hint_text("$FF or 255").desired_width(70.0));
                }
                _ => {}
            }
            let go = ui.add_enabled(t.busy.is_none(), egui::Button::new("🔍 Search")).clicked()
                || (r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)));
            if go {
                self.error = None;
                match symbols.parse_address(self.addr.trim()) {
                    None => self.error = Some("Give an address: $5C78, 23672 or a label".into()),
                    Some(addr) => {
                        let kind = match self.kind {
                            1 => SearchKind::Writes(self.count.trim().parse().unwrap_or(10).clamp(1, 1000)),
                            2 => match crate::symbols::parse_number(self.value.trim(), 10) {
                                Some(v) if v <= 255 => SearchKind::Became(v as u8),
                                _ => {
                                    self.error = Some("Give the value as a byte: $FF or 255".into());
                                    SearchKind::LastWrite
                                }
                            },
                            _ => SearchKind::LastWrite,
                        };
                        if self.error.is_none() {
                            cmd(actions, TravelCmd::Search { kind, addr });
                        }
                    }
                }
            }
        });
        if let Some(e) = &self.error {
            ui.label(theme::status_text(theme::Status::Warn, e));
        }
        if let Some(s) = &t.search {
            search_results(ui, t, s, actions);
        }
        ui.add_space(theme::SPACE_M);
        egui::CollapsingHeader::new(RichText::new(format!("Markers ({})", h.markers.len())).strong())
            .id_salt("travel-markers")
            .show(ui, |ui| {
                egui::ScrollArea::vertical().max_height(180.0).id_salt("travel-markers-list").show(ui, |ui| {
                    for m in h.markers.iter().rev() {
                        ui.horizontal(|ui| {
                            let (r, _) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
                            paint_marker(ui.painter(), r.center(), 5.0, m.kind);
                            let text = format!("{}  {}: {}", clock(m.frame - h.start.min(m.frame), h.frame_hz), m.kind.label(), m.label);
                            if ui.link(text).on_hover_text("Go there").clicked() {
                                cmd(actions, TravelCmd::Seek(m.frame));
                                cmd(actions, TravelCmd::ScrubEnd);
                            }
                        });
                    }
                });
            });
    }

    /// Prefill the search (from "Who last wrote this byte?" elsewhere).
    pub fn ask(&mut self, addr: u16) {
        self.addr = format!("${addr:04X}");
        self.kind = 0;
    }
}

fn empty(ui: &mut egui::Ui, actions: &mut Vec<Action>) {
    ui.add_space(theme::SPACE_XL);
    ui.label("⏪ The session history keeps everything that happened since the program was loaded, so you can go back to any moment, step backwards in the debugger and find who changed a byte.");
    ui.label("It runs while Rewind is on (Machine menu), outside netplay and RZX recording.");
    ui.add_space(theme::SPACE_M);
    if ui.button("📂 Open replay…").clicked() {
        actions.push(Action::Travel(TravelAct::OpenReplay));
    }
}

fn search_results(ui: &mut egui::Ui, _t: &TravelStatus, s: &crate::emu::SearchView, actions: &mut Vec<Action>) {
    let what = match (s.kind, s.screen_bank) {
        (SearchKind::LastWrite, Some(bank)) => format!("Last write to screen bank {bank}, offset ${:04X}", s.addr - 0x4000),
        (SearchKind::LastWrite, _) => format!("Last write to ${:04X}", s.addr),
        (SearchKind::Writes(n), _) => format!("Last {n} writes to ${:04X}", s.addr),
        (SearchKind::Became(v), _) => format!("When ${:04X} became ${v:02X}", s.addr),
        (SearchKind::Stop, _) => "Previous stop".into(),
    };
    ui.add_space(theme::SPACE_S);
    ui.label(RichText::new(what).strong());
    if let Some(e) = &s.error {
        ui.label(theme::status_text(theme::Status::Warn, e));
        return;
    }
    if !s.done {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label("Searching the history…");
        });
        return;
    }
    if s.hits.is_empty() {
        ui.label("Nothing changed it in this part of the history.");
        return;
    }
    egui::Grid::new("travel-hits").striped(true).num_columns(5).show(ui, |ui| {
        ui.label(RichText::new("When").strong());
        ui.label(RichText::new("What").strong());
        ui.label(RichText::new("Old, new").strong());
        ui.label(RichText::new("Source").strong());
        ui.label("");
        ui.end_row();
        for (i, h) in s.hits.iter().enumerate() {
            ui.label(RichText::new(&h.when).monospace());
            ui.label(&h.what);
            ui.label(RichText::new(format!("${:02X} → ${:02X}", h.old, h.new)).monospace());
            if let Some((file, line)) = h.source.as_deref().and_then(|s| s.rsplit_once(':'))
                && let Ok(line) = line.parse()
            {
                if ui.link(h.source.as_deref().unwrap_or_default()).on_hover_text("Open the instruction’s source line in the project editor").clicked() {
                    actions.push(Action::Travel(TravelAct::OpenWriterSource(file.into(), line)));
                }
            } else {
                ui.label("–");
            }
            if ui.button("Go").on_hover_text("The machine stops just after this write (debugger)").clicked() {
                actions.push(Action::Travel(TravelAct::Cmd(TravelCmd::GoToHit(i))));
            }
            ui.end_row();
        }
    });
}

// ---- "Who last wrote this?" menus (the memory and source views) ----

const ASK_VAR: &str = "travel-who-wrote-var";

/// The memory view's byte: a right-click menu.
pub fn byte_menu(r: &egui::Response, addr: u16, actions: &mut Vec<Action>) {
    r.context_menu(|ui| {
        if ui.button(format!("⏪ Who last wrote ${addr:04X}?")).on_hover_text("Search the session history (Time travel tab)").clicked() {
            actions.push(Action::Travel(TravelAct::WhoWrote(addr)));
            ui.close();
        }
    });
}

/// A variable in the Source tab (a local, a global, a watch): a
/// right-click menu; the Source tab resolves the name where the machine
/// is stopped.
pub fn var_menu(r: &egui::Response, name: &str) {
    r.context_menu(|ui| {
        if ui.button(format!("⏪ Who last wrote {name}?")).on_hover_text("Search the session history (Time travel tab)").clicked() {
            ui.ctx().data_mut(|m| m.insert_temp(egui::Id::unique(ASK_VAR), name.to_string()));
            ui.close();
        }
    });
}

/// The variable under the mouse on a source line (when right-clicked
/// there): remembered for the line's menu.
pub fn hovered_var(r: &egui::Response, name: &str) {
    if r.secondary_clicked() {
        let pass = r.ctx.cumulative_pass_nr();
        r.ctx.data_mut(|m| m.insert_temp(r.id.with(ASK_VAR), (name.to_string(), pass)));
    }
}

/// A source line's right-click menu: who wrote the variable that was
/// under the mouse.
pub fn line_menu(r: &egui::Response) {
    let key = r.id.with(ASK_VAR);
    let stored: Option<(String, u64)> = r.ctx.data(|m| m.get_temp(key));
    if r.secondary_clicked() && stored.as_ref().is_none_or(|s| s.1 != r.ctx.cumulative_pass_nr()) {
        // Right-clicked off a variable.
        r.ctx.data_mut(|m| m.remove::<(String, u64)>(key));
        return;
    }
    if let Some((name, _)) = stored {
        var_menu(r, &name);
    }
}

/// The variable asked about (once).
pub fn take_var_request(ctx: &egui::Context) -> Option<String> {
    ctx.data_mut(|m| m.remove_temp::<String>(egui::Id::unique(ASK_VAR)))
}

/// The Debugger tab's toolbar: the history's backwards buttons (only
/// while the session history runs).
pub fn debugger_buttons(ui: &mut egui::Ui, st: &Status, actions: &mut Vec<Action>) {
    let Some(t) = st.travel.as_deref().filter(|t| t.on && t.history.recording) else { return };
    let cmd = |a: &mut Vec<Action>, c: TravelCmd| a.push(Action::Travel(TravelAct::Cmd(c)));
    if ui
        .button("◀ Over")
        .on_hover_text(super::keys::with_key("Back one instruction, over calls and interrupts", super::keys::Command::StepBackOver))
        .clicked()
    {
        cmd(actions, TravelCmd::StepBackOver);
    }
    let busy = t.busy.is_some();
    if ui
        .add_enabled(!busy, egui::Button::new("⏪ Reverse"))
        .on_hover_text(super::keys::with_key(
            "Reverse continue: back to the previous breakpoint or watchpoint hit in the session history",
            super::keys::Command::ReverseContinue,
        ))
        .clicked()
    {
        cmd(actions, TravelCmd::ReverseContinue);
    }
    if let Some((what, p)) = &t.busy {
        ui.add(egui::ProgressBar::new(*p).desired_width(80.0).text(what.as_str()));
        if ui.small_button("✖").on_hover_text("Cancel").clicked() {
            cmd(actions, TravelCmd::CancelSearch);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zx_history::{HistoryStatus, MarkerInfo};

    fn status(rewinding: bool) -> Status {
        let history = HistoryStatus {
            recording: true,
            start: 0,
            end: 3000,
            pos: Pos::frame(3000),
            frame_hz: 50.0,
            keyframes: (0..60).map(|k| k * 50).collect(),
            markers: vec![
                MarkerInfo { frame: 0, kind: MarkKind::Load, label: "game.tap".into() },
                MarkerInfo { frame: 1500, kind: MarkKind::BreakpointHit, label: "Breakpoint at $8000".into() },
            ],
            segments: vec![(0, "game.tap".into())],
            budget: 256 << 20,
            ..Default::default()
        };
        let t = TravelStatus { on: true, history, ..Default::default() };
        Status { travel: Some(Arc::new(t)), rewinding, ..Status::default() }
    }

    /// One frame of the timeline over a 640x480 picture at 0,0.
    fn frame(ui: &mut TravelUi, ctx: &egui::Context, st: &Status, studio: bool, events: Vec<egui::Event>, t: f64) -> (Vec<Action>, usize) {
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(640.0, 480.0))),
            time: Some(t),
            events,
            ..Default::default()
        };
        let mut actions = Vec::new();
        let mut out = ctx.run_ui(raw, |root| {
            let picture = root.max_rect();
            ui.timeline(root.ctx(), picture, studio, st, &mut actions);
        });
        out.textures_delta.clear();
        (actions, out.shapes.len())
    }

    use std::sync::Arc;
    use zx_history::Pos;

    #[test]
    fn play_mode_shows_the_bar_only_when_asked() {
        let ctx = egui::Context::default();
        let mut ui = TravelUi::default();
        let idle = status(false);
        let (_, n) = frame(&mut ui, &ctx, &idle, false, vec![], 0.0);
        assert_eq!(n, 0, "play mode, no pointer, not rewinding: nothing drawn");
        let (_, n) = frame(&mut ui, &ctx, &status(true), false, vec![], 0.1);
        assert!(n > 0, "rewinding shows it");
        // ... and it fades a second after.
        let (_, n) = frame(&mut ui, &ctx, &idle, false, vec![], 1.5);
        assert_eq!(n, 0);
        // The pointer at the bottom edge shows it.
        let (_, n) = frame(&mut ui, &ctx, &idle, false, vec![egui::Event::PointerMoved(pos2(320.0, 470.0))], 2.0);
        let (_, n2) = frame(&mut ui, &ctx, &idle, false, vec![], 2.02);
        assert!(n > 0 || n2 > 0, "hover at the bottom edge shows it");
        let mut studio = TravelUi::default();
        let ctx2 = egui::Context::default();
        let (_, n) = frame(&mut studio, &ctx2, &idle, true, vec![], 0.0);
        assert!(n > 0, "the studio always shows it");
    }

    #[test]
    fn a_click_on_the_bar_seeks_there() {
        let ctx = egui::Context::default();
        let mut ui = TravelUi::default();
        let st = status(false);
        let _ = frame(&mut ui, &ctx, &st, true, vec![], 0.0);
        // The middle of the bar (10 points in from each side; bottom - 6).
        let at = pos2(320.0, 480.0 - 6.0 - THIN / 2.0);
        let press = egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: Default::default(),
        };
        let release = egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: Default::default(),
        };
        let _ = frame(&mut ui, &ctx, &st, true, vec![egui::Event::PointerMoved(at)], 0.1);
        let (a1, _) = frame(&mut ui, &ctx, &st, true, vec![press], 0.2);
        let (a2, _) = frame(&mut ui, &ctx, &st, true, vec![release], 0.25);
        let all: Vec<Action> = a1.into_iter().chain(a2).collect();
        let seek = all.iter().find_map(|a| match a {
            Action::Travel(TravelAct::Cmd(TravelCmd::Seek(f))) => Some(*f),
            _ => None,
        });
        let f = seek.expect("a seek");
        assert!((1400..=1600).contains(&f), "the middle of 60 s is about frame 1500, got {f}");
        assert!(all.contains(&Action::Travel(TravelAct::Cmd(TravelCmd::ScrubEnd))), "{all:?}");
    }

    #[test]
    fn clock_text() {
        assert_eq!(clock(0, 50.0), "0:00.0");
        assert_eq!(clock(3125, 50.0), "1:02.5");
    }
}
