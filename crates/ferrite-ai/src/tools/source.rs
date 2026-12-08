//! Source-level debugging of compiled C and BASIC (milestone M5), through
//! the `zxdb` engine the studio's Source panel uses: `debug_run` with
//! `file:line` breakpoints (conditions in the source language) and
//! variable watches, `step` by line, `variables` (values by name, the call
//! stack, locals), `disassemble` with source lines, and `frame_budget`
//! per function and line. Addresses and labels keep working everywhere.

use std::fmt::Write as _;

use serde_json::{Value, json};
use zx::{Condition, Watchpoint};
use zxdb::{Access, Engine, Stop, StopKind, Verdict, regs};

use super::{Args, Effect, Tool, ToolOutput, object};
use crate::keys::InputScript;
use crate::workspace::Workspace;

pub fn tools() -> Vec<Tool> {
    vec![Tool::new(
        "variables",
        "Read the variables of compiled C or BASIC code by name, where the machine is stopped (after debug_run or \
         step): `names` are expressions in the source language: `score`, `hero.lives`, `grid(3, 4)` (BASIC), \
         `p->x`, `pts[2].y`, `*q`, `lives = 0 AND x > 10`. Values are typed (records and arrays are expanded); a \
         value the optimised build does not keep at this point says \"optimised out\" (never a stale value). \
         Without names: the locals of the frame. Also lists the call stack with arguments. frame 0 is the \
         innermost (where the CPU is), 1 its caller...",
        Effect::ReadOnly,
        object(
            json!({
                "names": {"type": "array", "maxItems": 32, "items": {"type": "string"}, "description": "Expressions to evaluate."},
                "frame": {"type": "integer", "minimum": 0, "maximum": 63, "description": "Call stack frame. Default 0."},
                "globals": {"type": "boolean", "description": "Also list the global variables. Default false."},
                "stack": {"type": "boolean", "description": "List the call stack. Default true."}
            }),
            &[],
        ),
        variables,
    )]
}

/// `file:line` (a source location) rather than an address or a label.
pub(crate) fn source_location(s: &str) -> Option<(String, u32)> {
    let (file, line) = s.trim().rsplit_once(':')?;
    let line: u32 = line.trim().parse().ok()?;
    let ext = file.rsplit_once('.')?.1.to_ascii_lowercase();
    ["c", "h", "bas", "bi", "asm", "s", "inc", "z80"].contains(&ext.as_str()).then(|| (file.trim().to_string(), line))
}

pub(crate) fn engine(ws: &Workspace) -> Result<Engine, String> {
    let d = ws.build.debug.clone().ok_or("no debug information: build the project first (build or run_build)")?;
    let mut e = Engine::new();
    e.set_debug_info(Some(d));
    Ok(e)
}

/// The text of a source line (from the project).
fn line_text(ws: &Workspace, file: &str, line: u32) -> Option<String> {
    let t = ws.read_text(file).ok()?;
    t.lines().nth(line.checked_sub(1)? as usize).map(|l| l.trim_end().to_string())
}

