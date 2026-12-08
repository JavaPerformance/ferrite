//! Sinclair BASIC on the 48K ROM, for the tests: a tokeniser for
//! listings (keywords, numbers with their hidden five-byte form) and a
//! runner that types RUN and returns the machine.

#![allow(dead_code)]

/// Every keyword (code $A5-$FF), longest first when matching.
const KEYWORDS: &[(&str, u8)] = &[
    ("RND", 0xA5), ("INKEY$", 0xA6), ("PI", 0xA7), ("FN", 0xA8), ("POINT", 0xA9), ("SCREEN$", 0xAA), ("ATTR", 0xAB),
    ("AT", 0xAC), ("TAB", 0xAD), ("VAL$", 0xAE), ("CODE", 0xAF), ("VAL", 0xB0), ("LEN", 0xB1), ("SIN", 0xB2),
    ("COS", 0xB3), ("TAN", 0xB4), ("ASN", 0xB5), ("ACS", 0xB6), ("ATN", 0xB7), ("LN", 0xB8), ("EXP", 0xB9),
    ("INT", 0xBA), ("SQR", 0xBB), ("SGN", 0xBC), ("ABS", 0xBD), ("PEEK", 0xBE), ("IN", 0xBF), ("USR", 0xC0),
    ("STR$", 0xC1), ("CHR$", 0xC2), ("NOT", 0xC3), ("BIN", 0xC4), ("OR", 0xC5), ("AND", 0xC6), ("<=", 0xC7),
    (">=", 0xC8), ("<>", 0xC9), ("LINE", 0xCA), ("THEN", 0xCB), ("TO", 0xCC), ("STEP", 0xCD), ("DEF FN", 0xCE),
    ("CAT", 0xCF), ("FORMAT", 0xD0), ("MOVE", 0xD1), ("ERASE", 0xD2), ("OPEN #", 0xD3), ("CLOSE #", 0xD4),
    ("MERGE", 0xD5), ("VERIFY", 0xD6), ("BEEP", 0xD7), ("CIRCLE", 0xD8), ("INK", 0xD9), ("PAPER", 0xDA),
    ("FLASH", 0xDB), ("BRIGHT", 0xDC), ("INVERSE", 0xDD), ("OVER", 0xDE), ("OUT", 0xDF), ("LPRINT", 0xE0),
    ("LLIST", 0xE1), ("STOP", 0xE2), ("READ", 0xE3), ("DATA", 0xE4), ("RESTORE", 0xE5), ("NEW", 0xE6),
    ("BORDER", 0xE7), ("CONTINUE", 0xE8), ("DIM", 0xE9), ("REM", 0xEA), ("FOR", 0xEB), ("GO TO", 0xEC),
    ("GO SUB", 0xED), ("INPUT", 0xEE), ("LOAD", 0xEF), ("LIST", 0xF0), ("LET", 0xF1), ("PAUSE", 0xF2),
    ("NEXT", 0xF3), ("POKE", 0xF4), ("PRINT", 0xF5), ("PLOT", 0xF6), ("RUN", 0xF7), ("SAVE", 0xF8),
    ("RANDOMIZE", 0xF9), ("IF", 0xFA), ("CLS", 0xFB), ("DRAW", 0xFC), ("CLEAR", 0xFD), ("RETURN", 0xFE), ("COPY", 0xFF),
];

/// A listing (`10 PLOT 0,0` lines) as the ROM stores it.
pub fn tokenise(listing: &str) -> Vec<u8> {
    let mut kws: Vec<&(&str, u8)> = KEYWORDS.iter().collect();
    kws.sort_by_key(|(k, _)| std::cmp::Reverse(k.len()));
    let mut prog = Vec::new();
    for line in listing.lines().filter(|l| !l.trim().is_empty()) {
        let (num, body) = line.trim().split_once(' ').unwrap();
        let num: u16 = num.parse().unwrap();
        let b = body.as_bytes();
        let mut out = Vec::new();
        let mut i = 0;
        let mut in_str = false;
        // A letter just before: part of a name, not a keyword.
        let mut in_name = false;
        while i < b.len() {
            let c = b[i];
            if in_str || c == b'"' {
                if c == b'"' {
                    in_str = !in_str;
                }
                out.push(c);
                i += 1;
                continue;
            }
            if !in_name && let Some((kw, t)) = kws.iter().find(|(k, _)| body[i..].starts_with(k)) {
                out.push(*t);
                i += kw.len();
                while i < b.len() && b[i] == b' ' {
                    i += 1;
                }
                if *t == 0xEA {
                    out.extend_from_slice(&b[i..]);
                    break;
                }
                in_name = false;
                continue;
            }
            if (c.is_ascii_digit() || c == b'.') && !in_name {
                let s = i;
                while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'.') {
                    i += 1;
                }
                let text = &body[s..i];
                let v: f64 = text.parse().unwrap();
                out.extend_from_slice(text.as_bytes());
                out.push(0x0E);
                if v.fract() == 0.0 && v < 65536.0 {
                    let n = v as u32;
                    out.extend_from_slice(&[0, 0, n as u8, (n >> 8) as u8, 0]);
                } else {
                    out.extend_from_slice(&zx_romfp::from_f64(v).unwrap());
                }
                continue;
            }
            in_name = c.is_ascii_alphanumeric();
            out.push(c);
            i += 1;
        }
        out.push(0x0D);
        prog.extend_from_slice(&num.to_be_bytes());
        prog.extend_from_slice(&(out.len() as u16).to_le_bytes());
        prog.extend(out);
    }
    prog
}

