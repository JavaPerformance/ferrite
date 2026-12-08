//! Reading text off the Spectrum screen in the ROM character set (normal
//! or inverse), and what that text says about a run: ROM reports, the
//! copyright lines and menus of a reset machine, tape loading errors and
//! "stop the tape" prompts.

use crate::image::ROM_48;

/// The 32x24 character grid of a 6912-byte screen; unknown cells are '?',
/// the copyright sign is '©'. Trailing spaces are trimmed.
pub fn screen_text(scr: &[u8]) -> Vec<String> {
    let glyphs = glyphs();
    let mut lines = Vec::with_capacity(24);
    for row in 0..24usize {
        let mut s = String::with_capacity(32);
        for col in 0..32usize {
            let mut cell = 0u64;
            for i in 0..8 {
                let y = row * 8 + i;
                let off = ((y & 0xC0) << 5) | ((y & 7) << 8) | ((y & 0x38) << 2) | col;
                cell = cell << 8 | scr[off] as u64;
            }
            s.push(glyphs.get(&cell).copied().unwrap_or('?'));
        }
        lines.push(s.trim_end().to_string());
    }
    lines
}

/// The ROM font's 96 characters, normal and inverse, by their 8 bytes.
fn glyphs() -> &'static std::collections::HashMap<u64, char> {
    static G: std::sync::OnceLock<std::collections::HashMap<u64, char>> = std::sync::OnceLock::new();
    G.get_or_init(|| {
        let font = &ROM_48[0x3D00..0x4000];
        let mut m = std::collections::HashMap::new();
        for c in (0..96).rev() {
            let g = font[c * 8..c * 8 + 8].iter().fold(0u64, |a, &b| a << 8 | b as u64);
            let ch = if c == 95 { '©' } else { (b' ' + c as u8) as char };
            m.insert(g, ch);
            m.insert(!g, ch);
        }
        m
    })
}

/// The lines with readable text (more than 3 known characters, most of
/// the line known), for evidence.
pub fn readable(lines: &[String]) -> Vec<String> {
    lines
        .iter()
        .filter(|l| {
            let known = l.chars().filter(|&c| c != '?' && c != ' ').count();
            known > 3 && known * 3 > l.chars().filter(|&c| c != ' ').count() * 2
        })
        .map(|l| l.trim().to_string())
        .collect()
}

/// What the text on the screen says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sign {
    /// "Tape loading error" and loaders' own error messages.
    LoadError(String),
    /// A ROM's copyright line or the 128K/+2/+3 start menu: the machine
    /// was reset.
    Copyright(String),
    /// A BASIC report: "<code> <message>, <line>:<statement>".
    Report { code: char, text: String },
    /// "Stop the tape" (or a translation): the program asks the user to
    /// stop the tape, usually before "press any key".
    StopTape(String),
}

const LOAD_ERRORS: &[&str] = &["tape loading error", "loading error", "load error", "error de carga", "ladefehler"];

const STOP_TAPE: &[&str] = &[
    "stop the tape",
    "stop tape",
    "stop the cassette",
    "stop cassette",
    "stop the recorder",
    "stop your tape",
    "pare la cinta",
    "para la cinta",
    "pare el cassette",
    "para el cassette",
    "detenga la cinta",
    "detener la cinta",
    "pare o gravador",
    "ferma il nastro",
    "fermate il nastro",
    "band anhalten",
    "band stoppen",
    "stoppen sie das band",
    "zastav magnetofon",
];

/// The ROMs' report messages (48 BASIC, then 128 BASIC's additions).
const REPORTS: &[&str] = &[
    "OK", "NEXT without FOR", "Variable not found", "Subscript wrong", "Out of memory", "Out of screen",
    "Number too big", "RETURN without GOSUB", "End of file", "STOP statement", "Invalid argument",
    "Integer out of range", "Nonsense in BASIC", "BREAK - CONT repeats", "Out of DATA", "Invalid file name",
    "No room for line", "STOP in INPUT", "FOR without NEXT", "Invalid I/O device", "Invalid colour",
    "BREAK into program", "RAMTOP no good", "Statement lost", "Invalid stream", "FN without DEF",
    "Parameter error", "Tape loading error", "MERGE error", "Wrong file type", "CODE error",
    "Too many brackets", "File already exists", "Invalid name", "File does not exist", "Invalid device",
    "Invalid baud rate", "Invalid note name", "Note out of range", "Out of range", "Too many tied notes",
];

