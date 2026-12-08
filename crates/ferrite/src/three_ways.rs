//! "One line, three ways" (U3): a line of BASIC as the ROM runs it, as
//! zxbc (Boriel's compiler, optional: only when `target/zxbc-venv` or
//! `$ZXBC` has it) compiles it and as zxc compiles it, side by side: the
//! code each makes and the T-states it takes, measured on the emulated
//! 48K.
//!
//! The measurement brackets the line with markers, `POKE 23728,1` before
//! and `POKE 23728,2` after (23728 is a byte the ROM leaves alone), runs
//! the program and counts the T-states between the two stores; the same
//! program without the line gives the markers' own cost, taken off. The
//! line runs once before it is timed, so one-off work (zxc's graphics
//! tables, built on the first PLOT) is left out. The ROM's figure
//! includes finding and decoding the line each time, which is what
//! interpreting costs.

use std::time::Instant;

use zxc::{ListingOf, SourceFile};

/// The marker byte.
pub const MARK: u16 = 23728;

/// A ready-made example.
pub struct Example {
    pub title: &'static str,
    /// The line, as typed in all three.
    pub line: &'static str,
    /// Before it, run once (not timed), in all three.
    pub setup: &'static str,
    /// The compilers only: variable types (`DIM i AS UInteger`), as a
    /// compiled program would declare them. Empty: BASIC's own numbers
    /// (floating point, as the ROM's).
    pub decl: &'static str,
    pub note: &'static str,
}

pub const EXAMPLES: &[Example] = &[
    Example {
        title: "PLOT a point",
        line: "PLOT 128, 88",
        setup: "",
        decl: "",
        note: "One statement: the ROM decodes it and its two numbers, then plots; compiled code passes the numbers straight to a plot routine.",
    },
    Example {
        title: "A loop that adds",
        line: "FOR i = 1 TO 100: LET s = s + i: NEXT i",
        setup: "LET s = 0",
        decl: "DIM i AS UByte: DIM s AS UInteger",
        note: "The ROM works in floating point and finds each variable by name every time; compiled, i and s are a byte and a word in memory.",
    },
    Example {
        title: "PRINT AT",
        line: "PRINT AT 10, 10; \"HELLO\"",
        setup: "",
        decl: "",
        note: "Printing is mostly the ROM's own character routine in all three, so the gap is smaller.",
    },
    Example {
        title: "Colour a third of the screen",
        line: "FOR a = 22528 TO 22783: POKE a, 56: NEXT a",
        setup: "",
        decl: "DIM a AS UInteger",
        note: "256 attribute bytes, one at a time: the loop's cost is everything.",
    },
];

/// One way's result.
#[derive(Clone, Debug, Default)]
pub struct Way {
    /// "ROM BASIC", "zxbc", "zxc".
    pub name: String,
    /// What was run (the program around the line).
    pub source: String,
    /// The line's T-states, the markers' cost taken off.
    pub tstates: Option<u64>,
    /// The code: the stored line (ROM) or the machine code for the line.
    pub code: Vec<String>,
    /// Bytes of code (the stored line for the ROM).
    pub bytes: usize,
    /// It could not run: why (zxbc missing, a compile error, a ROM report).
    pub problem: Option<String>,
    pub ms: f64,
}

/// The three results.
#[derive(Clone, Debug, Default)]
pub struct Comparison {
    pub line: String,
    pub ways: Vec<Way>,
}

impl Comparison {
    /// As text (the tests, the UI's Copy).
    pub fn text(&self) -> String {
        let mut s = format!("One line, three ways: {}\n", self.line);
        let rom = self.ways.first().and_then(|w| w.tstates);
        for w in &self.ways {
            match (&w.problem, w.tstates) {
                (Some(p), _) => s.push_str(&format!("\n{}: {p}\n", w.name)),
                (None, Some(t)) => {
                    let x = match rom {
                        Some(r) if t > 0 && w.name != "ROM BASIC" => format!(" ({:.0}x faster than the ROM)", r as f64 / t as f64),
                        _ => String::new(),
                    };
                    s.push_str(&format!("\n{}: {t} T-states{x}, {} bytes\n", w.name, w.bytes));
                    for l in w.code.iter().take(40) {
                        s.push_str(&format!("    {l}\n"));
                    }
                    if w.code.len() > 40 {
                        s.push_str(&format!("    ... {} more\n", w.code.len() - 40));
                    }
                }
                (None, None) => s.push_str(&format!("\n{}: no result\n", w.name)),
            }
        }
        s
    }
}

