//! Vulkan instance, physical device choice, logical device, memory helpers.

use std::ffi::{CStr, c_char, c_void};
use std::sync::atomic::{AtomicU32, Ordering};

use ash::vk;
use raw_window_handle::{RawDisplayHandle, RawWindowHandle};

/// Validation messages seen (errors, warnings) since start.
pub static VALIDATION_ERRORS: AtomicU32 = AtomicU32::new(0);
pub static VALIDATION_WARNINGS: AtomicU32 = AtomicU32::new(0);

const VALIDATION_LAYER: &CStr = c"VK_LAYER_KHRONOS_validation";

#[derive(Debug)]
pub enum GfxError {
    Vk(vk::Result, &'static str),
    Other(String),
}

impl std::fmt::Display for GfxError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            GfxError::Vk(r, what) => write!(f, "{what} failed: {r}"),
            GfxError::Other(s) => f.write_str(s),
        }
    }
}

impl std::error::Error for GfxError {}

impl GfxError {
    pub fn is_device_lost(&self) -> bool {
        matches!(self, GfxError::Vk(vk::Result::ERROR_DEVICE_LOST, _))
    }
}

pub type Result<T> = std::result::Result<T, GfxError>;

pub trait VkCtx<T> {
    fn ctx(self, what: &'static str) -> Result<T>;
}

impl<T> VkCtx<T> for std::result::Result<T, vk::Result> {
    fn ctx(self, what: &'static str) -> Result<T> {
        self.map_err(|e| GfxError::Vk(e, what))
    }
}

/// Load the Vulkan loader (`vulkan-1.dll`, `libvulkan.so.1`, or on macOS
/// `libvulkan.1.dylib` / MoltenVK, also next to the executable or in an app
/// bundle's Frameworks directory).
pub fn load_entry() -> Result<ash::Entry> {
    // SAFETY: loading the system Vulkan loader; its initialisers are trusted.
    if let Ok(e) = unsafe { ash::Entry::load() } {
        return Ok(e);
    }
    let mut candidates: Vec<std::path::PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        for name in loader_names() {
            candidates.push(dir.join(name));
            candidates.push(dir.join("../Frameworks").join(name));
        }
    }
    for name in loader_names() {
        candidates.push(name.into());
    }
    #[cfg(target_os = "macos")]
    for prefix in ["/usr/local/lib", "/opt/homebrew/lib"] {
        for name in loader_names() {
            candidates.push(std::path::Path::new(prefix).join(name));
        }
    }
    for c in &candidates {
        // SAFETY: as above.
        if let Ok(e) = unsafe { ash::Entry::load_from(c) } {
            log::info!("Vulkan loader: {}", c.display());
            return Ok(e);
        }
    }
    Err(GfxError::Other(
        "cannot load the Vulkan library (install a Vulkan driver; on macOS MoltenVK, see README)".into(),
    ))
}

fn loader_names() -> &'static [&'static str] {
    if cfg!(target_os = "windows") {
        &["vulkan-1.dll"]
    } else if cfg!(target_os = "macos") {
        &["libvulkan.1.dylib", "libvulkan.dylib", "libMoltenVK.dylib"]
    } else {
        &["libvulkan.so.1", "libvulkan.so"]
    }
}

unsafe extern "system" fn debug_callback(
    severity: vk::DebugUtilsMessageSeverityFlagsEXT,
    types: vk::DebugUtilsMessageTypeFlagsEXT,
    data: *const vk::DebugUtilsMessengerCallbackDataEXT<'_>,
    _user: *mut c_void,
) -> vk::Bool32 {
    // SAFETY: the layer passes a valid callback data pointer.
    let msg = unsafe {
        data.as_ref()
            .and_then(|d| (!d.p_message.is_null()).then(|| CStr::from_ptr(d.p_message)))
            .map(|m| m.to_string_lossy().into_owned())
            .unwrap_or_default()
    };
    if severity.contains(vk::DebugUtilsMessageSeverityFlagsEXT::ERROR) {
        VALIDATION_ERRORS.fetch_add(1, Ordering::Relaxed);
        log::error!("vulkan [{types:?}]: {msg}");
    } else if severity.contains(vk::DebugUtilsMessageSeverityFlagsEXT::WARNING) {
        VALIDATION_WARNINGS.fetch_add(1, Ordering::Relaxed);
        log::warn!("vulkan [{types:?}]: {msg}");
    } else {
        log::debug!("vulkan [{types:?}]: {msg}");
    }
    vk::FALSE
}

