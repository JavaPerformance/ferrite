//! Precompiled SPIR-V (see build.rs and shaders/*.glsl).

use ash::vk;

use super::vk::{GfxError, Result, VkCtx};

macro_rules! spv {
    ($name:literal) => {
        include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/shaders/", $name, ".spv"))
    };
}

pub const FULLSCREEN_VERT: &[u8] = spv!("fullscreen.vert");
pub const SHARP_FRAG: &[u8] = spv!("sharp.frag");
pub const SMOOTH_FRAG: &[u8] = spv!("smooth.frag");
pub const TUBE_FRAG: &[u8] = spv!("tube.frag");
pub const SIGNAL_FRAG: &[u8] = spv!("signal.frag");
pub const HISTORY_FRAG: &[u8] = spv!("history.frag");
pub const DETECT_FRAG: &[u8] = spv!("detect.frag");
pub const HALO_FRAG: &[u8] = spv!("halo.frag");
pub const COMPOSITE_FRAG: &[u8] = spv!("composite.frag");
pub const BEZEL_FRAG: &[u8] = spv!("bezel.frag");
pub const EGUI_VERT: &[u8] = spv!("egui.vert");
pub const EGUI_FRAG: &[u8] = spv!("egui.frag");

pub fn module(d: &ash::Device, spv: &[u8]) -> Result<vk::ShaderModule> {
    let words =
        ash::util::read_spv(&mut std::io::Cursor::new(spv)).map_err(|e| GfxError::Other(format!("bad SPIR-V: {e}")))?;
    let info = vk::ShaderModuleCreateInfo::default().code(&words);
    // SAFETY: valid SPIR-V produced by glslc.
    unsafe { d.create_shader_module(&info, None) }.ctx("vkCreateShaderModule")
}

/// Common graphics pipeline: triangle list, no depth, dynamic viewport and
/// scissor, optional premultiplied-alpha blending.
pub struct PipelineDesc<'a> {
    pub vert: vk::ShaderModule,
    pub frag: vk::ShaderModule,
    pub layout: vk::PipelineLayout,
    pub render_pass: vk::RenderPass,
    pub bindings: &'a [vk::VertexInputBindingDescription],
    pub attributes: &'a [vk::VertexInputAttributeDescription],
    pub blend: bool,
    /// Colour attachments written (1, or 2 for the history pass).
    pub targets: u32,
}

pub fn pipeline(d: &ash::Device, p: &PipelineDesc<'_>) -> Result<vk::Pipeline> {
    let stages = [
        vk::PipelineShaderStageCreateInfo::default().stage(vk::ShaderStageFlags::VERTEX).module(p.vert).name(c"main"),
        vk::PipelineShaderStageCreateInfo::default().stage(vk::ShaderStageFlags::FRAGMENT).module(p.frag).name(c"main"),
    ];
    let vertex_input = vk::PipelineVertexInputStateCreateInfo::default()
        .vertex_binding_descriptions(p.bindings)
        .vertex_attribute_descriptions(p.attributes);
    let assembly = vk::PipelineInputAssemblyStateCreateInfo::default().topology(vk::PrimitiveTopology::TRIANGLE_LIST);
    let viewport = vk::PipelineViewportStateCreateInfo::default().viewport_count(1).scissor_count(1);
    let raster = vk::PipelineRasterizationStateCreateInfo::default()
        .polygon_mode(vk::PolygonMode::FILL)
        .cull_mode(vk::CullModeFlags::NONE)
        .front_face(vk::FrontFace::COUNTER_CLOCKWISE)
        .line_width(1.0);
    let multisample =
        vk::PipelineMultisampleStateCreateInfo::default().rasterization_samples(vk::SampleCountFlags::TYPE_1);
    let attachment = vec![vk::PipelineColorBlendAttachmentState::default()
        .blend_enable(p.blend)
        .src_color_blend_factor(vk::BlendFactor::ONE)
        .dst_color_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
        .color_blend_op(vk::BlendOp::ADD)
        .src_alpha_blend_factor(vk::BlendFactor::ONE_MINUS_DST_ALPHA)
        .dst_alpha_blend_factor(vk::BlendFactor::ONE)
        .alpha_blend_op(vk::BlendOp::ADD)
        .color_write_mask(vk::ColorComponentFlags::RGBA); p.targets.max(1) as usize];
    let blend = vk::PipelineColorBlendStateCreateInfo::default().attachments(&attachment);
    let dynamic = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
    let dynamic = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&dynamic);
    let depth = vk::PipelineDepthStencilStateCreateInfo::default();
    let info = vk::GraphicsPipelineCreateInfo::default()
        .stages(&stages)
        .vertex_input_state(&vertex_input)
        .input_assembly_state(&assembly)
        .viewport_state(&viewport)
        .rasterization_state(&raster)
        .multisample_state(&multisample)
        .depth_stencil_state(&depth)
        .color_blend_state(&blend)
        .dynamic_state(&dynamic)
        .layout(p.layout)
        .render_pass(p.render_pass)
        .subpass(0);
    // SAFETY: all referenced objects are valid.
    unsafe { d.create_graphics_pipelines(vk::PipelineCache::null(), &[info], None) }
        .map(|v| v[0])
        .map_err(|(_, e)| GfxError::Vk(e, "vkCreateGraphicsPipelines"))
}
