//! The emulator display, in passes (CRT.md section 11):
//!
//! - per new emulated frame, at signal resolution, into offscreen images:
//!   P1 signal (decode to linear light), then later P2 history and P3
//!   halation;
//! - per present, at output resolution, one pass into the target: Sharp,
//!   Smooth or the tube.
//!
//! Every pass uses one descriptor set layout (`shaders/tv.glsl`) and the
//! same push constants (`shaders/common.glsl`). Each frame in flight owns
//! one descriptor set per pass and its own parameter buffer; the signal
//! images are single and updated in submission order on the one queue.

use ash::vk;

use super::shaders::{self, PipelineDesc};
use super::vk::{Buffer, Gpu, Image, Result, VkCtx, barrier};
use crate::config::Filter;

/// Decoded pictures: linear light needs more than 8 bits.
pub const SIG_FORMAT: vk::Format = vk::Format::R16G16B16A16_SFLOAT;
/// The emulator's frames as uploaded.
pub const RAW_FORMAT: vk::Format = vk::Format::B8G8R8A8_UNORM;
/// Raw frames kept (flicker detection looks three frames back).
pub const RAW_RING: usize = 4;
/// Decoded frames kept (flicker blending averages up to three).
pub const SIG_RING: usize = 3;

/// Push constants of `shaders/common.glsl` (`Params`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DisplayPush {
    pub src: [f32; 4],
    pub sizes: [f32; 4],
    pub origin: [f32; 4],
    pub crt: [f32; 4],
    pub crt2: [f32; 4],
    /// The present shaders' motion (`motion::push`; zeros elsewhere).
    pub motion: [f32; 4],
}

impl DisplayPush {
    pub fn as_bytes(&self) -> &[u8] {
        // SAFETY: repr(C) struct of f32s, no padding.
        unsafe { std::slice::from_raw_parts(self as *const Self as *const u8, std::mem::size_of::<Self>()) }
    }
}

/// The parameters every pass reads (`Tv` in `shaders/tv.glsl`; std140,
/// so vec4s only).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TvParams {
    /// x: samples per framebuffer texel in `vis`, yz: vis size, w: the
    /// tube's horizontal reconstruction (0 bilinear, 1 sharp RGB edge).
    pub sig: [f32; 4],
    /// x: signal path (0 RGB, 1 PAL TV), y: emulated frame (mod 4096),
    /// z: PAL colour bleed, w: PAL RF.
    pub path: [f32; 4],
    /// x: flicker blending (0 off, 1 auto, 2 always), y: 1 = `vis`
    /// gamma-encoded, z: frames in the history, w: raw texels to check on
    /// each side.
    pub hist: [f32; 4],
    /// xyz: per-channel trail decay for this update, w: persistence.
    pub persist: [f32; 4],
    /// The TV's controls: x brightness, y contrast, z saturation, w the
    /// tube's gamma.
    pub ctl: [f32; 4],
    /// The mask: x triads per picture height (0 the older mask), y layout
    /// (0 RGB, 1 BGR, 2 mono), z policy (1 keep the brightness), w damper
    /// wires.
    pub mask: [f32; 4],
    /// The beam: x, y its width (sigma, in lines) for dark and bright
    /// colours, z 1 = integrated over each output pixel (even scanlines).
    pub beam: [f32; 4],
    /// Light: x halation, y its radius (Spectrum pixels), z glow mode (1
    /// spreads light), w the raster's scale (raster bloom; 1 = none).
    pub light: [f32; 4],
    /// Geometry and room: x shape (1 cylindrical), y corner radius, z
    /// overscan (share per side), w ambient light.
    pub geom: [f32; 4],
    /// Convergence: x fixed, y towards the edges (Spectrum pixels).
    pub conv: [f32; 4],
    /// The PAL subcarrier, decoder, aerial, levels and the decoder's
    /// kernel (`composite.rs`).
    pub comp: [f32; 4],
    pub dec: [f32; 4],
    pub rf: [f32; 4],
    pub lev: [f32; 4],
    pub ker: [f32; 4],
    pub taps: [[f32; 4]; 2 * super::composite::MAX_TAPS + 1],
}

impl TvParams {
    pub fn as_bytes(&self) -> &[u8] {
        // SAFETY: repr(C) struct of f32 arrays, no padding.
        unsafe { std::slice::from_raw_parts(self as *const Self as *const u8, std::mem::size_of::<Self>()) }
    }
}

