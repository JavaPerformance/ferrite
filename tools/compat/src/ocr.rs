//! Reading text off the Spectrum screen (the ROM character set, normal or
//! inverse), as in crates/zx/tests/common, but on the displayed screen
//! bank's bytes (the 128K's second screen included).

use crate::image::ROM_48;

/// The 32x24 character grid of a 6912-byte screen; unknown cells are '?',
/// 0x7F (the copyright sign) is '©'.
pub fn screen_text(scr: &[u8]) -> Vec<String> {
    let font = &ROM_48[0x3D00..0x4000];
    let mut lines = Vec::new();
    for row in 0..24usize {
        let mut s = String::new();
        for col in 0..32usize {
            let mut cell = [0u8; 8];
            for (i, b) in cell.iter_mut().enumerate() {
                let y = row * 8 + i;
                let off = ((y & 0xC0) << 5) | ((y & 7) << 8) | ((y & 0x38) << 2) | col;
                *b = scr[off];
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

/// What the text on the screen says about the run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sign {
    /// "Tape loading error" and other loader / disk failures.
    LoadError(String),
    /// A copyright line of a ROM: the machine was reset (or never left the
    /// menu / BASIC).
    Copyright(String),
    /// A BASIC report ("0 OK, 10:1", "C Nonsense in BASIC, 0:1"...).
    Report(String),
}

const LOAD_ERRORS: &[&str] = &[
    "Tape loading error",
    "loading error",
    "LOADING ERROR",
    "Loading error",
    "Drive A: not ready",
    "not ready",
    "Retry, Ignore or Cancel",
    "Disk error",
    "Disc error",
    "Disc Error",
    "Disk Error",
    "No disk",
    "No disc",
    "Disk I/O",
    "Bad sector",
    "File not found",
    "No file(s)",
    "CRC error",
    "Seek error",
];

/// A 48K/128K report line: "<code> <message>, <line>:<statement>".
fn report(line: &str) -> Option<String> {
    let l = line.trim();
    let b = l.as_bytes();
    if b.len() < 6 || !(b[0].is_ascii_digit() || b[0].is_ascii_uppercase()) || b[1] != b' ' {
        return None;
    }
    let (msg, pos) = l.rsplit_once(", ")?;
    let (n, s) = pos.split_once(':')?;
    let digits = |x: &str| !x.is_empty() && x.bytes().all(|c| c.is_ascii_digit());
    (digits(n) && digits(s) && msg.len() > 3).then(|| l.to_string())
}

pub fn signs(lines: &[String]) -> Vec<Sign> {
    let mut out = Vec::new();
    for l in lines {
        if let Some(e) = LOAD_ERRORS.iter().find(|e| l.contains(*e)) {
            out.push(Sign::LoadError(format!("{e}: {}", l.trim())));
            continue;
        }
        // The ROMs' own lines (a game's "© 1984 ..." title is not a reset).
        if l.contains("Sinclair Research Ltd") || l.contains("Amstrad Plc") || l.contains("1982 Amstrad") {
            out.push(Sign::Copyright(l.trim().to_string()));
            continue;
        }
        if let Some(r) = report(l) {
            out.push(Sign::Report(r));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports() {
        assert_eq!(report("R Tape loading error, 0:1").as_deref(), Some("R Tape loading error, 0:1"));
        assert_eq!(report("0 OK, 30:1").as_deref(), Some("0 OK, 30:1"));
        assert_eq!(report("SCORE 0001200, HI:5"), None);
        assert_eq!(report("hello"), None);
    }
}
