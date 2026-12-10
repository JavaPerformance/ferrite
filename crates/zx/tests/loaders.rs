//! Tape loading situations found by the real-software compatibility sweep
//! (tools/compat), rebuilt synthetically: tapes made here, custom loaders
//! assembled by hand.
mod common;
use common::*;
use zx::{Machine, Model, Tape128Mode, TapeStart, TapeStartReason};

/// A TZX file builder.
struct Tzx(Vec<u8>);

impl Tzx {
    fn new() -> Tzx {
        Tzx(b"ZXTape!\x1a\x01\x14".to_vec())
    }

    /// Standard speed data block (0x10): flag, data, checksum.
    fn standard(mut self, flag: u8, data: &[u8], pause_ms: u16) -> Tzx {
        let mut block = vec![flag];
        block.extend_from_slice(data);
        block.push(data.iter().fold(flag, |a, b| a ^ b));
        self.0.push(0x10);
        self.0.extend_from_slice(&pause_ms.to_le_bytes());
        self.0.extend_from_slice(&(block.len() as u16).to_le_bytes());
        self.0.extend_from_slice(&block);
        self
    }

    /// A ROM header block for a file of `kind` (0 program, 3 code).
    fn header(self, kind: u8, name: &str, len: u16, p1: u16, p2: u16) -> Tzx {
        let mut h = vec![kind];
        let mut n = name.as_bytes().to_vec();
        n.resize(10, b' ');
        h.extend_from_slice(&n);
        h.extend_from_slice(&len.to_le_bytes());
        h.extend_from_slice(&p1.to_le_bytes());
        h.extend_from_slice(&p2.to_le_bytes());
        self.standard(0x00, &h, 1000)
    }

    /// Turbo data block (0x11): flag, data, checksum with these timings.
    #[allow(clippy::too_many_arguments)]
    fn turbo(mut self, pilot: u16, pilot_count: u16, zero: u16, one: u16, flag: u8, data: &[u8], pause_ms: u16) -> Tzx {
        let mut block = vec![flag];
        block.extend_from_slice(data);
        block.push(data.iter().fold(flag, |a, b| a ^ b));
        self.0.push(0x11);
        for v in [pilot, 667, 735, zero, one, pilot_count] {
            self.0.extend_from_slice(&v.to_le_bytes());
        }
        self.0.push(8);
        self.0.extend_from_slice(&pause_ms.to_le_bytes());
        self.0.extend_from_slice(&(block.len() as u32).to_le_bytes()[..3]);
        self.0.extend_from_slice(&block);
        self
    }

    /// "Stop the tape" (pause 0).
    fn stop(mut self) -> Tzx {
        self.0.extend_from_slice(&[0x20, 0, 0]);
        self
    }
}

/// 10 LOAD ""CODE : RANDOMIZE USR 32768
fn basic_loader() -> Vec<u8> {
    let mut line = vec![0xEF, b'"', b'"', 0xAF, b':', 0xF9, 0xC0];
    line.extend_from_slice(b"32768");
    line.extend_from_slice(&[0x0E, 0, 0, 0x00, 0x80, 0, 0x0D]);
    let mut prog = vec![0x00, 0x0A];
    prog.extend_from_slice(&(line.len() as u16).to_le_bytes());
    prog.extend_from_slice(&line);
    prog
}

/// Machine code at 0x8000: load `len` bytes (flag 0xFF) to 0xC000 with
/// the ROM's edge loop entered at 0x0562, past LD-BYTES' first
/// instructions (so the LD-BYTES trap does not see it, as with custom
/// loaders); then store the carry flag (1 = loaded) at 0x7FF0 and read the
/// keyboard every few thousand T-states.
fn custom_loader(len: u16) -> Vec<u8> {
    custom_loader_with_delay(len, 0)
}

/// The same, first spending about `delay` x 0.49 s (as a loader that
/// decrypts itself does) before it reads the tape.
fn custom_loader_with_delay(len: u16, delay: u8) -> Vec<u8> {
    let mut c = vec![
        0xF3, // DI
        0xDD, 0x21, 0x00, 0xC0, // LD IX,C000
        0x11, len as u8, (len >> 8) as u8, // LD DE,len
        0x3E, 0xFF, // LD A,FF
        0x37, // SCF
        0xCD, 0x00, 0x00, // CALL stub (patched)
        0x3E, 0x00, // LD A,0
        0x17, // RLA (carry -> bit 0)
        0x32, 0xF0, 0x7F, // LD (7FF0),A
        // Read the keyboard now and then, as a game does.
        0x3E, 0x7F, // LD A,7F
        0xDB, 0xFE, // IN A,(FE)
        0x06, 0x00, // LD B,0
        0x10, 0xFE, // DJNZ $ (3.3k T)
        0x18, 0xF6, // JR LD A,7F
    ];
    let stub = 0x8000 + c.len() as u16;
    c[12] = stub as u8;
    c[13] = (stub >> 8) as u8;
    c.extend_from_slice(&[
        0x14, // INC D
        0x08, // EX AF,AF'
        0x15, // DEC D
    ]);
    if delay > 0 {
        c.extend_from_slice(&[
            0x0E, delay, // LD C,delay
            0x21, 0x00, 0x00, // outer: LD HL,0
            0x2B, // inner: DEC HL
            0x7C, // LD A,H
            0xB5, // OR L
            0x20, 0xFB, // JR NZ,inner (26 T x 65536)
            0x0D, // DEC C
            0x20, 0xF5, // JR NZ,outer
        ]);
    }
    c.extend_from_slice(&[
        0xF3, // DI
        0x3E, 0x0F, // LD A,0F
        0xD3, 0xFE, // OUT (FE),A
        0x21, 0x3F, 0x05, // LD HL,053F (SA/LD-RET)
        0xE5, // PUSH HL
        0xC3, 0x62, 0x05, // JP 0562
    ]);
    c
}

