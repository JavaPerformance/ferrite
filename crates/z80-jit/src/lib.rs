//! An LLVM-based recompiler for the Z80: a [`z80::fast::Engine`] that runs
//! hot Z80 code as native code, observationally identical to
//! [`z80::fast::Interpreter`] (same registers including F's X/Y bits, WZ,
//! Q and R; same memory; same T-state count; same I/O calls with the same
//! `t`; same exits).
//!
//! See README.md for the design. In short:
//!
//! * Cold code is interpreted with `Z80::step` (the reference core) on an
//!   adapter bus that accesses memory through the [`MemoryMap`] pointers.
//!   Every block start that the dispatcher reaches counts up.
//! * A block start that reaches the threshold becomes the root of a
//!   *region*: the blocks reachable from it through static control flow that
//!   have been reached at least twice, compiled into one LLVM function (see
//!   `translate.rs`), on background threads while the interpreter goes on
//!   (`jit.rs`).
//! * Compiled code keys on (slot, memory id, offset). Self-modifying code is
//!   caught by a per-byte code map checked by every store (compiled or
//!   interpreted); a store into compiled code invalidates the regions that
//!   contain the byte and ends the running function after the instruction.
//!   Bytes that have been modified while compiled are afterwards compiled as
//!   run-time loads (operands) or not compiled at all (opcodes).
//! * Before a region runs it is verified against memory once per `run` call
//!   for RAM (the caller executes instructions itself between `run` calls,
//!   with interrupts and the instruction after EI, which can write memory)
//!   and once after each `invalidate()` for everything, so `invalidate()`
//!   is cheap and nothing stale ever runs.
//! * Exactness: a block runs compiled only if the interpreter would run all
//!   of it before `until` (`t + prefix_t < until`); otherwise the dispatcher
//!   interprets it. Stop points always start a block and are never entered
//!   from inside compiled code.

#![allow(clippy::too_many_arguments)]

mod decode;
mod jit;
mod state;
mod translate;

use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use inkwell::OptimizationLevel;
use inkwell::targets::TargetMachine;

use z80::Z80;
use z80::fast::{Engine, Exit, FastBus, MemoryMap};

use decode::{Flow, decode};
use state::{Ctx, IoCtx};
use jit::{Batch, Done, Job, Workers};
use translate::{BlockPlan, InstPlan};

/// Tuning knobs. The defaults are what the engine is tested with.
#[derive(Clone, Debug)]
pub struct Options {
    /// How often the dispatcher must reach a block start (in interpreted
    /// code) before a region is compiled from it. 1 compiles everything on
    /// first sight (used by the tests); 0 never compiles (tier 0 only).
    pub hot_threshold: u16,
    /// Most blocks in one region (one LLVM function).
    pub max_region_blocks: usize,
    /// Most instructions in one region (compile time grows faster than
    /// linearly with the function size).
    pub max_region_insts: usize,
    /// Most instructions in one block.
    pub max_block_insts: usize,
    /// LLVM pass pipeline (new pass manager syntax).
    pub passes: String,
    /// Code generator optimisation level.
    pub codegen: OptimizationLevel,
    /// Compile on background threads while the interpreter keeps running
    /// (otherwise compile synchronously: deterministic, for tests).
    pub background: bool,
    /// Background compiler threads.
    pub compile_threads: usize,
    /// Most regions / instructions compiled together as one LLVM module
    /// (the fixed cost per module is a few milliseconds; the latency grows
    /// with the size).
    pub batch: usize,
    pub batch_insts: usize,
}

/// A pass pipeline for this kind of IR: promote the registers to SSA,
/// simplify (flags that are overwritten disappear, bit-tracking DCE removes
/// unused flag bits), forward and drop loads/stores of rarely used fields. About
/// 4x cheaper than `default<O2>` and the code is as fast or faster.
pub const PASSES: &str = "function(sroa,early-cse,instcombine<no-verify-fixpoint>,simplifycfg,gvn,dse,bdce,\
                          instcombine<no-verify-fixpoint>,simplifycfg)";

impl Default for Options {
    fn default() -> Self {
        let mut o = Options {
            hot_threshold: 24,
            max_region_blocks: 192,
            max_region_insts: 1000,
            max_block_insts: 64,
            passes: PASSES.into(),
            codegen: OptimizationLevel::Default,
            background: true,
            compile_threads: std::thread::available_parallelism().map_or(2, |n| (n.get() / 2).clamp(1, 4)),
            batch: 4,
            batch_insts: 400,
        };
        // For experiments: Z80JIT_PASSES, Z80JIT_CODEGEN (0-3), Z80JIT_HOT,
        // Z80JIT_INSTS (max_region_insts).
        if let Ok(p) = std::env::var("Z80JIT_PASSES") {
            o.passes = p;
        }
        if let Some(l) = std::env::var("Z80JIT_CODEGEN").ok().and_then(|v| v.parse::<u32>().ok()) {
            o.codegen = match l {
                0 => OptimizationLevel::None,
                1 => OptimizationLevel::Less,
                2 => OptimizationLevel::Default,
                _ => OptimizationLevel::Aggressive,
            };
        }
        if let Some(h) = std::env::var("Z80JIT_HOT").ok().and_then(|v| v.parse().ok()) {
            o.hot_threshold = h;
        }
        if let Some(h) = std::env::var("Z80JIT_INSTS").ok().and_then(|v| v.parse().ok()) {
            o.max_region_insts = h;
        }
        if let Ok(v) = std::env::var("Z80JIT_BACKGROUND") {
            o.background = v != "0";
        }
        o
    }
}

