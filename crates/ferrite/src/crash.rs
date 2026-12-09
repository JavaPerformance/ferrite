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

/// What the studio knows of the open project's build besides its debug
/// info: the memory image it loads, to tell whether the program running
/// is that build, and its tape's boot code (zx-pack's loader block, run
/// by `RANDOMIZE USR` before the program).
#[derive(Clone, Debug, PartialEq)]
pub struct BuildFacts {
    /// The debug info these facts go with (the same `Arc` the debugger
    /// is given).
    pub debug: Arc<DebugInfo>,
    /// (Address, bytes) of what the program loads.
    pub image: Vec<(u16, Vec<u8>)>,
    /// The tape's boot code: (address, length).
    pub boot: Vec<(u16, u16)>,
}

impl BuildFacts {
    pub fn of(b: &crate::project::Built, debug: Arc<DebugInfo>) -> BuildFacts {
        let r = &b.project.output.report;
        let boot = r.boot.iter().chain(&r.turbo_boot).map(|&(a, n)| (a, n.min(0xFFFF) as u16)).collect();
        BuildFacts { debug, image: b.image.chunks.clone(), boot }
    }
}

/// Is the program in memory the build the map was made from?
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Check {
    /// Not compared since the map was made or the last load, reset,
    /// restore or model change.
    #[default]
    Unchecked,
    /// The build's code is in memory: its map applies.
    Same,
    /// Its code is not (another program, or not loaded yet), as found at
    /// this machine frame: only the map without a build applies.
    Other(u64),
}

/// Frames between comparisons while the build's code is not in memory.
const RECHECK: u64 = 25;

#[derive(Default)]
pub struct CrashWatch {
    det: Option<(Model, Detector)>,
    map: CodeMap,
    /// Which debug info and facts the map was made from (their addresses).
    map_of: (usize, usize),
    /// The open project's build (set by the studio with its debug info).
    facts: Option<Arc<BuildFacts>>,
    /// The tape's boot code of the build the map is of.
    boot: Vec<(u16, u16)>,
    check: Check,
    /// The build's map applied when the sign was seen (else the walk-back
    /// uses none, and no source lines).
    sign_mapped: bool,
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
    /// The markers seen: how many, and the last one (its place and kind),
    /// to find the new ones when the history drops old ones.
    markers_seen: usize,
    last_mark: Option<(Pos, MarkKind)>,
}

impl CrashWatch {
    pub fn new() -> CrashWatch {
        CrashWatch::default()
    }

    /// The open project's build (None: none, or not built). Its debug info
    /// is the one `after_frame` is given; with these facts its map is used
    /// only while its code is in memory.
    pub fn set_build(&mut self, facts: Option<Arc<BuildFacts>>) {
        self.facts = facts;
    }

    fn refresh_map(&mut self, debug: Option<&Arc<DebugInfo>>) {
        let facts = self.facts.clone().filter(|f| debug.is_some_and(|d| Arc::ptr_eq(d, &f.debug)));
        let key = (debug.map_or(0, |d| Arc::as_ptr(d) as usize), facts.as_ref().map_or(0, |f| Arc::as_ptr(f) as usize));
        if key != self.map_of {
            self.map_of = key;
            // Facts of another build (the debug info and they arrive one
            // after the other): judge by none until they agree.
            let stale = self.facts.is_some() && facts.is_none();
            self.map = debug.filter(|_| !stale).map_or_else(CodeMap::none, |d| CodeMap::from_debug(d));
            self.boot.clear();
            if let Some(f) = facts {
                // The boot code is the build's too; its code is compared
                // with memory, not the boot code (gone once it has run).
                self.map.expect_image(&f.image);
                for &(a, n) in &f.boot {
                    self.map.add(a, n);
                }
                self.boot = f.boot.clone();
            }
            self.check = Check::Unchecked;
        }
    }

    /// The build's map applies: it was compared with memory and is the
    /// program there (or it has no image to compare: trusted).
    fn mapped(&self) -> bool {
        !self.map.has_image() || self.check == Check::Same
    }

