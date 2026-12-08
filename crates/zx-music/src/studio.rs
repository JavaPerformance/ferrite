//! Songs on emulated machines (U6.1): the real Z80 player (`z80player`)
//! assembled and run in a headless [`zx::Machine`], per machine: the AY on
//! the 128K, an AY interface on a 48K, the Pentagon's clock, TurboSound's
//! two AYs, and the 48K beeper version (the converter's song played by the
//! Kit's `b2_` engine). A run gives the machine's own audio, the player's
//! T-states every frame (CALL to RET, from the machine's probes), every
//! AY register write with its T-state, and the sizes for the meters.
//!
//! [`render_mix`] plays a run's register writes again through the same
//! AY and band-limited synthesis the machine uses, with channels muted or
//! soloed and either stereo wiring: with nothing muted and the run's own
//! wiring it gives the machine's audio sample for sample (a test checks).
//! Nothing here touches a sound device.

use zx::{Machine, Model, PerfConfig, PerfKind, StereoMode};
use zx_sound::{Ay, Blip};

use crate::beeper_music::{BeeperOptions, to_beeper};
use crate::z80player::{PlayerConfig, player_source};
use crate::{Song, to_pt3};

/// Where a song plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Target {
    /// The 128K's AY (1.7734 MHz).
    Ay128k,
    /// An AY interface on a 48K (ports $FFFD / $BFFD, 1.75 MHz).
    Ay48k,
    /// The Pentagon 128 (AY at 1.75 MHz, 71 680 T frames).
    Pentagon,
    /// TurboSound: two AYs on a 128K, six voices.
    TurboSound,
    /// A 48K without an AY: the beeper version from the converter.
    Beeper48k,
}

impl Target {
    pub const ALL: [Target; 5] = [Target::Ay128k, Target::Ay48k, Target::Pentagon, Target::TurboSound, Target::Beeper48k];

    pub fn name(self) -> &'static str {
        match self {
            Target::Ay128k => "AY 128K",
            Target::Ay48k => "AY on a 48K",
            Target::Pentagon => "Pentagon",
            Target::TurboSound => "TurboSound (2 AY)",
            Target::Beeper48k => "48K beeper",
        }
    }

    pub fn model(self) -> Model {
        match self {
            Target::Ay128k | Target::TurboSound => Model::Spectrum128k,
            Target::Ay48k | Target::Beeper48k => Model::Spectrum48k,
            Target::Pentagon => Model::Pentagon128,
        }
    }

    /// The AY's clock (Hz) on this machine (0 for the beeper).
    pub fn ay_hz(self) -> f64 {
        match self {
            Target::Beeper48k => 0.0,
            t => t.model().cpu_hz() / 2.0,
        }
    }
}

/// How to run.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RunOptions {
    /// Frames (interrupts) to record.
    pub frames: usize,
    pub sample_rate: u32,
    pub stereo: StereoMode,
    /// Loop at the song's end (else the player stops and stays silent).
    pub looping: bool,
}

impl Default for RunOptions {
    fn default() -> Self {
        RunOptions { frames: 500, sample_rate: 48_000, stereo: StereoMode::Abc, looping: true }
    }
}

/// An AY register write as the machine made it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AyWrite {
    /// T-state in the frame.
    pub t: u32,
    /// 0, or 1 for TurboSound's second AY.
    pub chip: u8,
    pub reg: u8,
    pub value: u8,
}

