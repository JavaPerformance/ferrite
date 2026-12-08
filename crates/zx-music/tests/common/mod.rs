//! Test helpers: songs built here, and running the Z80 player on the
//! emulated 128K.
#![allow(dead_code)]

use zx::{Machine, Model, StopReason, WatchKind, Watchpoint};
use zx_music::z80player::{PlayerConfig, player_source};
use zx_music::*;

pub fn scratch_dir() -> std::path::PathBuf {
    let p = std::path::PathBuf::from("/tmp/claude-0/-root-thingy/85e16ab9-85cc-4a68-a00d-4fb242db2caf/scratchpad");
    std::fs::create_dir_all(&p).ok();
    p
}

/// Small deterministic PRNG (xorshift64*).
pub struct Rng(pub u64);

impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    pub fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    pub fn chance(&mut self, percent: u64) -> bool {
        self.below(100) < percent
    }
    pub fn range(&mut self, lo: i64, hi: i64) -> i64 {
        lo + self.below((hi - lo + 1) as u64) as i64
    }
}

fn random_tick(r: &mut Rng) -> SampleTick {
    SampleTick {
        tone: r.range(-24, 24) as i16,
        tone_accumulate: r.chance(15),
        volume: r.range(0, 15) as u8,
        volume_slide: match r.below(10) {
            0 => VolumeSlide::Up,
            1 => VolumeSlide::Down,
            _ => VolumeSlide::None,
        },
        tone_on: r.chance(80),
        noise_on: r.chance(30),
        envelope_on: r.chance(30),
        offset: r.range(-16, 15) as i8,
        offset_accumulate: r.chance(20),
    }
}

/// A song that uses every feature: several patterns (one of 256 rows),
/// all effects, samples and ornaments with loops, envelopes, noise, note
/// offs, a loop position.
pub fn random_song(seed: u64, tone_table: u8, version: u8) -> Song {
    let mut r = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let mut song = Song {
        title: format!("Random song {seed}"),
        author: "zx-music tests".into(),
        version,
        tone_table,
        speed: r.range(1, 5) as u8,
        ..Song::default()
    };
    let nsamples = r.range(3, 12) as usize;
    for i in 1..=nsamples {
        let len = if i == 1 { 64 } else { r.range(1, 40) as usize };
        let ticks = (0..len).map(|_| random_tick(&mut r)).collect();
        song.samples[i] = Some(Sample { loop_start: r.below(len as u64) as u8, ticks });
    }
    let norn = r.range(2, 8) as usize;
    for i in 1..=norn {
        let len = if i == 1 { 255 } else { r.range(1, 24) as usize };
        let offsets = (0..len).map(|_| r.range(-30, 30) as i8).collect();
        song.ornaments[i] = Some(Ornament { loop_start: r.below(len as u64) as u8, offsets });
    }
    if r.chance(50) {
        song.ornaments[0] = Some(Ornament { loop_start: 1, offsets: vec![0, 12, 0] });
    }
    let npat = r.range(3, 7) as usize;
    song.patterns.clear();
    for p in 0..npat {
        let rows = if p == 1 { 256 } else { r.range(4, 64) as usize };
        let mut pat = Pattern::new(rows);
        for (ri, row) in pat.rows.iter_mut().enumerate() {
            // The long pattern is mostly empty, with one long gap.
            if p == 1 && (ri > 3 && ri < 250) {
                continue;
            }
            if r.chance(6) {
                row.noise = Some(r.below(32) as u8);
            }
            for c in 0..3 {
                let cell = &mut row.cells[c];
                cell.note = match r.below(100) {
                    0..=39 => Note::On(r.below(96) as u8),
                    40..=44 => Note::Off,
                    _ => Note::Empty,
                };
                if matches!(cell.note, Note::On(_)) && r.chance(70) || r.chance(4) {
                    cell.sample = Some(r.range(1, nsamples as i64 + 1).min(31) as u8);
                }
                if r.chance(15) {
                    cell.ornament = Some(r.range(0, norn as i64 + 1).min(15) as u8);
                }
                match r.below(100) {
                    0..=7 => {
                        let shape = r.range(1, 15) as u8;
                        if shape == 15 && cell.sample.is_none() {
                            cell.sample = Some(1);
                        }
                        cell.envelope = Some(EnvelopeCmd::Shape(shape));
                        row.envelope_period = r.range(1, 0x400) as u16;
                    }
                    8..=11 => cell.envelope = Some(EnvelopeCmd::Off),
                    12 => {
                        cell.envelope = Some(EnvelopeCmd::ShapeOnly(r.range(1, 15) as u8));
                        cell.sample.get_or_insert(1);
                        row.envelope_period = r.range(1, 0x400) as u16;
                    }
                    _ => {}
                }
                if r.chance(15) {
                    cell.volume = Some(r.range(1, 15) as u8);
                }
                if r.chance(18) {
                    cell.effect = Some(match r.below(9) {
                        0 => Effect::Glissando { delay: r.range(0, 4) as u8, step: r.range(-60, 60) as i16 },
                        1 => Effect::Glissando { delay: r.range(0, 2) as u8, step: r.range(-600, 600) as i16 },
                        2 => Effect::Portamento { delay: r.range(0, 3) as u8, step: r.range(0, 90) as u8 },
                        3 => Effect::SampleOffset(r.below(20) as u8),
                        4 => Effect::OrnamentOffset(r.below(20) as u8),
                        5 => Effect::OnOff { on: r.range(0, 5) as u8, off: r.range(0, 5) as u8 },
                        6 => Effect::EnvelopeSlide { delay: r.range(0, 3) as u8, step: r.range(-40, 40) as i16 },
                        7 => Effect::Portamento { delay: r.range(1, 20) as u8, step: r.range(1, 255) as u8 },
                        _ => Effect::Speed(r.range(1, 6) as u8),
                    });
                }
            }
        }
        // Every stream starts with a module sample and ornament: an offset
        // effect on the players' built-in empty ones would read past them
        // (undefined in every PT3 player).
        for c in pat.rows[0].cells.iter_mut() {
            c.sample.get_or_insert(r.range(1, nsamples as i64) as u8);
            c.ornament.get_or_insert(r.range(0, norn as i64) as u8);
        }
        song.patterns.push(pat);
    }
    let norder = r.range(3, 10) as usize;
    song.order = (0..norder).map(|_| r.below(npat as u64) as u8).collect();
    song.order[0] = 0;
    song.loop_position = r.below(norder as u64) as u8;
    assert!(song.validate().is_empty(), "{:?}", song.validate());
    song
}