    /// New markers since the last frame include a load, reset, restore,
    /// model change or gap: the program starts again.
    fn restarted(&mut self, h: &History) -> bool {
        let marks = h.markers();
        let last = marks.last().map(|k| (k.pos, k.kind));
        if marks.len() == self.markers_seen && last == self.last_mark {
            return false;
        }
        // After the last one seen; all of them when it was dropped (the
        // history keeps two loads: a third drops the first).
        let from = self.last_mark.and_then(|lm| marks.iter().rposition(|k| (k.pos, k.kind) == lm)).map_or(0, |i| i + 1);
        self.markers_seen = marks.len();
        self.last_mark = last;
        marks[from..].iter().any(|k| matches!(k.kind, MarkKind::Reset | MarkKind::Load | MarkKind::Restore | MarkKind::Model | MarkKind::Gap))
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
        if self.restarted(h) {
            self.ran = false;
            self.check = Check::Unchecked;
        }
        let pc = m.cpu().pc;
        let bank = zx_crash::bank_at_c000(m);
        // Is the build the program running? Compared when a frame first
        // ends in its code after a start, and now and then while not.
        if self.map.has_image() && pc >= 0x4000 && self.map.is_code(pc, bank) == Some(true) && !in_ranges(&self.boot, pc) {
            let due = match self.check {
                Check::Unchecked => true,
                Check::Same => false,
                Check::Other(at) => m.frame_count() >= at + RECHECK || m.frame_count() < at,
            };
            if due {
                self.check = if self.map.in_memory(m) == Some(true) { Check::Same } else { Check::Other(m.frame_count()) };
            }
        }
        let none = CodeMap::none();
        let mut mapped = self.mapped();
        // (Halted there too: waiting for the next frame.) Not in the
        // screen, nor in the 128K ROM's routines at $5B00.
        let map = if mapped { &self.map } else { &none };
        let good = if map.known() { map.is_code(pc, bank) == Some(true) } else { map.is_code(pc, bank) != Some(false) };
        if pc >= 0x4000 && !(0x5B00..0x5C00).contains(&pc) && good {
            self.ran = true;
        }
        let Some((_, det)) = self.det.as_mut() else { return };
        if det.fired() {
            if self.rearm_when_well && det.sign_of(m, map).is_none() {
                det.rearm();
                self.rearm_when_well = false;
            }
            return;
        }
        if !self.ran {
            return;
        }
        let Some(mut kind) = det.sign_of(m, map) else { return };
        if kind == SignKind::NonCode && mapped && self.map.has_image() && self.map.in_memory(m) != Some(true) {
            // The build is no longer what is in memory (something else
            // was loaded over it): its map does not say what is code.
            self.check = Check::Other(m.frame_count());
            mapped = false;
            match det.sign_of(m, &none) {
                Some(k) => kind = k,
                None => return,
            }
        }
        let map = if mapped { &self.map } else { &none };
        if let Some(s) = det.check(m, map) {
            debug_assert_eq!(s.kind, kind);
            self.sign = Some(s);
            self.sign_mapped = mapped;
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
                // The build's map and lines only if it is the program
                // that crashed.
                let mapped = if self.sign.is_some() { self.sign_mapped } else { self.mapped() };
                let none = CodeMap::none();
                let (map, debug) = if mapped { (&self.map, debug) } else { (&none, None) };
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
                match zx_crash::walk_back(h, m, map, debug.map(|d| &**d), kind, &read) {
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

fn in_ranges(r: &[(u16, u16)], pc: u16) -> bool {
    r.iter().any(|&(a, n)| (a as u32..a as u32 + n as u32).contains(&(pc as u32)))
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

    // ------------------------------------------------ the studio's sessions

    /// A project's build, as the studio makes it (read only): its tape,
    /// its debug info and the facts the watch is given with it.
    struct Build {
        name: String,
        tape: Vec<u8>,
        facts: Arc<BuildFacts>,
    }

    fn build_of(dir: &Path) -> Build {
        let p = crate::project::Project::open(dir).unwrap();
        // The generated files, as the studio has them once written.
        let generated = match dir.file_name().and_then(|n| n.to_str()).unwrap_or_default() {
            "saltglass" => ferrite_games::saltglass::project().generated,
            "tideway" => ferrite_games::tideway::project().generated,
            "showcase" => ferrite_games::showcase::project().generated,
            "glimmerwood2" => ferrite_games::glimmerwood2::project().generated,
            "loworbit" => ferrite_games::loworbit::project().generated,
            _ => crate::project::known_generated(&p.manifest.name).unwrap_or_default(),
        };
        let built = p.build_replacing(&generated).map_err(|e| format!("{}: {}", dir.display(), e.message)).unwrap();
        let files = &built.project.output.files;
        let f = files.iter().find(|f| f.name.ends_with(".tap")).or_else(|| files.iter().find(|f| f.name.ends_with(".tzx"))).unwrap();
        let facts = Arc::new(BuildFacts::of(&built, Arc::new(built.project.build.debug.clone())));
        Build { name: f.name.clone(), tape: f.data.clone(), facts }
    }

    /// The emulation thread's path, headless: the machine, the session
    /// history and the watch, with loads, resets and model changes noted
    /// as `emu/travel.rs` notes them.
    struct Sess {
        m: Machine,
        h: History,
        w: CrashWatch,
        debug: Option<Arc<DebugInfo>>,
        audio: Vec<f32>,
        frames: u64,
        signs: Vec<String>,
        /// Explain the signs (the walk-back is slow): how many more.
        explain: usize,
        /// Frames of each run before keys are pressed (the tape loads:
        /// SPACE would break it).
        hands_off: u64,
    }

    impl Sess {
        /// A session with the open project's build (None: no project).
        fn new(model: Model, build: Option<Arc<BuildFacts>>) -> Sess {
            let mut m = Machine::new(model);
            // As Build & Run sets it.
            m.set_options(zx::Options { tape_sound: false, tape_fast_load: true, ..Default::default() });
            let mut h = History::new(Settings::default());
            h.begin(&m, Origin { label: "Session".into(), deck: zx_history::Deck::Keep, restorable: true });
            let mut w = CrashWatch::new();
            let debug = build.as_ref().map(|b| b.debug.clone());
            w.set_build(build);
            Sess { m, h, w, debug, audio: Vec::new(), frames: 0, signs: Vec::new(), explain: 1, hands_off: 600 }
        }

        /// Command::LoadFile, then travel_loaded.
        fn load(&mut self, name: &str, data: &[u8]) {
            self.m.load_file(name, data).unwrap();
            let media = zx_history::Media { name: name.into(), data: Arc::new(data.to_vec()) };
            self.h.begin(&self.m, Origin::load(name, Some(media)));
        }

        /// Command::Reset, then the Reset marker.
        fn reset(&mut self) {
            self.m.reset(false);
            self.h.note(&self.m, MarkKind::Reset, "Reset");
        }

        /// Command::RestartTape (reload), then the Reset marker.
        fn reload(&mut self) {
            if self.m.restart_tape(zx::Tape128Mode::Auto).is_ok() {
                self.h.note(&self.m, MarkKind::Reset, "Tape restarted");
            } else {
                self.signs.push("(no tape to reload)".into());
            }
        }

        /// Run `frames` frames, pressing keys now and then (ENTER on the
        /// title, then moving and firing).
        fn run(&mut self, frames: u64) {
            use zx::Key;
            const PAT: [&[Key]; 8] = [&[Key::Enter], &[], &[Key::P], &[Key::O, Key::Space], &[Key::Q], &[Key::A], &[Key::N0], &[Key::P, Key::Q]];
            for i in 0..frames {
                let f = self.frames;
                // Keys once the tape has loaded (the machine types LOAD "").
                if i >= self.hands_off {
                    let keys: &[Key] = if f % 50 < 6 { PAT[(f / 50) as usize % PAT.len()] } else { &[] };
                    self.m.release_all_keys();
                    for k in keys {
                        self.m.key(*k, true);
                    }
                }
                self.h.before_frame(&mut self.m);
                while self.m.run_frame().breakpoint {}
                self.h.after_run(&self.m);
                self.w.after_frame(&self.h, &self.m, self.debug.as_ref());
                self.m.take_audio(&mut self.audio);
                self.audio.clear();
                if let Some(st) = self.w.status()
                    && let Some(s) = st.sign
                {
                    let mut r = String::new();
                    if self.explain > 0 {
                        self.explain -= 1;
                        self.w.command(&mut self.h, &mut self.m, self.debug.as_ref(), &CrashCmd::Explain { root: None });
                        r = self.w.status().and_then(|st| st.report.as_ref().map(|r| format!("{:?}: {}", r.cause, r.summary))).unwrap_or_default();
                        // Back to where it was, and on.
                        let end = self.h.end();
                        if let Err(e) = self.h.seek(&mut self.m, end) {
                            r += &format!(" (seek back: {e})");
                        }
                    }
                    self.signs.push(format!("frame {f}: {:?} at ${:04X} (bank {:?}): {r}", s.kind, s.pc, zx_crash::bank_at_c000(&self.m)));
                    self.w.command(&mut self.h, &mut self.m, self.debug.as_ref(), &CrashCmd::Dismiss);
                }
                self.frames += 1;
            }
        }
    }

    fn games() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games")
    }

    /// Command::SetModel, then the Model marker.
    fn set_model(s: &mut Sess, model: Model) {
        s.m.set_model(model);
        s.h.note(&s.m, MarkKind::Model, "Model");
    }

    /// A long session as the user plays (docs/studio/S8.md, "Known bug"):
    /// the tape from power-on (the ROM, the loader, the boot code), play,
    /// a reset, the tape again, a reload, the tape once more; the watch
    /// is given the open project's build as the studio gives it. No sign
    /// at all, and the program ran.
    fn quiet_session(label: &str, model: Model, open: Option<&Build>, name: &str, tape: &[u8]) -> Sess {
        let mut s = Sess::new(model, open.map(|b| b.facts.clone()));
        s.run(100);
        s.load(name, tape);
        s.run(2400);
        s.reset();
        s.run(200);
        s.load(name, tape);
        s.run(1200);
        s.reload();
        s.run(1200);
        s.load(name, tape);
        s.run(900);
        assert!(s.signs.is_empty(), "{label} on the {model:?}: {:?}", s.signs);
        assert!(s.w.ran, "{label} on the {model:?}: the program ran");
        s
    }

    /// The project's own build: its map applies (real crashes are still
    /// judged by it).
    fn quiet_own(label: &str, model: Model, b: &Build) {
        let s = quiet_session(label, model, Some(b), &b.name, &b.tape);
        assert_eq!(s.w.check, Check::Same, "{label} on the {model:?}: the build is the program running");
    }

    /// Another program than the open project's build: its map does not.
    fn quiet_foreign(label: &str, model: Model, open: &Build, name: &str, tape: &[u8]) {
        let s = quiet_session(label, model, Some(open), name, tape);
        assert!(matches!(s.w.check, Check::Other(_)), "{label} on the {model:?}: {:?}", s.w.check);
    }

    /// The tape in the project's build/ as the user plays it with the
    /// project open: the same build or an older one.
    fn quiet_build_tape(label: &str, model: Model, open: &Build, dir: &str) {
        let p = games().join(dir).join("build").join(&open.name);
        match std::fs::read(&p) {
            Ok(tape) => drop(quiet_session(label, model, Some(open), &open.name, &tape)),
            Err(e) => eprintln!("{}: {e}: skipped", p.display()),
        }
    }

    /// The case the user found (2026-12-08 17:15): Saltglass from its
    /// tape and from its project, on the 48K and the 128K, and a model
    /// change on the way.
    #[test]
    fn saltglass_from_its_tape_and_its_project_raises_no_alarm() {
        let b = build_of(&games().join("saltglass"));
        for model in [Model::Spectrum48k, Model::Spectrum128k] {
            quiet_own("Saltglass's project", model, &b);
            quiet_build_tape("Saltglass's build/ tape", model, &b, "saltglass");
        }
        let mut s = Sess::new(Model::Spectrum48k, Some(b.facts.clone()));
        s.load(&b.name, &b.tape);
        s.run(1500);
        set_model(&mut s, Model::Spectrum128k);
        s.run(100);
        s.load(&b.name, &b.tape);
        s.run(1500);
        assert!(s.signs.is_empty(), "a model change: {:?}", s.signs);
        assert_eq!(s.w.check, Check::Same);
        // The tape at its real speed (about two minutes), then play.
        let mut s = Sess::new(Model::Spectrum48k, Some(b.facts.clone()));
        s.m.set_options(zx::Options { tape_sound: false, tape_fast_load: false, ..Default::default() });
        s.hands_off = 9000;
        s.load(&b.name, &b.tape);
        s.run(9000);
        assert_eq!(s.w.check, Check::Same, "loaded at the tape's speed");
        s.hands_off = 0;
        s.run(1500);
        assert!(s.signs.is_empty(), "loaded at the tape's speed: {:?}", s.signs);
    }

    /// Tideway from its tape and its project, on the 48K and the 128K
    /// (its road's fill chains are `rept` blocks).
    #[test]
    fn tideway_from_its_tape_and_its_project_raises_no_alarm() {
        let b = build_of(&games().join("tideway"));
        for model in [Model::Spectrum48k, Model::Spectrum128k] {
            quiet_own("Tideway's project", model, &b);
            quiet_build_tape("Tideway's build/ tape", model, &b, "tideway");
        }
    }

    /// A tape played while another project is open: that project's map
    /// says nothing about it.
    #[test]
    fn a_tape_played_with_another_project_open_raises_no_alarm() {
        let (sg, tw) = std::thread::scope(|sc| {
            let a = sc.spawn(|| build_of(&games().join("saltglass")));
            let b = sc.spawn(|| build_of(&games().join("tideway")));
            (a.join().unwrap(), b.join().unwrap())
        });
        let gw = std::fs::read(games().join("showcase/glimmerwood.tap")).unwrap();
        for model in [Model::Spectrum48k, Model::Spectrum128k] {
            quiet_foreign("Saltglass's tape with Tideway open", model, &tw, &sg.name, &sg.tape);
            quiet_foreign("Glimmerwood's tape with Saltglass open", model, &sg, "glimmerwood.tap", &gw);
        }
        quiet_foreign("Tideway's tape with Saltglass open", Model::Spectrum128k, &sg, &tw.name, &tw.tape);
    }

    /// Glimmerwood (asm, compressed) on the 48K and the 128K, and
    /// Glimmerwood 2 (C, banked calls) on the 128K.
    #[test]
    fn glimmerwood_and_glimmerwood_2_raise_no_alarm() {
        let gw = build_of(&games().join("showcase"));
        for model in [Model::Spectrum48k, Model::Spectrum128k] {
            quiet_own("Glimmerwood", model, &gw);
        }
        let gw2 = build_of(&games().join("glimmerwood2"));
        quiet_own("Glimmerwood 2", Model::Spectrum128k, &gw2);
    }

    #[test]
    fn low_orbit_raises_no_alarm() {
        let b = build_of(&games().join("loworbit"));
        for model in [Model::Spectrum48k, Model::Spectrum128k] {
            quiet_own("Low Orbit", model, &b);
        }
    }

    /// With the build given as the studio gives it (its image compared
    /// with memory), a real crash is still seen and explained.
    #[test]
    fn the_watch_with_the_build_still_sees_a_crash() {
        let b = zxc::build_asm(&[zxc::SourceFile::new("imbalance.asm", IMBALANCE)], &zxc::Options::default()).unwrap();
        let debug = Arc::new(b.debug.clone());
        let facts = Arc::new(BuildFacts { debug: debug.clone(), image: b.image(), boot: Vec::new() });
        let mut m = Machine::new(Model::Spectrum48k);
        m.set_options(zx::Options { tape_sound: false, ..Default::default() });
        for _ in 0..150 {
            m.run_frame();
        }
        let mut h = History::new(Settings::default());
        h.begin(&m, Origin::load("session", None));
        let mut w = CrashWatch::new();
        w.set_build(Some(facts));
        // A few frames of BASIC first, then the program, as a load would.
        for _ in 0..5 {
            h.before_frame(&mut m);
            while m.run_frame().breakpoint {}
            h.after_run(&m);
            w.after_frame(&h, &m, Some(&debug));
        }
        assert_eq!(w.check, Check::Unchecked, "the build has not run yet");
        for (a, bytes) in b.image() {
            for (i, x) in bytes.iter().enumerate() {
                m.poke(a.wrapping_add(i as u16), *x);
            }
        }
        let (ret, sp) = (m.cpu().pc, m.cpu().sp.wrapping_sub(2));
        m.poke(sp, ret as u8);
        m.poke(sp.wrapping_add(1), (ret >> 8) as u8);
        let c = m.cpu_mut();
        c.sp = sp;
        c.pc = b.entry;
        c.halted = false;
        c.iff1 = true;
        c.iff2 = true;
        h.note(&m, MarkKind::Edit, "Assembled code");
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
        assert!(seen.is_some(), "the crash is seen");
        assert!(w.sign_mapped, "judged by the build's map");
        w.command(&mut h, &mut m, Some(&debug), &CrashCmd::Explain { root: None });
        let st = w.status().unwrap();
        let r = st.report.as_ref().expect("a report");
        assert_eq!(r.cause, zx_crash::CauseKind::StackImbalance, "{}", r.summary);
        assert_eq!(r.culprit.as_ref().map(|c| c.line), Some(22));
    }

    /// Build & Run of a project that crashes (the imbalance fixture as a
    /// compressed asm project): from the tape's start through its boot
    /// code to the crash, judged by the build's map and explained.
    #[test]
    fn a_project_that_crashes_is_still_caught_after_its_tape_starts() {
        let dir = std::env::temp_dir().join(format!("ferrite-s8-bar-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("ferrite-game.toml"), "name = \"bar\"\nmodel = \"48k\"\nsource = \"main.asm\"\nformats = [\"tap\"]\ncompress = true\n").unwrap();
        std::fs::write(dir.join("main.asm"), IMBALANCE).unwrap();
        let b = build_of(&dir);
        let _ = std::fs::remove_dir_all(&dir);
        for model in [Model::Spectrum48k, Model::Spectrum128k] {
            let mut s = Sess::new(model, Some(b.facts.clone()));
            s.hands_off = u64::MAX;
            s.load(&b.name, &b.tape);
            s.run(1500);
            let first = s.signs.first().unwrap_or_else(|| panic!("{model:?}: the crash is seen"));
            assert!(s.w.sign_mapped, "{model:?}: judged by the build's map");
            assert!(first.contains("StackImbalance") && first.contains("main.asm:22"), "{model:?}: {first}");
        }
    }

    /// The history keeps two loads: a third drops the first, and the count
    /// of markers stays the same. The watch still sees the new load.
    #[test]
    fn a_third_load_starts_the_program_again() {
        let mut m = Machine::new(Model::Spectrum48k);
        m.set_options(zx::Options { tape_sound: false, ..Default::default() });
        let mut h = History::new(Settings::default());
        h.begin(&m, Origin::load("one", None));
        let mut w = CrashWatch::new();
        let frame = |h: &mut History, m: &mut Machine, w: &mut CrashWatch| {
            h.before_frame(m);
            while m.run_frame().breakpoint {}
            h.after_run(m);
            w.after_frame(h, m, None);
        };
        frame(&mut h, &mut m, &mut w);
        h.begin(&m, Origin::load("two", None));
        frame(&mut h, &mut m, &mut w);
        let n = h.markers().len();
        w.ran = true;
        h.begin(&m, Origin::load("three", None));
        assert_eq!(h.markers().len(), n, "the count is unchanged");
        frame(&mut h, &mut m, &mut w);
        assert!(!w.ran, "the third load starts again");
        let mut audio = Vec::new();
        m.take_audio(&mut audio);
    }
}
