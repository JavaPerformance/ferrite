//! The frame timeline (docs/studio/PERF.md §4): recent frames, one strip
//! each across its T-states (top border, picture, bottom border), showing
//! where the CPU was busy, halted, slowed by contention or in the
//! interrupt, with the frame's events marked: the interrupt, screen flips,
//! border, beeper and AY writes, the Kit's update start and end, and its
//! scheduler's tasks, coloured by name. Hovering or clicking a point names
//! the routine there (symbols) and its source line (the build's debug info).

use std::sync::Arc;

use egui::{Color32, Pos2, Rect, RichText, Sense, Stroke, pos2, vec2};
use zx::{PERF_BIN_T, PerfFrame, PerfKind};

use crate::perf::{PerfStatus, Probes, thousands};
use crate::symbols::Symbols;

/// Strips shown at once.
const ROWS: usize = 10;
const STRIP_H: f32 = 16.0;
const TASK_H: f32 = 4.0;
const ROW_GAP: f32 = 3.0;
const LABEL_W: f32 = 64.0;

// The categories (UX.md §12.4: the chart palette, and shapes where there
// are more than four): spans are colours, contention is also hatched;
// marks are lines with their own shapes (▼ the interrupt and the update's
// end at the top, ▲ the update's start at the bottom, ticks for sound).
use crate::ui::theme;
pub const BUSY: Color32 = theme::SKY;
pub const CONTENDED: Color32 = theme::ORANGE;
const HALTED: Color32 = theme::BLUE;
/// The Kit's deliberate wait (fr_update: the update is done).
const WAIT: Color32 = Color32::from_rgb(85, 88, 96);
const ISR: Color32 = theme::PURPLE;
const FLIP: Color32 = theme::YELLOW;
const UPDATE_START: Color32 = theme::BLUISH_GREEN;
const UPDATE_END: Color32 = theme::VERMILION;
const AY: Color32 = Color32::WHITE;
const BEEPER: Color32 = theme::YELLOW;
/// A beam race (an × at its T-state).
const RACE: Color32 = Color32::from_rgb(255, 70, 170);

/// The Spectrum's border colours.
const BORDER: [Color32; 8] = [
    Color32::from_rgb(40, 40, 40),
    Color32::from_rgb(0, 0, 216),
    Color32::from_rgb(216, 0, 0),
    Color32::from_rgb(216, 0, 216),
    Color32::from_rgb(0, 216, 0),
    Color32::from_rgb(0, 216, 216),
    Color32::from_rgb(216, 216, 0),
    Color32::from_rgb(216, 216, 216),
];

/// A task's colour, from its name (the same task keeps its colour).
pub fn task_color(name: &str) -> Color32 {
    let h = name.bytes().fold(0x811c_9dc5u32, |h, b| (h ^ b as u32).wrapping_mul(0x0100_0193));
    egui::ecolor::Hsva::new((h % 360) as f32 / 360.0, 0.6, 0.95, 1.0).into()
}

#[derive(Default)]
pub struct Timeline {
    /// The frames shown while not live (scrolled back, or a point picked).
    frozen: Option<Vec<Arc<PerfFrame>>>,
    /// Strips scrolled back from the newest.
    back: usize,
    /// The point picked: frame and T-state.
    picked: Option<(u64, u32)>,
    /// Pick a point in the newest frame's update when frames come
    /// (`--open-window timeline-pick`, for visual tests).
    pub pick_soon: bool,
}

/// What was going on at a point of a frame.
struct Point {
    t: u32,
    line: u32,
    region: &'static str,
    state: String,
    pc: Option<u16>,
}

fn region(f: &PerfFrame, t: u32) -> &'static str {
    let paper_end = f.paper_t + 192 * f.line_t;
    if t < f.paper_t {
        "top border"
    } else if t < paper_end {
        "picture"
    } else {
        "bottom border"
    }
}

