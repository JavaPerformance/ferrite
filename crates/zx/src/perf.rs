//! Performance recording for the studio's performance view
//! (docs/studio/PERF.md): what each frame's T-states were spent on, in
//! bins of [`PERF_BIN_T`] T-states (busy, halted, in the interrupt, lost to
//! contention, with a PC sample), and the frame's events with their
//! T-states (interrupts and their returns, screen flips, paging, border,
//! beeper and AY writes, execution reaching probe addresses), and who lost
//! the T-states to contention (the instructions, the memory they touched).
//!
//! With [`PerfConfig::profile`] it also keeps the source-level profiler's
//! data (docs/compilers/DESIGN.md section 7): T-states and executions per
//! instruction address ([`PerfFrame::profile`]) and a call tree
//! ([`PerfFrame::calls`]) built by a call/return hook, both summing to
//! every T-state of the frame.
//!
//! Off by default. While it is on, frames run through the machine's
//! instruction-by-instruction path (as the frame budget meter's do), which
//! emulates exactly as the fast path: recording observes, it never changes
//! what the machine does. Turbo frames (CPU speed above 1x), RZX playback
//! and frames with the CPU held are not recorded.

/// T-states per bin of [`PerfFrame::bins`].
pub const PERF_BIN_T: u32 = 32;

/// Events kept per frame (more are counted in [`PerfFrame::dropped`]).
pub const PERF_MAX_EVENTS: usize = 8192;

/// Completed frames the machine keeps until they are taken.
const PERF_KEEP: usize = 64;

/// Contended memory is attributed in blocks of this many bytes.
pub const PERF_CONT_BLOCK: u16 = 8;

/// A hasher for the small integer keys of the contention maps (SipHash is
/// needlessly slow for a map updated on every contended access).
#[derive(Default, Clone, Copy)]
pub(crate) struct KeyHasher(u64);

impl std::hash::Hasher for KeyHasher {
    fn finish(&self) -> u64 {
        self.0.wrapping_mul(0x9E37_79B9_7F4A_7C15)
    }
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.write_u8(b);
        }
    }
    fn write_u8(&mut self, v: u8) {
        self.write_u64(v as u64);
    }
    fn write_u16(&mut self, v: u16) {
        self.write_u64(v as u64);
    }
    fn write_isize(&mut self, v: isize) {
        self.write_u64(v as u64);
    }
    fn write_u64(&mut self, v: u64) {
        self.0 = (self.0.rotate_left(17) ^ v).wrapping_mul(0x0000_0100_0000_01B3);
    }
}

type KeyMap<K> = std::collections::HashMap<K, u32, std::hash::BuildHasherDefault<KeyHasher>>;

/// What a contended memory access was ([`ContentionAt`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum AccessKind {
    /// An opcode fetch: code that runs from contended memory.
    Fetch,
    Read,
    Write,
}

/// Wait states lost to accesses of a block of contended memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContentionAt {
    pub kind: AccessKind,
    /// The RAM bank (0-7; the 48K's $4000 is bank 5) and the CPU address
    /// of the block's first byte (a multiple of [`PERF_CONT_BLOCK`]).
    pub bank: u8,
    pub addr: u16,
    pub t: u32,
}

/// What to record.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PerfConfig {
    /// Addresses whose execution is recorded ([`PerfKind::Probe`], before
    /// the instruction there runs).
    pub probes: Vec<u16>,
    /// The main program's stack, `lo..=hi`: its lowest SP is tracked only
    /// while SP is in there (so code that points SP into a buffer to fill
    /// it with PUSH does not count). `None`: anywhere.
    pub stack: Option<(u16, u16)>,
    /// The program waits from the instruction at `.0` until it reaches
    /// `.1` (the Kit's `fr_update` .. `fr_update.go`): contention there
    /// (interrupt routines excepted) costs nothing and is counted apart,
    /// in [`PerfFrame::contention_wait`], like a HALT's.
    pub wait: Option<(u16, u16)>,
    /// Routines to time ([`PerfFrame::routines`]): entry addresses.
    pub routines: Vec<u16>,
    /// The source-level profile: T-states and executions per address and
    /// the call tree ([`PerfFrame::profile`], [`PerfFrame::calls`]).
    pub profile: bool,
    /// Function entries for the call tree: execution arriving at one
    /// with SP below the current call's return slot is a call into it
    /// (indirect calls through `push hl / ret`, jumps into a routine); at
    /// the same depth it replaces the current call (a tail call, a
    /// routine falling into the next). CALL and RST are calls anyway.
    pub entries: Vec<u16>,
}

