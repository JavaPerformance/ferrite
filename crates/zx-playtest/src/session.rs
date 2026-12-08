//! A playtest session: many runs on worker threads, their findings
//! grouped and ranked, a replay cut for the first examples of each group,
//! the clash heat map and the room coverage per machine.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Instant;

use serde::{Deserialize, Serialize};
use zx::Model;

use crate::detect::{Finding, Kind, Severity};
use crate::policy::Policy;
use crate::run::{Base, ReplayReq, RunOutput, RunSettings, RunSpec, load, run, run_seed};
use crate::target::Target;

/// What to run.
#[derive(Clone, Debug)]
pub struct Config {
    /// Runs on each machine.
    pub runs: usize,
    /// Minutes of play per run.
    pub minutes: f64,
    pub machines: Vec<Model>,
    /// Taken in turn by the runs of each machine.
    pub policies: Vec<Policy>,
    pub seed: u64,
    /// Worker threads (at most 4 by default: a light load on the desktop).
    pub threads: usize,
    /// Replays cut per group of findings.
    pub examples: usize,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            runs: 20,
            minutes: 2.0,
            machines: vec![Model::Spectrum48k],
            policies: Policy::ALL.to_vec(),
            seed: 1,
            threads: 4,
            examples: 3,
        }
    }
}

impl Config {
    /// Every run of the session, in order.
    pub fn specs(&self) -> Vec<RunSpec> {
        let mut v = Vec::new();
        let policies = if self.policies.is_empty() { vec![Policy::Random] } else { self.policies.clone() };
        for &model in &self.machines {
            for i in 0..self.runs {
                let index = v.len();
                v.push(RunSpec { index, model, policy: policies[i % policies.len()], seed: run_seed(self.seed, index) });
            }
        }
        v
    }
}

/// Where a session is.
#[derive(Clone, Debug, PartialEq)]
pub enum Phase {
    Loading,
    Running,
    Replays,
    Writing,
    Done,
}

/// Progress, for a bar.
#[derive(Clone, Debug)]
pub struct Progress {
    pub phase: Phase,
    pub done: usize,
    pub total: usize,
    /// Findings so far (distinct per run).
    pub findings: usize,
    /// The newest finished run, in words.
    pub last: String,
}

/// The session's results (findings.json).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Session {
    pub version: u32,
    pub target: String,
    pub file: String,
    pub machines: Vec<String>,
    pub policies: Vec<String>,
    pub runs_per_machine: usize,
    pub minutes: f64,
    pub seed: u64,
    pub threads: usize,
    /// Every run, in order.
    pub runs: Vec<RunRow>,
    /// Findings grouped, the most serious first.
    pub groups: Vec<Group>,
    pub heat: Vec<Heat>,
    pub coverage: Vec<Coverage>,
    pub stacks: Vec<StackRow>,
    /// Load errors, cancelled runs, determinism checks.
    pub notes: Vec<String>,
    /// Wall and CPU time of the runs, emulated time, and the speed.
    pub wall_s: f64,
    pub cpu_s: f64,
    pub emulated_s: f64,
    pub runs_per_min_per_thread: f64,
    /// Where the report, the pictures and the replays are.
    pub out_dir: Option<String>,
    pub cancelled: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct RunRow {
    pub index: usize,
    pub machine: String,
    pub policy: String,
    pub seed: String,
    pub frames: u64,
    pub outcome: String,
    pub verdict: String,
    pub findings: usize,
    pub overruns: u64,
    pub updates: u64,
    pub max_depth: u16,
    pub rooms_entered: usize,
    pub new_screens: u32,
    pub presses: usize,
    pub host_ms: u64,
}

/// Findings of one kind and key over the session.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Group {
    pub kind: String,
    pub title: String,
    pub key: String,
    pub severity: String,
    /// Runs it happened in, of how many.
    pub runs: usize,
    pub of_runs: usize,
    /// Times in all.
    pub count: u64,
    pub machines: Vec<String>,
    /// The first example's evidence.
    pub summary: String,
    pub examples: Vec<Example>,
    /// A write into code the program means (an instruction stores there
    /// by name, or it happens over and over in every run): self-modifying
    /// code, shown last.
    pub deliberate: bool,
}

