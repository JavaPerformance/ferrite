//! How a tape starts on the 128K models when `Tape128Mode::Auto` decides.
//! The first step that has an answer wins:
//!
//! 1. The TZX hardware block (0x33): "does not run" on this model, or only
//!    16K/48K machines listed, gives USR 0; "uses its special features"
//!    gives 128 BASIC.
//!    Known game code that accidentally writes the 128K paging register
//!    starts with paging locked.
//! 2. A BASIC program on the tape with a 128 BASIC command (PLAY, SPECTRUM,
//!    the RAM disk's `LOAD !`, `SAVE !`, `CAT !` ...) gives 128 BASIC; in 48
//!    BASIC it would stop with "Nonsense in BASIC".
//! 3. Code on the tape that pages the 128K's memory (`LD BC,$7FFD`, or 128
//!    BASIC's copy of the port in BANK_M, 0x5B5C) gives 128 BASIC: such
//!    games are made for the 128K and often expect 128 BASIC's state (BANK_M
//!    with the 48 BASIC ROM bit set, its routines at 0x5B00) to find the
//!    128K, page banks or play the AY.
//! 4. A TOSEC-style machine tag in the file name with only 128K-family
//!    machines ("(128K)", "(+2A-+3)", "(Pentagon 128K)") gives 128 BASIC.
//!    One that names the 16K/48K too ("(48K-128K)") gives USR 0: such a
//!    game runs on both, and a game that needs 128 BASIC's state is mostly
//!    found by steps 1 to 3 (measured: MACHINE_CHOICE.md, "How a tape
//!    starts on the 128K").
//! 5. Otherwise USR 0: 48 BASIC with paging unlocked, the way 48K games ran
//!    on a 128K; it also runs those that load over the 128 BASIC's
//!    workspace at 0x5B00 (in 48 BASIC only the printer buffer).

use zx_tape::{HardwareInfo, Tape};

use crate::{Model, Tape128Mode, TapeStart, TapeStartReason};

/// TZX hardware type 0 (computers): the IDs that matter here.
pub(crate) const ZX16: u8 = 0;
pub(crate) const ZX48: u8 = 1;
pub(crate) const ZX48_ISSUE1: u8 = 2;
pub(crate) const ZX128: u8 = 3;
pub(crate) const PLUS2: u8 = 4;
pub(crate) const PLUS2A_PLUS3: u8 = 5;
pub(crate) const PENTAGON: u8 = 8;
pub(crate) const ZX128_SPANISH: u8 = 14;
pub(crate) const FAMILY_128: [u8; 5] = [ZX128, PLUS2, PLUS2A_PLUS3, PENTAGON, ZX128_SPANISH];

/// TZX hardware info values.
pub(crate) const USES_IT: u8 = 1;
pub(crate) const DOES_NOT_RUN: u8 = 3;

/// `name` is the tape's file name (for step 4; may be empty).
pub(crate) fn decide(tape: &Tape, model: Model, name: &str) -> TapeStart {
    let basic128 = |reason| TapeStart { mode: Tape128Mode::Basic128, reason };
    if let Some(s) = from_hardware(tape.hardware(), model) {
        s
    } else if needs_paging_lock(tape) {
        TapeStart { mode: Tape128Mode::Basic48, reason: TapeStartReason::NeedsPagingLock }
    } else if let Some(k) = programs(tape).iter().find_map(|p| basic_128_command(p)) {
        basic128(TapeStartReason::Basic128Keyword(k))
    } else if pages_128k(tape) {
        basic128(TapeStartReason::Pages128k)
    } else if name_says_128k(name) && !name_says_48k(name) {
        basic128(TapeStartReason::Name128k)
    } else if name_says_128k(name) {
        TapeStart { mode: Tape128Mode::Usr0, reason: TapeStartReason::Name48k128k }
    } else {
        TapeStart { mode: Tape128Mode::Usr0, reason: TapeStartReason::No128Basic }
    }
}

/// The original Knight Lore code and its standard-speed reissue both write to
/// $7EFD on Start. Identify the final game block independently of its filename,
/// loader, tape timing and archive comments. FNV-1a covers flag through checksum.
fn needs_paging_lock(tape: &Tape) -> bool {
    let last = (0..tape.blocks().len()).rev().find_map(|i| tape.block_data(i));
    let Some(block) = last.filter(|bytes| bytes.len() == 30_722) else { return false };
    let hash = block.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &v| (h ^ u64::from(v)).wrapping_mul(0x100_0000_01b3));
    matches!(hash, 0xf369_a11e_d88e_67d9 | 0x2764_9cda_afb3_fbb9)
}

