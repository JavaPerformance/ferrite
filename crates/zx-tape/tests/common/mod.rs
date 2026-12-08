//! Test support: image builders and a reference decoder that works only
//! from the edge stream (pulse widths), independent of the player.

#![allow(dead_code)]

use zx_tape::{Tape, TapePlayer};

pub const HZ48: f64 = 3_500_000.0;
pub const HZ128: f64 = 3_546_900.0;

// ------------------------------------------------------------------ bytes

pub fn checksum(b: &[u8]) -> u8 {
    b.iter().fold(0, |a, &x| a ^ x)
}

/// Flag + data + checksum.
pub fn rom_block(flag: u8, data: &[u8]) -> Vec<u8> {
    let mut v = vec![flag];
    v.extend_from_slice(data);
    v.push(checksum(&v));
    v
}

/// A ROM header block (19 bytes).
pub fn header(kind: u8, name: &str, len: u16, p1: u16, p2: u16) -> Vec<u8> {
    let mut h = vec![kind];
    let mut n = name.as_bytes().to_vec();
    n.resize(10, b' ');
    h.extend_from_slice(&n);
    h.extend_from_slice(&len.to_le_bytes());
    h.extend_from_slice(&p1.to_le_bytes());
    h.extend_from_slice(&p2.to_le_bytes());
    rom_block(0, &h)
}

/// Deterministic pseudo-random bytes.
pub fn noise(n: usize, seed: u32) -> Vec<u8> {
    let mut x = seed.max(1);
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            (x >> 8) as u8
        })
        .collect()
}

pub fn tap(blocks: &[Vec<u8>]) -> Vec<u8> {
    let mut v = Vec::new();
    for b in blocks {
        v.extend_from_slice(&(b.len() as u16).to_le_bytes());
        v.extend_from_slice(b);
    }
    v
}

// ------------------------------------------------------------------ TZX

pub fn tzx(blocks: &[Vec<u8>]) -> Vec<u8> {
    let mut v = b"ZXTape!\x1a\x01\x14".to_vec();
    for b in blocks {
        v.extend_from_slice(b);
    }
    v
}

fn w(v: &mut Vec<u8>, x: u16) {
    v.extend_from_slice(&x.to_le_bytes());
}
fn d(v: &mut Vec<u8>, x: u32) {
    v.extend_from_slice(&x.to_le_bytes());
}
fn t3(v: &mut Vec<u8>, x: u32) {
    v.extend_from_slice(&x.to_le_bytes()[..3]);
}

pub fn b10(pause: u16, data: &[u8]) -> Vec<u8> {
    let mut v = vec![0x10];
    w(&mut v, pause);
    w(&mut v, data.len() as u16);
    v.extend_from_slice(data);
    v
}

#[derive(Clone, Copy, Debug)]
pub struct Turbo {
    pub pilot: u16,
    pub sync1: u16,
    pub sync2: u16,
    pub zero: u16,
    pub one: u16,
    pub pilot_count: u16,
    pub used: u8,
    pub pause: u16,
}

pub const ROM: Turbo = Turbo {
    pilot: 2168,
    sync1: 667,
    sync2: 735,
    zero: 855,
    one: 1710,
    pilot_count: 3223,
    used: 8,
    pause: 1000,
};

pub fn b11(t: Turbo, data: &[u8]) -> Vec<u8> {
    let mut v = vec![0x11];
    for x in [t.pilot, t.sync1, t.sync2, t.zero, t.one, t.pilot_count] {
        w(&mut v, x);
    }
    v.push(t.used);
    w(&mut v, t.pause);
    t3(&mut v, data.len() as u32);
    v.extend_from_slice(data);
    v
}

pub fn b12(len: u16, count: u16) -> Vec<u8> {
    let mut v = vec![0x12];
    w(&mut v, len);
    w(&mut v, count);
    v
}

pub fn b13(pulses: &[u16]) -> Vec<u8> {
    let mut v = vec![0x13, pulses.len() as u8];
    for &p in pulses {
        w(&mut v, p);
    }
    v
}

