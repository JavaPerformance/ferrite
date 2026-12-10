//! The machine: CPU + bus, frame loop, ROM traps, tape deck, files.

use std::collections::VecDeque;

use crate::bus::Bus;
use crate::files::{self, FileKind};
use crate::ld_bytes;
use crate::rzx::{self, Rzx};
use crate::snapshot::{self, Snapshot};
use crate::{
    roms, tape_start, FrameStatus, JoystickKind, Key, LoadInfo, LoadKind, Model, Options, RzxStatus,
    SnapshotFormat, Tape128Mode, TapeStart, TapeStartReason, TapeStatus,
};
use z80::Z80;
use zx_tape::{TapWriter, Tape, TapePlayer};

// Exact states for time travel (docs/studio/S4.md).
mod exact;
pub use exact::MachineExtras;

/// 48K ROM LD-BYTES and SA-BYTES entry points.
const LD_BYTES: u16 = 0x0556;
const SA_BYTES: u16 = 0x04C2;
/// LD-SAMPLE, the ROM loader's edge-detection loop.
const LD_SAMPLE: u16 = 0x05ED;
/// T-states from the edge that ends the last bit LD-BYTES reads to its
/// return to SA/LD-RET: it samples EAR every 59 T (more with I/O
/// contention), then about 160 T of instructions. The mean, measured
/// against the ROM (tests/ld_bytes_trap.rs).
const LD_BYTES_RETURN: u64 = 200;
/// From the block's last edge to LD-BYTES giving up on the next bit
/// (`ld_bytes::edges_after`), measured as for `LD_BYTES_RETURN`; and the
/// delay each edge it sees meanwhile adds.
const LD_BYTES_TIMEOUT: u64 = 5_230;
const LD_BYTES_EDGE_WAIT: u64 = 358;

/// Turbo mode with a tape that auto-play may start or stop: the engine
/// runs in slices of this many T-states, and after a slice that read EAR
/// the interpreter runs for up to `PROBE_READS` EAR reads (see
/// `Machine::probe_loader`).
const PROBE_SLICE: u64 = 70_000;
const PROBE_READS: u32 = 24;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Watch {
    No,
    Start,
    Stop,
}

/// Keep at most this much unread sound (seconds) if nobody takes it.
const MAX_AUDIO_SECONDS: f64 = 1.0;

#[derive(Default)]
struct LoaderDetect {
    last_t: u64,
    last_b: u8,
    count: u32,
    /// The tape was started by loader detection or a ROM trap (so it may
    /// also be stopped automatically).
    auto_started: bool,
    /// Loader-like EAR reads in a row (the last read was one when > 0).
    good_run: u32,
    /// When (absolute T) the stop rule last stopped the tape. A loader
    /// back within `DECK_RUN_ON` finds the tape where a deck would be.
    auto_stopped_at: Option<u64>,
}

/// A tape that auto-play stopped this recently (2 s) starts again where a
/// deck that kept playing would be, if a loader can still find the next
/// block from there (`Machine::deck_run_on`).
const DECK_RUN_ON: u64 = 7_000_000;

enum RzxMode {
    Off,
    Playing { rzx: Rzx, segment: usize, frame: usize, played: usize, total: usize, desyncs: usize },
    /// A reset or snapshot load while recording starts a new segment.
    Recording { segments: Vec<rzx::Segment> },
}

/// A step over / step out / run to in progress.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StepMode {
    /// Stop when PC reaches this address.
    To(u16),
    /// Stop after a return instruction leaves SP above this value.
    Out(u16),
}

/// Stop points of `run_to_points` (source-level stepping).
struct StepPoints {
    map: Vec<u64>,
    conditions: std::collections::HashMap<u16, crate::Condition>,
    skip_interrupts: bool,
    /// Return slots of the interrupt routines running (accepted since the
    /// points were set).
    isr: Vec<u16>,
}

/// One step of automatic typing.
#[derive(Clone, Debug)]
struct AutoKey {
    frame: u64,
    keys: Vec<Key>,
    down: bool,
}

/// A ZX Spectrum.
pub struct Machine {
    pub(crate) cpu: Z80,
    /// Boxed: the bus is most of the machine's size (5.6 KB), and a machine
    /// built on a small stack (a microcontroller task) should not need
    /// several copies of it there.
    pub(crate) bus: Box<Bus>,
    options: Options,
    /// Frames since the last reset.
    pub(crate) frames: u64,
    key_count: [u8; 40],
    autotype: VecDeque<AutoKey>,
    breakpoints: Vec<u16>,
    bp_map: Vec<u64>,
    skip_bp: Option<u16>,
    loader: LoaderDetect,
    saved: TapWriter,
    sample_hz: f64,
    audio: Vec<f32>,
    /// Inside a frame that stopped at a breakpoint.
    mid_frame: bool,
    rzx: RzxMode,
    disk_names: [Option<String>; 2],
    /// The CPU is not run (a native program drives the machine).
    cpu_held: bool,
    /// Tones queued by `beep` while the CPU is held: (frequency, T-states).
    tones: VecDeque<(f64, u64)>,
    tone_phase: f64,
    tone_level: bool,
    /// A ROM image replacing the model's own (custom ROM or Interface 2
    /// cartridge), kept across resets.
    custom_rom: Option<Vec<u8>>,
    /// The levels of the loaded .slt file, by level number (`slt_trap`).
    slt: Option<Box<[Option<Vec<u8>>]>>,
    /// How the inserted tape was last started on a 128K model.
    tape_start: Option<TapeStart>,
    /// The inserted tape's file name (for `Tape128Mode::Auto`).
    tape_name: String,
    /// This recording needs the ROM to sample the tape signal.
    tape_real_signal: bool,
    /// Runs the CPU in turbo mode (`bus.turbo > 1`).
    engine: Box<dyn z80::fast::Engine + Send>,
    /// Stop points currently given to the engine, and as a bitmap.
    engine_stops: Vec<u16>,
    stop_map: Vec<u64>,
    // Debugger
    conditions: std::collections::HashMap<u16, crate::Condition>,
    stop_reason: Option<crate::StopReason>,
    step_mode: Option<StepMode>,
    /// `run_to_points`: the points, and the interrupt routines entered
    /// since (their return slots).
    points: Option<Box<StepPoints>>,
    instructions: u64,
    trace: Option<(usize, VecDeque<crate::TraceEntry>)>,
    profile: Option<Vec<u32>>,
    /// Frame usage being accumulated, and the last complete one.
    usage: Option<crate::FrameUsage>,
    last_usage: Option<crate::FrameUsage>,
    /// Performance recording (`set_perf`).
    perf: Option<Box<crate::perf::PerfState>>,
}

/// These specific recordings reached play through the real signal in the
/// compatibility sweep. Match the unwrapped file bytes so other editions
/// and unrelated tapes with the same name still use the fast ROM trap.
/// The edge accelerator and host fast-forward remain available.
fn tape_requires_real_signal(data: &[u8]) -> bool {
    const RECORDINGS: &[(usize, u64)] = &[
        (1733, 0x923a573f657d3930), // Master Mind
        (3645, 0xccfc99fcc19be38d), // Anagrams
        (4190, 0x373d90adc466ab74), // Alien Blaster
        (5856, 0xebbcaf1bb043011a), // Gardener of Doom
        (6096, 0x24684a8d500f5416), // Galaxis
        (18174, 0x620df1854cca804d), // Warren, The
        (20351, 0xf475a3add42e3b62), // Xen
        (21966, 0x47ddd1940b97fcae), // Admiral Graf Spee
        (34225, 0x097e078b446a58a2), // Pitfall ZX
        (35293, 0x814a7cd8fe7ea8f7), // Hajoverseny
        (39924, 0xb7eb836320113666), // Thompson Twins Adventure, The
    ];
    if !RECORDINGS.iter().any(|(size, _)| *size == data.len()) {
        return false;
    }
    let hash = data.iter().fold(0xcbf29ce484222325u64, |h, &b| (h ^ u64::from(b)).wrapping_mul(0x100000001b3));
    RECORDINGS.contains(&(data.len(), hash))
}

impl Machine {
    /// A powered-on machine of the given model with its Amstrad ROMs.
    pub fn new(model: Model) -> Machine {
        let mut m = Machine {
            cpu: Z80::new(),
            bus: Box::new(Bus::new(model, &roms::for_model(model))),
            options: Options::default(),
            frames: 0,
            key_count: [0; 40],
            autotype: VecDeque::new(),
            breakpoints: Vec::new(),
            bp_map: vec![0; 1024],
            skip_bp: None,
            loader: LoaderDetect::default(),
            saved: TapWriter::new(),
            sample_hz: 48_000.0,
            audio: Vec::new(),
            mid_frame: false,
            rzx: RzxMode::Off,
            disk_names: [None, None],
            cpu_held: false,
            custom_rom: None,
            slt: None,
            tape_start: None,
            tape_name: String::new(),
            tape_real_signal: false,
            tones: VecDeque::new(),
            tone_phase: 0.0,
            tone_level: false,
            engine: Box::new(z80::fast::Interpreter::default()),
            engine_stops: Vec::new(),
            stop_map: vec![0; 1024],
            conditions: Default::default(),
            stop_reason: None,
            step_mode: None,
            points: None,
            instructions: 0,
            trace: None,
            profile: None,
            usage: None,
            last_usage: None,
            perf: None,
        };
        m.apply_options();
        m.apply_rates();
        m
    }

    /// `Machine::new` on the heap. A `Machine` is small (its bus is boxed),
    /// so this mostly saves the caller a move; it is the constructor to use
    /// on a small stack.
    pub fn new_boxed(model: Model) -> Box<Machine> {
        Box::new(Machine::new(model))
    }

    pub fn model(&self) -> Model {
        self.bus.model
    }

    /// Switch model (power cycle). An inserted tape stays in the deck.
    pub fn set_model(&mut self, model: Model) {
        let tape = self.bus.tape.take();
        let mut disks = [None, None];
        if let Some(f) = self.bus.fdc.as_mut() {
            disks = [f.eject(0), f.eject(1)];
        }
        let turbo = self.bus.turbo;
        let divmmc = self.bus.divmmc.take();
        let beta = self.bus.beta.take();
        let if1 = self.bus.if1.take();
        let printer = self.bus.printer.take();
        let gun = self.bus.gun.take();
        // The access map (the debugger's, the memory budget's) stays on.
        let access = self.bus.access.is_some();
        let custom = self.custom_rom.as_ref().filter(|r| r.len() == roms::size_for_model(model));
        self.bus = Box::new(match custom {
            Some(rom) => Bus::new(model, &rom.chunks(0x4000).collect::<Vec<_>>()),
            None => Bus::new(model, &roms::for_model(model)),
        });
        self.bus.set_turbo(turbo);
        self.cpu = Z80::new();
        self.bus.tape = tape;
        self.bus.divmmc = divmmc;
        if let Some(d) = self.bus.divmmc.as_mut() {
            d.reset(true);
        }
        if let Some(mut b) = beta {
            b.reset();
            self.bus.load_trdos_rom(b.rom());
            self.bus.beta = Some(b);
        }
        if let Some(i) = if1 {
            self.bus.load_if1_rom(i.rom());
            self.bus.if1 = Some(i);
        }
        self.bus.printer = printer;
        if access {
            self.bus.access = Some(vec![0; 65536]);
        }
        self.bus.gun = gun.map(|mut g| {
            g.set_timing(beam_timing(model));
            g
        });
        self.bus.update_paging();
        if let Some(f) = self.bus.fdc.as_mut() {
            for (i, d) in disks.into_iter().enumerate() {
                if let Some(d) = d {
                    f.insert(i, d);
                }
            }
        }
        if let Some(p) = self.bus.tape.as_mut() {
            p.set_cpu_hz(model.cpu_hz());
            p.set_48k_mode(model.is_48k_class());
        }
        self.apply_options();
        self.apply_rates();
        self.after_reset();
        self.bus.refresh_hooks();
        self.engine.invalidate();
        self.rzx_new_segment();
    }

    /// Go back to the model's own ROM (power cycle).
    pub fn remove_custom_rom(&mut self) {
        if self.custom_rom.take().is_some() {
            self.set_model(self.bus.model);
        }
    }

    pub fn has_custom_rom(&self) -> bool {
        self.custom_rom.is_some()
    }

    pub fn options(&self) -> &Options {
        &self.options
    }

    pub fn set_options(&mut self, options: Options) {
        self.options = options;
        self.apply_options();
    }

    fn apply_options(&mut self) {
        let o = &self.options;
        let b = &mut self.bus;
        b.issue2 = o.issue2;
        b.tape_sound = o.tape_sound;
        b.beeper_volume = o.beeper_volume.clamp(0.0, 1.0);
        b.ay.set_chip(o.ay_chip);
        b.ay.set_stereo(o.ay_stereo);
        b.ay.set_volume(o.ay_volume.clamp(0.0, 1.0));
        b.mouse_enabled = o.kempston_mouse;
        // A TurboSound card brings both AYs, so on a 16K/48K it gives the
        // first one too (lib.rs `Options::turbosound`).
        b.ay_on_48k = o.ay_on_48k || o.turbosound;
        b.specdrum = o.specdrum;
        b.covox = o.covox;
        if o.turbosound && b.ay2.is_none() {
            let mut ay2 = zx_sound::Ay::new(o.ay_chip);
            ay2.set_clock_divider(2);
            b.ay2 = Some(ay2);
        } else if !o.turbosound {
            b.ay2 = None;
            b.ay_current = 0;
        }
        if let Some(ay2) = b.ay2.as_mut() {
            ay2.set_chip(o.ay_chip);
            ay2.set_stereo(o.ay_stereo);
            ay2.set_volume(o.ay_volume.clamp(0.0, 1.0));
        }
        b.set_late_timings(o.late_timings);
        b.ulaplus_available = o.ulaplus;
        if !o.ulaplus {
            b.ulaplus.enabled = false;
        }
    }

    fn apply_rates(&mut self) {
        let cpu = self.bus.model.cpu_hz();
        self.bus.left.set_rates(cpu, self.sample_hz);
        self.bus.right.set_rates(cpu, self.sample_hz);
    }

    /// `hard`: power cycle (memory cleared); otherwise the reset button.
    pub fn reset(&mut self, hard: bool) {
        self.bus.reset(hard);
        if hard {
            self.cpu = Z80::new();
        } else {
            self.cpu.reset();
        }
        self.bus.t = 0;
        self.bus.tape_t = 0;
        self.after_reset();
        self.engine.invalidate();
        self.rzx_new_segment();
    }

    fn after_reset(&mut self) {
        if let Some(p) = self.perf.as_mut() {
            p.interrupt();
        }
        self.frames = 0;
        self.autotype.clear();
        self.release_all_keys();
        self.mid_frame = false;
        self.skip_bp = None;
        if let Some(p) = self.bus.tape.as_mut() {
            p.stop();
        }
        self.loader = LoaderDetect::default();
    }

    /// Non-maskable interrupt.
    pub fn nmi(&mut self) {
        self.cpu.nmi();
    }