/// Step 1: the TZX hardware block, if it settles the question.
fn from_hardware(hw: &[HardwareInfo], model: Model) -> Option<TapeStart> {
    let computers: Vec<(u8, u8)> = hw.iter().filter(|h| h.hw_type == 0).map(|h| (h.hw_id, h.info)).collect();
    // This model's entry, else the nearest 128K's.
    let order: &[u8] = match model {
        Model::SpectrumPlus2 => &[PLUS2, ZX128, ZX128_SPANISH],
        Model::SpectrumPlus2A | Model::SpectrumPlus3 => &[PLUS2A_PLUS3, ZX128, PLUS2],
        Model::Pentagon128 => &[PENTAGON, ZX128, PLUS2],
        _ => &[ZX128, ZX128_SPANISH, PLUS2],
    };
    let own = order.iter().find_map(|id| computers.iter().find(|c| c.0 == *id).map(|c| c.1));
    let start = |mode, reason| Some(TapeStart { mode, reason });
    match own {
        Some(DOES_NOT_RUN) => start(Tape128Mode::Usr0, TapeStartReason::HardwareDoesNotRun),
        Some(USES_IT) => start(Tape128Mode::Basic128, TapeStartReason::HardwareUses128k),
        Some(_) => None,
        None => {
            let any_128 = computers.iter().any(|c| FAMILY_128.contains(&c.0));
            let a_48k = computers.iter().any(|c| matches!(c.0, ZX16 | ZX48 | ZX48_ISSUE1) && c.1 != DOES_NOT_RUN);
            if !any_128 && a_48k { start(Tape128Mode::Usr0, TapeStartReason::Hardware48kOnly) } else { None }
        }
    }
}

/// The BASIC programs on the tape (their program part, without the
/// variables): each "Program:" header with the data block after it. Later
/// programs count too: a loader often loads the real (128 BASIC) program.
fn programs(tape: &Tape) -> Vec<Vec<u8>> {
    let n = tape.blocks().len();
    let mut out = Vec::new();
    for at in 0..n {
        let Some(header) = tape.block_data(at).filter(|d| d.len() >= 19 && d[0] == 0x00 && d[1] == 0x00) else {
            continue;
        };
        // The data block follows (pauses, text and the like may come
        // between); another header first means the program is missing.
        let Some(data) = (at + 1..n).find_map(|i| tape.block_data(i).filter(|d| d.len() >= 2)) else { break };
        if data[0] != 0xFF {
            continue;
        }
        let body = &data[1..data.len() - 1];
        let length = u16::from_le_bytes([header[12], header[13]]) as usize;
        let vars = u16::from_le_bytes([header[16], header[17]]) as usize;
        out.push(body[..body.len().min(length).min(vars)].to_vec());
    }
    out
}

/// Z80 code that pages the 128K's memory: `LD BC,$7FFD` (the paging port),
/// `LD A,($5B5C)` / `LD ($5B5C),A` (BANK_M, 128 BASIC's copy of it).
const PAGING_CODE: [[u8; 3]; 3] = [[0x01, 0xFD, 0x7F], [0x3A, 0x5C, 0x5B], [0x32, 0x5C, 0x5B]];

/// Step 3: any block (BASIC with code in REMs, CODE, headerless, turbo)
/// holds paging code. Protected loaders that decrypt their code hide it,
/// and 3 bytes can turn up in any data by chance (rarely: then the tape
/// loads in 128 BASIC, as before USR 0 mode existed).
fn pages_128k(tape: &Tape) -> bool {
    (0..tape.blocks().len())
        .filter_map(|i| tape.block_data(i))
        .any(|d| d.windows(3).any(|w| PAGING_CODE.iter().any(|p| w == p)))
}

/// Step 4: a TOSEC-style machine tag in the file name, "(48K-128K)", with
/// a 128K-family machine in it. Only tags made of machine names count:
/// "(Graphtext 128)" or "(1985)" do not.
fn name_says_128k(name: &str) -> bool {
    machine_tags(name).iter().any(|machines| machines.iter().any(|m| !matches!(m.as_str(), "16K" | "48K")))
}