pub fn b14(zero: u16, one: u16, used: u8, pause: u16, data: &[u8]) -> Vec<u8> {
    let mut v = vec![0x14];
    w(&mut v, zero);
    w(&mut v, one);
    v.push(used);
    w(&mut v, pause);
    t3(&mut v, data.len() as u32);
    v.extend_from_slice(data);
    v
}

pub fn b15(tps: u16, pause: u16, used: u8, data: &[u8]) -> Vec<u8> {
    let mut v = vec![0x15];
    w(&mut v, tps);
    w(&mut v, pause);
    v.push(used);
    t3(&mut v, data.len() as u32);
    v.extend_from_slice(data);
    v
}

/// CSW RLE encoding of pulse lengths.
pub fn rle(pulses: &[u32]) -> Vec<u8> {
    let mut v = Vec::new();
    for &p in pulses {
        if (1..=255).contains(&p) {
            v.push(p as u8);
        } else {
            v.push(0);
            d(&mut v, p);
        }
    }
    v
}

pub fn zlib(data: &[u8]) -> Vec<u8> {
    miniz_oxide::deflate::compress_to_vec_zlib(data, 6)
}

pub fn b18(pause: u16, rate: u32, z: bool, pulses: &[u32]) -> Vec<u8> {
    let raw = rle(pulses);
    let data = if z { zlib(&raw) } else { raw };
    let mut v = vec![0x18];
    d(&mut v, 10 + data.len() as u32);
    w(&mut v, pause);
    t3(&mut v, rate);
    v.push(if z { 2 } else { 1 });
    d(&mut v, pulses.len() as u32);
    v.extend_from_slice(&data);
    v
}

pub struct Sym {
    pub flags: u8,
    pub pulses: Vec<u16>,
}

pub fn sym(flags: u8, pulses: &[u16]) -> Sym {
    Sym {
        flags,
        pulses: pulses.to_vec(),
    }
}

/// TZX 0x19. `pilot`: (symbol, repeat) stream; `data`: symbol values,
/// packed with ceil(log2(ASD)) bits each.
pub fn b19(
    pause: u16,
    pilot_syms: &[Sym],
    pilot: &[(u8, u16)],
    data_syms: &[Sym],
    data: &[usize],
) -> Vec<u8> {
    let npp = pilot_syms.iter().map(|s| s.pulses.len()).max().unwrap_or(0);
    let npd = data_syms.iter().map(|s| s.pulses.len()).max().unwrap_or(0);
    let asd = data_syms.len();
    let mut nb = 0;
    while (1usize << nb) < asd {
        nb += 1;
    }
    let mut body = Vec::new();
    w(&mut body, pause);
    d(&mut body, pilot.len() as u32);
    body.push(npp as u8);
    body.push(pilot_syms.len() as u8);
    d(&mut body, data.len() as u32);
    body.push(npd as u8);
    body.push(asd as u8);
    let symdefs = |body: &mut Vec<u8>, syms: &[Sym], max: usize| {
        for s in syms {
            body.push(s.flags);
            for k in 0..max {
                w(body, s.pulses.get(k).copied().unwrap_or(0));
            }
        }
    };
    if !pilot.is_empty() {
        symdefs(&mut body, pilot_syms, npp);
        for &(s, r) in pilot {
            body.push(s);
            w(&mut body, r);
        }
    }
    if !data.is_empty() {
        symdefs(&mut body, data_syms, npd);
        let mut bits = Vec::new();
        for &s in data {
            for k in (0..nb).rev() {
                bits.push((s >> k) & 1 == 1);
            }
        }
        let mut bytes = vec![0u8; bits.len().div_ceil(8)];
        for (i, &b) in bits.iter().enumerate() {
            if b {
                bytes[i / 8] |= 0x80 >> (i % 8);
            }
        }
        body.extend_from_slice(&bytes);
    }
    let mut v = vec![0x19];
    d(&mut v, body.len() as u32);
    v.extend_from_slice(&body);
    v
}