pub struct GpuInfo {
    pub index: usize,
    pub name: String,
    pub kind: vk::PhysicalDeviceType,
    pub api: u32,
    pub driver: String,
}

pub fn kind_name(k: vk::PhysicalDeviceType) -> &'static str {
    match k {
        vk::PhysicalDeviceType::DISCRETE_GPU => "discrete",
        vk::PhysicalDeviceType::INTEGRATED_GPU => "integrated",
        vk::PhysicalDeviceType::VIRTUAL_GPU => "virtual",
        vk::PhysicalDeviceType::CPU => "cpu",
        _ => "other",
    }
}

/// Instance, device and queue. Everything else in the renderer borrows it.
pub struct Gpu {
    /// Keeps the Vulkan loader library loaded.
    _entry: ash::Entry,
    pub instance: ash::Instance,
    debug: Option<(ash::ext::debug_utils::Instance, vk::DebugUtilsMessengerEXT)>,
    pub surface_fn: ash::khr::surface::Instance,
    pub physical: vk::PhysicalDevice,
    pub mem_props: vk::PhysicalDeviceMemoryProperties,
    pub device: ash::Device,
    pub queue: vk::Queue,
    pub queue_family: u32,
    pub swapchain_fn: Option<ash::khr::swapchain::Device>,
    pub name: String,
    pub validation: bool,
    /// Nanoseconds per timestamp tick; 0 when the queue cannot write
    /// timestamps (then no GPU times are reported).
    pub timestamp_period: f32,
}

pub struct GpuRequest<'a> {
    /// Name substring or index; empty = automatic.
    pub preferred: &'a str,
    pub validation: bool,
    /// For a window: display and window handles (a surface is created).
    pub window: Option<(RawDisplayHandle, RawWindowHandle)>,
}

fn has_ext(list: &[vk::ExtensionProperties], name: &CStr) -> bool {
    list.iter().any(|e| e.extension_name_as_c_str() == Ok(name))
}

