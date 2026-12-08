//! The tape builder end to end: .tap and .tzx images (standard and turbo)
//! loaded into the emulated 48K and 128K, through the ROM traps and as a
//! real tape signal; the loading screen must be on screen while the code
//! loads, and the program must run.

mod common;

use common::*;
use zx::{LoadKind, Machine, Model, Options};
use zx_pack::{LoaderOptions, Packing, TapeBuilder, TapeInfo, Target, Turbo};

const PROGRAM: &str = r#"
        org $8000
start:  ei
        ld b,30                 ; leave the loading screen up for a moment
.wait:  halt
        djnz .wait
        ld a,4                  ; green border
        out ($FE),a
        ld a,2                  ; print through the ROM (RST 16)
        call $1601
        ld hl,msg
.print: ld a,(hl)
        or a
        jr z,.pat
        rst $10
        inc hl
        jr .print
.pat:   ld hl,table             ; check the compressible table arrived
        ld b,0
.chk:   ld a,(hl)
        cp $3C
        jr nz,.bad
        inc hl
        djnz .chk
        ld hl,$9F00             ; the known pattern
        ld b,16
        ld a,$A5
.p:     ld (hl),a
        inc hl
        add a,$11
        djnz .p
.bad:   ret
msg:    db 22,10,5,"ZX-PACK OK",0
table:  ds 600,$3C
        end start
"#;

fn program() -> z80_asm::Assembly {
    z80_asm::assemble(PROGRAM).unwrap()
}

fn data_block() -> Vec<u8> {
    ROM_48[0x1000..0x1C00].to_vec()
}

/// The test tape: loading screen, the program (compressed or not) and a
/// compressed data block at $C000.
fn builder(compress: bool) -> TapeBuilder {
    let asm = program();
    let mut t = TapeBuilder::new("zxpacktest");
    t.basic_loader(LoaderOptions { entry: asm.entry, border: Some(1), paper: Some(0), ink: Some(7), ..Default::default() });
    t.loading_screen(&synthetic_screen());
    let (addr, code) = &asm.chunks[0];
    if compress {
        t.code_compressed("code", *addr, code);
        t.code_compressed("data", 0xC000, &data_block());
    } else {
        t.code("code", *addr, code);
        t.code("data", 0xC000, &data_block());
    }
    t.info(TapeInfo {
        title: Some("zx-pack test".into()),
        author: Some("Ferrite".into()),
        year: Some("2026".into()),
        ..Default::default()
    });
    t.target(Target::Spectrum48k);
    t
}

#[derive(Debug)]
struct Outcome {
    /// First frame at which screen memory was exactly the loading screen.
    screen_shown: Option<usize>,
    /// Frame at which the pattern was complete.
    done: Option<usize>,
    text: Vec<String>,
}

fn run(model: Model, file: &str, bytes: &[u8], fast: bool, max_frames: usize) -> (Machine, Outcome) {
    let mut m = Machine::new(model);
    m.set_frame_skip(true);
    m.set_options(Options { tape_fast_load: fast, tape_sound: false, ..Default::default() });
    let info = m.load_file(file, bytes).unwrap();
    assert_eq!(info.kind, LoadKind::Tape);
    let scr = synthetic_screen();
    let mut out = Outcome { screen_shown: None, done: None, text: vec![] };
    for f in 0..max_frames {
        m.run_frame();
        if out.screen_shown.is_none() && m.save_screen() == scr {
            out.screen_shown = Some(f);
        }
        if (0..16).all(|i| m.peek(0x9F00 + i) == 0xA5u8.wrapping_add(0x11 * i as u8)) {
            out.done = Some(f);
            // Let BASIC print its report.
            for _ in 0..20 {
                m.run_frame();
            }
            break;
        }
    }
    out.text = screen_text(&m);
    (m, out)
}

fn check(model: Model, file: &str, bytes: &[u8], fast: bool, max_frames: usize) -> Outcome {
    let t0 = std::time::Instant::now();
    let (m, out) = run(model, file, bytes, fast, max_frames);
    let what = format!("{model:?} {file} fast={fast}");
    let screen = out.text.join("\n");
    let done = out.done.unwrap_or_else(|| panic!("{what}: program did not finish; screen:\n{screen}"));
    let shown = out.screen_shown.unwrap_or_else(|| panic!("{what}: loading screen never seen intact"));
    assert!(shown < done, "{what}: screen shown at {shown}, done at {done}");
    assert!(out.text[10].starts_with("     ZX-PACK OK"), "{what}: RST 16 output missing; screen:\n{screen}");
    assert!(screen.contains("0 OK"), "{what}: no return to BASIC; screen:\n{screen}");
    assert_eq!(m.border(), 4, "{what}: border");
    let asm = program();
    for (addr, code) in &asm.chunks {
        assert!((0..code.len()).all(|i| m.peek(addr + i as u16) == code[i]), "{what}: code differs");
    }
    // Back in 128 BASIC the editor pages RAM 7 at $C000: read bank 0.
    let data = data_block();
    let mem = |a: u16| if a >= 0xC000 && !model.is_48k_class() { m.ram_bank(0)[a as usize - 0xC000] } else { m.peek(a) };
    assert!((0..data.len()).all(|i| mem(0xC000 + i as u16) == data[i]), "{what}: data block differs");
    eprintln!(
        "{what}: screen intact at frame {shown}, program done at frame {done} ({:.1} s emulated, {:.1} s wall)",
        done as f64 / 50.0,
        t0.elapsed().as_secs_f64()
    );
    out
}

