//! The Statistics tab's lab sections (S1 phases 2-3, docs/studio/PERF.md
//! §5-§6): the slow updates caught (each replayed from the session
//! history at full detail), replay profiling and A/B compare, the game
//! loop, headroom, the model matrix and the report.

use std::path::PathBuf;
use std::sync::Arc;

use egui::{Color32, RichText};

use super::Action;
use super::theme;
use crate::emu::PerfCmd;
use crate::perf::{CycleKind, PerfStatus, thousands};
use crate::perf_lab::{Lab, LabCmd, Names, headroom};
use crate::symbols::Symbols;

const GOOD: Color32 = theme::OK;
const BAD: Color32 = theme::ERROR;
const WARN: Color32 = theme::WARN;

fn mono(s: String) -> RichText {
    RichText::new(s).monospace().size(11.5)
}

fn heading(ui: &mut egui::Ui, s: &str) {
    ui.add_space(4.0);
    ui.label(RichText::new(s).strong());
}

/// What the lab sections need from the studio: the symbols, the current
/// build's tape (asked only when Compare is pressed) and where reports go.
pub struct LabEnv<'a> {
    pub symbols: &'a Symbols,
    pub build: &'a dyn Fn() -> Option<(String, Vec<u8>)>,
    pub report_dir: Option<PathBuf>,
    pub title: String,
    /// The source line of the code at an address (the build's debug
    /// info), to open it in the Editor.
    pub source: &'a dyn Fn(u16) -> Option<(PathBuf, usize)>,
    /// The `.fdbg`'s variables at an address range (`perf_lab::data_name`).
    pub data: &'a dyn Fn(u16, u16) -> Option<String>,
}

impl LabEnv<'_> {
    /// Memory named: the build's variables there, else the nearest symbol.
    pub fn describe_data(&self, addr: u16, len: u16) -> String {
        match (self.data)(addr, len) {
            Some(v) => format!("{v} (${addr:04X})"),
            None => format!("{} (${addr:04X})", self.symbols.describe(addr)),
        }
    }
}

/// The project's source line of the code at `pc` (the last build's debug
/// info): the file's path and the line, to open in the Editor.
pub fn source_line(project: &super::project::ProjectWindow, pc: u16) -> Option<(PathBuf, usize)> {
    let (dir, b) = (project.dir()?, project.built()?);
    let info = &b.project.build.debug;
    let r = info.line_at(zxc_debug::Addr::flat(pc)).filter(|r| r.line > 0)?;
    let f = info.files.get(r.file as usize)?;
    Some((dir.join(&f.path), r.line as usize))
}

/// A routine's name, a link to its hottest line in the Editor when the
/// build knows it.
pub fn routine_link(ui: &mut egui::Ui, env: &LabEnv<'_>, name: &str, at: u16, actions: &mut Vec<Action>) {
    match (env.source)(at) {
        Some((path, line)) => {
            let file = path.file_name().map_or(String::new(), |f| f.to_string_lossy().to_string());
            if ui.link(mono(name.to_string())).on_hover_text(format!("Open {file}:{line} in the Editor (${at:04X})")).clicked() {
                actions.push(Action::AsmOpenAt { path, line });
            }
        }
        None => {
            ui.label(mono(name.to_string()));
        }
    }
}

fn send(actions: &mut Vec<Action>, env: &LabEnv<'_>, c: LabCmd) {
    actions.push(Action::Perf(PerfCmd::Lab(c, Names(Arc::new(env.symbols.clone())))));
}

/// The lab's sections, under the cadence and budget.
pub fn lab_ui(ui: &mut egui::Ui, p: &PerfStatus, env: &LabEnv<'_>, actions: &mut Vec<Action>) {
    let empty = Lab::default();
    let lab = p.lab.as_deref().unwrap_or(&empty);
    let noun = p.cadence.as_ref().map_or(CycleKind::Frames, |c| c.kind).noun();
    if let Some(b) = &lab.busy {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(b);
        });
    }
    if let Some(m) = &lab.message {
        ui.label(RichText::new(m).small().color(WARN));
    }
    // Two columns: how updates are timed (everything depends on it) and
    // the slow ones caught live; the replays, A/B, headroom, the models
    // and the report.
    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            ui.set_width(480.0);
            loop_ui(ui, p, lab, env, actions);
            slow_ui(ui, p, lab, env, noun, actions);
        });
        ui.separator();
        ui.vertical(|ui| {
            replay_ui(ui, lab, env, actions);
            headroom_ui(ui, p, lab);
            matrix_ui(ui, lab, env, actions);
            report_ui(ui, lab, env, actions);
        });
    });
}

