//! The reference player: plays module bytes one interrupt at a time and
//! gives the AY registers a Z80 PT3 player writes in that frame.
//!
//! It follows the behaviour of the players used on the Spectrum (Sergey
//! Bulba's Vortex Tracker II / "universal" PT3 player, which agrees with
//! Ay_Emul), quirks included: 8-bit wrap-around of the slide and offset
//! accumulators, the noise offset that stays until a channel with noise
//! sets another, the "envelope offset" added as a byte, the version 3.6
//! portamento start and the 3.7 one-step glissando. Ferrite's own Z80
//! player (`z80player.rs`) produces exactly the same register writes.
//!
//! Choices where the players differ or the format is undefined: the tone
//! registers are written masked to 12 bits and the noise register to 5,
//! the first stream of a song without a row count (B1) uses 1 row per
//! event, sample bytes in the 1x/Fx commands ignore bit 0, and a note
//! played before any sample uses a silent built-in sample. Reads past the
//! end of the module (an offset effect beyond a sample's or ornament's
//! length in the last one) see zeros, as from cleared memory after it.

use crate::pt3::{EMPTY_ORNAMENT, EMPTY_SAMPLE, module_version};
use crate::tables::{ToneTableVariant, volume_table};

/// Where the player keeps its empty sample and ornament (outside the 64K
/// a module can address).
const EMPTY_BASE: usize = 0x10000;

/// The registers written in one frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct AyFrame {
    /// R0-R13. R0-R12 are written every frame; R13 (envelope shape, which
    /// restarts the envelope when written) only when `regs[13]` is not
    /// 0xFF.
    pub regs: [u8; 14],
}

impl AyFrame {
    /// The envelope shape written this frame, if any.
    pub fn envelope_shape(&self) -> Option<u8> {
        (self.regs[13] & 0x80 == 0).then_some(self.regs[13])
    }

    /// The (register, value) writes in the order the Z80 player does them.
    pub fn writes(&self) -> Vec<(u8, u8)> {
        let mut v: Vec<(u8, u8)> = (0..13).map(|r| (r as u8, self.regs[r])).collect();
        if let Some(s) = self.envelope_shape() {
            v.push((13, s));
        }
        v
    }
}

/// What the last [`Pt3Player::next_frame`] did besides writing the
/// registers: row steps and note events (for analysis tools such as the
/// beeper converter). Reading it changes nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameEvents {
    /// A row step happened in this frame (every `speed` frames).
    pub row: bool,
    /// The channel read a note in this frame (restarting its sample).
    pub note_on: [bool; 3],
    /// The channel read a note off (`R--`) in this frame.
    pub note_off: [bool; 3],
    /// The channel's note (0-95) after this frame, before ornaments and
    /// slides; meaningful while `enabled`.
    pub note: [u8; 3],
    /// The channel is on (a note was played and not switched off; the
    /// on/off effect toggles it).
    pub enabled: [bool; 3],
    /// Index in the order list.
    pub position: usize,
}

#[derive(Clone, Debug, Default)]
struct Chan {
    /// Stream position (module offset).
    ptr: usize,
    note: u8,
    slide_to_note: u8,
    /// Sample / ornament header (loop, length, data) offsets.
    sample: usize,
    ornament: usize,
    sample_pos: u8,
    orn_pos: u8,
    volume: u8,
    enabled: bool,
    envelope: bool,
    simple_gliss: bool,
    skip: u8,
    skip_count: u8,
    slide_delay: u8,
    slide_count: u8,
    slide_step: u16,
    tone_delta: u16,
    sliding: u16,
    on_delay: u8,
    off_delay: u8,
    onoff_count: u8,
    tone_acc: u16,
    amp_slide: u8,
    noise_slide: u8,
    env_slide: u8,
    tone: u16,
    amplitude: u8,
}

