mod common;

use common::*;
use zx::{Key, LoadKind, Machine, Model, SnapshotFormat};

static HELLO_TAP: &[u8] = include_bytes!("data/hello.tap");

#[test]
fn boot_48k_and_16k() {
    for model in [Model::Spectrum48k, Model::Spectrum16k] {
        let m = boot(model);
        let text = screen_text(&m);
        assert!(
            text.iter().any(|l| l.contains("© 1982 Sinclair Research Ltd")),
            "{model:?} screen:\n{}",
            text.join("\n")
        );
    }
}

#[test]
fn boot_128k_family_menu() {
    for (model, needle) in [
        (Model::Spectrum128k, "Tape Loader"),
        (Model::SpectrumPlus2, "Tape Loader"),
        (Model::Pentagon128, "Tape Loader"),
        (Model::SpectrumPlus2A, "Loader"),
        (Model::SpectrumPlus3, "Loader"),
    ] {
        let mut m = Machine::new(model);
        let found = run_until(&mut m, 400, |m| screen_contains(m, needle));
        assert!(found.is_some(), "{model:?} screen:\n{}", screen_text(&m).join("\n"));
        eprintln!("{model:?}: menu after {} frames", found.unwrap());
    }
}

#[test]
fn print_2_plus_2() {
    let mut m = boot(Model::Spectrum48k);
    tap_keys(&mut m, &[Key::P]); // PRINT in K mode
    type_text(&mut m, "2+2\n");
    run_frames(&mut m, 10);
    let text = screen_text(&m);
    assert_eq!(text[0], "4", "screen:\n{}", text.join("\n"));
    assert!(text[23].starts_with("0 OK, 0:1"), "screen:\n{}", text.join("\n"));
}

#[test]
fn load_tap_with_traps_48k_and_128k() {
    for model in [Model::Spectrum48k, Model::Spectrum128k, Model::SpectrumPlus2A] {
        let mut m = Machine::new(model);
        let info = m.load_file("hello.tap", HELLO_TAP).unwrap();
        assert_eq!(info.kind, LoadKind::Tape);
        let ok = run_until(&mut m, 600, |m| screen_contains(m, "HELLO"));
        assert!(ok.is_some(), "{model:?} screen:\n{}", screen_text(&m).join("\n"));
    }
}

#[test]
fn load_tap_real_signal() {
    // No ROM trap: the ROM loader reads the pulses.
    let mut m = Machine::new(Model::Spectrum48k);
    let mut o = m.options().clone();
    o.tape_fast_load = false;
    m.set_options(o);
    m.load_file("hello.tap", HELLO_TAP).unwrap();
    let ok = run_until(&mut m, 50 * 120, |m| screen_contains(m, "HELLO"));
    assert!(ok.is_some(), "screen:\n{}", screen_text(&m).join("\n"));
    eprintln!("real-signal load took {} frames", ok.unwrap());
}

#[test]
fn accelerated_loading_is_exact() {
    let run = |accel: bool| {
        let mut m = Machine::new(Model::Spectrum48k);
        let mut o = m.options().clone();
        o.tape_fast_load = false;
        o.tape_accelerate = accel;
        m.set_options(o);
        m.load_file("hello.tap", HELLO_TAP).unwrap();
        let t0 = std::time::Instant::now();
        run_frames(&mut m, 800);
        let dt = t0.elapsed();
        (m, dt)
    };
    let (a, ta) = run(false);
    let (b, tb) = run(true);
    eprintln!("800 frames: plain {ta:?}, accelerated {tb:?}");
    assert_eq!(a.cpu(), b.cpu());
    assert!(a.framebuffer() == b.framebuffer());
    assert!((0..=0xFFFFu16).all(|x| a.peek(x) == b.peek(x)));
    assert!(screen_contains(&b, "HELLO"));
}

fn snapshot_continues_identically(model: Model, format: SnapshotFormat) {
    let mut a = Machine::new(model);
    a.load_file("hello.tap", HELLO_TAP).unwrap();
    run_until(&mut a, 600, |m| screen_contains(m, "HELLO")).expect("program runs");
    run_frames(&mut a, 37);
    let snap = a.save_snapshot(format).unwrap();
    let mut b = Machine::new(Model::Spectrum48k);
    b.load_file(&format!("x.{}", format.extension()), &snap).unwrap();
    assert_eq!(b.model(), model);
    for f in 0..100 {
        a.run_frame();
        b.run_frame();
        if format != SnapshotFormat::Sna {
            assert_eq!(a.cpu().pc, b.cpu().pc, "{model:?} {format:?} frame {f}");
        }
    }
    if format == SnapshotFormat::Sna {
        // .sna keeps neither the frame position nor the AY: just check
        // that the program carries on.
        assert!(screen_contains(&b, "HELLO"), "{model:?} {format:?}:\n{}", screen_text(&b).join("\n"));
    } else {
        assert!(a.framebuffer() == b.framebuffer(), "{model:?} {format:?}: frames differ");
    }
}

