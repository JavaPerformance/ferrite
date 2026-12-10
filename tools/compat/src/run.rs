//! Running one title headless and classifying what happened.

use std::path::Path;

use zx::{JoystickKind, Key, Machine, Model};
use zx_library::{Settings, joystick, needs};

use crate::image::Image;
use crate::ocr::{self, Sign};

pub const TRDOS_ROM: &str = "/root/thingy/third_party/trdos/trdos503.rom";
pub const IF1_ROM: &str = "/root/thingy/third_party/if1/if1-2.rom";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Defaults: ROM traps for standard blocks, accelerated ROM edge loop,
    /// custom loaders played in real time, CPU at 1x (cycle-exact).
    Fast,
    /// No traps, no acceleration: the tape is played as a signal, with the
    /// CPU at `TURBO`x while it plays (1x otherwise).
    Real,
    /// No traps, no acceleration, CPU always at 1x.
    RealExact,
}

impl Mode {
    pub fn name(self) -> &'static str {
        match self {
            Mode::Fast => "fast",
            Mode::Real => "real",
            Mode::RealExact => "exact",
        }
    }

    pub fn parse(s: &str) -> Option<Mode> {
        [Mode::Fast, Mode::Real, Mode::RealExact].into_iter().find(|m| m.name() == s)
    }
}

pub const TURBO: u32 = 4096;

/// What to run.
pub struct Job {
    pub id: String,
    pub title: String,
    pub file_name: String,
    pub bytes: Vec<u8>,
    pub settings: Settings,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Class {
    Panic,
    FileError,
    LoadError,
    NoLoad,
    LoadStuck,
    Reset,
    Crash,
    BasicReport,
    Blank,
    Static,
    Frozen,
    Plausible,
}

impl Class {
    pub fn name(self) -> &'static str {
        match self {
            Class::Panic => "panic",
            Class::FileError => "file_error",
            Class::LoadError => "load_error",
            Class::NoLoad => "no_load",
            Class::LoadStuck => "load_stuck",
            Class::Reset => "reset",
            Class::Crash => "crash",
            Class::BasicReport => "basic_report",
            Class::Blank => "blank",
            Class::Static => "static",
            Class::Frozen => "frozen",
            Class::Plausible => "plausible",
        }
    }

    /// The task's coarse groups.
    pub fn group(self) -> &'static str {
        match self {
            Class::Panic => "panic",
            Class::FileError | Class::LoadError | Class::NoLoad | Class::LoadStuck => "load error",
            Class::Reset | Class::Crash | Class::BasicReport => "reset/crash",
            Class::Blank | Class::Static | Class::Frozen => "blank/unchanged",
            Class::Plausible => "plausible",
        }
    }

    pub fn colour(self) -> u32 {
        match self.group() {
            "plausible" => 0x1E6B1E,
            "blank/unchanged" => 0x7A6A10,
            _ => 0x8A1E1E,
        }
    }
}

pub struct Outcome {
    pub class: Class,
    pub detail: String,
    pub model: String,
    pub load_frames: u64,
    pub emulated_s: f64,
    pub tape: String,
    pub pc: u16,
    pub changes_after_load: u32,
    pub changes_last_10s: u32,
    pub responded: bool,
    pub notes: Vec<String>,
    pub host_ms: u128,
    pub final_shot: Option<Image>,
    pub load_shot: Option<Image>,
    pub inspect: Option<String>,
    /// The AY made a sound (an amplitude register non-zero) after the load
    /// began.
    pub ay: bool,
    /// How the tape was started on a 128K model (`Tape128Mode` id and
    /// reason), empty otherwise.
    pub start: String,
}

impl Outcome {
    fn failed(class: Class, detail: String, model: &str) -> Outcome {
        Outcome {
            class,
            detail,
            model: model.to_string(),
            load_frames: 0,
            emulated_s: 0.0,
            tape: String::new(),
            pc: 0,
            changes_after_load: 0,
            changes_last_10s: 0,
            responded: false,
            notes: Vec::new(),
            host_ms: 0,
            final_shot: None,
            load_shot: None,
            inspect: None,
            ay: false,
            start: String::new(),
        }
    }
}

