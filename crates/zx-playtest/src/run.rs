//! One run: the game from its loaded state, a policy playing it for some
//! minutes with the detectors watching, the sweep's classifier on the
//! end; and, when asked, `.fzr` replays cut from the run's history around
//! findings.

use std::sync::Arc;
use std::time::Instant;

use zx::{Machine, MachineExtras, Model, Options};
use zx_history::{History, MarkKind, Origin, Pos, SearchKind};
use zx_sweep::classify::{Outcome, classify_trace};
use zx_sweep::recorder::Recorder;
use zx_sweep::run::{Media, Settings, TapePolicy, media_of};

use crate::detect::{Detectors, Finding, Kind, Visit};
use crate::policy::{Player, Policy, View};
use crate::target::{Kit, Target};

/// A machine as the studio sets it up (the sweep's defaults): ROM-trap
/// fast loading, edge acceleration, the studio's 128K tape start, no
/// tape sound.
pub fn machine_for(model: Model) -> Machine {
    let mut m = Machine::new(model);
    m.set_options(Options {
        tape_sound: false,
        tape_128_mode: TapePolicy::STUDIO.mode(model),
        tape_fast_load: true,
        tape_accelerate: true,
        ..Default::default()
    });
    m.set_frame_skip(true);
    m
}

/// The game loaded on one machine: every run starts from here.
#[derive(Clone)]
pub struct Base {
    pub model: Model,
    pub state: Vec<u8>,
    pub extras: MachineExtras,
    /// Bytes the program has (its image) or wrote since its tape started
    /// (one bit each): for uninitialised reads; None when not known.
    pub init: Option<Vec<u64>>,
    /// Frames the load took.
    pub load_frames: u64,
    pub kit: Option<Kit>,
    /// The screen when play begins.
    pub screen: Vec<u8>,
}

/// Load `t` on `model` (tapes: until the tape has stopped for 4 s, as the
/// sweep does).
pub fn load(t: &Target, model: Model) -> Result<Base, String> {
    let mut m = machine_for(model);
    m.load_file(&t.file_name, &t.data)?;
    let media = media_of(&t.file_name);
    let mut load_frames = 0;
    let mut init: Option<Vec<u64>> = (!t.image.is_empty()).then(|| vec![0u64; 1024]);
    if media == Media::Tape {
        let hz = model.frame_hz();
        let s = Settings { play_s: 1.0 / hz, shots_at: Vec::new(), ..Settings::default() };
        let mut rec = Recorder::new(&mut m, Media::Tape, &s);
        // A "press a key to load" screen gets the sweep's bot.
        let mut bot = zx_sweep::bot::Bot::new(0x5EED);
        if init.is_some() {
            m.set_access_tracking(true);
        }
        loop {
            let turn = rec.before_frame(&mut m);
            if turn.play && bot.step(&mut m, turn.frame, turn.still) {
                rec.pressed(turn);
            }
            m.run_frame();
            if let Some(bits) = init.as_mut() {
                let map = m.take_access_map();
                if rec.trace().tape_started.is_some() {
                    for (a, v) in map.iter().enumerate() {
                        if v & 2 != 0 {
                            bits[a >> 6] |= 1 << (a & 63);
                        }
                    }
                }
            }
            if rec.after_frame(&mut m, &mut None) {
                break;
            }
        }
        bot.release(&mut m);
        m.set_access_tracking(false);
        let tr = rec.trace();
        if tr.load_end.is_none() {
            return Err(format!(
                "{} did not finish loading on the {} ({:.0} s)",
                t.file_name,
                model.name(),
                tr.frames as f64 / hz
            ));
        }
        load_frames = tr.load_end.unwrap_or(0);
    }
    if let Some(bits) = init.as_mut() {
        for (a, data) in &t.image {
            for i in 0..data.len() {
                let x = *a as usize + i;
                if x < 65536 {
                    bits[x >> 6] |= 1 << (x & 63);
                }
            }
        }
        // The screen and the system variables count as set.
        for x in 0x4000..0x5D00usize {
            bits[x >> 6] |= 1 << (x & 63);
        }
    }
    let kit = Kit::resolve(t, &m);
    Ok(Base { model, state: m.save_state(), extras: m.save_extras(), init, load_frames, kit, screen: m.save_screen() })
}

/// Which run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RunSpec {
    pub index: usize,
    pub model: Model,
    pub policy: Policy,
    pub seed: u64,
}

