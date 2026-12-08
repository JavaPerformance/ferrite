//! The session: one program on one headless machine, the `zxdb` engine
//! for source breakpoints, data breakpoints and stepping by line, and the
//! adapter's own address breakpoints (functions, instructions, the
//! exception filters). Requests come in through [`Adapter::handle`];
//! responses and events queue in order and go out through
//! [`Adapter::take_output`]. While the program runs the host calls
//! [`Adapter::run_frames`] or [`Adapter::run_for`] between requests.

use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use zx::{Condition, Machine, StopReason};
use zxc_debug::expr::{self, Lowered};
use zxc_debug::{Addr, DebugInfo};
use zxdb::{Access, Engine, StepKind, StopKind, Test, Verdict, regs};

use super::launch::{self, LaunchArgs, Program, is_user_statement};
use super::util::{base64_decode, base64_encode, mem_ref, parse_address};
use super::vars::Handle;

/// Ids of the adapter's own breakpoints (the engine numbers its own from 1).
const HOST_IDS: i64 = 1_000_000;
/// Frames run to bring a program to its start (load from tape, start-up).
const START_FRAMES: u32 = 50 * 120;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    /// Before `launch`, or after `terminate`.
    Idle,
    Stopped,
    Running,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HostKind {
    Function,
    Instruction,
}

/// A breakpoint of the adapter's own: a function's entry or an address.
#[derive(Clone, Debug)]
struct HostBp {
    id: i64,
    kind: HostKind,
    addr: u16,
    test: Test,
}

/// Why the machine stopped, for the `stopped` event.
#[derive(Clone, Debug)]
pub(super) struct StopInfo {
    pub reason: &'static str,
    pub description: String,
    pub text: Option<String>,
    pub hit: Vec<i64>,
}

impl StopInfo {
    fn new(reason: &'static str, description: impl Into<String>) -> StopInfo {
        StopInfo { reason, description: description.into(), text: None, hit: Vec::new() }
    }
}

pub struct Adapter {
    out: Vec<Value>,
    later: Vec<Value>,
    seq: i64,
    pub(super) prog: Option<Program>,
    pub(super) engine: Engine,
    host: Vec<HostBp>,
    next_host: i64,
    host_gen: u64,
    installed: Option<(u64, u64, bool, bool)>,
    exc_halt: bool,
    exc_reset: bool,
    state: State,
    stop_on_entry: bool,
    no_debug: bool,
    /// Past the program's start: a jump to 0 is a reset.
    started: bool,
    /// The DI+HALT stop already reported at this address.
    halt_seen: Option<u16>,
    /// The source-level step in progress (for the stop's description).
    stepping: Option<&'static str>,
    fast: bool,
    finished: bool,
    lines_from_1: bool,
    cols_from_1: bool,
    /// Breakpoints asked for before the program was built: applied at
    /// launch.
    early: Vec<(String, Vec<Value>)>,
    pub(super) handles: Vec<Handle>,
    /// The project-relative paths of the build's files and their absolute
    /// paths.
    files: Vec<(String, PathBuf)>,
    /// Data breakpoint ids of the engine and the expressions they watch.
    data_ids: Vec<u32>,
    /// Current working directory for relative paths (`cwd` of launch).
    cwd: Option<PathBuf>,
    pub(super) last_stop: Option<StopInfo>,
}

impl Default for Adapter {
    fn default() -> Self {
        Adapter::new()
    }
}

/// Lexically normalised path (`a/b/../c` is `a/c`).
fn normalise(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::ParentDir => {
                if !out.pop() {
                    out.push("..");
                }
            }
            Component::CurDir => {}
            c => out.push(c.as_os_str()),
        }
    }
    out
}

fn canonical(p: &Path) -> PathBuf {
    std::fs::canonicalize(p).unwrap_or_else(|_| normalise(p))
}

impl Adapter {
    pub fn new() -> Adapter {
        Adapter {
            out: Vec::new(),
            later: Vec::new(),
            seq: 0,
            prog: None,
            engine: Engine::new(),
            host: Vec::new(),
            next_host: HOST_IDS,
            host_gen: 0,
            installed: None,
            exc_halt: true,
            exc_reset: true,
            state: State::Idle,
            stop_on_entry: false,
            no_debug: false,
            started: false,
            halt_seen: None,
            stepping: None,
            fast: false,
            finished: false,
            lines_from_1: true,
            cols_from_1: true,
            early: Vec::new(),
            handles: Vec::new(),
            files: Vec::new(),
            data_ids: Vec::new(),
            cwd: None,
            last_stop: None,
        }
    }

    pub fn running(&self) -> bool {
        self.state == State::Running
    }

    pub fn realtime(&self) -> bool {
        !self.fast
    }

    /// `disconnect` was handled: the host stops serving.
    pub fn finished(&self) -> bool {
        self.finished
    }

    pub fn take_output(&mut self) -> Vec<Value> {
        std::mem::take(&mut self.out)
    }

    /// The end of the session (disconnect or the end of the input).
    pub fn shutdown(&mut self) {
        self.state = State::Idle;
        self.prog = None;
    }

    pub(super) fn machine(&self) -> Option<&Machine> {
        self.prog.as_ref().map(|p| &*p.machine)
    }

    pub(super) fn info(&self) -> Option<&DebugInfo> {
        self.engine.debug_info().map(|d| &**d)
    }

    // ------------------------------------------------------------ wire

    fn next_seq(&mut self) -> i64 {
        self.seq += 1;
        self.seq
    }

    /// Queue an event (after the response being made, if any).
    pub(super) fn event(&mut self, name: &str, body: Value) {
        let seq = self.next_seq();
        self.later.push(json!({"seq": seq, "type": "event", "event": name, "body": body}));
    }

    pub(super) fn output(&mut self, category: &str, text: &str) {
        let mut t = text.to_string();
        if !t.ends_with('\n') {
            t.push('\n');
        }
        self.event("output", json!({"category": category, "output": t}));
    }