/// What a run gave.
#[derive(Clone, Debug)]
pub struct MachineRun {
    pub target: Target,
    pub model: Model,
    pub cpu_hz: f64,
    pub frame_tstates: u32,
    pub sample_rate: u32,
    pub stereo: StereoMode,
    /// `zx::Options::ay_volume` of the machine (for [`render_mix`]).
    pub ay_volume: f32,
    /// The machine's own audio, interleaved stereo, from the frame the
    /// player was initialised in.
    pub audio: Vec<f32>,
    /// Audio samples (stereo pairs) of each frame.
    pub frame_samples: Vec<usize>,
    /// T-states of the player each frame: CALL to RET (both AYs'
    /// players and the chip selects on TurboSound). The beeper engine
    /// takes the whole frame.
    pub tstates: Vec<u32>,
    /// T-states of `pt3_init` (all players).
    pub init_tstates: u32,
    /// Frames before the first play call (the init's): `writes`, `regs`,
    /// `frame_samples` and `audio` start with them, `tstates` does not.
    pub init_frames: usize,
    /// AY register writes of each frame.
    pub writes: Vec<Vec<AyWrite>>,
    /// The first AY's registers after each frame.
    pub regs: Vec<[u8; 16]>,
    /// The second AY's (TurboSound).
    pub regs2: Vec<[u8; 16]>,
    /// Player code and tables, its variables, and the song data (module
    /// or modules, or the beeper song), in bytes.
    pub player_bytes: usize,
    pub vars_bytes: usize,
    pub song_bytes: usize,
    /// The song data ZX0-compressed.
    pub song_zx0_bytes: usize,
    /// The song data itself (module(s) or beeper song).
    pub song_data: Vec<u8>,
}

impl MachineRun {
    /// Least, average and most T-states per frame.
    pub fn cost(&self) -> (u32, u32, u32) {
        if self.tstates.is_empty() {
            return (0, 0, 0);
        }
        let min = *self.tstates.iter().min().unwrap();
        let max = *self.tstates.iter().max().unwrap();
        let avg = (self.tstates.iter().map(|&t| t as u64).sum::<u64>() / self.tstates.len() as u64) as u32;
        (min, avg, max)
    }

    /// Bytes the player and song need in memory together.
    pub fn total_bytes(&self) -> usize {
        self.player_bytes + self.vars_bytes + self.song_bytes
    }

    /// Where it goes: a sentence for the bank meter.
    pub fn bank(&self) -> String {
        let total = self.total_bytes();
        let banks = total.div_ceil(16384);
        let pct = total as f64 * 100.0 / 16384.0;
        match self.model {
            Model::Spectrum48k | Model::Spectrum16k | Model::TimexTc2048 => {
                format!("{total} bytes in main RAM ({:.0}% of $8000-$BFFF)", pct)
            }
            _ if banks <= 1 => format!("one 16K bank at $C000 ({pct:.0}% used): bank 0, 4 or 6 (uncontended)"),
            _ => format!("{banks} banks of 16K ({total} bytes): split the song"),
        }
    }

    /// The frame's audio (interleaved stereo).
    pub fn frame_audio(&self, frame: usize) -> &[f32] {
        let start: usize = self.frame_samples.iter().take(frame).sum::<usize>() * 2;
        let n = self.frame_samples.get(frame).copied().unwrap_or(0) * 2;
        &self.audio[start.min(self.audio.len())..(start + n).min(self.audio.len())]
    }
}

const PLAYER_ORG: u16 = 0x8000;
const HARNESS: u16 = 0xF000;

/// Play `song` on `target` through the real player.
pub fn run_song(song: &Song, target: Target, opts: &RunOptions) -> Result<MachineRun, String> {
    match target {
        Target::Beeper48k => run_beeper(song, opts),
        Target::TurboSound => run_turbosound(song, &Song { order: vec![0], ..silent_like(song) }, opts),
        t => {
            let m = to_pt3(song).map_err(|e| e.to_string())?;
            run_modules(&[m], t, opts)
        }
    }
}

/// A song with the same speed and an empty pattern (the second AY of a
/// TurboSound run of a three-voice song).
fn silent_like(song: &Song) -> Song {
    Song {
        title: String::new(),
        author: String::new(),
        order: vec![0],
        loop_position: 0,
        patterns: vec![crate::Pattern::new(64)],
        samples: vec![None; 32],
        ornaments: vec![None; 16],
        ..song.clone()
    }
}

/// Two songs on TurboSound's two AYs (six voices).
pub fn run_turbosound(a: &Song, b: &Song, opts: &RunOptions) -> Result<MachineRun, String> {
    let ma = to_pt3(a).map_err(|e| format!("AY 1: {e}"))?;
    let mb = to_pt3(b).map_err(|e| format!("AY 2: {e}"))?;
    run_modules(&[ma, mb], Target::TurboSound, opts)
}

