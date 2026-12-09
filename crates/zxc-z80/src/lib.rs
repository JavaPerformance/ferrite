//! The zxc Z80 backend: IR in, z80-asm source out, with the debug records
//! the driver turns into `.fdbg` (DESIGN.md section 4, stage 1).
//!
//! * Instruction selection straight from the SSA IR with a register cache:
//!   every value has a home in its function's frame, values are computed in
//!   registers (8-bit in A, 16-bit in HL/DE/BC, 32-bit in memory) and only
//!   written to their home when they must survive a clobber, a block end
//!   or a debugger view.
//! * Frames: static frames (one fixed area per function, overlaid along the
//!   call graph like a compile-time stack) for everything that cannot be
//!   re-entered; IX frames on the stack for recursive functions and for
//!   everything an interrupt handler can reach.
//! * Calls follow the default ABI (DESIGN.md section 3) or the callee's
//!   `;@` contract: only the registers a contract changes are given up.
//! * Every emitted line carries its source location, statement flag, CFA
//!   rule and debug events; the driver maps lines to addresses through the
//!   assembler listing.

#![forbid(unsafe_code)]

pub mod frame;
mod ipra;
mod isel;
pub mod outline;
pub mod minst;
mod peep;

use std::collections::BTreeSet;
use std::fmt::Write as _;

use zxc_debug::FrameReg;
use zxc_ir::{Init, Loc, Module};

pub use minst::{Imm, MInst};

/// Backend options.
#[derive(Clone, Debug, Default)]
pub struct Options {
    /// Debug profile: the register cache is written back and emptied at
    /// every statement, so the debugger sees all values in memory and a
    /// variable changed at a breakpoint is used afterwards.
    pub debug: bool,
    /// Functions called from hand-written assembler (unknown callers):
    /// their static frames are placed after those of every function that
    /// calls an assembler routine.
    pub asm_referenced: Vec<String>,
    /// Comment lines with source locations in the output.
    pub comments: bool,
    /// Give every function an IX frame (tests both frame kinds).
    pub ix_frames: bool,
    /// Stage-2 register allocation: values live across blocks may stay
    /// in registers (release builds; ignored with `debug`).
    pub regalloc: bool,
    /// Peephole clean-up after instruction selection (release builds).
    pub peephole: bool,
    /// Tail calls: `call f / ret` as `jp f` (release builds).
    pub tail_calls: bool,
    /// IPRA: calls of compiled functions assume only the registers the
    /// callee really changes (`ipra.rs`; release builds).
    pub ipra: bool,
    /// 16-bit values put together from bytes known by their definitions
    /// (`zext`, `<< 8`, masks) built byte by byte, the zero-extends not
    /// materialised (M7; release builds).
    pub known_bytes: bool,
    /// A byte load or store through a pointer goes through DE or BC when
    /// what HL holds is needed sooner than what they hold (M7; stage 2).
    pub next_use: bool,
    /// Stage 2: a register holding a dead value is as free as an empty
    /// one for a value computed in place (M7).
    pub dead_regs: bool,
    /// Hand-written routines pasted in at their call sites (`;@ inline`,
    /// release builds).
    pub inline_asm: Vec<InlineAsm>,
    /// M7.1's code generation (`[compile] next`, `zxc --next`; off by
    /// default until the other agents' goldens are settled): each item
    /// by its switch name (`Next::on`).
    pub next: Next,
    /// Banked functions with stack arguments (M8.1): entered through the
    /// far-call trampoline, whose return entry sits above the caller's
    /// return address, so their stack arguments start 2 bytes further up.
    pub far_entry: Vec<String>,
    /// M10a (`ZXC_NEXT_EXTRA=contention`, opt-in): functions (IR names)
    /// whose code sits in contended memory on a machine the program runs
    /// on (a bank the ULA contends, code below $8000): the register
    /// search's estimate counts the contention of their code fetches.
    pub contended: Vec<String>,
}

