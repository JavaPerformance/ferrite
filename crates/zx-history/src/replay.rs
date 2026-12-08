//! Restoring keyframes and replaying the recorded inputs: seek, rewind,
//! reverse steps and backward scans.

use std::sync::Arc;

use zx::{InputRegs, Machine, MachineExtras, StopReason};

use crate::history::{apply_diff, EvKind, Mode};
use crate::{Config, History, Pos};

/// Where a replay is.
#[derive(Clone)]
pub(crate) struct Cursor {
    pub pos: Pos,
    pub ev: usize,
    pub regs: InputRegs,
    pub frame_start_ic: u64,
}

/// Rewind's frames: the states at each frame start of one keyframe
/// interval, so holding Rewind shows them one by one without replaying
/// the interval again for every frame.
pub(crate) struct FrameCache {
    pub kf: usize,
    pub frames: Vec<(Cursor, Arc<Vec<u8>>, Arc<MachineExtras>, Arc<Config>)>,
}

/// Give up a scan step after this many instructions without progress.
const STEP_GUARD: u64 = 50_000_000;

impl History {
    /// The latest keyframe at or before `target`.
    pub(crate) fn keyframe_at(&self, target: Pos) -> Option<usize> {
        self.keyframes.partition_point(|k| k.pos <= target).checked_sub(1)
    }

    /// Put the deck of segment `seg` into the machine, if another's is there.
    fn ensure_env(&mut self, m: &mut Machine, seg: u32) -> Result<(), String> {
        if self.env_seg == Some(seg) {
            return Ok(());
        }
        let s = self.segments.iter().find(|s| s.id == seg).ok_or("that part of the history is gone")?.clone();
        if !s.restorable {
            return Err(format!("Can't go back into \"{}\": the hardware changed since", s.label));
        }
        match &s.deck {
            Some(media) => {
                m.load_file(&media.name, &media.data).map_err(|e| format!("{}: {e}", media.name))?;
            }
            None => m.tape_eject(),
        }
        self.env_seg = Some(seg);
        Ok(())
    }

    /// Load keyframe `k` into the machine.
    pub(crate) fn restore(&mut self, m: &mut Machine, k: usize) -> Result<Cursor, String> {
        let seg = self.keyframes.get(k).ok_or("no such keyframe")?.seg;
        // An RZX being played back: the file must be playing (it stops at
        // its end), or must not be.
        let rzx_playing = m.rzx_status().is_some_and(|s| s.playing);
        if self.keyframes[k].extras.in_rzx_playback() && !rzx_playing {
            self.env_seg = None;
        }
        // A tape ejected since: the segment's tape goes back in.
        if self.keyframes[k].extras.has_tape() && m.tape_summary().is_none() {
            self.env_seg = None;
        }
        self.ensure_env(m, seg)?;
        if !self.keyframes[k].extras.in_rzx_playback() && m.rzx_status().is_some_and(|s| s.playing) {
            m.rzx_stop();
        }
        let raw = self.raw_state(k)?;
        let kf = &self.keyframes[k];
        kf.config.apply(m);
        m.load_state(&raw)?;
        kf.config.apply(m);
        m.load_extras(&kf.extras)?;
        m.cancel_step();
        self.kf_done = Some(k);
        let kf = &self.keyframes[k];
        Ok(Cursor { pos: kf.pos, ev: kf.ev, regs: kf.extras.inputs(), frame_start_ic: kf.frame_start_ic })
    }

    /// Apply the events at or before the cursor's position.
    pub(crate) fn apply_events(&self, m: &mut Machine, cur: &mut Cursor) {
        let mut inputs = false;
        while let Some(e) = self.events.get(cur.ev) {
            if e.pos > cur.pos {
                break;
            }
            match &e.kind {
                EvKind::Input(d) => {
                    apply_diff(&mut cur.regs, d);
                    inputs = true;
                }
                EvKind::Config(c) => c.apply(m),
            }
            cur.ev += 1;
        }
        if inputs {
            m.set_input_regs(&cur.regs);
        }
    }

    /// The position of the next event in the cursor's frame.
    fn next_event_in_frame(&self, cur: &Cursor) -> Option<u64> {
        self.events.get(cur.ev).filter(|e| e.pos.frame == cur.pos.frame).map(|e| e.pos.sub)
    }

    /// Step instructions until the cursor reaches `sub` in its frame (or
    /// the frame ends). Breakpoints do not stop it.
    pub(crate) fn step_to(&self, m: &mut Machine, cur: &mut Cursor, sub: u64) -> Result<(), String> {
        let mut guard = 0u64;
        while cur.pos.sub < sub {
            let fc = m.frame_count();
            m.step_instruction();
            if m.frame_count() != fc {
                cur.pos = Pos::frame(cur.pos.frame + 1);
                cur.frame_start_ic = m.instruction_count();
                return Ok(());
            }
            cur.pos.sub = m.instruction_count() - cur.frame_start_ic;
            guard += 1;
            if guard > STEP_GUARD {
                return Err("the machine does not advance".into());
            }
        }
        Ok(())
    }