    /// Handle one message from the client.
    pub fn handle(&mut self, msg: &Value) {
        if msg.get("type").and_then(Value::as_str) != Some("request") {
            return;
        }
        let req_seq = msg.get("seq").and_then(Value::as_i64).unwrap_or(0);
        let cmd = msg.get("command").and_then(Value::as_str).unwrap_or("").to_string();
        let null = Value::Null;
        let args = msg.get("arguments").unwrap_or(&null);
        let r = self.dispatch(&cmd, args);
        let seq = self.next_seq();
        let resp = match r {
            Ok(body) => {
                json!({"seq": seq, "type": "response", "request_seq": req_seq, "success": true, "command": cmd, "body": body})
            }
            Err(e) => json!({"seq": seq, "type": "response", "request_seq": req_seq, "success": false, "command": cmd,
                "message": e, "body": {"error": {"id": 1, "format": e, "showUser": cmd == "launch"}}}),
        };
        // Events made while handling go after the response (`initialized`
        // after `launch`, `stopped` after `next`), but their sequence
        // numbers came first: renumber in the order sent.
        let mut queue = vec![resp];
        queue.append(&mut self.later);
        for mut m in queue {
            m["seq"] = json!(self.next_seq());
            self.out.push(m);
        }
    }

    fn flush_later(&mut self) {
        let later = std::mem::take(&mut self.later);
        for mut m in later {
            m["seq"] = json!(self.next_seq());
            self.out.push(m);
        }
    }

    fn dispatch(&mut self, cmd: &str, a: &Value) -> Result<Value, String> {
        match cmd {
            "initialize" => Ok(self.initialize(a)),
            "launch" => self.launch(a),
            "attach" => Err("attach is not supported: use launch (the adapter runs its own machine)".into()),
            "setBreakpoints" => self.set_breakpoints(a),
            "breakpointLocations" => self.breakpoint_locations(a),
            "setFunctionBreakpoints" => self.set_function_breakpoints(a),
            "setInstructionBreakpoints" => self.set_instruction_breakpoints(a),
            "setExceptionBreakpoints" => self.set_exception_breakpoints(a),
            "dataBreakpointInfo" => self.data_breakpoint_info(a),
            "setDataBreakpoints" => self.set_data_breakpoints(a),
            "configurationDone" => self.configuration_done(),
            "threads" => Ok(json!({"threads": [{"id": 1, "name": "Z80"}]})),
            "continue" => self.resume(),
            "pause" => self.pause(),
            "next" => self.step(a, StepKind::Over),
            "stepIn" => self.step(a, StepKind::Into),
            "stepOut" => self.step(a, StepKind::Out),
            "stackTrace" => self.stack_trace(a),
            "scopes" => self.scopes(a),
            "variables" => self.variables(a),
            "setVariable" => self.set_variable(a),
            "evaluate" => self.evaluate(a),
            "readMemory" => self.read_memory(a),
            "writeMemory" => self.write_memory(a),
            "disassemble" => self.disassemble(a),
            "loadedSources" => {
                Ok(json!({"sources": self.files.iter().map(|(r, p)| source_json(r, p)).collect::<Vec<_>>()}))
            }
            "source" => self.source(a),
            "terminate" => {
                self.terminate();
                Ok(json!({}))
            }
            "disconnect" => {
                if self.state != State::Idle {
                    self.terminate();
                }
                self.finished = true;
                Ok(json!({}))
            }
            _ => Err(format!("{cmd} is not supported by ferrite --dap")),
        }
    }

    fn initialize(&mut self, a: &Value) -> Value {
        self.lines_from_1 = a.get("linesStartAt1").and_then(Value::as_bool).unwrap_or(true);
        self.cols_from_1 = a.get("columnsStartAt1").and_then(Value::as_bool).unwrap_or(true);
        json!({
            "supportsConfigurationDoneRequest": true,
            "supportsFunctionBreakpoints": true,
            "supportsConditionalBreakpoints": true,
            "supportsHitConditionalBreakpoints": false,
            "supportsEvaluateForHovers": true,
            "supportsSetVariable": true,
            "supportsStepBack": false,
            "supportsRestartFrame": false,
            "supportsGotoTargetsRequest": false,
            "supportsStepInTargetsRequest": false,
            "supportsCompletionsRequest": false,
            "supportsLoadedSourcesRequest": true,
            "supportsTerminateRequest": true,
            "supportsDataBreakpoints": true,
            "supportsReadMemoryRequest": true,
            "supportsWriteMemoryRequest": true,
            "supportsDisassembleRequest": true,
            "supportsSteppingGranularity": true,
            "supportsInstructionBreakpoints": true,
            "supportsBreakpointLocationsRequest": true,
            "supportsValueFormattingOptions": false,
            "supportsExceptionInfoRequest": false,
            "supportTerminateDebuggee": true,
            "exceptionBreakpointFilters": [
                {"filter": "halt", "label": "DI, HALT", "description": "Stop when the program halts with interrupts off (it can never go on)", "default": true},
                {"filter": "reset", "label": "Reset (jump to 0)", "description": "Stop when the program jumps to address 0 (a crash or a reset)", "default": true}
            ]
        })
    }

    // ------------------------------------------------------------ paths

    /// A line number from the client to ours (1-based).
    fn line_in(&self, l: i64) -> u32 {
        (if self.lines_from_1 { l } else { l + 1 }).max(1) as u32
    }

    pub(super) fn line_out(&self, l: u32) -> i64 {
        if self.lines_from_1 { l as i64 } else { l as i64 - 1 }
    }

    fn col_out(&self, c: u32) -> i64 {
        let c = c.max(1) as i64;
        if self.cols_from_1 { c } else { c - 1 }
    }

    /// The debug info's path of a client path (absolute, or relative to
    /// the project).
    fn rel_path(&self, client: &str) -> Option<String> {
        let p = Path::new(client);
        let abs = if p.is_relative() {
            match &self.prog {
                Some(pr) => pr.root.join(p),
                None => p.to_path_buf(),
            }
        } else {
            p.to_path_buf()
        };
        let c = canonical(&abs);
        if let Some((r, _)) = self.files.iter().find(|(_, f)| *f == c) {
            return Some(r.clone());
        }
        // Not in the build: as given, relative to the root if inside it.
        let root = self.prog.as_ref().map(|p| canonical(&p.root))?;
        c.strip_prefix(&root).ok().map(|r| r.to_string_lossy().replace('\\', "/"))
    }

    pub(super) fn abs_path(&self, rel: &str) -> PathBuf {
        if let Some((_, p)) = self.files.iter().find(|(r, _)| r == rel) {
            return p.clone();
        }
        match &self.prog {
            Some(p) => canonical(&p.root.join(rel)),
            None => PathBuf::from(rel),
        }
    }

