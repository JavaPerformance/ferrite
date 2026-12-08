//! "Play it and tell me" (docs/studio/S8.md): the play report.
//!
//! The robot players of the playtester (S5) play the game with seeded
//! runs; the report gathers, deterministically:
//!
//! * **from the S5 session:** the findings (crashes, resets, hangs,
//!   overruns, stack, writes into code), the clash heat map, the rooms
//!   entered and never entered;
//! * **from watch runs** (the same seeds and policies, played again with
//!   the game's variables read every frame from the build's debug info,
//!   and the performance recording of S1 on): time to first death, deaths
//!   per area, difficulty over time (deaths and score per half minute),
//!   the overruns and the routines their time went to.
//!
//! The same seed gives the same report, byte for byte. A model may add
//! one paragraph, the player's view ([`Report::players_view`]); without
//! one the report is complete but for that paragraph.

mod text;

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::atomic::AtomicBool;

use serde::Serialize;
use zx::{Machine, Model, PerfConfig};
use zx_playtest::policy::{Player, View};
use zx_playtest::run::{Base, RunSpec, load, machine_for};
use zx_playtest::session::{Config, Session};
use zx_playtest::target::Target;
use zx_sweep::recorder::Recorder;
use zx_sweep::run::{Media, Settings};
use zxc_debug::{Addr, DebugInfo, Location, Type};

/// A game variable the report watches.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Var {
    pub name: String,
    pub addr: u16,
    pub size: u32,
    /// Binary-coded decimal digits, most significant byte first (the
    /// Kit's scores).
    pub bcd: bool,
}

impl Var {
    fn read(&self, m: &Machine) -> u64 {
        let n = self.size.clamp(1, 4) as u16;
        if self.bcd {
            let mut v = 0u64;
            for i in 0..self.size.min(8) as u16 {
                let b = m.peek(self.addr.wrapping_add(i));
                v = v * 100 + ((b >> 4) as u64 % 10) * 10 + (b & 15) as u64 % 10;
            }
            return v;
        }
        (0..n).fold(0u64, |acc, i| acc | (m.peek(self.addr.wrapping_add(i)) as u64) << (8 * i))
    }
}

/// What the report reads from the game, found by name in the debug info.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Watch {
    /// A decrease is a death.
    pub lives: Option<Var>,
    /// The level, round, wave or room: where deaths happen.
    pub area: Option<Var>,
    pub score: Option<Var>,
}

const LIVES: [&str; 6] = ["lives", "lifes", "player_lives", "men", "ships", "lives_left"];
const AREA: [&str; 9] = ["round_no", "round", "level", "wave", "stage", "room_cur", "room", "area", "zone"];
const SCORE: [&str; 2] = ["score", "player_score"];

impl Watch {
    /// The game's variables by their usual names (static variables of a C
    /// or BASIC build, `;@ var` declarations of asm).
    pub fn from_debug(d: &DebugInfo) -> Watch {
        let find = |names: &[&str]| -> Option<Var> {
            for n in names {
                for v in d.variables.iter().filter(|v| v.name == *n) {
                    let Some(Location::Static(a)) = v.locs.iter().map(|l| l.loc.clone()).find(|l| matches!(l, Location::Static(_))) else {
                        continue;
                    };
                    let size = d.size_of(v.ty);
                    if size == 0 || size > 8 {
                        continue;
                    }
                    // An array of bytes named score: BCD digits (the Kit).
                    let bcd = matches!(&d.types[v.ty as usize], Type::Array { .. }) && size > 1;
                    return Some(Var { name: v.name.clone(), addr: a.addr, size, bcd });
                }
            }
            None
        };
        Watch { lives: find(&LIVES), area: find(&AREA), score: find(&SCORE) }
    }
}

/// A death in a watch run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Death {
    /// Frames of play before it.
    pub frame: u64,
    /// The area then.
    pub area: Option<u64>,
}

/// One watch run.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RunWatch {
    pub index: usize,
    pub machine: String,
    pub policy: String,
    pub seed: String,
    /// Frames of play.
    pub frames: u64,
    pub deaths: Vec<Death>,
    pub best_score: Option<u64>,
    /// The highest area reached.
    pub max_area: Option<u64>,
    /// Score at the end of each half minute.
    pub score_at: Vec<u64>,
    /// Updates that overran (the Kit's counter), and updates.
    pub overruns: u64,
}

/// T-states of the frames with overruns, by routine.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Causes {
    /// Frames sampled (the overrunning update's frames).
    pub frames: u64,
    pub total_t: u64,
    /// (routine, busy T-states), most first.
    pub routines: Vec<(String, u64)>,
}