/// A stop for the model: where (the source line), why, the call stack and
/// the locals.
pub(crate) fn report(ws: &Workspace, e: &Engine, stop: &Stop, frames: u64) -> String {
    let mut s = String::new();
    let why = match &stop.kind {
        StopKind::Breakpoint { id } => {
            let b = e.breakpoints().iter().find(|b| b.id == *id);
            match b {
                Some(b) => format!(
                    "breakpoint {}:{}{}{}",
                    b.file,
                    b.line,
                    b.condition.as_ref().map(|c| format!(" (condition {c})")).unwrap_or_default(),
                    if b.hits > 1 { format!(", hit {} times", b.hits) } else { String::new() }
                ),
                None => "breakpoint".into(),
            }
        }
        StopKind::Data { id, write, old, new, .. } => {
            let b = e.data_breakpoints().iter().find(|b| b.id == *id);
            let what = b.map_or("a variable".into(), |b| b.expr.clone());
            let hex = |v: &[u8]| v.iter().map(|x| format!("{x:02X}")).collect::<Vec<_>>().join(" ");
            if *write {
                format!("{what} written by the instruction at {:04X} (bytes {} -> {})", stop.pc, hex(old), hex(new))
            } else {
                format!("{what} read by the instruction at {:04X}", stop.pc)
            }
        }
        StopKind::Step => "step finished".into(),
        StopKind::Other(r) => format!("{r:?}"),
    };
    let _ = writeln!(s, "stopped after {frames} frames: {why}");
    match &stop.at {
        Some(at) => {
            let _ = writeln!(
                s,
                "at {}:{}{}{}",
                at.file,
                at.line,
                at.function.as_ref().map(|f| format!(" in {f}")).unwrap_or_default(),
                if stop.mid_line { " (inside the line)" } else { "" }
            );
            if let Some(t) = line_text(ws, &at.file, at.line) {
                let _ = writeln!(s, "{:>5} | {}", at.line, t.trim_start());
                // The variables the line uses (globals included).
                let r = regs(&ws.machine);
                let mem = |a: u16| ws.machine.peek(a);
                let mut seen: Vec<String> = Vec::new();
                let mut vals = Vec::new();
                for (i, c) in t.char_indices() {
                    let starts = (c.is_alphabetic() || c == '_') && !t[..i].ends_with(|p: char| p.is_alphanumeric() || p == '_' || p == '.' || p == '>');
                    if !starts {
                        continue;
                    }
                    let Some(w) = zxdb::inspect::hover_text(&t, t[..i].chars().count()) else { continue };
                    if seen.contains(&w) || seen.len() >= 12 {
                        continue;
                    }
                    seen.push(w.clone());
                    let v = e.evaluate(&w, &r, &mem, 0);
                    if v.value.is_ok() && v.children.is_none() {
                        vals.push(format!("{} = {}", w, v.value.unwrap_or_default()));
                    }
                }
                if !vals.is_empty() {
                    let _ = writeln!(s, "on this line: {}", vals.join(", "));
                }
            }
        }
        None => {
            let _ = writeln!(s, "at {:04X} (no source line)", ws.machine.cpu().pc);
        }
    }
    let r = regs(&ws.machine);
    let mem = |a: u16| ws.machine.peek(a);
    let stack = e.stack(&r, &mem);
    if stack.len() > 1 || stack.first().is_some_and(|f| f.function.is_some()) {
        let _ = writeln!(s, "call stack:");
        for f in stack.iter().take(12) {
            let _ = writeln!(s, "  #{} {}", f.index, f.describe());
        }
    }
    let locals = e.locals(&r, &mem, 0);
    if !locals.is_empty() {
        let _ = writeln!(s, "locals:");
        for l in locals.iter().take(30) {
            let _ = writeln!(s, "  {}", shown(l));
        }
    }
    let _ = write!(s, "{}", super::machine::registers_text(ws).lines().next().unwrap_or(""));
    s
}

fn shown(v: &zxdb::Shown) -> String {
    match &v.value {
        Ok(x) => format!("{} = {x}{}", v.name, if v.type_name.is_empty() { String::new() } else { format!(" ({})", v.type_name) }),
        Err(e) => format!("{}: {e}", v.name),
    }
}

/// Run frames with the engine handling the stops (conditions it tests,
/// steps); the machine's own breakpoints stop as `Other`.
fn run_engine(ws: &mut Workspace, e: &mut Engine, frames: u64, script: &mut InputScript) -> (u64, Option<Stop>, Option<String>) {
    let mut result = (0, None, None);
    'frames: for f in 0..frames {
        if ws.cancel.load(std::sync::atomic::Ordering::Relaxed) {
            result.2 = Some("cancelled".into());
            break;
        }
        let m = &mut ws.machine;
        script.apply(m, f);
        m.set_frame_skip(f + 2 < frames);
        result.0 = f + 1;
        loop {
            let st = m.run_frame();
            if !st.breakpoint {
                break;
            }
            match e.on_stop(m) {
                Verdict::Resume => continue,
                Verdict::Stop(s) => {
                    result.1 = Some(s);
                    break 'frames;
                }
            }
        }
    }
    ws.machine.set_frame_skip(false);
    script.release(&mut ws.machine);
    result
}

