//! A small egui renderer on ash.
//!
//! Texture uploads are recorded into the frame's own command buffer (no
//! queue stalls), and anything the GPU may still read (replaced or freed
//! textures, staging buffers) is destroyed only after the frame slot's fence
//! has signalled again, i.e. once no frame in flight can use it.

use std::collections::HashMap;

use ash::vk;
use egui::epaint::{ImageDelta, Primitive};
use egui::{ClippedPrimitive, TextureFilter, TextureId, TextureWrapMode, TexturesDelta};

use super::shaders::{self, PipelineDesc};
use super::vk::{Buffer, Gpu, Image, Result, VkCtx, barrier};

const MAX_TEXTURES: u32 = 1024;

struct Texture {
    image: Image,
    set: vk::DescriptorSet,
    /// In SHADER_READ_ONLY_OPTIMAL (has been uploaded once).
    ready: bool,
}

#[derive(Default)]
struct FrameData {
    vertices: Option<Buffer>,
    indices: Option<Buffer>,
    uploads: Vec<Buffer>,
    garbage: Vec<Texture>,
}

#[repr(C)]
struct Push {
    screen_size: [f32; 2],
    srgb_target: f32,
    unused: f32,
}

pub struct EguiRenderer {
    set_layout: vk::DescriptorSetLayout,
    layout: vk::PipelineLayout,
    pipeline: vk::Pipeline,
    pool: vk::DescriptorPool,
    samplers: HashMap<(bool, bool, u8), vk::Sampler>,
    textures: HashMap<TextureId, Texture>,
    frames: Vec<FrameData>,
    pending_set: Vec<(TextureId, ImageDelta)>,
    pending_free: Vec<TextureId>,
    srgb_target: bool,
}

impl EguiRenderer {
    pub fn new(gpu: &Gpu, render_pass: vk::RenderPass, frames: usize, srgb_target: bool) -> Result<EguiRenderer> {
        let d = &gpu.device;
        let mut me = EguiRenderer {
            set_layout: vk::DescriptorSetLayout::null(),
            layout: vk::PipelineLayout::null(),
            pipeline: vk::Pipeline::null(),
            pool: vk::DescriptorPool::null(),
            samplers: HashMap::new(),
            textures: HashMap::new(),
            frames: (0..frames).map(|_| FrameData::default()).collect(),
            pending_set: Vec::new(),
            pending_free: Vec::new(),
            srgb_target,
        };
        // SAFETY: valid create infos; on failure `destroy` cleans up.
        let r = unsafe { me.init(gpu, render_pass) };
        if let Err(e) = r {
            me.destroy(d);
            return Err(e);
        }
        Ok(me)
    }