impl Group {
    pub fn kind(&self) -> Option<Kind> {
        Kind::from_id(&self.kind)
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Example {
    pub run: usize,
    pub machine: String,
    pub policy: String,
    pub seed: String,
    /// Frames since the run began, and as m:ss.ss.
    pub frame: u64,
    pub time: String,
    pub count: u64,
    pub evidence: String,
    pub pc: Option<u16>,
    pub addr: Option<u16>,
    /// The replay file (relative to the session's directory), the frame
    /// of the moment inside it, and the run frame it starts at.
    pub replay: Option<String>,
    pub replay_at: u64,
    pub replay_start: u64,
    pub replay_error: Option<String>,
    /// The screen at the moment (a PNG beside the replay).
    #[serde(default)]
    pub shot: Option<String>,
    /// Who wrote (writes into code): "LD (HL),A at $8123 (stray+3), 0:12.34".
    pub writer: Option<String>,
}

/// The clash heat map of one machine: per cell, frames with clash.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Heat {
    pub machine: String,
    pub frames: u64,
    pub clash_frames: u64,
    pub cells: Vec<u32>,
    /// A screen of the game to show it over (6912 bytes, hex).
    pub screen: String,
}

/// Which rooms the runs of one machine entered.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Coverage {
    pub machine: String,
    pub names: Vec<String>,
    pub at: Vec<(i32, i32)>,
    pub present: Vec<bool>,
    /// The map's physics model: reachable (None: not worked out).
    pub reachable: Option<Vec<bool>>,
    /// Frames spent in each room, and runs that entered it.
    pub frames: Vec<u64>,
    pub runs: Vec<u32>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct StackRow {
    pub machine: String,
    pub window: Option<(u16, u16)>,
    pub max_depth: u16,
    pub run: usize,
}

fn time_of(frame: u64, hz: f64) -> String {
    let s = frame as f64 / hz;
    format!("{}:{:05.2}", (s / 60.0) as u64, s % 60.0)
}

fn hex(data: &[u8]) -> String {
    data.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn unhex(s: &str) -> Vec<u8> {
    (0..s.len() / 2).filter_map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).ok()).collect()
}

