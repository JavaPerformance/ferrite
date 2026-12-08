//! Machine choice for tapes: before a tape the user opens loads on a
//! 16K/48K, `zx::assess` works out the machine it is best on (TZX
//! hardware info, the game project it belongs to, its name, two test runs
//! on a worker thread, its code), and the `[tape] switch_machine` setting
//! decides: switch by itself when sure, ask in the middle band, or stay.
//! A game that drives the AY but stays on a 48K gets the offer of the AY
//! on the 48K.
//!
//! The hardware options the tape uses (`zx::Assessment::options`:
//! TurboSound, Specdrum, Covox, ULAplus, the Kempston mouse, a joystick,
//! the Issue 2 keyboard; a light gun, an interface or the printer to
//! attach) follow the same setting and thresholds ([`option_plan`]):
//! firm evidence at `switch_at` turns an option on by itself (never an
//! attachment), the rest from `ask_from` is offered. They are only ever
//! turned on, never off; what is on already is left alone, and a joystick
//! only sets what gamepads act as while the user has chosen none. For a tape whose name or hardware block
//! decides the machine, the test runs still run, after it starts loading,
//! for the options alone.
//!
//! Never while debugging, recording or playing an RZX, in netplay, with a
//! program running (the tape would only be inserted), or with unsaved
//! media; library plays follow their record (library_play); Build & Run
//! and the demo choose their machine themselves.

use std::path::{Path, PathBuf};
use std::sync::mpsc;

use super::App;
use crate::config::{Config, Joystick, SwitchMachine, TapeCfg};
use crate::emu::{Command, Level, Status};
use crate::ui::machine::{Answer, Question};

/// The game project `path` belongs to, as a clue: the file is the
/// project's own tape (its output name, next to ferrite-game.toml or in
/// its build/ directory). `best`/`models` give the machine; a project
/// without a 128K best (hwtest, Vector) vetoes a switch.
pub fn project_clue(path: &Path) -> Option<zx::Clue> {
    let m = zx_pack::Manifest::of_tape(path)?;
    Some(zx::Clue::project(m.better_on_128k().and_then(|b| zx::Model::from_id(b.id())), m.best.is_some()))
}

/// Why machine choice must leave the machine alone now (None: it may
/// switch).
pub fn blocked(st: &Status) -> Option<&'static str> {
    if st.rzx.is_some() {
        Some("an RZX recording is playing or recording")
    } else if st.net.is_some() {
        Some("netplay is on")
    } else if st.debug_stopped {
        Some("the debugger has stopped the machine")
    } else if !st.tape_would_start {
        Some("a program is running (the tape is only inserted)")
    } else {
        None
    }
}

/// What to do with a tape once assessed.
#[derive(Clone, Debug, PartialEq)]
pub enum Plan {
    /// Load it on the machine as it is.
    Load,
    /// Switch to `model` first, saying why.
    Switch { model: zx::Model, message: String },
    /// Ask first: switch to `model` (and offer the AY on the 48K).
    Ask { model: zx::Model, offer_ay: bool },
    /// Load it, and offer the AY on the 48K (it drives the AY).
    OfferAy,
}

/// The machines machine choice switches from: the 16K and the 48K.
fn switchable(m: zx::Model) -> bool {
    matches!(m, zx::Model::Spectrum16k | zx::Model::Spectrum48k)
}

/// The decision for assessment `a` of a tape about to load on `current`
/// (`ay_on_48k`: the AY is already on there). Only ever up from a
/// 16K/48K: a 16K title stays on a 48K (it runs the same), and a 128K
/// stays a 128K (a 48K tape runs there in USR 0 mode).
pub fn plan(a: &zx::Assessment, cfg: &TapeCfg, current: zx::Model, ay_on_48k: bool) -> Plan {
    if !switchable(current) {
        return Plan::Load;
    }
    let target = (!switchable(a.best)).then_some(a.best);
    let ay = match a.ay {
        zx::AyUse::Plays | zx::AyUse::Probes => true,
        zx::AyUse::Unknown => target.is_some_and(|m| m != zx::Model::TimexTc2048),
        zx::AyUse::None => false,
    };
    // Metadata that keeps the 48K (a project, a hardware block) is not
    // second-guessed with an offer.
    let offer_ay = ay && !ay_on_48k && current == zx::Model::Spectrum48k && !(a.certain && target.is_none());
    let pct = a.confidence * 100.0;
    let stay = if offer_ay { Plan::OfferAy } else { Plan::Load };
    let Some(model) = target else { return stay };
    match cfg.switch_machine {
        SwitchMachine::Never => stay,
        SwitchMachine::Auto if a.firm && pct >= cfg.switch_at as f32 => Plan::Switch { model, message: message(a) },
        SwitchMachine::Auto | SwitchMachine::Ask if pct >= cfg.ask_from as f32 => Plan::Ask { model, offer_ay },
        _ => stay,
    }
}

/// "Switched to 128K: this tape uses the 128K's features (TZX hardware
/// info). The machine in the status bar to undo" (with the score when not certain).
pub fn message(a: &zx::Assessment) -> String {
    let score = if a.certain { String::new() } else { format!(" ({} % sure)", (a.confidence * 100.0).floor()) };
    format!("Switched to {}{score}: {}. The machine in the status bar to undo", zx::short_name(a.best), a.why())
}

/// What a tape's hardware options call for ([`option_plan`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OptionPlan {
    /// Turn on now (firm evidence at `switch_at`, the setting Auto).
    pub turn_on: Vec<zx::Peripheral>,
    /// Offer (from `ask_from`).
    pub offer: Vec<zx::Peripheral>,
}

/// Options that attach something (a light gun, an interface, the
/// printer): offered, never attached by themselves.
fn attaches(p: zx::Peripheral) -> bool {
    use zx::Peripheral::*;
    matches!(p, LightGun | DivMmc | Beta128 | Interface1 | Printer)
}