/// The report: a local Markdown file with PNG charts.
fn report_ui(ui: &mut egui::Ui, lab: &Lab, env: &LabEnv<'_>, actions: &mut Vec<Action>) {
    heading(ui, "Report");
    ui.horizontal_wrapped(|ui| {
        let dir = env.report_dir.clone();
        if ui
            .add_enabled(dir.is_some(), egui::Button::new("Export a report"))
            .on_hover_text("A Markdown file with PNG charts, written on this computer only (never uploaded)")
            .clicked()
            && let Some(d) = dir
        {
            send(actions, env, LabCmd::Export(d, env.title.clone()));
        }
        match &lab.report {
            Some(path) => ui.label(mono(path.display().to_string())),
            None => ui.label(RichText::new("the summary, cadence, budget, worst updates, the lab's results").small().weak()),
        };
    });
}

/// Slow updates: caught live, each a rewind point; Replay runs one again
/// from the history with the profiler at full detail.
fn slow_ui(ui: &mut egui::Ui, p: &PerfStatus, lab: &Lab, env: &LabEnv<'_>, noun: &str, actions: &mut Vec<Action>) {
    if p.cadence.as_ref().is_none_or(|c| c.kind == CycleKind::Frames) {
        return;
    }
    heading(ui, &format!("Slow {noun}s ({} caught)", p.slow.len()));
    if p.slow.is_empty() {
        ui.label(mono(format!("none: every {noun} met its target since the view opened")).color(GOOD));
    } else {
        ui.label(
            RichText::new(format!(
                "The newest first. Each is a rewind point: Replay runs it again from the session history, with its inputs, \
                 and times every routine in it."
            ))
            .small()
            .weak(),
        );
        egui::Grid::new("slow-updates").striped(true).spacing([10.0, 2.0]).show(ui, |ui| {
            for h in ["started", "frames", "work", "of the budget", ""] {
                ui.label(RichText::new(h).small().weak());
            }
            ui.end_row();
            for s in p.slow.iter().take(5) {
                let budget = s.target.max(1) * p.model.frame_tstates();
                ui.label(mono(format!("frame #{} T {}", s.start, thousands(s.start_t as u64))));
                ui.label(mono(format!("{} (target {})", s.frames, s.target)));
                ui.label(mono(format!("{} T", thousands(s.work as u64))));
                ui.label(mono(format!("{:.0} %", s.work as f32 * 100.0 / budget as f32)).color(BAD));
                if ui.small_button("Replay").on_hover_text("Run it again from the history with the profiler on").clicked() {
                    send(actions, env, LabCmd::ReplaySlow(*s));
                }
                ui.end_row();
            }
        });
    }
    let Some(d) = &lab.slow else { return };
    let c = &d.cycle;
    let line = match d.replayed {
        Some(r) if d.same() => mono(format!(
            "Replayed the {noun} from frame #{}: {} frames, work {} T: the same as measured live",
            c.start,
            r.frames,
            thousands(r.work as u64)
        ))
        .color(GOOD),
        Some(r) => mono(format!(
            "Replayed the {noun} from frame #{}: work {} T, live {} T (the history differs)",
            c.start,
            thousands(r.work as u64),
            thousands(c.work as u64)
        ))
        .color(BAD),
        None => mono(format!("The {noun} from frame #{} did not end inside the history", c.start)).color(WARN),
    };
    ui.label(line);
    let total = d.frames_t.max(1) as f32;
    egui::Grid::new("slow-routines").striped(true).spacing([10.0, 2.0]).show(ui, |ui| {
        for h in ["routine", "T", "of its frames", "calls", "contention"] {
            ui.label(RichText::new(h).small().weak());
        }
        ui.end_row();
        for r in d.routines.iter().take(8) {
            routine_link(ui, env, &r.name, r.hot, actions);
            ui.label(mono(thousands(r.t)));
            ui.label(mono(format!("{:.1} %", r.t as f32 * 100.0 / total)));
            ui.label(mono(r.calls.to_string()));
            ui.label(mono(thousands(r.contention)).color(Color32::GRAY));
            ui.end_row();
        }
    });
    if let Some(&(kind, bank, addr, t)) = d.memory.first() {
        let what = match kind {
            zx::AccessKind::Fetch => "code run from",
            zx::AccessKind::Read => "reading",
            zx::AccessKind::Write => "writing",
        };
        ui.label(mono(format!("most contention: {what} {}, bank {bank}: {} T", env.describe_data(addr, zx::PERF_CONT_BLOCK), thousands(t))));
    }
}

