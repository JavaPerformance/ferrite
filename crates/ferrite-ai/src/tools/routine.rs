//! Routine tools. `routines` lists the project's routines with the comment
//! block of each (what it does, inputs, outputs, clobbered registers,
//! cost) and its machine-readable `;@` contract in one line, so a model
//! reads contracts instead of bodies.
//! `call_routine` tests one routine in a single call: registers and memory
//! in, a return address on the stack, run to its RET (or a limit), and a
//! compact report of what it changed; by default the machine is then put
//! back exactly as it was.

use std::fmt::Write as _;

use serde_json::{Value, json};
use zx::z80::Z80;
use zx_unit::call::{CallSpec, DEFAULT_FRAMES, End, MAX_CALL_FRAMES, bitmap_row, flags_text, hex_bytes};
use zx_unit::function::Stacking;
use zx_unit::routines::{declarations, is_source, parse as parse_routines};
use zx_unit::symbols::near_label;

use super::machine::{disasm_text, long_run};
use super::{Args, Effect, Tool, ToolOutput, addr_schema, addr_value, object};
use crate::ocr;
use crate::workspace::{Workspace, split_relative};
/// Schema maximum of `max_tstates` (100 frames of the slowest model).
const MAX_TSTATES: u64 = 7_200_000;
/// Memory ranges listed in full; more are counted.
const MAX_RANGES: usize = 12;
/// Bytes shown per changed range.
const RANGE_BYTES: usize = 16;
/// routines: most entries listed, comment lines per routine, characters
/// per comment line.
const MAX_ROUTINES: usize = 150;
const COMMENT_LINES: usize = 6;
const COMMENT_CHARS: usize = 160;
/// Characters of a `;@` contract line; `;@` errors listed per file.
const CONTRACT_CHARS: usize = 240;
const CONTRACT_ERRORS: usize = 5;