/// The Joystick setting for a joystick option.
fn joystick(p: zx::Peripheral) -> Joystick {
    match p {
        zx::Peripheral::Kempston => Joystick::Kempston,
        zx::Peripheral::Cursor => Joystick::Cursor,
        zx::Peripheral::Sinclair1 => Joystick::Sinclair1,
        zx::Peripheral::Sinclair2 => Joystick::Sinclair2,
        zx::Peripheral::Fuller => Joystick::Fuller,
        _ => Joystick::None,
    }
}

/// The user has chosen a joystick: arrow keys as a joystick, a pad of
/// their own, or gamepads as anything but the default Kempston.
fn joystick_chosen(cfg: &Config) -> bool {
    cfg.input.keyboard_joystick != Joystick::None || !cfg.input.gamepads.is_empty() || cfg.input.gamepad_default != Joystick::Kempston
}

/// `p` is on in the settings (a joystick: gamepads or the arrow keys act
/// as it).
pub fn option_on(cfg: &Config, p: zx::Peripheral) -> bool {
    use zx::Peripheral::*;
    match p {
        AyOn48k => cfg.machine.ay_on_48k,
        TurboSound => cfg.machine.turbosound,
        Specdrum => cfg.machine.specdrum,
        Covox => cfg.machine.covox,
        Ulaplus => cfg.machine.ulaplus,
        KempstonMouse => cfg.input.kempston_mouse,
        Issue2 => cfg.machine.issue2,
        LightGun => cfg.light_gun.is_some(),
        Kempston | Cursor | Sinclair1 | Sinclair2 | Fuller => {
            cfg.input.gamepad_default == joystick(p) || cfg.input.keyboard_joystick == joystick(p)
        }
        DivMmc => cfg.divmmc.enabled,
        Beta128 => cfg.beta.enabled,
        Interface1 => cfg.if1.enabled,
        Printer => cfg.printer.enabled,
    }
}

/// The hardware options of assessment `a` for a tape that runs on
/// `model`, by the `[tape]` setting: Never does nothing; Ask offers from
/// `ask_from`; Auto turns firm ones on from `switch_at` (never an
/// attachment) and offers the rest from `ask_from`. Options on already
/// are skipped (never switched off). A joystick: the strongest only, and
/// only while the user has chosen none (gamepads as the default Kempston,
/// the arrow keys as cursor keys); it sets what gamepads act as. The AY
/// for the 48K only on TZX or name evidence (the AY offer covers what the
/// test runs saw). `metadata_only`: only options with TZX or name evidence
/// (before the test runs).
pub fn option_plan(a: &zx::Assessment, tape: &TapeCfg, cfg: &Config, model: zx::Model, metadata_only: bool) -> OptionPlan {
    use zx::OptionReason::{HardwareUses, Name};
    let mut plan = OptionPlan::default();
    if tape.switch_machine == SwitchMachine::Never {
        return plan;
    }
    let mut joystick_done = joystick_chosen(cfg);
    for o in &a.options {
        let p = o.option;
        if o.confidence <= 0.0 || !p.applies_to(model) {
            continue;
        }
        if option_on(cfg, p) {
            // The strongest joystick is what gamepads act as already.
            joystick_done |= p.is_joystick();
            continue;
        }
        let metadata = o.evidence.iter().any(|e| e.weight > 0.0 && matches!(e.kind, HardwareUses | Name));
        if (metadata_only || p == zx::Peripheral::AyOn48k) && !metadata {
            continue;
        }
        if p.is_joystick() {
            if joystick_done {
                continue;
            }
            joystick_done = true;
        }
        let pct = o.confidence * 100.0;
        if tape.switch_machine == SwitchMachine::Auto && o.firm && !attaches(p) && pct >= tape.switch_at as f32 {
            plan.turn_on.push(p);
        } else if pct >= tape.ask_from as f32 {
            plan.offer.push(p);
        }
    }
    plan
}

/// The offer's text: "This game drives a Specdrum: turn it on? The game
/// wrote ... (a test run on a 128K)."
fn offer_text(a: &zx::Assessment, p: zx::Peripheral) -> String {
    let Some(o) = a.options.iter().find(|o| o.option == p) else { return String::new() };
    let why = o.why();
    let mut c = why.chars();
    let why = c.next().map_or(String::new(), |f| f.to_uppercase().collect::<String>() + c.as_str());
    format!("{} {why}.", o.offer())
}

/// What an assessment on the worker thread is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum JobKind {
    /// Machine choice for a tape about to load (it waits).
    Load,
    /// Detect (the tape is in the deck already): show, offer.
    Detect,
    /// The hardware options of a tape whose machine was explicit (it is
    /// loading already).
    Options,
}

/// An assessment on its way from the worker thread.
struct Job {
    name: String,
    data: Vec<u8>,
    kind: JobKind,
    rx: mpsc::Receiver<Result<zx::Assessment, String>>,
}

/// Machine choice's state in the app.
pub struct AutoModel {
    waker: crate::ui::Waker,
    job: Option<Job>,
    /// A tape waiting for the answer to the question.
    waiting: Option<(String, Vec<u8>)>,
    /// The last tape opened (for Detect): name, bytes, path.
    tape: Option<(String, Vec<u8>, Option<PathBuf>)>,
    /// The tape machine choice last switched for (its content hash).
    switched: Option<u64>,
    /// Tapes the user switched back from (to a 16K/48K): not switched
    /// again; the AY on the 48K is offered instead.
    declined: std::collections::HashSet<u64>,
}

fn hash(data: &[u8]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    data.hash(&mut h);
    h.finish()
}