/// Counters, for tests and the README.
#[derive(Clone, Debug, Default)]
pub struct Stats {
    /// Regions (LLVM functions) compiled, and the Z80 blocks in them.
    pub regions: u64,
    pub blocks: u64,
    /// Total time spent in LLVM (IR generation, passes, code generation).
    pub compile_time: Duration,
    /// The slowest single compile.
    pub max_compile: Duration,
    /// Of compile_time: building IR, LLVM optimisation, code generation.
    pub ir_time: Duration,
    pub opt_time: Duration,
    pub codegen_time: Duration,
    /// Z80 instructions compiled, and how many distinct instruction
    /// addresses (slot, memory, offset) that was (regions overlap).
    pub insts: u64,
    pub unique_insts: u64,
    /// Instructions run by the interpreter path.
    pub interpreted: u64,
    /// Calls into compiled code.
    pub calls: u64,
    /// Regions thrown away because their code changed (stores, or a
    /// verification that found different bytes).
    pub invalidated: u64,
    /// Region verifications (memory compared with the compiled bytes).
    pub verifications: u64,
}

/// The first instruction cannot be compiled (see form_block).
const NOCOMPILE: u8 = 2;
/// A region with a block here is being compiled in the background.
const PENDING: u8 = 4;
/// Reached at least twice before its count was reset.
const WARM: u8 = 8;

/// Per (slot, memory id, offset): what the dispatcher knows about the code
/// starting there.
#[derive(Clone, Copy)]
#[repr(C)]
pub(crate) struct Entry {
    /// Region index + 1, 0 = not compiled.
    region: u32,
    /// T-states of the block's instructions but the last.
    prefix_t: u32,
    /// Times tier 0 started a block here (saturating).
    count: u16,
    flags: u8,
    /// The region's handle, for chaining (compiled code enters it directly
    /// when its stamp is current); null if the region must not be entered
    /// that way.
    handle: *const Handle,
}

impl Default for Entry {
    fn default() -> Self {
        Entry { region: 0, prefix_t: 0, count: 0, flags: 0, handle: core::ptr::null() }
    }
}

/// What compiled code needs to jump straight into a region: its function
/// and the stamp it was last checked with (see `Ctx::stamp`).
#[repr(C)]
pub(crate) struct Handle {
    func: usize,
    stamp: u64,
}

/// Layout facts the translator needs for chaining.
pub(crate) const ENTRY_SIZE: usize = core::mem::size_of::<Entry>();
pub(crate) const ENTRY_HANDLE: usize = core::mem::offset_of!(Entry, handle);
pub(crate) const ENTRY_PREFIX: usize = core::mem::offset_of!(Entry, prefix_t);
pub(crate) const HANDLE_STAMP: usize = core::mem::offset_of!(Handle, stamp);

type Entries = [Entry; 0x4000];

/// A Box<Entries> without a 192 KB temporary on the stack.
fn new_entries() -> Box<Entries> {
    let v: Vec<Entry> = vec![Entry::default(); 0x4000];
    v.into_boxed_slice().try_into().ok().unwrap()
}

/// Per memory id.
struct Mem {
    /// Non-zero where compiled code depends on the byte.
    code: Box<[u8; 0x4000]>,
    /// Times the byte was written while compiled code depended on it.
    smc: Box<[u8; 0x4000]>,
    /// Per 256-byte page: regions with code bytes there.
    pages: Vec<Vec<u32>>,
    /// Some slot writes to this memory (it is RAM).
    writable: bool,
    /// Where it was last seen mapped for reading (host address).
    host: usize,
}

impl Mem {
    fn new() -> Mem {
        Mem {
            code: Box::new([0; 0x4000]),
            smc: Box::new([0; 0x4000]),
            pages: vec![Vec::new(); 64],
            writable: false,
            host: 0,
        }
    }
}

/// A block as compiled: for verification and the code map.
struct RBlock {
    slot: u8,
    id: u32,
    start: u16,
    bytes: Vec<u8>,
    /// Bytes compiled in (not volatile operands).
    fixed: Vec<bool>,
}

struct Region {
    func: unsafe extern "C" fn(*mut Z80, *mut Ctx),
    /// Pointed to by the entries of its blocks while alive.
    handle: Box<Handle>,
    batch: usize,
    alive: bool,
    blocks: Vec<RBlock>,
    ver_all: u64,
    ver_run: u64,
    ver_key: u64,
    writable: bool,
}

/// Machine code of compiled regions and how many of them are alive.
struct LiveBatch {
    _batch: Batch,
    live: usize,
}

/// Most instructions tier 0 runs before returning to the dispatcher (which
/// then polls the background compiler).
const INTERP_SLICE: usize = 4096;

/// A memory id that is no memory (write pointers into scratch memory).
const NO_MEM: u32 = u32::MAX;

/// The LLVM recompiler. See the crate documentation.
pub struct LlvmEngine {
    inner: Box<Inner>,
}

// SAFETY: everything LLVM in the engine (the target machine for
// synchronous compiles, the batches with their contexts) is owned by it
// exclusively and LLVM objects are not tied to the thread that created
// them: they only must not be used from two threads at once, and `Engine`
// methods take `&mut self`. The background compiler threads share nothing
// with the engine but channels (jobs are plain data; finished batches carry
// their own context). The raw pointers in Ctx/IoCtx/Inner point into the
// engine's own boxes or, during `run` only, to the caller's bus.
unsafe impl Send for LlvmEngine {}

