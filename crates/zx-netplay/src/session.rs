//! The netplay session: connection, state transfer, input exchange,
//! rollback, time synchronisation and desync checks.

use std::collections::VecDeque;
use std::io;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::{Duration, Instant};

use zx::Machine;

use crate::compress;
use crate::input::{apply_changes, apply_inputs, Input, JoystickPort};
use crate::protocol::{InputMsg, Packet, RejectReason, StateMeta, CHUNK, MAX_INPUTS, MAX_PACKET};
use crate::sim::Clock;
use crate::transport::{Transport, UdpTransport};

/// Which end of the session this is. The host is player 1 (inputs[0]),
/// the guest player 2 (inputs[1]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Host,
    Guest,
}

/// Session settings. Construct with `..Default::default()`.
#[derive(Clone, Debug)]
pub struct Options {
    /// Frames between pressing a key and the machine seeing it (0-8,
    /// default 2). Every frame of delay hides 20 ms of latency from
    /// rollback; 1-2 feels instant to most players.
    pub input_delay: u8,
    /// How many frames of the peer's input may be predicted (and so rolled
    /// back) before this side waits for the peer (0-30, default 8 = 160
    /// ms). 0 = no prediction (pure delay-based lockstep).
    pub max_rollback: u8,
    /// Host only (the guest uses the host's): which joystick interface
    /// each player's joystick drives.
    pub ports: [JoystickPort; 2],
    /// Host only: compare a hash of the machine state every this many
    /// frames (0 = never; default 60, i.e. every 1.2 s).
    pub check_interval: u32,
    /// Host only: send a fresh state when a desync is detected (at most
    /// 3 times per connection).
    pub resync_on_desync: bool,
    /// Wait a frame now and then when this side runs ahead of the peer
    /// (keeps both sides' rollbacks short). Default on.
    pub time_sync: bool,
    /// Report `Event::Interrupted` after this much silence from the peer.
    pub interrupt_timeout: Duration,
    /// Give up on a silent peer after this long.
    pub disconnect_timeout: Duration,
    /// Guest: give up connecting after this long.
    pub connect_timeout: Duration,
    /// Emit `Event::Stats` this often while connected (None = never).
    pub stats_interval: Option<Duration>,
    /// Keep every confirmed input since the last state transfer (see
    /// [`Session::input_log`]); for replays and tests. Grows by 18 bytes
    /// a frame.
    pub keep_input_log: bool,
    /// Guest: the local address to bind (default: any, ephemeral port).
    pub bind: Option<SocketAddr>,
    pub clock: Clock,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            input_delay: 2,
            max_rollback: 8,
            ports: [JoystickPort::Kempston, JoystickPort::Sinclair1],
            check_interval: 60,
            resync_on_desync: true,
            time_sync: true,
            interrupt_timeout: Duration::from_millis(1000),
            disconnect_timeout: Duration::from_secs(5),
            connect_timeout: Duration::from_secs(10),
            stats_interval: Some(Duration::from_secs(1)),
            keep_input_log: false,
            bind: None,
            clock: Clock::System,
        }
    }
}

/// Where the session is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Host: waiting for a guest. `advance_frame` runs the machine with the
    /// local input alone.
    Listening,
    /// Guest: knocking on the host's door.
    Connecting,
    /// The host's state is being transferred; both sides wait.
    Synchronizing,
    /// Playing together.
    Running,
    /// Host: play stopped by [`Session::suspend`]: the host's machine runs
    /// alone (e.g. loading a tape), the guest waits; `resync` resumes.
    Suspended,
    /// Over (disconnected, rejected, timed out). `advance_frame` runs the
    /// machine with the local input alone.
    Closed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DisconnectReason {
    /// The peer said goodbye.
    PeerLeft,
    /// Nothing heard from the peer for `disconnect_timeout`
    /// (`connect_timeout` while connecting).
    Timeout,
    /// The host refused us.
    Rejected(RejectReason),
    /// The state could not be used, or the socket failed.
    Error(String),
}

/// Something the frontend may want to show.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// Host: a guest arrived (the state transfer starts). Guest: the host
    /// accepted us.
    Connected { peer: SocketAddr },
    /// Host: the guest has the state for `epoch`; play starts at frame 0.
    StateSent { epoch: u16, bytes: usize, compressed: usize },
    /// Guest: the host's state was loaded into the machine; play starts.
    StateReceived { epoch: u16, bytes: usize, compressed: usize },
    /// The peer has been silent for this long (show "waiting...").
    Interrupted { silent: Duration },
    /// The peer is back after `Interrupted`.
    Resumed,
    /// The two machines differ at the start of `frame` (both had the same
    /// inputs): the emulation is not deterministic somewhere, or the
    /// frontend touched the machine. The host may resync automatically.
    Desync { epoch: u16, frame: u32, local: u64, remote: u64 },
    /// The connection is over. A host goes back to listening for a new
    /// guest; a guest's session is closed. The machine keeps its state.
    Disconnected { reason: DisconnectReason },
    /// Something that may cause a desync (a tape in the deck, a custom
    /// ROM...), or a recoverable oddity.
    Warning(String),
    Stats(Stats),
}

/// Why `advance_frame` did not run a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stall {
    /// Guest: not connected yet.
    Connecting,
    /// State transfer in progress (or the host suspended play).
    Synchronizing,
    /// The peer's inputs are more than `max_rollback` frames behind.
    WaitingForPeer,
    /// This side is ahead of the peer: wait one frame so both stay level.
    TimeSync,
}

/// What `advance_frame` did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Advance {
    /// Emulated frame `frame` (first re-simulating `rolled_back` frames
    /// with corrected inputs). Show the framebuffer, play the audio.
    Ran { frame: u32, rolled_back: u32 },
    /// Not connected: the frame ran with the local input alone.
    Offline,
    /// No new frame this time: keep showing the last picture. A rollback
    /// may still have corrected it (`rolled_back` > 0: redraw).
    Stalled { reason: Stall, rolled_back: u32 },
}

impl Advance {
    /// A new frame was emulated.
    pub fn ran(&self) -> bool {
        matches!(self, Advance::Ran { .. } | Advance::Offline)
    }
}

