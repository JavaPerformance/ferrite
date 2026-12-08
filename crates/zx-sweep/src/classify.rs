//! The outcome of a run, from its trace (`run::Trace`): the rules of
//! docs/compat/SWEEP.md, "How a run is classified".

use crate::ocr::Sign;
use crate::run::{Media, Run, Sample, Trace};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Outcome {
    /// The emulator panicked (a bug by definition).
    Panic,
    /// The file could not be read or loaded.
    FileError,
    /// A loading error, a reset while loading, or a load that never
    /// started or never finished.
    LoadError,
    /// "Stop the tape, press any key" and no further.
    NeedsKey,
    /// Back to the copyright message or the 128K menu after the game
    /// started.
    Reset,
    /// HALT with interrupts off, or code running from places no program
    /// runs from.
    Crash,
    /// A ROM report or the BASIC editor after the game started.
    Basic,
    /// A frozen screen despite the input.
    Hang,
    /// The screen kept changing or answered the input.
    Ok,
}

impl Outcome {
    pub const ALL: [Outcome; 9] = [
        Outcome::Ok,
        Outcome::LoadError,
        Outcome::Basic,
        Outcome::Reset,
        Outcome::Crash,
        Outcome::Hang,
        Outcome::NeedsKey,
        Outcome::FileError,
        Outcome::Panic,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Outcome::Ok => "ok",
            Outcome::LoadError => "load-error",
            Outcome::Basic => "basic",
            Outcome::Reset => "reset",
            Outcome::Crash => "crash",
            Outcome::Hang => "hang",
            Outcome::NeedsKey => "needs-key",
            Outcome::FileError => "file-error",
            Outcome::Panic => "panic",
        }
    }

    pub fn from_id(id: &str) -> Option<Outcome> {
        Outcome::ALL.into_iter().find(|o| o.id() == id)
    }

    /// The word on a contact sheet's badge.
    pub fn badge(self) -> &'static str {
        match self {
            Outcome::Ok => "OK",
            Outcome::LoadError => "LOAD ERR",
            Outcome::Basic => "BASIC",
            Outcome::Reset => "RESET",
            Outcome::Crash => "CRASH",
            Outcome::Hang => "HANG",
            Outcome::NeedsKey => "NEEDS KEY",
            Outcome::FileError => "FILE ERR",
            Outcome::Panic => "PANIC",
        }
    }

    /// For people: "dropped to BASIC".
    pub fn name(self) -> &'static str {
        match self {
            Outcome::Ok => "ok",
            Outcome::LoadError => "load error",
            Outcome::Basic => "dropped to BASIC",
            Outcome::Reset => "reset",
            Outcome::Crash => "crash",
            Outcome::Hang => "hang",
            Outcome::NeedsKey => "needs key (stop the tape)",
            Outcome::FileError => "file error",
            Outcome::Panic => "emulator panic",
        }
    }

    pub fn flagged(self) -> bool {
        self != Outcome::Ok
    }
}

/// An outcome with its evidence.
#[derive(Clone, Debug, PartialEq)]
pub struct Verdict {
    pub outcome: Outcome,
    /// For people, `; `-separated facts.
    pub evidence: String,
    /// The frame where trouble was first seen.
    pub first_trouble: Option<u64>,
    /// Short tags for grouping: "basic-program", "mid-tape", "busy",
    /// "no-key-reads", "frozen-from-load", ...
    pub tags: Vec<&'static str>,
}

/// Seconds of screen stillness at the end of play that make a hang.
pub const FROZEN_S: f64 = 20.0;

fn hex_ranges(r: &[(u16, u16)], max: usize) -> String {
    let mut v: Vec<String> = r
        .iter()
        .take(max)
        .map(|&(a, b)| if a == b { format!("{a:04X}") } else { format!("{a:04X}-{b:04X}") })
        .collect();
    if r.len() > max {
        v.push(format!("+{}", r.len() - max));
    }
    v.join(",")
}

