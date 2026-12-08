//! Machine choice for tapes (`zx::tape_clues`, `zx::trial_run`,
//! `zx::probe_48k`): trials of synthetic tapes that play the AY, write the
//! 128K's extra RAM banks, use the +2A/+3's special paging, Timex screen
//! modes or ULAplus; and (ignored, it reads a local collection) the
//! measurement against TOSEC-tagged tapes that calibrates
//! `zx::CALIBRATION` (MACHINE_CHOICE.md).

use std::path::{Path, PathBuf};

use zx::{probe_48k, tape_clues, trial_run, Clue, ClueReason, Model, Probe48, TrialRun, CALIBRATION, TRIAL_FRAMES};

/// A BASIC number: its digits, then the hidden 5-byte integer form.
fn number(n: u16) -> Vec<u8> {
    let mut v = n.to_string().into_bytes();
    v.extend_from_slice(&[0x0E, 0x00, 0x00, n as u8, (n >> 8) as u8, 0x00]);
    v
}

/// A .tap with `10 LOAD ""CODE: RANDOMIZE USR 32768` and `code` at 32768.
fn tap(code: &[u8]) -> Vec<u8> {
    // LOAD "" CODE : RANDOMIZE USR 32768
    let mut line = vec![0xEF, b'"', b'"', 0xAF, b':', 0xF9, 0xC0];
    line.extend_from_slice(&number(32768));
    line.push(0x0D);
    tap_with(&line, code)
}

/// A .tap of a BASIC program of one line 10 (`line`, ending in 0x0D)
/// that autostarts, then a CODE block of `code` at 32768 (if any).
fn tap_with(line: &[u8], code: &[u8]) -> Vec<u8> {
    let mut prog = vec![0x00, 10];
    prog.extend_from_slice(&(line.len() as u16).to_le_bytes());
    prog.extend_from_slice(&line);
    let mut out = Vec::new();
    let mut block = |flag: u8, data: &[u8]| {
        let mut b = vec![flag];
        b.extend_from_slice(data);
        b.push(b.iter().fold(0, |a, x| a ^ x));
        out.extend_from_slice(&(b.len() as u16).to_le_bytes());
        out.extend_from_slice(&b);
    };
    let header = |kind: u8, name: &[u8], len: usize, p1: u16, p2: u16| {
        let mut h = vec![kind];
        h.extend_from_slice(&format!("{:<10}", String::from_utf8_lossy(name)).into_bytes()[..10]);
        h.extend_from_slice(&(len as u16).to_le_bytes());
        h.extend_from_slice(&p1.to_le_bytes());
        h.extend_from_slice(&p2.to_le_bytes());
        h
    };
    block(0x00, &header(0, b"loader", prog.len(), 10, prog.len() as u16));
    block(0xFF, &prog);
    if !code.is_empty() {
        block(0x00, &header(3, b"code", code.len(), 0x8000, 0x8000));
        block(0xFF, code);
    }
    out
}

/// AY channel A at volume 15, its tone on, then a loop.
const AY: &[u8] = &[
    0x01, 0xFD, 0xFF, 0x3E, 0x07, 0xED, 0x79, 0x06, 0xBF, 0x3E, 0x3E, 0xED, 0x79, // R7 = tone A only
    0x06, 0xFF, 0x3E, 0x08, 0xED, 0x79, 0x06, 0xBF, 0x3E, 0x0F, 0xED, 0x79, // R8 = 15
    0x06, 0xFF, 0x3E, 0x00, 0xED, 0x79, 0x06, 0xBF, 0x3E, 0x80, 0xED, 0x79, // R0 = $80
    0x18, 0xFE,
];
/// DI, bank 3 at $C000 (48 BASIC ROM), a byte written there.
const BANK3: &[u8] = &[0xF3, 0x01, 0xFD, 0x7F, 0x3E, 0x13, 0xED, 0x79, 0x21, 0x00, 0xC0, 0x36, 0xAA, 0x18, 0xFE];
/// DI, $1FFD = 1 (special paging on a +2A/+3).
const SPECIAL: &[u8] = &[0xF3, 0x01, 0xFD, 0x1F, 0x3E, 0x01, 0xED, 0x79, 0x18, 0xFE];
/// OUT ($FF),2: the Timex hi-colour mode.
const TIMEX: &[u8] = &[0x3E, 0x02, 0xD3, 0xFF, 0x18, 0xFE];
/// 64 ULAplus palette entries, then the palette mode on.
const ULAPLUS: &[u8] = &[
    0x1E, 0x00, 0x01, 0x3B, 0xBF, 0x7B, 0xED, 0x79, 0x06, 0xFF, 0x3E, 0xE0, 0xED, 0x79, 0x1C, 0x7B, 0xFE, 0x40, 0x20, 0xEE,
    // Register $40 (the mode) = 1: the palette on.
    0x06, 0xBF, 0x3E, 0x40, 0xED, 0x79, 0x06, 0xFF, 0x3E, 0x01, 0xED, 0x79, 0x18, 0xFE,
];
/// A 48K program: a border colour, then a loop.
const PLAIN: &[u8] = &[0x3E, 0x02, 0xD3, 0xFE, 0x18, 0xFE];
/// A 128K-aware 48K program: locks the paging (bank 0, screen 5, 48
/// BASIC ROM), then a loop.
const LOCK: &[u8] = &[0xF3, 0x01, 0xFD, 0x7F, 0x3E, 0x30, 0xED, 0x79, 0x18, 0xFE];

/// Atic Atac's accident: `OUT ($FD),A` with A = $5E writes port $5EFD,
/// which a 128K takes as $7FFD (bank 6, screen 7, ROM 1); the game's
/// ordinary writes at $C000 then land in bank 6. Once, then in a loop.
const ATIC: &[u8] = &[0x3E, 0x5E, 0xD3, 0xFD, 0x21, 0x00, 0xC0, 0x36, 0xAA, 0x3E, 0x5E, 0xD3, 0xFD, 0x18, 0xFA];
/// Underwurlde's: `OUT ($FD),A` with A = $BF writes $BFFD (the AY's data
/// port) without a register select.
const UNDERWURLDE: &[u8] = &[0x3E, 0xBF, 0xD3, 0xFD, 0x18, 0xFA];

/// `10 OUT 32765,n`.
fn basic_out(n: u16) -> Vec<u8> {
    let mut line = vec![0xDF];
    line.extend_from_slice(&number(32765));
    line.push(b',');
    line.extend_from_slice(&number(n));
    line.push(0x0D);
    tap_with(&line, &[])
}

