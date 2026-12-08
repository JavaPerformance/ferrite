//! Host tool: makes qemu/test128.z80, a 128K snapshot of a 128 BASIC program that
//! plays three-channel AY music forever (a 128K + AY workload for the board tests).
//!   cargo +stable run --release --target x86_64-unknown-linux-gnu --example mk128 -- OUT.z80
use zx::{Key, Machine, Model, SnapshotFormat};

fn combo(c: char) -> Vec<Key> {
    use Key::*;
    let letter = |c: char| -> Key {
        [A, B, C, D, E, F, G, H, I, J, K, L, M, N, O, P, Q, R, S, T, U, V, W, X, Y, Z][(c.to_ascii_lowercase() as u8 - b'a') as usize]
    };
    match c {
        'a'..='z' => vec![letter(c)],
        'A'..='Z' => vec![Caps, letter(c)],
        '0' => vec![N0],
        '1'..='9' => vec![[N1, N2, N3, N4, N5, N6, N7, N8, N9][(c as u8 - b'1') as usize]],
        ' ' => vec![Space],
        '"' => vec![Sym, P],
        ',' => vec![Sym, N],
        ':' => vec![Sym, Z],
        '#' => vec![Sym, N3],
        '\n' => vec![Enter],
        _ => panic!("no key for {c:?}"),
    }
}

fn frames(m: &mut Machine, n: usize) {
    for _ in 0..n {
        m.run_frame();
    }
}

fn press(m: &mut Machine, keys: &[Key]) {
    for &k in keys {
        m.key(k, true);
    }
    frames(m, 4);
    for &k in keys {
        m.key(k, false);
    }
    frames(m, 8);
}

fn ppm(m: &Machine, path: &str) {
    let (w, h) = m.framebuffer_size();
    let mut out = format!("P6 {w} {h} 255\n").into_bytes();
    for &p in m.framebuffer() {
        out.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, p as u8]);
    }
    std::fs::write(path, out).unwrap();
}

fn main() {
    let out = std::env::args().nth(1).expect("output file");
    let mut m = Machine::new(Model::Spectrum128k);
    frames(&mut m, 200);
    // Menu: Tape Loader, 128 BASIC, ...: down, enter.
    press(&mut m, &[Key::Caps, Key::N6]);
    press(&mut m, &[Key::Enter]);
    frames(&mut m, 100);
    if let Ok(p) = std::env::var("SHOT0") {
        ppm(&m, &p);
    }
    let prog = "10 play \"T200O5cdefgabC\",\"O4egbdfaCe\",\"O3cgcgcgcg\": go to 10\nrun\n";
    for c in prog.chars() {
        press(&mut m, &combo(c));
        if c == '\n' {
            // The 128 editor takes a while to tokenise and list the line.
            frames(&mut m, 60);
        }
    }
    frames(&mut m, 150);
    if let Ok(p) = std::env::var("SHOT") {
        ppm(&m, &p);
    }
    let regs = m.ay_registers().unwrap();
    println!("AY registers after RUN: {regs:02x?}");
    let snap = m.save_snapshot(SnapshotFormat::Z80).unwrap();
    std::fs::write(&out, &snap).unwrap();
    println!("wrote {out} ({} bytes)", snap.len());
}
