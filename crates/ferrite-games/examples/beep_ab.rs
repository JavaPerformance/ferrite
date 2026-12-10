//! Beeper A/B (a development tool, not a test): the 48K beeper versions
//! of a song measured against its AY version, and Glimmerwood variant
//! tapes whose 48K title plays the tune on b2_ (Kit module beep2), or on
//! the AY when the 48K has one (ay48's snd_ay48). The release sources and
//! tapes are not touched: the variant is the release project with a few
//! files overlaid (Project::generated).
//!
//!     cargo run -p ferrite-games --example beep_ab -- OUT_DIR
//!
//! Writes into OUT_DIR: WAVs and spectrogram PNGs (`*-spectrogram.png`,
//! log frequency 30 Hz - 5 kHz, the AY's melody notes marked red and bass
//! notes green), the variant tapes and `beep_ab.txt` (the measurements).
//!
//! Two variants: glimmerwood-b2 (`b2_play`, the title frozen while the
//! tune plays) and glimmerwood-b2-anim (the release's title loop, b2_ in
//! frame_sync's idle time: the 48K sound rule, docs/kit/BEEPER.md). For
//! the second, `animated()` also compares the fireflies frame by frame
//! with the AY title on a 128K, times the title's work, looks for sprite
//! writes behind the beam, tries the keys and the demo, and writes
//! `beep_ab-anim.txt`.
//!
//! Measured (48K T-states from the song's start; the beeper from the
//! OUTs to port $FE, through watchpoints):
//! * pitch: per AY melody note, over its ticks but the first and last,
//!   in cents from the AY's mean: b2_'s melody voice's mean frequency
//!   (the periods inside the sound loops, times the share of the time in
//!   loops: the phase stands still between ticks; drums left out); the
//!   Kit player's median period inside its bursts of tone;
//! * onsets: the first rising edge at the new note's period after each
//!   AY note change; drift = how far that moves over the tune;
//! * tone presence: the part of each frame of a melody note covered by
//!   edges no further apart than 1.25 periods of the note;
//! * bass: in the audio (Machine::take_audio), per frame of an AY bass
//!   note, the strongest of its first five harmonics against the median
//!   of 40 frequencies 5-8 semitones off them (8192-sample windows):
//!   present if 9 dB above.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use ferrite_games::music;
use ferrite_games::project::Project;
use zx::{Key, Machine, Model, Options, StopReason, WatchKind, Watchpoint};
use zx_music::beeper_music::{BeeperOptions, BeeperSong, Fold, to_beeper};
use zx_music::render::{RenderOptions, render_frames, wav};
use zx_music::{Pt3Player, Song};

const RATE: u32 = 44_100;
const CPU48: f64 = 3_500_000.0;
/// One AY frame (the 128K's), the music's tick, in seconds.
const TICK_S: f64 = 70_908.0 / 3_546_900.0;

fn main() {
    // The A/B edits 1.0's title (its beeper tune); Glimmerwood 1.1 (the
    // jingle, tmp/glimmerwood-1.1) has none to replace.
    let title = std::fs::read_to_string(ferrite_games::games_dir().join("showcase/title.asm")).unwrap_or_default();
    if !title.contains(".beep:  ld hl,song_title") {
        eprintln!("beep_ab: games/showcase/title.asm is no longer 1.0's (no beeper title tune to replace): the A/B compares 1.0 only. Nothing done.");
        return;
    }
    let out = std::env::args_os().nth(1).map(PathBuf::from)
        .unwrap_or_else(|| ferrite_games::harness::shots_dir().join("beeper"));
    std::fs::create_dir_all(&out).unwrap();
    let mut report = String::new();

    // ---- Glimmerwood's title tune
    let defs = music::songs();
    let title = defs.iter().find(|d| d.label == "song_title").unwrap();
    let gw = music::to_zx_music(title, "Glimmerwood");
    // tuned for the variant title's hook (B2T_HOOK_T)
    let gw_opts = BeeperOptions { hook_t: 136, ..BeeperOptions::default() };
    let gw_b2 = to_beeper(&gw, &gw_opts).unwrap();
    let gw_fold = to_beeper(&gw, &BeeperOptions { fold: Some(Fold::default()), ..gw_opts }).unwrap();
    let frames = gw.duration_frames() as usize;
    let _ = writeln!(report, "== Glimmerwood title: {frames} frames ({:.1} s)\n{}\nfolded: {}", frames as f64 * TICK_S, gw_b2.summary(), gw_fold.summary());

    // the release (before) and the variants
    let release = ferrite_games::showcase::project();
    let rel = release.build(&release.manifest().unwrap()).unwrap_or_else(|e| panic!("{e}")).output;
    for name in ["glimmerwood.tap", "glimmerwood.tzx"] {
        let kept = std::fs::read(ferrite_games::games_dir().join("showcase").join(name)).unwrap();
        assert!(kept == rel.file(name).unwrap(), "{name}: the release build differs from the release tape");
    }
    let var = variant(&gw_b2, B2_TITLE, Kind::Frozen).unwrap_or_else(|e| panic!("{e}"));
    let var_fold = variant(&gw_fold, B2_TITLE, Kind::Frozen);
    for (b, suffix) in [(Ok(&var), ""), (var_fold.as_ref(), "-fold")] {
        match b {
            Ok(b) => {
                for ext in ["tap", "tzx"] {
                    std::fs::write(out.join(format!("glimmerwood-b2{suffix}.{ext}")), b.file(&format!("glimmerwood.{ext}")).unwrap()).unwrap();
                }
                let parts: Vec<String> = b.parts.iter().map(|(at, _, n)| format!("{n} at ${at:04X}")).collect();
                let _ = writeln!(report, "variant{suffix}: b2_ code + song {} bytes at $C000 (over the PT3 player), packed into {}", b.raw, parts.join(", "));
            }
            Err(e) => {
                let _ = writeln!(report, "variant{suffix}: not built: {e}");
            }
        }
    }

    // AY reference
    let ay = ay_render(&gw, frames);
    write_wav(&out, "glimmerwood-ay", &ay);
    spectrogram(&out, "glimmerwood-ay", &mono(&ay), Some(&gw_b2));
    let _ = writeln!(report, "\nbass presence, AY render (sanity): {}", bass_line(&mono(&ay), &gw_b2).show());

    // before: the release's 48K title (the Kit's player, lead on the beeper)
    let keep = |m: &mut Machine, s: &[(String, u16)]| poke_word(m, sym_of(s, "g_title"), 400);
    let mut m = boot(Model::Spectrum48k, false, &rel, "glimmerwood.tap");
    let before = capture(&mut m, &[sym_of(&rel.symbols, "title_scene.beep"), sym_of(&rel.symbols, "mus_frame")], frames, true, 69_888, &|m| keep(m, &rel.symbols));
    write_wav(&out, "glimmerwood-48k-before", &before.audio);
    spectrogram(&out, "glimmerwood-48k-before", &mono(&before.audio), Some(&gw_b2));
    let _ = writeln!(report, "\n-- before (release, 48K: the Kit's player, lead on the beeper)\n{}", measure(&before, None, &gw_b2).show());

    // after: the variant's 48K title on b2_
    let mut m = boot(Model::Spectrum48k, false, &var.out, "glimmerwood.tap");
    let after = capture(&mut m, &[sym_of(&var.symbols, "b2_event")], frames, true, 69_888, &|m| keep(m, &var.symbols));
    let pcs = voice_pcs(&var.symbols);
    write_wav(&out, "glimmerwood-48k-b2", &after.audio);
    spectrogram(&out, "glimmerwood-48k-b2", &mono(&after.audio), Some(&gw_b2));
    let _ = writeln!(report, "\n-- after (variant, 48K without an AY: b2_)\n{}", measure(&after, Some(&pcs), &gw_b2).show());
    let gap = page_turn_gap(&mut m, &var.symbols);
    let _ = writeln!(report, "a title page turn stops the music for {:.1} ms (the page is redrawn between ticks)", gap / CPU48 * 1000.0);

    // ---- the animated variant: the hook is the AY title's loop, a tick
    // is a 48K frame; a probe build measures the hook's work, the real
    // one is converted for it
    let anim = animated(&gw, &rel, &var, &after, &out, &mut report);

    // the folded version: the harmony as an arpeggio in the bass voice
    // (in the game if it fits, else in a bare program)
    let (fold, how) = match &var_fold {
        Ok(v) => {
            let mut m = boot(Model::Spectrum48k, false, &v.out, "glimmerwood.tap");
            (capture(&mut m, &[sym_of(&v.symbols, "b2_event")], frames, true, 69_888, &|m| keep(m, &v.symbols)), v.symbols.clone())
        }
        // the bare program's hook: b2_anykey's 36 T
        Err(_) => bare(&to_beeper(&gw, &BeeperOptions { fold: Some(Fold::default()), ..BeeperOptions::default() }).unwrap(), frames),
    };
    write_wav(&out, "glimmerwood-48k-b2-fold", &fold.audio);
    spectrogram(&out, "glimmerwood-48k-b2-fold", &mono(&fold.audio), Some(&gw_fold));
    let _ = writeln!(report, "\n-- after, folded (harmony arpeggiated into the bass voice){}\n{}", if var_fold.is_ok() { "" } else { ", bare program" }, measure(&fold, Some(&voice_pcs(&how)), &gw_fold).show());

    // the variant with an AY: a 48K with one (ay_on_48k), and a 128K
    let mut m = boot(Model::Spectrum48k, true, &var.out, "glimmerwood.tap");
    let ay48 = capture(&mut m, &[sym_of(&var.symbols, "title_scene"), sym_of(&var.symbols, "pt3_play")], frames, false, 69_888, &|m| keep(m, &var.symbols));
    write_wav(&out, "glimmerwood-48k-ay", &ay48.audio);
    spectrogram(&out, "glimmerwood-48k-ay", &mono(&ay48.audio), Some(&gw_b2));
    let _ = writeln!(report, "\n-- variant, 48K with an AY (ay_on_48k): snd_ay48 says {}; bass presence {}", m.peek(sym_of(&var.symbols, "b2t_ay")), bass_line(&mono(&ay48.audio), &gw_b2).show());
    let mut m = boot(Model::Spectrum128k, false, &var.out, "glimmerwood.tap");
    let ay128 = capture(&mut m, &[sym_of(&var.symbols, "title_scene"), sym_of(&var.symbols, "pt3_play")], frames, false, 70_908, &|m| keep(m, &var.symbols));
    write_wav(&out, "glimmerwood-128k-ay", &ay128.audio);
    spectrogram(&out, "glimmerwood-128k-ay", &mono(&ay128.audio), Some(&gw_b2));
    let _ = writeln!(report, "-- variant, 128K (the AY, as the release): bass presence {}", bass_line(&mono(&ay128.audio), &gw_b2).show());

    // ---- the demo song (zx-music's), on b2_ in a bare program
    let demo = zx_music::demo_song();
    let demo_b2 = to_beeper(&demo, &BeeperOptions::default()).unwrap();
    let frames = demo.duration_frames() as usize;
    let _ = writeln!(report, "\n== demo song: {frames} frames ({:.1} s)\n{}", frames as f64 * TICK_S, demo_b2.summary());
    let ay = ay_render(&demo, frames);
    write_wav(&out, "demo-ay", &ay);
    spectrogram(&out, "demo-ay", &mono(&ay), Some(&demo_b2));
    let _ = writeln!(report, "bass presence, AY render (sanity): {}", bass_line(&mono(&ay), &demo_b2).show());
    let (demo_run, syms) = bare(&demo_b2, frames);
    write_wav(&out, "demo-48k-b2", &demo_run.audio);
    spectrogram(&out, "demo-48k-b2", &mono(&demo_run.audio), Some(&demo_b2));
    let _ = writeln!(report, "\n-- demo song on b2_ (48K)\n{}", measure(&demo_run, Some(&voice_pcs(&syms)), &demo_b2).show());

    std::fs::write(out.join("beep_ab.txt"), &report).unwrap();
    print!("{report}");
    println!("\nwritten to {}", out.display());
    let _ = anim;
}

