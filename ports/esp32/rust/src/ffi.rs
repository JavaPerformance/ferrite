//! The C side: ESP-IDF functions, the shared components (amoled, hostlink,
#![allow(dead_code)]
//! appswitch) and the FreeRTOS helpers in main/main.c.

use core::ffi::c_void;

#[repr(C)]
#[derive(Default, Clone, Copy)]
pub struct HostlinkKey {
    pub usage: u16,
    pub down: bool,
}

#[repr(C)]
pub struct HostlinkFile {
    pub name: [u8; 64],
    /// Heap (PSRAM), to be freed with `free`.
    pub data: *mut u8,
    pub len: usize,
}

pub const MALLOC_CAP_8BIT: u32 = 1 << 2;
pub const MALLOC_CAP_DMA: u32 = 1 << 3;
pub const MALLOC_CAP_SPIRAM: u32 = 1 << 10;
pub const MALLOC_CAP_INTERNAL: u32 = 1 << 11;

pub const AMOLED_WIDTH: usize = 536;
pub const AMOLED_HEIGHT: usize = 240;
pub const AMOLED_STRIP_PIXELS: usize = AMOLED_WIDTH * 16;

unsafe extern "C" {
    pub fn esp_timer_get_time() -> i64;
    pub fn free(p: *mut c_void);
    pub fn heap_caps_malloc(size: usize, caps: u32) -> *mut c_void;
    pub fn heap_caps_aligned_alloc(align: usize, size: usize, caps: u32) -> *mut c_void;
    pub fn heap_caps_realloc(p: *mut c_void, size: usize, caps: u32) -> *mut c_void;
    pub fn heap_caps_free(p: *mut c_void);
    pub fn heap_caps_get_free_size(caps: u32) -> usize;
    pub fn heap_caps_get_largest_free_block(caps: u32) -> usize;

    pub fn hostlink_get_key(ev: *mut HostlinkKey) -> bool;
    pub fn hostlink_get_file(f: *mut HostlinkFile) -> bool;
    pub fn hostlink_get_cmd(buf: *mut u8, len: usize) -> bool;

    pub fn appswitch_to_other();
    pub fn appswitch_poll(a: bool, b: bool, now_us: i64) -> bool;

    pub fn amoled_begin(x: i32, y: i32, w: i32, h: i32);
    pub fn amoled_buffer() -> *mut u16;
    pub fn amoled_send(buf: *mut u16, pixels: usize);
    pub fn amoled_end();

    // main/main.c
    pub fn fe_frame_post();
    pub fn fe_frame_wait();
    pub fn fe_idle_post();
    pub fn fe_idle_wait(ms: u32) -> bool;
    pub fn fe_tick_wait();
    pub fn fe_delay_ms(ms: u32);
    pub fn fe_stack_free() -> u32;
    pub fn fe_cycles() -> u32;
    pub fn fe_is_psram(p: *const c_void) -> bool;
    pub fn fe_set_frame_period(us: u32);
    pub fn fe_button_down(which: i32) -> bool;
    pub fn fe_serialize() -> bool;
}

/// Microseconds since boot.
#[inline]
pub fn now_us() -> i64 {
    unsafe { esp_timer_get_time() }
}

/// CPU cycles (240 per microsecond), wrapping.
#[inline]
pub fn cycles() -> u32 {
    unsafe { fe_cycles() }
}
