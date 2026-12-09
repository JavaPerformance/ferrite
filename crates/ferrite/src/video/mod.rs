//! Vulkan renderer: the emulator display (with filters) plus the egui overlay.
//!
//! Per frame (two frames in flight):
//! 1. wait for the slot's fence, acquire a swapchain image;
//! 2. when the emulator's frame is new, copy it into the slot's
//!    host-visible staging buffer (as late as possible, for latency) and
//!    from there into the next image of the raw-frame ring;
//! 3. the signal-rate passes (`display.rs`, CRT.md section 11) when the
//!    frame or a setting changed: decode to linear light at signal
//!    resolution, offscreen;
//! 4. one render pass: clear, full-screen triangle with Sharp, Smooth or
//!    the tube in the letterboxed viewport, then the egui meshes;
//! 5. submit, present (or read back for tests/screenshots).

pub mod bezel;
pub mod composite;
pub mod display;
pub mod egui_vk;
pub mod motion;
#[cfg(test)]
mod golden;
pub mod patterns;
pub mod presets;
pub mod settings;
pub mod shaders;
pub mod swapchain;
pub mod timing;
pub mod vk;

use ash::vk as avk;
use raw_window_handle::{RawDisplayHandle, RawWindowHandle};

use crate::config::{CrtCfg, Filter, PalCfg, PresentMode};
use display::{Bindings, DisplayPipeline, DisplayPush, PASSES, Pass, SignalImages, TvParams};
use settings::{CurvatureShape, FlickerBlend, GlowMode, MaskLayout, MaskPolicy};
use egui_vk::EguiRenderer;
use swapchain::Swapchain;
use timing::{GpuTimer, GpuTotals};
use vk::{Buffer, Gpu, GpuRequest, Image, VkCtx, barrier};
pub use vk::{GfxError, Result};

pub const FRAMES_IN_FLIGHT: usize = 2;
const FB_W: u32 = zx::SCREEN_WIDTH as u32;
const FB_H: u32 = zx::SCREEN_HEIGHT as u32;
const FB_BYTES: usize = zx::SCREEN_WIDTH * zx::SCREEN_HEIGHT * 4;

/// How to show the emulator picture.
#[derive(Clone, Debug, PartialEq)]
pub struct DisplaySettings {
    pub filter: Filter,
    /// Black and white (`VideoCfg::mono`): the frame is uploaded as luma.
    pub mono: bool,
    /// Visible part of the framebuffer: x, y, w, h (border setting).
    pub crop: [u32; 4],
    /// Width / height of one Spectrum pixel (1.0 = square).
    pub pixel_aspect: f32,
    pub integer_scaling: bool,
    pub crt: CrtCfg,
    pub pal: PalCfg,
    pub motion: settings::MotionCfg,
    pub signal: settings::SignalCfg,
    /// The bezel around the picture (D12), when one is shown.
    pub bezel: Option<bezel::BezelCfg>,
    /// The machine (its clocks decide composite dot crawl).
    pub model: zx::Model,
}

/// The picture's height in output pixels at the last present (the menus
/// say how fine a mask it can show).
static PICTURE_H: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

// The last presented tube size includes brightness-dependent raster bloom.
static RASTER_SCALE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1.0f32.to_bits());

/// Map a point on the tube back to the pixel fetched by the ULA, using the
/// geometry in crt_main.glsl. The border and letterboxing have no screen RAM.
pub fn paper_pixel(u: f32, v: f32, ds: &DisplaySettings) -> Option<(u16, u16)> {
    if !(0.0..1.0).contains(&u) || !(0.0..1.0).contains(&v) {
        return None;
    }
    let (mut x, mut y) = (2.0 * u - 1.0, 2.0 * v - 1.0);
    if matches!(ds.filter, Filter::Crt | Filter::Pal) {
        let k = ds.crt.curvature.max(0.0);
        let sy = 1.0 + x * x * k / 24.0;
        if ds.crt.curvature_shape != CurvatureShape::Cylindrical {
            x *= 1.0 + y * y * k / 32.0;
        }
        y *= sy;
        if x.abs() > 1.0 || y.abs() > 1.0 {
            return None;
        }
        let bloom = if ds.crt.raster_bloom > 0.0 {
            f32::from_bits(RASTER_SCALE.load(std::sync::atomic::Ordering::Relaxed))
        } else {
            1.0
        };
        let scale = (1.0 - 2.0 * (ds.crt.overscan / 100.0).clamp(0.0, 0.2)) / bloom;
        x *= scale;
        y *= scale;
    }
    let [cx, cy, w, h] = ds.crop;
    let px = ((x + 1.0) * 0.5 * w as f32 + cx as f32).floor() as i32 - zx::PAPER_X as i32;
    let py = ((y + 1.0) * 0.5 * h as f32 + cy as f32).floor() as i32 - zx::PAPER_Y as i32;
    ((0..256).contains(&px) && (0..192).contains(&py)).then_some((px as u16, py as u16))
}

pub fn last_picture_height() -> Option<u32> {
    Some(PICTURE_H.load(std::sync::atomic::Ordering::Relaxed)).filter(|&h| h > 0)
}

/// The letterboxed destination rectangle `(x, y, w, h)` in an `out_w` x
/// `out_h` target for a `src_w` x `src_h` picture with pixel aspect `par`.
pub fn letterbox(out_w: u32, out_h: u32, src_w: u32, src_h: u32, par: f32, integer: bool) -> (i32, i32, u32, u32) {
    let (ow, oh) = (out_w as f64, out_h as f64);
    let disp_w = src_w as f64 * par as f64;
    let disp_h = src_h as f64;
    let fit = (ow / disp_w).min(oh / disp_h);
    let (w, h) = if integer && fit >= 1.0 {
        // Whole multiples of a Spectrum line; the width follows the aspect.
        let n = (oh / disp_h).min(ow / disp_w).floor().max(1.0);
        let w = if (par - 1.0).abs() < 1e-6 { n * src_w as f64 } else { (n * disp_w).round() };
        (w.min(ow), n * disp_h)
    } else {
        ((disp_w * fit).round(), (disp_h * fit).round())
    };
    let (w, h) = (w.max(1.0) as u32, h.max(1.0) as u32);
    (((out_w - w.min(out_w)) / 2) as i32, ((out_h - h.min(out_h)) / 2) as i32, w, h)
}

/// A rectangle in physical pixels of the window (or off-screen target).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PxRect {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

impl PxRect {
    pub fn full(w: u32, h: u32) -> PxRect {
        PxRect { x: 0, y: 0, w, h }
    }

    /// The whole pixels covered by `r` (in points) at `ppp` pixels per
    /// point: edges are rounded, so neighbouring rectangles share no pixel
    /// and leave no gap.
    pub fn from_points(r: egui::Rect, ppp: f32) -> PxRect {
        let x0 = (r.min.x * ppp).round() as i32;
        let y0 = (r.min.y * ppp).round() as i32;
        let x1 = (r.max.x * ppp).round() as i32;
        let y1 = (r.max.y * ppp).round() as i32;
        PxRect { x: x0, y: y0, w: (x1 - x0).max(0) as u32, h: (y1 - y0).max(0) as u32 }
    }

    pub fn to_points(self, ppp: f32) -> egui::Rect {
        egui::Rect::from_min_size(
            egui::pos2(self.x as f32 / ppp, self.y as f32 / ppp),
            egui::vec2(self.w as f32 / ppp, self.h as f32 / ppp),
        )
    }

    /// Clipped to a `w` x `h` target.
    pub fn clamp_to(self, w: u32, h: u32) -> PxRect {
        let x0 = self.x.clamp(0, w as i32);
        let y0 = self.y.clamp(0, h as i32);
        let x1 = (self.x + self.w as i32).clamp(x0, w as i32);
        let y1 = (self.y + self.h as i32).clamp(y0, h as i32);
        PxRect { x: x0, y: y0, w: (x1 - x0) as u32, h: (y1 - y0) as u32 }
    }