/// The code running at the end, outside the ROM's IM 1 interrupt routine
/// (MASK-INT, KEYBOARD, KEY-SCAN, K-TEST, K-DECODE): ranges and bytes.
fn main_code(tr: &Trace) -> (Vec<(u16, u16)>, u32) {
    let isr = |a: u16, b: u16| a >= 0x0038 && b <= 0x0390;
    let r: Vec<(u16, u16)> = tr.exec.iter().copied().filter(|&(a, b)| !isr(a, b)).collect();
    let n = r.iter().map(|&(a, b)| (b - a) as u32 + 1).sum();
    (r, n)
}

/// A sample whose PC no program runs from: the 48K ROM's free space
/// ($386E-$3CFF, all $FF).
fn wild(s: &Sample) -> bool {
    s.wild
}

/// The report character for an ERR_NR value (code minus one).
pub fn report_code(err_nr: u8) -> char {
    match err_nr.wrapping_add(1) {
        n @ 0..=9 => (b'0' + n) as char,
        n @ 10..=35 => (b'A' + n - 10) as char,
        _ => '?',
    }
}

fn secs(tr: &Trace, frame: u64) -> f64 {
    frame as f64 / tr.hz
}

fn tape_at(tr: &Trace) -> String {
    if tr.tape_blocks == 0 { String::new() } else { format!("tape at block {}/{}", tr.tape_block_end, tr.tape_blocks) }
}

/// Classify a run.
pub fn classify(run: &Run) -> Verdict {
    if let Some((id, detail)) = &run.failure {
        let outcome = Outcome::from_id(id).unwrap_or(Outcome::FileError);
        return Verdict { outcome, evidence: detail.clone(), first_trouble: Some(0), tags: Vec::new() };
    }
    match &run.trace {
        Some(tr) => classify_trace(tr),
        None => Verdict { outcome: Outcome::FileError, evidence: "no trace".into(), first_trouble: Some(0), tags: Vec::new() },
    }
}