#[test]
fn tap_loads_with_fast_load_48k_and_128k() {
    for compress in [true, false] {
        let tap = builder(compress).to_tap();
        for model in [Model::Spectrum48k, Model::Spectrum128k] {
            check(model, "t.tap", &tap, true, 600);
        }
    }
}

#[test]
fn tap_loads_as_real_signal_48k() {
    let tap = builder(true).to_tap();
    check(Model::Spectrum48k, "t.tap", &tap, false, 9000);
}

#[test]
fn tap_loads_as_real_signal_128k() {
    let tap = builder(true).to_tap();
    check(Model::Spectrum128k, "t.tap", &tap, false, 9000);
}

#[test]
fn standard_tzx_loads() {
    let tzx = builder(true).to_tzx(None);
    for model in [Model::Spectrum48k, Model::Spectrum128k] {
        check(model, "t.tzx", &tzx, true, 600);
    }
    check(Model::Spectrum48k, "t.tzx", &tzx, false, 9000);
}

#[test]
fn turbo_tzx_loads_with_fast_load() {
    for (turbo, compress) in [(Turbo::x3(), true), (Turbo::x2(), false), (Turbo::x3().with_stripes(false), true)] {
        let tzx = builder(compress).to_tzx(Some(turbo));
        for model in [Model::Spectrum48k, Model::Spectrum128k] {
            check(model, "t.tzx", &tzx, true, 3000);
        }
    }
}

#[test]
fn turbo_tzx_loads_as_real_signal_48k() {
    let tzx = builder(true).to_tzx(Some(Turbo::x3()));
    check(Model::Spectrum48k, "t.tzx", &tzx, false, 9000);
}

#[test]
fn turbo_tzx_loads_as_real_signal_128k() {
    let tzx = builder(true).to_tzx(Some(Turbo::x3()));
    check(Model::Spectrum128k, "t.tzx", &tzx, false, 9000);
}

#[test]
fn turbo_is_faster() {
    let b = builder(true);
    let rom = b.tape_seconds(None).unwrap();
    let t2 = b.tape_seconds(Some(Turbo::x2())).unwrap();
    let t3 = b.tape_seconds(Some(Turbo::x3())).unwrap();
    eprintln!("tape time: ROM {rom:.1} s, turbo x2 {t2:.1} s, turbo x3 {t3:.1} s");
    assert!(t3 < t2 && t2 < rom);
}

#[test]
fn turbo_stripes_change_the_border_while_loading() {
    let tzx = builder(true).to_tzx(Some(Turbo::x3()));
    let mut m = Machine::new(Model::Spectrum48k);
    m.set_frame_skip(true);
    m.load_file("t.tzx", &tzx).unwrap();
    let mut colours = std::collections::BTreeSet::new();
    for _ in 0..400 {
        m.run_frame();
        if m.peek(0x9F00) != 0xA5 {
            colours.insert(m.border());
        }
    }
    // Pilot red/cyan and data blue/yellow stripes are seen at frame ends
    // (the loader's own BORDER is 1).
    assert!(colours.iter().filter(|c| [1, 2, 5, 6].contains(c)).count() >= 3, "border colours seen: {colours:?}");
}