/// A 48K/128K report line: "<code> <message>, <line>:<statement>", the
/// message one of the ROMs' own.
pub fn report(line: &str) -> Option<(char, String)> {
    let l = line.trim();
    let b = l.as_bytes();
    // 48 BASIC's codes are 0-9 and A-R; 128 BASIC adds a-o.
    let code_ok = matches!(b.first(), Some(b'0'..=b'9' | b'A'..=b'R' | b'a'..=b'o'));
    if b.len() < 8 || !code_ok || b[1] != b' ' {
        return None;
    }
    let (msg, pos) = l.rsplit_once(", ")?;
    let (n, s) = pos.split_once(':')?;
    let digits = |x: &str| !x.is_empty() && x.len() <= 5 && x.bytes().all(|c| c.is_ascii_digit());
    (digits(n) && digits(s) && REPORTS.contains(&&msg[2..])).then(|| (b[0] as char, l.to_string()))
}

/// The signs on a screen's text. A report is looked for on any line (a
/// report sits on the bottom line, but a crashed program may have
/// scrolled it).
pub fn signs(lines: &[String]) -> Vec<Sign> {
    let mut out = Vec::new();
    for l in lines {
        let low = l.to_ascii_lowercase();
        if let Some((code, text)) = report(l) {
            if code == 'R' && low.contains("loading error") {
                out.push(Sign::LoadError(text));
            } else {
                out.push(Sign::Report { code, text });
            }
            continue;
        }
        if LOAD_ERRORS.iter().any(|e| low.contains(e)) {
            out.push(Sign::LoadError(l.trim().to_string()));
            continue;
        }
        // The ROMs' own lines (a game's "© 1984 ..." title is not a reset).
        if l.contains("Sinclair Research Ltd") || l.contains("Amstrad Plc") || l.contains("1982 Amstrad") {
            out.push(Sign::Copyright(l.trim().to_string()));
            continue;
        }
        if STOP_TAPE.iter().any(|e| low.contains(e)) {
            out.push(Sign::StopTape(l.trim().to_string()));
        }
    }
    // The 128K/+2/+2A/+3 start menu (its copyright line is not always on
    // screen): the menu entries.
    let all = lines.join("\n");
    if (all.contains("Tape Loader") || all.contains("Loader"))
        && (all.contains("128 BASIC") || all.contains("+3 BASIC"))
        && all.contains("Calculator")
        && !out.iter().any(|s| matches!(s, Sign::Copyright(_)))
    {
        out.push(Sign::Copyright("the 128K start menu".into()));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports() {
        assert_eq!(report("R Tape loading error, 0:1").map(|r| r.0), Some('R'));
        assert_eq!(report("0 OK, 30:1").map(|r| r.0), Some('0'));
        assert_eq!(report("B Integer out of range, 10:3").map(|r| r.0), Some('B'));
        assert_eq!(report("SCORE 0001200, HI:5"), None);
        assert_eq!(report("hello"), None);
        assert_eq!(report("1 UP, 0:0"), None);
        assert_eq!(report("B Integer out of range, 0:0").map(|r| r.0), Some('B'));
        assert_eq!(report("9 STOP statement, 120:3").map(|r| r.0), Some('9'));
    }

    #[test]
    fn sign_kinds() {
        let l = |s: &str| vec![s.to_string()];
        assert!(matches!(signs(&l("R Tape loading error, 0:1"))[..], [Sign::LoadError(_)]));
        assert!(matches!(signs(&l("D BREAK - CONT repeats, 20:1"))[..], [Sign::Report { code: 'D', .. }]));
        assert!(matches!(signs(&l("© 1982 Sinclair Research Ltd"))[..], [Sign::Copyright(_)]));
        assert!(matches!(signs(&l("STOP THE TAPE, PRESS ANY KEY"))[..], [Sign::StopTape(_)]));
        assert!(signs(&l("PRESS ANY KEY TO START")).is_empty());
    }

    #[test]
    fn reads_the_rom_font() {
        // "OK" at the top left of a blank screen.
        let mut scr = vec![0u8; 6912];
        for (col, ch) in "OK".chars().enumerate() {
            let g = &ROM_48[0x3D00 + (ch as usize - 32) * 8..][..8];
            for (i, &b) in g.iter().enumerate() {
                scr[(i << 8) | col] = b;
            }
        }
        assert_eq!(screen_text(&scr)[0], "OK");
    }
}
