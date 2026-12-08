//! ZX0: round trips in every mode, compression ratios, and the parser
//! against the exact optimal parse.

mod common;

use common::*;
use zx_pack::zx0::{self, Options};

fn inputs() -> Vec<(String, Vec<u8>)> {
    let mut v: Vec<(String, Vec<u8>)> = vec![
        ("empty".into(), vec![]),
        ("1 byte".into(), vec![0x42]),
        ("2 bytes".into(), vec![1, 2]),
        ("run 1000 x 0".into(), vec![0; 1000]),
        ("run 70000 x 0xAA".into(), vec![0xAA; 70000]),
        ("ABAB...".into(), b"AB".repeat(500)),
        ("random 1 KB".into(), random(1024, 1)),
        ("random 5 KB".into(), random(5000, 2)),
        ("text".into(), TEXT.as_bytes().to_vec()),
        ("48K ROM".into(), ROM_48.to_vec()),
        ("128K ROM 0".into(), ROM_128_0.to_vec()),
        ("boot screen".into(), boot_screen()),
        ("synthetic screen".into(), synthetic_screen()),
    ];
    // Runs mixed with noise, and bytes 0..255 repeated with variations.
    let mut mixed = Vec::new();
    for i in 0..40 {
        mixed.extend(std::iter::repeat_n(i as u8, i * 7 % 23 + 1));
        mixed.extend(random(i % 9, i as u64));
        mixed.extend_from_slice(&TEXT.as_bytes()[i * 13..i * 13 + 20]);
    }
    v.push(("mixed".into(), mixed));
    let mut ramp: Vec<u8> = (0..=255).collect();
    for k in 0..20 {
        let mut copy: Vec<u8> = (0..=255).collect();
        copy[k * 11 % 256] ^= 0x55;
        ramp.extend(copy);
    }
    v.push(("ramp + single-byte edits".into(), ramp));
    v.extend(real_tape_blocks());
    v
}

fn modes() -> Vec<(&'static str, Options)> {
    vec![
        ("optimal", Options::default()),
        ("backwards", Options::backwards()),
        ("classic", Options { classic: true, ..Default::default() }),
        ("quick", Options::quick()),
        ("quick backwards", Options { quick: true, backwards: true, ..Default::default() }),
    ]
}

#[test]
fn round_trips_all_modes() {
    for (name, data) in inputs() {
        for (mode, opts) in modes() {
            let c = zx0::compress_with(&data, &opts);
            let back = zx0::decompress_with(&c.data, &opts).unwrap_or_else(|e| panic!("{name} {mode}: {e}"));
            assert!(back == data, "{name} {mode}: round trip differs");
            if data.is_empty() {
                assert!(c.data.is_empty());
            }
        }
    }
}

#[test]
fn modes_are_not_interchangeable() {
    // Version 2 and classic differ in the offset MSB bits; a stream with
    // a far match decodes wrongly (or fails) in the other version.
    let data = ROM_48[..4096].to_vec();
    let v2 = zx0::compress(&data);
    let classic = zx0::compress_with(&data, &Options { classic: true, ..Default::default() });
    assert_ne!(v2, classic.data);
    let wrong = zx0::decompress_with(&v2, &Options { classic: true, ..Default::default() });
    assert!(wrong.as_ref().map_or(true, |w| *w != data));
}

/// Places the compressed data so it ends `delta` bytes after the output
/// (forward) or starts `delta` bytes before it (backwards) in one buffer
/// and decompresses in place, like the Z80 does.
fn in_place(data: &[u8], opts: &Options) -> Option<Vec<u8>> {
    let c = zx0::compress_with(data, opts);
    in_place_with(data, &c.data, c.delta, opts.backwards)
}