fn trial(code: &[u8]) -> TrialRun {
    trial_run("test.tap", &tap(code), 600, None).unwrap()
}

#[test]
fn trial_runs_of_synthetic_tapes() {
    let t = trial(AY);
    assert!(t.ay_frames > 300, "{t:?}");
    assert_eq!(t.verdict(), Some((Model::Spectrum128k, ClueReason::TrialAy)));
    let t = trial(BANK3);
    assert_eq!(t.banks, 1 << 3, "{t:?}");
    assert_eq!(t.verdict(), Some((Model::Spectrum128k, ClueReason::TrialBanks)));
    let t = trial(SPECIAL);
    assert!(t.special_paging, "{t:?}");
    assert_eq!(t.verdict(), Some((Model::SpectrumPlus2A, ClueReason::TrialSpecialPaging)));
    let t = trial(TIMEX);
    assert!(t.timex_frames > 300, "{t:?}");
    assert_eq!(t.verdict(), None, "Timex modes are only reported");
    let t = trial(ULAPLUS);
    assert_eq!((t.ulaplus_writes, t.ulaplus(), t.verdict()), (64, true, None), "{t:?}");
    let t = trial(PLAIN);
    assert_eq!((t.ay_frames, t.banks, t.verdict()), (0, 0, None), "{t:?}");
    // Stray writes page bank 6 in and the game writes it: no evidence.
    let t = trial(ATIC);
    assert_eq!((t.banks, t.paged, t.wild, t.verdict()), (0, false, false, None), "{t:?}");
    assert!(t.stray > 1000, "{t:?}");
    let t = trial(UNDERWURLDE);
    assert_eq!((t.banks, t.ay_frames, t.verdict()), (0, 0, None), "{t:?}");
    // BASIC's OUT command pages deliberately in 128 BASIC too.
    let t = trial_run("test.tap", &basic_out(3), 600, None).unwrap();
    assert!(t.paged && t.stray == 0, "{t:?}");
    // 10 SAVE !"a" CODE 0,100: 128 BASIC's RAM disk counts.
    let mut line = vec![0xF8, b'!', b'"', b'a', b'"', 0xAF];
    line.extend_from_slice(&number(0));
    line.push(b',');
    line.extend_from_slice(&number(100));
    line.push(0x0D);
    let t = trial_run("test.tap", &tap_with(&line, &[]), 600, None).unwrap();
    assert!(t.paged && t.banks != 0, "{t:?}");
    assert_eq!(t.verdict(), Some((Model::Spectrum128k, ClueReason::TrialBanks)));
    assert!(t.complete && t.frames == 600);
    // A deadline in the past stops it at once.
    let t = trial_run("test.tap", &tap(AY), 600, Some(std::time::Instant::now())).unwrap();
    assert!(!t.complete && t.frames == 32, "{t:?}");
    // Not a tape.
    assert!(trial_run("x.scr", &[0; 6912], 10, None).is_err());
}

fn probe(t: &[u8]) -> Probe48 {
    probe_48k("test.tap", t, 600, None).unwrap()
}

/// The 48K probe: AY port accesses and $7FFD writes with a bank count,
/// from machine code or from a BASIC `OUT 32765,n`; a lock alone does not.
#[test]
fn probes_of_synthetic_tapes() {
    let p = probe(&tap(AY));
    assert!(p.ay_access >= 6 && p.fired() && p.reason() == ClueReason::ProbeAy, "{p:?}");
    let p = probe(&tap(BANK3));
    assert_eq!((p.paging_banks, p.ay_access, p.reason()), (1, 0, ClueReason::ProbePaging), "{p:?}");
    let p = probe(&tap(LOCK));
    assert_eq!((p.paging_any, p.fired()), (1, false), "128K-aware only: {p:?}");
    let p = probe(&tap(PLAIN));
    assert_eq!(p, Probe48 { frames: 600, complete: true, ..Probe48::default() });
    // 10 OUT 32765,19 (bank 3): the ROM's OUT counts on a 48K.
    let p = probe(&basic_out(19));
    assert_eq!((p.paging_banks, p.paging_frames, p.paging_values), (1, 1, 1 << 19), "{p:?}");
    // Stray writes: neither paging nor the AY.
    let p = probe(&tap(ATIC));
    assert_eq!((p.paging_banks, p.paging_any, p.fired()), (0, 0, false), "{p:?}");
    assert!(p.paging_stray > 1000 && p.stray_port == 0x5EFD, "{p:?}");
    let p = probe(&tap(UNDERWURLDE));
    assert_eq!((p.ay_access, p.fired()), (0, false), "{p:?}");
    let p = probe_48k("test.tap", &tap(AY), 600, Some(std::time::Instant::now())).unwrap();
    assert!(!p.complete && p.frames == 32, "{p:?}");
    assert!(probe_48k("x.scr", &[0; 6912], 10, None).is_err());
}