// ------------------------------------------------------------ animated

/// The hook's timing over a title run, per tick (48K T-states).
#[derive(Default)]
struct HookStats {
    ticks: usize,
    /// ticks whose hook returned in the frame after the previous one's
    locked: usize,
    /// the hook's call to the HALT in frame_sync, at most
    pre: u32,
    /// the interrupt to the hook's return: at most, mean
    work_max: u32,
    work_mean: f64,
    /// parts (mean, max): the interrupt routine and frame_sync's return,
    /// bg_apply + spr_render, flies_update, menu_keys
    parts: [(f64, u32); 4],
    /// the hook's call to the interrupt, at least (must exceed `pre`)
    slack_min: i64,
}

impl HookStats {
    fn show(&self) -> String {
        let names = ["interrupt + frame_sync", "bg_apply + spr_render", "flies_update", "menu_keys"];
        let parts: Vec<String> = names.iter().zip(&self.parts).map(|(n, (mean, max))| format!("{n} {mean:.0} (max {max})")).collect();
        format!(
            "hook over {} ticks: {} locked to the frame; work from the interrupt mean {:.0} T, max {} T; to the HALT {} T; slack before the interrupt at least {} T\n  parts, T: {}",
            self.ticks,
            self.locked,
            self.work_mean,
            self.work_max,
            self.pre,
            self.slack_min,
            parts.join(", ")
        )
    }
}

/// Run the title (no keys, pages turning) and time the hook.
fn hook_probe(m: &mut Machine, s: &[(String, u16)], ticks: usize) -> HookStats {
    let sym = |n: &str| sym_of(s, n);
    let (hook, idle, ret) = (sym("b2t_hook"), sym("idle_hook"), sym("b2_cont.hook") + 3);
    let marks = [sym("b2t_hook.sync"), sym("b2t_hook.drawn"), sym("b2t_hook.moved"), sym("b2t_hook.keys")];
    let mut bps = vec![hook, idle, ret];
    bps.extend_from_slice(&marks);
    m.set_breakpoints(&bps);
    let now = |m: &Machine| m.frame_count() * 69_888 + m.frame_tstate() as u64;
    let mut st = HookStats { slack_min: i64::MAX, ..HookStats::default() };
    let (mut entry, mut pre, mut mark_t, mut mark_f) = (None::<u64>, None::<u64>, [0u32; 4], [0u64; 4]);
    let mut last_ret: Option<u64> = None;
    let (mut sums, mut work_sum) = ([0f64; 4], 0f64);
    let mut guard = 0;
    while st.ticks < ticks && guard < ticks * 3 + 200 {
        let fs = m.run_frame();
        if !fs.breakpoint {
            guard += 1;
            continue;
        }
        let pc = m.cpu().pc;
        let t = now(m);
        if pc == hook {
            entry = Some(t);
            pre = None;
        } else if pc == idle {
            if let (Some(e), None) = (entry, pre) {
                pre = Some(t - e);
            }
        } else if let Some(k) = marks.iter().position(|&x| x == pc) {
            mark_t[k] = m.frame_tstate();
            mark_f[k] = m.frame_count();
        } else if pc == ret {
            let (Some(e), Some(p)) = (entry.take(), pre.take()) else { continue };
            let ft = m.frame_tstate();
            if mark_f[0] != m.frame_count() {
                continue; // a key's work went on over frames
            }
            st.ticks += 1;
            if last_ret.is_some_and(|l| m.frame_count() == l + 1) {
                st.locked += 1;
            }
            last_ret = Some(m.frame_count());
            st.pre = st.pre.max(p as u32);
            st.work_max = st.work_max.max(ft);
            work_sum += ft as f64;
            st.slack_min = st.slack_min.min((mark_f[0] * 69_888) as i64 - e as i64);
            let bounds = [0, mark_t[0], mark_t[1], mark_t[2], mark_t[3]];
            for k in 0..4 {
                let d = bounds[k + 1] - bounds[k];
                sums[k] += d as f64;
                st.parts[k].1 = st.parts[k].1.max(d);
            }
        }
    }
    m.set_breakpoints(&[]);
    let n = st.ticks.max(1) as f64;
    st.work_mean = work_sum / n;
    for (part, sum) in st.parts.iter_mut().zip(sums) {
        part.0 = sum / n;
    }
    st
}

/// A title run frame by frame from the title's first frame: the
/// fireflies' updates so far (g_tick, unwrapped: one a flies_update),
/// their positions (sprite slots 0-2, x and y) and the page; and the
/// sprite code's writes to the bitmap that came after the beam had shown
/// the byte that frame (the old picture shown that frame: a torn or
/// flickering sprite).
struct AnimRun {
    updates: Vec<u32>,
    /// the positions after each update (at flies_update's RET)
    pos: Vec<[u8; 6]>,
    page: Vec<u8>,
    writes: usize,
    behind: usize,
    behind_frames: usize,
    frames_with_writes: usize,
}

fn anim_run(m: &mut Machine, s: &[(String, u16)], frames: usize, first_pixel: u64, line_t: u64) -> AnimRun {
    let sym = |n: &str| sym_of(s, n);
    // the sprite code: from the first spr_ routine to the last one's end
    let spr: Vec<u16> = s.iter().filter(|(n, a)| n.starts_with("spr_") && !n.contains('.') && (0x8000..0xC000).contains(a)).map(|x| x.1).collect();
    let (lo, hi) = (*spr.iter().min().unwrap(), *spr.iter().max().unwrap() + 0x180);
    m.set_breakpoints(&[sym("title_scene")]);
    let mut n = 0;
    while !(m.run_frame().breakpoint && m.cpu().pc == sym("title_scene")) {
        n += 1;
        assert!(n < 8000, "no title");
    }
    let done = sym("fly_buf") - 1; // flies_update's RET
    assert_eq!(m.peek(done), 0xC9);
    m.set_breakpoints(&[done]);
    m.set_watchpoints(&[Watchpoint::memory(WatchKind::Write, 0x4000, 0x57FF)]);
    let (tab, tpage, gtick) = (0xB100u16, sym("g_tpage"), sym("g_tick"));
    let mut run = AnimRun { updates: Vec::new(), pos: Vec::new(), page: Vec::new(), writes: 0, behind: 0, behind_frames: 0, frames_with_writes: 0 };
    let (mut frame, mut behind_now, mut writes_now) = (m.frame_count(), 0, 0);
    let (mut last_tick, mut count, mut last_done) = (m.peek(gtick), 0u32, None);
    while run.updates.len() < frames {
        let st = m.run_frame();
        // (once an update: an interrupt taken at the RET stops there again)
        if st.breakpoint && m.cpu().pc == done && !matches!(m.stop_reason(), Some(StopReason::Watch { .. })) && Some(m.peek(gtick)) != last_done {
            last_done = Some(m.peek(gtick));
            let mut v = [0u8; 6];
            for k in 0..3 {
                v[2 * k] = m.peek(tab + 32 * k as u16 + 1);
                v[2 * k + 1] = m.peek(tab + 32 * k as u16 + 2);
            }
            run.pos.push(v);
        }
        if st.breakpoint
            && let Some(StopReason::Watch { address, pc, .. }) = m.stop_reason()
            && (lo..hi).contains(&pc)
        {
            let a = address as u64;
            let y = ((a >> 8) & 7) | ((a >> 2) & 0x38) | ((a >> 5) & 0xC0);
            let shown = first_pixel + y * line_t + 4 * (a & 31);
            run.writes += 1;
            writes_now += 1;
            if (m.frame_tstate() as u64) > shown + 4 {
                run.behind += 1;
                behind_now += 1;
            }
        }
        if m.frame_count() != frame {
            frame = m.frame_count();
            let t = m.peek(gtick);
            count += t.wrapping_sub(last_tick) as u32;
            last_tick = t;
            run.updates.push(count);
            run.page.push(m.peek(tpage));
            run.behind_frames += (behind_now > 0) as usize;
            run.frames_with_writes += (writes_now > 0) as usize;
            behind_now = 0;
            writes_now = 0;
        }
    }
    m.set_watchpoints(&[]);
    m.set_breakpoints(&[]);
    run
}