/// The passes; each frame in flight has one descriptor set per pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pass {
    /// Sharp, Smooth or the tube, into the target.
    Present = 0,
    /// P1.
    Signal = 1,
    /// P2.
    History = 2,
    /// P2a: flicker detection.
    Detect = 3,
    /// P3: halation, reduced 2x and blurred horizontally, then vertically.
    HaloH = 4,
    HaloV = 5,
    /// P1a and P1b: the PAL signal with a modelled subcarrier, encoded,
    /// then decoded line by line (composite.frag).
    Encode = 6,
    Decode = 7,
}
pub const PASSES: usize = 8;

/// What a pass's descriptor set points at (None: not used by the pass).
#[derive(Default)]
pub struct Bindings {
    pub tex: Option<vk::ImageView>,
    pub ubo: Option<vk::Buffer>,
    pub raw: Option<[vk::ImageView; RAW_RING]>,
    pub sig: Option<[vk::ImageView; SIG_RING]>,
    pub trail: Option<vk::ImageView>,
    pub vis: Option<vk::ImageView>,
    pub halo: Option<vk::ImageView>,
    pub flick: Option<vk::ImageView>,
}

pub struct DisplayPipeline {
    pub set_layout: vk::DescriptorSetLayout,
    pub layout: vk::PipelineLayout,
    /// Sharp, Smooth, tube (into the target's render pass).
    present: [vk::Pipeline; 3],
    /// Offscreen render passes with one and two RGBA16F colour attachments.
    pub rp_one: vk::RenderPass,
    pub rp_two: vk::RenderPass,
    signal: vk::Pipeline,
    history: vk::Pipeline,
    detect: vk::Pipeline,
    halo: vk::Pipeline,
    composite: vk::Pipeline,
    /// The bezel (D12), blended over the target after the picture.
    pub bezel: vk::Pipeline,
    pub sampler: vk::Sampler,
    pool: vk::DescriptorPool,
}

impl DisplayPipeline {
    /// `slots`: frames in flight (each gets one set per pass).
    pub fn new(gpu: &Gpu, render_pass: vk::RenderPass, slots: u32) -> Result<DisplayPipeline> {
        let mut me = DisplayPipeline {
            set_layout: vk::DescriptorSetLayout::null(),
            layout: vk::PipelineLayout::null(),
            present: [vk::Pipeline::null(); 3],
            rp_one: vk::RenderPass::null(),
            rp_two: vk::RenderPass::null(),
            signal: vk::Pipeline::null(),
            history: vk::Pipeline::null(),
            detect: vk::Pipeline::null(),
            halo: vk::Pipeline::null(),
            composite: vk::Pipeline::null(),
            bezel: vk::Pipeline::null(),
            sampler: vk::Sampler::null(),
            pool: vk::DescriptorPool::null(),
        };
        // SAFETY: valid create infos; partially created objects are destroyed
        // through `destroy` (null handles are ignored by Vulkan).
        let r = unsafe { me.init(gpu, render_pass, slots) };
        if let Err(e) = r {
            me.destroy(&gpu.device);
            return Err(e);
        }
        Ok(me)
    }