#[test]
fn snapshots_round_trip() {
    for model in [Model::Spectrum48k, Model::Spectrum128k, Model::SpectrumPlus3, Model::Pentagon128] {
        snapshot_continues_identically(model, SnapshotFormat::Szx);
        snapshot_continues_identically(model, SnapshotFormat::Z80);
    }
    snapshot_continues_identically(Model::Spectrum48k, SnapshotFormat::Sna);
    snapshot_continues_identically(Model::Spectrum128k, SnapshotFormat::Sna);
}

#[test]
fn state_round_trip_is_exact() {
    for model in [Model::Spectrum48k, Model::Spectrum128k] {
        let mut a = Machine::new(model);
        a.load_file("hello.tap", HELLO_TAP).unwrap();
        run_frames(&mut a, 300);
        let st = a.save_state();
        let mut b = Machine::new(Model::Spectrum16k);
        b.load_state(&st).unwrap();
        for _ in 0..50 {
            a.run_frame();
            b.run_frame();
            assert_eq!(a.cpu(), b.cpu());
        }
        assert!(a.framebuffer() == b.framebuffer());
    }
}

#[test]
fn audio_comes_out_at_the_right_rate() {
    let mut m = Machine::new(Model::Spectrum48k);
    m.set_sample_rate(48_000.0);
    let mut out = Vec::new();
    for _ in 0..500 {
        m.run_frame();
        m.take_audio(&mut out);
    }
    let seconds = 500.0 / Model::Spectrum48k.frame_hz();
    let expect = seconds * 48_000.0 * 2.0;
    assert!((out.len() as f64 - expect).abs() < 2.0 * 48_000.0 * 0.002, "{} vs {}", out.len(), expect);
}

/// Patrik Rak's z80test suite running on the emulated 48K (prints through
/// RST 0x10). Slow: cargo test --release -- --ignored
fn z80test(file: &str) {
    let data = std::fs::read(format!("{}/tests/data/z80test/{file}", env!("CARGO_MANIFEST_DIR"))).unwrap();
    let mut m = Machine::new(Model::Spectrum48k);
    m.load_file(file, &data).unwrap();
    let (out, finished) =
        capture_rst10(&mut m, 50 * 60 * 30, |s| s.contains("tests passed") || s.contains("tests failed"));
    eprintln!("{file}:\n{out}");
    assert!(finished, "{file} did not finish");
    assert!(out.contains("all tests passed"), "{file} failed");
}

#[test]
#[ignore]
fn z80test_full() {
    z80test("z80full.tap");
}

#[test]
#[ignore]
fn z80test_doc() {
    z80test("z80doc.tap");
}

#[test]
#[ignore]
fn z80test_flags() {
    z80test("z80flags.tap");
}

#[test]
#[ignore]
fn z80test_docflags() {
    z80test("z80docflags.tap");
}

#[test]
#[ignore]
fn z80test_ccf() {
    z80test("z80ccf.tap");
}

#[test]
#[ignore]
fn z80test_memptr() {
    z80test("z80memptr.tap");
}

#[test]
fn ay_tone_reaches_the_output() {
    let mut m = Machine::new(Model::Spectrum128k);
    run_frames(&mut m, 100);
    // R0/R1 = tone period 0x0FE (about 436 Hz), R7 = tone A only, R8 = 15.
    // DI: the 128K ROM's interrupt routine scans the keypad through the AY.
    let mut code = vec![0xF3];
    for (reg, val) in [(0u8, 0xFEu8), (1, 0x00), (7, 0x3E), (8, 0x0F)] {
        code.extend_from_slice(&[0x01, 0xFD, 0xFF, 0x3E, reg, 0xED, 0x79]); // LD BC,FFFD; LD A,reg; OUT (C),A
        code.extend_from_slice(&[0x06, 0xBF, 0x3E, val, 0xED, 0x79]); // LD B,BF; LD A,val; OUT (C),A
    }
    code.extend_from_slice(&[0x18, 0xFE]); // JR $
    for (i, b) in code.iter().enumerate() {
        m.poke(0x8000 + i as u16, *b);
    }
    m.cpu_mut().pc = 0x8000;
    m.set_sample_rate(48_000.0);
    let mut audio = Vec::new();
    m.take_audio(&mut audio); // discard the boot frames' sound
    audio.clear();
    for _ in 0..60 {
        m.run_frame();
        m.take_audio(&mut audio);
    }
    let left: Vec<f32> = audio.iter().step_by(2).copied().skip(9600).collect();
    if let Ok(path) = std::env::var("AY_DUMP") {
        let bytes: Vec<u8> = left.iter().flat_map(|v| v.to_le_bytes()).collect();
        std::fs::write(path, bytes).unwrap();
    }
    let rms = (left.iter().map(|s| s * s).sum::<f32>() / left.len() as f32).sqrt();
    // Count rising zero crossings: 436 Hz over the measured span.
    let crossings = left.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
    let seconds = left.len() as f32 / 48_000.0;
    let freq = crossings as f32 / seconds;
    eprintln!("AY tone: rms {rms:.3}, {freq:.1} Hz");
    assert!(rms > 0.05, "no AY output (rms {rms})");
    let expect = 1_773_450.0 / (16.0 * 254.0);
    assert!((freq - expect).abs() < 3.0, "{freq} Hz, expected {expect}");
}

