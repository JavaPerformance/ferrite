//! Emulator tools: reset/model/speed, loading files, running frames with
//! scripted input, typing into BASIC, screenshots and screen text, memory,
//! registers, disassembly, breakpoints, stepping, the frame budget meter
//! and save states.

use std::fmt::Write as _;

use serde_json::{Value, json};
use zx::{JoystickKind, Machine, Model, SnapshotFormat, StopReason, WatchKind, Watchpoint};

use super::{ApprovalKind, ApprovalRequest, Args, Effect, Tool, ToolOutput, addr_schema, addr_value, object};
use crate::keys::{self, InputEvent, InputScript};
use crate::ocr;
use crate::workspace::Workspace;

/// Most frames one call may run (10 emulated minutes).
pub const MAX_FRAMES: u64 = 30_000;
/// Runs longer than this ask the designer's approval hook.
pub const LONG_RUN: u64 = 3_000;

const MODELS: [&str; 8] = ["16k", "48k", "128k", "plus2", "plus2a", "plus3", "pentagon", "tc2048"];

pub fn tools() -> Vec<Tool> {
    vec![
        Tool::new(
            "machine_reset",
            "Reset the emulated Spectrum, optionally switching model (a model change is a power cycle). \
             Use before loading a tape or when the machine is in a bad state. Clears breakpoints and held keys. \
             Models: 48k (default target for games), 128k (AY sound, paging), plus2, plus2a, plus3, pentagon, tc2048, 16k.",
            Effect::Machine,
            object(
                json!({
                    "model": {"type": "string", "enum": MODELS, "description": "Switch to this model (power cycle)."},
                    "hard": {"type": "boolean", "description": "Power cycle (clears memory) instead of the reset button. Default true."}
                }),
                &[],
            ),
            machine_reset,
        ),
        Tool::new(
            "set_speed",
            "Set the CPU speed multiplier (1 = real speed). Turbo gives the CPU n times the T-states per frame \
             (no contention) while video and interrupts stay at 50 Hz: useful to run BASIC or slow setup code \
             faster. Set it back to 1 before judging game speed or measuring the frame budget.",
            Effect::Machine,
            object(json!({"multiplier": {"type": "integer", "minimum": 1, "maximum": 100}}), &["multiplier"]),
            set_speed,
        ),
        Tool::new(
            "load_file",
            "Load a project file into the machine: .tap/.tzx/.pzx/.csw/.wav tapes (inserted; if the machine is idle \
             at BASIC or just reset, LOAD \"\" is typed and the tape plays), .sna/.z80/.szx snapshots, .scr screens, \
             .dsk disks (+3), .rom images. Then use run_frames to let it load and run. For your own game prefer run_build. \
             Without `model`, a tape loaded on an idle 16K/48K follows machine choice as the studio does (see \
             machine_hint): it switches to the 128K family when 90 % sure.",
            Effect::Machine,
            object(
                json!({
                    "path": {"type": "string", "description": "Project-relative path."},
                    "model": {"type": "string", "enum": MODELS, "description": "Load on this model (power cycle if it differs); no machine choice."}
                }),
                &["path"],
            ),
            load_file,
        ),
        Tool::new(
            "machine_hint",
            "Which machine a file is best on, how sure (a calibrated probability) and why: TZX hardware info, the game \
             project it belongs to, its TOSEC name tag, two short test runs (a 128K and a 48K), and the code on the tape. \
             Also says how it uses the AY (none/probes/plays) and extras seen (ULAplus, Timex modes, +2A special paging), \
             and the hardware options it uses (TurboSound, Specdrum, Covox, ULAplus, Kempston mouse, a joystick, a light \
             gun, Issue 2 keyboard, interfaces), each with a confidence and its evidence (TZX hardware info, name tags, \
             port use in the test runs, code). Read only: the machine is not touched.",
            Effect::ReadOnly,
            object(json!({"path": {"type": "string", "description": "Project-relative path."}}), &["path"]),
            machine_hint,
        ),
        Tool::new(
            "run_frames",
            "Run the emulator for a number of frames (50 frames = 1 emulated second), optionally with a timed \
             input script (keys and/or joystick held from frame `at` for `frames` frames, relative to the start of \
             this call). Stops early at a breakpoint or when `until_text` appears on screen. Returns a short status; \
             set screenshot=true to also get the final screen as an image. Use this to play-test: e.g. hold \
             RIGHT/fire for a few frames and look at the result.",
            Effect::Machine,
            object(
                json!({
                    "frames": {"type": "integer", "minimum": 1, "maximum": MAX_FRAMES, "description": "Frames to run."},
                    "inputs": inputs_schema(),
                    "joystick_kind": {"type": "string", "enum": ["kempston", "sinclair1", "sinclair2", "cursor", "fuller"], "description": "Interface the joystick inputs use. Default kempston."},
                    "until_text": {"type": "string", "description": "Stop as soon as this text is visible on the 32x24 text screen (ROM font)."},
                    "screenshot": {"type": "boolean", "description": "Return a screenshot of the last frame. Default false."},
                    "scale": scale_schema()
                }),
                &["frames"],
            ),
            run_frames,
        )
        .approval(|_, a| long_run(a, "frames", a.u64_or("frames", 0))),
        Tool::new(
            "type_text",
            "Type text on the Spectrum keyboard as a person would, then press ENTER and wait. On 48K-class models \
             (16k/48k/tc2048) this is 48K BASIC: write keywords in full (PRINT, GO TO, RANDOMIZE USR, LOAD \"\" CODE...) \
             and they are entered with their keys; strings and REM are typed literally; '\\n' is ENTER. Every \
             statement must start with a keyword (LET a=1, not a=1). On 128K models the text is typed letter by \
             letter for 128 BASIC (if the 128K menu is showing, 128 BASIC is chosen first). Returns the screen text after waiting.",
            Effect::Machine,
            object(
                json!({
                    "text": {"type": "string", "maxLength": 2000},
                    "enter": {"type": "boolean", "description": "Press ENTER at the end. Default true."},
                    "wait_frames": {"type": "integer", "minimum": 0, "maximum": 3000, "description": "Frames to run afterwards. Default 50."}
                }),
                &["text"],
            ),
            type_text,
        ),
        Tool::new(
            "screenshot",
            "The current screen as a PNG image (the last completed frame, with border; 352x296 at the default 1x, \
             which shows every Spectrum pixel). Use it to check what a player would see: graphics, colours, attribute \
             clash, layout. Prefer screen_text when you only need text.",
            Effect::ReadOnly,
            object(
                json!({
                    "scale": scale_schema(),
                    "area": {"type": "string", "enum": ["full", "paper"], "description": "full = with the border (352x296), paper = the 256x192 screen only. Default full."}
                }),
                &[],
            ),
            screenshot,
        ),
        Tool::new(
            "studio_view",
            "Read the Ferrite Studio window snapshot attached to this message, including its visible tools, panels and emulated screen. \
             When no window was attached, returns a text status. Use screenshot for the current emulated Spectrum frame.",
            Effect::ReadOnly,
            object(json!({}), &[]),
            studio_view,
        ),
        Tool::new(
            "screen_text",
            "Read the 32x24 character screen as text by matching each 8x8 cell against the ROM font (and the font \
             CHARS points to, or one at font_address). Cells that match no character show as '?'. Cheap: use it to \
             check BASIC output, menus, scores and messages.",
            Effect::ReadOnly,
            object(
                json!({
                    "font_address": addr_schema("Address of a custom font (96 characters from code 32, 8 bytes each) to try as well."),
                    "attributes": {"type": "boolean", "description": "Also list the attribute (ink/paper/bright) of each non-blank row's first cell. Default false."}
                }),
                &[],
            ),
            screen_text,
        ),
        Tool::new(
            "read_memory",
            "Read memory as a hex dump (with ASCII) from the CPU's current memory map, or from a 128K RAM bank. \
             Addresses may be numbers ($8000, 0x8000, 32768) or labels from the last assemble/build (player_x, main+3).",
            Effect::ReadOnly,
            object(
                json!({
                    "address": addr_schema("Start address (or offset 0-16383 inside `bank`)."),
                    "length": {"type": "integer", "minimum": 1, "maximum": 4096, "description": "Bytes. Default 128."},
                    "bank": {"type": "integer", "minimum": 0, "maximum": 7, "description": "Read this RAM bank directly (128K) instead of the current map."}
                }),
                &["address"],
            ),
            read_memory,
        ),
        Tool::new(
            "write_memory",
            "Write bytes into memory (POKE). Use for quick experiments (change a variable, patch code); make lasting \
             changes in the source instead.",
            Effect::Machine,
            object(
                json!({
                    "address": addr_schema("Start address or label."),
                    "bytes": {"type": "array", "items": {"type": "integer", "minimum": 0, "maximum": 255}, "maxItems": 4096}
                }),
                &["address", "bytes"],
            ),
            write_memory,
        ),
        Tool::new(
            "registers",
            "CPU registers, flags, interrupt state, frame/T-state position, border, paging, and the next instruction.",
            Effect::ReadOnly,
            object(json!({}), &[]),
            registers,
        ),
        Tool::new(
            "disassemble",
            "Disassemble instructions from an address (default: PC), with bytes and the labels of the last assembly. \
             For compiled C/BASIC, source=true interleaves the source lines (and inlined routines at their call \
             sites); the address may then be a source line, \"main.c:42\".",
            Effect::ReadOnly,
            object(
                json!({
                    "address": addr_schema("Start address or label (or file:line with source=true). Default PC."),
                    "count": {"type": "integer", "minimum": 1, "maximum": 300, "description": "Instructions. Default 16."},
                    "source": {"type": "boolean", "description": "Show the source lines of compiled code. Default false."}
                }),
                &[],
            ),
            disassemble,
        ),
        Tool::new(
            "debug_run",
            "Run until a breakpoint or watchpoint triggers (or max_frames pass), then report why it stopped, the \
             registers and the code at PC. Breakpoints are addresses/labels, optionally with a condition such as \
             \"A == 0 && (HL) > $80\" (registers A-L, BC, DE, HL, IX, IY, SP, PC, (addr) bytes, flags ZF/CF...). \
             For compiled C or BASIC a breakpoint may be a source line, \"main.bas:12\" or \"game.c:42\", and its \
             condition is then written in that language with variable names (\"lives = 0 AND x > 10\", \
             \"p->hp < 5 && level == 3\"); the stop reports the source line, the call stack and the locals. \
             Watchpoints stop after an instruction reads/writes a memory range or does IN/OUT on a port; a watch \
             may name a variable instead (\"variable\": \"hero.score\"). The breakpoints and watchpoints are \
             cleared when the call returns.",
            Effect::Machine,
            object(
                json!({
                    "breakpoints": {
                        "type": "array", "maxItems": 64,
                        "items": {
                            "type": ["integer", "string", "object"],
                            "properties": {
                                "address": addr_schema("Address, label, or source line \"file:line\"."),
                                "condition": {"type": "string"}
                            },
                            "required": ["address"],
                            "additionalProperties": false
                        }
                    },
                    "watch": {
                        "type": "array", "maxItems": 16,
                        "items": {
                            "type": "object",
                            "properties": {
                                "kind": {"type": "string", "enum": ["read", "write", "in", "out"]},
                                "address": addr_schema("Memory start address, or the port for in/out."),
                                "end": addr_schema("Last address of the memory range (default = address), or the port mask for in/out (default $FFFF)."),
                                "variable": {"type": "string", "description": "Instead of an address: a variable of compiled code (`score`, `hero.lives`, `grid(3, 4)`), resolved where the machine is stopped. read or write."}
                            },
                            "required": ["kind"],
                            "additionalProperties": false
                        }
                    },
                    "max_frames": {"type": "integer", "minimum": 1, "maximum": MAX_FRAMES, "description": "Give up after this many frames. Default 500."},
                    "inputs": inputs_schema(),
                    "joystick_kind": {"type": "string", "enum": ["kempston", "sinclair1", "sinclair2", "cursor", "fuller"]}
                }),
                &[],
            ),
            debug_run,
        )
        .approval(|_, a| long_run(a, "max_frames", a.u64_or("max_frames", 500))),
        Tool::new(
            "step",
            "Execute single instructions from PC and list what ran (address, instruction) plus the registers after. \
             over=true steps over CALL/RST/DJNZ/LDIR/HALT as one step. For compiled C or BASIC, line=into/over/out \
             steps by source line instead (count lines; into enters functions, over runs calls through, out returns \
             to the caller; interrupt routines and library code run through) and reports the line, the call stack \
             and the locals.",
            Effect::Machine,
            object(
                json!({
                    "count": {"type": "integer", "minimum": 1, "maximum": 2000, "description": "Instructions (or lines, at most 100). Default 1."},
                    "over": {"type": "boolean", "description": "Step over calls and loops. Default false."},
                    "line": {"type": "string", "enum": ["into", "over", "out"], "description": "Step by source line."}
                }),
                &[],
            ),
            step,
        ),
        Tool::new(
            "frame_budget",
            "Measure how each frame's CPU time is spent over N frames (optionally with an input script so the game \
             is doing real work): busy vs halted T-states, contention, frames with no HALT (the main loop did not \
             finish within 1/50 s, so the game drops below 50 fps or does not sync to the interrupt), and the busiest \
             scanlines. Run it during gameplay after every significant change to the main loop. Needs speed 1.",
            Effect::Machine,
            object(
                json!({
                    "frames": {"type": "integer", "minimum": 1, "maximum": 3000, "description": "Frames to measure. Default 100."},
                    "inputs": inputs_schema(),
                    "joystick_kind": {"type": "string", "enum": ["kempston", "sinclair1", "sinclair2", "cursor", "fuller"]},
                    "by_source": {"type": "boolean", "description": "Also break the time down by function and source line of compiled C/BASIC (exact T-states, calls and executions per frame). Default false."}
                }),
                &[],
            ),
            frame_budget,
        ),
        Tool::new(
            "save_state",
            "Save the whole machine state under a name (in memory, for restore_state), e.g. just before a tricky \
             moment of play-testing. With `file` also write a snapshot (.szx, .z80 or .sna) into the project.",
            Effect::Machine,
            object(
                json!({
                    "name": {"type": "string", "maxLength": 64},
                    "file": {"type": "string", "description": "Project-relative .szx/.z80/.sna path to also write."}
                }),
                &["name"],
            ),
            save_state,
        )
        .approval(|ws, a| match a.str("file") {
            Some(f) => super::files::write_approval(ws, "save_state", f),
            None => Vec::new(),
        }),
        Tool::new(
            "restore_state",
            "Restore a state saved with save_state (the machine continues exactly from there).",
            Effect::Machine,
            object(json!({"name": {"type": "string"}}), &["name"]),
            restore_state,
        ),
    ]
}