/// BASIC loader, CODE loader, a stop point, then the data the code loads
/// itself, 3 s of silence and a block nobody loads (the next level).
fn custom_loader_tape(payload: &[u8]) -> Vec<u8> {
    loader_blocks(payload.len()).stop().standard(0xFF, payload, 3000).standard(0xFF, &[0x55; 2000], 1000).0
}

fn loader_blocks(payload_len: usize) -> Tzx {
    let basic = basic_loader();
    let code = custom_loader(payload_len as u16);
    Tzx::new()
        .header(0, "loader", basic.len() as u16, 10, basic.len() as u16)
        .standard(0xFF, &basic, 1000)
        .header(3, "code", code.len() as u16, 0x8000, 0x8000)
        .standard(0xFF, &code, 1000)
}

fn payload() -> Vec<u8> {
    (0..3000u32).map(|i| (i * 7 + i / 13) as u8).collect()
}

/// Load the custom-loader tape; returns the machine once the loader has
/// its block (or panics).
fn load_custom(fast: bool, speed: u32) -> Machine {
    let payload = payload();
    let mut m = Machine::new(Model::Spectrum48k);
    let mut o = m.options().clone();
    o.tape_fast_load = fast;
    m.set_options(o);
    m.set_cpu_speed(speed);
    m.load_file("custom.tzx", &custom_loader_tape(&payload)).unwrap();
    let done = run_until(&mut m, 50 * 120, |m| m.peek(0x7FF0) == 1 && m.peek(0x8000) == 0xF3);
    assert!(
        done.is_some(),
        "fast load {fast}, x{speed}: the custom loader never got its block (tape {:?}, pc {:04X})",
        m.tape_summary(),
        m.cpu().pc
    );
    assert!((0..payload.len()).all(|i| m.peek(0xC000 + i as u16) == payload[i]), "fast {fast} x{speed}");
    eprintln!("fast load {fast}, x{speed}: loaded after {} frames", done.unwrap());
    m
}

/// A loader the ROM traps do not see (it enters the ROM's edge loop past
/// LD-BYTES, as custom loaders run their own) starts the stopped tape
/// through loader detection — also in turbo mode, where the fast engine
/// runs the CPU and used to skip loader detection, so the loader waited
/// for ever. The tape is stopped there by the TZX stop block (fast loading
/// off) or by the trap that loaded the block before (fast loading on).
#[test]
fn custom_loader_starts_the_stopped_tape_in_turbo_too() {
    for fast in [true, false] {
        for speed in [1, 8, 64] {
            load_custom(fast, speed);
        }
    }
}

/// Once the custom loader is done and the program only reads the keyboard,
/// auto-play stops the tape in the silence after the block, before the next
/// level's block; at every speed. Two things kept it running: in turbo mode
/// loader detection did not run at all, and when the tape's stop block and
/// the restart by loader detection fell in one frame (fast loading off),
/// the tape was no longer seen as started by auto-play, which only stops
/// what it started.
#[test]
fn tape_stops_once_the_custom_loader_is_done() {
    for speed in [1, 8, 64] {
        for fast in [false, true] {
            let mut m = load_custom(fast, speed);
            run_frames(&mut m, 200);
            let st = m.tape_summary().unwrap();
            assert!(!st.playing && st.current == 5, "fast {fast} x{speed}: {st:?}");
        }
    }
}

/// The custom loader's block is the last of the tape and has no pause
/// (Exolon, Cybernoid, Nebulus: Hewson's loader at 64512): its last pulse
/// is low, and the edge that ends it is what lets the loader time the last
/// bit. The tape used to stop there and a stopped tape reads low, so that
/// edge never came: the loader failed on the checksum. The end of the tape
/// now finishes the pulse with 1 ms high (TZX's rule for pauses).
#[test]
fn last_block_without_pause_loads_to_its_last_bit() {
    let payload = payload();
    let tape = loader_blocks(payload.len()).standard(0xFF, &payload, 0).0;
    for fast in [true, false] {
        let mut m = Machine::new(Model::Spectrum48k);
        let mut o = m.options().clone();
        o.tape_fast_load = fast;
        m.set_options(o);
        m.load_file("last.tzx", &tape).unwrap();
        // Back from the ROM routine: in the keyboard loop after the CALL.
        let done = run_until(&mut m, 50 * 120, |m| m.peek(0x8000) == 0xF3 && (0x8014..0x801E).contains(&m.cpu().pc));
        assert!(done.is_some(), "fast {fast}: the loader did not return (pc {:04X})", m.cpu().pc);
        assert_eq!(m.peek(0x7FF0), 1, "fast {fast}: the last block failed to load (checksum)");
        assert!((0..payload.len()).all(|i| m.peek(0xC000 + i as u16) == payload[i]));
    }
}

/// A custom loader that first spends 2 s decrypting itself (SpeedLock 7:
/// Target: Renegade, RoboCop, Myth, Where Time Stood Still...) after the
/// trap has loaded it, then reads a block whose pilot tone lasts 1.5 s; on
/// the tape a 3 s pause comes before that block. The trap used to skip that
/// pause along with the block and start the tape at once, so the pilot was
/// over before the loader listened: now the pause plays.
#[test]
fn pause_after_a_trapped_block_is_played_for_the_custom_loader() {
    let payload = payload();
    let basic = basic_loader();
    let code = custom_loader_with_delay(payload.len() as u16, 4);
    // Bits at 700/1400 T: the ROM routine reads them, the trap does not.
    let tape = Tzx::new()
        .header(0, "loader", basic.len() as u16, 10, basic.len() as u16)
        .standard(0xFF, &basic, 1000)
        .header(3, "code", code.len() as u16, 0x8000, 0x8000)
        .standard(0xFF, &code, 3000)
        .turbo(2168, 2500, 700, 1400, 0xFF, &payload, 1000)
        .0;
    for fast in [true, false] {
        let mut m = Machine::new(Model::Spectrum48k);
        let mut o = m.options().clone();
        o.tape_fast_load = fast;
        m.set_options(o);
        m.load_file("pause.tzx", &tape).unwrap();
        let done = run_until(&mut m, 50 * 60, |m| m.peek(0x8000) == 0xF3 && (0x8014..0x801E).contains(&m.cpu().pc));
        assert!(done.is_some(), "fast {fast}: the loader never got its block (pc {:04X}, tape {:?})", m.cpu().pc, m.tape_summary());
        assert_eq!(m.peek(0x7FF0), 1, "fast {fast}: load error");
        assert!((0..payload.len()).all(|i| m.peek(0xC000 + i as u16) == payload[i]));
    }
}

