//! Boots TR-DOS from the 128K ROMs on a small Pentagon-like harness and runs
//! CAT on a disk built here. Needs a TR-DOS ROM image, which is not part of
//! this repository: set `ZX_BETA_TRDOS_ROM` or put it at
//! `/root/thingy/third_party/trdos/trdos503.rom`.
//!
//! `cargo test -p zx-beta --test rom -- --ignored --nocapture`

mod common;

use common::machine::{CAPS, ENTER, Machine, SYMBOL};
use zx_beta::Disk;

fn rom_path(name: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../roms")
        .join(name)
}

fn trdos_rom() -> Vec<u8> {
    let p = std::env::var("ZX_BETA_TRDOS_ROM")
        .unwrap_or_else(|_| "/root/thingy/third_party/trdos/trdos503.rom".into());
    std::fs::read(&p)
        .unwrap_or_else(|e| panic!("TR-DOS ROM {p}: {e} (not included; see the README)"))
}

fn font() -> Vec<u8> {
    std::fs::read(rom_path("48.rom")).expect("48.rom")[0x3D00..0x4000].to_vec()
}

fn show(m: &Machine, font: &[u8], what: &str) -> String {
    let lines = m.screen_text(font);
    println!(
        "---- {what} (pc {:04X}, TR-DOS {})",
        m.cpu.pc,
        m.bus.beta.active()
    );
    for l in &lines {
        println!("|{l}|");
    }
    lines.join("\n")
}

fn test_disk() -> Disk {
    let mut d = Disk::new_trdos(80, 2, "FERRITE");
    let code: Vec<u8> = (0..1500).map(|i| (i * 13) as u8).collect();
    d.add_file("hello", b'C', 32768, 1500, &code).unwrap();
    d.add_file("screen", b'C', 16384, 6912, &vec![0x55; 6912])
        .unwrap();
    // 10 PRINT "BETA": a tiny BASIC program.
    let prog = [
        0x00, 0x0A, 0x08, 0x00, 0xF5, 0x22, b'B', b'E', b'T', b'A', 0x22, 0x0D,
    ];
    d.add_file("basic", b'B', prog.len() as u16, prog.len() as u16, &prog)
        .unwrap();
    d.clear_modified();
    d
}

#[test]
#[ignore = "needs a TR-DOS ROM image (not distributed)"]
fn boot_trdos_and_cat() {
    let rom0 = std::fs::read(rom_path("128-0.rom")).expect("128-0.rom");
    let rom1 = std::fs::read(rom_path("128-1.rom")).expect("128-1.rom");
    let font = font();
    let mut m = Machine::new(rom0, rom1, trdos_rom(), false);
    m.bus.beta.insert(0, test_disk());

    m.run_frames(150);
    show(&m, &font, "128K menu");
    // Menu: Tape Loader, 128 BASIC, ...: cursor down, Enter.
    m.press(&[CAPS, (4, 4)], 3, 10);
    m.press(&[ENTER], 3, 50);
    show(&m, &font, "128 BASIC");
    m.type_text("randomize usr 15616\n");
    m.run_frames(250);
    let s = show(&m, &font, "after RANDOMIZE USR 15616");
    assert!(s.contains("TR-DOS"), "TR-DOS banner");

    // CAT: extended mode (CAPS + SYMBOL), then SYMBOL + 9.
    m.press(&[CAPS, SYMBOL], 3, 5);
    m.press(&[SYMBOL, (4, 1)], 3, 5);
    m.press(&[ENTER], 3, 5);
    m.run_frames(250);
    let s = show(&m, &font, "after CAT");
    for name in ["FERRITE", "hello", "screen", "basic"] {
        assert!(s.contains(name), "{name} in the catalogue on screen");
    }
    assert!(!m.bus.beta.disk(0).unwrap().modified());
    assert!(s.contains("2510 Free"));

    // LOAD "hello" CODE: K-mode J = LOAD, SYMBOL+P = ", E-mode I = CODE.
    m.bus.ram[2][..1500].fill(0);
    m.press(&[(6, 3)], 3, 5);
    quote(&mut m);
    m.type_text("hello");
    quote(&mut m);
    e_mode(&mut m, (5, 2));
    m.press(&[ENTER], 3, 5);
    m.run_frames(150);
    show(&m, &font, "after LOAD \"hello\" CODE");
    let expect: Vec<u8> = (0..1500).map(|i| (i * 13) as u8).collect();
    assert!(m.bus.ram[2][..1500] == expect[..], "file loaded at 32768");

    // SAVE "new" CODE 32768,1500: K-mode S = SAVE, SYMBOL+N = comma.
    m.press(&[(1, 1)], 3, 5);
    quote(&mut m);
    m.type_text("new");
    quote(&mut m);
    e_mode(&mut m, (5, 2));
    m.type_text("32768");
    m.press(&[SYMBOL, (7, 3)], 3, 5);
    m.type_text("1500\n");
    m.run_frames(250);
    show(&m, &font, "after SAVE \"new\" CODE 32768,1500");
    let d = m.bus.beta.disk(0).unwrap();
    assert!(d.modified());
    let cat = d.catalogue();
    let new = cat
        .iter()
        .find(|f| f.name() == "new")
        .expect("new file in the catalogue");
    assert_eq!(
        (new.ext, new.start, new.length, new.sectors),
        (b'C', 32768, 1500, 6)
    );
    assert!(d.file_data(new)[..1500] == expect[..], "saved data");
    assert_eq!(d.info().unwrap().free_sectors, 2510 - 6);
    // The saved image is a valid TRD with the same catalogue.
    let back = Disk::from_trd(&d.to_trd()).unwrap();
    assert_eq!(back.catalogue(), cat);

    // FORMAT "fresh" on a blank disk: E-mode SYMBOL+0 = FORMAT.
    m.bus.beta.eject(0);
    m.bus.beta.insert(0, Disk::blank(80, 2));
    m.bus.ram[5][..6144].fill(0);
    m.press(&[CAPS, SYMBOL], 3, 5);
    m.press(&[SYMBOL, (4, 0)], 3, 5);
    quote(&mut m);
    m.type_text("fresh");
    quote(&mut m);
    m.press(&[ENTER], 3, 5);
    let mut frames = 0;
    while frames < 20_000
        && !m
            .screen_text(&font)
            .iter()
            .any(|l| l.contains("Free") || l.starts_with("A>"))
    {
        m.run_frames(50);
        frames += 50;
    }
    println!(
        "FORMAT took {:.1} s of emulated time",
        frames as f64 * 71680.0 / 3_500_000.0
    );
    show(&m, &font, "after FORMAT \"fresh\"");
    let d = m.bus.beta.disk(0).unwrap();
    let info = d.info().expect("TR-DOS disk info");
    assert_eq!(info.label, "fresh");
    assert_eq!(
        (info.free_sectors, info.files, info.disk_type),
        (2544, 0, 0x16)
    );
    assert!(d.catalogue().is_empty());
    for (c, s, r) in [(0, 0, 1), (39, 1, 16), (79, 1, 9)] {
        assert_eq!(
            d.read_sector(c, s, r).map(|x| x.1),
            Some(true),
            "sector {c}/{s}/{r} formatted"
        );
    }

    // CAT with no disk in the drive.
    m.bus.beta.eject(0);
    m.bus.ram[5][..6144].fill(0);
    m.press(&[CAPS, SYMBOL], 3, 5);
    m.press(&[SYMBOL, (4, 1)], 3, 5);
    m.press(&[ENTER], 3, 5);
    let t0 = m.bus.now();
    let mut frames = 0;
    while frames < 10_000 && !m.screen_text(&font).iter().any(|l| l.contains("No disk")) {
        m.run_frames(10);
        frames += 10;
    }
    println!(
        "\"No disk\" after {:.1} s",
        (m.bus.now() - t0) as f64 / 3_500_000.0
    );
    let s = show(&m, &font, "CAT without a disk");
    assert!(s.contains("No disk"), "TR-DOS reports the missing disk");
}