/// The M7.1 backend items behind the opt-in switch (`zxc --next`), each
/// also switchable off on its own (`--fno-NAME`).
#[derive(Clone, Debug, Default)]
pub struct Next {
    /// Signed byte/word division by two, rounded toward zero in registers.
    pub signed_half: bool,
    /// 8-bit multiply by a constant as shifts and adds in A (was the
    /// 16-bit runtime multiply).
    pub mul8: bool,
    /// 16-bit shifts right by 5 and 6 through a third byte in A (left
    /// two or three places, then a byte move).
    pub shift24: bool,
    /// Constant field offsets from a pointer in BC/DE: `ld hl,K / add
    /// hl,bc` instead of copying the pointer to HL first.
    pub field_off: bool,
    /// Peephole: a constant load into a register that holds it already
    /// is dropped (`peep::known_consts`).
    pub consts: bool,
    /// M9: a byte switch loads A once (the IR side, bytes through block
    /// parameters and switches, is `zxc_ir::passes::Options::phi8`).
    pub phi8: bool,
    /// M9 peephole: flag-aware rules (`peep::flag_rules`): a redundant
    /// `or a`, `cp 0` as `or a`, `ld a,0` as `xor a`, `add a,255` as `dec
    /// a`, `ld a,(hl) / inc a / ld (hl),a` as `inc (hl) / ld a,(hl)`.
    pub flags: bool,
    /// M9 peephole: HL kept as a known offset from BC or DE
    /// (`peep::hl_reuse`): the next field address is `inc hl`/`dec hl`.
    pub hl_reuse: bool,
    /// M9: the register search's later attempts also place a call
    /// argument when A is locked (M8.1's fix, which only the first
    /// attempt used; isel.rs `load_byte`).
    pub search_args: bool,
    /// M9 round 2 extra (`ZXC_NEXT_EXTRA=loop-freq` or `loop-ra`, opt-in:
    /// a loss on the benchmark): the register search weighs code by an
    /// estimate of how often each block runs (`ra::block_freq`: loops 8
    /// times, branches split by M10a's static probabilities,
    /// `ra::branch_odds`) instead of by loop depth alone.
    pub loop_ra: bool,
    /// M9 round 2 (`--next`, switch `loop-iy`; `ZXC_NEXT_EXTRA=no-loop-iy`
    /// takes it out for measurements): a loop's struct or array pointer
    /// kept in IY for the whole loop (`isel::iyloop`); Kit runtime only
    /// (the ROM's IM 1 handler needs IY), or `loop-ra-rom` for tests with
    /// interrupts off.
    pub loop_ra_iy: bool,
    /// M10a (`--next`, switch `djnz`; `ZXC_NEXT_EXTRA=no-djnz` takes it
    /// out for measurements): byte trip counters
    /// counted down (the IR side is `zxc_ir::passes::Options::reverse`),
    /// the zero test taken from the flags of the decrement, the counter
    /// preferred in B and `dec b / jr nz` as DJNZ (`peep::djnz`).
    pub djnz: bool,
    /// M12b step 1 (`--next`, switch `call-save`;
    /// `ZXC_NEXT_EXTRA=no-call-save` takes it out for measurements): a
    /// value needed soon after a call is pushed across it and popped
    /// into a free pair instead of written to its home and read back
    /// (`isel.rs` `plan_call_saves`).
    pub call_save: bool,
    /// M12b step 1 (`--next`, switch `stack-args`;
    /// `ZXC_NEXT_EXTRA=no-stack-args` takes it out): a
    /// static frame's stack parameters copied in by `exx / ld hl,n / add
    /// hl,sp / ld de,slots / ld bc,n / ldir / exx` (the shadow pairs are
    /// clobbered by every call anyway) instead of saving and restoring
    /// four pairs around the LDIR (`isel.rs` `prologue`).
    pub stack_args: bool,
    /// Register allocation round 1 (`fold-load`, `--next`): a byte loaded
    /// once and used once, by an 8-bit ALU instruction later in the block
    /// with only loads in between and no variable bound to it, is not
    /// loaded into a register: the ALU instruction reads it as `(hl)`,
    /// `(ix+d)` or `(iy+d)` (`isel.rs` `plan_folds`).
    pub fold_load: bool,
    /// Register allocation round 1 (`lazy-phi`, `--next`):
    /// `zext t` and `zext t << 8` of a block parameter or branch argument
    /// read `t`'s byte where they are used, as for other bytes
    /// (`isel.rs` `lazy_bytes`), when no value sharing a class's home is
    /// defined in between.
    pub lazy_phi: bool,
    /// Register allocation round 2 (`cold-calls`, `--next`;
    /// `no-cold-calls` or `no-ra2` takes it out): in a loop that walks a
    /// table through IY, a block that calls a function and is not run on
    /// every trip weighs an eighth of its loop's weight in the register
    /// search (`isel::ra::cold_calls`), so values live across the loop (its
    /// counter, its invariants) keep a register and are pushed across the
    /// rare calls (static frames only).
    pub cold_calls: bool,
    /// Register allocation round 2 (`mem-ctr`, `--next`; `no-mem-ctr` or
    /// `no-ra2` takes it out): a
    /// DJNZ counter left in its home is decremented there at the latch
    /// (`dec (ix+d)`, `ld hl,home / dec (hl)`; `isel.rs` `mem_step`).
    pub mem_ctr: bool,
    /// Register allocation round 2 (`chain-walk`, `--next`; `no-chain-walk`
    /// or `no-ra2` takes it out):
    /// `p + c` right after a word store through `p` (its last use) is
    /// reached from the walked HL with `inc hl` (`isel.rs` `walk_next`).
    pub chain_walk: bool,
    /// Register allocation round 2 (`jump-thread`, `--next`;
    /// `no-jump-thread` or `no-ra2` takes it out): a
    /// jump to a label whose first instruction is a jump goes to that
    /// jump's target (`peep::thread_jumps`, before branch relaxation).
    pub jump_thread: bool,
}