/// A tape that starts with a CODE file ("Bytes:" header, as Maziacs,
/// Galaxians, Phoenix... do) is loaded with LOAD "" CODE: LOAD "" skips
/// such a header and waits for a program for ever. On the 128K models the
/// menu's tape loader cannot do that: 128 BASIC (+3 BASIC) is chosen and
/// the command typed.
#[test]
fn tape_starting_with_code_is_loaded_with_load_code() {
    let data: Vec<u8> = (0..2000u32).map(|i| (i * 13 + 7) as u8).collect();
    let tape = Tzx::new().header(3, "game", data.len() as u16, 0x8000, 0x8000).standard(0xFF, &data, 1000).0;
    for model in [Model::Spectrum48k, Model::Spectrum16k, Model::Spectrum128k, Model::SpectrumPlus2, Model::SpectrumPlus2A, Model::SpectrumPlus3, Model::Pentagon128] {
        let addr = if model == Model::Spectrum16k { 0x6000 } else { 0x8000 };
        let tape = if model == Model::Spectrum16k {
            Tzx::new().header(3, "game", 1000, addr, 0x8000).standard(0xFF, &data[..1000], 1000).0
        } else {
            tape.clone()
        };
        let mut m = Machine::new(model);
        m.load_file("code.tzx", &tape).unwrap();
        let len = if model == Model::Spectrum16k { 1000 } else { data.len() };
        let ok = run_until(&mut m, 50 * 30, |m| (0..len).all(|i| m.peek(addr + i as u16) == data[i]));
        assert!(ok.is_some(), "{model:?}: the CODE block was not loaded:\n{}", screen_text(&m).join("\n"));
    }
}

/// A .zip with one stored member per file (no compression).
fn zip(members: &[(&str, &[u8])]) -> Vec<u8> {
    fn crc32(d: &[u8]) -> u32 {
        let mut c = !0u32;
        for &b in d {
            c ^= b as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 { (c >> 1) ^ 0xEDB8_8320 } else { c >> 1 };
            }
        }
        !c
    }
    let mut z = Vec::new();
    let mut central = Vec::new();
    for (name, data) in members {
        let (crc, n, len) = (crc32(data), name.len() as u16, data.len() as u32);
        let local = z.len() as u32;
        z.extend_from_slice(b"PK\x03\x04\x14\x00\x00\x00\x00\x00\x00\x00\x00\x00");
        z.extend_from_slice(&crc.to_le_bytes());
        z.extend_from_slice(&len.to_le_bytes());
        z.extend_from_slice(&len.to_le_bytes());
        z.extend_from_slice(&n.to_le_bytes());
        z.extend_from_slice(&0u16.to_le_bytes());
        z.extend_from_slice(name.as_bytes());
        z.extend_from_slice(data);
        central.extend_from_slice(b"PK\x01\x02\x14\x00\x14\x00\x00\x00\x00\x00\x00\x00\x00\x00");
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&len.to_le_bytes());
        central.extend_from_slice(&len.to_le_bytes());
        central.extend_from_slice(&n.to_le_bytes());
        central.extend_from_slice(&[0; 12]);
        central.extend_from_slice(&local.to_le_bytes());
        central.extend_from_slice(name.as_bytes());
    }
    let cd = z.len() as u32;
    z.extend_from_slice(&central);
    z.extend_from_slice(b"PK\x05\x06\x00\x00\x00\x00");
    z.extend_from_slice(&(members.len() as u16).to_le_bytes());
    z.extend_from_slice(&(members.len() as u16).to_le_bytes());
    z.extend_from_slice(&(central.len() as u32).to_le_bytes());
    z.extend_from_slice(&cd.to_le_bytes());
    z.extend_from_slice(&0u16.to_le_bytes());
    z
}

/// Archives from the Spectrum sites hold several files: all the sides of a
/// tape (Academy's starts with "Side 3"), or a 48K and a 128K version. The
/// machine loads side 1 / part 1, and the version for its model, not just
/// the archive's first file.
#[test]
fn zip_with_several_files_loads_side_one_and_the_right_version() {
    // 10 FOR i=0 TO 15: POKE 32768+i,marker: NEXT i  (auto-run)
    let code = |marker: u8| {
        let num = |n: u16| {
            let mut v = n.to_string().into_bytes();
            v.extend_from_slice(&[0x0E, 0, 0, n as u8, (n >> 8) as u8, 0]);
            v
        };
        let mut line = vec![0xEB, b'i', b'='];
        line.extend(num(0));
        line.push(0xCC); // TO
        line.extend(num(15));
        line.extend_from_slice(&[b':', 0xF4]); // POKE
        line.extend(num(32768));
        line.extend_from_slice(&[b'+', b'i', b',']);
        line.extend(num(marker as u16));
        line.extend_from_slice(&[b':', 0xF3, b'i', 0x0D]); // NEXT i
        let mut prog = vec![0x00, 0x0A];
        prog.extend_from_slice(&(line.len() as u16).to_le_bytes());
        prog.extend_from_slice(&line);
        Tzx::new().header(0, "game", prog.len() as u16, 10, prog.len() as u16).standard(0xFF, &prog, 1000).0
    };
    let (s1, s2, s3, v48, v128) = (code(0x11), code(0x22), code(0x33), code(0x48), code(0x80));
    let sides = zip(&[("Game - Side 3.tzx", &s3[..]), ("Game - Side 2.tzx", &s2[..]), ("Game - Side 1.tzx", &s1[..])]);
    let versions = zip(&[("Game - 48k.tzx", &v48[..]), ("Game - 128k.tzx", &v128[..])]);
    for (model, file, want) in [
        (Model::Spectrum48k, &sides, 0x11),
        (Model::Spectrum48k, &versions, 0x48),
        (Model::Spectrum128k, &versions, 0x80),
    ] {
        let mut m = Machine::new(model);
        m.load_file("game.tzx.zip", file).unwrap();
        let loaded = |m: &Machine| [0x11, 0x22, 0x33, 0x48, 0x80].contains(&m.peek(0x8000)) && (0..16).all(|i| m.peek(0x8000 + i) == m.peek(0x8000));
        let got = run_until(&mut m, 50 * 20, loaded);
        assert!(got.is_some(), "{model:?}: nothing loaded");
        assert_eq!(m.peek(0x8000), want, "{model:?}");
    }
}