/// Run a session. Replays and the report go to `out` (created). `cancel`
/// stops handing out runs; the runs done are reported.
pub fn play(t: &Target, cfg: &Config, out: &Path, progress: &(dyn Fn(Progress) + Sync), cancel: &AtomicBool) -> Result<Session, String> {
    std::fs::create_dir_all(out.join("replays")).map_err(|e| format!("{}: {e}", out.display()))?;
    let t0 = Instant::now();
    let threads = cfg.threads.clamp(1, 16);
    progress(Progress { phase: Phase::Loading, done: 0, total: cfg.machines.len(), findings: 0, last: String::new() });
    let mut notes = Vec::new();
    let mut bases: HashMap<Model, Base> = HashMap::new();
    for &model in &cfg.machines {
        match load(t, model) {
            Ok(b) => {
                bases.insert(model, b);
            }
            Err(e) => notes.push(e),
        }
    }
    let specs: Vec<RunSpec> = cfg.specs().into_iter().filter(|s| bases.contains_key(&s.model)).collect();
    let total = specs.len();
    let rs = RunSettings { minutes: cfg.minutes };
    let next = AtomicUsize::new(0);
    let done = AtomicUsize::new(0);
    let found = AtomicUsize::new(0);
    let results: Mutex<Vec<Option<RunOutput>>> = Mutex::new(vec![None; total]);
    let cpu_ms = AtomicUsize::new(0);
    progress(Progress { phase: Phase::Running, done: 0, total, findings: 0, last: String::new() });
    std::thread::scope(|s| {
        for _ in 0..threads.min(total.max(1)) {
            s.spawn(|| {
                loop {
                    if cancel.load(Ordering::Relaxed) {
                        break;
                    }
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    if i >= total {
                        break;
                    }
                    let spec = specs[i];
                    let (o, _) = run(t, &bases[&spec.model], spec, rs, &[]);
                    cpu_ms.fetch_add(o.host_ms as usize, Ordering::Relaxed);
                    let n = o.findings.len();
                    let last = format!("{}: {} finding(s), {}", spec.describe(), n, o.outcome.name());
                    results.lock().unwrap()[i] = Some(o);
                    let d = done.fetch_add(1, Ordering::Relaxed) + 1;
                    let f = found.fetch_add(n, Ordering::Relaxed) + n;
                    progress(Progress { phase: Phase::Running, done: d, total, findings: f, last });
                }
            });
        }
    });
    let wall_runs = t0.elapsed().as_secs_f64();
    let outputs: Vec<RunOutput> = results.into_inner().unwrap().into_iter().flatten().collect();
    let cancelled = outputs.len() < total;
    if cancelled {
        notes.push(format!("Stopped after {} of {} runs", outputs.len(), total));
    }
    let mut session = aggregate(t, cfg, &bases, &outputs);
    session.notes.extend(notes);
    session.cancelled = cancelled;
    session.threads = threads;
    session.wall_s = wall_runs;
    session.cpu_s = cpu_ms.load(Ordering::Relaxed) as f64 / 1000.0;
    session.emulated_s = outputs.iter().map(|o| o.frames as f64 / o.spec.model.frame_hz()).sum();
    session.runs_per_min_per_thread = if session.cpu_s > 0.0 { outputs.len() as f64 / (session.cpu_s / 60.0) } else { 0.0 };
    session.out_dir = Some(out.display().to_string());

    // Replays for the examples: the runs are played again (they are
    // deterministic) up to a little after each moment.
    let reqs = replay_requests(t, &session, &outputs);
    let jobs: Vec<(usize, Vec<(usize, usize, ReplayReq)>)> = reqs.into_iter().collect();
    progress(Progress { phase: Phase::Replays, done: 0, total: jobs.len(), findings: 0, last: String::new() });
    let next = AtomicUsize::new(0);
    let done = AtomicUsize::new(0);
    type Made = Result<(String, u64, u64, Option<String>, Option<String>), String>;
    let made: Mutex<Vec<(usize, usize, Made)>> = Mutex::new(Vec::new());
    let mismatches: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let by_index: HashMap<usize, &RunOutput> = outputs.iter().map(|o| (o.spec.index, o)).collect();
    std::thread::scope(|s| {
        for _ in 0..threads.min(jobs.len().max(1)) {
            s.spawn(|| {
                loop {
                    let j = next.fetch_add(1, Ordering::Relaxed);
                    if j >= jobs.len() {
                        break;
                    }
                    let (ri, list) = &jobs[j];
                    let orig = by_index[ri];
                    let rq: Vec<ReplayReq> = list.iter().map(|(_, _, r)| r.clone()).collect();
                    let (again, replays) = run(t, &bases[&orig.spec.model], orig.spec, rs, &rq);
                    // Determinism: what the run found up to there, it finds again.
                    let stop = rq.iter().map(|r| r.frame).max().unwrap_or(0);
                    for f in orig.findings.iter().filter(|f| f.noted <= stop && !is_classifier(f.kind)) {
                        let same = again.findings.iter().any(|g| g.kind == f.kind && g.key == f.key && g.frame == f.frame);
                        if !same {
                            mismatches.lock().unwrap().push(format!(
                                "{} played again differently: {} {} at frame {}",
                                orig.spec.describe(),
                                f.kind.id(),
                                f.key,
                                f.frame
                            ));
                        }
                    }
                    let hz = orig.spec.model.frame_hz();
                    for ((gi, ei, _), r) in list.iter().zip(replays) {
                        let name = format!("{}-{}-run{}-{}.fzr", req_slug(&session.groups[*gi].kind), gi + 1, ri + 1, ei + 1);
                        let res = match (r.error, r.data.is_empty()) {
                            (Some(e), _) => Err(e),
                            (None, true) => Err("empty replay".into()),
                            (None, false) => std::fs::write(out.join("replays").join(&name), &r.data)
                                .map(|_| {
                                    let writer = r.writer.map(|(pc, f, text)| format!("{text} at {} ({})", t.symbolize(pc), time_of(f, hz)));
                                    let shot = r.screen.as_ref().and_then(|scr| {
                                        let png = name.replace(".fzr", ".png");
                                        crate::report::screen_image(scr).save_png(&out.join("replays").join(&png)).ok().map(|_| format!("replays/{png}"))
                                    });
                                    (format!("replays/{name}"), r.at, r.start, writer, shot)
                                })
                                .map_err(|e| e.to_string()),
                        };
                        made.lock().unwrap().push((*gi, *ei, res));
                    }
                    let d = done.fetch_add(1, Ordering::Relaxed) + 1;
                    progress(Progress { phase: Phase::Replays, done: d, total: jobs.len(), findings: 0, last: orig.spec.describe() });
                }
            });
        }
    });
    for (gi, ei, res) in made.into_inner().unwrap() {
        let g = &mut session.groups[gi];
        if ei == 0
            && let Ok((_, _, _, Some(w), _)) = &res
            && !g.deliberate
        {
            g.summary = format!("{}; written by {w}", g.summary);
        }
        let ex = &mut g.examples[ei];
        match res {
            Ok((path, at, start, writer, shot)) => {
                ex.replay = Some(path);
                ex.shot = shot;
                ex.replay_at = at;
                ex.replay_start = start;
                if let Some(w) = writer {
                    ex.evidence = format!("{}; written by {w}", ex.evidence);
                    ex.writer = Some(w);
                }
            }
            Err(e) => ex.replay_error = Some(e),
        }
    }
    let mut mm = mismatches.into_inner().unwrap();
    mm.sort();
    if mm.is_empty() {
        session.notes.push("Determinism: every run played again for its replays found the same things at the same frames".into());
    } else {
        session.notes.extend(mm);
    }
    progress(Progress { phase: Phase::Writing, done: 0, total: 1, findings: 0, last: String::new() });
    crate::report::write(&session, out).map_err(|e| format!("{}: {e}", out.display()))?;
    progress(Progress { phase: Phase::Done, done: 1, total: 1, findings: session.groups.len(), last: String::new() });
    Ok(session)
}