/// A hand-written routine compiled callers paste in instead of calling it.
#[derive(Clone, Debug, PartialEq)]
pub struct InlineAsm {
    /// The label callers call.
    pub symbol: String,
    /// Its local labels (`.x`) and instructions up to the final `ret`
    /// (excluded), each with (asm source index, 1-based line).
    pub body: Vec<(Item, usize, u32)>,
    pub bytes: u16,
}

/// One line of output.
#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    Label(String),
    Inst(MInst),
    /// A directive or equate, emitted as is (e.g. `__f_x equ __zxc_frames+4`).
    Raw(String),
    Comment(String),
    /// A line of inline assembler (BASIC `ASM`), emitted as is; its size
    /// is unknown to the backend (no `jr` is relaxed across it).
    Asm(String),
}

/// Where the return address is while this line executes: at
/// `reg + off`; the caller's IX is at `reg + ix_saved` when saved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cfa {
    pub reg: FrameReg,
    pub off: i16,
    pub ix_saved: Option<i16>,
}

/// Where a variable is, as the backend knows it (symbols resolved by the
/// driver).
#[derive(Clone, Debug, PartialEq)]
pub enum VarLoc {
    /// In memory at a symbolic address.
    Static(Imm),
    /// At `(ix+d)`.
    Frame(i16),
    Const(i64),
    /// The value is this address.
    Addr(Imm),
    /// In registers, low byte first (`["C", "B"]`).
    Regs(Vec<String>),
    Undef,
}

/// Debug events attached to a line (they take effect at its address).
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// Function `index` (module order) starts here.
    FuncStart(usize),
    /// Function `index` ends after this line.
    FuncEnd(usize),
    /// From here, variable `var` of the current function is at `loc`.
    Var { var: u32, loc: VarLoc },
    /// A call instruction (the return address is the next line's).
    Call { callee: String },
    /// This line is line `line` of asm source `src`, routine `callee`
    /// pasted in (inline site `site`, numbered per function).
    Inlined { callee: String, site: u32, src: usize, line: u32 },
}

#[derive(Clone, Debug, PartialEq)]
pub struct AsmLine {
    pub item: Item,
    pub loc: Loc,
    /// Function-local IR scope.
    pub scope: u32,
    /// `zxc_debug::flags`.
    pub flags: u8,
    pub cfa: Option<Cfa>,
    pub events: Vec<Event>,
}