    pub fn contains(self, x: f64, y: f64) -> bool {
        x >= self.x as f64
            && y >= self.y as f64
            && x < (self.x + self.w as i32) as f64
            && y < (self.y + self.h as i32) as f64
    }
}

/// The letterboxed picture inside `area` (the part of the window the docks
/// leave for it), in physical pixels: what the Vulkan viewport covers and
/// what every screen <-> picture mapping uses. With a bezel (D12) the
/// picture goes inside its screen opening.
pub fn letterbox_in(area: PxRect, ds: &DisplaySettings) -> PxRect {
    let area = match &ds.bezel {
        Some(b) => bezel::screen_area(area, b.style),
        None => area,
    };
    let [_, _, cw, ch] = ds.crop;
    let (x, y, w, h) = letterbox(area.w.max(1), area.h.max(1), cw, ch, ds.pixel_aspect, ds.integer_scaling);
    PxRect { x: area.x + x, y: area.y + y, w, h }
}

/// A point of the window (physical pixels) as a position in the 352-wide
/// framebuffer, given the picture's rectangle: light guns, the debugger.
pub fn window_to_framebuffer(px: f64, py: f64, picture: PxRect, crop: [u32; 4]) -> (f64, f64) {
    let [cx, cy, cw, ch] = crop;
    let x = cx as f64 + (px - picture.x as f64) * cw as f64 / picture.w.max(1) as f64;
    let y = cy as f64 + (py - picture.y as f64) * ch as f64 / picture.h.max(1) as f64;
    (x, y)
}

/// Pixel aspect ratio of a Spectrum on a PAL television: PAL square pixels
/// are sampled at 14.75 MHz, the Spectrum's at twice the CPU clock, and each
/// Spectrum line covers two of the 576 visible PAL lines.
pub fn pal_pixel_aspect(model: zx::Model) -> f32 {
    (14_750_000.0 / (2.0 * model.cpu_hz()) / 2.0) as f32
}

/// Display settings from the configuration.
pub fn display_settings(cfg: &crate::config::Config, model: zx::Model) -> DisplaySettings {
    DisplaySettings {
        filter: cfg.video.filter,
        mono: cfg.video.mono,
        crop: cfg.video.border.crop(),
        pixel_aspect: match cfg.video.aspect {
            crate::config::Aspect::Pal => pal_pixel_aspect(model),
            crate::config::Aspect::Square => 1.0,
        },
        integer_scaling: cfg.video.integer_scaling,
        crt: cfg.video.crt.clone(),
        pal: cfg.video.pal.clone(),
        motion: cfg.video.motion.clone(),
        signal: cfg.video.signal.clone(),
        bezel: bezel::active(cfg),
        model,
    }
}

/// Initial window size: the configured multiple of the full-border frame,
/// widened by the pixel aspect ratio.
pub fn initial_window_size(cfg: &crate::config::Config, model: zx::Model) -> (u32, u32) {
    let s = cfg.video.window_scale.max(1);
    let par = display_settings(cfg, model).pixel_aspect;
    (((FB_W * s) as f32 * par).round() as u32, FB_H * s)
}

/// The final image read back from the GPU (RGBA8).
pub struct Readback {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

pub enum Outcome {
    Presented(Option<Readback>),
    /// Nothing drawn (minimised, swapchain being recreated). Try again later.
    Skipped,
}

/// One frame of input to [`Renderer::render`].
pub struct FrameInput<'a> {
    /// Hands the newest framebuffer (0xFFRRGGBB pixels, width, height) to
    /// the callback it is given. Its width is 352 for most models and 704
    /// on the Timex TC2048; the picture's shape is the same.
    #[allow(clippy::type_complexity)]
    pub framebuffer: &'a mut dyn FnMut(&mut dyn FnMut(&[u32], u32, u32)),
    pub display: &'a DisplaySettings,
    /// Where the picture goes (physical pixels; `None` = the whole target).
    /// The studio's docks take the rest of the window.
    pub area: Option<PxRect>,
    pub egui: Option<(&'a [egui::ClippedPrimitive], f32)>,
    pub readback: bool,
    /// What the caller knows about the frame (all optional).
    pub meta: FrameMeta,
}

/// The per-frame record (CRT.md 11.2). Without a sequence number a frame
/// counts as new when its pixels changed.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FrameMeta {
    /// The emulated frame's number.
    pub seq: Option<u64>,
    /// The picture jumped (reset, rewind, snapshot load): the frame
    /// history starts again.
    pub discontinuity: bool,
    /// When this present happens, in seconds on any steady clock (the
    /// phosphor persistence decays in real time); `None`: the renderer's
    /// own clock. Tests and headless runs give emulated time.
    pub time: Option<f64>,
    /// Black frame insertion or the rolling scan for this refresh
    /// (`motion::push`; zeros: off).
    pub motion: [f32; 4],
}

struct Frame {
    cmd: avk::CommandBuffer,
    fence: avk::Fence,
    acquired: avk::Semaphore,
    staging: Buffer,
    /// The display parameters (`TvParams`) this frame's passes read.
    ubo: Buffer,
    sets: [avk::DescriptorSet; PASSES],
}

enum Target {
    Window {
        surface: avk::SurfaceKHR,
        swapchain: Option<Swapchain>,
        size: (u32, u32),
        mode: PresentMode,
        recreate: bool,
    },
    Offscreen {
        image: Image,
        framebuffer: avk::Framebuffer,
    },
}

pub struct Renderer {
    frames: Vec<Frame>,
    slot: usize,
    egui: EguiRenderer,
    display: DisplayPipeline,
    render_pass: avk::RenderPass,
    readback_pass: avk::RenderPass,
    readback: Option<Buffer>,
    cmd_pool: avk::CommandPool,
    format: avk::Format,
    target: Target,
    /// CPU time of the last `render` call (ms).
    pub last_cpu_ms: f32,
    /// Swapchains created so far (1 + recreations).
    pub swapchain_count: u32,
    frame_counter: u32,
    /// The signal-side images (made at the first frame).
    signal: Option<SignalImages>,
    /// The newest frame's identity (its number, or a hash of its pixels).
    last_frame: Option<u64>,
    /// The parameters the newest decoded image was made with.
    last_params: Option<TvParams>,
    /// Mean linear light of the newest frame (raster bloom).
    avg_light: f32,
    /// The renderer's own clock, and when the persistence trail was last
    /// written for a new frame (seconds).
    clock: std::time::Instant,
    trail_time: Option<f64>,
    /// GPU time of the display passes (None: no timestamp support).
    timer: Option<GpuTimer>,
    gpu: Gpu,
}

impl Renderer {
    /// A renderer for a window.
    pub fn new_window(
        display: RawDisplayHandle,
        window: RawWindowHandle,
        size: (u32, u32),
        mode: PresentMode,
        gpu_name: &str,
        validation: bool,
    ) -> Result<Renderer> {
        let (gpu, surface) =
            Gpu::new(&GpuRequest { preferred: gpu_name, validation, window: Some((display, window)) })?;
        let surface = surface.expect("window surface");
        let format = match swapchain::choose_format(&gpu, surface) {
            Ok(f) => f,
            Err(e) => {
                // SAFETY: nothing else uses the surface yet.
                unsafe { gpu.surface_fn.destroy_surface(surface, None) };
                return Err(e);
            }
        };
        let target = Target::Window { surface, swapchain: None, size, mode, recreate: true };
        let mut r = Self::with_target(gpu, format.format, avk::ImageLayout::PRESENT_SRC_KHR, target)?;
        r.ensure_swapchain()?;
        Ok(r)
    }

    /// An off-screen renderer (tests, `--headless`).
    /// The display parameters of the last signal pass (the tests' CPU
    /// reference decodes with them).
    #[cfg(test)]
    pub fn last_tv_params(&self) -> Option<TvParams> {
        self.last_params
    }