    pub(super) fn source_of(&self, rel: &str) -> Value {
        source_json(rel, &self.abs_path(rel))
    }

    // ------------------------------------------------------------ launch

    fn launch(&mut self, a: &Value) -> Result<Value, String> {
        if self.prog.is_some() {
            return Err("already launched".into());
        }
        self.cwd = a.get("cwd").and_then(Value::as_str).map(PathBuf::from);
        let la = LaunchArgs::parse(a, self.cwd.as_deref())?;
        self.no_debug = a.get("noDebug").and_then(Value::as_bool).unwrap_or(false);
        self.fast = la.fast;
        self.stop_on_entry = la.stop_on_entry;
        let prog = match launch::load(&la) {
            Ok(p) => p,
            Err(f) => {
                for (file, line, col, msg) in &f.errors {
                    let path = la.program.join(file);
                    self.output("stderr", &format!("{}:{line}:{col}: {msg}", path.display()));
                }
                self.output("stderr", &f.message);
                return Err(f.message);
            }
        };
        for n in &prog.notes {
            self.output("console", n);
        }
        self.event("process", json!({"name": prog.name, "isLocalProcess": true, "startMethod": "launch"}));
        if la.window {
            self.output(
                "console",
                "a window is not available from the adapter yet: the machine runs headless (open the project in the studio to see it)",
            );
        }
        self.files = match prog.info.as_deref() {
            Some(d) => d.files.iter().map(|f| (f.path.clone(), canonical(&prog.root.join(&f.path)))).collect(),
            None => Vec::new(),
        };
        self.engine.set_debug_info(prog.info.clone());
        self.prog = Some(prog);
        let at = self.run_to_start();
        self.output("console", &at);
        // Armed once the program is at a start of its own (a tape with no
        // entry and no debug info may still be in the ROM's loader, which
        // can jump to 0 itself).
        self.started = self.prog.as_ref().is_some_and(|p| p.entry.is_some() || p.info.is_some());
        self.state = State::Stopped;
        // Breakpoints that came before the build.
        let early = std::mem::take(&mut self.early);
        for (path, bps) in early {
            if let Ok(v) = self.set_breakpoints(&json!({"source": {"path": path}, "breakpoints": bps})) {
                for b in v["breakpoints"].as_array().cloned().unwrap_or_default() {
                    self.event("breakpoint", json!({"reason": "changed", "breakpoint": b}));
                }
            }
        }
        for (rel, path) in self.files.clone() {
            self.event("loadedSource", json!({"reason": "new", "source": source_json(&rel, &path)}));
        }
        self.event("initialized", json!({}));
        Ok(json!({}))
    }