/// Run all three (zxbc only if `zxbc` is given).
pub fn compare(line: &str, setup: &str, decl: &str, zxbc: Option<&std::path::Path>) -> Comparison {
    let mut ways = vec![rom(line, setup)];
    ways.push(match zxbc {
        Some(z) => compiled("zxbc", line, setup, decl, &|text| zxbc_build(z, text)),
        None => Way {
            name: "zxbc".into(),
            problem: Some(
                "not installed (optional): the comparison uses Boriel's zxbc when target/zxbc-venv/bin/zxbc or $ZXBC has it".into(),
            ),
            ..Default::default()
        },
    });
    ways.push(compiled("zxc", line, setup, decl, &zxc_build));
    Comparison { line: line.to_string(), ways }
}

// ---------------------------------------------------------------------
// ROM BASIC

/// Every keyword (code $A5-$FF).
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

/// A number in the ROM's five-byte floating point form.
fn rom_float(v: f64) -> [u8; 5] {
    if v.fract() == 0.0 && v.abs() < 65536.0 {
        let n = v.abs() as u32;
        let (sign, n) = if v < 0.0 { (0xFF, (65536 - n) & 0xFFFF) } else { (0, n) };
        return [0, sign, n as u8, (n >> 8) as u8, 0];
    }
    if v == 0.0 {
        return [0; 5];
    }
    let (neg, mut m) = (v < 0.0, v.abs());
    let mut e: i32 = 0;
    while m >= 1.0 {
        m /= 2.0;
        e += 1;
    }
    while m < 0.5 {
        m *= 2.0;
        e -= 1;
    }
    let mant = (m * 4294967296.0).round().min(4294967295.0) as u32;
    let b = mant.to_be_bytes();
    [(e + 128).clamp(1, 255) as u8, (b[0] & 0x7F) | if neg { 0x80 } else { 0 }, b[1], b[2], b[3]]
}

/// A listing (`10 PLOT 0,0` lines) as the ROM stores it.
pub fn tokenise(listing: &str) -> Result<Vec<u8>, String> {
    let mut kws: Vec<&(&str, u8)> = KEYWORDS.iter().collect();
    kws.sort_by_key(|(k, _)| std::cmp::Reverse(k.len()));
    let mut prog = Vec::new();
    for line in listing.lines().filter(|l| !l.trim().is_empty()) {
        let (num, body) = line.trim().split_once(' ').ok_or_else(|| format!("{line}: a line number, then the line"))?;
        let num: u16 = num.parse().map_err(|_| format!("{num}: not a line number"))?;
        let up = body.to_ascii_uppercase();
        let b = body.as_bytes();
        let mut out = Vec::new();
        let mut i = 0;
        let mut in_str = false;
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
            if !in_name && let Some((kw, t)) = kws.iter().find(|(k, _)| up[i..].starts_with(k)) {
                out.push(*t);
                i += kw.len();
                while i < b.len() && b[i] == b' ' {
                    i += 1;
                }
                if *t == 0xEA {
                    out.extend_from_slice(&b[i..]);
                    break;
                }
                continue;
            }
            if (c.is_ascii_digit() || c == b'.') && !in_name {
                let s = i;
                while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'.') {
                    i += 1;
                }
                let text = &body[s..i];
                let v: f64 = text.parse().map_err(|_| format!("{text}: not a number"))?;
                out.extend_from_slice(text.as_bytes());
                out.push(0x0E);
                out.extend_from_slice(&rom_float(v));
                continue;
            }
            if c == b' ' {
                i += 1;
                continue;
            }
            in_name = c.is_ascii_alphanumeric() || (in_name && c == b'$');
            // Names are stored as typed; the ROM is case-blind for them.
            out.push(c.to_ascii_lowercase());
            i += 1;
        }
        out.push(0x0D);
        prog.extend_from_slice(&num.to_be_bytes());
        prog.extend_from_slice(&(out.len() as u16).to_le_bytes());
        prog.extend(out);
    }
    Ok(prog)
}

fn wpoke(m: &mut zx::Machine, a: u16, v: u16) {
    m.poke(a, v as u8);
    m.poke(a.wrapping_add(1), (v >> 8) as u8);
}

fn wpeek(m: &zx::Machine, a: u16) -> u16 {
    m.peek(a) as u16 | (m.peek(a.wrapping_add(1)) as u16) << 8
}