    unsafe fn init(&mut self, gpu: &Gpu, render_pass: vk::RenderPass, slots: u32) -> Result<()> {
        let d = &gpu.device;
        let frag = vk::ShaderStageFlags::FRAGMENT;
        let cis = vk::DescriptorType::COMBINED_IMAGE_SAMPLER;
        // SAFETY: see `new`.
        unsafe {
            let bindings = [
                vk::DescriptorSetLayoutBinding::default().binding(0).descriptor_type(cis).descriptor_count(1).stage_flags(frag),
                vk::DescriptorSetLayoutBinding::default()
                    .binding(1)
                    .descriptor_type(vk::DescriptorType::UNIFORM_BUFFER)
                    .descriptor_count(1)
                    .stage_flags(frag),
                vk::DescriptorSetLayoutBinding::default()
                    .binding(2)
                    .descriptor_type(cis)
                    .descriptor_count(RAW_RING as u32)
                    .stage_flags(frag),
                vk::DescriptorSetLayoutBinding::default()
                    .binding(3)
                    .descriptor_type(cis)
                    .descriptor_count(SIG_RING as u32)
                    .stage_flags(frag),
                vk::DescriptorSetLayoutBinding::default().binding(4).descriptor_type(cis).descriptor_count(1).stage_flags(frag),
                vk::DescriptorSetLayoutBinding::default().binding(5).descriptor_type(cis).descriptor_count(1).stage_flags(frag),
                vk::DescriptorSetLayoutBinding::default().binding(6).descriptor_type(cis).descriptor_count(1).stage_flags(frag),
                vk::DescriptorSetLayoutBinding::default().binding(7).descriptor_type(cis).descriptor_count(1).stage_flags(frag),
            ];
            self.set_layout = d
                .create_descriptor_set_layout(&vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings), None)
                .ctx("display set layout")?;
            let push = [vk::PushConstantRange::default()
                .stage_flags(frag)
                .offset(0)
                .size(std::mem::size_of::<DisplayPush>() as u32)];
            let set_layouts = [self.set_layout];
            self.layout = d
                .create_pipeline_layout(
                    &vk::PipelineLayoutCreateInfo::default().set_layouts(&set_layouts).push_constant_ranges(&push),
                    None,
                )
                .ctx("display pipeline layout")?;
            let sampler_info = vk::SamplerCreateInfo::default()
                .mag_filter(vk::Filter::LINEAR)
                .min_filter(vk::Filter::LINEAR)
                .mipmap_mode(vk::SamplerMipmapMode::NEAREST)
                .address_mode_u(vk::SamplerAddressMode::CLAMP_TO_EDGE)
                .address_mode_v(vk::SamplerAddressMode::CLAMP_TO_EDGE)
                .address_mode_w(vk::SamplerAddressMode::CLAMP_TO_EDGE)
                .max_lod(0.0);
            self.sampler = d.create_sampler(&sampler_info, None).ctx("display sampler")?;
            let sets = slots * PASSES as u32;
            let images_per_set = 1 + RAW_RING + SIG_RING + 4;
            let sizes = [
                vk::DescriptorPoolSize::default().ty(cis).descriptor_count(sets * images_per_set as u32),
                vk::DescriptorPoolSize::default().ty(vk::DescriptorType::UNIFORM_BUFFER).descriptor_count(sets),
            ];
            self.pool = d
                .create_descriptor_pool(
                    &vk::DescriptorPoolCreateInfo::default().max_sets(sets).pool_sizes(&sizes),
                    None,
                )
                .ctx("display descriptor pool")?;
            self.rp_one = offscreen_pass(d, 1)?;
            self.rp_two = offscreen_pass(d, 2)?;

            let vert = shaders::module(d, shaders::FULLSCREEN_VERT)?;
            let mut result = Ok(());
            let jobs: [(&[u8], vk::RenderPass, u32); 9] = [
                (shaders::SHARP_FRAG, render_pass, 1),
                (shaders::SMOOTH_FRAG, render_pass, 1),
                (shaders::TUBE_FRAG, render_pass, 1),
                (shaders::SIGNAL_FRAG, self.rp_one, 1),
                (shaders::HISTORY_FRAG, self.rp_two, 2),
                (shaders::DETECT_FRAG, self.rp_one, 1),
                (shaders::HALO_FRAG, self.rp_one, 1),
                (shaders::COMPOSITE_FRAG, self.rp_one, 1),
                (shaders::BEZEL_FRAG, render_pass, 1),
            ];
            for (i, (frag_spv, rp, targets)) in jobs.into_iter().enumerate() {
                let frag = match shaders::module(d, frag_spv) {
                    Ok(f) => f,
                    Err(e) => {
                        result = Err(e);
                        break;
                    }
                };
                let p = shaders::pipeline(
                    d,
                    &PipelineDesc {
                        vert,
                        frag,
                        layout: self.layout,
                        render_pass: rp,
                        bindings: &[],
                        attributes: &[],
                        blend: i == 8,
                        targets,
                    },
                );
                d.destroy_shader_module(frag, None);
                match p {
                    Ok(p) if i < 3 => self.present[i] = p,
                    Ok(p) if i == 3 => self.signal = p,
                    Ok(p) if i == 4 => self.history = p,
                    Ok(p) if i == 5 => self.detect = p,
                    Ok(p) if i == 6 => self.halo = p,
                    Ok(p) if i == 7 => self.composite = p,
                    Ok(p) => self.bezel = p,
                    Err(e) => {
                        result = Err(e);
                        break;
                    }
                }
            }
            d.destroy_shader_module(vert, None);
            result
        }
    }

    /// The output pass's pipeline for a filter.
    pub fn present_pipeline(&self, f: Filter) -> vk::Pipeline {
        self.present[match f {
            Filter::Sharp => 0,
            Filter::Smooth => 1,
            Filter::Crt | Filter::Pal => 2,
        }]
    }

    pub fn pass_pipeline(&self, p: Pass) -> vk::Pipeline {
        match p {
            Pass::Signal => self.signal,
            Pass::History => self.history,
            Pass::Detect => self.detect,
            Pass::HaloH | Pass::HaloV => self.halo,
            Pass::Encode | Pass::Decode => self.composite,
            Pass::Present => vk::Pipeline::null(),
        }
    }

    /// One descriptor set per pass, for one frame in flight.
    pub fn alloc_sets(&self, gpu: &Gpu) -> Result<[vk::DescriptorSet; PASSES]> {
        let layouts = [self.set_layout; PASSES];
        // SAFETY: the pool has room for PASSES sets per frame in flight.
        let v = unsafe {
            gpu.device.allocate_descriptor_sets(
                &vk::DescriptorSetAllocateInfo::default().descriptor_pool(self.pool).set_layouts(&layouts),
            )
        }
        .ctx("display descriptor sets")?;
        let mut sets = [vk::DescriptorSet::null(); PASSES];
        sets.copy_from_slice(&v);
        Ok(sets)
    }

    /// Point a set at images (its frame's previous submission has completed).
    pub fn write_set(&self, gpu: &Gpu, set: vk::DescriptorSet, b: &Bindings) {
        let info = |v: vk::ImageView| {
            vk::DescriptorImageInfo::default()
                .sampler(self.sampler)
                .image_view(v)
                .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
        };
        let one = |v: Option<vk::ImageView>| v.map(|v| vec![info(v)]);
        let images: [(u32, Option<Vec<vk::DescriptorImageInfo>>); 7] = [
            (0, one(b.tex)),
            (2, b.raw.map(|r| r.iter().map(|&v| info(v)).collect())),
            (3, b.sig.map(|r| r.iter().map(|&v| info(v)).collect())),
            (4, one(b.trail)),
            (5, one(b.vis)),
            (6, one(b.halo)),
            (7, one(b.flick)),
        ];
        let ubo = b.ubo.map(|buf| [vk::DescriptorBufferInfo::default().buffer(buf).offset(0).range(vk::WHOLE_SIZE)]);
        let mut writes = Vec::new();
        for (binding, list) in &images {
            if let Some(list) = list {
                writes.push(
                    vk::WriteDescriptorSet::default()
                        .dst_set(set)
                        .dst_binding(*binding)
                        .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                        .image_info(list),
                );
            }
        }
        if let Some(ubo) = &ubo {
            writes.push(
                vk::WriteDescriptorSet::default()
                    .dst_set(set)
                    .dst_binding(1)
                    .descriptor_type(vk::DescriptorType::UNIFORM_BUFFER)
                    .buffer_info(ubo),
            );
        }
        // SAFETY: the set is not in use by any pending command buffer.
        unsafe { gpu.device.update_descriptor_sets(&writes, &[]) };
    }

    pub fn destroy(&mut self, d: &ash::Device) {
        // SAFETY: the device is idle.
        unsafe {
            for p in self.present.into_iter().chain([self.signal, self.history, self.detect, self.halo, self.composite, self.bezel]) {
                d.destroy_pipeline(p, None);
            }
            d.destroy_render_pass(self.rp_one, None);
            d.destroy_render_pass(self.rp_two, None);
            d.destroy_pipeline_layout(self.layout, None);
            d.destroy_descriptor_pool(self.pool, None);
            d.destroy_sampler(self.sampler, None);
            d.destroy_descriptor_set_layout(self.set_layout, None);
        }
        self.present = [vk::Pipeline::null(); 3];
        self.signal = vk::Pipeline::null();
        self.history = vk::Pipeline::null();
        self.detect = vk::Pipeline::null();
        self.halo = vk::Pipeline::null();
        self.composite = vk::Pipeline::null();
        self.rp_one = vk::RenderPass::null();
        self.rp_two = vk::RenderPass::null();
        self.layout = vk::PipelineLayout::null();
        self.pool = vk::DescriptorPool::null();
        self.sampler = vk::Sampler::null();
        self.set_layout = vk::DescriptorSetLayout::null();
    }
}