/// The static clues of the same tapes and the whole decision: the AY
/// code and the trials weigh in; paging code alone is never firm; a plain
/// tape has no clue at all.
#[test]
fn static_clues_of_synthetic_tapes() {
    let full = |t: &[u8]| {
        let c = tape_clues("test.tap", t, Model::Spectrum48k).unwrap();
        c.decide(None, Some(&trial_run("test.tap", t, 600, None).unwrap()), Some(&probe(t)))
    };
    let c = tape_clues("test.tap", &tap(AY), Model::Spectrum48k).unwrap();
    assert!(c.code.ay && !c.code.paging);
    let v = c.decide(None, None, None);
    assert_eq!((v.reasons(), v.firm, v.better_on_128k()), (vec![ClueReason::CodeAy], true, CALIBRATION[8]));
    let v = full(&tap(AY));
    assert_eq!(v.reasons(), vec![ClueReason::TrialAy, ClueReason::ProbeAy, ClueReason::CodeAy]);
    assert_eq!((v.better_on_128k(), v.ay), (CALIBRATION[1 | 4 | 8], zx::AyUse::Plays));
    let c = tape_clues("test.tap", &tap(BANK3), Model::Spectrum48k).unwrap();
    assert!(c.code.paging && !c.code.ay);
    assert!(!c.decide(None, None, None).firm);
    let v = full(&tap(BANK3));
    assert_eq!((v.reasons(), v.firm), (vec![ClueReason::TrialBanks, ClueReason::ProbePaging, ClueReason::CodePaging], true));
    assert_eq!(v.ay, zx::AyUse::None);
    let v = full(&tap(LOCK));
    assert_eq!((v.reasons(), v.firm, v.better_on_128k()), (vec![ClueReason::CodePaging], false, CALIBRATION[16]));
    let c = tape_clues("test.tap", &tap(PLAIN), Model::Spectrum48k).unwrap();
    assert_eq!(
        c,
        zx::TapeClues { hardware: None, name: None, code: zx::CodeScan::default(), hardware_options: vec![], name_options: vec![] }
    );
    let v = full(&tap(PLAIN));
    assert_eq!((v.best, v.reasons().len(), v.better_on_128k()), (Model::Spectrum48k, 0, CALIBRATION[0]));
    // The Atic Atac pattern: the 48K, sure, with a note.
    let v = full(&tap(ATIC));
    assert_eq!((v.best, v.reasons().len(), v.better_on_128k()), (Model::Spectrum48k, 0, CALIBRATION[0]));
    assert!(v.evidence.iter().any(|e| e.kind == ClueReason::StrayPaging && e.weight == 0.0), "{:?}", v.evidence);
    let v = full(&tap(UNDERWURLDE));
    assert_eq!((v.best, v.ay, v.better_on_128k()), (Model::Spectrum48k, zx::AyUse::None, CALIBRATION[0]));
    // The name tag, outside or inside a zip, is an explicit clue.
    let c = tape_clues("Game (1988)(Pub)(48K).tap", &tap(AY), Model::Spectrum48k).unwrap();
    assert_eq!(c.explicit(None), Some(Clue::Stay(ClueReason::Name48k)));
    let v = c.decide(None, Some(&trial(AY)), Some(&probe(&tap(AY))));
    assert_eq!(v.reasons(), vec![ClueReason::Name48k], "the tag vetoes the trials and the scan");
    assert!(v.better_on_128k() < 0.05);
    // assess(): the same, cached by content the second time.
    let t0 = std::time::Instant::now();
    let a = zx::assess("test.tap", &tap(AY), &zx::Known::default(), zx::Budget::FULL).unwrap();
    let first = t0.elapsed();
    let t1 = std::time::Instant::now();
    let b = zx::assess("other.tap", &tap(AY), &zx::Known::default(), zx::Budget::FULL).unwrap();
    assert_eq!(a, b);
    assert!(t1.elapsed() < first / 4, "cached: {:?} vs {first:?}", t1.elapsed());
    assert_eq!(a.trial.unwrap().frames, TRIAL_FRAMES);
    // Sequential trials give the same answer; a zip's member is assessed.
    let c = zx::assess("test.tap", &tap(BANK3), &zx::Known::default(), zx::Budget { parallel: false, ..zx::Budget::FULL }).unwrap();
    assert_eq!(c.reasons()[0], ClueReason::TrialBanks);
    // Not tapes.
    assert!(tape_clues("x.z80", b"not a snapshot", Model::Spectrum48k).is_none());
    assert!(tape_clues("x.scr", &[0; 6912], Model::Spectrum48k).is_none());
}

// ------------------------------------------------------------ hardware options

/// `body` once a frame: HALT, `body`, back.
fn every_frame(body: &[u8]) -> Vec<u8> {
    let mut v = vec![0x76];
    v.extend_from_slice(body);
    let back = -((body.len() + 3) as i32);
    assert!(back >= -128);
    v.extend_from_slice(&[0x18, back as u8]);
    v
}

/// TurboSound: select the second AY (OUT $FFFD of $FE), set its channel
/// A's volume to 15, select the first again.
const TURBOSOUND: &[u8] = &[
    0x01, 0xFD, 0xFF, 0x3E, 0xFE, 0xED, 0x79, 0x3E, 0x08, 0xED, 0x79, 0x06, 0xBF, 0x3E, 0x0F, 0xED, 0x79, 0x06, 0xFF, 0x3E,
    0xFF, 0xED, 0x79,
];
/// A TurboSound-safe player: selects the second AY, leaves it silent,
/// selects the first.
const TURBOSOUND_SAFE: &[u8] = &[0x01, 0xFD, 0xFF, 0x3E, 0xFE, 0xED, 0x79, 0x3E, 0xFF, 0xED, 0x79];
/// A sample on the Specdrum: LD B,0: LD A,B: OUT ($DF),A: DJNZ (256
/// different values).
const SPECDRUM: &[u8] = &[0x06, 0x00, 0x78, 0xD3, 0xDF, 0x10, 0xFB];
/// The same on the Covox ($FB).
const COVOX: &[u8] = &[0x06, 0x00, 0x78, 0xD3, 0xFB, 0x10, 0xFB];
/// The Kempston mouse: IN from $FBDF (X), $FFDF (Y), $FADF (buttons).
const MOUSE: &[u8] = &[0x01, 0xDF, 0xFB, 0xED, 0x78, 0x01, 0xDF, 0xFF, 0xED, 0x78, 0x01, 0xDF, 0xFA, 0xED, 0x78];
/// The Fuller joystick: IN A,($7F).
const FULLER: &[u8] = &[0xDB, 0x7F];
/// An AY player on a 48K: R8 = 15 every frame.
const AY_PLAYER: &[u8] = &[0x01, 0xFD, 0xFF, 0x3E, 0x08, 0xED, 0x79, 0x06, 0xBF, 0x3E, 0x0F, 0xED, 0x79];

/// `tap` as a .tzx with a hardware block of (type, id, info) entries.
fn tzx(tap: &[u8], hardware: &[(u8, u8, u8)]) -> Vec<u8> {
    let mut v = b"ZXTape!\x1A\x01\x14".to_vec();
    if !hardware.is_empty() {
        v.extend_from_slice(&[0x33, hardware.len() as u8]);
        for &(t, i, n) in hardware {
            v.extend_from_slice(&[t, i, n]);
        }
    }
    let mut at = 0;
    while at + 2 <= tap.len() {
        let len = u16::from_le_bytes([tap[at], tap[at + 1]]) as usize;
        v.extend_from_slice(&[0x10, 0xE8, 0x03]);
        v.extend_from_slice(&tap[at..at + 2 + len]);
        at += 2 + len;
    }
    v
}

/// The options of `name` with `data`, full trials: (id, confidence %,
/// firm, evidence kinds).
fn options(name: &str, data: &[u8], known: &zx::Known) -> Vec<(&'static str, u32, bool, Vec<&'static str>)> {
    let a = zx::assess(name, data, known, zx::Budget::FULL).unwrap();
    a.options
        .iter()
        .map(|o| (o.option.id(), (o.confidence * 100.0).round() as u32, o.firm, o.evidence.iter().map(|e| e.kind.id()).collect()))
        .collect()
}

