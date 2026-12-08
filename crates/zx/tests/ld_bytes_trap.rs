//! The LD-BYTES fast-load trap against the ROM reading the real signal:
//! for each case (a block shorter or longer than the request, a wrong flag,
//! VERIFY, D = $FF, edges after the block at various distances, both tape
//! polarities, the 48K and the 128K's clock) the trap must leave exactly
//! what the ROM leaves when its final RET reaches SA/LD-RET: every
//! register but R, memory, the bytes below the stack; and after
//! SA/LD-RET, the border. Where it cannot be exact it must not fire, and
//! the ROM reads the real signal. Found by the compatibility sweep
//! (docs/compat/SWEEP.md, bugs 1 and 2: NeverEnding Story, Starstrike II,
//! Hyper Active).
mod common;
use common::*;
use zx::{Machine, Model};

/// A TZX file builder.
struct Tzx(Vec<u8>);

impl Tzx {
    fn new() -> Tzx {
        Tzx(b"ZXTape!\x1a\x01\x14".to_vec())
    }

    fn block(flag: u8, data: &[u8], bad_checksum: bool) -> Vec<u8> {
        let mut b = vec![flag];
        b.extend_from_slice(data);
        b.push(data.iter().fold(flag, |a, x| a ^ x) ^ bad_checksum as u8);
        b
    }

    /// Standard speed data block (0x10).
    fn standard(mut self, flag: u8, data: &[u8], pause_ms: u16) -> Tzx {
        let block = Tzx::block(flag, data, false);
        self.0.push(0x10);
        self.0.extend_from_slice(&pause_ms.to_le_bytes());
        self.0.extend_from_slice(&(block.len() as u16).to_le_bytes());
        self.0.extend_from_slice(&block);
        self
    }

    /// Turbo block (0x11) with the ROM's timings and `pilot_count` pilot
    /// pulses (an even count ends the block on a high pulse).
    fn turbo(mut self, pilot_count: u16, flag: u8, data: &[u8], pause_ms: u16, bad_checksum: bool) -> Tzx {
        let block = Tzx::block(flag, data, bad_checksum);
        self.0.push(0x11);
        for v in [2168u16, 667, 735, 855, 1710, pilot_count] {
            self.0.extend_from_slice(&v.to_le_bytes());
        }
        self.0.push(8);
        self.0.extend_from_slice(&pause_ms.to_le_bytes());
        self.0.extend_from_slice(&(block.len() as u32).to_le_bytes()[..3]);
        self.0.extend_from_slice(&block);
        self
    }

    /// Standard speed block (0x10) with `extra` bytes after the checksum,
    /// which LD-BYTES does not read when asked for the data's length.
    fn standard_extra(mut self, flag: u8, data: &[u8], extra: &[u8], pause_ms: u16) -> Tzx {
        let mut block = Tzx::block(flag, data, false);
        block.extend_from_slice(extra);
        self.0.push(0x10);
        self.0.extend_from_slice(&pause_ms.to_le_bytes());
        self.0.extend_from_slice(&(block.len() as u16).to_le_bytes());
        self.0.extend_from_slice(&block);
        self
    }

    /// Pause block (0x20); 0 ms is "stop the tape".
    fn pause(mut self, ms: u16) -> Tzx {
        self.0.push(0x20);
        self.0.extend_from_slice(&ms.to_le_bytes());
        self
    }

    /// Set signal level (0x2B).
    fn level(mut self, high: bool) -> Tzx {
        self.0.extend_from_slice(&[0x2B, 1, 0, 0, 0, high as u8]);
        self
    }
}

/// One LD-BYTES call.
#[derive(Clone, Debug)]
struct Case {
    name: &'static str,
    tape: Vec<u8>,
    flag: u8,
    de: u16,
    load: bool,
    /// The trap may give the result (else the ROM must read the signal).
    trapped: bool,
    /// Frames the tape plays (the CPU not reading it) before the call.
    lead_frames: u32,
}

