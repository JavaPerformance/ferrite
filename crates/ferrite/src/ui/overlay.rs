//! Statistics (overlay in play mode, a tab in the studio), status badges,
//! the Keys and About tabs.
//!
//! Statistics lead with the performance view's three lines
//! (docs/studio/PERF.md): the machine (is the emulator keeping up?), the
//! game (its updates and pictures, their cadence), the budget (work and
//! waits against the T-states an update may take); the host's numbers
//! follow. The tab adds the cadence histogram, interrupt health, stack
//! high-water marks and the scheduler's tasks.

use egui::{Align2, Color32, RichText};

use super::{Action, UiInput};
use crate::emu::{PerfCmd, Status};
use crate::perf::{CycleKind, PerfStatus, TargetSource, thousands};

use super::theme::{self, Status as Level};

const GOOD: Color32 = theme::OK;
const BAD: Color32 = theme::ERROR;
const WARN: Color32 = theme::WARN;

/// The statistics overlay at the picture's top right corner (play mode).
pub fn stats(ctx: &egui::Context, input: &UiInput<'_>, area: egui::Rect) {
    egui::Area::new(egui::Id::unique("ferrite-stats"))
        .fixed_pos(egui::pos2(area.max.x - 8.0, area.min.y + 30.0))
        .pivot(Align2::RIGHT_TOP)
        .interactable(false)
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style()).multiply_with_opacity(0.85).show(ui, |ui| {
                if let Some(p) = &input.status.perf {
                    summary_lines(ui, p, input.status.speed_pct, true);
                }
                stats_lines(ui, input, true);
            });
        });
}

/// The Statistics tab's own settings.
pub struct PerfUi {
    /// Frames per update (None: auto).
    pub target: Option<u32>,
    /// Beam races drawn over the picture.
    pub races_overlay: bool,
    /// The Investigate page (slow updates, replays and A/B, the game loop,
    /// the model matrix, the report) rather than the live statistics.
    pub lab: bool,
}

impl Default for PerfUi {
    fn default() -> PerfUi {
        PerfUi { target: None, races_overlay: true, lab: false }
    }
}

/// The Statistics tab: the summary, the host's numbers, then the detail.
pub fn stats_ui(
    ui: &mut egui::Ui,
    input: &UiInput<'_>,
    env: &super::perf_lab::LabEnv<'_>,
    set: &mut PerfUi,
    actions: &mut Vec<Action>,
) {
    egui::ScrollArea::vertical().id_salt("stats").auto_shrink([false, false]).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.selectable_value(&mut set.lab, false, "Live statistics");
            let slow = input.status.perf.as_ref().map_or(0, |p| p.slow.len());
            let label = if slow > 0 { format!("Investigate ({slow} slow)") } else { "Investigate".to_string() };
            ui.selectable_value(&mut set.lab, true, label)
                .on_hover_text("Slow updates replayed, replay profiling and A/B compare, the game loop, the model matrix, the report");
        });
        match &input.status.perf {
            Some(p) => summary_lines(ui, p, input.status.speed_pct, false),
            None => {
                ui.label(RichText::new("Measuring…").weak());
            }
        }
        if set.lab {
            if let Some(p) = &input.status.perf {
                super::perf_lab::lab_ui(ui, p, env, actions);
            }
            return;
        }
        ui.add_space(4.0);
        stats_lines(ui, input, false);
        if let Some(p) = &input.status.perf {
            ui.add_space(6.0);
            perf_detail(ui, p, env, set, actions);
        }
        ui.add_space(8.0);
        ui.label(
            RichText::new(
                "Shift+F12 shows the summary over the picture in play mode. Debug > Frame budget has the frame timeline.",
            )
            .small()
            .weak(),
        );
    });
}

/// The Machine, Game and Budget lines.
fn summary_lines(ui: &mut egui::Ui, p: &PerfStatus, speed_pct: f32, compact: bool) {
    let [machine, game, budget] = crate::perf::summary(p, speed_pct, compact);
    let size = if compact { 11.5 } else { 12.5 };
    let speed_ok = (speed_pct - 100.0).abs() < 2.0;
    // Each verdict has its icon and word, never the colour alone.
    let line = |ui: &mut egui::Ui, s: String, c: Option<(Level, &str)>| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            match c {
                Some((l, word)) => {
                    ui.label(RichText::new(l.icon()).color(l.color()).size(size));
                    ui.label(RichText::new(s).monospace().size(size).color(l.color()));
                    ui.label(RichText::new(word).size(size).color(l.color()));
                }
                None => {
                    ui.label(RichText::new(" ").size(size));
                    ui.label(RichText::new(s).monospace().size(size).strong());
                }
            }
        });
    };
    line(ui, machine, (!speed_ok && speed_pct > 0.0).then_some((Level::Warn, "not real speed")));
    let game_c = p
        .cadence
        .as_ref()
        .filter(|c| c.kind != CycleKind::Frames)
        .map(|c| if c.pass { (Level::Ok, "steady") } else { (Level::Warn, "uneven") });
    line(ui, game, game_c);
    let budget_c = p
        .budget
        .as_ref()
        .filter(|b| b.available > 0)
        .map(|b| if b.worst1 > b.available { (Level::Warn, "over budget") } else { (Level::Ok, "within budget") });
    line(ui, budget, budget_c);
    if !compact {
        ui.separator();
    }
}

