//! Core 1: input, emulation and frame pacing.
//!
//! Frame hand-off to the display task (core 0). `zx::Machine` keeps two
//! framebuffers and swaps them at the end of every frame: during frame N+1
//! the beam draws into the buffer of frame N-1 and frame N's buffer is left
//! alone until frame N+2 starts. So the display can convert frame N while
//! the emulator runs frame N+1, as long as the emulator waits for the
//! display to finish before it starts frame N+2, and does anything that may
//! write or free the published buffer (loading a file, changing model) only
//! while the display is idle:
//!
//!   tick -> keys/buttons -> run_frame (display converts the previous frame)
//!        -> wait display idle -> files / commands -> post frame -> ...

use core::sync::atomic::Ordering::*;
use std::ffi::CStr;

use zx::{JoystickKind, Machine, Model, JOY_FIRE};

use crate::display::{self, VIEW_FILL, VIEW_PIXEL};
use crate::ffi::{self, now_us};
use crate::keymap;

const STATS_EVERY_US: i64 = 10_000_000;

struct Button {
    which: i32,
    down: bool,
    since: i64,
    long_fired: bool,
}

impl Button {
    fn new(which: i32) -> Button {
        Button { which, down: false, since: 0, long_fired: false }
    }

    /// +1 pressed, -1 released, 0 no change (20 ms debounce).
    fn poll(&mut self, now: i64) -> i32 {
        let d = unsafe { ffi::fe_button_down(self.which) };
        if d == self.down || now - self.since < 20_000 {
            return 0;
        }
        self.down = d;
        self.since = now;
        if d {
            self.long_fired = false;
            1
        } else {
            -1
        }
    }
}

#[derive(Default)]
struct Stats {
    frames: u32,
    emu_us: i64,
    emu_max: i64,
    idle_wait_us: i64,
    late: u32,
}

struct App {
    m: Box<Machine>,
    view: u8,
    joy_keys: u8,
    joy_button: u8,
    boot: Button,
    b2: Button,
    was_both: bool,
    stats: Stats,
    stats_t: i64,
    audio: Vec<f32>,
}

/// Options for the board: accuracy features stay on (they are not options in
/// Ferrite); no speaker, so every sound source is silenced and the sample
/// rate is the lowest the machine accepts, which keeps the sound synthesis
/// (band-limited steps, AY) close to free.
fn configure(m: &mut Machine) {
    let mut o = m.options().clone();
    o.beeper_volume = 0.0;
    o.ay_volume = 0.0;
    o.tape_sound = false;
    m.set_options(o);
    m.set_sample_rate(1_001.0);
}

fn new_machine(model: Model) -> Box<Machine> {
    let mut m = Box::new(Machine::new(model));
    configure(&mut m);
    m
}

impl App {
    fn frame_period_us(&self) -> u32 {
        (1e6 / self.m.model().frame_hz()).round() as u32
    }

    fn set_model(&mut self, model: Model) {
        self.m.set_model(model);
        configure(&mut self.m);
        unsafe { ffi::fe_set_frame_period(self.frame_period_us()) };
        display::FORCE.store(true, Relaxed);
        println!("ferrite: {}", model.name());
    }

    fn reset(&mut self) {
        self.m.tape_eject();
        self.m.reset(true);
        println!("ferrite: reset ({})", self.m.model().name());
    }

    fn set_joystick(&mut self) {
        let bits = self.joy_keys | self.joy_button;
        self.m.joystick(JoystickKind::Kempston, bits);
    }

    fn toggle_view(&mut self, v: Option<u8>) {
        self.view = v.unwrap_or(if self.view == VIEW_FILL { VIEW_PIXEL } else { VIEW_FILL });
        println!("ferrite: display: {}", if self.view == VIEW_FILL { "fill (5:4 scaled)" } else { "pixel-perfect" });
    }