#[test]
fn rzx_record_and_play_back() {
    for model in [Model::Spectrum48k, Model::Spectrum128k] {
        let mut a = Machine::new(model);
        run_frames(&mut a, 160);
        a.rzx_start_recording().unwrap();
        // Typing and a whole tape load go into the recording.
        a.load_file("hello.tap", HELLO_TAP).unwrap();
        run_until(&mut a, 3000, |m| screen_contains(m, "HELLO")).expect("loads while recording");
        run_frames(&mut a, 50);
        tap_keys(&mut a, &[Key::Space]);
        run_frames(&mut a, 20);
        let rzx = a.rzx_stop_recording().unwrap();
        let recorded_frames = rzx.len();

        let mut b = Machine::new(Model::Spectrum48k);
        let info = b.load_file("game.rzx", &rzx).unwrap();
        assert_eq!(info.kind, LoadKind::Recording);
        let mut n = 0;
        while b.rzx_status().is_some() {
            b.run_frame();
            n += 1;
            assert!(n < 10_000);
        }
        eprintln!("{model:?}: {n} frames played back from a {recorded_frames}-byte .rzx");
        assert_eq!(a.cpu(), b.cpu(), "{model:?}");
        assert!(a.framebuffer() == b.framebuffer(), "{model:?}");
        assert!((0..=0xFFFFu16).all(|x| a.peek(x) == b.peek(x)), "{model:?}");
    }
}

/// The +3 ROM drives the disk controller: FORMAT, SAVE, CAT, LOAD.
#[test]
fn plus3_disk_format_save_load() {
    // After a report the +3 editor swallows the first keys: clear it with
    // ENTER, then type the command.
    fn command(m: &mut Machine, text: &str) {
        tap_keys(m, &[Key::Enter]);
        run_frames(m, 25);
        type_text(m, text);
    }
    let mut m = Machine::new(Model::SpectrumPlus3);
    run_until(&mut m, 400, |m| screen_contains(m, "Loader")).expect("menu");
    m.disk_insert_blank(0).unwrap();
    // Menu: down to "+3 BASIC", ENTER.
    tap_keys(&mut m, &[Key::Caps, Key::N6]);
    tap_keys(&mut m, &[Key::Enter]);
    run_frames(&mut m, 50);
    type_text(&mut m, "format \"a:\"\n");
    let ok = run_until(&mut m, 50 * 60, |m| screen_contains(m, "0 OK"));
    assert!(ok.is_some(), "FORMAT:\n{}", screen_text(&m).join("\n"));
    command(&mut m, "10 print \"ferrite\"\n");
    run_frames(&mut m, 25);
    command(&mut m, "save \"test\"\n");
    let ok = run_until(&mut m, 50 * 20, |m| screen_contains(m, "0 OK"));
    assert!(ok.is_some(), "SAVE:\n{}", screen_text(&m).join("\n"));
    command(&mut m, "cat\n");
    let ok = run_until(&mut m, 50 * 20, |m| screen_contains(m, "TEST"));
    assert!(ok.is_some(), "CAT:\n{}", screen_text(&m).join("\n"));
    assert!(m.disk_status().unwrap()[0].modified);
    run_frames(&mut m, 50);
    // NEW on the +3 goes back to the menu: into +3 BASIC again.
    command(&mut m, "new\n");
    run_until(&mut m, 400, |m| screen_contains(m, "Loader")).expect("menu after NEW");
    tap_keys(&mut m, &[Key::Caps, Key::N6]);
    tap_keys(&mut m, &[Key::Enter]);
    run_frames(&mut m, 50);
    type_text(&mut m, "load \"test\"\n");
    let ok = run_until(&mut m, 50 * 20, |m| screen_contains(m, "0 OK"));
    assert!(ok.is_some(), "LOAD:\n{}", screen_text(&m).join("\n"));
    command(&mut m, "run\n");
    let ok = run_until(&mut m, 200, |m| screen_contains(m, "ferrite"));
    assert!(ok.is_some(), "RUN:\n{}", screen_text(&m).join("\n"));

    // The image, saved and reinserted into another +3, has the file.
    let image = m.disk_image(0).unwrap();
    let mut n = Machine::new(Model::SpectrumPlus3);
    run_until(&mut n, 400, |m| screen_contains(m, "Loader")).unwrap();
    n.disk_insert(0, "saved.dsk", &image).unwrap();
    tap_keys(&mut n, &[Key::Caps, Key::N6]);
    tap_keys(&mut n, &[Key::Enter]);
    run_frames(&mut n, 50);
    type_text(&mut n, "cat\n");
    let ok = run_until(&mut n, 50 * 20, |m| screen_contains(m, "TEST"));
    assert!(ok.is_some(), "CAT of saved image:\n{}", screen_text(&n).join("\n"));
}

