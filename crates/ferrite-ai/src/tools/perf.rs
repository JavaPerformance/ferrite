//! `performance` (S1 phase 3, docs/studio/PERF.md §7): the performance
//! view's numbers for the designer, read only in what it reports (it runs
//! the machine for the frames it measures, as `frame_budget` does): the
//! game's update rate and cadence against its target, the work an update
//! does against the T-states it may take, the worst updates (where they
//! started), the routines the time goes to, contention, interrupts and the
//! stack, so a model can answer "why did it slow down?".
//!
//! Updates are timed as the studio's tracker times them: at the Kit's
//! `fr_update` / `fr_update.go` when the build has them, else at the HALT
//! the program waits in (found in a short first pass, as the studio's
//! "Find the game loop" does for HALT loops), else per frame.

use std::collections::HashMap;
use std::fmt::Write as _;

use serde_json::json;

use super::machine::{inputs_schema, parse_script, run};
use super::{Args, Effect, Tool, ToolOutput, object};
use crate::workspace::Workspace;

pub fn tools() -> Vec<Tool> {
    vec![Tool::new(
        "performance",
        "The game's speed, as the studio's performance view measures it (exact emulated T-states, no host timing), \
         over N frames of play (with an optional input script): updates per second and the cadence (frames per \
         update: how often it slips past its target), work per update against the T-states the target allows \
         (average, worst 1 %, worst), the worst updates (frame and T-state they started at), the routines the time \
         goes to (T a frame, calls), contention, interrupt length and the lowest stack pointer. Updates are timed \
         at the Game Kit's fr_update, else at the HALT the main loop waits in, else per frame. Use it to find \
         why a game slows down and to check that a change made it faster. Needs CPU speed 1.",
        Effect::Machine,
        object(
            json!({
                "frames": {"type": "integer", "minimum": 10, "maximum": 3000, "description": "Frames to measure. Default 250 (5 s)."},
                "inputs": inputs_schema(),
                "joystick_kind": {"type": "string", "enum": ["kempston", "sinclair1", "sinclair2", "cursor", "fuller"]},
                "target": {"type": "integer", "minimum": 1, "maximum": 8, "description": "Frames per update to meet. Default: the Kit's rate, else the usual cadence."},
                "routines": {"type": "integer", "minimum": 1, "maximum": 40, "description": "How many routines to list. Default 10."}
            }),
            &[],
        ),
        performance,
    )]
}

/// One update (or frame): where it started, its length, its wait.
#[derive(Clone, Copy, Debug)]
struct Cycle {
    frame: u64,
    t: u32,
    frames: u32,
    period: u64,
    wait: u64,
}

/// Names by address: the nearest symbol at or before (local labels fold
/// into their routine).
struct Names(Vec<(u16, String)>);

impl Names {
    fn of(ws: &Workspace) -> Names {
        let mut v: Vec<(u16, String)> = ws.build.symbols.iter().map(|(n, a)| (*a, n.clone())).collect();
        // Globals before locals at the same address.
        v.sort_by(|x, y| x.0.cmp(&y.0).then(x.1.contains('.').cmp(&y.1.contains('.'))).then(x.1.cmp(&y.1)));
        Names(v)
    }

    fn routine(&self, pc: u16) -> String {
        let i = self.0.partition_point(|(a, _)| *a <= pc);
        if let Some(&(a, _)) = i.checked_sub(1).map(|j| &self.0[j])
            && pc - a < 0x1000
            && (a >= 0x4000) == (pc >= 0x4000)
        {
            // The first name at that address (globals sort first).
            let n = &self.0[self.0.partition_point(|(b, _)| *b < a)].1;
            return n.split('.').next().filter(|b| !b.is_empty()).unwrap_or(n).to_string();
        }
        if pc < 0x4000 { "ROM".into() } else { format!("${:04X}", pc & 0xFF00) }
    }

    fn describe(&self, pc: u16) -> String {
        let i = self.0.partition_point(|(a, _)| *a <= pc);
        match i.checked_sub(1).map(|j| &self.0[j]) {
            Some((a, n)) if *a == pc => format!("${pc:04X} ({n})"),
            Some((a, n)) if pc - a < 256 => format!("${pc:04X} ({n}+{})", pc - a),
            _ => format!("${pc:04X}"),
        }
    }
}

