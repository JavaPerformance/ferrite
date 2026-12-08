//! 128K bank blocks (`[[block]] bank = N`): a tiny program with a
//! compressed main block at $C000 and two bank blocks, built from a
//! manifest, loaded from the .tap and the turbo .tzx on the 48K and the
//! 128K family; and the resource table's banks as bank blocks. Also: a
//! manifest without bank blocks still gives the same tapes byte for byte.

mod common;

use std::collections::HashMap;
use std::path::Path;

use zx::{Machine, Model, Options, Tape128Mode};
use zx_pack::banks::{self, Place, Resource};
use zx_pack::{BuildError, BuildOutput, Manifest, Packing, build};

const GAME: &str = "
        org $8000
start:  ld a,$A5
        ld (marker),a
        ei
loop:   halt
        jr loop
marker: db 0
";

/// The main block at $C000: covers both bank blocks' addresses ($C000 and
/// $D000), so a bank block loaded into main RAM on a 48K would show.
fn level() -> Vec<u8> {
    (0..0x1400usize).map(|i| ((i / 7) as u8).wrapping_mul(3) ^ (i % 5) as u8).collect()
}

fn pattern(n: usize, k: u8) -> Vec<u8> {
    (0..n).map(|i| (i as u8).wrapping_mul(k).wrapping_add(k) ^ 0x5A).collect()
}

fn files() -> HashMap<String, Vec<u8>> {
    let mut f = HashMap::new();
    f.insert("game.asm".to_string(), GAME.as_bytes().to_vec());
    f.insert("level.bin".to_string(), level());
    f.insert("bank1.bin".to_string(), pattern(300, 7));
    f.insert("bank4.bin".to_string(), pattern(400, 13));
    f.insert("empty.bin".to_string(), Vec::new());
    f
}

const MANIFEST: &str = r#"
name     = "banks"
source   = "game.asm"
formats  = ["tap", "tzx"]
turbo    = "3x"
border   = 1
entry    = "start"

[[block]]
file = "level.bin"
addr = 0xC000
name = "level"

[[block]]
file = "bank1.bin"
bank = 1

[[block]]
file = "bank4.bin"
bank = 4
addr = 0xD000
name = "music"

[[block]]
file = "empty.bin"
bank = 3
"#;

fn build_with(manifest: &str, files: &HashMap<String, Vec<u8>>) -> Result<BuildOutput, BuildError> {
    let m = Manifest::parse(manifest)?;
    build(&m, &|p| files.get(p).cloned().ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, p.to_string())))
}

fn sym(out: &BuildOutput, name: &str) -> u16 {
    out.symbols.iter().find(|(n, _)| n == name).unwrap_or_else(|| panic!("no symbol {name}")).1
}

/// Load `file` and run until the program has written its marker and sits
/// in its loop.
fn play(model: Model, out: &BuildOutput, file: &str, opts: Options, max_frames: usize) -> Machine {
    let what = format!("{model:?} {file} fast={} {:?}", opts.tape_fast_load, opts.tape_128_mode);
    let mut m = Machine::new(model);
    m.set_frame_skip(true);
    m.set_options(opts);
    m.load_file(file, out.file(file).unwrap()).unwrap();
    let (marker, lp) = (sym(out, "marker"), sym(out, "loop"));
    for f in 0..max_frames {
        m.run_frame();
        if m.peek(marker) == 0xA5 && (lp..marker).contains(&m.cpu().pc) {
            eprintln!("{what}: running at frame {f}; {}", m.paging_description());
            return m;
        }
    }
    panic!("{what}: the program did not start; {}; screen:\n{}", m.paging_description(), common::screen_text(&m).join("\n"));
}

fn opts(fast: bool, mode: Tape128Mode) -> Options {
    Options { tape_fast_load: fast, tape_sound: false, tape_128_mode: mode, ..Default::default() }
}

