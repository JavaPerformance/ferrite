//! Time travel for headless UI scripts and the test Harness (S4,
//! docs/studio/S4.md): the session history of a bare machine, as the
//! emulation thread keeps it (`emu/travel.rs`), cut down to what scripts
//! use: Rewind held (a bound mouse button), the timeline's seeks, taking
//! over, undoing the drop, a who-wrote search (run at once).

use std::sync::Arc;

use zx_history::{History, HitKind, Mode, Origin, Pos, SearchKind};

use crate::emu::{HitView, SearchView, Status, TravelCmd, TravelStatus};
use crate::script::{MouseIn, Routed};
use crate::ui::Action;
use crate::ui::travel::TravelAct;

/// Frames back per frame while Rewind is held (the default rewind speed).
const REWIND_SPEED: u64 = 2;

pub struct ScriptTravel {
    pub h: History,
    rewinding: bool,
    scrubbing: bool,
    search: Option<SearchView>,
    status: Option<Arc<TravelStatus>>,
}

impl Default for ScriptTravel {
    fn default() -> Self {
        Self::new()
    }
}

impl ScriptTravel {
    pub fn new() -> ScriptTravel {
        ScriptTravel { h: History::default(), rewinding: false, scrubbing: false, search: None, status: None }
    }

    /// Rewind held or let go: a bound mouse button (`mouse down back`).
    pub fn input(&mut self, routed: &Routed, cfg: &crate::config::Config, m: &mut zx::Machine) {
        use crate::input::bindings::{Target, mouse_target};
        for e in &routed.mouse {
            if let MouseIn::Button(b, pressed, _) = *e
                && mouse_target(&cfg.input.mouse_buttons, b) == Target::Command(crate::ui::keys::Command::Rewind)
            {
                if self.rewinding && !pressed {
                    // Let go: carry on from here.
                    self.h.take_over(m);
                }
                self.rewinding = pressed;
            }
        }
    }

    /// The frame: the machine runs (recorded), or Rewind steps back, or the
    /// timeline holds it. `run` runs one frame.
    pub fn frame(&mut self, m: &mut zx::Machine, run: impl FnOnce(&mut zx::Machine)) {
        if !self.h.is_recording() {
            let tape = m.tape_summary().is_some();
            self.h.begin(m, Origin { label: "Session".into(), deck: zx_history::Deck::Keep, restorable: !tape });
        }
        if self.rewinding {
            if let Err(e) = self.h.rewind(m, REWIND_SPEED) {
                log::warn!("rewind: {e}");
            }
            self.status = None;
            return;
        }
        if self.scrubbing {
            return;
        }
        if self.h.mode() == Mode::Replay && self.h.in_past() {
            // Play mode: running on from the past drops the old future.
            self.h.take_over(m);
        }
        self.h.before_run(m);
        self.h.before_frame(m);
        run(m);
        self.h.after_run(m);
        if m.frame_count().is_multiple_of(10) {
            self.status = None;
        }
    }

    /// The Playtest tab's Open replay (S5): the replay, held at `frame`
    /// (the studio opens it paused there).
    pub fn open_replay_at(&mut self, m: &mut zx::Machine, path: &std::path::Path, frame: u64) {
        let r = std::fs::read(path)
            .map_err(|e| e.to_string())
            .and_then(|d| zx_history::file::parse(&d))
            .and_then(|r| self.h.play_replay(m, &r))
            .and_then(|_| self.h.seek(m, Pos::frame(frame)).map(|_| ()));
        match r {
            Ok(()) => self.scrubbing = true,
            Err(e) => log::warn!("{}: {e}", path.display()),
        }
        self.status = None;
    }

    /// A time travel action from the UI.
    pub fn action(&mut self, m: &mut zx::Machine, a: &Action) {
        let Action::Travel(TravelAct::Cmd(c)) = a else { return };
        let r = match c {
            TravelCmd::Seek(f) => {
                self.scrubbing = true;
                self.h.seek(m, Pos::frame(*f)).map(|_| ())
            }
            TravelCmd::ScrubEnd => {
                self.scrubbing = false;
                self.h.take_over(m);
                Ok(())
            }
            TravelCmd::TakeOver => {
                self.h.take_over(m);
                Ok(())
            }
            TravelCmd::UndoDrop => match self.h.undo_drop() {
                Some(end) => self.h.seek(m, end).map(|_| ()),
                None => Ok(()),
            },
            TravelCmd::ReverseContinue => self.h.search_all(m, SearchKind::Stop, 0).and_then(|hits| match hits.first() {
                Some(h) => self.h.seek(m, h.pos).map(|_| ()),
                None => Ok(()),
            }),
            TravelCmd::Search { .. } | TravelCmd::ScreenWriter(_) => {
                let back = self.h.position();
                let (kind, addr, bank, query) = match *c {
                    TravelCmd::Search {kind, addr} => (kind, addr, None, self.h.search(m, kind, addr)),
                    TravelCmd::ScreenWriter(off) => (SearchKind::LastWrite, 0x4000 + off, m.displayed_screen_byte(off).map(|(b,_)|b), self.h.screen_writer(m, off)),
                    _ => unreachable!(),
                };
                let r = query.and_then(|s| self.h.finish_search(m, s));
                let hz = self.h.frame_hz();
                let (hits, error) = match r {
                    Ok(hits) => (hits.iter().map(|h| hit_view(m, h, hz)).collect(), None),
                    Err(e) => (Vec::new(), Some(e)),
                };
                self.search = Some(SearchView { screen_bank: bank, kind, addr, done: true, progress: 1.0, hits, error });
                m.set_write_watch(&[]);
                self.h.seek(m, back).map(|_| ())
            }
            _ => Ok(()),
        };
        if let Err(e) = r {
            log::warn!("time travel: {e}");
        }
        self.status = None;
    }

    /// The status the timeline and the Time travel tab read.
    pub fn fill(&mut self, s: &mut Status) {
        if self.status.is_none() {
            self.status = Some(Arc::new(TravelStatus {
                on: true,
                history: self.h.status(),
                search: self.search.clone(),
                replay_file: None,
                busy: None,
                scrubbing: self.scrubbing,
            }));
        }
        s.rewinding = self.rewinding;
        if let Some(t) = &self.status {
            s.rewind_seconds = (t.history.pos.frame.saturating_sub(t.history.start)) as f32 / t.history.frame_hz.max(1.0) as f32;
            s.rewind_mb = t.history.bytes as f32 / (1024.0 * 1024.0);
        }
        s.travel = self.status.clone();
    }
}

fn hit_view(m: &zx::Machine, h: &zx_history::Hit, hz: f64) -> HitView {
    let mut when = h.pos.describe(hz);
    when.push_str(&format!(" (frame {})", h.pos.frame));
    let (what, pc) = match &h.kind {
        HitKind::Cpu => (format!("{} at ${:04X}", m.disassemble(h.pc).0, h.pc), Some(h.pc)),
        HitKind::Machine => ("The tape loader (instant load)".to_string(), None),
        HitKind::Outside(_, label) => (format!("{label} (from outside the program)"), None),
        HitKind::Load(label) => (format!("Unchanged since \"{label}\" began"), None),
        HitKind::Stop(_) => ("Stop".to_string(), None),
        HitKind::Turbo => ("Changed in this frame at turbo speed".to_string(), None),
    };
    HitView { frame: h.pos.frame, when, what, pc, old: h.old, new: h.new, source: None }
}