/// Every option from the ports in the trials, from a TZX hardware
/// block and from a name tag; a game with no signals turns nothing on.
#[test]
fn hardware_options_of_synthetic_tapes() {
    let none = zx::Known::default();
    let strong = |code: &[u8]| options("test.tap", &tap(&every_frame(code)), &none);
    let ports = |id: &'static str, code: bool| (id, 95, true, if code { vec!["ports_strong", "code"] } else { vec!["ports_strong"] });
    // TurboSound plays the first AY too: on a 48K, the AY for the 48K.
    assert_eq!(strong(TURBOSOUND), vec![ports("ay48", false), ports("turbosound", true)]);
    // Selected but silent: the code is a note.
    assert_eq!(strong(TURBOSOUND_SAFE), vec![("turbosound", 0, false, vec!["code"])]);
    assert_eq!(strong(SPECDRUM), vec![ports("specdrum", false)]);
    assert_eq!(strong(COVOX), vec![ports("covox", false)]);
    assert_eq!(strong(MOUSE), vec![ports("kempston_mouse", true)]);
    assert_eq!(strong(FULLER), vec![ports("fuller", false)]);
    assert_eq!(strong(AY_PLAYER), vec![("ay48", 95, true, vec!["ports_strong"])]);
    // ULAplus: 64 palette entries once; its ports in the code.
    assert_eq!(options("test.tap", &tap(ULAPLUS), &none), vec![ports("ulaplus", true)]);
    // Once only (not every frame): Fuller, nothing (loaders read $7F a
    // few times); the mouse looked for, an offer.
    assert_eq!(options("test.tap", &tap(FULLER), &none), vec![]);
    assert_eq!(options("test.tap", &tap(MOUSE), &none), vec![("kempston_mouse", 70, false, vec!["ports_weak", "code"])]);
    // One mouse port alone is a Kempston joystick read at $xxDF.
    assert_eq!(options("test.tap", &tap(&every_frame(&MOUSE[..5])), &none), vec![]);
    // The AY set up once on a 48K: an offer.
    assert_eq!(options("test.tap", &tap(AY), &none), vec![("ay48", 70, false, vec!["ports_weak"])]);
    // No signal, stray paging, the AY's data port alone, 128K paging:
    // nothing.
    for code in [PLAIN, ATIC, UNDERWURLDE, BANK3, LOCK, SPECIAL, TIMEX] {
        assert_eq!(options("test.tap", &tap(code), &none), vec![], "{code:02X?}");
    }
    // A Specdrum game with a (48K) tag: the tag decides the machine, the
    // trials still run for the options.
    let o = options("Drums (1987)(Pub)(48K).tap", &tap(&every_frame(SPECDRUM)), &none);
    assert_eq!(o, vec![ports("specdrum", false)]);
    // The TZX hardware block: uses (certain), runs with (a note).
    let t = tzx(&tap(PLAIN), &[(0, 1, 1), (3, 3, 1), (4, 0, 0), (6, 1, 1)]);
    let o = options("test.tzx", &t, &none);
    assert_eq!(
        o,
        vec![
            ("specdrum", 100, true, vec!["hardware_uses"]),
            ("light_gun", 100, true, vec!["hardware_uses"]),
            ("kempston", 0, false, vec!["hardware_note"]),
        ]
    );
    // Uses, and the ports agree.
    let o = options("test.tzx", &tzx(&tap(&every_frame(COVOX)), &[(3, 7, 1)]), &none);
    assert_eq!(o, vec![("covox", 100, true, vec!["hardware_uses", "ports_strong"])]);
    // A name tag.
    let o = options("Shooting Range (1989)(Pub)[gunstick].tap", &tap(PLAIN), &none);
    assert_eq!(o, vec![("light_gun", 98, true, vec!["name"])]);
    // Without test runs (Budget::STATIC): ULAplus's code is an offer; the
    // mouse's and TurboSound's code are notes.
    let quick = |code: &[u8]| {
        let a = zx::assess("test.tap", &tap(code), &none, zx::Budget::STATIC).unwrap();
        a.options.iter().map(|o| (o.option.id(), (o.confidence * 100.0).round() as u32, o.firm)).collect::<Vec<_>>()
    };
    assert_eq!(quick(ULAPLUS), vec![("ulaplus", 85, false)]);
    assert_eq!(quick(MOUSE), vec![("kempston_mouse", 0, false)]);
    assert_eq!(quick(TURBOSOUND), vec![("turbosound", 0, false)]);
    // A game project's tape: its manifest decides; notes only.
    let project = zx::Known { project: Some(Clue::project(None, false)), ..none };
    let o = options("hwtest.tzx", &tzx(&tap(&every_frame(SPECDRUM)), &[(3, 3, 1)]), &project);
    assert_eq!(o, vec![("specdrum", 0, false, vec!["hardware_uses", "project"])]);
}

// ------------------------------------------------------------ measurement

/// The TOSEC tag category of a file name (the answer key).
fn category(name: &str) -> &'static str {
    let tags: Vec<String> = name
        .split('(')
        .skip(1)
        .filter_map(|t| t.split(')').next())
        .map(|t| t.to_ascii_uppercase())
        .collect();
    if tags.iter().any(|t| t == "48K-128K") {
        "48K-128K"
    } else if tags.iter().any(|t| t == "128K") {
        "128K"
    } else if tags.iter().any(|t| t == "16K") {
        "16K"
    } else if tags.iter().any(|t| t.starts_with('+') || t.starts_with("PENTAGON")) {
        "+2/+3/Pentagon"
    } else {
        "untagged"
    }
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, out);
        } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("tap") || x.eq_ignore_ascii_case("tzx")) {
            out.push(p);
        }
    }
}