fn stats_lines(ui: &mut egui::Ui, input: &UiInput<'_>, compact: bool) {
    let st = input.status;
    let line = |ui: &mut egui::Ui, s: String| {
        ui.label(RichText::new(s).monospace().size(11.5));
    };
    if st.perf.is_some() {
        // The host: secondary, below the summary.
        if compact {
            let s = format!("host    {:.1} presents/s · {:.2} ms emulation", input.display_fps, st.frame_ms);
            ui.label(RichText::new(s).monospace().size(11.5).weak());
            return;
        }
        line(
            ui,
            format!(
                "host       {:5.1} presents/s ({:.2} ms CPU) · emulation {:.2} ms/frame (max {:.2})",
                input.display_fps, input.render_ms, st.frame_ms, st.frame_ms_max
            ),
        );
    } else {
        line(
            ui,
            format!("emulation  {:6.1} %  ({:.2} ms/frame, max {:.2})", st.speed_pct, st.frame_ms, st.frame_ms_max),
        );
        line(ui, format!("display    {:6.1} fps ({:.2} ms CPU)", input.display_fps, input.render_ms));
    }
    match &st.audio {
        Some(a) => {
            line(
                ui,
                format!(
                    "audio      {:5.1} ms latency (queue {:.1} / target {:.0})",
                    a.latency_ms, a.queue_ms, a.target_ms
                ),
            );
            line(
                ui,
                format!(
                    "           rate {:+.0} ppm, {} underruns, {} Hz, {} frames/cb",
                    a.correction_ppm, a.underruns, a.device_rate, a.callback_frames
                ),
            );
        }
        None => line(ui, "audio      none (timer pacing)".into()),
    }
    line(ui, format!("cpu        {} ({}, {})", super::mhz(st.cpu_mhz), super::fmt::times(u64::from(st.cpu_multiplier)), st.engine));
    let sync = if st.display_synced { ", locked to display" } else { "" };
    line(ui, format!("present    {}{sync}", input.present_mode));
    line(ui, format!("gpu        {}{}", input.gpu, if input.validation { " [validation]" } else { "" }));
    if let Some(ms) = crate::video::timing::last_display_ms() {
        line(ui, format!("gpu time   {ms:.2} ms for the display filter"));
    }
    if let Some(m) = crate::video::motion::status() {
        line(ui, format!("motion     {m}"));
    }
    line(ui, format!("frame      {}", st.frame));
    if let Some(n) = &st.net {
        let s = &n.stats;
        line(
            ui,
            format!(
                "netplay    {} {} ping {} rb {} ({} max) waits {} checks {} desyncs {}",
                if n.host { "host" } else { "guest" },
                n.phase,
                s.ping_ms.map_or("–".into(), |p| format!("{p:.0}ms")),
                s.rollbacks,
                s.max_rollback,
                s.stalls_waiting + s.stalls_time_sync,
                s.checks,
                s.desyncs
            ),
        );
    }
}

/// A bar of `share` (0..1) of `width` points.
fn bar(ui: &mut egui::Ui, share: f32, width: f32, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 10.0), egui::Sense::hover());
    ui.painter().rect_filled(rect, 2.0, Color32::from_gray(35));
    let w = (share.clamp(0.0, 1.0) * width).max(if share > 0.0 { 1.0 } else { 0.0 });
    ui.painter().rect_filled(egui::Rect::from_min_size(rect.min, egui::vec2(w, 10.0)), 2.0, color);
}

fn heading(ui: &mut egui::Ui, s: &str) {
    ui.add_space(4.0);
    ui.label(RichText::new(s).strong());
}