pub(crate) fn inputs_schema() -> Value {
    json!({
        "type": "array",
        "maxItems": 500,
        "description": "Timed inputs: each holds keys and/or joystick directions from frame `at` for `frames` frames.",
        "items": {
            "type": "object",
            "properties": {
                "at": {"type": "integer", "minimum": 0, "description": "Start frame, relative to this call. Default 0."},
                "frames": {"type": "integer", "minimum": 1, "maximum": 30000, "description": "How long to hold. Default 5."},
                "keys": {"type": "array", "maxItems": 8, "items": {"type": "string"}, "description": "Key names: A-Z, 0-9, ENTER, SPACE, CAPS, SYM, UP, DOWN, LEFT, RIGHT (cursor keys = CAPS+5..8), DELETE, BREAK."},
                "joystick": {"type": "array", "maxItems": 5, "items": {"type": "string", "enum": ["up", "down", "left", "right", "fire"]}}
            },
            "additionalProperties": false
        }
    })
}

pub(crate) fn long_run(_a: &Args, _k: &str, frames: u64) -> Vec<ApprovalRequest> {
    if frames > LONG_RUN {
        vec![ApprovalRequest {
            tool: "run".into(),
            kind: ApprovalKind::LongRun { frames },
            summary: format!("run the emulator for {frames} frames ({:.0} emulated seconds)", frames as f64 / 50.0),
            proposal: None,
        }]
    } else {
        Vec::new()
    }
}