/// Two title runs (`a` the AY's): per frame, the fireflies' updates so far
/// in `b` less those in `a` (0 throughout: the same picture each frame;
/// a constant: a constant phase); whether the positions after the same
/// number of updates are the same; frames in which no fly moved; the
/// page turns.
fn compare_anim(a: &AnimRun, b: &AnimRun) -> String {
    let n = a.updates.len().min(b.updates.len());
    let d: Vec<i64> = (0..n).map(|f| b.updates[f] as i64 - a.updates[f] as i64).collect();
    let mut hist = std::collections::BTreeMap::new();
    for &x in &d {
        *hist.entry(x).or_insert(0usize) += 1;
    }
    let mut top: Vec<(i64, usize)> = hist.into_iter().collect();
    top.sort_by_key(|x| std::cmp::Reverse(x.1));
    let top: Vec<String> = top.iter().take(5).map(|(o, k)| format!("{o:+} in {k}")).collect();
    // the positions after each update
    let k = a.pos.len().min(b.pos.len());
    let same = (0..k).filter(|&i| a.pos[i] == b.pos[i]).count();
    let differ = k - same;
    let still = |r: &AnimRun| (1..n).filter(|&f| r.updates[f] == r.updates[f - 1]).count();
    let turns = |r: &AnimRun| -> Vec<usize> { (1..n).filter(|&f| r.page[f] != r.page[f - 1]).collect() };
    format!(
        "{n} frames from the title's first: updates (b2_ - AY) per frame: {} (at the end {:+}, between {:+} and {:+}); updates done: AY {}, 48K {}; frames without an update: AY {}, 48K {}; positions after the same update: {same} the same, {differ} not; page turns at frames: AY {:?}, 48K {:?}",
        top.join(", "),
        d[n - 1],
        d.iter().min().unwrap(),
        d.iter().max().unwrap(),
        a.updates[n - 1],
        b.updates[n - 1],
        still(a),
        still(b),
        turns(a),
        turns(b)
    )
}

/// The sliced variant's idle time a frame: where the title's work ended
/// (frame T-state of the slice's sound), the frames without any, and the
/// drums cut short by the interrupt.
fn slice_probe(m: &mut Machine, s: &[(String, u16)], frames: usize) -> String {
    let sym = |n: &str| sym_of(s, n);
    let (play, title) = (sym("b2s_idle.play"), sym("b2s_on"));
    m.set_breakpoints(&[title]);
    let mut n = 0;
    while !(m.run_frame().breakpoint && m.cpu().pc == title) {
        n += 1;
        assert!(n < 8000, "no title");
    }
    // the four jumps the ISR turns: where b2s_go and b2s_isr write
    for (at, op) in [(sym("b2_sound.borb") + 7, 0x20), (sym("b2_drums.sparse") - 3, 0x10), (sym("b2_drums.kick") - 7, 0x10), (sym("b2_drums.kd") + 1, 0x20)] {
        assert_eq!(m.peek(at), op, "the jump at {at:04X} moved");
    }
    m.set_breakpoints(&[play]);
    let (mut starts, mut frame, mut none, mut seen) = (Vec::new(), m.frame_count(), 0, false);
    let first = m.frame_count();
    while m.frame_count() < first + frames as u64 {
        let st = m.run_frame();
        if m.frame_count() != frame {
            if !seen && frame > first {
                none += 1;
            }
            frame = m.frame_count();
            seen = false;
        }
        if st.breakpoint && m.cpu().pc == play && !seen {
            seen = true;
            starts.push(m.frame_tstate() as f64);
        }
    }
    m.set_breakpoints(&[]);
    let mean = starts.iter().sum::<f64>() / starts.len() as f64;
    let min = starts.iter().cloned().fold(f64::MAX, f64::min);
    let max = starts.iter().cloned().fold(0.0, f64::max);
    format!(
        "the title's work (the interrupt to the idle hook's sound) over {frames} frames: mean {mean:.0} T, {min:.0} to {max:.0}; frames without idle time (the title overran): {none}; sound a frame: mean {:.0} T ({:.1}% of the frame, {:.0} loops)",
        69_888.0 - mean,
        100.0 * (69_888.0 - mean) / 69_888.0,
        (69_888.0 - mean) / 128.0
    )
}

/// The buzz of the gaps: voice A's tone as a gate (1 while its OUTs come
/// a loop apart, 0 in the gaps; b2_ OUTs every loop whatever the level),
/// its lines at the frame rate `hz` and its harmonics to 1 kHz against
/// its mean, in dB: the fundamental's depth, and all the lines' power.
fn gate_buzz(c: &Capture, pcs: &[u16; 2], hz: f64) -> (f64, f64) {
    const BIN: f64 = CPU48 / 8000.0;
    let ts: Vec<f64> = c.outs.iter().filter(|o| o.2 == pcs[0]).map(|o| o.0).collect();
    let n = (ts.last().unwrap() / BIN) as usize + 1;
    let mut g = vec![0f32; n];
    for w in ts.windows(2) {
        if w[1] - w[0] > 200.0 {
            continue;
        }
        let (mut t, end) = (w[0], w[1]);
        while t < end {
            let b = (t / BIN) as usize;
            let edge = ((b + 1) as f64 * BIN).min(end);
            g[b] += ((edge - t) / BIN) as f32;
            t = edge;
        }
    }
    let g = &g[(ts[0] / BIN) as usize..];
    let mean = g.iter().map(|&v| v as f64).sum::<f64>() / g.len() as f64;
    let depth = |k: usize| {
        let p = goertzel(g, k as f64 * hz / 8000.0 * RATE as f64);
        2.0 * p.sqrt() / g.len() as f64 / mean
    };
    let all: f64 = (1..).take_while(|&k| k as f64 * hz < 1000.0).map(|k| depth(k).powi(2) / 2.0).sum();
    (20.0 * depth(1).log10(), 10.0 * all.log10())
}

/// The attract-mode demo, from its start: a hash of the picture shown
/// each frame (the framebuffer).
fn demo_run(m: &mut Machine, s: &[(String, u16)], frames: usize) -> (Vec<u64>, u16) {
    use std::hash::{Hash, Hasher};
    let demo = sym_of(s, "demo_scene");
    m.set_breakpoints(&[demo]);
    let mut n = 0;
    while !(m.run_frame().breakpoint && m.cpu().pc == demo) {
        n += 1;
        assert!(n < 9000, "no demo");
    }
    m.set_breakpoints(&[]);
    let seed = m.peek(sym_of(s, "rnd_seed")) as u16 | (m.peek(sym_of(s, "rnd_seed") + 1) as u16) << 8;
    let h = (0..frames)
        .map(|_| {
            m.run_frame();
            let mut h = std::collections::hash_map::DefaultHasher::new();
            m.framebuffer().hash(&mut h);
            h.finish()
        })
        .collect();
    (h, seed)
}

/// The title a second time (after the demo): the frames to it, then
/// over 300 frames the fireflies' updates and b2_'s voice A OUTs.
fn second_title(m: &mut Machine, s: &[(String, u16)]) -> String {
    let (title, gtick) = (sym_of(s, "title_scene"), sym_of(s, "g_tick"));
    let pc_a = if s.iter().any(|(n, _)| n == "b2_sound.bora") { voice_pcs(s)[0] } else { 0 };
    m.set_breakpoints(&[title]);
    let (mut hits, mut n) = (0, 0);
    while hits < 2 {
        if m.run_frame().breakpoint && m.cpu().pc == title {
            hits += 1;
        }
        n += 1;
        assert!(n < 12_000, "no second title");
    }
    m.set_breakpoints(&[]);
    for _ in 0..30 {
        m.run_frame();
    }
    m.set_watchpoints(&[Watchpoint::port(WatchKind::Out, 0x00FE, 0x0001)]);
    let (start, mut last, mut outs, mut updates, mut frame) = (m.frame_count(), m.peek(gtick), 0, 0u32, m.frame_count());
    while m.frame_count() < start + 300 {
        let st = m.run_frame();
        if m.frame_count() != frame {
            frame = m.frame_count();
            updates += m.peek(gtick).wrapping_sub(last) as u32;
            last = m.peek(gtick);
        }
        if st.breakpoint
            && let Some(StopReason::Watch { pc, .. }) = m.stop_reason()
            && pc == pc_a
        {
            outs += 1;
        }
    }
    m.set_watchpoints(&[]);
    format!("the title again after the demo (frame {n}): in 300 frames {updates} fireflies' updates, {outs} OUTs of b2_'s voice A")
}

/// Keys on the title: C (a control mode: the page redrawn, a click) and,
/// later, ENTER (the game): the frames from the key's press to in_mode's
/// change and to the title's leaving; the click's OUTs from the Kit's
/// beeper loop (48K), the fireflies' updates around the K.
fn keys_run(m: &mut Machine, s: &[(String, u16)]) -> String {
    let sym = |n: &str| sym_of(s, n);
    m.set_breakpoints(&[sym("title_scene")]);
    let mut n = 0;
    while !(m.run_frame().breakpoint && m.cpu().pc == sym("title_scene")) {
        n += 1;
        assert!(n < 8000, "no title");
    }
    m.set_breakpoints(&[]);
    for _ in 0..300 {
        m.run_frame();
    }
    let (mode0, gtick) = (m.peek(sym("in_mode")), sym("g_tick"));
    let (bi, bi_end) = (sym("beeper_idle"), sym("beeper_idle") + 80);
    m.set_watchpoints(&[Watchpoint::port(WatchKind::Out, 0x00FE, 0x0001)]);
    m.key(Key::C, true);
    let (start, t0, left) = (m.frame_count(), m.peek(gtick), sym("sfx_left"));
    let (mut changed, mut clicks, mut fx_frames, mut frame) = (None, 0, 0, m.frame_count());
    while m.frame_count() < start + 60 {
        let st = m.run_frame();
        if st.breakpoint
            && let Some(StopReason::Watch { pc, .. }) = m.stop_reason()
            && (bi..bi_end).contains(&pc)
            && m.peek(left) > 0
        {
            clicks += 1;
        }
        if m.frame_count() != frame {
            frame = m.frame_count();
            fx_frames += (m.peek(left) > 0) as usize;
        }
        if m.frame_count() == start + 6 {
            m.key(Key::C, false);
        }
        if changed.is_none() && m.peek(sym("in_mode")) != mode0 {
            changed = Some(m.frame_count() - start);
        }
    }
    let moved = m.peek(gtick).wrapping_sub(t0);
    m.set_watchpoints(&[]);
    for _ in 0..40 {
        m.run_frame();
    }
    m.set_breakpoints(&[sym("title_scene.leave")]);
    m.key(Key::Enter, true);
    let start = m.frame_count();
    let mut left = None;
    while m.frame_count() < start + 100 {
        let st = m.run_frame();
        if m.frame_count() == start + 4 {
            m.key(Key::Enter, false);
        }
        if st.breakpoint && m.cpu().pc == sym("title_scene.leave") {
            left = Some((m.frame_count() - start, m.cpu().af >> 8));
            break;
        }
    }
    m.set_breakpoints(&[]);
    m.release_all_keys();
    format!(
        "C: in_mode changed {} frames after the press; the click: {fx_frames} frames, {clicks} OUTs from the Kit's beeper loop meanwhile; fireflies' updates in the 60 frames {moved}; ENTER (4 frames): the title left {} frames after the press with A = {}",
        changed.map_or("never".into(), |f| f.to_string()),
        left.map_or("never".into(), |l| l.0.to_string()),
        left.map_or("-".into(), |l| l.1.to_string())
    )
}

