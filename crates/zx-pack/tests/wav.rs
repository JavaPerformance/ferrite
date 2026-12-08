//! `formats = ["wav"]`: the tape as audio, loaded back by the emulated 48K
//! and 128K in real time (no ROM trap, no edge skipping: the ROM's
//! LD-BYTES, or zx-pack's turbo loader, reads every edge of the WAV as it
//! plays), must give the same memory as the TAP loaded through the trap,
//! and the program must run. Also `needs_48k`: a 16K stops with a message.

mod common;

use zx::{Machine, Model, Options};
use zx_pack::{BuildOutput, Format, Manifest, build};

/// A small program: 256 bytes of data copied to the screen, then a
/// counter that runs for ever.
const SOURCE: &str = "
        org $8000
start:  di
        ld hl,data
        ld de,$4000
        ld bc,256
        ldir
        ld a,2
        out ($FE),a
loop:   ld hl,(count)
        inc hl
        ld (count),hl
        jr loop
count:  dw 0
data:
";

fn source() -> Vec<u8> {
    let mut s = SOURCE.to_string();
    let mut x = 12345u32;
    for _ in 0..32 {
        s += "        db ";
        let row: Vec<String> = (0..8)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                format!("{}", (x >> 8) as u8)
            })
            .collect();
        s += &row.join(",");
        s += "\n";
    }
    s.into_bytes()
}

fn build_it(manifest: &str) -> BuildOutput {
    let m = Manifest::parse(manifest).unwrap();
    build(&m, &|p| if p == "main.asm" { Ok(source()) } else { Err(std::io::Error::other(p.to_string())) }).unwrap_or_else(|e| panic!("{e}"))
}

fn sym(out: &BuildOutput, name: &str) -> u16 {
    out.symbols.iter().find(|(n, _)| n == name).unwrap_or_else(|| panic!("no symbol {name}")).1
}

/// Load `file` and run to `start`: the 48K's RAM (as the CPU sees it) at
/// that moment, and the frames it took.
fn load(model: Model, out: &BuildOutput, file: &str, real_time: bool) -> (Machine, Vec<u8>, usize) {
    let mut m = Machine::new(model);
    m.set_frame_skip(true);
    m.set_options(Options { tape_fast_load: !real_time, tape_accelerate: !real_time, tape_sound: false, ..Default::default() });
    m.load_file(file, out.file(file).unwrap()).unwrap();
    let start = sym(out, "start");
    m.set_breakpoints(&[start]);
    let mut frames = 0;
    while !m.run_frame().breakpoint {
        frames += 1;
        assert!(frames < 6000, "{model:?} {file}: start not reached; screen:\n{}", common::screen_text(&m).join("\n"));
    }
    m.set_breakpoints(&[]);
    let ram = (0x4000..=0xFFFFu32).map(|a| m.peek(a as u16)).collect();
    (m, ram, frames)
}

/// The program ran: the counter counts and the data is on the screen.
fn runs(m: &mut Machine, out: &BuildOutput, what: &str) {
    let count = sym(out, "count");
    let data = sym(out, "data");
    for _ in 0..5 {
        m.run_frame();
    }
    let n = m.peek(count) as u16 | (m.peek(count + 1) as u16) << 8;
    assert!(n > 1000, "{what}: the counter is at {n}");
    assert!((0..256).all(|i| m.peek(0x4000 + i) == m.peek(data + i)), "{what}: the data is not on the screen");
}