/// The Kit's waits in `f` (from `fr_update` to `fr_update.go`), given
/// whether it was waiting when the frame began; and whether it still is
/// at the end.
fn wait_spans(f: &PerfFrame, probes: &Probes, mut waiting: bool) -> (Vec<(u32, u32)>, bool) {
    let mut spans = Vec::new();
    let mut from = 0;
    for e in f.events.iter().filter(|e| e.kind == PerfKind::Probe) {
        if Some(e.a) == probes.update_end && !waiting {
            waiting = true;
            from = e.t;
        } else if Some(e.a) == probes.update_start && waiting {
            waiting = false;
            spans.push((from, e.t));
        }
    }
    if waiting {
        spans.push((from, f.total));
    }
    (spans, waiting)
}

fn in_spans(spans: &[(u32, u32)], t: u32) -> bool {
    spans.iter().any(|&(a, b)| t >= a && t < b)
}

fn point(f: &PerfFrame, t: u32, waits: &[(u32, u32)]) -> Point {
    let i = ((t / PERF_BIN_T) as usize).min(f.bins.len().saturating_sub(1));
    let state = match f.bins.get(i) {
        Some(b) if b.isr > 0 => format!("in the interrupt routine ({} of {} T)", b.isr, b.busy + b.halted),
        Some(b) if b.halted > b.busy => "halted (waiting for the interrupt)".into(),
        Some(_) if in_spans(waits, t) => "waiting in fr_update (the update is done)".into(),
        Some(b) if b.contended > 0 => format!("busy, {} T lost to contention", b.contended),
        Some(b) if b.busy > 0 => "busy".into(),
        _ => "not recorded".into(),
    };
    // The PC of the instruction running then: this bin's, else the last
    // instruction that started before it.
    let pc = f.bins[..=i.min(f.bins.len().saturating_sub(1))].iter().rev().take(64).find(|b| b.has_pc).map(|b| b.pc);
    Point { t, line: t / f.line_t.max(1), region: region(f, t), state, pc }
}

/// The events within `[t0, t1)`, named.
fn events_near(f: &PerfFrame, t0: u32, t1: u32, probes: &Probes, symbols: &Symbols) -> Vec<String> {
    let mut out = Vec::new();
    for e in f.events.iter().filter(|e| e.t >= t0 && e.t < t1) {
        let s = match e.kind {
            PerfKind::Int => format!("interrupt (from {})", symbols.describe(e.a)),
            PerfKind::IntEnd => "the interrupt routine returns".into(),
            PerfKind::Flip => format!("screen flip to {}", if e.a == 1 { "bank 7" } else { "bank 5" }),
            PerfKind::Paging => format!("paging {}", crate::ui::fmt::byte(e.b as u8)),
            PerfKind::Border => format!("border {}", e.a),
            PerfKind::Beeper => "beeper".into(),
            PerfKind::Ay => format!("AY R{} = {}", e.a, crate::ui::fmt::byte(e.b as u8)),
            PerfKind::Race => format!("beam race: ${:04X} written as line {} is drawn", 0x4000 + e.a, e.b),
            PerfKind::Probe if Some(e.a) == probes.update_start => "update starts".into(),
            PerfKind::Probe if Some(e.a) == probes.update_end => "update ends (the wait begins)".into(),
            PerfKind::Probe if Some(e.a) == probes.task_call => format!("task {} called", symbols.describe(e.b)),
            PerfKind::Probe => "task returns".into(),
        };
        if !out.contains(&s) {
            out.push(s);
        }
        if out.len() >= 6 {
            out.push("…".into());
            break;
        }
    }
    out
}

