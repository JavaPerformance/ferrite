//! The performance view's report export (S1 phase 3, docs/studio/PERF.md
//! §6): a local Markdown file with PNG charts beside it. It is written to
//! a folder on this machine only; nothing is uploaded or published.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use crate::perf::{PerfStatus, SlowCycle, summary, thousands};
use crate::perf_lab::{Lab, headroom, matrix_table};

/// A small RGBA canvas for bar charts.
struct Canvas {
    w: u32,
    h: u32,
    px: Vec<u8>,
}

impl Canvas {
    fn new(w: u32, h: u32) -> Canvas {
        let mut px = vec![0u8; (w * h * 4) as usize];
        for p in px.chunks_mut(4) {
            p.copy_from_slice(&[24, 26, 30, 255]);
        }
        Canvas { w, h, px }
    }

    fn rect(&mut self, x0: i64, y0: i64, x1: i64, y1: i64, c: [u8; 4]) {
        for y in y0.max(0)..y1.min(self.h as i64) {
            for x in x0.max(0)..x1.min(self.w as i64) {
                let i = ((y as u32 * self.w + x as u32) * 4) as usize;
                self.px[i..i + 4].copy_from_slice(&c);
            }
        }
    }

    fn save(&self, path: &Path) -> Result<(), String> {
        crate::screenshot::write_png(path, self.w, self.h, &self.px)
    }
}

const GOOD: [u8; 4] = [90, 190, 110, 255];
const BAD: [u8; 4] = [225, 80, 70, 255];
const GRID: [u8; 4] = [70, 74, 82, 255];
const LINE: [u8; 4] = [235, 200, 80, 255];

/// The cadence histogram: a bar per length (1-8, 9+ frames), red past
/// the target.
fn cadence_png(hist: &[u32; 9], target: u32, path: &Path) -> Result<(), String> {
    let mut c = Canvas::new(480, 200);
    let max = hist.iter().copied().max().unwrap_or(0).max(1);
    for (i, &n) in hist.iter().enumerate() {
        let x = 20 + i as i64 * 50;
        // (A length seen at all gets a bar that shows.)
        let h = ((n as u64 * 170 / max as u64) as i64).max(if n > 0 { 4 } else { 0 });
        c.rect(x, 190 - h, x + 38, 190, if i as u32 + 1 <= target { GOOD } else { BAD });
    }
    c.rect(10, 190, 470, 191, GRID);
    c.save(path)
}

/// Work per cycle over the run, against the T-states the target gives
/// (the yellow line, at half height: the scale goes to twice the budget,
/// longer cycles reach the top).
fn work_png(cycles: &[SlowCycle], available: u32, path: &Path) -> Result<(), String> {
    let w = 800u32;
    let mut c = Canvas::new(w, 220);
    if cycles.is_empty() {
        return c.save(path);
    }
    let max = (available as u64 * 2).max(1);
    let n = cycles.len();
    for x in 0..w as usize - 20 {
        // The worst cycle under each column.
        let a = x * n / (w as usize - 20);
        let b = ((x + 1) * n / (w as usize - 20)).max(a + 1).min(n);
        let worst = cycles[a..b].iter().map(|c| c.work).max().unwrap_or(0);
        let h = (worst as u64).min(max) * 190 / max;
        let col = if worst > available { BAD } else { GOOD };
        c.rect(10 + x as i64, 210 - h as i64, 11 + x as i64, 210, col);
    }
    let y = 210 - (available as u64 * 190 / max) as i64;
    c.rect(10, y, w as i64 - 10, y + 1, LINE);
    c.rect(10, 210, w as i64 - 10, 211, GRID);
    c.save(path)
}

