//! Supply actual pixels even when Ferrite is launched directly from a checkout.
//! Older compositors look up the desktop entry using the window's app_id.
use std::io::Write;
use std::os::fd::AsFd;

use raw_window_handle::{HasDisplayHandle, RawDisplayHandle};
use wayland_client::backend::{Backend, ObjectId};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{wl_buffer, wl_registry, wl_shm, wl_shm_pool};
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, delegate_noop};
use wayland_protocols::xdg::shell::client::xdg_toplevel::XdgToplevel;
use wayland_protocols::xdg::toplevel_icon::v1::client::{
    xdg_toplevel_icon_manager_v1::XdgToplevelIconManagerV1, xdg_toplevel_icon_v1::XdgToplevelIconV1,
};
use winit::event_loop::OwnedDisplayHandle;
use winit::platform::wayland::WindowExtWayland;
use winit::window::Window;

struct Events;
impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Events {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
delegate_noop!(Events: ignore wl_shm::WlShm);
delegate_noop!(Events: ignore wl_shm_pool::WlShmPool);
delegate_noop!(Events: ignore wl_buffer::WlBuffer);
delegate_noop!(Events: ignore XdgToplevelIconManagerV1);
delegate_noop!(Events: ignore XdgToplevelIconV1);

pub struct WindowIcon {
    manager: XdgToplevelIconManagerV1,
    icon: XdgToplevelIconV1,
    buffers: Vec<wl_buffer::WlBuffer>,
    connection: Connection,
    // Must outlive the guest backend above. winit owns the display and its event loop.
    _display: OwnedDisplayHandle,
}

impl WindowIcon {
    pub fn new(display: OwnedDisplayHandle) -> Option<Self> {
        let RawDisplayHandle::Wayland(raw) = display.display_handle().ok()?.as_raw() else { return None };
        // SAFETY: the owned display is retained until all borrowed proxies have been dropped.
        let backend = unsafe { Backend::from_foreign_display(raw.display.as_ptr().cast()) };
        let connection = Connection::from_backend(backend);
        let (globals, queue) = registry_queue_init::<Events>(&connection).ok()?;
        let qh = queue.handle();
        let manager = globals.bind::<XdgToplevelIconManagerV1, _, _>(&qh, 1..=1, ());
        let Ok(manager) = manager else {
            globals.destroy();
            return None;
        };
        let shm = globals.bind::<wl_shm::WlShm, _, _>(&qh, 1..=2, ());
        globals.destroy();
        let Ok(shm) = shm else {
            manager.destroy();
            return None;
        };

        let result = Self::create_pixels(&shm, &manager, &qh);
        if shm.version() >= 2 {
            shm.release();
        }
        match result {
            Ok((icon, buffers)) => Some(Self { manager, icon, buffers, connection, _display: display }),
            Err(error) => {
                manager.destroy();
                log::warn!("Wayland window icon: {error}");
                None
            }
        }
    }

    fn create_pixels(
        shm: &wl_shm::WlShm,
        manager: &XdgToplevelIconManagerV1,
        qh: &QueueHandle<Events>,
    ) -> std::io::Result<(XdgToplevelIconV1, Vec<wl_buffer::WlBuffer>)> {
        let mut file = tempfile::tempfile()?;
        let mut offsets = Vec::new();
        let mut offset = 0;
        for &(size, png) in super::DESKTOP_ICONS {
            let image = zx_gfx::Image::decode_png(png).expect("embedded icon PNG");
            assert_eq!((image.width, image.height), (size as usize, size as usize));
            let mut pixels = Vec::with_capacity(image.data.len());
            for px in image.data.chunks_exact(4) {
                // wl_shm ARGB8888 is native-endian and premultiplied.
                let a = u32::from(px[3]);
                let channel = |value| (u32::from(value) * a + 127) / 255;
                let argb = a << 24 | channel(px[0]) << 16 | channel(px[1]) << 8 | channel(px[2]);
                pixels.extend_from_slice(&argb.to_ne_bytes());
            }
            file.write_all(&pixels)?;
            offsets.push((size as i32, offset));
            offset += pixels.len() as i32;
        }
        let pool = shm.create_pool(file.as_fd(), offset, qh, ());
        let icon = manager.create_icon(qh, ());
        icon.set_name(super::APP_ID.into());
        let mut buffers = Vec::new();
        for (side, offset) in offsets {
            let buffer = pool.create_buffer(offset, side, side, side * 4, wl_shm::Format::Argb8888, qh, ());
            icon.add_buffer(&buffer, 1);
            buffers.push(buffer);
        }
        pool.destroy();
        Ok((icon, buffers))
    }

    pub fn apply(&self, window: &Window) {
        let Some(raw) = window.xdg_toplevel() else { return };
        // SAFETY: winit lends this live xdg_toplevel for the duration of the window borrow.
        let Ok(id) = (unsafe { ObjectId::from_ptr(XdgToplevel::interface(), raw.as_ptr().cast()) }) else { return };
        if let Ok(toplevel) = XdgToplevel::from_id(&self.connection, id) {
            self.manager.set_icon(&toplevel, Some(&self.icon));
            // Publish before Vulkan initialisation or the next event-loop iteration.
            let _ = self.connection.flush();
        }
    }
}

impl Drop for WindowIcon {
    fn drop(&mut self) {
        self.icon.destroy();
        for buffer in &self.buffers {
            buffer.destroy();
        }
        self.manager.destroy();
        let _ = self.connection.flush();
    }
}