impl AsmLine {
    pub fn raw(item: Item) -> AsmLine {
        AsmLine { item, loc: Loc::NONE, scope: 0, flags: 0, cfa: None, events: Vec::new() }
    }

    pub fn text(&self) -> String {
        match &self.item {
            Item::Label(l) => format!("{l}:"),
            Item::Inst(i) => format!("        {i}"),
            Item::Raw(s) | Item::Asm(s) => s.clone(),
            Item::Comment(c) => format!("; {c}"),
        }
    }
}

/// Frame of a compiled function.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Frame {
    /// At `symbol` (= `__zxc_frames + base`).
    Static { symbol: String, base: u16, size: u16 },
    /// On the stack below IX.
    Ix { size: u16 },
}

#[derive(Clone, Debug)]
pub struct FuncInfo {
    pub name: String,
    pub symbol: String,
    pub frame: Frame,
    /// Variables in one place for the whole function (`dbg.declare`).
    pub declares: Vec<(u32, VarLoc)>,
}

/// The backend's result.
#[derive(Clone, Debug, Default)]
pub struct Output {
    /// Code of all functions.
    pub code: Vec<AsmLine>,
    /// Initialised data (globals with initialisers, constants).
    pub data: Vec<AsmLine>,
    /// Zero-initialised data (to be placed between `__zxc_bss` and
    /// `__zxc_bss_end`), static frames included.
    pub bss: Vec<AsmLine>,
    pub funcs: Vec<FuncInfo>,
    /// Runtime symbols called (`__zxc_*`).
    pub runtime: BTreeSet<String>,
    /// Size of the static frame area.
    pub frames_size: u16,
}

impl Output {
    /// The three sections as assembler text (code, data, bss).
    pub fn text(&self) -> String {
        let mut s = String::new();
        for l in self.code.iter().chain(&self.data).chain(&self.bss) {
            let _ = writeln!(s, "{}", l.text());
        }
        s
    }
}

