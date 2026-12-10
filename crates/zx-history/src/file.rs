//! Replay files (`.fzr`): a session that can be played again exactly,
//! for bug reports and sharing. See docs/studio/S4.md for the format.
//!
//! A replay holds the machine as one history segment began (its state,
//! settings and the tape in the deck), every input after that, the states
//! after changes from outside (resets, pokes), and a hash of the machine
//! state once a second. It never holds a ROM: only a hash identifies it, and
//! the player must have the same ROM. Playing it back compares the hashes
//! and names the frame where the machine first differs.

use std::sync::Arc;

use zx::{Machine, MachineExtras, Model};

use crate::codec::{self, get_varint, put_varint};
use crate::history::{Data, EvKind, Event, Keyframe, Mode, Segment};
use crate::{Config, History, MarkKind, Marker, Media, Pos};

/// File extension.
pub const EXTENSION: &str = "fzr";
const MAGIC: &[u8; 4] = b"FZR1";
const VERSION: u16 = 1;

/// A replay file's contents.
#[derive(Clone, Debug)]
pub struct Replay {
    pub creator: String,
    pub label: String,
    pub model: Model,
    pub config: Config,
    pub rom_hash: u64,
    pub custom_rom: bool,
    pub frame_hz: f64,
    /// The tape in the deck at the start.
    pub media: Option<Media>,
    /// The machine at frame 0 (`Machine::save_state`) and the rest of it.
    pub start_state: Vec<u8>,
    pub start_extras: MachineExtras,
    start_frame_ic: u64,
    /// Inputs and setting changes.
    pub(crate) events: Vec<Event>,
    /// States after changes from outside.
    pub(crate) forced: Vec<FileKeyframe>,
    /// (frame, state hash).
    pub hashes: Vec<(u64, u64)>,
    pub markers: Vec<Marker>,
    pub end: Pos,
}

pub(crate) struct FileKeyframe {
    pos: Pos,
    ev: usize,
    frame_start_ic: u64,
    state: Vec<u8>,
    extras: MachineExtras,
    config: Config,
}

impl Clone for FileKeyframe {
    fn clone(&self) -> Self {
        FileKeyframe {
            pos: self.pos,
            ev: self.ev,
            frame_start_ic: self.frame_start_ic,
            state: self.state.clone(),
            extras: self.extras.clone(),
            config: self.config.clone(),
        }
    }
}

impl std::fmt::Debug for FileKeyframe {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "FileKeyframe({:?})", self.pos)
    }
}

impl Clone for Event {
    fn clone(&self) -> Self {
        Event {
            pos: self.pos,
            kind: match &self.kind {
                EvKind::Input(d) => EvKind::Input(d.clone()),
                EvKind::Config(c) => EvKind::Config(c.clone()),
            },
        }
    }
}

impl std::fmt::Debug for Event {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Event({:?})", self.pos)
    }
}

impl Replay {
    pub fn seconds(&self) -> f64 {
        self.end.frame as f64 / self.frame_hz.max(1.0)
    }

    pub fn event_count(&self) -> usize {
        self.events.len()
    }

    /// Remove input event `i` (tests: a tampered file). Returns where it was.
    #[doc(hidden)]
    pub fn tamper_event(&mut self, i: usize) -> Option<Pos> {
        let idx = self.events.iter().enumerate().filter(|(_, e)| matches!(e.kind, EvKind::Input(_))).nth(i)?.0;
        let e = self.events.remove(idx);
        for k in &mut self.forced {
            if k.ev > idx {
                k.ev -= 1;
            }
        }
        Some(e.pos)
    }
}

// ---------------------------------------------------------------- settings