pub fn wpoke(m: &mut zx::Machine, a: u16, v: u16) {
    m.poke(a, v as u8);
    m.poke(a + 1, (v >> 8) as u8);
}

pub fn wpeek(m: &zx::Machine, a: u16) -> u16 {
    m.peek(a) as u16 | (m.peek(a + 1) as u16) << 8
}

/// The marker byte (an address the 48K ROM leaves alone).
pub const MARK: u16 = 23728;

/// A ROM BASIC run: T-states between `POKE 23728,1` and `POKE 23728,2`
/// (0 without markers), and the machine when the program stopped (its
/// report in ERR_NR) or `max_t` ran out.
pub struct RomRun {
    pub t: u64,
    pub machine: Box<zx::Machine>,
}

/// Type RUN for a listing on the 48K ROM; interrupts on throughout.
pub fn rom_run(listing: &str, max_t: u64) -> RomRun {
    rom_run_with(listing, max_t, |_| {})
}

/// Put a listing in a machine as the BASIC program (PROG to E_LINE).
pub fn put_program(m: &mut zx::Machine, listing: &str) {
    let prog = tokenise(listing);
    let p = wpeek(m, 23635);
    for (i, x) in prog.iter().enumerate() {
        m.poke(p + i as u16, *x);
    }
    let vars = p + prog.len() as u16;
    wpoke(m, 23627, vars);
    m.poke(vars, 0x80);
    let e = vars + 1;
    wpoke(m, 23641, e);
    m.poke(e, 0x0D);
    m.poke(e + 1, 0x80);
    wpoke(m, 23643, e);
    for sv in [23649, 23651, 23653] {
        wpoke(m, sv, e + 2);
    }
}

/// `rom_run` with the machine set up first (a printer attached, ...).
pub fn rom_run_with(listing: &str, max_t: u64, setup: impl FnOnce(&mut zx::Machine)) -> RomRun {
    let mut m = zxc::run::booted();
    setup(&mut m);
    put_program(&mut m, listing);
    m.poke(MARK, 0);
    for (key, frames) in [(zx::Key::R, 4), (zx::Key::Enter, 0)] {
        m.key(key, true);
        for _ in 0..frames {
            m.run_frame();
        }
        if frames > 0 {
            m.key(key, false);
            for _ in 0..4 {
                m.run_frame();
            }
        }
    }
    let frame = m.model().frame_tstates() as u64;
    let (mut t, mut t0, mut t1) = (0u64, None, None);
    let mut released = false;
    // Until the marker 2 (programs end with POKE 23728,2) or the time is
    // up (a report: ERR_NR, 23610, holds its code - 1).
    while t < max_t {
        let (f0, ft0) = (m.frame_count(), m.frame_tstate());
        m.step_instruction();
        t += ((m.frame_count() - f0) as i64 * frame as i64 + m.frame_tstate() as i64 - ft0 as i64).max(0) as u64;
        if !released && t > 3 * frame {
            m.key(zx::Key::Enter, false);
            released = true;
        }
        let k = m.peek(MARK);
        if t0.is_none() && k == 1 {
            t0 = Some(t);
        } else if t0.is_some() && t1.is_none() && k == 2 {
            t1 = Some(t);
            break;
        }
    }
    RomRun { t: t1.zip(t0).map_or(0, |(b, a)| b - a), machine: m }
}