/// T-states and executions of the instruction at an address in a frame
/// ([`PerfFrame::profile`]). A HALT's halted time is its own; an
/// interrupt's acceptance is the first instruction of its routine's (with
/// no execution).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AddrCost {
    pub pc: u16,
    pub t: u32,
    pub count: u32,
}

/// How a node of the call tree was entered.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CallKind {
    /// The program outside any call seen (node 0).
    Root,
    /// A CALL, RST, or execution arriving at a configured entry.
    Call,
    /// A maskable interrupt: always a child of the root, so interrupt
    /// time is kept apart from the code it interrupted.
    Interrupt,
}

/// A node of a frame's call tree ([`PerfFrame::calls`]): one call path.
/// `self_t` are the T-states spent in the node itself (not in its
/// children); a node's inclusive time is its subtree's sum.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CallNode {
    /// The parent node (the root is its own parent).
    pub parent: u32,
    /// The routine's entry address (0 for the root).
    pub entry: u16,
    pub kind: CallKind,
    /// Calls that started in this frame.
    pub calls: u32,
    pub self_t: u32,
}

/// Calls deeper than this are not tracked (their time is their caller's).
const CALL_DEPTH: usize = 128;
/// Call-tree nodes per frame (more paths are folded into their parent).
const CALL_NODES: usize = 8192;

/// A call being run (the profile's shadow stack): its node in the frame
/// being recorded, its entry, kind, and where its return address is
/// (popped when SP rises above it).
#[derive(Clone, Copy, Debug)]
struct ShadowCall {
    node: u32,
    entry: u16,
    kind: CallKind,
    slot: u16,
}

/// The source-level profile being recorded.
struct Profiler {
    entry_map: Vec<u64>,
    /// Per address: T-states and executions this frame.
    t: Vec<u32>,
    n: Vec<u32>,
    touched: Vec<u16>,
    nodes: Vec<CallNode>,
    children: std::collections::HashMap<(u32, u16, CallKind), u32, std::hash::BuildHasherDefault<KeyHasher>>,
    stack: Vec<ShadowCall>,
}

impl Profiler {
    fn new(entries: &[u16]) -> Profiler {
        let mut entry_map = vec![0u64; 1024];
        for &a in entries {
            entry_map[(a >> 6) as usize] |= 1 << (a & 63);
        }
        Profiler {
            entry_map,
            t: vec![0; 65536],
            n: vec![0; 65536],
            touched: Vec::new(),
            nodes: Vec::new(),
            children: Default::default(),
            stack: Vec::new(),
        }
    }

    /// A frame starts: a new tree with the calls still open in it.
    fn begin(&mut self) {
        self.nodes.clear();
        self.children.clear();
        self.nodes.push(CallNode { parent: 0, entry: 0, kind: CallKind::Root, calls: 0, self_t: 0 });
        let mut parent = 0;
        for i in 0..self.stack.len() {
            let c = self.stack[i];
            let p = if c.kind == CallKind::Interrupt { 0 } else { parent };
            let node = self.child(p, c.entry, c.kind);
            self.stack[i].node = node;
            parent = node;
        }
    }

    fn child(&mut self, parent: u32, entry: u16, kind: CallKind) -> u32 {
        if let Some(&n) = self.children.get(&(parent, entry, kind)) {
            return n;
        }
        if self.nodes.len() >= CALL_NODES {
            return parent;
        }
        let n = self.nodes.len() as u32;
        self.nodes.push(CallNode { parent, entry, kind, calls: 0, self_t: 0 });
        self.children.insert((parent, entry, kind), n);
        n
    }

