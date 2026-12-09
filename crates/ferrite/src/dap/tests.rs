//! Scripted DAP sessions on copies of the Kit's demo projects (asm, C,
//! BASIC) and a banked 128K C project, through the adapter in process
//! (requests in, responses and events out, the machine run in slices as
//! the serve loop does), and the serve loop itself over pipes (it ends on
//! `disconnect` and at the end of its input).

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::Adapter;

/// A scratch folder for one test.
fn scratch(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("ferrite-dap-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let p = e.path();
        let name = e.file_name();
        if p.is_dir() {
            if name != "build" {
                copy_dir(&p, &to.join(&name));
            }
        } else {
            std::fs::copy(&p, to.join(&name)).unwrap();
        }
    }
}

/// The Kit's modules and one demo (`demo`, `demo-c`, `demo-bas`) copied
/// as `<dir>/kit/*.asm` and `<dir>/kit/<demo>` (its `[kit] path = ".."`
/// and `include "../core.asm"` still hold). Returns the demo's folder.
fn kit_copy(dir: &Path, demo: &str) -> PathBuf {
    let kit = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games/kit");
    let dst = dir.join("kit");
    std::fs::create_dir_all(&dst).unwrap();
    for e in std::fs::read_dir(&kit).unwrap() {
        let p = e.unwrap().path();
        if p.extension().is_some_and(|x| x == "asm") {
            std::fs::copy(&p, dst.join(p.file_name().unwrap())).unwrap();
        }
    }
    copy_dir(&kit.join(demo), &dst.join(demo));
    dst.join(demo)
}

/// The copy built with the debug profile (every call a call, every
/// variable in memory), as the studio's Debug build is.
fn debug_profile(proj: &Path) {
    let m = proj.join("ferrite-game.toml");
    let text = std::fs::read_to_string(&m).unwrap().replace("opt = \"speed\"", "opt = \"debug\"");
    std::fs::write(&m, text).unwrap();
}

/// A DAP client driving an adapter in process.
struct Client {
    a: Adapter,
    seq: i64,
    events: Vec<Value>,
}

impl Client {
    fn new() -> Client {
        Client { a: Adapter::new(), seq: 0, events: Vec::new() }
    }

    fn collect(&mut self) -> Vec<Value> {
        let mut responses = Vec::new();
        for m in self.a.take_output() {
            match m["type"].as_str() {
                Some("event") => self.events.push(m),
                _ => responses.push(m),
            }
        }
        responses
    }

    /// Send a request; its response (which must succeed unless `ok` is
    /// false).
    fn try_req(&mut self, cmd: &str, args: Value) -> Value {
        self.seq += 1;
        self.a.handle(&json!({"seq": self.seq, "type": "request", "command": cmd, "arguments": args}));
        let r = self.collect();
        assert_eq!(r.len(), 1, "{cmd}: {r:?}");
        assert_eq!(r[0]["request_seq"], json!(self.seq));
        r[0].clone()
    }

    fn req(&mut self, cmd: &str, args: Value) -> Value {
        let r = self.try_req(cmd, args.clone());
        assert_eq!(r["success"], json!(true), "{cmd} {args}: {r}");
        r["body"].clone()
    }

    fn take_event(&mut self, name: &str) -> Option<Value> {
        let i = self.events.iter().position(|e| e["event"] == json!(name))?;
        Some(self.events.remove(i)["body"].clone())
    }

    /// Run until a `stopped` event (at most `frames` frames).
    fn stopped(&mut self, frames: u32) -> Value {
        for _ in 0..frames {
            if let Some(e) = self.take_event("stopped") {
                return e;
            }
            if !self.a.running() {
                break;
            }
            self.a.run_frames(1);
            self.collect();
        }
        self.take_event("stopped").unwrap_or_else(|| panic!("no stop in {frames} frames; events {:?}", self.events))
    }

    fn launch(&mut self, program: &Path, extra: Value) -> Value {
        self.req("initialize", json!({"adapterID": "ferrite", "linesStartAt1": true, "columnsStartAt1": true}));
        let mut args = json!({"program": program.to_string_lossy(), "pacing": "fast", "stopOnEntry": true});
        for (k, v) in extra.as_object().cloned().unwrap_or_default() {
            args[k] = v;
        }
        let r = self.req("launch", args);
        assert!(self.take_event("initialized").is_some());
        r
    }