/// Plays a PT3 module.
#[derive(Clone, Debug)]
pub struct Pt3Player {
    /// The module. Reads past its end give 0 (as from cleared memory after
    /// the module); the built-in empty sample and ornament are at
    /// [`EMPTY_BASE`].
    mem: Vec<u8>,
    version: u8,
    notes: &'static [u16; 96],
    volumes: &'static [[u8; 16]; 16],
    chans: [Chan; 3],
    delay: u8,
    delay_count: u8,
    /// Offset of the current entry of the position list.
    pos_ptr: usize,
    noise_base: u8,
    add_to_noise: u8,
    env_base: u16,
    env_slide: u16,
    env_slide_add: u16,
    env_delay: u8,
    env_delay_count: u8,
    regs: [u8; 14],
    looping: bool,
    looped: u32,
    stopped: bool,
    events: FrameEvents,
}

impl Pt3Player {
    /// Initialise for `module` (what the Z80 player's init does).
    pub fn new(module: &[u8]) -> Pt3Player {
        let mem = module.to_vec();
        let empty_sample = EMPTY_BASE;
        let empty_ornament = EMPTY_BASE + EMPTY_SAMPLE.len();
        let version = module_version(module);
        let table = module.get(99).copied().unwrap_or(0);
        let chan = Chan {
            ptr: empty_ornament, // a zero byte: the first frame starts position 0
            sample: empty_sample,
            ornament: empty_ornament,
            volume: 15,
            skip: 1,
            skip_count: 1,
            ..Chan::default()
        };
        Pt3Player {
            mem,
            version,
            notes: ToneTableVariant::select(table, version).periods(),
            volumes: volume_table(version),
            chans: [chan.clone(), chan.clone(), chan],
            delay: module.get(100).copied().unwrap_or(1),
            delay_count: 1,
            pos_ptr: 200,
            noise_base: 0,
            add_to_noise: 0,
            env_base: 0,
            env_slide: 0,
            env_slide_add: 0,
            env_delay: 0,
            env_delay_count: 0,
            regs: [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xFF],
            looping: true,
            looped: 0,
            stopped: false,
            events: FrameEvents::default(),
        }
    }

    /// The writes of the init call (all registers 0, R13 untouched).
    pub fn init_frame(&self) -> AyFrame {
        AyFrame { regs: [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xFF] }
    }

    /// `false`: stop at the end of the song (mute, and stay silent) instead
    /// of continuing at the loop position. Bit 0 of the Z80 player's
    /// `pt3_setup`.
    pub fn set_looping(&mut self, on: bool) {
        self.looping = on;
    }

    /// How many times the end of the position list has been reached (bit 7
    /// of `pt3_setup` in the Z80 player is set on each).
    pub fn loops(&self) -> u32 {
        self.looped
    }

    /// Reached the end with looping off.
    pub fn stopped(&self) -> bool {
        self.stopped
    }

    /// Index of the current position in the order list.
    pub fn position(&self) -> usize {
        self.pos_ptr.saturating_sub(201)
    }

    /// Row steps and note events of the last [`next_frame`](Self::next_frame).
    pub fn events(&self) -> FrameEvents {
        self.events
    }

    /// The version digit the module is played as.
    pub fn version(&self) -> u8 {
        self.version
    }

    /// The registers the mute call writes (volumes to 0).
    pub fn mute(&mut self) -> AyFrame {
        self.regs[8] = 0;
        self.regs[9] = 0;
        self.regs[10] = 0;
        let mut f = AyFrame { regs: self.regs };
        f.regs[13] = 0xFF;
        f
    }

    /// Frames until the song first loops (at most `limit`).
    pub fn length_frames(module: &[u8], limit: usize) -> usize {
        let mut p = Pt3Player::new(module);
        for i in 0..limit {
            p.next_frame();
            if p.loops() > 0 {
                return i;
            }
        }
        limit
    }

    /// The next `n` frames.
    pub fn frames(&mut self, n: usize) -> Vec<AyFrame> {
        (0..n).map(|_| self.next_frame()).collect()
    }

    fn rd(&self, at: usize) -> u8 {
        if at >= EMPTY_BASE {
            let e = at - EMPTY_BASE;
            return EMPTY_SAMPLE.iter().chain(EMPTY_ORNAMENT.iter()).nth(e).copied().unwrap_or(0);
        }
        self.mem.get(at).copied().unwrap_or(0)
    }

    fn word(&self, at: usize) -> u16 {
        u16::from_le_bytes([self.rd(at), self.rd(at + 1)])
    }