/// A 48K after its start-up (the © message), the same every time.
fn booted() -> Box<zx::Machine> {
    static STATE: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
    let mut m = Box::new(zx::Machine::new(zx::Model::Spectrum48k));
    m.set_options(zx::Options { tape_sound: false, ..Default::default() });
    let state = STATE.get_or_init(|| {
        let mut b = Box::new(zx::Machine::new(zx::Model::Spectrum48k));
        b.set_options(zx::Options { tape_sound: false, ..Default::default() });
        while b.frame_count() < 160 {
            b.run_frame();
        }
        b.save_state()
    });
    let _ = m.load_state(state);
    m
}

/// Step until MARK is 2 (or `max_t`): the T-states from MARK 1 to MARK
/// 2, and the addresses the code between them ran from (first, the
/// instruction that stored 2).
fn time_marks(m: &mut zx::Machine, max_t: u64) -> (Option<u64>, Option<(u16, u16)>) {
    let frame = m.model().frame_tstates() as u64;
    let (mut t, mut t0, mut start) = (0u64, None, 0u16);
    while t < max_t {
        let pc = m.cpu().pc;
        let (f0, ft0) = (m.frame_count(), m.frame_tstate());
        m.step_instruction();
        t += ((m.frame_count() - f0) as i64 * frame as i64 + m.frame_tstate() as i64 - ft0 as i64).max(0) as u64;
        let k = m.peek(MARK);
        if t0.is_none() && k == 1 {
            t0 = Some(t);
            start = m.cpu().pc;
        } else if let Some(a) = t0
            && k == 2
        {
            return (Some(t - a), Some((start, pc)));
        }
    }
    (None, None)
}

/// The ROM's run of `listing`: (T-states between the marks, the report
/// when it stopped without reaching them).
fn rom_time(listing: &str) -> Result<u64, String> {
    let prog = tokenise(listing)?;
    let mut m = booted();
    let p = wpeek(&m, 23635);
    for (i, x) in prog.iter().enumerate() {
        m.poke(p + i as u16, *x);
    }
    let vars = p + prog.len() as u16;
    wpoke(&mut m, 23627, vars);
    m.poke(vars, 0x80);
    let e = vars + 1;
    wpoke(&mut m, 23641, e);
    m.poke(e, 0x0D);
    m.poke(e + 1, 0x80);
    wpoke(&mut m, 23643, e);
    for sv in [23649, 23651, 23653] {
        wpoke(&mut m, sv, e + 2);
    }
    m.poke(MARK, 0);
    // RUN, ENTER.
    m.key(zx::Key::R, true);
    for _ in 0..4 {
        m.run_frame();
    }
    m.key(zx::Key::R, false);
    for _ in 0..4 {
        m.run_frame();
    }
    m.key(zx::Key::Enter, true);
    for _ in 0..3 {
        m.run_frame();
    }
    m.key(zx::Key::Enter, false);
    if m.peek(MARK) != 0 {
        // Already past the first mark: the line was too quick to catch
        // frame by frame; cannot happen with RUN's own start-up.
        return Err("the program ran before it could be timed".into());
    }
    match time_marks(&mut m, 1000 * 69888) {
        (Some(t), _) => Ok(t),
        (None, _) => {
            let code = m.peek(23610).wrapping_add(1);
            if code != 0 && code != 0xFF {
                Err(format!("the ROM stopped with report {}", rom_report(code)))
            } else {
                Err("it did not finish within 20 seconds".into())
            }
        }
    }
}

fn rom_report(code: u8) -> String {
    const R: &[&str] = &[
        "0 OK", "1 NEXT without FOR", "2 Variable not found", "3 Subscript wrong", "4 Out of memory", "5 Out of screen",
        "6 Number too big", "7 RETURN without GO SUB", "8 End of file", "9 STOP statement", "A Invalid argument",
        "B Integer out of range", "C Nonsense in BASIC", "D BREAK - CONT repeats", "E Out of DATA", "F Invalid file name",
        "G No room for line", "H STOP in INPUT", "I FOR without NEXT", "J Invalid I/O device", "K Invalid colour",
        "L BREAK into program", "M RAMTOP no good", "N Statement lost", "O Invalid stream", "P FN without DEF",
        "Q Parameter error", "R Tape loading error",
    ];
    R.get(code as usize).map_or_else(|| format!("{code}"), |s| s.to_string())
}