/// A machine tag that names the 16K or 48K too: "(48K-128K)". Such a tape
/// starts in USR 0 when nothing on it needs 128 BASIC (steps 1 to 3):
/// on the 2,760 titles the compatibility sweep runs on the 128K, 2,481
/// were ok so against 2,448 when the tag gave 128 BASIC (51 fixed, 8 lost
/// against starting every tape in 128 BASIC; MACHINE_CHOICE.md, "How a
/// tape starts on the 128K").
fn name_says_48k(name: &str) -> bool {
    machine_tags(name).iter().any(|machines| machines.iter().any(|m| matches!(m.as_str(), "16K" | "48K")))
}

/// The TOSEC-style machine tags in a file name (not its directories):
/// each "(...)" made only of machine names joined by '-', upper case
/// ("(48K-128K)" gives ["48K", "128K"]).
pub(crate) fn machine_tags(name: &str) -> Vec<Vec<String>> {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let mut out = Vec::new();
    let mut rest = base;
    while let Some(open) = rest.find('(') {
        let after = &rest[open + 1..];
        let Some(close) = after.find(')') else { break };
        let tag = after[..close].to_ascii_uppercase();
        let machines: Vec<String> = tag.split('-').map(str::to_string).collect();
        let known = |m: &str| {
            matches!(
                m,
                "16K" | "48K" | "128K" | "+2" | "+2A" | "+2B" | "+3" | "PENTAGON" | "PENTAGON 128" | "PENTAGON 128K" | "SCORPION"
            )
        };
        if machines.iter().all(|m| known(m)) {
            out.push(machines);
        }
        rest = &after[close + 1..];
    }
    out
}

/// Keyword tokens.
const SPECTRUM: u8 = 0xA3; // 128 BASIC (UDG "T" in 48 BASIC)
const PLAY: u8 = 0xA4; // 128 BASIC (UDG "U" in 48 BASIC)
const THEN: u8 = 0xCB;
const CAT: u8 = 0xCF;
const ERASE: u8 = 0xD2;
const MERGE: u8 = 0xD5;
const VERIFY: u8 = 0xD6;
const REM: u8 = 0xEA;
const LOAD: u8 = 0xEF;
const SAVE: u8 = 0xF8;

/// The first command of `program` that only 128 BASIC (or +3 BASIC)
/// accepts. Only statement starts count, outside strings, numbers and REMs,
/// in lines whose structure is sound (a protected loader hides code behind
/// odd line lengths: the scan stops there).
pub(crate) fn basic_128_command(program: &[u8]) -> Option<&'static str> {
    let mut i = 0;
    while i + 4 <= program.len() {
        // Line numbers go up to 9999 (16383 with POKEs); above that the
        // variables (or hidden code) start.
        if program[i] >= 0x40 {
            break;
        }
        let len = u16::from_le_bytes([program[i + 2], program[i + 3]]) as usize;
        let start = i + 4;
        let end = start + len;
        if len == 0 || end > program.len() || program[end - 1] != 0x0D {
            break;
        }
        if let Some(k) = line_128_command(&program[start..end]) {
            return Some(k);
        }
        i = end;
    }
    None
}

