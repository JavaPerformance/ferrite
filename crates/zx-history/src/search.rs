//! Backward searches over the history: "who last wrote this byte?", the
//! writes to a byte, "when did this byte become X?" and reverse continue.
//!
//! A search walks the history back one keyframe interval at a time,
//! replaying each with a write watch on the byte (or with the machine's
//! breakpoints and watchpoints armed) and keeping what happened before the
//! starting point. [`History::search_step`] does a slice of the work, so
//! a front end can show progress and stay responsive; when it is done the
//! machine is left anywhere: seek back (or to the hit) afterwards.

use std::time::{Duration, Instant};

use zx::{Machine, StopReason};

use crate::{History, MarkKind, Pos};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SearchKind {
    /// The last write to the byte.
    LastWrite,
    /// The last `n` writes, newest first.
    Writes(usize),
    /// The last write that made the byte this value (it was another).
    Became(u8),
    /// The last breakpoint or watchpoint stop (as set on the machine).
    Stop,
}

/// What made a write.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HitKind {
    /// An instruction.
    Cpu,
    /// The machine itself (the tape fast-load trap).
    Machine,
    /// A change from outside the program (a poke, a reset, a state load),
    /// at a keyframe: its marker's label.
    Outside(MarkKind, String),
    /// Nothing wrote it since the history segment began: its value came
    /// with the load (or the power-on).
    Load(String),
    /// A breakpoint or watchpoint stop (`Stop` searches).
    Stop(Option<StopReason>),
    /// The byte changed during this frame while the CPU ran faster than
    /// normal: the fast engine does not report its writes one by one, so
    /// the frame is known, not the instruction (docs/studio/S4.md).
    Turbo,
}

/// A write found (or a stop).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    /// Exact for stops and outside changes; for writes, the start of the
    /// frame the write happened in ([`History::locate_write`] finds the
    /// instruction).
    pub pos: Pos,
    pub kind: HitKind,
    /// The instruction that wrote (writes by the CPU).
    pub pc: u16,
    pub pc_bank: Option<u8>,
    /// Physical identity at the write, retained across later paging.
    pub phys: Option<u32>,
    /// The CPU address written.
    pub addr: u16,
    /// T-state in the frame.
    pub t: u32,
    pub old: u8,
    pub new: u8,
}

/// A search in progress.
pub struct Search {
    pub kind: SearchKind,
    pub addr: u16,
    pub from: Pos,
    from_t: u32,
    phys: Option<u32>,
    model: zx::Model,
    seg: u32,
    /// The next keyframe interval to replay (going back).
    next: Option<usize>,
    pub found: Vec<Hit>,
    total: u64,
    done_frames: u64,
}

pub enum SearchOutcome {
    /// Still going: the share done.
    Progress(f32),
    /// Finished: hits, newest first.
    Done(Vec<Hit>),
}

impl Search {
    pub fn progress(&self) -> f32 {
        (self.done_frames as f32 / self.total.max(1) as f32).min(1.0)
    }
}

impl History {
    /// Start a search back from where the machine is (it must be on the
    /// timeline: just recorded, or seeked to). `addr` is a CPU address
    /// (ignored for `Stop`).
    pub fn search(&mut self, m: &Machine, kind: SearchKind, addr: u16) -> Result<Search, String> {
        let phys = match kind {
            SearchKind::Stop => None,
            _ => Some(m.physical_address(addr).ok_or_else(|| format!("${addr:04X} is ROM: nothing writes it"))?),
        };
        self.search_at(m, kind, addr, phys)
    }

    /// Search the bank shown by the ULA at the selected history position.
    pub fn screen_writer(&mut self, m: &Machine, offset: u16) -> Result<Search, String> {
        let (_, phys) = m.displayed_screen_byte(offset).ok_or("Choose a pixel in a standard Spectrum screen")?;
        self.search_at(m, SearchKind::LastWrite, 0x4000 + offset, Some(phys))
    }

    fn search_at(&mut self, m: &Machine, kind: SearchKind, addr: u16, phys: Option<u32>) -> Result<Search, String> {
        if self.keyframes.is_empty() {
            return Err("Nothing recorded yet".into());
        }
        let from = self.pos;
        let k = self.keyframe_at(from).ok_or("Nothing recorded before this point")?;
        let seg = self.keyframes[k].seg;
        let seg_start = self.segments.iter().find(|s| s.id == seg).map_or(self.start(), |s| s.start);
        Ok(Search {
            kind,
            addr,
            from,
            from_t: m.frame_tstate(),
            phys,
            model: m.model(),
            seg,
            next: Some(k),
            found: Vec::new(),
            total: from.frame.saturating_sub(seg_start.frame).max(1),
            done_frames: 0,
        })
    }

