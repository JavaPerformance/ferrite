//! The peripherals driven by the real ROMs (48K ROM from roms/, the
//! Interface 1 ROM from outside the repository). Ignored by default:
//!
//! ```sh
//! cargo test -p zx-peripherals --release -- --ignored --nocapture
//! ```

mod common;

use common::*;
use zx_peripherals::microdrive::{BYTE_T, RECORD_OFFSET, SECTOR_CELLS};
use zx_peripherals::{Cartridge, Interface1, PrinterModel, ZxPrinter};

fn show(s: &Spectrum, what: &str) {
    eprintln!("--- screen after {what}:");
    for (i, line) in s.screen_text().iter().enumerate() {
        if !line.is_empty() {
            eprintln!("{i:2}| {line}");
        }
    }
}

/// The report line at the bottom ("0 OK, 0:1").
fn report(s: &Spectrum) -> String {
    let lines = s.screen_text();
    lines.iter().rev().find(|l| !l.is_empty()).cloned().unwrap_or_default()
}

/// Decode printed rows (8 per text line) back to text with the ROM font.
fn printed_text(rom: &[u8], bitmap: &[u8], first_row: usize) -> String {
    (0..32)
        .map(|col| {
            let cell: [u8; 8] = std::array::from_fn(|k| bitmap.get((first_row + k) * 32 + col).copied().unwrap_or(0));
            (0x20u8..0x80).find(|&c| font_glyph(rom, c) == cell).map_or('?', |c| c as char)
        })
        .collect::<String>()
        .trim_end()
        .to_string()
}

#[test]
#[ignore]
fn zx_printer_copy_lprint_llist() {
    for model in [PrinterModel::ZxPrinter, PrinterModel::Alphacom32] {
        let mut s = Spectrum::new(None, Some(ZxPrinter::new(model)));
        s.boot();
        // Something to COPY in the upper 22 lines.
        let mut x = 0x1234_5678u32;
        for y in 0..176 {
            for c in 0..32 {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                let addr = 0x4000 + ((y & 0xC0) << 5) + ((y & 7) << 8) + ((y & 0x38) << 2) + c;
                s.bus.mem[addr] = x as u8;
            }
        }
        let want: Vec<u8> = (0..176).flat_map(|y| s.screen_row(y)).collect();
        let frames = s.command("z{N}", 3000).expect("COPY did not finish");
        eprintln!("{model:?}: COPY took {frames} frames ({:.1} s)", frames as f64 / 50.0);
        assert!(report(&s).starts_with("0 OK"), "{}", report(&s));
        let p = s.bus.printer.as_ref().unwrap();
        let got = p.bitmap();
        assert_eq!(p.rows(), 176, "{model:?}");
        let bad = (0..176).filter(|&r| got[r * 32..r * 32 + 32] != want[r * 32..r * 32 + 32]).count();
        assert_eq!(bad, 0, "{model:?}: {bad} rows differ from the screen");

        let frames = s.command("{E}c\"HELLO\"{N}", 1000).expect("LPRINT did not finish");
        eprintln!("{model:?}: LPRINT took {frames} frames");
        let p = s.bus.printer.as_ref().unwrap();
        assert_eq!(p.rows(), 176 + 8);
        let rom = rom48();
        let text = printed_text(&rom, &p.bitmap(), 176);
        assert_eq!(text, "HELLO");

        // A program line, LLIST.
        s.command("10e Printed by LLIST{N}", 200).unwrap();
        s.command("{E}v{N}", 1000).expect("LLIST did not finish");
        let p = s.bus.printer.as_ref().unwrap();
        assert_eq!(p.rows(), 176 + 16);
        let text = printed_text(&rom, &p.bitmap(), 184);
        assert_eq!(text, "  10 REM  Printed by LLIST");
        let out = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("printer-{model:?}.png"));
        std::fs::write(&out, p.to_png()).unwrap();
        eprintln!("{model:?}: {} rows, saved {}", p.rows(), out.display());
    }
}

fn if1_roms() -> Vec<(String, Vec<u8>)> {
    if let Ok(path) = std::env::var("IF1_ROM") {
        return std::fs::read(&path).map(|r| vec![(path, r)]).unwrap_or_default();
    }
    ["if1-2.rom", "if1-1.rom"]
        .iter()
        .filter_map(|n| {
            let p = format!("/root/thingy/third_party/if1/{n}");
            std::fs::read(&p).ok().map(|r| (p, r))
        })
        .collect()
}

