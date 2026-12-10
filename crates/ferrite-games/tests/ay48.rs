//! Kit module ay48 (`snd_ay48`, games/kit/ay48.asm): is there an AY on
//! this 48K?
//!
//! * The contract: it parses, the static checker agrees, the declared
//!   cost holds (a flat Z80 with and without an AY at $FFFD/$BFFD).
//! * Every model, with Ferrite's `ay_on_48k` option off and on, and the
//!   128K family with paging locked too: "present" exactly where an AY
//!   answers (the 128K family; the 16K, 48K and TC2048 only with the
//!   option), at phases across a whole frame.
//! * The floating bus: on a 48K without an AY, screens filled with the
//!   test values themselves, read at every phase of a frame: never
//!   "present".

use ferrite_games::games_dir;
use ferrite_games::kit_support;
use zx::z80::{Bus, Z80};
use zx::{Machine, Model, Options};
use zxc_contract::{CheckOptions, Contract};

fn source() -> String {
    std::fs::read_to_string(games_dir().join("kit").join("ay48.asm")).unwrap()
}

fn contract() -> Contract {
    let d = zxc_contract::parse_source(&source());
    assert!(d.errors.is_empty(), "{:?}", d.errors);
    assert_eq!(d.contracts.len(), 1);
    d.contracts[0].clone()
}

// ------------------------------------------------------------ contract

#[test]
fn the_contract_holds_statically() {
    let text = source();
    let rs = zx_unit::routines::parse(&text);
    assert_eq!(rs.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), ["snd_ay48"]);
    assert!(rs[0].contract.is_some());
    let a = kit_support::assemble(" org $8000\n include \"ay48.asm\"\n");
    let mut mem = vec![0u8; 65536];
    for (at, bytes) in &a.chunks {
        mem[*at as usize..*at as usize + bytes.len()].copy_from_slice(bytes);
    }
    let c = contract();
    let r = zxc_contract::check_with(&c, a.symbol("snd_ay48").unwrap(), &|x| mem[x as usize], &CheckOptions { callee: &|_| None, patches: &[], shapes: &[] });
    eprintln!("snd_ay48 changes {} stack {}  {}", r.changed, r.max_stack, c.to_line());
    assert!(r.not_checkable.is_none(), "{:?}", r.not_checkable);
    assert!(r.undeclared.is_empty(), "changes {} (not declared)", r.undeclared);
    assert!((c.changed() - r.changed).is_empty(), "declares {}, which no path changes", c.changed() - r.changed);
    assert_eq!((c.stack, c.stack_more), (Some(r.max_stack), r.stack_more));
    assert!(r.problems.is_empty(), "{:?}", r.problems);
}

/// Flat 64K, uncontended; optionally an AY at $FFFD/$BFFD, else every
/// port reads $FF.
struct Flat {
    mem: Vec<u8>,
    t: u64,
    ay: Option<([u8; 16], u8)>,
}

impl Bus for Flat {
    fn fetch(&mut self, a: u16, _ir: u16) -> u8 {
        self.t += 4;
        self.mem[a as usize]
    }
    fn read(&mut self, a: u16) -> u8 {
        self.t += 3;
        self.mem[a as usize]
    }
    fn write(&mut self, a: u16, v: u8) {
        self.t += 3;
        self.mem[a as usize] = v;
    }
    fn internal(&mut self, _a: u16, n: u32) {
        self.t += n as u64;
    }
    fn input(&mut self, p: u16) -> u8 {
        self.t += 4;
        match &self.ay {
            Some((regs, sel)) if p & 0xC002 == 0xC000 => regs[*sel as usize & 15],
            _ => 0xFF,
        }
    }
    fn output(&mut self, p: u16, v: u8) {
        self.t += 4;
        if let Some((regs, sel)) = &mut self.ay {
            if p & 0xC002 == 0xC000 {
                *sel = v;
            } else if p & 0xC002 == 0x8000 && *sel < 16 {
                regs[*sel as usize] = v;
            }
        }
    }
    fn int_ack(&mut self) -> u8 {
        0xFF
    }
    fn int_line(&mut self) -> bool {
        false
    }
}

#[test]
fn the_declared_cost_holds() {
    let a = kit_support::assemble(" org $8000\n include \"ay48.asm\"\n");
    let c = contract();
    let cost = c.cost.clone().unwrap();
    for present in [false, true] {
        let mut mem = vec![0u8; 65536];
        for (at, bytes) in &a.chunks {
            mem[*at as usize..*at as usize + bytes.len()].copy_from_slice(bytes);
        }
        mem[0x7FFE] = 0x00;
        mem[0x7FFF] = 0x70; // return to $7000
        let mut bus = Flat { mem, t: 0, ay: present.then(|| ([0x33; 16], 0)) };
        let mut cpu = Z80::new();
        cpu.sp = 0x7FFE;
        cpu.pc = a.symbol("snd_ay48").unwrap();
        while cpu.pc != 0x7000 {
            cpu.step(&mut bus);
        }
        let got = (cpu.af >> 8) as u8;
        eprintln!("AY {present}: A = {got}, {} T (cost {cost})", bus.t);
        assert_eq!(got, present as u8);
        assert!(cost.holds(bus.t, &|_| 0), "{} T, declared {cost}", bus.t);
        if let Some((regs, _)) = bus.ay {
            assert_eq!((regs[0], regs[2]), (0, 0), "left silent");
            assert!(regs.iter().enumerate().all(|(i, &r)| i == 0 || i == 2 || r == 0x33), "only R0 and R2 touched");
        }
    }
}