/// Compile a module.
pub fn compile(m: &Module, o: &Options) -> Result<Output, Vec<String>> {
    let plan = frame::plan(m, o);
    let mut out = Output::default();
    let mut errors = Vec::new();
    let mut sizes = Vec::new();
    // IPRA: callees first, each one's real register changes noted for
    // its callers.
    let ipra = o.ipra && !o.debug;
    let order: Vec<usize> = if ipra { callees_first(m) } else { (0..m.functions.len()).collect() };
    let mut clob: std::collections::HashMap<String, zxc_contract::RegSet> = std::collections::HashMap::new();
    let known_static = if ipra {
        let mut k = ipra::runtime_sets().clone();
        for e in &m.externs {
            if let Some(c) = e.contract.as_deref().and_then(|t| zxc_contract::parse_one(t).ok()) {
                k.insert(e.symbol.clone(), c.changed());
            }
        }
        k
    } else {
        std::collections::HashMap::new()
    };
    let mut done: Vec<Option<Result<Done, Vec<String>>>> = (0..m.functions.len()).map(|_| None).collect();
    for &i in &order {
        let f = &m.functions[i];
        let ix = plan.ix[i] || o.ix_frames;
        let r = generate(m, f, i, ix, o, ipra.then_some(&clob)).map(|g| Done {
            lines: g.lines,
            runtime: g.runtime,
            frame_size: g.frame_size,
            declares: g.declares,
        });
        if ipra && let Ok(d) = &r {
            let set = ipra::changed_by(&d.lines, &|t| clob.get(t).or_else(|| known_static.get(t)).copied());
            clob.insert(f.symbol.clone(), set);
        }
        // Development aid (M9 round 2, measuring a bound): ZXC_SUBST_DIR=dir
        // replaces a function's code with dir/SYMBOL.asm, hand-written
        // text (its own label unbanked, `_f:`); the function's IPRA set
        // stays the compiler's, so the text must change no more registers.
        let r = r.map(|mut d| {
            if let Some(dir) = std::env::var_os("ZXC_SUBST_DIR")
                && let Ok(text) = std::fs::read_to_string(std::path::Path::new(&dir).join(format!("{}.asm", f.symbol)))
            {
                // (the function's start and end events stay: banking finds
                // a function's lines by them)
                let ev = |end: bool| -> Vec<Event> {
                    d.lines.iter().flat_map(|l| l.events.iter()).filter(|e| matches!(e, Event::FuncEnd(_)) == end && matches!(e, Event::FuncStart(_) | Event::FuncEnd(_))).cloned().collect()
                };
                let (start, end) = (ev(false), ev(true));
                d.lines = text
                    .lines()
                    .map(|l| match l.strip_suffix(':') {
                        Some(n) if !n.contains(char::is_whitespace) => AsmLine::raw(Item::Label(n.to_string())),
                        _ => AsmLine::raw(Item::Raw(l.to_string())),
                    })
                    .collect();
                if let Some(l) = d.lines.first_mut() {
                    l.events.extend(start);
                }
                if let Some(l) = d.lines.last_mut() {
                    l.events.extend(end);
                }
            }
            d
        });
        done[i] = Some(r);
    }
    for (i, f) in m.functions.iter().enumerate() {
        let ix = plan.ix[i] || o.ix_frames;
        match done[i].take().unwrap() {
            Ok(g) => {
                out.code.extend(g.lines);
                out.runtime.extend(g.runtime);
                sizes.push(g.frame_size);
                out.funcs.push(FuncInfo {
                    name: f.name.clone(),
                    symbol: f.symbol.clone(),
                    frame: if ix {
                        Frame::Ix { size: g.frame_size }
                    } else {
                        Frame::Static { symbol: frame_symbol(&f.symbol), base: 0, size: g.frame_size }
                    },
                    declares: g.declares,
                });
            }
            Err(e) => {
                errors.extend(e.into_iter().map(|e| if e.contains("internal error (please report)") { e } else { format!("{}: {e}", f.name) }));
                sizes.push(0);
                out.funcs.push(FuncInfo {
                    name: f.name.clone(),
                    symbol: f.symbol.clone(),
                    frame: Frame::Ix { size: 0 },
                    declares: Vec::new(),
                });
            }
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    // Static frames: overlay.
    let bases = plan.bases(&sizes);
    let mut total = 0u16;
    for (i, fi) in out.funcs.iter_mut().enumerate() {
        if let Frame::Static { symbol, base, size } = &mut fi.frame {
            *base = bases[i];
            total = total.max(bases[i] + *size);
            out.bss.push(AsmLine::raw(Item::Raw(format!("{symbol} equ __zxc_frames+{}", bases[i]))));
        }
    }
    out.frames_size = total;
    out.bss.push(AsmLine::raw(Item::Label("__zxc_frames".into())));
    if total > 0 {
        out.bss.push(AsmLine::raw(Item::Raw(format!("        ds {total}"))));
    }
    data(m, &mut out);
    Ok(out)
}

/// Code for one function. Stage 2 (release): a first attempt with every
/// value in memory between blocks, then attempts with boundary registers
/// chosen from what the previous attempt learnt; the cheapest estimate
/// (T-states weighted by loop depth) wins.
/// One function's generated code.
struct Done {
    lines: Vec<AsmLine>,
    runtime: BTreeSet<String>,
    frame_size: u16,
    declares: Vec<(u32, VarLoc)>,
}

/// Function indices, callees before their callers (call cycles in any
/// order).
fn callees_first(m: &Module) -> Vec<usize> {
    let cg = zxc_ir::passes::callgraph::CallGraph::new(m);
    let n = m.functions.len();
    let mut state = vec![0u8; n];
    let mut order = Vec::with_capacity(n);
    for root in 0..n {
        if state[root] != 0 {
            continue;
        }
        state[root] = 1;
        let mut stack = vec![(root, 0usize)];
        while let Some((k, i)) = stack.pop() {
            if i < cg.callees[k].len() {
                stack.push((k, i + 1));
                let c = cg.callees[k][i];
                if state[c] == 0 {
                    state[c] = 1;
                    stack.push((c, 0));
                }
            } else {
                state[k] = 2;
                order.push(k);
            }
        }
    }
    order
}

fn generate<'a>(
    m: &'a Module,
    f: &'a zxc_ir::Function,
    i: usize,
    ix: bool,
    o: &'a Options,
    clob: Option<&'a std::collections::HashMap<String, zxc_contract::RegSet>>,
) -> Result<isel::Gen<'a>, Vec<String>> {
    let first = isel::Gen::new(m, f, i, ix, o).with_clobbers(clob).run()?;
    if !o.regalloc || o.debug {
        return Ok(first);
    }
    // Two searches: penalties for registers the code clobbers measured on
    // the previous attempt, and none (everything worth a register gets
    // one); each refined twice. The cheapest estimate wins.
    let first_est = first.est;
    let starts = [isel::Gen::choose(&first, 1), isel::Gen::choose(&first, 0)];
    let mut best = first;
    let mut seen: Vec<Vec<Option<isel::Place>>> = Vec::new();
    for start in starts {
        let mut want = start;
        for _ in 0..3 {
            if want.iter().all(|p| p.is_none()) || seen.contains(&want) {
                break;
            }
            seen.push(want.clone());
            let Ok(g) = isel::Gen::new(m, f, i, ix, o).with_clobbers(clob).with_blocs(want.clone()).run() else { break };
            let next = isel::Gen::choose(&g, 1);
            if std::env::var_os("ZXC_RA_TRACE").is_some() {
                let picked: Vec<String> = want.iter().enumerate().filter_map(|(c, p)| p.map(|p| format!("%{c}:{p:?}"))).collect();
                eprintln!("ra {}: est {} (first {first_est}) with {}", f.name, g.est, picked.join(" "));
                if std::env::var_os("ZXC_RA_TRACE").is_some_and(|v| v == "2") {
                    for c in 0..g.class.len() {
                        let members: Vec<String> = (0..g.class.len()).filter(|&v| g.class[v] as usize == c).map(|v| format!("%{v}")).collect();
                        if members.len() > 1 {
                            eprintln!("  class %{c}: {}", members.join(" "));
                        }
                    }
                }
            }
            if g.est < best.est {
                best = g;
            }
            want = next;
        }
    }
    Ok(best)
}