struct Inner {
    /// For synchronous compiles (created on first use).
    tm: Option<TargetMachine>,
    workers: Option<Workers>,
    poll_countdown: u32,
    /// Dead regions still holding a slot in `regions`.
    dead: usize,
    /// Too many dead regions: flush at the next safe point.
    want_flush: bool,
    /// Bumped by flush(): background results from before are discarded.
    epoch: u64,
    opts: Options,
    stats: Stats,
    batches: Vec<Option<LiveBatch>>,
    regions: Vec<Region>,
    entries: HashMap<(u8, u32), Box<Entries>>,
    mems: HashMap<u32, Mem>,
    zero: Box<[u8; 0x4000]>,
    stops: Box<[u64; 1024]>,
    stop_list: Vec<u16>,
    any_stops: bool,
    gen_all: u64,
    gen_run: u64,
    // Current memory map.
    map: MemoryMap,
    /// `map` and what is derived from it are current (false after
    /// invalidate(): the bus may be another one).
    map_valid: bool,
    map_key: u64,
    cur: [*mut Entries; 4],
    wid: [u32; 4],
    ctx: Ctx,
    io: Box<IoCtx>,
    hits: Vec<(u32, u16)>,
    /// Every instruction address ever compiled (for Stats::unique_insts).
    compiled_at: std::collections::HashSet<(u8, u32, u16)>,
    /// T and CPU state when the last `run` returned: if the next `run`
    /// starts from exactly that, the caller executed nothing in between
    /// (every instruction and interrupt advances T and R), so RAM cannot
    /// have changed and need not be verified again.
    last_exit: Option<(u64, Z80)>,
}

impl Default for LlvmEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl LlvmEngine {
    pub fn new() -> Self {
        Self::with_options(Options::default())
    }

    pub fn with_options(opts: Options) -> Self {
        jit::init_llvm();
        let null_map = MemoryMap { read: [core::ptr::null(); 4], write: [core::ptr::null_mut(); 4], id: [0; 4] };
        LlvmEngine {
            inner: Box::new(Inner {
                tm: None,
                workers: None,
                poll_countdown: 0,
                dead: 0,
                want_flush: false,
                epoch: 0,
                opts,
                stats: Stats::default(),
                batches: Vec::new(),
                regions: Vec::new(),
                entries: HashMap::new(),
                mems: HashMap::new(),
                zero: Box::new([0; 0x4000]),
                stops: Box::new([0; 1024]),
                stop_list: Vec::new(),
                any_stops: false,
                gen_all: 1,
                gen_run: 1,
                map: null_map,
                map_valid: false,
                map_key: 0,
                cur: [core::ptr::null_mut(); 4],
                wid: [NO_MEM; 4],
                ctx: Ctx::new(),
                io: Box::new(IoCtx { bus: core::ptr::null_mut(), remapped: false }),
                hits: Vec::with_capacity(256),
                compiled_at: std::collections::HashSet::new(),
                last_exit: None,
            }),
        }
    }

    pub fn stats(&self) -> Stats {
        self.inner.stats.clone()
    }

    /// Throw away all compiled code (for tests; `invalidate` is cheaper and
    /// is what the machine calls).
    pub fn flush(&mut self) {
        self.inner.flush();
    }

    /// Wait for the background compiler and install what it compiled
    /// (tests, benchmarks).
    pub fn wait_for_compiler(&mut self) {
        let s = &mut *self.inner;
        if let Some(w) = s.workers.as_mut() {
            for d in w.wait_all() {
                s.install(d);
            }
        }
    }
}

impl Engine for LlvmEngine {
    fn run(&mut self, cpu: &mut Z80, bus: &mut dyn FastBus, t: u64, until: u64) -> (u64, Exit) {
        if t >= until {
            return (t, Exit::Time);
        }
        self.inner.run(cpu, bus, t, until)
    }

    fn invalidate(&mut self) {
        // Everything is verified against memory before it runs again.
        let s = &mut *self.inner;
        s.gen_all += 1;
        s.ctx.stamp += 1;
        s.map_valid = false;
        // Forget where memory was seen: it is learnt again from the next
        // memory map (the bus may be a different one now).
        for m in s.mems.values_mut() {
            m.host = 0;
        }
    }

    fn set_stops(&mut self, pcs: &[u16]) {
        let s = &mut *self.inner;
        let mut list = pcs.to_vec();
        list.sort_unstable();
        list.dedup();
        if list == s.stop_list {
            return;
        }
        s.stops.fill(0);
        for &pc in &list {
            s.stops[(pc >> 6) as usize] |= 1 << (pc & 63);
        }
        s.any_stops = !list.is_empty();
        let added: Vec<u16> = list.iter().copied().filter(|pc| s.stop_list.binary_search(pc).is_err()).collect();
        s.stop_list = list;
        // A stop point that goes away leaves compiled code correct (it
        // just returns to the dispatcher there). A new one must not be
        // inside a compiled block, or be a block that is entered from
        // inside a region: throw those regions away, and what is being
        // compiled with the old stops.
        if !added.is_empty() {
            s.add_stops(&added);
        }
    }

    fn name(&self) -> &'static str {
        "LLVM"
    }

    fn compiled_calls(&self) -> u64 {
        self.inner.stats.calls
    }
}

/// `z80::Bus` for the interpreted path: memory through the map pointers,
/// stores into code recorded, uncontended timing exactly like `Interpreter`.
struct Adapter<'a, 'h> {
    t: u64,
    /// Where tier 0 stops: `until`, or 0 after a memory map change.
    until: u64,
    /// The last opcode byte fetched (an M1 cycle).
    op: u8,
    bus: &'a mut dyn FastBus,
    read: [*const u8; 4],
    write: [*mut u8; 4],
    code: [*const u8; 4],
    wid: [u32; 4],
    zero: *const u8,
    hits: &'h mut Vec<(u32, u16)>,
    remapped: bool,
}

impl Adapter<'_, '_> {
    #[inline(always)]
    fn peek(&self, addr: u16) -> u8 {
        // SAFETY: the map pointers are valid for 16 KB per slot until `run`
        // returns or the map changes (then they are refetched in output()).
        unsafe { *self.read[(addr >> 14) as usize].add(addr as usize & 0x3FFF) }
    }
}