/// `COMPAT_TAPE_MODE` (auto, 128-basic, usr0, 48-basic): how tapes start on the 128K
/// models, for every title (a ZXDB "USR 0" need is then ignored). Unset:
/// the machine's default, or USR 0 for titles ZXDB says need it.
pub fn tape_mode_override() -> Option<zx::Tape128Mode> {
    let v = std::env::var("COMPAT_TAPE_MODE").ok()?;
    Some(zx::Tape128Mode::from_id(&v).unwrap_or_else(|| panic!("COMPAT_TAPE_MODE: {v}?")))
}

fn fnv(data: &[u8], seed: u64) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64 ^ seed;
    for &b in data {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

fn screen_hash(m: &Machine) -> u64 {
    fnv(&m.save_screen(), m.border() as u64)
}

/// All 6144 bitmap bytes alike and all attributes alike: nothing shown.
fn blank(scr: &[u8]) -> bool {
    let attr = &scr[6144..6912];
    let ink_paper_same = attr.iter().all(|&a| (a & 7) == ((a >> 3) & 7));
    let bits_same = scr[..6144].iter().all(|&b| b == scr[0]);
    ink_paper_same || (bits_same && attr.iter().all(|&a| a == attr[0]))
}

pub fn joystick_kind(name: &str) -> Option<JoystickKind> {
    match name {
        joystick::KEMPSTON => Some(JoystickKind::Kempston),
        joystick::SINCLAIR1 => Some(JoystickKind::Sinclair1),
        joystick::SINCLAIR2 => Some(JoystickKind::Sinclair2),
        joystick::CURSOR => Some(JoystickKind::Cursor),
        joystick::FULLER => Some(JoystickKind::Fuller),
        _ => None,
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Media {
    Tape,
    Plus3Disk,
    TrDos,
    Instant,
}

pub fn is_tape(name: &str) -> bool {
    media_of(name) == Media::Tape
}

fn media_of(name: &str) -> Media {
    let l = name.to_ascii_lowercase();
    let l = l.strip_suffix(".zip").unwrap_or(&l);
    let ext = l.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
    match ext {
        "tzx" | "tap" | "pzx" | "csw" | "wav" => Media::Tape,
        "dsk" => Media::Plus3Disk,
        "trd" | "scl" | "fdi" | "udi" => Media::TrDos,
        _ => Media::Instant,
    }
}

/// One scheduled key action.
struct Press {
    frame: u64,
    keys: Vec<Key>,
    hold: u64,
}

pub struct RunOpts {
    /// Seconds to run after the load has finished.
    pub extra_s: u32,
    /// Give up loading after this many emulated seconds.
    pub max_load_s: u32,
    /// Save a PNG every N frames into this directory (debugging).
    pub trace_shots: Option<(u64, std::path::PathBuf)>,
    /// Press the generic keys after loading.
    pub press_keys: bool,
    /// Describe the machine at the end (tape blocks, CPU, code at PC,
    /// screen text) in `Outcome::inspect`.
    pub inspect: bool,
    /// Also disassemble these ranges (address, instructions) at the end.
    pub dis: Vec<(u16, usize)>,
    /// Stop after this many frames (debugging).
    pub max_frames: Option<u64>,
    /// Log the CPU and tape each time PC reaches one of these (debugging).
    pub bps: Vec<u16>,
    /// Write every hit (frame, T-state, registers) to this file instead.
    pub bp_log: Option<std::path::PathBuf>,
}

impl Default for RunOpts {
    fn default() -> Self {
        RunOpts { extra_s: 30, max_load_s: 1200, trace_shots: None, press_keys: true, inspect: false, dis: Vec::new(), max_frames: None, bps: Vec::new(), bp_log: None }
    }
}

pub fn run(job: &Job, mode: Mode, opts: &RunOpts) -> Outcome {
    let t0 = std::time::Instant::now();
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run_inner(job, mode, opts)));
    let mut o = match r {
        Ok(o) => o,
        Err(e) => {
            let msg = e
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string()))
                .unwrap_or_else(|| "panic".into());
            Outcome::failed(Class::Panic, msg, &job.settings.model)
        }
    };
    o.host_ms = t0.elapsed().as_millis();
    o
}