    pub fn new_offscreen(size: (u32, u32), gpu_name: &str, validation: bool) -> Result<Renderer> {
        let (gpu, _) = Gpu::new(&GpuRequest { preferred: gpu_name, validation, window: None })?;
        let format = avk::Format::B8G8R8A8_UNORM;
        let image = gpu.create_image(
            size.0,
            size.1,
            format,
            avk::ImageUsageFlags::COLOR_ATTACHMENT | avk::ImageUsageFlags::TRANSFER_SRC,
        )?;
        let target = Target::Offscreen { image, framebuffer: avk::Framebuffer::null() };
        let mut r = Self::with_target(gpu, format, avk::ImageLayout::TRANSFER_SRC_OPTIMAL, target)?;
        if let Target::Offscreen { image, framebuffer } = &mut r.target {
            let attachments = [image.view];
            let fi = avk::FramebufferCreateInfo::default()
                .render_pass(r.render_pass)
                .attachments(&attachments)
                .width(size.0)
                .height(size.1)
                .layers(1);
            // SAFETY: valid create info; destroyed in Drop.
            *framebuffer = unsafe { r.gpu.device.create_framebuffer(&fi, None) }.ctx("vkCreateFramebuffer")?;
        }
        Ok(r)
    }

    fn with_target(gpu: Gpu, format: avk::Format, final_layout: avk::ImageLayout, target: Target) -> Result<Renderer> {
        let srgb = swapchain::is_srgb(format);
        // Build piece by piece; `partial` destroys what exists on error.
        let d = gpu.device.clone();
        let render_pass = create_render_pass(&d, format, final_layout)?;
        let readback_pass = match create_render_pass(&d, format, avk::ImageLayout::TRANSFER_SRC_OPTIMAL) {
            Ok(p) => p,
            Err(e) => {
                // SAFETY: unused.
                unsafe { d.destroy_render_pass(render_pass, None) };
                return Err(e);
            }
        };
        let display = DisplayPipeline::new(&gpu, render_pass, FRAMES_IN_FLIGHT as u32);
        let egui = EguiRenderer::new(&gpu, render_pass, FRAMES_IN_FLIGHT, srgb);
        let pool_info = avk::CommandPoolCreateInfo::default()
            .queue_family_index(gpu.queue_family)
            .flags(avk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER);
        // SAFETY: valid create info.
        let cmd_pool = unsafe { d.create_command_pool(&pool_info, None) }.ctx("vkCreateCommandPool");
        let (display, egui, cmd_pool) = match (display, egui, cmd_pool) {
            (Ok(a), Ok(b), Ok(c)) => (a, b, c),
            (a, b, c) => {
                let err = match (&a, &b, &c) {
                    (Err(e), _, _) | (_, Err(e), _) | (_, _, Err(e)) => GfxError::Other(e.to_string()),
                    _ => unreachable!(),
                };
                if let Ok(mut a) = a {
                    a.destroy(&d);
                }
                if let Ok(mut b) = b {
                    b.destroy(&d);
                }
                // SAFETY: nothing uses these yet.
                unsafe {
                    if let Ok(c) = c {
                        d.destroy_command_pool(c, None);
                    }
                    d.destroy_render_pass(render_pass, None);
                    d.destroy_render_pass(readback_pass, None);
                }
                if let Target::Window { surface, .. } = target {
                    // SAFETY: as above.
                    unsafe { gpu.surface_fn.destroy_surface(surface, None) };
                }
                return Err(err);
            }
        };
        let mut r = Renderer {
            frames: Vec::new(),
            slot: 0,
            egui,
            display,
            render_pass,
            readback_pass,
            readback: None,
            cmd_pool,
            format,
            target,
            last_cpu_ms: 0.0,
            swapchain_count: 0,
            frame_counter: 0,
            signal: None,
            last_frame: None,
            last_params: None,
            avg_light: 0.0,
            clock: std::time::Instant::now(),
            trail_time: None,
            timer: None,
            gpu,
        };
        r.timer = GpuTimer::new(&r.gpu, FRAMES_IN_FLIGHT);
        // From here on Drop cleans up whatever was created.
        for _ in 0..FRAMES_IN_FLIGHT {
            let f = r.create_frame()?;
            r.frames.push(f);
        }
        Ok(r)
    }

    fn create_frame(&self) -> Result<Frame> {
        let d = &self.gpu.device;
        // SAFETY: valid create infos; the frame is destroyed in Drop.
        unsafe {
            let cmd = d
                .allocate_command_buffers(
                    &avk::CommandBufferAllocateInfo::default()
                        .command_pool(self.cmd_pool)
                        .level(avk::CommandBufferLevel::PRIMARY)
                        .command_buffer_count(1),
                )
                .ctx("vkAllocateCommandBuffers")?[0];
            let fence = d
                .create_fence(&avk::FenceCreateInfo::default().flags(avk::FenceCreateFlags::SIGNALED), None)
                .ctx("vkCreateFence")?;
            let acquired = d.create_semaphore(&avk::SemaphoreCreateInfo::default(), None).ctx("vkCreateSemaphore")?;
            let mut staging = self.gpu.create_buffer(FB_BYTES as u64, avk::BufferUsageFlags::TRANSFER_SRC)?;
            staging.bytes_mut().fill(0);
            let ubo = self
                .gpu
                .create_buffer(std::mem::size_of::<TvParams>() as u64, avk::BufferUsageFlags::UNIFORM_BUFFER)?;
            let sets = self.display.alloc_sets(&self.gpu)?;
            Ok(Frame { cmd, fence, acquired, staging, ubo, sets })
        }
    }

    pub fn gpu_name(&self) -> &str {
        &self.gpu.name
    }

    pub fn validation_enabled(&self) -> bool {
        self.gpu.validation
    }

    /// Totals since start (for averages).
    pub fn gpu_totals(&self) -> GpuTotals {
        self.timer.as_ref().map(|t| t.totals).unwrap_or_default()
    }

    pub fn present_mode(&self) -> Option<avk::PresentModeKHR> {
        match &self.target {
            Target::Window { swapchain: Some(sc), .. } => Some(sc.present_mode),
            _ => None,
        }
    }

    pub fn extent(&self) -> Option<(u32, u32)> {
        match &self.target {
            Target::Window { swapchain: Some(sc), .. } => Some((sc.extent.width, sc.extent.height)),
            Target::Window { .. } => None,
            Target::Offscreen { image, .. } => Some((image.width, image.height)),
        }
    }

    /// The window was resized (physical pixels).
    pub fn resize(&mut self, w: u32, h: u32) {
        if let Target::Window { size, recreate, .. } = &mut self.target
            && *size != (w, h)
        {
            *size = (w, h);
            *recreate = true;
        }
    }

    pub fn set_present_mode(&mut self, m: PresentMode) {
        if let Target::Window { mode, recreate, .. } = &mut self.target
            && *mode != m
        {
            *mode = m;
            *recreate = true;
        }
    }

    /// Hand over egui's texture changes (applied at the next rendered frame).
    pub fn queue_textures(&mut self, delta: &mut egui::TexturesDelta) {
        self.egui.queue_textures(delta);
    }

    fn ensure_swapchain(&mut self) -> Result<bool> {
        let Target::Window { surface, swapchain, size, mode, recreate } = &mut self.target else {
            return Ok(true);
        };
        if !*recreate && swapchain.is_some() {
            return Ok(true);
        }
        self.gpu.wait_idle();
        let old = swapchain.as_ref().map_or(avk::SwapchainKHR::null(), |s| s.handle);
        let format = avk::SurfaceFormatKHR { format: self.format, color_space: avk::ColorSpaceKHR::SRGB_NONLINEAR };
        let format = swapchain.as_ref().map_or(format, |s| s.format);
        let new = Swapchain::new(&self.gpu, *surface, format, self.render_pass, *size, *mode, old);
        if let Some(mut s) = swapchain.take() {
            s.destroy(&self.gpu);
        }
        match new {
            Ok(Some(sc)) => {
                *swapchain = Some(sc);
                *recreate = false;
                self.swapchain_count += 1;
                Ok(true)
            }
            // Zero-sized (minimised): try again on the next resize/redraw.
            Ok(None) => Ok(false),
            Err(GfxError::Vk(avk::Result::ERROR_OUT_OF_DATE_KHR, _)) => Ok(false),
            Err(e) => Err(e),
        }
    }