/// A ROM block as a 0x19 block (the example from the TZX specification).
pub fn b19_rom(pause: u16, data: &[u8]) -> Vec<u8> {
    let pilot_count = if data[0] < 128 { 8063 } else { 3223 };
    let mut syms = Vec::new();
    for byte in data {
        for k in (0..8).rev() {
            syms.push(((byte >> k) & 1) as usize);
        }
    }
    b19(
        pause,
        &[sym(0, &[2168]), sym(0, &[667, 735])],
        &[(0, pilot_count), (1, 1)],
        &[sym(0, &[855, 855]), sym(0, &[1710, 1710])],
        &syms,
    )
}

pub fn b20(ms: u16) -> Vec<u8> {
    let mut v = vec![0x20];
    w(&mut v, ms);
    v
}
pub fn b21(name: &str) -> Vec<u8> {
    let mut v = vec![0x21, name.len() as u8];
    v.extend_from_slice(name.as_bytes());
    v
}
pub fn b22() -> Vec<u8> {
    vec![0x22]
}
pub fn b23(off: i16) -> Vec<u8> {
    let mut v = vec![0x23];
    w(&mut v, off as u16);
    v
}
pub fn b24(n: u16) -> Vec<u8> {
    let mut v = vec![0x24];
    w(&mut v, n);
    v
}
pub fn b25() -> Vec<u8> {
    vec![0x25]
}
pub fn b26(offs: &[i16]) -> Vec<u8> {
    let mut v = vec![0x26];
    w(&mut v, offs.len() as u16);
    for &o in offs {
        w(&mut v, o as u16);
    }
    v
}
pub fn b27() -> Vec<u8> {
    vec![0x27]
}
pub fn b28(items: &[(i16, &str)]) -> Vec<u8> {
    let mut body = vec![items.len() as u8];
    for (o, t) in items {
        w(&mut body, *o as u16);
        body.push(t.len() as u8);
        body.extend_from_slice(t.as_bytes());
    }
    let mut v = vec![0x28];
    w(&mut v, body.len() as u16);
    v.extend_from_slice(&body);
    v
}
pub fn b2a() -> Vec<u8> {
    vec![0x2A, 0, 0, 0, 0]
}
pub fn b2b(level: bool) -> Vec<u8> {
    vec![0x2B, 1, 0, 0, 0, level as u8]
}
pub fn b30(text: &str) -> Vec<u8> {
    let mut v = vec![0x30, text.len() as u8];
    v.extend_from_slice(text.as_bytes());
    v
}
pub fn b31(secs: u8, text: &str) -> Vec<u8> {
    let mut v = vec![0x31, secs, text.len() as u8];
    v.extend_from_slice(text.as_bytes());
    v
}
pub fn b32(items: &[(u8, &str)]) -> Vec<u8> {
    let mut body = vec![items.len() as u8];
    for (id, t) in items {
        body.push(*id);
        body.push(t.len() as u8);
        body.extend_from_slice(t.as_bytes());
    }
    let mut v = vec![0x32];
    w(&mut v, body.len() as u16);
    v.extend_from_slice(&body);
    v
}
pub fn b33(items: &[(u8, u8, u8)]) -> Vec<u8> {
    let mut v = vec![0x33, items.len() as u8];
    for &(a, b, c) in items {
        v.extend_from_slice(&[a, b, c]);
    }
    v
}
pub fn b35(id: &str, data: &[u8]) -> Vec<u8> {
    let mut v = vec![0x35];
    let mut i = id.as_bytes().to_vec();
    i.resize(16, b' ');
    v.extend_from_slice(&i);
    d(&mut v, data.len() as u32);
    v.extend_from_slice(data);
    v
}

// ------------------------------------------------------------------ CSW / PZX / WAV