    fn frames(&mut self) -> Vec<Value> {
        self.req("stackTrace", json!({"threadId": 1}))["stackFrames"].as_array().cloned().unwrap_or_default()
    }

    /// The top frame: (function, file name, line).
    fn top(&mut self) -> (String, String, i64) {
        let f = self.frames();
        let f = &f[0];
        (
            f["name"].as_str().unwrap_or("").to_string(),
            f["source"]["name"].as_str().unwrap_or("").to_string(),
            f["line"].as_i64().unwrap_or(0),
        )
    }

    fn eval(&mut self, e: &str) -> String {
        self.req("evaluate", json!({"expression": e, "frameId": 1, "context": "watch"}))["result"]
            .as_str()
            .unwrap_or("")
            .to_string()
    }

    /// A scope's variables by name: value.
    fn scope(&mut self, frame: i64, name: &str) -> Vec<(String, String, i64)> {
        let s = self.req("scopes", json!({"frameId": frame}));
        let r = s["scopes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|x| x["name"] == json!(name))
            .unwrap_or_else(|| panic!("no scope {name}: {s}"))["variablesReference"]
            .clone();
        self.vars(r.as_i64().unwrap())
    }

    fn vars(&mut self, r: i64) -> Vec<(String, String, i64)> {
        let v = self.req("variables", json!({"variablesReference": r}));
        v["variables"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| {
                (
                    x["name"].as_str().unwrap().to_string(),
                    x["value"].as_str().unwrap().to_string(),
                    x["variablesReference"].as_i64().unwrap_or(0),
                )
            })
            .collect()
    }

    fn finish(&mut self) {
        self.req("terminate", json!({}));
        assert!(self.take_event("terminated").is_some() && self.take_event("exited").is_some());
        self.req("disconnect", json!({}));
        assert!(self.a.finished());
    }
}

fn path_of(dir: &Path, f: &str) -> String {
    dir.join(f).to_string_lossy().into_owned()
}

// DAP coordinates are one-based. Locate each tested statement in the copied
// program so moving a comment or declaring a new variable preserves the test.
fn source_line(path: &Path, statement: &str) -> i64 {
    let text = std::fs::read_to_string(path).unwrap();
    let index = text.lines().position(|line| line.trim_start().starts_with(statement))
        .unwrap_or_else(|| panic!("missing {statement:?} in {}", path.display()));
    index as i64 + 1
}

/// C (the Kit demo in C): a breakpoint on a line, the stack, a local,
/// step over and into calls, step out, a register write, memory, the
/// next hit, a function breakpoint, a data breakpoint, terminate.
#[test]
fn c_demo_session() {
    let dir = scratch("c");
    let proj = kit_copy(&dir, "demo-c");
    debug_profile(&proj);
    let mut c = Client::new();
    c.launch(&proj, json!({}));
    let main_c = path_of(&proj, "main.c");
    let src = proj.join("main.c");
    let call = source_line(&src, "move_balls();");
    let loop_body = source_line(&src, "for (uint8_t i = 0;");
    let x_line = source_line(&src, "uint8_t x = s->x");
    let frame_loop = source_line(&src, "for (;;)");
    let tick = source_line(&src, "ticks++;");
    let b = c.req("setBreakpoints", json!({"source": {"path": main_c}, "breakpoints": [{"line": call}, {"line": 9}]}));
    let bps = b["breakpoints"].as_array().unwrap();
    assert_eq!((bps[0]["verified"].clone(), bps[0]["line"].clone()), (json!(true), json!(call)), "{b}");
    // Line 9 has no code: moved to draw_map's first line.
    let moved = bps[1]["line"].as_i64().unwrap();
    assert!(bps[1]["verified"] == json!(true) && moved > 9, "{b}");
    assert!(bps[1]["message"].as_str().unwrap().contains("has no code"), "{b}");
    // Unverified, with a reason: past the end, and a file not in the build.
    let u = c.req(
        "setBreakpoints",
        json!({"source": {"path": path_of(&proj, "data.asm")}, "breakpoints": [{"line": 5000}]}),
    );
    assert_eq!(u["breakpoints"][0]["verified"], json!(false), "{u}");
    assert!(u["breakpoints"][0]["message"].as_str().unwrap().contains("no code"), "{u}");
    let u =
        c.req("setBreakpoints", json!({"source": {"path": path_of(&dir, "other.c")}, "breakpoints": [{"line": 3}]}));
    assert_eq!(u["breakpoints"][0]["verified"], json!(false), "{u}");
    c.req("configurationDone", json!({}));
    let s = c.stopped(10);
    assert_eq!(s["reason"], json!("entry"), "{s}");
    let (f, file, _) = c.top();
    assert_eq!((f.as_str(), file.as_str()), ("main", "main.c"));
    c.req("continue", json!({"threadId": 1}));
    let s = c.stopped(500);
    assert_eq!(s["reason"], json!("breakpoint"), "{s}");
    let names: Vec<String> = c.frames().iter().map(|f| f["name"].as_str().unwrap().to_string()).collect();
    assert_eq!(c.top().2, moved);
    assert_eq!(names, ["draw_map", "main"]);
    c.req("setBreakpoints", json!({"source": {"path": main_c}, "breakpoints": [{"line": call}]}));
    c.req("continue", json!({"threadId": 1}));
    let s = c.stopped(500);
    assert_eq!(s["reason"], json!("breakpoint"), "{s}");
    assert_eq!(c.top(), ("main".into(), "main.c".into(), call));
    let ticks0 = c.eval("ticks");
    // Into move_balls: its first line, the stack two deep.
    c.req("stepIn", json!({"threadId": 1}));
    let s = c.stopped(50);
    assert_eq!(s["reason"], json!("step"));
    let (f, _, line) = c.top();
    assert_eq!(f, "move_balls");
    assert!((loop_body..=loop_body + 1).contains(&line), "{line}");
    let names: Vec<String> = c.frames().iter().map(|f| f["name"].as_str().unwrap().to_string()).collect();
    assert_eq!(names, ["move_balls", "main"]);
    // Over to the body: `i` is 0 there.
    while c.top().2 != x_line {
        c.req("next", json!({"threadId": 1}));
        c.stopped(50);
    }
    let locals = c.scope(1, "Locals");
    let i = locals.iter().find(|(n, _, _)| n == "i").unwrap_or_else(|| panic!("{locals:?}"));
    assert_eq!(i.1, "0", "{locals:?}");
    assert_eq!(c.eval("i"), "0");
    // Out to main, then over move_ship's call.
    c.req("stepOut", json!({"threadId": 1}));
    c.stopped(50);
    let (f, _, line) = c.top();
    assert_eq!(f, "main");
    assert!((call..=call + 1).contains(&line), "{line}");
    while c.top().2 != tick {
        c.req("next", json!({"threadId": 1}));
        assert_eq!(c.stopped(50)["reason"], json!("step"));
        assert_eq!(c.top().0, "main", "stepping over stays in main");
    }
    // A register write.
    let regs = c.scope(1, "Registers");
    assert!(regs.iter().any(|(n, _, _)| n == "HL"));
    let reg_ref = c.req("scopes", json!({"frameId": 1}))["scopes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["name"] == json!("Registers"))
        .unwrap()["variablesReference"]
        .as_i64()
        .unwrap();
    let r = c.req("setVariable", json!({"variablesReference": reg_ref, "name": "DE", "value": "$1234"}));
    assert_eq!(r["value"], json!("$1234 (4660)"));
    assert_eq!(c.eval("DE"), "$1234 (4660)");
    // Memory: ticks' bytes.
    let addr = c.req("evaluate", json!({"expression": "&ticks", "frameId": 1}))["result"].as_str().unwrap().to_string();
    let a = super::util::parse_number(addr.split_whitespace().next().unwrap()).unwrap_or_else(|| panic!("{addr}"));
    let m = c.req("readMemory", json!({"memoryReference": format!("0x{a:04X}"), "count": 2}));
    let bytes = super::util::base64_decode(m["data"].as_str().unwrap()).unwrap();
    let t0: u16 = ticks0.parse().unwrap();
    assert_eq!(u16::from_le_bytes([bytes[0], bytes[1]]), t0, "ticks {ticks0} at {addr}");
    // The next hit: one more loop.
    c.req("continue", json!({"threadId": 1}));
    assert_eq!(c.stopped(50)["reason"], json!("breakpoint"));
    assert_eq!(c.top().2, call);
    assert_eq!(c.eval("ticks"), (t0 + 1).to_string());
    // A function breakpoint and a data breakpoint.
    c.req("setBreakpoints", json!({"source": {"path": main_c}, "breakpoints": []}));
    let fb = c.req("setFunctionBreakpoints", json!({"breakpoints": [{"name": "move_ship"}]}));
    assert_eq!(fb["breakpoints"][0]["verified"], json!(true), "{fb}");
    c.req("continue", json!({"threadId": 1}));
    let s = c.stopped(50);
    assert_eq!(s["reason"], json!("function breakpoint"), "{s}");
    assert_eq!(c.top().0, "move_ship");
    c.req("setFunctionBreakpoints", json!({"breakpoints": []}));
    let info = c.req("dataBreakpointInfo", json!({"name": "ticks", "frameId": 1}));
    assert_eq!(info["dataId"], json!("ticks"), "{info}");
    c.req("setDataBreakpoints", json!({"breakpoints": [{"dataId": "ticks", "accessType": "write"}]}));
    c.req("continue", json!({"threadId": 1}));
    let s = c.stopped(50);
    assert_eq!(s["reason"], json!("data breakpoint"), "{s}");
    // Stopped after the write (`ticks++`), "old -> new".
    let d = s["description"].as_str().unwrap();
    assert!(d.contains("ticks written") && d.contains(&format!("main.c:{tick}")), "{d}");
    assert!([frame_loop, tick].contains(&c.top().2));
    c.finish();
    let _ = std::fs::remove_dir_all(&dir);
}

/// BASIC (the Kit demo in BASIC): a breakpoint on a line, the stack, a
/// local, step into a SUB and over a call, step out, the Kit's sprite
/// records expanded and a field set, a register write, memory, the next
/// hit, terminate.
#[test]
fn basic_demo_session() {
    let dir = scratch("bas");
    let proj = kit_copy(&dir, "demo-bas");
    debug_profile(&proj);
    let mut c = Client::new();
    c.launch(&proj, json!({"stopOnEntry": false}));
    let main_bas = path_of(&proj, "main.bas");
    let src = proj.join("main.bas");
    let call = source_line(&src, "moveBalls()");
    let loop_body = source_line(&src, "FOR i = 0 TO");
    let tick = source_line(&src, "ticks = ticks + 1");
    let b = c.req("setBreakpoints", json!({"source": {"path": main_bas}, "breakpoints": [{"line": call}]}));
    assert_eq!(b["breakpoints"][0]["verified"], json!(true), "{b}");
    c.req("configurationDone", json!({}));
    let s = c.stopped(500);
    assert_eq!(s["reason"], json!("breakpoint"), "{s}");
    let (main_name, file, line) = c.top();
    assert_eq!((file.as_str(), line), ("main.bas", call), "{main_name}");
    let ticks0: u16 = c.eval("ticks").parse().unwrap();
    // Into moveBalls.
    c.req("stepIn", json!({"threadId": 1}));
    c.stopped(50);
    let (f, _, line) = c.top();
    assert!(f.eq_ignore_ascii_case("moveBalls") && line == loop_body, "{f} {line}");
    let names: Vec<String> = c.frames().iter().map(|f| f["name"].as_str().unwrap().to_string()).collect();
    assert_eq!(names.len(), 2, "{names:?}");
    assert_eq!(names[1], main_name);
    c.req("next", json!({"threadId": 1}));
    c.stopped(50);
    assert_eq!(c.top().2, loop_body + 1);
    let locals = c.scope(1, "Locals");
    let i = locals.iter().find(|(n, _, _)| n.eq_ignore_ascii_case("i")).unwrap_or_else(|| panic!("{locals:?}"));
    assert_eq!(i.1, "0", "{locals:?}");
    // The Kit's sprite table: records, expandable, a field set.
    let kit = c.scope(1, "Kit");
    let (_, _, spr_ref) = kit.iter().find(|(n, _, _)| n == "kit_spr").cloned().unwrap_or_else(|| panic!("{kit:?}"));
    assert!(spr_ref > 0);
    let slots = c.vars(spr_ref);
    assert!(slots.len() >= 6, "{slots:?}");
    let slot0 = c.vars(slots[0].2);
    let x = slot0.iter().find(|(n, _, _)| n == "x").unwrap_or_else(|| panic!("{slot0:?}"));
    assert_eq!(x.1, c.eval("kit_spr(0).x"));
    let r = c.req("setVariable", json!({"variablesReference": slots[0].2, "name": "x", "value": "77"}));
    assert_eq!(r["value"], json!("77"), "{r}");
    assert_eq!(c.eval("kit_spr(0).x"), "77");
    // Out to the main program, then over the next call.
    c.req("stepOut", json!({"threadId": 1}));
    c.stopped(50);
    assert!([call, call + 1].contains(&c.top().2));
    while c.top().2 != tick {
        c.req("next", json!({"threadId": 1}));
        c.stopped(50);
        assert_eq!(c.top().0, main_name, "stepping over moveShip stays in the main program");
    }
    // A register write; memory.
    let regs = c.req("scopes", json!({"frameId": 1}))["scopes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["name"] == json!("Registers"))
        .unwrap()["variablesReference"]
        .as_i64()
        .unwrap();
    c.req("setVariable", json!({"variablesReference": regs, "name": "BC", "value": "0x0102"}));
    assert_eq!(c.eval("BC"), "$0102 (258)");
    let a = c.req("evaluate", json!({"expression": "@ticks", "frameId": 1}))["result"].as_str().unwrap().to_string();
    let a = super::util::parse_number(a.split_whitespace().next().unwrap()).unwrap_or_else(|| panic!("{a}"));
    let m = c.req("readMemory", json!({"memoryReference": format!("0x{a:04X}"), "count": 2}));
    let bytes = super::util::base64_decode(m["data"].as_str().unwrap()).unwrap();
    assert_eq!(u16::from_le_bytes([bytes[0], bytes[1]]), ticks0);
    // The next hit.
    c.req("continue", json!({"threadId": 1}));
    assert_eq!(c.stopped(50)["reason"], json!("breakpoint"));
    assert_eq!(c.top().2, call);
    assert_eq!(c.eval("ticks"), (ticks0 + 1).to_string());
    c.finish();
    let _ = std::fs::remove_dir_all(&dir);
}

/// asm (the Kit demo): a breakpoint on a line, the stack, a register as
/// the "local", step into a routine and over a call, step out, a register
/// write, memory read and written, the next hit, an instruction
/// breakpoint, disassembly with source lines, pause, terminate.
#[test]
fn asm_demo_session() {
    let dir = scratch("asm");
    let proj = kit_copy(&dir, "demo");
    let mut c = Client::new();
    c.launch(&proj, json!({}));
    let main_asm = path_of(&proj, "main.asm");
    let src = proj.join("main.asm");
    let entry = source_line(&src, "start:");
    let call = source_line(&src, "call move_balls");
    let first_ball = source_line(&src, "move_balls:") + 1;
    let first_ship = source_line(&src, "move_ship:") + 1;
    c.req("setBreakpoints", json!({"source": {"path": main_asm}, "breakpoints": [{"line": call}]}));
    c.req("configurationDone", json!({}));
    let s = c.stopped(10);
    assert_eq!(s["reason"], json!("entry"));
    assert_eq!(c.top().2, entry, "the entry, start:");
    c.req("continue", json!({"threadId": 1}));
    assert_eq!(c.stopped(500)["reason"], json!("breakpoint"));
    assert_eq!(c.top().1, "main.asm");
    assert_eq!(c.top().2, call);
    let ticks0 = c.eval("(ticks)");
    let ticks_word: u16 = {
        let m = c.req("readMemory", json!({"memoryReference": "ticks", "count": 2}));
        let b = super::util::base64_decode(m["data"].as_str().unwrap()).unwrap();
        u16::from_le_bytes([b[0], b[1]])
    };
    assert!(ticks0.ends_with(&format!("word ${ticks_word:04X} ({ticks_word})")), "{ticks0} {ticks_word}");
    // Into move_balls; the caller's frame at the call.
    c.req("stepIn", json!({"threadId": 1}));
    c.stopped(50);
    assert_eq!(c.top().2, first_ball);
    let frames = c.frames();
    assert!(frames.len() >= 2, "{frames:?}");
    assert_eq!(frames[1]["line"], json!(call), "{frames:?}");
    // `ld a,0`, then A is 0; over `call spr_slot`.
    c.req("next", json!({"threadId": 1}));
    c.stopped(50);
    assert_eq!(c.top().2, first_ball + 1);
    assert_eq!(c.eval("A"), "$00 (0)");
    c.req("next", json!({"threadId": 1}));
    c.stopped(50);
    assert_eq!(c.top().2, first_ball + 2);
    c.req("next", json!({"threadId": 1}));
    c.stopped(50);
    assert_eq!(c.top().2, first_ball + 3, "stepped over call spr_slot");
    // Out to main.
    c.req("stepOut", json!({"threadId": 1}));
    c.stopped(50);
    assert!([call, call + 1].contains(&c.top().2), "{:?}", c.top());
    // A register write; memory written and read back.
    let regs = c.req("scopes", json!({"frameId": 1}))["scopes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["name"] == json!("Registers"))
        .unwrap()["variablesReference"]
        .as_i64()
        .unwrap();
    c.req("setVariable", json!({"variablesReference": regs, "name": "IY", "value": "$5C3A"}));
    assert_eq!(c.eval("IY"), "$5C3A (23610)");
    let w =
        c.req("writeMemory", json!({"memoryReference": "0x5D1E", "data": super::util::base64_encode(&[0xAB, 0xCD])}));
    assert_eq!(w["bytesWritten"], json!(2));
    let m = c.req("readMemory", json!({"memoryReference": "0x5D1E", "count": 2}));
    assert_eq!(super::util::base64_decode(m["data"].as_str().unwrap()).unwrap(), [0xAB, 0xCD]);
    assert_eq!(c.eval("(0x5D1E)"), "byte $AB (171), word $CDAB (52651)");
    // The next hit: ticks counted once more.
    c.req("continue", json!({"threadId": 1}));
    assert_eq!(c.stopped(50)["reason"], json!("breakpoint"));
    assert_eq!(c.top().2, call);
    let m = c.req("readMemory", json!({"memoryReference": "ticks", "count": 2}));
    let b = super::util::base64_decode(m["data"].as_str().unwrap()).unwrap();
    assert_eq!(u16::from_le_bytes([b[0], b[1]]), ticks_word.wrapping_add(1));
    // An instruction breakpoint on move_ship; disassembly around it.
    let ms = c.eval("move_ship");
    let addr = super::util::parse_number(ms.split_whitespace().next().unwrap()).unwrap();
    let ib =
        c.req("setInstructionBreakpoints", json!({"breakpoints": [{"instructionReference": format!("0x{addr:04X}")}]}));
    assert_eq!(ib["breakpoints"][0]["line"], json!(first_ship), "{ib}");
    c.req("setBreakpoints", json!({"source": {"path": main_asm}, "breakpoints": []}));
    c.req("continue", json!({"threadId": 1}));
    let s = c.stopped(50);
    assert_eq!(s["reason"], json!("instruction breakpoint"), "{s}");
    assert_eq!(c.top().2, first_ship);
    let d = c.req(
        "disassemble",
        json!({"memoryReference": format!("0x{addr:04X}"), "instructionOffset": -3, "instructionCount": 6}),
    );
    let ins = d["instructions"].as_array().unwrap();
    assert_eq!(ins.len(), 6);
    assert_eq!(ins[3]["address"], json!(format!("0x{addr:04X}")), "{d}");
    assert_eq!(ins[3]["symbol"], json!("move_ship"), "{d}");
    assert_eq!(ins[3]["line"], json!(first_ship));
    assert!(ins[3]["instruction"].as_str().unwrap().to_ascii_lowercase().starts_with("ld a"), "{d}");
    assert_eq!(ins[2]["instruction"].as_str().unwrap().to_ascii_lowercase(), "ret", "{d}");
    // Pause a running program.
    c.req("setInstructionBreakpoints", json!({"breakpoints": []}));
    c.req("continue", json!({"threadId": 1}));
    c.a.run_frames(3);
    c.req("pause", json!({"threadId": 1}));
    assert_eq!(c.stopped(1)["reason"], json!("pause"));
    let src = c.req("loadedSources", json!({}));
    let names: Vec<&str> = src["sources"].as_array().unwrap().iter().map(|s| s["name"].as_str().unwrap()).collect();
    assert!(names.contains(&"main.asm") && names.contains(&"sprites.asm"), "{names:?}");
    c.finish();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 128K banking: a copy of the C demo on the 128K with `move_balls` in
/// bank 3; stopped in it, the call stack goes through the far call back
/// to main at the call's line, and a step out returns there.
#[test]
fn banked_call_frames_on_the_128k() {
    let dir = scratch("bank");
    let proj = kit_copy(&dir, "demo-c");
    debug_profile(&proj);
    let m = proj.join("ferrite-game.toml");
    let manifest = std::fs::read_to_string(&m)
        .unwrap()
        .replace("model    = \"48k\"", "model    = \"128k\"")
        .replace("[\"48k\", \"128k\"]", "[\"128k\"]");
    std::fs::write(&m, manifest).unwrap();
    let src = proj.join("main.c");
    let call = source_line(&src, "move_balls();");
    let write_x = source_line(&src, "s->x = x;");
    let text = std::fs::read_to_string(&src)
        .unwrap()
        .replace("static void move_balls(void)", "void move_balls(void) __bank(3)");
    std::fs::write(&src, text).unwrap();
    let mut c = Client::new();
    c.launch(&proj, json!({"stopOnEntry": false, "machine": "128k"}));
    let b =
        c.req("setBreakpoints", json!({"source": {"path": path_of(&proj, "main.c")}, "breakpoints": [{"line": write_x}]}));
    assert_eq!(b["breakpoints"][0]["verified"], json!(true), "{b}");
    let at = super::util::parse_number(b["breakpoints"][0]["instructionReference"].as_str().unwrap()).unwrap();
    assert!(at >= 0xC000, "move_balls is banked: ${at:04X}");
    c.req("configurationDone", json!({}));
    assert_eq!(c.stopped(500)["reason"], json!("breakpoint"));
    let frames = c.frames();
    let names: Vec<&str> = frames.iter().map(|f| f["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["move_balls [bank 3]", "main"], "{frames:?}");
    assert_eq!(frames[1]["line"], json!(call), "main at the call's line");
    let locals = c.scope(1, "Locals");
    assert!(locals.iter().any(|(n, v, _)| n == "i" && v == "0"), "{locals:?}");
    c.req("setBreakpoints", json!({"source": {"path": path_of(&proj, "main.c")}, "breakpoints": []}));
    c.req("stepOut", json!({"threadId": 1}));
    c.stopped(50);
    let (f, _, line) = c.top();
    assert!(f == "main" && (call..=call + 1).contains(&line), "{f} {line}");
    c.finish();
    let _ = std::fs::remove_dir_all(&dir);
}

/// The serve loop over pipes: it answers, and returns at `disconnect` and
/// at the end of its input (an editor that went away).
#[test]
fn serve_ends_at_disconnect_and_at_eof() {
    let frame = |v: Value| {
        let b = serde_json::to_vec(&v).unwrap();
        let mut out = format!("Content-Length: {}\r\n\r\n", b.len()).into_bytes();
        out.extend(b);
        out
    };
    let read_all = |bytes: &[u8]| {
        let mut r = std::io::BufReader::new(bytes);
        let mut v = Vec::new();
        while let Ok(Some(m)) = super::read_message(&mut r) {
            v.push(m);
        }
        v
    };
    // Disconnect: the loop returns though more input follows.
    let mut input =
        frame(json!({"seq": 1, "type": "request", "command": "initialize", "arguments": {"adapterID": "ferrite"}}));
    input.extend(frame(json!({"seq": 2, "type": "request", "command": "threads"})));
    input.extend(frame(json!({"seq": 3, "type": "request", "command": "disconnect", "arguments": {}})));
    input.extend(frame(json!({"seq": 4, "type": "request", "command": "threads"})));
    let mut out = Vec::new();
    super::serve(std::io::Cursor::new(input), &mut out).unwrap();
    let msgs = read_all(&out);
    let cmds: Vec<&str> = msgs.iter().filter_map(|m| m["command"].as_str()).collect();
    assert_eq!(cmds, ["initialize", "threads", "disconnect"], "{msgs:?}");
    assert_eq!(msgs[0]["body"]["supportsDataBreakpoints"], json!(true));
    // The end of the input, with a launched program running.
    let dir = scratch("eof");
    let proj = kit_copy(&dir, "demo");
    let mut input = frame(json!({"seq": 1, "type": "request", "command": "initialize", "arguments": {}}));
    input.extend(frame(json!({"seq": 2, "type": "request", "command": "launch", "arguments": {"program": proj.to_string_lossy(), "pacing": "fast", "noWrite": true}})));
    input.extend(frame(json!({"seq": 3, "type": "request", "command": "configurationDone"})));
    let mut out = Vec::new();
    let t0 = std::time::Instant::now();
    super::serve(std::io::Cursor::new(input), &mut out).unwrap();
    assert!(t0.elapsed().as_secs() < 30);
    let msgs = read_all(&out);
    let events: Vec<&str> = msgs.iter().filter_map(|m| m["event"].as_str()).collect();
    assert!(events.contains(&"initialized"), "{msgs:?}");
    assert!(!proj.join("build").exists(), "noWrite");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Exceptions and build errors: a program that halts with interrupts
/// off stops with reason `exception`, so does a jump to 0; a project that
/// does not build fails `launch` with its errors in the Debug Console.
#[test]
fn exceptions_and_build_errors() {
    let dir = scratch("exc");
    std::fs::write(
        dir.join("ferrite-game.toml"),
        "name = \"crash\"\nsource = \"main.asm\"\nformats = [\"tap\"]\nentry = \"start\"\n",
    )
    .unwrap();
    let asm =
        "        org $8000\nstart:  ld b,10\nwait:   halt\n        djnz wait\n        di\n        halt\ncrash:  jp 0\n";
    std::fs::write(dir.join("main.asm"), asm).unwrap();
    let mut c = Client::new();
    c.launch(&dir, json!({"stopOnEntry": false, "noWrite": true}));
    c.req("setExceptionBreakpoints", json!({"filters": ["halt", "reset"]}));
    c.req("configurationDone", json!({}));
    let s = c.stopped(100);
    assert_eq!(s["reason"], json!("exception"), "{s}");
    assert!(s["description"].as_str().unwrap().contains("DI, HALT"), "{s}");
    assert_eq!(c.top().2, 6, "the HALT's line");
    // On to the jump to 0.
    let crash = c.eval("crash");
    let regs = c.req("scopes", json!({"frameId": 1}))["scopes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["name"] == json!("Registers"))
        .unwrap()["variablesReference"]
        .as_i64()
        .unwrap();
    c.req(
        "setVariable",
        json!({"variablesReference": regs, "name": "PC", "value": crash.split_whitespace().next().unwrap()}),
    );
    let cpu = c.a.prog.as_mut().unwrap().machine.cpu_mut();
    cpu.halted = false;
    c.req("continue", json!({"threadId": 1}));
    let s = c.stopped(10);
    assert_eq!(s["reason"], json!("exception"), "{s}");
    assert!(s["description"].as_str().unwrap().contains("address 0"), "{s}");
    c.finish();
    // A build error: launch fails, the error is in the output with its line.
    std::fs::write(dir.join("main.asm"), "        org $8000\nstart:  ld q,1\n").unwrap();
    let mut c = Client::new();
    c.req("initialize", json!({}));
    let r = c.try_req("launch", json!({"program": dir.to_string_lossy(), "noWrite": true}));
    assert_eq!(r["success"], json!(false));
    let out: Vec<String> = c
        .events
        .iter()
        .filter(|e| e["event"] == json!("output"))
        .map(|e| e["body"]["output"].as_str().unwrap().to_string())
        .collect();
    assert!(out.iter().any(|o| o.contains("main.asm:2:")), "{out:?}");
    let _ = std::fs::remove_dir_all(&dir);
}
