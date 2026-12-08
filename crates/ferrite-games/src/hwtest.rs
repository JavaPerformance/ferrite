//! The hardware test tape (games/hwtest, docs/studio/HWTEST.md): one
//! tape that reports on screen how a real Spectrum behaves where the Kit
//! and the emulator depend on exact timing. No generated assets (text
//! uses the ROM's font).
//!
//! Also the decoder for the two code lines a real machine shows
//! (games/hwtest/README.md, "Summary codes" and "Attached hardware"):
//!
//! * `CODE 48K-PPPPPPS-93C4`: the model, the seven tests' letters and a
//!   CRC-16 of the measured values ([`decode_summary`]), compared with
//!   the codes Ferrite gives (`tests/codes.txt`);
//! * `HW A1U0D0M0C1-7`: the AY chips, ULAplus, DivMMC, the Kempston
//!   mouse and the CPU's speed, with a check digit ([`decode_attached`]).
//!
//! [`decode`] reads either or both from free text (what the user typed
//! off the photograph) and says what they mean.

use crate::project::Project;

pub fn project() -> Project {
    Project::new(crate::games_dir().join("hwtest"))
}

/// The summary codes Ferrite gives on each model and ULA variant (the
/// test checks the tape against this file).
pub const FERRITE_CODES: &str = include_str!("../../../games/hwtest/tests/codes.txt");

/// The tests behind the summary code's seven letters, in order.
pub const TESTS: [&str; 7] = ["MODEL", "FRAME", "FBUS", "CONT", "EAR", "CLEAR", "PAGE"];

/// A summary code: `48K-PPPPPPS-93C4`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Summary {
    /// `48K`, `128`, `2A3`, `PEN` or `TC2`.
    pub model: String,
    /// P (pass), F (fail) or S (skipped) for each of [`TESTS`].
    pub letters: String,
    /// The CRC-16 of the measured values.
    pub crc: u16,
}

impl Summary {
    /// The code as the tape prints it after `CODE `.
    pub fn code(&self) -> String {
        format!("{}-{}-{:04X}", self.model, self.letters, self.crc)
    }

    /// The model in words.
    pub fn model_name(&self) -> &'static str {
        model_name(&self.model)
    }

    /// The Ferrite configurations (`48k`, `48k-late`...) that give exactly
    /// this code.
    pub fn ferrite_matches(&self) -> Vec<&'static str> {
        let code = self.code();
        FERRITE_CODES
            .lines()
            .filter_map(|l| l.split_once(char::is_whitespace))
            .filter(|(_, c)| c.trim() == code)
            .map(|(name, _)| name)
            .collect()
    }

    /// What the code says, a sentence a line.
    pub fn describe(&self) -> Vec<String> {
        let mut v = vec![format!("Summary code {}: {}.", self.code(), self.model_name())];
        let failed: Vec<&str> = TESTS.iter().zip(self.letters.chars()).filter(|(_, l)| *l == 'F').map(|(t, _)| *t).collect();
        let skipped: Vec<&str> = TESTS.iter().zip(self.letters.chars()).filter(|(_, l)| *l == 'S').map(|(t, _)| *t).collect();
        if failed.is_empty() {
            v.push("Every test passed".to_string() + &if skipped.is_empty() { ".".into() } else { format!(" (skipped: {}).", skipped.join(", ")) });
        } else {
            v.push(format!("Failed: {} (see the lines on the photograph).", failed.join(", ")));
        }
        let m = self.ferrite_matches();
        if m.is_empty() {
            v.push(
                "Ferrite gives a different code for this model: compare the photograph with games/hwtest/tests/golden-<model>.png \
                 (an emulator inaccuracy to fix in Ferrite, or a Kit assumption that does not hold on the hardware)."
                    .into(),
            );
        } else {
            v.push(format!("The same as Ferrite's {}: the machine measured exactly what Ferrite emulates.", m.join(", ")));
        }
        v
    }
}