impl AutoModel {
    pub fn new(waker: crate::ui::Waker) -> AutoModel {
        AutoModel { waker, job: None, waiting: None, tape: None, switched: None, declined: Default::default() }
    }

    /// Run `zx::assess` on a worker thread; `App::automodel_poll` picks the
    /// answer up.
    fn start(&mut self, name: String, data: Vec<u8>, known: zx::Known, budget: zx::Budget, kind: JobKind) {
        let (tx, rx) = mpsc::channel();
        let waker = self.waker.clone();
        let (n, d) = (name.clone(), data.clone());
        let spawned = std::thread::Builder::new().name("ferrite-machine-choice".into()).spawn(move || {
            let _ = tx.send(zx::assess(&n, &d, &known, budget));
            waker();
        });
        if spawned.is_ok() {
            self.job = Some(Job { name, data, kind, rx });
        }
    }
}

impl App {
    /// A file the user opened, about to load: machine choice takes it
    /// over when it is a tape and may switch (it loads once decided), else
    /// gives it back.
    pub(super) fn automodel_load(&mut self, name: String, data: Vec<u8>, path: Option<&Path>) -> Option<(String, Vec<u8>)> {
        let st = self.emu.status().clone();
        let known = zx::Known { current: Some(st.model), project: path.and_then(project_clue), library: None };
        let Ok(quick) = zx::assess(&name, &data, &known, zx::Budget::STATIC) else { return Some((name, data)) };
        if !quick.is_tape() {
            return Some((name, data));
        }
        self.automodel.job = None;
        self.automodel.waiting = None;
        self.automodel.switched = None;
        self.automodel.tape = Some((name.clone(), data.clone(), path.map(Path::to_path_buf)));
        self.ui.machine.busy = false;
        self.ui.machine.question = None;
        let why_not = blocked(&st).or_else(|| (!self.unsaved(super::Media::All).is_empty()).then_some("media are unsaved"));
        if why_not.is_some() || !switchable(st.model) {
            if let Some(w) = why_not {
                log::info!("machine choice: not now, {w}");
            }
            self.ui.machine.line = Some((name.clone(), quick));
            return Some((name, data));
        }
        if quick.explicit || self.cfg.tape.switch_machine == SwitchMachine::Never && quick.ay != zx::AyUse::Unknown {
            let back = self.automodel_apply(name.clone(), data.clone(), quick, false);
            // The machine is decided; the test runs still look for the
            // hardware options (not for a game project: it decides).
            if self.cfg.tape.switch_machine != SwitchMachine::Never && known.project.is_none() {
                self.automodel.start(name, data, known, zx::Budget::INTERACTIVE, JobKind::Options);
            }
            return back;
        }
        self.ui.machine.busy = true;
        self.automodel.start(name, data, known, zx::Budget::INTERACTIVE, JobKind::Load);
        None
    }

    /// A library play: its record decides (library_play applied it), so
    /// only the Machine line shows it.
    pub(super) fn automodel_note(&mut self, name: &str, data: &[u8], record: Option<zx::Model>) {
        let known = zx::Known { current: record, project: None, library: record };
        if let Ok(a) = zx::assess(name, data, &known, zx::Budget::STATIC)
            && a.is_tape()
        {
            self.automodel.tape = Some((name.to_string(), data.to_vec(), None));
            self.ui.machine.line = Some((name.to_string(), a));
        }
    }

    /// Every frame: an assessment that arrived is shown and acted on.
    pub(super) fn automodel_poll(&mut self) {
        let Some(job) = &self.automodel.job else { return };
        let result = match job.rx.try_recv() {
            Ok(r) => r,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => Err("the assessment stopped".into()),
        };
        let job = self.automodel.job.take().expect("a job");
        self.ui.machine.busy = false;
        match (result, job.kind) {
            (Ok(a), JobKind::Detect) => self.automodel_detected(&job.name, a),
            (Ok(a), JobKind::Options) => self.automodel_options_arrived(&job.name, a),
            (Ok(a), JobKind::Load) => {
                if let Some((name, data)) = self.automodel_apply(job.name, job.data, a, true) {
                    self.emu.send(Command::LoadFile { name, data });
                }
            }
            (Err(e), kind) => {
                log::warn!("machine choice for {}: {e}", job.name);
                if kind == JobKind::Load {
                    self.emu.send(Command::LoadFile { name: job.name, data: job.data });
                }
            }
        }
    }

    /// Act on an assessment (`late`: the status may have moved on while the
    /// trials ran: look again). Gives the tape back when it should load
    /// now as it is.
    fn automodel_apply(&mut self, name: String, data: Vec<u8>, a: zx::Assessment, late: bool) -> Option<(String, Vec<u8>)> {
        let st = self.emu.status().clone();
        self.ui.machine.line = Some((name.clone(), a.clone()));
        if late && blocked(&st).is_some() {
            return Some((name, data));
        }
        let mut cfg = self.cfg.tape.clone();
        if self.automodel.declined.contains(&hash(&data)) {
            cfg.switch_machine = SwitchMachine::Never;
        }
        // The hardware options first (on the machine the tape will run
        // on): the firm ones are turned on, the rest offered. Before the
        // test runs (an explicit machine), only what TZX or the name says.
        let first = plan(&a, &cfg, st.model, self.cfg.machine.ay_on_48k);
        let model = match &first {
            Plan::Switch { model, .. } => *model,
            _ => st.model,
        };
        let before_trials = a.trial.is_none() && a.probe.is_none();
        let mut offers = self.automodel_options(&a, model, before_trials);
        let machine = plan(&a, &cfg, st.model, self.cfg.machine.ay_on_48k);
        if matches!(machine, Plan::OfferAy | Plan::Ask { offer_ay: true, .. }) {
            offers.retain(|o| o.0 != zx::Peripheral::AyOn48k);
        }
        match machine {
            Plan::Load => {
                self.offer_options(&name, offers);
                Some((name, data))
            }
            Plan::Switch { model, message } => {
                self.switch_for_tape(model, crate::scope::Source::Detected(model_why(&a, model)));
                self.automodel.switched = Some(hash(&data));
                self.ui.toast(Level::Info, message);
                self.offer_options(&name, offers);
                Some((name, data))
            }
            Plan::Ask { model, offer_ay } => {
                self.ui.machine.question = Some(Question {
                    name: name.clone(),
                    switch_to: Some(model),
                    offer_ay,
                    options: offers,
                    text: a.summary(),
                    blocking: true,
                });
                self.automodel.waiting = Some((name, data));
                None
            }
            Plan::OfferAy => {
                let text = format!("{}. It stays on the {} (your setting or the evidence).", ay_text(&a), zx::short_name(st.model));
                self.ui.machine.question =
                    Some(Question { name: name.clone(), switch_to: None, offer_ay: true, options: offers, text, blocking: false });
                Some((name, data))
            }
        }
    }