const SP: u16 = 0x8200;
const DEST: u16 = 0x9000;
const CALLER: u16 = 0x8010;

fn data() -> Vec<u8> {
    (0..16u8).map(|i| i.wrapping_mul(37).wrapping_add(5)).collect()
}

/// The machine at PC = $0556 with the 48 BASIC ROM paged, registers set
/// as a program calling LD-BYTES would, the return address on the stack.
fn machine(model: Model, fast: bool, c: &Case) -> Machine {
    let mut m = Machine::new(model);
    let mut o = m.options().clone();
    o.tape_fast_load = fast;
    m.set_options(o);
    run_frames(&mut m, 160);
    // Page the 48 BASIC ROM (128K models): DI / LD BC,7FFD / LD A,10 /
    // OUT (C),A / JR $; the caller: JR $.
    for (i, b) in [0xF3, 0x01, 0xFD, 0x7F, 0x3E, 0x10, 0xED, 0x79, 0x18, 0xFE].iter().enumerate() {
        m.poke(0x8000 + i as u16, *b);
    }
    m.poke(CALLER, 0x18);
    m.poke(CALLER + 1, 0xFE);
    m.cpu_mut().pc = 0x8000;
    m.set_breakpoints(&[0x8008]);
    assert!((0..10).any(|_| m.run_frame().breakpoint));
    m.set_breakpoints(&[]);
    // A program is running: the tape is only inserted.
    m.load_file("case.tzx", &c.tape).unwrap();
    // VERIFY compares with what is there: the data, one byte off.
    let d = data();
    for i in 0..0x40u16 {
        m.poke(DEST - 8 + i, 0xAA);
    }
    for (i, b) in d.iter().enumerate() {
        m.poke(DEST + i as u16, if i == 5 && c.name.contains("mismatch") { b ^ 1 } else { *b });
    }
    for i in 0..8 {
        m.poke(SP - 8 + i, 0x55);
    }
    m.poke(SP, CALLER as u8);
    m.poke(SP + 1, (CALLER >> 8) as u8);
    m.tape_rewind();
    if c.lead_frames > 0 {
        // The tape plays on while the program does something else.
        m.cpu_mut().pc = CALLER;
        m.tape_play();
        run_frames(&mut m, c.lead_frames);
    }
    let cpu = m.cpu_mut();
    cpu.sp = SP;
    cpu.ix = DEST;
    cpu.de = c.de;
    cpu.af = (c.flag as u16) << 8 | c.load as u16 | 0x40;
    cpu.af_alt = 0x1234;
    cpu.bc = 0x5678;
    cpu.hl = 0x9ABC;
    cpu.iy = 0x5C3A;
    cpu.pc = 0x0556;
    cpu.halted = false;
    cpu.iff1 = false;
    cpu.iff2 = false;
    m
}

/// Everything LD-BYTES leaves, at SA/LD-RET, and the border after it.
#[derive(Debug, PartialEq, Eq)]
struct Seen {
    af: u16,
    af_alt: u16,
    bc: u16,
    de: u16,
    hl: u16,
    ix: u16,
    iy: u16,
    sp: u16,
    wz: u16,
    iff1: bool,
    memory: Vec<u8>,
    below_sp: Vec<u8>,
    border: u8,
}

/// Run a case; also returns the frames it took to reach SA/LD-RET and
/// the T-state in the frame it got there.
fn run(model: Model, fast: bool, c: &Case) -> (Seen, u32, u32) {
    let mut m = machine(model, fast, c);
    m.set_breakpoints(&[0x053F]);
    let frames = (0..50 * 60).position(|_| m.run_frame().breakpoint);
    let frames = frames.unwrap_or_else(|| panic!("{}: fast {fast}: LD-BYTES never returned (pc {:04X})", c.name, m.cpu().pc)) as u32;
    let phase = m.frame_tstate();
    let cpu = m.cpu();
    let mut seen = Seen {
        af: cpu.af,
        af_alt: cpu.af_alt,
        bc: cpu.bc,
        de: cpu.de,
        hl: cpu.hl,
        ix: cpu.ix,
        iy: cpu.iy,
        sp: cpu.sp,
        wz: cpu.wz,
        iff1: cpu.iff1,
        memory: (0..0x40u16).map(|i| m.peek(DEST - 8 + i)).collect(),
        below_sp: (SP - 6..SP).map(|a| m.peek(a)).collect(),
        border: 0,
    };
    m.set_breakpoints(&[CALLER]);
    assert!((0..5).any(|_| m.run_frame().breakpoint), "{}: SA/LD-RET did not return", c.name);
    seen.border = m.border();
    (seen, frames, phase)
}