    /// Draw a frame.
    pub fn render(&mut self, input: FrameInput<'_>) -> Result<Outcome> {
        let t0 = std::time::Instant::now();
        let r = self.render_inner(input);
        self.last_cpu_ms = t0.elapsed().as_secs_f32() * 1000.0;
        r
    }

    fn render_inner(&mut self, input: FrameInput<'_>) -> Result<Outcome> {
        if !self.ensure_swapchain()? {
            return Ok(Outcome::Skipped);
        }
        let slot = self.slot;
        let d = self.gpu.device.clone();
        let fence = self.frames[slot].fence;
        // SAFETY: waiting on our own fence.
        unsafe { d.wait_for_fences(&[fence], true, u64::MAX) }.ctx("vkWaitForFences")?;
        if let Some(t) = &mut self.timer {
            t.collect(&d, slot);
        }

        // Acquire.
        let (framebuffer, extent, image_index, swap_image) = match &mut self.target {
            Target::Window { swapchain: Some(sc), recreate, .. } => {
                let sfn = self.gpu.swapchain_fn.as_ref().unwrap();
                // SAFETY: valid swapchain and an unsignalled semaphore (its
                // previous wait completed: the slot's fence has signalled).
                let r = unsafe {
                    sfn.acquire_next_image(sc.handle, u64::MAX, self.frames[slot].acquired, avk::Fence::null())
                };
                match r {
                    Ok((i, suboptimal)) => {
                        if suboptimal {
                            *recreate = true;
                        }
                        (sc.framebuffers[i as usize], sc.extent, i, Some(sc.images[i as usize]))
                    }
                    Err(avk::Result::ERROR_OUT_OF_DATE_KHR) => {
                        *recreate = true;
                        return Ok(Outcome::Skipped);
                    }
                    Err(e) => return Err(GfxError::Vk(e, "vkAcquireNextImageKHR")),
                }
            }
            Target::Window { swapchain: None, .. } => return Ok(Outcome::Skipped),
            Target::Offscreen { image, framebuffer } => {
                (*framebuffer, avk::Extent2D { width: image.width, height: image.height }, 0, Some(image.image))
            }
        };
        let is_window = matches!(self.target, Target::Window { .. });
        let readback = input.readback
            && match &self.target {
                Target::Window { swapchain: Some(sc), .. } => sc.transfer_src,
                _ => true,
            };
        if input.readback && !readback {
            log::warn!("this swapchain cannot be read back (no TRANSFER_SRC usage)");
        }
        if readback {
            let need = extent.width as u64 * extent.height as u64 * 4;
            if self.readback.as_ref().is_none_or(|b| b.size < need) {
                if let Some(b) = self.readback.take() {
                    self.gpu.wait_idle();
                    b.destroy(&d);
                }
                self.readback = Some(self.gpu.create_buffer(need, avk::BufferUsageFlags::TRANSFER_DST)?);
            }
        }

        // SAFETY: from here on we record into the slot's command buffer, whose
        // previous submission has completed (fence waited above).
        unsafe {
            d.reset_fences(&[fence]).ctx("vkResetFences")?;
            let cmd = self.frames[slot].cmd;
            d.reset_command_buffer(cmd, avk::CommandBufferResetFlags::empty()).ctx("vkResetCommandBuffer")?;
            d.begin_command_buffer(
                cmd,
                &avk::CommandBufferBeginInfo::default().flags(avk::CommandBufferUsageFlags::ONE_TIME_SUBMIT),
            )
            .ctx("vkBeginCommandBuffer")?;

            self.egui.prepare(&self.gpu, cmd, slot)?;
            if let Some(t) = &mut self.timer {
                t.begin(&d, cmd, slot);
            }

            // The emulator's frame -> staging, when it is new.
            let gpu = &self.gpu;
            let frame = &mut self.frames[slot];
            let mut size = (0u32, 0u32);
            let mut copy_err = None;
            let mut new_frame = false;
            let last_key = self.last_frame;
            let mut key = last_key;
            let meta = input.meta;
            let want_light = input.display.crt.raster_bloom > 0.0;
            let mono = input.display.mono;
            let mut avg_light = None;
            (input.framebuffer)(&mut |px: &[u32], w: u32, h: u32| {
                let n = (w * h) as usize;
                if n == 0 || px.len() < n {
                    return;
                }
                size = (w, h);
                let k = match meta.seq {
                    Some(s) => s ^ ((w as u64) << 48),
                    None => frame_hash(&px[..n], w),
                } ^ ((mono as u64) << 47); // switching black and white re-uploads
                if Some(k) == last_key {
                    return;
                }
                if frame.staging.size < (n * 4) as u64 {
                    match gpu.create_buffer((n * 4) as u64, avk::BufferUsageFlags::TRANSFER_SRC) {
                        // The slot's previous frame has completed: the old buffer is free.
                        Ok(b) => std::mem::replace(&mut frame.staging, b).destroy(&d),
                        Err(e) => {
                            copy_err = Some(e);
                            return;
                        }
                    }
                }
                if mono {
                    let dst = &mut frame.staging.bytes_mut()[..n * 4];
                    for (d, &p) in dst.chunks_exact_mut(4).zip(&px[..n]) {
                        d.copy_from_slice(&mono_pixel(p).to_ne_bytes());
                    }
                } else {
                    frame.staging.bytes_mut()[..n * 4].copy_from_slice(fb_bytes(&px[..n]));
                }
                if want_light {
                    avg_light = Some(mean_light(&px[..n]));
                }
                key = Some(k);
                new_frame = true;
            });
            if let Some(e) = copy_err {
                return Err(e);
            }
            self.last_frame = key;
            if let Some(a) = avg_light {
                self.avg_light = a;
            }

            // The signal images for this frame size and filter.
            let ds = input.display;
            let (fb_w, fb_h) = match (&self.signal, size) {
                (_, (w, h)) if w > 0 => (w, h),
                (Some(s), _) => s.fb,
                (None, _) => (FB_W, FB_H),
            };
            let tube = matches!(ds.filter, Filter::Crt | Filter::Pal);
            let pal = ds.filter == Filter::Pal;
            let flicker = ds.motion.flicker_blend;
            // The tube's afterglow (Sharp and Smooth have no phosphor).
            let persistence = if tube { ds.crt.persistence.max(0.0) } else { 0.0 };
            let history = flicker != FlickerBlend::Off || persistence > 0.0;
            // PAL TV decodes at 8 samples per Spectrum pixel (the tube
            // interpolates them linearly: at 4 the error reached 2 % of
            // full scale on a one-pixel checkerboard); the RGB path at one
            // per texel (the tube draws the sharp edge).
            let vis_w = if pal { FB_W * 8 } else { fb_w };
            match &mut self.signal {
                Some(s) if s.fb == (fb_w, fb_h) && s.vis_w == vis_w && s.history() == history => {}
                Some(s) if s.fb == (fb_w, fb_h) => {
                    self.gpu.wait_idle();
                    s.set_sig(&self.gpu, &self.display, vis_w, history)?;
                }
                old => {
                    if let Some(mut o) = old.take() {
                        self.gpu.wait_idle();
                        o.destroy(&d);
                    }
                    *old = Some(SignalImages::new(&self.gpu, &self.display, (fb_w, fb_h), vis_w, history)?);
                    if !new_frame {
                        // Nothing staged for the new ring: show it next time.
                        self.last_frame = None;
                    }
                }
            }
            let signal = self.signal.as_mut().unwrap();
            if meta.discontinuity {
                signal.restart();
            }
            let sig_fresh = signal.sig_fresh();
            signal.record_init(&d, cmd);
            let frame = &mut self.frames[slot];
            if new_frame {
                signal.record_upload(&d, cmd, &frame.staging);
            }

            let pal_signal = composite::params(ds, signal.frames);
            let params = TvParams {
                sig: [
                    vis_w as f32 / fb_w as f32,
                    vis_w as f32,
                    fb_h as f32,
                    if ds.filter == Filter::Crt { 1.0 } else { 0.0 },
                ],
                path: [if pal { 1.0 } else { 0.0 }, (signal.frames % 4096) as f32, ds.pal.colour_bleed, ds.pal.rf],
                hist: [
                    flicker.index(),
                    if tube { 0.0 } else { 1.0 },
                    signal.frames.min(4) as f32,
                    // The decoder spreads a pixel over about 3 texels (4
                    // with the modelled subcarrier).
                    if pal && ds.signal.subcarrier {
                        4.0
                    } else if pal {
                        3.0
                    } else {
                        0.0
                    },
                ],
                persist: [1.0, 1.0, 1.0, 0.0],
                ctl: [ds.signal.brightness, ds.signal.contrast, ds.signal.saturation, ds.signal.crt_gamma],
                mask: [
                    ds.crt.mask_tvl.max(0.0),
                    match ds.crt.mask_layout {
                        MaskLayout::Auto | MaskLayout::Rgb => 0.0,
                        MaskLayout::Bgr => 1.0,
                        MaskLayout::Mono => 2.0,
                    },
                    (ds.crt.mask_policy == MaskPolicy::PreserveBrightness) as u32 as f32,
                    ds.crt.damper_wires.min(2) as f32,
                ],
                beam: [ds.crt.beam_min, ds.crt.beam_max.max(ds.crt.beam_min), ds.crt.even_scanlines as u32 as f32, 0.0],
                light: [
                    if tube { ds.crt.halation.max(0.0) } else { 0.0 },
                    ds.crt.halation_radius.clamp(0.5, 12.0),
                    (ds.crt.glow_mode == GlowMode::Spread) as u32 as f32,
                    if ds.crt.raster_bloom > 0.0 { 1.0 + ds.crt.raster_bloom * self.avg_light } else { 1.0 },
                ],
                geom: [
                    (ds.crt.curvature_shape == CurvatureShape::Cylindrical) as u32 as f32,
                    ds.crt.corner_radius.clamp(0.0, 0.5),
                    (ds.crt.overscan / 100.0).clamp(0.0, 0.2),
                    ds.crt.ambient.clamp(0.0, 0.5),
                ],
                conv: [ds.crt.convergence, ds.crt.misconvergence, 0.0, 0.0],
                comp: pal_signal.comp,
                dec: pal_signal.dec,
                rf: pal_signal.rf,
                lev: pal_signal.lev,
                ker: pal_signal.ker,
                taps: pal_signal.taps,
            };
            RASTER_SCALE.store(params.light[3].to_bits(), std::sync::atomic::Ordering::Relaxed);
            // Phosphor persistence (D8): the trail decays in real time, to
            // 10 % after `persistence_ms` (green; red phosphor glows longer,
            // blue shorter), from when it was last written.
            let now = meta.time.unwrap_or_else(|| self.clock.elapsed().as_secs_f64());
            let mut params = params;
            if persistence > 0.0 {
                let dt_ms = self.trail_time.map_or(1e3, |t| ((now - t) * 1e3).max(0.0)) as f32;
                let p = ds.crt.persistence_ms.max(0.1);
                let decay = |factor: f32| 0.1f32.powf(dt_ms / (p * factor));
                params.persist = [decay(PERSIST_RED), decay(1.0), decay(PERSIST_BLUE), persistence.min(1.0)];
            }
            frame.ubo.bytes_mut()[..std::mem::size_of::<TvParams>()].copy_from_slice(params.as_bytes());
            // A setting changed (the trail's decay changes every present).
            let changed = self.last_params != Some(TvParams { persist: [0.0; 4], ..params });
            let crt = [ds.crt.scanlines, ds.crt.mask_strength, ds.crt.glow, ds.crt.curvature];
            let crt2 = [ds.crt.vignette, ds.crt.mask.index() as f32, ds.pal.colour_bleed, ds.pal.rf];
            let raw = signal.raw_views();

            // The signal passes: decode the newest frame (P1), then the
            // frame history (P2). Again when a setting changed.
            let run_signal = (tube || history) && (new_frame || sig_fresh || changed);
            // With persistence the history runs every present (the trail fades).
            let run_history = history && (run_signal || persistence > 0.0);
            if run_signal || run_history {
                let push = DisplayPush {
                    src: [0.0, 0.0, fb_w as f32, fb_h as f32],
                    sizes: [fb_w as f32, fb_h as f32, vis_w as f32, fb_h as f32],
                    origin: [0.0, 0.0, 0.0, 0.0],
                    crt,
                    crt2,
                    motion: [0.0; 4],
                };
                let ubo = Some(frame.ubo.buffer);
                if run_signal && params.comp[0] > 0.5 {
                    // P1a, P1b: the PAL signal with its subcarrier, encoded
                    // and decoded line by line.
                    let size = signal.comp_size();
                    let views = signal.comp_views();
                    let targets = signal.comp_targets();
                    let pipeline = self.display.pass_pipeline(Pass::Encode);
                    for (k, pass) in [Pass::Encode, Pass::Decode].into_iter().enumerate() {
                        let set = frame.sets[pass as usize];
                        // The decoder reads the encoded signal; the encoder
                        // binds the other image (never its own target).
                        let b = Bindings { tex: Some(raw[0]), ubo, halo: Some(views[1 - k]), ..Default::default() };
                        self.display.write_set(&self.gpu, set, &b);
                        let p = DisplayPush {
                            sizes: [fb_w as f32, fb_h as f32, size.0 as f32, size.1 as f32],
                            origin: [k as f32, 0.0, 0.0, 0.0],
                            ..push
                        };
                        let rp = self.display.rp_one;
                        display::record_pass(&d, cmd, &self.display, rp, targets[k], size, pipeline, set, &p);
                    }
                }
                if run_signal {
                    let set = frame.sets[Pass::Signal as usize];
                    let b = Bindings { tex: Some(raw[0]), ubo, halo: Some(signal.comp_views()[1]), ..Default::default() };
                    self.display.write_set(&self.gpu, set, &b);
                    let target = signal.sig_target(new_frame);
                    let rp = self.display.rp_one;
                    let pipeline = self.display.pass_pipeline(Pass::Signal);
                    display::record_pass(&d, cmd, &self.display, rp, target, signal.sig_size(), pipeline, set, &push);
                }
                if run_history {
                    let (flick_in, flick_out) = signal.flick_views();
                    if flicker != FlickerBlend::Off {
                        let set = frame.sets[Pass::Detect as usize];
                        let b = Bindings { ubo, raw: Some(raw), flick: Some(flick_in), ..Default::default() };
                        self.display.write_set(&self.gpu, set, &b);
                        let target = signal.flick_target();
                        let rp = self.display.rp_one;
                        let pipeline = self.display.pass_pipeline(Pass::Detect);
                        let fb_push = DisplayPush { sizes: [fb_w as f32, fb_h as f32, fb_w as f32, fb_h as f32], ..push };
                        display::record_pass(&d, cmd, &self.display, rp, target, (fb_w, fb_h), pipeline, set, &fb_push);
                    }
                    let set = frame.sets[Pass::History as usize];
                    let b = Bindings {
                        tex: Some(raw[0]),
                        ubo,
                        raw: Some(raw),
                        sig: Some(signal.sig_views()),
                        trail: Some(signal.trail_view()),
                        flick: Some(flick_out),
                        ..Default::default()
                    };
                    self.display.write_set(&self.gpu, set, &b);
                    let target = signal.hist_target(new_frame);
                    let rp = self.display.rp_two;
                    let pipeline = self.display.pass_pipeline(Pass::History);
                    display::record_pass(&d, cmd, &self.display, rp, target, signal.sig_size(), pipeline, set, &push);
                    if new_frame {
                        self.trail_time = Some(now);
                    }
                }
                if params.light[0] > 0.0 {
                    // P3: halation, across then down, at half size.
                    let half = signal.halo_size();
                    let [halo_a, halo_b] = signal.halo_views();
                    let targets = signal.halo_targets();
                    let pipeline = self.display.pass_pipeline(Pass::HaloH);
                    for (k, pass) in [Pass::HaloH, Pass::HaloV].into_iter().enumerate() {
                        let set = frame.sets[pass as usize];
                        // Each pass reads `vis` and the other halation image.
                        let other = if k == 0 { halo_b } else { halo_a };
                        let b = Bindings { ubo, vis: Some(signal.vis_view()), halo: Some(other), ..Default::default() };
                        self.display.write_set(&self.gpu, set, &b);
                        let p = DisplayPush {
                            sizes: [fb_w as f32, fb_h as f32, half.0 as f32, half.1 as f32],
                            origin: [k as f32, 0.0, 0.0, 0.0],
                            ..push
                        };
                        let rp = self.display.rp_one;
                        display::record_pass(&d, cmd, &self.display, rp, targets[k], half, pipeline, set, &p);
                    }
                }
                self.last_params = Some(TvParams { persist: [0.0; 4], ..params });
            }
            let set = frame.sets[Pass::Present as usize];
            let shown = signal.vis_view();
            self.display.write_set(
                &self.gpu,
                set,
                &Bindings {
                    // Sharp and Smooth read the raw frame, or the history's
                    // (gamma-encoded) output.
                    tex: Some(if !tube && history { shown } else { raw[0] }),
                    ubo: Some(frame.ubo.buffer),
                    vis: tube.then_some(shown),
                    halo: tube.then(|| signal.halo_views()[1]),
                    ..Default::default()
                },
            );

            // Render pass.
            let clear = [avk::ClearValue { color: avk::ClearColorValue { float32: [0.0, 0.0, 0.0, 1.0] } }];
            let pass = if readback && is_window { self.readback_pass } else { self.render_pass };
            let rp = avk::RenderPassBeginInfo::default()
                .render_pass(pass)
                .framebuffer(framebuffer)
                .render_area(avk::Rect2D { offset: avk::Offset2D::default(), extent })
                .clear_values(&clear);
            d.cmd_begin_render_pass(cmd, &rp, avk::SubpassContents::INLINE);

            let [cx, cy, cw, ch] = ds.crop;
            let full = PxRect::full(extent.width, extent.height);
            let area = input.area.map_or(full, |a| a.clamp_to(extent.width, extent.height));
            let pic = letterbox_in(if area.w == 0 || area.h == 0 { full } else { area }, ds);
            let (vx, vy, vw, vh) = (pic.x, pic.y, pic.w, pic.h);
            PICTURE_H.store(vh, std::sync::atomic::Ordering::Relaxed);
            let scissor = pic.clamp_to(extent.width, extent.height);
            d.cmd_set_viewport(
                cmd,
                0,
                &[avk::Viewport {
                    x: vx as f32,
                    y: vy as f32,
                    width: vw as f32,
                    height: vh as f32,
                    min_depth: 0.0,
                    max_depth: 1.0,
                }],
            );
            d.cmd_set_scissor(
                cmd,
                0,
                &[avk::Rect2D {
                    offset: avk::Offset2D { x: scissor.x, y: scissor.y },
                    extent: avk::Extent2D { width: scissor.w.max(1), height: scissor.h.max(1) },
                }],
            );
            // The crop is in 352-wide picture units; wide framebuffers scale it.
            let k = (fb_w / FB_W).max(1) as f32;
            self.frame_counter = self.frame_counter.wrapping_add(1);
            let push = DisplayPush {
                src: [cx as f32 * k, cy as f32, cw as f32 * k, ch as f32],
                sizes: [fb_w as f32, fb_h as f32, vw as f32, vh as f32],
                origin: [
                    vx as f32,
                    vy as f32,
                    if swapchain::is_srgb(self.format) { 1.0 } else { 0.0 },
                    (self.frame_counter % 4096) as f32,
                ],
                crt,
                crt2,
                motion: input.meta.motion,
            };
            if let Some(t) = &mut self.timer {
                t.stamp(&d, cmd, slot, 1);
            }
            d.cmd_bind_pipeline(cmd, avk::PipelineBindPoint::GRAPHICS, self.display.present_pipeline(ds.filter));
            d.cmd_bind_descriptor_sets(cmd, avk::PipelineBindPoint::GRAPHICS, self.display.layout, 0, &[set], &[]);
            d.cmd_push_constants(cmd, self.display.layout, avk::ShaderStageFlags::FRAGMENT, 0, push.as_bytes());
            d.cmd_draw(cmd, 3, 1, 0, 0);
            // The bezel (D12): over the cabinet (the whole area), after the
            // picture; the glass's glare blends over the picture.
            if let Some(b) = &ds.bezel {
                let cab = if area.w == 0 || area.h == 0 { full } else { area };
                let (crt, crt2) = bezel::push(cab, b);
                let bp = DisplayPush { crt, crt2, motion: [0.0; 4], ..push };
                d.cmd_set_viewport(
                    cmd,
                    0,
                    &[avk::Viewport {
                        x: cab.x as f32,
                        y: cab.y as f32,
                        width: cab.w as f32,
                        height: cab.h as f32,
                        min_depth: 0.0,
                        max_depth: 1.0,
                    }],
                );
                let sc = cab.clamp_to(extent.width, extent.height);
                d.cmd_set_scissor(
                    cmd,
                    0,
                    &[avk::Rect2D {
                        offset: avk::Offset2D { x: sc.x, y: sc.y },
                        extent: avk::Extent2D { width: sc.w.max(1), height: sc.h.max(1) },
                    }],
                );
                d.cmd_bind_pipeline(cmd, avk::PipelineBindPoint::GRAPHICS, self.display.bezel);
                d.cmd_push_constants(cmd, self.display.layout, avk::ShaderStageFlags::FRAGMENT, 0, bp.as_bytes());
                d.cmd_draw(cmd, 3, 1, 0, 0);
            }
            if let Some(t) = &mut self.timer {
                t.stamp(&d, cmd, slot, 2);
            }

            if let Some((prims, ppp)) = input.egui {
                self.egui.draw(&self.gpu, cmd, slot, extent, ppp, prims)?;
            }
            d.cmd_end_render_pass(cmd);

            if readback {
                let image = swap_image.unwrap();
                let buf = self.readback.as_ref().unwrap().buffer;
                let region = avk::BufferImageCopy::default()
                    .image_subresource(avk::ImageSubresourceLayers {
                        aspect_mask: avk::ImageAspectFlags::COLOR,
                        mip_level: 0,
                        base_array_layer: 0,
                        layer_count: 1,
                    })
                    .image_extent(avk::Extent3D { width: extent.width, height: extent.height, depth: 1 });
                d.cmd_copy_image_to_buffer(cmd, image, avk::ImageLayout::TRANSFER_SRC_OPTIMAL, buf, &[region]);
                let bb = avk::BufferMemoryBarrier::default()
                    .src_access_mask(avk::AccessFlags::TRANSFER_WRITE)
                    .dst_access_mask(avk::AccessFlags::HOST_READ)
                    .src_queue_family_index(avk::QUEUE_FAMILY_IGNORED)
                    .dst_queue_family_index(avk::QUEUE_FAMILY_IGNORED)
                    .buffer(buf)
                    .size(avk::WHOLE_SIZE);
                d.cmd_pipeline_barrier(
                    cmd,
                    avk::PipelineStageFlags::TRANSFER,
                    avk::PipelineStageFlags::HOST,
                    avk::DependencyFlags::empty(),
                    &[],
                    &[bb],
                    &[],
                );
                if is_window {
                    barrier(
                        &d,
                        cmd,
                        image,
                        (
                            avk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                            avk::AccessFlags::TRANSFER_READ,
                            avk::PipelineStageFlags::TRANSFER,
                        ),
                        (
                            avk::ImageLayout::PRESENT_SRC_KHR,
                            avk::AccessFlags::empty(),
                            avk::PipelineStageFlags::BOTTOM_OF_PIPE,
                        ),
                    );
                }
            }
            d.end_command_buffer(cmd).ctx("vkEndCommandBuffer")?;

            // Submit.
            let cmds = [cmd];
            let wait = [self.frames[slot].acquired];
            let wait_stages = [avk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT];
            let signal = match &self.target {
                Target::Window { swapchain: Some(sc), .. } => vec![sc.render_done[image_index as usize]],
                _ => vec![],
            };
            let mut submit = avk::SubmitInfo::default().command_buffers(&cmds).signal_semaphores(&signal);
            if is_window {
                submit = submit.wait_semaphores(&wait).wait_dst_stage_mask(&wait_stages);
            }
            d.queue_submit(self.gpu.queue, &[submit], fence).ctx("vkQueueSubmit")?;
        }
        self.egui.finish(slot);
        self.slot = (slot + 1) % FRAMES_IN_FLIGHT;

        // Present.
        if let Target::Window { swapchain: Some(sc), recreate, .. } = &mut self.target {
            let sfn = self.gpu.swapchain_fn.as_ref().unwrap();
            let waits = [sc.render_done[image_index as usize]];
            let swapchains = [sc.handle];
            let indices = [image_index];
            let info =
                avk::PresentInfoKHR::default().wait_semaphores(&waits).swapchains(&swapchains).image_indices(&indices);
            // SAFETY: valid queue/swapchain; the image was acquired this frame.
            match unsafe { sfn.queue_present(self.gpu.queue, &info) } {
                Ok(false) => {}
                Ok(true) | Err(avk::Result::ERROR_OUT_OF_DATE_KHR) => *recreate = true,
                Err(e) => return Err(GfxError::Vk(e, "vkQueuePresentKHR")),
            }
        }

        let rb = if readback {
            // SAFETY: wait for this frame's submission, then read the buffer.
            unsafe { d.wait_for_fences(&[fence], true, u64::MAX) }.ctx("vkWaitForFences")?;
            let buf = self.readback.as_ref().unwrap();
            let n = (extent.width * extent.height * 4) as usize;
            let mut rgba = buf.bytes()[..n].to_vec();
            if matches!(self.format, avk::Format::B8G8R8A8_UNORM | avk::Format::B8G8R8A8_SRGB) {
                for px in rgba.as_chunks_mut::<4>().0 {
                    px.swap(0, 2);
                }
            }
            Some(Readback { width: extent.width, height: extent.height, rgba })
        } else {
            None
        };
        Ok(Outcome::Presented(rb))
    }
}