pub(crate) fn parse_script(a: &Args) -> Result<InputScript, String> {
    let kind = match a.str("joystick_kind") {
        Some(k) => keys::parse_joystick_kind(k)?,
        None => JoystickKind::Kempston,
    };
    let mut events = Vec::new();
    for (i, e) in a.array("inputs").iter().enumerate() {
        let e = Args(e.as_object().ok_or("inputs: each item is an object")?);
        let mut ev = InputEvent { at: e.u64_or("at", 0), frames: e.u64_or("frames", 5).max(1), ..Default::default() };
        for k in e.strings("keys") {
            for key in keys::parse_key(&k).map_err(|m| format!("inputs[{i}]: {m}"))? {
                if !ev.keys.contains(&key) {
                    ev.keys.push(key);
                }
            }
        }
        ev.joystick = keys::parse_joystick_bits(&e.strings("joystick")).map_err(|m| format!("inputs[{i}]: {m}"))?;
        events.push(ev);
    }
    Ok(InputScript::new(events, kind))
}

/// How a run ended.
pub(crate) struct RunOutcome {
    pub frames: u64,
    /// Why it stopped early.
    pub stop: Option<String>,
    pub breakpoint: bool,
}

/// Run up to `frames` frames applying `script`; stops at breakpoints, on
/// `until_text`, or when cancelled. `each` sees the machine after every
/// frame and may stop the run by returning false.
pub(crate) fn run(
    ws: &mut Workspace,
    frames: u64,
    script: &mut InputScript,
    until_text: Option<&str>,
    mut each: impl FnMut(&mut Machine) -> bool,
) -> RunOutcome {
    let mut out = RunOutcome { frames: 0, stop: None, breakpoint: false };
    // The session history follows the frames run here (S4).
    super::history::before_runs(ws);
    let (m, h) = (&mut ws.machine, &mut ws.history);
    for f in 0..frames {
        if ws.cancel.load(std::sync::atomic::Ordering::Relaxed) {
            out.stop = Some("cancelled".into());
            break;
        }
        script.apply(m, f);
        // Skip drawing all but the last frames (the result is identical).
        m.set_frame_skip(f + 2 < frames);
        h.before_run(m);
        h.before_frame(m);
        let st = m.run_frame();
        h.after_run(m);
        out.frames = f + 1;
        if st.breakpoint {
            out.breakpoint = true;
            out.stop = Some(stop_text(m.stop_reason()));
            break;
        }
        if !each(m) {
            break;
        }
        if let Some(t) = until_text
            && (f % 5 == 4 || f + 1 == frames)
            && ocr::contains(m, t)
        {
            out.stop = Some(format!("text {t:?} appeared"));
            break;
        }
    }
    m.set_frame_skip(false);
    script.release(m);
    out
}