    /// Run the rest of the cursor's frame, applying events where they
    /// were recorded. Breakpoint and watchpoint stops are passed to
    /// `on_stop` and stepped over.
    pub(crate) fn run_frame_on(
        &self,
        m: &mut Machine,
        cur: &mut Cursor,
        on_stop: &mut dyn FnMut(Pos, Option<StopReason>),
    ) -> Result<(), String> {
        let frame = cur.pos.frame;
        let mut last_stop: Option<u64> = None;
        loop {
            self.apply_events(m, cur);
            if let Some(sub) = self.next_event_in_frame(cur) {
                self.step_to(m, cur, sub)?;
                if cur.pos.frame != frame {
                    return Ok(());
                }
                continue;
            }
            let fc = m.frame_count();
            let st = m.run_frame();
            let ic = m.instruction_count();
            if m.frame_count() != fc {
                cur.pos = Pos::frame(frame + 1);
                cur.frame_start_ic = ic;
                return Ok(());
            }
            cur.pos.sub = ic - cur.frame_start_ic;
            if !st.breakpoint {
                return Err("a frame stopped early for no reason".into());
            }
            on_stop(cur.pos, m.stop_reason());
            if last_stop == Some(ic) {
                // Stopped twice in the same place: step it by hand.
                self.step_to(m, cur, cur.pos.sub + 1)?;
                if cur.pos.frame != frame {
                    return Ok(());
                }
            }
            last_stop = Some(ic);
        }
    }

    /// Replay from the cursor to `target` (drawing only the last frame).
    pub(crate) fn run_to(
        &self,
        m: &mut Machine,
        cur: &mut Cursor,
        target: Pos,
        on_stop: &mut dyn FnMut(Pos, Option<StopReason>),
    ) -> Result<(), String> {
        let mut audio = Vec::new();
        while cur.pos.frame < target.frame {
            let last = cur.pos.frame + 1 == target.frame && target.sub == 0;
            m.set_frame_skip(!last);
            self.run_frame_on(m, cur, on_stop)?;
            if cur.pos.frame % 25 == 0 {
                audio.clear();
                m.take_audio(&mut audio);
            }
        }
        m.set_frame_skip(false);
        loop {
            self.apply_events(m, cur);
            if cur.pos.sub >= target.sub || cur.pos.frame != target.frame {
                break;
            }
            let goal = self.next_event_in_frame(cur).map_or(target.sub, |s| s.min(target.sub));
            self.step_to(m, cur, goal)?;
        }
        audio.clear();
        m.take_audio(&mut audio);
        Ok(())
    }

    /// Take the replay's cursor as the machine's place on the timeline.
    pub(crate) fn adopt(&mut self, m: &Machine, cur: Cursor) {
        self.pos = cur.pos;
        self.next_ev = cur.ev;
        self.regs = cur.regs;
        self.frame_start_ic = cur.frame_start_ic;
        self.last_fc = m.frame_count();
        self.last_ic = m.instruction_count();
        self.config = Arc::new(Config::of(m));
        self.mode = if self.pos < self.end { Mode::Replay } else { Mode::Live };
    }

    /// The machine is where the history thinks it is (no one ran it behind
    /// the history's back).
    fn on_track(&self, m: &Machine) -> bool {
        self.recording && m.frame_count() == self.last_fc && m.instruction_count() == self.last_ic
    }

    /// A cursor for the machine as it is (on track).
    fn cursor_here(&self) -> Cursor {
        let ev = match self.mode {
            Mode::Replay => self.next_ev,
            Mode::Live => self.events.len(),
        };
        Cursor { pos: self.pos, ev, regs: self.regs, frame_start_ic: self.frame_start_ic }
    }

    /// Put the machine at `target` (clamped to the recorded range): the
    /// nearest keyframe at or before it, then the recorded inputs. The
    /// machine then follows the recording (replay mode) until
    /// [`History::take_over`] or the end of the recording.
    pub fn seek(&mut self, m: &mut Machine, target: Pos) -> Result<Pos, String> {
        if self.keyframes.is_empty() {
            return Err("Nothing recorded yet".into());
        }
        let target = target.clamp(self.start(), self.end);
        let k = self.keyframe_at(target).ok_or("Nothing recorded at that point")?;
        // Forward within the same interval: carry on from here.
        let mut cur = if self.on_track(m) && self.pos <= target && self.keyframe_at(self.pos) == Some(k) {
            if self.mode == Mode::Live && self.pos < self.end {
                self.cursor_from_keyframe(m, k)?
            } else {
                self.cursor_here()
            }
        } else {
            self.restore(m, k)?
        };
        self.run_to(m, &mut cur, target, &mut |_, _| {})?;
        self.adopt(m, cur);
        Ok(self.pos)
    }