pub fn csw_v1(rate: u16, initial_high: bool, pulses: &[u32]) -> Vec<u8> {
    let mut v = b"Compressed Square Wave\x1a".to_vec();
    v.extend_from_slice(&[1, 1]);
    w(&mut v, rate);
    v.push(1);
    v.push(initial_high as u8);
    v.extend_from_slice(&[0, 0, 0]);
    v.extend_from_slice(&rle(pulses));
    v
}

pub fn csw_v2(rate: u32, z: bool, initial_high: bool, pulses: &[u32]) -> Vec<u8> {
    let mut v = b"Compressed Square Wave\x1a".to_vec();
    v.extend_from_slice(&[2, 0]);
    d(&mut v, rate);
    d(&mut v, pulses.len() as u32);
    v.push(if z { 2 } else { 1 });
    v.push(initial_high as u8);
    v.push(3); // header extension
    let mut app = b"ferrite-test".to_vec();
    app.resize(16, 0);
    v.extend_from_slice(&app);
    v.extend_from_slice(&[0xAA, 0xBB, 0xCC]);
    let raw = rle(pulses);
    v.extend_from_slice(&if z { zlib(&raw) } else { raw });
    v
}

pub fn pzx_block(tag: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut v = tag.to_vec();
    d(&mut v, body.len() as u32);
    v.extend_from_slice(body);
    v
}

pub fn pzx_header(title: &str, tags: &[(&str, &str)]) -> Vec<u8> {
    let mut body = vec![1, 0];
    body.extend_from_slice(title.as_bytes());
    body.push(0);
    for (k, val) in tags {
        body.extend_from_slice(k.as_bytes());
        body.push(0);
        body.extend_from_slice(val.as_bytes());
        body.push(0);
    }
    pzx_block(b"PZXT", &body)
}

/// PULS body from (count, duration) pairs, using the compact encodings.
pub fn pzx_puls(pulses: &[(u32, u32)]) -> Vec<u8> {
    let mut body = Vec::new();
    for &(count, dur) in pulses {
        assert!(count < 0x8000 && dur < 0x8000_0000);
        // A long duration needs the explicit count prefix (else its first
        // word would read as a count).
        if count > 1 || dur >= 0x8000 {
            w(&mut body, 0x8000 | count as u16);
        }
        if dur < 0x8000 {
            w(&mut body, dur as u16);
        } else {
            w(&mut body, 0x8000 | (dur >> 16) as u16);
            w(&mut body, dur as u16);
        }
    }
    pzx_block(b"PULS", &body)
}

pub fn pzx_data(
    initial: bool,
    bits: u32,
    tail: u16,
    s0: &[u16],
    s1: &[u16],
    data: &[u8],
) -> Vec<u8> {
    let mut body = Vec::new();
    d(&mut body, bits | if initial { 0x8000_0000 } else { 0 });
    w(&mut body, tail);
    body.push(s0.len() as u8);
    body.push(s1.len() as u8);
    for &p in s0.iter().chain(s1) {
        w(&mut body, p);
    }
    body.extend_from_slice(data);
    pzx_block(b"DATA", &body)
}

pub fn pzx_paus(dur: u32, level: bool) -> Vec<u8> {
    let mut body = Vec::new();
    d(&mut body, dur | if level { 0x8000_0000 } else { 0 });
    pzx_block(b"PAUS", &body)
}

pub fn pzx_stop(flags: u16) -> Vec<u8> {
    pzx_block(b"STOP", &flags.to_le_bytes())
}

pub fn pzx_brws(text: &str) -> Vec<u8> {
    let mut b = text.as_bytes().to_vec();
    b.push(0);
    pzx_block(b"BRWS", &b)
}