impl Gpu {
    /// Create everything. Returns the GPU and, for a window, its surface.
    pub fn new(req: &GpuRequest<'_>) -> Result<(Gpu, Option<vk::SurfaceKHR>)> {
        let entry = load_entry()?;
        // SAFETY: plain Vulkan calls with valid, fully initialised create infos;
        // every created handle is either returned or destroyed on failure.
        unsafe {
            let inst_exts =
                entry.enumerate_instance_extension_properties(None).ctx("vkEnumerateInstanceExtensionProperties")?;
            let layers = entry.enumerate_instance_layer_properties().unwrap_or_default();
            let validation = req.validation && layers.iter().any(|l| l.layer_name_as_c_str() == Ok(VALIDATION_LAYER));
            if req.validation && !validation {
                log::info!("Vulkan validation layer not installed; running without it");
            }
            let api = entry.try_enumerate_instance_version().ok().flatten().unwrap_or(vk::API_VERSION_1_0);
            let api = if api >= vk::API_VERSION_1_1 { vk::API_VERSION_1_1 } else { vk::API_VERSION_1_0 };

            let mut ext_ptrs: Vec<*const c_char> = Vec::new();
            if let Some((display, _)) = req.window {
                let required = ash_window::enumerate_required_extensions(display).ctx("surface extensions")?;
                ext_ptrs.extend_from_slice(required);
            } else if has_ext(&inst_exts, vk::KHR_SURFACE_NAME) {
                // Not strictly needed headless, but keeps `surface_fn` valid.
                ext_ptrs.push(vk::KHR_SURFACE_NAME.as_ptr());
            }
            let portability = has_ext(&inst_exts, vk::KHR_PORTABILITY_ENUMERATION_NAME);
            if portability {
                ext_ptrs.push(vk::KHR_PORTABILITY_ENUMERATION_NAME.as_ptr());
            }
            if api == vk::API_VERSION_1_0 && has_ext(&inst_exts, vk::KHR_GET_PHYSICAL_DEVICE_PROPERTIES2_NAME) {
                ext_ptrs.push(vk::KHR_GET_PHYSICAL_DEVICE_PROPERTIES2_NAME.as_ptr());
            }
            let debug_utils = validation && has_ext(&inst_exts, vk::EXT_DEBUG_UTILS_NAME);
            if debug_utils {
                ext_ptrs.push(vk::EXT_DEBUG_UTILS_NAME.as_ptr());
            }
            let layer_ptrs: Vec<*const c_char> = if validation { vec![VALIDATION_LAYER.as_ptr()] } else { vec![] };

            let app = vk::ApplicationInfo::default()
                .application_name(c"Ferrite")
                .application_version(vk::make_api_version(0, 0, 1, 0))
                .engine_name(c"Ferrite")
                .api_version(api);
            let flags = if portability {
                vk::InstanceCreateFlags::ENUMERATE_PORTABILITY_KHR
            } else {
                vk::InstanceCreateFlags::empty()
            };
            let mut dbg_info = vk::DebugUtilsMessengerCreateInfoEXT::default()
                .message_severity(
                    vk::DebugUtilsMessageSeverityFlagsEXT::ERROR | vk::DebugUtilsMessageSeverityFlagsEXT::WARNING,
                )
                .message_type(
                    vk::DebugUtilsMessageTypeFlagsEXT::GENERAL
                        | vk::DebugUtilsMessageTypeFlagsEXT::VALIDATION
                        | vk::DebugUtilsMessageTypeFlagsEXT::PERFORMANCE,
                )
                .pfn_user_callback(Some(debug_callback));
            let mut info = vk::InstanceCreateInfo::default()
                .application_info(&app)
                .enabled_extension_names(&ext_ptrs)
                .enabled_layer_names(&layer_ptrs)
                .flags(flags);
            if debug_utils {
                // Also catch messages from vkCreateInstance itself.
                info = info.push_next(&mut dbg_info);
            }
            let instance = entry.create_instance(&info, None).ctx("vkCreateInstance")?;
            let debug = if debug_utils {
                let du = ash::ext::debug_utils::Instance::new(&entry, &instance);
                let messenger = du.create_debug_utils_messenger(&dbg_info, None).ctx("debug messenger")?;
                Some((du, messenger))
            } else {
                None
            };
            if validation {
                log::info!("Vulkan validation layer enabled");
            }
            let surface_fn = ash::khr::surface::Instance::new(&entry, &instance);
            let destroy_instance = |surface: Option<vk::SurfaceKHR>| {
                if let Some(s) = surface {
                    surface_fn.destroy_surface(s, None);
                }
                if let Some((du, m)) = &debug {
                    du.destroy_debug_utils_messenger(*m, None);
                }
                instance.destroy_instance(None);
            };

            let surface = match req.window {
                Some((display, window)) => match ash_window::create_surface(&entry, &instance, display, window, None) {
                    Ok(s) => Some(s),
                    Err(e) => {
                        destroy_instance(None);
                        return Err(GfxError::Vk(e, "creating the window surface"));
                    }
                },
                None => None,
            };

            let chosen = match Self::choose_device(&instance, &surface_fn, surface, req.preferred) {
                Ok(c) => c,
                Err(e) => {
                    destroy_instance(surface);
                    return Err(e);
                }
            };
            let (physical, queue_family) = chosen;
            let props = instance.get_physical_device_properties(physical);
            let mem_props = instance.get_physical_device_memory_properties(physical);
            let name = props.device_name_as_c_str().map(|c| c.to_string_lossy().into_owned()).unwrap_or_default();

            let dev_exts = instance.enumerate_device_extension_properties(physical).unwrap_or_default();
            let mut dev_ext_ptrs: Vec<*const c_char> = Vec::new();
            if surface.is_some() {
                dev_ext_ptrs.push(vk::KHR_SWAPCHAIN_NAME.as_ptr());
            }
            if has_ext(&dev_exts, vk::KHR_PORTABILITY_SUBSET_NAME) {
                dev_ext_ptrs.push(vk::KHR_PORTABILITY_SUBSET_NAME.as_ptr());
            }
            let priorities = [1.0f32];
            let queue_info =
                [vk::DeviceQueueCreateInfo::default().queue_family_index(queue_family).queue_priorities(&priorities)];
            let features = vk::PhysicalDeviceFeatures::default();
            let dinfo = vk::DeviceCreateInfo::default()
                .queue_create_infos(&queue_info)
                .enabled_extension_names(&dev_ext_ptrs)
                .enabled_features(&features);
            let device = match instance.create_device(physical, &dinfo, None) {
                Ok(d) => d,
                Err(e) => {
                    destroy_instance(surface);
                    return Err(GfxError::Vk(e, "vkCreateDevice"));
                }
            };
            let queue = device.get_device_queue(queue_family, 0);
            let families = instance.get_physical_device_queue_family_properties(physical);
            let ts_bits = families.get(queue_family as usize).map_or(0, |f| f.timestamp_valid_bits);
            let timestamp_period = if ts_bits > 0 { props.limits.timestamp_period } else { 0.0 };
            let swapchain_fn = surface.map(|_| ash::khr::swapchain::Device::new(&instance, &device));
            log::info!(
                "GPU: {name} ({}, Vulkan {}.{}.{}, driver {:#x}{})",
                kind_name(props.device_type),
                vk::api_version_major(props.api_version),
                vk::api_version_minor(props.api_version),
                vk::api_version_patch(props.api_version),
                props.driver_version,
                if portability { ", portability enumeration" } else { "" }
            );
            Ok((
                Gpu {
                    _entry: entry,
                    instance,
                    debug,
                    surface_fn,
                    physical,
                    mem_props,
                    device,
                    queue,
                    queue_family,
                    swapchain_fn,
                    name,
                    validation,
                    timestamp_period,
                },
                surface,
            ))
        }
    }