    fn push(&mut self, entry: u16, kind: CallKind, slot: u16) {
        if self.stack.len() >= CALL_DEPTH {
            return;
        }
        let parent = if kind == CallKind::Interrupt { 0 } else { self.stack.last().map_or(0, |c| c.node) };
        let node = self.child(parent, entry, kind);
        self.nodes[node as usize].calls += 1;
        self.stack.push(ShadowCall { node, entry, kind, slot });
    }

    #[inline]
    fn is_entry(&self, pc: u16) -> bool {
        self.entry_map[(pc >> 6) as usize] & (1 << (pc & 63)) != 0
    }

    /// Before an instruction at `pc` with `sp`: execution arriving at an
    /// entry is a call into it (unless it is the call just made).
    fn arrive(&mut self, pc: u16, sp: u16) {
        if !self.is_entry(pc) {
            return;
        }
        if let Some(top) = self.stack.last() {
            if top.entry == pc && top.slot == sp {
                return;
            }
            // (A call whose return slot is gone, or one at this same
            // depth: replaced.)
            while self.stack.last().is_some_and(|c| c.kind != CallKind::Interrupt && sp >= c.slot) {
                self.stack.pop();
            }
        }
        self.push(pc, CallKind::Call, sp);
    }

    /// Account a step (see [`PerfState::step`]).
    #[allow(clippy::too_many_arguments)]
    fn step(&mut self, at: u16, dt: u32, executed: bool, call: bool, ld_sp: bool, accepted: bool, sp0: u16, sp1: u16, pc1: u16) {
        if accepted {
            // The acceptance's T-states are the interrupt's.
            self.push(pc1, CallKind::Interrupt, sp1);
        }
        let to = if accepted { pc1 } else { at };
        let i = to as usize;
        if self.t[i] == 0 && self.n[i] == 0 {
            self.touched.push(to);
        }
        self.t[i] = self.t[i].wrapping_add(dt);
        if executed && !accepted {
            self.n[i] += 1;
        }
        let node = self.stack.last().map_or(0, |c| c.node) as usize;
        if let Some(n) = self.nodes.get_mut(node) {
            n.self_t = n.self_t.wrapping_add(dt);
        }
        if accepted {
            return;
        }
        if call && sp1 == sp0.wrapping_sub(2) {
            self.push(pc1, CallKind::Call, sp1);
        } else if !ld_sp {
            while self.stack.last().is_some_and(|c| sp1 > c.slot) {
                self.stack.pop();
            }
        }
    }

    /// The frame's profile, sorted by address, and its call tree.
    fn take(&mut self) -> (Vec<AddrCost>, Vec<CallNode>) {
        self.touched.sort_unstable();
        let mut out = Vec::with_capacity(self.touched.len());
        for &pc in &self.touched {
            let i = pc as usize;
            out.push(AddrCost { pc, t: self.t[i], count: self.n[i] });
            self.t[i] = 0;
            self.n[i] = 0;
        }
        self.touched.clear();
        (out, std::mem::take(&mut self.nodes))
    }
}

/// Calls of a routine that returned in a frame ([`PerfConfig::routines`]):
/// T-states from its entry to its return, interrupt routines and halted
/// time left out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RoutineCost {
    pub entry: u16,
    pub calls: u32,
    pub total: u64,
    pub min: u32,
    pub max: u32,
    /// Of `total`, wait states of contention; and the calls' least and
    /// most T-states without them (what a `;@ cost` counts).
    pub contention: u64,
    pub free_min: u32,
    pub free_max: u32,
}

/// A timed routine running: its entry, where it returns to and SP after
/// that, the clocks when it started (all T-states, those in interrupt
/// routines, halted), and whether it was called by an interrupt routine.
#[derive(Clone, Copy, Debug)]
struct CallOpen {
    entry: u16,
    ret: u16,
    sp: u16,
    start: u64,
    isr: u64,
    halted: u64,
    cont: u64,
    in_isr: bool,
}

