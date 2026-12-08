//! Time travel tools (S4, docs/studio/S4.md): the frames the tools run are
//! kept in a session history (crate zx-history), so a model can go back
//! (`history_seek`) and ask who changed a byte (`who_wrote`,
//! `write_history`) instead of re-running with watchpoints.

use std::fmt::Write as _;

use serde_json::json;
use zx_history::{Hit, HitKind, History, Mode, Origin, Pos, SearchKind, Settings};

use super::{Args, Effect, Tool, ToolOutput, addr_schema, object};
use crate::workspace::Workspace;

/// The history of a workspace: smaller than the studio's (the tools run
/// minutes, not hours).
pub(crate) fn new_history() -> History {
    History::new(Settings { budget_bytes: 64 << 20, ..Settings::default() })
}

/// Before `run` runs frames: start the history, and carry on from the
/// past (dropping the old future) after a `history_seek`.
pub(crate) fn before_runs(ws: &mut Workspace) {
    let (m, h) = (&mut ws.machine, &mut ws.history);
    if !h.is_recording() {
        let tape = m.tape_summary().is_some();
        h.begin(m, Origin { label: "Tools session".into(), deck: zx_history::Deck::Keep, restorable: !tape });
    } else if h.mode() == Mode::Replay && h.in_past() {
        h.take_over(m);
    }
}

pub fn tools() -> Vec<Tool> {
    vec![
        Tool::new(
            "history_seek",
            "Go back (or forward again) in the session history: every frame run_frames, debug_run and the other \
             running tools ran is kept. Give `frame` (frames since the history began; history_seek without \
             arguments tells the range) or `seconds_back` from the newest moment. The machine is then exactly as \
             it was there; running on from the past drops the newer part (one history_seek to `undo_drop` puts \
             it back).",
            Effect::Machine,
            object(
                json!({
                    "frame": {"type": "integer", "minimum": 0, "description": "Frames since the history began."},
                    "seconds_back": {"type": "number", "minimum": 0, "description": "Seconds before the newest moment (50 frames a second)."},
                    "undo_drop": {"type": "boolean", "description": "Put back what running on from the past dropped."}
                }),
                &[],
            ),
            history_seek,
        ),
        Tool::new(
            "who_wrote",
            "Who last wrote a byte of memory (before now): the instruction (address, disassembly, source line of \
             the build), when (frame and T-state), and the old and new values; or what else changed it (a \
             write_memory, a load, the tape loader). Searches back through the session history; the machine is \
             left where it was.",
            Effect::ReadOnly,
            object(
                json!({
                    "address": addr_schema("The byte: a number, \"$5C78\", \"0x5C78\" or a label."),
                    "became": {"type": "integer", "minimum": 0, "maximum": 255, "description": "Instead: when did the byte last become this value?"}
                }),
                &["address"],
            ),
            who_wrote,
        ),
        Tool::new(
            "write_history",
            "The last `count` writes to a byte (newest first), each with the instruction, frame, T-state and old \
             and new values, from the session history. The machine is left where it was.",
            Effect::ReadOnly,
            object(
                json!({
                    "address": addr_schema("The byte: a number, \"$5C78\", \"0x5C78\" or a label."),
                    "count": {"type": "integer", "minimum": 1, "maximum": 200, "description": "How many writes. Default 10."}
                }),
                &["address"],
            ),
            write_history,
        ),
    ]
}

fn range(h: &History) -> String {
    let (s, e, p) = (h.start().frame, h.end().frame, h.position());
    format!(
        "history: frames {s}-{e} ({:.1} s), at frame {}{}{}, {} keyframes, {} KB",
        (e - s) as f64 / h.frame_hz().max(1.0),
        p.frame,
        if p.sub > 0 { format!(" + {} instructions", p.sub) } else { String::new() },
        if h.in_past() { " (in the past)" } else { "" },
        h.keyframe_count(),
        h.bytes() / 1024
    )
}