fn req_slug(kind: &str) -> String {
    kind.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').collect()
}

/// Found by the classifier at the end of a run (a run stopped early for
/// replays does not repeat them).
fn is_classifier(k: Kind) -> bool {
    matches!(k, Kind::Crash | Kind::Reset | Kind::Basic | Kind::Hang | Kind::NeedsKey | Kind::LateFrame | Kind::Clash | Kind::StackLeak)
}

/// Group, rank, add the session-wide findings (rooms never entered).
pub fn aggregate(t: &Target, cfg: &Config, bases: &HashMap<Model, Base>, outputs: &[RunOutput]) -> Session {
    let mut s = Session {
        version: 1,
        target: t.name.clone(),
        file: t.file_name.clone(),
        machines: cfg.machines.iter().map(|m| m.id().to_string()).collect(),
        policies: cfg.policies.iter().map(|p| p.id().to_string()).collect(),
        runs_per_machine: cfg.runs,
        minutes: cfg.minutes,
        seed: cfg.seed,
        threads: cfg.threads,
        ..Default::default()
    };
    for o in outputs {
        s.runs.push(RunRow {
            index: o.spec.index,
            machine: o.spec.model.id().to_string(),
            policy: o.spec.policy.id().to_string(),
            seed: format!("{:#018x}", o.spec.seed),
            frames: o.frames,
            outcome: o.outcome.id().to_string(),
            verdict: o.verdict.clone(),
            findings: o.findings.len(),
            overruns: o.overruns,
            updates: o.updates,
            max_depth: o.max_depth,
            rooms_entered: o.rooms.iter().filter(|&&f| f > 0).count(),
            new_screens: o.new_screens,
            presses: o.presses,
            host_ms: o.host_ms,
        });
    }
    // Groups: (kind, key) → the runs' findings, in run order.
    let mut groups: BTreeMap<(Kind, String), Vec<(&RunOutput, &Finding)>> = BTreeMap::new();
    for o in outputs {
        for f in &o.findings {
            groups.entry((f.kind, f.key.clone())).or_default().push((o, f));
        }
    }
    let n_runs = outputs.len();
    let mut smc: Vec<Group> = Vec::new();
    for ((kind, key), occ) in groups {
        let mut machines: Vec<String> = occ.iter().map(|(o, _)| o.spec.model.id().to_string()).collect();
        machines.dedup();
        machines.sort();
        machines.dedup();
        let count = occ.iter().map(|(_, f)| f.count).sum();
        // Self-modifying code: in every run that has it, over and over.
        // (Or rewritten 50 times and more in each run.)
        let deliberate = kind == Kind::CodeWrite && occ.iter().all(|(_, f)| f.deliberate || f.count >= 50);
        let examples = occ
            .iter()
            .take(cfg.examples.max(1))
            .map(|(o, f)| example(o, f))
            .collect::<Vec<_>>();
        let to = if deliberate { &mut smc } else { &mut s.groups };
        to.push(Group {
            kind: kind.id().into(),
            title: kind.title().into(),
            key,
            severity: if deliberate { Severity::Info } else { kind.severity() }.word().into(),
            runs: occ.len(),
            of_runs: n_runs,
            count,
            machines,
            summary: occ[0].1.evidence.clone(),
            examples,
            deliberate,
        });
    }
    // Many clash cells, many uninitialised reads: one group each (the
    // clash map shows the cells).
    for (kind, what) in [(Kind::Clash, "cells"), (Kind::UninitRead, "places")] {
        let n = s.groups.iter().filter(|g| g.kind == kind.id()).count();
        if n <= 3 {
            continue;
        }
        let mut gs: Vec<Group> = Vec::new();
        s.groups.retain(|g| {
            if g.kind == kind.id() {
                gs.push(g.clone());
                false
            } else {
                true
            }
        });
        gs.sort_by(|a, b| b.count.cmp(&a.count).then(b.runs.cmp(&a.runs)).then(a.key.cmp(&b.key)));
        let list: Vec<String> = gs.iter().take(8).map(|g| format!("{} ({} in {} runs)", g.key, g.count, g.runs)).collect();
        let mut machines: Vec<String> = gs.iter().flat_map(|g| g.machines.iter().cloned()).collect();
        machines.sort();
        machines.dedup();
        let more = if n > list.len() { format!(" and {} more", n - list.len()) } else { String::new() };
        let unit = if kind == Kind::Clash { "frames" } else { "reads" };
        s.groups.push(Group {
            kind: kind.id().into(),
            title: kind.title().into(),
            key: format!("{n} {what}"),
            severity: kind.severity().word().into(),
            runs: gs.iter().map(|g| g.runs).max().unwrap_or(0),
            of_runs: n_runs,
            count: gs.iter().map(|g| g.count).sum(),
            machines,
            summary: format!("the most ({unit}): {}{more}", list.join(", ")),
            examples: gs.iter().take(cfg.examples.max(1)).filter_map(|g| g.examples.first().cloned()).collect(),
            deliberate: false,
        });
    }
    // Self-modifying code, in one group: the places most rewritten first.
    if !smc.is_empty() {
        smc.sort_by(|a, b| b.count.cmp(&a.count).then(a.key.cmp(&b.key)));
        let n = smc.len();
        let names: Vec<&str> = smc.iter().take(8).map(|g| g.key.as_str()).collect();
        let mut machines: Vec<String> = smc.iter().flat_map(|g| g.machines.iter().cloned()).collect();
        machines.sort();
        machines.dedup();
        s.groups.push(Group {
            kind: Kind::CodeWrite.id().into(),
            title: "Self-modifying code".into(),
            key: format!("{n} place{}", if n == 1 { "" } else { "s" }),
            severity: Severity::Info.word().into(),
            runs: smc.iter().map(|g| g.runs).max().unwrap_or(0),
            of_runs: n_runs,
            count: smc.iter().map(|g| g.count).sum(),
            machines,
            summary: format!(
                "code rewritten while the game runs, over and over in every run that does it (looks deliberate): {}{}",
                names.join(", "),
                if n > names.len() { format!(" and {} more", n - names.len()) } else { String::new() }
            ),
            examples: smc[0].examples.iter().take(1).cloned().collect(),
            deliberate: true,
        });
    }
    // Rooms never entered, per machine.
    if let Some(w) = t.world.as_ref() {
        // Room → (machines, what each says, closest attempts, runs).
        type Unreached = (Vec<String>, Vec<String>, Vec<(u64, Example)>, usize);
        let mut unreached: BTreeMap<usize, Unreached> = BTreeMap::new();
        for &model in &cfg.machines {
            let outs: Vec<&RunOutput> = outputs.iter().filter(|o| o.spec.model == model).collect();
            if outs.is_empty() {
                continue;
            }
            let present = w.present(model);
            let mut frames = vec![0u64; w.len()];
            let mut runs = vec![0u32; w.len()];
            for o in &outs {
                for (r, &f) in o.rooms.iter().enumerate() {
                    frames[r] += f;
                    runs[r] += (f > 0) as u32;
                }
            }
            let reach = w.reach_on(model).cloned();
            s.coverage.push(Coverage {
                machine: model.id().into(),
                names: w.names.clone(),
                at: w.at.clone(),
                present: present.clone(),
                reachable: reach.clone(),
                frames: frames.clone(),
                runs: runs.clone(),
            });
            for r in 0..w.len() {
                if !present[r] || runs[r] > 0 {
                    continue;
                }
                let ways = w.ways_in(model, r);
                let ways_text: Vec<String> =
                    ways.iter().map(|&(from, d)| format!("{} ({})", w.names[from], zx_assets::map::DIRS[d])).collect();
                let model_says = match reach.as_ref().map(|v| v[r]) {
                    Some(true) => "the map's physics says a player can get there",
                    Some(false) => "the map's physics says no one can get there either",
                    None => "the map's physics was not worked out",
                };
                let text = format!(
                    "never entered in {} runs on the {}; {model_says}; ways in: {}",
                    outs.len(),
                    model.name(),
                    if ways_text.is_empty() { "none".into() } else { ways_text.join(", ") }
                );
                // The closest attempt: the longest stay in a room with a
                // way in.
                let mut best: Option<(&RunOutput, (usize, u64, u64))> = None;
                for o in &outs {
                    for v in &o.visits {
                        if ways.iter().any(|&(from, _)| from == v.0) && best.is_none_or(|(_, b)| v.2 - v.1 > b.2 - b.1) {
                            best = Some((o, *v));
                        }
                    }
                }
                let attempt = best.map(|(o, v)| {
                    let hz = o.spec.model.frame_hz();
                    let stay = v.2 - v.1;
                    let ex = Example {
                        run: o.spec.index,
                        machine: o.spec.model.id().into(),
                        policy: o.spec.policy.id().into(),
                        seed: format!("{:#018x}", o.spec.seed),
                        frame: v.1,
                        time: time_of(v.1, hz),
                        count: 1,
                        evidence: format!(
                            "closest attempt at {}: {} spent {} s in {} (a way in), from {}",
                            w.names[r],
                            o.spec.describe(),
                            (stay as f64 / hz).round(),
                            w.names[v.0],
                            time_of(v.1, hz)
                        ),
                        ..Default::default()
                    };
                    (stay, ex)
                });
                let e = unreached.entry(r).or_insert_with(|| (Vec::new(), Vec::new(), Vec::new(), 0));
                e.0.push(model.id().to_string());
                e.1.push(text);
                if let Some(a) = attempt {
                    e.2.push(a);
                }
                e.3 = e.3.max(outs.len());
            }
        }
        // One group per room (both machines in one); many rooms in one
        // group (the coverage map shows them).
        let mut groups: Vec<Group> = Vec::new();
        for (r, (machines, texts, mut attempts, n)) in unreached {
            attempts.sort_by(|a, b| b.0.cmp(&a.0));
            groups.push(Group {
                kind: Kind::UnreachedRoom.id().into(),
                title: Kind::UnreachedRoom.title().into(),
                key: w.names[r].clone(),
                severity: Kind::UnreachedRoom.severity().word().into(),
                runs: 0,
                of_runs: n,
                count: 0,
                machines,
                summary: texts.join("; "),
                examples: attempts.into_iter().take(1).map(|(_, e)| e).collect(),
                deliberate: false,
            });
        }
        if groups.len() > 5 {
            let names: Vec<String> = groups.iter().map(|g| format!("{} ({})", g.key, g.machines.join(", "))).collect();
            let mut machines: Vec<String> = groups.iter().flat_map(|g| g.machines.iter().cloned()).collect();
            machines.sort();
            machines.dedup();
            let mut ex: Vec<Example> = groups.iter().filter_map(|g| g.examples.first().cloned()).collect();
            ex.sort_by(|a, b| a.run.cmp(&b.run).then(a.frame.cmp(&b.frame)));
            ex.truncate(cfg.examples.max(1));
            let of = groups.iter().map(|g| g.of_runs).max().unwrap_or(0);
            groups = vec![Group {
                kind: Kind::UnreachedRoom.id().into(),
                title: Kind::UnreachedRoom.title().into(),
                key: format!("{} rooms", names.len()),
                severity: Kind::UnreachedRoom.severity().word().into(),
                runs: 0,
                of_runs: of,
                count: 0,
                machines,
                summary: format!("never entered: {}; the room map shows where the runs went", names.join(", ")),
                examples: ex,
                deliberate: false,
            }];
        }
        s.groups.extend(groups);
    }
    // Heat maps and stacks per machine.
    for &model in &cfg.machines {
        let outs: Vec<&RunOutput> = outputs.iter().filter(|o| o.spec.model == model).collect();
        if outs.is_empty() {
            continue;
        }
        let mut cells = vec![0u32; 768];
        for o in &outs {
            for (c, &h) in o.heat.iter().enumerate() {
                cells[c] += h;
            }
        }
        let screen = bases.get(&model).map(|b| hex(&b.screen)).unwrap_or_default();
        s.heat.push(Heat {
            machine: model.id().into(),
            frames: outs.iter().map(|o| o.frames).sum(),
            clash_frames: outs.iter().map(|o| o.clash_frames).sum(),
            cells,
            screen,
        });
        if let Some(deep) = outs.iter().max_by_key(|o| (o.max_depth, std::cmp::Reverse(o.spec.index))) {
            s.stacks.push(StackRow { machine: model.id().into(), window: deep.stack, max_depth: deep.max_depth, run: deep.spec.index });
        }
    }
    // Rank: errors first; then by the share of runs, then times.
    let sev = |g: &Group| match g.severity.as_str() {
        "error" => 0,
        "warning" => 1,
        _ => 2,
    };
    s.groups.sort_by(|a, b| {
        sev(a)
            .cmp(&sev(b))
            .then(a.deliberate.cmp(&b.deliberate))
            .then(b.runs.cmp(&a.runs))
            .then(b.count.cmp(&a.count))
            .then(a.kind.cmp(&b.kind))
            .then(a.key.cmp(&b.key))
    });
    s
}