/// How a bin's T-states were spent. `busy` includes `isr` and
/// `contended`; `busy + halted` is the bin's length (less at the frame's
/// end) unless the frame was not recorded whole.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PerfBin {
    /// The PC of the first instruction that started in this bin (valid
    /// when `has_pc`).
    pub pc: u16,
    pub busy: u8,
    pub halted: u8,
    /// Wait states inserted by contention (of the instructions that
    /// started in this bin).
    pub contended: u8,
    /// Busy T-states inside an interrupt routine.
    pub isr: u8,
    pub has_pc: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PerfKind {
    /// A maskable interrupt was accepted: `a` = the PC it interrupted (the
    /// return address), `sp` = SP before the acceptance pushed it.
    Int,
    /// The interrupt routine returned to the interrupted PC (`a`).
    IntEnd,
    /// Execution reached a probe address `a`; `b` = the word at `a + 1`
    /// (a CALL's target, for instance).
    Probe,
    /// A $7FFD write changed the displayed screen: `a` = 0 (bank 5) or 1
    /// (bank 7), `b` = the value written.
    Flip,
    /// A $7FFD write that changed the paging but not the screen: `b` = the
    /// value written.
    Paging,
    /// The border colour changed: `a` = the colour.
    Border,
    /// The speaker or MIC output changed: `a` = the value written to $FE.
    Beeper,
    /// An AY register write: `a` = the register (+16 for a TurboSound's
    /// second chip), `b` = the value.
    Ay,
    /// A beam race (`PerfFrame::races`): a write that changed the displayed
    /// screen on the line being drawn; `a` = the screen offset
    /// ($0000-$1AFF), `b` = the paper line. The first
    /// [`PERF_MAX_RACE_EVENTS`] of a frame are kept (the count has them all).
    Race,
}

/// Beam race events kept a frame ([`PerfKind::Race`]).
pub const PERF_MAX_RACE_EVENTS: u32 = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PerfEvent {
    /// T-states since the start of the frame.
    pub t: u32,
    pub kind: PerfKind,
    pub a: u16,
    pub b: u16,
    /// SP at the event (interrupts and probes; 0 for port writes).
    pub sp: u16,
}

/// One recorded frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PerfFrame {
    /// The frame's number (`Machine::frame_count` while it ran).
    pub frame: u64,
    /// T-states in the frame.
    pub total: u32,
    /// The model's line length, interrupt length (T-states) and the
    /// T-state of the top-left paper pixel: the beam's position.
    pub line_t: u32,
    pub int_len: u32,
    pub paper_t: u32,
    pub busy: u32,
    pub halted: u32,
    pub contention: u32,
    /// Busy T-states inside interrupt routines.
    pub isr: u32,
    /// Bins of [`PERF_BIN_T`] T-states.
    pub bins: Vec<PerfBin>,
    pub events: Vec<PerfEvent>,
    /// Events not kept (over [`PERF_MAX_EVENTS`]).
    pub dropped: u32,
    /// Contention while waiting, which costs nothing: halted, or in the
    /// program's wait ([`PerfConfig::wait`]) out of interrupt routines. In
    /// neither `contention_code` nor `contention_mem`.
    pub contention_wait: u32,
    /// Contention by instruction (its address; a HALT's for the halted
    /// time): every wait state of the frame but the waits', `(pc, T)`.
    pub contention_code: Vec<(u16, u32)>,
    /// Contention by the memory accessed, the waits' excepted (the rest,
    /// `contention - contention_wait` minus these, was I/O and internal
    /// cycles).
    pub contention_mem: Vec<ContentionAt>,
    /// Beam races: CPU writes that changed the displayed screen and landed
    /// on the paper line the beam was drawing (a pixel byte of that line, or an
    /// attribute of its character row while the beam was inside the row),
    /// so part of it shows the old bytes and part the new.
    pub races: u32,
    /// The races by paper line (192 entries; empty when there were none).
    pub race_lines: Vec<u16>,
    /// Timed routines that returned in this frame.
    pub routines: Vec<RoutineCost>,
    /// Interrupts accepted in this frame.
    pub ints: u8,
    /// The deepest interrupt stack seen in the frame: bytes below the
    /// interrupted SP (the return address included).
    pub isr_depth: u16,
    /// The main program's lowest SP in the frame (inside the configured
    /// stack window).
    pub main_sp_min: Option<u16>,
    /// Every instruction of the frame was recorded (false when recording
    /// started in the middle, or the debugger single-stepped through it).
    pub complete: bool,
    /// The frame's T-state counter when its first recorded instruction
    /// started, and after its last one (past `total` when it ran over the
    /// frame's end): the T-states recorded are `t_end - t_start`.
    pub t_start: u32,
    pub t_end: u32,
    /// With [`PerfConfig::profile`]: T-states and executions per address
    /// (sorted by address), summing to `t_end - t_start`.
    pub profile: Vec<AddrCost>,
    /// With [`PerfConfig::profile`]: the call tree (node 0 is the root),
    /// its `self_t` summing to `t_end - t_start`.
    pub calls: Vec<CallNode>,
}