/// The Statistics tab's detail: cadence, interrupts, stacks, tasks.
fn perf_detail(
    ui: &mut egui::Ui,
    p: &PerfStatus,
    env: &super::perf_lab::LabEnv<'_>,
    set: &mut PerfUi,
    actions: &mut Vec<Action>,
) {
    let symbols = env.symbols;
    let target = &mut set.target;
    let mono = |s: String| RichText::new(s).monospace().size(11.5);
    if !p.recording {
        ui.label(RichText::new("Not recording frames: turbo, RZX playback, or nothing ran yet.").weak());
    }
    let hz = p.model.frame_hz();
    ui.label(
        RichText::new(match (p.telemetry, p.rate) {
            (true, Some(r)) => format!(
                "Kit telemetry (fr_stats): updates timed at fr_update; the frame module's rate is {r} frame{} ({:.1} updates/s)",
                if r == 1 { "" } else { "s" },
                hz / r as f64
            ),
            (true, None) => "Kit telemetry (fr_stats): updates timed at fr_update".into(),
            (false, _) if p.detected => "No Kit telemetry: updates timed at the game loop found (Game loop, below)".into(),
            (false, _) => "No Kit telemetry: build a Kit project (its symbols name fr_stats) for updates and tasks, or find the game loop (below)".into(),
        })
        .small()
        .weak(),
    );
    // Cadence.
    if let Some(c) = &p.cadence
        && c.kind == CycleKind::Frames
    {
        heading(ui, &format!("Budget per frame (the last {} frames, {:.1} s)", c.cycles, c.seconds));
        ui.label(
            RichText::new("No Kit telemetry and no screen flips: the game's loop is unknown, so the budget is per frame, HALT the wait.")
                .small()
                .weak(),
        );
    } else if let Some(c) = &p.cadence {
        let noun = c.kind.noun();
        heading(ui, &format!("Cadence: frames per {noun} (the last {} {noun}s, {:.1} s)", c.cycles, c.seconds));
        let total = c.hist.iter().sum::<u32>().max(1) as f32;
        egui::Grid::new("cadence").spacing([8.0, 2.0]).show(ui, |ui| {
            for (i, &n) in c.hist.iter().enumerate() {
                let frames = i as u32 + 1;
                if n == 0 && frames != c.target {
                    continue;
                }
                let label = if i == 8 { "9+".to_string() } else { frames.to_string() };
                ui.label(mono(format!("{label:>2} ({:4.1}/s)", hz / frames as f64)));
                let color = if frames <= c.target { GOOD } else { BAD };
                bar(ui, n as f32 / total, 220.0, color);
                ui.label(mono(format!("{:5.1} %  {n}", n as f32 * 100.0 / total)));
                ui.end_row();
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("Target");
            let shown = match target {
                Some(t) => format!("{t} frames ({:.1}/s)", hz / *t as f64),
                None => "Auto".into(),
            };
            let before = *target;
            egui::ComboBox::from_id_salt("perf-target").selected_text(shown).show_ui(ui, |ui| {
                ui.selectable_value(target, None, "Auto (the frame module's rate, else the usual cadence)");
                for t in 1..=6u32 {
                    ui.selectable_value(
                        target,
                        Some(t),
                        format!("{t} frame{} ({:.1}/s)", if t == 1 { "" } else { "s" }, hz / t as f64),
                    );
                }
            });
            if *target != before {
                actions.push(Action::Perf(PerfCmd::Target(*target)));
            }
            let from = match c.target_source {
                TargetSource::Manual => "set here",
                TargetSource::FrameModule => "the frame module's rate",
                TargetSource::Typical => "the usual cadence",
            };
            let verdict = if c.pass { "PASS" } else { "FAIL" };
            ui.label(
                RichText::new(format!(
                    "{} frames ({from}): {verdict}, {:.1} % on time (PASS at {:.0} %)",
                    c.target,
                    c.on_time * 100.0,
                    crate::perf::PASS_SHARE * 100.0
                ))
                .color(if c.pass { GOOD } else { BAD }),
            );
        });
        ui.label(mono(format!(
            "longest slip streak {} {noun}{} · jitter {:.2} ms (σ of the {noun} interval) · worst 1 %: {} frames",
            c.longest_slip,
            if c.longest_slip == 1 { "" } else { "s" },
            c.jitter_ms,
            c.worst1
        )));
        if let Some(o) = p.kit_overruns {
            ui.label(mono(format!("the Kit counted {o} overruns in these {:.1} s", p.seconds)));
        }
    }
    if let Some(b) = &p.budget
        && b.available > 0
    {
        let pct = |v: u32| v as f32 / b.available as f32;
        egui::Grid::new("budget-bars").spacing([8.0, 2.0]).show(ui, |ui| {
            for (name, v) in [("average", b.avg), ("worst 1 %", b.worst1), ("worst", b.worst)] {
                ui.label(mono(format!("work, {name}")));
                bar(ui, pct(v), 220.0, if v > b.available { BAD } else { GOOD });
                ui.label(mono(format!("{:5.1} %  {} T", pct(v) * 100.0, thousands(v as u64))));
                ui.end_row();
            }
        });
    }
    if let Some(c) = &p.contention
        && c.total > 0
    {
        contention_ui(ui, c, p.model, env);
    }
    races_ui(ui, &p.races, p.model, &mut set.races_overlay);
    if !p.routines.is_empty() {
        routines_ui(ui, &p.routines, env, actions);
    }
    // Interrupts.
    if let Some(i) = &p.isr {
        heading(ui, "Interrupts");
        ui.label(mono(format!(
            "routine {} T average, {} T worst ({} timed) · accepted at T {}..{} (σ {:.1} T)",
            thousands(i.avg as u64),
            thousands(i.worst as u64),
            i.count,
            i.start_min,
            i.start_max,
            i.start_sigma
        )));
        let lost = format!(
            "lost {} (DI through the whole window; {} since recording started) · double {}",
            i.lost, i.lost_total, i.double
        );
        ui.label(mono(lost).color(if i.lost > 0 || i.double > 0 { WARN } else { GOOD }));
    }
    // Stacks.
    heading(ui, "Stack high-water marks");
    let s = &p.stack;
    match (s.main_min, s.stack) {
        (Some(sp), Some((lo, hi))) => {
            let used = hi.saturating_sub(sp);
            let size = hi - lo;
            let ever = s.main_min_ever.map_or(used, |e| hi.saturating_sub(e));
            ui.label(
                mono(format!(
                    "main: {used} of {size} bytes (lowest SP ${sp:04X}; {ever} bytes deepest since recording started) below ${hi:04X}"
                ))
                .color(if ever * 10 > size * 9 { BAD } else { GOOD }),
            );
        }
        (Some(sp), None) => {
            ui.label(mono(format!(
                "main: lowest SP ${sp:04X} (no declared stack: code that points SP into a buffer counts too)"
            )));
        }
        _ => {
            ui.label(mono("main: –".into()));
        }
    }
    let isr = format!("interrupt: {} bytes deepest ({} since recording started)", s.isr_depth, s.isr_depth_ever);
    match s.guard {
        Some(g) => {
            let ok = s.isr_depth_ever <= g;
            ui.label(
                mono(format!("{isr}, GX_GUARD {g}: {}", if ok { "fits" } else { "MORE than the guard" }))
                    .color(if ok { GOOD } else { BAD }),
            );
        }
        None => {
            ui.label(mono(isr));
        }
    }
    // Tasks.
    if !p.tasks.is_empty() {
        heading(ui, "The scheduler's tasks");
        egui::Grid::new("tasks").striped(true).spacing([12.0, 2.0]).show(ui, |ui| {
            for h in ["task", "runs/s", "average T", "worst T", "budget T", "overruns"] {
                ui.label(RichText::new(h).small().weak());
            }
            ui.end_row();
            for t in &p.tasks {
                ui.label(mono(symbols.describe(t.routine)));
                ui.label(mono(format!("{:5.1}", t.runs_per_s)));
                ui.label(mono(thousands(t.avg as u64)));
                let over_budget = t.budget.is_some_and(|b| b > 0 && t.worst > b as u32);
                ui.label(mono(thousands(t.worst as u64)).color(if over_budget {
                    BAD
                } else {
                    ui.visuals().text_color()
                }));
                ui.label(mono(t.budget.filter(|b| *b > 0).map_or("–".into(), |b| thousands(b as u64))));
                let o = t.overruns.unwrap_or(0);
                ui.label(mono(t.overruns.map_or("–".into(), |o| o.to_string())).color(if o > 0 { BAD } else { GOOD }));
                ui.end_row();
            }
        });
    }
    ui.add_space(4.0);
    if ui.button("Start the statistics again").clicked() {
        actions.push(Action::Perf(PerfCmd::Reset));
    }
}

/// The routines with a `;@ cost`: measured against declared. Those outside
/// their contract first, then the most time.
fn routines_ui(ui: &mut egui::Ui, rows: &[crate::perf::RoutineRow], env: &super::perf_lab::LabEnv<'_>, actions: &mut Vec<Action>) {
    let mono = |s: String| RichText::new(s).monospace().size(11.5);
    heading(ui, "Routines against their ;@ cost");
    let over = rows.iter().filter(|r| r.over()).count();
    let under = rows.iter().filter(|r| r.under()).count();
    let line = match (over, under) {
        (0, 0) => mono(format!("{} timed, all inside their declared cost", rows.len())).color(GOOD),
        _ => mono(format!("{} timed: {over} over their declared maximum, {under} under their minimum", rows.len()))
            .color(if over > 0 { BAD } else { WARN }),
    };
    ui.label(line);
    let mut order: Vec<&crate::perf::RoutineRow> = rows.iter().collect();
    order.sort_by_key(|r| !(r.over() || r.under()));
    egui::ScrollArea::horizontal().id_salt("routine-costs-scroll").show(ui, |ui| {
        egui::Grid::new("routine-costs").striped(true).spacing([10.0, 2.0]).show(ui, |ui| {
            for h in ["routine", "calls/s", "min T", "avg T", "worst T", "declared", "cont.", "time"] {
                ui.label(RichText::new(h).small().weak());
            }
            ui.end_row();
            for r in order.iter().take(16) {
                let c = &r.routine;
                // (Its name opens its entry in the Editor.)
                super::perf_lab::routine_link(ui, env, &c.name, c.entry, actions);
                ui.label(mono(format!("{:.1}", r.calls_per_s)));
                ui.label(mono(thousands(r.min as u64)).color(if r.under() { WARN } else { Color32::GRAY }));
                ui.label(mono(thousands(r.avg.round() as u64)));
                ui.label(mono(thousands(r.max as u64)).color(if r.over() { BAD } else { Color32::GRAY }));
                let declared = if c.min == c.max { c.min.to_string() } else { format!("{}..{}", c.min, c.max) };
                match &c.per {
                    Some(per) => {
                        ui.label(mono(format!("{declared} +…")).color(Color32::GRAY))
                            .on_hover_text(format!("cost {declared} {per}: judged only with the fixed part"));
                    }
                    None => {
                        ui.label(mono(declared));
                    }
                }
                ui.label(mono(format!("{:.0}", r.contention)).color(Color32::GRAY))
                    .on_hover_text("Wait states of contention a call, on average");
                ui.label(mono(format!("{:.1} %", r.share * 100.0)));
                ui.end_row();
            }
        });
    });
    ui.label(
        RichText::new(
            "Entry to return, interrupts left out; min/average/worst without contention (as ;@ cost counts), \
             its average apart. Over the maximum: the contract or the code is wrong; under the minimum: the \
             contract may be stale. Costs with a per-item part are shown, not judged.",
        )
        .small()
        .weak(),
    );
}

/// Beam races: how many, how often, the worst frame, and what to do.
fn races_ui(ui: &mut egui::Ui, r: &crate::perf::Races, model: zx::Model, overlay: &mut bool) {
    if r.frames == 0 {
        return;
    }
    let mono = |s: String| RichText::new(s).monospace().size(11.5);
    heading(ui, "Beam races");
    let secs = r.frames as f32 / model.frame_hz() as f32;
    if r.total == 0 {
        ui.label(mono(format!("none in the last {secs:.1} s")).color(GOOD));
        return;
    }
    let share = r.frames_with as f32 * 100.0 / r.frames as f32;
    ui.label(
        mono(format!(
            "{} screen writes raced the beam in {} of {} frames ({share:.0} %) · worst {} in frame #{}",
            thousands(r.total),
            r.frames_with,
            r.frames,
            r.worst,
            r.worst_frame
        ))
        .color(if share > 10.0 { BAD } else { WARN }),
    );
    let busiest = r.lines.iter().enumerate().filter(|(_, n)| **n > 0).max_by_key(|(_, n)| **n);
    if let Some((line, _)) = busiest {
        let first = r.lines.iter().position(|n| *n > 0).unwrap_or(0);
        let last = r.lines.iter().rposition(|n| *n > 0).unwrap_or(0);
        ui.label(mono(format!(
            "on paper lines {first}-{last} (most on line {line}, character row {}) in the last {} frames",
            line / 8,
            crate::perf::RACE_HEAT_FRAMES
        )));
    }
    ui.checkbox(overlay, "Show them over the picture");
    ui.label(
        RichText::new(
            "A write to the line the beam is drawing shows partly old and partly new: tearing or flicker. \
             Draw that part after the beam has passed (or before it gets there), or on the 128K's other screen.",
        )
        .small()
        .weak(),
    );
}

/// The picture's beam race overlay: the paper lines where writes raced the
/// beam recently, red by how often.
pub fn races_overlay(ctx: &egui::Context, r: &crate::perf::Races, picture: egui::Rect, crop: [u32; 4]) {
    let [cx, cy, cw, ch] = crop;
    let max = r.lines.iter().copied().max().unwrap_or(0);
    if max == 0 || cw == 0 || ch == 0 {
        return;
    }
    let sx = picture.width() / cw as f32;
    let sy = picture.height() / ch as f32;
    let x0 = picture.min.x + (zx::PAPER_X as f32 - cx as f32) * sx;
    let x1 = x0 + 256.0 * sx;
    let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Background, egui::Id::unique("beam_races")));
    let clip = picture;
    for (line, &n) in r.lines.iter().enumerate() {
        if n == 0 {
            continue;
        }
        let y = picture.min.y + (zx::PAPER_Y as f32 + line as f32 - cy as f32) * sy;
        let rect = egui::Rect::from_min_max(egui::pos2(x0, y), egui::pos2(x1, y + sy.max(1.0))).intersect(clip);
        if rect.is_positive() {
            let a = 70.0 + 130.0 * (n as f32 / max as f32);
            painter.rect_filled(rect, 0.0, Color32::from_rgba_unmultiplied(255, 40, 40, a as u8));
        }
    }
}

