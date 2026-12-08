//! Core self-test: the emulation hashed frame by frame and compared with hashes from
//! a host build with a known-good compiler (examples/selftest.rs prints them). A
//! miscompiled core (see README: the espup toolchain's x86_64 contention-table bug)
//! gives other values.
//!
//! * `run()` (at boot): 60 frames of a 48K power-on (the ROM's RAM test runs through
//!   contended memory and writes the screen).
//! * `run_full()` ("selftest full" command): also 128K + AY (qemu/test128.z80, a 128
//!   BASIC PLAY loop), tape loading through the ROM (hello.tap) and a game loaded
//!   from a TZX with its own loader (Horace Goes to the Tower).

const TEST128: &[u8] = include_bytes!("../../qemu/test128.z80");
const HELLO: &[u8] = include_bytes!("../../../../../spectrum/examples/hello.tap");
const HORACE: &[u8] = include_bytes!("../../../../../spectrum/games/horace-goes-to-the-tower/horace.tzx");

struct Fnv(u32);

impl Fnv {
    fn mix(&mut self, v: u32) {
        for b in v.to_le_bytes() {
            self.0 = (self.0 ^ b as u32).wrapping_mul(0x0100_0193);
        }
    }
}

fn frames(m: &mut zx::Machine, n: usize, h: &mut Fnv) {
    for _ in 0..n {
        m.run_frame();
        let c = m.cpu();
        h.mix(m.frame_tstate());
        h.mix(c.pc as u32);
        h.mix(c.hl as u32);
        h.mix(c.af as u32);
        h.mix(c.r as u32);
    }
    for &p in m.framebuffer() {
        h.mix(p);
    }
}

fn case(model: zx::Model, file: Option<(&str, &[u8])>, n: usize) -> u32 {
    let mut m = Box::new(zx::Machine::new(model));
    let mut h = Fnv(0x811C_9DC5);
    if let Some((name, data)) = file {
        frames(&mut m, 20, &mut h);
        m.load_file(name, data).expect("self-test file");
    }
    frames(&mut m, n, &mut h);
    h.0
}

pub fn run() -> u32 {
    case(zx::Model::Spectrum48k, None, 60)
}

pub fn run_full() -> Vec<(&'static str, u32)> {
    vec![
        ("48k boot", run()),
        ("128k boot", case(zx::Model::Spectrum128k, None, 150)),
        ("128k PLAY", case(zx::Model::Spectrum48k, Some(("test128.z80", TEST128)), 150)),
        ("hello.tap", case(zx::Model::Spectrum48k, Some(("hello.tap", HELLO)), 400)),
        ("horace.tzx", case(zx::Model::Spectrum48k, Some(("horace.tzx", HORACE)), 600)),
    ]
}

/// Expected `run()` / `run_full()` results (rustc 1.99 on x86_64, which compiles the
/// core correctly).
pub const EXPECTED: u32 = 0x9801_4552;
pub const EXPECTED_FULL: &[u32] = &[0x9801_4552, 0x54DF_2822, 0xAB18_5D7F, 0x9288_1386, 0x9B79_B3AD];