/// A WAV file from mono samples in -1..1 (`bits` 8/16/24/32, or 0 for
/// 32-bit float), duplicated to `channels`.
pub fn wav(rate: u32, bits: u16, channels: u16, samples: &[f64]) -> Vec<u8> {
    let float = bits == 0;
    let bits = if float { 32 } else { bits };
    let width = bits as usize / 8;
    let mut data = Vec::with_capacity(samples.len() * width * channels as usize);
    for &s in samples {
        let s = s.clamp(-1.0, 1.0);
        for _ in 0..channels {
            match (float, bits) {
                (true, _) => data.extend_from_slice(&(s as f32).to_le_bytes()),
                (_, 8) => data.push((s * 127.0 + 128.0).round() as u8),
                (_, 16) => data.extend_from_slice(&((s * 32767.0).round() as i16).to_le_bytes()),
                (_, 24) => {
                    data.extend_from_slice(&((s * 8_388_607.0).round() as i32).to_le_bytes()[..3])
                }
                _ => data.extend_from_slice(&((s * 2_147_483_647.0).round() as i32).to_le_bytes()),
            }
        }
    }
    let mut v = b"RIFF".to_vec();
    d(&mut v, 36 + data.len() as u32);
    v.extend_from_slice(b"WAVEfmt ");
    d(&mut v, 16);
    w(&mut v, if float { 3 } else { 1 });
    w(&mut v, channels);
    d(&mut v, rate);
    d(&mut v, rate * width as u32 * channels as u32);
    w(&mut v, width as u16 * channels);
    w(&mut v, bits);
    v.extend_from_slice(b"data");
    d(&mut v, data.len() as u32);
    v.extend_from_slice(&data);
    v
}

// ------------------------------------------------------------------ playback

/// One level change: absolute time (CPU T-states since play) and the new level.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Edge {
    pub t: u64,
    pub level: bool,
}

/// Play to the end (or `max_t`), resuming after stop points, collecting
/// edges via `next_edge` + `advance`. Checks the edge contract on the way.
pub fn edges(p: &mut TapePlayer, max_t: u64) -> Vec<Edge> {
    let mut out = Vec::new();
    let mut t = 0u64;
    p.play();
    loop {
        if !p.is_playing() {
            if p.at_end() {
                break;
            }
            p.take_stop_event();
            p.play();
            continue;
        }
        match p.next_edge() {
            Some(dt) => {
                assert!(dt > 0, "next_edge returned 0");
                let before = p.level();
                if dt > 1 {
                    // Nothing happens before the edge.
                    assert_eq!(
                        p.advance(dt - 1),
                        before,
                        "level changed before next_edge at {t}"
                    );
                    assert!(p.is_playing());
                    assert_eq!(p.next_edge(), Some(1));
                    assert_eq!(
                        p.advance(1),
                        !before,
                        "no level change at next_edge (t={t}+{dt})"
                    );
                } else {
                    assert_eq!(
                        p.advance(1),
                        !before,
                        "no level change at next_edge (t={t}+1)"
                    );
                }
                t += dt as u64;
                out.push(Edge {
                    t,
                    level: p.level(),
                });
            }
            None => {
                // No edge before the next stop point (or very far away).
                let before = p.level();
                p.advance(1_000_000);
                if p.is_playing() {
                    t += 1_000_000;
                    assert_eq!(p.level(), before);
                }
            }
        }
        if t > max_t {
            break;
        }
    }
    out
}

pub fn player(data: &[u8], name: &str, hz: f64) -> TapePlayer {
    TapePlayer::new(Tape::from_bytes(data, name).expect("parse"), hz)
}

/// Pulse widths from edge times (the first measured from time 0).
pub fn widths(e: &[Edge]) -> Vec<u64> {
    let mut prev = 0;
    e.iter()
        .map(|x| {
            let d = x.t - prev;
            prev = x.t;
            d
        })
        .collect()
}

// ------------------------------------------------------------------ reference decoder

#[derive(Clone, Copy, Debug)]
pub struct Timing {
    pub pilot: f64,
    pub sync1: f64,
    pub sync2: f64,
    pub zero: f64,
    pub one: f64,
}

pub const ROM_T: Timing = Timing {
    pilot: 2168.0,
    sync1: 667.0,
    sync2: 735.0,
    zero: 855.0,
    one: 1710.0,
};