/// The 128K family: the banks hold the blocks, bank 0 is paged at $C000
/// with the main block in it, ROM 1 (ROM 3 on a +2A/+3).
fn check_128(m: &Machine, model: Model, what: &str) {
    let f = files();
    assert_eq!(&m.ram_bank(1)[..300], &f["bank1.bin"][..], "{what}: bank 1");
    assert_eq!(&m.ram_bank(4)[0x1000..0x1000 + 400], &f["bank4.bin"][..], "{what}: bank 4 at $D000");
    let lv = level();
    assert_eq!(&m.ram_bank(0)[..lv.len()], &lv[..], "{what}: main block in bank 0");
    assert!((0..lv.len()).all(|i| m.peek(0xC000 + i as u16) == lv[i]), "{what}: bank 0 is not paged at $C000");
    let rom = if matches!(model, Model::SpectrumPlus2A | Model::SpectrumPlus3) { "ROM 3" } else { "ROM 1" };
    let p = m.paging_description();
    assert!(p.starts_with(&format!("{rom} | RAM 5 | RAM 2 | RAM 0,")) && p.contains("7FFD=10"), "{what}: paging {p}");
}

/// The 48K: the program runs and $C000 up holds the main block, not bank
/// data.
fn check_48(m: &Machine, what: &str) {
    let lv = level();
    assert!((0..lv.len()).all(|i| m.peek(0xC000 + i as u16) == lv[i]), "{what}: main RAM at $C000 overwritten");
    assert_eq!(m.peek(0), 0xF3, "{what}: ROM");
}

#[test]
fn report_and_tape_layout() {
    let out = build_with(MANIFEST, &files()).unwrap();
    let r = &out.report;
    eprintln!("{r}");
    let names: Vec<(&str, Option<u8>)> = r.blocks.iter().map(|b| (b.name.as_str(), b.bank)).collect();
    assert_eq!(names, [("code", None), ("level", None), ("bank1.bin", Some(1)), ("music", Some(4)), ("empty.bin", Some(3))]);
    assert_eq!(r.blocks[1].packing, Packing::Zx0, "the main block at $C000 is compressed");
    let b1 = &r.blocks[2];
    assert_eq!((b1.addr, b1.len, b1.stored, b1.packing), (0xC000, 300, 300, Packing::Stored), "bank blocks are stored");
    assert_eq!(b1.note.as_deref(), Some("loaded by the boot code into bank 1; skipped on a 48K"));
    assert_eq!((r.blocks[3].addr, r.blocks[3].note.as_deref()), (0xD000, Some("loaded by the boot code into bank 4; skipped on a 48K")));
    assert_eq!((r.blocks[4].len, r.blocks[4].note.as_deref()), (0, Some("empty: left out of the tape (bank 3)")));
    // The boot code and its stack below $C000, on both tapes.
    for (a, n) in [r.boot.unwrap(), r.turbo_boot.unwrap()] {
        assert!(a as usize + n <= 0xC000, "boot code at {a:04X}, {n} bytes");
    }
    let text = r.to_string();
    assert!(text.contains("boot code (bank loader + decompressor)") && text.contains("into bank 4"), "{text}");
    // The BASIC loader loads the boot code, the program and the level: the
    // bank blocks are for the boot code.
    assert_eq!(text.matches("LOAD \"\"CODE").count(), 3, "{text}");

    // .tap: 4 x (header + data): BASIC, boot code, program, level; then
    // the two bank blocks, headerless.
    let tap = zx_tape::Tape::from_bytes(out.file("banks.tap").unwrap(), "banks.tap").unwrap();
    let flags: Vec<u8> = (0..tap.blocks().len()).map(|i| tap.block_data(i).unwrap()[0]).collect();
    assert_eq!(flags, [0, 0xFF, 0, 0xFF, 0, 0xFF, 0, 0xFF, 0xFF, 0xFF]);
    let f = files();
    for (i, data) in [(8, &f["bank1.bin"]), (9, &f["bank4.bin"])] {
        let d = tap.block_data(i).unwrap();
        assert_eq!(&d[1..d.len() - 1], &data[..], "bank block {i}");
    }
    // Turbo .tzx: program, level and the two bank blocks as turbo blocks.
    let tzx = zx_tape::Tape::from_bytes(out.file("banks.tzx").unwrap(), "banks.tzx").unwrap();
    assert_eq!(tzx.blocks().iter().filter(|b| b.kind == "Turbo").count(), 4);
}