/// Opening a .dsk (here one made by the +3 itself) switches to the +3 and
/// boots it through the menu's Loader, which runs the BASIC file "DISK".
/// Also in turbo mode, where the disk spins in CPU time.
#[test]
fn dsk_file_autoboots() {
    fn command(m: &mut Machine, text: &str) {
        tap_keys(m, &[Key::Enter]);
        run_frames(m, 25);
        type_text(m, text);
    }
    let mut m = Machine::new(Model::SpectrumPlus3);
    run_until(&mut m, 400, |m| screen_contains(m, "Loader")).expect("menu");
    m.disk_insert_blank(0).unwrap();
    tap_keys(&mut m, &[Key::Caps, Key::N6]);
    tap_keys(&mut m, &[Key::Enter]);
    run_frames(&mut m, 50);
    m.set_cpu_speed(16);
    type_text(&mut m, "format \"a:\"\n");
    let f = run_until(&mut m, 50 * 60, |m| screen_contains(m, "0 OK")).expect("FORMAT in turbo");
    eprintln!("FORMAT at 16x: {f} frames");
    m.set_cpu_speed(1);
    command(&mut m, "10 print \"booted from disk\"\n");
    run_frames(&mut m, 25);
    command(&mut m, "save \"disk\" line 10\n");
    run_until(&mut m, 50 * 20, |m| screen_contains(m, "0 OK")).expect("SAVE");
    let image = m.disk_image(0).unwrap();

    for speed in [1, 8] {
        let mut n = Machine::new(Model::Spectrum48k);
        n.set_cpu_speed(speed);
        let info = n.load_file("game.dsk", &image).unwrap();
        assert_eq!(info.kind, LoadKind::Disk);
        assert_eq!(info.model_changed, Some(Model::SpectrumPlus3));
        let f = run_until(&mut n, 50 * 60, |m| screen_contains(m, "booted from disk"));
        assert!(f.is_some(), "speed {speed}:\n{}", screen_text(&n).join("\n"));
        eprintln!("booted at speed {speed} after {} frames", f.unwrap());
    }
}

#[test]
fn custom_rom_replaces_and_restores() {
    // A tiny "cartridge": fill the screen attributes with red paper, halt.
    let mut rom = vec![0u8; 0x4000];
    let code = [0x21, 0x00, 0x58, 0x11, 0x01, 0x58, 0x01, 0xFF, 0x02, 0x36, 0x10, 0xED, 0xB0, 0x76];
    rom[..code.len()].copy_from_slice(&code);
    let mut m = Machine::new(Model::Spectrum128k);
    let info = m.load_file("cart.rom", &rom).unwrap();
    assert_eq!(info.kind, LoadKind::Rom);
    assert_eq!(m.model(), Model::Spectrum48k);
    run_frames(&mut m, 5);
    assert!((0x5800..0x5B00).all(|a| m.peek(a) == 0x10));
    m.reset(false);
    assert_eq!(m.peek(0), 0x21, "custom ROM survives a reset");
    m.remove_custom_rom();
    let m2 = boot(Model::Spectrum48k);
    assert_eq!(m.peek(0), m2.peek(0));
    assert!(m.has_custom_rom() == false);
}

// ------------------------------------------------------------ debugger

fn debug_machine() -> Machine {
    // 8000: LD HL,$4000 / LD (HL),$FF / CALL 8010 / OUT ($FE),A / JR $
    // 8010: LD A,5 / RET
    let mut m = Machine::new(Model::Spectrum48k);
    run_frames(&mut m, 100);
    let code = [0x21, 0x00, 0x40, 0x36, 0xFF, 0xCD, 0x10, 0x80, 0xD3, 0xFE, 0x18, 0xFE];
    for (i, b) in code.iter().enumerate() {
        m.poke(0x8000 + i as u16, *b);
    }
    for (i, b) in [0x3E, 0x05, 0xC9].iter().enumerate() {
        m.poke(0x8010 + i as u16, *b);
    }
    m.cpu_mut().pc = 0x8000;
    m.cpu_mut().iff1 = false;
    m
}