impl Timeline {
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        p: &PerfStatus,
        symbols: &Symbols,
        source: &dyn Fn(u16) -> Option<String>,
        open: &dyn Fn(u16) -> Option<(std::path::PathBuf, usize)>,
        actions: &mut Vec<crate::ui::Action>,
    ) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Frame timeline").strong());
            let live = self.frozen.is_none();
            if ui.selectable_label(live, "Live").on_hover_text("Follow the newest frames").clicked() {
                self.frozen = None;
                self.back = 0;
                self.picked = None;
            }
            if ui.button("◀ Older").clicked() {
                self.freeze(p);
                self.back += ROWS / 2;
            }
            if ui.button("Newer ▶").clicked() {
                self.back = self.back.saturating_sub(ROWS / 2);
            }
        });
        let probe = |f: &PerfFrame, a: Option<u16>| {
            f.events.iter().find(|e| e.kind == PerfKind::Probe && a.is_some() && Some(e.a) == a).map(|e| e.t)
        };
        let kit = p.probes.update_start.is_some();
        // (Once the game runs: Kit updates, else frames that halt, else
        // after 12 s.)
        let running = |f: &PerfFrame| {
            if kit {
                p.frames.iter().filter(|f| probe(f, p.probes.update_start).is_some()).count() >= 2 * ROWS
                    && probe(f, p.probes.update_start).is_some()
            } else {
                p.frames.iter().rev().take(ROWS).all(|f| f.halted > 0) || f.frame >= 600
            }
        };
        if self.pick_soon
            && p.frames.len() >= crate::perf::TIMELINE_FRAMES
            && let Some(f) = p.frames.last()
            && running(f)
        {
            // The first task's run, else the update's start, else just
            // after the interrupt routine, else mid-frame.
            let int_end = f.events.iter().find(|e| e.kind == PerfKind::IntEnd).map(|e| e.t + 60);
            let t = probe(f, p.probes.task_call)
                .or(probe(f, p.probes.update_start))
                .map(|t| t + 400)
                .or(int_end)
                .unwrap_or(f.total / 2);
            self.pick_soon = false;
            self.freeze(p);
            self.picked = Some((f.frame, t.min(f.total - 1)));
        }
        let frames: &[Arc<PerfFrame>] = self.frozen.as_deref().unwrap_or(&p.frames);
        if frames.is_empty() {
            ui.label(RichText::new("No frames recorded yet (turbo and RZX playback are not recorded).").weak());
            return;
        }
        let max_back = frames.len().saturating_sub(ROWS);
        self.back = self.back.min(max_back);
        let end = frames.len() - self.back;
        let start = end.saturating_sub(ROWS);
        let shown: Vec<Arc<PerfFrame>> = frames[start..end].to_vec();
        // The Kit's waits, carried from frame to frame.
        let mut waiting = false;
        let mut waits: Vec<Vec<(u32, u32)>> = Vec::with_capacity(shown.len());
        for (i, f) in frames[..end].iter().enumerate() {
            if i > 0 && frames[i - 1].frame + 1 != f.frame {
                waiting = false;
            }
            let (spans, w) = wait_spans(f, &p.probes, waiting);
            waiting = w;
            if i >= start {
                waits.push(spans);
            }
        }
        ui.label(
            RichText::new(format!(
                "frames #{} to #{} ({} kept); scroll over the strips for older frames, click a point to keep it",
                shown[0].frame,
                shown[shown.len() - 1].frame,
                frames.len()
            ))
            .small()
            .weak(),
        );
        legend(ui);

        let width = ui.available_width().clamp(240.0, 900.0);
        let strip_w = width - LABEL_W;
        let first = &shown[0];
        // The ruler: the beam's regions.
        let (ruler, _) = ui.allocate_exact_size(vec2(width, 14.0), Sense::hover());
        let x_of = |t: u32, total: u32| ruler.min.x + LABEL_W + strip_w * t as f32 / total.max(1) as f32;
        {
            let pt = ui.painter();
            let paper_end = first.paper_t + 192 * first.line_t;
            for (a, b, name, c) in [
                (0, first.paper_t, "top border", Color32::from_gray(55)),
                (first.paper_t, paper_end, "picture", Color32::from_gray(85)),
                (paper_end, first.total, "bottom border", Color32::from_gray(55)),
            ] {
                let r = Rect::from_min_max(
                    pos2(x_of(a, first.total), ruler.min.y),
                    pos2(x_of(b, first.total), ruler.max.y),
                );
                pt.rect_filled(r, 0.0, c);
                pt.text(
                    r.center(),
                    egui::Align2::CENTER_CENTER,
                    name,
                    egui::FontId::proportional(theme::MIN_TEXT),
                    Color32::WHITE,
                );
            }
        }
        let rows_h = shown.len() as f32 * (STRIP_H + TASK_H + ROW_GAP);
        let (area, resp) = ui.allocate_exact_size(vec2(width, rows_h), Sense::click());
        // U1-12: the rows in words, for a screen reader (they are painted).
        resp.widget_info(|| {
            let rows: Vec<String> = shown
                .iter()
                .zip(&waits)
                .map(|(f, w)| {
                    let wait: u32 = w.iter().map(|(a, b)| b.saturating_sub(*a)).sum();
                    let busy = 100.0 * (1.0 - f64::from(wait) / f64::from(f.total.max(1)));
                    format!("#{} busy {}", f.frame, crate::ui::fmt::percent(busy.round()))
                })
                .collect();
            egui::WidgetInfo::labeled(egui::Role::Figure, true, format!("Frame timeline: {}", rows.join("; ")))
        });
        let scroll = ui.input(|i| i.smooth_scroll_delta.y);
        if resp.hovered() && scroll.abs() > 0.5 {
            self.freeze(p);
            let steps = (scroll / 20.0).round() as i64;
            let steps = if steps == 0 { scroll.signum() as i64 } else { steps };
            self.back = (self.back as i64 + steps).clamp(0, max_back as i64) as usize;
        }
        let painter = ui.painter_at(area);
        let mut hovered: Option<(usize, u32)> = None;
        for (row, f) in shown.iter().enumerate() {
            let y = area.min.y + row as f32 * (STRIP_H + TASK_H + ROW_GAP);
            let strip = Rect::from_min_size(pos2(area.min.x + LABEL_W, y), vec2(strip_w, STRIP_H));
            painter.text(
                pos2(area.min.x, y + STRIP_H / 2.0),
                egui::Align2::LEFT_CENTER,
                format!("#{}", f.frame),
                egui::FontId::monospace(theme::MIN_TEXT),
                if self.picked.is_some_and(|(n, _)| n == f.frame) { Color32::WHITE } else { theme::TEXT_WEAK },
            );
            draw_strip(&painter, strip, f, &waits[row]);
            draw_tasks(
                &painter,
                Rect::from_min_size(pos2(strip.min.x, strip.max.y), vec2(strip_w, TASK_H)),
                f,
                p,
                symbols,
            );
            draw_events(&painter, strip, f, &p.probes);
            if let Some((n, t)) = self.picked
                && n == f.frame
            {
                let x = strip.min.x + strip_w * t as f32 / f.total.max(1) as f32;
                painter.line_segment(
                    [pos2(x, strip.min.y - 1.0), pos2(x, strip.max.y + TASK_H)],
                    Stroke::new(2.0, Color32::WHITE),
                );
            }
            if let Some(pos) = resp.hover_pos()
                && pos.y >= y
                && pos.y < y + STRIP_H + TASK_H + ROW_GAP
                && pos.x >= strip.min.x
            {
                let t = ((pos.x - strip.min.x) / strip_w * f.total as f32) as u32;
                hovered = Some((row, t.min(f.total.saturating_sub(1))));
            }
        }
        let per_px = |f: &PerfFrame| (f.total as f32 / strip_w).ceil() as u32 + 1;
        if let Some((row, t)) = hovered {
            let f = &shown[row];
            let pt = point(f, t, &waits[row]);
            let span = per_px(f) * 2;
            let ev = events_near(f, t.saturating_sub(span), t + span, &p.probes, symbols);
            let text = describe(f, &pt, symbols, source, &ev);
            if resp.clicked() {
                self.freeze(p);
                self.picked = Some((f.frame, t));
            }
            resp.on_hover_text(text);
        }
        // The point picked.
        if let Some((n, t)) = self.picked {
            let all: &[Arc<PerfFrame>] = self.frozen.as_deref().unwrap_or(&p.frames);
            if let Some(i) = all.iter().position(|f| f.frame == n) {
                let f = &all[i];
                let before = i.checked_sub(1).map(|j| &all[j]).filter(|b| b.frame + 1 == f.frame);
                let w = before.is_some_and(|b| {
                    // Waiting at the end of the frame before (its last probe).
                    b.events
                        .iter()
                        .rev()
                        .find(|e| {
                            e.kind == PerfKind::Probe
                                && (Some(e.a) == p.probes.update_end || Some(e.a) == p.probes.update_start)
                        })
                        .is_some_and(|e| Some(e.a) == p.probes.update_end)
                });
                let pt = point(f, t, &wait_spans(f, &p.probes, w).0);
                let span = per_px(f) * 2;
                let ev = events_near(f, t.saturating_sub(span), t + span, &p.probes, symbols);
                ui.add_space(2.0);
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ui.label(RichText::new(describe(f, &pt, symbols, source, &ev)).monospace().size(11.0));
                    // The instruction's source line in the Editor.
                    if let Some((path, line)) = pt.pc.and_then(open)
                        && ui
                            .small_button("Open in the Editor")
                            .on_hover_text(format!("{}:{line}", path.display()))
                            .clicked()
                    {
                        actions.push(crate::ui::Action::AsmOpenAt { path, line });
                    }
                    ui.label(
                        RichText::new(format!(
                            "frame #{}: busy {} T ({} in the interrupt, {} contention), halted {} T, {} interrupt{}{}{}",
                            f.frame,
                            thousands(f.busy as u64),
                            thousands(f.isr as u64),
                            thousands(f.contention as u64),
                            thousands(f.halted as u64),
                            f.ints,
                            if f.ints == 1 { "" } else { "s" },
                            if f.races > 0 { format!(", {} beam races", f.races) } else { String::new() },
                            if f.dropped > 0 { format!(", {} events not kept", f.dropped) } else { String::new() }
                        ))
                        .small()
                        .weak(),
                    );
                });
            }
        }
    }

    fn freeze(&mut self, p: &PerfStatus) {
        if self.frozen.is_none() {
            self.frozen = Some(p.frames.clone());
        }
    }
}