fn model_name(code: &str) -> &'static str {
    match code {
        "48K" => "a 48K",
        "128" => "a 128K or +2",
        "2A3" => "a +2A or +3",
        "PEN" => "a Pentagon 128",
        "TC2" => "a Timex TC2048",
        _ => "an unknown model",
    }
}

/// Read a summary code: `CODE 48K-PPPPPPS-93C4` or without `CODE`.
pub fn decode_summary(text: &str) -> Result<Summary, String> {
    let t = text.trim();
    let t = t.strip_prefix("CODE").unwrap_or(t).trim();
    let parts: Vec<&str> = t.split('-').collect();
    let [model, letters, crc] = parts[..] else {
        return Err(format!("'{t}' is not a summary code (model-7 letters-CRC, e.g. 48K-PPPPPPS-93C4)"));
    };
    let model = model.to_ascii_uppercase();
    if !["48K", "128", "2A3", "PEN", "TC2"].contains(&model.as_str()) {
        return Err(format!("'{model}' is not one of the tape's models (48K, 128, 2A3, PEN, TC2)"));
    }
    let letters = letters.to_ascii_uppercase();
    if letters.len() != 7 || !letters.chars().all(|c| matches!(c, 'P' | 'F' | 'S' | '-')) {
        return Err(format!("'{letters}' should be 7 letters P, F or S"));
    }
    let crc = u16::from_str_radix(crc, 16).ok().filter(|_| crc.len() == 4).ok_or_else(|| format!("'{crc}' should be 4 hex digits"))?;
    Ok(Summary { model, letters, crc })
}

/// The attached-hardware line: `HW A1U0D0M0C1-7`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Attached {
    /// AY chips that answered: 0, 1, 2 (TurboSound).
    pub ay: u8,
    pub ulaplus: bool,
    /// A DivMMC (or a DivIDE: the same control register).
    pub divmmc: bool,
    pub mouse: bool,
    /// The CPU's speed in multiples of 3.5 MHz, rounded (1: a Spectrum's;
    /// 9: 9 times or more; 0: under half).
    pub cpu: u8,
}

impl Attached {
    /// The letters and digits (`A1U0D0M0C1`).
    pub fn text(&self) -> String {
        format!("A{}U{}D{}M{}C{}", self.ay, self.ulaplus as u8, self.divmmc as u8, self.mouse as u8, self.cpu)
    }

    /// The code as the tape prints it after `HW `: the text, `-`, the
    /// check digit.
    pub fn code(&self) -> String {
        let t = self.text();
        format!("{t}-{}", check_digit(&t))
    }

    /// What the line says, a sentence a line. `model`: the summary
    /// code's model (48K, 128...), which tells a built-in AY from an
    /// add-on.
    pub fn describe(&self, model: Option<&str>) -> Vec<String> {
        let mut v = vec![format!("Attached hardware {}:", self.code())];
        let builtin = model.is_some_and(|m| m != "48K" && m != "TC2");
        v.push(match (self.ay, builtin) {
            (0, true) => "No AY answered, on a model that has one: check the photograph again.".into(),
            (0, false) => "No AY.".into(),
            (1, true) => "The AY (built in).".into(),
            (1, false) if model.is_some() => "An AY interface (Melodik-style, at the 128K's ports).".into(),
            (1, false) => "One AY (the model's own on a 128K, else an interface).".into(),
            _ => "Two AYs: TurboSound (six voices).".into(),
        });
        let yes = |b: bool, what: &str| if b { format!("{what}: yes.") } else { format!("{what}: no.") };
        v.push(yes(self.ulaplus, "ULAplus"));
        v.push(yes(self.divmmc, "DivMMC (or DivIDE)"));
        v.push(yes(self.mouse, "Kempston mouse"));
        v.push(match self.cpu {
            0 => "CPU: under half a Spectrum's speed (a broken or slowed machine).".into(),
            1 => "CPU: 3.5 MHz, a Spectrum's speed.".into(),
            9 => "CPU: 9 times a Spectrum's speed or more (31.5 MHz+): beam-racing code (the Kit's mc_) falls back.".into(),
            n => format!(
                "CPU: {n} x 3.5 MHz = {} MHz, a turbo CPU: beam-racing code (the Kit's mc_) falls back, and the timing tests above \
                 do not measure the Spectrum's timings.",
                fmt_mhz(n as u32 * 35)
            ),
        });
        v
    }
}