fn stop_text(r: Option<StopReason>) -> String {
    match r {
        Some(StopReason::Breakpoint { pc }) => format!("breakpoint at {pc:04X}"),
        Some(StopReason::Watch { kind, address, value, pc }) => {
            let what = match kind {
                WatchKind::Read => "read of",
                WatchKind::Write => "write to",
                WatchKind::In => "IN from port",
                WatchKind::Out => "OUT to port",
            };
            format!("watchpoint: {what} {address:04X} (value {value:02X}) by the instruction at {pc:04X}")
        }
        Some(StopReason::Step { pc }) => format!("step finished at {pc:04X}"),
        None => "breakpoint".into(),
    }
}

/// The `scale` input of every tool that returns a screenshot. 1x keeps
/// screenshots cheap for the model (an image costs about width x height /
/// 750 tokens, and stays in the conversation); it can ask for more.
pub(crate) fn scale_schema() -> Value {
    json!({"type": "integer", "enum": [1, 2, 3], "description": "Screenshot scale. Default 1 (352x296 with the border: every Spectrum pixel is visible); 2 or 3 only to inspect fine detail (4 or 9 times the image cost)."})
}

/// The screenshot scale asked for (default 1).
pub(crate) fn scale(a: &Args) -> usize {
    a.u64_or("scale", 1).clamp(1, 3) as usize
}

/// A PNG of the last frame: `scale` x the 352x296 picture (or the 256x192
/// paper area). The Timex's 704-wide framebuffer is sampled to the same
/// aspect.
pub(crate) fn screenshot_png(m: &Machine, scale: usize, paper: bool) -> (Vec<u8>, u32, u32) {
    let (fw, fh) = m.framebuffer_size();
    let fb = m.framebuffer();
    let (x0, y0, w, h) = if paper { (zx::PAPER_X, zx::PAPER_Y, 256, 192) } else { (0, 0, zx::SCREEN_WIDTH, fh) };
    let (ow, oh) = (w * scale, h * scale);
    let xs = fw / zx::SCREEN_WIDTH; // 1, or 2 on the Timex
    let mut px = Vec::with_capacity(ow * oh);
    for y in 0..oh {
        let sy = y0 + y / scale;
        for x in 0..ow {
            let sx = (x0 * xs) + x * xs / scale;
            px.push(fb[sy * fw + sx.min(fw - 1)]);
        }
    }
    let img = zx_gfx::Image::from_argb(ow, oh, &px);
    (img.encode_png(), ow as u32, oh as u32)
}

fn machine_reset(ws: &mut Workspace, a: &Args) -> Result<ToolOutput, String> {
    let hard = a.bool_or("hard", true);
    let mut note = String::new();
    match a.str("model").map(|id| Model::from_id(id).ok_or_else(|| format!("unknown model '{id}'"))).transpose()? {
        Some(model) if model != ws.machine.model() => {
            ws.machine.set_model(model);
            note = format!("switched to {}", model.name());
        }
        _ => ws.machine.reset(hard),
    }
    ws.machine.release_all_keys();
    ws.machine.set_breakpoints(&[]);
    ws.machine.set_watchpoints(&[]);
    ws.breakpoints.clear();
    if note.is_empty() {
        note = format!("{} {}", ws.machine.model().name(), if hard { "powered on" } else { "reset" });
    }
    Ok(ToolOutput::text(format!(
        "{note}. The ROM needs about 100 frames ({}) to reach BASIC.",
        if ws.machine.model().is_48k_class() { "the (c) message" } else { "the 128K menu" }
    )))
}

fn set_speed(ws: &mut Workspace, a: &Args) -> Result<ToolOutput, String> {
    let n = a.u64_or("multiplier", 1).clamp(1, 100) as u32;
    ws.machine.set_cpu_speed(n);
    Ok(ToolOutput::text(format!("CPU speed x{n}{}", if n > 1 { " (no contention; frame timing is not real)" } else { "" })))
}

/// A file's assessment (zx::assess, full trials), with the project it is
/// the tape of as a clue.
fn assess(ws: &Workspace, path: &str, data: &[u8]) -> Result<zx::Assessment, String> {
    let name = path.rsplit('/').next().unwrap_or(path);
    let project = ws.resolve(path).ok().and_then(|p| zx_pack::Manifest::of_tape(&p)).map(|m| {
        zx::Clue::project(m.better_on_128k().and_then(|b| Model::from_id(b.id())), m.best.is_some())
    });
    let known = zx::Known { current: Some(ws.machine.model()), project, library: None };
    zx::assess(name, data, &known, zx::Budget::FULL)
}

fn machine_hint(ws: &mut Workspace, a: &Args) -> Result<ToolOutput, String> {
    let path = a.req_str("path")?;
    let data = ws.read(path)?;
    let h = assess(ws, path, &data)?;
    let mut s = format!("{path}: best machine {}{}; AY: {}", h.headline(), if h.certain { " (certain)" } else { "" }, h.ay.id());
    let x = h.extras;
    if x.ulaplus || x.timex || x.special_paging {
        let _ = write!(s, "; extras:{}{}{}", if x.ulaplus { " ULAplus" } else { "" }, if x.timex { " Timex modes" } else { "" }, if x.special_paging { " +2A special paging" } else { "" });
    }
    for e in &h.evidence {
        let weight = if e.weight > 0.0 { format!("{} {:.0} %", zx::short_name(e.machine), (e.weight * 100.0).floor()) } else { "note".into() };
        let _ = write!(s, "\n- {} ({weight})", e.detail);
    }
    for o in &h.options {
        let head = if o.confidence > 0.0 { o.headline() } else { format!("{}, note", o.option.name()) };
        let _ = write!(s, "\noption {} ({head}{}): {}", o.option.id(), if o.firm { ", firm" } else { "" }, o.why());
    }
    Ok(ToolOutput::text(s))
}

/// The machine options a tape's assessment turns on as the studio does
/// (firm, 90 % or more, on the machine it runs on); never one off. Gives
/// the options and what was turned on.
fn options_for(h: &zx::Assessment, model: Model, opts: &zx::Options) -> (zx::Options, Vec<String>) {
    let mut out = opts.clone();
    let mut on = Vec::new();
    for o in &h.options {
        if o.firm && o.confidence >= 0.9 && o.option.applies_to(model) && o.option.is_on(&out) == Some(false) && o.option.set(&mut out) {
            on.push(format!("{} ({})", o.option.name(), o.why()));
        }
    }
    (out, on)
}