/// An offscreen render pass with `n` RGBA16F colour attachments whose old
/// contents are discarded, left ready for sampling.
fn offscreen_pass(d: &ash::Device, n: usize) -> Result<vk::RenderPass> {
    let attachment = vk::AttachmentDescription::default()
        .format(SIG_FORMAT)
        .samples(vk::SampleCountFlags::TYPE_1)
        .load_op(vk::AttachmentLoadOp::DONT_CARE)
        .store_op(vk::AttachmentStoreOp::STORE)
        .stencil_load_op(vk::AttachmentLoadOp::DONT_CARE)
        .stencil_store_op(vk::AttachmentStoreOp::DONT_CARE)
        .initial_layout(vk::ImageLayout::UNDEFINED)
        .final_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL);
    let attachments = vec![attachment; n];
    let refs: Vec<_> = (0..n as u32)
        .map(|i| vk::AttachmentReference::default().attachment(i).layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL))
        .collect();
    let subpass =
        [vk::SubpassDescription::default().pipeline_bind_point(vk::PipelineBindPoint::GRAPHICS).color_attachments(&refs)];
    let deps = [
        // Earlier reads (the last present's tube), clears and writes finish
        // before this pass overwrites the image.
        vk::SubpassDependency::default()
            .src_subpass(vk::SUBPASS_EXTERNAL)
            .dst_subpass(0)
            .src_stage_mask(
                vk::PipelineStageFlags::FRAGMENT_SHADER
                    | vk::PipelineStageFlags::TRANSFER
                    | vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
            )
            .dst_stage_mask(vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT)
            .src_access_mask(
                vk::AccessFlags::SHADER_READ | vk::AccessFlags::TRANSFER_WRITE | vk::AccessFlags::COLOR_ATTACHMENT_WRITE,
            )
            .dst_access_mask(vk::AccessFlags::COLOR_ATTACHMENT_WRITE),
        // Later passes sample what this one wrote.
        vk::SubpassDependency::default()
            .src_subpass(0)
            .dst_subpass(vk::SUBPASS_EXTERNAL)
            .src_stage_mask(vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT)
            .dst_stage_mask(vk::PipelineStageFlags::FRAGMENT_SHADER)
            .src_access_mask(vk::AccessFlags::COLOR_ATTACHMENT_WRITE)
            .dst_access_mask(vk::AccessFlags::SHADER_READ),
    ];
    let info = vk::RenderPassCreateInfo::default().attachments(&attachments).subpasses(&subpass).dependencies(&deps);
    // SAFETY: valid create info.
    unsafe { d.create_render_pass(&info, None) }.ctx("offscreen render pass")
}