#[test]
fn tap_on_every_machine() {
    let out = build_with(MANIFEST, &files()).unwrap();
    let m = play(Model::Spectrum48k, &out, "banks.tap", opts(true, Tape128Mode::Auto), 3000);
    check_48(&m, "48K .tap");
    for model in [Model::Spectrum128k, Model::SpectrumPlus2, Model::SpectrumPlus2A, Model::SpectrumPlus3, Model::Pentagon128] {
        let m = play(model, &out, "banks.tap", opts(true, Tape128Mode::Auto), 3000);
        check_128(&m, model, &format!("{model:?} .tap"));
    }
    // From 128 BASIC and from USR 0 (48 BASIC, paging unlocked).
    for mode in [Tape128Mode::Basic128, Tape128Mode::Usr0] {
        for model in [Model::Spectrum128k, Model::SpectrumPlus3] {
            let m = play(model, &out, "banks.tap", opts(true, mode), 3000);
            assert_eq!(m.tape_start().map(|s| s.mode), Some(mode));
            check_128(&m, model, &format!("{model:?} .tap {mode:?}"));
        }
    }
}

#[test]
fn turbo_tzx_and_real_time_loading() {
    let out = build_with(MANIFEST, &files()).unwrap();
    let m = play(Model::Spectrum48k, &out, "banks.tzx", opts(true, Tape128Mode::Auto), 4000);
    check_48(&m, "48K turbo .tzx");
    let m = play(Model::Spectrum128k, &out, "banks.tzx", opts(true, Tape128Mode::Auto), 4000);
    check_128(&m, Model::Spectrum128k, "128K turbo .tzx");
    let m = play(Model::SpectrumPlus2A, &out, "banks.tzx", opts(true, Tape128Mode::Auto), 4000);
    check_128(&m, Model::SpectrumPlus2A, "+2A turbo .tzx");
    // Real time: the ROM loader and the turbo loader read the signal.
    let m = play(Model::Spectrum128k, &out, "banks.tzx", opts(false, Tape128Mode::Auto), 8000);
    check_128(&m, Model::Spectrum128k, "128K turbo .tzx, real time");
    let m = play(Model::Spectrum128k, &out, "banks.tap", opts(false, Tape128Mode::Auto), 8000);
    check_128(&m, Model::Spectrum128k, "128K .tap, real time");
    let m = play(Model::Spectrum48k, &out, "banks.tap", opts(false, Tape128Mode::Auto), 8000);
    check_48(&m, "48K .tap, real time");
}

#[test]
fn a_bad_bank_block_is_a_tape_loading_error() {
    let out = build_with(MANIFEST, &files()).unwrap();
    for file in ["banks.tap", "banks.tzx"] {
        // The last byte of either tape is the last bank block's checksum.
        let mut bad = out.clone();
        let f = bad.files.iter_mut().find(|f| f.name == file).unwrap();
        *f.data.last_mut().unwrap() ^= 0xFF;
        let mut m = Machine::new(Model::Spectrum128k);
        m.set_frame_skip(true);
        m.set_options(opts(true, Tape128Mode::Auto));
        m.load_file(file, bad.file(file).unwrap()).unwrap();
        let mut seen = None;
        for f in 0..4000 {
            m.run_frame();
            if common::screen_text(&m).iter().any(|l| l.contains("R Tape loading error")) {
                seen = Some(f);
                break;
            }
        }
        let text = common::screen_text(&m).join("\n");
        assert!(seen.is_some(), "{file}: no loading error; {}\n{text}", m.paging_description());
        assert_ne!(m.peek(sym(&out, "marker")), 0xA5, "{file}: the program must not run");
        assert!(m.paging_description().contains("| RAM 0"), "{file}: bank 0 back: {}", m.paging_description());
    }
}