fn history_seek(ws: &mut Workspace, a: &Args) -> Result<ToolOutput, String> {
    let (m, h) = (&mut ws.machine, &mut ws.history);
    if !h.is_recording() || h.keyframe_count() == 0 {
        return Err("no history yet: it starts with the first run_frames (or another tool that runs frames)".into());
    }
    if a.bool_or("undo_drop", false) {
        let end = h.undo_drop().ok_or("nothing was dropped")?;
        h.seek(m, end)?;
        return Ok(ToolOutput::text(format!("the dropped part is back. {}", range(h))));
    }
    let target = match (a.int("frame"), a.value("seconds_back").and_then(|v| v.as_f64())) {
        (Some(f), _) => f.max(0) as u64,
        (None, Some(s)) => h.end().frame.saturating_sub((s * h.frame_hz()).round() as u64),
        (None, None) => return Ok(ToolOutput::text(range(h))),
    };
    let start = h.start().frame;
    let end = h.end().frame;
    if target < start || target > end {
        return Err(format!("frame {target} is outside the history ({start}-{end})"));
    }
    let p = h.seek(m, Pos::frame(target))?;
    let pc = m.cpu().pc;
    let (ins, _) = m.disassemble(pc);
    Ok(ToolOutput::text(format!(
        "at frame {} (machine frame {}), PC={pc:04X} {ins}. {}. Running frames from here drops the newer part.",
        p.frame,
        m.frame_count(),
        range(h)
    )))
}

fn describe(ws: &Workspace, hit: &Hit, hz: f64) -> String {
    let mut s = format!("frame {} ({})", hit.pos.frame, hit.pos.describe(hz));
    match &hit.kind {
        HitKind::Cpu => {
            let (ins, _) = ws.machine.disassemble(hit.pc);
            let label = ws.label_at(hit.pc).map(|l| format!(" ({l})")).unwrap_or_default();
            let _ = write!(s, ", T-state {}: {ins} at {:04X}{label}", hit.t, hit.pc);
            if let Some(loc) = source_line(ws, hit.pc) {
                let _ = write!(s, " [{loc}]");
            }
        }
        HitKind::Machine => {
            let _ = write!(s, ", T-state {}: the ROM tape loader (instant load)", hit.t);
        }
        HitKind::Outside(_, label) => {
            let _ = write!(s, ": {label} (from outside the program)");
        }
        HitKind::Load(label) => {
            let _ = write!(s, ": no write since the history began ({label})");
            return s + &format!(", value {:02X}", hit.new);
        }
        HitKind::Stop(_) => {}
        HitKind::Turbo => {
            s.push_str(": during this frame, at turbo CPU speed (the instruction is not known; run at normal speed to see it)");
        }
    }
    let _ = write!(s, ", {:02X} -> {:02X}", hit.old, hit.new);
    s
}

fn source_line(ws: &Workspace, pc: u16) -> Option<String> {
    let d = ws.build.debug.as_ref()?;
    let mut e = zxdb::Engine::new();
    e.set_debug_info(Some(d.clone()));
    e.location(pc).map(|l| format!("{}:{}", l.file, l.line))
}

/// Run a search and put the machine back where it was.
fn search(ws: &mut Workspace, kind: SearchKind, addr: u16) -> Result<Vec<Hit>, String> {
    let (m, h) = (&mut ws.machine, &mut ws.history);
    if !h.is_recording() || h.keyframe_count() == 0 {
        return Err("no history yet: it starts with the first run_frames (or another tool that runs frames)".into());
    }
    // Changes since the last run (write_memory...) are noted first.
    h.before_run(m);
    let back = h.position();
    let r = h.search_all(m, kind, addr);
    m.set_write_watch(&[]);
    h.seek(m, back)?;
    r
}

fn who_wrote(ws: &mut Workspace, a: &Args) -> Result<ToolOutput, String> {
    let addr = a.addr(ws, "address")?.ok_or("missing 'address'")?;
    let kind = match a.int("became") {
        Some(v) => SearchKind::Became(v.clamp(0, 255) as u8),
        None => SearchKind::LastWrite,
    };
    let hits = search(ws, kind, addr)?;
    let hz = ws.history.frame_hz();
    let now = ws.machine.peek(addr);
    let head = match kind {
        SearchKind::Became(v) => format!("{addr:04X} (now {now:02X}) last became {v:02X}"),
        _ => format!("{addr:04X} (now {now:02X}) was last written"),
    };
    Ok(ToolOutput::text(match hits.first() {
        Some(h) => format!("{head} at {}. {}", describe(ws, h, hz), range(&ws.history)),
        None => format!("{head}: not found in the history. {}", range(&ws.history)),
    }))
}

fn write_history(ws: &mut Workspace, a: &Args) -> Result<ToolOutput, String> {
    let addr = a.addr(ws, "address")?.ok_or("missing 'address'")?;
    let n = a.u64_or("count", 10).clamp(1, 200) as usize;
    let hits = search(ws, SearchKind::Writes(n), addr)?;
    let hz = ws.history.frame_hz();
    let mut s = format!("the last {} writes to {addr:04X} (now {:02X}), newest first:\n", hits.len(), ws.machine.peek(addr));
    for h in &hits {
        let _ = writeln!(s, "- {}", describe(ws, h, hz));
    }
    s.push_str(&range(&ws.history));
    Ok(ToolOutput::text(s))
}

