//! Helpers for machine-level tests: reading text off the screen, typing,
//! capturing what a program prints through RST 0x10.
#![allow(dead_code)]

use zx::{Key, Machine, Model};

static ROM_48: &[u8] = include_bytes!("../../../../roms/48.rom");

/// Read the 32x24 character screen as text by matching each cell against
/// the 48K ROM character set (normal or inverse). Unknown cells are '?'.
/// 0x7F is the copyright sign, shown as '©'.
pub fn screen_text(m: &Machine) -> Vec<String> {
    let font = &ROM_48[0x3D00..0x4000];
    let mut lines = Vec::new();
    for row in 0..24u16 {
        let mut s = String::new();
        for col in 0..32u16 {
            let mut cell = [0u8; 8];
            for (i, b) in cell.iter_mut().enumerate() {
                let y = row * 8 + i as u16;
                let addr = 0x4000 | ((y & 0xC0) << 5) | ((y & 7) << 8) | ((y & 0x38) << 2) | col;
                *b = m.peek(addr);
            }
            let found = (0..96).find(|&c| {
                let g = &font[c * 8..c * 8 + 8];
                g == cell || g.iter().zip(cell.iter()).all(|(a, b)| *a == !*b)
            });
            s.push(match found {
                Some(95) => '©',
                Some(c) => (b' ' + c as u8) as char,
                None => '?',
            });
        }
        lines.push(s.trim_end().to_string());
    }
    lines
}

pub fn screen_contains(m: &Machine, needle: &str) -> bool {
    screen_text(m).iter().any(|l| l.contains(needle))
}

pub fn run_frames(m: &mut Machine, n: u32) {
    for _ in 0..n {
        m.run_frame();
    }
}

/// Run until `pred` holds, at most `max` frames. Returns the frame count.
pub fn run_until(m: &mut Machine, max: u32, mut pred: impl FnMut(&Machine) -> bool) -> Option<u32> {
    for f in 0..max {
        if pred(m) {
            return Some(f);
        }
        m.run_frame();
    }
    None
}

/// Press a combination for 3 frames, then release for 6 (the ROM ignores
/// the same key pressed again within 5 frames).
pub fn tap_keys(m: &mut Machine, keys: &[Key]) {
    for &k in keys {
        m.key(k, true);
    }
    run_frames(m, 3);
    for &k in keys {
        m.key(k, false);
    }
    run_frames(m, 6);
}

/// Type a line in 48K BASIC's K/L modes (letters, digits, space, a few
/// symbols via SYMBOL SHIFT), then ENTER. Keywords must be typed with
/// their keys by the caller.
pub fn type_text(m: &mut Machine, text: &str) {
    for ch in text.chars() {
        let combo: Vec<Key> = match ch {
            'a'..='z' | 'A'..='Z' => vec![letter(ch.to_ascii_lowercase())],
            '0'..='9' => vec![digit(ch)],
            ' ' => vec![Key::Space],
            '"' => vec![Key::Sym, Key::P],
            '+' => vec![Key::Sym, Key::K],
            '-' => vec![Key::Sym, Key::J],
            '*' => vec![Key::Sym, Key::B],
            '/' => vec![Key::Sym, Key::V],
            '=' => vec![Key::Sym, Key::L],
            ':' => vec![Key::Sym, Key::Z],
            ';' => vec![Key::Sym, Key::O],
            '.' => vec![Key::Sym, Key::M],
            '\n' => vec![Key::Enter],
            _ => panic!("type_text: unsupported {ch:?}"),
        };
        tap_keys(m, &combo);
    }
}

pub fn letter(c: char) -> Key {
    use Key::*;
    [A, B, C, D, E, F, G, H, I, J, K, L, M, N, O, P, Q, R, S, T, U, V, W, X, Y, Z][(c as u8 - b'a') as usize]
}

pub fn digit(c: char) -> Key {
    use Key::*;
    [N0, N1, N2, N3, N4, N5, N6, N7, N8, N9][(c as u8 - b'0') as usize]
}

/// Run until the program has printed `needle` through RST 0x10 (48K ROM
/// PRINT-OUT entry), collecting everything printed. `max` frames.
pub fn capture_rst10(m: &mut Machine, max: u32, done: impl Fn(&str) -> bool) -> (String, bool) {
    m.set_breakpoints(&[0x0010]);
    let mut out = String::new();
    let mut frames = 0;
    loop {
        // SCR-CT: never stop at "scroll?" (not while the ROM is still
        // testing RAM at power-on).
        if m.frame_count() > 150 {
            m.poke(23692, 0xFF);
        }
        let st = m.run_frame();
        if st.breakpoint {
            let a = m.cpu().a();
            match a {
                13 => out.push('\n'),
                0x20..=0x7E => out.push(a as char),
                0x7F => out.push('©'),
                _ => {}
            }
            if done(&out) {
                m.set_breakpoints(&[]);
                return (out, true);
            }
            continue;
        }
        frames += 1;
        if frames >= max {
            m.set_breakpoints(&[]);
            return (out, false);
        }
    }
}

pub fn boot(model: Model) -> Machine {
    let mut m = Machine::new(model);
    run_frames(&mut m, 200);
    m
}