impl z80::Bus for Adapter<'_, '_> {
    #[inline(always)]
    fn fetch(&mut self, addr: u16, _ir: u16) -> u8 {
        self.t += 4;
        let op = self.peek(addr);
        self.op = op;
        op
    }
    #[inline(always)]
    fn read(&mut self, addr: u16) -> u8 {
        self.t += 3;
        self.peek(addr)
    }
    #[inline(always)]
    fn write(&mut self, addr: u16, value: u8) {
        self.t += 3;
        let slot = (addr >> 14) as usize;
        let off = addr as usize & 0x3FFF;
        // SAFETY: as in peek(); code maps are 16 KB.
        unsafe {
            *self.write[slot].add(off) = value;
            if *self.code[slot].add(off) != 0 {
                self.hits.push((self.wid[slot], off as u16));
            }
        }
    }
    #[inline(always)]
    fn internal(&mut self, _addr: u16, n: u32) {
        self.t += n as u64;
    }
    fn input(&mut self, port: u16) -> u8 {
        self.t += 4;
        self.bus.input(port, self.t - 1)
    }
    fn output(&mut self, port: u16, value: u8) {
        self.t += 4;
        if self.bus.output(port, value, self.t - 1) {
            self.remapped = true;
            self.until = 0; // tier 0 stops after this instruction
            let m = self.bus.memory_map();
            self.read = m.read;
            self.write = m.write;
            // No instruction writes memory after its output; the dispatcher
            // stops after this instruction and rebuilds the code maps.
            self.code = [self.zero; 4];
        }
    }
    fn int_ack(&mut self) -> u8 {
        self.t += 7;
        0xFF
    }
    fn int_line(&mut self) -> bool {
        false
    }
}

impl Inner {
    #[inline]
    fn is_stop(stops: &[u64; 1024], pc: u16) -> bool {
        stops[(pc >> 6) as usize] & (1 << (pc & 63)) != 0
    }

    /// The entry for `pc` under the current map.
    #[inline]
    fn entry(&self, pc: u16) -> Entry {
        // SAFETY: `cur` points into boxes owned by `entries`, refreshed in
        // refresh_map whenever the map changes; the boxes are never freed
        // while the engine lives.
        unsafe { (*self.cur[(pc >> 14) as usize])[pc as usize & 0x3FFF] }
    }

    #[inline]
    fn entry_mut(&mut self, pc: u16) -> &mut Entry {
        // SAFETY: as in entry(); `&mut self` makes the reference unique.
        unsafe { &mut (*self.cur[(pc >> 14) as usize])[pc as usize & 0x3FFF] }
    }

    fn run(&mut self, cpu: &mut Z80, bus: &mut dyn FastBus, t: u64, until: u64) -> (u64, Exit) {
        let resumed = matches!(&self.last_exit, Some((lt, lc)) if *lt == t && lc == cpu);
        if !resumed {
            self.gen_run += 1;
            self.ctx.stamp += 1;
        }
        self.ctx.t = t;
        self.ctx.until = until;
        let mut busref: &mut dyn FastBus = bus;
        let busp: *mut &mut dyn FastBus = &mut busref;
        self.io.bus = busp as *mut core::ffi::c_void;
        self.io.remapped = false;
        self.ctx.io = &mut *self.io;
        // SAFETY: busp points to `busref` on this stack frame, alive for the
        // whole function; accesses through it never overlap (compiled code
        // only uses it inside the call, the dispatcher between calls).
        let bus = || unsafe { &mut **busp };
        self.refresh_map(bus());
        let thr = self.opts.hot_threshold;
        let exit = loop {
            let now = self.ctx.t;
            if now >= until {
                break Exit::Time;
            }
            if cpu.halted {
                break Exit::Halt;
            }
            let pc = cpu.pc;
            // Not at the very first instruction of the call (every
            // instruction takes T-states, so "t unchanged" is exact).
            if self.any_stops && now != t && Self::is_stop(&self.stops, pc) {
                break Exit::Stop;
            }
            if self.want_flush {
                self.flush();
            }
            if self.workers.as_ref().is_some_and(|w| w.pending > 0) {
                if self.poll_countdown == 0 {
                    self.poll_countdown = 8;
                    self.poll_compiler();
                } else {
                    self.poll_countdown -= 1;
                }
            }
            if cpu.nmi_pending {
                // Z80::step accepts it.
                self.interpret(cpu, bus(), 1);
            } else {
                let e = self.entry(pc);
                if e.region != 0 && now + e.prefix_t as u64 >= until {
                    // Not the whole block: the interpreter stops exactly.
                    self.interpret(cpu, bus(), usize::MAX);
                } else if e.region != 0 {
                    let ri = (e.region - 1) as usize;
                    if !self.region_ok(ri) && !self.verify(ri) {
                        continue;
                    }
                    // Checked under the current stamp: compiled code may
                    // now chain into it directly.
                    self.regions[ri].handle.stamp = self.ctx.stamp;
                    let func = self.regions[ri].func;
                    self.stats.calls += 1;
                    // SAFETY: the region is alive and verified against the
                    // current memory map; Ctx holds valid map pointers and
                    // the I/O context for this run; `cpu` is the caller's.
                    unsafe { func(cpu, &mut self.ctx) };
                    self.after_compiled(bus());
                    if self.ctx.t == now {
                        // No progress (cannot happen with a correct guard).
                        self.interpret(cpu, bus(), 1);
                    }
                } else {
                    if thr != 0 && e.count >= thr && e.flags & (NOCOMPILE | PENDING) == 0 && self.compile(pc) {
                        continue;
                    }
                    self.interpret(cpu, bus(), INTERP_SLICE);
                }
            }
            if cpu.halted {
                break Exit::Halt;
            }
            if cpu.ei_pending {
                break Exit::Ei;
            }
        };
        self.io.bus = core::ptr::null_mut();
        self.ctx.io = core::ptr::null_mut();
        match &mut self.last_exit {
            Some((lt, lc)) => {
                *lt = self.ctx.t;
                lc.clone_from(cpu);
            }
            None => self.last_exit = Some((self.ctx.t, cpu.clone())),
        }
        (self.ctx.t, exit)
    }

