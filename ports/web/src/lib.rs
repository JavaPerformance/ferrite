//! Ferrite for the browser: a thin wasm-bindgen wrapper around `zx::Machine`.
//!
//! Everything platform-specific (pacing, WebGL, audio, input, storage, UI)
//! lives in the JavaScript side (`web/`). This crate only converts between
//! the machine's Rust API and what JavaScript can pass across the boundary:
//! numbers, strings, byte arrays, and pointers into the wasm memory for the
//! two hot paths (the framebuffer and the sound samples), which JavaScript
//! reads in place without a copy.

#![forbid(unsafe_code)]

use wasm_bindgen::prelude::*;
use zx::{JoystickKind, Key, LoadKind, Machine, Model, SnapshotFormat};

/// All Spectrum keys in matrix order: `Key as usize` is the index used by
/// [`Emu::key`] (half-row * 5 + bit).
#[rustfmt::skip]
pub const KEYS: [Key; 40] = [
    Key::Caps, Key::Z, Key::X, Key::C, Key::V,
    Key::A, Key::S, Key::D, Key::F, Key::G,
    Key::Q, Key::W, Key::E, Key::R, Key::T,
    Key::N1, Key::N2, Key::N3, Key::N4, Key::N5,
    Key::N0, Key::N9, Key::N8, Key::N7, Key::N6,
    Key::P, Key::O, Key::I, Key::U, Key::Y,
    Key::Enter, Key::L, Key::K, Key::J, Key::H,
    Key::Space, Key::Sym, Key::M, Key::N, Key::B,
];

/// Joystick interfaces by index (the order the JavaScript side uses).
pub const JOYSTICKS: [JoystickKind; 5] =
    [JoystickKind::Kempston, JoystickKind::Sinclair1, JoystickKind::Sinclair2, JoystickKind::Cursor, JoystickKind::Fuller];

fn err(e: impl std::fmt::Display) -> JsValue {
    JsValue::from_str(&e.to_string())
}

/// A JSON string literal.
fn js(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

fn kind_name(k: LoadKind) -> &'static str {
    match k {
        LoadKind::Snapshot => "snapshot",
        LoadKind::Tape => "tape",
        LoadKind::Screen => "screen",
        LoadKind::Recording => "recording",
        LoadKind::Disk => "disk",
        LoadKind::Rom => "rom",
        _ => "other",
    }
}

/// The machine models as JSON: `[{"id":"48k","name":"ZX Spectrum 48K","hz":50.08,"width":352}, ...]`.
#[wasm_bindgen]
pub fn models() -> String {
    let items: Vec<String> = Model::ALL
        .iter()
        .map(|m| {
            format!(
                "{{\"id\":{},\"name\":{},\"hz\":{},\"tstates\":{},\"cpu_hz\":{},\"width\":{}}}",
                js(m.id()),
                js(m.name()),
                m.frame_hz(),
                m.frame_tstates(),
                m.cpu_hz(),
                m.framebuffer_width()
            )
        })
        .collect();
    format!("[{}]", items.join(","))
}

#[wasm_bindgen]
pub fn version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

/// One emulated Spectrum.
#[wasm_bindgen]
pub struct Emu {
    m: Machine,
    audio: Vec<f32>,
    rgba: Vec<u8>,
}

impl Emu {
    /// The wrapped machine (native tests).
    pub fn machine(&self) -> &Machine {
        &self.m
    }
}

#[wasm_bindgen]
impl Emu {
    /// A powered-on machine; `model` is a model id ("48k", "128k", "plus2",
    /// "plus2a", "plus3", "pentagon", "tc2048", "16k"); unknown ids give a 48K.
    #[wasm_bindgen(constructor)]
    pub fn new(model: &str) -> Emu {
        let model = Model::from_id(model).unwrap_or_default();
        Emu { m: Machine::new(model), audio: Vec::with_capacity(8192), rgba: Vec::new() }
    }

    // ------------------------------------------------------------ machine

    pub fn model(&self) -> String {
        self.m.model().id().to_string()
    }

    pub fn model_name(&self) -> String {
        self.m.model().name().to_string()
    }

    /// Switch model (power cycle). Returns false for an unknown id.
    pub fn set_model(&mut self, id: &str) -> bool {
        match Model::from_id(id) {
            Some(m) => {
                self.m.set_model(m);
                true
            }
            None => false,
        }
    }

