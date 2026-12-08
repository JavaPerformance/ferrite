//! Motion v1 (CRT.md 11.8, unit D9): black frame insertion (BFI) and the
//! rolling scan at integer ratios of the display's refresh to the
//! emulated frame rate (100, 150, 200 Hz on display sync).
//!
//! Display sync already runs one emulated frame every `k` vertical blanks
//! (`app.rs`), so the refresh inside a frame is `i = vblank mod k` and no
//! timestamps are needed (11.8.1). Per refresh the present shaders
//! (`common.glsl`, `motion_out`) then scale the picture:
//!
//! * **BFI** (11.8.2): one lit refresh and `k - 1` black ones. On even
//!   ratios the lit refresh moves by one every minute (anti-retention: an
//!   LCD's polarity inversion would otherwise always meet the lit refresh
//!   with the same polarity).
//! * **Rolling scan** (11.8.3): each pixel, in linear light `L`, emits the
//!   energy `g x L x k` refreshes' worth per frame, at full intensity
//!   (SDR headroom `H = 1`), starting when the beam reaches its row; the
//!   rows the beam has not reached yet show the rest of the previous
//!   frame's emission (here: the same picture, as the present pass has no
//!   previous tube image; exact for still pictures). [`rolling`] is the CPU
//!   reference the shader follows.
//!
//! The rules that switch it off by itself ([`decide`]) and the missed
//! vertical blank counter ([`VblankCounter`]) are here too, with a shared
//! status for Statistics. Everything is off by default; Ferrite never
//! changes the display's mode.

use std::sync::Mutex;

use serde::{Deserialize, Serialize};

/// `[video.motion] mode`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MotionMode {
    /// Every refresh shows the picture (as before).
    #[default]
    Off,
    /// Black frame insertion: one lit refresh per emulated frame.
    Bfi,
    /// The rolling scan: a simulated beam sweeps the picture.
    Rolling,
}

impl MotionMode {
    pub const ALL: [MotionMode; 3] = [MotionMode::Off, MotionMode::Bfi, MotionMode::Rolling];

    pub fn label(self) -> &'static str {
        match self {
            MotionMode::Off => "Off",
            MotionMode::Bfi => "Black frame insertion",
            MotionMode::Rolling => "Rolling scan (beam simulator)",
        }
    }

    pub fn help(self) -> &'static str {
        match self {
            MotionMode::Off => "Every refresh shows the picture.",
            MotionMode::Bfi => {
                "On a 100, 150 or 200 Hz display: one refresh shows the frame, the others are black, \
                 as a CRT's picture was dark most of the time. Moving things look sharper; the picture \
                 is darker and flickers at 50 Hz."
            }
            MotionMode::Rolling => {
                "On a 100, 150 or 200 Hz display: a simulated beam lights the picture from top to \
                 bottom over each frame, as a tube did. Sharper motion than black frame insertion at \
                 the same brightness; flickers at 50 Hz."
            }
        }
    }

    /// The shader's code (`pc.motion.x`).
    pub fn index(self) -> f32 {
        match self {
            MotionMode::Off => 0.0,
            MotionMode::Bfi => 1.0,
            MotionMode::Rolling => 2.0,
        }
    }
}

/// The first-use warning (11.8, "Safety"): shown before a motion mode
/// takes effect.
pub const WARNING: &str = "Black frame insertion and the rolling scan flicker at 50 Hz, as a CRT did. If you or anyone \
     watching is sensitive to flashing light (photosensitive epilepsy), do not turn them on. On some LCD screens black \
     frame insertion at 100 or 200 Hz can leave a faint temporary image (retention); Ferrite moves the lit refresh \
     every minute against it. Both need a 100, 150 or 200 Hz display with vsync on (FIFO) and the window visible, \
     and switch themselves off otherwise.";

/// The mode in effect: the chosen one once its warning was accepted.
pub fn effective(mode: MotionMode, warned: bool) -> MotionMode {
    if warned { mode } else { MotionMode::Off }
}

/// The default and the range of the rolling scan's gain (11.12).
pub const GAIN_DEFAULT: f32 = 0.7;
pub const GAIN_RANGE: std::ops::RangeInclusive<f32> = 0.5..=0.8;