    /// Keys and buttons: safe while the display is busy (they do not touch
    /// the framebuffers).
    fn input(&mut self, now: i64) {
        let mut k = ffi::HostlinkKey::default();
        let mut joy_changed = false;
        while unsafe { ffi::hostlink_get_key(&mut k) } {
            let map = keymap::map_hid(k.usage);
            for key in map.keys.into_iter().flatten() {
                self.m.key(key, k.down);
            }
            if map.joy != 0 {
                if k.down { self.joy_keys |= map.joy } else { self.joy_keys &= !map.joy }
                joy_changed = true;
            }
        }

        // Buttons, as in the C firmware: BOOT tap = view, hold 1 s = reset;
        // the other button = Kempston fire; both 2 s = switch app.
        let eb = self.boot.poll(now);
        let e2 = self.b2.poll(now);
        let both = unsafe { ffi::appswitch_poll(self.boot.down, self.b2.down, now) };
        if both {
            self.was_both = true;
        }
        if eb < 0 && self.was_both {
            self.was_both = self.b2.down;
            self.boot.long_fired = true; // ignore the release
        }
        if !self.boot.down && !self.b2.down && eb == 0 {
            self.was_both = false;
        }
        if eb < 0 && !self.boot.long_fired {
            self.toggle_view(None);
        }
        if self.boot.down && !both && !self.b2.down && !self.boot.long_fired && now - self.boot.since > 1_000_000 {
            self.boot.long_fired = true;
            self.reset();
        }
        if e2 != 0 {
            self.joy_button = if e2 > 0 { JOY_FIRE } else { 0 };
            joy_changed = true;
        }
        if joy_changed {
            self.set_joystick();
        }
    }

    /// Files and commands: only while the display is idle.
    fn host(&mut self) {
        let mut f = ffi::HostlinkFile { name: [0; 64], data: core::ptr::null_mut(), len: 0 };
        if unsafe { ffi::hostlink_get_file(&mut f) } {
            let name = CStr::from_bytes_until_nul(&f.name).ok().and_then(|c| c.to_str().ok()).unwrap_or("file").to_string();
            let data = if f.data.is_null() { &[][..] } else { unsafe { core::slice::from_raw_parts(f.data, f.len) } };
            let t = now_us();
            let before = self.m.model();
            match self.m.load_file(&name, data) {
                Ok(info) => {
                    println!(
                        "ferrite: loaded {} ({} bytes, {:?}{}) in {} ms",
                        name,
                        f.len,
                        info.kind,
                        info.message.map(|s| format!(": {s}")).unwrap_or_default(),
                        (now_us() - t) / 1000
                    );
                }
                Err(e) => println!("ferrite: {name}: {e}"),
            }
            unsafe { ffi::free(f.data.cast()) };
            if self.m.model() != before {
                configure(&mut self.m);
                unsafe { ffi::fe_set_frame_period(self.frame_period_us()) };
                println!("ferrite: now a {}", self.m.model().name());
            }
            display::FORCE.store(true, Relaxed);
        }
        let mut buf = [0u8; 48];
        if unsafe { ffi::hostlink_get_cmd(buf.as_mut_ptr(), buf.len()) } {
            let cmd = CStr::from_bytes_until_nul(&buf).ok().and_then(|c| c.to_str().ok()).unwrap_or("").trim().to_string();
            self.command(&cmd);
        }
    }