fn create_render_pass(d: &ash::Device, format: avk::Format, final_layout: avk::ImageLayout) -> Result<avk::RenderPass> {
    let attachment = [avk::AttachmentDescription::default()
        .format(format)
        .samples(avk::SampleCountFlags::TYPE_1)
        .load_op(avk::AttachmentLoadOp::CLEAR)
        .store_op(avk::AttachmentStoreOp::STORE)
        .stencil_load_op(avk::AttachmentLoadOp::DONT_CARE)
        .stencil_store_op(avk::AttachmentStoreOp::DONT_CARE)
        .initial_layout(avk::ImageLayout::UNDEFINED)
        .final_layout(final_layout)];
    let color_ref =
        [avk::AttachmentReference::default().attachment(0).layout(avk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)];
    let subpass = [avk::SubpassDescription::default()
        .pipeline_bind_point(avk::PipelineBindPoint::GRAPHICS)
        .color_attachments(&color_ref)];
    // The dependencies are identical for every final layout: render passes
    // that differ in them are not compatible, and the pipelines are shared
    // between the present pass and the read-back pass.
    let deps = [
        // The acquire semaphore is waited at COLOR_ATTACHMENT_OUTPUT; order
        // the layout transition and the clear after it.
        avk::SubpassDependency::default()
            .src_subpass(avk::SUBPASS_EXTERNAL)
            .dst_subpass(0)
            .src_stage_mask(avk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT)
            .dst_stage_mask(avk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT)
            .src_access_mask(avk::AccessFlags::empty())
            .dst_access_mask(avk::AccessFlags::COLOR_ATTACHMENT_WRITE),
        // Rendering finishes before a read-back copy (harmless when presenting).
        avk::SubpassDependency::default()
            .src_subpass(0)
            .dst_subpass(avk::SUBPASS_EXTERNAL)
            .src_stage_mask(avk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT)
            .dst_stage_mask(avk::PipelineStageFlags::TRANSFER)
            .src_access_mask(avk::AccessFlags::COLOR_ATTACHMENT_WRITE)
            .dst_access_mask(avk::AccessFlags::TRANSFER_READ),
    ];
    let info = avk::RenderPassCreateInfo::default().attachments(&attachment).subpasses(&subpass).dependencies(&deps);
    // SAFETY: valid create info.
    unsafe { d.create_render_pass(&info, None) }.ctx("vkCreateRenderPass")
}