    unsafe fn choose_device(
        instance: &ash::Instance,
        surface_fn: &ash::khr::surface::Instance,
        surface: Option<vk::SurfaceKHR>,
        preferred: &str,
    ) -> Result<(vk::PhysicalDevice, u32)> {
        // SAFETY: queries on handles owned by the caller.
        unsafe {
            let devices = instance.enumerate_physical_devices().ctx("vkEnumeratePhysicalDevices")?;
            let mut candidates = Vec::new();
            for (index, &pd) in devices.iter().enumerate() {
                let props = instance.get_physical_device_properties(pd);
                let name = props.device_name_as_c_str().map(|c| c.to_string_lossy().into_owned()).unwrap_or_default();
                if surface.is_some() {
                    let exts = instance.enumerate_device_extension_properties(pd).unwrap_or_default();
                    if !has_ext(&exts, vk::KHR_SWAPCHAIN_NAME) {
                        log::debug!("{name}: no swapchain support");
                        continue;
                    }
                }
                let families = instance.get_physical_device_queue_family_properties(pd);
                let family = families.iter().enumerate().find_map(|(i, f)| {
                    let i = i as u32;
                    let graphics = f.queue_flags.contains(vk::QueueFlags::GRAPHICS);
                    let present = match surface {
                        Some(s) => surface_fn.get_physical_device_surface_support(pd, i, s).unwrap_or(false),
                        None => true,
                    };
                    (graphics && present).then_some(i)
                });
                let Some(family) = family else {
                    log::debug!("{name}: no graphics queue that can present");
                    continue;
                };
                let score = match props.device_type {
                    vk::PhysicalDeviceType::DISCRETE_GPU => 1000,
                    vk::PhysicalDeviceType::INTEGRATED_GPU => 500,
                    vk::PhysicalDeviceType::VIRTUAL_GPU => 100,
                    vk::PhysicalDeviceType::CPU => 10,
                    _ => 1,
                };
                candidates.push((index, pd, family, name, score));
            }
            if candidates.is_empty() {
                return Err(GfxError::Other("no Vulkan device can render to this window".into()));
            }
            let pref = preferred.trim();
            if !pref.is_empty() {
                let lower = pref.to_lowercase();
                let found = candidates
                    .iter()
                    .find(|c| pref.parse::<usize>().ok() == Some(c.0))
                    .or_else(|| candidates.iter().find(|c| c.3.to_lowercase().contains(&lower)));
                match found {
                    Some(c) => return Ok((c.1, c.2)),
                    None => log::warn!("GPU \"{pref}\" not found; choosing automatically"),
                }
            }
            // Highest score; the first one listed wins ties (the loader orders
            // devices sensibly, e.g. Mesa's device-select layer).
            let best = candidates.iter().max_by_key(|c| (c.4, std::cmp::Reverse(c.0))).unwrap();
            Ok((best.1, best.2))
        }
    }

    pub fn find_memory_type(&self, bits: u32, flags: vk::MemoryPropertyFlags) -> Option<u32> {
        (0..self.mem_props.memory_type_count)
            .find(|&i| bits & (1 << i) != 0 && self.mem_props.memory_types[i as usize].property_flags.contains(flags))
    }