/// The play report.
#[derive(Clone, Debug, Serialize)]
pub struct Report {
    pub game: String,
    pub file: String,
    pub machines: Vec<String>,
    pub policies: Vec<String>,
    pub runs_per_machine: usize,
    pub minutes: f64,
    pub seed: u64,
    pub watch: Watch,
    pub runs: Vec<RunWatch>,
    /// The S5 session (its timings are not part of the report text).
    pub session: Session,
    pub causes: Causes,
    /// One paragraph a model may add: how the game feels to play.
    pub players_view: Option<String>,
}

/// Seconds of play per difficulty window.
pub const WINDOW_S: f64 = 30.0;

/// Play the report's runs: the S5 session (written to `out`/playtest:
/// its findings, replays and pictures) and the watch runs.
pub fn play(t: &Target, debug: Option<&DebugInfo>, cfg: &Config, out: &Path) -> Result<Report, String> {
    let cancel = AtomicBool::new(false);
    let session = zx_playtest::session::play(t, cfg, &out.join("playtest"), &|_| {}, &cancel)?;
    let watch = debug.map(Watch::from_debug).unwrap_or_default();
    let names = debug.map(Names::of).unwrap_or_default();
    let mut bases: HashMap<Model, Base> = HashMap::new();
    let mut runs = Vec::new();
    let mut causes: BTreeMap<String, u64> = BTreeMap::new();
    let mut cause_frames = 0u64;
    for spec in cfg.specs() {
        if let std::collections::hash_map::Entry::Vacant(e) = bases.entry(spec.model) {
            e.insert(load(t, spec.model)?);
        }
        let base = &bases[&spec.model];
        let (w, c, n) = watch_run(t, base, spec, cfg.minutes, &watch, &names);
        for (k, v) in c {
            *causes.entry(k).or_default() += v;
        }
        cause_frames += n;
        runs.push(w);
    }
    let total_t = causes.values().sum();
    let mut routines: Vec<(String, u64)> = causes.into_iter().collect();
    routines.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    routines.truncate(8);
    Ok(Report {
        game: t.name.clone(),
        file: t.file_name.clone(),
        machines: cfg.machines.iter().map(|m| m.name().to_string()).collect(),
        policies: cfg.policies.iter().map(|p| p.id().to_string()).collect(),
        runs_per_machine: cfg.runs,
        minutes: cfg.minutes,
        seed: cfg.seed,
        watch,
        runs,
        session,
        causes: Causes { frames: cause_frames, total_t, routines },
        players_view: None,
    })
}

/// Routine names by address (the build's functions, else its code
/// symbols).
#[derive(Clone, Debug, Default)]
struct Names(Vec<(u16, u16, String)>);

impl Names {
    fn of(d: &DebugInfo) -> Names {
        let mut v: Vec<(u16, u16, String)> = Vec::new();
        for f in &d.functions {
            for &(s, n) in &f.ranges {
                if s.page == 0 {
                    v.push((s.addr, s.addr.saturating_add(n), f.name.clone()));
                }
            }
        }
        v.sort();
        Names(v)
    }

    fn name(&self, pc: u16) -> String {
        if pc < 0x4000 {
            return "the ROM".into();
        }
        let i = self.0.partition_point(|(s, _, _)| *s <= pc);
        match i.checked_sub(1).map(|i| &self.0[i]) {
            Some((s, e, n)) if pc >= *s && pc < *e => n.clone(),
            _ => format!("${:02X}00", pc >> 8),
        }
    }
}

