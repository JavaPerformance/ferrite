//! The timeline and its recording.

use std::sync::Arc;

use zx::{InputRegs, Machine, MachineExtras};

use crate::{codec, Config, Deck, MarkKind, Marker, Media, Origin, Pos};

/// Tuning.
#[derive(Clone, Debug)]
pub struct Settings {
    /// Memory for keyframes, inputs and markers (thinning starts above it).
    pub budget_bytes: usize,
    /// Frames between periodic keyframes (50: one a second).
    pub keyframe_frames: u64,
    /// A full (not delta) keyframe at least every this many keyframes, so
    /// that decoding one never applies more than this many deltas.
    pub full_every: usize,
    /// Thinning never spreads keyframes further apart than this (frames);
    /// past it, the oldest part of the history is dropped instead.
    pub max_spacing: u64,
    /// The most recent part of the history thinning leaves alone (frames).
    pub keep_dense: u64,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { budget_bytes: 256 << 20, keyframe_frames: 50, full_every: 64, max_spacing: 50 * 64, keep_dense: 50 * 300 }
    }
}

pub(crate) enum Data {
    Full(Vec<u8>),
    /// XOR delta against the previous keyframe's state.
    Delta(Vec<u8>),
}

impl Data {
    fn len(&self) -> usize {
        match self {
            Data::Full(d) | Data::Delta(d) => d.len(),
        }
    }
}

pub(crate) struct Keyframe {
    pub pos: Pos,
    /// Events before this index are in the keyframe; replay applies the rest.
    pub ev: usize,
    /// T-state in the frame.
    pub tstate: u32,
    /// The instruction count at the start of the frame `pos` is in.
    pub frame_start_ic: u64,
    pub seg: u32,
    pub data: Data,
    pub extras: Arc<MachineExtras>,
    pub config: Arc<Config>,
    /// Taken after a change the inputs cannot describe: never thinned.
    pub forced: bool,
    pub model: zx::Model,
}

const KEYFRAME_OVERHEAD: usize = 400;
const EVENT_OVERHEAD: usize = 48;

pub(crate) enum EvKind {
    /// Changed input register bytes: (index, value) pairs.
    Input(Box<[u8]>),
    Config(Arc<Config>),
}

pub(crate) struct Event {
    pub pos: Pos,
    pub kind: EvKind,
}

impl Event {
    fn cost(&self) -> usize {
        EVENT_OVERHEAD
            + match &self.kind {
                EvKind::Input(d) => d.len(),
                EvKind::Config(_) => 64,
            }
    }
}

/// One stretch between two loads.
#[derive(Clone, Debug)]
pub(crate) struct Segment {
    pub id: u32,
    pub start: Pos,
    pub label: String,
    /// The tape in the deck during this segment.
    pub deck: Option<Arc<Media>>,
    pub restorable: bool,
}

/// What a resume from the past dropped (kept for one undo).
pub(crate) struct Tail {
    /// Index of the first dropped keyframe, event, marker, hash, segment.
    pub at: [usize; 5],
    pub keyframes: Vec<Keyframe>,
    pub events: Vec<Event>,
    pub markers: Vec<Marker>,
    pub hashes: Vec<(u64, u64)>,
    pub segments: Vec<Segment>,
    pub end: Pos,
    /// Where the branch was made.
    pub from: Pos,
}

/// Recording follows the machine (`Live`) or the machine follows the
/// recording (`Replay`, after a seek into the past by the debugger or
/// while watching a replay file: inputs come from the recording).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Live,
    Replay,
}

pub(crate) struct DecodeCache {
    /// (keyframe index, state), newest last.
    pub entries: Vec<(usize, Arc<Vec<u8>>)>,
}