/// An interrupt routine being run: where it returns to, SP after its
/// return, its lowest SP so far, the frame it started in.
#[derive(Clone, Copy, Debug)]
struct IsrOpen {
    ret: u16,
    sp: u16,
    min_sp: u16,
    frame: u64,
}

/// The machine's recording state.
pub(crate) struct PerfState {
    pub config: PerfConfig,
    probe_map: Vec<u64>,
    /// The frame being recorded (valid while `started`).
    cur: PerfFrame,
    /// This frame is being recorded (from its start or a resume).
    pub started: bool,
    done: std::collections::VecDeque<PerfFrame>,
    isr: Vec<IsrOpen>,
    cont_code: KeyMap<u16>,
    /// In the program's wait ([`PerfConfig::wait`]), out of interrupts.
    waiting: bool,
    routine_map: Vec<u64>,
    calls: Vec<CallOpen>,
    /// T-states recorded before this frame; all of them busy in interrupt
    /// routines, and halted (the timed routines' clocks).
    elapsed: u64,
    isr_t: u64,
    halted_t: u64,
    /// Contention so far: busy outside interrupt routines, and inside.
    cont_main: u64,
    cont_isr: u64,
    /// The last frame recorded (open calls do not survive a gap).
    last_frame: Option<u64>,
    costs: std::collections::HashMap<u16, RoutineCost>,
    profiler: Option<Box<Profiler>>,
}

impl PerfState {
    pub fn new(config: PerfConfig) -> PerfState {
        let mut probe_map = vec![0u64; 1024];
        for &a in &config.probes {
            probe_map[(a >> 6) as usize] |= 1 << (a & 63);
        }
        let mut routine_map = vec![0u64; 1024];
        for &a in &config.routines {
            routine_map[(a >> 6) as usize] |= 1 << (a & 63);
        }
        let profiler = config.profile.then(|| Box::new(Profiler::new(&config.entries)));
        PerfState {
            profiler,
            config,
            probe_map,
            routine_map,
            calls: Vec::new(),
            elapsed: 0,
            isr_t: 0,
            halted_t: 0,
            cont_main: 0,
            cont_isr: 0,
            last_frame: None,
            costs: Default::default(),
            cur: PerfFrame::default(),
            started: false,
            done: Default::default(),
            isr: Vec::new(),
            cont_code: Default::default(),
            waiting: false,
        }
    }

    /// Forget the frame in progress and the open interrupt routines (a
    /// reset, a state loaded).
    pub fn interrupt(&mut self) {
        self.started = false;
        self.isr.clear();
        self.waiting = false;
        self.calls.clear();
        if let Some(p) = self.profiler.as_mut() {
            p.stack.clear();
        }
    }