    unsafe fn init(&mut self, gpu: &Gpu, render_pass: vk::RenderPass) -> Result<()> {
        let d = &gpu.device;
        // SAFETY: see `new`.
        unsafe {
            let binding = [vk::DescriptorSetLayoutBinding::default()
                .binding(0)
                .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::FRAGMENT)];
            self.set_layout = d
                .create_descriptor_set_layout(&vk::DescriptorSetLayoutCreateInfo::default().bindings(&binding), None)
                .ctx("egui set layout")?;
            let push = [vk::PushConstantRange::default()
                .stage_flags(vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT)
                .size(std::mem::size_of::<Push>() as u32)];
            let layouts = [self.set_layout];
            self.layout = d
                .create_pipeline_layout(
                    &vk::PipelineLayoutCreateInfo::default().set_layouts(&layouts).push_constant_ranges(&push),
                    None,
                )
                .ctx("egui pipeline layout")?;
            let sizes = [vk::DescriptorPoolSize::default()
                .ty(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .descriptor_count(MAX_TEXTURES)];
            self.pool = d
                .create_descriptor_pool(
                    &vk::DescriptorPoolCreateInfo::default()
                        .flags(vk::DescriptorPoolCreateFlags::FREE_DESCRIPTOR_SET)
                        .max_sets(MAX_TEXTURES)
                        .pool_sizes(&sizes),
                    None,
                )
                .ctx("egui descriptor pool")?;
            let vert = shaders::module(d, shaders::EGUI_VERT)?;
            let frag = match shaders::module(d, shaders::EGUI_FRAG) {
                Ok(f) => f,
                Err(e) => {
                    d.destroy_shader_module(vert, None);
                    return Err(e);
                }
            };
            let bindings = [vk::VertexInputBindingDescription::default()
                .binding(0)
                .stride(std::mem::size_of::<egui::epaint::Vertex>() as u32)
                .input_rate(vk::VertexInputRate::VERTEX)];
            let attributes = [
                vk::VertexInputAttributeDescription::default()
                    .location(0)
                    .binding(0)
                    .format(vk::Format::R32G32_SFLOAT)
                    .offset(0),
                vk::VertexInputAttributeDescription::default()
                    .location(1)
                    .binding(0)
                    .format(vk::Format::R32G32_SFLOAT)
                    .offset(8),
                vk::VertexInputAttributeDescription::default()
                    .location(2)
                    .binding(0)
                    .format(vk::Format::R8G8B8A8_UNORM)
                    .offset(16),
            ];
            let p = shaders::pipeline(
                d,
                &PipelineDesc {
                    vert,
                    frag,
                    layout: self.layout,
                    render_pass,
                    bindings: &bindings,
                    attributes: &attributes,
                    blend: true,
                    targets: 1,
                },
            );
            d.destroy_shader_module(vert, None);
            d.destroy_shader_module(frag, None);
            self.pipeline = p?;
            Ok(())
        }
    }

    /// Take the texture changes of an egui frame (applied at the next render).
    pub fn queue_textures(&mut self, delta: &mut TexturesDelta) {
        let mut set: Vec<_> = std::mem::take(&mut delta.set).into_iter().collect();
        // Full uploads (new textures) before patches of the same id.
        set.sort_by_key(|(_, deltas)| deltas.iter().any(|d| d.pos.is_some()));
        for (id, deltas) in set {
            for d in deltas {
                self.pending_set.push((id, d));
            }
        }
        self.pending_free.extend(std::mem::take(&mut delta.free));
    }

    fn sampler(&mut self, gpu: &Gpu, opt: egui::TextureOptions) -> Result<vk::Sampler> {
        let wrap = match opt.wrap_mode {
            TextureWrapMode::ClampToEdge => 0u8,
            TextureWrapMode::Repeat => 1,
            TextureWrapMode::MirroredRepeat => 2,
        };
        let key = (opt.magnification == TextureFilter::Linear, opt.minification == TextureFilter::Linear, wrap);
        if let Some(s) = self.samplers.get(&key) {
            return Ok(*s);
        }
        let f = |linear: bool| if linear { vk::Filter::LINEAR } else { vk::Filter::NEAREST };
        let mode = match wrap {
            0 => vk::SamplerAddressMode::CLAMP_TO_EDGE,
            1 => vk::SamplerAddressMode::REPEAT,
            _ => vk::SamplerAddressMode::MIRRORED_REPEAT,
        };
        let info = vk::SamplerCreateInfo::default()
            .mag_filter(f(key.0))
            .min_filter(f(key.1))
            .mipmap_mode(vk::SamplerMipmapMode::NEAREST)
            .address_mode_u(mode)
            .address_mode_v(mode)
            .address_mode_w(mode)
            .max_lod(0.0);
        // SAFETY: valid create info.
        let s = unsafe { gpu.device.create_sampler(&info, None) }.ctx("egui sampler")?;
        self.samplers.insert(key, s);
        Ok(s)
    }