pub fn tools() -> Vec<Tool> {
    let word = |d: &str| json!({"type": ["integer", "string"], "description": d});
    let byte = json!({"type": ["integer", "string"], "description": "0-255 (or -128..-1)."});
    vec![
        Tool::new(
            "routines",
            "List the project's routines: each global code label in the project's .asm files with file:line, its \
             address (after an assemble/build), its `;@` contract in one line (signature with registers, clobbers, \
             cost, ...; and errors in `;@` lines), and the comment block directly above it, on its line or right \
             below it (what it does, inputs, outputs, clobbered registers, cost). Data labels and constants are left \
             out. kit=true includes the manifest-selected Kit modules and dependencies. In a C project each contract also shows the C prototype it has in \
             kit.h or asm.h (build/include/, written by build), in a BASIC project the DECLARE it has in kit.bas or \
             asm.bas, and the compiled C functions and BASIC SUBs/FUNCTIONs are listed with the registers they take. \
             Read contracts here before reading routine bodies.",
            Effect::ReadOnly,
            object(
                json!({
                    "filter": {"type": "string", "description": "Only routines whose name contains this text (case-insensitive)."},
                    "file": {"type": "string", "description": "Only this project file."},
                    "kit": {"type": "boolean", "description": "Also list the Game Kit's routines (kit/). Default false."}
                }),
                &[],
            ),
            routines,
        ),
        Tool::new(
            "call_routine",
            "Test one routine in a single call: set registers and memory, push a return address, run the routine \
             until it returns (its RET), then report how it ended (returned / T-state limit / HALT with interrupts \
             off / a bad PC / a breakpoint), the T-states it took, the registers and flags before and after (changed \
             ones marked), the memory it changed (ranges with labels, old -> new; screen changes as rows and cells), \
             the stack depth, watched variables, and optionally a screen crop or the screen text. args passes \
             arguments by name (or in order) where the routine's ;@ contract puts them (a compiled C or BASIC function: by \
             its calling convention; routine is then its C or BASIC name), and the report gives the outputs by name and \
             type. Interrupts are off during the call unless interrupts=true. restore=true (default) puts the machine back exactly as it was, \
             so it is a pure test; restore=false keeps the effects. Code must be in memory: assemble=true assembles \
             the project and loads it first.",
            Effect::Machine,
            object(
                json!({
                    "routine": addr_schema("Label or address of the routine (with args: its name, or a C function's name)."),
                    "args": {
                        "type": "array",
                        "maxItems": 16,
                        "description": "Arguments in order ([5, \"ship\"]) or by name ([{\"name\": \"x\", \"value\": 5}]): numbers or labels, placed per the routine's ;@ contract (registers, or the stack past three C arguments). registers given too are applied after them.",
                        "items": {
                            "type": ["integer", "string", "object"],
                            "properties": {
                                "name": {"type": "string"},
                                "value": {"type": ["integer", "string"]}
                            },
                            "required": ["name", "value"],
                            "additionalProperties": false
                        }
                    },
                    "registers": object(
                        json!({
                            "A": byte, "F": byte, "B": byte, "C": byte, "D": byte, "E": byte, "H": byte, "L": byte,
                            "AF": word("16-bit value or label."), "BC": word("16-bit value or label."),
                            "DE": word("16-bit value or label."), "HL": word("16-bit value or label."),
                            "IX": word("16-bit value or label."), "IY": word("16-bit value or label."),
                            "alt": object(
                                json!({"AF": word("AF'."), "BC": word("BC'."), "DE": word("DE'."), "HL": word("HL'.")}),
                                &[],
                            )
                        }),
                        &[],
                    ),
                    "memory": {
                        "type": "array",
                        "maxItems": 64,
                        "description": "Pokes before the call. Each gives address and one of bytes, hex, value or text.",
                        "items": object(
                            json!({
                                "address": addr_schema("Address or label."),
                                "bytes": {"type": "array", "items": {"type": "integer", "minimum": 0, "maximum": 255}, "maxItems": 4096},
                                "hex": {"type": "string", "description": "Bytes as hex, e.g. \"3C 42 FF\"."},
                                "value": word("A number or label: one byte (0-255) unless size is 2 or it is larger (then a little-endian word)."),
                                "size": {"type": "integer", "enum": [1, 2]},
                                "text": {"type": "string", "description": "ASCII text."}
                            }),
                            &["address"],
                        )
                    },
                    "sp": addr_schema("Stack pointer for the call. Default: the machine's SP when it points into free RAM (above 5B40, or 0)."),
                    "interrupts": {"type": "boolean", "description": "Interrupts enabled during the call (IFF1/IFF2 set; the IM and I registers stay). Default false: DI, restored afterwards."},
                    "max_tstates": {"type": "integer", "minimum": 4, "maximum": MAX_TSTATES, "description": "Give up after this many T-states. Default 2 frames; at most 100 frames."},
                    "breakpoints": {"type": "array", "maxItems": 16, "items": addr_schema("Address or label."), "description": "Stop when PC reaches one of these (before it runs)."},
                    "watch": {
                        "type": "array",
                        "maxItems": 32,
                        "description": "Variables to report before -> after: a label (its bytes up to the next label, at most 16; the last label 2) or address (1 byte), or {address, length}.",
                        "items": {
                            "type": ["integer", "string", "object"],
                            "properties": {
                                "address": addr_schema("Address or label."),
                                "length": {"type": "integer", "minimum": 1, "maximum": 256}
                            },
                            "required": ["address"],
                            "additionalProperties": false
                        }
                    },
                    "screen_region": object(
                        json!({
                            "x": {"type": "integer", "minimum": 0},
                            "y": {"type": "integer", "minimum": 0},
                            "w": {"type": "integer", "minimum": 1},
                            "h": {"type": "integer", "minimum": 1},
                            "unit": {"type": "string", "enum": ["pixels", "cells"], "description": "Default cells (8x8 character cells)."},
                            "scale": {"type": "integer", "enum": [1, 2], "description": "Default 2."}
                        }),
                        &["x", "y", "w", "h"],
                    ),
                    "screen_text": {"type": "boolean", "description": "Also return the screen's text rows (OCR) after the call. Default false."},
                    "assemble": {"type": "boolean", "description": "Assemble the manifest's source and load the bytes into memory first (undone by restore like everything else). Default false."},
                    "restore": {"type": "boolean", "description": "Put the machine back exactly as it was afterwards. Default true."}
                }),
                &["routine"],
            ),
            call_routine,
        )
        .approval(|ws, a| {
            let frame = ws.machine.model().frame_tstates() as u64;
            let t = a.u64_or("max_tstates", DEFAULT_FRAMES * frame);
            long_run(a, "max_tstates", t.div_ceil(frame.max(1)).min(MAX_CALL_FRAMES))
        }),
    ]
}

// ------------------------------------------------------------ routines