// ------------------------------------------------------------ models

/// A program at $6000 (RAM on every model, the 16K too): optionally lock
/// the 128K paging, then call snd_ay48 once a frame, each time later in
/// the frame (a delay of `delay` loops of 26 T, `step` more each frame,
/// to `last`), counting the calls and the "present" answers.
fn program(lock: bool, step: u16, last: u16) -> z80_asm::Assembly {
    kit_support::assemble(&format!(
        " org $6000
start:  di
        ld sp,$7F00
        if {lock}
        ld bc,$7FFD             ; 48K BASIC ROM, bank 0, paging locked
        ld a,$30
        out (c),a
        endif
        ld hl,0
        ld (hits),hl
        ld (runs),hl
        ld hl,1
        ld (delay),hl
.next:  ei
        halt
        ld hl,(delay)
.d:     dec hl
        ld a,h
        or l
        jr nz,.d
        di
        call snd_ay48
        ld e,a
        ld d,0
        ld hl,(hits)
        add hl,de
        ld (hits),hl
        ld hl,(runs)
        inc hl
        ld (runs),hl
        ld hl,(delay)
        ld de,{step}
        add hl,de
        ld (delay),hl
        ld de,{last}
        or a
        sbc hl,de
        jr c,.next
        ld a,1
        ld (fin),a
done:   jr done
fin:    db 0
hits:   dw 0
runs:   dw 0
delay:  dw 0
 include \"ay48.asm\"
",
        lock = lock as u8
    ))
}

/// Run the program on `model`: (calls, "present" answers).
fn run(model: Model, ay_on_48k: bool, lock: bool, screen: Option<(u8, u8)>, step: u16, last: u16) -> (u16, u16) {
    let a = program(lock, step, last);
    let sym = |n: &str| a.symbol(n).unwrap_or_else(|| panic!("no symbol {n}"));
    let mut m = Machine::new(model);
    m.set_options(Options { ay_on_48k, ..Options::default() });
    for _ in 0..120 {
        m.run_frame();
    }
    if let Some((bitmap, attr)) = screen {
        for x in 0x4000u16..0x5800 {
            m.poke(x, bitmap);
        }
        for x in 0x5800u16..0x5B00 {
            m.poke(x, attr);
        }
    }
    for (at, bytes) in &a.chunks {
        for (i, &v) in bytes.iter().enumerate() {
            m.poke(at + i as u16, v);
        }
    }
    m.cpu_mut().pc = sym("start");
    m.cpu_mut().halted = false;
    let frames = 2 * (last / step) as usize + 20;
    for _ in 0..frames {
        m.run_frame();
        if m.peek(sym("fin")) == 1 {
            break;
        }
    }
    assert_eq!(m.peek(sym("fin")), 1, "{model:?}: did not finish");
    let rd = |n: &str| m.peek(sym(n)) as u16 | (m.peek(sym(n) + 1) as u16) << 8;
    (rd("runs"), rd("hits"))
}

const MODELS: [Model; 8] = [
    Model::Spectrum16k,
    Model::Spectrum48k,
    Model::Spectrum128k,
    Model::SpectrumPlus2,
    Model::SpectrumPlus2A,
    Model::SpectrumPlus3,
    Model::Pentagon128,
    Model::TimexTc2048,
];

#[test]
fn every_model_with_and_without_the_option() {
    for model in MODELS {
        for option in [false, true] {
            let locks: &[bool] = if model.has_ay() { &[false, true] } else { &[false] };
            for &lock in locks {
                // a call every frame, 41 x 26 T later each time: phases
                // across the whole frame
                let (runs, hits) = run(model, option, lock, None, 41, 2700);
                let want = model.has_ay() || option;
                eprintln!("{model:?} ay_on_48k={option} lock={lock}: {hits} of {runs} present");
                assert!(runs >= 60);
                assert_eq!(hits, if want { runs } else { 0 }, "{model:?} ay_on_48k={option} lock={lock}");
            }
        }
    }
}

#[test]
fn the_floating_bus_never_answers() {
    // Screens of the test values themselves (the floating bus reads the
    // bitmap and attributes during the picture), at every phase: a call a
    // frame, 3 x 26 T later each time.
    for model in [Model::Spectrum48k, Model::Spectrum16k, Model::TimexTc2048] {
        for screen in [(0x5A, 0xA5), (0xA5, 0x5A), (0x5A, 0x5A), (0xA5, 0xA5), (0x00, 0x00)] {
            let (runs, hits) = run(model, false, false, Some(screen), 3, 2700);
            eprintln!("{model:?} screen {screen:02X?}: {hits} of {runs} present");
            assert!(runs >= 800);
            assert_eq!(hits, 0, "{model:?} screen {screen:02X?}");
        }
    }
    // and with an AY, the same screens: always present
    let (runs, hits) = run(Model::Spectrum48k, true, false, Some((0x5A, 0xA5)), 7, 2700);
    assert_eq!(hits, runs);
}
