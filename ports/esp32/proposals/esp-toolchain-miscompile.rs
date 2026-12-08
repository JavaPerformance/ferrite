//! Miscompile in the espup toolchain (rustc 1.97.0-nightly 8ea53bcd7 2026-07-08, "1.97.0.0",
//! esp LLVM 21.1.3) for x86_64: this copy of zx's Timing::contention_table() leaves about
//! a third of the table uninitialised (random values, different on every run). rustc 1.99
//! (system toolchain) is correct; the Xtensa build passes the firmware's core self-test.
//!   rustc +esp -O --edition 2024 proposals/esp-toolchain-miscompile.rs -o /tmp/m && /tmp/m   (wrong entries > 0)
//!   rustc -O --edition 2024 proposals/esp-toolchain-miscompile.rs -o /tmp/m && /tmp/m        (0)
#[derive(Clone, Copy, PartialEq)]
enum Kind { None, Ula, GateArray }
struct Timing { frame_len: u32, line_len: u32, contention_start: u32, kind: Kind }
impl Timing {
    #[inline(never)]
    fn contention_table(&self) -> Vec<u8> {
        let mut table = vec![0u8; 2 * self.frame_len as usize + 1024];
        let pattern: [u8; 8] = match self.kind {
            Kind::None => return table,
            Kind::Ula => [6, 5, 4, 3, 2, 1, 0, 0],
            Kind::GateArray => [1, 0, 7, 6, 5, 4, 3, 2],
        };
        for line in 0..192u32 {
            let start = self.contention_start + line * self.line_len;
            for i in 0..128u32 {
                table[(start + i) as usize] = pattern[(i % 8) as usize];
            }
            if self.kind == Kind::GateArray {
                table[(start + 128) as usize] = 1;
            }
        }
        table
    }
}
fn main() {
    let k = if std::env::args().count() > 5 { Kind::GateArray } else { Kind::Ula };
    let t = Timing { frame_len: 69_888, line_len: 224, contention_start: 14_335, kind: k };
    let tab = std::hint::black_box(t.contention_table());
    let bad = (0..192u32).flat_map(|l| (0..128u32).map(move |i| (l, i))).filter(|&(l, i)| tab[(14_335 + l * 224 + i) as usize] != [6, 5, 4, 3, 2, 1, 0, 0][(i % 8) as usize]).count();
    println!("table[14345] = {} (expect 4), wrong entries: {}", tab[14345], bad);
}