    /// Where the keyframes are.
    pub fn keyframe_positions(&self) -> Vec<Pos> {
        self.keyframes.iter().map(|k| k.pos).collect()
    }

    /// Put the machine at keyframe `i` (restored from it, not replayed to).
    pub fn seek_keyframe(&mut self, m: &mut Machine, i: usize) -> Result<Pos, String> {
        let cur = self.restore(m, i)?;
        self.adopt(m, cur);
        Ok(self.pos)
    }

    fn cursor_from_keyframe(&mut self, m: &mut Machine, k: usize) -> Result<Cursor, String> {
        self.restore(m, k)
    }

    /// Drop the recording after the position and record from here (the
    /// player takes over a replay or resumes from the past). The dropped
    /// part can be put back with [`History::undo_drop`].
    pub fn take_over(&mut self, m: &Machine) {
        if !self.recording {
            return;
        }
        if self.pos < self.end {
            self.truncate();
        }
        self.mode = Mode::Live;
        self.last_fc = m.frame_count();
        self.last_ic = m.instruction_count();
        self.regs = m.input_regs();
        self.config = Arc::new(Config::of(m));
    }

    /// One step of holding Rewind: show the frame `frames` before the one
    /// on screen (run it, drawn, with its recorded inputs; the machine is
    /// then at the end of that frame). Returns false (and does nothing) at
    /// the start of the history.
    pub fn rewind(&mut self, m: &mut Machine, frames: u64) -> Result<bool, String> {
        if self.keyframes.is_empty() {
            return Ok(false);
        }
        let start = self.start().frame;
        // The frame on screen is the last one run.
        let shown = if self.pos.sub == 0 { self.pos.frame.checked_sub(1) } else { Some(self.pos.frame) };
        let Some(shown) = shown.filter(|&f| f > start) else { return Ok(false) };
        let show = shown.saturating_sub(frames.max(1)).max(start);
        let target = Pos::frame(show);
        // A keyframe inside the frame (a change from outside mid-frame):
        // replay through it.
        let inside = self.keyframes.iter().any(|k| k.pos > target && k.pos < Pos::frame(show + 1));
        if inside {
            self.seek(m, Pos::frame(show + 1))?;
            return Ok(true);
        }
        let k = self.keyframe_at(target).ok_or("nothing recorded")?;
        let cached = self.frame_cache.as_ref().is_some_and(|c| c.kf == k && c.frames.iter().any(|f| f.0.pos == target));
        if !cached {
            self.build_frame_cache(m, k)?;
        }
        let entry = self
            .frame_cache
            .as_ref()
            .and_then(|c| c.frames.iter().find(|f| f.0.pos == target).cloned())
            .ok_or("rewind: frame missing")?;
        let (mut cur, raw, extras, config) = entry;
        config.apply(m);
        m.load_state(&raw)?;
        config.apply(m);
        m.load_extras(&extras)?;
        m.cancel_step();
        m.set_frame_skip(false);
        self.run_frame_on(m, &mut cur, &mut |_, _| {})?;
        self.adopt(m, cur);
        Ok(true)
    }

    /// Replay keyframe `k`'s interval, keeping the state at each frame start.
    fn build_frame_cache(&mut self, m: &mut Machine, k: usize) -> Result<(), String> {
        let mut cur = self.restore(m, k)?;
        let next = self.keyframes.get(k + 1).map_or(self.end, |n| n.pos);
        let mut frames = Vec::new();
        m.set_frame_skip(true);
        let mut audio = Vec::new();
        loop {
            if cur.pos.sub == 0 && cur.pos <= next {
                frames.push((cur.clone(), Arc::new(m.save_state()), Arc::new(m.save_extras()), Arc::new(Config::of(m))));
            }
            if cur.pos >= next || cur.pos >= self.end {
                break;
            }
            self.run_frame_on(m, &mut cur, &mut |_, _| {})?;
            audio.clear();
            m.take_audio(&mut audio);
        }
        m.set_frame_skip(false);
        self.frame_cache = Some(FrameCache { kf: k, frames });
        Ok(())
    }