/// `FERRITE_TAPES=dir` (default /root/Downloads/Games/Games, read only),
/// `FERRITE_SAMPLE=n` tapes per category (default 300), `FERRITE_EXT=tap`
/// for one kind only; seeded. Each tape is judged with its name hidden
/// (the tag is the answer key): the hardware block, both trials (3000
/// frames each), the code scan. Prints the rates per tag, a fitted
/// calibration table (`zx::CALIBRATION`), and what the decision would do.
///
/// The answer key: "(128K)", "(48K-128K)" and +2/+3/Pentagon tags are
/// better on a 128K; "(16K)" tags are not; untagged tapes count as 48K
/// tapes (not better), except (the table used) those that played AY music
/// in the 128K trial: a dual release the tag misses. Each tape is
/// weighted by its tag's share of the collection. The table with every
/// untagged tape as a 48K one is printed too (a lower bound).
///
/// `cargo test -p zx --release --test machine_hint measure -- --ignored --nocapture`
#[test]
#[ignore]
fn measure_against_tosec_tags() {
    let dir = PathBuf::from(std::env::var("FERRITE_TAPES").unwrap_or_else(|_| "/root/Downloads/Games/Games".into()));
    let per: usize = std::env::var("FERRITE_SAMPLE").ok().and_then(|s| s.parse().ok()).unwrap_or(300);
    let mut files = Vec::new();
    walk(&dir, &mut files);
    if let Ok(ext) = std::env::var("FERRITE_EXT") {
        files.retain(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case(&ext)));
    }
    files.sort();
    let cats = ["128K", "48K-128K", "+2/+3/Pentagon", "16K", "untagged"];
    // FERRITE_UNTAGGED=n: untagged tapes sampled (default 4 x FERRITE_SAMPLE).
    let per_untagged: usize = std::env::var("FERRITE_UNTAGGED").ok().and_then(|s| s.parse().ok()).unwrap_or(per * 4);
    let positive = |cat: &str| !matches!(cat, "16K" | "untagged");
    let mut picked: Vec<(&str, PathBuf)> = Vec::new();
    let mut weight = std::collections::HashMap::new();
    for cat in cats {
        let mut these: Vec<&PathBuf> =
            files.iter().filter(|p| category(&p.file_name().unwrap().to_string_lossy()) == cat).collect();
        let total = these.len();
        // A seeded shuffle (xorshift), the same sample every run.
        let mut seed = 0x9E37_79B9_7F4A_7C15u64;
        for i in (1..these.len()).rev() {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            these.swap(i, (seed % (i as u64 + 1)) as usize);
        }
        let per = if cat == "untagged" { per_untagged } else { per };
        let n = these.len().min(per);
        weight.insert(cat, total as f64 / n.max(1) as f64);
        eprintln!("{cat}: {total} in the collection, {n} sampled");
        picked.extend(these.into_iter().take(per).map(|p| (cat, p.clone())));
    }
    eprintln!("{} tapes in {}, {} sampled", files.len(), dir.display(), picked.len());
    /// One tape's signals.
    #[derive(Clone)]
    struct Seen {
        cat: &'static str,
        name: String,
        hardware: bool,
        index: usize,
        firm: bool,
        trial: Option<TrialRun>,
        probe: Option<Probe48>,
        clues: zx::TapeClues,
        trial_ms: f64,
        probe_ms: f64,
    }
    let threads = 4;
    let chunks: Vec<Vec<(&'static str, PathBuf)>> =
        (0..threads).map(|t| picked.iter().skip(t).step_by(threads).cloned().collect()).collect();
    let seen: Vec<Seen> = std::thread::scope(|s| {
        let hs: Vec<_> = chunks
            .into_iter()
            .map(|chunk| {
                s.spawn(move || {
                    let mut out = Vec::new();
                    for (cat, p) in chunk {
                        let Ok(data) = std::fs::read(&p) else { continue };
                        let ext = p.extension().unwrap().to_string_lossy().to_ascii_lowercase();
                        let hidden = format!("tape.{ext}");
                        let Some(clues) = tape_clues(&hidden, &data, Model::Spectrum48k) else { continue };
                        let deadline = || Some(std::time::Instant::now() + std::time::Duration::from_secs(5));
                        let t0 = std::time::Instant::now();
                        let trial = std::panic::catch_unwind(|| trial_run(&hidden, &data, TRIAL_FRAMES, deadline()))
                            .ok()
                            .and_then(Result::ok);
                        let t1 = std::time::Instant::now();
                        let probe = std::panic::catch_unwind(|| probe_48k(&hidden, &data, TRIAL_FRAMES, deadline()))
                            .ok()
                            .and_then(Result::ok);
                        let t2 = std::time::Instant::now();
                        let index = zx::signals(trial.as_ref(), probe.as_ref(), clues.code);
                        out.push(Seen {
                            cat,
                            name: p.file_name().unwrap().to_string_lossy().into_owned(),
                            hardware: clues.hardware.is_some(),
                            index,
                            firm: index & !zx::SIGNAL_CODE_PAGING != 0,
                            trial,
                            probe,
                            clues,
                            trial_ms: (t1 - t0).as_secs_f64() * 1000.0,
                            probe_ms: (t2 - t1).as_secs_f64() * 1000.0,
                        });
                    }
                    out
                })
            })
            .collect();
        hs.into_iter().flat_map(|h| h.join().unwrap()).collect()
    });
    let pct = |a: usize, n: usize| format!("{:.1}%", 100.0 * a as f64 / n.max(1) as f64);
    // Rates per tag.
    let mut report = String::from(
        "| Tagged | tapes | TZX hardware | 128K trial | 48K probe | either trial | AY code | paging code | any | trial > 0.3 s | probe > 0.3 s | ms trial / probe |\n|---|---|---|---|---|---|---|---|---|---|---|---|\n",
    );
    for cat in cats {
        let rows: Vec<&Seen> = seen.iter().filter(|r| r.cat == cat).collect();
        let n = rows.len();
        if n == 0 {
            continue;
        }
        let count = |f: &dyn Fn(&Seen) -> bool| rows.iter().filter(|r| f(r)).count();
        report += &format!(
            "| {cat} | {n} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {:.0} / {:.0} |\n",
            pct(count(&|r| r.hardware), n),
            pct(count(&|r| r.index & 3 != 0), n),
            pct(count(&|r| r.index & 4 != 0), n),
            pct(count(&|r| r.index & 7 != 0), n),
            pct(count(&|r| r.index & 8 != 0), n),
            pct(count(&|r| r.index & 16 != 0), n),
            pct(count(&|r| r.index != 0), n),
            count(&|r| r.trial_ms > 300.0),
            count(&|r| r.probe_ms > 300.0),
            rows.iter().map(|r| r.trial_ms).sum::<f64>() / n as f64,
            rows.iter().map(|r| r.probe_ms).sum::<f64>() / n as f64,
        );
    }
    eprintln!("{report}");
    // The answer for a tape: its tag; with `played`, an untagged tape that
    // played AY music in the 128K trial counts as better.
    let better = |r: &Seen, played: bool| {
        positive(r.cat) || (played && r.index & zx::SIGNAL_TRIAL_AY != 0)
    };
    // The calibration: per signal combination, the weighted share of
    // positives, with one phantom untagged (48K) tape added to every cell
    // (small cells stay modest), then made monotone (a signal more never
    // lowers it). Fitted on `rows` (indices into `seen`).
    let fit = |rows: &[usize], played: bool| -> [f64; 32] {
        let mut pos = [0f64; 32];
        let mut all = [0f64; 32];
        for &i in rows {
            let r = &seen[i];
            if r.hardware {
                continue;
            }
            let w = weight[r.cat];
            all[r.index] += w;
            if better(r, played) {
                pos[r.index] += w;
            }
        }
        let phantom = weight["untagged"];
        let raw: Vec<f64> = (0..32).map(|i| pos[i] / (all[i] + phantom)).collect();
        let mut t = [0f64; 32];
        for i in 0..32 {
            t[i] = (0..32).filter(|j| j & i == *j).map(|j| raw[j]).fold(0.0, f64::max);
        }
        t
    };
    let everything: Vec<usize> = (0..seen.len()).collect();
    let lower = fit(&everything, false);
    let table = fit(&everything, true);
    let played = seen.iter().filter(|r| r.cat == "untagged" && better(r, true)).count();
    eprintln!("untagged tapes that played AY music in the 128K trial (counted as better): {played}");
    if let Ok(path) = std::env::var("FERRITE_SIGNALS") {
        let mut tsv = String::from("cat\tname\thardware\tindex\tay_frames\tbanks\twild\tspecial\ttimex\tprobe_banks\tprobe_any\tprobe_ay\tplus3\n");
        for r in &seen {
            let t = r.trial.unwrap_or_default();
            let p = r.probe.unwrap_or_default();
            tsv += &format!(
                "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
                r.cat, r.name, r.hardware, r.index, t.ay_frames, t.banks, t.wild, t.special_paging, t.timex_frames,
                p.paging_banks, p.paging_any, p.ay_access, r.clues.code.plus3
            );
        }
        std::fs::write(path, tsv).unwrap();
    }
    let mut cells = String::from("| AY played | paged | probe | AY code | paging code | 128K | 48K-128K | +2/+3/Pent | 16K | untagged (played AY) | P, untagged = 48K | P (used) |\n|---|---|---|---|---|---|---|---|---|---|---|---|\n");
    for i in 0..32 {
        let n = |cat: &str| seen.iter().filter(|r| !r.hardware && r.index == i && r.cat == cat).count();
        let b = |bit: usize| if i & bit != 0 { "yes" } else { "" };
        let played = seen.iter().filter(|r| !r.hardware && r.index == i && r.cat == "untagged" && better(r, true)).count();
        cells += &format!(
            "| {} | {} | {} | {} | {} | {} | {} | {} | {} | {} ({played}) | {:.3} | {:.3} |\n",
            b(1), b(2), b(4), b(8), b(16), n("128K"), n("48K-128K"), n("+2/+3/Pentagon"), n("16K"), n("untagged"), lower[i], table[i]
        );
    }
    eprintln!("{cells}");
    eprintln!(
        "pub const CALIBRATION: [f32; 32] = [{}];",
        table.iter().map(|p| format!("{:.2}", (p * 100.0).floor() / 100.0)).collect::<Vec<_>>().join(", ")
    );
    // What the decision does at the default thresholds (switch at 90 %,
    // ask from 60 %), in sample (the fitted table) and held out (fitted
    // on the other half, two folds); and with the table in the code.
    let outcome = |r: &Seen, p: f64| {
        if r.hardware {
            "metadata"
        } else if r.firm && p >= 0.90 {
            "switch"
        } else if p >= 0.60 {
            "ask"
        } else {
            "stay"
        }
    };
    let half = |k: usize| -> Vec<usize> { (0..seen.len()).filter(|i| i % 2 == k).collect() };
    let folds = [fit(&half(1), true), fit(&half(0), true)];
    let mut out = String::from("| Tagged | tapes | switch (fitted) | ask (fitted) | switch (held out) | ask (held out) | switch (CALIBRATION) | ask (CALIBRATION) |\n|---|---|---|---|---|---|---|---|\n");
    for cat in cats {
        let rows: Vec<(usize, &Seen)> = seen.iter().enumerate().filter(|r| r.1.cat == cat).collect();
        let n = rows.len();
        if n == 0 {
            continue;
        }
        let count = |what: &str, table: &dyn Fn(usize, usize) -> f64| {
            rows.iter().filter(|(i, r)| outcome(r, table(*i, r.index)) == what).count()
        };
        let fitted = |_: usize, x: usize| table[x];
        let held = |i: usize, x: usize| folds[i % 2][x];
        // As the studio compares: a percentage in f32 (0.9f32 is just
        // under 0.9 as an f64).
        let code = |_: usize, x: usize| (CALIBRATION[x] * 100.0) as f64 / 100.0;
        out += &format!(
            "| {cat} | {n} | {} | {} | {} | {} | {} | {} |\n",
            pct(count("switch", &fitted), n),
            pct(count("ask", &fitted), n),
            pct(count("switch", &held), n),
            pct(count("ask", &held), n),
            pct(count("switch", &code), n),
            pct(count("ask", &code), n),
        );
    }
    eprintln!("{out}");
    eprintln!("Switches (CALIBRATION) of 16K and untagged tapes, to check by hand:");
    for r in &seen {
        if !positive(r.cat) && outcome(r, (CALIBRATION[r.index] * 100.0) as f64 / 100.0) == "switch" {
            let v = r.clues.decide(None, r.trial.as_ref(), r.probe.as_ref());
            eprintln!("  [{}] {}: {}", r.cat, r.name, v.summary());
        }
    }
}