/// Where `addr` is, by name: a symbol (or one near before it), the
/// screen, else the address.
fn place(env: &super::perf_lab::LabEnv<'_>, addr: u16, bank: u8) -> String {
    let screen = (addr & 0x3FFF) < 0x1B00 && (bank == 5 || bank == 7) && addr >= 0x4000;
    if screen {
        return "the screen".into();
    }
    // The build's variables (its .fdbg) first, else the nearest symbol.
    if let Some(v) = (env.data)(addr, zx::PERF_CONT_BLOCK) {
        return v;
    }
    let symbols = env.symbols;
    match symbols.nearest(addr) {
        Some((name, a)) if addr.wrapping_sub(a) < 256 => name.to_string(),
        _ => format!("${:04X}", addr & !0xFF),
    }
}

/// Contention: how much, by routine and by the memory accessed, with a hint
/// for the largest share that could move.
fn contention_ui(ui: &mut egui::Ui, c: &crate::perf::Contention, model: zx::Model, env: &super::perf_lab::LabEnv<'_>) {
    let symbols = env.symbols;
    use std::collections::HashMap;
    let mono = |s: String| RichText::new(s).monospace().size(11.5);
    heading(ui, "Contention");
    let per = c.per_frame();
    ui.label(mono(format!(
        "{} T a frame lost to contention ({:.1} % of the frame) over the last {:.1} s",
        thousands(per),
        per as f32 * 100.0 / model.frame_tstates().max(1) as f32,
        c.frames as f32 / model.frame_hz() as f32
    )));
    let share = |t: u64| t as f32 / c.total.max(1) as f32;
    // By routine.
    let mut code: HashMap<String, u64> = HashMap::new();
    for &(pc, t) in &c.code {
        let name = match symbols.nearest(pc) {
            Some((n, a)) if pc.wrapping_sub(a) < 1024 => n.to_string(),
            _ => format!("${:04X}", pc & !0xFF),
        };
        *code.entry(name).or_insert(0) += t;
    }
    let mut code: Vec<(String, u64)> = code.into_iter().collect();
    code.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    // By memory: (what, where, bank) -> (T, lowest address).
    type Place = (zx::AccessKind, String, u8);
    let mut mem: HashMap<Place, (u64, u16)> = HashMap::new();
    for &(kind, bank, addr, t) in &c.mem {
        let e = mem.entry((kind, place(env, addr, bank), bank)).or_insert((0, addr));
        e.0 += t;
        e.1 = e.1.min(addr);
    }
    let mut mem: Vec<(Place, (u64, u16))> = mem.into_iter().collect();
    mem.sort_by(|a, b| b.1.0.cmp(&a.1.0).then(a.0.cmp(&b.0)));
    egui::Grid::new("contention").spacing([8.0, 2.0]).show(ui, |ui| {
        for (name, t) in code.iter().take(5) {
            ui.label(mono(format!("in {name}")));
            bar(ui, share(*t), 140.0, WARN);
            ui.label(mono(format!("{:5.1} %", share(*t) * 100.0)));
            ui.end_row();
        }
        for ((kind, name, bank), (t, addr)) in mem.iter().take(5) {
            let what = match kind {
                zx::AccessKind::Fetch => "code run from",
                zx::AccessKind::Read => "reading",
                zx::AccessKind::Write => "writing",
            };
            let bank = if *bank <= 7 && !model.is_48k_class() { format!(", bank {bank}") } else { String::new() };
            ui.label(mono(format!("{what} {name} (${addr:04X}{bank})")));
            bar(ui, share(*t), 140.0, BAD);
            ui.label(mono(format!("{:5.1} %", share(*t) * 100.0)));
            ui.end_row();
        }
        if c.wait > 0 {
            ui.label(mono("while waiting (halted, or in fr_update)".into())).on_hover_text(
                "Halted, or in the Kit's fr_update out of interrupts: this time is spare, so its contention costs nothing.",
            );
            bar(ui, share(c.wait), 140.0, GOOD);
            ui.label(mono(format!("{:5.1} %", share(c.wait) * 100.0)));
            ui.end_row();
        }
        if c.other > 0 {
            ui.label(mono("I/O and internal cycles".into()));
            bar(ui, share(c.other), 140.0, Color32::GRAY);
            ui.label(mono(format!("{:5.1} %", share(c.other) * 100.0)));
            ui.end_row();
        }
    });
    // The hint: the largest share that is not the screen.
    if let Some(((kind, name, _), (t, _))) = mem.iter().find(|((_, n, _), _)| !n.starts_with("the screen"))
        && share(*t) > 0.2
    {
        let what = if *kind == zx::AccessKind::Fetch { "this code" } else { "this data" };
        ui.label(
            RichText::new(format!(
                "Moving {what} ({name}) to uncontended memory would save about {} T a frame.",
                thousands(*t / c.frames.max(1) as u64)
            ))
            .small()
            .color(WARN),
        );
    }
}