/// PT3 modules (one, or two on TurboSound) on the target's machine.
pub fn run_modules(modules: &[Vec<u8>], target: Target, opts: &RunOptions) -> Result<MachineRun, String> {
    let ts = modules.len() == 2;
    if modules.is_empty() || modules.len() > 2 || ts != (target == Target::TurboSound) {
        return Err("one module, or two on TurboSound".into());
    }
    // Players one after the other, then the modules.
    let mut org = PLAYER_ORG;
    let mut players = Vec::new();
    let mut player_bytes = 0;
    let mut vars_bytes = 0;
    for m in modules {
        let cfg = PlayerConfig::for_modules(&[m.as_slice()]).with_org(org);
        let a = z80_asm::assemble(&player_source(&cfg)).map_err(|e| format!("player: {e:?}"))?;
        let sym = |n: &str| a.symbol(n).ok_or_else(|| format!("no {n} in the player"));
        let (code_end, vars_end) = (sym("pt3_code_end")?, sym("pt3_vars_end")?);
        player_bytes += (code_end - org) as usize;
        vars_bytes += (vars_end - code_end) as usize;
        org = (vars_end + 0xFF) & 0xFF00;
        players.push(a);
    }
    let mut mod_at = Vec::new();
    for m in modules {
        mod_at.push(org);
        let end = org as usize + m.len() + 1024;
        if end > HARNESS as usize - 0x200 {
            return Err(format!("the song is too big for the test machine's memory ({} bytes)", m.len()));
        }
        org = ((end + 0xFF) & 0xFF00) as u16;
    }
    let sym = |k: usize, n: &str| players[k].symbol(n).unwrap_or(0);
    let mut equ = String::new();
    let mut init = String::new();
    let mut play = String::new();
    for k in 0..modules.len() {
        equ.push_str(&format!(
            "p{k}_init EQU {}\np{k}_play EQU {}\np{k}_setup EQU {}\n",
            sym(k, "pt3_init"),
            sym(k, "pt3_play"),
            sym(k, "pt3_setup")
        ));
        let select = if ts { format!("        ld bc,#FFFD\n        ld a,#{:02X}\n        out (c),a\n", 0xFF - k) } else { String::new() };
        init.push_str(&format!(
            "        ld a,{}\n        ld (p{k}_setup),a\n{select}        ld hl,{}\n        call p{k}_init\n",
            if opts.looping { 0 } else { 1 },
            mod_at[k]
        ));
        play.push_str(&format!("{select}        call p{k}_play\n"));
    }
    let harness = format!(
        "{equ}
        ORG #{HARNESS:04X}
start:  di
        ld sp,#EFFE
        ld a,#FE
        ld i,a
        im 2
init_call:
{init}init_done:
loop:   ei
        halt
        di
play_call:
{play}after_play:
        jr loop
        ORG #FDFD
        ret
        ORG #FE00
        DS 257,#FD
"
    );
    let h = z80_asm::assemble(&harness).map_err(|e| format!("harness: {e:?}"))?;
    let hs = |n: &str| h.symbol(n).unwrap_or(0);
    let mut m = Machine::new(target.model());
    let mut o = m.options().clone();
    o.ay_stereo = opts.stereo;
    o.ay_on_48k = target == Target::Ay48k;
    o.turbosound = ts;
    m.set_options(o);
    m.set_sample_rate(opts.sample_rate as f64);
    for a in players.iter().chain(std::iter::once(&h)) {
        for (at, bytes) in &a.chunks {
            for (i, &v) in bytes.iter().enumerate() {
                m.poke(at.wrapping_add(i as u16), v);
            }
        }
    }
    let mut song_data = Vec::new();
    for (k, md) in modules.iter().enumerate() {
        let mut image = md.clone();
        image.resize(md.len() + 1024, 0);
        for (i, &v) in image.iter().enumerate() {
            m.poke(mod_at[k].wrapping_add(i as u16), v);
        }
        song_data.extend_from_slice(md);
    }
    m.cpu_mut().pc = HARNESS;
    m.cpu_mut().halted = false;
    let (init_call, init_done, play_call, after_play) =
        (hs("init_call"), hs("init_done"), hs("play_call"), hs("after_play"));
    m.set_perf(Some(PerfConfig { probes: vec![init_call, init_done, play_call, after_play], ..Default::default() }));
    let ay_volume = m.options().ay_volume;
    let mut run = new_run(target, &m, opts, ay_volume);
    run.player_bytes = player_bytes;
    run.vars_bytes = vars_bytes;
    run.song_zx0_bytes = zx_pack::zx0::compress(&song_data).len();
    run.song_bytes = song_data.len();
    run.song_data = song_data;
    let mut regs = [[0u8; 16]; 2];
    let mut started = false;
    let mut guard = 0;
    let mut audio = Vec::new();
    while run.tstates.len() < opts.frames {
        guard += 1;
        if guard > opts.frames + 50 {
            return Err("the player does not come back".into());
        }
        m.run_frame();
        audio.clear();
        m.take_audio(&mut audio);
        for f in m.take_perf_frames() {
            let mut t0 = None;
            let mut cost = None;
            let mut writes = Vec::new();
            for e in &f.events {
                match e.kind {
                    PerfKind::Probe if e.a == init_call => t0 = Some(e.t),
                    // (`init_done` is also the loop's top: only before playing.)
                    PerfKind::Probe if e.a == init_done && !started => {
                        run.init_tstates = e.t - t0.unwrap_or(0);
                        writes.clear();
                    }
                    PerfKind::Probe if e.a == play_call => {
                        t0 = Some(e.t);
                        started = true;
                    }
                    PerfKind::Probe if e.a == after_play => cost = t0.map(|t| e.t - t),
                    PerfKind::Ay => {
                        let (chip, reg) = ((e.a >> 4) as u8 & 1, (e.a & 15) as u8);
                        regs[chip as usize][reg as usize] = e.b as u8;
                        writes.push(AyWrite { t: e.t, chip, reg, value: e.b as u8 });
                    }
                    _ => {}
                }
            }
            // Every frame from the first (the init's) is kept, so the
            // writes replay into the machine's audio exactly.
            if let Some(c) = cost {
                run.tstates.push(c);
            } else if !started {
                run.init_frames += 1;
            }
            {
                run.writes.push(writes);
                run.regs.push(m.ay_registers().unwrap_or(regs[0]));
                run.regs2.push(m.ay2_registers().unwrap_or(regs[1]));
                run.frame_samples.push(audio.len() / 2);
                run.audio.extend_from_slice(&audio);
            }
        }
    }
    Ok(run)
}