impl RunSpec {
    /// "run 7 (48K, explorer, seed 0x...)".
    pub fn describe(&self) -> String {
        format!("run {} ({}, {}, seed {:#x})", self.index + 1, self.model.name(), self.policy.id(), self.seed)
    }
}

/// What one run found.
#[derive(Clone, Debug)]
pub struct RunOutput {
    pub spec: RunSpec,
    /// Frames played.
    pub frames: u64,
    pub outcome: Outcome,
    pub verdict: String,
    pub findings: Vec<Finding>,
    pub heat: Vec<u32>,
    pub clash_frames: u64,
    /// The main stack: deepest, its window.
    pub max_depth: u16,
    pub stack: Option<(u16, u16)>,
    /// Frames in each room, and the visits.
    pub rooms: Vec<u64>,
    pub visits: Vec<Visit>,
    pub overruns: u64,
    pub updates: u64,
    pub races: u64,
    pub new_screens: u32,
    pub presses: usize,
    pub host_ms: u64,
}

/// A replay to cut from a run.
#[derive(Clone, Debug)]
pub struct ReplayReq {
    /// The moment (frames since the run began).
    pub frame: u64,
    /// Seconds before and after it.
    pub before_s: f64,
    pub after_s: f64,
    /// The marker on its timeline.
    pub label: String,
    /// For writes into code: find who wrote this address before `frame`.
    pub who_wrote: Option<u16>,
    /// For beam races: a line of the shown screen (its address at
    /// $4000): watch who writes it in the moment's frame.
    pub race_line: Option<u16>,
}

/// A replay made.
#[derive(Clone, Debug)]
pub struct ReplayMade {
    pub data: Vec<u8>,
    /// The run frame the replay starts at, and the moment within it.
    pub start: u64,
    pub at: u64,
    /// The write found (who_wrote): PC, run frame, disassembly.
    pub writer: Option<(u16, u64, String)>,
    /// The screen at the moment (6912 bytes).
    pub screen: Option<Vec<u8>>,
    pub error: Option<String>,
}

/// How long and how.
#[derive(Clone, Copy, Debug)]
pub struct RunSettings {
    pub minutes: f64,
}

/// Play one run. With `reqs`, the run stops a little after the last
/// moment asked for and cuts those replays (runs are deterministic: the
/// same spec plays the same frames).
pub fn run(t: &Target, base: &Base, spec: RunSpec, rs: RunSettings, reqs: &[ReplayReq]) -> (RunOutput, Vec<ReplayMade>) {
    let t0 = Instant::now();
    let model = spec.model;
    let hz = model.frame_hz();
    let mut m = machine_for(model);
    let _ = m.load_file(&t.file_name, &t.data);
    m.load_state(&base.state).expect("the base state loads");
    let _ = m.load_extras(&base.extras);
    let media = zx_history::Media { name: t.file_name.clone(), data: t.data.clone() };
    let mut h = History::new(zx_history::Settings { budget_bytes: 96 << 20, ..Default::default() });
    h.begin(&m, Origin::load(t.file_name.clone(), Some(media.clone())));
    let mut det = Detectors::new(t, &m, base.kit, base.init.clone());
    m.set_perf(Some(det.perf_config()));
    m.set_access_tracking(true);
    let play_s = rs.minutes * 60.0;
    let s = Settings { play_s, shots_at: Vec::new(), host_cap_s: 1e9, ..Settings::default() };
    let mut rec = Recorder::new(&mut m, Media::Snapshot, &s);
    let mut player = Player::new(spec.policy, spec.seed, model, base.kit, t.world.as_ref());
    let stop_at = reqs.iter().map(|r| r.frame + (r.after_s * hz) as u64 + 1).max();
    let mut playing = false;
    loop {
        let turn = rec.before_frame(&mut m);
        let view = View { new_screen: det.new_screen_now(), room: det.room };
        if turn.play {
            playing = true;
            if player.step(&mut m, turn, &view) {
                rec.pressed(turn);
            }
        } else if playing {
            player.release(&mut m);
            playing = false;
        }
        h.before_frame(&mut m);
        m.run_frame();
        h.after_run(&m);
        let perf = m.take_perf_frames();
        let access = m.take_access_map();
        let frame = rec.frame() + 1;
        det.after_frame(&m, frame, &perf, &access, true);
        if let Some(cfg) = det.want_perf.take() {
            m.set_perf(Some(cfg));
        }
        if rec.after_frame(&mut m, &mut None) || stop_at.is_some_and(|f| frame >= f) {
            break;
        }
    }
    player.release(&mut m);
    m.set_perf(None);
    m.set_access_tracking(false);
    let presses = player.take_presses();
    let n_presses = presses.len();
    let play_frames = rec.frame();
    let derail = det.findings.iter().filter(|f| is_crash(f.kind)).map(|f| f.frame).min();
    det.finish(play_frames, derail);

    // Replays, before the classifier's extra frame.
    let made: Vec<ReplayMade> = reqs.iter().map(|r| cut(&mut h, t, model, &media, r)).collect();

    let trace = rec.finish(&mut m, presses);
    let v = classify_trace(&trace);
    if v.outcome.flagged() && !(v.tags.contains(&"di-halt") && det.findings.iter().any(|f| f.kind == Kind::DiHalt)) {
        let kind = match v.outcome {
            Outcome::Reset => Kind::Reset,
            Outcome::Basic => Kind::Basic,
            Outcome::Hang => Kind::Hang,
            Outcome::NeedsKey => Kind::NeedsKey,
            _ => Kind::Crash,
        };
        let key = v.tags.first().map_or(v.outcome.id().to_string(), |t| t.to_string());
        let frame = v.first_trouble.unwrap_or(play_frames).min(play_frames);
        let ev = v.evidence.clone();
        det.note(kind, key, frame, Some(trace.regs.pc), None, || ev);
    }
    let findings = derailed(std::mem::take(&mut det.findings), &trace.presses, &v, hz);
    let out = RunOutput {
        spec,
        frames: play_frames,
        outcome: v.outcome,
        verdict: v.evidence,
        findings,
        heat: det.heat.clone(),
        clash_frames: det.clash_frames,
        max_depth: det.max_depth,
        stack: det.stack,
        rooms: det.rooms.clone(),
        visits: det.visits.clone(),
        overruns: det.overruns,
        updates: match (det.updates_start, det.updates_end) {
            (Some(a), Some(b)) => b.wrapping_sub(a) as u64,
            _ => 0,
        },
        races: det.races,
        new_screens: det.new_screens,
        presses: n_presses,
        host_ms: t0.elapsed().as_millis() as u64,
    };
    (out, made)
}