/// The machine's state as short coloured labels (network, drive lights,
/// RZX, paused, recording, AI at work, turbo, fast-forward, loading).
pub fn badges(st: &Status) -> Vec<(String, Color32)> {
    let mut badges: Vec<(String, Color32)> = Vec::new();
    if let Some(n) = &st.net {
        let ping = n.stats.ping_ms.map(|p| format!(" {p:.0} ms")).unwrap_or_default();
        let color = if n.phase == "connected" && !n.interrupted {
            Color32::from_rgb(120, 220, 160)
        } else {
            Color32::from_rgb(255, 200, 90)
        };
        let mut t = format!(
            "NET {}: {}{ping}",
            if n.host { "host" } else { "guest" },
            if n.interrupted { "waiting" } else { &n.phase }
        );
        if n.stats.desyncs > 0 {
            t.push_str(&format!(" · {} desync", n.stats.desyncs));
        }
        badges.push((t, color));
    }
    if let Some(b) = &st.beta
        && let Some(d) = b.activity
    {
        badges.push((format!("⚫ {}", crate::emu::beta_drive_name(d)), Color32::from_rgb(255, 80, 60)));
    }
    if let Some(d) = &st.disks {
        for (i, drive) in d.iter().enumerate() {
            if drive.active {
                badges.push((format!("⚫ {}", crate::emu::drive_name(i)), Color32::from_rgb(255, 80, 60)));
            }
        }
    }
    if let Some(r) = st.rzx {
        if r.recording {
            badges.push((format!("⚫ REC {}", r.frame), Color32::from_rgb(255, 90, 80)));
        } else {
            let mut t = format!("RZX {}/{}", r.frame, r.frames);
            if r.desyncs > 0 {
                t.push_str(&format!(", {} desync{}", r.desyncs, if r.desyncs == 1 { "" } else { "s" }));
            }
            badges.push((t, Color32::from_rgb(200, 170, 255)));
        }
    }
    if st.debug_stopped {
        badges.push(("STOPPED".into(), Color32::from_rgb(255, 150, 70)));
    } else if st.paused {
        badges.push(("PAUSED".into(), Color32::from_rgb(255, 210, 90)));
    }
    for (kind, secs) in &st.recording {
        badges.push((format!("⚫ REC {} {:.0}s", kind.label(), secs), Color32::from_rgb(255, 90, 80)));
    }
    if st.ai {
        badges.push(("AI DESIGNER AT WORK".into(), Color32::from_rgb(200, 160, 255)));
    }
    if let Some(b) = &st.basic {
        badges.push((b.to_uppercase(), Color32::from_rgb(160, 230, 140)));
    }
    if st.cpu_multiplier > 1 {
        // The LLVM recompiler runs hot code natively: "warp".
        let kind = if st.engine == "LLVM" { "WARP" } else { "TURBO" };
        badges.push((format!("{kind} {}", super::mhz(st.cpu_mhz)), Color32::from_rgb(255, 200, 120)));
    }
    if st.rewinding {
        badges.push(("◀◀ REWIND".into(), Color32::from_rgb(140, 190, 255)));
    } else if st.fast_forward {
        badges.push(("▶▶ FAST".into(), Color32::from_rgb(140, 230, 140)));
    } else if st.tape_loading {
        badges.push(("▶▶ LOADING".into(), Color32::from_rgb(140, 230, 140)));
    }
    badges
}