    fn command(&mut self, cmd: &str) {
        let model = match cmd {
            "48k" => Some(Model::Spectrum48k),
            "128k" => Some(Model::Spectrum128k),
            _ => cmd.strip_prefix("model ").and_then(|id| Model::from_id(id.trim())),
        };
        if let Some(model) = model {
            self.set_model(model);
            return;
        }
        if let Some(spec) = cmd.strip_prefix("alloc") {
            self.alloc_command(spec.trim());
            return;
        }
        match cmd {
            "reset" => self.reset(),
            "fill" => self.toggle_view(Some(VIEW_FILL)),
            "pixel" => self.toggle_view(Some(VIEW_PIXEL)),
            "switch" => unsafe { ffi::appswitch_to_other() },
            "stats" => self.print_stats(now_us()),
            "selftest" => selftest(),
            "selftest full" => {
                let t = now_us();
                let mut ok = true;
                for ((name, h), want) in crate::selftest::run_full().into_iter().zip(crate::selftest::EXPECTED_FULL) {
                    ok &= h == *want;
                    println!("ferrite: self-test {name}: {h:08x} {}", if h == *want { "ok" } else { "FAILED" });
                }
                println!("ferrite: full self-test {} ({} ms)", if ok { "passed" } else { "FAILED" }, (now_us() - t) / 1000);
                display::FORCE.store(true, Relaxed);
            }
            "redraw" => display::FORCE.store(true, Relaxed),
            "contention on" | "contention off" => {
                println!("ferrite: contention is always exact in Ferrite (no switch)")
            }
            _ => println!(
                "ferrite: unknown command '{cmd}' (reset, fill, pixel, switch, 48k, 128k, model ID, stats, redraw, alloc, selftest [full])"
            ),
        }
    }

    /// "alloc" shows where the machine's buffers are; "alloc default|none|LO-HI,..."
    /// changes which block sizes go to internal RAM and rebuilds the machine.
    fn alloc_command(&mut self, spec: &str) {
        if !spec.is_empty() {
            let ranges: Option<Vec<(u32, u32)>> = match spec {
                "default" => Some(crate::alloc::DEFAULT_HOT.to_vec()),
                "none" => Some(Vec::new()),
                _ => spec
                    .split(',')
                    .map(|r| {
                        let (lo, hi) = r.split_once('-').unwrap_or((r, r));
                        Some((lo.trim().parse().ok()?, hi.trim().parse().ok()?))
                    })
                    .collect(),
            };
            match ranges {
                Some(r) => {
                    crate::alloc::set_hot(&r);
                    let model = self.m.model();
                    // A new machine allocates everything again.
                    self.m = new_machine(model);
                    display::FORCE.store(true, Relaxed);
                }
                None => {
                    println!("ferrite: alloc default | none | LO-HI,LO-HI... (block sizes in bytes for internal RAM)");
                    return;
                }
            }
        }
        println!(
            "ferrite: internal RAM for blocks of {:?} bytes; framebuffer in {}; free internal {}K (largest {}K), psram {}K",
            crate::alloc::hot(),
            crate::alloc::where_is(self.m.framebuffer().as_ptr() as *const u8),
            unsafe { ffi::heap_caps_get_free_size(ffi::MALLOC_CAP_INTERNAL | ffi::MALLOC_CAP_8BIT) } / 1024,
            unsafe { ffi::heap_caps_get_largest_free_block(ffi::MALLOC_CAP_INTERNAL | ffi::MALLOC_CAP_8BIT) } / 1024,
            unsafe { ffi::heap_caps_get_free_size(ffi::MALLOC_CAP_SPIRAM) } / 1024,
        );
    }

    fn print_stats(&mut self, now: i64) {
        let s = std::mem::take(&mut self.stats);
        let dt = (now - self.stats_t).max(1);
        self.stats_t = now;
        let n = s.frames.max(1) as f64;
        let d_frames = display::ST_FRAMES.swap(0, Relaxed).max(1) as f64;
        let d_us = display::ST_US.swap(0, Relaxed) as f64;
        let d_max = display::ST_MAX_US.swap(0, Relaxed) as f64;
        let d_conv = display::ST_CONV_US.swap(0, Relaxed) as f64;
        let d_wait = display::ST_WAIT_US.swap(0, Relaxed) as f64;
        let d_rows = display::ST_ROWS.swap(0, Relaxed) as f64;
        let int_free = unsafe { ffi::heap_caps_get_free_size(ffi::MALLOC_CAP_INTERNAL | ffi::MALLOC_CAP_8BIT) };
        let ext_free = unsafe { ffi::heap_caps_get_free_size(ffi::MALLOC_CAP_SPIRAM) };
        println!(
            "ferrite: {} {:.1} fps | emulation {:.2} ms/frame (max {:.2}) | display {:.2} ms/frame (max {:.2}: scan {:.2}, convert {:.2}, dma wait {:.2}; {:.0} lines/frame) | idle wait {:.2} ms | late {} | free int {}K psram {}K | stack {}",
            self.m.model().id(),
            s.frames as f64 * 1e6 / dt as f64,
            s.emu_us as f64 / 1000.0 / n,
            s.emu_max as f64 / 1000.0,
            d_us / 1000.0 / d_frames,
            d_max / 1000.0,
            (d_us - d_conv - d_wait) / 1000.0 / d_frames,
            d_conv / 1000.0 / d_frames,
            d_wait / 1000.0 / d_frames,
            d_rows / d_frames,
            s.idle_wait_us as f64 / 1000.0 / n,
            s.late,
            int_free / 1024,
            ext_free / 1024,
            unsafe { ffi::fe_stack_free() },
        );
    }
}