fn describe(
    f: &PerfFrame,
    pt: &Point,
    symbols: &Symbols,
    source: &dyn Fn(u16) -> Option<String>,
    ev: &[String],
) -> String {
    let mut s =
        format!("frame #{} · T {} · line {} ({}) · {}", f.frame, thousands(pt.t as u64), pt.line, pt.region, pt.state);
    if let Some(pc) = pt.pc {
        s.push_str(&format!("\nPC ${pc:04X} {}", symbols.describe(pc)));
        if let Some(src) = source(pc) {
            s.push_str(&format!(" · {src}"));
        }
    }
    if !ev.is_empty() {
        s.push_str(&format!("\nhere: {}", ev.join(", ")));
    }
    s
}

/// How a legend entry looks: its colour and shape, as in the strips.
#[derive(Clone, Copy)]
enum Mark {
    Span(Color32),
    Hatched(Color32),
    /// A full-height line with ▼ at the top.
    LineDown(Color32),
    /// A line in the lower half with ▲ at the bottom.
    LineUp(Color32),
    /// A line in the upper half with ▼ at the top.
    HalfDown(Color32),
    Line(Color32),
    TickTop(Color32),
    TickBottom(Color32),
    /// An × in the middle.
    Cross(Color32),
}

fn legend(ui: &mut egui::Ui) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        for (m, name) in [
            (Mark::Span(BUSY), "busy"),
            (Mark::Hatched(CONTENDED), "contended"),
            (Mark::Span(ISR), "in the interrupt"),
            (Mark::Span(HALTED), "halted"),
            (Mark::Span(WAIT), "waiting (fr_update)"),
            (Mark::LineDown(Color32::WHITE), "interrupt"),
            (Mark::Line(FLIP), "screen flip"),
            (Mark::LineUp(UPDATE_START), "update start"),
            (Mark::HalfDown(UPDATE_END), "update end"),
            (Mark::TickTop(BORDER[2]), "border"),
            (Mark::TickBottom(BEEPER), "beeper"),
            (Mark::TickBottom(AY), "AY"),
            (Mark::Cross(RACE), "beam race"),
        ] {
            let (r, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
            paint_mark(ui.painter(), r, m);
            ui.label(RichText::new(name).small());
            ui.add_space(4.0);
        }
    });
}