fn new_run(target: Target, m: &Machine, opts: &RunOptions, ay_volume: f32) -> MachineRun {
    MachineRun {
        target,
        model: target.model(),
        cpu_hz: target.model().cpu_hz(),
        frame_tstates: target.model().frame_tstates(),
        sample_rate: opts.sample_rate,
        stereo: m.options().ay_stereo,
        ay_volume,
        audio: Vec::new(),
        frame_samples: Vec::new(),
        tstates: Vec::new(),
        init_tstates: 0,
        init_frames: 0,
        writes: Vec::new(),
        regs: Vec::new(),
        regs2: Vec::new(),
        player_bytes: 0,
        vars_bytes: 0,
        song_bytes: 0,
        song_zx0_bytes: 0,
        song_data: Vec::new(),
    }
}

/// The 48K beeper version: converted (zx-music's `to_beeper`, default
/// options), played by the Kit's `b2_` engine on an emulated 48K.
pub fn run_beeper(song: &Song, opts: &RunOptions) -> Result<MachineRun, String> {
    let b = to_beeper(song, &BeeperOptions { looping: opts.looping, ..BeeperOptions::default() })?;
    let a = z80_asm::assemble(&b.program_source(0x8000)).map_err(|e| format!("{e:?}"))?;
    let start = a.symbol("start").ok_or("no start in the beeper program")?;
    let engine_end = a.symbol("done").unwrap_or(start);
    let mut m = Machine::new(Model::Spectrum48k);
    m.set_sample_rate(opts.sample_rate as f64);
    for _ in 0..50 {
        m.run_frame();
    }
    for (at, bytes) in &a.chunks {
        for (i, &v) in bytes.iter().enumerate() {
            m.poke(at.wrapping_add(i as u16), v);
        }
    }
    m.cpu_mut().pc = start;
    m.cpu_mut().halted = false;
    let mut junk = Vec::new();
    m.take_audio(&mut junk);
    let mut run = new_run(Target::Beeper48k, &m, opts, 0.0);
    let data = b.to_bytes();
    run.song_zx0_bytes = zx_pack::zx0::compress(&data).len();
    run.song_bytes = data.len();
    run.song_data = data;
    let code: usize = a.chunks.iter().map(|(_, c)| c.len()).sum();
    run.player_bytes = code.saturating_sub(run.song_bytes);
    let _ = engine_end;
    let mut audio = Vec::new();
    for _ in 0..opts.frames {
        m.run_frame();
        audio.clear();
        m.take_audio(&mut audio);
        // b2_play runs with interrupts off, taking the whole CPU.
        run.tstates.push(run.frame_tstates);
        run.writes.push(Vec::new());
        run.regs.push([0; 16]);
        run.regs2.push([0; 16]);
        run.frame_samples.push(audio.len() / 2);
        run.audio.extend_from_slice(&audio);
    }
    Ok(run)
}