/// What the Z80 player did on the emulated 128K.
pub struct Z80Run {
    /// Register writes of the init call.
    pub init: Vec<(u8, u8)>,
    /// Register writes of each play call.
    pub frames: Vec<Vec<(u8, u8)>>,
    /// T-states of each `call pt3_play` (CALL and RET included).
    pub tstates: Vec<u32>,
    /// `Machine::ay_registers()` after each play call.
    pub regs: Vec<[u8; 16]>,
    /// Player size: code + tables, and variables.
    pub code_size: usize,
    pub machine: Machine,
    pub vars: u16,
    /// Address of `pt3_setup`.
    pub machine_symbol_setup: u16,
    /// T-states of `call pt3_init`.
    pub init_tstates: u32,
}

pub const PLAYER_ORG: u16 = 0x8000;
pub const MODULE_ORG: u16 = 0x9000;

/// Run `module` through the Z80 player for `frames` frames, called from
/// a HALT loop driven by an IM 2 interrupt, capturing every OUT to the AY.
pub fn run_z80_player(module: &[u8], frames: usize, looping: bool, config: Option<PlayerConfig>) -> Z80Run {
    run_z80_player_at(module, frames, looping, config, MODULE_ORG)
}

/// The same with the module at `module_org`.
pub fn run_z80_player_at(module: &[u8], frames: usize, looping: bool, config: Option<PlayerConfig>, module_org: u16) -> Z80Run {
    let config = config.unwrap_or_else(|| PlayerConfig::for_modules(&[module])).with_org(PLAYER_ORG);
    let player = z80_asm::assemble(&player_source(&config)).unwrap_or_else(|e| panic!("player: {e:?}"));
    let code_end = player.symbol("pt3_code_end").unwrap();
    let vars_end = player.symbol("pt3_vars_end").unwrap();
    assert!(vars_end <= module_org || config.vars.is_some(), "player overlaps the module: {vars_end:04X}");
    assert!(module_org as usize + module.len() <= 0xDF00, "module too big for the test layout");
    let sym = |n: &str| player.symbol(n).unwrap();
    let harness = format!(
        "pt3_init EQU {}\npt3_play EQU {}\npt3_setup EQU {}\n
        ORG #F000
start:  di
        ld sp,#EFFE
        ld a,#FE
        ld i,a
        im 2
        ld a,{}
        ld (pt3_setup),a
        ld hl,{}
init_call:
        call pt3_init
init_done:
        nop
loop:   ei
        halt
        di
play_call:
        call pt3_play
after_play:
        jr loop
        ORG #FDFD
        ret
        ORG #FE00
        DS 257,#FD
",
        sym("pt3_init"),
        sym("pt3_play"),
        sym("pt3_setup"),
        if looping { 0 } else { 1 },
        module_org
    );
    let h = z80_asm::assemble(&harness).unwrap_or_else(|e| panic!("harness: {e:?}"));
    let mut m = Machine::new(Model::Spectrum128k);
    let poke = |m: &mut Machine, chunks: &[(u16, Vec<u8>)]| {
        for (a, b) in chunks {
            for (i, &v) in b.iter().enumerate() {
                m.poke(a.wrapping_add(i as u16), v);
            }
        }
    };
    poke(&mut m, &player.chunks);
    poke(&mut m, &h.chunks);
    // Cleared memory after the module (players read past the end of the
    // last ornament or sample when an offset effect points beyond it).
    let mut image = module.to_vec();
    image.resize(module.len() + 1024, 0);
    poke(&mut m, &[(module_org, image)]);
    m.cpu_mut().pc = 0xF000;
    m.cpu_mut().halted = false;
    let (play_call, after_play) = (h.symbol("play_call").unwrap(), h.symbol("after_play").unwrap());
    let (init_call, init_done) = (h.symbol("init_call").unwrap(), h.symbol("init_done").unwrap());
    m.set_breakpoints(&[play_call, after_play, init_call, init_done]);
    m.set_watchpoints(&[Watchpoint::port(WatchKind::Out, 0xC000, 0xC002), Watchpoint::port(WatchKind::Out, 0x8000, 0xC002)]);
    let frame_len = Model::Spectrum128k.frame_tstates() as u64;
    let now = |m: &Machine| m.frame_count() * frame_len + m.frame_tstate() as u64;
    let mut run = Z80Run {
        init: Vec::new(),
        frames: Vec::new(),
        tstates: Vec::new(),
        regs: Vec::new(),
        code_size: (code_end - PLAYER_ORG) as usize,
        machine: Machine::new(Model::Spectrum48k),
        vars: sym("pt3_vars"),
        machine_symbol_setup: sym("pt3_setup"),
        init_tstates: 0,
    };
    let mut cur: Vec<(u8, u8)> = Vec::new();
    let mut selected = 0u8;
    let mut started = false;
    let mut t0 = 0;
    let mut guard = 0u64;
    while run.frames.len() < frames {
        guard += 1;
        assert!(guard < 200 * frames as u64 + 10_000, "the player does not come back");
        let st = m.run_frame();
        if !st.breakpoint {
            continue;
        }
        match m.stop_reason() {
            Some(StopReason::Breakpoint { pc }) if pc == play_call => {
                if !started {
                    run.init = std::mem::take(&mut cur);
                    started = true;
                }
                cur.clear();
                t0 = now(&m);
            }
            Some(StopReason::Breakpoint { pc }) if pc == after_play => {
                run.frames.push(std::mem::take(&mut cur));
                run.tstates.push((now(&m) - t0) as u32);
                run.regs.push(m.ay_registers().unwrap());
            }
            Some(StopReason::Watch { kind: WatchKind::Out, address, value, .. }) => {
                if address & 0x4000 != 0 {
                    selected = value;
                } else {
                    cur.push((selected, value));
                }
            }
            Some(StopReason::Breakpoint { pc }) if pc == init_call => t0 = now(&m),
            Some(StopReason::Breakpoint { pc }) if pc == init_done => run.init_tstates = (now(&m) - t0) as u32,
            other => panic!("unexpected stop {other:?}"),
        }
    }
    run.machine = m;
    run
}

