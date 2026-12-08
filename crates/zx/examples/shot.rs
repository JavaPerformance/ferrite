//! Headless runner: load files, run frames, press keys, save PNG screenshots.
//!
//!   cargo run -p zx --release --example shot -- [--model 48k] [--frames N]
//!       [--key FRAME:KEY[+KEY..]:HOLD]... [--shot FRAME:out.png]... FILE...
//!
//! KEY names: a-z, 0-9, enter, space, caps, sym. Also --joy FRAME:BITS:HOLD
//! (Kempston bits: 1 right, 2 left, 4 down, 8 up, 16 fire).

use std::io::Write;
use zx::{JoystickKind, Key, Machine, Model};

fn key(name: &str) -> Key {
    use Key::*;
    let letters = [A, B, C, D, E, F, G, H, I, J, K, L, M, N, O, P, Q, R, S, T, U, V, W, X, Y, Z];
    let digits = [N0, N1, N2, N3, N4, N5, N6, N7, N8, N9];
    match name {
        "enter" => Enter,
        "space" => Space,
        "caps" => Caps,
        "sym" => Sym,
        s if s.len() == 1 && s.as_bytes()[0].is_ascii_lowercase() => letters[(s.as_bytes()[0] - b'a') as usize],
        s if s.len() == 1 && s.as_bytes()[0].is_ascii_digit() => digits[(s.as_bytes()[0] - b'0') as usize],
        _ => panic!("unknown key {name}"),
    }
}

fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for &b in data {
        c ^= b as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
        }
    }
    !c
}

fn write_png(path: &str, fb: &[u32], w: usize, h: usize) {
    let mut raw = Vec::with_capacity(h * (w * 3 + 1));
    for y in 0..h {
        raw.push(0);
        for &p in &fb[y * w..(y + 1) * w] {
            raw.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, p as u8]);
        }
    }
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let chunk = |out: &mut Vec<u8>, tag: &[u8], data: &[u8]| {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let mut c = tag.to_vec();
        c.extend_from_slice(data);
        out.extend_from_slice(&c);
        out.extend_from_slice(&crc32(&c).to_be_bytes());
    };
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&(w as u32).to_be_bytes());
    ihdr.extend_from_slice(&(h as u32).to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &ihdr);
    chunk(&mut out, b"IDAT", &miniz_oxide::deflate::compress_to_vec_zlib(&raw, 6));
    chunk(&mut out, b"IEND", &[]);
    std::fs::File::create(path).unwrap().write_all(&out).unwrap();
}

fn main() {
    let mut args = std::env::args().skip(1);
    let mut model = Model::Spectrum48k;
    let mut frames = 500u64;
    let mut keys: Vec<(u64, Vec<Key>, u64)> = Vec::new();
    let mut joys: Vec<(u64, u8, u64)> = Vec::new();
    let mut shots: Vec<(u64, String)> = Vec::new();
    let mut files = Vec::new();
    let mut fast = true;
    let mut late = false;
    let mut skip = false;
    let mut wav: Option<String> = None;
    let mut all_audio: Vec<f32> = Vec::new();
    while let Some(a) = args.next() {
        match a.as_str() {
            "--model" => model = Model::from_id(&args.next().unwrap()).expect("model"),
            "--frames" => frames = args.next().unwrap().parse().unwrap(),
            "--no-fast-load" => fast = false,
            "--late" => late = true,
            "--skip" => skip = true,
            "--wav" => wav = Some(args.next().unwrap()),
            "--key" => {
                let v = args.next().unwrap();
                let p: Vec<&str> = v.split(':').collect();
                keys.push((p[0].parse().unwrap(), p[1].split('+').map(key).collect(), p.get(2).map_or(4, |h| h.parse().unwrap())));
            }
            "--joy" => {
                let v = args.next().unwrap();
                let p: Vec<&str> = v.split(':').collect();
                joys.push((p[0].parse().unwrap(), p[1].parse().unwrap(), p.get(2).map_or(4, |h| h.parse().unwrap())));
            }
            "--shot" => {
                let v = args.next().unwrap();
                let (f, path) = v.split_once(':').unwrap();
                shots.push((f.parse().unwrap(), path.to_string()));
            }
            _ => files.push(a),
        }
    }
    let mut m = Machine::new(model);
    if let Ok(v) = std::env::var("FERRITE_VOFF") {
        let (b, p) = v.split_once(',').unwrap();
        m.debug_video_offsets(b.parse().unwrap(), p.parse().unwrap());
    }
    let mut o = m.options().clone();
    o.tape_fast_load = fast;
    o.late_timings = late;
    m.set_options(o);
    for f in &files {
        let data = std::fs::read(f).unwrap();
        match m.load_file(f, &data) {
            Ok(info) => eprintln!("{f}: {info:?}"),
            Err(e) => eprintln!("{f}: error: {e}"),
        }
    }
    m.set_frame_skip(skip);
    let t0 = std::time::Instant::now();
    let mut audio = Vec::new();
    let mut peak = 0f32;
    let mut rzx_seen = false;
    let mut last_rzx = None;
    for f in 0..frames {
        for (at, ks, hold) in &keys {
            if *at == f {
                ks.iter().for_each(|k| m.key(*k, true));
            }
            if at + hold == f {
                ks.iter().for_each(|k| m.key(*k, false));
            }
        }
        for (at, bits, hold) in &joys {
            if *at == f {
                m.joystick(JoystickKind::Kempston, *bits);
            }
            if at + hold == f {
                m.joystick(JoystickKind::Kempston, 0);
            }
        }
        m.run_frame();
        if let Some(r) = m.rzx_status() {
            rzx_seen = true;
            last_rzx = Some(r);
        }
        audio.clear();
        m.take_audio(&mut audio);
        peak = audio.iter().fold(peak, |p, s| p.max(s.abs()));
        if wav.is_some() {
            all_audio.extend_from_slice(&audio);
        }
        for (at, path) in &shots {
            if *at == f + 1 {
                let (w, h) = m.framebuffer_size();
                write_png(path, m.framebuffer(), w, h);
            }
        }
    }
    if let Some(path) = &wav {
        let mut d = Vec::new();
        let n = all_audio.len() as u32 * 2;
        d.extend_from_slice(b"RIFF");
        d.extend_from_slice(&(36 + n).to_le_bytes());
        d.extend_from_slice(b"WAVEfmt ");
        d.extend_from_slice(&[16, 0, 0, 0, 1, 0, 2, 0]);
        d.extend_from_slice(&48_000u32.to_le_bytes());
        d.extend_from_slice(&(48_000u32 * 4).to_le_bytes());
        d.extend_from_slice(&[4, 0, 16, 0]);
        d.extend_from_slice(b"data");
        d.extend_from_slice(&n.to_le_bytes());
        for s in &all_audio {
            d.extend_from_slice(&((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
        }
        std::fs::write(path, d).unwrap();
    }
    eprintln!(
        "{} frames in {:?} ({:.0}x real time), pc={:04X}, audio peak {peak:.3}, tape {:?}",
        frames,
        t0.elapsed(),
        frames as f64 / model.frame_hz() / t0.elapsed().as_secs_f64(),
        m.cpu().pc,
        m.tape_status().map(|t| (t.current, t.blocks.len(), t.playing))
    );
    if let Some(r) = m.rzx_status() {
        eprintln!("rzx: {r:?}");
    } else if rzx_seen {
        eprintln!("rzx: finished, {last_rzx:?}");
    }
}