fn fmt_mhz(tenths: u32) -> String {
    if tenths % 10 == 0 { format!("{}", tenths / 10) } else { format!("{}.{}", tenths / 10, tenths % 10) }
}

/// The check digit of the attached-hardware text (`A1U0D0M0C1`): the
/// four nibbles of its CRC-16/CCITT (polynomial $1021, from $FFFF, the
/// tape's `crc16`) XORed, one hex digit.
pub fn check_digit(text: &str) -> char {
    let crc = crc16(text.as_bytes());
    let x = (crc >> 8) as u8 ^ crc as u8;
    let n = (x >> 4) ^ (x & 15);
    char::from_digit(n as u32, 16).unwrap().to_ascii_uppercase()
}

/// CRC-16/CCITT ($1021, from $FFFF, not reflected), as the tape computes
/// it.
pub fn crc16(data: &[u8]) -> u16 {
    let mut crc: u16 = 0xFFFF;
    for &b in data {
        crc ^= (b as u16) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 { (crc << 1) ^ 0x1021 } else { crc << 1 };
        }
    }
    crc
}

/// Read an attached-hardware line: `HW A1U0D0M0C1-7` or without `HW`.
/// The check digit must match (a misread digit shows).
pub fn decode_attached(text: &str) -> Result<Attached, String> {
    let t = text.trim();
    let t = t.strip_prefix("HW").unwrap_or(t).trim().to_ascii_uppercase();
    let (body, check) = t.split_once('-').ok_or_else(|| format!("'{t}' is not an attached-hardware code (e.g. A1U0D0M0C1-7)"))?;
    let b = body.as_bytes();
    if b.len() != 10 || b[0] != b'A' || b[2] != b'U' || b[4] != b'D' || b[6] != b'M' || b[8] != b'C' {
        return Err(format!("'{body}' should be A, U, D, M and C, each with a digit (e.g. A1U0D0M0C1)"));
    }
    let digit = |i: usize| (b[i] as char).to_digit(10).map(|d| d as u8).ok_or_else(|| format!("'{}' after {} is not a digit", b[i] as char, b[i - 1] as char));
    let flag = |i: usize| digit(i).and_then(|d| if d <= 1 { Ok(d == 1) } else { Err(format!("{} is 0 or 1, not {d}", b[i - 1] as char)) });
    let a = Attached { ay: digit(1)?, ulaplus: flag(3)?, divmmc: flag(5)?, mouse: flag(7)?, cpu: digit(9)? };
    if a.ay > 2 {
        return Err(format!("A is 0, 1 or 2 AY chips, not {}", a.ay));
    }
    let want = check_digit(body);
    if check.len() != 1 || !check.starts_with(want) {
        return Err(format!("the check digit is '{check}', '{body}' gives {want}: a letter or digit was misread"));
    }
    Ok(a)
}