/// Counters for the status line and for tuning.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stats {
    pub phase: Option<Phase>,
    /// Smoothed round-trip time.
    pub ping_ms: Option<f32>,
    /// Frames emulated in this epoch (the next frame to run).
    pub frame: u32,
    /// The peer's frame as last reported.
    pub remote_frame: u32,
    /// Frames for which the peer's input is known (all frames below are
    /// final).
    pub confirmed: u32,
    /// How many frames this side runs ahead of the peer (smoothed).
    pub frame_advantage: f32,
    pub input_delay: u8,
    /// Rollbacks done, frames re-simulated in total, deepest rollback.
    pub rollbacks: u64,
    pub rollback_frames: u64,
    pub max_rollback: u32,
    pub stalls_waiting: u64,
    pub stalls_time_sync: u64,
    /// State hashes compared with the peer's, and mismatches among them.
    pub checks: u64,
    pub desyncs: u64,
    /// State transfers completed (the first one included).
    pub transfers: u32,
    pub packets_sent: u64,
    pub packets_received: u64,
    pub bytes_sent: u64,
    pub bytes_received: u64,
}

/// Every confirmed input of one epoch, from its start state: replaying it
/// on a machine reproduces the session's machine exactly.
#[derive(Clone, Debug)]
pub struct InputLog {
    pub epoch: u16,
    pub start_state: Vec<u8>,
    pub ports: [JoystickPort; 2],
    /// `frames[f]` = [player 1, player 2] inputs of frame f.
    pub frames: Vec<[Input; 2]>,
    pub(crate) options: NetMachineOptions,
}

impl InputLog {
    /// Put `machine` in the epoch's start state (machine options included).
    pub fn prepare(&self, machine: &mut Machine) -> Result<(), String> {
        self.options.apply(machine);
        machine.load_state(&self.start_state)
    }

    /// Prepare `machine`, then run the first `frames` logged frames.
    pub fn replay(&self, machine: &mut Machine, frames: usize) -> Result<(), String> {
        self.prepare(machine)?;
        machine.set_frame_skip(true);
        for inputs in &self.frames[..frames.min(self.frames.len())] {
            apply_inputs(machine, inputs, self.ports);
            machine.run_frame();
        }
        machine.set_frame_skip(false);
        Ok(())
    }
}

/// The machine options that change emulation (not just sound or
/// convenience): the guest takes the host's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct NetMachineOptions {
    flags: u16,
    ay_chip: u8,
    cpu_speed: u32,
}

impl NetMachineOptions {
    pub(crate) const LEN: usize = 7;

    pub(crate) fn from_machine(m: &Machine) -> NetMachineOptions {
        let o = m.options();
        let bits = [
            o.issue2,
            o.tape_fast_load,
            o.tape_auto_play,
            o.tape_accelerate,
            o.kempston_mouse,
            o.ulaplus,
            o.late_timings,
            o.turbosound,
            o.ay_on_48k,
            o.specdrum,
            o.covox,
            // Set when saves run in real time, so that a peer that does not
            // know the option (bit clear) means the default.
            !o.tape_fast_save,
        ];
        let flags = bits.iter().enumerate().fold(0u16, |f, (i, &b)| f | (b as u16) << i);
        let ay_chip = match o.ay_chip {
            zx::AyChip::Ay8912 => 0,
            zx::AyChip::Ym2149 => 1,
        };
        NetMachineOptions { flags, ay_chip, cpu_speed: m.cpu_speed() }
    }

    pub(crate) fn apply(&self, m: &mut Machine) {
        let mut o = m.options().clone();
        let b = |i: u32| self.flags & (1 << i) != 0;
        o.issue2 = b(0);
        o.tape_fast_load = b(1);
        o.tape_auto_play = b(2);
        o.tape_accelerate = b(3);
        o.kempston_mouse = b(4);
        o.ulaplus = b(5);
        o.late_timings = b(6);
        o.turbosound = b(7);
        o.ay_on_48k = b(8);
        o.specdrum = b(9);
        o.covox = b(10);
        o.tape_fast_save = !b(11);
        o.ay_chip = if self.ay_chip == 1 { zx::AyChip::Ym2149 } else { zx::AyChip::Ay8912 };
        if &o != m.options() {
            m.set_options(o);
        }
        if m.cpu_speed() != self.cpu_speed {
            m.set_cpu_speed(self.cpu_speed);
        }
    }

    pub(crate) fn encode(&self) -> [u8; Self::LEN] {
        let mut b = [0u8; Self::LEN];
        b[..2].copy_from_slice(&self.flags.to_le_bytes());
        b[2] = self.ay_chip;
        b[3..].copy_from_slice(&self.cpu_speed.to_le_bytes());
        b
    }

    pub(crate) fn decode(b: &[u8]) -> Option<NetMachineOptions> {
        Some(NetMachineOptions {
            flags: u16::from_le_bytes(b.get(..2)?.try_into().ok()?),
            ay_chip: *b.get(2)?,
            cpu_speed: u32::from_le_bytes(b.get(3..7)?.try_into().ok()?),
        })
    }
}