// ------------------------------------------------------------ 128K tape modes


const MODELS_128: [Model; 5] =
    [Model::Spectrum128k, Model::SpectrumPlus2, Model::SpectrumPlus2A, Model::SpectrumPlus3, Model::Pentagon128];

/// A number in a BASIC line: its digits and its hidden 5-byte form.
fn basic_num(n: u16) -> Vec<u8> {
    let mut v = n.to_string().into_bytes();
    v.extend_from_slice(&[0x0E, 0, 0, n as u8, (n >> 8) as u8, 0]);
    v
}

/// `10 [PLAY "c":] LOAD "" CODE : RANDOMIZE USR 32768 : POKE 32767,42`
fn marker_loader(play: bool) -> Vec<u8> {
    let mut line = Vec::new();
    if play {
        line.extend_from_slice(&[0xA4, b'"', b'c', b'"', b':']);
    }
    line.extend_from_slice(&[0xEF, b'"', b'"', 0xAF, b':', 0xF9, 0xC0]);
    line.extend(basic_num(32768));
    line.extend_from_slice(&[b':', 0xF4]);
    line.extend(basic_num(32767));
    line.push(b',');
    line.extend(basic_num(42));
    line.push(0x0D);
    let mut prog = vec![0x00, 0x0A];
    prog.extend_from_slice(&(line.len() as u16).to_le_bytes());
    prog.extend_from_slice(&line);
    prog
}

/// Code at 0x8000 that does what Bowling 2000's loader does to a 128K: it
/// writes over 0x5B00-0x5BFF (RST 0 there), where 128 BASIC keeps its
/// ROM-switching routine. With `uses_128k` it then uses the 128K: bank 1
/// gets 0x5A at 0xC000, AY register 8 gets 15. Then back to BASIC.
fn code_over_5b00(uses_128k: bool) -> Vec<u8> {
    let mut code = vec![
        0x21, 0x00, 0x5B, // LD HL,5B00
        0x11, 0x01, 0x5B, // LD DE,5B01
        0x01, 0xFF, 0x00, // LD BC,00FF
        0x36, 0xC7, // LD (HL),C7
        0xED, 0xB0, // LDIR
    ];
    if !uses_128k {
        code.push(0xC9); // RET
        return code;
    }
    code.extend_from_slice(&[
        0x01, 0xFD, 0x7F, // LD BC,7FFD
        0x3E, 0x11, // LD A,11 (48 BASIC ROM, bank 1)
        0xED, 0x79, // OUT (C),A
        0x3E, 0x5A, // LD A,5A
        0x32, 0x00, 0xC0, // LD (C000),A
        0x3E, 0x10, // LD A,10 (bank 0 again)
        0xED, 0x79, // OUT (C),A
        0x01, 0xFD, 0xFF, // LD BC,FFFD
        0x3E, 0x08, // LD A,8
        0xED, 0x79, // OUT (C),A
        0x06, 0xBF, // LD B,BF
        0x3E, 0x0F, // LD A,0F
        0xED, 0x79, // OUT (C),A
        0xC9, // RET
    ]);
    code
}

/// Code that pages bank 1 in (0x5A at 0xC000), sets AY register 8 and
/// returns: a game made for the 128K.
fn code_using_128k() -> Vec<u8> {
    code_over_5b00(true)[13..].to_vec()
}

fn marker_tape(play: bool, code: &[u8], hardware: &[(u8, u8, u8)]) -> Vec<u8> {
    let basic = marker_loader(play);
    let mut t = Tzx::new();
    if !hardware.is_empty() {
        t.0.push(0x33);
        t.0.push(hardware.len() as u8);
        for &(a, b, c) in hardware {
            t.0.extend_from_slice(&[a, b, c]);
        }
    }
    t.header(0, "loader", basic.len() as u16, 10, basic.len() as u16)
        .standard(0xFF, &basic, 1000)
        .header(3, "code", code.len() as u16, 0x8000, 0x8000)
        .standard(0xFF, code, 1000)
        .0
}

fn machine_with_mode(model: Model, mode: Tape128Mode) -> Machine {
    let mut m = Machine::new(model);
    let mut o = m.options().clone();
    o.tape_128_mode = mode;
    m.set_options(o);
    m
}

/// The BASIC program got past its machine code (POKE 32767,42).
fn marker_set(m: &mut Machine) -> bool {
    run_until(m, 50 * 20, |m| m.peek(0x7FFF) == 42).is_some()
}