/// The session history of one machine. See the crate documentation.
pub struct History {
    pub(crate) settings: Settings,
    pub(crate) keyframes: Vec<Keyframe>,
    pub(crate) events: Vec<Event>,
    pub(crate) markers: Vec<Marker>,
    /// (frame, state hash) at every periodic keyframe ever taken (kept
    /// when keyframes are thinned; replay files carry them). A hash of 0
    /// is not computed yet: it is the hash of the keyframe at that frame
    /// (`hash_at`), worked out when needed or when the keyframe is thinned.
    pub(crate) hashes: Vec<(u64, u64)>,
    pub(crate) segments: Vec<Segment>,
    /// The last recorded position.
    pub(crate) end: Pos,
    /// Where the machine is.
    pub(crate) pos: Pos,
    pub(crate) recording: bool,
    pub(crate) mode: Mode,
    // Live tracking: the machine's counters when last seen.
    pub(crate) last_fc: u64,
    pub(crate) last_ic: u64,
    pub(crate) frame_start_ic: u64,
    /// Input registers and settings as recorded so far (Live) or as
    /// replayed so far (Replay).
    pub(crate) regs: InputRegs,
    pub(crate) config: Arc<Config>,
    /// Replay mode: the next event to apply.
    pub(crate) next_ev: usize,
    /// The last keyframe's state (the base of the next delta).
    pub(crate) last_raw: Option<Arc<Vec<u8>>>,
    pub(crate) last_periodic: u64,
    /// The segment whose tape the machine's deck holds.
    pub(crate) env_seg: Option<u32>,
    pub(crate) undo: Option<Tail>,
    pub(crate) bytes: usize,
    pub(crate) cache: DecodeCache,
    /// Rewind's decoded frames (one keyframe interval).
    pub(crate) frame_cache: Option<crate::replay::FrameCache>,
    next_seg: u32,
    pub(crate) frame_hz: f64,
    /// Hash mismatches seen while replaying forward (frame).
    pub(crate) diverged: Option<u64>,
    /// The forced keyframe the machine was last put at (replay mode
    /// restores a forced keyframe once when it gets to it).
    pub(crate) kf_done: Option<usize>,
    /// Time spent taking keyframes (the per-frame bookkeeping is not timed:
    /// timing it would cost more than it does).
    pub(crate) record_time: std::time::Duration,
}

impl Default for History {
    fn default() -> Self {
        History::new(Settings::default())
    }
}