    // ------------------------------------------------------------ frames

    /// Emulate one video frame (or up to a breakpoint).
    pub fn run_frame(&mut self) -> FrameStatus {
        self.bus.refresh_hooks();
        // "Step off the breakpoint we stopped at" only applies to the
        // instruction we are standing on.
        if self.skip_bp.is_some_and(|pc| pc != self.cpu.pc) {
            self.skip_bp = None;
        }
        if matches!(self.rzx, RzxMode::Playing { .. }) {
            return self.run_frame_rzx();
        }
        if self.cpu_held {
            return self.run_frame_held();
        }
        // The Interface 1 needs every M1 and its /WAIT, and an .slt game's
        // level requests (ED FB) can be anywhere: no fast engine.
        if self.bus.turbo > 1 && !self.debug_active() && self.bus.if1.is_none() && self.slt.is_none() {
            return self.run_frame_fast();
        }
        if !self.mid_frame {
            self.start_frame();
        }
        let frame_len = self.bus.frame_cpu_len();
        if self.perf_active() {
            self.perf_begin(frame_len);
        }
        let any_bp = !self.breakpoints.is_empty();
        let debug = self.debug_active();
        // The ROM tape traps are never used while recording an RZX (its
        // frames must replay the real loader); paging is checked through
        // `basic_rom_paged`, which the bus keeps up to date.
        let traps = self.bus.rzx_rec.is_none();
        if !any_bp && !debug {
            // Nothing can stop the frame: there is nothing to step off.
            self.skip_bp = None;
            while self.bus.t < frame_len {
                let pc = self.cpu.pc;
                if pc < 0x0600 && traps && self.bus.basic_rom_paged() {
                    if (pc == LD_BYTES || pc == SA_BYTES) && self.rom_trap(pc) {
                        continue;
                    }
                    if pc == LD_SAMPLE && self.options.tape_accelerate {
                        self.accelerate_ld_sample();
                    }
                }
                if self.slt.is_some() {
                    self.slt_trap(pc);
                }
                if self.cpu.halted && self.halt_skippable() {
                    // Halted until the next interrupt, which cannot come
                    // before the frame ends: run the HALT's M1 cycles in one go.
                    let n = self.bus.halt_until(self.cpu.pc, frame_len);
                    let c = &mut self.cpu;
                    c.r = (c.r & 0x80) | (c.r.wrapping_add(n as u8) & 0x7F);
                    c.q = 0;
                    c.ld_a_ir = false;
                    self.instructions += n as u64;
                    continue;
                }
                self.bus.insn_pc = pc;
                self.cpu.step(&mut *self.bus);
                self.instructions += 1;
                if let Some(t) = self.bus.ear_read.take() {
                    self.detect_loader(t);
                }
            }
        } else {
            while self.bus.t < frame_len {
                let pc = self.cpu.pc;
                if self.check_stop(pc) {
                    self.mid_frame = true;
                    return FrameStatus { breakpoint: true, tape_loading: self.tape_loading() };
                }
                if pc < 0x0600 && traps && self.bus.basic_rom_paged() {
                    if (pc == LD_BYTES || pc == SA_BYTES) && self.rom_trap(pc) {
                        continue;
                    }
                    if pc == LD_SAMPLE && self.options.tape_accelerate {
                        self.accelerate_ld_sample();
                    }
                }
                if self.slt.is_some() {
                    self.slt_trap(pc);
                }
                self.bus.insn_pc = pc;
                if debug {
                    if self.debug_step() {
                        self.mid_frame = true;
                        return FrameStatus { breakpoint: true, tape_loading: self.tape_loading() };
                    }
                } else {
                    self.cpu.step(&mut *self.bus);
                    self.instructions += 1;
                }
                if let Some(t) = self.bus.ear_read.take() {
                    self.detect_loader(t);
                }
            }
        }
        self.mid_frame = false;
        let loading = self.tape_loading();
        self.end_frame();
        FrameStatus { breakpoint: false, tape_loading: loading }
    }

    /// A halted CPU will only do HALT M1 cycles until the frame ends: no NMI
    /// or interrupt can be accepted at this boundary (the INT window only
    /// opens at the start of a frame, and IFF1 cannot change while halted),
    /// and nothing observes M1 cycles.
    fn halt_skippable(&self) -> bool {
        let c = &self.cpu;
        // (EI right before a HALT is used up by the HALT itself; a state
        // that says otherwise goes through the ordinary step first.)
        !c.nmi_pending
            && !c.ei_pending
            && !(c.iff1 && self.bus.int_asserted())
            && self.bus.divmmc.is_none()
            && self.bus.if1.is_none()
            && self.bus.beta.is_none()
    }

    fn debug_active(&self) -> bool {
        self.bus.access.is_some()
            || self.bus.watches.any
            || self.trace.is_some()
            || self.profile.is_some()
            || self.step_mode.is_some()
            || self.points.is_some()
            || self.usage.is_some()
            || self.perf_active()
    }

    /// Performance recording is on and this frame can be recorded (at the
    /// real CPU speed).
    fn perf_active(&self) -> bool {
        self.perf.is_some() && self.bus.turbo == 1
    }

    /// Start recording the frame, unless it already is (resuming after a
    /// breakpoint). A frame resumed after recording was switched on is
    /// recorded from there, as incomplete.
    fn perf_begin(&mut self, frame_len: u32) {
        let Some(p) = self.perf.as_mut() else { return };
        if p.started {
            return;
        }
        if self.bus.perf.is_none() {
            self.bus.perf = Some(Default::default());
        }
        self.bus.perf_mark = self.bus.contention_t;
        p.begin(self.frames, frame_len, &self.bus.timing, !self.mid_frame, self.bus.t);
    }

    /// Before executing at `pc`: a breakpoint (whose condition holds) or the
    /// target of a step stops here. Resuming from the stop executes it.
    fn check_stop(&mut self, pc: u16) -> bool {
        if self.skip_bp == Some(pc) {
            self.skip_bp = None;
            return false;
        }
        if self.step_mode == Some(StepMode::To(pc)) {
            self.step_mode = None;
            self.stop_reason = Some(crate::StopReason::Step { pc });
            self.skip_bp = Some(pc);
            return true;
        }
        if let Some(p) = self.points.as_deref()
            && p.map[(pc >> 6) as usize] & (1 << (pc & 63)) != 0
            && !(p.skip_interrupts && !p.isr.is_empty())
        {
            let hold = match p.conditions.get(&pc) {
                Some(cond) => {
                    let bus = &self.bus;
                    let peek = |a: u16| bus.peek(a);
                    cond.eval(&crate::debug::Ctx { cpu: &self.cpu, peek: &peek, t: bus.t, frame: self.frames })
                }
                None => true,
            };
            if hold {
                self.points = None;
                self.stop_reason = Some(crate::StopReason::Step { pc });
                self.skip_bp = Some(pc);
                return true;
            }
        }
        if self.bp_map[(pc >> 6) as usize] & (1 << (pc & 63)) != 0 {
            if let Some(cond) = self.conditions.get(&pc) {
                let bus = &self.bus;
                let peek = |a: u16| bus.peek(a);
                let ctx = crate::debug::Ctx { cpu: &self.cpu, peek: &peek, t: bus.t, frame: self.frames };
                if !cond.eval(&ctx) {
                    return false;
                }
            }
            self.stop_reason = Some(crate::StopReason::Breakpoint { pc });
            self.skip_bp = Some(pc);
            return true;
        }
        false
    }

    /// One instruction with tracing, profiling, watchpoints and step out.
    /// Returns true if execution must stop after it.
    fn debug_step(&mut self) -> bool {
        let pc = self.cpu.pc;
        let t0 = self.bus.t;
        if let Some((cap, ring)) = &mut self.trace {
            if ring.len() >= *cap {
                ring.pop_front();
            }
            let c = &self.cpu;
            ring.push_back(crate::TraceEntry {
                pc,
                af: c.af,
                bc: c.bc,
                de: c.de,
                hl: c.hl,
                ix: c.ix,
                iy: c.iy,
                sp: c.sp,
                t: t0,
                frame: self.frames,
            });
        }
        let is_return = matches!(self.step_mode, Some(StepMode::Out(_))) && {
            let op = self.bus.peek(pc);
            op == 0xC9
                || (op & 0xC7) == 0xC0
                || (op == 0xED && (self.bus.peek(pc.wrapping_add(1)) & 0xC7) == 0x45)
        };
        let sp0 = self.cpu.sp;
        let halted = self.cpu.halted;
        let (acks0, cont0) = (self.bus.int_acks, self.bus.contention_t);
        let perf = self.perf.as_deref().is_some_and(|p| p.started);
        if perf && let Some(p) = self.perf.as_deref() {
            let probe = (!halted && p.is_probe(pc))
                .then(|| self.bus.peek(pc.wrapping_add(1)) as u16 | (self.bus.peek(pc.wrapping_add(2)) as u16) << 8);
            // Contention while halted or in the program's wait costs nothing.
            let waiting = halted || p.waiting();
            let routine = (!halted && p.is_routine(pc))
                .then(|| self.bus.peek(sp0) as u16 | (self.bus.peek(sp0.wrapping_add(1)) as u16) << 8);
            if let Some(ev) = self.bus.perf.as_deref_mut() {
                if let Some(b) = probe {
                    ev.push(crate::perf::PerfEvent { t: t0, kind: crate::perf::PerfKind::Probe, a: pc, b, sp: sp0 });
                }
                ev.waiting = waiting;
            }
            if let (Some(ret), Some(p)) = (routine, self.perf.as_deref_mut()) {
                p.enter(pc, ret, sp0.wrapping_add(2), t0);
            }
        }
        // The source-level profile's call/return hook: what kind of
        // instruction this is (CALL or RST; LD SP).
        let (call, ld_sp) = if perf && !halted && self.perf.as_deref().is_some_and(|p| p.profiling()) {
            if let Some(p) = self.perf.as_deref_mut() {
                p.arrive(pc, sp0);
            }
            let op = self.bus.peek(pc);
            let op2 = self.bus.peek(pc.wrapping_add(1));
            let call = op == 0xCD || (op & 0xC7) == 0xC4 || (op & 0xC7) == 0xC7;
            let ld_sp = op == 0x31 || op == 0xF9 || ((op == 0xDD || op == 0xFD) && op2 == 0xF9) || (op == 0xED && op2 == 0x7B);
            (call, ld_sp)
        } else {
            (false, false)
        };
        self.cpu.step(&mut *self.bus);
        self.instructions += 1;
        if let Some(pts) = self.points.as_deref_mut() {
            // Interrupt routines entered while stepping run through.
            let sp = self.cpu.sp;
            if self.bus.int_acks != acks0 {
                pts.isr.push(sp);
            } else {
                while pts.isr.last().is_some_and(|&s| sp > s) {
                    pts.isr.pop();
                }
            }
        }
        if perf
            && let (Some(p), Some(ev)) = (self.perf.as_deref_mut(), self.bus.perf.as_deref_mut())
        {
            let cont = self.bus.contention_t.wrapping_sub(cont0);
            let accepted = self.bus.int_acks != acks0;
            p.step(ev, t0, self.bus.t, halted, cont, pc, sp0, self.cpu.sp, accepted, self.cpu.pc);
            p.profile_step(t0, self.bus.t, halted, pc, call, ld_sp, accepted, sp0, self.cpu.sp, self.cpu.pc);
        }
        if let Some(u) = &mut self.usage {
            let dt = self.bus.t.saturating_sub(t0);
            if halted {
                u.halted += dt;
            } else {
                u.busy += dt;
                let line_len = self.bus.timing.line_len * self.bus.turbo;
                let line = (t0 / line_len) as usize;
                if let Some(slot) = u.busy_per_line.get_mut(line) {
                    *slot = slot.saturating_add(dt.min(u16::MAX as u32) as u16);
                }
            }
        }
        if let Some(p) = &mut self.profile {
            p[pc as usize] = p[pc as usize].saturating_add(self.bus.t.saturating_sub(t0).max(1));
        }
        if let Some((kind, address, value)) = self.bus.watches.hit.take() {
            self.stop_reason = Some(crate::StopReason::Watch { kind, address, value, pc });
            return true;
        }
        if let Some(StepMode::Out(sp)) = self.step_mode
            && is_return
            && self.cpu.sp > sp
            && self.cpu.sp != sp0
        {
            self.step_mode = None;
            self.stop_reason = Some(crate::StopReason::Step { pc: self.cpu.pc });
            return true;
        }
        false
    }

    /// Turbo / warp: the CPU gets `turbo` times the T-states of a frame,
    /// run by the fast engine without contention; the picture is drawn
    /// when the frame ends and the sound is scaled back to real time.
    fn run_frame_fast(&mut self) -> FrameStatus {
        if !self.mid_frame {
            self.start_frame();
        }
        let frame_cpu = self.bus.frame_cpu_len() as u64;
        // /INT lasts 32 (or 36) T-states of CPU time, whatever the speed: a
        // longer window would let fast code take several interrupts a frame.
        let int_end = self.bus.timing.int_len as u64;
        self.update_engine_stops();
        let mut t = self.bus.t as u64;
        while t < frame_cpu {
            let c = &self.cpu;
            // Interrupts (and NMIs) go through the interpreter.
            if c.nmi_pending || (t < int_end && c.iff1 && !c.ei_pending) {
                self.bus.t = t as u32;
                self.cpu.step(&mut *self.bus);
                t = self.bus.t as u64;
                continue;
            }
            if self.bus.divmmc.as_ref().is_some_and(|d| d.mapped()) || self.bus.beta.as_ref().is_some_and(|b| b.active()) {
                // DivMMC's 8 KB pages do not fit the engines' 16 KB slots:
                // step its code with the interpreter.
                self.bus.t = t as u32;
                self.cpu.step(&mut *self.bus);
                t = self.bus.t as u64;
                continue;
            }
            if self.cpu.halted {
                // Nothing happens until the next interrupt: skip there,
                // with the R increments the HALT's M1 cycles would make.
                let steps = (frame_cpu - t).div_ceil(4);
                t += 4 * steps;
                let r = self.cpu.r;
                self.cpu.r = (r & 0x80) | (r.wrapping_add(steps as u8) & 0x7F);
                break;
            }
            let mut until = if t < int_end && !self.cpu.iff1 { int_end.min(frame_cpu) } else { frame_cpu };
            // Tape auto-play needs the CPU's B at each EAR read (loader
            // detection), which an engine cannot report: run in slices and
            // look at the program with the interpreter after a slice that
            // read EAR.
            let watch = self.watch_loader();
            if watch != Watch::No {
                self.bus.ear_read = None;
                until = until.min(t + PROBE_SLICE);
            }
            // An engine never stops at its first instruction, so a stop
            // point we are standing on (after an interrupt, at the start of
            // a frame...) is handled here.
            let pc = self.cpu.pc;
            let at_stop = self.stop_map[(pc >> 6) as usize] & (1 << (pc & 63)) != 0;
            let (nt, exit) = if at_stop && self.skip_bp != Some(pc) {
                (t, z80::fast::Exit::Stop)
            } else if at_stop {
                // Resuming from a breakpoint on a stop point: run that
                // instruction the way a stop point runs (trap or
                // interpreter), then carry on.
                self.skip_bp = None;
                self.bus.t = t as u32;
                if (pc == LD_BYTES || pc == SA_BYTES) && self.bus.basic_rom_paged() && self.rom_trap(pc) {
                    self.engine.invalidate();
                } else {
                    self.cpu.step(&mut *self.bus);
                }
                (self.bus.t as u64, z80::fast::Exit::Time)
            } else {
                self.engine.run(&mut self.cpu, &mut *self.bus, t, until)
            };
            t = nt;
            match exit {
                z80::fast::Exit::Ei => {
                    // The instruction after EI runs before any interrupt.
                    self.bus.t = t as u32;
                    self.cpu.step(&mut *self.bus);
                    t = self.bus.t as u64;
                }
                z80::fast::Exit::Stop => {
                    self.bus.t = t as u32;
                    let pc = self.cpu.pc;
                    if self.check_stop(pc) {
                        self.mid_frame = true;
                        return FrameStatus { breakpoint: true, tape_loading: self.tape_loading() };
                    }
                    if (pc == LD_BYTES || pc == SA_BYTES) && self.bus.basic_rom_paged() && self.rom_trap(pc) {
                        self.engine.invalidate();
                    } else {
                        self.cpu.step(&mut *self.bus);
                    }
                    t = self.bus.t as u64;
                }
                z80::fast::Exit::Halt | z80::fast::Exit::Time => {}
            }
            if watch != Watch::No
                && let Some(et) = self.bus.ear_read.take()
            {
                // The slice's last read counts as Fuse's rule counts a
                // read over 1000 T-states after the one before (whatever
                // B is); then the interpreter looks at the next reads.
                if watch == Watch::Stop && self.bus.frame_base + et as u64 > self.loader.last_t + 1000 {
                    self.detect_loader(et);
                }
                t = self.probe_loader(t, frame_cpu);
            }
        }
        self.bus.t = t as u32;
        self.mid_frame = false;
        let loading = self.tape_loading();
        self.end_frame();
        FrameStatus { breakpoint: false, tape_loading: loading }
    }