fn paint_mark(p: &egui::Painter, r: Rect, m: Mark) {
    let x = r.center().x;
    match m {
        Mark::Span(c) => {
            p.rect_filled(r.shrink(1.0), 1.0, c);
        }
        Mark::Hatched(c) => {
            p.rect_filled(r.shrink(1.0), 1.0, c);
            hatch(p, r.shrink(1.0));
        }
        Mark::LineDown(c) | Mark::HalfDown(c) => {
            let y1 = if matches!(m, Mark::HalfDown(_)) { r.center().y } else { r.max.y };
            p.line_segment([pos2(x, r.min.y), pos2(x, y1)], Stroke::new(2.0, c));
            down_marker(p, pos2(x, r.min.y), c);
        }
        Mark::LineUp(c) => {
            p.line_segment([pos2(x, r.center().y), pos2(x, r.max.y)], Stroke::new(2.0, c));
            marker(p, pos2(x, r.max.y), c);
        }
        Mark::Line(c) => {
            p.line_segment([pos2(x, r.min.y), pos2(x, r.max.y)], Stroke::new(2.0, c));
        }
        Mark::TickTop(c) => {
            p.rect_filled(Rect::from_min_max(pos2(x - 1.0, r.min.y), pos2(x + 1.0, r.min.y + 5.0)), 0.0, c);
        }
        Mark::TickBottom(c) => {
            p.rect_filled(Rect::from_min_max(pos2(x - 1.0, r.max.y - 5.0), pos2(x + 1.0, r.max.y)), 0.0, c);
        }
        Mark::Cross(c) => cross(p, pos2(x, r.center().y), c),
    }
}