    /// One interrupt: what the play call does.
    pub fn next_frame(&mut self) -> AyFrame {
        let mut add_to_env = 0u8;
        let mut mixer = 0u8;
        self.events.row = false;
        self.events.note_on = [false; 3];
        self.events.note_off = [false; 3];
        self.regs[7] = 0;
        self.regs[13] = 0xFF;
        self.delay_count = self.delay_count.wrapping_sub(1);
        if self.delay_count == 0 {
            self.events.row = true;
            self.chans[0].skip_count = self.chans[0].skip_count.wrapping_sub(1);
            if self.chans[0].skip_count == 0 {
                if self.rd(self.chans[0].ptr) == 0 {
                    self.noise_base = 0;
                    let mut at = self.pos_ptr + 1;
                    let mut p = self.rd(at);
                    if p == 0xFF {
                        self.looped += 1;
                        if !self.looping {
                            // Stay at the end: the next call comes back here.
                            self.stopped = true;
                            self.delay_count = 1;
                            self.chans[0].skip_count = 1;
                            return self.mute();
                        }
                        at = 201 + self.rd(102) as usize;
                        p = self.rd(at);
                    }
                    self.pos_ptr = at;
                    let entry = self.word(103) as usize + 2 * p as usize;
                    for c in 0..3 {
                        self.chans[c].ptr = self.word(entry + 2 * c) as usize;
                    }
                }
                self.interpret(0);
            }
            for c in 1..3 {
                self.chans[c].skip_count = self.chans[c].skip_count.wrapping_sub(1);
                if self.chans[c].skip_count == 0 {
                    self.interpret(c);
                }
            }
            self.delay_count = self.delay;
        }
        for c in 0..3 {
            self.chan_regs(c, &mut mixer, &mut add_to_env);
        }
        for c in 0..3 {
            let t = self.chans[c].tone;
            self.regs[2 * c] = t as u8;
            self.regs[2 * c + 1] = (t >> 8) as u8;
            self.regs[8 + c] = self.chans[c].amplitude;
        }
        self.regs[6] = self.noise_base.wrapping_add(self.add_to_noise) & 31;
        self.regs[7] = mixer;
        let env = self.env_base.wrapping_add(add_to_env as i8 as u16).wrapping_add(self.env_slide);
        self.regs[11] = env as u8;
        self.regs[12] = (env >> 8) as u8;
        if self.env_delay_count != 0 {
            self.env_delay_count -= 1;
            if self.env_delay_count == 0 {
                self.env_delay_count = self.env_delay;
                self.env_slide = self.env_slide.wrapping_add(self.env_slide_add);
            }
        }
        for c in 0..3 {
            self.events.note[c] = self.chans[c].note;
            self.events.enabled[c] = self.chans[c].enabled;
        }
        self.events.position = self.position();
        AyFrame { regs: self.regs }
    }

    fn set_sample(&mut self, c: usize, offset: u8) {
        self.chans[c].sample = self.word(105 + offset as usize) as usize;
    }

    fn set_ornament(&mut self, c: usize, n: u8) {
        self.chans[c].ornament = self.word(169 + 2 * n as usize) as usize;
        self.chans[c].orn_pos = 0;
    }

    fn set_envelope(&mut self, c: usize, shape: u8, at: &mut usize) {
        self.chans[c].envelope = true;
        self.regs[13] = shape;
        self.env_base = u16::from_be_bytes([self.rd(*at), self.rd(*at + 1)]);
        *at += 2;
        self.chans[c].orn_pos = 0;
        self.env_delay_count = 0;
        self.env_slide = 0;
    }