fn machine_with(rom: &[u8], cart: Cartridge) -> Spectrum {
    let mut if1 = Interface1::new(rom).unwrap();
    if1.insert(1, cart);
    let mut s = Spectrum::new(Some(if1), None);
    s.boot();
    s
}

fn step(s: &mut Spectrum, what: &str, keys: &str, max_frames: u64) -> String {
    let frames = s.command(keys, max_frames);
    let r = report(s);
    eprintln!(
        "{what}: {} -> {r:?}",
        frames.map_or("did not finish".to_string(), |f| format!("{f} frames ({:.1} s)", f as f64 / 50.0))
    );
    assert!(frames.is_some(), "{what} did not finish");
    r
}

/// The BASIC program in memory (from PROG to VARS).
fn program(s: &Spectrum) -> Vec<u8> {
    let prog = s.peek16(23635);
    let vars = s.peek16(23627);
    (prog..vars).map(|a| s.peek(a)).collect()
}

#[test]
#[ignore]
fn interface1_format_save_cat_load_erase() {
    let roms = if1_roms();
    if roms.is_empty() {
        eprintln!("no Interface 1 ROM: skipped");
        return;
    }
    for (path, rom) in roms {
        eprintln!("===== {path} ({:?})", Interface1::new(&rom).unwrap().edition());
        let mut s = machine_with(&rom, Cartridge::blank());

        let r = step(&mut s, "FORMAT \"m\";1;\"test\"", "{E}{S0}\"m\";1;\"test\"{N}", 6000);
        show(&s, "FORMAT");
        assert!(r.starts_with("0 OK"), "FORMAT: {r}");
        let if1 = s.bus.if1.as_mut().unwrap();
        let now = s.bus.t;
        if1.update(now);
        assert_eq!(if1.overruns(), 0);
        let cart = if1.cartridge(1).unwrap();
        let sectors = cart.sectors();
        let good = sectors.iter().filter(|s| s.header_valid()).count();
        let named = sectors.iter().filter(|s| s.cartridge_name() == "test      ").count();
        eprintln!("FORMAT: {} sectors on tape, {good} valid headers named \"test\"={named}", sectors.len());
        // Calibration: where the ROM put things.
        let map = cart.block_map();
        let headers: Vec<usize> = map.iter().filter(|b| b.header).map(|b| b.start).collect();
        let mut gaps: Vec<usize> = headers.windows(2).map(|w| w[1] - w[0]).collect();
        gaps.sort();
        let offsets: Vec<usize> =
            map.windows(2).filter(|w| w[0].header && !w[1].header).map(|w| w[1].start - w[0].start).collect();
        let mut sorted_off = offsets.clone();
        sorted_off.sort();
        if !gaps.is_empty() && !sorted_off.is_empty() {
            eprintln!(
                "FORMAT period: min {} median {} max {} cells (layout SECTOR_CELLS = {SECTOR_CELLS}); header->record median {} cells (RECORD_OFFSET = {RECORD_OFFSET}); {} T per byte",
                gaps[0],
                gaps[gaps.len() / 2],
                gaps[gaps.len() - 1],
                sorted_off[sorted_off.len() / 2],
                BYTE_T
            );
        }
        assert!(good >= 245 && named == good && good == sectors.len(), "FORMAT left {good} good sectors");
        assert_eq!(sorted_off[sorted_off.len() / 2], RECORD_OFFSET);

        s.command("10e hello{N}", 200).unwrap();
        let prog = program(&s);
        let r = step(&mut s, "SAVE *\"m\";1;\"x\"", "s*\"m\";1;\"x\"{N}", 3000);
        assert!(r.starts_with("0 OK"), "SAVE: {r}");
        let r = step(&mut s, "CAT 1", "{E}{S9}1{N}", 3000);
        show(&s, "CAT 1");
        let text = s.screen_text();
        assert!(text.iter().any(|l| l.trim() == "test"), "CAT shows the cartridge name");
        assert!(text.iter().any(|l| l.trim() == "x"), "CAT shows the file");
        assert!(r.starts_with("0 OK"), "CAT: {r}");

        s.command("a{N}", 200).unwrap();
        assert_ne!(program(&s), prog, "NEW cleared the program");
        let r = step(&mut s, "LOAD *\"m\";1;\"x\"", "j*\"m\";1;\"x\"{N}", 3000);
        assert!(r.starts_with("0 OK"), "LOAD: {r}");
        assert_eq!(program(&s), prog, "LOAD brought the program back");

        // The cartridge as an .mdr image, loaded into a new machine.
        let if1 = s.bus.if1.as_mut().unwrap();
        if1.update(s.bus.t);
        let mdr = if1.cartridge(1).unwrap().to_mdr();
        assert_eq!(mdr.len(), 254 * 543 + 1);
        let mut s2 = machine_with(&rom, Cartridge::from_mdr(&mdr).unwrap());
        let r = step(&mut s2, "LOAD from the .mdr", "j*\"m\";1;\"x\"{N}", 3000);
        assert!(r.starts_with("0 OK"), "LOAD from .mdr: {r}");
        assert_eq!(program(&s2), prog);

        // A 14-sector file: SAVE SCREEN$, clear the screen, LOAD it back.
        let mut x = 0x2468_ACE1u32;
        for a in 0x4000..0x5000 {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            s.bus.mem[a] = x as u8;
        }
        let rows: Vec<[u8; 32]> = (0..128).map(|y| s.screen_row(y)).collect();
        let r = step(&mut s, "SAVE *\"m\";1;\"scr\" SCREEN$", "s*\"m\";1;\"scr\"{E}{Sk}{N}", 6000);
        assert!(r.starts_with("0 OK"), "SAVE SCREEN$: {r}");
        s.command("v{N}", 200).unwrap();
        assert_ne!(s.screen_row(0), rows[0], "CLS");
        let r = step(&mut s, "LOAD *\"m\";1;\"scr\" SCREEN$", "j*\"m\";1;\"scr\"{E}{Sk}{N}", 6000);
        assert!(r.starts_with("0 OK"), "LOAD SCREEN$: {r}");
        let same = (0..128).filter(|&y| s.screen_row(y) == rows[y]).count();
        assert_eq!(same, 128, "screen rows loaded back");
        let if1 = s.bus.if1.as_mut().unwrap();
        if1.update(s.bus.t);
        let files: Vec<String> = if1.cartridge(1).unwrap().sectors().iter().filter_map(|s| s.file_name()).collect();
        eprintln!("sectors used by files: {} ({:?}...)", files.len(), &files[..files.len().min(3)]);
        assert_eq!(files.iter().filter(|f| f.trim() == "scr").count(), 14);

        // Write protection and an empty drive.
        s.bus.if1.as_mut().unwrap().cartridge_mut(1).unwrap().set_write_protected(true);
        let r = step(&mut s, "SAVE to a protected cartridge", "s*\"m\";1;\"y\"{N}", 3000);
        assert!(r.contains("protected"), "{r}");
        s.bus.if1.as_mut().unwrap().cartridge_mut(1).unwrap().set_write_protected(false);
        let r = step(&mut s, "CAT 2 (no cartridge)", "{E}{S9}2{N}", 3000);
        assert!(r.contains("not present"), "{r}");

        let r = step(&mut s, "ERASE \"m\";1;\"x\"", "{E}{S7}\"m\";1;\"x\"{N}", 3000);
        assert!(r.starts_with("0 OK"), "ERASE: {r}");
        step(&mut s, "CAT 1", "{E}{S9}1{N}", 3000);
        show(&s, "ERASE + CAT 1");
        assert!(!s.screen_text().iter().any(|l| l.trim() == "x"), "the file is gone");
        let r = step(&mut s, "LOAD erased file", "j*\"m\";1;\"x\"{N}", 3000);
        eprintln!("LOAD after ERASE reports {r:?}");
        assert!(!r.starts_with("0 OK"));
    }
}