/// × (a beam race).
fn cross(p: &egui::Painter, at: Pos2, c: Color32) {
    let d = 3.0;
    p.line_segment([pos2(at.x - d, at.y - d), pos2(at.x + d, at.y + d)], Stroke::new(1.5, c));
    p.line_segment([pos2(at.x - d, at.y + d), pos2(at.x + d, at.y - d)], Stroke::new(1.5, c));
}

/// Dark diagonal stripes over a span (contention: not colour alone).
fn hatch(p: &egui::Painter, r: Rect) {
    let p = p.with_clip_rect(r.intersect(p.clip_rect()));
    let stroke = Stroke::new(1.5, Color32::from_black_alpha(150));
    let mut x = r.min.x - r.height();
    while x < r.max.x {
        p.line_segment([pos2(x, r.max.y), pos2(x + r.height(), r.min.y)], stroke);
        x += 5.0;
    }
}

/// The strip: per point column, what dominated (the interrupt, contention,
/// busy, halted).
fn draw_strip(p: &egui::Painter, r: Rect, f: &PerfFrame, waits: &[(u32, u32)]) {
    p.rect_filled(r, 0.0, Color32::from_gray(18));
    let cols = r.width().max(1.0) as usize;
    let n = f.bins.len().max(1);
    let mut run: Option<(usize, Color32)> = None;
    let flush = |p: &egui::Painter, from: usize, to: usize, c: Color32| {
        let x0 = r.min.x + from as f32 * r.width() / cols as f32;
        let x1 = r.min.x + to as f32 * r.width() / cols as f32;
        let span = Rect::from_min_max(pos2(x0, r.min.y), pos2(x1, r.max.y));
        p.rect_filled(span, 0.0, c);
        if c == CONTENDED {
            hatch(p, span);
        }
    };
    for c in 0..cols {
        let a = c * n / cols;
        let b = ((c + 1) * n / cols).max(a + 1).min(n);
        let (mut busy, mut halted, mut isr, mut cont) = (0u32, 0u32, 0u32, 0u32);
        for bin in &f.bins[a.min(n - 1)..b] {
            busy += bin.busy as u32;
            halted += bin.halted as u32;
            isr += bin.isr as u32;
            cont += bin.contended as u32;
        }
        let mid = ((a + b) as u32 * PERF_BIN_T) / 2;
        let color = if busy + halted == 0 {
            Color32::from_gray(18)
        } else if isr * 2 > busy + halted {
            ISR
        } else if halted > busy {
            HALTED
        } else if in_spans(waits, mid) {
            WAIT
        } else if cont * 4 > busy {
            CONTENDED
        } else {
            BUSY
        };
        match run {
            Some((_, rc)) if rc == color => {}
            Some((from, rc)) => {
                flush(p, from, c, rc);
                run = Some((c, color));
            }
            None => run = Some((c, color)),
        }
    }
    if let Some((from, rc)) = run {
        flush(p, from, cols, rc);
    }
    // The picture's limits.
    let paper_end = f.paper_t + 192 * f.line_t;
    for t in [f.paper_t, paper_end] {
        let x = r.min.x + r.width() * t as f32 / f.total.max(1) as f32;
        p.line_segment([pos2(x, r.min.y), pos2(x, r.max.y)], Stroke::new(1.0, Color32::from_white_alpha(60)));
    }
}