    /// After a compiled function returned: stores into code, map changes.
    fn after_compiled(&mut self, bus: &mut dyn FastBus) {
        let mask = self.ctx.smc_n;
        if mask != 0 {
            for k in 0..2 {
                if mask & (1 << k) != 0 {
                    let addr = self.ctx.smc[k] as u16;
                    let slot = (addr >> 14) as usize;
                    self.hits.push((self.wid[slot], addr & 0x3FFF));
                }
            }
            self.process_hits();
            self.ctx.smc_n = 0;
        }
        if self.io.remapped {
            self.io.remapped = false;
            self.refresh_map(bus);
        }
    }

    /// Tier 0: interpret up to `max` instructions with `Z80::step` on the
    /// adapter bus. At every block start (after a control transfer opcode,
    /// or where the PC did not just move on by 1-4 bytes) it counts the
    /// visit and stops at a compiled block or at one hot enough to compile;
    /// it also stops at a stop point, at `until`, after HALT / EI, or after
    /// a memory map change.
    #[inline(never)]
    fn interpret(&mut self, cpu: &mut Z80, bus: &mut dyn FastBus, max: usize) {
        let until = self.ctx.until;
        let thr = self.opts.hot_threshold;
        let any_stops = self.any_stops;
        let cur = self.cur;
        let stops: &[u64; 1024] = &self.stops;
        let mut ad = Adapter {
            t: self.ctx.t,
            until,
            op: 0,
            bus,
            read: self.map.read,
            write: self.map.write,
            code: self.ctx.code,
            wid: self.wid,
            zero: self.zero.as_ptr(),
            hits: &mut self.hits,
            remapped: false,
        };
        // SAFETY (both entry accesses): as in entry(); no other reference
        // to an entry exists while this runs.
        let first = unsafe { &mut (*cur[(cpu.pc >> 14) as usize])[cpu.pc as usize & 0x3FFF] };
        first.count = first.count.saturating_add(1);
        let mut left = max;
        loop {
            let pc = cpu.pc;
            cpu.step(&mut ad);
            left -= 1;
            if cpu.ei_pending | cpu.halted | (left == 0) {
                break;
            }
            // A block starts after a control transfer opcode (the last M1
            // byte; misclassifications such as CB C9 only affect counting)
            // or where the PC did not just move on by 1-4 bytes.
            // The first few instructions of a slice are checked too: an
            // instruction left to the interpreter (e.g. one whose opcode
            // keeps being patched) is usually followed directly by
            // compiled code.
            let jumped = decode::TERMINATORS[ad.op as usize] | (cpu.pc.wrapping_sub(pc) > 4);
            let pc = cpu.pc;
            if ad.t >= ad.until || (any_stops && Self::is_stop(stops, pc)) {
                break;
            }
            if jumped | (max - left < 4) {
                let e = unsafe { &mut (*cur[(pc >> 14) as usize])[pc as usize & 0x3FFF] };
                if e.region != 0 {
                    break; // compiled
                }
                if jumped {
                    if thr != 0 && e.count >= thr && e.flags & (NOCOMPILE | PENDING) == 0 {
                        break; // the dispatcher compiles it
                    }
                    e.count = e.count.saturating_add(1);
                }
            }
        }
        let n = max - left;
        let Adapter { t: t_end, remapped, bus, .. } = ad;
        self.stats.interpreted += n as u64;
        self.ctx.t = t_end;
        if !self.hits.is_empty() {
            self.process_hits();
        }
        if remapped {
            self.refresh_map(bus);
        }
    }

    /// Fetch the memory map and derive everything that depends on it.
    fn refresh_map(&mut self, bus: &mut dyn FastBus) {
        let map = bus.memory_map();
        if self.map_valid && map == self.map {
            return; // everything derived from it is still right
        }
        self.map_valid = true;
        // Regions are entered directly only after the dispatcher checked
        // them under this map.
        self.ctx.stamp += 1;
        self.map = map;
        let mut key = 0u64;
        for slot in 0..4 {
            let id = map.id[slot] as u32;
            key |= (map.id[slot] as u64) << (16 * slot);
            let m = self.mems.entry(id).or_insert_with(Mem::new);
            let host = map.read[slot] as usize;
            if m.host != 0 && m.host != host {
                // The memory moved: nothing compiled from it can be trusted.
                self.gen_all += 1;
            }
            m.host = host;
            self.ctx.ids[slot] = id;
            let ent = self.entries.entry((slot as u8, id)).or_insert_with(new_entries);
            self.cur[slot] = &mut **ent;
            self.ctx.entries[slot] = self.cur[slot] as *const core::ffi::c_void;
        }
        self.map_key = key;
        for slot in 0..4 {
            let w = map.write[slot] as usize;
            let wid = self.mems.iter().find(|(_, m)| m.host == w).map(|(&id, _)| id).unwrap_or(NO_MEM);
            self.wid[slot] = wid;
            if wid != NO_MEM {
                let m = self.mems.get_mut(&wid).unwrap();
                if !m.writable {
                    m.writable = true;
                    // Regions recorded as ROM-only must be checked again.
                    self.gen_all += 1;
                }
                self.ctx.code[slot] = m.code.as_ptr();
            } else {
                self.ctx.code[slot] = self.zero.as_ptr();
            }
            self.ctx.read[slot] = map.read[slot];
            self.ctx.write[slot] = map.write[slot];
        }
    }