fn cases() -> Vec<Case> {
    let d = data();
    let n = d.len() as u16;
    let case = |name, tape: Tzx, flag, de, load, trapped| Case { name, tape: tape.0, flag, de, load, trapped, lead_frames: 0 };
    let lead = |name, tape: Tzx, lead_frames, trapped| Case { name, tape: tape.0, flag: 0xFF, de: n, load: true, trapped, lead_frames };
    let std = |pause| Tzx::new().standard(0xFF, &d, pause);
    // An even pilot count: the last pulse is high, so no edge 1 ms later.
    let even = |pause| Tzx::new().turbo(3224, 0xFF, &d, pause, false);
    let next = |t: Tzx| t.standard(0xFF, &[1, 2, 3], 1000);
    vec![
        case("exact length", std(1000), 0xFF, n, true, true),
        case("shorter request", std(1000), 0xFF, 8, true, true),
        case("bad checksum", Tzx::new().turbo(3223, 0xFF, &d, 1000, true), 0xFF, n, true, true),
        case("longer request, 1 ms edge", std(1000), 0xFF, n + 30, true, true),
        case("longer request, silence", even(1000), 0xFF, n + 30, true, true),
        case("longer request, tape end", std(0), 0xFF, n + 30, true, true),
        case("longer request, even pilot, tape end", even(0), 0xFF, n + 30, true, true),
        // Edges at 1 ms and 2 ms + a pilot pulse (9,168 T): too close to
        // the bound to be sure; the ROM reads it.
        case("longer request, 2 ms pause", next(std(2)), 0xFF, n + 30, true, false),
        case("longer request, 3 ms pause", next(std(3)), 0xFF, n + 30, true, true),
        case("longer request, 1 ms pause", next(std(1)), 0xFF, n + 30, true, false),
        case("longer request, no pause", next(std(0)), 0xFF, n + 30, true, false),
        case("longer request, even pilot, no pause", next(even(0)), 0xFF, n + 30, true, false),
        case("longer request, level high first", Tzx::new().level(true).standard(0xFF, &d, 1000), 0xFF, n + 30, true, true),
        case("level high first, exact", Tzx::new().level(true).standard(0xFF, &d, 1000), 0xFF, n, true, true),
        case("wrong flag", Tzx::new().standard(0x00, &d, 1000), 0xFF, n, true, true),
        case("verify", std(1000), 0xFF, n, false, true),
        case("verify mismatch", std(1000), 0xFF, n, false, true),
        case("DE 0", std(1000), 0xFF, 0, true, true),
        case("D FF stores the flag", std(1000), 0x00, 0xFF10, true, true),
        // The tape already in the pilot tone (a short pause before the
        // block, and the program slower than that: Rugby Manager): the ROM
        // still finds the block while 1 s + 256 leader cycles of it are
        // left, and the trap gives the same.
        lead("in the pilot, 8063 pulses, 60 frames in", Tzx::new().turbo(8063, 0xFF, &d, 1000, false), 60, true),
        lead("in the pilot, 3223 pulses, 10 frames in", std(1000), 10, true),
        // 70 frames into a 3223-pulse pilot: 2 million T left. The ROM
        // misses the block and loads the next one; the trap must not.
        lead("in the pilot, too little left", std(1000).standard(0xFF, &d, 1000), 70, false),
    ]
}