fn rom(line: &str, setup: &str) -> Way {
    let t0 = Instant::now();
    let mut w = Way { name: "ROM BASIC".into(), ..Default::default() };
    let with = |l: Option<&str>| {
        let mut s = String::new();
        if !setup.trim().is_empty() {
            s.push_str(&format!("10 {setup}\n"));
        }
        if let Some(l) = l {
            s.push_str(&format!("15 {l}\n"));
        }
        s.push_str("20 POKE 23728,1\n");
        if let Some(l) = l {
            s.push_str(&format!("30 {l}\n"));
        }
        s.push_str("40 POKE 23728,2\n");
        s
    };
    w.source = with(Some(line));
    match (rom_time(&w.source), rom_time(&with(None))) {
        (Ok(t), Ok(base)) => w.tstates = Some(t.saturating_sub(base)),
        (Err(e), _) | (_, Err(e)) => w.problem = Some(e),
    }
    // The line as stored: what the ROM decodes every time it runs it.
    if let Ok(bytes) = tokenise(&format!("30 {line}")) {
        w.bytes = bytes.len();
        w.code.push("; the line as stored (decoded every run)".into());
        for chunk in bytes.chunks(12) {
            w.code.push(chunk.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(" "));
        }
        w.code.push("; keyword: 1 byte; number: text, 0E, 5 bytes".into());
    }
    w.ms = t0.elapsed().as_secs_f64() * 1000.0;
    w
}

// ---------------------------------------------------------------------
// The compilers

/// A compiled program: (image, entry, the code for the line from zxc's
/// own listing; empty for zxbc, whose code is disassembled).
type Built = (Vec<(u16, Vec<u8>)>, u16, Vec<String>, usize);

/// The program around the line, for the compilers: (text, the line's
/// line number in it).
fn program(line: Option<&str>, setup: &str, decl: &str) -> (String, u32) {
    let mut s = String::new();
    for l in [decl, setup] {
        if !l.trim().is_empty() {
            s.push_str(l.trim());
            s.push('\n');
        }
    }
    if let Some(l) = line {
        s.push_str(l.trim());
        s.push('\n');
    }
    s.push_str("POKE 23728, 1\n");
    let n = s.lines().count() as u32 + 1;
    if let Some(l) = line {
        s.push_str(l.trim());
        s.push('\n');
    }
    s.push_str("POKE 23728, 2\n");
    (s, n)
}

fn zxc_build(text: &str) -> Result<Built, String> {
    let o = zxc::Options { profile: zxc::Profile::Release, ..Default::default() };
    let b = zxc::build_basic(&[SourceFile::new("main.bas", text)], &[], &|_, _| None, &o).map_err(|e| e.join("\n"))?;
    // The line: the one after the first marker.
    let n = text.lines().position(|l| l.starts_with("POKE 23728, 1")).map_or(1, |i| i as u32 + 2);
    let (code, bytes) = match b.listing(ListingOf::Lines { file: "main.bas".into(), from: n, to: n }) {
        Some(l) => (
            l.lines
                .iter()
                .map(|x| match (x.addr, x.t) {
                    (Some(a), Some((t, tn))) if t != tn => format!("{a:04X}  {:<24} ; {t}/{tn} T", x.text.trim()),
                    (Some(a), Some((t, _))) => format!("{a:04X}  {:<24} ; {t} T", x.text.trim()),
                    (Some(a), None) => format!("{a:04X}  {}", x.text.trim()),
                    (None, _) => x.text.trim().to_string(),
                })
                .collect(),
            l.bytes,
        ),
        None => (Vec::new(), 0),
    };
    Ok((b.image(), b.entry, code, bytes))
}

fn zxbc_build(zxbc: &std::path::Path, text: &str) -> Result<Built, String> {
    let o = zxc::zxbc::ZxbcOptions::default();
    let out = zxc::zxbc::compile(zxbc, &[("main.bas".into(), text.to_string())], &o)?;
    Ok((out.image(), out.org, Vec::new(), 0))
}

/// Load an image into a booted 48K and call `entry` with interrupts on
/// (as RANDOMIZE USR does).
fn call(image: &[(u16, Vec<u8>)], entry: u16) -> Box<zx::Machine> {
    let mut m = booted();
    for (a, bytes) in image {
        for (i, x) in bytes.iter().enumerate() {
            m.poke(a.wrapping_add(i as u16), *x);
        }
    }
    m.poke(MARK, 0);
    let ret = m.cpu().pc;
    let slot = m.cpu().sp.wrapping_sub(2);
    wpoke(&mut m, slot, ret);
    let c = m.cpu_mut();
    c.sp = slot;
    c.pc = entry;
    c.halted = false;
    c.iff1 = true;
    c.iff2 = true;
    m
}