    pub fn create_buffer(&self, size: u64, usage: vk::BufferUsageFlags) -> Result<Buffer> {
        // SAFETY: valid create infos; on error everything created is destroyed.
        unsafe {
            let d = &self.device;
            let info =
                vk::BufferCreateInfo::default().size(size.max(4)).usage(usage).sharing_mode(vk::SharingMode::EXCLUSIVE);
            let buffer = d.create_buffer(&info, None).ctx("vkCreateBuffer")?;
            let req = d.get_buffer_memory_requirements(buffer);
            let host = vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT;
            let Some(mt) = self.find_memory_type(req.memory_type_bits, host) else {
                d.destroy_buffer(buffer, None);
                return Err(GfxError::Other("no host-visible memory".into()));
            };
            let alloc = vk::MemoryAllocateInfo::default().allocation_size(req.size).memory_type_index(mt);
            let memory = match d.allocate_memory(&alloc, None) {
                Ok(m) => m,
                Err(e) => {
                    d.destroy_buffer(buffer, None);
                    return Err(GfxError::Vk(e, "vkAllocateMemory (buffer)"));
                }
            };
            let mapped = d
                .bind_buffer_memory(buffer, memory, 0)
                .and_then(|_| d.map_memory(memory, 0, vk::WHOLE_SIZE, vk::MemoryMapFlags::empty()));
            match mapped {
                Ok(ptr) => Ok(Buffer { buffer, memory, size, ptr: ptr as *mut u8 }),
                Err(e) => {
                    d.destroy_buffer(buffer, None);
                    d.free_memory(memory, None);
                    Err(GfxError::Vk(e, "binding/mapping buffer memory"))
                }
            }
        }
    }

    pub fn create_image(&self, w: u32, h: u32, format: vk::Format, usage: vk::ImageUsageFlags) -> Result<Image> {
        // SAFETY: valid create infos; on error everything created is destroyed.
        unsafe {
            let d = &self.device;
            let info = vk::ImageCreateInfo::default()
                .image_type(vk::ImageType::TYPE_2D)
                .format(format)
                .extent(vk::Extent3D { width: w, height: h, depth: 1 })
                .mip_levels(1)
                .array_layers(1)
                .samples(vk::SampleCountFlags::TYPE_1)
                .tiling(vk::ImageTiling::OPTIMAL)
                .usage(usage)
                .sharing_mode(vk::SharingMode::EXCLUSIVE)
                .initial_layout(vk::ImageLayout::UNDEFINED);
            let image = d.create_image(&info, None).ctx("vkCreateImage")?;
            let req = d.get_image_memory_requirements(image);
            let mt = self
                .find_memory_type(req.memory_type_bits, vk::MemoryPropertyFlags::DEVICE_LOCAL)
                .or_else(|| self.find_memory_type(req.memory_type_bits, vk::MemoryPropertyFlags::empty()));
            let Some(mt) = mt else {
                d.destroy_image(image, None);
                return Err(GfxError::Other("no memory type for image".into()));
            };
            let alloc = vk::MemoryAllocateInfo::default().allocation_size(req.size).memory_type_index(mt);
            let memory = match d.allocate_memory(&alloc, None) {
                Ok(m) => m,
                Err(e) => {
                    d.destroy_image(image, None);
                    return Err(GfxError::Vk(e, "vkAllocateMemory (image)"));
                }
            };
            if let Err(e) = d.bind_image_memory(image, memory, 0) {
                d.destroy_image(image, None);
                d.free_memory(memory, None);
                return Err(GfxError::Vk(e, "vkBindImageMemory"));
            }
            let view_info = vk::ImageViewCreateInfo::default()
                .image(image)
                .view_type(vk::ImageViewType::TYPE_2D)
                .format(format)
                .subresource_range(COLOR_RANGE);
            match d.create_image_view(&view_info, None) {
                Ok(view) => Ok(Image { image, memory, view, width: w, height: h }),
                Err(e) => {
                    d.destroy_image(image, None);
                    d.free_memory(memory, None);
                    Err(GfxError::Vk(e, "vkCreateImageView"))
                }
            }
        }
    }

    pub fn wait_idle(&self) {
        // SAFETY: the device is valid for the lifetime of `self`.
        unsafe {
            let _ = self.device.device_wait_idle();
        }
    }
}

impl Drop for Gpu {
    fn drop(&mut self) {
        // SAFETY: everything created from the device has been destroyed by
        // the renderer before the Gpu is dropped (it is the last field).
        unsafe {
            let _ = self.device.device_wait_idle();
            self.device.destroy_device(None);
            if let Some((du, m)) = self.debug.take() {
                du.destroy_debug_utils_messenger(m, None);
            }
            self.instance.destroy_instance(None);
        }
    }
}