impl Drop for Renderer {
    fn drop(&mut self) {
        let d = self.gpu.device.clone();
        self.gpu.wait_idle();
        // SAFETY: the device is idle; every object below was created by us.
        unsafe {
            for f in self.frames.drain(..) {
                d.destroy_fence(f.fence, None);
                d.destroy_semaphore(f.acquired, None);
                f.staging.destroy(&d);
                f.ubo.destroy(&d);
            }
            if let Some(mut s) = self.signal.take() {
                s.destroy(&d);
            }
            if let Some(b) = self.readback.take() {
                b.destroy(&d);
            }
            self.egui.destroy(&d);
            self.display.destroy(&d);
            if let Some(t) = &mut self.timer {
                t.destroy(&d);
            }
            d.destroy_command_pool(self.cmd_pool, None);
            match &mut self.target {
                Target::Window { surface, swapchain, .. } => {
                    if let Some(mut sc) = swapchain.take() {
                        sc.destroy(&self.gpu);
                    }
                    self.gpu.surface_fn.destroy_surface(*surface, None);
                }
                Target::Offscreen { image, framebuffer } => {
                    d.destroy_framebuffer(*framebuffer, None);
                    let img = std::mem::replace(
                        image,
                        Image {
                            image: avk::Image::null(),
                            memory: avk::DeviceMemory::null(),
                            view: avk::ImageView::null(),
                            width: 0,
                            height: 0,
                        },
                    );
                    img.destroy(&d);
                }
            }
            d.destroy_render_pass(self.render_pass, None);
            d.destroy_render_pass(self.readback_pass, None);
        }
        // `gpu` (device, instance) is dropped last.
    }
}