    /// Before the render pass: release what the slot's previous use left and
    /// record the pending texture uploads.
    pub fn prepare(&mut self, gpu: &Gpu, cmd: vk::CommandBuffer, slot: usize) -> Result<()> {
        let d = &gpu.device;
        let fd = &mut self.frames[slot];
        for b in fd.uploads.drain(..) {
            b.destroy(d);
        }
        for t in fd.garbage.drain(..) {
            // SAFETY: the slot's fence has signalled; no frame uses it.
            unsafe {
                let _ = d.free_descriptor_sets(self.pool, &[t.set]);
            }
            t.image.destroy(d);
        }
        let pending = std::mem::take(&mut self.pending_set);
        for (id, delta) in pending {
            self.upload(gpu, cmd, slot, id, &delta)?;
        }
        Ok(())
    }

    fn upload(
        &mut self,
        gpu: &Gpu,
        cmd: vk::CommandBuffer,
        slot: usize,
        id: TextureId,
        delta: &ImageDelta,
    ) -> Result<()> {
        let d = &gpu.device;
        let egui::ImageData::Color(image) = &delta.image;
        let [w, h] = image.size;
        if w == 0 || h == 0 {
            return Ok(());
        }
        let mut staging = gpu.create_buffer((w * h * 4) as u64, vk::BufferUsageFlags::TRANSFER_SRC)?;
        for (dst, px) in staging.bytes_mut().as_chunks_mut::<4>().0.iter_mut().zip(&image.pixels) {
            dst.copy_from_slice(&px.to_array());
        }

        if delta.pos.is_none() {
            // A new texture (or a resize): replace any old one.
            let img = gpu.create_image(
                w as u32,
                h as u32,
                vk::Format::R8G8B8A8_UNORM,
                vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST,
            )?;
            let sampler = self.sampler(gpu, delta.options)?;
            let layouts = [self.set_layout];
            // SAFETY: the pool has FREE_DESCRIPTOR_SET and room for MAX_TEXTURES.
            let set = unsafe {
                d.allocate_descriptor_sets(
                    &vk::DescriptorSetAllocateInfo::default().descriptor_pool(self.pool).set_layouts(&layouts),
                )
            };
            let set = match set {
                Ok(s) => s[0],
                Err(e) => {
                    img.destroy(d);
                    staging.destroy(d);
                    return Err(super::vk::GfxError::Vk(e, "egui descriptor set"));
                }
            };
            let info = [vk::DescriptorImageInfo::default()
                .sampler(sampler)
                .image_view(img.view)
                .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
            let write = vk::WriteDescriptorSet::default()
                .dst_set(set)
                .dst_binding(0)
                .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .image_info(&info);
            // SAFETY: the set is not in use yet.
            unsafe { d.update_descriptor_sets(&[write], &[]) };
            if let Some(old) = self.textures.insert(id, Texture { image: img, set, ready: false }) {
                self.frames[slot].garbage.push(old);
            }
        }
        let Some(tex) = self.textures.get_mut(&id) else {
            log::warn!("egui: patch for unknown texture {id:?}");
            staging.destroy(d);
            return Ok(());
        };
        let [x, y] = delta.pos.unwrap_or([0, 0]);
        let old = if tex.ready {
            (
                vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                vk::AccessFlags::SHADER_READ,
                vk::PipelineStageFlags::FRAGMENT_SHADER,
            )
        } else {
            (vk::ImageLayout::UNDEFINED, vk::AccessFlags::empty(), vk::PipelineStageFlags::TOP_OF_PIPE)
        };
        barrier(
            d,
            cmd,
            tex.image.image,
            old,
            (vk::ImageLayout::TRANSFER_DST_OPTIMAL, vk::AccessFlags::TRANSFER_WRITE, vk::PipelineStageFlags::TRANSFER),
        );
        let region = vk::BufferImageCopy::default()
            .image_subresource(vk::ImageSubresourceLayers {
                aspect_mask: vk::ImageAspectFlags::COLOR,
                mip_level: 0,
                base_array_layer: 0,
                layer_count: 1,
            })
            .image_offset(vk::Offset3D { x: x as i32, y: y as i32, z: 0 })
            .image_extent(vk::Extent3D { width: w as u32, height: h as u32, depth: 1 });
        // SAFETY: recording; buffer and image are valid and large enough.
        unsafe {
            d.cmd_copy_buffer_to_image(
                cmd,
                staging.buffer,
                tex.image.image,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                &[region],
            );
        }
        barrier(
            d,
            cmd,
            tex.image.image,
            (vk::ImageLayout::TRANSFER_DST_OPTIMAL, vk::AccessFlags::TRANSFER_WRITE, vk::PipelineStageFlags::TRANSFER),
            (
                vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                vk::AccessFlags::SHADER_READ,
                vk::PipelineStageFlags::FRAGMENT_SHADER,
            ),
        );
        tex.ready = true;
        self.frames[slot].uploads.push(staging);
        Ok(())
    }

    /// Record the draw calls (inside the render pass).
    pub fn draw(
        &mut self,
        gpu: &Gpu,
        cmd: vk::CommandBuffer,
        slot: usize,
        extent: vk::Extent2D,
        pixels_per_point: f32,
        primitives: &[ClippedPrimitive],
    ) -> Result<()> {
        let d = &gpu.device;
        let (mut nv, mut ni) = (0usize, 0usize);
        for p in primitives {
            if let Primitive::Mesh(m) = &p.primitive {
                nv += m.vertices.len();
                ni += m.indices.len();
            }
        }
        if nv == 0 || ni == 0 {
            return Ok(());
        }
        let vsize = (nv * std::mem::size_of::<egui::epaint::Vertex>()) as u64;
        let isize = (ni * 4) as u64;
        let fd = &mut self.frames[slot];
        ensure_buffer(gpu, &mut fd.vertices, vsize, vk::BufferUsageFlags::VERTEX_BUFFER)?;
        ensure_buffer(gpu, &mut fd.indices, isize, vk::BufferUsageFlags::INDEX_BUFFER)?;
        let vb = fd.vertices.as_mut().unwrap();
        {
            let vbytes = vb.bytes_mut();
            let mut off = 0;
            for p in primitives {
                if let Primitive::Mesh(m) = &p.primitive {
                    // SAFETY: `Vertex` is repr(C) plain data (2+2 f32, 4 u8).
                    let src = unsafe {
                        std::slice::from_raw_parts(
                            m.vertices.as_ptr() as *const u8,
                            std::mem::size_of_val(m.vertices.as_slice()),
                        )
                    };
                    vbytes[off..off + src.len()].copy_from_slice(src);
                    off += src.len();
                }
            }
        }
        let vbuf = vb.buffer;
        let ib = fd.indices.as_mut().unwrap();
        {
            let ibytes = ib.bytes_mut();
            let mut off = 0;
            for p in primitives {
                if let Primitive::Mesh(m) = &p.primitive {
                    for i in &m.indices {
                        ibytes[off..off + 4].copy_from_slice(&i.to_ne_bytes());
                        off += 4;
                    }
                }
            }
        }
        let ibuf = ib.buffer;

        let (fw, fh) = (extent.width as f32, extent.height as f32);
        let push = Push {
            screen_size: [fw / pixels_per_point, fh / pixels_per_point],
            srgb_target: if self.srgb_target { 1.0 } else { 0.0 },
            unused: 0.0,
        };
        // SAFETY: recording inside a render pass compatible with the pipeline.
        unsafe {
            d.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, self.pipeline);
            d.cmd_set_viewport(
                cmd,
                0,
                &[vk::Viewport { x: 0.0, y: 0.0, width: fw, height: fh, min_depth: 0.0, max_depth: 1.0 }],
            );
            let bytes = std::slice::from_raw_parts(&push as *const Push as *const u8, std::mem::size_of::<Push>());
            d.cmd_push_constants(
                cmd,
                self.layout,
                vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                0,
                bytes,
            );
            d.cmd_bind_vertex_buffers(cmd, 0, &[vbuf], &[0]);
            d.cmd_bind_index_buffer(cmd, ibuf, 0, vk::IndexType::UINT32);
            let mut first_index = 0u32;
            let mut vertex_offset = 0i32;
            let mut bound = None;
            for p in primitives {
                let Primitive::Mesh(m) = &p.primitive else { continue };
                let count = m.indices.len() as u32;
                let clip = p.clip_rect;
                let x0 = (clip.min.x * pixels_per_point).round().clamp(0.0, fw) as i32;
                let y0 = (clip.min.y * pixels_per_point).round().clamp(0.0, fh) as i32;
                let x1 = (clip.max.x * pixels_per_point).round().clamp(0.0, fw) as i32;
                let y1 = (clip.max.y * pixels_per_point).round().clamp(0.0, fh) as i32;
                let tex = self.textures.get(&m.texture_id);
                if x1 > x0 && y1 > y0 && count > 0 && tex.is_some_and(|t| t.ready) {
                    let set = tex.unwrap().set;
                    if bound != Some(set) {
                        d.cmd_bind_descriptor_sets(cmd, vk::PipelineBindPoint::GRAPHICS, self.layout, 0, &[set], &[]);
                        bound = Some(set);
                    }
                    d.cmd_set_scissor(
                        cmd,
                        0,
                        &[vk::Rect2D {
                            offset: vk::Offset2D { x: x0, y: y0 },
                            extent: vk::Extent2D { width: (x1 - x0) as u32, height: (y1 - y0) as u32 },
                        }],
                    );
                    d.cmd_draw_indexed(cmd, count, 1, first_index, vertex_offset, 0);
                }
                first_index += count;
                vertex_offset += m.vertices.len() as i32;
            }
        }
        Ok(())
    }