    /// Read one event of channel `c`'s stream.
    fn interpret(&mut self, c: usize) {
        let pr_note = self.chans[c].note;
        let pr_slide = self.chans[c].sliding;
        let mut at = self.chans[c].ptr;
        let mut cmds = Vec::new();
        loop {
            let b = self.rd(at);
            at += 1;
            match b {
                0xF0..=0xFF => {
                    self.chans[c].envelope = false;
                    self.set_ornament(c, b - 0xF0);
                    let s = self.rd(at);
                    at += 1;
                    self.set_sample(c, s & 0xFE);
                }
                0xD1..=0xEF => self.set_sample(c, (b - 0xD0) * 2),
                0xD0 => break,
                0xC1..=0xCF => self.chans[c].volume = b - 0xC0,
                0xC0 => {
                    self.chans[c].enabled = false;
                    self.restart(c);
                    self.events.note_off[c] = true;
                    break;
                }
                0xB2..=0xBF => self.set_envelope(c, b - 0xB1, &mut at),
                0xB1 => {
                    self.chans[c].skip = self.rd(at);
                    at += 1;
                }
                0xB0 => {
                    self.chans[c].envelope = false;
                    self.chans[c].orn_pos = 0;
                }
                0x50..=0xAF => {
                    self.chans[c].note = b - 0x50;
                    self.chans[c].enabled = true;
                    self.restart(c);
                    self.events.note_on[c] = true;
                    break;
                }
                0x40..=0x4F => self.set_ornament(c, b - 0x40),
                0x20..=0x3F => self.noise_base = b - 0x20,
                0x10..=0x1F => {
                    self.chans[c].envelope = false;
                    self.chans[c].orn_pos = 0;
                    if b != 0x10 {
                        self.set_envelope(c, b - 0x10, &mut at);
                    }
                    let s = self.rd(at);
                    at += 1;
                    self.set_sample(c, s & 0xFE);
                }
                _ => cmds.push(b),
            }
        }
        self.chans[c].skip_count = self.chans[c].skip;
        for &cmd in cmds.iter().rev() {
            match cmd {
                1 => {
                    let d = self.rd(at);
                    let step = self.word(at + 1);
                    at += 3;
                    let ch = &mut self.chans[c];
                    ch.simple_gliss = true;
                    ch.slide_delay = d;
                    ch.slide_count = if d == 0 { (self.version >= 7) as u8 } else { d };
                    ch.slide_step = step;
                    ch.onoff_count = 0;
                }
                2 => {
                    let d = self.rd(at);
                    let lo = self.rd(at + 3);
                    let hi = self.rd(at + 4);
                    at += 5;
                    let notes = self.notes;
                    let version = self.version;
                    let ch = &mut self.chans[c];
                    ch.simple_gliss = false;
                    ch.slide_delay = d;
                    ch.slide_count = d;
                    ch.slide_to_note = ch.note;
                    ch.tone_delta = notes[ch.note.min(95) as usize].wrapping_sub(notes[pr_note.min(95) as usize]);
                    ch.note = pr_note;
                    if version >= 6 {
                        ch.sliding = pr_slide;
                    }
                    let diff = if hi == 0 { ch.tone_delta.wrapping_sub(ch.sliding) } else { ch.sliding.wrapping_sub(ch.tone_delta) };
                    ch.slide_step = if diff & 0x8000 == 0 {
                        u16::from_le_bytes([lo, hi])
                    } else {
                        u16::from_le_bytes([lo.wrapping_neg(), !hi])
                    };
                    ch.onoff_count = 0;
                }
                3 => {
                    self.chans[c].sample_pos = self.rd(at);
                    at += 1;
                }
                4 => {
                    self.chans[c].orn_pos = self.rd(at);
                    at += 1;
                }
                5 => {
                    let on = self.rd(at);
                    let off = self.rd(at + 1);
                    at += 2;
                    let ch = &mut self.chans[c];
                    ch.on_delay = on;
                    ch.onoff_count = on;
                    ch.off_delay = off;
                    ch.slide_count = 0;
                    ch.sliding = 0;
                }
                8 => {
                    self.env_delay = self.rd(at);
                    self.env_delay_count = self.env_delay;
                    self.env_slide_add = self.word(at + 1);
                    at += 3;
                }
                9 => {
                    self.delay = self.rd(at);
                    at += 1;
                }
                _ => {}
            }
        }
        self.chans[c].ptr = at;
    }

    /// What a note (or note off) resets.
    fn restart(&mut self, c: usize) {
        let ch = &mut self.chans[c];
        ch.sample_pos = 0;
        ch.orn_pos = 0;
        ch.amp_slide = 0;
        ch.noise_slide = 0;
        ch.env_slide = 0;
        ch.slide_count = 0;
        ch.sliding = 0;
        ch.tone_acc = 0;
        ch.onoff_count = 0;
    }