fn routines(ws: &mut Workspace, a: &Args) -> Result<ToolOutput, String> {
    let filter = a.str("filter").map(|f| f.trim().to_ascii_lowercase()).filter(|f| !f.is_empty());
    let kit = a.bool_or("kit", false);
    let manifest = super::build::read_manifest(ws).ok();
    let languages = manifest.as_ref().map(|m| m.source_languages()).unwrap_or_default();
    let (c_project, basic_project) = (languages.contains(&"C"), languages.contains(&"BASIC"));
    let kit_spec = manifest.as_ref().and_then(|m| m.kit.as_ref());
    let kit_dir = kit_spec.map(|k| zx_pack::include::normalise(&k.path));
    let in_kit = |path: &str| path.starts_with("kit/") || kit_dir.as_ref().is_some_and(|dir| {
        path.rsplit_once('/').map_or("", |(d, _)| d) == dir
    });
    let mut selected = None;
    if kit && !a.has("file") && let Some(spec) = kit_spec {
        let mut all = zxc::kit::find_modules(&spec.path, &super::build::reader(ws), &super::build::lister(ws)).map_err(|e| e.join("\n"))?;
        let order = zxc::kit::module_order(spec, &mut all).map_err(|e| e.join("\n"))?;
        selected = Some(all.into_iter().filter(|m| order.contains(&m.name)).map(|m| m.path).collect::<std::collections::HashSet<_>>());
    }
    let mut skipped_kit = false;
    let files: Vec<String> = match a.str("file") {
        Some(f) => vec![split_relative(f)?.join("/")],
        None => {
            let mut all = Vec::new();
            super::files::walk(ws, ws.root(), true, &mut all, 0);
            let mut v: Vec<String> = all
                .into_iter()
                .map(|(p, _)| p)
                .filter(|p| is_source(p) && !p.starts_with("build/"))
                .filter(|p| {
                    let in_kit = in_kit(p);
                    skipped_kit |= in_kit && !kit;
                    !in_kit || (kit && selected.as_ref().is_none_or(|paths| paths.contains(p)))
                })
                .collect();
            v.sort();
            // The manifest's source first.
            if let Some(m) = &manifest
                && let Some(i) = v.iter().position(|p| *p == m.source)
            {
                let main = v.remove(i);
                v.insert(0, main);
            }
            v
        }
    };
    // A C or BASIC project: contracts as C prototypes or BASIC DECLAREs,
    // and the compiled functions (SUBs and FUNCTIONs).
    let mut records = std::collections::HashSet::new();
    if c_project || basic_project {
        for f in &files {
            if let Ok(t) = ws.read_text(f) {
                records.extend(declarations(&t).structs.into_iter().map(|s| s.name));
            }
        }
    }
    let mut body = String::new();
    let mut found = 0usize;
    let mut listed = 0usize;
    let mut without = 0usize;
    let mut no_contract = 0usize;
    let mut errors = Vec::new();
    let mut used_files = Vec::new();
    for f in &files {
        let text = match ws.read_text(f) {
            Ok(t) => t,
            Err(e) if a.has("file") => return Err(e),
            Err(_) => continue,
        };
        let mut any = false;
        let in_kit = in_kit(f);
        for r in parse_routines(&text) {
            if filter.as_ref().is_some_and(|f| !r.name.to_ascii_lowercase().contains(f) && !(in_kit && format!("kit_{}", r.name.to_ascii_lowercase()).contains(f))) {
                continue;
            }
            found += 1;
            any = true;
            if r.comment.is_empty() && r.contract.is_none() {
                without += 1;
            }
            if r.contract.is_none() {
                no_contract += 1;
            }
            if listed >= MAX_ROUTINES || body.len() > 11_000 {
                continue;
            }
            listed += 1;
            let addr = ws.symbol(&r.name).map(|v| format!(" {v:04X}")).unwrap_or_default();
            let _ = write!(body, "{f}:{}-{} {}{addr}", r.line, r.end, r.name);
            if r.comment.is_empty() && r.contract.is_none() {
                body.push_str("  (no header comment)\n");
                continue;
            }
            body.push('\n');
            if let Some(c) = &r.contract {
                let _ = writeln!(body, "  ;@ {}", clip(&c.to_line(), CONTRACT_CHARS));
                let st = if in_kit { zxc_contract::bind::Style::kit() } else { zxc_contract::bind::Style::asm() };
                if c_project {
                    let h = if in_kit { "kit.h" } else { "asm.h" };
                    match zxc_contract::bind::c_prototype(c, &st, &records) {
                        Ok(p) => {
                            let _ = writeln!(body, "  C ({h}): {p};");
                        }
                        Err(e) => {
                            let _ = writeln!(body, "  C: not callable ({e})");
                        }
                    }
                }
                if basic_project {
                    let h = if in_kit { "kit.bas" } else { "asm.bas" };
                    match zxc_contract::bind::basic_prototype(c, &st, &records) {
                        Ok(p) => {
                            let _ = writeln!(body, "  BASIC ({h}): {p}");
                        }
                        Err(e) => {
                            let _ = writeln!(body, "  BASIC: not callable ({e})");
                        }
                    }
                }
            }
            for c in r.comment.iter().take(COMMENT_LINES) {
                let _ = writeln!(body, "  {}", clip(c, COMMENT_CHARS));
            }
            if r.comment.len() > COMMENT_LINES {
                let _ = writeln!(body, "  [... {} more comment lines]", r.comment.len() - COMMENT_LINES);
            }
        }
        if any {
            used_files.push(f.as_str());
        }
        if any || filter.is_none() {
            for e in declarations(&text).errors {
                errors.push(format!("{f}:{}: ;@ error: {}", e.line, e.message));
            }
        }
    }
    // Compiled C and BASIC functions and the registers they take.
    let mut c_functions = 0usize;
    if (c_project || basic_project) && let Ok((b, _)) = super::build::build_project_for_calls(ws) {
        let mut fs: Vec<&zxc_debug::Function> = b
            .build
            .debug
            .functions
            .iter()
            // (BASIC's main program is not a routine to call, nor are its
            // pieces of detached ASM, `__asmN`.)
            .filter(|f| {
                !f.skip && (f.lang == zxc_debug::Lang::C || f.lang == zxc_debug::Lang::Basic && f.name != "main" && !f.name.starts_with("__"))
            })
            .collect();
        fs.sort_by_key(|f| (f.file, f.line));
        for f in fs {
            if filter.as_ref().is_some_and(|x| !f.name.to_ascii_lowercase().contains(x)) {
                continue;
            }
            let Ok(k) = zx_unit::function::contract(&b.build, &f.name) else { continue };
            c_functions += 1;
            if listed >= MAX_ROUTINES || body.len() > 11_000 {
                continue;
            }
            listed += 1;
            let file = b.build.debug.files.get(f.file as usize).map_or("?", |x| x.path.as_str());
            let addr = b.build.symbol(&f.symbol).map(|v| format!(" {v:04X}")).unwrap_or_default();
            let lang = if f.lang == zxc_debug::Lang::Basic { "BASIC" } else { "C" };
            let _ = writeln!(body, "{file}:{} {} ({lang}){addr}\n  {}", f.line, f.name, clip(&k.to_line(), CONTRACT_CHARS));
        }
        found += c_functions;
    }
    let mut head = format!(
        "{found} routine{}{} in {}",
        if found == 1 { "" } else { "s" },
        filter.as_ref().map(|f| format!(" matching '{f}'")).unwrap_or_default(),
        if used_files.is_empty() { "the project".to_string() } else { used_files.join(", ") }
    );
    if without > 0 {
        let _ = write!(head, "; {without} without a header comment");
    }
    if no_contract > 0 {
        let _ = write!(head, "; {no_contract} without a ;@ contract");
    }
    if c_functions > 0 {
        let what = match (c_project, basic_project) {
            (true, true) => "C and BASIC",
            (false, true) => "BASIC",
            _ => "C",
        };
        let _ = write!(head, "; {c_functions} compiled {what} function{}", if c_functions == 1 { "" } else { "s" });
    }
    if skipped_kit {
        head.push_str("; kit/ not listed (kit=true lists it)");
    }
    if ws.build.symbols.is_empty() {
        head.push_str("; addresses after an assemble or build");
    }
    head.push_str(":\n");
    if files.is_empty() {
        head = "no assembler sources in the project (new_project creates a game)\n".into();
    }
    if listed < found {
        let _ = writeln!(body, "[... {} more: narrow with filter or file]", found - listed);
    }
    for e in errors.iter().take(CONTRACT_ERRORS) {
        let _ = writeln!(body, "{e}");
    }
    if errors.len() > CONTRACT_ERRORS {
        let _ = writeln!(body, "[... {} more ;@ errors]", errors.len() - CONTRACT_ERRORS);
    }
    Ok(ToolOutput::text(head + &body))
}