/// `debug_run` with source breakpoints or variable watches: `bps` are
/// (address breakpoints with their emulator conditions); `sources`
/// (`file`, `line`, condition in the source language); `watches` the
/// address watchpoints; `vars` (variable, access).
pub(crate) fn debug_run(
    ws: &mut Workspace,
    a: &Args,
    bps: Vec<(u16, Option<String>)>,
    sources: Vec<(String, u32, Option<String>)>,
    watches: Vec<Watchpoint>,
    vars: Vec<(String, Access)>,
) -> Result<ToolOutput, String> {
    let mut e = engine(ws)?;
    let mut set = Vec::new();
    for (file, line, cond) in &sources {
        let id = e.add_breakpoint(file, *line, cond.as_deref()).map_err(|x| format!("breakpoint {file}:{line}: {x}"))?;
        let b = e.breakpoints().iter().find(|b| b.id == id).expect("added");
        let how = match b.sites.first().map(|s| &s.test) {
            Some(zxdb::Test::Host(_, why)) => format!(" (condition tested by the debugger: {why})"),
            _ => String::new(),
        };
        set.push(format!("{}:{}{}{how}", b.file, b.line, if b.line != *line { format!(" (line {line} has no code)") } else { String::new() }));
    }
    for (v, acc) in &vars {
        let id = e.add_data_breakpoint(v, *acc, &ws.machine).map_err(|x| format!("watch {v}: {x}"))?;
        let b = e.data_breakpoints().iter().find(|b| b.id == id).expect("added");
        set.push(format!("watch {} ({} bytes at {:04X}, {})", b.expr, b.len, b.addr, b.type_name));
    }
    for (addr, c) in &bps {
        if let Some(c) = c {
            Condition::parse(c).map_err(|x| format!("condition at {addr:04X}: {x}"))?;
        }
    }
    let merged = zxdb::merge_breakpoints(&bps, &e.machine_breakpoints());
    let pcs: Vec<u16> = merged.iter().map(|(p, _)| *p).collect();
    ws.machine.set_breakpoints(&pcs);
    for (p, c) in &merged {
        ws.machine.set_breakpoint_condition(*p, c.as_deref())?;
    }
    let mut all = watches;
    all.extend(e.machine_watchpoints());
    ws.machine.set_watchpoints(&all);
    let max = a.u64_or("max_frames", 500).clamp(1, super::machine::MAX_FRAMES);
    let mut script = super::machine::parse_script(a)?;
    let (frames, stop, other) = run_engine(ws, &mut e, max, &mut script);
    // Clear everything this call set.
    ws.machine.set_breakpoints(&ws.breakpoints.clone());
    for (p, _) in &merged {
        let _ = ws.machine.set_breakpoint_condition(*p, None);
    }
    ws.machine.set_watchpoints(&[]);
    let mut s = format!("set: {}\n", set.join("; "));
    match stop {
        Some(st) => s += &report(ws, &e, &st, frames),
        None => {
            let _ = write!(
                s,
                "nothing triggered in {frames} frames{}\n{}",
                other.map(|o| format!(" ({o})")).unwrap_or_default(),
                super::machine::registers_text(ws).lines().next().unwrap_or("")
            );
        }
    }
    Ok(ToolOutput::text(s))
}

/// `step` by source line: `kind` into / over / out, `count` times.
pub(crate) fn step_lines(ws: &mut Workspace, kind: &str, count: u64) -> Result<ToolOutput, String> {
    let mut e = engine(ws)?;
    let k = match kind {
        "into" => zxdb::StepKind::Into,
        "over" => zxdb::StepKind::Over,
        "out" => zxdb::StepKind::Out,
        _ => return Err("line: into, over or out".into()),
    };
    let mut visited = Vec::new();
    let mut last = None;
    let mut frames_total = 0;
    for _ in 0..count {
        e.begin_step(&mut ws.machine, k)?;
        let (frames, stop, other) = run_engine(ws, &mut e, 500, &mut InputScript::new(Vec::new(), zx::JoystickKind::Kempston));
        frames_total += frames;
        match stop {
            Some(st) => {
                if let Some(at) = &st.at {
                    visited.push(format!("{}:{}", at.file, at.line));
                }
                let done = st.kind != StopKind::Step;
                last = Some(st);
                if done {
                    break;
                }
            }
            None => {
                e.cancel_step(&mut ws.machine);
                return Ok(ToolOutput::error(format!(
                    "the step did not reach a source line within {frames} frames{} (the program may be in a loop without \
                     debug information, or waiting for input)\n{}",
                    other.map(|o| format!(" ({o})")).unwrap_or_default(),
                    super::machine::registers_text(ws).lines().next().unwrap_or("")
                )));
            }
        }
    }
    let st = last.ok_or("no step")?;
    let mut s = String::new();
    if visited.len() > 1 {
        let _ = writeln!(s, "lines: {}", visited.join(", "));
    }
    s += &report(ws, &e, &st, frames_total);
    Ok(ToolOutput::text(s))
}