    /// A frame starts (`cpu_len` T-states long, `timing` the model's).
    pub fn begin(&mut self, frame: u64, cpu_len: u32, timing: &crate::timing::Timing, complete: bool, t: u32) {
        let n = cpu_len.div_ceil(PERF_BIN_T) as usize + 1;
        if let Some(p) = self.profiler.as_mut() {
            if !complete || self.last_frame.is_none_or(|l| l + 1 != frame) {
                p.stack.clear();
            }
            p.begin();
        }
        self.cur = PerfFrame {
            frame,
            total: cpu_len,
            t_start: t,
            t_end: t,
            line_t: timing.line_len,
            int_len: timing.int_len,
            paper_t: timing.first_pixel,
            bins: vec![PerfBin::default(); n],
            complete,
            ..Default::default()
        };
        self.started = true;
        self.cont_code.clear();
        self.costs.clear();
        if !complete || self.last_frame.is_none_or(|l| l + 1 != frame) {
            self.calls.clear();
        }
    }

    #[inline]
    pub fn is_routine(&self, pc: u16) -> bool {
        self.routine_map[(pc >> 6) as usize] & (1 << (pc & 63)) != 0
    }

    /// Execution reached a timed routine's entry at `t` (of this frame),
    /// `ret` on top of the stack and `sp` the SP after its return. (Again
    /// after an interrupt taken there: the same call.)
    pub fn enter(&mut self, entry: u16, ret: u16, sp: u16, t: u32) {
        if self.calls.last().is_some_and(|c| c.entry == entry && c.sp == sp && c.ret == ret) {
            return;
        }
        if self.calls.len() >= 32 {
            self.calls.remove(0);
        }
        self.calls.push(CallOpen {
            entry,
            ret,
            sp,
            start: self.elapsed + t as u64,
            isr: self.isr_t,
            halted: self.halted_t,
            cont: if self.isr.is_empty() { self.cont_main } else { self.cont_main + self.cont_isr },
            in_isr: !self.isr.is_empty(),
        });
    }

    /// Waiting ([`PerfConfig::wait`]) and out of interrupt routines.
    pub fn waiting(&self) -> bool {
        self.waiting && self.isr.is_empty()
    }

    #[inline]
    pub fn is_probe(&self, pc: u16) -> bool {
        self.probe_map[(pc >> 6) as usize] & (1 << (pc & 63)) != 0
    }

    pub fn mark_incomplete(&mut self) {
        self.cur.complete = false;
    }

    /// The source-level profile is on (the machine then tells [`Self::step`]
    /// what kind of instruction ran).
    #[inline]
    pub fn profiling(&self) -> bool {
        self.profiler.is_some()
    }

    /// Before the instruction at `pc` runs with `sp` (not halted): the
    /// call tree's arrival at an entry.
    #[inline]
    pub fn arrive(&mut self, pc: u16, sp: u16) {
        if let Some(p) = self.profiler.as_mut() {
            p.arrive(pc, sp);
        }
    }

    /// The profile's part of a step: `call` (CALL / RST) and `ld_sp` (LD
    /// SP,...: SP moved, no call returned) describe the instruction at
    /// `pc`.
    #[allow(clippy::too_many_arguments)]
    #[inline]
    pub fn profile_step(&mut self, t0: u32, t1: u32, halted: bool, pc: u16, call: bool, ld_sp: bool, accepted: bool, sp0: u16, sp1: u16, pc1: u16) {
        self.cur.t_end = t1;
        if let Some(p) = self.profiler.as_mut() {
            let at = if halted && !accepted { pc.wrapping_sub(1) } else { pc };
            p.step(at, t1.saturating_sub(t0), !halted, call, ld_sp, accepted, sp0, sp1, pc1);
        }
    }