    fn chan_regs(&mut self, c: usize, mixer: &mut u8, add_to_env: &mut u8) {
        self.chans[c].amplitude = 0;
        if self.chans[c].enabled {
            let (orn, smp) = (self.chans[c].ornament, self.chans[c].sample);
            let (o_loop, o_len) = (self.rd(orn), self.rd(orn + 1));
            let o_pos = self.chans[c].orn_pos;
            let offset = self.rd(orn + 2 + o_pos as usize);
            let (s_loop, s_len) = (self.rd(smp), self.rd(smp + 1));
            let s_pos = self.chans[c].sample_pos;
            let tick = smp + 2 + s_pos.wrapping_mul(4) as usize;
            let (b0, b1) = (self.rd(tick), self.rd(tick + 1));
            let tone_word = self.word(tick + 2);
            let notes = self.notes;
            let volumes = self.volumes;
            let ch = &mut self.chans[c];
            ch.orn_pos = if o_pos.wrapping_add(1) < o_len { o_pos.wrapping_add(1) } else { o_loop };
            ch.sample_pos = if s_pos.wrapping_add(1) < s_len { s_pos.wrapping_add(1) } else { s_loop };

            let mut note = ch.note.wrapping_add(offset);
            if note & 0x80 != 0 {
                note = 0;
            } else if note >= 96 {
                note = 95;
            }
            let t = tone_word.wrapping_add(ch.tone_acc);
            if b1 & 0x40 != 0 {
                ch.tone_acc = t;
            }
            ch.tone = notes[note as usize].wrapping_add(t).wrapping_add(ch.sliding) & 0xFFF;

            if ch.slide_count != 0 {
                ch.slide_count -= 1;
                if ch.slide_count == 0 {
                    ch.slide_count = ch.slide_delay;
                    let hi = (ch.slide_step >> 8) as u8;
                    let new = ch.slide_step.wrapping_add(ch.sliding);
                    ch.sliding = new;
                    if !ch.simple_gliss {
                        let d = if hi == 0 { new.wrapping_sub(ch.tone_delta) } else { ch.tone_delta.wrapping_sub(new) };
                        if d & 0x8000 == 0 {
                            ch.note = ch.slide_to_note;
                            ch.slide_count = 0;
                            ch.sliding = 0;
                        }
                    }
                }
            }

            if b0 & 0x80 != 0 {
                if b0 & 0x40 != 0 {
                    if ch.amp_slide != 15 {
                        ch.amp_slide = ch.amp_slide.wrapping_add(1);
                    }
                } else if ch.amp_slide != 0xF1 {
                    ch.amp_slide = ch.amp_slide.wrapping_sub(1);
                }
            }
            let mut a = (b1 & 15).wrapping_add(ch.amp_slide);
            if a & 0x80 != 0 {
                a = 0;
            } else if a >= 16 {
                a = 15;
            }
            let mut amp = volumes[ch.volume as usize & 15][a as usize];
            if b0 & 1 == 0 && ch.envelope {
                amp |= 0x10;
            }
            ch.amplitude = amp;

            if b1 & 0x80 != 0 {
                let raw = (b0 >> 1) & 31;
                let e = (if raw & 16 != 0 { raw | 0xE0 } else { raw }).wrapping_add(ch.env_slide);
                if b1 & 0x20 != 0 {
                    ch.env_slide = e;
                }
                *add_to_env = add_to_env.wrapping_add(e);
            } else {
                let n = (b0 >> 1).wrapping_add(ch.noise_slide);
                self.add_to_noise = n;
                if b1 & 0x20 != 0 {
                    ch.noise_slide = n;
                }
            }
            *mixer |= (b1 >> 1) & 0x48;
        }
        *mixer >>= 1;
        let ch = &mut self.chans[c];
        if ch.onoff_count != 0 {
            ch.onoff_count -= 1;
            if ch.onoff_count == 0 {
                ch.enabled = !ch.enabled;
                ch.onoff_count = if ch.enabled { ch.on_delay } else { ch.off_delay };
            }
        }
    }
}