fn load_file(ws: &mut Workspace, a: &Args) -> Result<ToolOutput, String> {
    let path = a.req_str("path")?;
    let data = ws.read(path)?;
    let name = path.rsplit('/').next().unwrap_or(path);
    let mut choice = String::new();
    let mut saved = ws.machine.options().clone();
    match a.str("model").map(|id| Model::from_id(id).ok_or_else(|| format!("unknown model '{id}'"))).transpose()? {
        Some(model) => {
            if model != ws.machine.model() {
                ws.machine.set_model(model);
            }
        }
        // Machine choice, as the studio's (auto, 90 %): a tape on an idle
        // 16K/48K; and the hardware options it uses (only turned on).
        None if matches!(ws.machine.model(), Model::Spectrum16k | Model::Spectrum48k) && ws.machine.tape_would_start() => {
            if let Ok(h) = assess(ws, path, &data)
                && h.is_tape()
            {
                let switch = !h.best.is_48k_class() && h.firm && h.confidence >= 0.9;
                if switch {
                    ws.machine.set_model(h.best);
                    choice = format!("; switched to {} ({}): {}", h.best.name(), h.headline(), h.why());
                }
                let (opts, on) = options_for(&h, ws.machine.model(), &saved);
                if !on.is_empty() {
                    let _ = write!(choice, "; turned on {}", on.join(", "));
                    saved = opts;
                    ws.machine.set_options(saved.clone());
                }
                if switch && saved.tape_128_mode == zx::Tape128Mode::Auto {
                    ws.machine.set_options(zx::Options { tape_128_mode: zx::Tape128Mode::Basic128, ..saved.clone() });
                }
                let offers: Vec<&str> =
                    h.options.iter().filter(|o| o.confidence >= 0.6 && o.option.is_on(&saved) != Some(true)).map(|o| o.option.id()).collect();
                if !offers.is_empty() {
                    let _ = write!(choice, "; it may use (see machine_hint): {}", offers.join(", "));
                }
            }
        }
        None => {}
    }
    let info = ws.machine.load_file(name, &data);
    if ws.machine.options() != &saved {
        ws.machine.set_options(saved);
    }
    let info = info?;
    let mut s = format!("loaded {path} as {:?}{choice}", info.kind);
    if let Some(m) = info.model_changed {
        let _ = write!(s, "; model changed to {}", m.name());
    }
    if let Some(msg) = info.message {
        let _ = write!(s, "; {msg}");
    }
    s.push_str(". Use run_frames to let it run.");
    Ok(ToolOutput::text(s))
}

fn status_line(ws: &Workspace) -> String {
    let m = &ws.machine;
    let pc = m.cpu().pc;
    let (ins, _) = m.disassemble(pc);
    let label = ws.label_at(pc).map(|l| format!(" ({l})")).unwrap_or_default();
    format!(
        "frame {}, PC={pc:04X}{label} {ins}{}, border {}",
        m.frame_count(),
        if m.cpu().halted { " [halted]" } else { "" },
        m.border()
    )
}

fn run_frames(ws: &mut Workspace, a: &Args) -> Result<ToolOutput, String> {
    let frames = a.u64_or("frames", 50).clamp(1, MAX_FRAMES);
    let mut script = parse_script(a)?;
    let until = a.str("until_text");
    let o = run(ws, frames, &mut script, until, |_| true);
    let mut s = format!("ran {} of {frames} frames", o.frames);
    if let Some(stop) = &o.stop {
        let _ = write!(s, ", stopped: {stop}");
    } else if until.is_some() {
        let _ = write!(s, ", text {:?} did not appear", until.unwrap_or_default());
    }
    let _ = write!(s, ". {}", status_line(ws));
    let mut out = ToolOutput::text(s);
    if a.bool_or("screenshot", false) {
        let (png, w, h) = screenshot_png(&ws.machine, scale(a), false);
        out = out.with_image(png, w, h);
    }
    Ok(out)
}

fn type_text(ws: &mut Workspace, a: &Args) -> Result<ToolOutput, String> {
    let mut text = a.req_str("text")?.replace("\r\n", "\n");
    if a.bool_or("enter", true) && !text.ends_with('\n') {
        text.push('\n');
    }
    let model = ws.machine.model();
    let plan = if model.is_48k_class() { keys::plan_48k(&text)? } else { keys::plan_literal(&text)? };
    let mut note = String::new();
    // Let the ROM finish booting first.
    while ws.machine.frame_count() < 160 {
        ws.machine.run_frame();
    }
    if ws.machine.cpu().pc >= 0x4000 {
        note = format!("note: PC={:04X} is outside the ROM, so a program (not BASIC) receives these keys.\n", ws.machine.cpu().pc);
    }
    ws.machine.release_all_keys();
    if !model.is_48k_class() {
        // At the 128K menu: choose 128 BASIC (one down from Tape Loader).
        let lines = ocr::screen_text(&ws.machine);
        let has = |t: &str| lines.iter().any(|l| l.contains(t));
        if has("Tape Loader") && has("128 BASIC") && has("Calculator") {
            keys::tap(&mut ws.machine, &[zx::Key::Caps, zx::Key::N6]);
            keys::tap(&mut ws.machine, &[zx::Key::Enter]);
            for _ in 0..30 {
                ws.machine.run_frame();
            }
            note.push_str("selected 128 BASIC from the menu.\n");
        } else if lines.iter().rev().take(2).any(|l| is_report(l)) {
            // The 128 editor uses the first key only to clear a report
            // ("0 OK, 0:1") and is busy redrawing for a moment after it.
            keys::tap(&mut ws.machine, &[zx::Key::Space]);
            for _ in 0..25 {
                ws.machine.run_frame();
            }
        }
    }
    for combo in &plan {
        if ws.cancelled() {
            return Err("cancelled".into());
        }
        keys::tap(&mut ws.machine, combo);
    }
    for _ in 0..a.u64_or("wait_frames", 50) {
        ws.machine.run_frame();
    }
    let lines = ocr::screen_text(&ws.machine);
    Ok(ToolOutput::text(format!("{note}typed {} key presses. Screen:\n{}", plan.len(), ocr::format_lines(&lines))))
}

/// A BASIC report line such as "0 OK, 0:1" or "2 Variable not found, 10:1".
fn is_report(line: &str) -> bool {
    let t = line.trim();
    let Some((_, tail)) = t.rsplit_once(", ") else { return false };
    let Some((a, b)) = tail.split_once(':') else { return false };
    !a.is_empty() && a.chars().all(|c| c.is_ascii_digit()) && !b.is_empty() && b.chars().all(|c| c.is_ascii_digit())
}