/// Play mode: the badges at the picture's bottom right corner, and the
/// designer's question (clickable: it opens the studio at the question).
/// Returns true when that one was clicked.
pub fn status_badges(ctx: &egui::Context, st: &Status, area: egui::Rect, approval: bool) -> bool {
    let badges = badges(st);
    let mut clicked = false;
    if badges.is_empty() && !approval {
        return false;
    }
    egui::Area::new(egui::Id::unique("ferrite-badges"))
        .fixed_pos(egui::pos2(area.max.x - 10.0, area.max.y - 10.0))
        .pivot(Align2::RIGHT_BOTTOM)
        .interactable(approval)
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                if approval {
                    clicked = super::status::approval_badge(ui).clicked();
                }
                for (t, c) in badges {
                    egui::Frame::popup(ui.style()).show(ui, |ui| {
                        ui.label(RichText::new(t).color(c).strong());
                    });
                }
            });
        });
    clicked
}

/// The Spectrum's keys on a PC keyboard (not shortcuts: the Keys tab's
/// last section).
const SPECTRUM_KEYS: &[(&str, &str)] = &[
    ("Esc", "BREAK (CAPS SHIFT + SPACE)"),
    ("Backspace", "DELETE (CAPS SHIFT + 0)"),
    ("Arrows", "Cursor keys (CAPS SHIFT + 5-8), or the joystick"),
    ("Tab", "EXTENDED MODE (CAPS + SYMBOL SHIFT)"),
    ("Left Shift", "CAPS SHIFT"),
    ("Ctrl, Right Shift", "SYMBOL SHIFT (positional mode: Right Shift)"),
    ("Ctrl+Alt", "Release the captured mouse"),
];