/// Knight Lore writes A to port (A << 8) | FD when Start is pressed.
#[test]
fn locked_48_basic_ignores_aliases_of_the_128k_paging_port() {
    let code = [
        0x3E, 0x55, 0x32, 0x00, 0xC0, // store a sentinel in bank zero
        0x3E, 0x7E, 0xD3, 0xFD,       // OUT ($FD),A selects bank six if unlocked
        0x3A, 0x00, 0xC0, 0x32, 0x00, 0x90, 0xC9, // copy the paged byte to $9000
    ];
    let tape = marker_tape(false, &code, &[]);
    for model in MODELS_128 {
        let mut m = machine_with_mode(model, Tape128Mode::Basic48);
        let info = m.load_file("alias.tzx", &tape).unwrap();
        assert_eq!(info.tape_start.unwrap().mode, Tape128Mode::Basic48);
        assert!(marker_set(&mut m), "{model:?} must return to 48 BASIC");
        assert_eq!(m.peek(0x9000), 0x55, "{model:?} paged out the sentinel");
        m.restart_tape(Tape128Mode::Usr0).unwrap();
        assert!(!m.paging_description().contains("(locked)"), "reset must release the paging latch");
    }
}

/// The Bowling 2000 case: a 48K game that writes over 0x5B00. In 128 BASIC
/// (the 128K menu's tape loader) the next ROM switch jumps into what it
/// wrote and the program never gets back, on every 128K model. Auto sees
/// nothing on the tape that needs 128 BASIC and loads it in USR 0 mode: 48
/// BASIC, where 0x5B00 is only the printer buffer. Paging stays unlocked
/// in USR 0 mode, so a game can still page RAM banks and play the AY.
#[test]
fn game_writing_over_5b00_runs_in_usr0_mode_on_128k_models() {
    let tape = marker_tape(false, &code_over_5b00(false), &[]);
    let paging = marker_tape(false, &code_over_5b00(true), &[]);
    for model in MODELS_128 {
        let mut m = machine_with_mode(model, Tape128Mode::Basic128);
        let info = m.load_file("bowl.tzx", &tape).unwrap();
        assert_eq!(info.tape_start, Some(TapeStart { mode: Tape128Mode::Basic128, reason: TapeStartReason::Chosen }));
        assert!(!marker_set(&mut m), "{model:?}: in 128 BASIC this crashes, as on the real machine");

        for (mode, tape) in [(Tape128Mode::Auto, &tape), (Tape128Mode::Usr0, &tape), (Tape128Mode::Usr0, &paging)] {
            let mut m = machine_with_mode(model, mode);
            let info = m.load_file("bowl.tzx", tape).unwrap();
            let reason = if mode == Tape128Mode::Auto { TapeStartReason::No128Basic } else { TapeStartReason::Chosen };
            assert_eq!(info.tape_start, Some(TapeStart { mode: Tape128Mode::Usr0, reason }), "{model:?}");
            assert!(marker_set(&mut m), "{model:?} {mode:?}: the program did not get back to BASIC\n{}", screen_text(&m).join("\n"));
            run_frames(&mut m, 10);
            assert!(screen_contains(&m, "0 OK, 10:3"), "{model:?}: {}", screen_text(&m).join("\n"));
            assert!(!m.paging_description().contains("locked"), "{model:?}");
            if std::ptr::eq(tape, &paging) {
                assert_eq!(m.ram_bank(1)[0], 0x5A, "{model:?}: paging is not locked");
                assert_eq!(m.ay_registers().unwrap()[8], 15, "{model:?}: the AY works");
            }
        }
    }
    // The 48K: as before.
    let mut m = Machine::new(Model::Spectrum48k);
    assert_eq!(m.load_file("bowl.tzx", &tape).unwrap().tape_start, None);
    run_until(&mut m, 50 * 20, |m| m.peek(0x7FFF) == 42).expect("48K");
}

/// A loader with a 128 BASIC command (PLAY) stays in 128 BASIC, where it
/// works; in 48 BASIC it would stop with "C Nonsense in BASIC".
#[test]
fn loader_with_a_128_keyword_stays_in_128_basic() {
    let tape = marker_tape(true, &[0xC9], &[]);
    for model in MODELS_128 {
        let mut m = machine_with_mode(model, Tape128Mode::Auto);
        let info = m.load_file("play.tzx", &tape).unwrap();
        assert_eq!(
            info.tape_start,
            Some(TapeStart { mode: Tape128Mode::Basic128, reason: TapeStartReason::Basic128Keyword("PLAY") }),
            "{model:?}"
        );
        assert!(marker_set(&mut m), "{model:?}: {}", screen_text(&m).join("\n"));

        let mut m = machine_with_mode(model, Tape128Mode::Usr0);
        m.load_file("play.tzx", &tape).unwrap();
        assert!(!marker_set(&mut m), "{model:?}: PLAY in 48 BASIC");
        assert!(screen_contains(&m, "Nonsense in BASIC"), "{model:?}: {}", screen_text(&m).join("\n"));
    }
}