/// The signal-side images for one framebuffer size and signal width.
pub struct SignalImages {
    pub fb: (u32, u32),
    /// Width of the decoded images (`vis`, `sig`).
    pub vis_w: u32,
    raw: Vec<Image>,
    raw_head: usize,
    /// The decoded ring: 3 deep with frame history, else 1.
    sig: Vec<Image>,
    sig_head: usize,
    sig_fb: Vec<vk::Framebuffer>,
    /// With frame history: what the tube shows, and the trail (ping-pong).
    vis: Vec<Image>,
    trail: Vec<Image>,
    trail_in: usize,
    /// (vis, trail[i]) for i = 0, 1.
    hist_fb: Vec<vk::Framebuffer>,
    /// Flicker state per raw texel (ping-pong with the trail).
    flick: Vec<Image>,
    flick_fb: Vec<vk::Framebuffer>,
    /// Halation at half the framebuffer's size: [horizontal, final].
    halo: Vec<Image>,
    halo_fb: Vec<vk::Framebuffer>,
    /// The modelled PAL signal: [encoded, decoded], 4 samples per
    /// Spectrum pixel.
    comp: Vec<Image>,
    comp_fb: Vec<vk::Framebuffer>,
    /// Not yet cleared: the next command buffer clears them.
    fresh_raw: bool,
    fresh_sig: bool,
    /// New frames uploaded since the images were made (or the history
    /// was cleared).
    pub frames: u64,
}

impl SignalImages {
    pub fn new(gpu: &Gpu, dp: &DisplayPipeline, fb: (u32, u32), vis_w: u32, history: bool) -> Result<SignalImages> {
        let mut me = SignalImages {
            fb,
            vis_w,
            raw: Vec::new(),
            raw_head: 0,
            sig: Vec::new(),
            sig_head: 0,
            sig_fb: Vec::new(),
            vis: Vec::new(),
            trail: Vec::new(),
            trail_in: 0,
            hist_fb: Vec::new(),
            flick: Vec::new(),
            flick_fb: Vec::new(),
            halo: Vec::new(),
            halo_fb: Vec::new(),
            comp: Vec::new(),
            comp_fb: Vec::new(),
            fresh_raw: true,
            fresh_sig: true,
            frames: 0,
        };
        let r = me.create_raw(gpu).and_then(|_| me.create_sig(gpu, dp, history));
        if let Err(e) = r {
            me.destroy(&gpu.device);
            return Err(e);
        }
        Ok(me)
    }