    /// Work on a search for about `budget`.
    pub fn search_step(&mut self, m: &mut Machine, s: &mut Search, budget: Duration) -> Result<SearchOutcome, String> {
        let t0 = Instant::now();
        while let Some(k) = s.next {
            let done = self.search_interval(m, s, k)?;
            if done {
                s.next = None;
                break;
            }
            if t0.elapsed() >= budget {
                return Ok(SearchOutcome::Progress(s.progress()));
            }
        }
        m.set_write_watch(&[]);
        Ok(SearchOutcome::Done(std::mem::take(&mut s.found)))
    }

    /// Run a whole search (tests, tools).
    pub fn search_all(&mut self, m: &mut Machine, kind: SearchKind, addr: u16) -> Result<Vec<Hit>, String> {
        let s = self.search(m, kind, addr)?;
        self.finish_search(m, s)
    }

    /// Run an already resolved CPU or displayed-screen search and restore the cursor.
    pub fn finish_search(&mut self, m: &mut Machine, mut s: Search) -> Result<Vec<Hit>, String> {
        let from = self.pos;
        let r = loop {
            match self.search_step(m, &mut s, Duration::from_secs(3600)) {
                Ok(SearchOutcome::Done(h)) => break Ok(h),
                Ok(SearchOutcome::Progress(_)) => {}
                Err(e) => break Err(e),
            }
        };
        m.set_write_watch(&[]);
        self.seek(m, from)?;
        r
    }

    /// Replay interval `k` (up to the next keyframe or the start point);
    /// true when the search is complete.
    fn search_interval(&mut self, m: &mut Machine, s: &mut Search, k: usize) -> Result<bool, String> {
        let kf = &self.keyframes[k];
        if kf.seg != s.seg || kf.model != s.model {
            return self.finish_at_start(m, s, k);
        }
        let next = self.keyframes.get(k + 1).map(|n| (n.pos, n.forced, n.tstate));
        // The interval ends at the next keyframe, or where the search began.
        let (limit, limit_t) = match next {
            Some((p, _, t)) if p <= s.from => (p, t),
            _ => (s.from, s.from_t),
        };
        let mut cur = self.restore(m, k)?;
        let mut hits: Vec<Hit> = Vec::new();
        let watch = s.phys.is_some();
        if let Some(p) = s.phys {
            m.set_write_watch(&[p]);
        } else {
            m.set_write_watch(&[]);
        }
        let from = s.from;
        let stop_search = s.kind == SearchKind::Stop;
        let mut audio = Vec::new();
        m.set_frame_skip(true);
        // Whole frames up to the limit; the frame holding the start point
        // too, keeping only what came before it.
        while cur.pos < limit {
            let frame = cur.pos.frame;
            // Turbo frames: the fast engine's writes are not watched; the
            // byte is compared over the frame instead.
            let turbo_before = match s.phys {
                Some(p) if m.cpu_speed() > 1 && cur.pos.sub == 0 && (frame < limit.frame || limit.sub == 0) => {
                    m.ram_byte(p)
                }
                _ => None,
            };
            let first_hit = hits.len();
            let mut stops: Vec<(Pos, Option<StopReason>)> = Vec::new();
            let r = self.run_frame_on(m, &mut cur, &mut |p, why| {
                if stop_search {
                    stops.push((p, why));
                }
            });
            if let Err(e) = r {
                m.set_frame_skip(false);
                return Err(e);
            }
            for (p, why) in stops {
                if p < limit {
                    hits.push(Hit { pos: p, kind: HitKind::Stop(why), pc: 0, pc_bank: None, phys: s.phys, addr: 0, t: 0, old: 0, new: 0 });
                }
            }
            if watch {
                // Whole frames run: keep what came before the limit (the
                // machine may run on past a change from outside there).
                for w in m.take_write_hits() {
                    if frame > limit.frame || (frame == limit.frame && (limit.sub == 0 || w.t > limit_t)) {
                        continue;
                    }
                    let kind = if w.by_cpu { HitKind::Cpu } else { HitKind::Machine };
                    hits.push(Hit { pos: Pos::frame(frame), kind, pc: w.pc, pc_bank: w.pc_bank, phys: Some(w.phys), addr: w.addr, t: w.t, old: w.old, new: w.new });
                }
            }
            if let (Some(before), Some(p)) = (turbo_before, s.phys) {
                let seen = hits[first_hit..].last().map_or(before, |h| h.new);
                if let Some(after) = m.ram_byte(p)
                    && after != seen
                {
                    hits.push(Hit { pos: Pos::frame(frame), kind: HitKind::Turbo, pc: 0, pc_bank: None, phys: s.phys, addr: s.addr, t: 0, old: seen, new: after });
                }
            }
            s.done_frames += 1;
            audio.clear();
            m.take_audio(&mut audio);
        }
        m.set_frame_skip(false);
        // A change from outside at the next keyframe (before the start point).
        if let (Some((p, true, _)), Some(phys)) = (next, s.phys)
            && p <= from
            && p == limit
        {
            let before = m.ram_byte(phys);
            self.restore(m, k + 1)?;
            let after = m.ram_byte(phys);
            if let (Some(b), Some(a)) = (before, after)
                && a != b
            {
                let (kind, label) = self
                    .markers
                    .iter()
                    .rev()
                    .find(|mk| mk.pos == p)
                    .map(|mk| (mk.kind, mk.label.clone()))
                    .unwrap_or((MarkKind::Edit, "changed".into()));
                hits.push(Hit { pos: p, kind: HitKind::Outside(kind, label), pc: 0, pc_bank: None, phys: s.phys, addr: s.addr, t: 0, old: b, new: a });
            }
        }
        // Newest first.
        hits.reverse();
        let complete = match s.kind {
            SearchKind::LastWrite | SearchKind::Stop => {
                if let Some(h) = hits.into_iter().next() {
                    s.found.push(h);
                    true
                } else {
                    false
                }
            }
            SearchKind::Writes(n) => {
                for h in hits {
                    if s.found.len() < n {
                        s.found.push(h);
                    }
                }
                s.found.len() >= n
            }
            SearchKind::Became(v) => {
                if let Some(h) = hits.into_iter().find(|h| h.new == v && h.old != v) {
                    s.found.push(h);
                    true
                } else {
                    false
                }
            }
        };
        if complete {
            return Ok(true);
        }
        if k == 0 {
            return self.finish_at_start(m, s, 0);
        }
        s.next = Some(k - 1);
        // Leaving the segment: the value came with its start.
        if self.keyframes[k - 1].seg != s.seg {
            return self.finish_at_start(m, s, k);
        }
        Ok(false)
    }