/// A game made for the 128K (its code pages memory) stays in 128 BASIC
/// under Auto and gets its banks and AY; so does a plain tape whose file
/// name says 128K. A 48K-tagged name changes nothing.
#[test]
fn game_using_the_128k_stays_in_128_basic() {
    let tape = marker_tape(false, &code_using_128k(), &[]);
    for model in MODELS_128 {
        let mut m = machine_with_mode(model, Tape128Mode::Auto);
        let s = m.load_file("game.tzx", &tape).unwrap().tape_start.unwrap();
        assert_eq!((s.mode, s.reason), (Tape128Mode::Basic128, TapeStartReason::Pages128k), "{model:?}");
        assert!(marker_set(&mut m), "{model:?}: {}", screen_text(&m).join("\n"));
        assert_eq!(m.ram_bank(1)[0], 0x5A, "{model:?}");
        assert_eq!(m.ay_registers().unwrap()[8], 15, "{model:?}");
    }
    let plain = marker_tape(false, &[0xC9], &[]);
    let mut m = machine_with_mode(Model::Spectrum128k, Tape128Mode::Auto);
    let s = m.load_file("Game (1988)(Publisher)(128K).tzx", &plain).unwrap().tape_start.unwrap();
    assert_eq!((s.mode, s.reason), (Tape128Mode::Basic128, TapeStartReason::Name128k));
    assert!(marker_set(&mut m));
    // Auto on "reload" decides from the same name.
    let s = m.restart_tape(Tape128Mode::Auto).unwrap().unwrap();
    assert_eq!(s.reason, TapeStartReason::Name128k);
    // Runs on the 48K too, nothing needs 128 BASIC: USR 0.
    let s = m.load_file("Game (1988)(Publisher)(48K-128K).tzx", &plain).unwrap().tape_start.unwrap();
    assert_eq!((s.mode, s.reason), (Tape128Mode::Usr0, TapeStartReason::Name48k128k));
    assert!(marker_set(&mut m));
    let s = m.load_file("Game (1985)(Publisher)(48K).tzx", &plain).unwrap().tape_start.unwrap();
    assert_eq!((s.mode, s.reason), (Tape128Mode::Usr0, TapeStartReason::No128Basic));
}

/// The TZX hardware block comes first: "uses the 128K" keeps a plain
/// loader in 128 BASIC; "does not run on the 128K" takes even a PLAY
/// loader to USR 0.
#[test]
fn tzx_hardware_block_decides_first() {
    let uses = marker_tape(false, &[0xC9], &[(0, 1, 0), (0, 3, 1)]);
    let mut m = machine_with_mode(Model::Spectrum128k, Tape128Mode::Auto);
    let s = m.load_file("hw.tzx", &uses).unwrap().tape_start.unwrap();
    assert_eq!((s.mode, s.reason), (Tape128Mode::Basic128, TapeStartReason::HardwareUses128k));
    assert!(marker_set(&mut m));

    let not = marker_tape(true, &[0xC9], &[(0, 1, 0), (0, 3, 3)]);
    let mut m = machine_with_mode(Model::Spectrum128k, Tape128Mode::Auto);
    let s = m.load_file("hw.tzx", &not).unwrap().tape_start.unwrap();
    assert_eq!((s.mode, s.reason), (Tape128Mode::Usr0, TapeStartReason::HardwareDoesNotRun));
    let only48 = marker_tape(true, &[0xC9], &[(0, 0, 0), (0, 1, 0)]);
    let mut m = machine_with_mode(Model::SpectrumPlus2A, Tape128Mode::Auto);
    let s = m.load_file("hw.tzx", &only48).unwrap().tape_start.unwrap();
    assert_eq!((s.mode, s.reason), (Tape128Mode::Usr0, TapeStartReason::Hardware48kOnly));
}

/// "Reload in 128 BASIC" and back: the tape is rewound and loaded again in
/// the other mode; a tape that starts with CODE gets LOAD "" CODE in both.
#[test]
fn restart_tape_switches_mode() {
    let tape = marker_tape(false, &code_over_5b00(false), &[]);
    let mut m = machine_with_mode(Model::Spectrum128k, Tape128Mode::Auto);
    m.load_file("bowl.tzx", &tape).unwrap();
    assert!(marker_set(&mut m));
    let s = m.restart_tape(Tape128Mode::Basic128).unwrap().unwrap();
    assert_eq!((s.mode, s.reason), (Tape128Mode::Basic128, TapeStartReason::Chosen));
    assert_eq!(m.tape_start(), Some(s));
    run_frames(&mut m, 60);
    assert_eq!(m.peek(0x7FFF), 0, "memory cleared by the start-up");
    assert!(!marker_set(&mut m), "crashes in 128 BASIC");
    let s = m.restart_tape(Tape128Mode::Usr0).unwrap().unwrap();
    assert_eq!(s.mode, Tape128Mode::Usr0);
    run_frames(&mut m, 60);
    assert_eq!(m.peek(0x7FFF), 0, "memory cleared by the start-up");
    assert!(marker_set(&mut m));
    m.tape_eject();
    assert_eq!(m.tape_start(), None);
    assert!(m.restart_tape(Tape128Mode::Usr0).is_err());

    // CODE first: LOAD "" CODE typed in 48 BASIC after USR 0.
    let data: Vec<u8> = (0..2000u32).map(|i| (i * 13 + 7) as u8).collect();
    let code_first = Tzx::new().header(3, "game", data.len() as u16, 0x8000, 0x8000).standard(0xFF, &data, 1000).0;
    for model in MODELS_128 {
        let mut m = machine_with_mode(model, Tape128Mode::Auto);
        let s = m.load_file("code.tzx", &code_first).unwrap().tape_start.unwrap();
        assert_eq!(s.mode, Tape128Mode::Usr0);
        let ok = run_until(&mut m, 50 * 30, |m| (0..data.len()).all(|i| m.peek(0x8000 + i as u16) == data[i]));
        assert!(ok.is_some(), "{model:?}: {}", screen_text(&m).join("\n"));
        assert!(m.paging_description().starts_with("ROM 1") || m.paging_description().starts_with("ROM 3"), "{model:?}");
    }
}