fn compiled(name: &str, line: &str, setup: &str, decl: &str, build: &dyn Fn(&str) -> Result<Built, String>) -> Way {
    let t0 = Instant::now();
    let (text, _) = program(Some(line), setup, decl);
    let mut w = Way { name: name.into(), source: text.clone(), ..Default::default() };
    let run = |text: &str| -> Result<(u64, (u16, u16), Built, Box<zx::Machine>), String> {
        let b = build(text)?;
        let mut m = call(&b.0, b.1);
        match time_marks(&mut m, 1000 * 69888) {
            (Some(t), Some(range)) => Ok((t, range, b, m)),
            _ => Err("it did not reach the end of the line within 20 seconds".into()),
        }
    };
    let base = run(&program(None, setup, decl).0);
    match (run(&text), base) {
        (Ok((t, (from, to), (_, _, code, bytes), m)), Ok((tb, ..))) => {
            w.tstates = Some(t.saturating_sub(tb));
            if code.is_empty() {
                // zxbc: the code between the markers, disassembled.
                let mut a = from;
                let mut n = 0;
                while a < to && n < 200 {
                    let (text, len) = m.disassemble(a);
                    w.code.push(format!("{a:04X}  {text}"));
                    w.bytes += len as usize;
                    a = a.wrapping_add(len.max(1));
                    n += 1;
                }
            } else {
                w.code = code;
                w.bytes = bytes;
            }
        }
        (Err(e), _) | (_, Err(e)) => w.problem = Some(e),
    }
    w.ms = t0.elapsed().as_secs_f64() * 1000.0;
    w
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rom_numbers() {
        assert_eq!(rom_float(10.0), [0, 0, 10, 0, 0]);
        assert_eq!(rom_float(-1.0), [0, 0xFF, 0xFF, 0xFF, 0]);
        // 0.5: exponent $80, mantissa 0 (the sign bit's place).
        assert_eq!(rom_float(0.5), [0x80, 0, 0, 0, 0]);
        assert_eq!(rom_float(1.5)[..2], [0x81, 0x40]);
        let t = tokenise("10 PLOT 1, 2").unwrap();
        assert_eq!(&t[..4], &[0, 10, 17, 0]);
        assert_eq!(t[4], 0xF6);
    }

    /// U3: every example runs the ROM way and the zxc way, zxc is the
    /// faster, and its code for the line is shown; zxbc when it is
    /// installed. `FERRITE_THREE_WAYS_OUT=FILE` writes the comparisons.
    #[test]
    fn examples_compare() {
        let zxbc = zxc::zxbc::find();
        let mut all = String::new();
        for e in EXAMPLES {
            let c = compare(e.line, e.setup, e.decl, zxbc.as_deref());
            all.push_str(&c.text());
            all.push('\n');
            let rom = &c.ways[0];
            let zxc = &c.ways[2];
            assert!(rom.problem.is_none(), "{}: ROM: {:?}", e.title, rom.problem);
            assert!(zxc.problem.is_none(), "{}: zxc: {:?}", e.title, zxc.problem);
            let (r, z) = (rom.tstates.unwrap(), zxc.tstates.unwrap());
            assert!(r > z && z > 0, "{}: ROM {r} T, zxc {z} T", e.title);
            assert!(!zxc.code.is_empty(), "{}: no zxc listing", e.title);
            if zxbc.is_some() {
                assert!(c.ways[1].problem.is_none() && c.ways[1].tstates.is_some(), "{}: zxbc: {:?}", e.title, c.ways[1].problem);
            }
        }
        if let Ok(p) = std::env::var("FERRITE_THREE_WAYS_OUT") {
            std::fs::write(p, &all).unwrap();
        }
    }

    /// A line the ROM rejects says why, in the ROM's words.
    #[test]
    fn rom_report_is_given() {
        let c = compare("PRINT q", "", "", None);
        assert!(c.ways[0].problem.as_deref().is_some_and(|p| p.contains("Variable not found")), "{:?}", c.ways[0].problem);
        assert!(c.ways[1].problem.as_deref().is_some_and(|p| p.contains("optional")));
    }
}