fn quote(m: &mut Machine) {
    m.press(&[SYMBOL, (5, 0)], 3, 5);
}

/// A keyword in extended mode: CAPS + SYMBOL, then the key.
fn e_mode(m: &mut Machine, key: (usize, u8)) {
    m.press(&[CAPS, SYMBOL], 3, 5);
    m.press(&[key], 3, 5);
}

/// The original Beta 128 on a 48K: RANDOMIZE USR 15616 typed with keyword
/// entry (K-mode T, E-mode L), then CAT; and the Beta's auto-boot switch.
#[test]
#[ignore = "needs a TR-DOS ROM image (not distributed)"]
fn boot_trdos_on_48k() {
    let rom48 = std::fs::read(rom_path("48.rom")).expect("48.rom");
    let font = font();
    let mut m = Machine::new(rom48.clone(), rom48.clone(), trdos_rom(), true);
    m.bus.beta.insert(0, test_disk());
    m.run_frames(120);
    show(&m, &font, "48K");
    m.press(&[(2, 4)], 3, 6); // T: RANDOMIZE
    e_mode(&mut m, (6, 1)); // L: USR
    m.type_text("15616\n");
    m.run_frames(200);
    let s = show(&m, &font, "48K: RANDOMIZE USR 15616");
    assert!(s.contains("TR-DOS"));
    m.press(&[CAPS, SYMBOL], 3, 5);
    m.press(&[SYMBOL, (4, 1)], 3, 5);
    m.press(&[ENTER], 3, 5);
    m.run_frames(250);
    let s = show(&m, &font, "48K: CAT");
    assert!(s.contains("Title: FERRITE") && s.contains("hello") && s.contains("2510 Free"));

    // Auto-boot: reset straight into TR-DOS, which loads and runs "boot":
    // 10 PRINT "BOOTED", autostart line 10 (TR-DOS keeps it after the
    // program as 80 AA lo hi).
    let mut disk = test_disk();
    let prog = [
        0x00, 0x0A, 0x0A, 0x00, 0xF5, 0x22, b'B', b'O', b'O', b'T', b'E', b'D', 0x22, 0x0D,
    ];
    let mut data = prog.to_vec();
    data.extend([0x80, 0xAA, 10, 0]);
    disk.add_file("boot", b'B', prog.len() as u16, prog.len() as u16, &data)
        .unwrap();
    let mut m = Machine::new(rom48.clone(), rom48, trdos_rom(), true);
    m.bus.beta.insert(0, disk);
    m.bus.beta.set_autoboot(true);
    m.bus.beta.reset();
    assert!(m.bus.beta.active());
    m.run_frames(400);
    let s = show(&m, &font, "48K: auto-boot");
    assert!(s.contains("BOOTED"), "boot loaded and run");
}