    fn region_ok(&self, ri: usize) -> bool {
        let r = &self.regions[ri];
        r.ver_all == self.gen_all && r.ver_key == self.map_key && (!r.writable || r.ver_run == self.gen_run)
    }

    /// Compare a region's bytes with memory. Kills it and returns false if
    /// anything differs.
    fn verify(&mut self, ri: usize) -> bool {
        self.stats.verifications += 1;
        let mut bad: Vec<(u32, u16)> = Vec::new();
        let mut writable = false;
        {
            let r = &self.regions[ri];
            for b in &r.blocks {
                writable |= self.mems.get(&b.id).is_some_and(|m| m.writable);
                if self.map.id[b.slot as usize] as u32 != b.id {
                    continue; // not mapped: unreachable (guarded) under this map
                }
                let base = self.map.read[b.slot as usize];
                let off = b.start as usize & 0x3FFF;
                // SAFETY: the block lies within its slot (block formation).
                let mem = unsafe { core::slice::from_raw_parts(base.add(off), b.bytes.len()) };
                if mem != b.bytes.as_slice() {
                    for (k, (&x, &y)) in mem.iter().zip(&b.bytes).enumerate() {
                        if x != y && b.fixed[k] {
                            bad.push((b.id, (off + k) as u16));
                        }
                    }
                }
            }
        }
        if bad.is_empty() {
            let r = &mut self.regions[ri];
            r.ver_all = self.gen_all;
            r.ver_run = self.gen_run;
            r.ver_key = self.map_key;
            r.writable = writable;
            return true;
        }
        for (id, off) in bad {
            if let Some(m) = self.mems.get_mut(&id) {
                m.smc[off as usize] = m.smc[off as usize].saturating_add(1);
            }
        }
        self.kill(ri);
        false
    }

    /// Stores into code bytes: kill the regions that depend on them.
    fn process_hits(&mut self) {
        let hits = std::mem::take(&mut self.hits);
        for &(id, off) in &hits {
            if id == NO_MEM {
                continue;
            }
            let Some(m) = self.mems.get_mut(&id) else { continue };
            if m.code[off as usize] == 0 {
                continue; // already invalidated by an earlier hit
            }
            m.smc[off as usize] = m.smc[off as usize].saturating_add(1);
            let list = m.pages[(off >> 8) as usize].clone();
            for ri in list {
                let ri = ri as usize;
                let r = &self.regions[ri];
                if !r.alive {
                    continue;
                }
                let covers = r.blocks.iter().any(|b| {
                    b.id == id && {
                        let s = b.start & 0x3FFF;
                        off >= s && ((off - s) as usize) < b.bytes.len() && b.fixed[(off - s) as usize]
                    }
                });
                if covers {
                    self.kill(ri);
                }
            }
        }
        let mut hits = hits;
        hits.clear();
        self.hits = hits;
    }

    fn kill(&mut self, ri: usize) {
        if !self.regions[ri].alive {
            return;
        }
        self.stats.invalidated += 1;
        let blocks = std::mem::take(&mut self.regions[ri].blocks);
        self.regions[ri].alive = false;
        self.regions[ri].handle.stamp = 0;
        self.dead += 1;
        if self.dead > 4096 && self.dead > self.regions.len() / 2 {
            // Self-modifying code churned through many regions: start over
            // rather than keep the slots (done in the dispatcher loop).
            self.want_flush = true;
        }
        let tag = ri as u32 + 1;
        let mut pages: Vec<(u32, usize)> = Vec::new();
        for b in &blocks {
            if let Some(ent) = self.entries.get_mut(&(b.slot, b.id)) {
                let e = &mut ent[b.start as usize & 0x3FFF];
                if e.region == tag {
                    // Count again before recompiling (self-modifying code
                    // must not recompile on every visit).
                    e.region = 0;
                    e.handle = core::ptr::null();
                    if e.count >= 2 {
                        e.flags |= WARM;
                    }
                    e.count = 0;
                }
            }
            let s = b.start as usize & 0x3FFF;
            for p in (s >> 8)..=((s + b.bytes.len() - 1) >> 8) {
                if !pages.contains(&(b.id, p)) {
                    pages.push((b.id, p));
                }
            }
        }
        for &(id, p) in &pages {
            if let Some(m) = self.mems.get_mut(&id) {
                m.pages[p].retain(|&x| x != ri as u32);
            }
        }
        for (id, p) in pages {
            self.rebuild_page(id, p);
        }
        let bi = self.regions[ri].batch;
        if let Some(b) = self.batches[bi].as_mut() {
            b.live -= 1;
            if b.live == 0 {
                // No function of this module can be running: we are in the
                // dispatcher.
                self.batches[bi] = None;
            }
        }
    }

    /// Recompute one page of a code map from the live regions.
    fn rebuild_page(&mut self, id: u32, p: usize) {
        let Some(m) = self.mems.get_mut(&id) else { return };
        let lo = p << 8;
        let hi = lo + 256;
        m.code[lo..hi].fill(0);
        for &ri in &m.pages[p] {
            let r = &self.regions[ri as usize];
            for b in r.blocks.iter().filter(|b| b.id == id) {
                let s = b.start as usize & 0x3FFF;
                for (k, &fx) in b.fixed.iter().enumerate() {
                    let a = s + k;
                    if fx && a >= lo && a < hi {
                        m.code[a] = 1;
                    }
                }
            }
        }
    }

    /// New stop points: kill the regions with a block that covers one of
    /// them, and discard background results compiled before.
    fn add_stops(&mut self, added: &[u16]) {
        self.epoch += 1;
        for ri in 0..self.regions.len() {
            let r = &self.regions[ri];
            if !r.alive {
                continue;
            }
            let hit = r.blocks.iter().any(|b| {
                added.iter().any(|&pc| {
                    (pc >> 14) as u8 == b.slot && pc.wrapping_sub(b.start) < b.bytes.len() as u16 && pc >= b.start
                })
            });
            if hit {
                self.kill(ri);
            }
        }
    }

