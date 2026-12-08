//! "Why did it crash?" in the studio (docs/studio/S8.md): the crash
//! detector after every frame the session history records, and the
//! walk-back (crate zx-crash) when the user asks. The emulation thread
//! and the headless runner each keep one [`CrashWatch`] beside their
//! history.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use zx::{Machine, Model};
use zx_crash::{CodeMap, Detector, Report, Sign, SignKind};
use zx_history::{History, MarkKind, Pos};
use zxc_debug::DebugInfo;

/// What the UI asks.
#[derive(Clone, Debug, PartialEq)]
pub enum CrashCmd {
    /// Walk back from here and explain (`root`: the project's folder, to
    /// quote its lines).
    Explain { root: Option<PathBuf> },
    /// Forget this crash; the next one is reported.
    Dismiss,
    /// Go to a moment of the evidence (history frame and instruction).
    GoTo { frame: u64, sub: u64 },
}

/// What the UI shows.
#[derive(Clone, Debug, PartialEq)]
pub struct CrashStatus {
    pub sign: Option<Sign>,
    pub report: Option<Arc<Report>>,
    pub error: Option<String>,
}

#[derive(Default)]
pub struct CrashWatch {
    det: Option<(Model, Detector)>,
    map: CodeMap,
    /// Which debug info the map was made from (its address).
    map_of: usize,
    sign: Option<Sign>,
    /// Where in the history the sign was seen (the walk-back starts there).
    noticed: Option<Pos>,
    report: Option<Arc<Report>>,
    error: Option<String>,
    status: Option<Arc<CrashStatus>>,
    dirty: bool,
    /// Dismissed: the detector is armed again once the machine is seen
    /// well (not at once, or the same crash would come straight back).
    rearm_when_well: bool,
    /// The program has run since the last load or reset from outside: a
    /// frame ended in its code (in RAM when the code is not known). Before
    /// that nothing is a crash: the ROM's start-up, the tape loader, a
    /// compressed tape's boot code.
    ran: bool,
    markers_seen: usize,
}

impl CrashWatch {
    pub fn new() -> CrashWatch {
        CrashWatch::default()
    }

    fn refresh_map(&mut self, debug: Option<&Arc<DebugInfo>>) {
        let key = debug.map_or(0, |d| Arc::as_ptr(d) as usize);
        if key != self.map_of {
            self.map_of = key;
            self.map = debug.map_or_else(CodeMap::none, |d| CodeMap::from_debug(d));
        }
    }

    /// After a frame the history recorded.
    pub fn after_frame(&mut self, h: &History, m: &Machine, debug: Option<&Arc<DebugInfo>>) {
        if !h.is_recording() || h.keyframe_count() == 0 {
            return;
        }
        self.refresh_map(debug);
        let model = m.model();
        if self.det.as_ref().is_none_or(|(x, _)| *x != model) {
            self.det = Some((model, Detector::new(model)));
        }
        // A load, reset or restore from outside starts again.
        let marks = h.markers();
        if marks.len() != self.markers_seen {
            let new = &marks[self.markers_seen.min(marks.len())..];
            if marks.len() < self.markers_seen
                || new.iter().any(|k| matches!(k.kind, MarkKind::Reset | MarkKind::Load | MarkKind::Restore | MarkKind::Model | MarkKind::Gap))
            {
                self.ran = false;
            }
            self.markers_seen = marks.len();
        }
        // (Halted there too: waiting for the next frame.)
        let pc = m.cpu().pc;
        if pc >= 0x4000 && (!self.map.known() || self.map.is_code(pc, zx_crash::bank_at_c000(m)) == Some(true)) {
            self.ran = true;
        }
        let Some((_, det)) = self.det.as_mut() else { return };
        if det.fired() {
            if self.rearm_when_well && det.sign_of(m, &self.map).is_none() {
                det.rearm();
                self.rearm_when_well = false;
            }
            return;
        }
        if !self.ran {
            return;
        }
        if let Some(s) = det.check(m, &self.map) {
            self.sign = Some(s);
            self.noticed = Some(h.position());
            self.report = None;
            self.error = None;
            self.dirty = true;
        }
    }