/// Options as `key=value` lines (unknown keys are ignored when read).
pub fn config_to_text(c: &Config) -> String {
    let o = &c.options;
    let b = |v: bool| if v { "1" } else { "0" };
    format!(
        "cpu_speed={}\nissue2={}\ntape_fast_load={}\ntape_auto_play={}\ntape_accelerate={}\ntape_sound={}\ntape_fast_save={}\nay_chip={:?}\nay_stereo={:?}\nbeeper_volume={}\nay_volume={}\nkempston_mouse={}\nulaplus={}\nlate_timings={}\nturbosound={}\nay_on_48k={}\nspecdrum={}\ncovox={}\ntape_128_mode={:?}\n",
        c.cpu_speed,
        b(o.issue2),
        b(o.tape_fast_load),
        b(o.tape_auto_play),
        b(o.tape_accelerate),
        b(o.tape_sound),
        b(o.tape_fast_save),
        o.ay_chip,
        o.ay_stereo,
        o.beeper_volume,
        o.ay_volume,
        b(o.kempston_mouse),
        b(o.ulaplus),
        b(o.late_timings),
        b(o.turbosound),
        b(o.ay_on_48k),
        b(o.specdrum),
        b(o.covox),
        o.tape_128_mode,
    )
}

pub fn config_from_text(text: &str) -> Config {
    let mut c = Config { options: zx::Options::default(), cpu_speed: 1 };
    let o = &mut c.options;
    // Files from before `tape_fast_save` saved through the trap only with
    // fast loading.
    let mut fast_save = None;
    for line in text.lines() {
        let Some((k, v)) = line.split_once('=') else { continue };
        let on = v == "1";
        match k {
            "cpu_speed" => c.cpu_speed = v.parse().unwrap_or(1),
            "issue2" => o.issue2 = on,
            "tape_fast_load" => o.tape_fast_load = on,
            "tape_auto_play" => o.tape_auto_play = on,
            "tape_accelerate" => o.tape_accelerate = on,
            "tape_sound" => o.tape_sound = on,
            "tape_fast_save" => fast_save = Some(on),
            "ay_chip" => {
                o.ay_chip = if v == "Ym2149" { zx::AyChip::Ym2149 } else { zx::AyChip::Ay8912 };
            }
            "ay_stereo" => {
                o.ay_stereo = match v {
                    "Mono" => zx::StereoMode::Mono,
                    "Acb" => zx::StereoMode::Acb,
                    _ => zx::StereoMode::Abc,
                }
            }
            "beeper_volume" => o.beeper_volume = v.parse().unwrap_or(o.beeper_volume),
            "ay_volume" => o.ay_volume = v.parse().unwrap_or(o.ay_volume),
            "kempston_mouse" => o.kempston_mouse = on,
            "ulaplus" => o.ulaplus = on,
            "late_timings" => o.late_timings = on,
            "turbosound" => o.turbosound = on,
            "ay_on_48k" => o.ay_on_48k = on,
            "specdrum" => o.specdrum = on,
            "covox" => o.covox = on,
            "tape_128_mode" => {
                o.tape_128_mode = match v {
                    "Basic128" => zx::Tape128Mode::Basic128,
                    "Usr0" => zx::Tape128Mode::Usr0,
                    "Basic48" => zx::Tape128Mode::Basic48,
                    _ => zx::Tape128Mode::Auto,
                }
            }
            _ => {}
        }
    }
    o.tape_fast_save = fast_save.unwrap_or(o.tape_fast_load);
    c
}

// ---------------------------------------------------------------- writing

fn section(out: &mut Vec<u8>, tag: &[u8; 4], body: &[u8]) {
    out.extend_from_slice(tag);
    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    out.extend_from_slice(body);
}

fn put_str(out: &mut Vec<u8>, s: &str) {
    put_varint(out, s.len() as u64);
    out.extend_from_slice(s.as_bytes());
}

fn put_blob(out: &mut Vec<u8>, b: &[u8]) {
    put_varint(out, b.len() as u64);
    out.extend_from_slice(b);
}

fn mark_code(k: MarkKind) -> u8 {
    match k {
        MarkKind::Load => 0,
        MarkKind::Reset => 1,
        MarkKind::Edit => 2,
        MarkKind::Restore => 3,
        MarkKind::Gap => 4,
        MarkKind::Model => 5,
        MarkKind::BreakpointHit => 6,
        MarkKind::Death => 7,
        MarkKind::Diverged => 8,
        MarkKind::Note => 9,
    }
}