    /// Back one instruction.
    pub fn step_back(&mut self, m: &mut Machine) -> Result<Pos, String> {
        let from = self.pos;
        if from <= self.start() {
            return Err("At the start of the history".into());
        }
        if from.sub > 0 {
            return self.seek(m, Pos::new(from.frame, from.sub - 1));
        }
        let n = self.frame_length(m, from.frame - 1)?;
        self.seek(m, Pos::new(from.frame - 1, n.saturating_sub(1)))
    }

    /// Instructions in frame `f` (replays it).
    pub fn frame_length(&mut self, m: &mut Machine, f: u64) -> Result<u64, String> {
        self.seek(m, Pos::frame(f))?;
        let mut cur = self.cursor_here();
        let ic0 = cur.frame_start_ic;
        self.run_frame_on(m, &mut cur, &mut |_, _| {})?;
        let n = cur.frame_start_ic - ic0;
        self.adopt(m, cur);
        Ok(n)
    }

    /// Back to the start of the frame (or of the previous frame when at
    /// a frame start).
    pub fn back_frame(&mut self, m: &mut Machine) -> Result<Pos, String> {
        let p = self.pos;
        let target = if p.sub > 0 { Pos::frame(p.frame) } else { Pos::frame(p.frame.saturating_sub(1)) };
        if target < self.start() || target == p {
            return Err("At the start of the history".into());
        }
        self.seek(m, target)
    }

    /// Back one instruction, stepping over calls and interrupts: when the
    /// instruction before was a return to this level, back to the CALL,
    /// RST or interrupt that left it.
    pub fn step_back_over(&mut self, m: &mut Machine) -> Result<Pos, String> {
        let from = self.pos;
        let (pc_c, sp_c) = (m.cpu().pc, m.cpu().sp);
        let p = self.step_back(m)?;
        let pc = m.cpu().pc;
        let op = m.peek(pc);
        let op2 = m.peek(pc.wrapping_add(1));
        let is_ret = op == 0xC9 || (op & 0xC7) == 0xC0 || (op == 0xED && (op2 & 0xC7) == 0x45);
        if !(is_ret && m.cpu().sp.wrapping_add(2) == sp_c) {
            return Ok(p);
        }
        // The call that went down from here: the last time SP was as now.
        match self.scan_back(m, p, &mut |m: &Machine| m.cpu().sp == sp_c)? {
            Some(q) => {
                self.seek(m, q)?;
                // An interrupt taken at the same instruction: one more back.
                if m.cpu().pc == pc_c && q < from {
                    let again = self.step_back_over(m)?;
                    return Ok(again);
                }
                Ok(q)
            }
            None => Ok(p),
        }
    }

    /// The last position before `from` (within its history segment) where
    /// `pred` holds before the instruction there runs, stepping every
    /// instruction. The machine is left anywhere: seek afterwards.
    pub fn scan_back(
        &mut self,
        m: &mut Machine,
        from: Pos,
        pred: &mut dyn FnMut(&Machine) -> bool,
    ) -> Result<Option<Pos>, String> {
        let Some(mut k) = self.keyframe_at(from) else { return Ok(None) };
        let seg = self.keyframes[k].seg;
        // The current frame first: the usual case is close by.
        if from.sub > 0 && self.keyframes[k].pos <= Pos::frame(from.frame) {
            self.seek(m, Pos::frame(from.frame))?;
            let mut cur = self.cursor_here();
            if let Some(p) = self.step_scan(m, &mut cur, from, pred)? {
                return Ok(Some(p));
            }
        }
        loop {
            let mut cur = self.restore(m, k)?;
            let limit = self.keyframes.get(k + 1).map_or(from, |n| n.pos.min(from));
            if let Some(p) = self.step_scan(m, &mut cur, limit, pred)? {
                return Ok(Some(p));
            }
            if k == 0 || self.keyframes[k - 1].seg != seg {
                return Ok(None);
            }
            k -= 1;
        }
    }

    /// Step from the cursor to `limit`, returning the last position where
    /// `pred` held.
    fn step_scan(
        &self,
        m: &mut Machine,
        cur: &mut Cursor,
        limit: Pos,
        pred: &mut dyn FnMut(&Machine) -> bool,
    ) -> Result<Option<Pos>, String> {
        let mut found = None;
        let mut guard = 0u64;
        while cur.pos < limit {
            self.apply_events(m, cur);
            if pred(m) {
                found = Some(cur.pos);
            }
            let fc = m.frame_count();
            m.step_instruction();
            if m.frame_count() != fc {
                cur.pos = Pos::frame(cur.pos.frame + 1);
                cur.frame_start_ic = m.instruction_count();
            } else {
                cur.pos.sub = m.instruction_count() - cur.frame_start_ic;
            }
            guard += 1;
            if guard > STEP_GUARD {
                return Err("the scan does not advance".into());
            }
        }
        Ok(found)
    }
}