#[test]
fn trap_gives_what_the_rom_gives() {
    let mut failures = Vec::new();
    for model in [Model::Spectrum48k, Model::Spectrum128k] {
        let frame: i64 = if model == Model::Spectrum48k { 69_888 } else { 70_908 };
        for c in cases() {
            let (rom, rom_frames, rom_phase) = run(model, false, &c);
            let (trap, trap_frames, trap_phase) = run(model, true, &c);
            let fired = trap_frames < 5;
            // The trap returns where in the frame the ROM does (to within
            // one EAR sample and the contention on it).
            let off = (trap_phase as i64 - rom_phase as i64).rem_euclid(frame);
            let off = if off > frame / 2 { off - frame } else { off };
            eprintln!(
                "{model:?} {}: ROM {rom_frames} frames, trap {trap_frames}{}, {off:+} T; AF {:04X} AF' {:04X} BC {:04X} DE {:04X} HL {:04X} IX {:04X}",
                c.name,
                if fired { " (trap)" } else { " (real signal)" },
                rom.af,
                rom.af_alt,
                rom.bc,
                rom.de,
                rom.hl,
                rom.ix
            );
            assert!(rom_frames > 20, "{}: the ROM run must read the signal", c.name);
            if rom != trap {
                failures.push(format!("{model:?} {}:\n  ROM  {rom:X?}\n  trap {trap:X?}", c.name));
            }
            if fired != c.trapped {
                failures.push(format!("{model:?} {}: trap fired {fired}, expected {}", c.name, c.trapped));
            }
            if fired && off.abs() > 100 {
                failures.push(format!("{model:?} {}: the trap returns {off:+} T from the ROM in the frame", c.name));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// After LD-BYTES the program counts the EAR edges it sees for 3 s: the
/// trap must leave the tape where the ROM does. Asked for fewer bytes, the
/// ROM stops inside the block and the rest of it plays on (Removal Deluxe's
/// own loader reads it).
#[test]
fn the_tape_goes_on_from_where_the_rom_left_it() {
    let d = data();
    let n = d.len() as u16;
    let cases = [
        ("shorter request", Tzx::new().standard(0xFF, &d, 1000).standard(0xFF, &[1, 2, 3], 1000), 8, 100),
        ("exact length", Tzx::new().standard(0xFF, &d, 1000).standard(0xFF, &[1, 2, 3], 1000), n, 1000),
        ("DE 0", Tzx::new().standard(0xFF, &d, 1000), 0, 100),
    ];
    // DI (no interrupt hides an edge) / LD HL,0 / IN A,(FE) / AND 40 /
    // LD C,A; loop: IN A,(FE) / AND 40 / CP C / JR Z,loop / LD C,A /
    // INC HL / LD (8100),HL / JR loop. Until the tape's end, in silence.
    let counter = [0xF3, 0x21, 0, 0, 0xDB, 0xFE, 0xE6, 0x40, 0x4F, 0xDB, 0xFE, 0xE6, 0x40, 0xB9, 0x28, 0xF9, 0x4F, 0x23, 0x22, 0x00, 0x81, 0x18, 0xF2];
    for model in [Model::Spectrum48k, Model::Spectrum128k] {
        for (name, tape, de, min) in &cases {
            let c = Case { name, tape: tape.0.clone(), flag: 0xFF, de: *de, load: true, trapped: true, lead_frames: 0 };
            let edges = |fast: bool| {
                let mut m = machine(model, fast, &c);
                for (i, b) in counter.iter().enumerate() {
                    m.poke(CALLER + i as u16, *b);
                }
                m.set_breakpoints(&[0x053F]);
                let frames = (0..50 * 60).position(|_| m.run_frame().breakpoint).expect("LD-BYTES returned");
                m.set_breakpoints(&[]);
                run_frames(&mut m, 300);
                assert!(!m.tape_summary().unwrap().playing, "{name}: the tape ended");
                (frames, m.peek(0x8100) as u32 | (m.peek(0x8101) as u32) << 8)
            };
            let ((rom_frames, rom), (trap_frames, trap)) = (edges(false), edges(true));
            eprintln!("{model:?} {name}: ROM {rom_frames} frames, {rom} edges after; trap {trap_frames} frames, {trap} edges after");
            assert!(trap_frames < 5, "{name}: trapped");
            assert_eq!(trap, rom, "{model:?} {name}: edges after LD-BYTES");
            assert!(rom >= *min, "{model:?} {name}: {rom} edges");
        }
    }
}

/// A program loads four blocks in a row: each trapped LD-BYTES returns
/// where in the frame the ROM's does, the fourth as well. The tape after a
/// trap must be where it is when the ROM returns (some 200 T past the
/// block's last edge), or every block adds that much (Stop Virus, 25
/// blocks, ran 5,000 T late and reset).
#[test]
fn trapped_blocks_in_a_row_keep_time() {
    let d = data();
    let mut tape = Tzx::new();
    for _ in 0..4 {
        tape = tape.standard(0xFF, &d, 1000);
    }
    // LD B,4; loop: PUSH BC / LD IX,DEST / LD DE,len / LD A,FF / SCF /
    // CALL 0556 / POP BC / DJNZ loop / JR $.
    let [dl, dh] = DEST.to_le_bytes();
    let program = [0x06, 4, 0xC5, 0xDD, 0x21, dl, dh, 0x11, d.len() as u8, 0, 0x3E, 0xFF, 0x37, 0xCD, 0x56, 0x05, 0xC1, 0x10, 0xEF, 0x18, 0xFE];
    let mut failures = Vec::new();
    for model in [Model::Spectrum48k, Model::Spectrum128k] {
        let frame: i64 = if model == Model::Spectrum48k { 69_888 } else { 70_908 };
        let c = Case { name: "four blocks", tape: tape.0.clone(), flag: 0xFF, de: 0, load: true, trapped: true, lead_frames: 0 };
        let returns = |fast: bool| {
            let mut m = machine(model, fast, &c);
            for (i, b) in program.iter().enumerate() {
                m.poke(CALLER + i as u16, *b);
            }
            m.cpu_mut().pc = CALLER;
            m.set_breakpoints(&[0x053F]);
            let mut seen = Vec::new();
            for f in 0..50 * 60 {
                if m.run_frame().breakpoint {
                    seen.push((f, m.frame_tstate()));
                    if seen.len() == 4 {
                        break;
                    }
                    m.step_instruction();
                }
            }
            seen
        };
        let (rom, trap) = (returns(false), returns(true));
        assert_eq!((rom.len(), trap.len()), (4, 4), "{model:?}: four loads");
        assert!(trap[3].0 < 10 && rom[3].0 > 400, "{model:?}: trapped {trap:?}, ROM {rom:?}");
        for (i, (r, t)) in rom.iter().zip(&trap).enumerate() {
            let off = (t.1 as i64 - r.1 as i64).rem_euclid(frame);
            let off = if off > frame / 2 { off - frame } else { off };
            eprintln!("{model:?} block {i}: {off:+} T");
            if off.abs() > 100 {
                failures.push(format!("{model:?} block {i}: the trap returns {off:+} T from the ROM in the frame"));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// A header with a byte after its checksum (LD-BYTES reads 19 of its 20
/// bytes), then the data, with a "stop the tape" point between the stopped
/// tape and the header. The trap must leave the tape after the header's
/// last edge: the stop point passes, as auto-play restarts the tape. Left
/// before it, the next call finds the header again and fails on its flag
/// (Snake, Apocalypse 1983: "R Tape loading error" with the trap, loads
/// through the real signal). The data then comes through the real signal
/// (the trap does not fire inside a block), as the ROM reads it.
#[test]
fn a_stop_point_before_a_short_read() {
    let d = data();
    let header: Vec<u8> = (0..17u8).collect();
    let tape = Tzx::new().pause(500).pause(0).standard_extra(0x00, &header, &[0x5A], 1000).standard(0xFF, &d, 1000);
    const DEST2: u16 = DEST + 0x40;
    let [dl, dh] = DEST.to_le_bytes();
    let [el, eh] = DEST2.to_le_bytes();
    // LD IX,DEST / LD DE,17 / XOR A / SCF / CALL 0556 / PUSH AF / POP HL /
    // LD (8100),HL / LD IX,DEST2 / LD DE,len / LD A,FF / SCF / CALL 0556 /
    // PUSH AF / POP HL / LD (8102),HL / JR $.
    #[rustfmt::skip]
    let program = [
        0xDD, 0x21, dl, dh, 0x11, 17, 0, 0xAF, 0x37, 0xCD, 0x56, 0x05, 0xF5, 0xE1, 0x22, 0x00, 0x81,
        0xDD, 0x21, el, eh, 0x11, d.len() as u8, 0, 0x3E, 0xFF, 0x37, 0xCD, 0x56, 0x05, 0xF5, 0xE1, 0x22, 0x02, 0x81,
        0x18, 0xFE,
    ];
    let end = CALLER + program.len() as u16 - 2;
    for model in [Model::Spectrum48k, Model::Spectrum128k] {
        let c = Case { name: "stop point", tape: tape.0.clone(), flag: 0, de: 0, load: true, trapped: true, lead_frames: 0 };
        let mut rom_frames = 0;
        for fast in [false, true] {
            let mut m = machine(model, fast, &c);
            for (i, b) in program.iter().enumerate() {
                m.poke(CALLER + i as u16, *b);
            }
            for i in 0..d.len() as u16 {
                m.poke(DEST2 + i, 0);
            }
            m.cpu_mut().pc = CALLER;
            m.set_breakpoints(&[end]);
            let frames = (0..50 * 60).position(|_| m.run_frame().breakpoint).expect("both loads returned");
            let carry = |a: u16| m.peek(a) & 1 == 1;
            eprintln!("{model:?} fast {fast}: {frames} frames, header ok {}, data ok {}", carry(0x8100), carry(0x8102));
            assert!(carry(0x8100), "{model:?} fast {fast}: the header loads");
            assert!(carry(0x8102), "{model:?} fast {fast}: the data loads");
            assert!((0..d.len()).all(|i| m.peek(DEST2 + i as u16) == d[i]), "{model:?} fast {fast}: the data");
            if fast {
                // The header and its pauses pass at once.
                assert!(frames + 200 < rom_frames, "{model:?}: the header trapped ({frames} frames, ROM {rom_frames})");
            } else {
                rom_frames = frames;
            }
        }
    }
}

/// Hyper Active (Sinclair User) calls LD-BYTES with SP in the ROM: the
/// routine's pushes are lost and its RETs take ROM words, an obfuscated
/// jump. The trap must leave that to the ROM.
#[test]
fn no_trap_with_the_stack_in_rom() {
    let d = data();
    let tape = Tzx::new().standard(0xFF, &d, 1000).0;
    let c = Case { name: "sp in rom", tape, flag: 0xFF, de: d.len() as u16, load: true, trapped: false, lead_frames: 0 };
    for sp in [0x1AC8u16, 0x4004] {
        let mut m = machine(Model::Spectrum48k, true, &c);
        m.cpu_mut().sp = sp;
        for i in 0..d.len() as u16 {
            m.poke(DEST + i, 0);
        }
        // The ROM reads the signal (the trap would load at once and
        // return).
        run_frames(&mut m, 3);
        assert!(m.tape_summary().unwrap().playing, "SP {sp:04X}: the ROM reads the signal");
        assert!((0..d.len()).all(|i| m.peek(DEST + i as u16) == 0), "SP {sp:04X}: loaded at once");
        assert!(m.cpu().pc < 0x4000, "SP {sp:04X}: still in the ROM");
    }
}