fn mark_kind(c: u8) -> MarkKind {
    match c {
        0 => MarkKind::Load,
        1 => MarkKind::Reset,
        2 => MarkKind::Edit,
        3 => MarkKind::Restore,
        4 => MarkKind::Gap,
        5 => MarkKind::Model,
        6 => MarkKind::BreakpointHit,
        7 => MarkKind::Death,
        8 => MarkKind::Diverged,
        _ => MarkKind::Note,
    }
}

/// Media that must never go into a replay file.
fn is_rom_like(name: &str, data: &[u8]) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".rom") || lower.ends_with(".bin") && data.len() % 0x4000 == 0
}

impl History {
    /// The history segment the machine is in, as a replay file: from the
    /// segment's start to the end of the recording.
    pub fn save_replay(&mut self, m: &Machine, creator: &str) -> Result<Vec<u8>, String> {
        if self.keyframes.is_empty() {
            return Err("Nothing recorded yet".into());
        }
        if m.has_divmmc() {
            return Err("Replays can't include DivMMC sessions (its memory holds firmware and card data)".into());
        }
        if m.has_beta128() {
            return Err("Replays can't include Beta 128 disk sessions (the disks are not in the file)".into());
        }
        let k_here = self.keyframe_at(self.pos.min(self.end)).unwrap_or(0);
        let seg_id = self.keyframes[k_here].seg;
        let seg = self.segments.iter().find(|s| s.id == seg_id).cloned().ok_or("that part of the history is gone")?;
        let first = self.keyframes.iter().position(|k| k.seg == seg_id).ok_or("empty segment")?;
        let last = self.keyframes.iter().rposition(|k| k.seg == seg_id).unwrap_or(first);
        let base = self.keyframes[first].pos;
        let seg_end = self.keyframes.get(last + 1).map_or(self.end, |k| k.pos);
        let rel = |p: Pos| Pos::new(p.frame - base.frame, if p.frame == base.frame { p.sub - base.sub.min(p.sub) } else { p.sub });
        if base.sub != 0 {
            return Err("This part of the history starts mid-frame; reset or load a program first".into());
        }

        let mut out = Vec::new();
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&VERSION.to_le_bytes());
        let kf0 = &self.keyframes[first];
        let meta = format!(
            "creator={creator}\nlabel={}\nframes={}\nend_sub={}\nframe_hz={}\nmodel={}\n",
            seg.label.replace('\n', " "),
            seg_end.frame - base.frame,
            if seg_end.frame == base.frame { 0 } else { seg_end.sub },
            kf0.model.frame_hz(),
            kf0.model.id()
        );
        section(&mut out, b"META", meta.as_bytes());
        section(&mut out, b"MACH", config_to_text(&kf0.config).as_bytes());
        let mut romh = Vec::new();
        romh.extend_from_slice(&m.rom_hash().to_le_bytes());
        romh.push(m.has_custom_rom() as u8);
        section(&mut out, b"ROMH", &romh);
        if let Some(media) = &seg.deck {
            if is_rom_like(&media.name, &media.data) {
                return Err(format!("{} looks like a ROM: replays never include ROMs", media.name));
            }
            let mut b = Vec::new();
            put_str(&mut b, &media.name);
            put_blob(&mut b, &codec::lz_compress(&media.data));
            section(&mut out, b"MDIA", &b);
        }
        let start_raw = self.raw_state(first)?;
        let mut b = Vec::new();
        put_blob(&mut b, &codec::lz_compress(&start_raw));
        put_blob(&mut b, &self.keyframes[first].extras.to_portable());
        put_varint(&mut b, self.keyframes[first].frame_start_ic);
        section(&mut out, b"SNAP", &b);

        // Events of the segment.
        let ev0 = self.keyframes[first].ev;
        let ev1 = self.keyframes.get(last + 1).map_or(self.events.len(), |k| k.ev);
        let mut b = Vec::new();
        put_varint(&mut b, (ev1 - ev0) as u64);
        let mut prev_frame = 0;
        for e in &self.events[ev0..ev1] {
            let p = rel(e.pos);
            put_varint(&mut b, p.frame - prev_frame);
            prev_frame = p.frame;
            put_varint(&mut b, p.sub);
            match &e.kind {
                EvKind::Input(d) => {
                    b.push(0);
                    put_blob(&mut b, d);
                }
                EvKind::Config(c) => {
                    b.push(1);
                    put_str(&mut b, &config_to_text(c));
                }
            }
        }
        section(&mut out, b"EVNT", &b);