#[test]
fn wav_loads_in_real_time_on_48k_and_128k() {
    // The WAV is the .tzx as audio: standard speed, or zx-pack's turbo
    // loader when `turbo` is set (compared with the .tzx, whose turbo
    // blocks load in real time too, with edge skipping).
    for (manifest, label, reference) in [
        ("formats = [\"tap\", \"wav\"]\n", "standard, 44.1 kHz 16-bit", "wavtest.tap"),
        ("formats = [\"tap\", \"wav\"]\nwav_rate = 48000\nwav_bits = 8\n", "standard, 48 kHz 8-bit", "wavtest.tap"),
        ("formats = [\"tzx\", \"wav\"]\nturbo = \"2x\"\n", "turbo 2x, 44.1 kHz 16-bit", "wavtest.tzx"),
    ] {
        let out = build_it(&format!("name = \"wavtest\"\nsource = \"main.asm\"\nentry = \"start\"\n{manifest}"));
        let names: Vec<&str> = out.files.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, [reference, "wavtest.wav"]);
        let wav = out.file("wavtest.wav").unwrap();
        assert_eq!(&wav[..4], b"RIFF");
        let tape = zx_tape::Tape::from_bytes(wav, "wavtest.wav").unwrap();
        eprintln!("{label}: {} bytes, {}", wav.len(), tape.blocks()[0].description);
        for model in [Model::Spectrum48k, Model::Spectrum128k] {
            let what = format!("{label} on {model:?}");
            let (_, want, tap_frames) = load(model, &out, reference, false);
            let (mut m, got, wav_frames) = load(model, &out, "wavtest.wav", true);
            // Time-dependent system variables (KSTATE, the keyboard's
            // state; FRAMES: the WAV took longer) and the free stack below
            // SP (now, and where it was at power-on, when the header was
            // loaded) where the ROM's real LD-BYTES and the trap leave
            // different return addresses: everything else must be the
            // same.
            let sp = m.cpu().sp as usize;
            let free = |a: usize| (sp - 64..sp).contains(&a) || (0xFF58 - 64..0xFF58).contains(&a);
            let ignored = |a: usize| (0x5C00..0x5C08).contains(&a) || (23672..23675).contains(&a) || free(a);
            let differ: Vec<usize> = (0..got.len()).filter(|&i| got[i] != want[i] && !ignored(i + 0x4000)).collect();
            let list: Vec<String> = differ.iter().map(|&i| format!("{:04X}:{:02X}/{:02X}", i + 0x4000, want[i], got[i])).collect();
            assert!(differ.is_empty(), "{what}: {} bytes differ from {reference} (it/WAV): {}", differ.len(), list.join(" "));
            assert!(wav_frames > tap_frames, "{what}: loaded in {wav_frames} frames ({reference} {tap_frames}): not in real time?");
            runs(&mut m, &out, &what);
            eprintln!("{what}: same memory as {reference}; loaded in {wav_frames} frames ({:.1} s; {reference}: {tap_frames})", wav_frames as f64 / 50.0);
        }
    }
}

/// `needs_48k`: on a 16K the loader prints its message and stops before
/// loading anything; on a 48K it loads as usual.
#[test]
fn needs_48k_stops_on_a_16k() {
    let out = build_it("name = \"big\"\nsource = \"main.asm\"\nformats = [\"tap\"]\nentry = \"start\"\nneeds_48k = true\n");
    assert!(out.report.basic.starts_with("10 IF PEEK 23733<128 THEN PRINT \"This program needs 48K\": STOP\n"), "{}", out.report.basic);
    let m = Manifest::parse("name = \"big\"\nsource = \"main.asm\"\nformats = [\"tap\"]\nentry = \"start\"\n").unwrap();
    assert!(!m.needs_48k && m.formats == [Format::Tap]);
    let mut m = Machine::new(Model::Spectrum16k);
    m.set_options(Options { tape_sound: false, ..Default::default() });
    m.load_file("big.tap", out.file("big.tap").unwrap()).unwrap();
    for _ in 0..600 {
        m.run_frame();
    }
    let text = common::screen_text(&m).join("\n");
    assert!(text.contains("This program needs 48K"), "{text}");
    assert!(text.contains("STOP statement"), "{text}");
    let (mut m, _, _) = load(Model::Spectrum48k, &out, "big.tap", false);
    runs(&mut m, &out, "needs_48k on a 48K");
    // Bad values.
    for bad in ["wav_rate = 100", "wav_bits = 12", "formats = [\"mp3\"]"] {
        let e = Manifest::parse(&format!("name = \"x\"\nsource = \"main.asm\"\n{bad}\n")).unwrap_err();
        eprintln!("{bad}: {e}");
    }
}