/// `s` cut to `max` characters (with an ellipsis).
fn clip(s: &str, max: usize) -> String {
    if s.chars().count() > max { format!("{}…", s.chars().take(max).collect::<String>()) } else { s.to_string() }
}

// ------------------------------------------------------------ call_routine

/// An argument: a number or a label.
fn arg_value(ws: &Workspace, v: &Value) -> Result<i64, String> {
    zx_unit::input::Num::from_json(v)?.resolve(ws)
}

/// The contract of routine `name` and its address: a `;@` contract in the
/// project's build (its asm, the Kit, the runtime) or the project's asm
/// files, else a compiled C or BASIC function's (by its calling convention).
fn routine_contract(ws: &Workspace, name: &str) -> Result<(zxc_contract::Contract, Option<u16>, Stacking), String> {
    let at = |n: &str| ws.symbol(n);
    let built = super::build::build_project_for_calls(ws).ok();
    if let Some((b, _)) = &built
        && let Some(c) = zxc_contract::parse_source(&b.build.asm).contracts.into_iter().find(|c| c.name == name)
    {
        return Ok((c, at(name), Stacking::default()));
    }
    let mut all = Vec::new();
    super::files::walk(ws, ws.root(), true, &mut all, 0);
    for (p, _) in all.iter().filter(|(p, _)| is_source(p) && !p.starts_with("build/")) {
        if let Ok(t) = ws.read_text(p)
            && let Some(c) = declarations(&t).contracts.into_iter().find(|c| c.name == name)
        {
            return Ok((c, at(name), Stacking::default()));
        }
    }
    if let Some((b, _)) = &built
        && b.compiled()
    {
        // A C or BASIC function (BASIC STDCALL/FASTCALL: stack arguments
        // as words, 8-bit ones in the high byte, popped by the function).
        let cname = name.strip_prefix('_').unwrap_or(name);
        if let Ok(c) = zx_unit::function::contract(&b.build, cname) {
            let sym = zx_unit::function::find(&b.build, cname).map(|f| f.symbol.clone()).unwrap_or_default();
            let addr = at(&sym).ok_or_else(|| format!("{cname} is not in memory yet: build or assemble the project first"))?;
            return Ok((c, Some(addr), zx_unit::function::stacking(&b.build, cname)));
        }
    }
    Err(format!("{name}: no ;@ contract and no compiled function of that name (args need one; use registers instead)"))
}