/// Replay profiling of the session's recording, and A/B compare.
fn replay_ui(ui: &mut egui::Ui, lab: &Lab, env: &LabEnv<'_>, actions: &mut Vec<Action>) {
    heading(ui, "Replay profiling and A/B compare");
    ui.label(
        RichText::new(
            "Replays the session's recording (the time travel history) on a machine of its own: the same \
             recording always gives the same numbers. Pin a run, change and build the program, then compare \
             the same inputs on the new build.",
        )
        .small()
        .weak(),
    );
    ui.horizontal_wrapped(|ui| {
        let idle = lab.busy.is_none();
        if ui.add_enabled(idle, egui::Button::new("Profile the session")).clicked() {
            send(actions, env, LabCmd::ProfileSession);
        }
        if ui.add_enabled(idle && lab.run.is_some(), egui::Button::new("Pin as baseline")).clicked() {
            send(actions, env, LabCmd::PinBaseline);
        }
        if ui
            .add_enabled(idle && lab.baseline.is_some(), egui::Button::new("Compare with the current build"))
            .on_hover_text("The same inputs on the project's last build (else the session's own tape again)")
            .clicked()
        {
            let tape = (env.build)().map(|(n, d)| (n, Arc::new(d)));
            send(actions, env, LabCmd::Compare(tape));
        }
        if ui.add_enabled(idle, egui::Button::new("Clear")).clicked() {
            send(actions, env, LabCmd::Clear);
        }
    });
    if let Some(r) = &lab.run {
        let s = &r.status;
        let b = s.budget.clone().unwrap_or_default();
        ui.label(mono(format!(
            "\"{}\": {} frames, {:.1} {}s/s · work {} T average, {} T worst 1 %, {} T worst{}",
            r.label,
            r.frames,
            r.per_s(),
            s.cadence.as_ref().map_or("frame", |c| c.kind.noun()),
            thousands(r.avg_work() as u64),
            thousands(b.worst1 as u64),
            thousands(b.worst as u64),
            if lab.baseline.as_ref().is_some_and(|x| Arc::ptr_eq(x, r)) { " · the baseline" } else { "" }
        )));
    }
    if let Some(a) = &lab.baseline
        && lab.run.as_ref().is_none_or(|r| !Arc::ptr_eq(a, r))
    {
        ui.label(mono(format!("baseline \"{}\": {} frames, work {} T average", a.label, a.frames, thousands(a.avg_work() as u64))));
    }
    let Some(c) = &lab.compare else { return };
    let color = match c.helped {
        Some(true) => GOOD,
        Some(false) => BAD,
        None => Color32::GRAY,
    };
    ui.label(RichText::new(&c.summary).strong().color(color));
    ui.horizontal_top(|ui| {
        egui::Grid::new("ab-metrics").striped(true).spacing([12.0, 2.0]).show(ui, |ui| {
            let per = format!("per {}", c.kind.noun());
            for h in [per.as_str(), "A (baseline)", "B", "change"] {
                ui.label(RichText::new(h).small().weak());
            }
            ui.end_row();
            for m in &c.metrics {
                ui.label(mono(m.name.to_string()));
                ui.label(mono(m.show(m.a)));
                ui.label(mono(m.show(m.b)));
                let col = match m.better() {
                    Some(true) => GOOD,
                    Some(false) => BAD,
                    None => Color32::GRAY,
                };
                ui.label(mono(format!("{:+.1}", m.delta())).color(col));
                ui.end_row();
            }
        });
        ui.add_space(24.0);
        if !c.routines.is_empty() {
            egui::Grid::new("ab-routines").striped(true).spacing([12.0, 2.0]).show(ui, |ui| {
                for h in ["routine (T a frame)", "A", "B", "change"] {
                    ui.label(RichText::new(h).small().weak());
                }
                ui.end_row();
                for r in c.routines.iter().take(8) {
                    ui.label(mono(r.name.clone()));
                    ui.label(mono(format!("{:.0}", r.a)));
                    ui.label(mono(format!("{:.0}", r.b)));
                    let d = r.b - r.a;
                    ui.label(mono(format!("{d:+.0}")).color(if d > 0.0 { BAD } else { GOOD }));
                    ui.end_row();
                }
            });
        }
        // The cadence histograms, A over B.
        let (ha, hb) = &c.hist;
        let max = ha.iter().chain(hb.iter()).copied().max().unwrap_or(0).max(1) as f32;
        ui.add_space(24.0);
        ui.vertical(|ui| {
            ui.label(RichText::new(format!("frames per {} (A grey, B below)", c.kind.noun())).small().weak());
        egui::Grid::new("ab-cadence").spacing([8.0, 1.0]).show(ui, |ui| {
            for i in 0..9 {
                if ha[i] == 0 && hb[i] == 0 {
                    continue;
                }
                ui.label(mono(format!("{:>2} fr", if i == 8 { "9+".to_string() } else { (i + 1).to_string() })));
                ui.vertical(|ui| {
                    for (n, col) in [(ha[i], Color32::GRAY), (hb[i], color)] {
                        let (rect, _) = ui.allocate_exact_size(egui::vec2(140.0, 6.0), egui::Sense::hover());
                        let w = n as f32 / max * 140.0;
                        ui.painter().rect_filled(egui::Rect::from_min_size(rect.min, egui::vec2(w, 5.0)), 1.0, col);
                    }
                });
                ui.label(mono(format!("{} → {}", ha[i], hb[i])));
                ui.end_row();
            }
        });
        });
    });
}