/// A block loaded over the stack (Splat! loads 48K from 16384 in one block,
/// stack included): LD-BYTES returns through the address it pushed
/// (SA/LD-RET), which the data has replaced, so the program starts where
/// the data says, with interrupts still off. The trap used to return to
/// the caller instead (the 48K crashed; the 128K's 128 BASIC, whose stack
/// is elsewhere, hid it). Trap and real loading must agree, also on what
/// the ROM leaves just below the stack (AF pushed by SA/LD-RET, the edge
/// routines' return addresses), and on the ordinary path (stack above the
/// block: interrupts back on, back to the caller).
#[test]
fn block_loaded_over_the_stack_returns_as_the_rom_does() {
    // 0x8010: LD A,99: LD (7000),A: JR $   (the caller)
    // 0x8020: LD A,42: LD (7000),A: JR $   (where the loaded slot points)
    let mut data = vec![0u8; 0x100];
    data[0x10..0x17].copy_from_slice(&[0x3E, 0x99, 0x32, 0x00, 0x70, 0x18, 0xFE]);
    data[0x20..0x27].copy_from_slice(&[0x3E, 0x42, 0x32, 0x00, 0x70, 0x18, 0xFE]);
    for (sp, want) in [(0x80F0u16, 0x42), (0x8200, 0x99)] {
        let mut d = data.clone();
        if sp < 0x8100 {
            let slot = (sp - 2 - 0x8000) as usize;
            d[slot..slot + 2].copy_from_slice(&0x8020u16.to_le_bytes());
        }
        let tape = Tzx::new().standard(0xFF, &d, 1000).0;
        let mut seen = Vec::new();
        for fast in [true, false] {
            let mut m = Machine::new(Model::Spectrum48k);
            let mut o = m.options().clone();
            o.tape_fast_load = fast;
            m.set_options(o);
            m.load_file("stack.tzx", &tape).unwrap();
            run_frames(&mut m, 90); // 48 BASIC is up
            // As a loader that CALLs LD-BYTES: A=FF, carry set, IX, DE, DI.
            m.poke(sp, 0x10);
            m.poke(sp + 1, 0x80);
            let c = m.cpu_mut();
            c.sp = sp;
            c.ix = 0x8000;
            c.de = d.len() as u16;
            c.af = 0xFF01;
            c.pc = 0x0556;
            c.halted = false;
            c.iff1 = false;
            c.iff2 = false;
            m.tape_rewind();
            // Compare on arrival, before an interrupt pushes anything.
            m.set_breakpoints(&[0x8010, 0x8020]);
            let arrived = (0..50 * 30).any(|_| m.run_frame().breakpoint);
            assert!(arrived, "fast {fast}, SP {sp:04X}: never got there (pc {:04X})", m.cpu().pc);
            let below: Vec<u8> = (sp - 6..sp).map(|a| m.peek(a)).collect();
            seen.push((m.cpu().iff1, m.cpu().sp, below));
            m.set_breakpoints(&[]);
            run_frames(&mut m, 2);
            assert_eq!(m.peek(0x7000), want, "fast {fast}, SP {sp:04X}");
        }
        assert_eq!(seen[0], seen[1], "SP {sp:04X}: trap vs ROM (IFF1, SP, 6 bytes below the stack)");
        assert_eq!(seen[0].0, sp >= 0x8100, "interrupts are on only after SA/LD-RET");
    }
}

/// A BASIC loader that waits for a key between two LOADs (a "read me"
/// screen: Snake, Dungeons of Doom, Rugby Manager, Tria). Auto-play must
/// stop the tape while it waits, as Fuse's rule means to: the ROM's
/// keyboard scan reads the port eight times an interrupt and only one read
/// (B from $FE to $FD) looks like a loader's, which used to reset the
/// count, so the tape played on past the next header and LOAD "" CODE
/// waited for ever. The same with fast loading: the trap keeps the tape
/// where the real signal would be (a program that does not read the port
/// lets it play on, as Loco-Motion needs).
#[test]
fn tape_stops_while_a_basic_loader_waits_for_a_key() {
    // 10 PAUSE 0 : LOAD "" CODE
    let line = [0xF2, b'0', 0x0E, 0, 0, 0, 0, 0, b':', 0xEF, b'"', b'"', 0xAF, 0x0D];
    let mut basic = vec![0x00, 0x0A];
    basic.extend_from_slice(&(line.len() as u16).to_le_bytes());
    basic.extend_from_slice(&line);
    let code: Vec<u8> = (0..300u32).map(|i| (i * 11 + 3) as u8).collect();
    let tape = Tzx::new()
        .header(0, "readme", basic.len() as u16, 10, basic.len() as u16)
        .standard(0xFF, &basic, 1000)
        .header(3, "code", code.len() as u16, 0x8000, 0x8000)
        .standard(0xFF, &code, 1000)
        .0;
    for fast in [true, false] {
        let mut m = Machine::new(Model::Spectrum48k);
        let mut o = m.options().clone();
        o.tape_fast_load = fast;
        m.set_options(o);
        m.load_file("readme.tzx", &tape).unwrap();
        // The program is in PAUSE 0 (the ROM's KEY-INPUT wait) for 12 s:
        // long enough for the rest of the tape to play by.
        let waiting = run_until(&mut m, 50 * 60, |m| m.peek(0x5C45) == 10 && m.cpu().halted);
        assert!(waiting.is_some(), "fast {fast}: the program never ran (pc {:04X})", m.cpu().pc);
        run_frames(&mut m, 50 * 12);
        let st = m.tape_summary().unwrap();
        assert!(!st.playing && st.current <= 2, "fast {fast}: the tape went on while the program waited: {st:?}");
        tap_keys(&mut m, &[zx::Key::Enter]);
        let loaded = run_until(&mut m, 50 * 30, |m| (0..code.len()).all(|i| m.peek(0x8000 + i as u16) == code[i]));
        assert!(loaded.is_some(), "fast {fast}: LOAD \"\" CODE never got its block (tape {:?})", m.tape_summary());
    }
}