/// Diagnostic (ignored): load `FERRITE_TAPE` on `FERRITE_MODEL` (48k or
/// 128k, default 48k), run `FERRITE_FRAMES` frames (3000) with the trial's
/// key presses and list the port accesses matching `FERRITE_PORT`
/// (`out:value:mask` or `in:value:mask`, hex; default `out:0000:8002`, the
/// 128K's paging decode) by instruction address, port and value.
#[test]
#[ignore]
fn port_log() {
    use std::collections::BTreeMap;
    use zx::{Key, Machine, Options, StopReason, Tape128Mode, WatchKind, Watchpoint};
    let Ok(path) = std::env::var("FERRITE_TAPE") else { return };
    let model = match std::env::var("FERRITE_MODEL").as_deref() {
        Ok("128k") => Model::Spectrum128k,
        Ok("16k") => Model::Spectrum16k,
        _ => Model::Spectrum48k,
    };
    let frames: u32 = std::env::var("FERRITE_FRAMES").ok().and_then(|s| s.parse().ok()).unwrap_or(3000);
    let spec = std::env::var("FERRITE_PORT").unwrap_or_else(|_| "out:0000:8002".into());
    let parts: Vec<&str> = spec.split(':').collect();
    let kind = if parts[0] == "in" { WatchKind::In } else { WatchKind::Out };
    let value = u16::from_str_radix(parts[1], 16).unwrap();
    let mask = u16::from_str_radix(parts[2], 16).unwrap();
    let data = std::fs::read(&path).unwrap();
    let name = Path::new(&path).file_name().unwrap().to_string_lossy().into_owned();
    let mut m = Machine::new(model);
    m.set_frame_skip(true);
    m.set_options(Options { tape_128_mode: Tape128Mode::Basic128, tape_sound: false, ..Default::default() });
    for _ in 0..100 {
        m.run_frame();
    }
    m.load_file(&name, &data).unwrap();
    m.set_watchpoints(&[Watchpoint::port(kind, value, mask)]);
    let keys = [Key::Enter, Key::Space, Key::N0, Key::N1];
    let mut hits: BTreeMap<(u16, u16, u8), (u32, u32, u32)> = BTreeMap::new();
    let mut frames_with = 0;
    let mut audio = Vec::new();
    for f in 0..frames {
        if f >= 500 && f % 250 == 0 {
            m.key(keys[(f / 250) as usize % keys.len()], true);
        }
        if f >= 500 && f % 250 == 5 {
            for k in keys {
                m.key(k, false);
            }
        }
        let mut any = false;
        while m.run_frame().breakpoint {
            if let Some(StopReason::Watch { address, value, pc, .. }) = m.stop_reason() {
                let e = hits.entry((pc, address, value)).or_insert((0, f, f));
                e.0 += 1;
                e.2 = f;
                any = true;
            }
        }
        frames_with += any as u32;
        m.take_audio(&mut audio);
        audio.clear();
    }
    println!("{name} on {model:?}, {frames} frames, {frames_with} with hits, {} distinct", hits.len());
    let mut list: Vec<_> = hits.into_iter().collect();
    list.sort_by_key(|(_, (n, ..))| std::cmp::Reverse(*n));
    for ((pc, port, v), (n, first, last)) in list.iter().take(40) {
        println!("  pc {pc:04X} port {port:04X} value {v:02X}: {n} (frames {first}-{last})");
    }
}