    /// The hardware options of `a` on `model` ([`option_plan`] with the
    /// settings): turns the firm ones on (with a message), gives back the
    /// offers with their text.
    fn automodel_options(&mut self, a: &zx::Assessment, model: zx::Model, metadata_only: bool) -> Vec<(zx::Peripheral, String)> {
        let op = option_plan(a, &self.cfg.tape, &self.cfg, model, metadata_only);
        for p in &op.turn_on {
            let why = a.options.iter().find(|o| o.option == *p).map_or(String::new(), |o| o.why());
            self.turn_on_option(*p, crate::scope::Source::Detected(why.clone()));
            let msg = if p.is_joystick() {
                format!("Gamepads now act as a {}: {why}. Input settings to change it", p.name())
            } else {
                format!("Turned on the {} for this game: {why}. The machine in the status bar to undo", p.name())
            };
            self.ui.toast(Level::Info, msg);
        }
        op.offer.into_iter().map(|p| (p, offer_text(a, p))).collect()
    }

    /// Offer `offers` in the small window (added to a question that is
    /// open already).
    fn offer_options(&mut self, name: &str, offers: Vec<(zx::Peripheral, String)>) {
        if offers.is_empty() {
            return;
        }
        match &mut self.ui.machine.question {
            Some(q) => {
                for o in offers {
                    if !q.options.iter().any(|x| x.0 == o.0) {
                        q.options.push(o);
                    }
                }
            }
            None => {
                self.ui.machine.question = Some(Question {
                    name: name.to_string(),
                    switch_to: None,
                    offer_ay: false,
                    options: offers,
                    text: String::new(),
                    blocking: false,
                })
            }
        }
    }

    /// The options job's answer (the tape is loading already): the
    /// options it found, shown on the Machine line.
    fn automodel_options_arrived(&mut self, name: &str, a: zx::Assessment) {
        let st = self.emu.status().clone();
        // Never mid-recording or in netplay (both sides must match).
        if st.rzx.is_some() || st.net.is_some() {
            return;
        }
        let offers = self.automodel_options(&a, st.model, false);
        self.offer_options(name, offers);
        self.ui.machine.line = Some((name.to_string(), a));
    }

    /// Turn option `p` on for this game (the saved settings keep the
    /// user's value: `scope.rs`), or attach it; an interface without its
    /// ROM opens its panel instead.
    pub(super) fn turn_on_option(&mut self, p: zx::Peripheral, source: crate::scope::Source) {
        use crate::scope::{Setting as S, Value as V};
        use crate::ui::disks::DiskAction;
        use crate::ui::periph::PeriphAction;
        use zx::Peripheral::*;
        enum Then {
            Periph(PeriphAction),
            Disk(DiskAction),
        }
        let mut cfg = self.cfg.clone();
        let mut then = None;
        let setting = match p {
            AyOn48k => Some(S::AyOn48k),
            TurboSound => Some(S::TurboSound),
            Specdrum => Some(S::Specdrum),
            Covox => Some(S::Covox),
            Ulaplus => Some(S::Ulaplus),
            KempstonMouse => Some(S::KempstonMouse),
            Issue2 => Some(S::Issue2),
            _ => None,
        };
        if let Some(s) = setting {
            self.ui.scope.set(&mut cfg, s, V::Bool(true), source.clone());
        }
        match p {
            AyOn48k | TurboSound | Specdrum | Covox | Ulaplus | KempstonMouse | Issue2 => {}
            // What gamepads act as; the arrow keys stay as they are.
            Kempston | Cursor | Sinclair1 | Sinclair2 | Fuller => {
                self.ui.scope.set(&mut cfg, S::GamepadJoystick, V::Joystick(joystick(p)), source.clone())
            }
            LightGun => then = Some(Then::Periph(PeriphAction::LightGun(Some(zx::peripherals::LightGunKind::ALL[0])))),
            Printer => then = Some(Then::Periph(PeriphAction::AttachPrinter { alphacom: false })),
            Interface1 if cfg.if1.rom.is_some() => then = Some(Then::Periph(PeriphAction::AttachIf1)),
            Beta128 if cfg.beta.rom.is_some() => then = Some(Then::Disk(DiskAction::AttachBeta)),
            DivMmc if cfg.divmmc.firmware.is_some() => then = Some(Then::Disk(DiskAction::AttachDivmmc)),
            Interface1 => {
                self.ui.periph.if1_open = true;
                self.ui.toast(Level::Warning, "This game uses the Interface 1: choose its ROM first");
            }
            Beta128 => {
                self.ui.disks.beta_open = true;
                self.ui.toast(Level::Warning, "This game uses the Beta 128: choose a TR-DOS ROM first");
            }
            DivMmc => {
                self.ui.disks.divmmc_open = true;
                self.ui.toast(Level::Warning, "This game uses a DivMMC: choose its esxDOS firmware first");
            }
        }
        if cfg != self.cfg {
            self.apply_config(cfg);
        }
        let Some(then) = then else { return };
        let Some(w) = self.window.clone() else { return };
        let interface = matches!(p, Interface1 | Beta128 | DivMmc);
        match then {
            Then::Periph(a) => self.periph_action(&w, a),
            Then::Disk(a) => self.disk_action(&w, a),
        }
        // An interface changes the machine: load the tape again with it
        // (unless it is waiting for the question's answer).
        if interface
            && self.automodel.waiting.is_none()
            && let Some((name, data, _)) = self.automodel.tape.clone()
        {
            self.emu.send(Command::LoadFile { name, data });
        }
    }