pub fn classify_trace(tr: &Trace) -> Verdict {
    let play_start = tr.load_end;
    let in_play = |f: u64| play_start.is_some_and(|le| f > le);
    let started = tr.tape_started.unwrap_or(0);
    // The tape had played to its end by frame `f`.
    let tape_done = |f: u64| {
        tr.media == Media::Tape
            && tr.tape_blocks > 0
            && tr.samples.iter().find(|s| s.frame >= f).or(tr.samples.last()).is_some_and(|s| s.tape_block as usize >= tr.tape_blocks)
    };
    // Candidate troubles: (frame, outcome, evidence, tags).
    let mut troubles: Vec<(u64, Outcome, String, Vec<&'static str>)> = Vec::new();

    // Text on the screen.
    let mut stop_tape: Option<(u64, String)> = None;
    for (f, sign) in &tr.signs {
        let f = *f;
        match sign {
            Sign::LoadError(t) => troubles.push((f, Outcome::LoadError, format!("\"{t}\""), vec![])),
            Sign::Report { code, text } if in_play(f) || tr.media != Media::Tape || tape_done(f) => {
                // "0 OK" is a BASIC program that ended (or, straight after
                // loading, one saved without an auto-start line).
                let tags = if *code == '0' { vec!["program-ended"] } else { vec![] };
                troubles.push((f, Outcome::Basic, format!("report \"{text}\""), tags))
            }
            // "0 OK" while loading: a program saved without an auto-start
            // line (or a BASIC loader that just ends): the user would type
            // RUN. Not a loading error.
            Sign::Report { code: '0', text } if f > started => {
                troubles.push((f, Outcome::Basic, format!("report \"{text}\" (the program did not start itself)"), vec!["program-ended"]))
            }
            // A report while loading: a BASIC loader stopped.
            Sign::Report { text, .. } if f > started => {
                troubles.push((f, Outcome::LoadError, format!("report while loading \"{text}\""), vec![]))
            }
            Sign::Report { .. } => {}
            Sign::Copyright(t) if tr.media == Media::Tape && !in_play(f) => {
                // The 128K menu before the tape started is where loading
                // begins; after it, the loader reset the machine (with
                // the tape at its end: the program did).
                if tr.tape_started.is_some_and(|s| f > s + 50) {
                    if tape_done(f) {
                        troubles.push((f, Outcome::Reset, format!("\"{t}\" right after loading"), vec!["right-after-load"]));
                    } else {
                        troubles.push((f, Outcome::LoadError, format!("reset while loading (\"{t}\")"), vec!["reset-in-load"]));
                    }
                }
            }
            Sign::Copyright(t) => {
                if tr.media == Media::Tape || f > 50 {
                    troubles.push((f, Outcome::Reset, format!("\"{t}\""), vec![]))
                }
            }
            Sign::StopTape(t) => {
                stop_tape.get_or_insert((f, t.clone()));
            }
        }
    }

    // The tape.
    if tr.media == Media::Tape {
        if tr.tape_started.is_none() {
            troubles.push((tr.frames, Outcome::LoadError, "the tape never started".into(), vec!["no-start"]));
        } else if tr.cap_hit {
            match &stop_tape {
                Some((f, t)) => troubles.push((*f, Outcome::NeedsKey, format!("\"{t}\" while the tape kept playing; {}", tape_at(tr)), vec![])),
                None => troubles.push((
                    tr.frames,
                    Outcome::LoadError,
                    format!("the load never finished ({}, {:.0} s)", tape_at(tr), secs(tr, tr.frames)),
                    vec!["never-finished"],
                )),
            }
        }
    }

    // The machine, on the play clock.
    let play: Vec<&Sample> = tr.samples.iter().filter(|s| s.play).collect();
    // The BASIC editor for 3 s (the bot's keys interrupt the key wait;
    // gaps under a second do not count).
    let mut run_start = None;
    let mut last_ed = 0;
    for s in &play {
        if s.editor {
            if s.frame.saturating_sub(last_ed) > tr.hz as u64 {
                run_start = None;
            }
            last_ed = s.frame;
            let start = *run_start.get_or_insert(s.frame);
            if s.frame - start >= (3.0 * tr.hz) as u64 {
                let code = tr.samples.iter().filter(|x| x.frame >= start && x.frame <= s.frame).map(|x| x.err_nr).find(|&e| e != 0xFF);
                let report = match code {
                    Some(e) => format!("in the BASIC editor after report {}", report_code(e)),
                    None => "in the BASIC editor".to_string(),
                };
                troubles.push((start, Outcome::Basic, report, vec!["editor"]));
                break;
            }
        }
    }
    // The 48 BASIC ROM's start-up RAM check: a reset.
    if let Some(s) = play.iter().find(|s| s.ram_check) {
        troubles.push((s.frame, Outcome::Reset, "the ROM's start-up RAM check is running".into(), vec!["ram-check"]));
    }
    for &(f, n) in &tr.di_halts {
        if in_play(f + n) || tr.media != Media::Tape {
            // PC is past the HALT while halted.
            let pc = tr.samples.iter().find(|s| s.frame >= f && s.halted && !s.iff1).map_or(tr.regs.pc, |s| s.pc).wrapping_sub(1);
            troubles.push((f, Outcome::Crash, format!("HALT with interrupts off at {pc:04X} for {:.1} s", n as f64 / tr.hz), vec!["di-halt"]));
            break;
        }
    }
    let mut wild_start = None;
    for s in &play {
        if wild(s) {
            let start = *wild_start.get_or_insert(s.frame);
            if s.frame - start >= (2.0 * tr.hz) as u64 {
                troubles.push((start, Outcome::Crash, format!("running in the ROM's free space ({:04X})", s.pc), vec!["wild-pc"]));
                break;
            }
        } else {
            wild_start = None;
        }
    }

    // The first trouble wins.
    troubles.sort_by_key(|t| t.0);
    let (code, code_bytes) = main_code(tr);
    let loop_text = if code.is_empty() {
        "no code outside the ROM interrupt".to_string()
    } else {
        format!("running {} ({code_bytes} bytes)", hex_ranges(&code, 4))
    };
    let rom_share = |until: u64| {
        let v: Vec<&&Sample> = play.iter().filter(|s| s.frame < until).collect();
        if v.is_empty() { 0.0 } else { v.iter().filter(|s| s.pc < 0x4000 && s.rom48).count() as f32 / v.len() as f32 }
    };
    if let Some((f, outcome, ev, mut tags)) = troubles.into_iter().next() {
        let mut ev = ev;
        if matches!(outcome, Outcome::Basic | Outcome::Reset | Outcome::Crash) {
            let share = rom_share(f);
            if share >= 0.5 && outcome != Outcome::Crash {
                tags.push("basic-program");
                ev += &format!("; a BASIC program (PC in the ROM {:.0} % of play)", share * 100.0);
            }
            if tr.presses.iter().rev().find(|p| p.frame <= f).is_some_and(|p| f - p.frame <= (2.0 * tr.hz) as u64) {
                tags.push("after-key");
            }
        }
        if tr.media == Media::Tape && tr.tape_blocks > 0 && tr.tape_block_end < tr.tape_blocks {
            tags.push("mid-tape");
        }
        let mut evidence = format!("{ev} at {:.1} s", secs(tr, f));
        if matches!(outcome, Outcome::Crash | Outcome::Reset | Outcome::Basic | Outcome::LoadError) && tr.tape_blocks > 0 {
            evidence += &format!("; {}", tape_at(tr));
        }
        if matches!(outcome, Outcome::Crash) {
            evidence += &format!("; {loop_text}");
        }
        if tags.contains(&"ram-check")
            && let Some((_, Sign::Copyright(t))) =
                tr.signs.iter().find(|(g, s)| *g >= f && *g <= f + (5.0 * tr.hz) as u64 && matches!(s, Sign::Copyright(_)))
        {
            evidence += &format!("; then \"{t}\"");
        }
        return Verdict { outcome, evidence, first_trouble: Some(f), tags };
    }

    // No trouble: is the screen still moving?
    let Some(le) = play_start else {
        return Verdict {
            outcome: Outcome::LoadError,
            evidence: format!("loading did not finish ({})", tape_at(tr)),
            first_trouble: Some(tr.frames),
            tags: vec!["never-finished"],
        };
    };
    let end = tr.frames;
    let still_since = tr.last_change.max(le);
    let frozen = secs(tr, end.saturating_sub(still_since));
    let play_s = tr.play_frames as f64 / tr.hz;
    let kb_tail: u32 = play.iter().filter(|s| s.frame >= still_since).map(|s| s.kb_reads).sum();
    let presses_tail = tr.presses.iter().filter(|p| p.frame >= still_since).count();
    if frozen >= FROZEN_S.min(play_s) && play_s >= 10.0 {
        let mut tags = Vec::new();
        if tr.changes == 0 {
            tags.push("frozen-from-load");
        }
        if kb_tail == 0 {
            tags.push("no-key-reads");
        }
        if code_bytes > 64 {
            tags.push("busy");
        }
        if tr.blank {
            tags.push("blank");
        }
        if tr.tape_playing_end {
            tags.push("tape-playing");
        }
        let reads = if kb_tail == 0 { "no keyboard reads".to_string() } else { format!("{kb_tail} keyboard reads") };
        let blank = if tr.blank { "; the screen is blank" } else { "" };
        let text = if tr.text.is_empty() { String::new() } else { format!("; screen: \"{}\"", tr.text.join(" | ").chars().take(80).collect::<String>()) };
        if let Some((f, t)) = &stop_tape
            && *f + (FROZEN_S * tr.hz) as u64 >= still_since
        {
            return Verdict {
                outcome: Outcome::NeedsKey,
                evidence: format!("\"{t}\"; screen still for {frozen:.0} s despite {presses_tail} presses; {loop_text}; {reads}"),
                first_trouble: Some(*f),
                tags,
            };
        }
        return Verdict {
            outcome: Outcome::Hang,
            evidence: format!(
                "screen still for {frozen:.0} s (from {:.1} s) despite {presses_tail} presses; {loop_text}; {reads}{blank}{text}",
                secs(tr, still_since)
            ),
            first_trouble: Some(still_since),
            tags,
        };
    }
    Verdict {
        outcome: Outcome::Ok,
        evidence: format!(
            "{} screen changes in {play_s:.0} s of play, the last at {:.1} s; {} answered presses",
            tr.changes,
            secs(tr, tr.last_change),
            tr.responses
        ),
        first_trouble: None,
        tags: Vec::new(),
    }
}
