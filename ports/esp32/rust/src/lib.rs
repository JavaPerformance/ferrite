//! Ferrite ZX Spectrum for the LilyGO T-Display-S3 AMOLED (ESP32-S3, ESP-IDF, std).
//!
//! A staticlib linked into the ESP-IDF project next to the C glue in
//! main/main.c, which runs the two entry points below as FreeRTOS tasks.

mod alloc;
mod app;
mod display;
mod ffi;
mod keymap;
mod selftest;

#[global_allocator]
static ALLOC: alloc::EspAlloc = alloc::EspAlloc;

/// Emulator task (core 1). Never returns.
#[unsafe(no_mangle)]
pub extern "C" fn ferrite_emu_main() {
    app::emu_main()
}

/// Display task (core 0). Never returns.
#[unsafe(no_mangle)]
pub extern "C" fn ferrite_display_main() {
    display::display_main()
}