fn run_until_stop(m: &mut Machine) -> zx::StopReason {
    for _ in 0..10 {
        if m.run_frame().breakpoint {
            return m.stop_reason().unwrap();
        }
    }
    panic!("did not stop");
}

#[test]
fn debugger_watchpoints_conditions_steps() {
    use zx::{StopReason, WatchKind, Watchpoint};
    // Memory write watchpoint.
    let mut m = debug_machine();
    m.set_watchpoints(&[Watchpoint::memory(WatchKind::Write, 0x4000, 0x4000)]);
    assert_eq!(run_until_stop(&mut m), StopReason::Watch { kind: WatchKind::Write, address: 0x4000, value: 0xFF, pc: 0x8003 });
    // Port watchpoint (any even port).
    m.set_watchpoints(&[Watchpoint::port(WatchKind::Out, 0x00FE, 0x0001)]);
    assert!(matches!(run_until_stop(&mut m), StopReason::Watch { kind: WatchKind::Out, pc: 0x8008, .. }));
    m.set_watchpoints(&[]);

    // Conditional breakpoint: only when A == 5.
    let mut m = debug_machine();
    m.set_breakpoints(&[0x8008]);
    m.set_breakpoint_condition(0x8008, Some("A == 6")).unwrap();
    m.run_frame();
    m.run_frame();
    assert!(m.stop_reason().is_none(), "condition false: no stop");
    let mut m = debug_machine();
    m.set_breakpoints(&[0x8008]);
    m.set_breakpoint_condition(0x8008, Some("A == 5 && (HL) == $FF")).unwrap();
    assert_eq!(run_until_stop(&mut m), StopReason::Breakpoint { pc: 0x8008 });

    // Step over a CALL, then step out of the subroutine.
    let mut m = debug_machine();
    m.set_breakpoints(&[0x8005]);
    run_until_stop(&mut m);
    m.set_breakpoints(&[]);
    assert!(m.step_over());
    assert_eq!(run_until_stop(&mut m), StopReason::Step { pc: 0x8008 });
    assert_eq!(m.cpu().a(), 5);
    let mut m = debug_machine();
    m.set_breakpoints(&[0x8010]);
    run_until_stop(&mut m);
    m.set_breakpoints(&[]);
    m.step_out();
    assert_eq!(run_until_stop(&mut m), StopReason::Step { pc: 0x8008 });

    // Trace and profile.
    let mut m = debug_machine();
    m.set_trace(16);
    m.set_profiling(true);
    m.run_frame();
    let tr = m.trace();
    assert_eq!(tr.len(), 16);
    assert!(tr.iter().all(|e| e.pc == 0x800A), "ends in JR $");
    assert!(m.profile().unwrap()[0x800A] > 60_000);

    // Stepping backwards: replay from a state to one instruction earlier.
    let mut m = debug_machine();
    let state = m.save_state();
    let start = m.instruction_count();
    m.run_instructions(5);
    let pc5 = m.cpu().pc;
    m.run_instructions(1);
    m.load_state(&state).unwrap();
    let skip = 5;
    m.run_instructions(skip);
    assert_eq!(m.cpu().pc, pc5);
    assert!(m.instruction_count() >= start);
}

#[test]
fn turbosound_second_chip_and_dacs() {
    let mut m = Machine::new(Model::Spectrum128k);
    let mut o = m.options().clone();
    o.turbosound = true;
    o.covox = true;
    m.set_options(o);
    run_frames(&mut m, 100);
    // DI; select chip 1 (FE), R8 = 15 on it; chip 0 untouched; Covox writes.
    let code = [
        0xF3, 0x01, 0xFD, 0xFF, 0x3E, 0xFE, 0xED, 0x79, // LD BC,FFFD; LD A,FE; OUT (C),A
        0x3E, 0x08, 0xED, 0x79, 0x06, 0xBF, 0x3E, 0x0F, 0xED, 0x79, // R8=15
        0x3E, 0xC0, 0xD3, 0xFB, // Covox
        0x18, 0xFE,
    ];
    for (i, b) in code.iter().enumerate() {
        m.poke(0x8000 + i as u16, *b);
    }
    m.cpu_mut().pc = 0x8000;
    run_frames(&mut m, 2);
    assert_eq!(m.ay2_registers().unwrap()[8], 15);
    assert_eq!(m.ay_registers().unwrap()[8], 0);
}