    fn create_raw(&mut self, gpu: &Gpu) -> Result<()> {
        let (w, h) = self.fb;
        for _ in 0..RAW_RING {
            self.raw.push(gpu.create_image(
                w,
                h,
                RAW_FORMAT,
                vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST,
            )?);
        }
        Ok(())
    }

    fn create_sig(&mut self, gpu: &Gpu, dp: &DisplayPipeline, history: bool) -> Result<()> {
        let size = (self.vis_w, self.fb.1);
        let target = vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST;
        let image = || gpu.create_image(size.0, size.1, SIG_FORMAT, target);
        for _ in 0..if history { SIG_RING } else { 1 } {
            let img = image()?;
            self.sig_fb.push(framebuffer(gpu, dp.rp_one, &[img.view], size)?);
            self.sig.push(img);
        }
        if history {
            self.vis.push(image()?);
            for _ in 0..2 {
                self.trail.push(image()?);
            }
            for t in &self.trail {
                self.hist_fb.push(framebuffer(gpu, dp.rp_two, &[self.vis[0].view, t.view], size)?);
            }
            for _ in 0..2 {
                let img = gpu.create_image(self.fb.0, self.fb.1, SIG_FORMAT, target)?;
                self.flick_fb.push(framebuffer(gpu, dp.rp_one, &[img.view], self.fb)?);
                self.flick.push(img);
            }
        }
        let half = self.halo_size();
        for _ in 0..2 {
            let img = gpu.create_image(half.0, half.1, SIG_FORMAT, target)?;
            self.halo_fb.push(framebuffer(gpu, dp.rp_one, &[img.view], half)?);
            self.halo.push(img);
        }
        let comp = self.comp_size();
        for _ in 0..2 {
            let img = gpu.create_image(comp.0, comp.1, SIG_FORMAT, target)?;
            self.comp_fb.push(framebuffer(gpu, dp.rp_one, &[img.view], comp)?);
            self.comp.push(img);
        }
        Ok(())
    }

    /// The modelled PAL signal's size: 4 samples per Spectrum pixel.
    pub fn comp_size(&self) -> (u32, u32) {
        (super::FB_W * super::composite::SAMPLES, self.fb.1)
    }

    /// The encoded and decoded PAL signal, and their framebuffers.
    pub fn comp_views(&self) -> [vk::ImageView; 2] {
        [self.comp[0].view, self.comp[1].view]
    }

    pub fn comp_targets(&self) -> [vk::Framebuffer; 2] {
        [self.comp_fb[0], self.comp_fb[1]]
    }

    pub fn halo_size(&self) -> (u32, u32) {
        (self.fb.0.div_ceil(2), self.fb.1.div_ceil(2))
    }

    /// The halation images (horizontal pass, final) and their framebuffers.
    pub fn halo_views(&self) -> [vk::ImageView; 2] {
        [self.halo[0].view, self.halo[1].view]
    }

    pub fn halo_targets(&self) -> [vk::Framebuffer; 2] {
        [self.halo_fb[0], self.halo_fb[1]]
    }

    /// Frame history images exist.
    pub fn history(&self) -> bool {
        !self.vis.is_empty()
    }

    /// Another signal width or history setting (the filter changed): new
    /// decoded images; the raw frames stay. The caller has waited for the
    /// device to be idle.
    pub fn set_sig(&mut self, gpu: &Gpu, dp: &DisplayPipeline, vis_w: u32, history: bool) -> Result<()> {
        self.destroy_sig(&gpu.device);
        self.vis_w = vis_w;
        self.fresh_sig = true;
        self.sig_head = 0;
        self.trail_in = 0;
        self.create_sig(gpu, dp, history)
    }

    /// The decoded images were (re)made and hold nothing yet.
    pub fn sig_fresh(&self) -> bool {
        self.fresh_sig
    }

    /// The raw frames, newest first.
    pub fn raw_views(&self) -> [vk::ImageView; RAW_RING] {
        std::array::from_fn(|k| self.raw[(self.raw_head + RAW_RING - k) % RAW_RING].view)
    }