/// A frame's identity when the caller gives no number: a 64-bit hash of
/// its pixels and width (four lanes, so it costs tens of microseconds).
/// Persistence time of the red and blue phosphors against green's.
const PERSIST_RED: f32 = 1.5;
const PERSIST_BLUE: f32 = 0.6;

/// Mean linear light of a frame (0xAARRGGBB, gamma 2.4), on a coarse grid.
fn mean_light(px: &[u32]) -> f32 {
    let lut: [f32; 256] = std::array::from_fn(|v| (v as f32 / 255.0).powf(2.4));
    let (mut sum, mut n) = (0.0f32, 0u32);
    for &p in px.iter().step_by(7) {
        sum += (lut[(p >> 16 & 0xFF) as usize] + lut[(p >> 8 & 0xFF) as usize] + lut[(p & 0xFF) as usize]) / 3.0;
        n += 1;
    }
    sum / n.max(1) as f32
}

fn frame_hash(px: &[u32], w: u32) -> u64 {
    const K: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut lanes = [K ^ w as u64, K.rotate_left(17), K.rotate_left(31), K.rotate_left(47)];
    let (chunks, rest) = px.as_chunks::<8>();
    for c in chunks {
        for (i, lane) in lanes.iter_mut().enumerate() {
            let v = c[2 * i] as u64 | (c[2 * i + 1] as u64) << 32;
            *lane = (*lane ^ v).wrapping_mul(0x0100_0000_01B3).rotate_left(29);
        }
    }
    let mut h = lanes.iter().fold(px.len() as u64, |h, &l| (h ^ l).wrapping_mul(K).rotate_left(23));
    for &v in rest {
        h = (h ^ v as u64).wrapping_mul(K);
    }
    h ^ (h >> 29)
}