/// b2_'s voice A: the share of the time with tone (OUTs at most a loop
/// and a wrap apart), the mean and the longest gap in ms.
fn tone_kept(c: &Capture, pcs: &[u16; 2]) -> String {
    let ts: Vec<f64> = c.outs.iter().filter(|o| o.2 == pcs[0]).map(|o| o.0).collect();
    let total = ts.last().unwrap() - ts[0];
    let gaps: Vec<f64> = ts.windows(2).map(|w| w[1] - w[0]).filter(|&g| g > 200.0).collect();
    let lost: f64 = gaps.iter().sum();
    let mean = lost / gaps.len().max(1) as f64;
    let max = gaps.iter().cloned().fold(0.0, f64::max);
    format!(
        "tone {:.1}% of the time; gaps {:.2} ms mean, {:.2} ms longest",
        100.0 * (1.0 - lost / total),
        mean / CPU48 * 1000.0,
        max / CPU48 * 1000.0
    )
}

/// The animated variant. First the frame-locked hook (the AY title's
/// loop as b2_'s hook, a tick a frame): its timing shows why it cannot
/// work. Then the sliced variant (the release's title loop, b2_ in the
/// idle time): built, measured; its tapes, WAV and spectrogram into
/// `out`, the report into `report`.
fn animated(gw: &Song, rel: &zx_pack::BuildOutput, var: &Variant, after: &Capture, out: &Path, all: &mut String) -> Variant {
    let mut text = String::new();
    let report = &mut text;
    let frame_s = 69_888.0 / CPU48;
    let base = BeeperOptions { tick_seconds: frame_s, ..BeeperOptions::default() };
    let n = 1300;

    // the frame-locked hook
    let probe_t = 30_000;
    let probe_song = to_beeper(gw, &BeeperOptions { hook_t: probe_t, ..base }).unwrap();
    let probe = variant(&probe_song, &b2_title_anim(probe_t as u32), Kind::Frozen).unwrap_or_else(|e| panic!("{e}"));
    let mut m = boot(Model::Spectrum48k, false, &probe.out, "glimmerwood.tap");
    let hp = hook_probe(&mut m, &probe.symbols, 1150);
    let _ = writeln!(report, "\n== animated title\n-- b2_ with the AY title's loop as its hook, a tick a frame ({probe_t} T declared): {}", hp.show());
    let mut m = boot(Model::Spectrum128k, false, &var.out, "glimmerwood.tap");
    let a128 = anim_run(&mut m, &var.symbols, n, 14_362, 228);
    let mut m = boot(Model::Spectrum48k, false, &probe.out, "glimmerwood.tap");
    let locked = anim_run(&mut m, &probe.symbols, n, 14_336, 224);
    let _ = writeln!(report, "fireflies against the AY title: {}", compare_anim(&a128, &locked));

    // the sliced variant: the song for in-loop pitches (the gaps are the
    // title's work, ~58 000 T: bursts) and a 48K frame a tick
    let hook_t = hp.work_mean.round().min(65_000.0) as u16;
    let song = to_beeper(gw, &BeeperOptions { hook_t, ..base }).unwrap();
    let v = variant(&song, B2_SLICE, Kind::Sliced).unwrap_or_else(|e| panic!("{e}"));
    let parts: Vec<String> = v.parts.iter().map(|(at, _, n)| format!("{n} at ${at:04X}")).collect();
    let _ = writeln!(report, "\n-- b2_ in the idle time (the release's title loop; converted for a 48K frame a tick, gaps of {hook_t} T): b2_ code + song {} bytes, packed into {}", v.raw, parts.join(", "));
    for ext in ["tap", "tzx"] {
        std::fs::write(out.join(format!("glimmerwood-b2-anim.{ext}")), v.file(&format!("glimmerwood.{ext}")).unwrap()).unwrap();
    }
    let mut m = boot(Model::Spectrum48k, false, &v.out, "glimmerwood.tap");
    let _ = writeln!(report, "{}", slice_probe(&mut m, &v.symbols, 1300));

    // the animation: 128K (the AY) against the 48K variant and the
    // release's 48K title, from the title's first frame, pages turning
    let mut m = boot(Model::Spectrum48k, false, &v.out, "glimmerwood.tap");
    let b48 = anim_run(&mut m, &v.symbols, n, 14_336, 224);
    let mut m = boot(Model::Spectrum48k, false, rel, "glimmerwood.tap");
    let r48 = anim_run(&mut m, &rel.symbols, n, 14_336, 224);
    let _ = writeln!(report, "fireflies against the AY title: {}", compare_anim(&a128, &b48));
    let _ = writeln!(report, "the release's 48K title against the AY title: {}", compare_anim(&a128, &r48));
    let _ = writeln!(report, "the variant against the release's 48K title: {}", compare_anim(&r48, &b48));
    for (name, r) in [("AY title (128K)", &a128), ("release title (48K)", &r48), ("b2_ idle-time title (48K)", &b48), ("frame-locked hook (48K)", &locked)] {
        let _ = writeln!(
            report,
            "sprite writes to the bitmap after the beam had shown the byte, {name}: {} of {} writes, in {} of {} frames with writes",
            r.behind,
            r.writes,
            r.behind_frames,
            r.frames_with_writes
        );
    }

    // the sound
    let keep = |m: &mut Machine, s: &[(String, u16)]| poke_word(m, sym_of(s, "g_title"), 400);
    let frames = gw.duration_frames() as usize;
    let mut m = boot(Model::Spectrum48k, false, &v.out, "glimmerwood.tap");
    let c = capture(&mut m, &[sym_of(&v.symbols, "b2_event")], frames, true, 69_888, &|m| keep(m, &v.symbols));
    write_wav(out, "glimmerwood-48k-b2-anim", &c.audio);
    spectrogram(out, "glimmerwood-48k-b2-anim", &mono(&c.audio), Some(&song));
    let pcs = voice_pcs(&v.symbols);
    let _ = writeln!(report, "{}", measure(&c, Some(&pcs), &song).show());
    let (bz, bz_all) = gate_buzz(&c, &pcs, CPU48 / 69_888.0);
    let (fz, fz_all) = gate_buzz(after, &voice_pcs(&var.symbols), 1.0 / TICK_S);
    let _ = writeln!(
        report,
        "voice A: the idle-time variant {}; the frozen variant {}\nbuzz (voice A's tone as a gate: its lines at the frame rate, and its harmonics to 1 kHz, against its mean): idle-time {bz:+.1} dB ({bz_all:+.1} dB all lines), frozen {fz:+.1} dB ({fz_all:+.1} dB)",
        tone_kept(&c, &pcs),
        tone_kept(after, &voice_pcs(&var.symbols)),
    );
    let _ = writeln!(report, "the song's pitches (in-loop, the bursts' own): {}", song.summary().lines().nth(1).unwrap_or(""));
    for (name, model, b, syms) in [("AY (128K)", Model::Spectrum128k, &var.out, &var.symbols), ("release (48K)", Model::Spectrum48k, rel, &rel.symbols), ("idle-time variant (48K)", Model::Spectrum48k, &v.out, &v.symbols)] {
        let mut m = boot(model, false, b, "glimmerwood.tap");
        let _ = writeln!(report, "{name}: {}", second_title(&mut m, syms));
    }
    let mut demos = Vec::new();
    for (model, b, syms) in [(Model::Spectrum48k, rel, &rel.symbols), (Model::Spectrum48k, &v.out, &v.symbols)] {
        let mut m = boot(model, false, b, "glimmerwood.tap");
        demos.push(demo_run(&mut m, syms, 600));
    }
    let changes = |h: &Vec<u64>| h.windows(2).filter(|w| w[0] != w[1]).count();
    let _ = writeln!(
        report,
        "the demo, 600 frames from its start (48K): the picture changed in {} frames (release), {} (variant); the same picture in {} of 600 frames (random seed at its start: ${:04X}, ${:04X})",
        changes(&demos[0].0),
        changes(&demos[1].0),
        demos[0].0.iter().zip(&demos[1].0).filter(|(a, b)| a == b).count(),
        demos[0].1,
        demos[1].1
    );
    for (name, model, b) in [("AY title (128K)", Model::Spectrum128k, &var.out), ("release (48K)", Model::Spectrum48k, rel), ("idle-time variant (48K)", Model::Spectrum48k, &v.out)] {
        let syms = if std::ptr::eq(b, rel) { &rel.symbols } else if std::ptr::eq(b, &var.out) { &var.symbols } else { &v.symbols };
        let mut m = boot(model, false, b, "glimmerwood.tap");
        let _ = writeln!(report, "keys, {name}: {}", keys_run(&mut m, syms));
    }

    // the folded song: does it fit?
    let fold = to_beeper(gw, &BeeperOptions { hook_t, fold: Some(Fold::default()), ..base }).unwrap();
    match variant(&fold, B2_SLICE, Kind::Sliced) {
        Ok(f) => {
            for ext in ["tap", "tzx"] {
                std::fs::write(out.join(format!("glimmerwood-b2-anim-fold.{ext}")), f.file(&format!("glimmerwood.{ext}")).unwrap()).unwrap();
            }
            let _ = writeln!(report, "folded, in the idle time: fits ({} bytes); glimmerwood-b2-anim-fold.tap", f.raw);
        }
        Err(e) => {
            let _ = writeln!(report, "folded, in the idle time: does not fit: {e}");
        }
    }
    std::fs::write(out.join("beep_ab-anim.txt"), &text).unwrap();
    all.push_str(&text);
    v
}

// ------------------------------------------------------------ builds

/// A variant build: the tapes, its symbols (with the b2_ code's, which
/// it holds compressed), the packed parts' sizes and the raw size.
struct Variant {
    out: zx_pack::BuildOutput,
    symbols: Vec<(String, u16)>,
    parts: Vec<(u16, usize, usize)>,
    raw: usize,
}

impl Variant {
    fn file(&self, name: &str) -> Option<&[u8]> {
        self.out.file(name)
    }
}

/// Where the packed b2_ code may lie besides the data area's end: places
/// that nothing touches between loading and the first title (when it is
/// unpacked): the light map's end and the gap after it, $6000-$61FF (the
/// tape's BASIC loader needs the RAM below; the light map is the game's, and the fireflies' on
/// the title), the IM2 page's gaps around the ISR jump at $BFBF and the
/// end of the sprites (below the autopilot's queue at $F700).
/// (start, capacity)
const PARTS: [(u16, usize); 4] = [(0x6000, 0x200), (0xBF01, 0xBE), (0xBFC2, 0x3E), (0xF6C0, 0x40)];