/// FNV-1a, 64 bits: the state hash compared between the two sides.
pub fn state_hash(data: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in data {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

fn random_u32() -> u32 {
    use std::hash::BuildHasher;
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    (std::collections::hash_map::RandomState::new().hash_one(t) as u32) | 1
}

/// Inputs by frame, contiguous from `base`.
#[derive(Default)]
struct InputQueue {
    base: u32,
    q: VecDeque<Input>,
}

impl InputQueue {
    fn end(&self) -> u32 {
        self.base + self.q.len() as u32
    }
    fn get(&self, f: u32) -> Option<Input> {
        f.checked_sub(self.base).and_then(|i| self.q.get(i as usize).copied())
    }
    fn last(&self) -> Option<Input> {
        self.q.back().copied()
    }
    fn push(&mut self, i: Input) {
        self.q.push_back(i);
    }
    /// Forget frames below `f` (always keeping the newest).
    fn trim_before(&mut self, f: u32) {
        while self.base < f && self.q.len() > 1 {
            self.q.pop_front();
            self.base += 1;
        }
    }
}

/// Smoothing of the frame-advantage samples (per packet, ~50 a second).
const ADV_ALPHA: f32 = 0.1;
/// Frames between two time-sync waits.
const SYNC_SPACING: u32 = 15;
/// Chunks (re)sent per poll during a state transfer (~1.2 KB each).
const CHUNK_BURST: usize = 16;
/// Largest state blob accepted (in chunks).
const MAX_CHUNKS: usize = 4096;
const FRAME_MS: f32 = 20.0;
const AUTO_RESYNCS: u32 = 3;

/// One epoch of play: from a state transfer to the next.
struct Game {
    epoch: u16,
    local_player: usize,
    ports: [JoystickPort; 2],
    /// The next frame to emulate (= frames emulated so far).
    frame: u32,
    delay: u32,
    window: u32,
    ring: usize,
    local: InputQueue,
    /// The peer's inputs: everything below `remote.end()` is final.
    remote: InputQueue,
    /// The peer input each emulated frame used (ring).
    used: Vec<Input>,
    /// State at the start of a frame (ring; only kept where needed).
    states: Vec<Option<(u32, Vec<u8>)>>,
    /// Earliest frame emulated with a wrong prediction.
    rollback_from: Option<u32>,
    /// How many of our inputs the peer has.
    peer_ack: u32,
    peer_frame: u32,
    local_adv: f32,
    remote_adv: f32,
    last_sync_stall: u32,
    check_interval: u32,
    next_check: u32,
    local_checks: VecDeque<(u32, u64)>,
    remote_checks: VecDeque<(u32, u64)>,
    reported_desync: Option<u32>,
    log: Option<InputLog>,
}

impl Game {
    #[allow(clippy::too_many_arguments)]
    fn new(
        epoch: u16,
        local_player: usize,
        ports: [JoystickPort; 2],
        opts: &Options,
        check_interval: u32,
        log: Option<(Vec<u8>, NetMachineOptions)>,
    ) -> Game {
        let delay = opts.input_delay.min(8) as u32;
        let window = opts.max_rollback.min(30) as u32;
        let ring = window as usize + 2;
        let mut local = InputQueue::default();
        for _ in 0..delay {
            local.push(Input::NONE);
        }
        Game {
            epoch,
            local_player,
            ports,
            frame: 0,
            delay,
            window,
            ring,
            local,
            remote: InputQueue::default(),
            used: vec![Input::NONE; ring],
            states: vec![None; ring],
            rollback_from: None,
            peer_ack: 0,
            peer_frame: 0,
            local_adv: 0.0,
            remote_adv: 0.0,
            last_sync_stall: 0,
            check_interval,
            next_check: check_interval,
            local_checks: VecDeque::new(),
            remote_checks: VecDeque::new(),
            reported_desync: None,
            log: log.map(|(start_state, options)| InputLog { epoch, start_state, ports, frames: Vec::new(), options }),
        }
    }

    fn is_check_frame(&self, f: u32) -> bool {
        self.check_interval > 0 && f > 0 && f.is_multiple_of(self.check_interval)
    }

    /// Only frames emulated on a prediction can be rolled back to (and
    /// check frames are hashed later): other states are not kept.
    fn needs_state(&self, f: u32) -> bool {
        f >= self.remote.end() || self.is_check_frame(f)
    }

    fn inputs_for(&mut self, f: u32) -> [Input; 2] {
        debug_assert!(f >= self.remote.base || self.remote.q.is_empty());
        let remote = self.remote.get(f).or_else(|| self.remote.last()).unwrap_or(Input::NONE);
        self.used[f as usize % self.ring] = remote;
        let local = self.local.get(f).unwrap_or(Input::NONE);
        let mut p = [Input::NONE; 2];
        p[self.local_player] = local;
        p[1 - self.local_player] = remote;
        p
    }

    fn push_local(&mut self, input: Input) {
        let target = self.frame + self.delay;
        if self.local.end() > target {
            // The delay was lowered: this frame already has an input.
            return;
        }
        while self.local.end() < target {
            let last = self.local.last().unwrap_or(Input::NONE);
            self.local.push(last);
        }
        self.local.push(input);
    }

    fn save(&mut self, machine: &Machine, f: u32) {
        let slot = f as usize % self.ring;
        self.states[slot] = if self.needs_state(f) { Some((f, machine.save_state())) } else { None };
    }

    fn run_frame(&mut self, machine: &mut Machine) {
        let f = self.frame;
        self.save(machine, f);
        let inputs = self.inputs_for(f);
        apply_inputs(machine, &inputs, self.ports);
        machine.set_frame_skip(false);
        machine.run_frame();
        self.frame += 1;
    }

    /// Re-emulate from the earliest mispredicted frame. Returns the number
    /// of frames re-emulated.
    fn rollback(&mut self, machine: &mut Machine, draw_last: bool, carry: &mut Vec<f32>, stats: &mut Stats) -> u32 {
        let Some(from) = self.rollback_from.take() else { return 0 };
        if from >= self.frame {
            return 0;
        }
        let slot = from as usize % self.ring;
        match &self.states[slot] {
            Some((f, state)) if *f == from => {
                // Keep the sound the frontend has not taken yet; the sound of
                // re-emulated frames is dropped (those frames were heard).
                machine.take_audio(carry);
                machine.load_state(state).expect("loading our own state");
            }
            _ => unreachable!("no state kept for rollback frame {from}"),
        }
        for f in from..self.frame {
            if f != from {
                self.save(machine, f);
            }
            machine.set_frame_skip(!(draw_last && f + 1 == self.frame));
            let inputs = self.inputs_for(f);
            apply_inputs(machine, &inputs, self.ports);
            machine.run_frame();
        }
        machine.set_frame_skip(false);
        let mut discard = Vec::new();
        machine.take_audio(&mut discard);
        let n = self.frame - from;
        stats.rollbacks += 1;
        stats.rollback_frames += n as u64;
        stats.max_rollback = stats.max_rollback.max(n);
        n
    }

    fn time_sync_wait(&mut self) -> bool {
        if self.frame < self.last_sync_stall + SYNC_SPACING {
            return false;
        }
        let diff = (self.local_adv - self.remote_adv) / 2.0;
        if diff >= 1.0 {
            self.last_sync_stall = self.frame;
            // Assume the wait worked until fresh samples say otherwise.
            self.local_adv -= 1.0;
            self.remote_adv += 1.0;
            return true;
        }
        false
    }

    fn compare(&mut self, frame: u32, local: u64, remote: u64, events: &mut Vec<Event>, stats: &mut Stats) -> bool {
        stats.checks += 1;
        if local != remote && self.reported_desync.is_none_or(|f| f < frame) {
            self.reported_desync = Some(frame);
            stats.desyncs += 1;
            events.push(Event::Desync { epoch: self.epoch, frame, local, remote });
            return true;
        }
        false
    }

    /// Returns true if a desync was found.
    fn add_remote_check(&mut self, frame: u32, hash: u64, events: &mut Vec<Event>, stats: &mut Stats) -> bool {
        if self.remote_checks.iter().any(|&(f, _)| f == frame) {
            return false;
        }
        self.remote_checks.push_back((frame, hash));
        if self.remote_checks.len() > 32 {
            self.remote_checks.pop_front();
        }
        if let Some(&(_, l)) = self.local_checks.iter().find(|&&(f, _)| f == frame) {
            return self.compare(frame, l, hash, events, stats);
        }
        false
    }

    /// After emulating: hash newly final check frames, log confirmed
    /// inputs, forget what is no longer needed. Returns true on desync.
    fn after(&mut self, events: &mut Vec<Event>, stats: &mut Stats) -> bool {
        let mut desync = false;
        while self.check_interval > 0 {
            let c = self.next_check;
            if c >= self.frame || c > self.remote.end() || self.rollback_from.is_some_and(|r| r < c) {
                break;
            }
            match &self.states[c as usize % self.ring] {
                Some((f, st)) if *f == c => {
                    let h = state_hash(st);
                    self.local_checks.push_back((c, h));
                    if self.local_checks.len() > 32 {
                        self.local_checks.pop_front();
                    }
                    if let Some(&(_, r)) = self.remote_checks.iter().find(|&&(f, _)| f == c) {
                        desync |= self.compare(c, h, r, events, stats);
                    }
                }
                _ => events.push(Event::Warning(format!("state check of frame {c} skipped"))),
            }
            self.next_check += self.check_interval;
        }
        let mut log_next = u32::MAX;
        if let Some(log) = &mut self.log {
            let end = self.remote.end().min(self.local.end());
            let lp = self.local_player;
            while (log.frames.len() as u32) < end {
                let f = log.frames.len() as u32;
                let mut p = [Input::NONE; 2];
                p[lp] = self.local.get(f).unwrap_or_default();
                p[1 - lp] = self.remote.get(f).unwrap_or_default();
                log.frames.push(p);
            }
            log_next = log.frames.len() as u32;
        }
        let keep = self.frame.saturating_sub(self.ring as u32 + 1).min(log_next);
        self.remote.trim_before(keep);
        self.local.trim_before(keep.min(self.peer_ack));
        desync
    }
}

struct OutTransfer {
    epoch: u16,
    chunks: Vec<Vec<u8>>,
    acked: Vec<bool>,
    sent_at: Vec<Option<Instant>>,
    raw: usize,
    compressed: usize,
    state: Vec<u8>,
    options: NetMachineOptions,
}

struct InTransfer {
    epoch: u16,
    chunks: Vec<Option<Vec<u8>>>,
    have: usize,
    ack_due: bool,
    last_ack: Option<Instant>,
}

impl InTransfer {
    fn bits(&self) -> Vec<u8> {
        let mut bits = vec![0u8; self.chunks.len().div_ceil(8)];
        for (i, c) in self.chunks.iter().enumerate() {
            if c.is_some() {
                bits[i / 8] |= 1 << (i % 8);
            }
        }
        bits
    }
}

/// A two-player rollback netplay session over UDP (or any [`Transport`]).
///
/// The frontend calls [`poll`](Session::poll) and then
/// [`advance_frame`](Session::advance_frame) once per frame from its
/// emulation thread, instead of `Machine::run_frame`, and takes sound with
/// [`take_audio`](Session::take_audio). It must not change the machine's
/// state otherwise while the session runs (load files, reset, poke, use
/// the debugger, call `key`/`joystick`): the two machines would differ.
/// To change the game, the host does it and calls
/// [`resync`](Session::resync).
pub struct Session {
    role: Role,
    opts: Options,
    transport: Box<dyn Transport>,
    clock: Clock,
    t0: Instant,
    phase: Phase,
    peer: Option<SocketAddr>,
    nonce: u32,
    conn: u32,
    /// Host: the epoch of the current game or transfer. Guest: the newest
    /// epoch seen.
    epoch: u16,
    events: Vec<Event>,
    last_recv: Instant,
    last_send: Instant,
    connect_started: Instant,
    last_hello: Option<Instant>,
    interrupted: bool,
    rtt: Option<f32>,
    /// The peer's last timestamp and when it arrived.
    peer_ts: Option<(u32, Instant)>,
    out: Option<OutTransfer>,
    inc: Option<InTransfer>,
    game: Option<Game>,
    ports: [JoystickPort; 2],
    check_interval: u32,
    stats: Stats,
    last_stats: Instant,
    audio_carry: Vec<f32>,
    resync_wanted: bool,
    auto_resyncs: u32,
    last_hold: Option<Instant>,
    /// Inputs of the last offline frame (None: the next offline frame sets
    /// the whole input).
    offline_prev: Option<[Input; 2]>,
    buf: Vec<u8>,
}

impl Session {
    /// Host a session on `bind` (e.g. `0.0.0.0:7777`).
    pub fn host(bind: SocketAddr, options: Options) -> io::Result<Session> {
        Ok(Session::host_with(Box::new(UdpTransport::bind(bind)?), options))
    }

    /// Join the host at `peer`.
    pub fn join(peer: SocketAddr, options: Options) -> io::Result<Session> {
        let bind = options.bind.unwrap_or_else(|| {
            if peer.is_ipv4() {
                SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0))
            } else {
                SocketAddr::from((Ipv6Addr::UNSPECIFIED, 0))
            }
        });
        Ok(Session::join_with(Box::new(UdpTransport::bind(bind)?), peer, options))
    }

    pub fn host_with(transport: Box<dyn Transport>, options: Options) -> Session {
        Session::new(Role::Host, transport, None, options)
    }

    pub fn join_with(transport: Box<dyn Transport>, peer: SocketAddr, options: Options) -> Session {
        let mut s = Session::new(Role::Guest, transport, Some(peer), options);
        s.send_hello();
        s
    }

    fn new(role: Role, transport: Box<dyn Transport>, peer: Option<SocketAddr>, opts: Options) -> Session {
        let clock = opts.clock.clone();
        let now = clock.now();
        Session {
            role,
            ports: opts.ports,
            check_interval: opts.check_interval,
            phase: if role == Role::Host { Phase::Listening } else { Phase::Connecting },
            transport,
            clock,
            t0: now,
            peer,
            nonce: random_u32(),
            conn: 0,
            epoch: 0,
            events: Vec::new(),
            last_recv: now,
            last_send: now,
            connect_started: now,
            last_hello: None,
            interrupted: false,
            rtt: None,
            peer_ts: None,
            out: None,
            inc: None,
            game: None,
            stats: Stats::default(),
            last_stats: now,
            audio_carry: Vec::new(),
            resync_wanted: false,
            auto_resyncs: 0,
            last_hold: None,
            offline_prev: None,
            buf: vec![0u8; 2048],
            opts,
        }
    }

    pub fn role(&self) -> Role {
        self.role
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    pub fn peer(&self) -> Option<SocketAddr> {
        self.peer
    }

    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.transport.local_addr()
    }

    /// The local player's index in `apply_inputs`' inputs (host 0, guest 1).
    pub fn local_player(&self) -> usize {
        match self.role {
            Role::Host => 0,
            Role::Guest => 1,
        }
    }

    /// The joystick interfaces in use (the guest's come from the host).
    pub fn ports(&self) -> [JoystickPort; 2] {
        self.ports
    }

    /// Host: change the joystick interfaces. Takes effect with the next
    /// state transfer (call `resync`), so both sides switch on the same
    /// frame.
    pub fn set_ports(&mut self, ports: [JoystickPort; 2]) {
        if self.role == Role::Host {
            self.opts.ports = ports;
            if self.game.is_none() && self.out.is_none() {
                self.ports = ports;
            }
        }
    }

    /// The next frame to run in the current epoch.
    pub fn frame(&self) -> u32 {
        self.game.as_ref().map_or(0, |g| g.frame)
    }

    /// Frames below this have final inputs from both players.
    pub fn confirmed_frame(&self) -> u32 {
        self.game.as_ref().map_or(0, |g| g.remote.end().min(g.local.end()))
    }

    pub fn epoch(&self) -> u16 {
        self.epoch
    }

    /// Change the local input delay (takes effect from the next frame).
    pub fn set_input_delay(&mut self, frames: u8) {
        self.opts.input_delay = frames.min(8);
        if let Some(g) = &mut self.game {
            g.delay = frames.min(8) as u32;
        }
    }

    pub fn stats(&self) -> Stats {
        let mut s = self.stats.clone();
        s.phase = Some(self.phase);
        s.ping_ms = self.rtt;
        s.input_delay = self.opts.input_delay;
        if let Some(g) = &self.game {
            s.frame = g.frame;
            s.remote_frame = g.peer_frame;
            s.confirmed = g.remote.end();
            s.frame_advantage = g.local_adv;
        }
        s
    }

    /// With `keep_input_log`: every confirmed input of the current epoch.
    pub fn input_log(&self) -> Option<&InputLog> {
        self.game.as_ref().and_then(|g| g.log.as_ref())
    }

    /// Sound produced since the last call. Use this instead of
    /// `Machine::take_audio` while the session runs (a rollback keeps the
    /// sound you had not taken yet here).
    pub fn take_audio(&mut self, machine: &mut Machine, out: &mut Vec<f32>) {
        out.append(&mut self.audio_carry);
        machine.take_audio(out);
    }

    /// Process network traffic (non-blocking) and timers; returns what
    /// happened since the last call. Call once per frame, before
    /// `advance_frame` (calling it more often lowers latency a little).
    pub fn poll(&mut self, machine: &mut Machine) -> Vec<Event> {
        self.receive(machine);
        self.pump(machine);
        let now = self.clock.now();
        if let Some(iv) = self.opts.stats_interval
            && matches!(self.phase, Phase::Running | Phase::Synchronizing | Phase::Suspended)
            && now.duration_since(self.last_stats) >= iv
        {
            self.last_stats = now;
            let s = self.stats();
            self.events.push(Event::Stats(s));
        }
        std::mem::take(&mut self.events)
    }

    /// Run one frame with the local player's input (or wait, see
    /// [`Advance`]). Does any rollback first.
    pub fn advance_frame(&mut self, machine: &mut Machine, local: Input) -> Advance {
        let local = local.sanitized();
        match self.phase {
            Phase::Listening | Phase::Closed | Phase::Suspended => {
                let mut inputs = [Input::NONE; 2];
                inputs[self.local_player()] = local;
                match self.offline_prev {
                    Some(prev) => apply_changes(machine, &inputs, &prev, self.ports),
                    None => apply_inputs(machine, &inputs, self.ports),
                }
                self.offline_prev = Some(inputs);
                machine.set_frame_skip(false);
                machine.run_frame();
                return Advance::Offline;
            }
            Phase::Connecting => return Advance::Stalled { reason: Stall::Connecting, rolled_back: 0 },
            Phase::Synchronizing => {
                self.pump(machine);
                return Advance::Stalled { reason: Stall::Synchronizing, rolled_back: 0 };
            }
            Phase::Running => {}
        }
        let time_sync = self.opts.time_sync;
        let g = self.game.as_mut().expect("running without a game");
        let stall = if g.frame >= g.remote.end() + g.window {
            Some(Stall::WaitingForPeer)
        } else if time_sync && g.time_sync_wait() {
            Some(Stall::TimeSync)
        } else {
            None
        };
        let rolled_back = g.rollback(machine, stall.is_some(), &mut self.audio_carry, &mut self.stats);
        let frame = g.frame;
        if stall.is_none() {
            g.push_local(local);
            g.run_frame(machine);
        }
        let desync = g.after(&mut self.events, &mut self.stats);
        self.on_desync(desync);
        self.send_inputs();
        match stall {
            None => Advance::Ran { frame, rolled_back },
            Some(reason) => {
                match reason {
                    Stall::WaitingForPeer => self.stats.stalls_waiting += 1,
                    Stall::TimeSync => self.stats.stalls_time_sync += 1,
                    _ => {}
                }
                Advance::Stalled { reason, rolled_back }
            }
        }
    }

    /// Apply corrections that arrived since the last frame without running
    /// a new one (e.g. while paused, or to compare machines in a test).
    /// Returns the number of frames re-emulated.
    pub fn settle(&mut self, machine: &mut Machine) -> u32 {
        let Some(g) = self.game.as_mut() else { return 0 };
        if self.phase != Phase::Running {
            return 0;
        }
        let n = g.rollback(machine, true, &mut self.audio_carry, &mut self.stats);
        let desync = g.after(&mut self.events, &mut self.stats);
        self.on_desync(desync);
        n
    }

    /// Host: send the machine's current state to the guest and restart
    /// both from it (after loading another game, a reset, a desync...).
    /// Returns false if there is no guest.
    pub fn resync(&mut self, machine: &mut Machine) -> bool {
        if self.role != Role::Host || !matches!(self.phase, Phase::Running | Phase::Synchronizing | Phase::Suspended) {
            return false;
        }
        self.begin_transfer(machine);
        true
    }

    /// Host: stop play on both sides; `advance_frame` then runs the host's
    /// machine alone (with the local input) while the guest waits. Use it
    /// to load a tape or set up a game, then call `resync` to send the
    /// result and play on. Returns false if there is no guest.
    pub fn suspend(&mut self) -> bool {
        if self.role != Role::Host || !matches!(self.phase, Phase::Running | Phase::Synchronizing) {
            return false;
        }
        self.epoch = self.epoch.wrapping_add(1).max(1);
        self.game = None;
        self.out = None;
        self.resync_wanted = false;
        self.phase = Phase::Suspended;
        self.offline_prev = None;
        self.send_hold();
        true
    }

    /// Guest: ask the host for a fresh state.
    pub fn request_resync(&mut self) {
        if self.role == Role::Guest && self.phase == Phase::Running {
            self.send(&Packet::ResyncRequest { conn: self.conn, epoch: self.epoch });
        }
    }

    /// Leave: tell the peer and close the session.
    pub fn disconnect(&mut self) {
        if matches!(self.phase, Phase::Running | Phase::Synchronizing | Phase::Suspended) {
            for _ in 0..3 {
                self.send(&Packet::Bye { conn: self.conn });
            }
        }
        self.phase = Phase::Closed;
        self.offline_prev = None;
        self.game = None;
        self.out = None;
        self.inc = None;
    }

    // ------------------------------------------------------------ internals

    fn now_ms(&self) -> u32 {
        (self.clock.now().duration_since(self.t0).as_millis() as u32).wrapping_add(1)
    }

    fn send(&mut self, p: &Packet) {
        let Some(to) = self.peer else { return };
        self.send_to(p, to);
    }

    fn send_to(&mut self, p: &Packet, to: SocketAddr) {
        let data = p.encode();
        debug_assert!(data.len() <= MAX_PACKET);
        self.stats.packets_sent += 1;
        self.stats.bytes_sent += data.len() as u64;
        self.last_send = self.clock.now();
        // A failed send is a lost packet; timeouts deal with dead links.
        let _ = self.transport.send_to(&data, to);
    }

    fn send_hold(&mut self) {
        self.last_hold = Some(self.clock.now());
        self.send(&Packet::Hold { conn: self.conn, epoch: self.epoch });
    }

    fn send_hello(&mut self) {
        self.last_hello = Some(self.clock.now());
        self.send(&Packet::Hello { nonce: self.nonce });
    }

    fn send_inputs(&mut self) {
        let now = self.clock.now();
        let ts = self.now_ms();
        let (echo_ts, echo_hold) = match self.peer_ts {
            Some((t, at)) => (t, now.duration_since(at).as_millis().min(u16::MAX as u128) as u16),
            None => (0, 0),
        };
        let Some(g) = &self.game else { return };
        let start = g.peer_ack.clamp(g.local.base, g.local.end());
        let n = (g.local.end() - start).min(MAX_INPUTS as u32);
        let inputs = (start..start + n).map(|f| g.local.get(f).unwrap_or_default()).collect();
        let checks = g.local_checks.iter().rev().take(2).copied().collect();
        let msg = InputMsg {
            conn: self.conn,
            epoch: g.epoch,
            frame: g.frame,
            ack: g.remote.end(),
            advantage: (g.local_adv * 100.0).clamp(-30000.0, 30000.0) as i16,
            ts,
            echo_ts,
            echo_hold,
            start,
            inputs,
            checks,
        };
        self.send(&Packet::Inputs(msg));
    }

    fn receive(&mut self, machine: &mut Machine) {
        loop {
            let (n, from) = match self.transport.recv_from(&mut self.buf) {
                Ok(Some(x)) => x,
                Ok(None) => break,
                Err(e) => {
                    self.events.push(Event::Warning(format!("network receive failed: {e}")));
                    break;
                }
            };
            self.stats.packets_received += 1;
            self.stats.bytes_received += n as u64;
            match Packet::decode(&self.buf[..n]) {
                Ok(p) => self.handle(p, from, machine),
                Err(Some(nonce)) if self.role == Role::Host => {
                    self.send_to(&Packet::Reject { nonce, reason: RejectReason::Version }, from)
                }
                Err(_) => {}
            }
        }
    }

    /// The packet belongs to our connection.
    fn ours(&self, conn: u32) -> bool {
        conn == self.conn && self.conn != 0 && self.peer.is_some()
    }

    /// A valid packet of our connection arrived from `from`. The peer's
    /// address may change mid-session (a NAT forgetting its mapping and
    /// making a new one): follow it, the connection id vouches for it.
    fn heard(&mut self, from: SocketAddr) {
        self.peer = Some(from);
        self.last_recv = self.clock.now();
        if self.interrupted {
            self.interrupted = false;
            self.events.push(Event::Resumed);
        }
    }

    fn handle(&mut self, p: Packet, from: SocketAddr, machine: &mut Machine) {
        match (self.role, p) {
            (Role::Host, Packet::Hello { nonce }) => self.on_hello(nonce, from, machine),
            (Role::Host, Packet::ChunkAck { conn, epoch, count, bits }) if self.ours(conn) => {
                self.heard(from);
                if let Some(out) = &mut self.out
                    && out.epoch == epoch
                    && count as usize == out.chunks.len()
                {
                    for i in 0..out.chunks.len() {
                        if bits[i / 8] & (1 << (i % 8)) != 0 {
                            out.acked[i] = true;
                        }
                    }
                    if out.acked.iter().all(|&a| a) {
                        self.finish_out();
                    }
                }
            }
            (Role::Host, Packet::ResyncRequest { conn, epoch }) if self.ours(conn) => {
                self.heard(from);
                if epoch == self.epoch && self.phase == Phase::Running {
                    self.resync_wanted = true;
                }
            }
            (Role::Guest, Packet::Welcome { nonce, conn }) => {
                if self.phase == Phase::Connecting && nonce == self.nonce {
                    self.conn = conn;
                    self.peer = Some(from);
                    self.phase = Phase::Synchronizing;
                    self.heard(from);
                    self.events.push(Event::Connected { peer: from });
                }
            }
            (Role::Guest, Packet::Reject { nonce, reason }) => {
                if self.phase == Phase::Connecting && nonce == self.nonce {
                    self.close(DisconnectReason::Rejected(reason));
                }
            }
            (Role::Guest, Packet::Hold { conn, epoch }) if self.ours(conn) => {
                self.heard(from);
                if (epoch.wrapping_sub(self.epoch) as i16) > 0 {
                    self.epoch = epoch;
                    self.game = None;
                    self.inc = None;
                    self.phase = Phase::Synchronizing;
                }
                if epoch == self.epoch && self.inc.is_none() {
                    self.send(&Packet::ChunkAck { conn: self.conn, epoch, count: 0, bits: Vec::new() });
                }
            }
            (Role::Guest, Packet::Chunk { conn, epoch, index, count, data }) if self.ours(conn) => {
                self.heard(from);
                self.on_chunk(epoch, index, count, data, machine);
            }
            (_, Packet::Inputs(m)) if self.ours(m.conn) => {
                self.heard(from);
                if self.role == Role::Host
                    && self.phase == Phase::Synchronizing
                    && self.out.as_ref().is_some_and(|o| o.epoch == m.epoch)
                {
                    // The guest is playing: it has the state (its ack was lost).
                    self.finish_out();
                }
                if self.phase == Phase::Running && self.game.as_ref().is_some_and(|g| g.epoch == m.epoch) {
                    self.on_inputs(m);
                }
            }
            (_, Packet::Bye { conn }) if self.ours(conn) => self.peer_lost(DisconnectReason::PeerLeft),
            _ => {}
        }
    }

    fn on_hello(&mut self, nonce: u32, from: SocketAddr, machine: &mut Machine) {
        match self.phase {
            Phase::Listening => {}
            Phase::Synchronizing | Phase::Running | Phase::Suspended if self.peer == Some(from) => {
                if nonce == self.nonce {
                    // Our Welcome was lost.
                    self.send(&Packet::Welcome { nonce, conn: self.conn });
                    return;
                }
                // The guest started over: treat as a new connection.
            }
            Phase::Synchronizing | Phase::Running | Phase::Suspended => {
                self.send_to(&Packet::Reject { nonce, reason: RejectReason::Busy }, from);
                return;
            }
            _ => return,
        }
        self.peer = Some(from);
        self.nonce = nonce;
        self.conn = random_u32();
        self.interrupted = false;
        self.rtt = None;
        self.peer_ts = None;
        self.auto_resyncs = 0;
        self.heard(from);
        self.send(&Packet::Welcome { nonce, conn: self.conn });
        self.events.push(Event::Connected { peer: from });
        self.begin_transfer(machine);
    }

    /// Host: snapshot the machine and start sending it.
    fn begin_transfer(&mut self, machine: &mut Machine) {
        if machine.tape_summary().is_some() {
            machine.tape_eject();
            self.events.push(Event::Warning(
                "the tape was ejected: tapes are not shared over netplay (load the game first)".into(),
            ));
        }
        if machine.has_custom_rom() {
            self.events.push(Event::Warning("a custom ROM is not shared over netplay: expect a desync".into()));
        }
        if machine.rzx_status().is_some() {
            machine.rzx_stop();
            self.events.push(Event::Warning("RZX playback/recording stopped for netplay".into()));
        }
        if machine.has_divmmc() {
            self.events.push(Event::Warning(
                "the DivMMC (firmware, SD card) is not shared over netplay: expect a desync if the guest has none".into(),
            ));
        }
        if machine.disk_status().is_some_and(|d| d.iter().any(|d| d.inserted)) {
            self.events.push(Event::Warning("disks are not shared over netplay: disk access will desync".into()));
        }
        normalize(machine);
        self.ports = self.opts.ports;
        let state = machine.save_state();
        let options = NetMachineOptions::from_machine(machine);
        let meta = StateMeta {
            hash: state_hash(&state),
            raw_len: state.len() as u32,
            ports: self.ports,
            check_interval: self.check_interval,
            options,
        };
        let z = compress::compress(&state);
        let blob = meta.encode_blob(&z);
        let chunks: Vec<Vec<u8>> = blob.chunks(CHUNK).map(|c| c.to_vec()).collect();
        assert!(chunks.len() <= MAX_CHUNKS, "state too large to send");
        self.epoch = self.epoch.wrapping_add(1).max(1);
        let n = chunks.len();
        self.out = Some(OutTransfer {
            epoch: self.epoch,
            chunks,
            acked: vec![false; n],
            sent_at: vec![None; n],
            raw: state.len(),
            compressed: blob.len(),
            state,
            options,
        });
        self.game = None;
        self.resync_wanted = false;
        self.phase = Phase::Synchronizing;
        self.pump_out();
    }

    fn finish_out(&mut self) {
        let Some(out) = self.out.take() else { return };
        let log = self.opts.keep_input_log.then(|| (out.state.clone(), out.options));
        self.game = Some(Game::new(out.epoch, 0, self.ports, &self.opts, self.check_interval, log));
        self.phase = Phase::Running;
        self.stats.transfers += 1;
        self.events.push(Event::StateSent { epoch: out.epoch, bytes: out.raw, compressed: out.compressed });
    }

    fn pump_out(&mut self) {
        let now = self.clock.now();
        let rto = Duration::from_millis(self.rtt.map_or(250.0, |r| (r * 1.5).max(60.0)) as u64);
        let Some(out) = &mut self.out else { return };
        let mut send = Vec::new();
        for i in 0..out.chunks.len() {
            if send.len() >= CHUNK_BURST {
                break;
            }
            if !out.acked[i] && out.sent_at[i].is_none_or(|t| now.duration_since(t) >= rto) {
                out.sent_at[i] = Some(now);
                send.push(Packet::Chunk {
                    conn: self.conn,
                    epoch: out.epoch,
                    index: i as u16,
                    count: out.chunks.len() as u16,
                    data: out.chunks[i].clone(),
                });
            }
        }
        for p in send {
            self.send(&p);
        }
    }

    fn on_chunk(&mut self, epoch: u16, index: u16, count: u16, data: Vec<u8>, machine: &mut Machine) {
        let newer = (epoch.wrapping_sub(self.epoch) as i16) > 0;
        if newer {
            if count as usize > MAX_CHUNKS {
                return;
            }
            self.epoch = epoch;
            self.game = None;
            self.phase = Phase::Synchronizing;
            self.inc = Some(InTransfer {
                epoch,
                chunks: vec![None; count as usize],
                have: 0,
                ack_due: true,
                last_ack: None,
            });
        } else if epoch != self.epoch {
            return;
        }
        let Some(inc) = &mut self.inc else {
            // Already complete: the host missed our acknowledgement.
            if self.game.as_ref().is_some_and(|g| g.epoch == epoch) {
                let bits = vec![0xFFu8; (count as usize).div_ceil(8)];
                self.send(&Packet::ChunkAck { conn: self.conn, epoch, count, bits });
            }
            return;
        };
        if inc.epoch != epoch || inc.chunks.len() != count as usize {
            return;
        }
        inc.ack_due = true;
        let slot = &mut inc.chunks[index as usize];
        if slot.is_none() {
            *slot = Some(data);
            inc.have += 1;
        }
        if inc.have == inc.chunks.len() {
            self.finish_in(machine);
        }
    }

    fn finish_in(&mut self, machine: &mut Machine) {
        let Some(inc) = self.inc.take() else { return };
        let bits = inc.bits();
        let count = inc.chunks.len() as u16;
        let blob: Vec<u8> = inc.chunks.into_iter().flatten().flatten().collect();
        let result = (|| {
            let (meta, z) = StateMeta::decode_blob(&blob).ok_or("bad state header")?;
            let state = compress::decompress(z, meta.raw_len as usize)?;
            if state.len() != meta.raw_len as usize || state_hash(&state) != meta.hash {
                return Err("state damaged in transfer");
            }
            Ok((meta, state))
        })();
        let (meta, state) = match result {
            Ok(x) => x,
            Err(e) => return self.fail(format!("state transfer: {e}")),
        };
        machine.tape_eject();
        if machine.has_custom_rom() {
            machine.remove_custom_rom();
        }
        if machine.rzx_status().is_some() {
            machine.rzx_stop();
        }
        meta.options.apply(machine);
        if let Err(e) = machine.load_state(&state) {
            return self.fail(format!("cannot load the host's state: {e}"));
        }
        normalize(machine);
        if state_hash(&machine.save_state()) != meta.hash {
            self.events.push(Event::Warning("the loaded state differs from the host's: expect a desync".into()));
        }
        self.ports = meta.ports;
        self.check_interval = meta.check_interval;
        let log = self.opts.keep_input_log.then(|| (state.clone(), meta.options));
        self.game = Some(Game::new(self.epoch, 1, self.ports, &self.opts, self.check_interval, log));
        self.phase = Phase::Running;
        self.stats.transfers += 1;
        self.events.push(Event::StateReceived { epoch: self.epoch, bytes: state.len(), compressed: blob.len() });
        for _ in 0..2 {
            self.send(&Packet::ChunkAck { conn: self.conn, epoch: self.epoch, count, bits: bits.clone() });
        }
    }

    fn on_inputs(&mut self, m: InputMsg) {
        let now = self.clock.now();
        self.peer_ts = Some((m.ts, now));
        if m.echo_ts != 0 {
            let sample = self.now_ms().wrapping_sub(m.echo_ts).wrapping_sub(m.echo_hold as u32);
            if sample < 10_000 {
                let s = sample as f32;
                self.rtt = Some(self.rtt.map_or(s, |r| r * 0.9 + s * 0.1));
            }
        }
        let one_way = self.rtt.unwrap_or(0.0) / 2.0 / FRAME_MS;
        let g = self.game.as_mut().unwrap();
        if m.frame >= g.peer_frame {
            g.peer_frame = m.frame;
            let sample = g.frame as f32 - (m.frame as f32 + one_way);
            g.local_adv += (sample - g.local_adv) * ADV_ALPHA;
            g.remote_adv += (m.advantage as f32 / 100.0 - g.remote_adv) * ADV_ALPHA;
        }
        if m.ack > g.peer_ack && m.ack <= g.local.end() {
            g.peer_ack = m.ack;
        }
        for (k, &input) in m.inputs.iter().enumerate() {
            let f = m.start + k as u32;
            let end = g.remote.end();
            if f < end {
                continue;
            }
            if f > end {
                break;
            }
            g.remote.push(input);
            if f < g.frame {
                debug_assert!(g.frame - f <= g.window);
                if g.used[f as usize % g.ring] != input {
                    g.rollback_from = Some(g.rollback_from.map_or(f, |r| r.min(f)));
                }
            }
        }
        let mut desync = false;
        for &(f, h) in &m.checks {
            desync |= g.add_remote_check(f, h, &mut self.events, &mut self.stats);
        }
        self.on_desync(desync);
    }

    fn on_desync(&mut self, desync: bool) {
        if desync && self.role == Role::Host && self.opts.resync_on_desync && self.auto_resyncs < AUTO_RESYNCS {
            self.auto_resyncs += 1;
            self.resync_wanted = true;
        }
    }

    /// Timers: retransmission, keepalive, timeouts, pending resync.
    fn pump(&mut self, machine: &mut Machine) {
        let now = self.clock.now();
        match self.phase {
            Phase::Connecting => {
                if now.duration_since(self.connect_started) >= self.opts.connect_timeout {
                    self.close(DisconnectReason::Timeout);
                } else if self.last_hello.is_none_or(|t| now.duration_since(t) >= Duration::from_millis(250)) {
                    self.send_hello();
                }
                return;
            }
            Phase::Synchronizing | Phase::Running | Phase::Suspended => {}
            Phase::Listening | Phase::Closed => return,
        }
        let silent = now.duration_since(self.last_recv);
        if silent >= self.opts.disconnect_timeout {
            self.peer_lost(DisconnectReason::Timeout);
            return;
        }
        if silent >= self.opts.interrupt_timeout && !self.interrupted {
            self.interrupted = true;
            self.events.push(Event::Interrupted { silent });
        }
        if self.resync_wanted && self.role == Role::Host && self.phase == Phase::Running {
            self.begin_transfer(machine);
            return;
        }
        match (self.role, self.phase) {
            (Role::Host, Phase::Synchronizing) => self.pump_out(),
            (Role::Host, Phase::Suspended) => {
                if self.last_hold.is_none_or(|t| now.duration_since(t) >= Duration::from_millis(250)) {
                    self.send_hold();
                }
            }
            (Role::Guest, Phase::Synchronizing) => {
                let (send, epoch, count, bits) = match &mut self.inc {
                    Some(inc) if inc.ack_due || inc.last_ack.is_none_or(|t| now.duration_since(t) >= Duration::from_millis(100)) => {
                        inc.ack_due = false;
                        inc.last_ack = Some(now);
                        (true, inc.epoch, inc.chunks.len() as u16, inc.bits())
                    }
                    _ => (false, 0, 0, Vec::new()),
                };
                if send {
                    self.send(&Packet::ChunkAck { conn: self.conn, epoch, count, bits });
                }
            }
            (_, Phase::Running) if now.duration_since(self.last_send) >= Duration::from_millis(30) => self.send_inputs(),
            _ => {}
        }
    }

    fn fail(&mut self, msg: String) {
        for _ in 0..3 {
            self.send(&Packet::Bye { conn: self.conn });
        }
        self.close(DisconnectReason::Error(msg));
    }

    fn close(&mut self, reason: DisconnectReason) {
        self.phase = Phase::Closed;
        self.offline_prev = None;
        self.game = None;
        self.out = None;
        self.inc = None;
        self.events.push(Event::Disconnected { reason });
    }

    /// The peer is gone: a host waits for the next guest, a guest closes.
    fn peer_lost(&mut self, reason: DisconnectReason) {
        if self.role == Role::Host {
            self.events.push(Event::Disconnected { reason });
            self.phase = Phase::Listening;
            self.offline_prev = None;
            self.peer = None;
            self.conn = 0;
            self.game = None;
            self.out = None;
            self.interrupted = false;
        } else {
            self.close(reason);
        }
    }
}

impl Drop for Session {
    /// Says goodbye to the peer (it learns at once instead of timing out).
    fn drop(&mut self) {
        self.disconnect();
    }
}

/// Put the parts of the machine that `save_state` does not capture into a
/// known condition: no keys or mouse buttons held, no automatic typing or
/// half-finished frame (a save/load round trip clears those).
fn normalize(machine: &mut Machine) {
    machine.release_all_keys();
    machine.mouse(0, 0, 0);
    let s = machine.save_state();
    machine.load_state(&s).expect("reloading our own state");
}