pub const COLOR_RANGE: vk::ImageSubresourceRange = vk::ImageSubresourceRange {
    aspect_mask: vk::ImageAspectFlags::COLOR,
    base_mip_level: 0,
    level_count: 1,
    base_array_layer: 0,
    layer_count: 1,
};

/// A persistently mapped, host-coherent buffer.
pub struct Buffer {
    pub buffer: vk::Buffer,
    pub memory: vk::DeviceMemory,
    pub size: u64,
    ptr: *mut u8,
}

impl Buffer {
    /// The mapped memory.
    pub fn bytes_mut(&mut self) -> &mut [u8] {
        // SAFETY: `ptr` maps `size` bytes for the buffer's whole life and the
        // GPU is not using it while the CPU writes (callers wait on fences).
        unsafe { std::slice::from_raw_parts_mut(self.ptr, self.size as usize) }
    }

    pub fn bytes(&self) -> &[u8] {
        // SAFETY: as above.
        unsafe { std::slice::from_raw_parts(self.ptr, self.size as usize) }
    }

    pub fn destroy(self, d: &ash::Device) {
        // SAFETY: the caller guarantees the GPU no longer uses the buffer.
        unsafe {
            d.destroy_buffer(self.buffer, None);
            d.free_memory(self.memory, None);
        }
    }
}

pub struct Image {
    pub image: vk::Image,
    pub memory: vk::DeviceMemory,
    pub view: vk::ImageView,
    pub width: u32,
    pub height: u32,
}

impl Image {
    pub fn destroy(self, d: &ash::Device) {
        // SAFETY: the caller guarantees the GPU no longer uses the image.
        unsafe {
            d.destroy_image_view(self.view, None);
            d.destroy_image(self.image, None);
            d.free_memory(self.memory, None);
        }
    }
}

/// Image layout transition with the usual stage/access masks.
pub fn barrier(
    d: &ash::Device,
    cmd: vk::CommandBuffer,
    image: vk::Image,
    (old, src_access, src_stage): (vk::ImageLayout, vk::AccessFlags, vk::PipelineStageFlags),
    (new, dst_access, dst_stage): (vk::ImageLayout, vk::AccessFlags, vk::PipelineStageFlags),
) {
    let b = vk::ImageMemoryBarrier::default()
        .old_layout(old)
        .new_layout(new)
        .src_access_mask(src_access)
        .dst_access_mask(dst_access)
        .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
        .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
        .image(image)
        .subresource_range(COLOR_RANGE);
    // SAFETY: recording into a command buffer in the recording state.
    unsafe {
        d.cmd_pipeline_barrier(cmd, src_stage, dst_stage, vk::DependencyFlags::empty(), &[], &[], &[b]);
    }
}

/// List devices for `--list-gpus`.
pub fn list_gpus() -> Result<Vec<GpuInfo>> {
    let entry = load_entry()?;
    // SAFETY: a temporary instance used only for enumeration.
    unsafe {
        let exts = entry.enumerate_instance_extension_properties(None).unwrap_or_default();
        let portability = has_ext(&exts, vk::KHR_PORTABILITY_ENUMERATION_NAME);
        let ext_ptrs: Vec<*const c_char> =
            if portability { vec![vk::KHR_PORTABILITY_ENUMERATION_NAME.as_ptr()] } else { vec![] };
        let app = vk::ApplicationInfo::default().application_name(c"Ferrite").api_version(vk::API_VERSION_1_0);
        let info = vk::InstanceCreateInfo::default().application_info(&app).enabled_extension_names(&ext_ptrs).flags(
            if portability {
                vk::InstanceCreateFlags::ENUMERATE_PORTABILITY_KHR
            } else {
                vk::InstanceCreateFlags::empty()
            },
        );
        let instance = entry.create_instance(&info, None).ctx("vkCreateInstance")?;
        let mut out = Vec::new();
        for (index, pd) in instance.enumerate_physical_devices().unwrap_or_default().into_iter().enumerate() {
            let p = instance.get_physical_device_properties(pd);
            out.push(GpuInfo {
                index,
                name: p.device_name_as_c_str().map(|c| c.to_string_lossy().into_owned()).unwrap_or_default(),
                kind: p.device_type,
                api: p.api_version,
                driver: format!("{:#x}", p.driver_version),
            });
        }
        instance.destroy_instance(None);
        Ok(out)
    }
}