#[test]
fn timex_tc2048_modes() {
    let mut m = Machine::new(Model::TimexTc2048);
    run_frames(&mut m, 200);
    assert_eq!(m.framebuffer_size(), (704, 296));
    assert_eq!(m.framebuffer().len(), 704 * 296);
    let text = screen_text(&m).join("\n");
    assert!(text.contains("19"), "boot screen:\n{text}");
    // Hi-res: OUT (FF),6 + ink 1 (blue) -> paper yellow; a pattern at
    // 0x4000 (first 8 pixels) and 0x6000 (next 8).
    let code = [0xF3, 0x3E, 0x0E, 0xD3, 0xFF, 0x18, 0xFE]; // DI; LD A,$0E; OUT ($FF),A; JR $
    for (i, b) in code.iter().enumerate() {
        m.poke(0x8000 + i as u16, *b);
    }
    m.poke(0x4000, 0xF0);
    m.poke(0x6000, 0x0F);
    m.cpu_mut().pc = 0x8000;
    run_frames(&mut m, 2);
    let fb = m.framebuffer();
    let row = 48 * 704 + 96; // first paper line, first paper pixel (48 * 2)
    let ink = 0xFF00_00D7; // blue
    let paper = 0xFFD7_D700; // yellow
    let got: Vec<u32> = fb[row..row + 16].to_vec();
    let want: Vec<u32> = (0..16).map(|i| if (0xF00F >> (15 - i)) & 1 == 1 { ink } else { paper }).collect();
    assert_eq!(got, want);
    assert_eq!(fb[10 * 704], paper, "border takes the hi-res paper colour");
    // Interrupts disabled by bit 6.
    let mut m = Machine::new(Model::TimexTc2048);
    run_frames(&mut m, 200);
    let code = [0x3E, 0x40, 0xD3, 0xFF, 0xFB, 0x18, 0xFE]; // OUT ($FF),$40; EI; JR $
    for (i, b) in code.iter().enumerate() {
        m.poke(0x8000 + i as u16, *b);
    }
    m.cpu_mut().pc = 0x8000;
    run_frames(&mut m, 5);
    assert!((0x8005..=0x8006).contains(&m.cpu().pc), "no interrupt taken: pc={:04X}", m.cpu().pc);
}

#[test]
fn frame_usage_meter() {
    // 48K BASIC idle: the ROM's interrupt routine runs, then HALT... the
    // editor actually loops; a program that HALTs right away is mostly idle.
    let mut m = Machine::new(Model::Spectrum48k);
    run_frames(&mut m, 100);
    // 8000: EI / HALT / JR 8000 -> idle except the interrupt routine.
    for (i, b) in [0xFB, 0x76, 0x18, 0xFC].iter().enumerate() {
        m.poke(0x8000 + i as u16, *b);
    }
    m.cpu_mut().pc = 0x8000;
    m.set_frame_usage(true);
    run_frames(&mut m, 3);
    let u = m.frame_usage().unwrap().clone();
    eprintln!("idle: busy {} halted {} contention {} of {}", u.busy, u.halted, u.contention, u.total);
    assert!(u.halted > u.total * 9 / 10);
    assert!(u.busy < u.total / 10);
    assert_eq!(u.busy_per_line.len(), 312);
    assert!(u.busy_per_line[0] > 0, "the interrupt routine runs on the first lines");
    // A busy loop in contended memory: all busy, lots of contention.
    let mut m = Machine::new(Model::Spectrum48k);
    run_frames(&mut m, 100);
    for (i, b) in [0xF3, 0x00, 0x00, 0x18, 0xFC].iter().enumerate() {
        m.poke(0x6000 + i as u16, *b);
    }
    m.cpu_mut().pc = 0x6000;
    m.set_frame_usage(true);
    run_frames(&mut m, 3);
    let u = m.frame_usage().unwrap();
    eprintln!("busy loop in 0x6000: busy {} halted {} contention {}", u.busy, u.halted, u.contention);
    assert_eq!(u.halted, 0);
    assert!(u.contention > 5_000);
}

#[test]
fn state_keeps_instruction_count_and_access_map() {
    let mut m = boot(Model::Spectrum48k);
    let st = m.save_state();
    let n = m.instruction_count();
    run_frames(&mut m, 10);
    m.load_state(&st).unwrap();
    assert_eq!(m.instruction_count(), n);
    m.set_access_tracking(true);
    run_frames(&mut m, 2);
    let map = m.take_access_map();
    assert_eq!(map.len(), 65536);
    assert!(map[0x0038] & 4 != 0, "the ROM interrupt routine executes");
    assert!(map[0x5C78] & 2 != 0, "FRAMES is written");
    m.poke_ram_bank(0, 0x10, 0xAB);
    assert_eq!(m.peek(0xC010), 0xAB);
}