    /// What tape auto-play may do: start a stopped tape, or stop one it
    /// started.
    fn watch_loader(&self) -> Watch {
        if !self.options.tape_auto_play {
            return Watch::No;
        }
        match &self.bus.tape {
            Some(p) if p.is_playing() && self.loader.auto_started => Watch::Stop,
            Some(p) if !p.is_playing() && !p.at_end() => Watch::Start,
            _ => Watch::No,
        }
    }

    /// Turbo mode: run the program with the interpreter for a moment (up
    /// to `PROBE_READS` EAR reads or `PROBE_SLICE / 8` T-states) so that
    /// loader detection sees B at each read. Stops early at a stop point
    /// (trap, breakpoint), a HALT, or when the tape starts or stops.
    /// Returns the new T-state counter.
    fn probe_loader(&mut self, mut t: u64, frame_cpu: u64) -> u64 {
        let end = (t + PROBE_SLICE / 8).min(frame_cpu);
        let playing = self.bus.tape.as_ref().is_some_and(|p| p.is_playing());
        let mut reads = 0;
        while t < end && reads < PROBE_READS && !self.cpu.halted && !self.cpu.nmi_pending {
            let pc = self.cpu.pc;
            if self.stop_map[(pc >> 6) as usize] & (1 << (pc & 63)) != 0 {
                break;
            }
            self.bus.t = t as u32;
            self.cpu.step(&mut *self.bus);
            self.instructions += 1;
            t = self.bus.t as u64;
            if let Some(et) = self.bus.ear_read.take() {
                reads += 1;
                self.detect_loader(et);
                if self.bus.tape.as_ref().is_some_and(|p| p.is_playing()) != playing {
                    break;
                }
            }
        }
        self.engine.invalidate();
        t
    }

    /// A frame with the CPU held: the picture is drawn from memory, queued
    /// BEEP tones are played, the keyboard is live.
    fn run_frame_held(&mut self) -> FrameStatus {
        self.start_frame();
        let frame_len = self.bus.timing.frame_len as u64;
        let cpu_hz = self.bus.model.cpu_hz();
        let mut t = 0u64;
        while t < frame_len {
            let Some(&(freq, remaining)) = self.tones.front() else { break };
            let half = cpu_hz / (2.0 * freq.max(1.0));
            // Next edge of the square wave.
            let to_edge = ((half - self.tone_phase).max(1.0)) as u64;
            let span = to_edge.min(remaining).min(frame_len - t);
            t += span;
            self.tone_phase += span as f64;
            let rem = remaining - span;
            if self.tone_phase >= half {
                self.tone_phase -= half;
                self.tone_level = !self.tone_level;
                let v = (self.bus.port_fe & !0x10) | if self.tone_level { 0x10 } else { 0 };
                self.bus.port_fe = v;
                self.bus.update_speaker(t.min(frame_len - 1) as u32);
            }
            if rem == 0 {
                self.tones.pop_front();
                self.tone_phase = 0.0;
            } else if let Some(front) = self.tones.front_mut() {
                front.1 = rem;
            }
        }
        if self.tones.is_empty() && self.bus.port_fe & 0x10 != 0 {
            self.bus.port_fe &= !0x10;
            self.tone_level = false;
            self.bus.update_speaker(0);
        }
        self.bus.t = self.bus.frame_cpu_len();
        self.end_frame();
        FrameStatus::default()
    }

    /// Hold the CPU: `run_frame` then only draws the picture from memory,
    /// plays tones queued with `beep` and keeps the keyboard live. Used to
    /// run programs compiled to native code against the Spectrum's screen.
    pub fn set_cpu_held(&mut self, held: bool) {
        self.cpu_held = held;
        if !held {
            self.tones.clear();
        }
    }

    pub fn cpu_held(&self) -> bool {
        self.cpu_held
    }

    /// Queue a BEEP (duration in seconds, pitch in semitones above middle
    /// C) to play while the CPU is held.
    pub fn beep(&mut self, duration: f64, pitch: f64) {
        let freq = 261.625_565_3 * 2f64.powf(pitch / 12.0);
        let t = (duration.max(0.0) * self.bus.model.cpu_hz()) as u64;
        if t > 0 {
            self.tones.push_back((freq, t));
        }
    }

    /// Seconds of queued BEEP sound still to play.
    pub fn beep_pending(&self) -> f64 {
        self.tones.iter().map(|&(_, t)| t as f64).sum::<f64>() / self.bus.model.cpu_hz()
    }

    /// The 6912-byte screen (bitmap then attributes) being displayed.
    pub fn screen_mut(&mut self) -> &mut [u8] {
        self.engine.invalidate();
        let bank = self.bus.screen_bank;
        &mut self.bus.bank_mut(bank)[..6912]
    }

    pub fn set_border(&mut self, colour: u8) {
        self.bus.border = colour & 7;
        self.bus.port_fe = (self.bus.port_fe & !7) | (colour & 7);
    }

    /// Pressed keys per half-row (bit set = pressed), as port 0xFE sees
    /// them (joystick interfaces that map to keys included).
    /// The inputs the program has read since the last
    /// [`reset_input_probe`](Self::reset_input_probe): keyboard half-rows,
    /// Kempston and Fuller joystick ports. A frontend resets it after a
    /// load and reads it a few seconds into play to show which keys matter.
    pub fn input_probe(&self) -> crate::InputProbe {
        self.bus.input_probe
    }

    pub fn reset_input_probe(&mut self) {
        self.bus.input_probe = crate::InputProbe::default();
    }

    pub fn key_matrix(&self) -> [u8; 8] {
        std::array::from_fn(|r| self.bus.keys[r] | self.bus.joy_keys[r])
    }

    fn update_engine_stops(&mut self) {
        let mut stops = self.breakpoints.clone();
        if self.bus.tape.is_some() || self.options.tape_fast_load || self.options.tape_fast_save {
            stops.extend([LD_BYTES, SA_BYTES]);
        }
        if let Some(d) = &self.bus.divmmc {
            stops.extend(d.trap_pcs());
        }
        if self.bus.beta.is_some() {
            stops.extend(0x3D00..=0x3DFF);
        }
        if stops != self.engine_stops {
            self.engine.set_stops(&stops);
            self.stop_map.fill(0);
            for &pc in &stops {
                self.stop_map[(pc >> 6) as usize] |= 1 << (pc & 63);
            }
            self.engine_stops = stops;
        }
    }

    /// CPU speed: 1 = the real machine, cycle-exact (default). Above 1 the
    /// CPU runs that many times faster (up to 4096) while picture, sound
    /// and interrupts stay at 50 Hz: programs that compute (BASIC, demos
    /// that draw, chess...) run faster, games that wait for the frame do
    /// not. No contention or beam racing in turbo; tapes load faster.
    /// RZX playback and recording always run at 1.
    pub fn set_cpu_speed(&mut self, multiplier: u32) {
        let m = if matches!(self.rzx, RzxMode::Off) { multiplier.clamp(1, 4096) } else { 1 };
        if m == self.bus.turbo {
            return;
        }
        // Keep the position in the frame.
        let pos = self.bus.t as u64 * m as u64 / self.bus.turbo as u64;
        let tape_pos = self.bus.tape_t as u64 * m as u64 / self.bus.turbo as u64;
        self.bus.set_turbo(m);
        self.bus.t = pos as u32;
        self.bus.tape_t = tape_pos as u32;
        self.engine.invalidate();
    }

    pub fn cpu_speed(&self) -> u32 {
        self.bus.turbo
    }

    /// Replace the engine used in turbo mode (e.g. the LLVM recompiler).
    pub fn set_engine(&mut self, engine: Box<dyn z80::fast::Engine + Send>) {
        self.engine = engine;
        self.engine_stops.clear();
        self.engine.set_stops(&[]);
    }

    /// Back to the built-in interpreter for turbo mode.
    pub fn set_default_engine(&mut self) {
        self.set_engine(Box::new(z80::fast::Interpreter::default()));
    }

