//! RZX export: the history segment the machine is in, replayed with the
//! machine's RZX recorder on.
//!
//! RZX import needs nothing here: an .rzx file plays in the machine itself
//! and the history records it like any other session (its playback
//! position is part of each keyframe, so seeking inside it works).
//!
//! Gaps (see docs/studio/S4.md): the RZX recorder turns off the instant
//! tape-loading trap (an RZX must contain every port read), so a session
//! that loaded a tape instantly plays differently while exporting. The
//! export notices (the state hash once a second) and starts a new RZX
//! segment from the history's state there: the RZX re-anchors on the
//! session once a second while it differs (during the load), and is exact
//! from then on. [`RzxExport::differs_at`] says where it first differed,
//! [`RzxExport::resyncs`] how often it re-anchored. The recorder also runs
//! the CPU at normal speed (a turbo session re-anchors the same way).

use zx::Machine;

use crate::{History, Pos};

pub struct RzxExport {
    pub data: Vec<u8>,
    pub frames: u64,
    /// The export first differed from the recording at this frame (frames
    /// from the start of the export).
    pub differs_at: Option<u64>,
    /// New RZX segments started where the export differed.
    pub resyncs: usize,
    pub notes: Vec<String>,
}

impl History {
    /// Export the history segment the machine is in as an RZX file. The
    /// machine is put back where it was afterwards.
    pub fn export_rzx(&mut self, m: &mut Machine, creator_note: &str) -> Result<RzxExport, String> {
        if self.keyframes.is_empty() {
            return Err("Nothing recorded yet".into());
        }
        let back = self.pos;
        let k_here = self.keyframe_at(self.pos.min(self.end)).unwrap_or(0);
        let seg = self.keyframes[k_here].seg;
        let first = self.keyframes.iter().position(|k| k.seg == seg).ok_or("empty segment")?;
        let last = self.keyframes.iter().rposition(|k| k.seg == seg).unwrap_or(first);
        let end = self.keyframes.get(last + 1).map_or(self.end, |k| k.pos);
        let base = self.keyframes[first].pos.frame;
        let mut notes = Vec::new();
        if !creator_note.is_empty() {
            notes.push(creator_note.to_string());
        }
        let mut cur = self.restore(m, first)?;
        if m.cpu_speed() != 1 {
            notes.push("The CPU ran faster than normal: the RZX plays at normal speed.".into());
        }
        if m.options().tape_fast_load {
            notes.push("Instant tape loading is off while an RZX records: tapes load at their normal speed.".into());
        }
        m.rzx_start_recording()?;
        let forced: Vec<(Pos, usize)> =
            (first + 1..=last).filter(|&i| self.keyframes[i].forced).map(|i| (self.keyframes[i].pos, i)).collect();
        let mut differs_at = None;
        let mut resyncs = 0;
        let mut audio = Vec::new();
        m.set_frame_skip(true);
        let mut fi = 0;
        let r: Result<(), String> = (|| {
            while cur.pos < end {
                let target = forced.get(fi).map_or(end, |f| f.0.min(end));
                while cur.pos.frame < target.frame {
                    self.run_frame_on(m, &mut cur, &mut |_, _| {})?;
                    audio.clear();
                    m.take_audio(&mut audio);
                    if let Some(want) = self.hash_at_frame(cur.pos.frame)
                        && crate::codec::hash64(&m.save_state()) != want
                    {
                        differs_at.get_or_insert(cur.pos.frame - base);
                        // Re-anchor: the session's state here, a new segment.
                        if let Some(k) = self.keyframe_at(cur.pos)
                            && self.keyframes[k].pos == cur.pos
                            && self.keyframes[k].seg == seg
                        {
                            cur = self.restore(m, k)?;
                            m.rzx_restart_segment();
                            resyncs += 1;
                        }
                    }
                }
                self.run_to(m, &mut cur, target, &mut |_, _| {})?;
                if let Some(&(p, i)) = forced.get(fi)
                    && p == cur.pos
                {
                    // A change from outside: a new RZX segment from its state.
                    cur = self.restore(m, i)?;
                    m.rzx_restart_segment();
                    fi += 1;
                } else if cur.pos >= end {
                    break;
                }
            }
            Ok(())
        })();
        m.set_frame_skip(false);
        let data = m.rzx_stop_recording();
        r?;
        let data = data.ok_or("the RZX recorder stopped")?;
        if let Some(f) = differs_at {
            notes.push(format!(
                "From {} the recording differed from the session (instant tape loading, turbo): {resyncs} snapshot{} in the RZX put it back on track.",
                Pos::frame(f).describe(self.frame_hz),
                if resyncs == 1 { "" } else { "s" }
            ));
        }
        let frames = end.frame - base;
        self.seek(m, back)?;
        Ok(RzxExport { data, frames, differs_at, resyncs, notes })
    }
}