/// The scheduler's tasks (from its call to its return), coloured by name.
fn draw_tasks(p: &egui::Painter, r: Rect, f: &PerfFrame, ps: &PerfStatus, symbols: &Symbols) {
    let Some(call) = ps.probes.task_call else { return };
    let ret = call.wrapping_add(3);
    let x = |t: u32| r.min.x + r.width() * t as f32 / f.total.max(1) as f32;
    let mut open: Option<(u16, u32)> = None;
    let span = |routine: u16, t0: u32, t1: u32| {
        let c = task_color(&symbols.describe(routine));
        p.rect_filled(Rect::from_min_max(pos2(x(t0), r.min.y), pos2(x(t1).max(x(t0) + 1.0), r.max.y)), 0.0, c);
    };
    for e in f.events.iter().filter(|e| e.kind == PerfKind::Probe) {
        if e.a == call {
            open = Some((e.b, e.t));
        } else if e.a == ret
            && let Some((routine, t0)) = open.take()
        {
            span(routine, t0, e.t);
        }
    }
    if let Some((routine, t0)) = open {
        span(routine, t0, f.total);
    }
}

/// The frame's events: the interrupt and flips full height (flips on
/// top), the update's end in the upper half, its start in the lower half,
/// border writes along the top, sound and paging along the bottom.
fn draw_events(p: &egui::Painter, r: Rect, f: &PerfFrame, probes: &Probes) {
    let x = |t: u32| r.min.x + r.width() * t as f32 / f.total.max(1) as f32;
    let mid = r.center().y;
    let line = |p: &egui::Painter, x: f32, y0: f32, y1: f32, c: Color32, w: f32| {
        p.line_segment([pos2(x, y0), pos2(x, y1)], Stroke::new(w, c));
    };
    let top = |p: &egui::Painter, x: f32, c: Color32| {
        p.rect_filled(Rect::from_min_max(pos2(x - 0.5, r.min.y), pos2(x + 1.0, r.min.y + 4.0)), 0.0, c);
    };
    let bottom = |p: &egui::Painter, x: f32, c: Color32| {
        p.rect_filled(Rect::from_min_max(pos2(x - 0.5, r.max.y - 4.0), pos2(x + 1.0, r.max.y)), 0.0, c);
    };
    // One mark per point column and kind of mark.
    let mut last = [f32::MIN; 12];
    for pass in 0..2 {
        for e in &f.events {
            let slot = match e.kind {
                PerfKind::Probe if Some(e.a) == probes.update_start => 9,
                PerfKind::Probe if Some(e.a) == probes.update_end => 10,
                PerfKind::Probe => continue,
                k => k as usize,
            };
            // Flips last, over the rest.
            if (e.kind == PerfKind::Flip) != (pass == 1) {
                continue;
            }
            let ex = x(e.t);
            if ex - last[slot] < 1.0 {
                continue;
            }
            last[slot] = ex;
            match e.kind {
                PerfKind::Int => {
                    line(p, ex, r.min.y, r.max.y, Color32::WHITE, 1.5);
                    p.add(egui::Shape::convex_polygon(
                        vec![pos2(ex - 3.0, r.min.y), pos2(ex + 3.0, r.min.y), pos2(ex, r.min.y + 4.0)],
                        Color32::WHITE,
                        Stroke::NONE,
                    ));
                }
                PerfKind::IntEnd => bottom(p, ex, Color32::from_gray(150)),
                PerfKind::Flip => line(p, ex, r.min.y - 2.0, r.max.y + 2.0, FLIP, 2.0),
                PerfKind::Paging => bottom(p, ex, Color32::GRAY),
                PerfKind::Border => top(p, ex, BORDER[(e.a & 7) as usize]),
                PerfKind::Beeper => bottom(p, ex, BEEPER),
                PerfKind::Ay => bottom(p, ex, AY),
                PerfKind::Race => cross(p, pos2(ex, mid), RACE),
                _ if slot == 9 => {
                    line(p, ex, mid, r.max.y, UPDATE_START, 2.0);
                    marker(p, pos2(ex, r.max.y), UPDATE_START);
                }
                _ => {
                    line(p, ex, r.min.y, mid, UPDATE_END, 2.0);
                    down_marker(p, pos2(ex, r.min.y), UPDATE_END);
                }
            }
        }
    }
}

/// ▼ at the top of a line.
fn down_marker(p: &egui::Painter, at: Pos2, c: Color32) {
    p.add(egui::Shape::convex_polygon(
        vec![pos2(at.x - 3.0, at.y), pos2(at.x + 3.0, at.y), pos2(at.x, at.y + 4.0)],
        c,
        Stroke::NONE,
    ));
}

/// ▲ at the bottom of a line.
fn marker(p: &egui::Painter, at: Pos2, c: Color32) {
    p.add(egui::Shape::convex_polygon(
        vec![pos2(at.x - 3.0, at.y), pos2(at.x + 3.0, at.y), pos2(at.x, at.y - 4.0)],
        c,
        Stroke::NONE,
    ));
}

/// The tasks seen in the timeline, with their colours.
pub fn task_legend(ui: &mut egui::Ui, p: &PerfStatus, symbols: &Symbols) {
    if p.tasks.is_empty() {
        return;
    }
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("tasks:").small().weak());
        for t in &p.tasks {
            let name = symbols.describe(t.routine);
            let (r, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
            ui.painter().rect_filled(r, 1.0, task_color(&name));
            ui.label(RichText::new(name).small());
        }
    });
}