    /// After recording a frame: textures freed by egui go to the slot's garbage.
    pub fn finish(&mut self, slot: usize) {
        for id in std::mem::take(&mut self.pending_free) {
            if let Some(t) = self.textures.remove(&id) {
                self.frames[slot].garbage.push(t);
            }
        }
    }

    pub fn destroy(&mut self, d: &ash::Device) {
        // SAFETY: the device is idle.
        unsafe {
            for fd in &mut self.frames {
                for b in fd.uploads.drain(..).chain(fd.vertices.take()).chain(fd.indices.take()) {
                    b.destroy(d);
                }
                for t in fd.garbage.drain(..) {
                    t.image.destroy(d);
                }
            }
            for (_, t) in self.textures.drain() {
                t.image.destroy(d);
            }
            for (_, s) in self.samplers.drain() {
                d.destroy_sampler(s, None);
            }
            d.destroy_pipeline(self.pipeline, None);
            d.destroy_pipeline_layout(self.layout, None);
            d.destroy_descriptor_pool(self.pool, None);
            d.destroy_descriptor_set_layout(self.set_layout, None);
        }
        self.pipeline = vk::Pipeline::null();
        self.layout = vk::PipelineLayout::null();
        self.pool = vk::DescriptorPool::null();
        self.set_layout = vk::DescriptorSetLayout::null();
    }
}

fn ensure_buffer(gpu: &Gpu, slot: &mut Option<Buffer>, size: u64, usage: vk::BufferUsageFlags) -> Result<()> {
    if slot.as_ref().is_some_and(|b| b.size >= size) {
        return Ok(());
    }
    if let Some(old) = slot.take() {
        // The slot's previous frame has completed (its fence was waited on).
        old.destroy(&gpu.device);
    }
    *slot = Some(gpu.create_buffer(size.next_power_of_two().max(64 * 1024), usage)?);
    Ok(())
}