/// Channels to silence: bit `c` = AY 1's channel c (A, B, C), bit `3 + c`
/// TurboSound's second AY's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Mute(pub u8);

impl Mute {
    pub const NONE: Mute = Mute(0);

    /// Only channel `c` (0-5) sounds.
    pub fn solo(c: usize) -> Mute {
        Mute(!(1u8 << c) & 0x3F)
    }

    /// From per-channel mute and solo switches (solo wins when any is on).
    pub fn from_switches(mute: &[bool], solo: &[bool]) -> Mute {
        let any_solo = solo.iter().any(|&s| s);
        let mut m = 0u8;
        for c in 0..mute.len().min(6) {
            let silent = if any_solo { !solo.get(c).copied().unwrap_or(false) } else { mute[c] };
            if silent {
                m |= 1 << c;
            }
        }
        Mute(m)
    }

    pub fn muted(self, c: usize) -> bool {
        self.0 & (1 << c) != 0
    }
}

/// A run's AY writes played again through the machine's AY and synthesis
/// with channels muted and the given stereo wiring (interleaved stereo).
/// Nothing muted and the run's own wiring: the machine's audio.
pub fn render_mix(run: &MachineRun, mute: Mute, stereo: StereoMode) -> Vec<f32> {
    let chip = zx_sound::AyChip::Ay8912;
    let mk = || {
        let mut ay = Ay::new(chip);
        ay.set_stereo(stereo);
        ay.set_volume(run.ay_volume.clamp(0.0, 1.0));
        ay
    };
    let mut ays = [mk(), mk()];
    let (mut left, mut right) = (Blip::new(), Blip::new());
    left.set_rates(run.cpu_hz, run.sample_rate as f64);
    right.set_rates(run.cpu_hz, run.sample_rate as f64);
    let len = run.frame_tstates;
    let mut out = Vec::new();
    let mut buf = Vec::new();
    let two = run.target == Target::TurboSound;
    for frame in &run.writes {
        for w in frame {
            let a = &mut ays[w.chip as usize & 1];
            a.select(w.reg);
            let v = if (8..=10).contains(&w.reg) && mute.muted(w.chip as usize * 3 + (w.reg - 8) as usize) {
                0
            } else {
                w.value
            };
            a.write(w.t.min(len - 1), v, &mut left, &mut right);
        }
        ays[0].end_frame(len, &mut left, &mut right);
        if two {
            ays[1].end_frame(len, &mut left, &mut right);
        }
        left.end_frame(len);
        right.end_frame(len);
        let n = left.samples_avail().min(right.samples_avail());
        buf.resize(2 * n, 0.0);
        left.read_samples(&mut buf, n, 2);
        right.read_samples(&mut buf[1..], n, 2);
        out.extend_from_slice(&buf);
    }
    out
}

/// Each channel alone (mono, the left and right sum), for the scopes:
/// three (or six on TurboSound) buffers.
pub fn channel_scopes(run: &MachineRun) -> Vec<Vec<f32>> {
    let n = if run.target == Target::TurboSound { 6 } else { 3 };
    (0..n)
        .map(|c| {
            let s = render_mix(run, Mute::solo(c), StereoMode::Mono);
            s.chunks(2).map(|p| p[0] + p.get(1).copied().unwrap_or(0.0)).collect()
        })
        .collect()
}