/// Diagnostic (ignored): assess each file listed in `FERRITE_LIST` (one
/// path a line) as a frontend would (full trials, a 48K current, its real
/// name unless `FERRITE_HIDE` is set), 4 threads, one line each.
#[test]
#[ignore]
fn assess_list() {
    let Ok(list) = std::env::var("FERRITE_LIST") else { return };
    let hide = std::env::var("FERRITE_HIDE").is_ok();
    let files: Vec<PathBuf> = std::fs::read_to_string(list).unwrap().lines().filter(|l| !l.is_empty()).map(PathBuf::from).collect();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let out = std::sync::Mutex::new(vec![String::new(); files.len()]);
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(path) = files.get(i) else { break };
                let base = path.file_name().unwrap().to_string_lossy().into_owned();
                let ext = path.extension().map_or("tap".into(), |e| e.to_string_lossy().to_lowercase());
                let name = if hide { format!("tape.{ext}") } else { base.clone() };
                let data = std::fs::read(path).unwrap();
                let known = zx::Known { current: Some(Model::Spectrum48k), ..zx::Known::default() };
                let line = match zx::assess(&name, &data, &known, zx::Budget { parallel: false, ..zx::Budget::FULL }) {
                    Ok(a) => {
                        let ev: Vec<String> = a.evidence.iter().map(|e| format!("{:?}{}", e.kind, if e.weight == 0.0 { "(note)" } else { "" })).collect();
                        let opts: Vec<String> = a
                            .options
                            .iter()
                            .map(|o| format!("{}:{}{}", o.option.id(), (o.confidence * 100.0).floor(), if o.firm { "!" } else { "" }))
                            .collect();
                        format!("{:<12} AY {:<8} {:<60} [{}] {base}", a.headline(), format!("{:?}", a.ay), ev.join(" "), opts.join(" "))
                    }
                    Err(e) => format!("error: {e} {base}"),
                };
                out.lock().unwrap()[i] = line;
            });
        }
    });
    for l in out.into_inner().unwrap() {
        println!("{l}");
    }
}

