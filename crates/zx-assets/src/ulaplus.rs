//! ULAplus palettes (stage U5.2): 64 entries chosen from 256 colours (GRB
//! 3:3:2), four colour sets of 16 (ink 0-7, then paper 0-7; an
//! attribute's FLASH and BRIGHT pick the set), the standard colour each
//! entry stands in for when there is no ULAplus (the Kit's fallback), and
//! the Kit's palette block (`ulaplus.asm`'s `up_load` takes it) as
//! assembler, read back byte for byte.

use std::fmt::Write as _;

use zx_gfx::palette::{COLOUR_NAMES, spectrum_rgb, ulaplus_rgb};

/// A ULAplus palette: register n is entry n.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Palette(pub [u8; 64]);

impl Default for Palette {
    /// The standard colours (set 0 normal, 1 BRIGHT, 2 FLASH, 3 both), the
    /// nearest ULAplus can show.
    fn default() -> Palette {
        Palette(crate::target::default_ulaplus_palette())
    }
}

/// The colour sets' names.
pub const SETS: [&str; 4] = ["set 0 (normal)", "set 1 (BRIGHT)", "set 2 (FLASH)", "set 3 (FLASH + BRIGHT)"];

impl Palette {
    /// Entry `i` (0-63) as RGB.
    pub fn rgb(&self, i: usize) -> [u8; 3] {
        ulaplus_rgb(self.0[i & 63])
    }

    /// The register for colour `c` (0-7) as INK or PAPER in a set (0-3).
    pub fn index(set: usize, paper: bool, c: usize) -> usize {
        (set & 3) * 16 + if paper { 8 } else { 0 } + (c & 7)
    }

    /// What entry `i` shows without ULAplus: the standard colour of the
    /// attribute bits that pick it (BRIGHT from the set; FLASH swaps INK
    /// and PAPER every 16 frames, shown unswapped).
    pub fn fallback_rgb(i: usize) -> [u8; 3] {
        let set = (i >> 4) & 3;
        spectrum_rgb((i & 7) as u8, set & 1 != 0)
    }

    /// Entry `i` in words: "set 1 (BRIGHT) PAPER 2 (red)".
    pub fn describe(i: usize) -> String {
        let set = (i >> 4) & 3;
        let role = if i & 8 != 0 { "PAPER" } else { "INK" };
        format!("{} {role} {} ({})", SETS[set], i & 7, COLOUR_NAMES[i & 7])
    }

    /// The GRB 3:3:2 value as its three parts (G 0-7, R 0-7, B 0-3).
    pub fn grb(v: u8) -> (u8, u8, u8) {
        (v >> 5, (v >> 2) & 7, v & 3)
    }

    pub fn from_grb(g: u8, r: u8, b: u8) -> u8 {
        ((g & 7) << 5) | ((r & 7) << 2) | (b & 3)
    }

    /// The Kit's palette block: `label:` then four `db` lines of 16 (one a
    /// colour set), the format `up_load` reads.
    pub fn to_asm(&self, label: &str) -> String {
        let mut s = format!("; ULAplus palette (U5.2): 64 entries G3 R3 B2, four sets of ink 0-7 then paper 0-7\n{label}:\n");
        for (set, chunk) in self.0.chunks(16).enumerate() {
            let bytes: Vec<String> = chunk.iter().map(|b| format!("${b:02X}")).collect();
            let _ = writeln!(s, "        db {}  ; {}", bytes.join(","), SETS[set]);
        }
        s
    }

    /// Read a palette block back: the 64 bytes of the `db` lines after
    /// `label:` (any number a line, `$`, `0x`, `%` or decimal).
    pub fn from_asm(text: &str, label: &str) -> Result<Palette, String> {
        let mut bytes = Vec::new();
        let mut inside = false;
        for (i, line) in text.lines().enumerate() {
            let code = line.split(';').next().unwrap_or("").trim();
            if !inside {
                if code.strip_suffix(':').is_some_and(|l| l.trim() == label) || code.starts_with(&format!("{label}:")) {
                    inside = true;
                    let rest = code[label.len() + 1..].trim();
                    if rest.is_empty() {
                        continue;
                    }
                    bytes.extend(db_values(rest).map_err(|e| format!("line {}: {e}", i + 1))?);
                }
                continue;
            }
            if code.is_empty() {
                continue;
            }
            match db_values(code) {
                Ok(v) => bytes.extend(v),
                Err(_) if bytes.len() >= 64 => break,
                Err(e) => return Err(format!("line {}: {e}", i + 1)),
            }
            if bytes.len() >= 64 {
                break;
            }
        }
        if !inside {
            return Err(format!("no `{label}:` in the text"));
        }
        if bytes.len() < 64 {
            return Err(format!("{label}: {} entries, a palette has 64", bytes.len()));
        }
        let mut p = [0u8; 64];
        p.copy_from_slice(&bytes[..64]);
        Ok(Palette(p))
    }
}

fn db_values(code: &str) -> Result<Vec<u8>, String> {
    let rest = code
        .strip_prefix("db ")
        .or_else(|| code.strip_prefix("DB "))
        .or_else(|| code.strip_prefix("defb "))
        .ok_or_else(|| format!("expected `db`, found `{code}`"))?;
    rest.split(',')
        .map(|v| {
            let v = v.trim();
            let n = if let Some(h) = v.strip_prefix('$').or_else(|| v.strip_prefix("0x")) {
                u32::from_str_radix(h, 16)
            } else if let Some(b) = v.strip_prefix('%') {
                u32::from_str_radix(b, 2)
            } else {
                v.parse()
            };
            n.ok().filter(|n| *n <= 255).map(|n| n as u8).ok_or_else(|| format!("'{v}' is not a byte"))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grb_parts() {
        assert_eq!(Palette::grb(0b111_010_01), (7, 2, 1));
        assert_eq!(Palette::from_grb(7, 2, 1), 0b111_010_01);
        assert_eq!(Palette::index(1, true, 2), 16 + 8 + 2);
        assert_eq!(Palette::describe(26), "set 1 (BRIGHT) PAPER 2 (red)");
    }
}