    /// Explain or dismiss (GoTo is the caller's: a seek).
    pub fn command(&mut self, h: &mut History, m: &mut Machine, debug: Option<&Arc<DebugInfo>>, c: &CrashCmd) {
        match c {
            CrashCmd::Explain { root } => {
                self.refresh_map(debug);
                let kind = self.sign.map_or(SignKind::NonCode, |s| s.kind);
                let root = root.clone();
                let read = move |p: &str| root.as_deref().and_then(|r| std::fs::read_to_string(Path::new(r).join(p)).ok());
                // From the moment it was seen (the machine may have run on).
                if let Some(at) = self.noticed
                    && at != h.position()
                    && let Err(e) = h.seek(m, at)
                {
                    self.error = Some(e);
                    self.dirty = true;
                    return;
                }
                match zx_crash::walk_back(h, m, &self.map, debug.map(|d| &**d), kind, &read) {
                    Ok(r) => {
                        self.report = Some(Arc::new(r));
                        self.error = None;
                    }
                    Err(e) => self.error = Some(e),
                }
                if self.sign.is_none() {
                    self.sign = Some(Sign { kind, pc: m.cpu().pc, machine_frame: m.frame_count() });
                }
            }
            CrashCmd::Dismiss => {
                self.sign = None;
                self.noticed = None;
                self.report = None;
                self.error = None;
                self.rearm_when_well = true;
            }
            CrashCmd::GoTo { .. } => {}
        }
        self.dirty = true;
    }

