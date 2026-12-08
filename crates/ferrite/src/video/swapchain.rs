//! Swapchain: creation, recreation, per-image views/framebuffers/semaphores.

use ash::vk;

use super::vk::{COLOR_RANGE, GfxError, Gpu, Result, VkCtx};
use crate::config::PresentMode;

/// Surface format choice, done once (the render pass depends on it).
pub fn choose_format(gpu: &Gpu, surface: vk::SurfaceKHR) -> Result<vk::SurfaceFormatKHR> {
    // SAFETY: query on valid handles.
    let formats = unsafe { gpu.surface_fn.get_physical_device_surface_formats(gpu.physical, surface) }
        .ctx("vkGetPhysicalDeviceSurfaceFormatsKHR")?;
    let srgb_space = vk::ColorSpaceKHR::SRGB_NONLINEAR;
    // UNORM formats: the shaders write the Spectrum's (already gamma-encoded)
    // colours unchanged. An sRGB format is handled by the shaders too.
    let preferred = [vk::Format::B8G8R8A8_UNORM, vk::Format::R8G8B8A8_UNORM, vk::Format::A2B10G10R10_UNORM_PACK32];
    for want in preferred {
        if let Some(f) = formats.iter().find(|f| f.format == want && f.color_space == srgb_space) {
            return Ok(*f);
        }
    }
    formats
        .iter()
        .find(|f| f.color_space == srgb_space)
        .or(formats.first())
        .copied()
        .ok_or_else(|| GfxError::Other("the surface reports no formats".into()))
}

pub fn is_srgb(format: vk::Format) -> bool {
    matches!(format, vk::Format::B8G8R8A8_SRGB | vk::Format::R8G8B8A8_SRGB | vk::Format::A8B8G8R8_SRGB_PACK32)
}

pub struct Swapchain {
    pub handle: vk::SwapchainKHR,
    pub format: vk::SurfaceFormatKHR,
    pub extent: vk::Extent2D,
    pub images: Vec<vk::Image>,
    pub views: Vec<vk::ImageView>,
    pub framebuffers: Vec<vk::Framebuffer>,
    /// Signalled by the frame's submit, waited on by its present (one per
    /// image, so a semaphore is never reused while a present may hold it).
    pub render_done: Vec<vk::Semaphore>,
    pub present_mode: vk::PresentModeKHR,
    /// The images can be copied from (screenshot read-back).
    pub transfer_src: bool,
}