fn variables(ws: &mut Workspace, a: &Args) -> Result<ToolOutput, String> {
    let e = engine(ws)?;
    let frame = a.u64_or("frame", 0) as usize;
    let r = regs(&ws.machine);
    let mem = |x: u16| ws.machine.peek(x);
    let mut s = String::new();
    let stack = e.stack(&r, &mem);
    if frame >= stack.len() {
        return Err(format!("there are {} frames", stack.len()));
    }
    if a.bool_or("stack", true) {
        let _ = writeln!(s, "call stack:");
        for f in stack.iter().take(16) {
            let _ = writeln!(s, "{} #{} {}", if f.index == frame { ">" } else { " " }, f.index, f.describe());
        }
    }
    let names = a.strings("names");
    if names.is_empty() {
        let _ = writeln!(s, "locals of frame {frame}:");
        let locals = e.locals(&r, &mem, frame);
        if locals.is_empty() {
            let _ = writeln!(s, "  (none)");
        }
        for l in locals {
            let _ = writeln!(s, "  {}", shown(&l));
        }
    } else {
        for n in &names {
            let v = e.evaluate(n, &r, &mem, frame);
            let _ = writeln!(s, "{}", shown(&v));
            // One level of a record or an array.
            if let (Ok(_), Some((ty, place))) = (&v.value, &v.children) {
                for c in e.expand(ty, place, &mem).iter().take(32) {
                    let _ = writeln!(s, "  {}", shown(c));
                }
            }
        }
    }
    if a.bool_or("globals", false) {
        let _ = writeln!(s, "globals:");
        for g in e.globals(&r, &mem).iter().take(64) {
            let _ = writeln!(s, "  {}", shown(g));
        }
    }
    Ok(ToolOutput::text(s))
}

/// The mixed view for `disassemble source=true`.
pub(crate) fn mixed_text(ws: &Workspace, start: u16, count: usize) -> Option<String> {
    let d = ws.build.debug.clone()?;
    let mem = |x: u16| ws.machine.peek(x);
    let src = |p: &str| ws.read_text(p).ok();
    let mut rows = zxdb::mixed::mixed(&d, start, start.saturating_add(4 * count as u16), &mem, &src);
    // At most `count` instructions.
    let mut n = 0;
    rows.retain(|r| {
        if matches!(r, zxdb::mixed::MixedRow::Instr { .. }) {
            n += 1;
        }
        n <= count
    });
    Some(zxdb::mixed::render(&rows, Some(ws.machine.cpu().pc)))
}

/// The first address of a source line.
pub(crate) fn line_address(ws: &Workspace, file: &str, line: u32) -> Result<u16, String> {
    let d = ws.build.debug.clone().ok_or("no debug information: build the project first")?;
    for l in line..line + 50 {
        if let Some(a) = d.breakpoints(file, l).first() {
            return Ok(a.addr);
        }
    }
    Err(format!("no code at {file}:{line}"))
}

/// The source part of `frame_budget by_source=true`: per function and per
/// line, T-states per frame.
pub(crate) fn budget_text(ws: &Workspace, p: &zxdb::profile::Profile) -> String {
    let mut s = String::new();
    let n = p.frames.max(1) as f64;
    let total = p.total_t.max(1) as f64;
    let _ = writeln!(s, "by function ({} frames; T-states per frame; self = its own code, total = with what it calls):", p.frames);
    for f in p.functions.iter().take(10) {
        let total_text = if f.entered {
            format!("{:>7.0} T ({:>4.1}%)", f.total_t as f64 / n, 100.0 * f.total_t as f64 / total)
        } else {
            // Running when recording began: its callees are in their rows.
            format!("{:>17}", "unknown")
        };
        let _ = writeln!(
            s,
            "  {:<20} total {total_text}  self {:>7.0} T  calls {:>6.1}{}",
            f.name,
            f.self_t as f64 / n,
            f.calls as f64 / n,
            if f.interrupt { "  [interrupt]" } else { "" }
        );
    }
    if p.functions.iter().take(10).any(|f| !f.entered) {
        let _ = writeln!(s, "  (total unknown: running when recording began, e.g. the main loop; its calls are in the callees' rows)");
    }
    let _ = writeln!(s, "hottest lines (T-states per frame, executions per frame):");
    for l in p.lines.iter().take(10) {
        let text = line_text(ws, &l.file, l.line).map(|t| format!("  | {}", t.trim())).unwrap_or_default();
        let _ = writeln!(s, "  {}:{:<5} {:>7.0} T ({:>4.1}%) x{:<6.1}{text}", l.file, l.line, l.t as f64 / n, 100.0 * l.share, l.count as f64 / n);
    }
    if !p.outside.is_empty() {
        let outside: Vec<String> = p.outside.iter().take(4).map(|(name, t)| format!("{name} {:.0} T", *t as f64 / n)).collect();
        let _ = writeln!(s, "outside the source (per frame): {}", outside.join(", "));
    }
    s
}

/// Parse a `watch` item naming a variable.
pub(crate) fn watch_variable(o: &serde_json::Map<String, Value>) -> Option<(String, Access)> {
    let v = o.get("variable")?.as_str()?.to_string();
    let acc = match o.get("kind").and_then(Value::as_str).unwrap_or("write") {
        "read" => Access::Read,
        _ => Access::Write,
    };
    Some((v, acc))
}