/// A watched range: (start, length, name).
fn parse_watch(ws: &Workspace, a: &Args) -> Result<Vec<(u16, usize, String)>, String> {
    let mut out = Vec::new();
    for (i, w) in a.array("watch").iter().enumerate() {
        let (v, len) = match w {
            Value::Object(o) => (o.get("address").ok_or("watch: address")?, o.get("length").and_then(Value::as_u64)),
            v => (v, None),
        };
        let at = addr_value(ws, v).map_err(|e| format!("watch[{i}]: {e}"))?;
        let name = match v {
            Value::String(s) => s.trim().to_string(),
            _ => near_label(&ws.build.symbols, at).unwrap_or_default(),
        };
        let len = match len {
            Some(n) => n as usize,
            // A label: up to the next symbol, at most 16 bytes.
            None if v.is_string() && ws.symbol(v.as_str().unwrap_or("").trim()).is_some() => ws
                .build
                .symbols
                .iter()
                .map(|(_, s)| *s)
                .filter(|s| *s > at)
                .min()
                .map_or(2, |next| ((next - at) as usize).clamp(1, 16)),
            None => 1,
        };
        out.push((at, len.clamp(1, 256), name));
    }
    Ok(out)
}

/// What a call produced: the report, a screen crop, and the call.
struct Report {
    text: String,
    image: Option<(Vec<u8>, u32, u32)>,
    returned: bool,
    cpu0: Z80,
}

fn call_routine(ws: &mut Workspace, a: &Args) -> Result<ToolOutput, String> {
    let restore = a.bool_or("restore", true);
    let snapshot = ws.machine.save_state();
    let r = match run_call(ws, a) {
        Ok(r) => r,
        Err(e) => {
            // Nothing of a call that did not run stays behind.
            let _ = ws.machine.load_state(&snapshot);
            return Err(e);
        }
    };
    let mut s = r.text;
    if restore {
        ws.machine.load_state(&snapshot)?;
        s.push_str("The machine was restored to its state before the call (restore=false keeps the effects).");
    } else {
        ws.states.insert("before_call".into(), snapshot);
        if r.returned {
            // PC and SP are back already (the RET); the interrupt and
            // HALT state as before the call.
            let c = ws.machine.cpu_mut();
            c.iff1 = r.cpu0.iff1;
            c.iff2 = r.cpu0.iff2;
            c.halted = r.cpu0.halted;
            s.push_str("Effects kept; PC, SP and the interrupt state are as before the call.");
        } else {
            let _ = write!(s, "Effects kept; the machine stays where it stopped (PC={:04X}).", ws.machine.cpu().pc);
        }
        s.push_str(" restore_state before_call undoes the call.");
    }
    let mut out = ToolOutput::text(s);
    if let Some((png, w, h)) = r.image {
        out = out.with_image(png, w, h);
    }
    Ok(out)
}