    /// Forget all compiled code.
    fn flush(&mut self) {
        self.epoch += 1;
        self.dead = 0;
        self.want_flush = false;
        self.regions.clear();
        self.batches.clear();
        for ent in self.entries.values_mut() {
            for e in ent.iter_mut() {
                e.region = 0;
                e.handle = core::ptr::null();
                if e.count >= 2 {
                    e.flags |= WARM;
                }
                e.count = 0;
                e.flags &= !(NOCOMPILE | PENDING);
            }
        }
        for m in self.mems.values_mut() {
            m.code.fill(0);
            for p in m.pages.iter_mut() {
                p.clear();
            }
        }
    }

    // ------------------------------------------------------------ compiling

    fn peek(&self, addr: u16) -> u8 {
        // SAFETY: map pointers are valid during run.
        unsafe { *self.map.read[(addr >> 14) as usize].add(addr as usize & 0x3FFF) }
    }

    /// The block starting at `pc` under the current map, or None if its
    /// first instruction cannot be compiled.
    fn form_block(&self, pc: u16) -> Option<BlockPlan> {
        let slot = (pc >> 14) as usize;
        let id = self.map.id[slot] as u32;
        let mem = self.mems.get(&id)?;
        let mut insts = Vec::new();
        let mut a = pc;
        loop {
            if !insts.is_empty() && (self.any_stops && Self::is_stop(&self.stops, a)) {
                break;
            }
            if insts.len() >= self.opts.max_block_insts {
                break;
            }
            if (a >> 14) as usize != slot {
                break;
            }
            let Some(info) = decode(|x| self.peek(x), a) else { break };
            let off = a as usize & 0x3FFF;
            if off + info.len as usize > 0x4000 {
                break; // crosses into the next slot: interpreted
            }
            // An opcode byte that keeps being modified: interpreted.
            let hot_opcode =
                (0..info.len as usize).any(|k| info.operands & (1 << k) == 0 && mem.smc[off + k] >= 3);
            if hot_opcode {
                break;
            }
            insts.push(InstPlan { pc: a, info });
            a = a.wrapping_add(info.len as u16);
            if info.ends_block() {
                break;
            }
        }
        if insts.is_empty() {
            return None;
        }
        let len = a.wrapping_sub(pc) as usize;
        let off = pc as usize & 0x3FFF;
        let bytes: Vec<u8> = (0..len).map(|k| self.peek(pc.wrapping_add(k as u16))).collect();
        let mut volatile = vec![false; len];
        for ip in &insts {
            let o = ip.pc.wrapping_sub(pc) as usize;
            for k in 0..ip.info.len as usize {
                if ip.info.operands & (1 << k) != 0 && mem.smc[off + o + k] >= 1 {
                    volatile[o + k] = true;
                }
            }
        }
        Some(BlockPlan { start: pc, slot, id, insts, bytes, volatile })
    }

    /// Static successors of a block (targets of the last instruction).
    fn successors(b: &BlockPlan) -> Vec<u16> {
        let last = b.insts.last().unwrap();
        let end = b.end();
        let o = last.pc.wrapping_sub(b.start) as usize;
        let operand_volatile = (0..last.info.len as usize).any(|k| last.info.operands & (1 << k) != 0 && b.volatile[o + k]);
        let tgt = |t: u16| if operand_volatile { None } else { Some(t) };
        let mut v = Vec::new();
        match last.info.flow {
            Flow::Next | Flow::CondRet | Flow::Repeat => v.push(end),
            Flow::Jump(t) => v.extend(tgt(t)),
            Flow::CondJump(t) | Flow::Call(t) | Flow::CondCall(t) => {
                v.extend(tgt(t));
                v.push(end);
            }
            Flow::Ret | Flow::Indirect | Flow::Halt | Flow::Ei => {}
        }
        v
    }

    fn form_region(&self, root: u16) -> Vec<BlockPlan> {
        let mut blocks = Vec::new();
        let mut insts = 0;
        let mut queue = VecDeque::new();
        let mut visited = std::collections::HashSet::new();
        queue.push_back(root);
        visited.insert(root);
        while let Some(pc) = queue.pop_front() {
            if blocks.len() >= self.opts.max_region_blocks || insts >= self.opts.max_region_insts {
                break;
            }
            let Some(b) = self.form_block(pc) else { continue };
            insts += b.insts.len();
            for s in Self::successors(&b) {
                if visited.contains(&s) {
                    continue;
                }
                visited.insert(s);
                if self.any_stops && Self::is_stop(&self.stops, s) {
                    continue;
                }
                let e = self.entry(s);
                // Region formation follows control flow only into blocks
                // that tier 0 has reached at least twice.
                if (e.count >= 2 || e.flags & WARM != 0) && e.flags & NOCOMPILE == 0 {
                    queue.push_back(s);
                }
            }
            blocks.push(b);
        }
        blocks
    }