/// BFI on even ratios: the lit refresh moves on after this long.
pub const RETENTION_SWAP_S: f64 = 60.0;

/// Why motion is off although it is chosen (Statistics says it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Off {
    Chosen,
    /// No display sync: the refresh is not 50 Hz or a multiple, vsync is
    /// not FIFO, or the window is hidden.
    NoSync,
    /// A 50 Hz display: no spare refreshes.
    Slow,
    /// Variable refresh rate (11.8.4).
    Vrr,
    Paused,
}

impl Off {
    pub fn why(self) -> &'static str {
        match self {
            Off::Chosen => "off",
            Off::NoSync => "off: needs display sync (a 100, 150 or 200 Hz display, vsync FIFO, the window visible)",
            Off::Slow => "off: needs a display of 100 Hz or more (this one has no spare refreshes)",
            Off::Vrr => "off: the display uses a variable refresh rate",
            Off::Paused => "off while paused",
        }
    }
}

/// The automatic disable rules (11.8): the refreshes per emulated frame
/// when motion may run.
pub fn decide(mode: MotionMode, sync_k: Option<u32>, vrr: bool, paused: bool) -> Result<u32, Off> {
    if mode == MotionMode::Off {
        return Err(Off::Chosen);
    }
    if vrr {
        return Err(Off::Vrr);
    }
    let k = sync_k.ok_or(Off::NoSync)?;
    if k < 2 {
        return Err(Off::Slow);
    }
    if paused {
        return Err(Off::Paused);
    }
    Ok(k)
}

/// The refresh inside the emulated frame for the `vblank`-th vertical
/// blank of display sync (the frame changes at multiples of `k`).
pub fn subframe(vblank: u64, k: u32) -> u32 {
    (vblank % k as u64) as u32
}

/// BFI's lit refresh after `seconds` of motion: 0, or on even ratios 0 and
/// 1 in turn every [`RETENTION_SWAP_S`].
pub fn lit_subframe(k: u32, seconds: f64) -> u32 {
    if k.is_multiple_of(2) && (seconds / RETENTION_SWAP_S).floor() as u64 % 2 == 1 { 1 } else { 0 }
}

/// The present shaders' `pc.motion`: x mode, y the refresh counted from
/// the lit one (BFI) or from the frame's start (rolling scan), z `k`, w the
/// rolling scan's gain. All zero: off (the shaders do nothing).
pub fn push(mode: MotionMode, i: u32, k: u32, lit: u32, gain: f32) -> [f32; 4] {
    match mode {
        MotionMode::Off => [0.0; 4],
        MotionMode::Bfi => [mode.index(), ((i + k - lit % k) % k) as f32, k as f32, 1.0],
        MotionMode::Rolling => [mode.index(), i as f32, k as f32, gain.clamp(*GAIN_RANGE.start(), *GAIN_RANGE.end())],
    }
}

/// The rolling scan's output in refresh `i` (0..k) for a row at height `y`
/// (0 top, 1 bottom) whose linear light is `l` (0..1): the overlap of its
/// emission, `g x l x k` refreshes from `y x k` (and the previous frame's,
/// `k` earlier), with `[i, i + 1)`. Summed over the frame's `k` refreshes
/// it is `g x l x k`: the frame's light times the gain.
#[cfg_attr(not(test), allow(dead_code))]
pub fn rolling(l: f32, y: f32, i: u32, k: u32, g: f32) -> f32 {
    let kf = k as f32;
    let d = (g * l.clamp(0.0, 1.0) * kf).clamp(0.0, kf);
    let t0 = y.clamp(0.0, 1.0) * kf;
    let (a, b) = (i as f32, i as f32 + 1.0);
    let overlap = |s: f32, e: f32| (e.min(b) - s.max(a)).max(0.0);
    overlap(t0, t0 + d) + overlap(t0 - kf, t0 - kf + d)
}

/// BFI's output in refresh `i` for linear light `l`.
#[cfg_attr(not(test), allow(dead_code))]
pub fn bfi(l: f32, i: u32, k: u32, lit: u32) -> f32 {
    if (i + k - lit % k) % k == 0 { l } else { 0.0 }
}