impl Swapchain {
    /// Create a swapchain for `size` (the window's inner size in pixels).
    /// Returns `None` when the surface is zero-sized (minimised window).
    pub fn new(
        gpu: &Gpu,
        surface: vk::SurfaceKHR,
        format: vk::SurfaceFormatKHR,
        render_pass: vk::RenderPass,
        size: (u32, u32),
        mode: PresentMode,
        old: vk::SwapchainKHR,
    ) -> Result<Option<Swapchain>> {
        let sfn = gpu.swapchain_fn.as_ref().ok_or_else(|| GfxError::Other("no swapchain support".into()))?;
        // SAFETY: valid handles; created objects are destroyed on error or by `destroy`.
        unsafe {
            let caps = gpu
                .surface_fn
                .get_physical_device_surface_capabilities(gpu.physical, surface)
                .ctx("vkGetPhysicalDeviceSurfaceCapabilitiesKHR")?;
            let extent = if caps.current_extent.width != u32::MAX {
                caps.current_extent
            } else {
                vk::Extent2D {
                    width: size.0.clamp(caps.min_image_extent.width, caps.max_image_extent.width),
                    height: size.1.clamp(caps.min_image_extent.height, caps.max_image_extent.height),
                }
            };
            if extent.width == 0 || extent.height == 0 {
                return Ok(None);
            }
            let modes =
                gpu.surface_fn.get_physical_device_surface_present_modes(gpu.physical, surface).unwrap_or_default();
            let want = match mode {
                PresentMode::Fifo => vk::PresentModeKHR::FIFO,
                PresentMode::Mailbox => vk::PresentModeKHR::MAILBOX,
                PresentMode::Immediate => vk::PresentModeKHR::IMMEDIATE,
            };
            let present_mode = if modes.contains(&want) {
                want
            } else {
                if want != vk::PresentModeKHR::FIFO {
                    log::warn!("present mode {want:?} not supported; using FIFO");
                }
                vk::PresentModeKHR::FIFO
            };
            // Three images: the GPU never waits for the display, and frames
            // cannot queue up behind each other (latency). We only present
            // when there is a new emulated frame, so the FIFO queue stays short.
            let mut count = caps.min_image_count.max(3);
            if caps.max_image_count > 0 {
                count = count.min(caps.max_image_count);
            }
            let transfer_src = caps.supported_usage_flags.contains(vk::ImageUsageFlags::TRANSFER_SRC);
            let mut usage = vk::ImageUsageFlags::COLOR_ATTACHMENT;
            if transfer_src {
                usage |= vk::ImageUsageFlags::TRANSFER_SRC;
            }
            let alpha = [
                vk::CompositeAlphaFlagsKHR::OPAQUE,
                vk::CompositeAlphaFlagsKHR::INHERIT,
                vk::CompositeAlphaFlagsKHR::PRE_MULTIPLIED,
                vk::CompositeAlphaFlagsKHR::POST_MULTIPLIED,
            ]
            .into_iter()
            .find(|a| caps.supported_composite_alpha.contains(*a))
            .unwrap_or(vk::CompositeAlphaFlagsKHR::OPAQUE);
            let transform = if caps.supported_transforms.contains(vk::SurfaceTransformFlagsKHR::IDENTITY) {
                vk::SurfaceTransformFlagsKHR::IDENTITY
            } else {
                caps.current_transform
            };
            let info = vk::SwapchainCreateInfoKHR::default()
                .surface(surface)
                .min_image_count(count)
                .image_format(format.format)
                .image_color_space(format.color_space)
                .image_extent(extent)
                .image_array_layers(1)
                .image_usage(usage)
                .image_sharing_mode(vk::SharingMode::EXCLUSIVE)
                .pre_transform(transform)
                .composite_alpha(alpha)
                .present_mode(present_mode)
                .clipped(true)
                .old_swapchain(old);
            let handle = sfn.create_swapchain(&info, None).ctx("vkCreateSwapchainKHR")?;
            let mut sc = Swapchain {
                handle,
                format,
                extent,
                images: Vec::new(),
                views: Vec::new(),
                framebuffers: Vec::new(),
                render_done: Vec::new(),
                present_mode,
                transfer_src,
            };
            if let Err(e) = sc.create_views(gpu, render_pass) {
                sc.destroy(gpu);
                return Err(e);
            }
            log::debug!(
                "swapchain {}x{}, {} images, {:?}, {:?}",
                extent.width,
                extent.height,
                sc.images.len(),
                present_mode,
                format.format
            );
            Ok(Some(sc))
        }
    }

    unsafe fn create_views(&mut self, gpu: &Gpu, render_pass: vk::RenderPass) -> Result<()> {
        let d = &gpu.device;
        let sfn = gpu.swapchain_fn.as_ref().unwrap();
        // SAFETY: the swapchain is valid; views/framebuffers are tracked for destroy().
        unsafe {
            self.images = sfn.get_swapchain_images(self.handle).ctx("vkGetSwapchainImagesKHR")?;
            for &image in &self.images {
                let vi = vk::ImageViewCreateInfo::default()
                    .image(image)
                    .view_type(vk::ImageViewType::TYPE_2D)
                    .format(self.format.format)
                    .subresource_range(COLOR_RANGE);
                self.views.push(d.create_image_view(&vi, None).ctx("swapchain image view")?);
                let attachments = [*self.views.last().unwrap()];
                let fi = vk::FramebufferCreateInfo::default()
                    .render_pass(render_pass)
                    .attachments(&attachments)
                    .width(self.extent.width)
                    .height(self.extent.height)
                    .layers(1);
                self.framebuffers.push(d.create_framebuffer(&fi, None).ctx("vkCreateFramebuffer")?);
                self.render_done.push(d.create_semaphore(&vk::SemaphoreCreateInfo::default(), None).ctx("semaphore")?);
            }
        }
        Ok(())
    }

    /// Destroy (the caller has waited for the device to be idle).
    pub fn destroy(&mut self, gpu: &Gpu) {
        let d = &gpu.device;
        // SAFETY: the device is idle, nothing uses these objects any more.
        unsafe {
            for f in self.framebuffers.drain(..) {
                d.destroy_framebuffer(f, None);
            }
            for v in self.views.drain(..) {
                d.destroy_image_view(v, None);
            }
            for s in self.render_done.drain(..) {
                d.destroy_semaphore(s, None);
            }
            if self.handle != vk::SwapchainKHR::null() {
                if let Some(sfn) = &gpu.swapchain_fn {
                    sfn.destroy_swapchain(self.handle, None);
                }
                self.handle = vk::SwapchainKHR::null();
            }
        }
        self.images.clear();
    }
}