/// The release project with the 48K title on b2_ when no AY answers.
///
/// Glimmerwood is full (4 bytes free in the cold area, 215 in the data
/// area), but on a 48K without an AY the zx-music PT3 player and title
/// module ($C000-$CBA8, 3001 bytes) are never used: b2_ (the engine, the
/// song, the title loop) is assembled there and stored zx0-packed in
/// pieces (the data area's end, where the Kit-format title song was,
/// which only the release's 48K title played; and the runtime places of
/// PARTS).
/// The title unpacks it once, the first time it finds no AY. Two builds:
/// A with the b2_ code at $C000 in place of the PT3 player (its bytes
/// and symbols), B the variant (the release's cold area, the pieces).
/// Panics if the release text moved or the pieces do not fit.
/// How the variant's title plays b2_: `Frozen`, title_b2's own loop
/// (b2_play with a hook, the screen still); `Sliced`, the release's
/// title loop with b2_ in frame_sync's idle time (title_b2 on, +3 off).
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Frozen,
    Sliced,
}

fn variant(song: &BeeperSong, title_code: &str, kind: Kind) -> Result<Variant, String> {
    let base: Project = ferrite_games::showcase::project();
    let text = |f: &str| String::from_utf8(base.read(f).unwrap()).unwrap();
    let edit = |s: String, old: &str, new: &str| -> String {
        assert_eq!(s.matches(old).count(), 1, "the release text moved: {old:?}");
        s.replace(old, new)
    };
    let rel = base.build(&base.manifest().unwrap()).unwrap_or_else(|e| panic!("{e}")).output;
    let rsym = |n: &str| sym_of(&rel.symbols, n);
    let pt3_size = rsym("mod_dzx0") - rsym("mod_pt3");
    // the data area: the Kit-format title song out
    let music = text("gen/music.asm");
    let (t0, t1) = (music.find("song_title:\n").unwrap(), music.find("song_game:\n").unwrap());
    let music = format!("{}{}", &music[..t0], &music[t1..]);
    // title.asm: the choice, the jump, the AY mute
    let mut title = text("title.asm");
    title = edit(
        title,
        "        ld a,(machine)\n        or a\n        jr z,.beep\n        ld hl,pt3_title",
        "        call b2t_select         ; (variant) A = 1: the AY (a 128K, or a 48K with one)\n        or a\n        jr z,.beep\n        ld hl,pt3_title",
    );
    let beep = ".beep:  ld hl,song_title        ; 48K: the kit's player, lead on the beeper\n        call mus_play\n        ld a,1\n        ld (mus_beep),a\n        xor a\n        ld (mus_lead),a\n";
    let mute = "        ld a,(machine)\n        or a\n        call nz,pt3_mute";
    if kind == Kind::Frozen {
        title = edit(title, beep, ".beep:  jp title_b2              ; (variant) a 48K without an AY: b2_ (unpacked)\n");
        title = edit(title, mute, "        ld a,(b2t_ay)\n        or a\n        call nz,pt3_mute");
    } else {
        title = edit(title, beep, ".beep:  call title_b2            ; (variant) a 48K without an AY: b2_ in the idle time\n        xor a\n");
        title = edit(title, mute, "        call b2t_leave          ; (variant) the AY quiet, or b2_ off");
    }
    let main = text("main.asm");

    // build A: the b2_ code at $C000 instead of the PT3 player
    let pt3_equs: String = ["pt3_init", "pt3_play", "pt3_mute", "pt3_title", "pt3_vars_end"].iter().map(|n| format!("{n} equ ${:04X}\n", rsym(n))).collect();
    let main_a = edit(
        main.clone(),
        "mod_pt3:\n        include \"gen/pt3.asm\"\n",
        &format!("mod_pt3:\n        include \"gen/b2_blob.asm\"\nb2t_raw_end:\n        assert b2t_raw_end <= mod_pt3+{pt3_size}\n        ds mod_pt3+{pt3_size}-b2t_raw_end\n{pt3_equs}"),
    );
    let blob = format!("        include \"../../kit/beep2.asm\"\n{title_code}{}", song.to_asm("b2_song_title"));
    let build = |main: String, select: String| -> zxc::project::ProjectBuild {
        let mut p = ferrite_games::showcase::project();
        p.generated.insert("main.asm".into(), main.into_bytes());
        p.generated.insert("gen/music.asm".into(), music.clone().into_bytes());
        p.generated.insert("title.asm".into(), format!("{title}\n{select}").into_bytes());
        p.generated.insert("gen/b2_blob.asm".into(), blob.clone().into_bytes());
        p.build(&p.manifest().unwrap()).unwrap_or_else(|e| panic!("{e}"))
    };
    let ab = build(main_a, select_code(None, 0, kind));
    let image = image_of(&ab, sym_of(&ab.output.symbols, "mod_pt3"), sym_of(&ab.output.symbols, "b2t_raw_end"));
    let a = ab.output;
    let asym = |n: &str| sym_of(&a.symbols, n);
    let start = asym("mod_pt3");
    // the pieces: as much as packs into each place
    let first = (asym("b2t_part1"), 0x8000 - asym("b2t_part1") as usize - 16);
    let places: Vec<(u16, usize)> = std::iter::once(first).chain(PARTS).collect();
    let mut parts = Vec::new();
    let mut pos = 0;
    for &(at, cap) in &places {
        if pos == image.len() {
            break;
        }
        let (mut lo, mut hi) = (0, image.len() - pos);
        while lo < hi {
            let mid = (lo + hi).div_ceil(2);
            if zx_pack::zx0::compress(&image[pos..pos + mid]).len() <= cap { lo = mid } else { hi = mid - 1 }
        }
        let packed = zx_pack::zx0::compress(&image[pos..pos + lo]);
        assert_eq!(zx_pack::zx0::decompress(&packed).unwrap(), &image[pos..pos + lo]);
        parts.push((at, pos, packed));
        pos += lo;
    }
    if pos != image.len() {
        return Err(format!("b2_ ({} bytes) does not pack into {:?} ({} bytes left)", image.len(), places, image.len() - pos));
    }
    // build B: the release's cold area; the pieces
    let mut main_b = main;
    let mut more = String::new();
    for (k, (at, _, packed)) in parts.iter().enumerate().skip(1) {
        more += &format!("        org ${at:04X}\n{}", ferrite_games::assets::bytes_asm(&format!("b2t_part{}", k + 1), packed));
    }
    main_b = edit(main_b, "        end start", &format!("{more}\n        end start"));
    let b = build(main_b, select_code(Some((&parts, start)), asym("title_b2"), kind)).output;
    assert!(sym_of(&b.symbols, "b2t_part1") <= parts[0].0, "the data area grew between the builds");
    let mut symbols = b.symbols.clone();
    for (n, v) in &a.symbols {
        if !symbols.iter().any(|(m, _)| m == n) {
            symbols.push((n.clone(), *v));
        }
    }
    let parts = parts.iter().map(|(at, pos, packed)| (*at, *pos, packed.len())).collect();
    Ok(Variant { out: b, symbols, parts, raw: image.len() })
}

/// Bytes start..end of a build's image.
fn image_of(b: &zxc::project::ProjectBuild, start: u16, end: u16) -> Vec<u8> {
    let mut mem = vec![0u8; 65536];
    for (at, bytes) in b.build.image() {
        mem[at as usize..at as usize + bytes.len()].copy_from_slice(&bytes);
    }
    mem[start as usize..end as usize].to_vec()
}

/// b2t_select (in the data area, after the title code), then the first
/// packed piece. `parts`: none in build A (the code's size does not
/// matter: only the piece comes after it).
/// The packed pieces: (where, offset in the image, bytes).
type Parts = Vec<(u16, usize, Vec<u8>)>;

fn select_code(parts: Option<(&Parts, u16)>, title_b2: u16, kind: Kind) -> String {
    let mut s = String::from(
        "; (variant) b2t_select: A = 1 if the title plays the AY (a 128K, or a\n\
         ; 48K where snd_ay48 finds one; on a 48K nothing else writes the AY).\n\
         ; Else b2_ is unpacked over the PT3 player (once) and A = 0.\n\
         b2t_select:\n        ld a,(machine)\n        or a\n        jr nz,.ay\n        call snd_ay48\n        or a\n        jr nz,.ay\n\
         \x20       ld a,(b2t_unpacked)\n        or a\n        jr nz,.no\n        inc a\n        ld (b2t_unpacked),a\n",
    );
    match parts {
        Some((parts, start)) => {
            for (k, (_, pos, _)) in parts.iter().enumerate() {
                s += &format!("        ld hl,b2t_part{}\n        ld de,${:04X}\n        call dzx0\n", k + 1, start + *pos as u16);
            }
            s += &format!("title_b2 equ ${title_b2:04X}\n");
        }
        None => {
            for k in 0..=PARTS.len() {
                s += &format!("        ld hl,0\n        ld de,${:04X}\n        call dzx0 ; {k}\n", 0xC000);
            }
        }
    }
    s += ".no:    xor a\n.ay:    ld (b2t_ay),a\n        ret\nb2t_ay: db 0\nb2t_unpacked: db 0\n        include \"../kit/ay48.asm\"\n";
    if kind == Kind::Sliced {
        s += "; (variant) b2t_leave: the title leaves: the AY quiet, or b2_ off.\n\
               b2t_leave:\n        ld a,(b2t_ay)\n        or a\n        jp nz,pt3_mute\n        jp title_b2+3\n";
    }
    if let Some((parts, _)) = parts {
        s += &ferrite_games::assets::bytes_asm("b2t_part1", &parts[0].2);
    } else {
        s += "b2t_part1:\n";
    }
    s
}

/// The variant's b2_ title code (assembled at $C000 in place of the PT3
/// player, uncontended on the 48K; the song after it).
const B2_TITLE: &str = r#"
; =====================================================================
; Glimmerwood variant (an A/B build, not the release): the title tune on
; b2_ (Kit module beep2) on a 48K without an AY.
; =====================================================================
B2T_HOOK_T  equ 136             ; b2t_hook's T-states, no key: 134 and a little contention

; title_b2: title_scene's loop for b2_: the page is drawn, then the tune
; plays until a key (menu_keys decides) or the page's time is up.
title_b2:
        xor a
        ld (g_tcount),a
        ld (b2t_on),a
        call flies_init