#[test]
fn tzx_structure() {
    let b = builder(true);
    let tzx = b.to_tzx(Some(Turbo::x3()));
    let tape = zx_tape::Tape::from_bytes(&tzx, "t.tzx").unwrap();
    let kinds: Vec<&str> = tape.blocks().iter().map(|b| b.kind.as_str()).collect();
    assert_eq!(
        kinds,
        [
            "Archive info", "Hardware", "Standard", "Standard", "Standard", "Standard", "Standard", "Standard", "Text",
            "Turbo", "Turbo"
        ]
    );
    let d: Vec<&str> = tape.blocks().iter().map(|b| b.description.as_str()).collect();
    eprintln!("{d:#?}");
    assert!(d[2].starts_with("Program: \"zxpacktest\" LINE 10"), "{}", d[2]);
    assert!(d[4].starts_with("Bytes: \"screen    \" 16384,6912") || d[4].starts_with("Bytes: \"screen\" 16384,6912"), "{}", d[4]);
    let info = tape.archive_info();
    assert_eq!(info.title.as_deref(), Some("zx-pack test"));
    assert_eq!(info.authors.as_deref(), Some("Ferrite"));
    assert_eq!(info.year.as_deref(), Some("2026"));
    assert_eq!(tape.hardware().len(), 2);
    assert_eq!((tape.hardware()[0].hw_type, tape.hardware()[0].hw_id), (0, 1));
    // Standard blocks are ROM-loadable, turbo blocks are not.
    for i in 2..8 {
        assert!(tape.is_rom_loadable(i), "block {i}");
    }
    assert!(!tape.is_rom_loadable(9) && !tape.is_rom_loadable(10));
    // The turbo blocks carry the compressed data (flag, data, checksum).
    let layout = b.layout(Some(Turbo::x3())).unwrap();
    for (k, bl) in layout.blocks.iter().enumerate() {
        let data = tape.block_data(9 + k).unwrap();
        assert_eq!(data[0], 0xFF);
        assert_eq!(&data[1..data.len() - 1], &bl.stored[..]);
        assert_eq!(data.iter().fold(0, |a, x| a ^ x), 0);
    }
    assert_eq!(layout.blocks[1].packing, Packing::Zx0);
    let boot = layout.boot.as_ref().unwrap();
    let sym = |n: &str| boot.symbols.iter().find(|(s, _)| s == n).unwrap().1;
    let loader = sym("tload_end") - sym("tload");
    eprintln!("boot block {} bytes at {:04X}; turbo loader {loader} bytes", boot.code.len(), boot.addr);
    assert!(loader < 200);

    // The standard .tzx has the same ROM blocks as the .tap.
    let std = zx_tape::Tape::from_bytes(&b.to_tzx(None), "s.tzx").unwrap();
    let tap = zx_tape::Tape::from_bytes(&b.to_tap(), "s.tap").unwrap();
    assert_eq!(std.blocks().len(), tap.blocks().len() + 2);
    for i in 0..tap.blocks().len() {
        assert_eq!(std.block_data(i + 2), tap.block_data(i));
    }
}

#[test]
fn basic_loader_is_tokenised() {
    let b = builder(true);
    let l = b.layout(None).unwrap();
    let listing = zx_pack::list_basic(&l.basic);
    eprintln!("{listing}");
    let boot = l.boot.as_ref().unwrap();
    let clear = l.clear.unwrap();
    let expected = format!(
        "10 CLEAR {clear}\n20 BORDER 1: PAPER 0: INK 7: CLS\n30 LOAD \"\"SCREEN$: POKE 23739,111\n40 LOAD \"\"CODE\n\
         50 LOAD \"\"CODE\n60 LOAD \"\"CODE\n70 POKE 23739,244: RANDOMIZE USR {}\n",
        boot.addr
    );
    assert_eq!(listing, expected);
    // Without compression or turbo there is no boot code: USR the entry.
    let l = builder(false).layout(None).unwrap();
    assert!(l.boot.is_none());
    assert!(zx_pack::list_basic(&l.basic).contains("RANDOMIZE USR 32768"));
    // The program's numbers carry the 5-byte form.
    let p = &l.basic;
    let at = p.windows(5).position(|w| w == b"32768").unwrap();
    assert_eq!(&p[at + 5..at + 11], &[0x0E, 0, 0, 0x00, 0x80, 0]);
}

#[test]
fn top_of_memory_block_is_compressed_backwards_and_loads() {
    // A block ending at $FFFF cannot be decompressed forward in place.
    let asm = program();
    let top: Vec<u8> = ROM_48[0x2000..0x3000].to_vec();
    let noise = random(2000, 3);
    let mut t = TapeBuilder::new("top");
    t.basic_loader(LoaderOptions { entry: asm.entry, ..Default::default() });
    t.code_compressed("code", 0x8000, &asm.chunks[0].1);
    t.code_compressed("top", 0xF000, &top);
    t.code_compressed("noise", 0xA000, &noise);
    let l = t.layout(None).unwrap();
    let pk: Vec<Packing> = l.blocks.iter().map(|b| b.packing).collect();
    assert_eq!(pk, [Packing::Zx0, Packing::Zx0Backwards, Packing::Stored]);
    assert!(l.blocks[2].note.as_deref().unwrap().contains("does not shrink"));
    for (file, bytes) in [("top.tap", t.to_tap()), ("top.tzx", t.to_tzx(Some(Turbo::x3())))] {
        let (m, out) = run(Model::Spectrum48k, file, &bytes, true, 3000);
        assert!(out.done.is_some(), "{file}: {}", out.text.join("\n"));
        assert!((0..top.len()).all(|i| m.peek(0xF000 + i as u16) == top[i]), "{file}: top block");
        assert!((0..noise.len()).all(|i| m.peek(0xA000 + i as u16) == noise[i]), "{file}: noise block");
    }
}