fn performance(ws: &mut Workspace, a: &Args) -> Result<ToolOutput, String> {
    if ws.machine.cpu_speed() != 1 {
        return Err("CPU speed is above 1: timing is not real (set speed 1 first)".into());
    }
    let frames = a.u64_or("frames", 250).clamp(10, 3000);
    let top = a.u64_or("routines", 10).clamp(1, 40) as usize;
    let mut script = parse_script(a)?;
    let names = Names::of(ws);
    let was = ws.machine.perf_on();
    // Where updates are timed: the Kit's probes, else the HALT the program
    // waits in (a short first pass), else frames.
    let kit = ws.symbol("fr_update").zip(ws.symbol("fr_update.go"));
    let mut how = String::new();
    let probes = match kit {
        Some((end, start)) => {
            how = "updates timed at the Kit's fr_update (wait) and fr_update.go (an update starts)".into();
            Some((end, start))
        }
        None => {
            ws.machine.set_perf(Some(zx::PerfConfig { profile: true, ..Default::default() }));
            let mut halts: HashMap<u16, u64> = HashMap::new();
            let mut none = crate::keys::InputScript::new(Vec::new(), zx::JoystickKind::Kempston);
            run(ws, frames.min(50), &mut none, None, |m| {
                for f in m.take_perf_frames() {
                    for c in &f.profile {
                        if m.peek(c.pc) == 0x76 && c.t > 4 * c.count {
                            *halts.entry(c.pc).or_default() += c.t as u64;
                        }
                    }
                }
                true
            });
            let best = halts.into_iter().max_by_key(|(a, t)| (*t, u16::MAX - a)).map(|(a, _)| a);
            if let Some(h) = best {
                how = format!(
                    "no Kit telemetry: updates timed at the HALT the program waits in, {} (found over 50 frames first)",
                    names.describe(h)
                );
            }
            best.map(|h| (h, h.wrapping_add(1)))
        }
    };
    let stack = ws.symbol("STACK_TOP").map(|top| (top.saturating_sub(ws.symbol("STACK_SIZE").unwrap_or(512)), top));
    ws.machine.set_perf(Some(zx::PerfConfig {
        probes: probes.map(|(e, s)| vec![e, s]).unwrap_or_default(),
        wait: probes,
        stack,
        profile: true,
        ..Default::default()
    }));
    // Measure from the next frame start.
    let mut recorded: Vec<zx::PerfFrame> = Vec::new();
    let mut addr_t: HashMap<u16, u64> = HashMap::new();
    let mut calls: HashMap<u16, u64> = HashMap::new();
    let mut cont: HashMap<u16, u64> = HashMap::new();
    let mut halted = 0u64;
    let o = run(ws, frames, &mut script, None, |m| {
        for mut f in m.take_perf_frames() {
            for c in &f.profile {
                let mut t = c.t as u64;
                if m.peek(c.pc) == 0x76 {
                    let own = (4 * c.count as u64).min(t);
                    halted += t - own;
                    t = own;
                }
                *addr_t.entry(c.pc).or_default() += t;
            }
            for n in &f.calls {
                if n.kind == zx::CallKind::Call {
                    *calls.entry(n.entry).or_default() += n.calls as u64;
                }
            }
            for &(pc, t) in &f.contention_code {
                *cont.entry(pc).or_default() += t as u64;
            }
            // (Only what the analysis needs is kept.)
            f.profile = Vec::new();
            f.calls = Vec::new();
            f.bins = Vec::new();
            f.contention_mem = Vec::new();
            recorded.push(f);
        }
        true
    });
    if !was {
        ws.machine.set_perf(None);
    }
    let complete: Vec<&zx::PerfFrame> = recorded.iter().filter(|f| f.complete).collect();
    if complete.is_empty() {
        return Err("no complete frame was recorded".into());
    }
    let model = ws.machine.model();
    let frame_t = complete[0].total as u64;
    let hz = model.frame_hz();
    let n = complete.len() as u64;
    // The cycles.
    let mut cycles: Vec<Cycle> = Vec::new();
    let mut ints: Vec<u64> = Vec::new();
    let mut lost = 0;
    let mut open_int: Option<u64> = None;
    let mut start: Option<(u64, u64, u32)> = None;
    let mut wait_from: Option<u64> = None;
    for f in &recorded {
        let base = f.frame * f.total as u64;
        if f.complete && f.ints == 0 {
            lost += 1;
        }
        for e in &f.events {
            let abs = base + e.t as u64;
            match e.kind {
                zx::PerfKind::Int => open_int = Some(abs),
                zx::PerfKind::IntEnd => {
                    if let Some(t0) = open_int.take() {
                        ints.push(abs - t0);
                    }
                }
                zx::PerfKind::Probe if probes.is_some_and(|p| p.0 == e.a) => {
                    wait_from.get_or_insert(abs);
                }
                zx::PerfKind::Probe if probes.is_some_and(|p| p.1 == e.a) => {
                    if let Some((s_abs, s_frame, s_t)) = start {
                        cycles.push(Cycle {
                            frame: s_frame,
                            t: s_t,
                            frames: (f.frame - s_frame) as u32,
                            period: abs - s_abs,
                            wait: wait_from.filter(|w| *w >= s_abs).map_or(0, |w| abs - w),
                        });
                    }
                    start = Some((abs, f.frame, e.t));
                    wait_from = None;
                }
                _ => {}
            }
        }
    }
    let per_frame = cycles.len() < 2;
    if per_frame {
        how = "not instrumented (no Kit telemetry, no HALT loop found): per frame, HALT as the wait".into();
        cycles = complete
            .iter()
            .map(|f| Cycle { frame: f.frame, t: 0, frames: 1, period: f.total as u64, wait: f.halted as u64 })
            .collect();
    }
    let noun = if per_frame { "frame" } else { "update" };
    let mut hist = [0u32; 9];
    for c in &cycles {
        hist[(c.frames.max(1) as usize - 1).min(8)] += 1;
    }
    let typical = hist.iter().enumerate().max_by_key(|(i, k)| (**k, usize::MAX - i)).map_or(1, |(i, _)| i as u32 + 1);
    let rate = ws.symbol("fr_rate").filter(|_| kit.is_some()).map(|r| ws.machine.peek(r) as u32).filter(|r| (1..=50).contains(r));
    let target = a.int("target").map(|t| t as u32).or(rate).unwrap_or(typical);
    let late = cycles.iter().filter(|c| c.frames > target).count();
    let mut streak = 0;
    let mut longest = 0;
    for c in &cycles {
        streak = if c.frames > target { streak + 1 } else { 0 };
        longest = longest.max(streak);
    }
    let available = target as u64 * frame_t;
    let mut work: Vec<u64> = cycles.iter().map(|c| c.period.saturating_sub(c.wait)).collect();
    let avg = work.iter().sum::<u64>() / work.len().max(1) as u64;
    work.sort_unstable();
    let worst = work.last().copied().unwrap_or(0);
    let worst1 = work.get(((work.len().saturating_sub(1)) as f64 * 0.99).round() as usize).copied().unwrap_or(0);
    let pct = |v: u64| v as f64 * 100.0 / available.max(1) as f64;
    let secs = n as f64 / hz;
    let mut s = String::new();
    let _ = writeln!(s, "{n} frames measured on the {} ({how}).", model.name());
    if let Some(stop) = &o.stop {
        let _ = writeln!(s, "run stopped early: {stop}");
    }
    let _ = writeln!(
        s,
        "rate: {:.1} {noun}s/s; cadence: usually every {typical} frame{}; target {target} frame{} ({}): {} late ({:.1} %), longest slip streak {longest}",
        cycles.len() as f64 / secs,
        if typical == 1 { "" } else { "s" },
        if target == 1 { "" } else { "s" },
        if a.int("target").is_some() {
            "as asked"
        } else if rate.is_some() {
            "the Kit's fr_rate"
        } else {
            "the usual cadence"
        },
        late,
        late as f64 * 100.0 / cycles.len().max(1) as f64
    );
    let hist_s: Vec<String> = hist
        .iter()
        .enumerate()
        .filter(|(_, k)| **k > 0)
        .map(|(i, k)| format!("{}{}:{k}", i + 1, if i == 8 { "+" } else { "" }))
        .collect();
    let _ = writeln!(s, "frames per {noun} (count): {}", hist_s.join(" "));
    let _ = writeln!(
        s,
        "work per {noun} (T-states not waiting) of {} available: average {} ({:.0} %), worst 1 % {} ({:.0} %), worst {} ({:.0} %); spare at the worst 1 %: {} T",
        available,
        avg,
        pct(avg),
        worst1,
        pct(worst1),
        worst,
        pct(worst),
        available as i64 - worst1 as i64
    );
    if !per_frame {
        let mut w: Vec<&Cycle> = cycles.iter().collect();
        w.sort_by(|x, y| (y.period - y.wait.min(y.period)).cmp(&(x.period - x.wait.min(x.period))).then(x.frame.cmp(&y.frame)));
        let list: Vec<String> = w
            .iter()
            .take(5)
            .map(|c| {
                let wk = c.period.saturating_sub(c.wait);
                format!("frame {} T {}: {} frame{}, work {wk} T ({:.0} %)", c.frame, c.t, c.frames, if c.frames == 1 { "" } else { "s" }, pct(wk))
            })
            .collect();
        let _ = writeln!(s, "worst {noun}s: {}", list.join("; "));
    }
    // The routines.
    let total: u64 = addr_t.values().sum::<u64>() + halted;
    let mut by: HashMap<String, (u64, u64, u64)> = HashMap::new();
    for (&pc, &t) in &addr_t {
        by.entry(names.routine(pc)).or_default().0 += t;
    }
    for (&pc, &k) in &calls {
        by.entry(names.routine(pc)).or_default().1 += k;
    }
    for (&pc, &t) in &cont {
        by.entry(names.routine(pc)).or_default().2 += t;
    }
    let mut rows: Vec<(String, (u64, u64, u64))> = by.into_iter().filter(|(_, v)| v.0 > 0).collect();
    rows.sort_by(|x, y| y.1.0.cmp(&x.1.0).then(x.0.cmp(&y.0)));
    let _ = writeln!(s, "time by routine (own instructions, T a frame, share, calls a frame, contention a frame):");
    for (name, (t, k, c)) in rows.iter().take(top) {
        let _ = writeln!(
            s,
            "  {name}: {} T ({:.1} %), {:.1} calls, {} contention",
            t / n,
            *t as f64 * 100.0 / total.max(1) as f64,
            *k as f64 / n as f64,
            c / n
        );
    }
    let _ = writeln!(s, "  halted: {} T a frame ({:.1} %)", halted / n, halted as f64 * 100.0 / total.max(1) as f64);
    let contention: u64 = complete.iter().map(|f| f.contention as u64).sum::<u64>() / n;
    let waiting: u64 = complete.iter().map(|f| f.contention_wait as u64).sum::<u64>() / n;
    let _ = writeln!(s, "contention: {contention} T a frame ({waiting} of it while waiting, which costs nothing)");
    if !ints.is_empty() {
        let _ = writeln!(
            s,
            "interrupt routine: {} T average, {} T worst; frames with no interrupt: {lost}",
            ints.iter().sum::<u64>() / ints.len() as u64,
            ints.iter().max().unwrap_or(&0)
        );
    }
    let lowest = recorded.iter().filter_map(|f| f.main_sp_min).min();
    let isr = recorded.iter().map(|f| f.isr_depth).max().unwrap_or(0);
    let _ = writeln!(
        s,
        "stack: lowest SP {}{}; deepest interrupt {isr} bytes",
        lowest.map_or("–".into(), |sp| format!("${sp:04X}")),
        match (stack, lowest) {
            (Some((_, hi)), Some(sp)) => format!(" ({} bytes of the declared stack)", hi.saturating_sub(sp)),
            _ => String::new(),
        }
    );
    Ok(ToolOutput::text(s))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::workspace::Workspace;

    /// A HALT loop without the Kit whose every 8th update overruns: the
    /// tool finds the HALT, the cadence, the worst updates and the heavy
    /// routine.
    #[test]
    fn performance_of_a_halt_loop() {
        let src = "        org $8000\nstart:  ei\nmain:   halt\n        call update\n        jr main\n\
                   update: ld hl,count\n        inc (hl)\n        ld a,(hl)\n        and 7\n        call z,heavy\n        ret\n\
                   heavy:  ld bc,3000\nh1:     dec bc\n        ld a,b\n        or c\n        jr nz,h1\n        ret\n\
                   count:  db 0\n        end start\n";
        let b = zxc::build_asm(&[zxc::SourceFile::new("main.asm", src)], &zxc::Options::default()).unwrap();
        let root = std::env::temp_dir().join(format!("ferrite-ai-perf-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let mut ws = Workspace::new(&root).unwrap();
        ws.machine.load_file("t.tap", &b.tap("t")).unwrap();
        let mut syms: Vec<(String, u16)> =
            ["start", "main", "update", "heavy", "count"].iter().filter_map(|n| b.symbol(n).map(|a| (n.to_string(), a))).collect();
        syms.sort();
        ws.build.symbols = syms;
        let r = super::super::Registry::new();
        let out = r.call(&mut ws, "run_frames", &json!({"frames": 300}));
        assert!(!out.is_error, "{}", out.text_content());
        let out = r.call(&mut ws, "performance", &json!({"frames": 200}));
        let t = out.text_content();
        eprintln!("{t}");
        assert!(!out.is_error, "{t}");
        assert!(t.contains("updates timed at the HALT the program waits in, $8001 (main)"), "{t}");
        assert!(t.contains("usually every 1 frame") && t.contains("1:") && t.contains("2:"), "{t}");
        assert!(t.contains("worst updates: frame "), "{t}");
        let heavy = t.lines().find(|l| l.trim_start().starts_with("heavy:")).unwrap_or("");
        assert!(!heavy.is_empty(), "{t}");
        // The first routine listed is the heavy one.
        let first = t.lines().skip_while(|l| !l.starts_with("time by routine")).nth(1).unwrap_or("");
        assert!(first.trim_start().starts_with("heavy:"), "{t}");
        let _ = std::fs::remove_dir_all(&root);
    }
}