    /// Machine frames per second (50.08 on the 48K, 50.02 on the 128K).
    pub fn frame_hz(&self) -> f64 {
        self.m.model().frame_hz()
    }

    /// `hard`: power cycle; otherwise the reset button.
    pub fn reset(&mut self, hard: bool) {
        self.m.reset(hard);
    }

    pub fn nmi(&mut self) {
        self.m.nmi();
    }

    /// 1 = real speed (cycle-exact); n = n times the T-states per frame.
    pub fn set_cpu_speed(&mut self, multiplier: u32) {
        self.m.set_cpu_speed(multiplier.clamp(1, 4096));
    }

    pub fn cpu_speed(&self) -> u32 {
        self.m.cpu_speed()
    }

    /// Emulate one frame. Returns bit 0: stopped at a breakpoint, bit 1: a
    /// tape is being loaded.
    pub fn run_frame(&mut self) -> u32 {
        let s = self.m.run_frame();
        (s.breakpoint as u32) | ((s.tape_loading as u32) << 1)
    }

    /// Run `n` frames without drawing the picture except for the last one
    /// (fast-forward). Their sound is discarded. Returns the last frame's
    /// flags as `run_frame`.
    pub fn run_frames_fast(&mut self, n: u32) -> u32 {
        let mut flags = 0;
        for i in 0..n.max(1) {
            self.m.set_frame_skip(i + 1 < n);
            flags = self.run_frame();
            self.discard_audio();
        }
        self.m.set_frame_skip(false);
        flags
    }

    pub fn set_frame_skip(&mut self, skip: bool) {
        self.m.set_frame_skip(skip);
    }

    pub fn frame_count(&self) -> f64 {
        self.m.frame_count() as f64
    }

    // ------------------------------------------------------------ video

    /// Framebuffer width: 352, or 704 on the Timex TC2048.
    pub fn width(&self) -> u32 {
        self.m.framebuffer_size().0 as u32
    }

    pub fn height(&self) -> u32 {
        self.m.framebuffer_size().1 as u32
    }

    /// Address in the wasm memory of the last frame: `width * height`
    /// 32-bit pixels 0xFFRRGGBB (bytes B, G, R, A in memory).
    pub fn framebuffer_ptr(&self) -> usize {
        self.m.framebuffer().as_ptr() as usize
    }