.page:  call title_page
        call frame_sync         ; the page (and fireflies) on the screen
        call bg_apply
        call spr_render
        ld hl,TITLE_PAGE_FRAMES ; (ticks: 50 a second)
        ld (g_title),hl
.go:    ld de,b2t_hook
        ld bc,B2T_HOOK_T
        ld a,(b2t_on)
        or a
        jr nz,.cont
        inc a
        ld (b2t_on),a
        ld hl,b2_song_title
        call b2_play
        jr .why
.cont:  call b2_cont
.why:   cp 2
        jr z,.next
        call menu_keys          ; A = next scene, or $FF
        cp $FF
        jr nz,.leave
        call frame_sync         ; what the key changed, on the screen
        call bg_apply
        call spr_render
        call wait_release
        jr .go
.next:  ld hl,g_tcount          ; next page; after a few, the demo
        inc (hl)
        ld a,(hl)
        cp TITLE_PAGES_DEMO
        jr nc,.demo
        ld hl,g_tpage
        ld a,(hl)
        inc a
        cp 3
        jr c,.p
        xor a
.p:     ld (hl),a
        jr .page
.demo:  ld a,SC_DEMO
.leave: push af
        call mus_stop
        pop af
        ret

; b2t_hook: once a tick: A = 2 when the page's time is up, 1 on a key
; (or Kempston fire), else 0.
b2t_hook:
        ld hl,(g_title)
        dec hl
        ld (g_title),hl
        ld a,h
        or l
        ld a,2
        ret z
        xor a
        in a,($FE)
        cpl
        and $1F
        ld a,1
        ret nz
        ld a,(in_mode)
        cp CTRL_KEMP
        ld a,0
        ret nz
        in a,($1F)
        and $10
        ret z
        ld a,1
        ret

b2t_on: db 0                    ; b2_play done (b2_cont goes on)
"#;

/// The animated variant's title code: `title_b2` as before, but the hook
/// is the AY title's loop body (frame_sync, bg_apply, spr_render,
/// flies_update, menu_keys, the page's time), so every tick is one 48K
/// frame and the title animates exactly as on the AY. The song is
/// converted with a 48K frame for a tick and `hook_t` = the hook's work
/// (the interrupt to its return, at most, and the way to the HALT):
/// its sound ends before the next interrupt, the HALT in frame_sync
/// takes up the rest. Music only gets the time the title leaves.
fn b2_title_anim(hook_t: u32) -> String {
    format!(
        r#"
; =====================================================================
; Glimmerwood variant (an A/B build, not the release): the title tune on
; b2_ (Kit module beep2) on a 48K without an AY, the title animated as on
; the AY: the hook is the AY title's loop, once a frame (a tick is a 48K
; frame: the hook waits for it), and the music has what is left.
; =====================================================================
B2T_HOOK_T  equ {hook_t}           ; the hook's work, at most (measured)

; title_b2: title_scene's loop for b2_: a page, then the tune plays (the
; hook animates and reads the menu keys) until the page's time is up or
; menu_keys starts the game.
title_b2:
        xor a
        ld (g_tcount),a
        ld (b2t_on),a
        call flies_init
.page:  call title_page
        ld hl,TITLE_PAGE_FRAMES
        ld (g_title),hl
.go:    ld de,b2t_hook
        ld bc,B2T_HOOK_T
        ld a,(b2t_on)
        or a
        jr nz,.cont
        inc a
        ld (b2t_on),a
        ld hl,b2_song_title
        call b2_play
        jr .why
.cont:  call b2_cont
.why:   cp $80
        jr z,.next
        or a
        jr nz,.leave            ; menu_keys: a scene
        ld (b2t_on),a           ; the song ended: again
        jr .go
.next:  ld hl,g_tcount          ; next page; after a few, the demo
        inc (hl)
        ld a,(hl)
        cp TITLE_PAGES_DEMO
        jr nc,.demo
        ld hl,g_tpage
        ld a,(hl)
        inc a
        cp 3
        jr c,.p
        xor a
.p:     ld (hl),a
        jr .page
.demo:  ld a,SC_DEMO
.leave: push af
        call mus_stop
        pop af
        ret

; b2t_hook: once a tick, the AY title's loop: A = $80 when the page's
; time is up, SC_GAME when menu_keys starts the game, else 0.
b2t_hook:
        ei
        call frame_sync         ; the frame's start (interrupts on for it)
.sync:  di
        call bg_apply
        call spr_render         ; (its blits end with EI)
        di
.drawn: call flies_update
.moved: ei                      ; (menu_keys may wait for frames)
        call menu_keys          ; A = SC_GAME, or $FF
        di
.keys:  cp $FF
        ret nz
        ld hl,(g_title)
        dec hl
        ld (g_title),hl
        ld a,h
        or l
        ld a,$80
        ret z
        xor a
        ret

b2t_on: db 0                    ; b2_play done (b2_cont goes on)
"#
    )
}

/// The sliced variant's code (in the b2_ blob): the title is the
/// release's own loop, as on the AY; b2_ plays in frame_sync's idle time
/// (the HALT's place) until the frame's interrupt, whose ISR hook turns
/// the sound loops' jumps to their ends. One song tick a frame.
const B2_SLICE: &str = r#"
; =====================================================================
; Glimmerwood variant (an A/B build, not the release): on a 48K without
; an AY the title's tune is b2_'s, played only in the time the title
; leaves. The title runs its own loop, as on the AY; frame_sync's idle
; hook (the HALT's place) reads the song's ticks due (one a frame) and
; plays b2_'s voices until the frame's interrupt; the ISR hook turns the
; sound loops' jumps (b2_sound's and the drums') to their ends, so the
; next frame starts at once. Music gets only what the title leaves.
; =====================================================================

; title_b2: on (the title starts: the song from its beginning); +3: off
; (the title leaves). The hooks go back as they were.
title_b2:
        jp b2s_on
        jp b2s_off

b2s_on: ld hl,b2_song_title     ; the song set up: b2_play stops at its
        ld de,b2s_stop          ; first hook (the first tick read, not
        ld bc,0                 ; played)
        call b2_play
        ld hl,b2_wait
        dec (hl)
        ld a,(frames)
        ld (b2s_frame),a
        ld hl,(isr_hook+1)      ; the hooks: ours, then the Kit's
        ld (b2s_isr.next+1),hl
        ld hl,(idle_hook+1)
        ld (b2s_idle.fx+1),hl
        ld hl,b2s_isr
        ld (isr_hook+1),hl
        ld hl,b2s_idle
        ld (idle_hook+1),hl
        jr b2s_go

b2s_off:
        ld hl,(b2s_isr.next+1)
        ld (isr_hook+1),hl
        ld hl,(b2s_idle.fx+1)
        ld (idle_hook+1),hl
; b2s_go: the sound loops' own jumps (they run until the ISR's turn).
b2s_go: ld a,(b2_sound.loop-(b2_sound.borb+9))&255
        ld (b2_sound.borb+8),a
        ld a,(b2_drums.noise-(b2_drums.sparse-1))&255
        ld (b2_drums.sparse-2),a
        ld a,(b2_drums.sparse-(b2_drums.kick-5))&255
        ld (b2_drums.kick-6),a
        ld a,$FD
        ld (b2_drums.kd+2),a