/// Everything after the snapshot: set up, run (zx_unit's call), report.
fn run_call(ws: &mut Workspace, a: &Args) -> Result<Report, String> {
    let mut s = String::new();
    if a.bool_or("assemble", false) {
        let path = super::build::read_manifest(ws)?.source;
        let (asm, ex) = super::build::assemble_file(ws, &path)?;
        ws.build.symbols = asm.symbols.clone();
        ws.build.debug = None;
        ws.build.entry = asm.entry.or(asm.chunks.first().map(|c| c.0));
        let mut n = 0;
        for (addr, data) in &asm.chunks {
            for (i, b) in data.iter().enumerate() {
                ws.machine.poke(addr.wrapping_add(i as u16), *b);
                n += 1;
            }
        }
        let _ = writeln!(s, "assembled {path} ({} files) and loaded {n} bytes", ex.files.len());
    }
    // Arguments through the routine's contract.
    let mut contract = None;
    let mut registers = Vec::new();
    let mut stack = Vec::new();
    let mut callee_pops = 0;
    let mut routine = None;
    if let Some(v) = a.value("args") {
        let name = a.str("routine").map(str::trim).ok_or("args need the routine's name")?;
        let (c, at, stacking) = routine_contract(ws, name)?;
        let args: Vec<(Option<String>, i64)> = match v {
            Value::Array(l) => l
                .iter()
                .enumerate()
                .map(|(i, v)| match v {
                    Value::Object(o) => {
                        let n = o.get("name").and_then(Value::as_str).ok_or(format!("args[{i}]: name"))?;
                        let x = o.get("value").ok_or(format!("args[{i}]: value"))?;
                        Ok((Some(n.to_string()), arg_value(ws, x).map_err(|e| format!("args[{i}]: {e}"))?))
                    }
                    v => Ok((None, arg_value(ws, v).map_err(|e| format!("args[{i}]: {e}"))?)),
                })
                .collect::<Result<_, String>>()?,
            _ => return Err("args: a list of values, or of {name, value}".into()),
        };
        let (regs, st) = zx_unit::function::place_with(&c, &args, stacking)?;
        if stacking.callee_pops {
            callee_pops = st.len() as u16;
        }
        let shown: Vec<String> = c
            .inputs
            .iter()
            .map(|p| {
                let v = args.iter().enumerate().find(|(i, (n, _))| n.as_deref() == Some(&p.name) || n.is_none() && c.inputs.get(*i).is_some_and(|q| q.name == p.name));
                format!("{}={} ({})", p.name, v.map_or("?".into(), |(_, (_, x))| x.to_string()), p.loc)
            })
            .collect();
        let _ = writeln!(s, "contract: {}
args: {}", c.to_line(), if shown.is_empty() { "none".into() } else { shown.join(", ") });
        (registers, stack, routine) = (regs, st, at);
        contract = Some(c);
    }
    let routine = match routine {
        Some(r) => r,
        None => a.addr(ws, "routine")?.ok_or("missing 'routine'")?,
    };
    if let Some(v) = a.value("registers") {
        registers.extend(zx_unit::input::resolve_registers(&zx_unit::input::registers(v, "registers")?, ws, "registers")?);
    }
    let pokes = match a.value("memory") {
        Some(v) => zx_unit::input::resolve_pokes(&zx_unit::input::pokes(v, "memory", false)?, ws, "memory")?,
        None => Vec::new(),
    };
    let watch = parse_watch(ws, a)?;
    let mut stops = Vec::new();
    for b in a.array("breakpoints") {
        stops.push(addr_value(ws, b).map_err(|e| format!("breakpoints: {e}"))?);
    }
    let spec = CallSpec {
        routine,
        registers,
        pokes,
        sp: a.addr(ws, "sp")?,
        interrupts: a.bool_or("interrupts", false),
        max_tstates: a.int("max_tstates").map(|v| v.max(0) as u64),
        breakpoints: stops,
        cancel: Some(ws.cancel.clone()),
        stack,
        callee_pops,
    };
    let c = zx_unit::call::call(&mut ws.machine, &spec)?;
    let (end, used, limit, frame, depth, pc) = (c.end, c.tstates, c.limit, c.frame, c.depth, c.after.pc);

    // The report.
    let name = match a.value("routine") {
        Some(Value::String(s)) if ws.symbol(s.trim()).is_some() => format!("{} ({routine:04X})", s.trim()),
        _ => near_label(&ws.build.symbols, routine).map_or(format!("{routine:04X}"), |l| format!("{routine:04X} ({l})")),
    };
    let pct = 100.0 * used as f64 / frame as f64;
    let pct = if pct < 0.1 { "under 0.1".to_string() } else { format!("{pct:.1}") };
    let at = |ws: &Workspace, pc: u16| {
        let (ins, _) = ws.machine.disassemble(pc);
        format!("{pc:04X}{} {ins}", near_label(&ws.build.symbols, pc).map(|l| format!(" ({l})")).unwrap_or_default())
    };
    let _ = write!(s, "call_routine {name}: ");
    match end {
        End::Returned => {
            let _ = write!(s, "returned after {used} T-states ({pct}% of a frame)");
        }
        End::Limit => {
            let _ = write!(
                s,
                "did NOT return within {used} T-states ({}; max_tstates {limit}); stopped at {}. It may loop forever or wait for something",
                if used >= frame { format!("{:.1} frames", used as f64 / frame as f64) } else { format!("{pct}% of a frame") },
                at(ws, pc)
            );
        }
        End::HaltDi => {
            let _ = write!(
                s,
                "stopped at HALT with interrupts off at {:04X} after {used} T-states: it would wait forever (interrupts=true if it waits for the frame interrupt)",
                pc.wrapping_sub(1)
            );
        }
        End::JumpedToZero | End::PcInScreen => {
            let _ = write!(s, "stopped after {used} T-states: {}; PC={pc:04X}", end.why());
        }
        End::Breakpoint => {
            let _ = write!(s, "stopped at breakpoint {} after {used} T-states", at(ws, pc));
        }
        End::Cancelled => {
            let _ = write!(s, "cancelled after {used} T-states");
        }
    }
    let _ = writeln!(
        s,
        "; {}{}.",
        if depth == 0 { "no stack used".to_string() } else { format!("stack used: {depth} bytes") },
        if c.interrupts { " (interrupts on)" } else { "" }
    );
    if (0..4u16).all(|i| c.mem0[routine.wrapping_add(i) as usize] == 0) {
        let _ = writeln!(
            s,
            "note: the bytes at {routine:04X} are all 00: is the code in memory? (assemble=true, or run_build first)"
        );
    }

    // Registers.
    let (before, after) = (&c.before, &c.after);
    let reg = |n: &str, x: u16, y: u16| if x == y { format!("{n} {x:04X}") } else { format!("{n} {x:04X}->{y:04X}*") };
    let _ = writeln!(
        s,
        "registers (* changed): {}  {}  {}  {}  {}  {}  {}",
        reg("AF", before.af, after.af),
        reg("BC", before.bc, after.bc),
        reg("DE", before.de, after.de),
        reg("HL", before.hl, after.hl),
        reg("IX", before.ix, after.ix),
        reg("IY", before.iy, after.iy),
        if end == End::Returned { format!("SP {:04X}", c.sp0) } else { format!("SP {:04X} at entry, now {:04X}", before.sp, after.sp) }
    );
    let (f0, f1) = (before.af as u8, after.af as u8);
    let _ = writeln!(s, "flags: {}{}", flags_text(f0), if f0 == f1 { " (unchanged)".to_string() } else { format!(" -> {}", flags_text(f1)) });
    if let Some(k) = &contract
        && end == End::Returned
        && !k.outputs.is_empty()
    {
        let outs: Vec<String> = zx_unit::function::outputs(k, after).iter().map(|(n, l, v)| format!("{n} = {v} ({l})")).collect();
        let _ = writeln!(s, "outputs: {}", outs.join(", "));
    }
    let alt0 = [before.af_alt, before.bc_alt, before.de_alt, before.hl_alt];
    let alt1 = [after.af_alt, after.bc_alt, after.de_alt, after.hl_alt];
    if alt0 != alt1 || a.value("registers").is_some_and(|r| r.get("alt").is_some()) {
        let names = ["AF'", "BC'", "DE'", "HL'"];
        let alt: Vec<String> = (0..4).map(|i| reg(names[i], alt0[i], alt1[i])).collect();
        let _ = writeln!(s, "alternate: {}", alt.join("  "));
    }
    match end {
        End::Returned => {}
        // From the HALT itself (PC is past it).
        End::HaltDi => {
            let _ = write!(s, "code at the HALT:\n{}", disasm_text(ws, pc.wrapping_sub(1), 3));
        }
        _ => {
            let _ = write!(s, "code at PC:\n{}", disasm_text(ws, pc, 3));
        }
    }

    // Memory changes, without the stack the call used.
    let m = &ws.machine;
    let mem0 = &c.mem0;
    let changed = c.changed(m);
    // The screen as rows and cells.
    let bitmap: Vec<usize> = changed.iter().filter(|&&x| x < 0x5800).map(|&x| x as usize - 0x4000).collect();
    let attrs: Vec<usize> = changed.iter().filter(|&&x| (0x5800..0x5B00).contains(&x)).map(|&x| x as usize - 0x5800).collect();
    let rest: Vec<u16> = changed.iter().copied().filter(|&x| x >= 0x5B00).collect();
    if changed.is_empty() {
        s.push_str("memory: no changes outside the stack\n");
    } else {
        let n = changed.len();
        let _ = writeln!(s, "memory changed ({n} byte{} outside the stack):", if n == 1 { "" } else { "s" });
    }
    if !bitmap.is_empty() {
        let rows: Vec<usize> = bitmap.iter().map(|&o| bitmap_row(o)).collect();
        let cols: Vec<usize> = bitmap.iter().map(|&o| o & 31).collect();
        let (y0, y1) = (*rows.iter().min().unwrap_or(&0), *rows.iter().max().unwrap_or(&0));
        let (x0, x1) = (*cols.iter().min().unwrap_or(&0), *cols.iter().max().unwrap_or(&0));
        let _ = writeln!(
            s,
            "  screen bitmap: {} byte{} in pixel rows {y0}-{y1}, columns {x0}-{x1} (cells x {x0}-{x1}, y {}-{})",
            bitmap.len(),
            if bitmap.len() == 1 { "" } else { "s" },
            y0 / 8,
            y1 / 8
        );
    }
    if !attrs.is_empty() {
        let (x0, x1) = (attrs.iter().map(|o| o % 32).min().unwrap_or(0), attrs.iter().map(|o| o % 32).max().unwrap_or(0));
        let (y0, y1) = (attrs.iter().map(|o| o / 32).min().unwrap_or(0), attrs.iter().map(|o| o / 32).max().unwrap_or(0));
        let first = attrs[0];
        let _ = writeln!(
            s,
            "  attributes: {} cell{} in x {x0}-{x1}, y {y0}-{y1} (first: cell {},{} {:02X}->{:02X})",
            attrs.len(),
            if attrs.len() == 1 { "" } else { "s" },
            first % 32,
            first / 32,
            mem0[0x5800 + first],
            m.peek(0x5800 + first as u16)
        );
    }
    // Other ranges: changed bytes with gaps of up to 3 merged.
    let mut ranges: Vec<(u16, u16)> = Vec::new();
    for &x in &rest {
        match ranges.last_mut() {
            Some((_, e)) if x.wrapping_sub(*e) <= 4 && x > *e => *e = x,
            _ => ranges.push((x, x)),
        }
    }
    for &(lo, hi) in ranges.iter().take(MAX_RANGES) {
        let n = (hi - lo) as usize + 1;
        let shown = n.min(RANGE_BYTES);
        let old: Vec<u8> = (0..shown).map(|i| mem0[lo as usize + i]).collect();
        let new: Vec<u8> = (0..shown).map(|i| m.peek(lo + i as u16)).collect();
        let label = near_label(&ws.build.symbols, lo).map(|l| format!(" {l}")).unwrap_or_default();
        let span = if n == 1 { format!("{lo:04X}") } else { format!("{lo:04X}-{hi:04X}") };
        let more = if n > shown { format!(" (first {shown} of {n} bytes)") } else { String::new() };
        let _ = writeln!(s, "  {span}{label}: {} -> {}{more}", hex_bytes(&old), hex_bytes(&new));
    }
    if ranges.len() > MAX_RANGES {
        let _ = writeln!(s, "  [... {} more ranges]", ranges.len() - MAX_RANGES);
    }
    if m.paging_description() != c.paging0 {
        let _ = writeln!(s, "paging changed: {} -> {}", c.paging0, m.paging_description());
    }

    // Watched variables.
    for (at, len, name) in &watch {
        let old: Vec<u8> = (0..*len).map(|i| mem0[at.wrapping_add(i as u16) as usize]).collect();
        let new: Vec<u8> = (0..*len).map(|i| m.peek(at.wrapping_add(i as u16))).collect();
        let val = |b: &[u8]| match b.len() {
            1 => format!("{} ({})", hex_bytes(b), b[0]),
            2 => format!("{} (word {})", hex_bytes(b), b[0] as u16 | (b[1] as u16) << 8),
            _ => hex_bytes(b),
        };
        let label = if name.is_empty() { String::new() } else { format!("{name} ") };
        let _ = writeln!(
            s,
            "watch {label}{at:04X}: {}",
            if old == new { format!("{} (unchanged)", val(&old)) } else { format!("{} -> {}", val(&old), val(&new)) }
        );
    }

    // The screen, from screen memory (the routine's drawing, before the
    // picture of a frame shows it).
    let screen = m.save_screen();
    if a.bool_or("screen_text", false) {
        let lines = ocr::screen_text(m);
        let text = ocr::format_lines(&lines);
        let _ = write!(s, "screen text:\n{}", if text.is_empty() { "(blank)\n".to_string() } else { text });
    }
    let mut image = None;
    if let Some(r) = a.value("screen_region").and_then(Value::as_object) {
        let r = Args(r);
        let k = if r.str("unit") == Some("pixels") { 1 } else { 8 };
        let x = (r.u64_or("x", 0) as usize * k).min(255);
        let y = (r.u64_or("y", 0) as usize * k).min(191);
        let w = (r.u64_or("w", 1) as usize * k).clamp(1, 256 - x);
        let h = (r.u64_or("h", 1) as usize * k).clamp(1, 192 - y);
        let scale = r.u64_or("scale", 2).clamp(1, 2) as usize;
        let img = zx_gfx::Screen::from_scr(&screen).map_err(|e| e.to_string())?.render(false).crop(x, y, w, h).scaled(scale);
        let _ = writeln!(s, "screen crop: pixels x {x}-{}, y {y}-{} at {scale}x (from screen memory)", x + w - 1, y + h - 1);
        image = Some((img.encode_png(), (w * scale) as u32, (h * scale) as u32));
    }
    Ok(Report { text: s, image, returned: end == End::Returned, cpu0: c.cpu0 })
}