    /// The decoded frames, newest first (the newest repeated when the ring
    /// is 1 deep).
    pub fn sig_views(&self) -> [vk::ImageView; SIG_RING] {
        let n = self.sig.len();
        std::array::from_fn(|k| self.sig[(self.sig_head + n * SIG_RING - k) % n].view)
    }

    /// What the tube (or Sharp and Smooth) shows: the history's output, or
    /// the newest decoded frame.
    pub fn vis_view(&self) -> vk::ImageView {
        self.vis.first().map_or_else(|| self.sig_views()[0], |v| v.view)
    }

    /// The trail P2 reads.
    pub fn trail_view(&self) -> vk::ImageView {
        self.trail[self.trail_in].view
    }

    /// The flicker state P2a reads, and the one it writes (which P2 reads).
    pub fn flick_views(&self) -> (vk::ImageView, vk::ImageView) {
        (self.flick[self.trail_in].view, self.flick[1 - self.trail_in].view)
    }

    pub fn flick_target(&self) -> vk::Framebuffer {
        self.flick_fb[1 - self.trail_in]
    }

    /// The framebuffer P2 writes (vis and the other trail); `advance`
    /// (a new frame) makes the written trail and flicker state the ones
    /// read next time.
    pub fn hist_target(&mut self, advance: bool) -> vk::Framebuffer {
        let out = 1 - self.trail_in;
        let fb = self.hist_fb[out];
        if advance {
            self.trail_in = out;
        }
        fb
    }

    /// The history restarts (a jump in the picture).
    pub fn restart(&mut self) {
        self.frames = 0;
    }

    /// Record the first clear of every image (they start undefined, and
    /// history passes read frames that were never written).
    pub fn record_init(&mut self, d: &ash::Device, cmd: vk::CommandBuffer) {
        let raw = std::mem::take(&mut self.fresh_raw);
        let sig = std::mem::take(&mut self.fresh_sig);
        let black = vk::ClearColorValue { float32: [0.0, 0.0, 0.0, 1.0] };
        let decoded = self.sig.iter().chain(&self.vis).chain(&self.trail).chain(&self.flick).chain(&self.halo).chain(&self.comp);
        let images = self.raw.iter().filter(|_| raw).chain(decoded.filter(|_| sig));
        for img in images {
            barrier(
                d,
                cmd,
                img.image,
                (vk::ImageLayout::UNDEFINED, vk::AccessFlags::empty(), vk::PipelineStageFlags::TOP_OF_PIPE),
                (vk::ImageLayout::TRANSFER_DST_OPTIMAL, vk::AccessFlags::TRANSFER_WRITE, vk::PipelineStageFlags::TRANSFER),
            );
            // SAFETY: recording outside a render pass.
            unsafe {
                d.cmd_clear_color_image(
                    cmd,
                    img.image,
                    vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                    &black,
                    &[super::vk::COLOR_RANGE],
                );
            }
            barrier(
                d,
                cmd,
                img.image,
                (vk::ImageLayout::TRANSFER_DST_OPTIMAL, vk::AccessFlags::TRANSFER_WRITE, vk::PipelineStageFlags::TRANSFER),
                (
                    vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                    vk::AccessFlags::SHADER_READ,
                    vk::PipelineStageFlags::FRAGMENT_SHADER,
                ),
            );
        }
    }

    /// Record the upload of a new frame from `staging` into the next raw
    /// image, which becomes the newest.
    pub fn record_upload(&mut self, d: &ash::Device, cmd: vk::CommandBuffer, staging: &Buffer) {
        self.raw_head = (self.raw_head + 1) % RAW_RING;
        self.frames += 1;
        let img = &self.raw[self.raw_head];
        let (w, h) = self.fb;
        barrier(
            d,
            cmd,
            img.image,
            (
                vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                vk::AccessFlags::SHADER_READ,
                vk::PipelineStageFlags::FRAGMENT_SHADER,
            ),
            (vk::ImageLayout::TRANSFER_DST_OPTIMAL, vk::AccessFlags::TRANSFER_WRITE, vk::PipelineStageFlags::TRANSFER),
        );
        let region = vk::BufferImageCopy::default()
            .buffer_row_length(w)
            .buffer_image_height(h)
            .image_subresource(vk::ImageSubresourceLayers {
                aspect_mask: vk::ImageAspectFlags::COLOR,
                mip_level: 0,
                base_array_layer: 0,
                layer_count: 1,
            })
            .image_extent(vk::Extent3D { width: w, height: h, depth: 1 });
        // SAFETY: recording outside a render pass; the staging buffer holds
        // a w x h frame.
        unsafe {
            d.cmd_copy_buffer_to_image(cmd, staging.buffer, img.image, vk::ImageLayout::TRANSFER_DST_OPTIMAL, &[region]);
        }
        barrier(
            d,
            cmd,
            img.image,
            (vk::ImageLayout::TRANSFER_DST_OPTIMAL, vk::AccessFlags::TRANSFER_WRITE, vk::PipelineStageFlags::TRANSFER),
            (
                vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                vk::AccessFlags::SHADER_READ,
                vk::PipelineStageFlags::FRAGMENT_SHADER,
            ),
        );
    }