    /// The search reached the start of its segment (keyframe `k`): if
    /// nothing wrote the byte since, its value came with the segment.
    fn finish_at_start(&mut self, m: &mut Machine, s: &mut Search, k: usize) -> Result<bool, String> {
        let wants_origin = matches!(s.kind, SearchKind::LastWrite | SearchKind::Became(_));
        if wants_origin
            && s.found.is_empty()
            && let Some(phys) = s.phys
            && let Some(kf) = self.keyframes.get(k)
            && kf.model == s.model
        {
            let pos = kf.pos;
            let seg = kf.seg;
            let label = self.segments.iter().find(|sg| sg.id == seg).map_or_else(String::new, |sg| sg.label.clone());
            self.restore(m, k)?;
            if let Some(v) = m.ram_byte(phys) {
                let ok = match s.kind {
                    SearchKind::Became(x) => v == x,
                    _ => true,
                };
                if ok {
                    s.found.push(Hit { pos, kind: HitKind::Load(label), pc: 0, pc_bank: None, phys: s.phys, addr: s.addr, t: 0, old: v, new: v });
                }
            }
        }
        Ok(true)
    }

    /// Where the write `hit` (a CPU or machine write found by a search)
    /// happened, to the instruction: the position just after it.
    pub fn locate_write(&mut self, m: &mut Machine, hit: &Hit) -> Result<Pos, String> {
        match hit.kind {
            HitKind::Cpu | HitKind::Machine => {}
            // The end of the frame it changed in.
            HitKind::Turbo => return self.seek(m, Pos::frame(hit.pos.frame + 1)),
            _ => return self.seek(m, hit.pos),
        }
        let phys = hit.phys;
        self.seek(m, hit.pos)?;
        let phys = phys.ok_or("ROM address")?;
        m.set_write_watch(&[phys]);
        let k = self.keyframe_at(hit.pos).ok_or("gone")?;
        let mut cur = self.restore(m, k)?;
        self.run_to(m, &mut cur, hit.pos, &mut |_, _| {})?;
        let _ = m.take_write_hits();
        let mut found = None;
        let mut guard = 0u32;
        while cur.pos.frame == hit.pos.frame && guard < 5_000_000 {
            let sub = cur.pos.sub;
            self.step_to(m, &mut cur, sub + 1)?;
            if m.take_write_hits().iter().any(|w| w.t == hit.t && w.new == hit.new) {
                found = Some(cur.pos);
                break;
            }
            guard += 1;
        }
        m.set_write_watch(&[]);
        let p = found.ok_or("could not find the write again")?;
        self.seek(m, p)?;
        Ok(p)
    }
}