fn example(o: &RunOutput, f: &Finding) -> Example {
    let hz = o.spec.model.frame_hz();
    Example {
        run: o.spec.index,
        machine: o.spec.model.id().into(),
        policy: o.spec.policy.id().into(),
        seed: format!("{:#018x}", o.spec.seed),
        frame: f.frame,
        time: time_of(f.frame, hz),
        count: f.count,
        evidence: f.evidence.clone(),
        pc: f.pc,
        addr: f.addr,
        ..Default::default()
    }
}

/// Replays to cut, per run: (group, example, request).
fn replay_requests(_t: &Target, s: &Session, outputs: &[RunOutput]) -> BTreeMap<usize, Vec<(usize, usize, ReplayReq)>> {
    let mut by_run: BTreeMap<usize, Vec<(usize, usize, ReplayReq)>> = BTreeMap::new();
    let ran: std::collections::HashSet<usize> = outputs.iter().map(|o| o.spec.index).collect();
    for (gi, g) in s.groups.iter().enumerate() {
        let kind = g.kind();
        for (ei, e) in g.examples.iter().enumerate() {
            if !ran.contains(&e.run) {
                continue;
            }
            let (before, after) = match kind {
                Some(Kind::UnreachedRoom) => (2.0, 20.0),
                Some(Kind::Hang) => (5.0, 3.0),
                _ => (5.0, 1.0),
            };
            let req = ReplayReq {
                frame: e.frame,
                before_s: before,
                after_s: after,
                label: format!("{}: {}", g.title, g.key),
                who_wrote: (kind == Some(Kind::CodeWrite) || kind == Some(Kind::CodeRange)).then_some(e.addr).flatten(),
                race_line: (kind == Some(Kind::BeamRace)).then_some(e.addr).flatten(),
            };
            by_run.entry(e.run).or_default().push((gi, ei, req));
        }
    }
    by_run
}

/// Read a session back (findings.json).
pub fn read(path: &Path) -> Result<Session, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
}

/// The newest session under `dir` (a session's directory, or a folder of
/// them): its findings.json.
pub fn latest(dir: &Path) -> Option<PathBuf> {
    let direct = dir.join("findings.json");
    if direct.is_file() {
        return Some(direct);
    }
    let mut best: Option<(std::time::SystemTime, PathBuf)> = None;
    for e in std::fs::read_dir(dir).ok()?.flatten() {
        let p = e.path().join("findings.json");
        if let Ok(md) = std::fs::metadata(&p)
            && let Ok(t) = md.modified()
            && best.as_ref().is_none_or(|(b, _)| t > *b)
        {
            best = Some((t, p));
        }
    }
    best.map(|(_, p)| p)
}