        // States after changes from outside, each a delta on the one before.
        let mut b = Vec::new();
        let forced: Vec<usize> = (first + 1..=last).filter(|&i| self.keyframes[i].forced).collect();
        put_varint(&mut b, forced.len() as u64);
        let mut prev = start_raw.clone();
        for i in forced {
            let raw = self.raw_state(i)?;
            let k = &self.keyframes[i];
            let p = rel(k.pos);
            put_varint(&mut b, p.frame);
            put_varint(&mut b, p.sub);
            put_varint(&mut b, (k.ev - ev0) as u64);
            put_varint(&mut b, k.frame_start_ic);
            if raw.len() == prev.len() {
                b.push(1);
                put_blob(&mut b, &codec::lz_compress(&codec::xor_delta(&prev, &raw)));
            } else {
                b.push(0);
                put_blob(&mut b, &codec::lz_compress(&raw));
            }
            put_blob(&mut b, &k.extras.to_portable());
            put_str(&mut b, &config_to_text(&k.config));
            prev = raw;
        }
        section(&mut out, b"KEYF", &b);

        let mut b = Vec::new();
        let idx: Vec<usize> = (0..self.hashes.len())
            .filter(|&i| self.hashes[i].0 >= base.frame && Pos::frame(self.hashes[i].0) <= seg_end)
            .collect();
        let hs: Vec<(u64, u64)> = idx.into_iter().filter_map(|i| self.hash_at(i).map(|h| (self.hashes[i].0, h))).collect();
        put_varint(&mut b, hs.len() as u64);
        let mut prev_f = 0;
        for (f, h) in hs {
            let f = f - base.frame;
            put_varint(&mut b, f - prev_f);
            prev_f = f;
            b.extend_from_slice(&h.to_le_bytes());
        }
        section(&mut out, b"HASH", &b);

        let mut b = Vec::new();
        let mk: Vec<&Marker> = self.markers.iter().filter(|mk| mk.pos >= base && mk.pos <= seg_end).collect();
        put_varint(&mut b, mk.len() as u64);
        for mk in mk {
            let p = rel(mk.pos);
            put_varint(&mut b, p.frame);
            put_varint(&mut b, p.sub);
            b.push(mark_code(mk.kind));
            put_str(&mut b, &mk.label);
        }
        section(&mut out, b"MARK", &b);
        section(&mut out, b"END ", &[]);
        Ok(out)
    }

    /// Start playing a replay: the machine is put at its start and follows
    /// it (inputs from the file, the user's ignored) to its end, then the
    /// history records on from there. Hash mismatches are reported by
    /// [`History::diverged`]. The history is replaced by the replay's.
    pub fn play_replay(&mut self, m: &mut Machine, r: &Replay) -> Result<(), String> {
        // The ROM must be the one the replay was made with.
        if m.model() != r.model {
            m.set_model(r.model);
        }
        if m.rom_hash() != r.rom_hash {
            return Err(if r.custom_rom {
                "This replay was recorded with a custom ROM: load the same ROM first".into()
            } else {
                "This replay was recorded with a different ROM for this model".into()
            });
        }
        let settings = self.settings.clone();
        *self = History::new(settings);
        self.frame_hz = r.frame_hz;
        self.segments.push(Segment {
            id: 0,
            start: Pos::default(),
            label: r.label.clone(),
            deck: r.media.clone().map(Arc::new),
            restorable: true,
        });
        self.env_seg = None;
        self.bump_segment_ids(1);
        let cfg0 = Arc::new(r.config.clone());
        let extras0 = Arc::new(r.start_extras.clone());
        self.keyframes.push(Keyframe {
            pos: Pos::default(),
            ev: 0,
            tstate: 0,
            frame_start_ic: r.start_frame_ic(),
            seg: 0,
            data: Data::Full(codec::lz_compress(&r.start_state)),
            extras: extras0,
            config: cfg0,
            forced: true,
            model: r.model,
        });
        for k in &r.forced {
            self.keyframes.push(Keyframe {
                pos: k.pos,
                ev: k.ev,
                tstate: 0,
                frame_start_ic: k.frame_start_ic,
                seg: 0,
                data: Data::Full(codec::lz_compress(&k.state)),
                extras: Arc::new(k.extras.clone()),
                config: Arc::new(k.config.clone()),
                forced: true,
                model: r.model,
            });
        }
        self.events = r.events.clone();
        self.hashes = r.hashes.clone();
        self.markers = r.markers.clone();
        self.end = r.end;
        self.bytes = self.keyframes.iter().map(|k| match &k.data {
            Data::Full(d) | Data::Delta(d) => d.len() + 400,
        }).sum::<usize>()
            + self.events.len() * 56;
        self.recording = true;
        let cur = self.restore(m, 0)?;
        self.adopt(m, cur);
        self.last_raw = Some(Arc::new(r.start_state.clone()));
        self.last_periodic = 0;
        self.mode = if self.end > Pos::default() { Mode::Replay } else { Mode::Live };
        Ok(())
    }

    /// Play a whole replay at full speed: (frames played, first frame
    /// whose state differed from the recording).
    pub fn verify_replay(&mut self, m: &mut Machine, r: &Replay) -> Result<(u64, Option<u64>), String> {
        self.play_replay(m, r)?;
        let mut audio = Vec::new();
        m.set_frame_skip(true);
        while self.mode == Mode::Replay {
            self.before_frame(m);
            let st = m.run_frame();
            if st.breakpoint {
                // Not looking for stops here.
                continue;
            }
            self.after_run(m);
            audio.clear();
            m.take_audio(&mut audio);
        }
        m.set_frame_skip(false);
        Ok((self.pos.frame, self.diverged))
    }
}