/// One run with the game's variables watched (the same frames as the S5
/// run of the same spec, for the policies that do not use the S5
/// detectors' new-screen hint).
fn watch_run(t: &Target, base: &Base, spec: RunSpec, minutes: f64, w: &Watch, names: &Names) -> (RunWatch, BTreeMap<String, u64>, u64) {
    let model = spec.model;
    let hz = model.frame_hz();
    let mut m = machine_for(model);
    let _ = m.load_file(&t.file_name, &t.data);
    let _ = m.load_state(&base.state);
    let _ = m.load_extras(&base.extras);
    m.set_perf(Some(PerfConfig::default()));
    let s = Settings { play_s: minutes * 60.0, shots_at: Vec::new(), host_cap_s: 1e9, ..Settings::default() };
    let mut rec = Recorder::new(&mut m, Media::Snapshot, &s);
    let mut player = Player::new(spec.policy, spec.seed, model, base.kit, t.world.as_ref());
    let overrun_at = base.kit.and_then(|k| k.overruns);
    let word = |m: &Machine, a: u16| m.peek(a) as u64 | (m.peek(a.wrapping_add(1)) as u64) << 8;
    let mut lives = w.lives.as_ref().map(|v| v.read(&m));
    let mut overruns = overrun_at.map(|a| word(&m, a));
    let mut run = RunWatch {
        index: spec.index,
        machine: model.name().to_string(),
        policy: spec.policy.id().to_string(),
        seed: format!("{:#x}", spec.seed),
        frames: 0,
        deaths: Vec::new(),
        best_score: None,
        max_area: None,
        score_at: Vec::new(),
        overruns: 0,
    };
    let window = (WINDOW_S * hz).round() as u64;
    let mut causes: BTreeMap<String, u64> = BTreeMap::new();
    let mut cause_frames = 0u64;
    let mut prev: BTreeMap<String, u64> = BTreeMap::new();
    let mut playing = false;
    loop {
        let turn = rec.before_frame(&mut m);
        if turn.play {
            playing = true;
            if player.step(&mut m, turn, &View::default()) {
                rec.pressed(turn);
            }
        } else if playing {
            player.release(&mut m);
            playing = false;
        }
        m.run_frame();
        let frame = rec.frame() + 1;
        // Where this frame's time went.
        let mut here: BTreeMap<String, u64> = BTreeMap::new();
        for pf in m.take_perf_frames() {
            for b in pf.bins.iter().filter(|b| b.has_pc && b.busy > 0) {
                *here.entry(names.name(b.pc)).or_default() += b.busy as u64;
            }
        }
        if playing || turn.play {
            if let Some(v) = &w.lives {
                let now = v.read(&m);
                if lives.is_some_and(|l| now < l) {
                    run.deaths.push(Death { frame: run.frames, area: w.area.as_ref().map(|a| a.read(&m)) });
                }
                lives = Some(now);
            }
            if let Some(a) = &w.area {
                let v = a.read(&m);
                run.max_area = Some(run.max_area.map_or(v, |x| x.max(v)));
            }
            if let Some(sv) = &w.score {
                let v = sv.read(&m);
                run.best_score = Some(run.best_score.map_or(v, |x| x.max(v)));
                if run.frames > 0 && run.frames.is_multiple_of(window) {
                    run.score_at.push(v);
                }
            }
            if let (Some(a), Some(o)) = (overrun_at, overruns) {
                let now = word(&m, a);
                if now > o && now - o < 100 {
                    run.overruns += now - o;
                    // The overrunning update's frames: this one and the one before.
                    for (k, v) in here.iter().chain(prev.iter()) {
                        *causes.entry(k.clone()).or_default() += v;
                    }
                    cause_frames += 2;
                }
                overruns = Some(now);
            }
            run.frames += 1;
        }
        prev = here;
        if rec.after_frame(&mut m, &mut None) || frame > (minutes * 60.0 * hz) as u64 * 4 {
            break;
        }
    }
    player.release(&mut m);
    m.set_perf(None);
    // The last, shorter window's score.
    if let Some(sv) = &w.score
        && !run.frames.is_multiple_of(window)
    {
        run.score_at.push(sv.read(&m));
    }
    (run, causes, cause_frames)
}

impl Report {
    /// The report as Markdown (deterministic for a seed).
    pub fn markdown(&self) -> String {
        text::markdown(self)
    }

    /// Write `report.md` (and `report.json`) into `dir`.
    pub fn write(&self, dir: &Path) -> std::io::Result<std::path::PathBuf> {
        std::fs::create_dir_all(dir)?;
        let p = dir.join("report.md");
        std::fs::write(&p, self.markdown())?;
        let mut j = serde_json::to_value(self).map_err(std::io::Error::other)?;
        // Host timings are not part of the deterministic record.
        if let Some(s) = j.get_mut("session").and_then(|s| s.as_object_mut()) {
            for k in ["wall_s", "cpu_s", "runs_per_min_per_thread", "out_dir"] {
                s.remove(k);
            }
            if let Some(runs) = s.get_mut("runs").and_then(|r| r.as_array_mut()) {
                for r in runs {
                    if let Some(o) = r.as_object_mut() {
                        o.remove("host_ms");
                    }
                }
            }
        }
        std::fs::write(dir.join("report.json"), serde_json::to_string_pretty(&j).map_err(std::io::Error::other)?)?;
        Ok(p)
    }
}

/// Put a player's-view paragraph into a written report (replacing an
/// earlier one).
pub fn set_players_view(md: &str, paragraph: &str) -> String {
    let p = paragraph.trim();
    let start = md.find(text::VIEW_HEAD);
    let body = format!("{}\n\n{p}\n\n", text::VIEW_HEAD);
    match start {
        Some(i) => {
            let rest = &md[i + text::VIEW_HEAD.len()..];
            let end = rest.find("\n## ").map(|j| i + text::VIEW_HEAD.len() + j + 1).unwrap_or(md.len());
            format!("{}{body}{}", &md[..i], &md[end..])
        }
        None => format!("{md}\n{body}"),
    }
}

/// The address of a variable, for callers.
pub fn static_addr(d: &DebugInfo, name: &str) -> Option<u16> {
    d.variables.iter().find(|v| v.name == name).and_then(|v| {
        v.locs.iter().find_map(|l| match l.loc {
            Location::Static(Addr { addr, .. }) => Some(addr),
            _ => None,
        })
    })
}