    /// Run the loaded program to its start: the entry point (a project's,
    /// `entry`), then on to the first statement of user code (C's and
    /// BASIC's `main`); a snapshot is already there. Returns where.
    fn run_to_start(&mut self) -> String {
        let Some(p) = self.prog.as_mut() else { return String::new() };
        let m = &mut p.machine;
        let mut said = String::new();
        if let Some(entry) = p.entry
            && m.cpu().pc != entry
        {
            m.set_breakpoints(&[entry]);
            let ok = (0..START_FRAMES).any(|_| m.run_frame().breakpoint && m.cpu().pc == entry);
            m.set_breakpoints(&[]);
            if !ok {
                return format!("the program did not reach its entry point ${entry:04X} in {} s", START_FRAMES / 50);
            }
            said = format!("started at ${entry:04X}");
        }
        if let Some(info) = p.info.clone() {
            let pc = m.cpu().pc;
            if !is_user_statement(&info, pc) && self.engine.begin_step(m, StepKind::Into).is_ok() {
                let mut reached = false;
                'f: for _ in 0..START_FRAMES {
                    loop {
                        if !m.run_frame().breakpoint {
                            break;
                        }
                        match self.engine.on_stop(m) {
                            Verdict::Resume => continue,
                            Verdict::Stop(_) => {
                                reached = true;
                                break 'f;
                            }
                        }
                    }
                }
                if !reached {
                    self.engine.cancel_step(m);
                }
            }
            if let Some(l) = self.engine.location(m.cpu().pc) {
                said = format!("at {l}");
            }
        }
        if said.is_empty() { format!("at ${:04X}", m.cpu().pc) } else { said }
    }

    fn configuration_done(&mut self) -> Result<Value, String> {
        if self.prog.is_none() {
            return Ok(json!({}));
        }
        if self.stop_on_entry {
            let pc = self.machine().map_or(0, |m| m.cpu().pc);
            let at = self.engine.location(pc).map(|l| l.to_string()).unwrap_or_else(|| format!("${pc:04X}"));
            self.report_stop(StopInfo::new("entry", format!("Started: {at}")));
        } else {
            self.state = State::Running;
        }
        Ok(json!({}))
    }

    fn terminate(&mut self) {
        if self.state == State::Idle && self.prog.is_none() {
            return;
        }
        self.state = State::Idle;
        self.event("exited", json!({"exitCode": 0}));
        self.event("terminated", json!({}));
        self.prog = None;
    }

    // ------------------------------------------------------------ breakpoints

    fn set_breakpoints(&mut self, a: &Value) -> Result<Value, String> {
        let src = a.get("source").cloned().unwrap_or(Value::Null);
        let path = src.get("path").and_then(Value::as_str).unwrap_or("").to_string();
        let wanted: Vec<Value> = match a.get("breakpoints").and_then(Value::as_array) {
            Some(v) => v.clone(),
            None => a
                .get("lines")
                .and_then(Value::as_array)
                .map(|l| l.iter().map(|x| json!({"line": x})).collect())
                .unwrap_or_default(),
        };
        if self.prog.is_none() {
            // Before launch: kept, and resolved when the program is built.
            self.early.retain(|(p, _)| *p != path);
            self.early.push((path, wanted.clone()));
            let out: Vec<Value> = wanted
                .iter()
                .map(|b| json!({"verified": false, "line": b.get("line"), "message": "not launched yet: resolved when the program is built"}))
                .collect();
            return Ok(json!({"breakpoints": out}));
        }
        let rel = self.rel_path(&path);
        // Replace this file's breakpoints.
        if let Some(r) = &rel {
            let ids: Vec<u32> = self.engine.breakpoints().iter().filter(|b| &b.file == r).map(|b| b.id).collect();
            for id in ids {
                self.engine.remove(id);
            }
        }
        let mut out = Vec::new();
        for b in &wanted {
            let line = self.line_in(b.get("line").and_then(Value::as_i64).unwrap_or(1));
            let cond = b.get("condition").and_then(Value::as_str).filter(|c| !c.trim().is_empty());
            let Some(r) = &rel else {
                out.push(json!({"verified": false, "line": b.get("line"), "message": format!("{path} is not part of the program's debug info")}));
                continue;
            };
            match self.engine.add_breakpoint(r, line, cond) {
                Ok(id) => {
                    let bp = self.engine.breakpoints().iter().find(|x| x.id == id).cloned();
                    let Some(bp) = bp else { continue };
                    let mut v = json!({"id": id, "verified": true, "line": self.line_out(bp.line), "source": self.source_of(r)});
                    let mut notes = Vec::new();
                    if bp.line != line {
                        notes.push(format!("line {line} has no code: moved to line {}", bp.line));
                    }
                    if let Some(zxdb::Site { test: Test::Host(_, why), .. }) = bp.sites.first() {
                        notes.push(format!("condition tested by the debugger: {why}"));
                    }
                    if let Some(s) = bp.sites.first() {
                        v["instructionReference"] = json!(mem_ref(s.addr));
                    }
                    if !notes.is_empty() {
                        v["message"] = json!(notes.join("; "));
                    }
                    out.push(v);
                }
                Err(e) => {
                    out.push(json!({"verified": false, "line": b.get("line"), "message": e, "source": src.clone()}))
                }
            }
        }
        Ok(json!({"breakpoints": out}))
    }

    fn breakpoint_locations(&mut self, a: &Value) -> Result<Value, String> {
        let path = a.pointer("/source/path").and_then(Value::as_str).unwrap_or("");
        let line = self.line_in(a.get("line").and_then(Value::as_i64).unwrap_or(1));
        let end = a.get("endLine").and_then(Value::as_i64).map(|l| self.line_in(l)).unwrap_or(line);
        let (Some(rel), Some(d)) = (self.rel_path(path), self.info()) else { return Ok(json!({"breakpoints": []})) };
        let lines: Vec<u32> =
            (line..=end.max(line).min(line + 10_000)).filter(|l| !d.breakpoints(&rel, *l).is_empty()).collect();
        Ok(json!({"breakpoints": lines.iter().map(|l| json!({"line": self.line_out(*l)})).collect::<Vec<_>>()}))
    }

    /// How a condition is tested at `addr`: the emulator's language first
    /// for instruction breakpoints (`A == 3 && (HL) > 2`), else the source
    /// language there, lowered to the emulator's where it can be.
    fn test_for(&self, addr: u16, cond: Option<&str>, emulator_first: bool) -> Result<Test, String> {
        let Some(text) = cond.map(str::trim).filter(|c| !c.is_empty()) else { return Ok(Test::Always) };
        if emulator_first && Condition::parse(text).is_ok() {
            return Ok(Test::Machine(text.to_string()));
        }
        match self.info() {
            Some(d) => {
                let c = expr::compile(d, text, zxdb::syntax_at(d, addr), Addr::flat(addr))?;
                Ok(match c.lower() {
                    Lowered::Machine(s) => Test::Machine(s),
                    Lowered::Host(why) => Test::Host(c, why),
                })
            }
            None => Condition::parse(text).map(|_| Test::Machine(text.to_string())),
        }
    }

    fn replace_host(&mut self, kind: HostKind, list: Vec<HostBp>) {
        self.host.retain(|h| h.kind != kind);
        self.host.extend(list);
        self.host_gen += 1;
    }

    fn new_host_id(&mut self) -> i64 {
        self.next_host += 1;
        self.next_host
    }

    /// A function's (or an asm label's) stopping address: past a C or
    /// BASIC function's prologue, where its parameters are in their homes.
    fn function_addr(&self, name: &str) -> Option<(u16, Option<(String, u32)>)> {
        if let Some(d) = self.info()
            && let Some(f) = d
                .function(name)
                .or_else(|| d.functions.iter().find(|f| f.symbol == name || f.name.eq_ignore_ascii_case(name)))
        {
            let addr = f.prologue_end.unwrap_or(f.entry).addr;
            let at = self.engine.location(addr).map(|l| (l.file, l.line));
            return Some((addr, at));
        }
        let p = self.prog.as_ref()?;
        let (_, a) = p
            .symbols
            .iter()
            .find(|(n, _)| n == name)
            .or_else(|| p.symbols.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)))?;
        Some((*a, self.engine.location(*a).map(|l| (l.file, l.line))))
    }

    fn set_function_breakpoints(&mut self, a: &Value) -> Result<Value, String> {
        let mut list = Vec::new();
        let mut out = Vec::new();
        for b in a.get("breakpoints").and_then(Value::as_array).cloned().unwrap_or_default() {
            let name = b.get("name").and_then(Value::as_str).unwrap_or("").trim().to_string();
            let cond = b.get("condition").and_then(Value::as_str);
            let Some((addr, at)) = self.function_addr(&name) else {
                out.push(json!({"verified": false, "message": format!("no function or label named {name}")}));
                continue;
            };
            match self.test_for(addr, cond, false) {
                Ok(test) => {
                    let id = self.new_host_id();
                    let mut v = json!({"id": id, "verified": true, "instructionReference": mem_ref(addr)});
                    if let Some((f, l)) = at {
                        v["source"] = self.source_of(&f);
                        v["line"] = json!(self.line_out(l));
                    }
                    out.push(v);
                    list.push(HostBp { id, kind: HostKind::Function, addr, test });
                }
                Err(e) => out.push(json!({"verified": false, "message": format!("condition: {e}")})),
            }
        }
        self.replace_host(HostKind::Function, list);
        Ok(json!({"breakpoints": out}))
    }

    fn set_instruction_breakpoints(&mut self, a: &Value) -> Result<Value, String> {
        let mut list = Vec::new();
        let mut out = Vec::new();
        for b in a.get("breakpoints").and_then(Value::as_array).cloned().unwrap_or_default() {
            let r = b.get("instructionReference").and_then(Value::as_str).unwrap_or("");
            let Some(base) =
                parse_address(r).or_else(|| self.prog.as_ref()?.symbols.iter().find(|(n, _)| n == r).map(|(_, a)| *a))
            else {
                out.push(json!({"verified": false, "message": format!("{r}: not an address")}));
                continue;
            };
            let addr = (base as i64 + b.get("offset").and_then(Value::as_i64).unwrap_or(0)).rem_euclid(0x10000) as u16;
            match self.test_for(addr, b.get("condition").and_then(Value::as_str), true) {
                Ok(test) => {
                    let id = self.new_host_id();
                    let mut v = json!({"id": id, "verified": true, "instructionReference": mem_ref(addr)});
                    if let Some(l) = self.engine.location(addr) {
                        v["source"] = self.source_of(&l.file);
                        v["line"] = json!(self.line_out(l.line));
                    }
                    out.push(v);
                    list.push(HostBp { id, kind: HostKind::Instruction, addr, test });
                }
                Err(e) => out.push(json!({"verified": false, "message": format!("condition: {e}")})),
            }
        }
        self.replace_host(HostKind::Instruction, list);
        Ok(json!({"breakpoints": out}))
    }

    fn set_exception_breakpoints(&mut self, a: &Value) -> Result<Value, String> {
        let filters: Vec<String> = a
            .get("filters")
            .and_then(Value::as_array)
            .map(|v| v.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
            .unwrap_or_default();
        self.exc_halt = filters.iter().any(|f| f == "halt");
        self.exc_reset = filters.iter().any(|f| f == "reset");
        Ok(json!({}))
    }

    fn data_breakpoint_info(&mut self, a: &Value) -> Result<Value, String> {
        let name = a.get("name").and_then(Value::as_str).unwrap_or("").to_string();
        let expr = match a.get("variablesReference").and_then(Value::as_i64) {
            Some(r) if r > 0 => self.evaluate_name(r, &name),
            _ => Some(name.clone()),
        };
        let frame = a.get("frameId").and_then(Value::as_i64).map_or(0, |f| (f - 1).max(0) as usize);
        let Some(expr) = expr else {
            return Ok(json!({"dataId": null, "description": format!("{name} cannot be watched")}));
        };
        match self.address_of(&expr, frame) {
            Ok((addr, len, ty)) => Ok(json!({
                "dataId": expr,
                "description": format!("{expr} ({ty}, {len} byte{} at ${addr:04X})", if len == 1 { "" } else { "s" }),
                "accessTypes": ["write", "read", "readWrite"],
                "canPersist": false
            })),
            Err(e) => Ok(json!({"dataId": null, "description": e})),
        }
    }

    fn set_data_breakpoints(&mut self, a: &Value) -> Result<Value, String> {
        for id in std::mem::take(&mut self.data_ids) {
            self.engine.remove(id);
        }
        let mut out = Vec::new();
        for b in a.get("breakpoints").and_then(Value::as_array).cloned().unwrap_or_default() {
            let expr = b.get("dataId").and_then(Value::as_str).unwrap_or("").to_string();
            let access = match b.get("accessType").and_then(Value::as_str).unwrap_or("write") {
                "read" => Access::Read,
                "readWrite" => Access::ReadWrite,
                _ => Access::Write,
            };
            let Some(p) = self.prog.as_ref() else {
                out.push(json!({"verified": false, "message": "not launched"}));
                continue;
            };
            match self.engine.add_data_breakpoint(&expr, access, &p.machine) {
                Ok(id) => {
                    self.data_ids.push(id);
                    let d = self.engine.data_breakpoints().iter().find(|x| x.id == id).cloned();
                    let msg = d
                        .map(|d| format!("{} ({}, {} bytes at ${:04X})", d.expr, d.type_name, d.len, d.addr))
                        .unwrap_or_default();
                    out.push(json!({"id": id, "verified": true, "message": msg}));
                }
                Err(e) => out.push(json!({"verified": false, "message": e})),
            }
        }
        Ok(json!({"breakpoints": out}))
    }

    // ------------------------------------------------------------ running

    /// The machine's breakpoints and watchpoints: the engine's merged with
    /// the adapter's (and address 0 for the reset filter).
    fn install(&mut self) {
        let key = (self.engine.generation, self.host_gen, self.exc_reset && self.started, self.no_debug);
        if self.installed == Some(key) {
            return;
        }
        let Some(p) = self.prog.as_mut() else { return };
        let m = &mut p.machine;
        let mut own: Vec<(u16, Option<String>)> = self
            .host
            .iter()
            .map(|h| {
                (
                    h.addr,
                    match &h.test {
                        Test::Machine(t) => Some(t.clone()),
                        _ => None,
                    },
                )
            })
            .collect();
        if key.2 {
            own.push((0, None));
        }
        let merged =
            if self.no_debug { Vec::new() } else { zxdb::merge_breakpoints(&self.engine.machine_breakpoints(), &own) };
        let pcs: Vec<u16> = merged.iter().map(|(a, _)| *a).collect();
        m.clear_breakpoint_conditions();
        m.set_breakpoints(&pcs);
        for (a, c) in &merged {
            if let Err(e) = m.set_breakpoint_condition(*a, c.as_deref()) {
                log::warn!("breakpoint condition at ${a:04X}: {e}");
            }
        }
        let watches = if self.no_debug { Vec::new() } else { self.engine.machine_watchpoints() };
        m.set_watchpoints(&watches);
        self.installed = Some(key);
    }

    /// One of the adapter's breakpoints at `pc` whose condition holds.
    fn host_hit(&self, m: &Machine, pc: u16) -> Option<StopInfo> {
        let r = regs(m);
        let mem = |a: u16| m.peek(a);
        for h in self.host.iter().filter(|h| h.addr == pc) {
            let holds = match &h.test {
                Test::Always => true,
                Test::Machine(t) => Condition::parse(t)
                    .map(|c| c.value(m.cpu(), &mem, m.frame_tstate(), m.frame_count()) != 0)
                    .unwrap_or(true),
                Test::Host(c, _) => c.eval(&r, &mem).unwrap_or(true),
            };
            if holds {
                let (reason, what) = match h.kind {
                    HostKind::Function => ("function breakpoint", "Function breakpoint"),
                    HostKind::Instruction => ("instruction breakpoint", "Instruction breakpoint"),
                };
                let mut s = StopInfo::new(reason, format!("{what} at ${pc:04X}"));
                s.hit = vec![h.id];
                return Some(s);
            }
        }
        if pc == 0 && self.exc_reset && self.started {
            let mut s = StopInfo::new("exception", "Reset: the program jumped to address 0");
            s.text = Some("Jump to 0 (a reset or a crash)".into());
            return Some(s);
        }
        None
    }

    /// An early stop of `run_frame`: a stop to report, or `None` to run on.
    fn classify(&mut self) -> Option<StopInfo> {
        let p = self.prog.as_mut()?;
        let m = &mut p.machine;
        let reason = m.stop_reason();
        match self.engine.on_stop(m) {
            Verdict::Resume => match reason {
                Some(StopReason::Breakpoint { pc }) => self.host_hit(&self.prog.as_ref()?.machine, pc),
                _ => None,
            },
            Verdict::Stop(s) => {
                let at = s.at.as_ref().map(|l| format!(" at {l}")).unwrap_or_else(|| format!(" at ${:04X}", s.pc));
                match s.kind {
                    StopKind::Breakpoint { id } => {
                        let mut i = StopInfo::new("breakpoint", format!("Breakpoint{at}"));
                        i.hit = vec![id as i64];
                        Some(i)
                    }
                    StopKind::Data { id, addr, write, old, new, .. } => {
                        let what = self
                            .engine
                            .data_breakpoints()
                            .iter()
                            .find(|d| d.id == id)
                            .map(|d| d.expr.clone())
                            .unwrap_or_default();
                        let hex = |b: &[u8]| b.iter().map(|x| format!("{x:02X}")).collect::<Vec<_>>().join(" ");
                        let mut i = StopInfo::new(
                            "data breakpoint",
                            format!(
                                "{what} {} at ${addr:04X}{at}{}",
                                if write { "written" } else { "read" },
                                if write { format!(": {} -> {}", hex(&old), hex(&new)) } else { String::new() }
                            ),
                        );
                        i.hit = vec![id as i64];
                        Some(i)
                    }
                    StopKind::Step => Some(StopInfo::new("step", format!("{}{at}", self.stepping.unwrap_or("Step")))),
                    StopKind::Other(StopReason::Step { pc }) => {
                        Some(StopInfo::new("step", format!("{} at ${pc:04X}", self.stepping.unwrap_or("Step"))))
                    }
                    StopKind::Other(StopReason::Breakpoint { pc }) => self.host_hit(&self.prog.as_ref()?.machine, pc),
                    StopKind::Other(StopReason::Watch { address, pc, .. }) => Some(StopInfo::new(
                        "data breakpoint",
                        format!("Watchpoint ${address:04X} by the instruction at ${pc:04X}"),
                    )),
                }
            }
        }
    }

    pub(super) fn report_stop(&mut self, s: StopInfo) {
        self.state = State::Stopped;
        self.stepping = None;
        self.handles.clear();
        let mut body = json!({
            "reason": s.reason,
            "description": s.description,
            "threadId": 1,
            "allThreadsStopped": true,
        });
        if let Some(t) = &s.text {
            body["text"] = json!(t);
        }
        if !s.hit.is_empty() {
            body["hitBreakpointIds"] = json!(s.hit);
        }
        self.last_stop = Some(s);
        self.event("stopped", body);
    }

    /// Run one frame (or up to the next stop). Reports a stop.
    fn frame(&mut self) {
        if self.state != State::Running || self.prog.is_none() {
            return;
        }
        self.install();
        loop {
            let st = self.prog.as_mut().map(|p| p.machine.run_frame());
            let Some(st) = st else { return };
            if !st.breakpoint {
                break;
            }
            if let Some(s) = self.classify() {
                self.report_stop(s);
                self.flush_later();
                return;
            }
        }
        // The end of a frame: DI, HALT.
        let Some(m) = self.machine() else { return };
        let c = m.cpu();
        if c.halted && !c.iff1 {
            if self.exc_halt && self.halt_seen != Some(c.pc) {
                let pc = c.pc.wrapping_sub(1);
                self.halt_seen = Some(c.pc);
                let at = self.engine.location(pc).map(|l| format!(" ({l})")).unwrap_or_default();
                let mut s = StopInfo::new(
                    "exception",
                    format!("DI, HALT at ${pc:04X}{at}: the program stopped with interrupts off"),
                );
                s.text = Some("DI, HALT".into());
                if let Some(p) = self.prog.as_mut() {
                    self.engine.cancel_step(&mut p.machine);
                }
                self.report_stop(s);
                self.flush_later();
            }
        } else {
            self.halt_seen = None;
        }
    }

    /// Run `n` frames (stopping early at a stop).
    pub fn run_frames(&mut self, n: u32) {
        for _ in 0..n {
            if !self.running() {
                return;
            }
            self.frame();
        }
    }

    /// Run frames for about `d` of host time.
    pub fn run_for(&mut self, d: Duration) {
        let t0 = Instant::now();
        while self.running() && t0.elapsed() < d {
            self.frame();
        }
    }

    fn need_stopped(&self) -> Result<(), String> {
        match self.state {
            State::Stopped => Ok(()),
            State::Running => Err("the program is running: pause it first".into()),
            State::Idle => Err("no program: launch one first".into()),
        }
    }

    fn resume(&mut self) -> Result<Value, String> {
        if self.prog.is_none() {
            return Err("no program".into());
        }
        self.handles.clear();
        self.state = State::Running;
        Ok(json!({"allThreadsContinued": true}))
    }

    fn pause(&mut self) -> Result<Value, String> {
        if self.state == State::Running {
            if let Some(p) = self.prog.as_mut() {
                self.engine.cancel_step(&mut p.machine);
                p.machine.cancel_step();
            }
            let pc = self.machine().map_or(0, |m| m.cpu().pc);
            let at = self.engine.location(pc).map(|l| l.to_string()).unwrap_or_else(|| format!("${pc:04X}"));
            self.report_stop(StopInfo::new("pause", format!("Paused at {at}")));
        }
        Ok(json!({}))
    }

    fn step(&mut self, a: &Value, kind: StepKind) -> Result<Value, String> {
        self.need_stopped()?;
        // Hand-written asm steps by instruction (a line is an instruction,
        // and its routines move SP, so "this frame" by SP means nothing);
        // over a CALL or RST runs the routine; out returns by the stack.
        let pc = self.machine().map_or(0, |m| m.cpu().pc);
        let asm = self.info().is_some_and(|d| {
            d.line_at(Addr::flat(pc))
                .and_then(|r| d.files.get(r.file as usize))
                .is_some_and(|f| f.lang == zxc_debug::Lang::Asm)
        });
        let instruction = a.get("granularity").and_then(Value::as_str) == Some("instruction")
            || self.info().is_none()
            || (asm && kind != StepKind::Out);
        let name = match kind {
            StepKind::Into => "Step into",
            StepKind::Over => "Step over",
            StepKind::Out => "Step out",
        };
        self.install();
        let p = self.prog.as_mut().ok_or("no program")?;
        let m = &mut p.machine;
        if !instruction {
            match self.engine.begin_step(m, kind) {
                Ok(()) => {
                    self.stepping = Some(name);
                    self.handles.clear();
                    self.state = State::Running;
                    return Ok(json!({}));
                }
                // The outermost frame, or no lines to go to: by instruction.
                Err(e) => self.output("console", &format!("{name}: {e}; stepping by instruction")),
            }
        }
        let p = self.prog.as_mut().ok_or("no program")?;
        let m = &mut p.machine;
        self.stepping = Some(name);
        self.handles.clear();
        match kind {
            StepKind::Into => {
                m.step_instruction();
                let pc = m.cpu().pc;
                self.report_stop(StopInfo::new("step", format!("{name} at ${pc:04X}")));
            }
            StepKind::Over => {
                if m.step_over() {
                    self.state = State::Running;
                } else {
                    let pc = m.cpu().pc;
                    self.report_stop(StopInfo::new("step", format!("{name} at ${pc:04X}")));
                }
            }
            StepKind::Out => {
                m.step_out();
                self.state = State::Running;
            }
        }
        Ok(json!({}))
    }

    // ------------------------------------------------------------ inspection

    fn stack_trace(&mut self, a: &Value) -> Result<Value, String> {
        self.need_stopped()?;
        let m = self.machine().ok_or("no program")?;
        let r = regs(m);
        let mem = |x: u16| m.peek(x);
        let mut frames = self.engine.stack(&r, &mem);
        if let Some(d) = self.info() {
            extend_asm_stack(d, m, &mut frames);
        }
        let bank = if !m.model().is_48k_class() && r.pc >= 0xC000 { bank_of(m) } else { None };
        let start = a.get("startFrame").and_then(Value::as_u64).unwrap_or(0) as usize;
        let levels = a.get("levels").and_then(Value::as_u64).filter(|l| *l > 0).unwrap_or(1000) as usize;
        let mut out = Vec::new();
        // Halted: the PC is past the HALT; show the HALT's line.
        if m.cpu().halted
            && m.peek(r.pc.wrapping_sub(1)) == 0x76
            && let Some(f) = frames.first_mut()
            && let Some(l) = self.engine.location(r.pc.wrapping_sub(1))
        {
            f.file = Some(l.file);
            f.line = l.line;
        }
        for f in frames.iter().skip(start).take(levels) {
            let mut name = f.function.clone().unwrap_or_else(|| format!("${:04X}", f.pc));
            if f.index == 0
                && let Some(b) = bank
            {
                name += &format!(" [bank {b}]");
            }
            if f.inline {
                name += " [inlined]";
            }
            let mut v = json!({
                "id": f.index + 1,
                "name": name,
                "line": 0,
                "column": 0,
                "instructionPointerReference": mem_ref(f.pc),
            });
            if let Some(file) = &f.file
                && f.line > 0
            {
                v["source"] = self.source_of(file);
                v["line"] = json!(self.line_out(f.line));
                v["column"] = json!(self.col_out(1));
            } else {
                v["presentationHint"] = json!("subtle");
            }
            out.push(v);
        }
        Ok(json!({"stackFrames": out, "totalFrames": frames.len()}))
    }

    fn source(&mut self, a: &Value) -> Result<Value, String> {
        let path = a.pointer("/source/path").and_then(Value::as_str).ok_or("source: no path")?;
        let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
        Ok(json!({"content": text}))
    }

    fn read_memory(&mut self, a: &Value) -> Result<Value, String> {
        let m = self.machine().ok_or("no program")?;
        let base = a
            .get("memoryReference")
            .and_then(Value::as_str)
            .and_then(|r| self.address_ref(r))
            .ok_or("memoryReference: not an address")?;
        let start = base as i64 + a.get("offset").and_then(Value::as_i64).unwrap_or(0);
        let count = a.get("count").and_then(Value::as_i64).unwrap_or(0).max(0);
        let first = start.max(0);
        let last = (start + count).min(0x10000);
        let bytes: Vec<u8> = (first..last.max(first)).map(|x| m.peek(x as u16)).collect();
        let unreadable = count - bytes.len() as i64;
        let mut v = json!({"address": mem_ref(first.min(0xFFFF) as u16), "data": base64_encode(&bytes)});
        if unreadable > 0 {
            v["unreadableBytes"] = json!(unreadable);
        }
        Ok(v)
    }

    fn write_memory(&mut self, a: &Value) -> Result<Value, String> {
        let base = a
            .get("memoryReference")
            .and_then(Value::as_str)
            .and_then(|r| self.address_ref(r))
            .ok_or("memoryReference: not an address")?;
        let start = base as i64 + a.get("offset").and_then(Value::as_i64).unwrap_or(0);
        let data = base64_decode(a.get("data").and_then(Value::as_str).unwrap_or(""))?;
        let m = &mut self.prog.as_mut().ok_or("no program")?.machine;
        let mut n = 0;
        for (i, b) in data.iter().enumerate() {
            let at = start + i as i64;
            if (0..0x10000).contains(&at) {
                m.poke(at as u16, *b);
                n += 1;
            }
        }
        self.handles.clear();
        self.event("invalidated", json!({"areas": ["variables"]}));
        Ok(json!({"bytesWritten": n}))
    }

    /// A memory or instruction reference: an address or a symbol.
    pub(super) fn address_ref(&self, r: &str) -> Option<u16> {
        parse_address(r).or_else(|| self.prog.as_ref()?.symbols.iter().find(|(n, _)| n == r.trim()).map(|(_, a)| *a))
    }

    fn label_at(&self, a: u16) -> Option<String> {
        if let Some(d) = self.info()
            && let Some(f) = d.functions.iter().find(|f| f.entry.page == 0 && f.entry.addr == a)
        {
            return Some(f.name.clone());
        }
        let p = self.prog.as_ref()?;
        p.symbols.iter().filter(|(n, v)| *v == a && !n.contains('.')).map(|(n, _)| n.clone()).next()
    }

    fn disassemble(&mut self, a: &Value) -> Result<Value, String> {
        let m = self.machine().ok_or("no program")?;
        let base = a
            .get("memoryReference")
            .and_then(Value::as_str)
            .and_then(|r| self.address_ref(r))
            .ok_or("memoryReference: not an address")?;
        let base = (base as i64 + a.get("offset").and_then(Value::as_i64).unwrap_or(0)).clamp(0, 0xFFFF) as u16;
        let ioff = a.get("instructionOffset").and_then(Value::as_i64).unwrap_or(0);
        let count = a.get("instructionCount").and_then(Value::as_i64).unwrap_or(0).clamp(0, 4096) as usize;
        let symbols = a.get("resolveSymbols").and_then(Value::as_bool).unwrap_or(true);
        // Instruction starts from `start`, `n` of them.
        let decode = |start: u16, n: usize| -> Vec<(u16, u16)> {
            let mut v = Vec::with_capacity(n);
            let mut at = start as u32;
            while v.len() < n && at <= 0xFFFF {
                let (_, len) = m.disassemble(at as u16);
                v.push((at as u16, len.max(1)));
                at += len.max(1) as u32;
            }
            v
        };
        // Before the reference: the start that decodes onto it with the
        // most instructions before it (Z80 code has no fixed length).
        let mut list: Vec<Option<(u16, u16)>> = Vec::new();
        if ioff < 0 {
            let want = (-ioff) as usize;
            let mut best: Vec<(u16, u16)> = Vec::new();
            let lo = (base as i64 - want as i64 * 4).max(0) as u16;
            for s in lo..base {
                let v = decode(s, want * 4 + 1);
                if let Some(i) = v.iter().position(|(x, _)| *x == base) {
                    let before = v[..i].to_vec();
                    if before.len() > best.len() || (before.len() >= want && best.len() >= want) {
                        best = before;
                        if best.len() >= want {
                            break;
                        }
                    }
                }
            }
            let have = best.len().min(want);
            list.extend(std::iter::repeat_n(None, want - have));
            list.extend(best[best.len() - have..].iter().copied().map(Some));
        }
        let skip = ioff.max(0) as usize;
        let after = count.saturating_sub(list.len());
        let fwd = decode(base, skip + after);
        list.extend(fwd.into_iter().skip(skip).map(Some));
        list.truncate(count);
        let mut out = Vec::new();
        let mut last_file: Option<String> = None;
        for (i, e) in list.iter().enumerate() {
            match e {
                Some((addr, len)) => {
                    let (text, _) = m.disassemble(*addr);
                    let bytes: Vec<String> =
                        (0..*len).map(|k| format!("{:02X}", m.peek(addr.wrapping_add(k)))).collect();
                    let mut v =
                        json!({"address": mem_ref(*addr), "instructionBytes": bytes.join(" "), "instruction": text});
                    if symbols && let Some(l) = self.label_at(*addr) {
                        v["symbol"] = json!(l);
                    }
                    if let Some(l) = self.engine.location(*addr) {
                        if last_file.as_deref() != Some(&l.file) || i == 0 {
                            v["location"] = self.source_of(&l.file);
                        }
                        v["line"] = json!(self.line_out(l.line));
                        last_file = Some(l.file);
                    }
                    out.push(v);
                }
                None => out.push(json!({"address": mem_ref(base), "instruction": "??", "presentationHint": "invalid"})),
            }
        }
        while out.len() < count {
            out.push(json!({"address": "0xFFFF", "instruction": "??", "presentationHint": "invalid"}));
        }
        Ok(json!({"instructions": out}))
    }
}