/// The Keys tab: every shortcut, from the table in `ui/keys.rs`.
pub fn keys_ui(ui: &mut egui::Ui) {
    use super::keys::{self, Section};
    ui.label(
        "The status bar shows who has the keyboard. Running a tape or project gives the Spectrum the keys. \
         Click the picture to play, or click a tool to edit. F-keys work in both.",
    );
    for section in Section::ALL {
        ui.add_space(super::theme::SPACE_M);
        ui.label(RichText::new(section.title()).strong());
        egui::Grid::new(("keys", section.title())).striped(true).num_columns(2).show(ui, |ui| {
            for b in keys::bindings().filter(|b| b.section == section) {
                ui.label(RichText::new(keys::label(b.chord)).monospace().strong());
                let when = b.when.label();
                if when.is_empty() {
                    ui.add(egui::Label::new(b.what).wrap());
                } else {
                    ui.add(egui::Label::new(format!("{} ({when})", b.what)).wrap());
                }
                ui.end_row();
            }
        });
    }
    // U7.2: the code editor's own keys (while its text has the keys).
    ui.add_space(super::theme::SPACE_M);
    ui.label(RichText::new("Code editor (while its text has the keys)").strong());
    egui::Grid::new("keys-code").striped(true).num_columns(2).show(ui, |ui| {
        for (k, what) in super::code::KEYS {
            ui.label(RichText::new(*k).monospace().strong());
            ui.add(egui::Label::new(*what).wrap());
            ui.end_row();
        }
    });
    // U5.0: the graphics editors' canvas keys (single letters there only).
    ui.add_space(super::theme::SPACE_M);
    ui.label(RichText::new("Graphics editors (while the canvas has the keys)").strong());
    egui::Grid::new("keys-gfx").striped(true).num_columns(2).show(ui, |ui| {
        for (k, what) in super::gfx::canvas::KEYS {
            ui.label(RichText::new(*k).monospace().strong());
            ui.add(egui::Label::new(*what).wrap());
            ui.end_row();
        }
    });
    // U5.4: the map editor's keys (single letters while its room view has them).
    ui.add_space(super::theme::SPACE_M);
    ui.label(RichText::new("Map editor (while the room view has the keys)").strong());
    egui::Grid::new("keys-map").striped(true).num_columns(2).show(ui, |ui| {
        for (k, what) in super::gfx::rooms::KEYS {
            ui.label(RichText::new(*k).monospace().strong());
            ui.add(egui::Label::new(*what).wrap());
            ui.end_row();
        }
    });
    ui.add_space(super::theme::SPACE_M);
    ui.label(RichText::new("The Spectrum's keyboard").strong());
    egui::Grid::new("keys-spectrum").striped(true).num_columns(2).show(ui, |ui| {
        for (k, what) in SPECTRUM_KEYS {
            ui.label(RichText::new(*k).monospace().strong());
            ui.add(egui::Label::new(*what).wrap());
            ui.end_row();
        }
    });
    ui.separator();
    ui.label(
        "Symbolic keyboard mode types what is printed on your keys: \" sends SYMBOL SHIFT+P, \
         + sends SYMBOL SHIFT+K, capitals send CAPS SHIFT. Positional mode maps keys by \
         their place on the Spectrum keyboard (for games).",
    );
    ui.label(
        RichText::new(
            "In play mode the menu bar appears when the pointer reaches the top edge (View > Keep the menu bar); Alt alone or the Menu key opens it from the keyboard, and a right-click on the picture opens the menus there (Ctrl+right-click while the light gun or Kempston mouse uses the mouse).",
        )
        .small()
        .weak(),
    );
}

// The About page is in help.rs (the Help tab).