/// Decompress `stream` inside one buffer with margin `delta`; `None` if
/// the decoder runs off the buffer.
fn in_place_with(data: &[u8], stream: &[u8], delta: usize, back: bool) -> Option<Vec<u8>> {
    let (n, len) = (data.len(), stream.len());
    if back {
        // Output at [base, base + n), compressed at [base - delta, ...).
        let base = len + delta;
        let mut mem = vec![0u8; base + n + len];
        mem[base - delta..base - delta + len].copy_from_slice(stream);
        let (mut src, mut out) = (base - delta + len, base + n);
        simulate(&mut mem, &mut src, &mut out, true)?;
        Some(mem[base..base + n].to_vec())
    } else {
        // Output at [base, base + n), compressed ending at base + n + delta.
        let base = len;
        let mut mem = vec![0u8; base + n + delta];
        let start = base + n + delta - len;
        mem[start..].copy_from_slice(stream);
        let (mut src, mut out) = (start, base);
        simulate(&mut mem, &mut src, &mut out, false)?;
        Some(mem[base..base + n].to_vec())
    }
}

/// A byte-by-byte ZX0 decoder working inside one buffer (both pointers
/// move up for forward streams, down for backwards ones), like the Z80
/// routines. `None` if it runs off the buffer.
fn simulate(mem: &mut [u8], src: &mut usize, dst: &mut usize, back: bool) -> Option<()> {
    let mut bits = 0u8;
    let mut mask = 0u8;
    let mut backtrack = false;
    let mut last = 0u8;
    let read = |mem: &[u8], src: &mut usize| -> Option<u8> {
        if back {
            *src = src.checked_sub(1)?;
            mem.get(*src).copied()
        } else {
            *src += 1;
            mem.get(*src - 1).copied()
        }
    };
    macro_rules! bit {
        () => {{
            if backtrack {
                backtrack = false;
                last & 1 != 0
            } else {
                if mask == 0 {
                    bits = read(mem, src)?;
                    mask = 0x80;
                }
                let b = bits & mask != 0;
                mask >>= 1;
                b
            }
        }};
    }
    macro_rules! elias {
        ($inv:expr) => {{
            let mut v = 1usize;
            while bit!() == back {
                v = v << 1 | (bit!() != $inv) as usize;
                if v > 1 << 20 {
                    return None;
                }
            }
            v
        }};
    }
    let put = |mem: &mut [u8], dst: &mut usize, v: u8| -> Option<()> {
        if back {
            *dst = dst.checked_sub(1)?;
            *mem.get_mut(*dst)? = v;
        } else {
            *mem.get_mut(*dst)? = v;
            *dst += 1;
        }
        Some(())
    };
    let mut offset = 1usize;
    let mut state = 0; // 0 literal, 1 rep, 2 new
    loop {
        if state == 0 {
            let n = elias!(false);
            for _ in 0..n {
                let b = read(mem, src)?;
                put(mem, dst, b)?;
            }
            state = if bit!() { 2 } else { 1 };
            continue;
        }
        let len = if state == 1 {
            elias!(false)
        } else {
            let msb = elias!(!back);
            if msb == 256 {
                return Some(());
            }
            if msb > 256 {
                return None;
            }
            let lsb = read(mem, src)? as usize;
            last = lsb as u8;
            offset = if back { (msb - 1) * 128 + (lsb >> 1) + 1 } else { msb * 128 - (lsb >> 1) };
            backtrack = true;
            elias!(false) + 1
        };
        for _ in 0..len {
            let from = if back { *dst + offset - 1 } else { dst.checked_sub(offset)? };
            let b = *mem.get(from)?;
            put(mem, dst, b)?;
        }
        state = if bit!() { 2 } else { 0 };
    }
}

#[test]
fn delta_allows_in_place_decompression() {
    for (name, data) in inputs() {
        if data.is_empty() {
            continue;
        }
        for (mode, opts) in [("forward", Options::default()), ("backwards", Options::backwards())] {
            assert!(in_place(&data, &opts).as_deref() == Some(&data[..]), "{name} {mode}: in-place decompression failed");
        }
    }
}