    pub fn status(&mut self) -> Option<Arc<CrashStatus>> {
        if std::mem::take(&mut self.dirty) {
            self.status = (self.sign.is_some() || self.report.is_some() || self.error.is_some())
                .then(|| Arc::new(CrashStatus { sign: self.sign, report: self.report.clone(), error: self.error.clone() }));
        }
        self.status.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use zx_history::{Origin, Settings};

    const IMBALANCE: &str = include_str!("../../zx-crash/tests/fixtures/imbalance.asm");

    /// The bar's PUSH HL is never popped (crates/zx-crash's fixture): the
    /// watch sees the crash once, explains it from where it saw it, and
    /// a dismissal holds while the machine is still crashed.
    #[test]
    fn the_watch_sees_explains_and_dismisses_a_crash() {
        let b = zxc::build_asm(&[zxc::SourceFile::new("imbalance.asm", IMBALANCE)], &zxc::Options::default()).unwrap();
        let debug = Arc::new(b.debug.clone());
        let mut m = Machine::new(Model::Spectrum48k);
        m.set_options(zx::Options { tape_sound: false, ..Default::default() });
        for _ in 0..150 {
            m.run_frame();
        }
        for (a, bytes) in b.image() {
            for (i, x) in bytes.iter().enumerate() {
                m.poke(a.wrapping_add(i as u16), *x);
            }
        }
        // Called as RANDOMIZE USR does: the return goes to the ROM.
        let (ret, sp) = (m.cpu().pc, m.cpu().sp.wrapping_sub(2));
        m.poke(sp, ret as u8);
        m.poke(sp.wrapping_add(1), (ret >> 8) as u8);
        let c = m.cpu_mut();
        c.sp = sp;
        c.pc = b.entry;
        c.halted = false;
        c.iff1 = true;
        c.iff2 = true;
        let mut h = History::new(Settings::default());
        h.begin(&m, Origin::load("imbalance", None));
        let mut w = CrashWatch::new();
        let mut seen = None;
        for f in 0..400 {
            h.before_frame(&mut m);
            while m.run_frame().breakpoint {}
            h.after_run(&m);
            w.after_frame(&h, &m, Some(&debug));
            if seen.is_none() && w.status().is_some() {
                seen = Some(f);
            }
        }
        let mut audio = Vec::new();
        m.take_audio(&mut audio);
        let at = seen.expect("the crash is seen");
        assert!((140..300).contains(&at), "seen at frame {at}");
        let st = w.status().unwrap();
        assert!(st.report.is_none());
        // Explained from where it was seen, frames before now.
        w.command(&mut h, &mut m, Some(&debug), &CrashCmd::Explain { root: None });
        let st = w.status().unwrap();
        let r = st.report.as_ref().expect("a report");
        assert_eq!(r.cause, zx_crash::CauseKind::StackImbalance, "{}", r.summary);
        assert_eq!(r.culprit.as_ref().map(|c| c.line), Some(22));
        assert!(h.position().frame <= at + 1, "the machine is held at the crash");
        // Dismissed: not seen again while the machine is still crashed.
        w.command(&mut h, &mut m, Some(&debug), &CrashCmd::Dismiss);
        assert!(w.status().is_none());
        h.take_over(&m);
        for _ in 0..20 {
            h.before_frame(&mut m);
            while m.run_frame().breakpoint {}
            h.after_run(&m);
            w.after_frame(&h, &m, Some(&debug));
        }
        m.take_audio(&mut audio);
        assert!(w.status().is_none(), "a dismissed crash stays dismissed");
    }

    fn copy_dir(from: &Path, to: &Path) {
        std::fs::create_dir_all(to).unwrap();
        for e in std::fs::read_dir(from).unwrap() {
            let e = e.unwrap();
            let (p, name) = (e.path(), e.file_name());
            if p.is_dir() {
                if name != "build" && name != "tmp" {
                    copy_dir(&p, &to.join(&name));
                }
            } else {
                std::fs::copy(&p, to.join(&name)).unwrap();
            }
        }
    }

    /// Run a project's tape from power-on (the ROM, the loader, a
    /// compressed tape's boot code, the game) with the watch: no crash.
    fn quiet_run(dir: &Path, model: Model, frames: u32) {
        let loaded = crate::playtest::load(dir).unwrap();
        let p = crate::project::Project::open(dir).unwrap();
        let generated = crate::project::known_generated(&p.manifest.name).unwrap_or_default();
        let built = p.build_replacing(&generated).map_err(|e| e.message).unwrap();
        let debug = Arc::new(built.project.build.debug.clone());
        let t = loaded.target;
        let mut m = Machine::new(model);
        m.set_options(zx::Options { tape_sound: false, ..Default::default() });
        m.load_file(&t.file_name, &t.data).unwrap();
        let mut h = History::new(Settings::default());
        h.begin(&m, Origin::load(t.file_name.clone(), None));
        let mut w = CrashWatch::new();
        let mut audio = Vec::new();
        for f in 0..frames {
            h.before_frame(&mut m);
            while m.run_frame().breakpoint {}
            h.after_run(&m);
            w.after_frame(&h, &m, Some(&debug));
            m.take_audio(&mut audio);
            assert!(w.status().is_none(), "{} on the {model:?}: a crash at frame {f}: {:?}", dir.display(), w.status());
        }
        assert!(w.ran, "{}: the program ran", dir.display());
    }

    /// No false alarms: Swarm (a copy, with the Kit beside it) on the 48K
    /// and the 128K, and a compressed C tape with its boot code.
    #[test]
    fn the_watch_is_quiet_on_healthy_programs() {
        let games = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games");
        let tmp = std::env::temp_dir().join(format!("ferrite-s8-quiet-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        copy_dir(&games.join("swarm"), &tmp.join("swarm"));
        copy_dir(&games.join("kit"), &tmp.join("kit"));
        for model in [Model::Spectrum48k, Model::Spectrum128k] {
            quiet_run(&tmp.join("swarm"), model, 1500);
        }
        let c = tmp.join("wave");
        std::fs::create_dir_all(&c).unwrap();
        std::fs::write(c.join("ferrite-game.toml"), "name = \"wave\"\nmodel = \"48k\"\nsource = \"main.c\"\nformats = [\"tap\"]\n").unwrap();
        // The overrun fixture with its boss wave made to fit.
        let healthy = include_str!("../../zx-crash/tests/fixtures/overrun.c").replace("spawn_wave(MAX_ENEMIES + 4);", "spawn_wave(MAX_ENEMIES);");
        std::fs::write(c.join("main.c"), healthy).unwrap();
        quiet_run(&c, Model::Spectrum48k, 1200);
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