/// The static frame symbol of a function.
pub fn frame_symbol(symbol: &str) -> String {
    format!("__f{symbol}")
}

fn data(m: &Module, out: &mut Output) {
    for g in &m.globals {
        if g.external {
            continue;
        }
        let sec = if g.init.is_some() { &mut out.data } else { &mut out.bss };
        let mut head = AsmLine::raw(Item::Comment(format!("{} ({} bytes)", g.name, g.size)));
        if let Some((_, l)) = &g.dbg {
            head.loc = *l;
        }
        sec.push(head);
        if g.align > 1 {
            sec.push(AsmLine::raw(Item::Raw(format!("        align {}", g.align))));
        }
        sec.push(AsmLine::raw(Item::Label(g.symbol.clone())));
        match &g.init {
            None => {
                if g.size > 0 {
                    sec.push(AsmLine::raw(Item::Raw(format!("        ds {}", g.size))));
                }
            }
            Some(parts) => {
                for p in parts {
                    match p {
                        Init::Bytes(b) => {
                            for chunk in b.chunks(16) {
                                let list: Vec<String> = chunk.iter().map(|x| x.to_string()).collect();
                                sec.push(AsmLine::raw(Item::Raw(format!("        db {}", list.join(",")))));
                            }
                        }
                        Init::Addr(name, off) => {
                            let sym = symbol_of(m, name).unwrap_or_else(|| name.clone());
                            sec.push(AsmLine::raw(Item::Raw(format!("        dw {}", Imm::sym(&sym, *off)))));
                        }
                        Init::Zero(n) => {
                            if *n > 0 {
                                sec.push(AsmLine::raw(Item::Raw(format!("        ds {n}"))));
                            }
                        }
                    }
                }
            }
        }
    }
}

/// The assembler symbol of a function, global or extern.
pub fn symbol_of(m: &Module, name: &str) -> Option<String> {
    if let Some(f) = m.function(name) {
        return Some(f.symbol.clone());
    }
    if let Some(g) = m.global(name) {
        return Some(g.symbol.clone());
    }
    m.extern_(name).map(|e| e.symbol.clone())
}