    /// Account one step: from `t0` to `t1`, `halted` before it, `cont`
    /// wait states, `pc`/`sp0` before it and `sp1` after it, whether it
    /// accepted an interrupt, PC after it. Events go to `events`.
    #[allow(clippy::too_many_arguments)]
    pub fn step(
        &mut self,
        events: &mut PerfEvents,
        t0: u32,
        t1: u32,
        halted: bool,
        cont: u32,
        pc: u16,
        sp0: u16,
        sp1: u16,
        accepted: bool,
        pc1: u16,
    ) {
        let f = &mut self.cur;
        if accepted {
            f.ints = f.ints.saturating_add(1);
            events.push(PerfEvent { t: t0, kind: PerfKind::Int, a: pc, b: 0, sp: sp0 });
            // A routine still open from two frames ago never returned the
            // usual way (it reset SP, or jumped back): forget it.
            let frame = f.frame;
            self.isr.retain(|o| o.frame + 2 > frame);
            if self.isr.len() >= 8 {
                self.isr.remove(0);
            }
            self.isr.push(IsrOpen { ret: pc, sp: sp0, min_sp: sp1, frame });
        }
        let in_isr = !self.isr.is_empty();
        let dt = t1.saturating_sub(t0);
        if halted {
            f.halted += dt;
        } else {
            f.busy += dt;
            if in_isr {
                f.isr += dt;
            }
        }
        if halted {
            self.halted_t += dt as u64;
        } else if in_isr {
            self.isr_t += dt as u64;
            self.cont_isr += cont as u64;
        } else {
            self.cont_main += cont as u64;
        }
        // A timed routine returned (and any that fell through into it, or
        // were left by a jump out of them).
        if !self.calls.is_empty()
            && let Some(i) = self.calls.iter().position(|c| c.ret == pc1 && c.sp == sp1)
        {
            let now = self.elapsed + t1 as u64;
            for c in self.calls.drain(i..) {
                if c.ret != pc1 || c.sp != sp1 {
                    continue;
                }
                // (An interrupt routine's own calls count its time.)
                let idle = (self.halted_t - c.halted) + if c.in_isr { 0 } else { self.isr_t - c.isr };
                let t = (now - c.start).saturating_sub(idle).min(u32::MAX as u64) as u32;
                let cont = if c.in_isr { self.cont_main + self.cont_isr } else { self.cont_main } - c.cont;
                let free = t.saturating_sub(cont.min(u32::MAX as u64) as u32);
                let e = self.costs.entry(c.entry).or_insert(RoutineCost {
                    entry: c.entry,
                    min: u32::MAX,
                    free_min: u32::MAX,
                    ..Default::default()
                });
                e.calls += 1;
                e.total += t as u64;
                e.min = e.min.min(t);
                e.max = e.max.max(t);
                e.contention += cont;
                e.free_min = e.free_min.min(free);
                e.free_max = e.free_max.max(free);
            }
        }
        f.contention += cont;
        // Halted: the HALT itself (PC is past it).
        let at = if halted && !accepted { pc.wrapping_sub(1) } else { pc };
        if cont > 0 {
            // (`events.waiting` was in effect during the step: the bus
            // counted its memory accesses the same way.)
            if events.waiting {
                f.contention_wait += cont;
            } else {
                *self.cont_code.entry(at).or_insert(0) += cont;
            }
        }
        // The bins this step covers.
        let first = (t0 / PERF_BIN_T) as usize;
        if let Some(b) = f.bins.get_mut(first) {
            if !b.has_pc {
                b.pc = at;
                b.has_pc = true;
            }
            b.contended = b.contended.saturating_add(cont.min(255) as u8);
        }
        let mut t = t0;
        while t < t1 {
            let i = (t / PERF_BIN_T) as usize;
            let end = ((i as u32 + 1) * PERF_BIN_T).min(t1);
            let n = (end - t).min(255) as u8;
            let Some(b) = f.bins.get_mut(i) else { break };
            if halted {
                b.halted = b.halted.saturating_add(n);
            } else {
                b.busy = b.busy.saturating_add(n);
                if in_isr {
                    b.isr = b.isr.saturating_add(n);
                }
            }
            t = end;
        }
        // The stacks.
        if let Some(top) = self.isr.last_mut() {
            top.min_sp = top.min_sp.min(sp1);
            f.isr_depth = f.isr_depth.max(top.sp.wrapping_sub(top.min_sp));
            if pc1 == top.ret && sp1 == top.sp && !accepted {
                self.isr.pop();
                events.push(PerfEvent { t: t1, kind: PerfKind::IntEnd, a: pc1, b: 0, sp: sp1 });
            }
        } else if self.config.stack.is_none_or(|(lo, hi)| (lo..=hi).contains(&sp1)) {
            f.main_sp_min = Some(f.main_sp_min.map_or(sp1, |m| m.min(sp1)));
        }
        // The wait, for the next step (the machine sets `events.waiting`
        // before it runs: its memory accesses are counted as it runs).
        if let Some((from, to)) = self.config.wait {
            if pc1 == from {
                self.waiting = true;
            } else if pc1 == to {
                self.waiting = false;
            }
        }
    }