    /// Compile a region rooted at `root`: now (true: it can run) or in the
    /// background (false: keep interpreting until it is installed).
    fn compile(&mut self, root: u16) -> bool {
        let plan = self.form_region(root);
        if plan.is_empty() {
            self.entry_mut(root).flags |= NOCOMPILE;
            return false;
        }
        let job = Job { epoch: self.epoch, plan, stops: self.stop_list.clone() };
        if std::env::var_os("Z80JIT_TRACE").is_some() {
            eprintln!(
                "z80-jit: request root {root:04X} t={} epoch {}: {} blocks {} insts [{}]",
                self.ctx.t,
                self.epoch,
                job.plan.len(),
                job.insts(),
                job.plan.iter().map(|b| format!("{:04X}", b.start)).collect::<Vec<_>>().join(" ")
            );
        }
        let cfg = jit::Config { passes: self.opts.passes.clone(), codegen: self.opts.codegen };
        if self.opts.background {
            let w = self
                .workers
                .get_or_insert_with(|| Workers::new(self.opts.compile_threads, self.opts.batch, self.opts.batch_insts, cfg));
            // Every block of the region waits for it: none of them starts
            // another (overlapping) compile meanwhile.
            for b in &job.plan {
                if let Some(ent) = self.entries.get_mut(&(b.slot as u8, b.id)) {
                    ent[b.start as usize & 0x3FFF].flags |= PENDING;
                }
            }
            w.send(job);
            false
        } else {
            let t0 = Instant::now();
            let codegen = self.opts.codegen;
            let tm = self.tm.get_or_insert_with(|| jit::target_machine(codegen));
            let done = jit::compile_batch(vec![job], &cfg, tm);
            let dt = t0.elapsed();
            self.stats.max_compile = self.stats.max_compile.max(dt);
            self.install(done);
            true
        }
    }

    /// Install what the background compiler finished.
    fn poll_compiler(&mut self) {
        while let Some(d) = self.workers.as_mut().and_then(|w| w.try_recv()) {
            self.install(d);
        }
    }

    /// Register compiled regions. They are verified against memory before
    /// they first run (memory may have changed while they were compiled).
    fn install(&mut self, done: Done) {
        let Done { batch, funcs, ir_time, opt_time, codegen_time } = done;
        if std::env::var_os("Z80JIT_TRACE").is_some() {
            eprintln!(
                "z80-jit: batch of {} regions, {} blocks, {} insts: ir {ir_time:?} opt {opt_time:?} codegen {codegen_time:?}",
                funcs.len(),
                funcs.iter().map(|f| f.plan.len()).sum::<usize>(),
                funcs.iter().flat_map(|f| f.plan.iter()).map(|b| b.insts.len()).sum::<usize>()
            );
        }
        self.stats.ir_time += ir_time;
        self.stats.opt_time += opt_time;
        self.stats.codegen_time += codegen_time;
        let total = ir_time + opt_time + codegen_time;
        self.stats.compile_time += total;
        if self.opts.background {
            self.stats.max_compile = self.stats.max_compile.max(total);
        }
        let bi = self.batches.len();
        let mut live = 0;
        for c in funcs {
            if c.epoch != self.epoch {
                // Compiled before a flush or with other stop points.
                if std::env::var_os("Z80JIT_TRACE").is_some() {
                    eprintln!("z80-jit: discarding a region of epoch {} (now {})", c.epoch, self.epoch);
                }
                for b in &c.plan {
                    if let Some(ent) = self.entries.get_mut(&(b.slot as u8, b.id)) {
                        ent[b.start as usize & 0x3FFF].flags &= !PENDING;
                    }
                }
                continue;
            }
            live += 1;
            self.install_region(c, bi);
        }
        if live > 0 {
            self.batches.push(Some(LiveBatch { _batch: batch, live }));
        }
    }

    fn install_region(&mut self, c: jit::Compiled, bi: usize) {
        let plan = c.plan;
        let outs = c.outs;
        // SAFETY: the function has the signature `void(Z80*, Ctx*)`
        // (translate.rs) and lives as long as its batch, which is kept while
        // the region is alive.
        let func: unsafe extern "C" fn(*mut Z80, *mut Ctx) = unsafe { core::mem::transmute(c.func) };
        let ri = self.regions.len();
        let tag = ri as u32 + 1;
        // Stamp 0: not current, so the first entry goes through the dispatcher.
        let handle = Box::new(Handle { func: c.func, stamp: 0 });
        let hp: *const Handle = &*handle;
        let mut rblocks = Vec::with_capacity(plan.len());
        let mut pages: Vec<(u32, usize)> = Vec::new();
        for (k, b) in plan.iter().enumerate() {
            let fixed: Vec<bool> = b.volatile.iter().map(|v| !v).collect();
            {
                let stop = self.any_stops && Self::is_stop(&self.stops, b.start);
                let ent = self.entries.entry((b.slot as u8, b.id)).or_insert_with(new_entries);
                let e = &mut ent[b.start as usize & 0x3FFF];
                e.flags &= !PENDING;
                if e.region == 0 || k == 0 {
                    e.region = tag;
                    e.prefix_t = outs[k].prefix_t;
                    // A stop point must reach the dispatcher.
                    e.handle = if stop { core::ptr::null() } else { hp };
                }
            }
            let m = self.mems.entry(b.id).or_insert_with(Mem::new);
            let s = b.start as usize & 0x3FFF;
            for (j, &fx) in fixed.iter().enumerate() {
                if fx {
                    m.code[s + j] = 1;
                }
                let p = (s + j) >> 8;
                if !pages.contains(&(b.id, p)) {
                    pages.push((b.id, p));
                }
            }
            rblocks.push(RBlock { slot: b.slot as u8, id: b.id, start: b.start, bytes: b.bytes.clone(), fixed });
        }
        for (id, p) in pages {
            self.mems.get_mut(&id).unwrap().pages[p].push(ri as u32);
        }
        self.regions.push(Region {
            func,
            handle,
            batch: bi,
            alive: true,
            blocks: rblocks,
            // Never equal to a real generation: verified before first use.
            ver_all: 0,
            ver_run: 0,
            ver_key: 0,
            writable: true,
        });
        self.stats.regions += 1;
        self.stats.blocks += plan.len() as u64;
        self.stats.insts += plan.iter().map(|b| b.insts.len() as u64).sum::<u64>();
        for b in &plan {
            for ip in &b.insts {
                if self.compiled_at.insert((b.slot as u8, b.id, ip.pc)) {
                    self.stats.unique_insts += 1;
                }
            }
        }
    }

}
