//! The window manager, desktop launcher and release bundles share this artwork.
use winit::window::{Icon, Window, WindowAttributes};

#[cfg(target_os = "linux")]
const APP_ID: &str = "ferrite";
macro_rules! png {
    ($size:literal) => {
        include_bytes!(concat!("../../../tools/package/assets/ferrite-", $size, ".png"))
    };
}
const WINDOW_PNG: &[u8] = png!("256");

pub fn window_attributes() -> WindowAttributes {
    let image = zx_gfx::Image::decode_png(WINDOW_PNG).expect("embedded Ferrite icon");
    let icon = Icon::from_rgba(image.data, image.width as u32, image.height as u32).expect("square RGBA icon");
    let attrs = Window::default_attributes();
    #[cfg(target_os = "linux")]
    // winit uses this name for xdg-shell app_id and X11 WM_CLASS.
    let attrs = winit::platform::wayland::WindowAttributesExtWayland::with_name(attrs, APP_ID, APP_ID);
    #[cfg(windows)]
    let attrs = winit::platform::windows::WindowAttributesExtWindows::with_taskbar_icon(attrs, Some(icon.clone()));
    attrs.with_window_icon(Some(icon))
}

#[cfg(target_os = "linux")]
const DESKTOP_ICONS: &[(u32, &[u8])] = &[
    (16, png!("16")),
    (32, png!("32")),
    (48, png!("48")),
    (64, png!("64")),
    (128, png!("128")),
    (256, WINDOW_PNG),
    (512, png!("512")),
];

#[cfg(target_os = "linux")]
pub mod wayland;

#[cfg(target_os = "linux")]
pub mod launcher;