fn run_inner(job: &Job, mode: Mode, opts: &RunOpts) -> Outcome {
    let s = &job.settings;
    let model = Model::from_id(&s.model).unwrap_or(Model::Spectrum48k);
    let mut notes = Vec::new();
    let mut m = Machine::new(model);
    let mut o = m.options().clone();
    o.tape_fast_load = mode == Mode::Fast;
    o.tape_accelerate = mode == Mode::Fast;
    o.late_timings = std::env::var_os("COMPAT_LATE").is_some();
    let small = model.is_48k_class();
    let mut usr0 = false;
    let mut beta = false;
    for n in &s.needs {
        match n.as_str() {
            needs::KEMPSTON_MOUSE => o.kempston_mouse = true,
            needs::AY if small => o.ay_on_48k = true,
            needs::AY => {}
            needs::TURBOSOUND => o.turbosound = true,
            needs::SPECDRUM => o.specdrum = true,
            needs::ULAPLUS => o.ulaplus = true,
            needs::USR0 => usr0 = tape_mode_override().is_none(),
            needs::TRDOS => beta = true,
            needs::PRINTER => m.attach_printer(false),
            needs::INTERFACE1 => match std::fs::read(IF1_ROM) {
                Ok(rom) => {
                    if let Err(e) = m.attach_interface1(rom) {
                        notes.push(format!("IF1: {e}"));
                    }
                }
                Err(_) => notes.push("no Interface 1 ROM".into()),
            },
            other => notes.push(format!("need not provided: {other}")),
        }
    }
    let media = media_of(&job.file_name);
    if media == Media::TrDos {
        beta = true;
    }
    if usr0 {
        o.tape_128_mode = zx::Tape128Mode::Usr0;
    }
    if let Some(mode) = tape_mode_override() {
        o.tape_128_mode = mode;
    }
    m.set_options(o);
    if beta {
        match std::fs::read(TRDOS_ROM) {
            Ok(rom) => m.attach_beta128(rom, true).unwrap(),
            Err(e) => return Outcome::failed(Class::FileError, format!("TR-DOS ROM: {e}"), &s.model),
        }
    }
    let joy = s.joystick.as_deref().and_then(joystick_kind);

    let info = match m.load_file(&job.file_name, &job.bytes) {
        Ok(i) => i,
        Err(e) => return Outcome::failed(Class::FileError, e, &s.model),
    };
    if let Some(msg) = &info.message {
        notes.push(msg.clone());
    }
    let start = info
        .tape_start
        .map(|s| format!("{} ({})", s.mode.id(), s.reason_text()))
        .unwrap_or_default();
    if !opts.bps.is_empty() {
        m.set_breakpoints(&opts.bps);
    }
    // Debugging: COMPAT_WATCH=START-END logs the PC of reads of that range.
    if let Ok(w) = std::env::var("COMPAT_WATCH")
        && let Some((a, b)) = w.split_once('-')
    {
        let a = u16::from_str_radix(a, 16).unwrap();
        let b = u16::from_str_radix(b, 16).unwrap();
        m.set_watchpoints(&[zx::Watchpoint::memory(zx::WatchKind::Read, a, b)]);
    }
    // Debugging: COMPAT_WATCH_OUT=PORT:MASK logs writes to those ports.
    if let Ok(w) = std::env::var("COMPAT_WATCH_OUT")
        && let Some((p, k)) = w.split_once(':')
    {
        let p = u16::from_str_radix(p, 16).unwrap();
        let k = u16::from_str_radix(k, 16).unwrap();
        m.set_watchpoints(&[zx::Watchpoint::port(zx::WatchKind::Out, p, k)]);
    }
    let mut bp_log = opts.bp_log.as_ref().map(|p| std::io::BufWriter::new(std::fs::File::create(p).unwrap()));
    let mut presses: Vec<Press> = Vec::new();
    // Debugging: start the tape load this many frames later (from the
    // 128K menu's tape loader on the 128K models).
    let delay: u64 = std::env::var("COMPAT_DELAY").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
    if delay > 0 && media == Media::Tape {
        m.reset(false);
        if model.is_48k_class() {
            let mut f = 110 + delay;
            for k in [vec![Key::J], vec![Key::Sym, Key::P], vec![Key::Sym, Key::P], vec![Key::Enter]] {
                presses.push(Press { frame: f, keys: k, hold: 4 });
                f += 12;
            }
        } else {
            presses.push(Press { frame: 150 + delay, keys: vec![Key::Enter], hold: 4 });
        }
    }

    let hz = model.frame_hz();
    let sec = |s: f64| (s * hz) as u64;
    let max_load = sec(opts.max_load_s as f64);
    let extra = sec(opts.extra_s as f64);

    let mut frame: u64 = 0;
    let mut emulated = 0f64;
    let mut last_active: f64 = 0.0; // emulated seconds
    let mut seen_active = false;
    let mut load_end: Option<u64> = if media == Media::Instant { Some(0) } else { None };
    let mut h_load_end = 0u64;
    // The screen when the media was last read (the loading screen, mostly).
    let mut h_media_end = screen_hash(&m);
    let mut load_shot = None;
    let mut last_hash = screen_hash(&m);
    let mut changes_after = 0u32;
    let mut change_frames: Vec<u64> = Vec::new();
    let mut last_change: u64 = 0;
    let mut first_load_error: Option<String> = None;
    let mut copyright_after: Option<String> = None;
    let mut copyright_at_load_end = false;
    let mut last_report: Option<String> = None;
    let mut di_halt_run = 0u64;
    let mut max_di_halt = 0u64;
    let mut pc_screen = 0u32;
    let mut samples_after = 0u32;
    let mut responded = false;
    let mut key_i = 0usize;
    let mut next_press: Option<u64> = None;
    let mut last_press: Option<u64> = None;
    let cycle_keys: [&[Key]; 5] = [&[Key::Space], &[Key::Enter], &[Key::N0], &[Key::N1], &[]];
    let mut active_presses: Vec<(u64, Vec<Key>, bool)> = Vec::new();
    let mut ay = false;
    let total_cap = max_load + extra + sec(120.0);

    loop {
        // Scheduled presses (USR 0 typing).
        for p in presses.iter().filter(|p| p.frame == frame) {
            for &k in &p.keys {
                m.key(k, true);
            }
            active_presses.push((frame + p.hold, p.keys.clone(), false));
        }
        // Release.
        active_presses.retain(|(until, keys, joyp)| {
            if *until == frame {
                for &k in keys {
                    m.key(k, false);
                }
                if *joyp && let Some(j) = joy {
                    m.joystick(j, 0);
                }
                false
            } else {
                true
            }
        });

        // Real mode: maximum turbo from the first media access until the
        // load has finished.
        let turbo = std::env::var("COMPAT_TURBO").ok().and_then(|v| v.parse().ok()).unwrap_or(TURBO);
        let speed = if mode == Mode::Real && seen_active && load_end.is_none() { turbo } else { 1 };
        if m.cpu_speed() != speed {
            m.set_cpu_speed(speed);
        }
        // Debugging: COMPAT_TRACE=FRAME logs every instruction of that frame
        // and the next one (printed at the end).
        if let Some(f0) = std::env::var("COMPAT_TRACE").ok().and_then(|v| v.parse::<u64>().ok())
            && frame == f0
        {
            m.set_trace(200_000);
        }
        let mut st = m.run_frame();
        let mut hits = 0;
        while st.breakpoint {
            if let Some(zx::StopReason::Watch { address, value, pc, .. }) = m.stop_reason()
                && hits < 50
            {
                eprintln!("  watch {address:04X} = {value:02X} by pc {pc:04X} frame {frame}");
                hits += 1;
                st = m.run_frame();
                continue;
            }
            let c = m.cpu();
            // Debugging: COMPAT_DUMP=FRAME dumps the 64K at hits from that frame on.
            if let Some(f0) = std::env::var("COMPAT_DUMP").ok().and_then(|v| v.parse::<u64>().ok())
                && frame >= f0
                && let Some(dir) = opts.bp_log.as_ref().and_then(|p| p.parent())
            {
                let mem: Vec<u8> = (0..=0xFFFFu16).map(|a| m.peek(a)).collect();
                let _ = std::fs::write(dir.join(format!("dump-{:04X}-{frame}.bin", c.pc)), mem);
            }
            if let Some(log) = bp_log.as_mut() {
                use std::io::Write;
                let _ = writeln!(
                    log,
                    "{:04X} {frame} {} {:04X} {:04X} {:04X} {:04X} {:04X} iff{} im{} i{:02X} r{:02X} sp{:04X} {} {}",
                    c.pc,
                    m.frame_tstate(),
                    c.af,
                    c.bc,
                    c.de,
                    c.hl,
                    c.ix,
                    c.iff1 as u8,
                    c.im,
                    c.i,
                    c.r,
                    c.sp,
                    m.paging_description().split(',').next().unwrap_or("").replace(' ', ""),
                    m.tape_summary().map(|t| format!("tape{}{}", t.current, if t.playing { "p" } else { "s" })).unwrap_or_default()
                );
            } else if hits < 20 {
                eprintln!(
                    "  bp {:04X} frame {frame} AF {:04X} BC {:04X} DE {:04X} HL {:04X} IX {:04X} SP {:04X} tape {:?}",
                    c.pc, c.af, c.bc, c.de, c.hl, c.ix, c.sp, m.tape_summary().map(|t| (t.current, t.playing))
                );
            }
            hits += 1;
            st = m.run_frame();
        }
        emulated += speed as f64 / hz;
        frame += 1;

        // Media activity.
        let active = match media {
            Media::Tape => m.tape_summary().is_some_and(|t| t.playing),
            Media::Plus3Disk => m.disk_status().is_some_and(|d| d[0].active || d[1].active),
            Media::TrDos => m.beta_activity().is_some(),
            Media::Instant => false,
        };
        let progressed = match media {
            Media::Tape => m.tape_summary().is_some_and(|t| t.current > 0),
            _ => false,
        };
        if active || (progressed && !seen_active) {
            seen_active = true;
            last_active = emulated;
            h_media_end = screen_hash(&m);
        }
        let quiet = emulated - last_active;
        if load_end.is_none() && seen_active && quiet >= 5.0 {
            load_end = Some(frame);
            h_load_end = screen_hash(&m);
            let (w, h) = m.framebuffer_size();
            load_shot = Some(Image::from_frame(m.framebuffer(), w, h));
        }

        // Samples.
        if frame.is_multiple_of(5) {
            let h = screen_hash(&m);
            if h != last_hash {
                last_hash = h;
                last_change = frame;
                if load_end.is_some() {
                    changes_after += 1;
                    change_frames.push(frame);
                    if let Some(p) = last_press
                        && frame - p <= sec(1.5)
                        && p.saturating_sub(change_frames.iter().rev().nth(1).copied().unwrap_or(0)) >= sec(1.0)
                    {
                        responded = true;
                    }
                }
            }
            if let Some(le) = load_end
                && frame > le
            {
                samples_after += 1;
                let pc = m.cpu().pc;
                if (0x4000..0x5B00).contains(&pc) && frame - last_change > sec(3.0) {
                    pc_screen += 1;
                }
            }
        }
        let c = m.cpu();
        if c.halted && !c.iff1 {
            di_halt_run += 1;
            max_di_halt = max_di_halt.max(di_halt_run);
        } else {
            di_halt_run = 0;
        }
        if frame.is_multiple_of(25) {
            let text = ocr::screen_text(&m.save_screen());
            let signs = ocr::signs(&text);
            let mut report_now = None;
            for sg in signs {
                match sg {
                    Sign::LoadError(e) => {
                        if first_load_error.is_none() {
                            first_load_error = Some(e);
                        }
                    }
                    Sign::Copyright(c) => {
                        if load_end == Some(frame) || load_end.is_some_and(|le| frame <= le + 25) {
                            copyright_at_load_end = true;
                        }
                        if load_end.is_some_and(|le| frame > le + 25) && copyright_after.is_none() && !copyright_at_load_end {
                            copyright_after = Some(c);
                        }
                    }
                    Sign::Report(r) => report_now = Some(r),
                }
            }
            if load_end.is_some() {
                last_report = report_now;
            }
        }
        if frame.is_multiple_of(5)
            && (seen_active || load_end.is_some())
            && let Some(r) = m.ay_registers()
        {
            ay |= r[8..11].iter().any(|&v| v & 0x1F != 0);
        }
        if let Some((every, dir)) = &opts.trace_shots
            && frame.is_multiple_of(*every)
        {
            let (w, h) = m.framebuffer_size();
            let _ = Image::from_frame(m.framebuffer(), w, h).save_png(&dir.join(format!("f{frame:06}.png")));
        }

        // Generic key presses once the media has been quiet for a while.
        if let Some(le) = load_end
            && opts.press_keys
            && quiet >= 5.0
        {
            let np = *next_press.get_or_insert(le + sec(4.0));
            // Only when the picture has been still for 3 s: a title screen
            // waiting for a key (SPACE would BREAK a running BASIC program).
            if frame >= np && frame.saturating_sub(last_change) >= sec(3.0) {
                let keys = cycle_keys[key_i % cycle_keys.len()];
                key_i += 1;
                if keys.is_empty() {
                    if let Some(j) = joy {
                        m.joystick(j, zx::JOY_FIRE);
                        active_presses.push((frame + 6, Vec::new(), true));
                    }
                } else {
                    for &k in keys {
                        m.key(k, true);
                    }
                    active_presses.push((frame + 6, keys.to_vec(), false));
                }
                last_press = Some(frame);
                next_press = Some(frame + sec(3.0));
            }
        }

        // Stop?
        if let Some(le) = load_end {
            if frame >= le + extra && quiet >= 10.0 {
                break;
            }
        } else if !seen_active && frame >= sec(60.0) {
            break; // never started loading
        } else if emulated >= opts.max_load_s as f64 {
            break;
        }
        if frame >= total_cap || opts.max_frames.is_some_and(|n| frame >= n) {
            break;
        }
    }

    if std::env::var_os("COMPAT_TRACE").is_some() {
        for e in m.trace() {
            let (d, _) = m.disassemble(e.pc);
            eprintln!("T {} {} {:04X} {:<18} AF {:04X} BC {:04X} DE {:04X} HL {:04X} SP {:04X}", e.frame, e.t, e.pc, d, e.af, e.bc, e.de, e.hl, e.sp);
        }
    }
    let scr = m.save_screen();
    let (w, h) = m.framebuffer_size();
    let final_shot = Some(Image::from_frame(m.framebuffer(), w, h));
    let tape = m
        .tape_summary()
        .map(|t| format!("{}/{}{}", t.current, t.blocks, if t.playing { " playing" } else { "" }))
        .unwrap_or_default();
    let tape_playing = m.tape_summary().is_some_and(|t| t.playing);
    let pc = m.cpu().pc;
    let last10 = change_frames.iter().filter(|&&f| f + sec(10.0) >= frame).count() as u32;

    let (class, detail) = if let Some(e) = &first_load_error {
        (Class::LoadError, e.clone())
    } else if load_end.is_none() && !seen_active {
        (Class::NoLoad, "the media was never read".to_string())
    } else if load_end.is_none() || (tape_playing && media == Media::Tape && frame >= total_cap) {
        (Class::LoadStuck, format!("still loading after {emulated:.0} s, tape {tape}"))
    } else if let Some(c) = &copyright_after {
        (Class::Reset, c.clone())
    } else if max_di_halt >= sec(2.0) && di_halt_run > 0 {
        (Class::Crash, format!("DI+HALT at {pc:04X}"))
    } else if samples_after > 0 && pc_screen * 2 > samples_after {
        (Class::Crash, format!("PC in screen memory ({pc:04X}), no picture change"))
    } else if let Some(r) = &last_report {
        (Class::BasicReport, r.clone())
    } else if blank(&scr) && last10 == 0 {
        (Class::Blank, "nothing on the screen".to_string())
    } else if changes_after == 0 && screen_hash(&m) == h_media_end {
        (Class::Static, "the screen did not change after loading".to_string())
    } else if last10 > 0 || responded {
        (Class::Plausible, format!("{changes_after} changes after load, {last10} in the last 10 s"))
    } else {
        (Class::Frozen, format!("{changes_after} changes after load (picture differs from the loading screen), none in the last 10 s"))
    };
    let _ = h_load_end;
    let inspect = opts.inspect.then(|| {
        let mut t = String::new();
        if let Some(ts) = m.tape_status() {
            for (i, b) in ts.blocks.iter().enumerate() {
                t.push_str(&format!("  block {i:3} {} {}{}\n", b.kind, b.description, if i == ts.current { "   <== current" } else { "" }));
            }
        }
        let c = m.cpu();
        t.push_str(&format!(
            "  AF {:04X} BC {:04X} DE {:04X} HL {:04X} IX {:04X} IY {:04X} SP {:04X} PC {:04X} I {:02X} IM {} IFF1 {} halted {} paging {} border {}\n",
            c.af, c.bc, c.de, c.hl, c.ix, c.iy, c.sp, c.pc, c.i, c.im, c.iff1, c.halted, m.paging_description(), m.border()
        ));
        let mut a = c.pc.wrapping_sub(8);
        for _ in 0..14 {
            let (d, n) = m.disassemble(a);
            t.push_str(&format!("  {a:04X} {d}\n"));
            a = a.wrapping_add(n);
        }
        for &(start, count) in &opts.dis {
            let mut a = start;
            t.push_str("  ----\n");
            for _ in 0..count {
                let (d, n) = m.disassemble(a);
                let bytes: Vec<String> = (0..n).map(|i| format!("{:02X}", m.peek(a.wrapping_add(i)))).collect();
                t.push_str(&format!("  {a:04X} {:<12} {d}\n", bytes.join(" ")));
                a = a.wrapping_add(n);
            }
        }
        for l in ocr::screen_text(&m.save_screen()) {
            let known = l.chars().filter(|&ch| ch != '?' && ch != ' ').count();
            if known > 3 && known * 2 > l.chars().filter(|&ch| ch != ' ').count() {
                t.push_str(&format!("  | {l}\n"));
            }
        }
        t
    });
    Outcome {
        class,
        detail,
        model: m.model().id().to_string(),
        load_frames: load_end.unwrap_or(frame),
        emulated_s: emulated,
        tape,
        pc,
        changes_after_load: changes_after,
        changes_last_10s: last10,
        responded,
        notes,
        host_ms: 0,
        final_shot,
        load_shot,
        inspect,
        ay,
        start,
    }
}

/// Save the screenshots of an outcome.
pub fn save_shots(o: &Outcome, dir: &Path, stem: &str) {
    if let Some(i) = &o.final_shot {
        let _ = i.save_png(&dir.join(format!("{stem}.png")));
    }
    if let Some(i) = &o.load_shot {
        let _ = i.save_png(&dir.join(format!("{stem}.load.png")));
    }
}
