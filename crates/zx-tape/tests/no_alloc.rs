//! advance() and next_edge() must not allocate. A counting global allocator
//! (this test binary only) checks it while a mixed tape plays.

mod common;
use common::*;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

struct Counting;

thread_local! {
    static ARMED: Cell<bool> = const { Cell::new(false) };
    static COUNT: Cell<u64> = const { Cell::new(0) };
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if ARMED.with(|a| a.get()) {
            COUNT.with(|c| c.set(c.get() + 1));
        }
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static GLOBAL: Counting = Counting;

#[test]
fn playback_does_not_allocate() {
    let img = tzx(&[
        b10(5, &header(0, "x", 3, 0, 3)),
        b11(
            Turbo {
                pilot_count: 300,
                pause: 2,
                ..ROM
            },
            &noise(20, 1),
        ),
        b24(3),
        b12(700, 9),
        b13(&[1, 2, 3]),
        b25(),
        b15(79, 1, 3, &noise(10, 2)),
        b18(1, 44100, true, &[5, 6, 7, 300, 2]),
        b19_rom(1, &rom_block(0xFF, &[1, 2])),
        b2b(true),
        b20(0),
        b12(1000, 3),
    ]);
    let mut p = player(&img, "t.tzx", HZ128);
    p.set_48k_mode(true);
    p.play();
    let mut x = 7u32;
    let mut steps = 0;
    ARMED.with(|a| a.set(true));
    while !p.at_end() && steps < 2_000_000 {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        match p.next_edge() {
            Some(d) if x & 1 == 0 => {
                p.advance(d);
            }
            _ => {
                p.advance(x % 4000);
            }
        }
        let _ = p.level();
        if !p.is_playing() {
            p.take_stop_event();
            p.play();
        }
        steps += 1;
    }
    ARMED.with(|a| a.set(false));
    assert!(p.at_end());
    assert_eq!(COUNT.with(|c| c.get()), 0, "allocations during playback");
}