/// The signs that a game has left its code.
pub fn is_crash(k: Kind) -> bool {
    matches!(k, Kind::Crash | Kind::Reset | Kind::Basic | Kind::Hang | Kind::DiHalt | Kind::ScreenExec)
}

/// After the game has left its code, the rest follows from that: keep
/// the findings before, and the first sign of the crash with the inputs
/// just before it and what the run ended as.
fn derailed(findings: Vec<Finding>, presses: &[zx_sweep::bot::Press], v: &zx_sweep::classify::Verdict, hz: f64) -> Vec<Finding> {
    let Some(first) = findings.iter().enumerate().filter(|(_, f)| is_crash(f.kind)).min_by_key(|(i, f)| (f.frame, *i)).map(|(i, _)| i)
    else {
        return findings;
    };
    let at = findings[first].frame;
    let mut out = Vec::new();
    for (i, mut f) in findings.into_iter().enumerate() {
        if i == first {
            let time = |fr: u64| {
                let s = fr as f64 / hz;
                format!("{}:{:05.2}", (s / 60.0) as u64, s % 60.0)
            };
            let before: Vec<String> = presses
                .iter()
                .filter(|p| p.frame <= at && p.frame + (3.0 * hz) as u64 >= at)
                .rev()
                .take(3)
                .map(|p| format!("{} at {}", readable(&p.what), time(p.frame)))
                .collect();
            if !before.is_empty() {
                f.evidence += &format!("; inputs just before: {}", before.join(", "));
            }
            if v.outcome.flagged() && !f.evidence.contains(&v.evidence) {
                f.evidence += &format!("; then {}: {}", v.outcome.name(), v.evidence);
            }
            out.push(f);
        } else if f.frame < at {
            out.push(f);
        }
    }
    out
}

/// The sweep bot's "joy 14" (the Kempston bits in hex) as "kempston
/// down+fire".
fn readable(what: &str) -> String {
    match what.strip_prefix("joy ").and_then(|h| u8::from_str_radix(h, 16).ok()) {
        Some(bits) => format!("kempston {}", crate::policy::bits_name(bits)),
        None => what.to_string(),
    }
}