/// Diagnostic (ignored): every TZX hardware entry (0x33) in the collection
/// (`FERRITE_TAPES`) that is not a computer, counted by type, id and info,
/// with up to 4 file names each.
/// The hardware options' measurement (MACHINE_CHOICE.md, "Hardware
/// options"). Phase 1: every tape in `FERRITE_TAPES` (default the read-only
/// collection), its TZX hardware entries, option tags and code scan (the
/// static false-positive rate over everything). Phase 2: both trials of
/// every tape with an entry or a tag (the positives) and of the seeded
/// samples per tag category (`FERRITE_SAMPLE`, default 300, untagged
/// 4x; the negatives). Writes one TSV line per tape to `FERRITE_OUT`
/// (category, name, entries, tags, code, then each device's
/// count/frames/values in the 128K trial and the 48K probe); the rates
/// are worked out from it (scratch analysis script).
///
/// `FERRITE_OUT=/path/options.tsv cargo test -p zx --release --test machine_hint measure_options -- --ignored --nocapture`
#[test]
#[ignore]
fn measure_options() {
    let Ok(out_path) = std::env::var("FERRITE_OUT") else { return };
    let dir = PathBuf::from(std::env::var("FERRITE_TAPES").unwrap_or_else(|_| "/root/Downloads/Games/Games".into()));
    let per: usize = std::env::var("FERRITE_SAMPLE").ok().and_then(|s| s.parse().ok()).unwrap_or(300);
    let mut files = Vec::new();
    walk(&dir, &mut files);
    files.sort();
    let threads = 4;
    let next = std::sync::atomic::AtomicUsize::new(0);
    // Phase 1: the static clues of everything, with the real names.
    let statics: Vec<Option<zx::TapeClues>> = {
        let out = std::sync::Mutex::new(vec![None; files.len()]);
        std::thread::scope(|s| {
            for _ in 0..threads {
                s.spawn(|| loop {
                    let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some(p) = files.get(i) else { break };
                    let Ok(data) = std::fs::read(p) else { continue };
                    let name = p.file_name().unwrap().to_string_lossy().into_owned();
                    let c = std::panic::catch_unwind(|| tape_clues(&name, &data, Model::Spectrum48k)).ok().flatten();
                    out.lock().unwrap()[i] = c;
                });
            }
        });
        out.into_inner().unwrap()
    };
    let readable = statics.iter().filter(|c| c.is_some()).count();
    let code = |f: fn(&zx::CodeScan) -> bool| statics.iter().flatten().filter(|c| f(&c.code)).count();
    eprintln!(
        "{} tapes, {readable} readable; code scan fires: TurboSound {}, ULAplus {}, mouse {}",
        files.len(),
        code(|c| c.turbosound),
        code(|c| c.ulaplus),
        code(|c| c.mouse)
    );
    // Phase 2: the positives, then the samples.
    let mut picked: Vec<(&str, usize)> = Vec::new();
    for (i, c) in statics.iter().enumerate() {
        if let Some(c) = c
            && (!c.hardware_options.is_empty() || !c.name_options.is_empty() || c.code.turbosound || c.code.ulaplus || c.code.mouse)
        {
            picked.push(("positive", i));
        }
    }
    for cat in ["16K", "untagged", "128K", "48K-128K"] {
        let mut these: Vec<usize> = (0..files.len())
            .filter(|&i| statics[i].is_some() && category(&files[i].file_name().unwrap().to_string_lossy()) == cat)
            .collect();
        let mut seed = 0x9E37_79B9_7F4A_7C15u64;
        for i in (1..these.len()).rev() {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            these.swap(i, (seed % (i as u64 + 1)) as usize);
        }
        let n = if cat == "untagged" { per * 4 } else { per };
        picked.extend(these.into_iter().take(n).map(|i| (cat, i)));
    }
    eprintln!("{} trials", picked.len());
    let next = std::sync::atomic::AtomicUsize::new(0);
    let lines = std::sync::Mutex::new(vec![String::new(); picked.len()]);
    let dev = |d: &zx::DeviceUse| format!("{}/{}/{}", d.count, d.frames, d.values);
    let ports = |p: &zx::PortSignals| {
        let mut p = *p;
        // The mode in the probe column's values (ULAplus's "values" are the
        // entries; the mode as +1000).
        p.ulaplus_probe.values = p.ulaplus_mode as u16 * 1000;
        let p = &p;
        [&p.ay, &p.turbosound, &p.specdrum, &p.covox, &p.ulaplus, &p.ulaplus_probe, &p.mouse, &p.fuller, &p.turbosound_voice]
            .map(dev)
            .join("\t")
            + &format!("\t{}", p.mouse_xy as u8)
    };
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| loop {
                let k = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(&(cat, i)) = picked.get(k) else { break };
                let p = &files[i];
                let c = statics[i].as_ref().unwrap();
                let Ok(data) = std::fs::read(p) else { continue };
                let ext = p.extension().unwrap().to_string_lossy().to_ascii_lowercase();
                let hidden = format!("tape.{ext}");
                let deadline = || Some(std::time::Instant::now() + std::time::Duration::from_secs(5));
                let trial = std::panic::catch_unwind(|| trial_run(&hidden, &data, TRIAL_FRAMES, deadline())).ok().and_then(Result::ok);
                let probe = std::panic::catch_unwind(|| probe_48k(&hidden, &data, TRIAL_FRAMES, deadline())).ok().and_then(Result::ok);
                let hw: Vec<String> = c.hardware_options.iter().map(|h| format!("{}:{}", h.0.id(), h.1)).collect();
                let tags: Vec<&str> = c.name_options.iter().map(|t| t.0.id()).collect();
                let empty = zx::PortSignals::default();
                let line = format!(
                    "{cat}\t{}\t{}\t{}\t{}{}{}\t{}\t{}\t{}\t{}",
                    p.file_name().unwrap().to_string_lossy(),
                    hw.join(","),
                    tags.join(","),
                    c.code.turbosound as u8,
                    c.code.ulaplus as u8,
                    c.code.mouse as u8,
                    trial.map_or(2, |t| t.wild as u8),
                    category(&p.file_name().unwrap().to_string_lossy()),
                    ports(trial.as_ref().map_or(&empty, |t| &t.ports)),
                    ports(probe.as_ref().map_or(&empty, |t| &t.ports)),
                );
                lines.lock().unwrap()[k] = line;
            });
        }
    });
    let mut text = String::from(
        "set\tname\thardware\ttags\tcode\twild\ttag\tt_ay\tt_ts\tt_drum\tt_covox\tt_ula\tt_ulaprobe\tt_mouse\tt_fuller\tt_tsv\tt_xy\t\
         p_ay\tp_ts\tp_drum\tp_covox\tp_ula\tp_ulaprobe\tp_mouse\tp_fuller\tp_tsv\tp_xy\n",
    );
    for l in lines.into_inner().unwrap().into_iter().filter(|l| !l.is_empty()) {
        text += &l;
        text.push('\n');
    }
    std::fs::write(&out_path, text).unwrap();
}

#[test]
#[ignore]
fn tzx_hardware_survey() {
    use std::collections::BTreeMap;
    let dir = PathBuf::from(std::env::var("FERRITE_TAPES").unwrap_or_else(|_| "/root/Downloads/Games/Games".into()));
    let mut files = Vec::new();
    walk(&dir, &mut files);
    files.retain(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("tzx")));
    let next = std::sync::atomic::AtomicUsize::new(0);
    let found = std::sync::Mutex::new(BTreeMap::<(u8, u8, u8), Vec<String>>::new());
    let with_block = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(path) = files.get(i) else { break };
                let Ok(data) = std::fs::read(path) else { continue };
                let Ok(tape) = zx_tape::Tape::from_bytes(&data, "x.tzx") else { continue };
                if !tape.hardware().is_empty() {
                    with_block.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                }
                for h in tape.hardware().iter().filter(|h| h.hw_type != 0) {
                    let mut f = found.lock().unwrap();
                    let v = f.entry((h.hw_type, h.hw_id, h.info)).or_default();
                    v.push(path.file_name().unwrap().to_string_lossy().into_owned());
                }
            });
        }
    });
    println!("{} TZX files, {} with a hardware block", files.len(), with_block.into_inner());
    for ((t, id, info), names) in found.into_inner().unwrap() {
        println!("type {t} id {id} info {info}: {} files, e.g. {}", names.len(), names.iter().take(4).cloned().collect::<Vec<_>>().join(" | "));
    }
}