/// View a framebuffer as bytes (little-endian 0xFFRRGGBB = B, G, R, A).
/// A black-and-white TV's view of an ARGB pixel: its brightness (Rec. 601
/// luma, as a black-and-white set shows the composite signal) in all three
/// channels. The Spectrum's eight colours keep their order: black, blue,
/// red, magenta, green, cyan, yellow, white.
pub fn mono_pixel(p: u32) -> u32 {
    let (a, r, g, b) = (p >> 24, (p >> 16) & 0xFF, (p >> 8) & 0xFF, p & 0xFF);
    let y = (299 * r + 587 * g + 114 * b + 500) / 1000;
    (a << 24) | (y << 16) | (y << 8) | y
}

#[cfg(test)]
mod mono_tests {
    use super::mono_pixel;
    #[test]
    fn black_and_white_keeps_the_spectrum_colours_in_brightness_order() {
        // Black, blue, red, magenta, green, cyan, yellow, white (normal).
        let pal = [0xFF00_0000u32, 0xFF00_00D7, 0xFFD7_0000, 0xFFD7_00D7, 0xFF00_D700, 0xFF00_D7D7, 0xFFD7_D700, 0xFFD7_D7D7];
        let y: Vec<u32> = pal.iter().map(|&p| mono_pixel(p) & 0xFF).collect();
        assert!(y.windows(2).all(|w| w[0] < w[1]), "{y:?}");
        for &p in &pal {
            let m = mono_pixel(p);
            assert_eq!(m >> 24, 0xFF, "alpha kept");
            assert!((m >> 16) & 0xFF == m & 0xFF && (m >> 8) & 0xFF == m & 0xFF, "grey");
        }
        assert_eq!(mono_pixel(0xFFFF_FFFF), 0xFFFF_FFFF);
        assert_eq!(mono_pixel(0xFF00_0000), 0xFF00_0000);
    }
}

pub fn fb_bytes(px: &[u32]) -> &[u8] {
    // SAFETY: any u32 slice is a valid byte slice of four times the length.
    unsafe { std::slice::from_raw_parts(px.as_ptr() as *const u8, std::mem::size_of_val(px)) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letterbox_fits_and_centres() {
        // 3x the full frame, square pixels: exact.
        assert_eq!(letterbox(1056, 888, 352, 296, 1.0, true), (0, 0, 1056, 888));
        // Wider window: pillarbox.
        let (x, y, w, h) = letterbox(1920, 1080, 352, 296, 1.0, false);
        assert_eq!((y, h), (0, 1080));
        assert_eq!(x as u32 * 2 + w, 1920);
        // Integer scaling picks the largest multiple that fits.
        assert_eq!(letterbox(1920, 1080, 320, 256, 1.0, true), (320, 28, 1280, 1024));
        // Aspect correction widens the picture.
        let (_, _, w, h) = letterbox(2000, 888, 352, 296, 1.0536, true);
        assert_eq!(h, 888);
        assert_eq!(w, (352.0f64 * 3.0 * 1.0536f32 as f64).round() as u32);
        // Tiny windows still get a picture.
        let (_, _, w, h) = letterbox(10, 10, 352, 296, 1.0, true);
        assert!(w >= 1 && h >= 1 && w <= 10 && h <= 10);
    }

    fn settings(par: f32, integer: bool) -> DisplaySettings {
        DisplaySettings {
            filter: Filter::Sharp,
            mono: false,
            crop: crate::config::Border::Full.crop(),
            pixel_aspect: par,
            integer_scaling: integer,
            crt: CrtCfg::default(),
            pal: PalCfg::default(),
            motion: Default::default(),
            signal: Default::default(),
            bezel: None,
            model: zx::Model::Spectrum48k,
        }
    }

    /// The studio at 4K and 120 %: the docks take the edges, the picture
    /// is letterboxed inside the central rectangle (in physical pixels),
    /// and the window <-> framebuffer mapping uses that same rectangle.
    #[test]
    fn picture_inside_the_central_area() {
        let ppp = 1.2;
        let (win_w, win_h) = (3840u32, 2160u32);
        // Menu 24 pt, status bar 26 pt, left dock 330 pt, right 470 pt,
        // bottom 280 pt (as egui lays them out, in points).
        let screen = egui::vec2(win_w as f32 / ppp, win_h as f32 / ppp);
        let central =
            egui::Rect::from_min_max(egui::pos2(330.0, 24.0), egui::pos2(screen.x - 470.0, screen.y - 26.0 - 280.0));
        let area = PxRect::from_points(central, ppp);
        assert_eq!((area.x, area.y), (396, 29));
        assert_eq!(area.x + area.w as i32, ((screen.x - 470.0) * ppp).round() as i32);
        for (par, integer) in [(1.0, false), (pal_pixel_aspect(zx::Model::Spectrum48k), false), (1.0, true)] {
            let ds = settings(par, integer);
            let pic = letterbox_in(area, &ds);
            // Inside the area, centred, with the picture's shape.
            assert!(pic.x >= area.x && pic.y >= area.y, "{pic:?} in {area:?}");
            assert!(pic.x + pic.w as i32 <= area.x + area.w as i32 && pic.y + pic.h as i32 <= area.y + area.h as i32);
            let (gap_l, gap_r) = (pic.x - area.x, area.x + area.w as i32 - pic.x - pic.w as i32);
            let (gap_t, gap_b) = (pic.y - area.y, area.y + area.h as i32 - pic.y - pic.h as i32);
            assert!((gap_l - gap_r).abs() <= 1 && (gap_t - gap_b).abs() <= 1, "{pic:?} not centred in {area:?}");
            let shape = pic.w as f64 / pic.h as f64;
            let want = 352.0 * par as f64 / 296.0;
            assert!((shape - want).abs() < 0.01, "{shape} vs {want}");
            // The picture's corners and centre map to the framebuffer's.
            let crop = ds.crop;
            let (x, y) = window_to_framebuffer(pic.x as f64, pic.y as f64, pic, crop);
            assert_eq!((x, y), (0.0, 0.0));
            let (x, y) = window_to_framebuffer((pic.x + pic.w as i32) as f64, (pic.y + pic.h as i32) as f64, pic, crop);
            assert!((x - 352.0).abs() < 1e-9 && (y - 296.0).abs() < 1e-9);
            let (x, y) =
                window_to_framebuffer(pic.x as f64 + pic.w as f64 / 2.0, pic.y as f64 + pic.h as f64 / 2.0, pic, crop);
            assert!((x - 176.0).abs() < 1e-9 && (y - 148.0).abs() < 1e-9);
            // In points (what egui overlays use) and back: the same pixels.
            assert_eq!(PxRect::from_points(pic.to_points(ppp), ppp), pic);
            assert!(pic.contains(pic.x as f64, pic.y as f64) && !pic.contains(area.x as f64 - 1.0, pic.y as f64));
        }
        // No area (play mode): the whole window, as before.
        let ds = settings(1.0, false);
        let pic = letterbox_in(PxRect::full(win_w, win_h), &ds);
        let (x, y, w, h) = letterbox(win_w, win_h, 352, 296, 1.0, false);
        assert_eq!((pic.x, pic.y, pic.w, pic.h), (x, y, w, h));
        // A rectangle partly off the target is clipped to it.
        assert_eq!(PxRect { x: -5, y: 10, w: 20, h: 3000 }.clamp_to(100, 200), PxRect { x: 0, y: 10, w: 15, h: 190 });
    }
}