    /// The decoded image P1 writes: the next one for a new frame, else the
    /// newest again (a setting changed).
    pub fn sig_target(&mut self, new_frame: bool) -> vk::Framebuffer {
        if new_frame {
            self.sig_head = (self.sig_head + 1) % self.sig.len();
        }
        self.sig_fb[self.sig_head]
    }

    pub fn sig_size(&self) -> (u32, u32) {
        (self.vis_w, self.fb.1)
    }

    fn destroy_sig(&mut self, d: &ash::Device) {
        // SAFETY: the caller has waited for the device to be idle.
        unsafe {
            let fbs = self.sig_fb.drain(..).chain(self.hist_fb.drain(..)).chain(self.flick_fb.drain(..));
            for f in fbs.chain(self.halo_fb.drain(..)).chain(self.comp_fb.drain(..)) {
                d.destroy_framebuffer(f, None);
            }
        }
        let decoded = self.sig.drain(..).chain(self.vis.drain(..)).chain(self.trail.drain(..));
        for img in decoded.chain(self.flick.drain(..)).chain(self.halo.drain(..)).chain(self.comp.drain(..)) {
            img.destroy(d);
        }
    }

    pub fn destroy(&mut self, d: &ash::Device) {
        self.destroy_sig(d);
        for img in self.raw.drain(..) {
            img.destroy(d);
        }
    }
}

fn framebuffer(gpu: &Gpu, rp: vk::RenderPass, views: &[vk::ImageView], (w, h): (u32, u32)) -> Result<vk::Framebuffer> {
    let fi = vk::FramebufferCreateInfo::default().render_pass(rp).attachments(views).width(w).height(h).layers(1);
    // SAFETY: valid create info; destroyed by the owner.
    unsafe { gpu.device.create_framebuffer(&fi, None) }.ctx("vkCreateFramebuffer")
}

/// Record one offscreen pass: a full-screen triangle over `size`.
#[allow(clippy::too_many_arguments)]
pub fn record_pass(
    d: &ash::Device,
    cmd: vk::CommandBuffer,
    dp: &DisplayPipeline,
    rp: vk::RenderPass,
    fb: vk::Framebuffer,
    size: (u32, u32),
    pipeline: vk::Pipeline,
    set: vk::DescriptorSet,
    push: &DisplayPush,
) {
    let extent = vk::Extent2D { width: size.0, height: size.1 };
    let info = vk::RenderPassBeginInfo::default()
        .render_pass(rp)
        .framebuffer(fb)
        .render_area(vk::Rect2D { offset: vk::Offset2D::default(), extent });
    // SAFETY: recording outside a render pass; every handle is valid.
    unsafe {
        d.cmd_begin_render_pass(cmd, &info, vk::SubpassContents::INLINE);
        d.cmd_set_viewport(
            cmd,
            0,
            &[vk::Viewport {
                x: 0.0,
                y: 0.0,
                width: size.0 as f32,
                height: size.1 as f32,
                min_depth: 0.0,
                max_depth: 1.0,
            }],
        );
        d.cmd_set_scissor(cmd, 0, &[vk::Rect2D { offset: vk::Offset2D::default(), extent }]);
        d.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, pipeline);
        d.cmd_bind_descriptor_sets(cmd, vk::PipelineBindPoint::GRAPHICS, dp.layout, 0, &[set], &[]);
        d.cmd_push_constants(cmd, dp.layout, vk::ShaderStageFlags::FRAGMENT, 0, push.as_bytes());
        d.cmd_draw(cmd, 3, 1, 0, 0);
        d.cmd_end_render_pass(cmd);
    }
}