fn line_128_command(line: &[u8]) -> Option<&'static str> {
    let mut statement_start = true;
    let mut j = 0;
    while j < line.len() {
        let c = line[j];
        let mut next_start = false;
        match c {
            0x0D => break,
            b'"' => {
                // Skip the string ("" inside it is two quotes in a row,
                // which this handles as two strings).
                j += 1;
                while j < line.len() && line[j] != b'"' {
                    j += 1;
                }
            }
            // A number's hidden 5-byte form.
            0x0E => j += 5,
            // INK..OVER with one parameter byte, AT / TAB with two.
            0x10..=0x15 => {
                j += 2;
                continue;
            }
            0x16 | 0x17 => {
                j += 3;
                continue;
            }
            b' ' => {
                j += 1;
                continue;
            }
            b':' | THEN => next_start = true,
            REM if statement_start => break,
            PLAY if statement_start => return Some("PLAY"),
            SPECTRUM if statement_start => return Some("SPECTRUM"),
            // The RAM disk: LOAD !"name", CAT ! ...
            LOAD | SAVE | MERGE | VERIFY | CAT | ERASE
                if statement_start && line[j + 1..].iter().find(|&&b| b != b' ') == Some(&b'!') =>
            {
                return Some(match c {
                    LOAD => "LOAD !",
                    SAVE => "SAVE !",
                    MERGE => "MERGE !",
                    VERIFY => "VERIFY !",
                    CAT => "CAT !",
                    _ => "ERASE !",
                });
            }
            _ => {}
        }
        statement_start = next_start;
        j += 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A program from lines of (number, tokenised text without the ENTER).
    fn program(lines: &[(u16, &[u8])]) -> Vec<u8> {
        let mut p = Vec::new();
        for (n, text) in lines {
            p.extend_from_slice(&n.to_be_bytes());
            p.extend_from_slice(&(text.len() as u16 + 1).to_le_bytes());
            p.extend_from_slice(text);
            p.push(0x0D);
        }
        p
    }

    /// A program's header and data block (flag and data, no checksum).
    fn program_blocks(prog: &[u8]) -> [Vec<u8>; 2] {
        let mut header = vec![0x00, 0x00];
        header.extend_from_slice(b"loader    ");
        header.extend_from_slice(&(prog.len() as u16).to_le_bytes());
        header.extend_from_slice(&10u16.to_le_bytes());
        header.extend_from_slice(&(prog.len() as u16).to_le_bytes());
        let mut data = vec![0xFF];
        data.extend_from_slice(prog);
        [header, data]
    }

    /// A CODE header and data block for `code` at 0x8000.
    fn code_blocks(code: &[u8]) -> [Vec<u8>; 2] {
        let mut header = vec![0x00, 0x03];
        header.extend_from_slice(b"code      ");
        header.extend_from_slice(&(code.len() as u16).to_le_bytes());
        header.extend_from_slice(&0x8000u16.to_le_bytes());
        header.extend_from_slice(&0x8000u16.to_le_bytes());
        let mut data = vec![0xFF];
        data.extend_from_slice(code);
        [header, data]
    }

    /// A TZX with an optional hardware block, then standard-speed blocks.
    fn tzx_of(hardware: &[(u8, u8, u8)], blocks: &[Vec<u8>]) -> Tape {
        let mut t = b"ZXTape!\x1a\x01\x14".to_vec();
        if !hardware.is_empty() {
            t.push(0x33);
            t.push(hardware.len() as u8);
            for &(a, b, c) in hardware {
                t.extend_from_slice(&[a, b, c]);
            }
        }
        for block in blocks {
            let mut block = block.clone();
            block.push(block.iter().fold(0, |a, b| a ^ b));
            t.extend_from_slice(&[0x10, 0xE8, 0x03]);
            t.extend_from_slice(&(block.len() as u16).to_le_bytes());
            t.extend_from_slice(&block);
        }
        Tape::from_bytes(&t, "t.tzx").unwrap()
    }

    /// A TZX with an optional hardware block, then a BASIC program.
    fn tzx(hardware: &[(u8, u8, u8)], prog: &[u8]) -> Tape {
        tzx_of(hardware, &program_blocks(prog))
    }

    const LOAD_CODE: &[u8] = &[LOAD, b'"', b'"', 0xAF]; // LOAD "" CODE
    const PLAY_LINE: &[u8] = &[PLAY, b'"', b'c', b'"', b':', LOAD, b'"', b'"', 0xAF];

    fn mode(t: &Tape, model: Model) -> (Tape128Mode, TapeStartReason) {
        let s = decide(t, model, "game.tzx");
        (s.mode, s.reason)
    }

    #[test]
    fn plain_loader_is_usr0() {
        let t = tzx(&[], &program(&[(10, LOAD_CODE)]));
        assert_eq!(mode(&t, Model::Spectrum128k), (Tape128Mode::Usr0, TapeStartReason::No128Basic));
    }

    #[test]
    fn play_or_spectrum_or_ram_disk_is_128_basic() {
        let t = tzx(&[], &program(&[(5, &[0xFD, b'2', b'4']), (10, PLAY_LINE)]));
        assert_eq!(mode(&t, Model::Spectrum128k), (Tape128Mode::Basic128, TapeStartReason::Basic128Keyword("PLAY")));
        let t = tzx(&[], &program(&[(10, &[0xFA, b'1', THEN, SPECTRUM])]));
        assert_eq!(mode(&t, Model::SpectrumPlus3), (Tape128Mode::Basic128, TapeStartReason::Basic128Keyword("SPECTRUM")));
        let t = tzx(&[], &program(&[(10, &[LOAD, b'!', b'"', b'x', b'"'])]));
        assert_eq!(mode(&t, Model::Pentagon128), (Tape128Mode::Basic128, TapeStartReason::Basic128Keyword("LOAD !")));
    }

    #[test]
    fn udg_characters_in_strings_rems_and_numbers_do_not_count() {
        // PRINT "<UDG T><UDG U>": REM <U> ... : LET a=<number bytes A3 A4>
        let p = program(&[
            (10, &[0xF5, b'"', SPECTRUM, PLAY, b'"']),
            (20, &[0xF1, b'a', b'=', b'1', 0x0E, 0, 0, SPECTRUM, PLAY, 0]),
            (30, &[REM, PLAY, b':', PLAY]),
            (40, &[0xF5, 0x10, PLAY, b'x']),
        ]);
        assert_eq!(basic_128_command(&p), None);
        // Code hidden behind a bad line length is not read as BASIC.
        let mut q = program(&[(10, LOAD_CODE)]);
        q.extend_from_slice(&[0x00, 0x14, 0xFF, 0x00, PLAY, b':', PLAY]);
        assert_eq!(basic_128_command(&q), None);
    }

    /// The order: the hardware block wins over the BASIC, the BASIC over
    /// the default.
    #[test]
    fn decision_order() {
        let play = program(&[(10, PLAY_LINE)]);
        let plain = program(&[(10, LOAD_CODE)]);
        // (a) "does not run on the 128K" beats PLAY in the loader.
        let t = tzx(&[(0, ZX48, 0), (0, ZX128, DOES_NOT_RUN)], &play);
        assert_eq!(mode(&t, Model::Spectrum128k), (Tape128Mode::Usr0, TapeStartReason::HardwareDoesNotRun));
        // (a) 16K/48K only.
        let t = tzx(&[(0, ZX16, 0), (0, ZX48, 0)], &play);
        assert_eq!(mode(&t, Model::SpectrumPlus2), (Tape128Mode::Usr0, TapeStartReason::Hardware48kOnly));
        // (a) uses the 128K: 128 BASIC even with a plain loader.
        let t = tzx(&[(0, ZX48, 0), (0, ZX128, USES_IT)], &plain);
        assert_eq!(mode(&t, Model::Spectrum128k), (Tape128Mode::Basic128, TapeStartReason::HardwareUses128k));
        // This model's own entry first: the +3 does not run it, the 128K uses it.
        let t = tzx(&[(0, ZX128, USES_IT), (0, PLUS2A_PLUS3, DOES_NOT_RUN)], &plain);
        assert_eq!(mode(&t, Model::SpectrumPlus3).0, Tape128Mode::Usr0);
        assert_eq!(mode(&t, Model::Spectrum128k).0, Tape128Mode::Basic128);
        assert_eq!(mode(&t, Model::Pentagon128).0, Tape128Mode::Basic128, "the 128K's entry");
        // "Runs" settles nothing: (b) then (c).
        let t = tzx(&[(0, ZX48, 0), (0, ZX128, 0)], &play);
        assert_eq!(mode(&t, Model::Spectrum128k), (Tape128Mode::Basic128, TapeStartReason::Basic128Keyword("PLAY")));
        let t = tzx(&[(0, ZX48, 0), (0, ZX128, 2)], &plain);
        assert_eq!(mode(&t, Model::Spectrum128k), (Tape128Mode::Usr0, TapeStartReason::No128Basic));
        // Other hardware (a joystick) is not a machine.
        let t = tzx(&[(3, 0, 1)], &play);
        assert_eq!(mode(&t, Model::Spectrum128k).0, Tape128Mode::Basic128);
        // Only the +2A/+3 listed (does not run) says nothing about a 128K.
        let t = tzx(&[(0, PLUS2A_PLUS3, DOES_NOT_RUN)], &play);
        assert_eq!(mode(&t, Model::Spectrum128k).0, Tape128Mode::Basic128);
    }

    /// A later program counts: a loader that loads a 128 BASIC program
    /// (PLAY in the second one) stays in 128 BASIC.
    #[test]
    fn later_programs_count() {
        let first = program(&[(10, LOAD_CODE)]);
        let second = program(&[(5, &[0xF5]), (100, PLAY_LINE)]);
        let [h1, d1] = program_blocks(&first);
        let [h2, d2] = program_blocks(&second);
        let t = tzx_of(&[], &[h1.clone(), d1.clone(), h2, d2]);
        assert_eq!(mode(&t, Model::Spectrum128k), (Tape128Mode::Basic128, TapeStartReason::Basic128Keyword("PLAY")));
        // A header without its data block is skipped.
        let t = tzx_of(&[], &[h1.clone(), h1, d1]);
        assert_eq!(mode(&t, Model::Spectrum128k).0, Tape128Mode::Usr0);
    }

    /// Step 3: paging code anywhere on the tape gives 128 BASIC; the same
    /// bytes split over two blocks or other ports do not.
    #[test]
    fn paging_code_is_128_basic() {
        let plain = program(&[(10, LOAD_CODE)]);
        let [h, d] = program_blocks(&plain);
        for code in [
            &[0x01, 0xFD, 0x7F, 0x3E, 0x11, 0xED, 0x79][..], // LD BC,7FFD: LD A,11: OUT (C),A
            &[0x00, 0x3A, 0x5C, 0x5B, 0xC9],                  // LD A,(5B5C)
            &[0x32, 0x5C, 0x5B],                              // LD (5B5C),A
        ] {
            let [ch, cd] = code_blocks(code);
            let t = tzx_of(&[], &[h.clone(), d.clone(), ch, cd]);
            assert_eq!(mode(&t, Model::Spectrum128k), (Tape128Mode::Basic128, TapeStartReason::Pages128k), "{code:02X?}");
        }
        for code in [
            &[0x01, 0xFD, 0xFF, 0x3E, 0x07, 0xED, 0x79][..], // the AY's port: no
            &[0x21, 0x00, 0x5B, 0x36, 0xC7],                  // writes 0x5B00: no
        ] {
            let [ch, cd] = code_blocks(code);
            let t = tzx_of(&[], &[h.clone(), d.clone(), ch, cd]);
            assert_eq!(mode(&t, Model::Spectrum128k).0, Tape128Mode::Usr0, "{code:02X?}");
        }
        // The hardware block still comes first.
        let [ch, cd] = code_blocks(&[0x01, 0xFD, 0x7F]);
        let t = tzx_of(&[(0, ZX48, 0), (0, ZX128, DOES_NOT_RUN)], &[h, d, ch, cd]);
        assert_eq!(mode(&t, Model::Spectrum128k).0, Tape128Mode::Usr0);
    }

    /// Step 4: TOSEC machine tags.
    #[test]
    fn file_name_tags() {
        for name in [
            "Game (1987)(Publisher)(128K).tzx",
            "Game (1987)(Publisher)(48K-128K)[a].tap",
            "dir (48K)/Game (1990)(Publisher)(+2A-+3).tzx",
            "Demo (1997)(Group)(Pentagon 128K).tap",
            "Game (1987)(Publisher)(es)(128k).tzx",
        ] {
            assert!(name_says_128k(name), "{name}");
        }
        for name in [
            "Game (1985)(Publisher)(48K).tzx",
            "Game (1983)(Publisher)(16K-48K).tap",
            "Game (1985)(Publisher).tzx",
            "Writer (1986)(Publisher)(Graphtext 128).tap",
            "Game 128 (1985)(Publisher).tzx",
            "/games (128K)/Game (1985)(Publisher)(48K).tzx",
            "",
        ] {
            assert!(!name_says_128k(name), "{name}");
        }
        let t = tzx(&[], &program(&[(10, LOAD_CODE)]));
        let s = decide(&t, Model::Spectrum128k, "Game (1988)(Pub)(128K).tzx");
        assert_eq!((s.mode, s.reason), (Tape128Mode::Basic128, TapeStartReason::Name128k));
        // Runs on both: USR 0, unless the tape needs 128 BASIC.
        let s = decide(&t, Model::Spectrum128k, "Game (1988)(Pub)(48K-128K).tzx");
        assert_eq!((s.mode, s.reason), (Tape128Mode::Usr0, TapeStartReason::Name48k128k));
        let play = tzx(&[], &program(&[(10, PLAY_LINE)]));
        let s = decide(&play, Model::Spectrum128k, "Game (1988)(Pub)(48K-128K).tzx");
        assert_eq!(s.mode, Tape128Mode::Basic128);
        let s = decide(&t, Model::Spectrum128k, "Game (1985)(Pub)(48K).tzx");
        assert_eq!(s.mode, Tape128Mode::Usr0);
    }
}