/// Hand-written asm has no unwind table and asm-only builds no call
/// sites, so the engine's call stack stops at the first asm routine: go on
/// up the stack by the classic rule (a word that is the return address of
/// a CALL or RST at a source line), marked inexact, to `main` or the end
/// of the program's code.
fn extend_asm_stack(d: &DebugInfo, m: &Machine, frames: &mut Vec<zxdb::inspect::Frame>) {
    let word = |a: u16| u16::from_le_bytes([m.peek(a), m.peek(a.wrapping_add(1))]);
    let is_call = |ret: u16| {
        let op = m.peek(ret.wrapping_sub(3));
        let rst = m.peek(ret.wrapping_sub(1));
        op == 0xCD || (op & 0xC7) == 0xC4 || ((rst & 0xC7) == 0xC7 && rst != 0xFF)
    };
    for _ in 0..16 {
        let Some(last) = frames.last() else { return };
        if last.function.as_deref() == Some("main") || last.sp >= 0xFFF0 {
            return;
        }
        // Only where the engine gave up: asm without frame information.
        let here = d.function_at(Addr::flat(last.pc.wrapping_sub(if last.index == 0 { 0 } else { 1 })));
        if here.is_some_and(|f| !matches!(f.frame, zxc_debug::FrameKind::None)) {
            return;
        }
        let mut found = None;
        for k in 0..48u16 {
            let at = last.sp.wrapping_add(2 * k);
            let ret = word(at);
            if ret >= 0x4000
                && is_call(ret)
                && let Some(row) = d.line_at(Addr::flat(ret.wrapping_sub(1))).filter(|r| r.line != 0)
            {
                found = Some((at, ret, row.file, row.line));
                break;
            }
        }
        let Some((at, ret, file, line)) = found else { return };
        let index = frames.len();
        frames.push(zxdb::inspect::Frame {
            index,
            function: d.function_at(Addr::flat(ret.wrapping_sub(1))).map(|f| f.name.clone()),
            file: d.files.get(file as usize).map(|f| f.path.clone()),
            line,
            pc: ret,
            sp: at.wrapping_add(2),
            ix: last.ix,
            exact: false,
            inline: false,
            args: Vec::new(),
        });
    }
}

/// The RAM bank at $C000.
fn bank_of(m: &Machine) -> Option<u8> {
    let d = m.paging_description();
    let slot3 = d.split(',').next()?.split('|').nth(3)?.trim().to_string();
    slot3.strip_prefix("RAM ")?.trim().parse().ok()
}

fn source_json(rel: &str, abs: &Path) -> Value {
    let name = Path::new(rel).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| rel.to_string());
    json!({"name": name, "path": abs.to_string_lossy()})
}