#[test]
fn empty_bank_blocks_change_nothing() {
    let f = files();
    let empty = "[[block]]\nfile = \"empty.bin\"\nbank = 6\n";
    // Compressed and turbo (boot code for those), then stored, standard
    // speed (no boot code at all).
    for head in [
        "name = \"e\"\nsource = \"game.asm\"\nturbo = \"3x\"\n[[block]]\nfile = \"level.bin\"\naddr = 0xC000\n",
        "name = \"e\"\nsource = \"game.asm\"\ncompress = false\n[[block]]\nfile = \"level.bin\"\naddr = 0xC000\n",
    ] {
        let a = build_with(head, &f).unwrap();
        let b = build_with(&format!("{head}{empty}"), &f).unwrap();
        assert_eq!(a.files, b.files, "an empty bank block is left out of the tape");
        assert_eq!(a.report.boot, b.report.boot);
        assert_eq!(b.report.blocks.last().unwrap().bank, Some(6));
        assert_eq!(a.report.blocks.len() + 1, b.report.blocks.len());
    }
}

#[test]
fn bank_block_errors() {
    let f = files();
    let base = "name = \"b\"\nsource = \"game.asm\"\n[[block]]\n";
    let err = |block: &str| match build_with(&format!("{base}{block}"), &f) {
        Err(e) => e,
        Ok(_) => panic!("{block}: should fail"),
    };
    let line = |e: &BuildError| match e {
        BuildError::Manifest { line, .. } => *line,
        e => panic!("not a manifest error: {e}"),
    };
    let e = err("at = \"start\"\nbank = 1\n");
    assert!(e.to_string().contains("binary file") && line(&e) == 3, "{e}");
    let e = err("file = \"bank1.bin\"\nbank = 1\naddr = 0xBFFF\n");
    assert!(e.to_string().contains("$C000-$FFFF") && line(&e) == 3, "{e}");
    let e = err("file = \"bank1.bin\"\nbank = 1\ncompress = true\n");
    assert!(e.to_string().contains("compress") && line(&e) == 3, "{e}");
    let e = err("file = \"bank1.bin\"\nbank = 2\n");
    assert!(e.to_string().contains("$8000") && line(&e) == 5, "{e}");
    let e = err("file = \"bank1.bin\"\nbank = 5\n");
    assert!(line(&e) == 5, "{e}");
    let e = err("file = \"bank1.bin\"\nbank = 8\n");
    assert!(e.to_string().contains("0-7") && line(&e) == 5, "{e}");
    let e = err("file = \"bank4.bin\"\nbank = 1\naddr = 0xFF00\n");
    assert!(e.to_string().contains("past $FFFF") && line(&e) == 3, "{e}");
    // Layout: overlaps.
    let e = err("file = \"bank1.bin\"\nbank = 3\n[[block]]\nfile = \"bank4.bin\"\nbank = 3\naddr = 0xC100\n");
    assert!(e.to_string().contains("overlap in bank 3"), "{e}");
    let e = err("file = \"level.bin\"\naddr = 0xC000\n[[block]]\nfile = \"bank1.bin\"\nbank = 0\naddr = 0xD000\n");
    assert!(e.to_string().contains("bank 0"), "{e}");
    // The boot code at $C000 or above.
    let e = build_with("name = \"b\"\nsource = \"game.asm\"\nboot = 0xBFC0\n[[block]]\nfile = \"bank1.bin\"\nbank = 1\n", &f).unwrap_err();
    assert!(e.to_string().contains("below $C000"), "{e}");
    // Bank 0 clear of the main blocks is fine; a bank block alone (nothing
    // compressed, no turbo) still gets boot code.
    let ok = build_with(&format!("{base}file = \"bank1.bin\"\nbank = 0\naddr = 0xE000\n"), &f).unwrap();
    assert!(ok.report.boot.is_some());
}