#[test]
#[ignore]
fn interface1_rs232() {
    let roms = if1_roms();
    let Some((path, rom)) = roms.first() else {
        eprintln!("no Interface 1 ROM: skipped");
        return;
    };
    eprintln!("===== {path}");
    let mut s = machine_with(rom, Cartridge::blank());
    let r = step(&mut s, "OPEN #4;\"t\"", "{E}{S4}4;\"t\"{N}", 500);
    assert!(r.starts_with("0 OK"), "{r}");
    let r = step(&mut s, "PRINT #4;\"HELLO\"", "p#4;\"HELLO\"{N}", 500);
    assert!(r.starts_with("0 OK"), "{r}");
    let if1 = s.bus.if1.as_mut().unwrap();
    if1.update(s.bus.t);
    let out = if1.rs232_mut().take_output();
    eprintln!("RS232 out: {:?} (framing errors {})", String::from_utf8_lossy(&out), if1.rs232().framing_errors());
    assert!(out.starts_with(b"HELLO"), "{out:?}");

    // Receive a line.
    s.bus.if1.as_mut().unwrap().rs232_mut().send(b"WORLD\r");
    let r = step(&mut s, "INPUT #4;a$", "i#4;a${N}", 500);
    assert!(r.starts_with("0 OK"), "{r}");
    let r = step(&mut s, "PRINT a$", "pa${N}", 200);
    show(&s, "PRINT a$");
    assert!(r.starts_with("0 OK"), "{r}");
    assert!(s.screen_text().iter().any(|l| l == "WORLD"), "a$ is WORLD");

    // Binary channel at another speed.
    let r = step(&mut s, "FORMAT \"b\";19200", "{E}{S0}\"b\";19200{N}", 200);
    assert!(r.starts_with("0 OK"), "{r}");
    let rs = s.bus.if1.as_mut().unwrap().rs232_mut();
    let mut cfg = rs.config();
    cfg.baud = 19200;
    rs.set_config(cfg);
    rs.take_output();
    let r = step(&mut s, "OPEN #5;\"b\": PRINT #5;\"Fast\"", "{E}{S4}5;\"b\":p#5;\"Fast\"{N}", 500);
    assert!(r.starts_with("0 OK"), "{r}");
    let if1 = s.bus.if1.as_mut().unwrap();
    if1.update(s.bus.t);
    let out = if1.rs232_mut().take_output();
    eprintln!("RS232 out at 19200 (\"b\"): {out:?}");
    assert!(out.starts_with(b"Fast"), "{out:?}");
    // And receiving at 19200.
    s.bus.if1.as_mut().unwrap().rs232_mut().send(b"Speedy\r");
    let r = step(&mut s, "INPUT #4;c$: PRINT c$", "i#4;c$:pc${N}", 500);
    show(&s, "INPUT at 19200");
    assert!(r.starts_with("0 OK"), "{r}");
    assert!(s.screen_text().iter().any(|l| l == "Speedy"), "c$ is Speedy");
}