#[test]
fn layout_errors() {
    let mut t = TapeBuilder::new("x");
    t.basic_loader(LoaderOptions::default());
    t.code("a", 0x8000, &[0; 100]);
    t.code("b", 0x8050, &[0; 100]);
    assert!(t.try_to_tap().unwrap_err().to_string().contains("overlap"));
    let mut t = TapeBuilder::new("x");
    t.basic_loader(LoaderOptions::default());
    t.code("low", 0x5C00, &[0; 10]);
    assert!(t.try_to_tap().unwrap_err().to_string().contains("below"));
    let mut t = TapeBuilder::new("x");
    t.code_compressed("c", 0x8000, &[0; 1000]);
    assert!(t.try_to_tap().unwrap_err().to_string().contains("BASIC loader"));
    // Memory full: compressed backwards (it ends at $FFFF) leaves only
    // a few bytes below it, too few for the boot code.
    let mut t = TapeBuilder::new("x");
    t.basic_loader(LoaderOptions::default());
    t.code_compressed("all", 0x5E10, &vec![0x11; 0x10000 - 0x5E10]);
    let e = t.try_to_tap().unwrap_err().to_string();
    assert!(e.contains("no free memory"), "{e}");
    // ... unless the boot code is put somewhere else (the screen is free).
    t.basic_loader(LoaderOptions { boot_addr: Some(0x5000), ..Default::default() });
    assert!(t.try_to_tap().is_err(), "the screen is not allowed for the boot code");
}


#[test]
fn turbo_loader_margins() {
    // 12 KB of noise (every bit pattern, stored as is) at 2x to 3.4x, with
    // the loader high and low in uncontended memory, on 48K and 128K, the
    // turbo part through the real tape signal.
    let asm = program();
    let noise = random(12000, 77);
    let cases = [
        (Turbo::x2(), None),
        (Turbo::x3(), None),
        (Turbo::speed(3.4), None),
        (Turbo::x2(), Some(0x8400u16)),
        (Turbo::speed(3.4), Some(0x8400)),
    ];
    for (turbo, boot_addr) in cases {
        let mut t = TapeBuilder::new("margins");
        t.basic_loader(LoaderOptions { entry: asm.entry, boot_addr, ..Default::default() });
        t.code_compressed("code", 0x8000, &asm.chunks[0].1);
        t.code_compressed("noise", 0xA000, &noise);
        let tzx = t.to_tzx(Some(turbo));
        let boot = t.layout(Some(turbo)).unwrap().boot.unwrap().addr;
        for model in [Model::Spectrum48k, Model::Spectrum128k] {
            let what = format!("{model:?} {:.1}x loader at {boot:04X}", turbo.factor());
            let (m, out) = run(model, "m.tzx", &tzx, true, 3000);
            assert!(out.done.is_some(), "{what}: did not finish:\n{}", out.text.join("\n"));
            let mem = |a: u16| if a >= 0xC000 && !model.is_48k_class() { m.ram_bank(0)[a as usize - 0xC000] } else { m.peek(a) };
            let bad = (0..noise.len()).filter(|&i| mem(0xA000 + i as u16) != noise[i]).count();
            assert_eq!(bad, 0, "{what}: {bad} bytes differ");
            eprintln!("{what}: loaded, done at frame {}", out.done.unwrap());
        }
    }
    // Contended memory is refused for the turbo loader (the ULA would slow
    // its sampling loop during the picture), but fine for decompression.
    let mut t = TapeBuilder::new("x");
    t.basic_loader(LoaderOptions { entry: asm.entry, boot_addr: Some(0x6000), ..Default::default() });
    t.code_compressed("noise", 0xA000, &ROM_48[..4000]);
    let e = t.try_to_tzx(Some(Turbo::x2())).unwrap_err().to_string();
    assert!(e.contains("uncontended"), "{e}");
    assert!(t.try_to_tap().is_ok());
}

#[test]
fn turbo_checksum_error_is_reported() {
    // Flip a byte inside the last turbo block: the loader must notice and
    // BASIC must report "R Tape loading error".
    let mut tzx = builder(true).to_tzx(Some(Turbo::x3()));
    let n = tzx.len();
    tzx[n - 20] ^= 0x10;
    let (_m, out) = run(Model::Spectrum48k, "bad.tzx", &tzx, true, 1500);
    assert!(out.done.is_none());
    let text = out.text.join("\n");
    assert!(text.contains("R Tape loading error"), "{text}");
}