    /// The last frame converted to RGBA bytes (for canvas 2D and PNG
    /// screenshots); returns the address of `width * height * 4` bytes.
    pub fn framebuffer_rgba(&mut self) -> usize {
        let fb = self.m.framebuffer();
        self.rgba.resize(fb.len() * 4, 0);
        for (o, &p) in self.rgba.chunks_exact_mut(4).zip(fb) {
            o.copy_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, p as u8, 0xFF]);
        }
        self.rgba.as_ptr() as usize
    }

    // ------------------------------------------------------------ sound

    /// Rate of the sound produced (Hz); the frontend nudges it slightly to
    /// keep its audio queue at the target level.
    pub fn set_sample_rate(&mut self, hz: f64) {
        self.m.set_sample_rate(hz);
    }

    /// Move the sound produced since the last call into the internal
    /// buffer (interleaved stereo f32) and return its length in floats;
    /// read it at `audio_ptr()`.
    pub fn take_audio(&mut self) -> usize {
        self.audio.clear();
        self.m.take_audio(&mut self.audio);
        self.audio.len()
    }

    pub fn audio_ptr(&self) -> usize {
        self.audio.as_ptr() as usize
    }

    pub fn discard_audio(&mut self) {
        self.audio.clear();
        self.m.take_audio(&mut self.audio);
        self.audio.clear();
    }

    // ------------------------------------------------------------ input

    /// Press or release Spectrum key `index` (0-39, matrix order: half-row
    /// * 5 + bit; 0 = CAPS SHIFT, 36 = SYMBOL SHIFT, 30 = ENTER, 35 = SPACE).
    /// Presses are counted: each down needs its up.
    pub fn key(&mut self, index: u32, down: bool) {
        if let Some(&k) = KEYS.get(index as usize) {
            self.m.key(k, down);
        }
    }

    pub fn release_all_keys(&mut self) {
        self.m.release_all_keys();
    }

    /// The matrix as port 0xFE sees it: 8 half-rows, bit set = pressed.
    pub fn key_matrix(&self) -> Vec<u8> {
        self.m.key_matrix().to_vec()
    }

    /// Joystick `kind` (0 Kempston, 1 Sinclair 1, 2 Sinclair 2, 3 Cursor,
    /// 4 Fuller) with direction/fire bits (1 right, 2 left, 4 down, 8 up,
    /// 16 fire).
    pub fn joystick(&mut self, kind: u32, bits: u8) {
        if let Some(&k) = JOYSTICKS.get(kind as usize) {
            self.m.joystick(k, bits & 0x1F);
        }
    }

    /// Kempston mouse movement (pixels) and buttons (1 left, 2 right, 4 middle).
    pub fn mouse(&mut self, dx: i32, dy: i32, buttons: u8) {
        self.m.mouse(dx, dy, buttons);
    }

    // ------------------------------------------------------------ files

    /// Open a file of any supported kind (snapshot, tape, disk, screen,
    /// RZX, ROM, or a .zip holding one). Returns JSON
    /// `{"kind":"tape","model":"48k","model_changed":false,"message":"..."}`.
    pub fn load_file(&mut self, name: &str, data: &[u8]) -> Result<String, JsValue> {
        let info = self.m.load_file(name, data).map_err(err)?;
        Ok(format!(
            "{{\"kind\":{},\"model\":{},\"model_changed\":{},\"message\":{}}}",
            js(kind_name(info.kind)),
            js(self.m.model().id()),
            info.model_changed.is_some(),
            info.message.as_deref().map_or("null".to_string(), js)
        ))
    }

    /// The complete machine state (for save slots; exact round trip).
    pub fn save_state(&self) -> Vec<u8> {
        self.m.save_state()
    }

    pub fn load_state(&mut self, state: &[u8]) -> Result<(), JsValue> {
        self.m.load_state(state).map_err(err)
    }

    /// A snapshot file: `format` is "szx", "z80" or "sna".
    pub fn save_snapshot(&self, format: &str) -> Result<Vec<u8>, JsValue> {
        let f = match format {
            "szx" => SnapshotFormat::Szx,
            "z80" => SnapshotFormat::Z80,
            "sna" => SnapshotFormat::Sna,
            _ => return Err(err(format!("unknown snapshot format {format}"))),
        };
        self.m.save_snapshot(f).map_err(err)
    }

    /// The displayed screen as a 6912-byte .scr.
    pub fn save_screen(&self) -> Vec<u8> {
        self.m.save_screen()
    }

    pub fn has_custom_rom(&self) -> bool {
        self.m.has_custom_rom()
    }

    pub fn remove_custom_rom(&mut self) {
        self.m.remove_custom_rom();
    }

    // ------------------------------------------------------------ tape

    /// `[blocks, current, playing]`, or an empty array without a tape.
    pub fn tape_summary(&self) -> Vec<u32> {
        match self.m.tape_summary() {
            Some(t) => vec![t.blocks as u32, t.current as u32, t.playing as u32],
            None => Vec::new(),
        }
    }

    /// The tape's blocks as JSON (`null` without a tape):
    /// `{"current":0,"playing":false,"blocks":[{"kind":"Standard","desc":"Program: \"x\"","data":true}]}`.
    pub fn tape_json(&self) -> String {
        let Some(t) = self.m.tape_status() else { return "null".into() };
        let blocks: Vec<String> = t
            .blocks
            .iter()
            .map(|b| format!("{{\"kind\":{},\"desc\":{},\"data\":{}}}", js(&b.kind), js(&b.description), b.has_data))
            .collect();
        format!("{{\"current\":{},\"playing\":{},\"blocks\":[{}]}}", t.current, t.playing, blocks.join(","))
    }

    pub fn tape_play(&mut self) {
        self.m.tape_play();
    }

    pub fn tape_stop(&mut self) {
        self.m.tape_stop();
    }

    pub fn tape_rewind(&mut self) {
        self.m.tape_rewind();
    }

    pub fn tape_seek(&mut self, block: u32) {
        self.m.tape_seek(block as usize);
    }

    pub fn tape_eject(&mut self) {
        self.m.tape_eject();
    }

    /// Blocks written by SAVE since the last call, as a .tap file.
    pub fn take_saved_tape(&mut self) -> Option<Vec<u8>> {
        self.m.take_saved_tape()
    }

    // ------------------------------------------------------------ disks

    /// +3 drives as JSON (`null` on other models):
    /// `[{"name":"x.dsk","inserted":true,"modified":false,"active":false}, ...]`.
    pub fn disk_json(&self) -> String {
        let Some(d) = self.m.disk_status() else { return "null".into() };
        let items: Vec<String> = d
            .iter()
            .map(|s| {
                format!(
                    "{{\"name\":{},\"inserted\":{},\"modified\":{},\"protected\":{},\"active\":{}}}",
                    s.name.as_deref().map_or("null".to_string(), js),
                    s.inserted,
                    s.modified,
                    s.write_protected,
                    s.active
                )
            })
            .collect();
        format!("[{}]", items.join(","))
    }

    /// The disk in a +3 drive as an extended .dsk (to save changes).
    pub fn disk_image(&self, drive: u32) -> Option<Vec<u8>> {
        self.m.disk_image(drive as usize)
    }

    pub fn disk_saved(&mut self, drive: u32) {
        self.m.disk_saved(drive as usize);
    }

    /// Eject; returns the image if it was modified.
    pub fn disk_eject(&mut self, drive: u32) -> Option<Vec<u8>> {
        self.m.disk_eject(drive as usize)
    }

    pub fn disk_insert(&mut self, drive: u32, name: &str, data: &[u8]) -> Result<(), JsValue> {
        self.m.disk_insert(drive as usize, name, data).map_err(err)
    }

    /// The +3 drive light (any drive active), or the Beta 128's.
    pub fn disk_active(&self) -> bool {
        self.m.disk_status().is_some_and(|d| d.iter().any(|s| s.active)) || self.m.beta_activity().is_some()
    }

    // ------------------------------------------------------------ Beta 128

    /// Plug in a Beta 128 with a TR-DOS ROM supplied by the user (16 KB).
    /// Power-cycles. Opening a .trd/.scl then boots it.
    pub fn attach_beta128(&mut self, rom: &[u8]) -> Result<(), JsValue> {
        self.m.attach_beta128(rom.to_vec(), false).map_err(err)
    }

    pub fn detach_beta128(&mut self) {
        self.m.detach_beta128();
    }

    pub fn has_beta128(&self) -> bool {
        self.m.has_beta128()
    }

    /// The disk in TR-DOS drive 0-3 as .trd, if it changed.
    pub fn beta_modified_disk(&self, drive: u32) -> Option<Vec<u8>> {
        self.m.beta_disk(drive as usize).filter(|(_, changed)| *changed).map(|(d, _)| d)
    }

    // ------------------------------------------------------------ RZX

    /// `[playing, recording, frame, frames, desyncs]`, or empty.
    pub fn rzx_status(&self) -> Vec<u32> {
        match self.m.rzx_status() {
            Some(s) => vec![s.playing as u32, s.recording as u32, s.frame as u32, s.frames as u32, s.desyncs as u32],
            None => Vec::new(),
        }
    }

    pub fn rzx_start_recording(&mut self) -> Result<(), JsValue> {
        self.m.rzx_start_recording().map_err(err)
    }

    pub fn rzx_stop_recording(&mut self) -> Option<Vec<u8>> {
        self.m.rzx_stop_recording()
    }

    pub fn rzx_stop(&mut self) {
        self.m.rzx_stop();
    }

    // ------------------------------------------------------------ options

    /// Set a machine option by name; booleans are 0/1. Returns false for an
    /// unknown name. Names: issue2, tape_fast_load, tape_auto_play,
    /// tape_accelerate, tape_sound, ay_chip (0 AY-3-8912, 1 YM2149),
    /// ay_stereo (0 mono, 1 ABC, 2 ACB), beeper_volume, ay_volume (0-1),
    /// kempston_mouse, ulaplus, late_timings, turbosound, ay_on_48k,
    /// specdrum, covox.
    pub fn set_option(&mut self, name: &str, value: f64) -> bool {
        let mut o = self.m.options().clone();
        let on = value != 0.0;
        match name {
            "issue2" => o.issue2 = on,
            "tape_fast_load" => o.tape_fast_load = on,
            "tape_auto_play" => o.tape_auto_play = on,
            "tape_accelerate" => o.tape_accelerate = on,
            "tape_sound" => o.tape_sound = on,
            "ay_chip" => o.ay_chip = if on { zx::AyChip::Ym2149 } else { zx::AyChip::Ay8912 },
            "ay_stereo" => {
                o.ay_stereo = match value as i32 {
                    0 => zx::StereoMode::Mono,
                    2 => zx::StereoMode::Acb,
                    _ => zx::StereoMode::Abc,
                }
            }
            "beeper_volume" => o.beeper_volume = value.clamp(0.0, 1.0) as f32,
            "ay_volume" => o.ay_volume = value.clamp(0.0, 1.0) as f32,
            "kempston_mouse" => o.kempston_mouse = on,
            "ulaplus" => o.ulaplus = on,
            "late_timings" => o.late_timings = on,
            "turbosound" => o.turbosound = on,
            "ay_on_48k" => o.ay_on_48k = on,
            "specdrum" => o.specdrum = on,
            "covox" => o.covox = on,
            _ => return false,
        }
        if &o != self.m.options() {
            self.m.set_options(o);
        }
        true
    }

    /// Read an option set with `set_option` (NaN for an unknown name).
    pub fn get_option(&self, name: &str) -> f64 {
        let o = self.m.options();
        let b = |v: bool| v as u32 as f64;
        match name {
            "issue2" => b(o.issue2),
            "tape_fast_load" => b(o.tape_fast_load),
            "tape_auto_play" => b(o.tape_auto_play),
            "tape_accelerate" => b(o.tape_accelerate),
            "tape_sound" => b(o.tape_sound),
            "ay_chip" => b(o.ay_chip == zx::AyChip::Ym2149),
            "ay_stereo" => match o.ay_stereo {
                zx::StereoMode::Mono => 0.0,
                zx::StereoMode::Abc => 1.0,
                zx::StereoMode::Acb => 2.0,
            },
            "beeper_volume" => o.beeper_volume as f64,
            "ay_volume" => o.ay_volume as f64,
            "kempston_mouse" => b(o.kempston_mouse),
            "ulaplus" => b(o.ulaplus),
            "late_timings" => b(o.late_timings),
            "turbosound" => b(o.turbosound),
            "ay_on_48k" => b(o.ay_on_48k),
            "specdrum" => b(o.specdrum),
            "covox" => b(o.covox),
            _ => f64::NAN,
        }
    }

    // ------------------------------------------------------------ memory

    pub fn peek(&self, addr: u16) -> u8 {
        self.m.peek(addr)
    }

    pub fn poke(&mut self, addr: u16, value: u8) {
        self.m.poke(addr, value);
    }

    pub fn pc(&self) -> u16 {
        self.m.cpu().pc
    }

    /// Stop `run_frame` when the CPU reaches one of these addresses (its
    /// bit 0 then says so). The release page's test waits for the game's
    /// entry point this way; an empty list clears them.
    pub fn set_breakpoints(&mut self, pcs: &[u16]) {
        self.m.set_breakpoints(pcs);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_order_matches_matrix() {
        for (i, k) in KEYS.iter().enumerate() {
            assert_eq!(*k as usize, i);
        }
    }

    #[test]
    fn json_escapes() {
        assert_eq!(js("a\"b\\c\n"), "\"a\\\"b\\\\c\\n\"");
        assert!(models().starts_with("[{\"id\":\"16k\""));
    }

    #[test]
    fn rgba_conversion() {
        let mut e = Emu::new("48k");
        for _ in 0..5 {
            e.run_frame();
        }
        e.framebuffer_rgba();
        let p = e.m.framebuffer()[0];
        assert_eq!(&e.rgba[..4], &[(p >> 16) as u8, (p >> 8) as u8, p as u8, 0xFF]);
    }

    #[test]
    fn options_round_trip() {
        let mut e = Emu::new("128k");
        assert!(e.set_option("ay_stereo", 2.0));
        assert_eq!(e.get_option("ay_stereo"), 2.0);
        assert!(e.set_option("tape_fast_load", 0.0));
        assert_eq!(e.get_option("tape_fast_load"), 0.0);
        assert!(!e.set_option("nope", 1.0));
        assert!(e.get_option("nope").is_nan());
    }
}