/// Write the report into `dir` (created): `report.md`, `cadence.png` and,
/// with a replay run, `work.png`. `describe` names addresses.
pub fn export(dir: &Path, title: &str, p: &PerfStatus, lab: &Lab, describe: &dyn Fn(u16) -> String) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut md = format!("# Performance report: {title}\n\nA local report from Ferrite's performance view (never published).\n\n");
    let _ = writeln!(md, "## Summary\n");
    for l in summary(p, 100.0, false) {
        let _ = writeln!(md, "    {l}");
    }
    md.push('\n');
    // The cadence: the replay's when there is one (deterministic), else
    // the live statistics'.
    let run = lab.run.as_deref();
    let status = run.map_or(p, |r| &r.status);
    if let Some(c) = &status.cadence {
        let _ = writeln!(
            md,
            "## Cadence ({} {}s{})\n",
            c.cycles,
            c.kind.noun(),
            run.map_or(String::new(), |r| format!(", replay \"{}\"", r.label))
        );
        cadence_png(&c.hist, c.target, &dir.join("cadence.png"))?;
        let _ = writeln!(md, "![Frames per {}](cadence.png)\n", c.kind.noun());
        let _ = writeln!(md, "| Frames | {}s | Share |\n|---|---|---|", c.kind.noun());
        let total = c.hist.iter().sum::<u32>().max(1);
        for (i, &n) in c.hist.iter().enumerate().filter(|(_, n)| **n > 0) {
            let _ = writeln!(md, "| {}{} | {n} | {:.1} % |", i + 1, if i == 8 { "+" } else { "" }, n as f32 * 100.0 / total as f32);
        }
        let _ = writeln!(
            md,
            "\nTarget {} frame{} ({}): {}, {:.1} % on time; longest slip streak {}; jitter {:.2} ms.\n",
            c.target,
            if c.target == 1 { "" } else { "s" },
            match c.target_source {
                crate::perf::TargetSource::Manual => "set",
                crate::perf::TargetSource::FrameModule => "the frame module's rate",
                crate::perf::TargetSource::Typical => "the usual cadence",
            },
            if c.pass { "PASS" } else { "FAIL" },
            c.on_time * 100.0,
            c.longest_slip,
            c.jitter_ms
        );
    }
    if let Some(b) = &status.budget {
        let pct = |v: u32| v as f32 * 100.0 / b.available.max(1) as f32;
        let _ = writeln!(
            md,
            "## Budget\n\nWork per {}: {} T average ({:.0} %), {} T worst 1 % ({:.0} %), {} T worst ({:.0} %) of {} T; waits {:.0} % of the time.\n",
            b.kind.noun(),
            thousands(b.avg as u64),
            pct(b.avg),
            thousands(b.worst1 as u64),
            pct(b.worst1),
            thousands(b.worst as u64),
            pct(b.worst),
            thousands(b.available as u64),
            b.wait_share * 100.0
        );
        if let Some(r) = run {
            work_png(&r.cycles, b.available, &dir.join("work.png"))?;
            let _ = writeln!(md, "![Work per {} over the replay](work.png)\n", b.kind.noun());
        }
    }
    let worst = if status.worst.is_empty() { &p.worst } else { &status.worst };
    if !worst.is_empty() {
        let _ = writeln!(md, "## The worst {}s\n\n| Started | Frames | Work |\n|---|---|---|", worst[0].kind.noun());
        for w in worst {
            let _ = writeln!(md, "| frame {} T {} | {} | {} T |", w.start, w.start_t, w.frames, thousands(w.work as u64));
        }
        md.push('\n');
    }
    if let Some(r) = run {
        let _ = writeln!(md, "## Routines (replay \"{}\", {} frames)\n\n| Routine | T a frame | Calls a frame | Contention a frame |\n|---|---|---|---|", r.label, r.frames);
        let f = r.frames.max(1) as f64;
        for x in r.routines.iter().take(15) {
            let _ = writeln!(
                md,
                "| {} | {:.0} | {:.1} | {:.0} |",
                x.name,
                x.t as f64 / f,
                x.calls as f64 / f,
                x.contention as f64 / f
            );
        }
        md.push('\n');
        let items: Vec<(String, u64, u64)> = r.routines.iter().map(|x| (x.name.clone(), x.calls, x.t)).collect();
        if let Some(h) = headroom(&r.status, &items, r.cycles.len()) {
            let _ = writeln!(md, "## Headroom\n\n{}.\n", h.text());
        }
    }
    if let Some(c) = &lab.compare {
        let _ = writeln!(md, "## A/B: \"{}\" against \"{}\"\n\n{}\n\n| | A | B | Change |\n|---|---|---|---|", c.b, c.a, c.summary);
        for m in &c.metrics {
            let _ = writeln!(md, "| {} | {} | {} | {:+.1} |", m.name, m.show(m.a), m.show(m.b), m.delta());
        }
        if !c.routines.is_empty() {
            let _ = writeln!(md, "\n| Routine | A (T a frame) | B | Change |\n|---|---|---|---|");
            for r in c.routines.iter().take(12) {
                let _ = writeln!(md, "| {} | {:.0} | {:.0} | {:+.0} |", r.name, r.a, r.b, r.b - r.a);
            }
        }
        md.push('\n');
    }
    if let Some(g) = &lab.detected {
        let _ = writeln!(md, "## The game loop\n\n{}.\n", g.text(describe));
    }
    if let Some(m) = &lab.matrix {
        let _ = writeln!(
            md,
            "## The model matrix\n\nEach model loads the tape afresh and gets the session's inputs at the same time after loading (so the recording's own model can differ a little from the replay above). Rates are over the updates (loading left out); the worst update includes pauses and level changes.\n\n{}",
            matrix_table(m)
        );
    }
    let path = dir.join("report.md");
    std::fs::write(&path, md).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(path)
}