/// The game loop: the Kit's, or found.
fn loop_ui(ui: &mut egui::Ui, p: &PerfStatus, lab: &Lab, env: &LabEnv<'_>, actions: &mut Vec<Action>) {
    heading(ui, "Game loop");
    ui.horizontal_wrapped(|ui| {
        if ui
            .add_enabled(lab.busy.is_none(), egui::Button::new("Find the game loop"))
            .on_hover_text("Profile a copy of the machine for 6 s: where the program waits for the next frame")
            .clicked()
        {
            send(actions, env, LabCmd::FindLoop);
        }
        if p.telemetry {
            ui.label(RichText::new("the Kit's telemetry times this program's updates").small().weak());
        } else if p.detected {
            ui.label(RichText::new("the updates above are timed at the loop found").small().color(GOOD));
        }
    });
    if let Some(g) = &lab.detected {
        let col = if g.confidence >= 0.8 { GOOD } else { WARN };
        ui.label(mono(g.text(|a| env.symbols.describe(a))).color(col));
    }
}

/// Spare T-states, and how many more of the busiest per-object routine fit.
fn headroom_ui(ui: &mut egui::Ui, p: &PerfStatus, lab: &Lab) {
    // The replay's routines (every routine), else the Kit's timed ones.
    let (status, items, cycles): (&PerfStatus, Vec<(String, u64, u64)>, usize) = match &lab.run {
        Some(r) => (&r.status, r.routines.iter().map(|x| (x.name.clone(), x.calls, x.t)).collect(), r.cycles.len()),
        None => {
            let secs = p.seconds.max(1e-6);
            let cycles = p.cadence.as_ref().map_or(0, |c| c.cycles);
            let items = p
                .routines
                .iter()
                .map(|r| {
                    let calls = (r.calls_per_s * secs).round() as u64;
                    (r.routine.name.clone(), calls, (r.avg as f64 * calls as f64) as u64)
                })
                .collect();
            (p, items, cycles)
        }
    };
    // (Only with updates timed: per frame, the spare time is a guess.)
    if status.cadence.as_ref().is_none_or(|c| c.kind == CycleKind::Frames) {
        return;
    }
    let Some(h) = headroom(status, &items, cycles) else { return };
    heading(ui, "Headroom");
    let col = if h.spare_worst1 < 0 { BAD } else { GOOD };
    ui.label(mono(h.text()).color(col));
}

/// The session's recording on every model.
fn matrix_ui(ui: &mut egui::Ui, lab: &Lab, env: &LabEnv<'_>, actions: &mut Vec<Action>) {
    heading(ui, "Model matrix");
    ui.horizontal_wrapped(|ui| {
        if ui.add_enabled(lab.busy.is_none(), egui::Button::new("Run the session on every model")).clicked() {
            send(actions, env, LabCmd::Matrix);
        }
        ui.label(
            RichText::new("48K, 128K, +2A/+3 and Pentagon: each loads the tape afresh and gets the session's inputs at the same time after loading")
                .small()
                .weak(),
        );
    });
    let Some(rows) = &lab.matrix else { return };
    egui::Grid::new("model-matrix").striped(true).spacing([12.0, 2.0]).show(ui, |ui| {
        for h in ["model", "rate", "cadence", "late", "overruns", "worst 1 %", "lowest SP", "interrupt stack"] {
            ui.label(RichText::new(h).small().weak());
        }
        ui.end_row();
        for r in rows.iter() {
            ui.label(mono(r.model.name().to_string()));
            if let Some(e) = &r.error {
                ui.label(RichText::new(e).small().color(BAD));
                ui.end_row();
                continue;
            }
            ui.label(mono(format!("{:.1}/s", r.per_s)));
            ui.label(mono(format!("every {}", r.typical)));
            ui.label(mono(format!("{:.1} %", r.late * 100.0)).color(if r.late > 0.05 { BAD } else { GOOD }));
            ui.label(mono(r.overruns.to_string()));
            ui.label(
                mono(format!("{} T ({:.0} %)", thousands(r.worst1 as u64), r.worst1_share * 100.0))
                    .color(if r.worst1_share > 1.0 { BAD } else { GOOD }),
            );
            ui.label(mono(r.lowest_sp.map_or("–".into(), |sp| format!("${sp:04X}"))));
            ui.label(mono(format!("{} bytes", r.isr_depth)));
            ui.end_row();
        }
    });
}