/// What a real machine's codes mean: each `CODE ...` and `HW ...` found
/// in `text` (one per line, as on the screen; the prefixes may be left
/// out), a sentence a line. Errors say what could not be read.
pub fn decode(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut model = None;
    let mut found = false;
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let upper = line.to_ascii_uppercase();
        let attached = upper.starts_with("HW") || (upper.starts_with('A') && upper.contains('U') && !upper.contains("PPP"));
        if attached {
            found = true;
            match decode_attached(line) {
                Ok(a) => out.extend(a.describe(model.as_deref())),
                Err(e) => out.push(format!("HW: {e}.")),
            }
        } else {
            found = true;
            match decode_summary(line) {
                Ok(s) => {
                    model = Some(s.model.clone());
                    out.extend(s.describe());
                }
                Err(e) => out.push(format!("CODE: {e}.")),
            }
        }
    }
    if !found {
        out.push("Type the CODE and HW lines from the bottom of the test's screen.".into());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summary_codes() {
        let s = decode_summary("CODE 48K-PPPPPPS-93C4").unwrap();
        assert_eq!((s.model.as_str(), s.letters.as_str(), s.crc), ("48K", "PPPPPPS", 0x93C4));
        assert_eq!(s.ferrite_matches(), ["48k"]);
        assert_eq!(decode_summary("128-PPPPPPP-E8D7").unwrap().ferrite_matches(), ["128k", "plus2"]);
        let d = decode_summary("2A3-PPFPPPP-1234").unwrap().describe().join(" ");
        assert!(d.contains("Failed: FBUS") && d.contains("different code"), "{d}");
        assert!(decode_summary("48K-PPPPPP-93C4").is_err());
        assert!(decode_summary("ZX8-PPPPPPS-93C4").is_err());
        assert!(decode_summary("48K-PPPPPPS-93G4").is_err());
        // Every code Ferrite gives reads back.
        for l in FERRITE_CODES.lines().filter(|l| !l.contains("needs")) {
            let code = l.split_whitespace().nth(1).unwrap();
            assert_eq!(decode_summary(code).unwrap().code(), code);
        }
    }

    #[test]
    fn attached_codes() {
        // CRC-16/CCITT-FALSE's check value.
        assert_eq!(crc16(b"123456789"), 0x29B1);
        for ay in 0..3 {
            for bits in 0..8u8 {
                for cpu in [0, 1, 2, 4, 9] {
                    let a = Attached { ay, ulaplus: bits & 1 != 0, divmmc: bits & 2 != 0, mouse: bits & 4 != 0, cpu };
                    let code = a.code();
                    assert_eq!(decode_attached(&format!("HW {code}")), Ok(a), "{code}");
                    assert_eq!(decode_attached(&code.to_lowercase()), Ok(a), "{code}");
                }
            }
        }
        // One digit misread: the check digit catches most.
        let code = Attached { ay: 1, cpu: 1, ..Default::default() }.code();
        let caught = (0..10)
            .flat_map(|i| (b'0'..=b'9').map(move |d| (i, d)))
            .filter(|&(i, _)| i % 2 == 1)
            .filter(|&(i, d)| code.as_bytes()[i] != d)
            .filter(|&(i, d)| {
                let mut b = code.clone().into_bytes();
                b[i] = d;
                decode_attached(std::str::from_utf8(&b).unwrap()).is_err()
            })
            .count();
        assert!(caught >= 40, "{caught} of 45 misreads caught");
        assert!(decode_attached("A1U0D0M0C1").is_err());
        assert!(decode_attached("A3U0D0M0C1-0").is_err());
        assert!(decode_attached("A1U2D0M0C1-0").is_err());
    }

    #[test]
    fn decode_both_lines() {
        let hw = Attached { ay: 2, mouse: true, cpu: 1, ..Default::default() }.code();
        let d = decode(&format!("CODE 48K-PPPPPPS-93C4\nHW {hw}\n")).join("\n");
        assert!(d.contains("a 48K") && d.contains("Ferrite's 48k") && d.contains("TurboSound") && d.contains("Kempston mouse: yes"), "{d}");
        let one = Attached { ay: 1, cpu: 2, ..Default::default() }.code();
        let d = decode(&format!("48K-PPPPPPS-93C4\n{one}")).join("\n");
        assert!(d.contains("AY interface") && d.contains("7 MHz"), "{d}");
        let d = decode(&format!("CODE 128-PPPPPPP-E8D7\nHW {one}")).join("\n");
        assert!(d.contains("The AY (built in)"), "{d}");
        assert!(decode("HW A1U0D0M0C1-Z").join(" ").contains("check digit"));
        assert!(decode("").join(" ").contains("Type the CODE"));
    }
}