impl History {
    pub fn new(settings: Settings) -> History {
        History {
            settings,
            keyframes: Vec::new(),
            events: Vec::new(),
            markers: Vec::new(),
            hashes: Vec::new(),
            segments: Vec::new(),
            end: Pos::default(),
            pos: Pos::default(),
            recording: false,
            mode: Mode::Live,
            last_fc: 0,
            last_ic: 0,
            frame_start_ic: 0,
            regs: InputRegs::default(),
            config: Arc::new(Config { options: zx::Options::default(), cpu_speed: 1 }),
            next_ev: 0,
            last_raw: None,
            last_periodic: 0,
            env_seg: None,
            undo: None,
            bytes: 0,
            cache: DecodeCache { entries: Vec::new() },
            frame_cache: None,
            next_seg: 0,
            frame_hz: 50.0,
            diverged: None,
            kf_done: None,
            record_time: std::time::Duration::ZERO,
        }
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    pub fn set_budget(&mut self, bytes: usize) {
        self.settings.budget_bytes = bytes.max(1 << 20);
        self.enforce_budget();
    }

    /// Recording (a segment is open and the machine is being followed).
    pub fn is_recording(&self) -> bool {
        self.recording
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// Where the machine is on the timeline.
    pub fn position(&self) -> Pos {
        self.pos
    }

    /// The earliest position that can be restored.
    pub fn start(&self) -> Pos {
        self.keyframes.first().map_or(Pos::default(), |k| k.pos)
    }

    /// The latest recorded position.
    pub fn end(&self) -> Pos {
        self.end
    }

    /// The machine is behind the end of the recording.
    pub fn in_past(&self) -> bool {
        self.recording && self.pos < self.end
    }

    /// Memory used (keyframes, inputs, markers).
    pub fn bytes(&self) -> usize {
        self.bytes
    }

    pub fn keyframe_count(&self) -> usize {
        self.keyframes.len()
    }

    pub fn event_count(&self) -> usize {
        self.events.len()
    }

    pub fn markers(&self) -> &[Marker] {
        &self.markers
    }

    /// (frame, hash) of the machine state at each periodic keyframe.
    pub fn hashes(&mut self) -> Vec<(u64, u64)> {
        (0..self.hashes.len()).filter_map(|i| self.hash_at(i).map(|h| (self.hashes[i].0, h))).collect()
    }

    /// The hash at `hashes[i]`, worked out from its keyframe if need be.
    pub(crate) fn hash_at(&mut self, i: usize) -> Option<u64> {
        let (f, h) = *self.hashes.get(i)?;
        if h != 0 {
            return Some(h);
        }
        // The periodic keyframe there (a change from outside at the same
        // place has a forced one after it).
        let p = Pos::frame(f);
        let first = self.keyframes.partition_point(|k| k.pos < p);
        let k = (first..self.keyframes.len()).take_while(|&k| self.keyframes[k].pos == p).find(|&k| !self.keyframes[k].forced)?;
        let h = codec::hash64(&self.raw_state(k).ok()?);
        self.hashes[i].1 = h;
        Some(h)
    }

    /// The recorded hash at frame `f`, if one was taken there.
    pub(crate) fn hash_at_frame(&mut self, f: u64) -> Option<u64> {
        let i = self.hashes.binary_search_by_key(&f, |h| h.0).ok()?;
        self.hash_at(i)
    }

    /// The frame a replay first disagreed with a recorded hash, if any.
    pub fn diverged(&self) -> Option<u64> {
        self.diverged
    }

    /// Time spent taking keyframes and handling loads and edits so far.
    pub fn record_time(&self) -> std::time::Duration {
        self.record_time
    }

    pub fn frame_hz(&self) -> f64 {
        self.frame_hz
    }

    /// Something was dropped by the last resume from the past.
    pub fn can_undo_drop(&self) -> bool {
        self.undo.is_some()
    }

    /// Frames from the position to `pos`, as seconds.
    pub fn seconds(&self, frames: u64) -> f64 {
        frames as f64 / self.frame_hz.max(1.0)
    }

    /// Stop following the machine (netplay, an RZX recording): the history
    /// is kept and can be browsed; recording starts again with `begin`.
    pub fn pause_recording(&mut self) {
        if self.recording {
            self.recording = false;
            self.mode = Mode::Live;
        }
    }

    /// Forget everything.
    pub fn clear(&mut self) {
        let settings = self.settings.clone();
        *self = History::new(settings);
    }

    // ------------------------------------------------------------ recording

    /// A new segment begins (a program was loaded): the machine as it is
    /// now is its first keyframe. Keeps the previous segment, drops older
    /// ones. Recording resumes if it was paused.
    pub fn begin(&mut self, m: &Machine, origin: Origin) {
        let t0 = std::time::Instant::now();
        if self.in_past() {
            self.truncate();
        }
        self.frame_hz = m.model().frame_hz();
        // Keep the previous segment only.
        if self.segments.len() >= 2 {
            let cut = self.segments[self.segments.len() - 1].start;
            self.drop_before(cut);
        }
        let start = if self.keyframes.is_empty() { Pos::default() } else { Pos::frame(self.end.frame + 1) };
        let prev_deck = self.segments.last().and_then(|s| s.deck.clone());
        let deck = match origin.deck {
            Deck::Keep => prev_deck,
            Deck::Insert(media) => Some(Arc::new(media)),
            Deck::Empty => None,
        };
        let id = self.next_seg;
        self.next_seg += 1;
        self.segments.push(Segment { id, start, label: origin.label.clone(), deck, restorable: origin.restorable });
        self.env_seg = Some(id);
        self.recording = true;
        self.mode = Mode::Live;
        self.pos = start;
        self.end = start;
        self.anchor(m);
        self.markers.push(Marker { pos: start, kind: MarkKind::Load, label: origin.label });
        self.bytes += 64;
        self.take_keyframe(m, true);
        self.record_time += t0.elapsed();
    }

    /// The hardware changed in a way a state does not hold (a peripheral
    /// attached, a disk inserted, a ROM swapped): what came before can no
    /// longer be restored, and a new segment begins.
    pub fn hardware_changed(&mut self, m: &Machine, label: impl Into<String>) {
        for s in &mut self.segments {
            s.restorable = false;
        }
        self.begin(m, Origin { label: label.into(), deck: Deck::Keep, restorable: true });
    }

    /// The next segment gets an id above `n` (after building a history by hand).
    pub(crate) fn bump_segment_ids(&mut self, n: u32) {
        self.next_seg = self.next_seg.max(n);
    }

    /// Take the machine's counters, inputs and settings as the baseline.
    pub(crate) fn anchor(&mut self, m: &Machine) {
        self.last_fc = m.frame_count();
        self.last_ic = m.instruction_count();
        self.frame_start_ic = self.last_ic.saturating_sub(self.pos.sub);
        self.regs = m.input_regs();
        self.config = Arc::new(Config::of(m));
    }

    /// Follow the machine's counters. Returns false if it moved in a way
    /// the history did not see (then a keyframe makes it a new start).
    fn sync(&mut self, m: &Machine) -> bool {
        let fc = m.frame_count();
        let ic = m.instruction_count();
        let ok = if fc == self.last_fc {
            if ic >= self.last_ic {
                self.pos.sub = ic - self.frame_start_ic;
                true
            } else {
                false
            }
        } else if fc == self.last_fc + 1 && ic >= self.last_ic {
            self.pos = Pos::frame(self.pos.frame + 1);
            self.frame_start_ic = ic;
            true
        } else {
            false
        };
        self.last_fc = fc;
        self.last_ic = ic;
        ok
    }

    /// Call before running the machine for one instruction (a debugger
    /// step): notes changed inputs and settings, or in replay mode puts the
    /// recorded ones in (and the recorded state after a change from outside).
    pub fn before_run(&mut self, m: &mut Machine) {
        if !self.recording {
            return;
        }
        if !self.sync(m) {
            self.discontinuity(m);
        }
        if self.mode == Mode::Replay {
            if self.pos >= self.end {
                self.mode = Mode::Live;
            } else {
                if let Err(e) = self.replay_here(m) {
                    self.replay_failed(m, e);
                }
                return;
            }
        }
        if self.pos < self.end {
            self.truncate();
        }
        self.capture_inputs(m);
    }

    /// Call before running the machine to the end of the frame. In replay
    /// mode this first steps to each recorded change inside the frame (so
    /// a breakpoint between here and such a change is not seen).
    pub fn before_frame(&mut self, m: &mut Machine) {
        self.before_run(m);
        if !self.recording || self.mode != Mode::Replay {
            return;
        }
        let t0 = std::time::Instant::now();
        let mut guard = 0;
        while let Some(sub) = self.next_boundary_in_frame() {
            let mut cur = crate::replay::Cursor { pos: self.pos, ev: self.next_ev, regs: self.regs, frame_start_ic: self.frame_start_ic };
            let r = self.step_to(m, &mut cur, sub);
            self.adopt(m, cur);
            if let Err(e) = r.and_then(|_| self.replay_here(m)) {
                self.replay_failed(m, e);
                break;
            }
            guard += 1;
            if guard > 10_000 || self.mode != Mode::Replay {
                break;
            }
        }
        self.record_time += t0.elapsed();
    }

    /// Replay mode: the next event or keyframe inside the current frame.
    fn next_boundary_in_frame(&self) -> Option<u64> {
        let p = self.pos;
        let ev = self.events.get(self.next_ev).filter(|e| e.pos.frame == p.frame && e.pos.sub > p.sub).map(|e| e.pos.sub);
        let k = self.keyframes.partition_point(|k| k.pos <= p);
        let kf = self.keyframes.get(k).filter(|k| k.forced && k.pos.frame == p.frame && k.pos.sub > p.sub).map(|k| k.pos.sub);
        match (ev, kf) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    /// Replay mode at the position: the recorded state after a change from
    /// outside, then the recorded inputs.
    fn replay_here(&mut self, m: &mut Machine) -> Result<(), String> {
        let k = self.keyframes.partition_point(|k| k.pos <= self.pos);
        if let Some(i) = k.checked_sub(1)
            && self.keyframes[i].forced
            && self.keyframes[i].pos == self.pos
            && self.kf_done != Some(i)
        {
            let cur = self.restore(m, i)?;
            self.adopt(m, cur);
        }
        self.replay_inputs(m);
        Ok(())
    }

    /// The recording could not be followed (a tape that cannot be loaded
    /// again): carry on live from here.
    fn replay_failed(&mut self, m: &Machine, e: String) {
        self.markers.push(Marker { pos: self.pos, kind: MarkKind::Diverged, label: e });
        self.diverged.get_or_insert(self.pos.frame);
        self.take_over(m);
    }

    /// Record input and setting changes now (Live mode).
    fn capture_inputs(&mut self, m: &Machine) {
        let r = m.input_regs();
        if r != self.regs {
            let mut diff = Vec::with_capacity(8);
            for (i, (a, b)) in r.0.iter().zip(self.regs.0.iter()).enumerate() {
                if a != b {
                    diff.push(i as u8);
                    diff.push(*a);
                }
            }
            self.regs = r;
            self.push_event(Event { pos: self.pos, kind: EvKind::Input(diff.into_boxed_slice()) });
        }
        if m.options() != &self.config.options || m.cpu_speed() != self.config.cpu_speed {
            self.config = Arc::new(Config::of(m));
            self.push_event(Event { pos: self.pos, kind: EvKind::Config(self.config.clone()) });
        }
    }

    fn push_event(&mut self, e: Event) {
        self.bytes += e.cost();
        self.events.push(e);
    }

    /// Replay mode: apply the recorded events up to the position and put
    /// the recorded inputs in (whatever the front end set).
    pub(crate) fn replay_inputs(&mut self, m: &mut Machine) {
        while let Some(e) = self.events.get(self.next_ev) {
            if e.pos > self.pos {
                break;
            }
            match &e.kind {
                EvKind::Input(d) => apply_diff(&mut self.regs, d),
                EvKind::Config(c) => {
                    c.apply(m);
                    self.config = c.clone();
                }
            }
            self.next_ev += 1;
        }
        if m.input_regs() != self.regs {
            m.set_input_regs(&self.regs);
        }
    }

    /// Call after running the machine: follows the position, takes a
    /// keyframe when one is due.
    pub fn after_run(&mut self, m: &Machine) {
        if !self.recording {
            return;
        }
        if !self.sync(m) {
            self.discontinuity(m);
        }
        match self.mode {
            Mode::Live => {
                self.end = self.pos;
                if self.pos.sub == 0 && self.pos.frame >= self.last_periodic + self.settings.keyframe_frames {
                    let t0 = std::time::Instant::now();
                    self.take_keyframe(m, false);
                    self.record_time += t0.elapsed();
                }
            }
            Mode::Replay => {
                if self.pos >= self.end {
                    self.mode = Mode::Live;
                    self.end = self.pos;
                } else if self.pos.sub == 0 {
                    self.check_hash(m);
                }
            }
        }
    }

    /// Replay mode at a frame start: compare with a recorded hash.
    fn check_hash(&mut self, m: &Machine) {
        if self.diverged.is_some() {
            return;
        }
        let f = self.pos.frame;
        if let Some(want) = self.hash_at_frame(f) {
            let h = codec::hash64(&m.save_state());
            if h != want {
                self.diverged = Some(f);
                self.markers.push(Marker { pos: self.pos, kind: MarkKind::Diverged, label: "replay differs here".into() });
            }
        }
    }

    /// The machine was changed from outside (reset, poke, state load...):
    /// a keyframe of the new state, and a marker. In the past this first
    /// drops the future (the change makes a new branch).
    pub fn note(&mut self, m: &Machine, kind: MarkKind, label: impl Into<String>) {
        if !self.recording {
            return;
        }
        let t0 = std::time::Instant::now();
        if self.pos < self.end {
            self.truncate();
        }
        self.mode = Mode::Live;
        // The counters may have jumped (a reset zeroes the frame count, a
        // state load restores both): the position stays, the anchor moves.
        if kind == MarkKind::Model {
            self.frame_hz = m.model().frame_hz();
        }
        self.anchor(m);
        self.markers.push(Marker { pos: self.pos, kind, label: label.into() });
        self.take_keyframe(m, true);
        self.record_time += t0.elapsed();
    }

    /// A marker at the position (no keyframe): a breakpoint hit, a death.
    pub fn mark(&mut self, kind: MarkKind, label: impl Into<String>) {
        if !self.recording {
            return;
        }
        let pos = self.pos;
        let label = label.into();
        // One marker per kind and place.
        if self.markers.iter().rev().take(8).any(|mk| mk.pos == pos && mk.kind == kind) {
            return;
        }
        self.markers.push(Marker { pos, kind, label });
        self.bytes += 64;
    }

    fn discontinuity(&mut self, m: &Machine) {
        // Keep positions increasing: the unseen change takes a frame.
        if self.pos < self.end {
            self.truncate();
        }
        self.mode = Mode::Live;
        self.pos = Pos::frame(self.pos.frame.max(self.end.frame) + 1);
        self.end = self.pos;
        self.anchor(m);
        self.markers.push(Marker { pos: self.pos, kind: MarkKind::Gap, label: "changed outside the history".into() });
        self.take_keyframe(m, true);
    }

    /// Store a keyframe of the machine at the position.
    pub(crate) fn take_keyframe(&mut self, m: &Machine, forced: bool) {
        let raw = Arc::new(m.save_state());
        if raw.is_empty() {
            return;
        }
        let since_full = self.keyframes.iter().rev().take_while(|k| matches!(k.data, Data::Delta(_))).count();
        let data = match &self.last_raw {
            Some(base) if base.len() == raw.len() && since_full + 1 < self.settings.full_every => {
                let d = codec::lz_compress(&codec::xor_delta(base, &raw));
                if d.len() * 2 < raw.len() / 4 { Data::Delta(d) } else { Data::Full(codec::lz_compress(&raw)) }
            }
            _ => Data::Full(codec::lz_compress(&raw)),
        };
        let seg = self.segments.last().map_or(0, |s| s.id);
        let k = Keyframe {
            pos: self.pos,
            ev: self.events.len(),
            tstate: m.frame_tstate(),
            frame_start_ic: self.frame_start_ic,
            seg,
            data,
            extras: Arc::new(m.save_extras()),
            config: self.config.clone(),
            forced,
            model: m.model(),
        };
        self.bytes += k.data.len() + KEYFRAME_OVERHEAD;
        if !forced {
            self.last_periodic = self.pos.frame;
            // Hashed when needed (`hash_at`): most never are.
            self.hashes.push((self.pos.frame, 0));
            self.bytes += 16;
        } else {
            self.last_periodic = self.last_periodic.max(self.pos.frame);
        }
        let idx = self.keyframes.len();
        self.keyframes.push(k);
        self.cache_put(idx, raw.clone());
        self.last_raw = Some(raw);
        self.enforce_budget();
    }

    // ------------------------------------------------------------ branching

    /// Drop everything after the position (the machine runs on from here);
    /// it is kept for one `undo_drop`.
    pub(crate) fn truncate(&mut self) {
        let p = self.pos;
        let kf = self.keyframes.partition_point(|k| k.pos <= p);
        let ev = self.events.partition_point(|e| e.pos <= p);
        let mk = self.markers.partition_point(|mk| mk.pos <= p);
        let hs = self.hashes.partition_point(|h| h.0 <= p.frame);
        let sg = self.segments.partition_point(|s| s.start <= p);
        let tail = Tail {
            at: [kf, ev, mk, hs, sg],
            keyframes: self.keyframes.split_off(kf),
            events: self.events.split_off(ev),
            markers: self.markers.split_off(mk),
            hashes: self.hashes.split_off(hs),
            segments: self.segments.split_off(sg),
            end: self.end,
            from: p,
        };
        let freed: usize = tail.keyframes.iter().map(|k| k.data.len() + KEYFRAME_OVERHEAD).sum::<usize>()
            + tail.events.iter().map(Event::cost).sum::<usize>()
            + tail.markers.len() * 64
            + tail.hashes.len() * 16;
        self.bytes = self.bytes.saturating_sub(freed);
        let had = !(tail.keyframes.is_empty() && tail.events.is_empty() && tail.markers.is_empty());
        self.undo = had.then_some(tail);
        self.end = p;
        self.cache.entries.retain(|(i, _)| *i < kf);
        self.frame_cache = None;
        self.kf_done = None;
        self.mode = Mode::Live;
        self.last_periodic = self.keyframes.last().map_or(0, |k| k.pos.frame);
        // The delta base is the last keyframe left.
        self.last_raw = if kf > 0 { self.raw_state(kf - 1).ok() } else { None };
        if let Some(s) = self.segments.last() {
            self.env_seg = self.env_seg.or(Some(s.id));
        }
    }

    /// Put back what the last resume from the past dropped, and keep what
    /// was recorded since in its place (so this undoes itself). Returns the
    /// end of the restored history; seek there to go back to it.
    pub fn undo_drop(&mut self) -> Option<Pos> {
        let tail = self.undo.take()?;
        let [kf, ev, mk, hs, sg] = tail.at;
        if kf > self.keyframes.len() || ev > self.events.len() || mk > self.markers.len() {
            return None;
        }
        // The branch point is the same, so both tails rest on the same keyframes.
        let mine = Tail {
            at: tail.at,
            keyframes: self.keyframes.split_off(kf),
            events: self.events.split_off(ev),
            markers: self.markers.split_off(mk),
            hashes: self.hashes.split_off(hs.min(self.hashes.len())),
            segments: self.segments.split_off(sg.min(self.segments.len())),
            end: self.end,
            from: tail.from,
        };
        let cost = |t: &Tail| {
            t.keyframes.iter().map(|k| k.data.len() + KEYFRAME_OVERHEAD).sum::<usize>()
                + t.events.iter().map(Event::cost).sum::<usize>()
                + t.markers.len() * 64
                + t.hashes.len() * 16
        };
        self.bytes = self.bytes.saturating_sub(cost(&mine)) + cost(&tail);
        self.keyframes.extend(tail.keyframes);
        self.events.extend(tail.events);
        self.markers.extend(tail.markers);
        self.hashes.extend(tail.hashes);
        self.segments.extend(tail.segments);
        self.end = tail.end;
        let had = !(mine.keyframes.is_empty() && mine.events.is_empty());
        self.undo = had.then_some(mine);
        self.cache.entries.retain(|(i, _)| *i < kf);
        self.frame_cache = None;
        self.kf_done = None;
        self.last_raw = self.keyframes.len().checked_sub(1).and_then(|i| self.raw_state(i).ok());
        self.last_periodic = self.keyframes.last().map_or(0, |k| k.pos.frame);
        // The machine is now somewhere off the restored branch: the caller
        // seeks (the position is kept until then).
        self.mode = Mode::Replay;
        Some(self.end)
    }

    /// The range the undo slot would put back (from, to).
    pub fn dropped_range(&self) -> Option<(Pos, Pos)> {
        self.undo.as_ref().map(|t| (t.from, t.end))
    }

    // ------------------------------------------------------------ memory

    fn enforce_budget(&mut self) {
        if self.bytes <= self.settings.budget_bytes {
            return;
        }
        // Thinning re-encodes keyframes: the undo slot's base may go.
        self.undo = None;
        let mut spacing = self.settings.keyframe_frames * 2;
        while self.bytes > self.settings.budget_bytes {
            if spacing <= self.settings.max_spacing && self.thin(spacing) {
                continue;
            }
            if spacing < self.settings.max_spacing {
                spacing *= 2;
                continue;
            }
            // Thinned as far as allowed: drop the oldest part.
            if !self.drop_oldest() {
                break;
            }
        }
    }

    /// Remove periodic keyframes older than the dense part where the gap
    /// between their neighbours stays within `spacing`. True if any went.
    fn thin(&mut self, spacing: u64) -> bool {
        let dense_from = self.end.frame.saturating_sub(self.settings.keep_dense);
        let mut removed = false;
        let mut i = 1;
        while i + 1 < self.keyframes.len() && self.bytes > self.settings.budget_bytes {
            let (prev, cur, next) = (&self.keyframes[i - 1], &self.keyframes[i], &self.keyframes[i + 1]);
            if cur.pos.frame >= dense_from {
                break;
            }
            let same_seg = prev.seg == cur.seg && cur.seg == next.seg;
            if !cur.forced && same_seg && next.pos.frame - prev.pos.frame <= spacing {
                if self.remove_keyframe(i).is_ok() {
                    removed = true;
                    // Skip the next one: every other keyframe goes per pass.
                    i += 1;
                    continue;
                }
            }
            i += 1;
        }
        removed
    }

    /// Remove keyframe `i`, re-encoding the next one if it was a delta on it.
    fn remove_keyframe(&mut self, i: usize) -> Result<(), String> {
        // Its hash outlives it.
        let f = self.keyframes[i].pos;
        if f.sub == 0
            && let Ok(h) = self.hashes.binary_search_by_key(&f.frame, |h| h.0)
        {
            self.hash_at(h);
        }
        let next_is_delta = matches!(self.keyframes.get(i + 1).map(|k| &k.data), Some(Data::Delta(_)));
        if next_is_delta {
            let next_raw = self.raw_state(i + 1)?;
            let prev_raw = if i > 0 { Some(self.raw_state(i - 1)?) } else { None };
            let data = match prev_raw {
                Some(p) if p.len() == next_raw.len() => Data::Delta(codec::lz_compress(&codec::xor_delta(&p, &next_raw))),
                _ => Data::Full(codec::lz_compress(&next_raw)),
            };
            let old = std::mem::replace(&mut self.keyframes[i + 1].data, data);
            self.bytes = self.bytes + self.keyframes[i + 1].data.len() - old.len();
        }
        let k = self.keyframes.remove(i);
        self.bytes = self.bytes.saturating_sub(k.data.len() + KEYFRAME_OVERHEAD);
        self.cache.entries.clear();
        self.frame_cache = None;
        self.kf_done = None;
        Ok(())
    }

    /// Drop the oldest stretch (up to the next segment, or the oldest half
    /// of a lone segment). False if nothing can go.
    fn drop_oldest(&mut self) -> bool {
        if self.keyframes.len() < 2 {
            return false;
        }
        let cut = if self.segments.len() >= 2 {
            self.segments[1].start
        } else {
            // The keyframe in the middle of the history becomes its start.
            self.keyframes[self.keyframes.len() / 2].pos
        };
        if cut <= self.start() {
            return false;
        }
        self.drop_before(cut);
        true
    }

    /// Forget everything before `cut` (a keyframe position).
    fn drop_before(&mut self, cut: Pos) {
        let kf = self.keyframes.partition_point(|k| k.pos < cut);
        if kf == 0 {
            return;
        }
        // The first keyframe kept must be a full state.
        if matches!(self.keyframes.get(kf).map(|k| &k.data), Some(Data::Delta(_)))
            && let Ok(raw) = self.raw_state(kf)
        {
            let old = std::mem::replace(&mut self.keyframes[kf].data, Data::Full(codec::lz_compress(&raw)));
            self.bytes = self.bytes + self.keyframes[kf].data.len() - old.len();
        }
        let first_ev = self.keyframes.get(kf).map_or(self.events.len(), |k| k.ev);
        let gone: Vec<Keyframe> = self.keyframes.drain(..kf).collect();
        self.bytes = self.bytes.saturating_sub(gone.iter().map(|k| k.data.len() + KEYFRAME_OVERHEAD).sum());
        let evs: Vec<Event> = self.events.drain(..first_ev).collect();
        self.bytes = self.bytes.saturating_sub(evs.iter().map(Event::cost).sum());
        for k in &mut self.keyframes {
            k.ev -= first_ev;
        }
        self.next_ev = self.next_ev.saturating_sub(first_ev);
        let mk = self.markers.partition_point(|m| m.pos < cut);
        self.markers.drain(..mk);
        self.bytes = self.bytes.saturating_sub(mk * 64);
        let hs = self.hashes.partition_point(|h| h.0 < cut.frame);
        self.hashes.drain(..hs);
        self.bytes = self.bytes.saturating_sub(hs * 16);
        let sg = self.segments.partition_point(|s| s.start < cut);
        // The segment the cut falls in stays (it starts at the cut now).
        let keep_from = sg.saturating_sub(1);
        self.segments.drain(..keep_from);
        if let Some(s) = self.segments.first_mut()
            && s.start < cut
        {
            s.start = cut;
        }
        self.cache.entries.clear();
        self.frame_cache = None;
        self.kf_done = None;
        self.undo = None;
    }

    // ------------------------------------------------------------ decoding

    fn cache_put(&mut self, idx: usize, raw: Arc<Vec<u8>>) {
        self.cache.entries.retain(|(i, _)| *i != idx);
        self.cache.entries.push((idx, raw));
        if self.cache.entries.len() > 12 {
            self.cache.entries.remove(0);
        }
    }

    /// The state of keyframe `k`.
    pub(crate) fn raw_state(&mut self, k: usize) -> Result<Arc<Vec<u8>>, String> {
        if let Some((_, r)) = self.cache.entries.iter().find(|(i, _)| *i == k) {
            return Ok(r.clone());
        }
        // Back to a full keyframe, or a decoded one.
        let mut j = k;
        let mut base: Option<Arc<Vec<u8>>> = None;
        loop {
            if let Some((_, r)) = self.cache.entries.iter().find(|(i, _)| *i == j) {
                base = Some(r.clone());
                break;
            }
            match &self.keyframes.get(j).ok_or("no such keyframe")?.data {
                Data::Full(_) => break,
                Data::Delta(_) if j > 0 => j -= 1,
                Data::Delta(_) => return Err("the history's first keyframe is not a full state".into()),
            }
        }
        let mut cur = match base {
            Some(b) => b,
            None => match &self.keyframes[j].data {
                Data::Full(z) => {
                    let r = Arc::new(codec::lz_decompress(z)?);
                    self.cache_put(j, r.clone());
                    r
                }
                Data::Delta(_) => unreachable!(),
            },
        };
        for i in j + 1..=k {
            let next = match &self.keyframes[i].data {
                Data::Full(z) => codec::lz_decompress(z)?,
                Data::Delta(z) => {
                    let d = codec::lz_decompress(z)?;
                    let mut s = (*cur).clone();
                    codec::apply_xor_delta(&mut s, &d)?;
                    s
                }
            };
            cur = Arc::new(next);
            self.cache_put(i, cur.clone());
        }
        Ok(cur)
    }
}

pub(crate) fn apply_diff(regs: &mut InputRegs, d: &[u8]) {
    for p in d.chunks_exact(2) {
        if let Some(b) = regs.0.get_mut(p[0] as usize) {
            *b = p[1];
        }
    }
}