/// Runs the core self-test (rust/src/selftest.rs) and logs the result.
fn selftest() {
    let t = now_us();
    let h = crate::selftest::run();
    let ok = h == crate::selftest::EXPECTED;
    println!(
        "ferrite: core self-test {} ({:08x}, expected {:08x}, {} ms)",
        if ok { "passed" } else { "FAILED: the core is miscompiled" },
        h,
        crate::selftest::EXPECTED,
        (now_us() - t) / 1000
    );
}

/// The machine's frame loop, kept out of `emu_main` so that rust/place_hot.py can put
/// it (with `Machine::run_frame` inlined into it) in IRAM.
#[inline(never)]
fn run_frame(m: &mut Machine) -> zx::FrameStatus {
    m.run_frame()
}

pub fn emu_main() -> ! {
    println!("ferrite: Ferrite ZX Spectrum (Rust core) starting");
    crate::alloc::set_hot(crate::alloc::DEFAULT_HOT);
    selftest();
    let t = now_us();
    let m = new_machine(Model::Spectrum48k);
    println!(
        "ferrite: {} ready in {} ms. BOOT: tap = display mode, hold = reset. Other button = fire.",
        m.model().name(),
        (now_us() - t) / 1000
    );
    let mut app = App {
        m,
        view: VIEW_FILL,
        joy_keys: 0,
        joy_button: 0,
        boot: Button::new(0),
        b2: Button::new(1),
        was_both: false,
        stats: Stats::default(),
        stats_t: now_us(),
        audio: Vec::new(),
    };
    unsafe { ffi::fe_set_frame_period(app.frame_period_us()) };
    let serialize = unsafe { ffi::fe_serialize() };
    loop {
        unsafe { ffi::fe_tick_wait() };
        let now = now_us();
        app.input(now);

        let t0 = now_us();
        run_frame(&mut app.m);
        let t1 = now_us();
        app.audio.clear();
        app.m.take_audio(&mut app.audio);
        app.audio.clear();

        unsafe { ffi::fe_idle_wait(u32::MAX) };
        let t2 = now_us();
        app.host();
        let (w, _) = app.m.framebuffer_size();
        display::FRAME_W.store(w, Relaxed);
        display::VIEW.store(app.view, Relaxed);
        display::FRAME_PTR.store(app.m.framebuffer().as_ptr() as usize, Release);
        unsafe { ffi::fe_frame_post() };
        if serialize {
            unsafe { ffi::fe_idle_wait(u32::MAX) };
            unsafe { ffi::fe_idle_post() };
        }

        let period = app.frame_period_us() as i64;
        let st = &mut app.stats;
        st.frames += 1;
        st.emu_us += t1 - t0;
        st.emu_max = st.emu_max.max(t1 - t0);
        st.idle_wait_us += t2 - t1;
        if now_us() - now > period {
            st.late += 1;
        }
        if now - app.stats_t >= STATS_EVERY_US {
            app.print_stats(now);
        }
    }
}