/// S6: a model change (a 128K game's Build & Run on a 48K) keeps the
/// access map on (the Memory budget's writes since load).
#[test]
fn model_change_keeps_the_access_map() {
    let mut m = boot(Model::Spectrum48k);
    m.set_access_tracking(true);
    m.set_model(Model::Spectrum128k);
    // (The 128K ROM's start-up waits about 10 frames before it writes.)
    run_frames(&mut m, 30);
    let map = m.take_access_map();
    assert_eq!(map.len(), 65536);
    assert!(map.iter().any(|a| a & 2 != 0), "writes recorded");
    // And a 128K state loaded into a 48K (a snapshot's Build & Run).
    let mut m = boot(Model::Spectrum48k);
    m.set_access_tracking(true);
    let st = boot(Model::Spectrum128k).save_state();
    m.load_state(&st).unwrap();
    run_frames(&mut m, 30);
    let map = m.take_access_map();
    assert!(map.iter().any(|a| a & 2 != 0), "writes recorded after a state: {}", map.len());
}

#[test]
fn state_keeps_timex_and_turbosound() {
    let mut m = Machine::new(Model::TimexTc2048);
    let mut o = m.options().clone();
    o.turbosound = true;
    o.ay_on_48k = true;
    m.set_options(o.clone());
    run_frames(&mut m, 100);
    // OUT ($FF),$06 (hi-res); select AY 1 and write R8 = 9 on it.
    let code = [
        0xF3, 0x3E, 0x06, 0xD3, 0xFF, 0x01, 0xFD, 0xFF, 0x3E, 0xFE, 0xED, 0x79, 0x3E, 0x08, 0xED, 0x79,
        0x06, 0xBF, 0x3E, 0x09, 0xED, 0x79, 0x18, 0xFE,
    ];
    for (i, b) in code.iter().enumerate() {
        m.poke(0x8000 + i as u16, *b);
    }
    m.cpu_mut().pc = 0x8000;
    run_frames(&mut m, 2);
    let st = m.save_state();
    let mut n = Machine::new(Model::TimexTc2048);
    n.set_options(o);
    n.load_state(&st).unwrap();
    assert_eq!(n.ay2_registers().unwrap()[8], 9);
    run_frames(&mut m, 3);
    run_frames(&mut n, 3);
    assert!(m.framebuffer() == n.framebuffer(), "hi-res mode restored");
}

#[test]
fn turbo_one_interrupt_per_frame_and_breakpoints_every_time() {
    // At 1024x the auto-typed LOAD "" must not repeat keys.
    let mut m = Machine::new(Model::Spectrum48k);
    m.set_cpu_speed(1024);
    m.load_file("hello.tap", HELLO_TAP).unwrap();
    let f = run_until(&mut m, 2000, |m| screen_contains(m, "HELLO"));
    assert!(f.is_some(), "at 1024x:\n{}", screen_text(&m).join("\n"));
    // FRAMES advances by one per frame, whatever the speed.
    let frames = |m: &Machine| m.peek(23672) as u32 | (m.peek(23673) as u32) << 8;
    let a = frames(&m);
    run_frames(&mut m, 10);
    assert_eq!(frames(&m).wrapping_sub(a), 10);
    // A breakpoint hit repeatedly in turbo stops every time.
    let mut m = boot(Model::Spectrum48k);
    m.set_cpu_speed(64);
    m.set_breakpoints(&[0x0038]);
    let mut hits = 0;
    for _ in 0..20 {
        if m.run_frame().breakpoint {
            hits += 1;
        }
    }
    assert!(hits >= 10, "the IM1 routine breakpoint hit {hits} times in 20 runs");
}

/// A breakpoint on a trapped ROM routine (LD-BYTES at 0x0556) stops at every
/// call, and resuming from it still loads the block through the trap (at
/// 1x and in turbo): the debugger's "step off this breakpoint" flag must be
/// used up by the trap, not left for a later visit.
#[test]
fn breakpoint_on_trapped_rom_routine() {
    for speed in [1u32, 16] {
        // Hit, resume, hit again: both LD-BYTES calls of hello.tap stop, and
        // every block comes through the trap (the second call comes at once,
        // not after the header's 5 s of signal).
        let mut m = Machine::new(Model::Spectrum48k);
        m.set_cpu_speed(speed);
        m.load_file("hello.tap", HELLO_TAP).unwrap();
        m.set_breakpoints(&[0x0556]);
        let mut stops = 0;
        let mut last = None;
        for f in 0..600 {
            if m.run_frame().breakpoint {
                stops += 1;
                assert_eq!(m.cpu().pc, 0x0556);
                if let Some(l) = last {
                    assert!(f - l < 5, "at {speed}x: the block before stop {stops} was not trapped");
                }
                last = Some(f);
            }
        }
        assert_eq!(stops, 2, "at {speed}x");
        assert!(screen_contains(&m, "HELLO"), "at {speed}x:\n{}", screen_text(&m).join("\n"));

        // Breakpoints cleared while standing on one, then set again: the
        // next call still stops (the flag is not left over for it). (At 1x:
        // a turbo frame runs both calls.)
        if speed != 1 {
            continue;
        }
        let mut m = Machine::new(Model::Spectrum48k);
        m.set_cpu_speed(speed);
        m.load_file("hello.tap", HELLO_TAP).unwrap();
        m.set_breakpoints(&[0x0556]);
        let first = run_until(&mut m, 600, |m| m.stop_reason().is_some());
        assert!(first.is_some(), "at {speed}x: no first stop");
        m.set_breakpoints(&[]);
        m.run_frame(); // the header block goes through the trap
        m.set_breakpoints(&[0x0556]);
        let mut second = false;
        for _ in 0..600 {
            if m.run_frame().breakpoint {
                second = true;
                break;
            }
        }
        assert!(second, "at {speed}x: the second LD-BYTES call did not stop");
    }
}