/// The AY-3-8912 register masks (what `ay_registers` reads back).
pub fn masked(regs: &[u8; 14], last_shape: u8) -> [u8; 16] {
    const MASK: [u8; 14] = [0xFF, 0x0F, 0xFF, 0x0F, 0xFF, 0x0F, 0x1F, 0xFF, 0x1F, 0x1F, 0x1F, 0xFF, 0xFF, 0x0F];
    let mut out = [0u8; 16];
    for i in 0..13 {
        out[i] = regs[i] & MASK[i];
    }
    out[13] = last_shape & 0x0F;
    out
}

/// Compare the Z80 run with the Rust player frame by frame.
pub fn compare_with_rust(module: &[u8], run: &Z80Run, looping: bool) {
    let mut p = Pt3Player::new(module);
    p.set_looping(looping);
    assert_eq!(run.init, p.init_frame().writes(), "init writes");
    let mut shape = 0u8;
    for (i, z) in run.frames.iter().enumerate() {
        let f = p.next_frame();
        if let Some(s) = f.envelope_shape() {
            shape = s;
        }
        assert_eq!(*z, f.writes(), "frame {i}: Z80 writes differ from the Rust player");
        let m = masked(&f.regs, shape);
        assert_eq!(run.regs[i][..14], m[..14], "frame {i}: AY registers");
    }
}