/// Counts the vertical blanks display sync missed: a present that comes
/// more than 1.5 refresh periods after the one before missed the blanks
/// in between (FIFO shows every present at a blank), unless the next one
/// comes early (under 0.75 periods): then the pair was only jitter in when
/// the present returned. Clock in seconds.
#[derive(Clone, Debug, Default)]
pub struct VblankCounter {
    last: Option<f64>,
    pending: u64,
    pub presents: u64,
    pub missed: u64,
}

impl VblankCounter {
    /// A present at `now` on a display of `hz`.
    pub fn present(&mut self, now: f64, hz: f32) {
        if let Some(t) = self.last
            && hz > 0.0
        {
            let periods = (now - t) * hz as f64;
            if periods >= 0.75 {
                self.missed += self.pending;
            }
            self.pending = if periods > 1.5 { (periods.round() as u64).saturating_sub(1) } else { 0 };
        }
        self.last = Some(now);
        self.presents += 1;
    }

    /// The count starts again (motion turned on, a pause, another display).
    pub fn restart(&mut self) {
        self.last = None;
        self.pending = 0;
    }
}

static STATUS: Mutex<Option<String>> = Mutex::new(None);

/// The motion line for Statistics (None: motion not chosen).
pub fn status() -> Option<String> {
    STATUS.lock().ok().and_then(|s| s.clone())
}

pub fn set_status(s: Option<String>) {
    if let Ok(mut g) = STATUS.lock() {
        *g = s;
    }
}

/// The Statistics line for a decision.
pub fn status_line(mode: MotionMode, d: Result<u32, Off>, refresh_hz: Option<f32>, c: &VblankCounter) -> Option<String> {
    match d {
        Err(Off::Chosen) => None,
        Err(o) => Some(format!("{}: {}", mode.label(), o.why())),
        Ok(k) => Some(format!(
            "{} at {} ({k} refreshes a frame), {} missed vertical blank{}",
            mode.label(),
            refresh_hz.map_or("?".into(), |h| format!("{h:.0} Hz")),
            c.missed,
            if c.missed == 1 { "" } else { "s" }
        )),
    }
}

/// The app's per-present motion state.
#[derive(Clone, Debug, Default)]
pub struct Motion {
    pub counter: VblankCounter,
    /// When motion last came on (seconds), for the anti-retention swap.
    started: Option<f64>,
    last: Option<Result<u32, Off>>,
    /// Statistics' line ([`status_line`]); the app publishes it.
    pub line: Option<String>,
}

impl Motion {
    /// The shader's parameters for this present (the `vblank`-th of display
    /// sync, at `now` seconds), and Statistics' line.
    #[allow(clippy::too_many_arguments)]
    pub fn frame(
        &mut self,
        mode: MotionMode,
        gain: f32,
        sync_k: Option<u32>,
        refresh_hz: Option<f32>,
        vrr: bool,
        paused: bool,
        vblank: u64,
        now: f64,
    ) -> [f32; 4] {
        let d = decide(mode, sync_k, vrr, paused);
        if self.last.map(|l| l.is_ok()) != Some(d.is_ok()) {
            self.counter.restart();
            self.started = d.is_ok().then_some(now);
        }
        self.last = Some(d);
        let out = match d {
            Ok(k) => {
                self.counter.present(now, refresh_hz.unwrap_or(0.0));
                let lit = lit_subframe(k, now - self.started.unwrap_or(now));
                push(mode, subframe(vblank, k), k, lit, gain)
            }
            Err(_) => [0.0; 4],
        };
        self.line = status_line(mode, d, refresh_hz, &self.counter);
        out
    }