/// `zx_pack::banks`: the generated source assembled with the program, its
/// bank images as bank blocks, loaded on a 128K and a 48K.
#[test]
fn resource_table_banks_load() {
    let res = [
        Resource::new("title", &pattern(2000, 3), true, Place::Main),
        Resource::new("room1", &pattern(5000, 5), true, Place::AnyBank),
        Resource::new("room2", &pattern(9000, 9), false, Place::AnyBank),
        Resource::new("tune", &pattern(3000, 11), false, Place::Bank(6)),
    ];
    let l = banks::layout(&res, &[1, 3, 6], "res_").unwrap();
    let mut f = files();
    f.insert("game.asm".into(), format!("{GAME}\n{}", l.asm).into_bytes());
    let mut manifest = String::from("name = \"res\"\nsource = \"game.asm\"\nentry = \"start\"\n");
    for (b, img) in &l.banks {
        f.insert(format!("bank{b}.bin"), img.clone());
        manifest += &format!("[[block]]\nfile = \"bank{b}.bin\"\nbank = {b}\n");
    }
    let out = build_with(&manifest, &f).unwrap();
    eprintln!("{}", out.report);
    let table = l.table_bytes(|lab| out.symbols.iter().find(|(n, _)| n == lab).map(|s| s.1)).unwrap();
    let at = sym(&out, "BK_RES");
    for model in [Model::Spectrum128k, Model::Spectrum48k] {
        let m = play(model, &out, "res.tap", opts(true, Tape128Mode::Auto), 3000);
        let got: Vec<u8> = (0..table.len()).map(|i| m.peek(at + i as u16)).collect();
        assert_eq!(got, table, "{model:?}: table");
        if model == Model::Spectrum48k {
            continue;
        }
        for (b, img) in &l.banks {
            assert_eq!(&m.ram_bank(*b)[..img.len()], &img[..], "{model:?}: bank {b}");
        }
        // Each bank resource where the table says.
        for (e, r) in l.entries.iter().zip(&res) {
            let (Some(b), banks::AddrOrLabel::Addr(a)) = (e.bank, &e.addr_or_label) else { continue };
            let o = (*a - 0xC000) as usize;
            let stored = &m.ram_bank(b)[o..o + e.stored];
            let data = if e.packed { zx_pack::zx0::decompress(stored).unwrap() } else { stored.to_vec() };
            assert_eq!(data, r.data, "{}", r.name);
        }
    }
}

/// The byte-identical rule: the sample project and variants of it build to
/// exactly the tapes they built before bank blocks existed (FNV-1a 64 of
/// each file and of the report). If this fails after a deliberate change
/// to the tape format, the release tapes checked elsewhere change too.
#[test]
fn manifests_without_bank_blocks_are_unchanged() {
    fn fnv(data: &[u8]) -> u64 {
        data.iter().fold(0xcbf29ce484222325, |h, &b| (h ^ b as u64).wrapping_mul(0x100000001b3))
    }
    let d = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/bounce");
    let base = Manifest::parse(&std::fs::read_to_string(d.join("ferrite-game.toml")).unwrap()).unwrap();
    let run = |m: &Manifest| build(m, &|p| std::fs::read(d.join(p))).unwrap();
    let check = |what: &str, out: &BuildOutput, expect: &[(&str, u64)]| {
        for (name, h) in expect {
            let data: Vec<u8> = if *name == "report" { out.report.to_string().into_bytes() } else { out.file(name).unwrap().to_vec() };
            assert_eq!(fnv(&data), *h, "{what}: {name} changed");
        }
    };
    let out = run(&base);
    check("bounce", &out, &[("bounce.tap", 0x2fb6a763b2a31004), ("bounce.tzx", 0xb7a2ced1b24427f8), ("report", 0x73946e5c6c9c958e)]);
    let mut m = base.clone();
    m.turbo = None;
    check("no turbo", &run(&m), &[("bounce.tzx", 0x38e6478d210793d7)]);
    let mut m = base.clone();
    m.model = zx_pack::Target::Spectrum128k;
    m.compress = false;
    m.blocks[1].compress = Some(false);
    check("128K stored", &run(&m), &[("bounce.tap", 0x45ce59af6038237f), ("bounce.tzx", 0x219f0963d4701a49), ("report", 0x7d6114d416aca684)]);
    let mut m = base.clone();
    m.turbo = Some(zx_pack::Turbo::x2());
    m.screen = None;
    m.boot = Some(0x9000);
    check("2x, boot address", &run(&m), &[("bounce.tap", 0x5b7be6dd78c95889), ("bounce.tzx", 0xc7abb8cba07a0310)]);
}