/// A BASIC loader between two LOADs reads the keyboard (here PAUSE 20,
/// whose interrupts scan it), which auto-play's rule takes for a program
/// that has stopped loading: it stops the tape. A deck plays on, and the
/// next LOAD comes back within the pause after the block. The tape then
/// starts where the deck would be, so the next block arrives when it would
/// on a deck that was never stopped (before: as much later as the tape
/// stood still; Stop Virus, whose BASIC loader the real-signal reference
/// of the trap is compared with). Through the real signal and the trap.
#[test]
fn a_short_stop_between_two_loads_keeps_the_deck_time() {
    // 10 PAUSE 20 : LOAD "" CODE : POKE 32767,42
    let mut line = vec![0xF2];
    line.extend(basic_num(20));
    line.extend_from_slice(&[b':', 0xEF, b'"', b'"', 0xAF, b':', 0xF4]);
    line.extend(basic_num(32767));
    line.push(b',');
    line.extend(basic_num(42));
    line.push(0x0D);
    let mut basic = vec![0x00, 0x0A];
    basic.extend_from_slice(&(line.len() as u16).to_le_bytes());
    basic.extend_from_slice(&line);
    let code: Vec<u8> = (0..2000u32).map(|i| (i * 7 + 1) as u8).collect();
    let tape = Tzx::new()
        .header(0, "between", basic.len() as u16, 10, basic.len() as u16)
        .standard(0xFF, &basic, 1000)
        .header(3, "code", code.len() as u16, 0x8000, 0x8000)
        .standard(0xFF, &code, 1000)
        .0;
    // When LD-BYTES returns from the code block (to LD-BLOCK, $0805, the
    // second time): the frame and the T-state in it. The deck is started
    // where auto-play starts the tape, at the first LD-BYTES call. A
    // trapped load passes the frames it takes at once, uncounted, so for
    // the trap only the T-state compares; it follows from where the tape
    // was when LD-BYTES began.
    let code_loaded_at = |auto: bool, fast: bool| {
        let mut m = Machine::new(Model::Spectrum48k);
        let mut o = m.options().clone();
        o.tape_fast_load = fast;
        o.tape_auto_play = auto;
        m.set_options(o);
        m.load_file("between.tzx", &tape).unwrap();
        m.set_breakpoints(&[0x0556, 0x0805]);
        let mut hits = 0;
        let mut at = (0, 0);
        for _ in 0..50 * 60 {
            if !m.run_frame().breakpoint {
                continue;
            }
            match m.cpu().pc {
                0x0556 if !auto && !m.tape_summary().unwrap().playing => m.tape_play(),
                0x0805 => {
                    hits += 1;
                    if hits == 2 {
                        at = (m.frame_count(), m.frame_tstate());
                        break;
                    }
                }
                _ => {}
            }
        }
        assert_eq!(hits, 2, "auto {auto} fast {fast}: LOAD \"\" CODE never ended (tape {:?})", m.tape_summary());
        m.set_breakpoints(&[]);
        let ran = run_until(&mut m, 50 * 5, |m| m.peek(0x7FFF) == 42);
        assert!(ran.is_some() && (0..code.len()).all(|i| m.peek(0x8000 + i as u16) == code[i]), "auto {auto} fast {fast}: the block did not load");
        at
    };
    // A deck: nobody stops it.
    let deck = code_loaded_at(false, false);
    let real = code_loaded_at(true, false);
    assert!(real.0 == deck.0 && real.1.abs_diff(deck.1) <= 30, "real signal: the code block ended at {real:?} (frame, T), on a deck at {deck:?}");
    // The trap returns within one EAR sample of the ROM (−58 to +6 T).
    let (_, t) = code_loaded_at(true, true);
    assert!(t.abs_diff(deck.1) <= 100, "trap: the code block ended at T {t} of its frame, on a deck at T {}", deck.1);
}

/// An Issue 2 loads through the real signal. LD-BYTES sets MIC (OUT $0F),
/// which an Issue 2 reads back as EAR 1; the tape's signal flips that bit
/// rather than being OR'ed into it, or the ROM never saw an edge.
#[test]
fn issue2_loads_through_the_real_signal() {
    let tape = marker_tape(false, &[0xC9], &[]);
    for issue2 in [false, true] {
        let mut m = Machine::new(Model::Spectrum48k);
        let mut o = m.options().clone();
        o.tape_fast_load = false;
        o.issue2 = issue2;
        m.set_options(o);
        m.load_file("game.tzx", &tape).unwrap();
        let ran = run_until(&mut m, 50 * 60, |m| m.peek(0x7FFF) == 42);
        assert!(ran.is_some(), "issue 2 {issue2}: the tape did not load (tape {:?})", m.tape_summary());
    }
}

/// The ENTER typed for LOAD "" is let go 4 frames later, while the real
/// tape is still in the header's pilot tone. An instant load must not
/// hand it on to the loaded program: its first statement reads the ENTER
/// row, and sees what it sees after the real signal (Nightflite's BASIC
/// took the held ENTER for an answer).
#[test]
fn typed_enter_is_let_go_during_a_trapped_load() {
    // 10 POKE 32766,IN 49150 : POKE 32767,42
    let mut line = vec![0xF4];
    line.extend(basic_num(32766));
    line.extend_from_slice(&[b',', 0xBF]);
    line.extend(basic_num(49150));
    line.extend_from_slice(&[b':', 0xF4]);
    line.extend(basic_num(32767));
    line.push(b',');
    line.extend(basic_num(42));
    line.push(0x0D);
    let mut basic = vec![0x00, 0x0A];
    basic.extend_from_slice(&(line.len() as u16).to_le_bytes());
    basic.extend_from_slice(&line);
    let tape = Tzx::new().header(0, "keys", basic.len() as u16, 10, basic.len() as u16).standard(0xFF, &basic, 1000).0;
    let row = |fast: bool| {
        let mut m = Machine::new(Model::Spectrum48k);
        let mut o = m.options().clone();
        o.tape_fast_load = fast;
        m.set_options(o);
        m.load_file("keys.tzx", &tape).unwrap();
        let ran = run_until(&mut m, 50 * 60, |m| m.peek(0x7FFF) == 42);
        assert!(ran.is_some(), "fast {fast}: the program never ran");
        m.peek(0x7FFE) & 0x1F
    };
    assert_eq!(row(false), 0x1F, "real signal: no key down");
    assert_eq!(row(true), 0x1F, "trapped: no key down");
}