fn screenshot(ws: &mut Workspace, a: &Args) -> Result<ToolOutput, String> {
    let paper = a.str("area") == Some("paper");
    let (png, w, h) = screenshot_png(&ws.machine, scale(a), paper);
    Ok(ToolOutput::text(format!("screenshot {w}x{h}, {}", status_line(ws))).with_image(png, w, h))
}

fn studio_view(ws: &mut Workspace, _: &Args) -> Result<ToolOutput, String> {
    let Some(png) = &ws.studio_view else {
        return Ok(ToolOutput::text("No Studio window was attached to this message. The screenshot tool can show the emulated Spectrum frame."));
    };
    // The app's in-memory capture encoder writes an RGB PNG with an IHDR.
    let header = png.get(..24).filter(|h| h.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR")).ok_or("Invalid Studio window image.")?;
    let width = u32::from_be_bytes(header[16..20].try_into().unwrap());
    let height = u32::from_be_bytes(header[20..24].try_into().unwrap());
    if png.len() > 5 * 1024 * 1024 / 2 || !(1..=1600).contains(&width) || !(1..=1600).contains(&height) {
        return Err("The Studio window image exceeds the attachment limits.".into());
    }
    Ok(ToolOutput::text(format!("Ferrite Studio window attached to this message ({width}x{height}).")).with_image(png.clone(), width, height))
}

fn attr_text(a: u8) -> String {
    const C: [&str; 8] = ["black", "blue", "red", "magenta", "green", "cyan", "yellow", "white"];
    format!(
        "ink {} paper {}{}{}",
        C[(a & 7) as usize],
        C[((a >> 3) & 7) as usize],
        if a & 0x40 != 0 { " bright" } else { "" },
        if a & 0x80 != 0 { " flash" } else { "" }
    )
}

fn screen_text(ws: &mut Workspace, a: &Args) -> Result<ToolOutput, String> {
    let mut extra = Vec::new();
    if let Some(addr) = a.addr(ws, "font_address")? {
        extra.push((0..768u16).map(|i| ws.machine.peek(addr.wrapping_add(i))).collect());
    }
    let lines = ocr::screen_text_with(&ws.machine, &extra);
    let mut s = ocr::format_lines(&lines);
    if a.bool_or("attributes", false) {
        let scr = ws.machine.save_screen();
        s.push_str("attributes (row: first non-blank cell):\n");
        for (row, l) in lines.iter().enumerate() {
            if let Some(col) = l.find(|c: char| c != ' ') {
                let _ = writeln!(s, "{row:2}: {}", attr_text(scr[6144 + row * 32 + col]));
            }
        }
    }
    Ok(ToolOutput::text(s))
}

fn hexdump(start: u16, bytes: &[u8], label_of: impl Fn(u16) -> Option<String>) -> String {
    let mut s = String::new();
    for (i, chunk) in bytes.chunks(16).enumerate() {
        let addr = start.wrapping_add((i * 16) as u16);
        let hex: Vec<String> = chunk.iter().map(|b| format!("{b:02X}")).collect();
        let ascii: String = chunk.iter().map(|&b| if (32..127).contains(&b) { b as char } else { '.' }).collect();
        let _ = write!(s, "{addr:04X}  {:<47}  {ascii}", hex.join(" "));
        if let Some(l) = label_of(addr) {
            let _ = write!(s, "  ; {l}");
        }
        s.push('\n');
    }
    s
}

fn read_memory(ws: &mut Workspace, a: &Args) -> Result<ToolOutput, String> {
    let addr = a.addr(ws, "address")?.unwrap_or(0);
    let len = a.u64_or("length", 128).clamp(1, 4096) as usize;
    if let Some(bank) = a.int("bank") {
        let data = ws.machine.ram_bank(bank as u8);
        let off = addr as usize & 0x3FFF;
        let end = (off + len).min(0x4000);
        return Ok(ToolOutput::text(format!("RAM bank {bank}:\n{}", hexdump(off as u16, &data[off..end], |_| None))));
    }
    let bytes: Vec<u8> = (0..len).map(|i| ws.machine.peek(addr.wrapping_add(i as u16))).collect();
    Ok(ToolOutput::text(hexdump(addr, &bytes, |a| ws.label_at(a).map(str::to_string))))
}

fn write_memory(ws: &mut Workspace, a: &Args) -> Result<ToolOutput, String> {
    let addr = a.addr(ws, "address")?.unwrap_or(0);
    let bytes: Vec<u8> = a.array("bytes").iter().map(|v| v.as_u64().unwrap_or(0) as u8).collect();
    let rom = (0..bytes.len()).any(|i| addr.wrapping_add(i as u16) < 0x4000);
    for (i, b) in bytes.iter().enumerate() {
        ws.machine.poke(addr.wrapping_add(i as u16), *b);
    }
    Ok(ToolOutput::text(format!(
        "wrote {} bytes at {addr:04X}{}",
        bytes.len(),
        if rom { " (writes to ROM at 0000-3FFF are ignored)" } else { "" }
    )))
}

pub(crate) fn registers_text(ws: &Workspace) -> String {
    let m = &ws.machine;
    let c = m.cpu();
    let f = c.f();
    let flag = |bit: u8, n: &str| format!("{n}={}", (f >> bit) & 1);
    let label = |v: u16| ws.label_at(v).map(|l| format!(" ({l})")).unwrap_or_default();
    let (ins, _) = m.disassemble(c.pc);
    format!(
        "PC={:04X}{} SP={:04X} AF={:04X} BC={:04X} DE={:04X} HL={:04X} IX={:04X} IY={:04X}\n\
         AF'={:04X} BC'={:04X} DE'={:04X} HL'={:04X} I={:02X} R={:02X} IM={} IFF1={} IFF2={}{}\n\
         flags: {} {} {} {} {} {}\n\
         frame {}, T-state {} of {}, border {}, speed x{}, {}\n\
         next: {:04X} {ins}",
        c.pc,
        label(c.pc),
        c.sp,
        c.af,
        c.bc,
        c.de,
        c.hl,
        c.ix,
        c.iy,
        c.af_alt,
        c.bc_alt,
        c.de_alt,
        c.hl_alt,
        c.i,
        c.r,
        c.im,
        c.iff1 as u8,
        c.iff2 as u8,
        if c.halted { " HALTED" } else { "" },
        flag(7, "S"),
        flag(6, "Z"),
        flag(4, "H"),
        flag(2, "P/V"),
        flag(1, "N"),
        flag(0, "C"),
        m.frame_count(),
        m.frame_tstate(),
        m.model().frame_tstates(),
        m.border(),
        m.cpu_speed(),
        m.paging_description(),
        c.pc,
    )
}

fn registers(ws: &mut Workspace, _a: &Args) -> Result<ToolOutput, String> {
    Ok(ToolOutput::text(registers_text(ws)))
}

pub(crate) fn disasm_text(ws: &Workspace, start: u16, count: usize) -> String {
    let mut s = String::new();
    let mut pc = start;
    for _ in 0..count {
        if let Some(l) = ws.label_at(pc) {
            let _ = writeln!(s, "{l}:");
        }
        let (ins, len) = ws.machine.disassemble(pc);
        let bytes: Vec<String> = (0..len).map(|i| format!("{:02X}", ws.machine.peek(pc.wrapping_add(i)))).collect();
        let marker = if pc == ws.machine.cpu().pc { ">" } else { " " };
        let _ = writeln!(s, "{marker}{pc:04X}  {:<12} {ins}", bytes.join(" "));
        pc = pc.wrapping_add(len.max(1));
    }
    s
}

fn disassemble(ws: &mut Workspace, a: &Args) -> Result<ToolOutput, String> {
    let count = a.u64_or("count", 16).clamp(1, 300) as usize;
    if a.bool_or("source", false) {
        let start = match a.str("address").and_then(super::source::source_location) {
            Some((file, line)) => super::source::line_address(ws, &file, line)?,
            None => a.addr(ws, "address")?.unwrap_or(ws.machine.cpu().pc),
        };
        if let Some(t) = super::source::mixed_text(ws, start, count) {
            return Ok(ToolOutput::text(t));
        }
    }
    let start = a.addr(ws, "address")?.unwrap_or(ws.machine.cpu().pc);
    Ok(ToolOutput::text(disasm_text(ws, start, count)))
}

fn debug_run(ws: &mut Workspace, a: &Args) -> Result<ToolOutput, String> {
    let mut pcs = Vec::new();
    let mut conditions = Vec::new();
    // Source lines ("main.bas:12") with conditions in the source language.
    let mut sources = Vec::new();
    for b in a.array("breakpoints") {
        let (at, cond) = match b {
            Value::Object(o) => (o.get("address").ok_or("breakpoint without address")?, o.get("condition").and_then(Value::as_str).map(str::to_string)),
            v => (v, None),
        };
        if let Some((file, line)) = at.as_str().and_then(super::source::source_location) {
            sources.push((file, line, cond));
            continue;
        }
        let addr = addr_value(ws, at)?;
        pcs.push(addr);
        conditions.push((addr, cond));
    }
    let mut watches = Vec::new();
    let mut vars = Vec::new();
    for w in a.array("watch") {
        let obj = w.as_object().ok_or("watch: each item is an object")?;
        if let Some(v) = super::source::watch_variable(obj) {
            vars.push(v);
            continue;
        }
        let o = Args(obj);
        if !o.has("address") {
            return Err("watch: give an address or a variable".into());
        }
        let start = o.addr(ws, "address")?.unwrap_or(0);
        let w = match o.str("kind").unwrap_or("write") {
            "read" => Watchpoint::memory(WatchKind::Read, start, o.addr(ws, "end")?.unwrap_or(start)),
            "write" => Watchpoint::memory(WatchKind::Write, start, o.addr(ws, "end")?.unwrap_or(start)),
            "in" => Watchpoint::port(WatchKind::In, start, o.addr(ws, "end")?.unwrap_or(0xFFFF)),
            _ => Watchpoint::port(WatchKind::Out, start, o.addr(ws, "end")?.unwrap_or(0xFFFF)),
        };
        watches.push(w);
    }
    if pcs.is_empty() && watches.is_empty() && sources.is_empty() && vars.is_empty() {
        return Err("give at least one breakpoint or watchpoint".into());
    }
    if !sources.is_empty() || !vars.is_empty() {
        return super::source::debug_run(ws, a, conditions, sources, watches, vars);
    }
    ws.machine.set_breakpoints(&pcs);
    for (addr, cond) in &conditions {
        ws.machine.set_breakpoint_condition(*addr, cond.as_deref()).map_err(|e| format!("condition at {addr:04X}: {e}"))?;
    }
    ws.machine.set_watchpoints(&watches);
    let max = a.u64_or("max_frames", 500).clamp(1, MAX_FRAMES);
    let mut script = parse_script(a)?;
    let o = run(ws, max, &mut script, None, |_| true);
    // Clear everything this call set.
    ws.machine.set_breakpoints(&ws.breakpoints.clone());
    for (addr, _) in &conditions {
        let _ = ws.machine.set_breakpoint_condition(*addr, None);
    }
    ws.machine.set_watchpoints(&[]);
    let head = match &o.stop {
        Some(s) if o.breakpoint => format!("stopped after {} frames: {s}", o.frames),
        Some(s) => format!("stopped after {} frames: {s}", o.frames),
        None => format!("nothing triggered in {} frames", o.frames),
    };
    let pc = ws.machine.cpu().pc;
    Ok(ToolOutput::text(format!("{head}\n{}\n{}", registers_text(ws), disasm_text(ws, pc, 6))))
}

fn step(ws: &mut Workspace, a: &Args) -> Result<ToolOutput, String> {
    if let Some(kind) = a.str("line") {
        return super::source::step_lines(ws, kind, a.u64_or("count", 1).clamp(1, 100));
    }
    let count = a.u64_or("count", 1).clamp(1, 2000);
    let over = a.bool_or("over", false);
    let mut ran: Vec<String> = Vec::new();
    for _ in 0..count {
        let pc = ws.machine.cpu().pc;
        let (ins, _) = ws.machine.disassemble(pc);
        ran.push(format!("{pc:04X} {ins}"));
        if over {
            if ws.machine.step_over() {
                let mut frames = 0;
                loop {
                    let st = ws.machine.run_frame();
                    frames += 1;
                    if st.breakpoint || frames > 500 {
                        break;
                    }
                }
                if !matches!(ws.machine.stop_reason(), Some(StopReason::Step { .. })) {
                    ws.machine.cancel_step();
                    ran.push(format!("(stepping over did not return within {frames} frames)"));
                    break;
                }
            }
        } else {
            ws.machine.step_instruction();
        }
    }
    let shown = if ran.len() > 40 {
        let skip = ran.len() - 40;
        format!("({skip} earlier instructions not shown)\n{}", ran[skip..].join("\n"))
    } else {
        ran.join("\n")
    };
    Ok(ToolOutput::text(format!("{shown}\n---\n{}", registers_text(ws))))
}

fn frame_budget(ws: &mut Workspace, a: &Args) -> Result<ToolOutput, String> {
    let frames = a.u64_or("frames", 100).clamp(1, 3000);
    let mut script = parse_script(a)?;
    let speed = ws.machine.cpu_speed();
    let by_source = a.bool_or("by_source", false);
    let entries = match (&ws.build.debug, by_source) {
        (Some(_), true) => super::source::engine(ws)?.entries(),
        (None, true) => return Err("by_source needs debug information: build the project first".into()),
        _ => Vec::new(),
    };
    let mut profiler = zxdb::profile::Profiler::new();
    let was_recording = ws.machine.perf_on();
    ws.machine.set_frame_usage(true);
    // Measurement starts with the next complete frame.
    ws.machine.run_frame();
    if by_source {
        ws.machine.set_perf(Some(zx::PerfConfig { profile: true, entries, ..Default::default() }));
    }
    let mut samples: Vec<(u64, u32, u32, u32, u32)> = Vec::new();
    let mut lines: Vec<u64> = Vec::new();
    let mut prev_frame = u64::MAX;
    let o = run(ws, frames, &mut script, None, |m| {
        if by_source {
            for f in m.take_perf_frames() {
                profiler.add(&f);
            }
        }
        if let Some(u) = m.frame_usage()
            && m.frame_count() != prev_frame
        {
            prev_frame = m.frame_count();
            samples.push((m.frame_count(), u.total, u.busy, u.halted, u.contention));
            if lines.len() < u.busy_per_line.len() {
                lines.resize(u.busy_per_line.len(), 0);
            }
            for (i, b) in u.busy_per_line.iter().enumerate() {
                lines[i] += *b as u64;
            }
        }
        true
    });
    ws.machine.set_frame_usage(false);
    if by_source && !was_recording {
        ws.machine.set_perf(None);
    }
    if samples.is_empty() {
        return Err("no complete frame was measured".into());
    }
    let n = samples.len() as f64;
    let total = samples[0].1.max(1) as f64;
    let pct = |v: f64| 100.0 * v / total;
    let busy: Vec<f64> = samples.iter().map(|s| s.2 as f64).collect();
    let avg = busy.iter().sum::<f64>() / n;
    let min = busy.iter().cloned().fold(f64::MAX, f64::min);
    let (wi, max) = busy.iter().cloned().enumerate().fold((0, 0.0), |acc, (i, v)| if v > acc.1 { (i, v) } else { acc });
    let cont = samples.iter().map(|s| s.4 as f64).sum::<f64>() / n;
    let halted = samples.iter().map(|s| s.3 as f64).sum::<f64>() / n;
    let no_halt = samples.iter().filter(|s| s.3 == 0).count();
    let mut s = format!(
        "{} frames measured ({} T-states each{}).\n\
         busy: avg {:.1}% ({:.0} T), min {:.1}%, max {:.1}% (frame {}); contention avg {:.1}% ({:.0} T)\n\
         halted: avg {:.1}%; frames with no HALT at all: {}{}\n",
        samples.len(),
        total as u32,
        if speed > 1 { format!(", CPU speed x{speed}: NOT real timing") } else { String::new() },
        pct(avg),
        avg,
        pct(min),
        pct(max),
        samples[wi].0,
        pct(cont),
        cont,
        pct(halted),
        no_halt,
        if no_halt > 0 {
            " (in those frames the CPU never waited for the interrupt: the main loop overran 1/50 s, or does not HALT)"
        } else {
            ""
        }
    );
    // Busiest bands of 16 scanlines (line 0 = the interrupt).
    if !lines.is_empty() {
        let band = 16;
        let line_t = total / lines.len() as f64;
        let mut bands: Vec<(usize, f64)> = lines
            .chunks(band)
            .enumerate()
            .map(|(i, c)| (i * band, c.iter().sum::<u64>() as f64 / n / (c.len() as f64 * line_t)))
            .collect();
        bands.sort_by(|x, y| y.1.partial_cmp(&x.1).unwrap_or(std::cmp::Ordering::Equal));
        let top: Vec<String> = bands.iter().take(4).map(|(l, f)| format!("{l}-{} {:.0}%", l + band - 1, 100.0 * f)).collect();
        let _ = writeln!(
            s,
            "busiest scanlines (0 = interrupt; the 48K paper starts at line 64): {}",
            top.join(", ")
        );
    }
    if let Some(stop) = o.stop {
        let _ = writeln!(s, "run stopped early: {stop}");
    }
    if by_source {
        let p = profiler.report(ws.build.debug.as_deref());
        s += &super::source::budget_text(ws, &p);
    }
    let _ = write!(s, "{}", status_line(ws));
    Ok(ToolOutput::text(s))
}

fn save_state(ws: &mut Workspace, a: &Args) -> Result<ToolOutput, String> {
    let name = a.req_str("name")?.to_string();
    let state = ws.machine.save_state();
    let size = state.len();
    ws.states.insert(name.clone(), state);
    let mut s = format!("saved state '{name}' ({size} bytes, frame {})", ws.machine.frame_count());
    if let Some(file) = a.str("file") {
        let fmt = match file.rsplit('.').next().map(str::to_ascii_lowercase).as_deref() {
            Some("z80") => SnapshotFormat::Z80,
            Some("sna") => SnapshotFormat::Sna,
            Some("szx") => SnapshotFormat::Szx,
            _ => return Err("file must end in .szx, .z80 or .sna".into()),
        };
        let data = ws.machine.save_snapshot(fmt)?;
        ws.write(file, &data)?;
        let _ = write!(s, "; wrote {file} ({} bytes)", data.len());
    }
    Ok(ToolOutput::text(s))
}

fn restore_state(ws: &mut Workspace, a: &Args) -> Result<ToolOutput, String> {
    let name = a.req_str("name")?;
    let state = ws.states.get(name).cloned().ok_or_else(|| {
        let names: Vec<&str> = ws.states.keys().map(String::as_str).collect();
        format!("no state '{name}' (saved: {})", if names.is_empty() { "none".into() } else { names.join(", ") })
    })?;
    ws.machine.load_state(&state)?;
    Ok(ToolOutput::text(format!("restored '{name}'. {}", status_line(ws))))
}