#[cfg(test)]
mod tests {
    use crate::tools::Registry;
    use crate::workspace::Workspace;
    use serde_json::json;

    /// A 48K running a program: every frame, after HALT, the counter at
    /// $9000 goes up by one (`LD (HL),A` at $8008); $9001 is set once.
    fn workspace() -> (Workspace, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("ferrite-ai-history-{}", std::process::id()));
        let mut ws = Workspace::new(&dir).unwrap();
        let m = &mut ws.machine;
        for _ in 0..160 {
            m.run_frame();
        }
        // 8000: DI? no: EI; LD A,$55; LD ($9001),A; loop: HALT; LD HL,$9000; LD A,(HL); INC A; LD (HL),A; JR loop
        let code = [
            0xFB, // 8000 EI
            0x3E, 0x55, // 8001 LD A,$55
            0x32, 0x01, 0x90, // 8003 LD ($9001),A
            0x76, // 8006 HALT
            0x21, 0x00, 0x90, // 8007 LD HL,$9000
            0x7E, // 800A LD A,(HL)
            0x3C, // 800B INC A
            0x77, // 800C LD (HL),A
            0x18, 0xF7, // 800D JR $8006
        ];
        for (i, b) in code.iter().enumerate() {
            m.poke(0x8000 + i as u16, *b);
        }
        m.poke(0x9000, 0);
        m.cpu_mut().pc = 0x8000;
        (ws, dir)
    }

    #[test]
    fn who_wrote_and_write_history_find_the_instruction() {
        let (mut ws, dir) = workspace();
        let r = Registry::new();
        let out = r.call(&mut ws, "run_frames", &json!({"frames": 300}));
        assert!(!out.is_error, "{}", out.text_content());
        let count = ws.machine.peek(0x9000);
        let out = r.call(&mut ws, "who_wrote", &json!({"address": "$9000"}));
        let t = out.text_content();
        assert!(!out.is_error, "{t}");
        assert!(t.contains("at 800C"), "{t}");
        assert!(t.contains(&format!("{:02X} -> {count:02X}", count.wrapping_sub(1))), "{t}");
        // The write at the start, six seconds before.
        let out = r.call(&mut ws, "who_wrote", &json!({"address": 0x9001}));
        let t = out.text_content();
        assert!(t.contains("at 8003") && t.contains("00 -> 55"), "{t}");
        // The machine is where it was.
        assert_eq!(ws.machine.peek(0x9000), count);
        let out = r.call(&mut ws, "write_history", &json!({"address": "$9000", "count": 3}));
        let t = out.text_content();
        assert_eq!(t.matches("at 800C").count(), 3, "{t}");
        // When it became 10.
        let out = r.call(&mut ws, "who_wrote", &json!({"address": "$9000", "became": 10}));
        let t = out.text_content();
        assert!(t.contains("last became 0A") && t.contains("09 -> 0A"), "{t}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn history_seek_goes_back_exactly_and_running_on_drops_the_rest() {
        let (mut ws, dir) = workspace();
        let r = Registry::new();
        let out = r.call(&mut ws, "history_seek", &json!({}));
        assert!(out.is_error, "no history before frames run");
        r.call(&mut ws, "run_frames", &json!({"frames": 200}));
        let at_end = ws.machine.peek(0x9000);
        let out = r.call(&mut ws, "history_seek", &json!({"seconds_back": 2.0}));
        assert!(!out.is_error, "{}", out.text_content());
        assert!(out.text_content().contains("in the past"), "{}", out.text_content());
        assert_eq!(ws.machine.peek(0x9000), at_end.wrapping_sub(100), "two seconds: 100 frames fewer");
        // Running on: the old future is dropped (kept for one undo).
        r.call(&mut ws, "run_frames", &json!({"frames": 10}));
        assert_eq!(ws.machine.peek(0x9000), at_end.wrapping_sub(90));
        let out = r.call(&mut ws, "history_seek", &json!({"undo_drop": true}));
        assert!(!out.is_error, "{}", out.text_content());
        assert_eq!(ws.machine.peek(0x9000), at_end);
        let out = r.call(&mut ws, "history_seek", &json!({"frame": 999_999}));
        assert!(out.is_error);
        let _ = std::fs::remove_dir_all(dir);
    }
}