/// Debugging aid: the Interface 1 port traffic of a FORMAT and the tape it
/// leaves. FRAMES (default 100) frames after typing the command; TAIL (60)
/// last accesses; CHANGES=1 lists only accesses that differ from the one
/// before.
#[test]
#[ignore]
fn trace_format_io() {
    let Some((_, rom)) = if1_roms().into_iter().next() else { return };
    let mut s = machine_with(&rom, Cartridge::blank());
    s.bus.io_log = Some(Vec::new());
    s.type_keys(&keys("{E}{S0}\"m\";1;\"test\"{N}"));
    s.run_frames(std::env::var("FRAMES").ok().and_then(|v| v.parse().ok()).unwrap_or(100));
    let log = s.bus.io_log.take().unwrap();
    eprintln!("{} accesses; pc={:04x} paged={}", log.len(), s.cpu.pc, s.bus.if1.as_ref().unwrap().paged());
    let if1 = s.bus.if1.as_mut().unwrap();
    if1.update(s.bus.t);
    let st = if1.drive_status(1).unwrap();
    let cart = if1.cartridge(1).unwrap();
    let map = cart.block_map();
    eprintln!("drive 1: {st:?}, {} cells, {} blocks", cart.len(), map.len());
    for b in map.iter().take(12) {
        eprintln!("  {b:?}");
    }
    let mut lens: Vec<usize> = map.iter().map(|b| b.len).collect();
    lens.sort();
    lens.dedup();
    eprintln!("  distinct block lengths: {:?}", &lens[..lens.len().min(20)]);
    let skip = log.len().saturating_sub(std::env::var("TAIL").ok().and_then(|v| v.parse().ok()).unwrap_or(60));
    if std::env::var("CHANGES").is_ok() {
        // Only accesses that differ from the previous one (port, value, dir).
        let mut prev = (0u16, 0u8, false);
        let mut lines = Vec::new();
        for &(t, port, v, w, wr) in &log {
            if (port & 0xFF, v, wr) != (prev.0 & 0xFF, prev.1, prev.2) {
                lines.push(format!("{t:>12} {} {port:04x} {v:02x} wait {w}", if wr { "OUT" } else { "IN " }));
            }
            prev = (port, v, wr);
        }
        for l in &lines[lines.len().saturating_sub(80)..] {
            eprintln!("{l}");
        }
    }
    let mut last = 0;
    for (t, port, v, w, wr) in &log[skip..] {
        eprintln!("{t:>12} +{:<8} {} {port:04x} {v:02x} wait {w}", t - last, if *wr { "OUT" } else { "IN " });
        last = *t;
    }
}