    /// The machine for the tape: not saved as the machine in the settings
    /// (the Machine menu goes back). With the 128K tape mode on Auto the
    /// tape starts as `zx`'s rule decides (tape_start.rs: 128 BASIC when
    /// the tape needs it, else USR 0), as it does in the compatibility
    /// sweep (MACHINE_CHOICE.md, "How a tape starts on the 128K").
    /// Switch to `model` for the tape: for this game only (`scope.rs`; the
    /// start-up machine stays the user's).
    fn switch_for_tape(&mut self, model: zx::Model, source: crate::scope::Source) {
        self.emu.send(Command::SetModel(model));
        let mut cfg = self.cfg.clone();
        let id = crate::scope::Value::Model(model.id().to_string());
        self.ui.scope.set(&mut cfg, crate::scope::Setting::Model, id, source);
        self.apply_config(cfg);
    }

    /// The user chose a machine (Machine menu): back to a 16K/48K right
    /// after a switch for a tape means "not for this tape".
    pub(super) fn automodel_model_chosen(&mut self, m: zx::Model) {
        if let Some(h) = self.automodel.switched.take()
            && switchable(m)
        {
            self.automodel.declined.insert(h);
        }
    }

    pub(super) fn machine_answer(&mut self, answer: Answer) {
        let waiting = self.automodel.waiting.take();
        match answer {
            Answer::Switch(m) if waiting.is_some() => {
                self.switch_for_tape(m, crate::scope::Source::Accepted(format!("the tape is best on the {}", zx::short_name(m))));
                self.automodel.switched = waiting.as_ref().map(|w| hash(&w.1));
                self.ui.toast(Level::Info, format!("Switched to {}. The machine in the status bar to undo", zx::short_name(m)));
            }
            Answer::Switch(m) => {
                // Detect's offer: the tape is in the deck already; switch
                // and load it again.
                if let Some((name, data, _)) = self.automodel.tape.clone() {
                    let why = format!("detection found the tape best on the {}", zx::short_name(m));
                    self.switch_for_tape(m, crate::scope::Source::Accepted(why));
                    self.emu.send(Command::LoadFile { name, data });
                    self.ui.toast(Level::Info, format!("Switched to {}. The machine in the status bar to undo", zx::short_name(m)));
                }
            }
            Answer::AyOn48k => {
                let mut cfg = self.cfg.clone();
                let why = crate::scope::Source::Accepted("the game plays the AY".into());
                self.ui.scope.set(&mut cfg, crate::scope::Setting::AyOn48k, crate::scope::Value::Bool(true), why);
                self.apply_config(cfg);
                self.ui.toast(Level::Info, "The AY is on for this game (the machine in the status bar to undo)");
            }
            Answer::Option(p) => {
                // The question stays open for the rest (and the tape
                // waits while it does).
                self.automodel.waiting = waiting;
                self.turn_on_option(p, crate::scope::Source::Accepted(String::new()));
                let still = self.ui.machine.question.is_some();
                if !still && let Some((name, data)) = self.automodel.waiting.take() {
                    self.emu.send(Command::LoadFile { name, data });
                }
                return;
            }
            Answer::Keep => {}
        }
        if let Some((name, data)) = waiting {
            self.emu.send(Command::LoadFile { name, data });
        }
    }

    /// Machine > Detect machine for this tape: a full assessment (no time
    /// limit) of the tape last opened, shown in the Tape tab; a better
    /// machine is offered.
    pub(super) fn detect_machine(&mut self) {
        let Some((name, data, path)) = self.automodel.tape.clone() else {
            self.ui.toast(Level::Warning, "Open a tape first: Detect works on the tape last opened");
            return;
        };
        let st = self.emu.status().clone();
        let known = zx::Known { current: Some(st.model), project: path.as_deref().and_then(project_clue), library: None };
        self.ui.machine.busy = true;
        self.ui.open_tab(crate::config::TabId::Tape);
        self.automodel.start(name, data, known, zx::Budget::FULL, JobKind::Detect);
    }

    fn automodel_detected(&mut self, name: &str, a: zx::Assessment) {
        let st = self.emu.status().clone();
        self.ui.toast(Level::Info, format!("{name}: best on {}", a.summary()));
        let better = !switchable(a.best) && a.best != st.model;
        let ay = matches!(a.ay, zx::AyUse::Plays | zx::AyUse::Probes) && st.model == zx::Model::Spectrum48k && !self.cfg.machine.ay_on_48k;
        // Detect offers the options, whatever the setting; it turns none on.
        let ask = TapeCfg { switch_machine: SwitchMachine::Ask, ..self.cfg.tape.clone() };
        let mut options: Vec<(zx::Peripheral, String)> =
            option_plan(&a, &ask, &self.cfg, st.model, false).offer.into_iter().map(|p| (p, offer_text(&a, p))).collect();
        if ay {
            options.retain(|o| o.0 != zx::Peripheral::AyOn48k);
        }
        if better || ay || !options.is_empty() {
            self.ui.machine.question = Some(Question {
                name: name.to_string(),
                switch_to: better.then_some(a.best),
                offer_ay: ay,
                options,
                text: a.summary(),
                blocking: false,
            });
        }
        self.ui.machine.line = Some((name.to_string(), a));
    }
}