    pub fn engine_name(&self) -> &'static str {
        self.engine.name()
    }

    /// Entries into native code by the active CPU engine.
    pub fn compiled_calls(&self) -> u64 {
        self.engine.compiled_calls()
    }

    fn start_frame(&mut self) {
        while let Some(a) = self.autotype.front() {
            if a.frame > self.frames {
                break;
            }
            let a = self.autotype.pop_front().unwrap();
            for k in a.keys {
                self.key(k, a.down);
            }
        }
    }

    fn end_frame(&mut self) {
        let len = self.bus.timing.frame_len;
        let cpu_len = self.bus.frame_cpu_len();
        let end = self.bus.frame_base + cpu_len as u64;
        if let Some(i) = self.bus.if1.as_mut() {
            i.update(end);
        }
        if let Some(p) = self.bus.printer.as_mut() {
            p.update(end);
        }
        // The Beta 128's controller runs on when the program leaves it
        // alone (it unloads the head, the drive light goes out, 15
        // revolutions after the last command).
        if let Some(b) = self.bus.beta.as_mut() {
            b.advance(end);
        }
        if let Some(p) = self.perf.as_mut() {
            match self.bus.perf.as_deref_mut() {
                Some(ev) => p.end(ev),
                None => p.interrupt(),
            }
        }
        if let Some(u) = &mut self.usage {
            u.total = cpu_len;
            u.contention = self.bus.contention_t;
            let lines = u.busy_per_line.len();
            self.last_usage = Some(std::mem::replace(
                u,
                crate::FrameUsage { busy_per_line: vec![0; lines], ..Default::default() },
            ));
        }
        self.bus.contention_t = 0;
        self.bus.perf_mark = 0;
        self.bus.catch_up_tape(cpu_len);
        self.bus.end_frame_video();
        let b = &mut self.bus;
        b.ay.end_frame(len, &mut b.left, &mut b.right);
        if let Some(ay2) = b.ay2.as_mut() {
            ay2.end_frame(len, &mut b.left, &mut b.right);
        }
        b.left.end_frame(len);
        b.right.end_frame(len);
        let n = b.left.samples_avail().min(b.right.samples_avail());
        let start = self.audio.len();
        self.audio.resize(start + 2 * n, 0.0);
        b.left.read_samples(&mut self.audio[start..], n, 2);
        b.right.read_samples(&mut self.audio[start + 1..], n, 2);
        let cap = (MAX_AUDIO_SECONDS * self.sample_hz) as usize * 2;
        if self.audio.len() > cap {
            let excess = self.audio.len() - cap;
            self.audio.drain(..excess);
        }

        if let RzxMode::Recording { segments } = &mut self.rzx
            && let Some(seg) = segments.last_mut()
        {
            let inputs = b.rzx_rec.as_mut().map(std::mem::take).unwrap_or_default();
            seg.frames.push(rzx::Frame { fetches: b.m1.min(0xFFFF) as u16, inputs });
        }
        b.m1 = 0;
        // A Z80 instruction can finish past the video frame boundary. Carry
        // its extra cycles into the next frame so the CPU and beam stay in phase.
        b.frame_base += cpu_len as u64;
        b.t -= cpu_len;
        b.tape_t = b.tape_t.saturating_sub(cpu_len);
        b.ear_reads = 0;
        // The tape stopped itself (a stop block, the end): it is no longer
        // auto-play's to stop — unless loader detection started it again
        // since, in this same frame.
        if let Some(p) = b.tape.as_mut()
            && p.take_stop_event()
            && !p.is_playing()
        {
            self.loader.auto_started = false;
        }
        self.frames += 1;
    }

    fn tape_loading(&self) -> bool {
        matches!(&self.bus.tape, Some(p) if p.is_playing()) && self.bus.ear_reads > 200
    }

    /// Fuse's loader detection: a loader samples EAR every few hundred
    /// T-states while counting edges in B (INC B / DEC B between reads).
    fn detect_loader(&mut self, t: u32) {
        // Absolute CPU time (a turbo frame is longer than `frame_len`).
        let now = self.bus.frame_base + t as u64;
        let dt = now.wrapping_sub(self.loader.last_t);
        let b = self.cpu.b();
        let db = b.wrapping_sub(self.loader.last_b);
        self.loader.last_t = now;
        self.loader.last_b = b;
        if !self.options.tape_auto_play {
            return;
        }
        let Some(p) = self.bus.tape.as_mut() else { return };
        if p.is_playing() {
            if !self.loader.auto_started {
                return;
            }
            // Fuse's rule, but one loader-like read among others does not
            // count as loading: the ROM's keyboard scan (every interrupt)
            // steps B from $FE to $FD once per scan, and that kept a tape
            // playing past the next header while a program waited for a
            // key (Snake, Dungeons of Doom, Rugby Manager: a BASIC loader
            // between two LOADs). A loader's reads come in runs.
            if dt > 1000 || (db != 1 && db != 0 && db != 0xFF) {
                self.loader.good_run = 0;
                self.loader.count += 1;
                if self.loader.count > 10 {
                    p.stop();
                    self.loader.count = 0;
                    self.loader.auto_started = false;
                    self.loader.auto_stopped_at = Some(now);
                }
            } else {
                if self.loader.good_run > 0 {
                    self.loader.count = 0;
                }
                self.loader.good_run = self.loader.good_run.saturating_add(1);
            }
        } else if !p.at_end() {
            if dt <= 500 && (db == 1 || db == 0xFF) {
                self.loader.count += 1;
                if self.loader.count > 10 {
                    self.bus.catch_up_tape(t);
                    self.deck_run_on(now);
                    if let Some(p) = self.bus.tape.as_mut() {
                        p.play();
                    }
                    self.loader.count = 0;
                    self.loader.auto_started = true;
                }
            } else {
                self.loader.count = 0;
            }
        }
    }

    /// The stop rule stopped the tape `DECK_RUN_ON` T-states ago or less,
    /// and a loader is back: the program was only between two loads (a
    /// BASIC loader running its next lines, reading the keyboard as it
    /// goes; Stop Virus). A deck would have played on, so the stopped tape
    /// moves to where it would be now, if a loader can still find the
    /// next block from there (a pause, a block's start, enough pilot tone
    /// for the ROM). Otherwise, or later, it stays where it stopped, the
    /// help auto-play gives. The tape is left stopped; the caller starts
    /// it. Returns true when it moved.
    fn deck_run_on(&mut self, now: u64) -> bool {
        let Some(at) = self.loader.auto_stopped_at.take() else { return false };
        let dt = now.saturating_sub(at);
        let Some(p) = self.bus.tape.as_mut() else { return false };
        if dt == 0 || dt > DECK_RUN_ON || p.is_playing() || p.at_end() {
            return false;
        }
        let back = p.position();
        p.play();
        p.advance(dt as u32);
        let moved = p.is_playing() && p.before_a_block(zx_tape::TapePlayer::PILOT_THE_ROM_NEEDS);
        if moved {
            p.stop();
        } else {
            p.set_position(&back);
        }
        moved
    }

    // ------------------------------------------------------------ ROM traps

    /// The Sinclair tape routine really is at `pc` (not a custom ROM).
    fn rom_routine_ok(&self, pc: u16) -> bool {
        let expect: &[u8] = match pc {
            LD_BYTES => &[0x14, 0x08, 0x15, 0xF3],
            SA_BYTES => &[0x21, 0x3F, 0x05, 0xE5],
            LD_SAMPLE => &[0x04, 0xC8, 0x3E, 0x7F],
            _ => return false,
        };
        expect.iter().enumerate().all(|(i, &b)| self.bus.peek(pc + i as u16) == b)
    }

    /// Skip whole iterations of the ROM's LD-SAMPLE loop that cannot see a
    /// tape edge, with exactly the effect running them would have had
    /// (B, R, A, F, Q, WZ and the clock, contention included):
    ///
    /// ```text
    /// 05ED INC B / RET Z / LD A,7F / IN A,(FE) / RRA / RET NC / XOR C /
    ///      AND 20 / JR Z,05ED                         (59 T + contention)
    /// ```
    fn accelerate_ld_sample(&mut self) {
        let c = &self.cpu;
        if c.iff1 || self.bus.internal_contended(c.ir()) || !self.rom_routine_ok(LD_SAMPLE) {
            return;
        }
        if !matches!(&self.bus.tape, Some(p) if p.is_playing()) {
            return;
        }
        let now = self.bus.t;
        self.bus.catch_up_tape(now);
        let Some(d) = self.bus.tape.as_ref().and_then(|p| p.next_edge()) else { return };
        let edge_t = now + d;
        // The loop only continues while EAR matches bit 5 of C and SPACE
        // (half-row 7, bit 0) is not pressed.
        let c = &self.cpu;
        if self.bus.ear_level() != (c.c() & 0x20 != 0) || (self.bus.keys[7] | self.bus.joy_keys[7]) & 1 != 0 {
            return;
        }
        let frame_len = self.bus.timing.frame_len;
        let mut t = now;
        let mut b = c.b();
        let mut n = 0u32;
        let mut last_sample = 0;
        while b != 0xFF {
            let io_end = self.bus.io_cycle_end(0x7FFE, t + 23);
            let sample = io_end - 1;
            let next = io_end + 32;
            if sample >= edge_t || next + 100 >= frame_len {
                break;
            }
            t = next;
            b = b.wrapping_add(1);
            n += 1;
            last_sample = sample;
        }
        if n == 0 {
            return;
        }
        let c = &mut self.cpu;
        c.bc = (b as u16) << 8 | (c.bc & 0xFF);
        c.set_a(0);
        c.set_f(0x54); // AND 20 with a zero result
        c.q = 0; // JR does not touch F
        c.wz = LD_SAMPLE;
        c.r = (c.r & 0x80) | (c.r.wrapping_add((9 * n) as u8) & 0x7F);
        self.bus.t = t;
        self.bus.ear_reads += n;
        self.loader.last_t = self.bus.frame_base + last_sample as u64;
        self.loader.last_b = b;
    }

    /// Called with PC at a ROM tape routine. Returns true if it was handled.
    /// An .slt game asks for a level with ED FB (an instruction that does
    /// nothing on the Z80): A = the level, HL = where it goes. The level's
    /// data is written there as the instruction runs, as in the .slt
    /// convention (Fuse's `slt_trap`); an unknown level writes nothing.
    /// The instruction itself then runs as usual (8 T-states).
    fn slt_trap(&mut self, pc: u16) {
        if self.bus.peek(pc) != 0xED || self.bus.peek(pc.wrapping_add(1)) != 0xFB {
            return;
        }
        let level = self.cpu.a() as usize;
        let Some(data) = self.slt.as_ref().and_then(|t| t[level].clone()) else { return };
        let mut addr = self.cpu.hl;
        for b in data {
            self.bus.poke(addr, b);
            addr = addr.wrapping_add(1);
        }
        self.engine.invalidate();
    }

    fn rom_trap(&mut self, pc: u16) -> bool {
        if !self.rom_routine_ok(pc) {
            return false;
        }
        if pc == SA_BYTES {
            // Saving goes to the saved tape however loading is done: the
            // MIC output is not recorded.
            if !self.options.tape_fast_save {
                return false;
            }
            self.save_trap();
            return true;
        }
        let fast = self.options.tape_fast_load && !self.tape_real_signal;
        let auto = self.options.tape_auto_play;
        if auto && self.loader.auto_stopped_at.is_some() {
            // Back to loading soon after auto-play stopped the tape: the
            // tape where a deck would be (`deck_run_on`), for the trap and
            // for the ROM alike.
            self.bus.catch_up_tape(self.bus.t);
            let now = self.bus.frame_base + self.bus.t as u64;
            self.deck_run_on(now);
        }
        if fast {
            // The tape where it is now.
            self.bus.catch_up_tape(self.bus.t);
        }
        let Some(p) = self.bus.tape.as_ref() else { return false };
        if fast && let Some(block) = p.standard_block() {
            let block = block.to_vec();
            let signal = p.standard_block_signal();
            let tape_runs = auto || p.is_playing();
            // When the trap cannot give exactly what the ROM would, the ROM
            // reads the real signal (auto-play starts the tape below).
            if let Some(out) = self.ld_bytes_outcome(&block, signal, tape_runs) {
                let Some(p) = self.bus.tape.as_mut() else { return false };
                let to_last_edge = p.standard_block_time(out.read);
                let takes = to_last_edge.filter(|_| tape_runs);
                let short = out.read < block.len();
                if let (true, Some(t)) = (short, to_last_edge) {
                    // Asked for fewer bytes, LD-BYTES stops reading inside
                    // the block: the rest of it plays on from just after the
                    // last edge read, as on the real tape (Removal Deluxe
                    // loads 272 bytes of a 31,038-byte block, and its own
                    // loader reads the rest). A stop point on the way to the
                    // block passes, as in `standard_block_time` (left in
                    // front of it, the block would be found again: Snake,
                    // Apocalypse 1983, whose headers have a byte after the
                    // checksum).
                    let was_playing = p.is_playing();
                    p.play();
                    p.advance_through_stops(t);
                    if !was_playing && !auto {
                        p.stop();
                    }
                } else {
                    // The block's pause stays on the tape: if a custom
                    // loader comes next, the tape plays on from here in real
                    // time, and the program gets the time the pause gives it
                    // (traps look through pauses, so the next trapped block
                    // is still instant).
                    p.skip_block_signal();
                }
                let next_standard = !short && (p.standard_block().is_some() || p.at_end());
                // LD-BYTES returns where in the frame the real tape would
                // have let it: the whole frames in between pass at once
                // (with interrupts off, unseen by the program), the rest
                // passes. Interrupts then meet the program where they
                // would have after the real load: a handler that races
                // 128 BASIC's paging (AGD Musicizer's player, which leaves
                // BANKM wrong) does what it would have.
                let mut past_edge = None;
                if let Some(t) = takes {
                    let wait = out.timed_out.map_or(0, |seen| LD_BYTES_TIMEOUT + LD_BYTES_EDGE_WAIT * seen as u64);
                    past_edge = Some(LD_BYTES_RETURN + wait);
                    let t = t + LD_BYTES_RETURN + wait;
                    let rest = t % self.bus.frame_cpu_len() as u64;
                    self.autotype_through(t / self.bus.frame_cpu_len() as u64);
                    // load_trap adds the final RET's 10 T.
                    self.bus.t += rest.saturating_sub(10) as u32;
                    self.bus.tape_t = self.bus.t;
                }
                let Some(p) = self.bus.tape.as_mut() else { return false };
                if next_standard && !auto {
                    // The next LD-BYTES call will be trapped as well.
                    p.stop();
                }
                self.load_trap(out);
                if auto {
                    // The ROM started the tape and it plays on, as after
                    // the real load: a custom loader reads it for real, and
                    // auto-play's rules stop it when the program stops
                    // reading EAR like a loader (the next LD-BYTES call is
                    // trapped from wherever the tape is then: in a pause,
                    // or early enough in the pilot tone).
                    self.bus.tape_t = self.bus.t;
                    if let Some(p) = self.bus.tape.as_mut() {
                        p.play();
                    }
                    self.loader.good_run = 0;
                    self.loader.count = 0;
                    self.loader.auto_started = true;
                }
                // The tape stands at the last edge LD-BYTES read; it went on
                // while the routine finished (and waited for more edges):
                // left behind, every trapped block would make the next
                // return that much later (Stop Virus: 25 blocks, 5,000 T).
                if let Some(extra) = past_edge
                    && let Some(p) = self.bus.tape.as_mut()
                    && p.is_playing()
                {
                    p.advance(extra as u32);
                }
                return true;
            }
        }
        let Some(p) = self.bus.tape.as_mut() else { return false };
        if auto && !p.is_playing() && !p.at_end() {
            self.bus.catch_up_tape(self.bus.t);
            if let Some(p) = self.bus.tape.as_mut() {
                p.play();
            }
            self.loader.auto_started = true;
        }
        false
    }

    /// What LD-BYTES would do with `block` (A = the flag byte expected, IX
    /// the destination, DE the length, carry set = LOAD, reset = VERIFY):
    /// see `ld_bytes`. `None` when the trap cannot give exactly the ROM's
    /// result, and the ROM reads the real signal instead:
    /// * the 6 bytes below SP are not all RAM: LD-BYTES's pushes would be
    ///   lost and its RETs take ROM words (Hyper Active calls it with SP
    ///   in the ROM, as an obfuscated jump);
    /// * SPACE is held: LD-SAMPLE stops at once (BREAK);
    /// * the block's last pulse does not end with an edge, or the program
    ///   asks for more bytes than the block holds and the edges after it
    ///   come too soon to tell whether they are read as bits.
    fn ld_bytes_outcome(&self, block: &[u8], signal: Option<zx_tape::BlockSignal>, tape_runs: bool) -> Option<ld_bytes::Outcome> {
        let sp = self.cpu.sp;
        if !(1..=6).all(|i| self.bus.is_ram(sp.wrapping_sub(i))) {
            return None;
        }
        if (self.bus.keys[7] | self.bus.joy_keys[7]) & 1 != 0 {
            return None;
        }
        let s = signal?;
        if s.edges_after.first() == Some(&0) {
            return None;
        }
        let c = &self.cpu;
        let regs = ld_bytes::Regs { af: c.af, af_alt: c.af_alt, bc: c.bc, de: c.de, hl: c.hl, ix: c.ix };
        // A stopped tape reads low until it starts (auto-play starts it at
        // once, so the ROM sees the level it plays at).
        let entry_level = tape_runs && s.entry_level;
        let edges = ld_bytes::edges_after(&s.edges_after);
        ld_bytes::run(regs, block, entry_level, s.level_after, edges, |a| self.bus.peek(a))
    }

    /// Deliver LD-BYTES's result and leave through its final RET.
    fn load_trap(&mut self, out: ld_bytes::Outcome) {
        // LD-BYTES pushes SA/LD-RET (0x053F) and returns through it. A block
        // loaded over the stack can replace that address and so start the
        // program (Splat! loads 48K from 16384).
        let sp = self.cpu.sp;
        let slot = sp.wrapping_sub(2);
        self.poke_word(slot, 0x053F);
        for (addr, v) in out.stores {
            self.bus.poke(addr, v);
        }
        // The edge routines' CALLs for the last bit leave their return
        // addresses below that.
        self.poke_word(sp.wrapping_sub(4), 0x05CD);
        self.poke_word(sp.wrapping_sub(6), 0x05E6);
        self.engine.invalidate();
        let via = self.bus.peek(slot) as u16 | (self.bus.peek(slot.wrapping_add(1)) as u16) << 8;
        let r = out.regs;
        let c = &mut self.cpu;
        c.af = r.af;
        c.af_alt = r.af_alt;
        c.bc = r.bc;
        c.de = r.de;
        c.hl = r.hl;
        c.ix = r.ix;
        // LD-BYTES's DI is in force; its last RET takes the word in the
        // slot: SA/LD-RET, which the CPU then runs (border back to BORDCR,
        // the BREAK check, EI, POP AF, RET), or the loaded program.
        c.iff1 = false;
        c.iff2 = false;
        c.pc = via;
        c.sp = sp;
        c.wz = via;
        c.q = 0;
        self.bus.t += 10;
    }

    /// Write a little-endian word as a PUSH would (ROM is left alone).
    fn poke_word(&mut self, addr: u16, value: u16) {
        self.bus.poke(addr, value as u8);
        self.bus.poke(addr.wrapping_add(1), (value >> 8) as u8);
    }

    /// SA-BYTES: A = flag, IX = start, DE = length.
    fn save_trap(&mut self) {
        let c = &self.cpu;
        let mut block = Vec::with_capacity(c.de as usize + 2);
        block.push(c.a());
        let mut parity = c.a();
        for i in 0..c.de {
            let b = self.bus.peek(c.ix.wrapping_add(i));
            parity ^= b;
            block.push(b);
        }
        block.push(parity);
        self.saved.add_block(&block);
        let c = &mut self.cpu;
        c.ix = c.ix.wrapping_add(c.de);
        c.de = 0;
        self.ret();
    }

    fn ret(&mut self) {
        let sp = self.cpu.sp;
        self.cpu.pc = self.bus.peek(sp) as u16 | (self.bus.peek(sp.wrapping_add(1)) as u16) << 8;
        self.cpu.sp = sp.wrapping_add(2);
        self.bus.t += 10;
    }

    // ------------------------------------------------------------ output

    /// The last completed frame, row-major, `framebuffer_size()` pixels.
    pub fn framebuffer(&self) -> &[u32] {
        self.bus.video.frame()
    }

    /// Width and height of `framebuffer()`: (352, 296) for every model
    /// except the Timex TC2048, whose 512-pixel hi-res mode needs (704, 296)
    /// (each normal-resolution pixel is then two framebuffer pixels wide).
    pub fn framebuffer_size(&self) -> (usize, usize) {
        (self.bus.video.width(), crate::SCREEN_HEIGHT)
    }

    /// Which lines of `framebuffer()` differ from the frame published
    /// before it: bit `y % 64` of word `y / 64` for line `y`. A clear bit
    /// means the line is identical, so a frontend that shows every frame
    /// only needs to update the set ones (one that skips frames ORs the
    /// sets of the frames it skipped). All lines are set for the first
    /// frame and after the picture was redrawn (snapshot load, `.scr`).
    pub fn changed_lines(&self) -> &[u64] {
        self.bus.video.changed_rows()
    }

    /// Skip drawing the picture for the following frames (fast-forward):
    /// emulation is unchanged, `framebuffer` keeps the last drawn frame.
    pub fn set_frame_skip(&mut self, skip: bool) {
        self.bus.video.skip = skip;
    }

    pub fn frame_count(&self) -> u64 {
        self.frames
    }

    pub fn set_sample_rate(&mut self, hz: f64) {
        if hz > 1000.0 {
            self.sample_hz = hz;
            self.apply_rates();
        }
    }

    pub fn take_audio(&mut self, out: &mut Vec<f32>) {
        out.append(&mut self.audio);
    }

    // ------------------------------------------------------------ input

    pub fn key(&mut self, key: Key, down: bool) {
        let i = key as usize;
        if down {
            self.key_count[i] = self.key_count[i].saturating_add(1);
        } else {
            self.key_count[i] = self.key_count[i].saturating_sub(1);
        }
        let (row, bit) = key.row_bit();
        if self.key_count[i] > 0 {
            self.bus.keys[row] |= 1 << bit;
        } else {
            self.bus.keys[row] &= !(1 << bit);
        }
    }

    pub fn release_all_keys(&mut self) {
        self.key_count = [0; 40];
        self.bus.keys = [0; 8];
    }

    pub fn joystick(&mut self, kind: JoystickKind, bits: u8) {
        self.bus.set_joystick(kind, bits);
    }

    pub fn mouse(&mut self, dx: i32, dy: i32, buttons: u8) {
        let b = &mut self.bus;
        b.mouse_x = b.mouse_x.wrapping_add(dx as u8);
        // The Kempston mouse's Y counter increases upwards.
        b.mouse_y = b.mouse_y.wrapping_sub(dy as u8);
        let mut v = 0xFF;
        if buttons & 1 != 0 {
            v &= !0x02;
        }
        if buttons & 2 != 0 {
            v &= !0x01;
        }
        if buttons & 4 != 0 {
            v &= !0x04;
        }
        b.mouse_buttons = v;
    }

    /// The trap passed `frames` whole frames at once: the typed keys due in
    /// them go up or down now, and the later ones come that much sooner.
    /// (The ENTER that starts LOAD "" is let go 4 frames after it was
    /// pressed, while the real tape is still in the header's pilot tone;
    /// still held after an instant load, the loaded program saw it:
    /// Nightflite's BASIC took it for an answer, and every key scan in the
    /// interrupt ran longer.)
    fn autotype_through(&mut self, frames: u64) {
        if frames == 0 {
            return;
        }
        let now = self.frames + frames;
        while self.autotype.front().is_some_and(|a| a.frame <= now) {
            let a = self.autotype.pop_front().unwrap();
            for k in a.keys {
                self.key(k, a.down);
            }
        }
        for a in &mut self.autotype {
            a.frame -= frames;
        }
    }

    fn type_keys(&mut self, start: u64, combos: &[&[Key]]) {
        self.autotype.clear();
        let mut f = start;
        // The ROM ignores a key pressed again within 5 frames of its last
        // press, so leave room between repeats.
        for combo in combos {
            self.autotype.push_back(AutoKey { frame: f, keys: combo.to_vec(), down: true });
            self.autotype.push_back(AutoKey { frame: f + 4, keys: combo.to_vec(), down: false });
            f += 12;
        }
    }

    /// Type LOAD "" (48K, or a 128K in USR 0 mode) or choose the tape
    /// loader from the 128K menu. A tape that starts with a CODE file
    /// ("Bytes:" header, as many early games do) gets LOAD "" CODE instead,
    /// which LOAD "" would skip: in 48K BASIC, or typed in 128 BASIC / +3
    /// BASIC (the menu's tape loader can only LOAD "").
    fn auto_load(&mut self, basic48: bool) {
        let code = self.bus.tape.as_ref().and_then(|p| p.standard_block()).is_some_and(|b| b.len() >= 2 && b[0] == 0 && b[1] == 3);
        // 48 BASIC is ready for keys at frame 86, also after USR 0.
        let small = self.bus.is_48k_class() || basic48;
        match (small, code) {
            (true, false) => self.type_keys(
                110,
                &[&[Key::J], &[Key::Sym, Key::P], &[Key::Sym, Key::P], &[Key::Enter]],
            ),
            // CODE is I in extended mode (CAPS + SYMBOL SHIFT).
            (true, true) => self.type_keys(
                110,
                &[&[Key::J], &[Key::Sym, Key::P], &[Key::Sym, Key::P], &[Key::Caps, Key::Sym], &[Key::I], &[Key::Enter]],
            ),
            (false, false) => self.type_keys(150, &[&[Key::Enter]]),
            (false, true) => {
                // The menu's second entry is 128 BASIC (+3 BASIC on the
                // +2A/+3, whose default device may be the disk drive).
                let mut combos: Vec<Vec<Key>> = vec![vec![Key::Caps, Key::N6], vec![Key::Enter]];
                combos.extend(std::iter::repeat_n(Vec::new(), 4));
                let plus3 = matches!(self.bus.model, Model::SpectrumPlus2A | Model::SpectrumPlus3);
                let line = if plus3 { "load \"t:\":load \"\" code\n" } else { "load \"\" code\n" };
                combos.extend(line.chars().map(typed_key));
                let refs: Vec<&[Key]> = combos.iter().map(Vec::as_slice).collect();
                self.type_keys(150, &refs);
            }
        }
    }

    /// Reset and start the inserted tape: LOAD "" on the 16K/48K/TC2048;
    /// on the 128K models in `mode` (`Auto`: decided from the tape).
    fn start_tape(&mut self, mode: Tape128Mode) -> Option<TapeStart> {
        self.reset(false);
        let start = match (self.bus.is_48k_class(), mode, self.bus.tape.as_ref()) {
            (true, ..) | (false, _, None) => None,
            (false, Tape128Mode::Auto, Some(p)) => Some(tape_start::decide(p.tape(), self.bus.model, &self.tape_name)),
            (false, mode, Some(_)) => Some(TapeStart { mode, reason: TapeStartReason::Chosen }),
        };
        let basic48 = start.is_some_and(|s| s.mode.uses_48_basic());
        if basic48 {
            self.enter_48_basic(start.is_some_and(|s| s.mode == Tape128Mode::Basic48));
        }
        self.auto_load(basic48);
        self.tape_start = start;
        start
    }

    /// Jump to 0 with the 48 BASIC ROM paged (ROM 1, ROM 3 on the +2A/+3).
    /// The 48 BASIC menu option locks paging. USR 0 leaves it unlocked. 48
    /// BASIC then starts up (clearing 0x4000-0xFFFF) and leaves
    /// 0x5B00-0x5BFF to the program: it is the printer buffer there. Called
    /// just after a reset (the CPU is at 0). The other banks are left clear,
    /// as the 128K's own start-up leaves them.
    fn enter_48_basic(&mut self, lock_paging: bool) {
        for bank in [1, 3, 4, 6, 7] {
            self.bus.bank_mut(bank).fill(0);
        }
        self.bus.p7ffd = if lock_paging { 0x30 } else { 0x10 };
        if matches!(self.bus.model, Model::SpectrumPlus2A | Model::SpectrumPlus3) {
            self.bus.p1ffd = 0x04;
        }
        self.bus.update_paging();
        self.engine.invalidate();
        self.rzx_new_segment();
    }

    /// Rewind the inserted tape and load it again from a reset; on a 128K
    /// model in `mode` (`Auto` decides as `load_file` does). For "reload in
    /// 128 BASIC / USR 0". Returns how it was started (None on the 48K
    /// models), or an error without a tape.
    pub fn restart_tape(&mut self, mode: Tape128Mode) -> Result<Option<TapeStart>, String> {
        let Some(p) = self.bus.tape.as_mut() else { return Err("no tape inserted".into()) };
        p.rewind();
        Ok(self.start_tape(mode))
    }

    /// A tape given to `load_file` now would start loading (from a reset):
    /// the CPU is in the ROM (the BASIC prompt, the 128K menu) or the
    /// machine was reset less than 3 seconds ago. Otherwise it is only
    /// inserted, for the running program.
    pub fn tape_would_start(&self) -> bool {
        self.cpu.pc < 0x4000 || self.frames < 150
    }

    /// How the inserted tape was last started on a 128K model (by
    /// `load_file` or `restart_tape`).
    pub fn tape_start(&self) -> Option<TapeStart> {
        self.tape_start
    }

    // ------------------------------------------------------------ files

    pub fn load_file(&mut self, name: &str, data: &[u8]) -> Result<LoadInfo, String> {
        if let Some(inner) = files::unzip(data, !self.bus.is_48k_class()) {
            let (inner_name, inner_data) = inner?;
            return self.load_file(&inner_name, &inner_data);
        }
        // An .slt file's levels belong to its snapshot only.
        self.slt = None;
        if data.starts_with(b"RZX!") {
            return self.load_rzx(data);
        }
        let kind = files::detect(name, data).ok_or("unrecognised file type")?;
        match kind {
            FileKind::TrDos => {
                if self.bus.beta.is_none() {
                    return Err("a TR-DOS disk needs a Beta 128 interface: attach one with a TR-DOS ROM first".into());
                }
                self.beta_insert(0, data)?;
                // Boot it: power on with TR-DOS starting (autoboot).
                if let Some(b) = self.bus.beta.as_mut() {
                    b.set_autoboot(true);
                }
                self.reset(true);
                if !self.bus.is_48k_class() {
                    // TR-DOS works with the 48 BASIC ROM (ROM 1 on the
                    // 128K/Pentagon ROM set); 128K paging stays available.
                    self.bus.p7ffd = 0x10;
                    self.bus.update_paging();
                }
                Ok(LoadInfo { kind: LoadKind::Disk, model_changed: None, message: Some(format!("{name} in drive A:, booting TR-DOS")), tape_start: None })
            }
            FileKind::Rom => {
                let model = match data.len() {
                    0x4000 if self.bus.is_48k_class() => self.bus.model,
                    0x4000 => Model::Spectrum48k,
                    0x8000 if matches!(self.bus.model, Model::Spectrum128k | Model::SpectrumPlus2 | Model::Pentagon128) => {
                        self.bus.model
                    }
                    0x8000 => Model::Spectrum128k,
                    0x10000 if matches!(self.bus.model, Model::SpectrumPlus2A | Model::SpectrumPlus3) => self.bus.model,
                    0x10000 => Model::SpectrumPlus3,
                    n => return Err(format!("a ROM image is 16, 32 or 64 KB (this is {n} bytes)")),
                };
                let changed = (model != self.bus.model).then_some(model);
                self.custom_rom = Some(data.to_vec());
                self.set_model(model);
                Ok(LoadInfo {
                    kind: LoadKind::Rom,
                    model_changed: changed,
                    message: Some(format!("{name} replaces the ROM (until removed)")),
                    tape_start: None,
                })
            }
            FileKind::Disk => {
                let disk = zx_fdc::Disk::from_dsk(data).map_err(|e| e.to_string())?;
                let changed = if self.bus.model != Model::SpectrumPlus3 {
                    self.set_model(Model::SpectrumPlus3);
                    Some(Model::SpectrumPlus3)
                } else {
                    None
                };
                let idle = changed.is_some() || self.cpu.pc < 0x4000 || self.frames < 150;
                let now = self.fdc_now();
                if let Some(f) = self.bus.fdc.as_mut() {
                    f.advance(now);
                    f.insert(0, disk);
                }
                self.disk_names[0] = Some(name.to_string());
                if idle {
                    // The +3 menu's "Loader" boots the disk in drive A:.
                    self.reset(false);
                    self.type_keys(150, &[&[Key::Enter]]);
                }
                Ok(LoadInfo {
                    kind: LoadKind::Disk,
                    model_changed: changed,
                    message: Some(format!("{name} in drive A:{}", if idle { ", booting" } else { "" })),
                    tape_start: None,
                })
            }
            FileKind::Tape => {
                let tape = Tape::from_bytes(data, name).map_err(|e| e.to_string())?;
                let blocks = tape.blocks().len();
                let notes: String = tape.notes().iter().map(|n| format!(" ({n})")).collect();
                // At the BASIC prompt / menu (CPU in ROM): reset and load.
                let idle = self.tape_would_start();
                self.insert_tape(tape);
                self.tape_real_signal = tape_requires_real_signal(data);
                self.tape_name = name.to_string();
                let signal = if self.tape_real_signal { " (real-signal loading)" } else { "" };
                let tape_start = if idle { self.start_tape(self.options.tape_128_mode) } else { None };
                Ok(LoadInfo {
                    kind: LoadKind::Tape,
                    model_changed: None,
                    message: Some(format!("{name}: {blocks} blocks{}{signal}{notes}", if idle { ", loading" } else { "" })),
                    tape_start,
                })
            }
            FileKind::Scr => {
                if data.len() < 6912 {
                    return Err("a .scr screen is 6912 bytes".into());
                }
                let bank = self.bus.screen_bank;
                self.bus.bank_mut(bank)[..6912].copy_from_slice(&data[..6912]);
                self.engine.invalidate();
                self.bus.redraw_video();
                Ok(LoadInfo { kind: LoadKind::Screen, model_changed: None, message: None, tape_start: None })
            }
            FileKind::Sna | FileKind::Z80 | FileKind::Szx => {
                let snap = match kind {
                    FileKind::Sna => snapshot::load_sna(data)?,
                    FileKind::Z80 => snapshot::load_z80(data)?,
                    _ => snapshot::load_szx(data)?,
                };
                let levels = if kind == FileKind::Z80 { snapshot::load_slt_levels(data)? } else { None };
                let changed = self.apply_snapshot(snap);
                let mut message = changed.map(|m| format!("switched to {}", m.name()));
                if let Some(levels) = levels {
                    let n = levels.len();
                    let mut table: Vec<Option<Vec<u8>>> = vec![None; 256];
                    for (level, data) in levels {
                        if let Some(slot) = table.get_mut(level as usize) {
                            *slot = Some(data);
                        }
                    }
                    self.slt = Some(table.into_boxed_slice());
                    let note = format!("{n} level{} attached (.slt)", if n == 1 { "" } else { "s" });
                    message = Some(message.map_or(note.clone(), |m| format!("{m}; {note}")));
                }
                Ok(LoadInfo { kind: LoadKind::Snapshot, model_changed: changed, message, tape_start: None })
            }
        }
    }

    fn insert_tape(&mut self, tape: Tape) {
        self.tape_start = None;
        self.tape_name.clear();
        self.tape_real_signal = false;
        let model = self.bus.model;
        let mut p = TapePlayer::new(tape, model.cpu_hz());
        p.set_48k_mode(model.is_48k_class());
        self.bus.tape = Some(p);
        self.bus.tape_t = self.bus.t;
        self.loader = LoaderDetect::default();
    }

    /// Apply a snapshot; returns the new model if it had to change.
    fn apply_snapshot(&mut self, s: Snapshot) -> Option<Model> {
        let changed = if s.model != self.bus.model {
            self.set_model(s.model);
            Some(s.model)
        } else {
            None
        };
        self.bus.reset(true);
        for (bank, data) in &s.banks {
            self.bus.bank_mut(*bank).copy_from_slice(data);
        }
        self.bus.p7ffd = s.p7ffd;
        self.bus.p1ffd = s.p1ffd;
        self.bus.update_paging();
        self.bus.border = s.border & 7;
        self.bus.port_fe = (s.port_fe & !7) | self.bus.border;
        self.bus.issue2 = s.issue2 || self.options.issue2;
        if let Some(regs) = s.ay_regs {
            self.bus.ay.set_registers(&regs);
            self.bus.ay.select(s.ay_selected);
        }
        if let Some((enabled, reg, pal)) = s.ulaplus {
            self.bus.ulaplus.enabled = enabled && self.options.ulaplus;
            self.bus.ulaplus.register = reg;
            self.bus.ulaplus.palette = pal;
        }
        self.cpu = s.cpu;
        self.bus.t = s.tstates % self.bus.timing.frame_len;
        self.bus.tape_t = self.bus.t;
        self.frames = 1000;
        self.autotype.clear();
        self.mid_frame = false;
        self.bus.restart_audio(self.bus.t);
        self.bus.redraw_video();
        self.engine.invalidate();
        self.rzx_new_segment();
        changed
    }

    pub(crate) fn capture_snapshot(&self) -> Snapshot {
        let model = self.bus.model;
        Snapshot {
            model,
            cpu: self.cpu.clone(),
            border: self.bus.border,
            p7ffd: self.bus.p7ffd,
            p1ffd: self.bus.p1ffd,
            port_fe: self.bus.port_fe,
            banks: snapshot::model_banks(model).iter().map(|&b| (b, self.bus.bank(b).to_vec())).collect(),
            ay_selected: self.bus.ay.selected(),
            ay_regs: model.has_ay().then_some(self.bus.ay.registers()),
            tstates: self.bus.t,
            issue2: self.bus.issue2,
            ulaplus: self
                .options
                .ulaplus
                .then_some((self.bus.ulaplus.enabled, self.bus.ulaplus.register, self.bus.ulaplus.palette)),
        }
    }

    pub fn save_snapshot(&self, format: SnapshotFormat) -> Result<Vec<u8>, String> {
        let s = self.capture_snapshot();
        match format {
            SnapshotFormat::Szx => snapshot::save_szx(&s),
            SnapshotFormat::Z80 => snapshot::save_z80(&s),
            SnapshotFormat::Sna => snapshot::save_sna(&s),
        }
    }

    pub fn save_state(&self) -> Vec<u8> {
        crate::state::save(self)
    }

    pub fn load_state(&mut self, state: &[u8]) -> Result<(), String> {
        crate::state::load(self, state)
    }

    pub(crate) fn restore_counters(&mut self, frames: u64, instructions: Option<u64>) {
        if let Some(p) = self.perf.as_mut() {
            p.interrupt();
        }
        if let Some(ev) = self.bus.perf.as_deref_mut() {
            ev.clear();
        }
        self.engine.invalidate();
        if let Some(n) = instructions {
            self.instructions = n;
        }
        self.frames = frames;
        self.autotype.clear();
        self.mid_frame = false;
    }

    // ------------------------------------------------------------ tape deck

    pub fn tape_status(&self) -> Option<TapeStatus> {
        self.bus.tape.as_ref().map(|p| TapeStatus {
            blocks: p.tape().blocks().to_vec(),
            current: p.current_block(),
            playing: p.is_playing(),
        })
    }

    pub fn tape_summary(&self) -> Option<crate::TapeSummary> {
        self.bus.tape.as_ref().map(|p| crate::TapeSummary {
            blocks: p.tape().blocks().len(),
            current: p.current_block(),
            playing: p.is_playing(),
        })
    }

    /// The inserted tape's image (for exporting it, e.g. as audio with
    /// `zx_tape::Tape::to_wav`).
    pub fn tape_image(&self) -> Option<&zx_tape::Tape> {
        self.bus.tape.as_ref().map(|p| p.tape())
    }

    pub fn tape_play(&mut self) {
        self.bus.catch_up_tape(self.bus.t);
        self.loader.auto_stopped_at = None;
        if let Some(p) = self.bus.tape.as_mut() {
            p.play();
            self.loader.auto_started = false;
        }
    }

    pub fn tape_stop(&mut self) {
        self.bus.catch_up_tape(self.bus.t);
        self.loader.auto_stopped_at = None;
        if let Some(p) = self.bus.tape.as_mut() {
            p.stop();
        }
    }

    pub fn tape_rewind(&mut self) {
        self.loader.auto_stopped_at = None;
        if let Some(p) = self.bus.tape.as_mut() {
            p.rewind();
        }
    }

    pub fn tape_seek(&mut self, block: usize) {
        self.loader.auto_stopped_at = None;
        if let Some(p) = self.bus.tape.as_mut() {
            p.seek(block);
        }
    }

    pub fn tape_eject(&mut self) {
        self.bus.tape = None;
        self.tape_start = None;
        self.tape_name.clear();
        self.tape_real_signal = false;
    }

    pub(crate) fn tape_player_mut(&mut self) -> Option<&mut TapePlayer> {
        self.bus.tape.as_mut()
    }

    pub fn take_saved_tape(&mut self) -> Option<Vec<u8>> {
        if self.saved.is_empty() {
            return None;
        }
        let tap = std::mem::take(&mut self.saved);
        Some(tap.as_bytes().to_vec())
    }

    // ------------------------------------------------------------ RZX

    /// One frame of RZX playback: the recorded port values are fed to the
    /// CPU and the frame ends after the recorded number of M1 cycles.
    fn run_frame_rzx(&mut self) -> FrameStatus {
        let RzxMode::Playing { rzx, segment, frame, .. } = &self.rzx else { unreachable!() };
        let f = &rzx.segments[*segment].frames[*frame];
        let target = f.fetches as u32;
        self.bus.rzx_play = Some((f.inputs.clone(), 0));
        self.bus.rzx_overrun = false;
        self.bus.m1 = 0;
        let frame_len = self.bus.timing.frame_len;
        // Performance recording (replay profiling of an RZX) steps through
        // the profiler's path; the RZX path counts no instructions, so the
        // count is kept as it was (recording changes nothing).
        let perf = self.perf_active();
        if perf {
            self.perf_begin(frame_len);
        }
        // Recorders disagree on how many fetches a prefixed instruction
        // counts: a real Z80 makes two M1 cycles for DD CB d op (R goes up
        // by 2), but Spectaculator counts one. When a frame's recorded count
        // lands inside such an instruction, the frame still ends after the
        // whole instruction (an interrupt can't be taken between a prefix
        // and its opcode) and the next frame counts from zero: verified on a
        // 25,470-frame Spectaculator recording, where carrying the extra
        // fetch into the next frame desynchronises it and this stays exact.
        let mut straddle = 0;
        while self.bus.m1 < target && self.bus.t < 2 * frame_len - 1000 {
            let before = self.bus.m1;
            if perf {
                let n = self.instructions;
                self.bus.insn_pc = self.cpu.pc;
                let _ = self.debug_step();
                self.instructions = n;
            } else {
                self.cpu.step(&mut *self.bus);
            }
            straddle = (self.bus.m1 - before).saturating_sub(1);
        }
        let (read, recorded) = self.bus.rzx_play.take().map(|(v, p)| (p, v.len())).unwrap_or((0, 0));
        let over = self.bus.m1.saturating_sub(target);
        let in_sync = over <= straddle && read == recorded && !self.bus.rzx_overrun;
        if !in_sync && std::env::var_os("FERRITE_RZX_DEBUG").is_some() {
            eprintln!(
                "rzx desync at frame {}: fetches {} of {target}, port reads {read} of {recorded}, t={}",
                self.rzx_status().map_or(0, |s| s.frame),
                self.bus.m1,
                self.bus.t
            );
        }
        if self.bus.t < frame_len {
            self.bus.t = frame_len;
        }
        self.end_frame();
        self.advance_rzx(in_sync);
        FrameStatus::default()
    }

    fn advance_rzx(&mut self, in_sync: bool) {
        let RzxMode::Playing { rzx, segment, frame, played, desyncs, .. } = &mut self.rzx else { return };
        *played += 1;
        if !in_sync {
            *desyncs += 1;
        }
        *frame += 1;
        if *frame < rzx.segments[*segment].frames.len() {
            return;
        }
        *frame = 0;
        *segment += 1;
        if *segment >= rzx.segments.len() {
            // The recording is over: the player takes control.
            self.rzx = RzxMode::Off;
            return;
        }
        let next = rzx.segments[*segment].clone();
        self.start_rzx_segment(&next);
    }

    fn start_rzx_segment(&mut self, seg: &rzx::Segment) {
        if let Some((ext, data)) = &seg.snapshot {
            let snap = match ext.as_str() {
                "sna" => snapshot::load_sna(data),
                "z80" => snapshot::load_z80(data),
                _ => snapshot::load_szx(data),
            };
            match snap {
                Ok(s) => {
                    self.apply_snapshot(s);
                }
                Err(_) => {
                    self.rzx = RzxMode::Off;
                    return;
                }
            }
        }
        self.bus.t = seg.initial_t % self.bus.timing.frame_len;
        self.bus.tape_t = self.bus.t;
    }

    fn load_rzx(&mut self, data: &[u8]) -> Result<LoadInfo, String> {
        let rzx = rzx::parse(data)?;
        let total = rzx.segments.iter().map(|s| s.frames.len()).sum();
        let first = rzx.segments[0].clone();
        let (ext, snap) = first.snapshot.clone().unwrap();
        let s = match ext.as_str() {
            "sna" => snapshot::load_sna(&snap)?,
            "z80" => snapshot::load_z80(&snap)?,
            "szx" => snapshot::load_szx(&snap)?,
            other => return Err(format!(".rzx snapshot type '{other}' is not supported")),
        };
        self.rzx = RzxMode::Off;
        self.bus.rzx_rec = None;
        self.set_cpu_speed(1);
        let changed = self.apply_snapshot(s);
        self.bus.t = first.initial_t % self.bus.timing.frame_len;
        self.bus.tape_t = self.bus.t;
        let creator = rzx.creator.clone();
        self.rzx = RzxMode::Playing { rzx, segment: 0, frame: 0, played: 0, total, desyncs: 0 };
        Ok(LoadInfo {
            kind: LoadKind::Recording,
            model_changed: changed,
            message: Some(format!("playing {total} frames recorded with {creator}")),
            tape_start: None,
        })
    }

    pub fn rzx_status(&self) -> Option<RzxStatus> {
        match &self.rzx {
            RzxMode::Off => None,
            RzxMode::Playing { played, total, desyncs, .. } => {
                Some(RzxStatus { playing: true, recording: false, frame: *played, frames: *total, desyncs: *desyncs })
            }
            RzxMode::Recording { segments } => Some(RzxStatus {
                playing: false,
                recording: true,
                frame: segments.iter().map(|s| s.frames.len()).sum(),
                frames: 0,
                desyncs: 0,
            }),
        }
    }

    /// Start recording an .rzx from the current state. Instant tape loading
    /// is suspended while recording (the recording must contain every port
    /// read).
    pub fn rzx_start_recording(&mut self) -> Result<(), String> {
        if !matches!(self.rzx, RzxMode::Off) {
            return Err("already playing or recording".into());
        }
        self.set_cpu_speed(1);
        self.rzx = RzxMode::Recording { segments: Vec::new() };
        self.rzx_new_segment();
        Ok(())
    }

    /// While recording: start a new segment from the current state (after
    /// anything that is not port input changed the machine, e.g. a reset).
    fn rzx_new_segment(&mut self) {
        if !matches!(self.rzx, RzxMode::Recording { .. }) {
            return;
        }
        let szx = snapshot::save_szx(&self.capture_snapshot()).unwrap_or_default();
        let initial_t = self.bus.t;
        if let RzxMode::Recording { segments } = &mut self.rzx {
            segments.retain(|s| !s.frames.is_empty());
            segments.push(rzx::Segment { snapshot: Some(("szx".into(), szx)), initial_t, frames: Vec::new() });
        }
        self.bus.rzx_rec = Some(Vec::new());
        self.bus.m1 = 0;
    }

    /// Finish recording; returns the .rzx file.
    pub fn rzx_stop_recording(&mut self) -> Option<Vec<u8>> {
        let RzxMode::Recording { mut segments } = std::mem::replace(&mut self.rzx, RzxMode::Off) else {
            return None;
        };
        self.bus.rzx_rec = None;
        segments.retain(|s| !s.frames.is_empty());
        Some(rzx::write(&segments))
    }

    /// Stop playback (the machine carries on from here) or abandon a
    /// recording.
    pub fn rzx_stop(&mut self) {
        self.rzx = RzxMode::Off;
        self.bus.rzx_play = None;
        self.bus.rzx_rec = None;
    }

    // ------------------------------------------------------------ +3 disk drives

    /// Drive A: (0) and B: (1) of the +3: None on other models.
    pub fn disk_status(&self) -> Option<[crate::DriveStatus; 2]> {
        let f = self.bus.fdc.as_ref()?;
        let st = |i: usize| crate::DriveStatus {
            name: f.disk(i).and(self.disk_names[i].clone()),
            inserted: f.disk(i).is_some(),
            modified: f.disk(i).is_some_and(|d| d.modified()),
            write_protected: f.disk(i).is_some_and(|d| d.write_protected()),
            active: f.active_drive() == Some(i),
        };
        Some([st(0), st(1)])
    }

    /// Insert a .dsk image into drive 0 (A:) or 1 (B:) without resetting.
    pub fn disk_insert(&mut self, drive: usize, name: &str, data: &[u8]) -> Result<(), String> {
        let disk = zx_fdc::Disk::from_dsk(data).map_err(|e| e.to_string())?;
        self.insert_disk(drive, disk)?;
        self.disk_names[drive & 1] = Some(name.to_string());
        Ok(())
    }

    fn fdc_now(&self) -> u64 {
        self.bus.frame_base + self.bus.t as u64
    }

    fn insert_disk(&mut self, drive: usize, disk: zx_fdc::Disk) -> Result<(), String> {
        let now = self.fdc_now();
        let f = self.bus.fdc.as_mut().ok_or("only the +3 has a disk drive")?;
        f.advance(now);
        if drive & 1 == 1 {
            // An external drive B: is connected once a disk is put in it.
            f.set_drive_connected(1, true);
        }
        f.insert(drive & 1, disk);
        Ok(())
    }

    /// Insert an unformatted disk (for FORMAT): single-sided, 40 tracks.
    pub fn disk_insert_blank(&mut self, drive: usize) -> Result<(), String> {
        self.insert_disk(drive, zx_fdc::Disk::blank(1, 40))?;
        self.disk_names[drive & 1] = Some("blank.dsk".into());
        Ok(())
    }

    /// The disk in a drive as an extended .dsk image (to save changes).
    pub fn disk_image(&self, drive: usize) -> Option<Vec<u8>> {
        self.bus.fdc.as_ref()?.disk(drive & 1).map(|d| d.to_dsk())
    }

    /// Mark the disk as saved (clears its modified flag).
    pub fn disk_saved(&mut self, drive: usize) {
        if let Some(d) = self.bus.fdc.as_mut().and_then(|f| f.disk_mut(drive & 1)) {
            d.clear_modified();
        }
    }

    pub fn disk_set_write_protected(&mut self, drive: usize, on: bool) {
        if let Some(d) = self.bus.fdc.as_mut().and_then(|f| f.disk_mut(drive & 1)) {
            d.set_write_protected(on);
        }
    }

    /// Eject; returns the image if it was modified (so it can be saved).
    pub fn disk_eject(&mut self, drive: usize) -> Option<Vec<u8>> {
        self.disk_names[drive & 1] = None;
        let now = self.fdc_now();
        let f = self.bus.fdc.as_mut()?;
        f.advance(now);
        let d = f.eject(drive & 1)?;
        d.modified().then(|| d.to_dsk())
    }

    // ------------------------------------------------------------ Interface 1

    /// Plug in an Interface 1 with `rom` (8 KB, edition 1 or 2; supplied by
    /// the user). Power-cycles. While attached the CPU always runs on the
    /// interpreter (turbo still works, without the recompiler).
    pub fn attach_interface1(&mut self, rom: Vec<u8>) -> Result<(), String> {
        let i = zx_peripherals::Interface1::new(&rom).map_err(|e| format!("Interface 1 ROM: {e:?}"))?;
        self.bus.load_if1_rom(&rom);
        self.bus.if1 = Some(i);
        self.reset(true);
        Ok(())
    }

    /// Unplug it; returns modified cartridges as (drive 1-8, .mdr image).
    pub fn detach_interface1(&mut self) -> Vec<(usize, Vec<u8>)> {
        let mut out = Vec::new();
        if let Some(mut i) = self.bus.if1.take() {
            for d in 1..=8 {
                if let Some(c) = i.eject(d)
                    && c.is_modified()
                {
                    out.push((d, c.to_mdr()));
                }
            }
            self.bus.if1_mapped = false;
            self.reset(true);
        }
        out
    }

    pub fn has_interface1(&self) -> bool {
        self.bus.if1.is_some()
    }

    /// Insert a Microdrive cartridge (.mdr; `None` = a blank one) in drive 1-8.
    pub fn microdrive_insert(&mut self, drive: usize, mdr: Option<&[u8]>) -> Result<(), String> {
        let cart = match mdr {
            Some(d) => zx_peripherals::Cartridge::from_mdr(d).map_err(|e| format!("{e:?}"))?,
            None => zx_peripherals::Cartridge::blank(),
        };
        let i = self.bus.if1.as_mut().ok_or("no Interface 1 attached")?;
        i.insert(drive, cart);
        Ok(())
    }

    /// Eject; returns the cartridge's .mdr image if it was modified.
    pub fn microdrive_eject(&mut self, drive: usize) -> Option<Vec<u8>> {
        let c = self.bus.if1.as_mut()?.eject(drive)?;
        c.is_modified().then(|| c.to_mdr())
    }

    /// The cartridge in a drive as .mdr, and whether it changed.
    pub fn microdrive_image(&self, drive: usize) -> Option<(Vec<u8>, bool)> {
        self.bus.if1.as_ref()?.cartridge(drive).map(|c| (c.to_mdr(), c.is_modified()))
    }

    /// Bytes for the Interface 1's RS232 input (INPUT #4, "t"/"b" channels).
    pub fn rs232_send(&mut self, bytes: &[u8]) {
        if let Some(i) = self.bus.if1.as_mut() {
            i.rs232_mut().send(bytes);
        }
    }

    /// Bytes the Spectrum sent out of the RS232 port since the last call.
    pub fn rs232_take(&mut self) -> Vec<u8> {
        self.bus.if1.as_mut().map(|i| i.rs232_mut().take_output()).unwrap_or_default()
    }

    // ------------------------------------------------------------ printer, light gun

    /// Attach a ZX Printer (or, `alphacom`, an Alphacom 32) on port 0xFB.
    /// It replaces the Covox DAC on that port while attached.
    pub fn attach_printer(&mut self, alphacom: bool) {
        let model = if alphacom { zx_peripherals::PrinterModel::Alphacom32 } else { zx_peripherals::PrinterModel::ZxPrinter };
        self.bus.printer = Some(zx_peripherals::ZxPrinter::new(model));
    }

    pub fn detach_printer(&mut self) {
        self.bus.printer = None;
    }

    pub fn has_printer(&self) -> bool {
        self.bus.printer.is_some()
    }

    /// The paper so far as a PNG (256 pixels wide) and its height in rows.
    pub fn printer_png(&self) -> Option<(Vec<u8>, usize)> {
        self.bus.printer.as_ref().map(|p| (p.to_png(), p.rows()))
    }

    /// Tear off the paper (start a new sheet).
    pub fn printer_clear(&mut self) {
        if let Some(p) = self.bus.printer.as_mut() {
            p.take_paper();
        }
    }

    /// Attach a light gun (`None` removes it).
    pub fn set_light_gun(&mut self, kind: Option<zx_peripherals::LightGunKind>) {
        self.bus.gun = kind.map(|k| zx_peripherals::LightGun::new(k, beam_timing(self.bus.model)));
    }

    /// Where the gun points, in framebuffer pixels of the 352x296 frame
    /// (paper at 48,48), and whether the trigger is pulled.
    pub fn aim_light_gun(&mut self, x: i32, y: i32, trigger: bool) {
        if let Some(g) = self.bus.gun.as_mut() {
            g.set_aim(x, y, trigger);
        }
    }

    // ------------------------------------------------------------ Beta 128

    /// Plug in a Beta 128 disk interface with `rom` (a 16 KB TR-DOS ROM,
    /// supplied by the user). Power-cycles. `autoboot`: the board's switch
    /// that starts TR-DOS (and its "boot" program) at power-on.
    pub fn attach_beta128(&mut self, rom: Vec<u8>, autoboot: bool) -> Result<(), String> {
        if rom.len() != 0x4000 {
            return Err("a TR-DOS ROM is 16 KB".into());
        }
        let disks: Vec<_> = (0..4).map(|i| self.bus.beta.as_mut().and_then(|b| b.eject(i))).collect();
        let mut b = zx_beta::Beta128::new(rom.clone(), self.bus.model.cpu_hz() as u32);
        b.set_autoboot(autoboot);
        for (i, d) in disks.into_iter().enumerate() {
            if let Some(d) = d {
                b.insert(i, d);
            }
        }
        self.bus.load_trdos_rom(&rom);
        self.bus.beta = Some(b);
        self.reset(true);
        Ok(())
    }

    /// Unplug it; returns modified disks (drive, TRD image).
    pub fn detach_beta128(&mut self) -> Vec<(usize, Vec<u8>)> {
        let mut out = Vec::new();
        if let Some(mut b) = self.bus.beta.take() {
            for i in 0..4 {
                if let Some(d) = b.eject(i)
                    && d.modified()
                {
                    out.push((i, d.to_trd()));
                }
            }
            self.bus.update_paging();
            self.reset(true);
        }
        out
    }

    pub fn has_beta128(&self) -> bool {
        self.bus.beta.is_some()
    }

    /// Insert a .trd / .scl / .fdi / .udi image in drive 0-3 (A: to D:).
    pub fn beta_insert(&mut self, drive: usize, data: &[u8]) -> Result<(), String> {
        let (disk, _format) = zx_beta::Disk::open(data)?;
        let now = self.fdc_now();
        let b = self.bus.beta.as_mut().ok_or("no Beta 128 attached")?;
        b.advance(now);
        b.insert(drive & 3, disk);
        Ok(())
    }

    /// Eject; returns the disk as a TRD image if it was modified.
    pub fn beta_eject(&mut self, drive: usize) -> Option<Vec<u8>> {
        let now = self.fdc_now();
        let b = self.bus.beta.as_mut()?;
        b.advance(now);
        let d = b.eject(drive & 3)?;
        d.modified().then(|| d.to_trd())
    }

    /// Mounted track data and its TR-DOS catalogue, without converting or replacing the disk.
    pub fn beta_mounted_disk(&self, drive: usize) -> Option<&zx_beta::Disk> {
        self.bus.beta.as_ref()?.disk(drive)
    }

    /// Synchronize the running controller to the current time before a host save or acknowledgement.
    pub fn beta_mounted_disk_mut(&mut self, drive: usize) -> Option<&mut zx_beta::Disk> {
        let now = self.fdc_now();
        let beta = self.bus.beta.as_mut()?;
        beta.advance(now);
        beta.disk_mut(drive)
    }

    /// The disk in a drive as a TRD image, and whether it changed.
    pub fn beta_disk(&self, drive: usize) -> Option<(Vec<u8>, bool)> {
        self.bus.beta.as_ref()?.disk(drive & 3).map(|d| (d.to_trd(), d.modified()))
    }

    /// File names on the disk in a drive (TR-DOS catalogue).
    pub fn beta_catalogue(&self, drive: usize) -> Vec<String> {
        self.bus
            .beta
            .as_ref()
            .and_then(|b| b.disk(drive & 3))
            .map(|d| d.catalogue().iter().map(|f| f.display_name()).collect())
            .unwrap_or_default()
    }

    /// Drive whose light is on.
    pub fn beta_activity(&self) -> Option<usize> {
        self.bus.beta.as_ref()?.activity()
    }

    /// The Beta 128's "magic" button (NMI into TR-DOS).
    pub fn beta_magic(&mut self) {
        if let Some(b) = self.bus.beta.as_mut() {
            b.magic();
            self.cpu.nmi();
        }
    }

    // ------------------------------------------------------------ DivMMC

    /// Plug in a DivMMC with `firmware` (the 8 KB esxDOS ROM, supplied by
    /// the user) and `ram_kb` of RAM (128 is standard). Power-cycles.
    pub fn attach_divmmc(&mut self, firmware: Vec<u8>, ram_kb: usize) -> Result<(), String> {
        if firmware.is_empty() || firmware.len() > 0x2000 {
            return Err("the DivMMC firmware is an 8 KB ROM image (e.g. esxDOS)".into());
        }
        if ![32, 64, 128, 256, 512].contains(&ram_kb) {
            return Err("DivMMC RAM is 32, 64, 128, 256 or 512 KB".into());
        }
        let cards: Vec<_> = (0..2).map(|i| self.bus.divmmc.as_mut().and_then(|d| d.eject_card(i))).collect();
        let mut d = zx_divmmc::DivMmc::new(firmware, ram_kb);
        for (i, c) in cards.into_iter().enumerate() {
            if let Some(c) = c {
                d.insert_card(i, c);
            }
        }
        self.bus.divmmc = Some(d);
        self.reset(true);
        Ok(())
    }

    /// Unplug the DivMMC (power-cycles). Returns modified card images.
    pub fn detach_divmmc(&mut self) -> Vec<(usize, Vec<u8>)> {
        let mut out = Vec::new();
        if let Some(mut d) = self.bus.divmmc.take() {
            for i in 0..2 {
                if let Some(c) = d.eject_card(i)
                    && c.modified()
                {
                    out.push((i, c.into_image()));
                }
            }
            self.reset(true);
        }
        out
    }

    pub fn has_divmmc(&self) -> bool {
        self.bus.divmmc.is_some()
    }

    /// Insert an SD card image (raw .img/.mmc/.hdf) in slot 0 or 1.
    pub fn divmmc_insert_card(&mut self, slot: usize, image: Vec<u8>) -> Result<(), String> {
        let d = self.bus.divmmc.as_mut().ok_or("no DivMMC attached")?;
        d.insert_card(slot & 1, zx_divmmc::SdCard::from_image(image));
        Ok(())
    }

    /// Remove a card; returns its image (with any changes made by esxDOS).
    pub fn divmmc_eject_card(&mut self, slot: usize) -> Option<Vec<u8>> {
        self.bus.divmmc.as_mut()?.eject_card(slot & 1).map(|c| c.into_image())
    }

    /// The card's image now, and whether it changed since inserted/saved.
    pub fn divmmc_card(&self, slot: usize) -> Option<(&[u8], bool)> {
        self.bus.divmmc.as_ref()?.card(slot & 1).map(|c| (c.image(), c.modified()))
    }

    pub fn divmmc_card_saved(&mut self, slot: usize) {
        if let Some(c) = self.bus.divmmc.as_mut().and_then(|d| d.card_mut(slot & 1)) {
            c.clear_modified();
        }
    }

    /// The DivMMC's NMI button (esxDOS: the file browser).
    pub fn divmmc_nmi(&mut self) {
        if let Some(d) = self.bus.divmmc.as_mut()
            && d.nmi()
        {
            self.cpu.nmi();
        }
    }

    /// Automapping like the Next / ZX-Uno (only with 48K BASIC paged)
    /// instead of the original DivMMC (any ROM).
    pub fn divmmc_set_basic_rom_only(&mut self, on: bool) {
        if let Some(d) = self.bus.divmmc.as_mut() {
            d.set_automap_rule(if on { zx_divmmc::AutomapRule::BasicRomOnly } else { zx_divmmc::AutomapRule::Original });
        }
    }

    // ------------------------------------------------------------ cheats, screen

    /// Apply a cheat. `value` is used for POKEs whose value the user picks.
    pub fn apply_trainer(&mut self, trainer: &crate::Trainer, value: u8) {
        for p in &trainer.pokes {
            self.poke_bank(p.bank, p.address, p.value.unwrap_or(value));
        }
    }

    /// Undo a cheat (restore the original bytes).
    pub fn revert_trainer(&mut self, trainer: &crate::Trainer) {
        for p in &trainer.pokes {
            self.poke_bank(p.bank, p.address, p.original);
        }
    }

    fn poke_bank(&mut self, bank: Option<u8>, address: u16, value: u8) {
        match bank {
            // 48K .pok files use bank numbers too; on a 48K they mean the map.
            Some(b) if !self.bus.is_48k_class() && address >= 0xC000 => {
                self.bus.bank_mut(b)[(address & 0x3FFF) as usize] = value;
                if b == self.bus.screen_bank {
                    self.bus.redraw_video();
                }
            }
            _ => self.bus.poke(address, value),
        }
        self.engine.invalidate();
    }

    /// The displayed screen as a 6912-byte .scr file.
    pub fn save_screen(&self) -> Vec<u8> {
        self.bus.bank(self.bus.screen_bank)[..6912].to_vec()
    }

    // ------------------------------------------------------------ debugger

    pub fn cpu(&self) -> &Z80 {
        &self.cpu
    }

    pub fn cpu_mut(&mut self) -> &mut Z80 {
        &mut self.cpu
    }

    pub fn peek(&self, addr: u16) -> u8 {
        self.bus.peek(addr)
    }

    pub fn poke(&mut self, addr: u16, value: u8) {
        self.bus.poke(addr, value);
        self.engine.invalidate();
    }

    pub fn disassemble(&self, addr: u16) -> (String, u16) {
        z80::disassemble(|a| self.bus.peek(a), addr)
    }

    pub fn set_breakpoints(&mut self, pcs: &[u16]) {
        self.breakpoints = pcs.to_vec();
        self.bp_map.fill(0);
        for &pc in pcs {
            self.bp_map[(pc >> 6) as usize] |= 1 << (pc & 63);
        }
    }

    pub fn step_instruction(&mut self) {
        self.bus.refresh_hooks();
        if !self.mid_frame {
            self.start_frame();
            self.mid_frame = true;
        }
        let pc = self.cpu.pc;
        self.skip_bp = None;
        if let Some(p) = self.perf.as_mut() {
            // Not accounted: the frame's record has a gap.
            p.mark_incomplete();
        }
        if self.slt.is_some() {
            self.slt_trap(pc);
        }
        if !((pc == LD_BYTES || pc == SA_BYTES) && self.bus.basic_rom_paged() && self.rom_trap(pc)) {
            self.cpu.step(&mut *self.bus);
            self.instructions += 1;
            if let Some(t) = self.bus.ear_read.take() {
                self.detect_loader(t);
            }
        }
        if self.bus.t >= self.bus.frame_cpu_len() {
            self.mid_frame = false;
            self.end_frame();
        }
    }

    /// Why the last `run_frame` stopped early.
    pub fn stop_reason(&self) -> Option<crate::StopReason> {
        self.stop_reason
    }

    /// Breakpoint conditions: the breakpoint at `pc` only stops when the
    /// condition holds (see `zx::Condition` for the syntax). `None` clears.
    pub fn set_breakpoint_condition(&mut self, pc: u16, condition: Option<&str>) -> Result<(), String> {
        match condition.map(str::trim).filter(|c| !c.is_empty()) {
            Some(text) => {
                let c = crate::Condition::parse(text)?;
                self.conditions.insert(pc, c);
            }
            None => {
                self.conditions.remove(&pc);
            }
        }
        Ok(())
    }

    /// Remove every breakpoint condition.
    pub fn clear_breakpoint_conditions(&mut self) {
        self.conditions.clear();
    }

    /// Memory and port watchpoints: `run_frame` stops after the instruction
    /// that touched one (`stop_reason` says which).
    pub fn set_watchpoints(&mut self, list: &[crate::Watchpoint]) {
        self.bus.watches.set(list);
        self.bus.refresh_hooks();
    }

    /// Step over: a CALL, RST, DJNZ, block instruction or HALT runs to the
    /// following instruction (keep calling `run_frame` until it stops with
    /// `StopReason::Step`); anything else is a single step. Returns true if
    /// the machine must be run.
    pub fn step_over(&mut self) -> bool {
        let pc = self.cpu.pc;
        let op = self.peek(pc);
        let (_, len) = self.disassemble(pc);
        let ed = op == 0xED && (self.peek(pc.wrapping_add(1)) & 0xF4) == 0xB0;
        let runs = op == 0xCD || (op & 0xC7) == 0xC4 || (op & 0xC7) == 0xC7 || op == 0x10 || op == 0x76 || ed;
        if runs {
            self.step_mode = Some(StepMode::To(pc.wrapping_add(len)));
            self.skip_bp = Some(pc);
            true
        } else {
            self.step_instruction();
            self.stop_reason = Some(crate::StopReason::Step { pc: self.cpu.pc });
            false
        }
    }

    /// Run until the current subroutine returns.
    pub fn step_out(&mut self) {
        self.step_mode = Some(StepMode::Out(self.cpu.sp));
        self.skip_bp = Some(self.cpu.pc);
    }

    /// Run until PC reaches `addr`.
    pub fn run_to(&mut self, addr: u16) {
        self.step_mode = Some(StepMode::To(addr));
        self.skip_bp = Some(self.cpu.pc);
    }

    /// Run until PC reaches one of `points` (before its instruction runs)
    /// whose condition, if any, holds: `run_frame` then stops with
    /// `StopReason::Step` (keep calling it). With `skip_interrupts`,
    /// points reached inside an interrupt routine accepted after this call
    /// do not stop: the routine runs through to its return (source-level
    /// stepping). Breakpoints still stop. The instruction at PC runs
    /// first even when it is a point.
    pub fn run_to_points(&mut self, points: &[(u16, Option<crate::Condition>)], skip_interrupts: bool) {
        let mut map = vec![0u64; 1024];
        let mut conditions = std::collections::HashMap::new();
        for (pc, c) in points {
            map[(*pc >> 6) as usize] |= 1 << (pc & 63);
            if let Some(c) = c {
                conditions.insert(*pc, c.clone());
            }
        }
        self.points = Some(Box::new(StepPoints { map, conditions, skip_interrupts, isr: Vec::new() }));
        self.skip_bp = Some(self.cpu.pc);
    }

    /// Abandon a step over / step out / run to / run to points.
    pub fn cancel_step(&mut self) {
        self.step_mode = None;
        self.points = None;
    }

    /// A step (over, out, to an address or to points) is in progress.
    pub fn stepping(&self) -> bool {
        self.step_mode.is_some() || self.points.is_some()
    }

    /// Instructions executed since power-on (also counts interrupts and
    /// HALT cycles as one each). With `save_state`/`load_state` this gives
    /// stepping backwards: load a state from before, run to count - 1.
    pub fn instruction_count(&self) -> u64 {
        self.instructions
    }

    /// Execute exactly `n` instructions (crossing frames as needed).
    pub fn run_instructions(&mut self, n: u64) {
        for _ in 0..n {
            self.step_instruction();
        }
    }

    /// Keep the last `capacity` executed instructions (0 switches it off).
    pub fn set_trace(&mut self, capacity: usize) {
        self.trace = (capacity > 0).then(|| (capacity, VecDeque::with_capacity(capacity.min(1 << 20))));
    }

    pub fn trace(&self) -> Vec<crate::TraceEntry> {
        self.trace.as_ref().map(|(_, r)| r.iter().copied().collect()).unwrap_or_default()
    }

    /// Profiling: T-states spent in the instruction at each address.
    pub fn set_profiling(&mut self, on: bool) {
        self.profile = on.then(|| vec![0; 65536]);
    }

    pub fn profile(&self) -> Option<&[u32]> {
        self.profile.as_deref()
    }

    pub fn reset_profile(&mut self) {
        if let Some(p) = &mut self.profile {
            p.fill(0);
        }
    }

    /// Measure how each frame's CPU time is spent (busy, halted, lost to
    /// contention, busy T-states per scanline): the frame budget meter.
    pub fn set_frame_usage(&mut self, on: bool) {
        let lines = (self.bus.timing.frame_len / self.bus.timing.line_len) as usize;
        self.usage = on.then(|| crate::FrameUsage { busy_per_line: vec![0; lines], ..Default::default() });
        if !on {
            self.last_usage = None;
        }
    }

    /// The last complete frame's usage (with `set_frame_usage(true)`).
    pub fn frame_usage(&self) -> Option<&crate::FrameUsage> {
        self.last_usage.as_ref()
    }

    /// Performance recording (`None`: off, the default). While it is on,
    /// frames at the real CPU speed are recorded (see [`crate::PerfFrame`])
    /// for [`Machine::take_perf_frames`]; emulation is the same either
    /// way. Changing the configuration starts again at the next frame.
    pub fn set_perf(&mut self, config: Option<crate::PerfConfig>) {
        match config {
            None => {
                if self.perf.is_none() {
                    return;
                }
                self.perf = None;
                self.bus.perf = None;
            }
            Some(c) => {
                if self.perf.as_ref().is_some_and(|p| p.config == c) {
                    return;
                }
                self.perf = Some(Box::new(crate::perf::PerfState::new(c)));
                self.bus.perf = Some(Default::default());
            }
        }
        // (Memory accesses take the bus's hooked path while recording: the
        // contended ones are attributed there.)
        self.bus.refresh_hooks();
    }

    /// Recording is on.
    pub fn perf_on(&self) -> bool {
        self.perf.is_some()
    }

    /// The frames recorded since the last call (the machine keeps the last
    /// 64 if nobody takes them).
    pub fn take_perf_frames(&mut self) -> Vec<crate::PerfFrame> {
        self.perf.as_mut().map(|p| p.take()).unwrap_or_default()
    }

    /// $7FFD writes that changed the displayed screen (picture flips),
    /// counted always (wraps; starts again at a model change).
    pub fn flip_count(&self) -> u32 {
        self.bus.flips
    }

    /// The AY's 16 registers (128K models).
    pub fn ay_registers(&self) -> Option<[u8; 16]> {
        (self.bus.model.has_ay() || self.bus.ay_on_48k).then(|| self.bus.ay.registers())
    }

    /// The second AY of a TurboSound.
    pub fn ay2_registers(&self) -> Option<[u8; 16]> {
        self.bus.ay2.as_ref().map(|a| a.registers())
    }

    /// A RAM bank (0-7; the 48K uses 5, 2 and 0 for 4000, 8000, C000).
    pub fn ram_bank(&self, bank: u8) -> &[u8] {
        self.bus.bank(bank & 7)
    }

    /// Write into a RAM bank directly (whether or not it is paged in).
    pub fn poke_ram_bank(&mut self, bank: u8, offset: u16, value: u8) {
        let bank = bank & 7;
        self.bus.bank_mut(bank)[(offset & 0x3FFF) as usize] = value;
        if bank == self.bus.screen_bank {
            self.bus.video.invalidate();
        }
        self.engine.invalidate();
    }

    /// Track which addresses are read, written and executed (for a memory
    /// map). Costs a little per memory access while on.
    pub fn set_access_tracking(&mut self, on: bool) {
        self.bus.access = on.then(|| vec![0; 65536]);
        self.bus.refresh_hooks();
    }

    /// The accesses since the last call (per address: bit 0 read, bit 1
    /// written, bit 2 executed), and start a new period. Empty when off.
    pub fn take_access_map(&mut self) -> Vec<u8> {
        match &mut self.bus.access {
            Some(a) => std::mem::replace(a, vec![0; 65536]),
            None => Vec::new(),
        }
    }

    pub fn frame_tstate(&self) -> u32 {
        self.bus.t
    }

    pub fn paging_description(&self) -> String {
        let slot = |s: usize| match self.bus.slot_bank(s) {
            Some(b) => format!("RAM {b}"),
            None if s == 0 => format!("ROM {}", self.bus.rom_page()),
            None => "-".to_string(),
        };
        let mut d = format!("{} | {} | {} | {}", slot(0), slot(1), slot(2), slot(3));
        if !self.bus.is_48k_class() {
            d += &format!(", screen {}, 7FFD={:02X}", self.bus.screen_bank, self.bus.p7ffd);
            if matches!(self.bus.model, Model::SpectrumPlus2A | Model::SpectrumPlus3) {
                d += &format!(" 1FFD={:02X}", self.bus.p1ffd);
            }
            if self.bus.paging_locked() {
                d += " (locked)";
            }
        }
        d
    }

    pub fn border(&self) -> u8 {
        self.bus.border
    }

    /// Calibration hook: shift the ULA's border / paper column timing.
    #[doc(hidden)]
    pub fn debug_video_offsets(&mut self, border: i64, paper: i64) {
        self.bus.video = crate::video::Video::with_offsets(&self.bus.timing, border, paper);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn late_timings_apply() {
        let mut m = Machine::new(Model::Spectrum48k);
        let mut o = m.options().clone();
        o.late_timings = true;
        m.set_options(o);
        assert_eq!(m.bus.timing.first_pixel, 14_337);
        assert_eq!(m.bus.timing.contention_start, 14_336);
        m.load_file("hello.tap", include_bytes!("../tests/data/hello.tap")).unwrap();
        assert_eq!(m.bus.timing.first_pixel, 14_337);
        for _ in 0..10 {
            m.run_frame();
        }
        assert_eq!(m.bus.timing.first_pixel, 14_337);
    }

    /// TurboSound on a 48K brings both AYs (the doc of
    /// `Options::turbosound`): no separate "AY on the 48K" needed.
    #[test]
    fn turbosound_brings_the_ay_to_the_48k() {
        let mut m = Machine::new(Model::Spectrum48k);
        assert!(m.ay_registers().is_none());
        let mut o = m.options().clone();
        o.turbosound = true;
        m.set_options(o.clone());
        assert!(m.ay_registers().is_some() && m.ay2_registers().is_some());
        o.turbosound = false;
        m.set_options(o);
        assert!(m.ay_registers().is_none() && m.ay2_registers().is_none());
    }
}

fn beam_timing(model: Model) -> zx_peripherals::BeamTiming {
    match model {
        Model::Pentagon128 => zx_peripherals::BeamTiming::PENTAGON,
        m if m.is_48k_class() => zx_peripherals::BeamTiming::ZX48,
        _ => zx_peripherals::BeamTiming::ZX128,
    }
}

/// The keys that type `c` in the 128K / +3 editor (letters, digits, space,
/// quotes, colon, ENTER).
fn typed_key(c: char) -> Vec<Key> {
    use Key::*;
    const LETTERS: [Key; 26] = [A, B, C, D, E, F, G, H, I, J, K, L, M, N, O, P, Q, R, S, T, U, V, W, X, Y, Z];
    const DIGITS: [Key; 10] = [N0, N1, N2, N3, N4, N5, N6, N7, N8, N9];
    match c {
        'a'..='z' => vec![LETTERS[(c as u8 - b'a') as usize]],
        '0'..='9' => vec![DIGITS[(c as u8 - b'0') as usize]],
        ' ' => vec![Space],
        '"' => vec![Sym, P],
        ':' => vec![Sym, Z],
        '\n' => vec![Enter],
        _ => Vec::new(),
    }
}