b2s_stop:
        ld a,1                  ; (b2_play's hook: stop)
        ret

; b2s_isr: the ISR hook: the sound loops end at their next jump (128 T
; at most); then the hook that was there (the Kit's sound effects).
b2s_isr:
        ld a,2
        ld (b2_sound.borb+8),a
        ld a,(b2_drums.end-(b2_drums.sparse-1))&255
        ld (b2_drums.sparse-2),a
        ld a,(b2_drums.end-(b2_drums.kick-5))&255
        ld (b2_drums.kick-6),a
        ld a,(b2_drums.end-(b2_drums.kd+3))&255
        ld (b2_drums.kd+2),a
.next:  jp 0                    ; (patched)

; b2s_idle: frame_sync's idle hook (interrupts on). A key's sound effect
; first (the Kit's idle loop plays it); else the song's ticks due, then
; the tick's drum and the voices until the interrupt. A song without a
; loop holds its last notes (the title's loops). Keeps BC' DE' HL'.
b2s_idle:
        ld a,(snd_period)
        or a
.fx:    jp nz,0                 ; (patched: the Kit's idle hook)
        call b2s_go             ; (an interrupt meanwhile: seen below)
        ld hl,frames
.due:   ld a,(last_frame)
        cp (hl)
        ret nz                  ; the interrupt came: the frame's work
        ld a,(hl)
        ld hl,b2s_frame
        cp (hl)
        jr z,.play
        inc (hl)                ; a tick due (one a frame)
        ld a,(b2_wait)
        or a
        call z,b2_event
        call b2_voices
        ld hl,b2_wait
        dec (hl)
        ld hl,frames
        jr .due
.play:  exx
        push bc
        push de
        push hl
        ld a,(b2_drum)
        or a
        call nz,b2_drums
        ld hl,$FFFF             ; until the interrupt
        call b2_sound
        pop hl
        pop de
        pop bc
        exx
        ret

b2s_frame: db 0                 ; frames (low byte) at the last tick read
"#;

/// A song on b2_ in a bare program (beeper_music's preview driver, code
/// at $8000) on a 48K: the capture and the program's symbols.
fn bare(b: &BeeperSong, frames: usize) -> (Capture, Vec<(String, u16)>) {
    let a = z80_asm::assemble(&b.program_source(0x8000)).unwrap_or_else(|e| panic!("{e:?}"));
    let syms: Vec<(String, u16)> = a.symbols.clone();
    let mut m = Machine::new(Model::Spectrum48k);
    m.set_sample_rate(RATE as f64);
    for _ in 0..50 {
        m.run_frame();
    }
    for (at, bytes) in &a.chunks {
        for (i, &v) in bytes.iter().enumerate() {
            m.poke(at + i as u16, v);
        }
    }
    m.cpu_mut().pc = sym_of(&syms, "start");
    let c = capture(&mut m, &[sym_of(&syms, "b2_event")], frames, true, 69_888, &|_| {});
    (c, syms)
}

fn sym_of(s: &[(String, u16)], n: &str) -> u16 {
    s.iter().find(|(x, _)| x == n).unwrap_or_else(|| panic!("no symbol {n}")).1
}

/// The OUT instructions of b2_'s two voices.
fn voice_pcs(s: &[(String, u16)]) -> [u16; 2] {
    [sym_of(s, "b2_sound.bora") + 2, sym_of(s, "b2_sound.borb") + 3]
}

fn poke_word(m: &mut Machine, at: u16, v: u16) {
    m.poke(at, v as u8);
    m.poke(at + 1, (v >> 8) as u8);
}

fn boot(model: Model, ay_on_48k: bool, out: &zx_pack::BuildOutput, file: &str) -> Machine {
    let mut m = Machine::new(model);
    m.set_options(Options { tape_sound: false, ay_on_48k, ..Default::default() });
    m.set_sample_rate(RATE as f64);
    m.load_file(file, out.file(file).unwrap()).unwrap();
    m
}

// ------------------------------------------------------------ capture

struct Capture {
    /// OUTs to $FE: (T from the song's start, value, PC of the OUT).
    outs: Vec<(f64, u8, u16)>,
    /// Stereo samples at RATE from the song's start.
    audio: Vec<f32>,
}

/// Run to each of `origin` in turn (the last is the song's frame 0),
/// then `frames` ticks of the song: the OUTs (if `watch`) and the audio.
/// `keep` runs once a frame (keeps the title on its page).
fn capture(m: &mut Machine, origin: &[u16], frames: usize, watch: bool, frame_t: u64, keep: &dyn Fn(&mut Machine)) -> Capture {
    let clock = if frame_t == 69_888 { CPU48 } else { 3_546_900.0 };
    let now = |m: &Machine| m.frame_count() * frame_t + m.frame_tstate() as u64;
    let mut junk = Vec::new();
    for &pc in origin {
        m.set_breakpoints(&[pc]);
        let mut n = 0;
        loop {
            let st = m.run_frame();
            m.take_audio(&mut junk);
            junk.clear();
            if st.breakpoint && m.cpu().pc == pc {
                break;
            }
            n += 1;
            assert!(n < 8000, "{pc:04X} not reached");
        }
    }
    m.set_breakpoints(&[]);
    let t0 = now(m);
    m.take_audio(&mut junk);
    let skip = (m.frame_tstate() as f64 / clock * RATE as f64).round() as usize * 2;
    if watch {
        m.set_watchpoints(&[Watchpoint::port(WatchKind::Out, 0x00FE, 0x0001)]);
    }
    let len = frames as f64 * TICK_S;
    let end = t0 + ((len + 0.1) * clock) as u64;
    let (mut outs, mut audio) = (Vec::new(), Vec::new());
    let mut frame = m.frame_count();
    while now(m) < end {
        let st = m.run_frame();
        if st.breakpoint
            && let Some(StopReason::Watch { value, pc, .. }) = m.stop_reason()
        {
            outs.push(((now(m) - t0) as f64 * CPU48 / clock, value, pc));
        }
        if m.frame_count() != frame {
            frame = m.frame_count();
            keep(m);
            m.take_audio(&mut audio);
        }
    }
    m.set_watchpoints(&[]);
    m.take_audio(&mut audio);
    let audio: Vec<f32> = audio.into_iter().skip(skip).take((len * RATE as f64) as usize * 2).collect();
    Capture { outs, audio }
}

/// The variant's title on b2_: let the page's time run out once and
/// measure the longest gap between OUTs (the page redrawn).
fn page_turn_gap(m: &mut Machine, s: &[(String, u16)]) -> f64 {
    poke_word(m, sym_of(s, "g_title"), 3);
    let now = |m: &Machine| m.frame_count() * 69_888 + m.frame_tstate() as u64;
    m.set_watchpoints(&[Watchpoint::port(WatchKind::Out, 0x00FE, 0x0001)]);
    let (mut last, mut gap) = (None, 0u64);
    let end = m.frame_count() + 50;
    while m.frame_count() < end {
        if m.run_frame().breakpoint {
            let t = now(m);
            if let Some(l) = last {
                gap = gap.max(t - l);
            }
            last = Some(t);
        }
    }
    m.set_watchpoints(&[]);
    gap as f64
}

fn ay_render(song: &Song, frames: usize) -> Vec<f32> {
    let module = zx_music::to_pt3(song).unwrap();
    let mut p = Pt3Player::new(&module);
    let fr = p.frames(frames);
    render_frames(&fr, &RenderOptions { sample_rate: RATE, ..RenderOptions::default() })
}

fn mono(st: &[f32]) -> Vec<f32> {
    st.chunks(2).map(|c| (c[0] + c.get(1).copied().unwrap_or(c[0])) * 0.5).collect()
}

fn write_wav(dir: &Path, name: &str, stereo: &[f32]) {
    std::fs::write(dir.join(format!("{name}.wav")), wav(stereo, 2, RATE)).unwrap();
}

// ------------------------------------------------------------ measures

#[derive(Default)]
struct Measures {
    /// per AY melody note: cents off
    cents: Vec<f64>,
    /// per frame of a melody note: the part with tone
    presence: Vec<f64>,
    /// onsets: (AY time, drift) in ms
    drift: Vec<(f64, f64)>,
    onsets: usize,
    bass: (usize, usize),
    /// per measured note: (first frame, AY note)
    worst_note: Vec<(usize, i32)>,
    /// per measured note: the AY's pitch leaves the note table (vibrato,
    /// a slide, detune: the beeper version plays the nearest note)
    moving: Vec<bool>,
}

fn median(v: &[f64]) -> f64 {
    if v.is_empty() {
        return f64::NAN;
    }
    let mut s = v.to_vec();
    s.sort_by(|a, b| a.partial_cmp(b).unwrap());
    s[s.len() / 2]
}

impl Measures {
    fn show(&self) -> String {
        let abs: Vec<f64> = self.cents.iter().map(|c| c.abs()).collect();
        let worst = abs.iter().cloned().fold(0.0, f64::max);
        let wi = abs.iter().position(|&c| c == worst).unwrap_or(0);
        let (wf, wn) = self.worst_note.get(wi).copied().unwrap_or((0, 0));
        let pick = |moving: bool| -> Vec<f64> { abs.iter().zip(&self.moving).filter(|x| *x.1 == moving).map(|x| *x.0).collect() };
        let (steady, moving) = (pick(false), pick(true));
        let split = if moving.is_empty() {
            String::new()
        } else {
            format!(
                "\n  AY notes on the note table: {} measured, median {:.2} cents, worst {:.2}; AY pitches between notes (vibrato, slides, detune: b2_ plays the nearest note): {}, median {:.2}, worst {:.2}",
                steady.len(),
                median(&steady),
                steady.iter().cloned().fold(0.0, f64::max),
                moving.len(),
                median(&moving),
                moving.iter().cloned().fold(0.0, f64::max)
            )
        };
        let pres_min = self.presence.iter().cloned().fold(1.0, f64::min);
        let ok = self.presence.iter().filter(|&&p| p >= 0.9).count();
        let (last, maxd) = (self.drift.last().map_or(f64::NAN, |d| d.1), self.drift.iter().map(|d| d.1.abs()).fold(0.0, f64::max));
        // least squares slope, ms per minute
        let n = self.drift.len() as f64;
        let (mx, my) = (self.drift.iter().map(|d| d.0).sum::<f64>() / n, self.drift.iter().map(|d| d.1).sum::<f64>() / n);
        let sxy: f64 = self.drift.iter().map(|d| (d.0 - mx) * (d.1 - my)).sum();
        let sxx: f64 = self.drift.iter().map(|d| (d.0 - mx) * (d.0 - mx)).sum();
        let slope = sxy / sxx * 60_000.0;
        format!(
            "melody pitch: {} notes measured, median {:.2} cents off, worst {:.2} (the note at frame {wf}, {wn:+} semitones from A4){split}\n\
             onsets: {} of {} found; drift at the end {:+.2} ms, largest {:.2} ms, trend {:+.2} ms a minute\n\
             tone presence in frames of a melody note: median {:.1}%, lowest {:.1}%, {:.1}% of {} frames at 90% or more\n\
             bass line: {}",
            self.cents.len(),
            median(&abs),
            worst,
            self.drift.len(),
            self.onsets,
            last,
            maxd,
            slope,
            100.0 * median(&self.presence),
            100.0 * pres_min,
            100.0 * ok as f64 / self.presence.len().max(1) as f64,
            self.presence.len(),
            Bass(self.bass).show()
        )
    }
}

struct Bass((usize, usize));

impl Bass {
    fn show(&self) -> String {
        format!("present in {:.1}% of {} frames of a bass note", 100.0 * self.0.0 as f64 / self.0.1.max(1) as f64, self.0.1)
    }
}

/// The melody voice's level changes: OUTs at `pcs[0]` (b2_'s voice A),
/// or all of them (a one-voice player).
fn edges(c: &Capture, pcs: Option<&[u16; 2]>) -> Vec<(f64, bool)> {
    let mut last = None;
    let mut v = Vec::new();
    for &(t, val, pc) in &c.outs {
        if pcs.is_some_and(|p| p[0] != pc) {
            continue;
        }
        let lv = val & 0x10 != 0;
        if last.is_some_and(|l| l != lv) {
            v.push((t, lv));
        }
        last = Some(lv);
    }
    v
}

fn measure(c: &Capture, pcs: Option<&[u16; 2]>, b: &BeeperSong) -> Measures {
    let e = edges(c, pcs);
    let rising: Vec<f64> = e.iter().filter(|x| x.1).map(|x| x.0).collect();
    // b2_'s voice A: the gaps in its OUTs (start, length), longer than a
    // loop and a wrap
    let gaps: Option<Vec<(f64, f64)>> = pcs.map(|p| {
        let ts: Vec<f64> = c.outs.iter().filter(|o| o.2 == p[0]).map(|o| o.0).collect();
        ts.windows(2).filter(|w| w[1] - w[0] > 200.0).map(|w| (w[0], w[1] - w[0])).collect()
    });
    let tick = b.options.tick_seconds * CPU48;
    let mel = &b.report.melody_frames;
    let n = mel.len().min((c.outs.last().map_or(0.0, |x| x.0) / tick) as usize);
    let note = |k: usize| mel[k].map(|(_, hz)| (12.0 * (hz / 440.0).log2()).round() as i32);
    let timing = zx_music::beeper_music::EngineTiming::of_engine();
    let song_ticks = b.ticks();
    let drum_t = |t: usize| song_ticks.get(t).and_then(|x| x.drum).map_or(0.0, |d| timing.drum(d) as f64);
    let mut m = Measures::default();
    // notes: spans of frames with one AY note
    let mut k = 0;
    while k < n {
        let Some(nk) = note(k) else {
            k += 1;
            continue;
        };
        let mut j = k;
        while j < n && note(j) == Some(nk) {
            j += 1;
        }
        let hz = mel[k].unwrap().1;
        let period = CPU48 / hz;
        // The pitch over the span's whole ticks but its first and last.
        // b2_ (`gaps`: one voice's OUTs): the mean frequency. Its phase
        // stands still in the gaps between two ticks' loops (the engine's
        // work, the hook, events), so it is the frequency in the loops
        // (the mean of the periods between them, each a whole number of
        // loops) times the share of the time in loops. Drums (longer
        // gaps: the tone stops) are left out, and so are periods that end
        // or start at a gap's end (a wider pulse there starts a cycle
        // early). Against the AY's mean over those ticks (vibrato). The
        // Kit's player (`gaps` None: short bursts of tone): the median
        // period within the bursts.
        if j - k >= 3 {
            let at = |t: usize| t as f64 * tick + 2500.0 + drum_t(t);
            let (ws, we) = (at(k + 1), at(j - 1));
            let lo = rising.partition_point(|&t| t <= ws);
            let hi = rising.partition_point(|&t| t <= we);
            let mean = match &gaps {
                Some(gaps) => {
                    let g0 = gaps.partition_point(|g| g.0 < ws);
                    let g1 = gaps.partition_point(|g| g.0 < we);
                    let inside = &gaps[g0..g1];
                    let drums: f64 = inside.iter().filter(|g| g.1 > 3000.0).map(|g| g.1).sum();
                    let dead: f64 = inside.iter().filter(|g| g.1 <= 3000.0).map(|g| g.1 - 128.0).sum();
                    let ps: Vec<f64> = rising[lo..hi]
                        .windows(2)
                        .filter(|w| {
                            let n = gaps.partition_point(|g| g.0 < w[0]);
                            let ends_after = gaps.get(n).is_none_or(|g| g.0 + g.1 > w[1] + 1.0);
                            let starts_after = n == 0 || gaps[n - 1].0 + gaps[n - 1].1 < w[0] - 1.0;
                            ends_after && starts_after
                        })
                        .map(|w| w[1] - w[0])
                        .collect();
                    let window = we - ws - drums;
                    // a gap shorter than half the note's period: heard as
                    // the mean; longer: as bursts at the loop's pitch (as
                    // the converter tunes it)
                    let gap = dead / inside.iter().filter(|g| g.1 <= 3000.0).count().max(1) as f64;
                    let ay_hz = (k + 1..j - 1).map(|f| mel[f].unwrap().1).sum::<f64>() / (j - k - 2) as f64;
                    let in_loop = ps.iter().sum::<f64>() / ps.len().max(1) as f64;
                    (ps.len() >= 4).then(|| if ay_hz * gap / CPU48 < 0.5 { in_loop * window / (window - dead) } else { in_loop })
                }
                None => {
                    let ps: Vec<f64> = rising[lo..hi].windows(2).map(|w| w[1] - w[0]).filter(|&p| p < 1.5 * period && p > 0.5 * period).collect();
                    (ps.len() >= 2).then(|| median(&ps))
                }
            };
            if let Some(mean) = mean {
                let hz: Vec<f64> = (k + 1..j - 1).map(|f| mel[f].unwrap().1).collect();
                let ay = hz.iter().sum::<f64>() / hz.len() as f64;
                // every frame on a note of the song's note table?
                let on_table = hz.iter().all(|&h| b.pitches.iter().any(|p| (p.ay_hz / h - 1.0).abs() < 0.0005));
                m.moving.push(!on_table);
                m.cents.push(1200.0 * (CPU48 / ay / mean).log2());
                m.worst_note.push((k, nk));
            }
        }
        // presence in each frame
        for f in k..j {
            let (t0, t1) = (f as f64 * tick, (f + 1) as f64 * tick);
            let lo = e.partition_point(|x| x.0 < t0 - period).saturating_sub(1);
            let mut covered = 0.0;
            for w in e[lo..].windows(2) {
                if w[0].0 >= t1 {
                    break;
                }
                if w[1].0 - w[0].0 <= 1.25 * period {
                    covered += (w[1].0.min(t1) - w[0].0.max(t0)).max(0.0);
                }
            }
            m.presence.push(covered / tick);
        }
        // the onset
        if k == 0 || note(k - 1) != Some(nk) {
            m.onsets += 1;
            let at = k as f64 * tick;
            let lo = rising.partition_point(|&t| t < at - 0.3 * tick);
            for w in rising[lo..].windows(3) {
                if w[0] > at + 3.0 * tick {
                    break;
                }
                let ok = |p: f64| (p / period - 1.0).abs() < 0.04;
                if ok(w[1] - w[0]) && ok(w[2] - w[1]) {
                    m.drift.push((at / CPU48 * 1000.0, (w[0] - at) / CPU48 * 1000.0));
                    break;
                }
            }
        }
        k = j;
    }
    // drift from the first onsets' offset
    let first: Vec<f64> = m.drift.iter().take(8).map(|d| d.1).collect();
    let off = median(&first);
    for d in &mut m.drift {
        d.1 -= off;
    }
    m.bass = bass_line(&mono(&c.audio), b).0;
    m
}

fn goertzel(x: &[f32], hz: f64) -> f64 {
    let n = x.len();
    let w = 2.0 * std::f64::consts::PI * hz / RATE as f64;
    let coeff = 2.0 * w.cos();
    let (mut s1, mut s2) = (0.0f64, 0.0f64);
    for (i, &v) in x.iter().enumerate() {
        let hann = 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / n as f64).cos();
        let s = v as f64 * hann + coeff * s1 - s2;
        s2 = s1;
        s1 = s;
    }
    s1 * s1 + s2 * s2 - coeff * s1 * s2
}

fn bass_line(x: &[f32], b: &BeeperSong) -> Bass {
    const W: usize = 8192;
    let (mut yes, mut all) = (0, 0);
    for (k, f) in b.report.bass_frames.iter().enumerate() {
        let Some((_, hz)) = f else { continue };
        let centre = ((k as f64 + 0.5) * b.options.tick_seconds * RATE as f64) as usize;
        if centre < W / 2 || centre + W / 2 > x.len() {
            continue;
        }
        let win = &x[centre - W / 2..centre + W / 2];
        let note = (1..=5).map(|h| goertzel(win, hz * h as f64)).fold(0.0, f64::max);
        let mut refs = Vec::new();
        for h in 1..=5 {
            for j in [-8.0, -7.0, -6.0, -5.0, 5.0, 6.0, 7.0, 8.0] {
                refs.push(goertzel(win, hz * h as f64 * 2f64.powf(j / 12.0)));
            }
        }
        all += 1;
        if note >= 8.0 * median(&refs) {
            yes += 1;
        }
    }
    Bass((yes, all))
}

// ------------------------------------------------------------ spectrogram

fn fft(re: &mut [f64], im: &mut [f64]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let ang = -2.0 * std::f64::consts::PI / len as f64;
        for s in (0..n).step_by(len) {
            for k in 0..len / 2 {
                let (wr, wi) = ((ang * k as f64).cos(), (ang * k as f64).sin());
                let (a, b) = (s + k, s + k + len / 2);
                let (xr, xi) = (re[b] * wr - im[b] * wi, re[b] * wi + im[b] * wr);
                re[b] = re[a] - xr;
                im[b] = im[a] - xi;
                re[a] += xr;
                im[a] += xi;
            }
        }
        len <<= 1;
    }
}

/// Log-frequency spectrogram, 10 ms a column, 30 Hz - 5 kHz over 480
/// rows; the AY's melody (red) and bass (green) notes marked.
fn spectrogram(dir: &Path, name: &str, x: &[f32], b: Option<&BeeperSong>) {
    const N: usize = 4096;
    const H: usize = 480;
    let hop = RATE as usize / 100;
    let cols = x.len().saturating_sub(N) / hop;
    let (flo, fhi) = (30.0f64, 5000.0f64);
    let row_hz = |r: usize| flo * (fhi / flo).powf(1.0 - r as f64 / (H - 1) as f64);
    let mut db = vec![0.0f64; cols * H];
    let mut peak = f64::MIN;
    for c in 0..cols {
        let (mut re, mut im) = (vec![0.0; N], vec![0.0; N]);
        for i in 0..N {
            let hann = 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / N as f64).cos();
            re[i] = x[c * hop + i] as f64 * hann;
        }
        fft(&mut re, &mut im);
        for r in 0..H {
            let bin = (row_hz(r) * N as f64 / RATE as f64).round() as usize;
            let v = 10.0 * (re[bin] * re[bin] + im[bin] * im[bin] + 1e-12).log10();
            db[r * cols + c] = v;
            peak = peak.max(v);
        }
    }
    let mut img = zx_gfx::Image::new(cols.max(1), H);
    for r in 0..H {
        for c in 0..cols {
            let v = ((db[r * cols + c] - (peak - 80.0)) / 80.0).clamp(0.0, 1.0);
            img.set(c, r, heat(v));
        }
    }
    if let Some(b) = b {
        let row_of = |hz: f64| ((1.0 - (hz / flo).ln() / (fhi / flo).ln()) * (H - 1) as f64).round();
        for c in (0..cols).step_by(3) {
            let t = (c * hop + N / 2) as f64 / RATE as f64;
            let k = (t / b.options.tick_seconds) as usize;
            for (list, col) in [(&b.report.melody_frames, [255, 40, 40, 255]), (&b.report.bass_frames, [40, 255, 80, 255])] {
                if let Some(Some((_, hz))) = list.get(k) {
                    let r = row_of(*hz);
                    if r >= 0.0 && (r as usize) < H {
                        img.set(c, r as usize, col);
                    }
                }
            }
        }
    }
    std::fs::write(dir.join(format!("{name}-spectrogram.png")), img.encode_png()).unwrap();
}

fn heat(v: f64) -> [u8; 4] {
    // black -> blue -> magenta -> orange -> yellow-white
    let stops = [(0.0, [0.0, 0.0, 0.0]), (0.3, [20.0, 20.0, 120.0]), (0.55, [170.0, 30.0, 140.0]), (0.8, [250.0, 140.0, 30.0]), (1.0, [255.0, 255.0, 200.0])];
    for w in stops.windows(2) {
        let ((a, ca), (b, cb)) = (w[0], w[1]);
        if v <= b {
            let f = (v - a) / (b - a);
            let c = |i: usize| (ca[i] + (cb[i] - ca[i]) * f) as u8;
            return [c(0), c(1), c(2), 255];
        }
    }
    [255, 255, 200, 255]
}