/// "The game played the AY sound chip in a test run" (for the AY offer).
fn ay_text(a: &zx::Assessment) -> &'static str {
    match a.ay {
        zx::AyUse::Plays => "This game played music on the AY sound chip in a test run",
        _ => "This game looks for the AY sound chip",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tape_cfg(mode: SwitchMachine) -> TapeCfg {
        TapeCfg { switch_machine: mode, ..TapeCfg::default() }
    }

    fn assessment(best: zx::Model, p: f32, certain: bool, ay: zx::AyUse) -> zx::Assessment {
        let mut a = zx::Assessment::new(best, p);
        a.certain = certain;
        a.ay = ay;
        a
    }

    #[test]
    fn plans_by_setting_and_score() {
        use zx::AyUse::*;
        use zx::Model::*;
        let auto = tape_cfg(SwitchMachine::Auto);
        let ask = tape_cfg(SwitchMachine::Ask);
        let never = tape_cfg(SwitchMachine::Never);
        let sure = assessment(Spectrum128k, 0.97, false, Plays);
        let middle = assessment(Spectrum128k, 0.75, false, Probes);
        let weak = assessment(Spectrum128k, 0.55, false, None);
        let k48 = assessment(Spectrum48k, 0.93, false, None);
        // Auto: switch from 90 %, ask from 60 %, else stay.
        assert!(matches!(plan(&sure, &auto, Spectrum48k, false), Plan::Switch { model: Spectrum128k, .. }));
        assert_eq!(plan(&middle, &auto, Spectrum48k, false), Plan::Ask { model: Spectrum128k, offer_ay: true });
        assert_eq!(plan(&middle, &auto, Spectrum48k, true), Plan::Ask { model: Spectrum128k, offer_ay: false });
        assert_eq!(plan(&weak, &auto, Spectrum48k, false), Plan::Load);
        assert_eq!(plan(&k48, &auto, Spectrum48k, false), Plan::Load);
        // The thresholds are settings.
        let eager = TapeCfg { switch_at: 70, ..auto.clone() };
        assert!(matches!(plan(&middle, &eager, Spectrum48k, false), Plan::Switch { .. }));
        // Not firm (paging code only): asked at most.
        let mut paging = sure.clone();
        paging.firm = false;
        assert!(matches!(plan(&paging, &auto, Spectrum48k, false), Plan::Ask { .. }));
        // Ask: always asks from ask_from; never: never switches, offers the AY.
        assert!(matches!(plan(&sure, &ask, Spectrum48k, false), Plan::Ask { .. }));
        assert_eq!(plan(&sure, &never, Spectrum48k, false), Plan::OfferAy);
        assert_eq!(plan(&sure, &never, Spectrum48k, true), Plan::Load, "the AY is on already");
        assert_eq!(plan(&weak, &never, Spectrum48k, false), Plan::Load, "no AY use");
        // A 48K game that drives the AY (48K + AY releases): the offer.
        assert_eq!(plan(&assessment(Spectrum48k, 0.7, false, Probes), &auto, Spectrum48k, false), Plan::OfferAy);
        // Certain metadata for the 48K (a project, hwtest): no offer either.
        assert_eq!(plan(&assessment(Spectrum48k, 1.0, true, Probes), &auto, Spectrum48k, false), Plan::Load);
        // Certain: switches without a score in the message.
        let tzx = assessment(Spectrum128k, 1.0, true, Unknown);
        match plan(&tzx, &auto, Spectrum16k, false) {
            Plan::Switch { model, message } => {
                assert_eq!(model, Spectrum128k);
                assert!(message.starts_with("Switched to 128K: ") && message.ends_with(". The machine in the status bar to undo"), "{message}");
            }
            p => panic!("{p:?}"),
        }
        // Only up from a 16K/48K: never from a 128K, a +3 or a TC2048.
        for m in [Spectrum128k, SpectrumPlus3, Pentagon128, TimexTc2048] {
            assert_eq!(plan(&sure, &auto, m, false), Plan::Load);
        }
        // A 16K title stays on the 48K.
        assert_eq!(plan(&assessment(Spectrum16k, 0.98, false, None), &auto, Spectrum48k, false), Plan::Load);
    }

    #[test]
    fn project_clues() {
        let games = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games");
        use zx::ClueReason::*;
        // Glimmerwood: best = "128k", its release tape and its build output.
        let best = Some(zx::Clue::Better(zx::Model::Spectrum128k, ProjectBest));
        assert_eq!(project_clue(&games.join("showcase/glimmerwood.tap")), best);
        assert_eq!(project_clue(&games.join("showcase/build/glimmerwood.tap")), best);
        // hwtest (no best): a veto; another file in the project: nothing.
        assert_eq!(project_clue(&games.join("hwtest/hwtest.tap")), Some(zx::Clue::Stay(ProjectRuns48k)));
        assert_eq!(project_clue(&games.join("showcase/other.tap")), None);
        assert_eq!(project_clue(Path::new("/nonexistent/game.tap")), None);
    }

    /// The whole path for the tapes of this repository, as the studio
    /// assesses them (static clues and the project; the trials only where
    /// nothing explicit decides).
    #[test]
    fn repository_tapes() {
        let games = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games");
        let auto = tape_cfg(SwitchMachine::Auto);
        let assess = |rel: &str| {
            let path = games.join(rel);
            let data = std::fs::read(&path).unwrap();
            let known = zx::Known { current: Some(zx::Model::Spectrum48k), project: project_clue(&path), library: None };
            zx::assess(&path.file_name().unwrap().to_string_lossy(), &data, &known, zx::Budget::FULL).unwrap()
        };
        // Glimmerwood's TAP (its project) and TZX (its hardware block): the 128K.
        for t in ["showcase/build/glimmerwood.tap", "showcase/glimmerwood.tzx"] {
            let a = assess(t);
            assert_eq!((a.best, a.certain), (zx::Model::Spectrum128k, true), "{t}: {a:?}");
            assert!(matches!(plan(&a, &auto, zx::Model::Spectrum48k, false), Plan::Switch { .. }), "{t}");
        }
        // Glimmerwood's TAP from a 48K: on the 128K it plays the AY (the
        // registers, not by ear), as the studio and --headless run it.
        let tap = games.join("showcase/build/glimmerwood.tap");
        let Plan::Switch { model, .. } = plan(&assess("showcase/build/glimmerwood.tap"), &auto, zx::Model::Spectrum48k, false)
        else {
            panic!("no switch")
        };
        let mut m = zx::Machine::new(model);
        m.set_options(zx::Options { tape_128_mode: zx::Tape128Mode::Basic128, ..crate::config::Config::default().machine_options() });
        m.set_frame_skip(true);
        m.load_file("glimmerwood.tap", &std::fs::read(&tap).unwrap()).unwrap();
        let mut audio = Vec::new();
        let mut audible = 0;
        for _ in 0..1500 {
            m.run_frame();
            m.take_audio(&mut audio);
            audio.clear();
            let r = m.ay_registers().expect("a 128K has the AY");
            audible += (0..3).any(|c| r[8 + c] & 0x1F != 0 && (r[7] >> c & 1 == 0 || r[7] >> (c + 3) & 1 == 0)) as u32;
        }
        assert_eq!(m.model(), zx::Model::Spectrum128k);
        assert!(audible > 500, "the AY played in {audible} of 1500 frames");
        // hwtest: its project keeps the 48K, whatever its code does.
        let a = assess("hwtest/hwtest.tap");
        assert_eq!((a.best, a.certain), (zx::Model::Spectrum48k, true));
        assert_eq!(plan(&a, &auto, zx::Model::Spectrum48k, false), Plan::Load);
    }

    /// The TOSEC tags (the name decides, 98 %), a plain tape (nothing
    /// found: it stays), a snapshot (not machine choice's business).
    #[test]
    fn tags_plain_tapes_and_snapshots() {
        use zx::Model::*;
        // A TAP with only a program header: nothing to find in it.
        let mut tap = vec![0x13, 0x00, 0x00, 0x00];
        tap.extend_from_slice(b"x         ");
        tap.extend_from_slice(&[1, 0, 0, 0x80, 0, 0x80, 0x00]);
        let auto = tape_cfg(SwitchMachine::Auto);
        let known = zx::Known { current: Some(Spectrum48k), ..zx::Known::default() };
        let at = |name: &str| zx::assess(name, &tap, &known, zx::Budget::FULL).unwrap();
        match plan(&at("Game (1988)(Pub)(48K-128K).tap"), &auto, Spectrum48k, false) {
            Plan::Switch { model, message } => {
                assert_eq!(model, Spectrum128k);
                assert!(message.contains("(98 % sure)") && message.contains("(48K-128K)"), "{message}");
            }
            p => panic!("{p:?}"),
        }
        assert!(matches!(plan(&at("Game (1990)(Pub)(+2A-+3).tap"), &auto, Spectrum16k, false), Plan::Switch { model: SpectrumPlus2A, .. }));
        let a = at("Game (1985)(Pub)(48K).tap");
        assert_eq!((a.best, a.explicit), (Spectrum48k, true), "the tag decides");
        assert!(a.trial.is_some() && a.options.is_empty(), "the test runs still look for options: {a:?}");
        assert_eq!(plan(&a, &auto, Spectrum48k, false), Plan::Load);
        let a = at("game.tap");
        assert_eq!((a.best, a.explicit, a.ay), (Spectrum48k, false, zx::AyUse::None), "{a:?}");
        assert_eq!(plan(&a, &auto, Spectrum48k, false), Plan::Load);
        let ask = tape_cfg(SwitchMachine::Ask);
        assert_eq!(plan(&a, &ask, Spectrum48k, false), Plan::Load, "nothing to ask about");
        let mut sna = vec![0u8; 49_179];
        sna[23] = 0xFF;
        assert!(!zx::assess("game.sna", &sna, &known, zx::Budget::STATIC).unwrap().is_tape());
    }

    /// The hardware options by setting: firm ones turned on, the rest
    /// offered; never an attachment by itself, never what is on already,
    /// one joystick and only when none is chosen.
    #[test]
    fn option_plans() {
        use zx::OptionReason::*;
        use zx::Peripheral::*;
        let hint = |option, confidence: f32, firm, kind| zx::OptionHint {
            option,
            confidence,
            firm,
            evidence: vec![zx::OptionEvidence { kind, detail: "seen".into(), weight: confidence }],
        };
        let mut a = zx::Assessment::new(zx::Model::Spectrum48k, 0.93);
        a.options = vec![
            hint(Specdrum, 0.95, true, PortsStrong),
            hint(KempstonMouse, 0.70, false, PortsWeak),
            hint(LightGun, 1.0, true, HardwareUses),
            hint(Kempston, 1.0, true, HardwareUses),
            hint(Sinclair1, 0.98, true, Name),
            hint(AyOn48k, 0.95, true, PortsStrong),
            hint(Ulaplus, 0.65, false, Code),
            hint(Covox, 0.0, false, HardwareNote),
        ];
        let cfg = Config::default();
        let m48 = zx::Model::Spectrum48k;
        // Gamepads act as a Kempston joystick by default: the strongest
        // joystick is there already, the Sinclair 1 is not chosen.
        let p = option_plan(&a, &tape_cfg(SwitchMachine::Auto), &cfg, m48, false);
        assert_eq!(p.turn_on, vec![Specdrum]);
        assert_eq!(p.offer, vec![KempstonMouse, LightGun, Ulaplus], "the AY seen in a run is the AY offer's business");
        let p = option_plan(&a, &tape_cfg(SwitchMachine::Ask), &cfg, m48, false);
        assert_eq!((p.turn_on, p.offer), (vec![], vec![Specdrum, KempstonMouse, LightGun, Ulaplus]));
        // A Sinclair 1 game: gamepads act as one (the user chose none).
        let mut sinclair = a.clone();
        sinclair.options.retain(|o| o.option != Kempston);
        let p = option_plan(&sinclair, &tape_cfg(SwitchMachine::Auto), &cfg, m48, false);
        assert_eq!(p.turn_on, vec![Specdrum, Sinclair1]);
        assert_eq!(option_plan(&a, &tape_cfg(SwitchMachine::Never), &cfg, m48, false), OptionPlan::default());
        // The thresholds are the machine's.
        let shy = TapeCfg { ask_from: 75, ..tape_cfg(SwitchMachine::Auto) };
        assert_eq!(option_plan(&a, &shy, &cfg, m48, false).offer, vec![LightGun]);
        // On already: left alone (never switched off); a joystick chosen.
        let mut on = cfg.clone();
        on.machine.specdrum = true;
        on.input.keyboard_joystick = Joystick::Cursor;
        let p = option_plan(&a, &tape_cfg(SwitchMachine::Auto), &on, m48, false);
        assert_eq!((p.turn_on, p.offer), (vec![], vec![KempstonMouse, LightGun, Ulaplus]));
        // The user's own joystick choice is left alone.
        let mut fuller = cfg.clone();
        fuller.input.gamepad_default = Joystick::Fuller;
        assert_eq!(option_plan(&sinclair, &tape_cfg(SwitchMachine::Auto), &fuller, m48, false).turn_on, vec![Specdrum]);
        // Before the test runs: TZX and name evidence only.
        let p = option_plan(&sinclair, &tape_cfg(SwitchMachine::Auto), &cfg, m48, true);
        assert_eq!((p.turn_on, p.offer), (vec![Sinclair1], vec![LightGun]));
        // The AY for the 48K and the Issue 2 keyboard: on a 16K/48K only.
        a.options = vec![hint(AyOn48k, 0.98, true, Name), hint(Issue2, 1.0, true, HardwareUses)];
        assert_eq!(option_plan(&a, &tape_cfg(SwitchMachine::Auto), &cfg, m48, false).turn_on, vec![AyOn48k, Issue2]);
        let m128 = zx::Model::Spectrum128k;
        assert_eq!(option_plan(&a, &tape_cfg(SwitchMachine::Auto), &cfg, m128, false), OptionPlan::default());
        // A game with no signals: nothing.
        assert_eq!(option_plan(&zx::Assessment::new(m48, 0.93), &tape_cfg(SwitchMachine::Auto), &cfg, m48, false), OptionPlan::default());
    }

    #[test]
    fn blocked_states() {
        let idle = Status { tape_would_start: true, ..Status::default() };
        assert_eq!(blocked(&idle), None);
        assert!(blocked(&Status { tape_would_start: false, ..idle.clone() }).is_some(), "a program runs");
        assert!(blocked(&Status { debug_stopped: true, ..idle.clone() }).is_some());
        let rzx = zx::RzxStatus { playing: false, recording: true, frame: 0, frames: 0, desyncs: 0 };
        assert!(blocked(&Status { rzx: Some(rzx), ..idle.clone() }).is_some());
    }

    /// Diagnostic (ignored): build hwtest, gauges and the Kit demos from
    /// their manifests, and without their `models` lines, and write the
    /// tapes to `FERRITE_OUT` as `project-file` and `project-old-file` (to
    /// compare hashes around the manifest change).
    #[test]
    #[ignore]
    fn build_project_tapes() {
        let Ok(out) = std::env::var("FERRITE_OUT") else { return };
        let projects = [
            ("hwtest", ferrite_games::hwtest::project()),
            ("gauges", ferrite_games::gauges::project()),
            ("demo", ferrite_games::demo::project()),
            ("demo-c", ferrite_games::demo::project_c()),
            ("demo-bas", ferrite_games::demo::project_bas()),
        ];
        for (name, p) in projects {
            let text = std::fs::read_to_string(p.dir.join("ferrite-game.toml")).unwrap();
            let old: String = text
                .lines()
                .filter(|l| !l.starts_with("models") && !l.starts_with("                            #"))
                .map(|l| format!("{l}\n"))
                .collect();
            for (tag, m) in [("", p.manifest()), ("old-", zx_pack::Manifest::parse(&old).map_err(|e| e.to_string()))] {
                let m = m.unwrap_or_else(|e| panic!("{name}: {e}"));
                let b = p.build(&m).unwrap_or_else(|e| panic!("{name}: {e}"));
                for f in &b.output.files {
                    std::fs::write(Path::new(&out).join(format!("{name}-{tag}{}", f.name)), &f.data).unwrap();
                }
            }
        }
    }
}

/// The evidence for `model` in `a`, the strongest first (two at most).
fn model_why(a: &zx::Assessment, model: zx::Model) -> String {
    let mut ev: Vec<&zx::Evidence> = a.evidence.iter().filter(|e| e.machine == model && e.weight > 0.0).collect();
    ev.sort_by(|x, y| y.weight.total_cmp(&x.weight));
    let v: Vec<&str> = ev.iter().take(2).map(|e| e.detail.as_str()).collect();
    if v.is_empty() { format!("the tape is best on the {}", zx::short_name(model)) } else { v.join("; ") }
}