impl Timing {
    pub fn scaled(self, k: f64) -> Timing {
        Timing {
            pilot: self.pilot * k,
            sync1: self.sync1 * k,
            sync2: self.sync2 * k,
            zero: self.zero * k,
            one: self.one * k,
        }
    }
}

/// Decoder tolerance for a signal sampled at `rate`: each pulse may be off
/// by one sample (cumulative rounding).
pub fn sampled_tol(rate: u32) -> f64 {
    (3.5e6 / rate as f64 / 600.0).max(0.05) + 0.02
}

fn near(x: u64, nominal: f64, tol: f64) -> bool {
    (x as f64 - nominal).abs() <= nominal * tol
}

/// A decoded block: bytes, number of pilot pulses seen, and the index in
/// the pulse list of its first pilot pulse.
#[derive(Clone, Debug)]
pub struct Decoded {
    pub bytes: Vec<u8>,
    pub pilot_pulses: usize,
    pub start: usize,
}

/// Find pilot tones (>= 100 pulses), the sync pair, then bit pairs (two
/// pulses of the same class) until something else. `tol`: relative
/// tolerance for every pulse class.
pub fn decode(pulses: &[u64], tm: Timing, tol: f64) -> Vec<Decoded> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < pulses.len() {
        if !near(pulses[i], tm.pilot, tol) {
            i += 1;
            continue;
        }
        let start = i;
        while i < pulses.len() && near(pulses[i], tm.pilot, tol) {
            i += 1;
        }
        let pilot = i - start;
        if pilot < 100 || i + 1 >= pulses.len() {
            continue;
        }
        if !(near(pulses[i], tm.sync1, tol) && near(pulses[i + 1], tm.sync2, tol)) {
            continue;
        }
        i += 2;
        let mut bits = Vec::new();
        while i + 1 < pulses.len() {
            let (a, b) = (pulses[i], pulses[i + 1]);
            if near(a, tm.zero, tol) && near(b, tm.zero, tol) {
                bits.push(false);
            } else if near(a, tm.one, tol) && near(b, tm.one, tol) {
                bits.push(true);
            } else {
                break;
            }
            i += 2;
        }
        let bytes = bits
            .chunks(8)
            .map(|c| {
                c.iter()
                    .enumerate()
                    .fold(0u8, |acc, (k, &b)| acc | (b as u8) << (7 - k))
            })
            .collect();
        out.push(Decoded {
            bytes,
            pilot_pulses: pilot,
            start,
        });
    }
    out
}

/// The exact pulse sequence SA-BYTES produces for `data` (no pause).
pub fn rom_pulses(t: Turbo, data: &[u8]) -> Vec<u64> {
    let mut v = vec![t.pilot as u64; t.pilot_count as usize];
    v.push(t.sync1 as u64);
    v.push(t.sync2 as u64);
    v.extend(bit_pulses(t.zero, t.one, t.used, data));
    v
}

pub fn bit_pulses(zero: u16, one: u16, used: u8, data: &[u8]) -> Vec<u64> {
    let mut v = Vec::new();
    for (i, &b) in data.iter().enumerate() {
        let n = if i + 1 == data.len() { used } else { 8 };
        for k in 0..n {
            let len = if b & (0x80 >> k) != 0 { one } else { zero } as u64;
            v.push(len);
            v.push(len);
        }
    }
    v
}

/// Render pulses (T-states at 3.5 MHz) as CSW pulse lengths in samples,
/// rounding the cumulative edge times (no drift).
pub fn to_samples(pulses: &[u64], rate: u32) -> Vec<u32> {
    let mut out = Vec::new();
    let mut t = 0u64;
    let mut prev = 0u64;
    for &p in pulses {
        t += p;
        let s = (t * rate as u64 + 1_750_000) / 3_500_000;
        out.push((s - prev) as u32);
        prev = s;
    }
    out
}