    /// D9's per-vblank present path: while motion is on, a present that is
    /// not the first of its frame (`next_vblank`, the blank it will be)
    /// reuses the previous UI meshes, so the UI is built at the emulated
    /// 50 Hz rather than at every refresh. Not when the UI may have changed
    /// (`dirty`: an event came in, egui animates, a capture is pending), nor
    /// with nothing cached, nor with motion off (the old path, unchanged).
    pub fn reuse_ui(&self, next_vblank: u64, dirty: bool, cached: bool) -> bool {
        match self.last {
            Some(Ok(k)) if k > 1 && cached && !dirty => subframe(next_vblank, k) != 0,
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The GPU follows the CPU reference: a flat grey field rendered off
    /// screen (Sharp), BFI at 100 Hz (the lit refresh exactly the picture
    /// without motion, the other black) and the rolling scan at 200 Hz
    /// (each row of each refresh within 2/255 of `rolling`, the rows'
    /// light summed over the frame = gain x L). Skipped without Vulkan.
    #[test]
    fn gpu_follows_the_reference() {
        use super::super::{FrameInput, FrameMeta, Outcome, Renderer, display_settings};
        let Ok(mut r) = Renderer::new_offscreen((704, 600), "", true) else {
            eprintln!("motion gpu test: skipped, no Vulkan");
            return;
        };
        let mut cfg = super::super::golden::legacy_cfg();
        cfg.video.filter = crate::config::Filter::Sharp;
        let ds = display_settings(&cfg, cfg.machine.model());
        let grey = 0xFF80_8080u32;
        let px = vec![grey; zx::SCREEN_WIDTH * zx::SCREEN_HEIGHT];
        let mut shot_of = |px: &[u32], motion: [f32; 4], f: u64| {
            let out = r
                .render(FrameInput {
                    framebuffer: &mut |sink: &mut dyn FnMut(&[u32], u32, u32)| sink(px, zx::SCREEN_WIDTH as u32, zx::SCREEN_HEIGHT as u32),
                    display: &ds,
                    area: None,
                    egui: None,
                    readback: true,
                    meta: FrameMeta { seq: Some(f), discontinuity: f == 0, time: Some(f as f64 * 0.02), motion },
                })
                .expect("render");
            match out {
                Outcome::Presented(Some(rb)) => rb,
                _ => panic!("no readback"),
            }
        };
        let mut shot = |motion: [f32; 4], f: u64| shot_of(&px, motion, f);
        let off = shot([0.0; 4], 0);
        let lit = shot(push(MotionMode::Bfi, 0, 2, 0, 0.7), 0);
        let dark = shot(push(MotionMode::Bfi, 1, 2, 0, 0.7), 0);
        assert!(off.rgba == lit.rgba, "the lit refresh is the picture itself");
        let x = off.width / 2;
        let at = |rb: &super::super::Readback, y: u32| rb.rgba[((y * rb.width + x) * 4) as usize];
        let rows: Vec<u32> = (0..off.height).filter(|&y| at(&off, y) > 0).collect();
        let (top, bottom) = (rows[0], *rows.last().unwrap());
        assert!(bottom - top > 400, "picture rows {top}..{bottom}");
        assert!((top..=bottom).all(|y| at(&dark, y) == 0), "BFI's dark refresh");
        let lin = |v: u8| {
            let c = v as f32 / 255.0;
            if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
        };
        let enc = |l: f32| {
            let c = if l <= 0.0031308 { l * 12.92 } else { 1.055 * l.powf(1.0 / 2.4) - 0.055 };
            (c * 255.0).round()
        };
        let l = lin(at(&off, (top + bottom) / 2));
        let (k, g) = (4u32, 0.7f32);
        let refreshes: Vec<_> = (0..k).map(|i| shot(push(MotionMode::Rolling, i, k, 0, g), 0)).collect();
        let h = (bottom + 1 - top) as f32;
        let mut worst = 0.0f32;
        for y in top..=bottom {
            let yn = (y as f32 + 0.5 - top as f32) / h;
            let mut sum = 0.0;
            for (i, rb) in refreshes.iter().enumerate() {
                let want = enc(rolling(l, yn, i as u32, k, g));
                let got = at(rb, y) as f32;
                worst = worst.max((want - got).abs());
                sum += lin(at(rb, y));
            }
            // 8-bit output: a little rounding per refresh.
            assert!((sum - g * l * k as f32).abs() < 0.03, "row {y}: {sum} vs {}", g * l * k as f32);
        }
        assert!(worst <= 2.0, "worst {worst}/255 from the CPU reference");
        drop(shot);
        // The pictures for docs/studio/ux/u41 (run-u41.sh): the refreshes
        // of one frame side by side, at half size.
        if let Some(dir) = std::env::var_os("FERRITE_U41_SHOTS") {
            let bars = crate::screenshot::test_pattern();
            let strip = |name: &str, shots: Vec<super::super::Readback>| {
                let (w, h) = (shots[0].width / 2, shots[0].height / 2);
                let gap = 8;
                let sw = w * shots.len() as u32 + gap * (shots.len() as u32 - 1);
                let mut out = vec![0x30u8; (sw * h * 4) as usize];
                for (n, rb) in shots.iter().enumerate() {
                    for y in 0..h {
                        for x in 0..w {
                            let s = (((2 * y) * rb.width + 2 * x) * 4) as usize;
                            let d = ((y * sw + n as u32 * (w + gap) + x) * 4) as usize;
                            out[d..d + 4].copy_from_slice(&rb.rgba[s..s + 4]);
                            out[d + 3] = 255;
                        }
                    }
                }
                let path = std::path::Path::new(&dir).join(name);
                crate::screenshot::write_png(&path, sw, h, &out).unwrap();
                eprintln!("wrote {}", path.display());
            };
            strip("u41-bfi-100hz.png", (0..2).map(|i| shot_of(&bars, push(MotionMode::Bfi, i, 2, 0, g), 1)).collect());
            strip("u41-rolling-200hz.png", (0..k).map(|i| shot_of(&bars, push(MotionMode::Rolling, i, k, 0, g), 1)).collect());
        }
    }

    /// The CRT.md D9 criterion: per row, the light summed over a frame's
    /// refreshes is `gain x L` refreshes' worth, at every ratio, height and
    /// level; no refresh exceeds full intensity.
    /// The effects' GPU cost (the present pass's timer), measured only
    /// when `FERRITE_U41_COST` is set: the CRT filter on the bars at 1080p
    /// and 4K, 240 presents each, off, BFI (a dark refresh) and the
    /// rolling scan at 200 Hz. Prints `motion cost:` lines.
    #[test]
    fn gpu_cost() {
        use super::super::{FrameInput, FrameMeta, Renderer, display_settings};
        if std::env::var_os("FERRITE_U41_COST").is_none() {
            return;
        }
        let mut cfg = super::super::golden::legacy_cfg();
        cfg.video.filter = crate::config::Filter::Crt;
        let ds = display_settings(&cfg, cfg.machine.model());
        let px = crate::screenshot::test_pattern();
        for size in [(1920u32, 1080u32), (3840, 2160)] {
            let mut line = format!("motion cost: {}x{}", size.0, size.1);
            for (name, mode, i) in [("off", MotionMode::Off, 0), ("bfi", MotionMode::Bfi, 1), ("rolling", MotionMode::Rolling, 1)] {
                let Ok(mut r) = Renderer::new_offscreen(size, "", false) else {
                    eprintln!("motion cost: skipped, no Vulkan");
                    return;
                };
                for f in 0..240u64 {
                    r.render(FrameInput {
                        framebuffer: &mut |sink: &mut dyn FnMut(&[u32], u32, u32)| sink(&px, zx::SCREEN_WIDTH as u32, zx::SCREEN_HEIGHT as u32),
                        display: &ds,
                        area: None,
                        egui: None,
                        readback: false,
                        meta: FrameMeta { seq: Some(f / 4), discontinuity: f == 0, time: Some(f as f64 * 0.005), motion: push(mode, i, 4, 0, 0.7) },
                    })
                    .expect("render");
                }
                let t = r.gpu_totals().avg().expect("gpu timer");
                line += &format!(" {name} {:.3} ms", t.signal_ms + t.tube_ms);
            }
            eprintln!("{line}");
        }
    }

    /// The UI meshes are reused on the refreshes between frames only, with
    /// motion on, nothing new from the window, and meshes to reuse.
    #[test]
    fn ui_reuse_between_frames() {
        let mut m = Motion::default();
        assert!(!m.reuse_ui(1, false, true), "before any present: build the UI");
        // Off (no display sync): the old path, every present builds it.
        m.frame(MotionMode::Bfi, 0.7, None, Some(60.0), false, false, 0, 0.0);
        assert!((1..9).all(|v| !m.reuse_ui(v, false, true)));
        // BFI at 200 Hz: blanks 4n build the UI (a new frame), the others reuse.
        m.frame(MotionMode::Bfi, 0.7, Some(4), Some(200.0), false, false, 4, 1.0);
        let built: Vec<u64> = (1..13).filter(|&v| !m.reuse_ui(v, false, true)).collect();
        assert_eq!(built, [4, 8, 12]);
        assert!(!m.reuse_ui(5, true, true), "an event came in");
        assert!(!m.reuse_ui(5, false, false), "nothing cached");
        // Paused: motion is off, the UI is built every present.
        m.frame(MotionMode::Bfi, 0.7, Some(4), Some(200.0), false, true, 4, 2.0);
        assert!(!m.reuse_ui(5, false, true));
        // Motion chosen but off by mode: likewise.
        m.frame(MotionMode::Off, 0.7, Some(4), Some(200.0), false, false, 4, 3.0);
        assert!(!m.reuse_ui(5, false, true));
    }

    #[test]
    fn rolling_scan_energy_per_row() {
        for k in [2u32, 3, 4] {
            for g in [0.5f32, 0.7, 0.8] {
                for yi in 0..=50 {
                    let y = yi as f32 / 50.0;
                    for li in 0..=20 {
                        let l = li as f32 / 20.0;
                        let parts: Vec<f32> = (0..k).map(|i| rolling(l, y, i, k, g)).collect();
                        let sum: f32 = parts.iter().sum();
                        assert!((sum - g * l * k as f32).abs() < 1e-5, "k {k} g {g} y {y} l {l}: {parts:?}");
                        assert!(parts.iter().all(|&p| (0.0..=1.0 + 1e-6).contains(&p)));
                    }
                }
            }
        }
        // The beam: at the top the first refresh is lit, at the bottom the
        // last; dim pixels flash briefly, bright ones last longer.
        assert!(rolling(1.0, 0.0, 0, 4, 0.5) > 0.99 && rolling(1.0, 0.0, 3, 4, 0.5) == 0.0);
        assert!(rolling(1.0, 0.99, 3, 4, 0.5) > 0.0 && rolling(1.0, 0.99, 2, 4, 0.5) == 0.0);
        assert!(rolling(1.0, 0.99, 1, 4, 0.5) > 0.9, "the previous frame's emission goes on at the bottom");
        let lit = |l: f32| (0..4).filter(|&i| rolling(l, 0.1, i, 4, 0.8) > 0.0).count();
        assert!(lit(0.1) < lit(1.0), "{} {}", lit(0.1), lit(1.0));
    }

    /// BFI: one lit refresh per frame, the frame's light divided by `k`;
    /// on even ratios the lit refresh changes every minute, on odd ones
    /// never.
    #[test]
    fn bfi_cadence_and_anti_retention() {
        for k in [2u32, 3, 4] {
            for lit in 0..2 {
                let shown: Vec<f32> = (0..k).map(|i| bfi(0.8, i, k, lit)).collect();
                assert_eq!(shown.iter().filter(|&&v| v > 0.0).count(), 1, "{shown:?}");
                assert_eq!(shown[lit as usize], 0.8);
            }
        }
        assert_eq!(lit_subframe(2, 0.0), 0);
        assert_eq!(lit_subframe(2, 59.9), 0);
        assert_eq!(lit_subframe(2, 60.0), 1);
        assert_eq!(lit_subframe(2, 125.0), 0);
        assert_eq!(lit_subframe(4, 61.0), 1);
        assert_eq!((0..600).map(|s| lit_subframe(3, s as f64)).max(), Some(0), "150 Hz needs no swap");
        // The shader's y counts from the lit refresh.
        assert_eq!(push(MotionMode::Bfi, 1, 2, 1, 0.7), [1.0, 0.0, 2.0, 1.0]);
        assert_eq!(push(MotionMode::Bfi, 0, 2, 1, 0.7), [1.0, 1.0, 2.0, 1.0]);
        assert_eq!(push(MotionMode::Rolling, 2, 4, 1, 0.9), [2.0, 2.0, 4.0, 0.8], "gain clamped to 0.5-0.8");
        assert_eq!(push(MotionMode::Off, 1, 2, 0, 0.7), [0.0; 4]);
        // Nothing until the flicker warning is accepted.
        assert_eq!(effective(MotionMode::Bfi, false), MotionMode::Off);
        assert_eq!(effective(MotionMode::Rolling, true), MotionMode::Rolling);
    }

    /// Frame mapping on display sync: one emulated frame every `k` blanks,
    /// the refresh index 0 at the blank the new frame arrives.
    #[test]
    fn frame_mapping() {
        let k = 4;
        let seq: Vec<u32> = (0..9).map(|v| subframe(v, k)).collect();
        assert_eq!(seq, [0, 1, 2, 3, 0, 1, 2, 3, 0]);
        assert_eq!(subframe(300, 3), 0);
        assert_eq!(subframe(301, 3), 1);
    }

    /// The rules: off when not chosen, on VRR, without display sync, at 50
    /// Hz and while paused; on at 100/150/200 Hz.
    #[test]
    fn disable_rules() {
        use MotionMode::*;
        assert_eq!(decide(Off, Some(2), false, false), Err(super::Off::Chosen));
        assert_eq!(decide(Bfi, Some(2), true, false), Err(super::Off::Vrr));
        assert_eq!(decide(Bfi, None, false, false), Err(super::Off::NoSync));
        assert_eq!(decide(Rolling, Some(1), false, false), Err(super::Off::Slow));
        assert_eq!(decide(Rolling, Some(4), false, true), Err(super::Off::Paused));
        for k in 2..=4 {
            assert_eq!(decide(Bfi, Some(k), false, false), Ok(k));
            assert_eq!(decide(Rolling, Some(k), false, false), Ok(k));
        }
        // Off means the shaders get zeros (nothing changes).
        let mut m = Motion::default();
        assert_eq!(m.frame(Bfi, 0.7, None, Some(60.0), false, false, 7, 1.0), [0.0; 4]);
        assert!(m.line.as_deref().unwrap().contains("needs display sync"), "{:?}", m.line);
        assert_eq!(m.frame(Off, 0.7, Some(2), Some(100.0), false, false, 7, 1.0), [0.0; 4]);
    }

    /// The missed-blank count with a fake clock: steady presents at 200 Hz
    /// miss nothing (with jitter); a present 3 periods late missed 2; a
    /// restart forgets the gap.
    #[test]
    fn missed_vblanks_fake_clock() {
        let hz = 200.0f32;
        let p = 1.0 / hz as f64;
        let mut c = VblankCounter::default();
        let mut t = 10.0;
        for n in 0..2000 {
            let jitter = if n % 2 == 0 { 0.3 * p } else { -0.3 * p };
            c.present(t + jitter, hz);
            t += p;
        }
        assert_eq!((c.presents, c.missed), (2000, 0));
        t += 2.0 * p; // two blanks without a present
        c.present(t, hz);
        c.present(t + p, hz);
        assert_eq!(c.missed, 2);
        c.restart();
        c.present(t + 1.0, hz);
        c.present(t + 1.0 + p, hz);
        assert_eq!(c.missed, 2, "a restart (pause) is not a miss");
        // Through Motion: presents every blank at 100 Hz, then one late.
        let mut m = Motion::default();
        let mut now = 0.0;
        for v in 0..200u64 {
            let out = m.frame(MotionMode::Bfi, 0.7, Some(2), Some(100.0), false, false, v, now);
            assert_eq!(out[0], 1.0);
            assert_eq!(out[1], (v % 2) as f32, "lit on the frame's first refresh for the first minute");
            now += 0.01;
        }
        m.frame(MotionMode::Bfi, 0.7, Some(2), Some(100.0), false, false, 200, now + 0.02);
        m.frame(MotionMode::Bfi, 0.7, Some(2), Some(100.0), false, false, 201, now + 0.03);
        assert_eq!(m.counter.missed, 2);
        assert!(m.line.as_deref().unwrap().contains("at 100 Hz (2 refreshes a frame), 2 missed vertical blanks"), "{:?}", m.line);
    }
}
