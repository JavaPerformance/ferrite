//! Host: prints the core self-test hashes (src/selftest.rs) for this compiler; the
//! firmware compares against the values from a known-good compiler.
//!   cargo +stable run --release --target x86_64-unknown-linux-gnu --example selftest
#[path = "../src/selftest.rs"]
mod selftest;
fn main() {
    println!("boot {:08x} (expected {:08x})", selftest::run(), selftest::EXPECTED);
    for ((name, h), want) in selftest::run_full().into_iter().zip(selftest::EXPECTED_FULL) {
        println!("{name:12} {h:08x} (expected {want:08x})");
    }
}