#[test]
fn input_probe_reports_rows_and_joystick_ports() {
    use zx::InputProbe;
    let mut m = boot(Model::Spectrum48k);
    // 48K BASIC's keyboard scan reads every half-row.
    m.reset_input_probe();
    run_frames(&mut m, 5);
    let p = m.input_probe();
    assert_eq!(p.rows, 0xFF, "{p:?}");
    assert!(p.keyboard_reads > 0 && !p.kempston && !p.fuller, "{p:?}");
    // A program reading only Q-T (0xFBFE) and the Kempston port.
    let code = [
        0xF3, // DI
        0x01, 0xFE, 0xFB, 0xED, 0x78, // LD BC,$FBFE : IN A,(C)
        0xDB, 0x1F, // IN A,($1F)
        0x18, 0xF7, // JR back to the LD BC
    ];
    for (i, b) in code.iter().enumerate() {
        m.poke(0x8000 + i as u16, *b);
    }
    m.cpu_mut().pc = 0x8000;
    run_frames(&mut m, 1);
    m.reset_input_probe();
    run_frames(&mut m, 2);
    assert_eq!(m.input_probe(), InputProbe { rows: 1 << 2, keyboard_reads: m.input_probe().keyboard_reads, kempston: true, fuller: false });
}

/// Sidewize-style raster wait: poll the floating bus through port 0x40FF
/// (`LD A,$40 : IN A,($FF)`) until it reads 0x40, the bright-black
/// attribute of a band of 8 lines. The port's contention lets this read see
/// only the second attribute byte of each 8 T-state group (or 0xFF), never
/// a bitmap byte: here every bitmap byte is 0x40 too, and the wait still
/// ends inside the band. Through 0x00FF the same loop stops on a bitmap
/// byte at the top of the paper instead.
#[test]
fn floating_bus_raster_wait_through_port_40ff() {
    for (model, first_pixel, line_len) in [(Model::Spectrum48k, 14336u32, 224u32), (Model::Spectrum128k, 14362, 228)] {
        for (high, band) in [(0x40u8, 96..104u32), (0x00, 0..8)] {
            for lead in 0..8u16 {
                let mut m = Machine::new(model);
                run_frames(&mut m, 3);
                for a in 0x4000..0x5800 {
                    m.poke(a, 0x40);
                }
                for a in 0x5800..0x5B00u16 {
                    m.poke(a, if (a - 0x5800) / 32 == 12 { 0x40 } else { 0x07 });
                }
                // DI, `lead` NOPs, then:
                // l: LD A,high : IN A,($FF) : CP $40 : JP NZ,l : JR $
                let l = 0x8001 + lead;
                let mut code = vec![0xF3];
                code.extend(std::iter::repeat_n(0x00, lead as usize));
                code.extend([0x3E, high, 0xDB, 0xFF, 0xFE, 0x40, 0xC2, l as u8, (l >> 8) as u8, 0x18, 0xFE]);
                for (i, b) in code.iter().enumerate() {
                    m.poke(0x8000 + i as u16, *b);
                }
                // Start at the top of a frame, well before the paper.
                let f = m.frame_count();
                while m.frame_count() == f {
                    m.step_instruction();
                }
                m.cpu_mut().pc = 0x8000;
                let done = l + 9;
                let f = m.frame_count();
                while m.cpu().pc != done && m.frame_count() == f {
                    m.step_instruction();
                }
                let what = format!("{model:?} port {high:02X}FF after {lead} NOPs");
                assert_eq!(m.cpu().pc, done, "{what}: no match within the frame");
                // The IN read the bus 18 T-states (its last T-state, CP n
                // and JP) before the loop exits.
                let read = m.frame_tstate() - 18;
                let line = read.checked_sub(first_pixel).map(|r| r / line_len);
                assert!(line.is_some_and(|l| band.contains(&l)), "{what}: matched at T-state {read}, line {line:?}");
            }
        }
    }
}