impl Replay {
    fn start_frame_ic(&self) -> u64 {
        self.start_frame_ic
    }
}

// ---------------------------------------------------------------- reading

struct Rd<'a>(&'a [u8], usize);

impl<'a> Rd<'a> {
    fn v(&mut self) -> Result<u64, String> {
        get_varint(self.0, &mut self.1).ok_or_else(|| "replay file is cut short".to_string())
    }
    fn u8(&mut self) -> Result<u8, String> {
        let b = *self.0.get(self.1).ok_or("replay file is cut short")?;
        self.1 += 1;
        Ok(b)
    }
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let s = self.0.get(self.1..self.1 + n).ok_or("replay file is cut short")?;
        self.1 += n;
        Ok(s)
    }
    fn blob(&mut self) -> Result<&'a [u8], String> {
        let n = self.v()? as usize;
        self.take(n)
    }
    fn str(&mut self) -> Result<String, String> {
        Ok(String::from_utf8_lossy(self.blob()?).into_owned())
    }
}

/// Read a replay file.
pub fn parse(data: &[u8]) -> Result<Replay, String> {
    if data.len() < 6 || &data[..4] != MAGIC {
        return Err("not a Ferrite replay (.fzr)".into());
    }
    let version = u16::from_le_bytes([data[4], data[5]]);
    if version > VERSION {
        return Err(format!("replay format {version} is newer than this Ferrite understands"));
    }
    let mut at = 6;
    let mut meta = String::new();
    let mut mach = String::new();
    let mut rom: Option<(u64, bool)> = None;
    let mut media = None;
    let mut snap: Option<(Vec<u8>, MachineExtras, u64)> = None;
    let mut events = Vec::new();
    let mut forced = Vec::new();
    let mut hashes = Vec::new();
    let mut markers = Vec::new();
    let mut ended = false;
    while at + 8 <= data.len() {
        let tag: [u8; 4] = data[at..at + 4].try_into().unwrap();
        let len = u32::from_le_bytes(data[at + 4..at + 8].try_into().unwrap()) as usize;
        let body = data.get(at + 8..at + 8 + len).ok_or("replay file is cut short")?;
        at += 8 + len;
        let mut r = Rd(body, 0);
        match &tag {
            b"META" => meta = String::from_utf8_lossy(body).into_owned(),
            b"MACH" => mach = String::from_utf8_lossy(body).into_owned(),
            b"ROMH" => {
                let h = u64::from_le_bytes(r.take(8)?.try_into().unwrap());
                rom = Some((h, r.u8()? != 0));
            }
            b"MDIA" => {
                let name = r.str()?;
                let d = codec::lz_decompress(r.blob()?)?;
                media = Some(Media { name, data: Arc::new(d) });
            }
            b"SNAP" => {
                let state = codec::lz_decompress(r.blob()?)?;
                let extras = MachineExtras::from_portable(r.blob()?)?;
                let ic = r.v()?;
                snap = Some((state, extras, ic));
            }
            b"EVNT" => {
                let n = r.v()? as usize;
                let mut frame = 0;
                for _ in 0..n {
                    frame += r.v()?;
                    let sub = r.v()?;
                    let kind = match r.u8()? {
                        0 => EvKind::Input(r.blob()?.to_vec().into_boxed_slice()),
                        1 => EvKind::Config(Arc::new(config_from_text(&r.str()?))),
                        k => return Err(format!("unknown event kind {k} in replay")),
                    };
                    events.push(Event { pos: Pos::new(frame, sub), kind });
                }
            }
            b"KEYF" => {
                let n = r.v()? as usize;
                let mut prev = snap.as_ref().map(|s| s.0.clone()).ok_or("replay: states before the start")?;
                for _ in 0..n {
                    let pos = Pos::new(r.v()?, r.v()?);
                    let ev = r.v()? as usize;
                    let frame_start_ic = r.v()?;
                    let delta = r.u8()? == 1;
                    let z = codec::lz_decompress(r.blob()?)?;
                    let state = if delta {
                        let mut s = prev.clone();
                        codec::apply_xor_delta(&mut s, &z)?;
                        s
                    } else {
                        z
                    };
                    let extras = MachineExtras::from_portable(r.blob()?)?;
                    let config = config_from_text(&r.str()?);
                    prev = state.clone();
                    forced.push(FileKeyframe { pos, ev, frame_start_ic, state, extras, config });
                }
            }
            b"HASH" => {
                let n = r.v()? as usize;
                let mut f = 0;
                for _ in 0..n {
                    f += r.v()?;
                    hashes.push((f, u64::from_le_bytes(r.take(8)?.try_into().unwrap())));
                }
            }
            b"MARK" => {
                let n = r.v()? as usize;
                for _ in 0..n {
                    let pos = Pos::new(r.v()?, r.v()?);
                    let kind = mark_kind(r.u8()?);
                    let label = r.str()?;
                    markers.push(Marker { pos, kind, label });
                }
            }
            b"END " => {
                ended = true;
                break;
            }
            _ => {} // a later version's section
        }
    }
    if !ended {
        return Err("replay file is cut short".into());
    }
    let get = |k: &str| meta.lines().find_map(|l| l.strip_prefix(k).and_then(|r| r.strip_prefix('='))).unwrap_or("");
    let model = Model::from_id(get("model")).ok_or("replay: unknown model")?;
    let (start_state, start_extras, start_frame_ic) = snap.ok_or("replay: no start state")?;
    let (rom_hash, custom_rom) = rom.ok_or("replay: no ROM identity")?;
    if events.iter().zip(events.iter().skip(1)).any(|(a, b)| b.pos < a.pos) {
        return Err("replay: events out of order".into());
    }
    if forced.iter().any(|k| k.ev > events.len()) {
        return Err("replay: bad state index".into());
    }
    Ok(Replay {
        creator: get("creator").to_string(),
        label: get("label").to_string(),
        model,
        config: config_from_text(&mach),
        rom_hash,
        custom_rom,
        frame_hz: get("frame_hz").parse().unwrap_or(model.frame_hz()),
        media,
        start_state,
        start_extras,
        start_frame_ic,
        events,
        forced,
        hashes,
        markers,
        end: Pos::new(get("frames").parse().unwrap_or(0), get("end_sub").parse().unwrap_or(0)),
    })
}