/// Cut a replay from the run's history: from a few seconds before the
/// moment to a little after, with a marker at the moment.
fn cut(h: &mut History, t: &Target, model: Model, media: &zx_history::Media, r: &ReplayReq) -> ReplayMade {
    let hz = model.frame_hz();
    let end_all = h.end().frame;
    let at = r.frame.min(end_all);
    let start = at.saturating_sub((r.before_s * hz) as u64);
    let end = (at + (r.after_s * hz) as u64).min(end_all).max(at);
    let mut m2 = machine_for(model);
    let _ = m2.load_file(&t.file_name, &t.data);
    let mut made = ReplayMade { data: Vec::new(), start, at: at - start, writer: None, screen: None, error: None };
    // Who wrote the byte (writes into code).
    if let Some(addr) = r.who_wrote {
        let res = h.seek(&mut m2, Pos::frame(at)).and_then(|_| h.search_all(&mut m2, SearchKind::LastWrite, addr));
        if let Ok(hits) = res
            && let Some(hit) = hits.first()
            && hit.kind == zx_history::HitKind::Cpu
        {
            let _ = h.seek(&mut m2, hit.pos);
            let (text, _) = m2.disassemble(hit.pc);
            made.writer = Some((hit.pc, hit.pos.frame, text));
        }
    }
    let r2 = (|| -> Result<(Vec<u8>, Option<Vec<u8>>), String> {
        h.seek(&mut m2, Pos::frame(start))?;
        let mut h2 = History::new(zx_history::Settings { budget_bytes: 32 << 20, ..Default::default() });
        h2.begin(&m2, Origin::load(format!("{} (playtest)", t.file_name), Some(media.clone())));
        let mut screen = None;
        if at == start {
            h2.mark(MarkKind::Note, r.label.clone());
            screen = Some(m2.save_screen());
        }
        for f in start..end {
            h.before_frame(&mut m2);
            h2.before_frame(&mut m2);
            // A beam race's frame: who writes that line of a screen (bank 5,
            // and bank 7 on the 128K: the shown one can flip in the frame)
            // while the beam draws it.
            let watch = r.race_line.filter(|_| f + 1 == at).and_then(|line| {
                let b5 = m2.physical_address(0x4000)?;
                let y = ((line >> 5) & 0xC0 | (line >> 8) & 7 | (line >> 2) & 0x38) as u32;
                // The line's pixels and its character row's attributes.
                let offs: Vec<u32> = (0..32).map(|c| (line & 0x1FE0) as u32 + c).chain((0..32).map(|c| 0x1800 + (y / 8) * 32 + c)).collect();
                let mut phys: Vec<u32> = offs.iter().map(|o| b5 + o).collect();
                if !model.is_48k_class() {
                    phys.extend(offs.iter().map(|o| b5 + 0x8000 + o));
                }
                m2.set_write_watch(&phys);
                let (len, first) = if model.is_48k_class() { (224, 14336) } else { (228, 14362) };
                Some((first + y * len).saturating_sub(len)..first + (y + 2) * len)
            });
            m2.run_frame();
            if let Some(window) = watch {
                let hits = m2.take_write_hits();
                m2.set_write_watch(&[]);
                let mut by_pc: Vec<(u16, usize)> = Vec::new();
                for hit in hits.iter().filter(|h| window.contains(&h.t)) {
                    match by_pc.iter_mut().find(|(pc, _)| *pc == hit.pc) {
                        Some(e) => e.1 += 1,
                        None => by_pc.push((hit.pc, 1)),
                    }
                }
                if let Some(&(pc, _)) = by_pc.iter().max_by_key(|(pc, n)| (*n, std::cmp::Reverse(*pc))) {
                    let (text, _) = m2.disassemble(pc);
                    made.writer = Some((pc, f + 1, text));
                }
            }
            h.after_run(&m2);
            h2.after_run(&m2);
            if f + 1 == at {
                h2.mark(MarkKind::Note, r.label.clone());
                screen = Some(m2.save_screen());
            }
        }
        Ok((h2.save_replay(&m2, "Ferrite playtest (S5)")?, screen))
    })();
    match r2 {
        Ok((d, scr)) => {
            made.data = d;
            made.screen = scr;
        }
        Err(e) => made.error = Some(e),
    }
    made
}

/// The seed of run `index` of a session seeded `seed` (SplitMix64).
pub fn run_seed(seed: u64, index: usize) -> u64 {
    let mut z = seed.wrapping_add((index as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15));
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// Keep a shared handle on the target's data (replays hold the tape).
pub fn media_of_target(t: &Target) -> zx_history::Media {
    zx_history::Media { name: t.file_name.clone(), data: Arc::clone(&t.data) }
}