    /// The frame ended: keep it (with the bus's events) if it was recorded.
    pub fn end(&mut self, events: &mut PerfEvents) {
        if !self.started {
            events.clear();
            self.isr.clear();
            return;
        }
        self.started = false;
        let mut f = std::mem::take(&mut self.cur);
        self.elapsed += f.total as u64;
        self.last_frame = Some(f.frame);
        if let Some(p) = self.profiler.as_mut() {
            (f.profile, f.calls) = p.take();
        }
        f.routines = self.costs.drain().map(|(_, c)| c).collect();
        f.routines.sort_unstable_by_key(|c| c.entry);
        f.events = std::mem::replace(&mut events.list, Vec::with_capacity(256));
        f.dropped = std::mem::take(&mut events.dropped);
        f.race_lines = std::mem::take(&mut events.race_lines);
        events.race_events = 0;
        f.races = f.race_lines.iter().map(|&n| n as u32).sum();
        f.contention_code = self.cont_code.drain().collect();
        f.contention_code.sort_unstable_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        f.contention_mem = events
            .cont_mem
            .drain()
            .map(|((kind, bank, addr), t)| ContentionAt { kind, bank, addr, t })
            .collect();
        f.contention_mem.sort_unstable_by(|a, b| b.t.cmp(&a.t).then((a.kind, a.bank, a.addr).cmp(&(b.kind, b.bank, b.addr))));
        if self.done.len() >= PERF_KEEP {
            self.done.pop_front();
        }
        self.done.push_back(f);
    }

    pub fn take(&mut self) -> Vec<PerfFrame> {
        self.done.drain(..).collect()
    }
}

/// Events collected by the bus (and the machine) during a frame.
#[derive(Default)]
pub(crate) struct PerfEvents {
    pub list: Vec<PerfEvent>,
    pub dropped: u32,
    /// Wait states by (kind, bank, block address).
    pub cont_mem: KeyMap<(AccessKind, u8, u16)>,
    /// The program is waiting: its accesses are not counted in `cont_mem`.
    pub waiting: bool,
    /// Beam races by paper line ([`PerfFrame::race_lines`]).
    pub race_lines: Vec<u16>,
    /// Race events pushed this frame.
    pub race_events: u32,
}

impl PerfEvents {
    #[inline]
    pub fn push(&mut self, e: PerfEvent) {
        if self.list.len() < PERF_MAX_EVENTS {
            self.list.push(e);
        } else {
            self.dropped += 1;
        }
    }

    pub fn clear(&mut self) {
        self.list.clear();
        self.dropped = 0;
        self.cont_mem.clear();
        self.race_lines.clear();
        self.race_events = 0;
    }

    /// A write to the displayed screen at `off` raced the beam on paper
    /// line `line`, at `t`.
    pub fn race(&mut self, line: u8, t: u32, off: u16) {
        if self.race_lines.is_empty() {
            self.race_lines = vec![0; 192];
        }
        let n = &mut self.race_lines[line as usize];
        *n = n.saturating_add(1);
        if self.race_events < PERF_MAX_RACE_EVENTS {
            self.race_events += 1;
            self.push(PerfEvent { t, kind: PerfKind::Race, a: off, b: line as u16, sp: 0 });
        }
    }

    /// `t` wait states lost to an access of `addr` in `bank`.
    #[inline]
    pub fn contended(&mut self, kind: AccessKind, bank: u8, addr: u16, t: u32) {
        if self.waiting {
            return;
        }
        *self.cont_mem.entry((kind, bank, addr & !(PERF_CONT_BLOCK - 1))).or_insert(0) += t;
    }
}