#[test]
fn delta_is_tight() {
    // One byte less than delta must break in-place decompression for at
    // least some inputs (otherwise delta is needlessly large).
    let mut broke = 0;
    for (_, data) in inputs() {
        let c = zx0::compress_with(&data, &Options::default());
        if data.is_empty() || c.delta == 0 {
            continue;
        }
        if in_place_with(&data, &c.data, c.delta - 1, false).as_deref() != Some(&data[..]) {
            broke += 1;
        }
    }
    assert!(broke > 0);
}

#[test]
fn corrupt_streams_are_errors() {
    let c = zx0::compress(TEXT.as_bytes());
    for cut in [1, c.len() / 2, c.len() - 1] {
        assert!(zx0::decompress(&c[..cut]).is_err(), "truncated at {cut}");
    }
    // A copy before the start of the output.
    let bad = [0x40, b'A', 0x00, 0x00];
    assert!(zx0::decompress(&bad).is_err());
}

#[test]
fn compression_ratios() {
    eprintln!("{:<44} {:>7} {:>7} {:>7} {:>7} {:>7}  delta", "input", "bytes", "zx0", "back", "quick", "%");
    for (name, data) in inputs() {
        if data.is_empty() {
            continue;
        }
        let t = std::time::Instant::now();
        let c = zx0::compress_with(&data, &Options::default());
        let el = t.elapsed();
        let b = zx0::compress_with(&data, &Options::backwards());
        let q = zx0::compress_with(&data, &Options::quick());
        eprintln!(
            "{:<44} {:>7} {:>7} {:>7} {:>7} {:>6.1}%  {} ({:.0} ms)",
            name,
            data.len(),
            c.data.len(),
            b.data.len(),
            q.data.len(),
            100.0 * c.data.len() as f64 / data.len() as f64,
            c.delta,
            el.as_secs_f64() * 1000.0
        );
        assert!(q.data.len() >= c.data.len() * 99 / 100, "{name}: quick beats optimal by >1%");
    }
}

#[test]
fn near_optimal_against_exact_parse() {
    // Small slices of real data: the exact parse is O(n * window).
    let boot = boot_screen();
    let synth = synthetic_screen();
    let mut cases: Vec<(String, Vec<u8>)> = vec![
        ("ROM 0000-07FF".into(), ROM_48[..0x800].to_vec()),
        ("ROM 1000-17FF".into(), ROM_48[0x1000..0x1800].to_vec()),
        ("ROM 3000-37FF".into(), ROM_48[0x3000..0x3800].to_vec()),
        ("ROM font".into(), ROM_48[0x3D00..0x4000].to_vec()),
        ("text".into(), TEXT.as_bytes()[..1500].to_vec()),
        ("synthetic screen pixels".into(), synth[2048..4096].to_vec()),
        ("synthetic screen attributes".into(), synth[6144..].to_vec()),
        ("boot screen tail".into(), boot[4096..].to_vec()),
        ("ramp edits".into(), (0..1500).map(|i: usize| (i % 251) as u8 ^ (i.is_multiple_of(97) as u8)).collect()),
        ("random".into(), random(600, 9)),
    ];
    for (name, d) in real_tape_blocks() {
        cases.push((format!("{name} first 2 KB"), d[..2048].to_vec()));
    }
    let mut total_opt = 0;
    let mut total_ours = 0;
    for (name, data) in cases {
        let exact = exact::optimal_size(&data, zx0::MAX_OFFSET);
        let ours = zx0::compress(&data).len();
        eprintln!("{name:<44} {:>5} -> exact {exact:>5}, ours {ours:>5} (+{})", data.len(), ours as i64 - exact as i64);
        assert!(ours >= exact, "{name}: below the optimum? exact {exact}, ours {ours}");
        assert!(ours * 1000 <= exact * 1010, "{name}: more than 1% above optimal ({ours} vs {exact})");
        total_opt += exact;
        total_ours += ours;
    }
    eprintln!("total: exact {total_opt}, ours {total_ours} (+{:.3}%)", 100.0 * (total_ours as f64 / total_opt as f64 - 1.0));
}
