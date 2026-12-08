//! Run a BASIC program on the emulated ROM and natively from the same
//! machine state, for comparison.
#![allow(dead_code)]

use std::time::Duration;

use zx::{Key, Machine, Model};

pub static ROM_48: &[u8] = include_bytes!("../../../../roms/48.rom");

/// The ROM's RUN command routine (where the native run takes over).
pub const RUN_CMD: u16 = 0x1EA1;
/// MAIN-4: the report is about to be printed.
pub const MAIN_4: u16 = 0x1303;
/// The 'scroll?' prompt (PO-SCR-2 after SCR-CT reached zero).
pub const SCROLL_PROMPT: u16 = 0x0C8D;
pub const SCROLL_DO: u16 = 0x0CD2;

pub fn boot() -> Machine {
    let mut m = Machine::new(Model::Spectrum48k);
    for _ in 0..120 {
        m.run_frame();
    }
    m
}

fn rd(m: &Machine, a: u16) -> u16 {
    m.peek(a) as u16 | (m.peek(a + 1) as u16) << 8
}

fn wr(m: &mut Machine, a: u16, v: u16) {
    m.poke(a, v as u8);
    m.poke(a + 1, (v >> 8) as u8);
}

/// Put tokenised program bytes into memory the way LOAD leaves them.
pub fn load_program(m: &mut Machine, bytes: &[u8]) {
    let prog = rd(m, 23635);
    for (i, &b) in bytes.iter().enumerate() {
        m.poke(prog + i as u16, b);
    }
    let vars = prog + bytes.len() as u16;
    m.poke(vars, 0x80);
    let e_line = vars + 1;
    m.poke(e_line, 0x0D);
    m.poke(e_line + 1, 0x80);
    wr(m, 23627, vars); // VARS
    wr(m, 23641, e_line); // E_LINE
    wr(m, 23643, e_line); // K_CUR
    wr(m, 23649, e_line + 2); // WORKSP
    wr(m, 23651, e_line + 2); // STKBOT
    wr(m, 23653, e_line + 2); // STKEND
    wr(m, 23647, 0); // X_PTR
}

pub fn tap(m: &mut Machine, keys: &[Key]) {
    for &k in keys {
        m.key(k, true);
    }
    for _ in 0..3 {
        m.run_frame();
    }
    for &k in keys {
        m.key(k, false);
    }
    for _ in 0..3 {
        m.run_frame();
    }
}

/// A key event `frame` frames after the program started.
#[derive(Clone, Copy, Debug)]
pub struct KeyEvent {
    pub frame: u64,
    pub key: Key,
    pub down: bool,
}

pub fn press(frame: u64, len: u64, key: Key) -> [KeyEvent; 2] {
    [KeyEvent { frame, key, down: true }, KeyEvent { frame: frame + len, key, down: false }]
}

#[derive(Clone, Debug)]
pub struct Outcome {
    pub screen: Vec<u8>,
    pub text: Vec<String>,
    pub report: String,
    pub frames: u64,
    pub border: u8,
}

/// Type RUN, run until the ROM's RUN routine is entered.
pub fn start(bytes: &[u8]) -> Machine {
    let mut m = boot();
    load_program(&mut m, bytes);
    m.key(Key::R, true);
    for _ in 0..3 {
        m.run_frame();
    }
    m.key(Key::R, false);
    for _ in 0..3 {
        m.run_frame();
    }
    m.set_breakpoints(&[RUN_CMD]);
    m.key(Key::Enter, true);
    for _ in 0..200 {
        let st = m.run_frame();
        if st.breakpoint && m.cpu().pc == RUN_CMD {
            m.key(Key::Enter, false);
            m.set_breakpoints(&[]);
            return m;
        }
    }
    panic!("RUN not reached:\n{}", screen_text(&m).join("\n"));
}

fn apply_keys(m: &mut Machine, events: &[KeyEvent], frame: u64) {
    for e in events.iter().filter(|e| e.frame == frame) {
        m.key(e.key, e.down);
    }
}

/// Run on the ROM. `speed` is the CPU multiplier.
pub fn run_rom(bytes: &[u8], events: &[KeyEvent], speed: u32, max_frames: u64) -> Outcome {
    let mut m = start(bytes);
    m.set_cpu_speed(speed);
    m.set_breakpoints(&[MAIN_4, SCROLL_PROMPT]);
    let mut frame = 0u64;
    apply_keys(&mut m, events, 0);
    loop {
        let st = m.run_frame();
        if st.breakpoint {
            let pc = m.cpu().pc;
            if pc == SCROLL_PROMPT {
                // as the native side does: no prompt, reset SCR-CT
                let b = m.cpu().b();
                m.poke(23692, 0x18u8.wrapping_sub(b));
                m.cpu_mut().pc = SCROLL_DO;
                // clears the emulator's "skip this breakpoint once" state
                m.step_instruction();
                continue;
            }
            if pc == MAIN_4 {
                break;
            }
            continue;
        }
        frame += 1;
        apply_keys(&mut m, events, frame);
        if frame >= max_frames {
            panic!("ROM run did not finish in {max_frames} frames:\n{}", screen_text(&m).join("\n"));
        }
    }
    m.set_breakpoints(&[]);
    m.set_cpu_speed(1);
    for _ in 0..3 {
        m.run_frame();
    }
    let text = screen_text(&m);
    Outcome { screen: m.save_screen(), report: text[23].clone(), text, frames: frame, border: m.border() }
}

/// Run natively from the same state.
pub fn run_native(bytes: &[u8], events: &[KeyEvent], exact: bool, max_frames: u64) -> (Outcome, zx_basic::Report) {
    let mut m = start(bytes);
    let mut p = zx_basic::compile_from_machine_with(&m, zx_basic::Options { exact_arithmetic: exact })
        .unwrap_or_else(|e| panic!("compile error: {e}"));
    m.set_cpu_held(true);
    let mut frame = 0u64;
    apply_keys(&mut m, events, 0);
    let report = loop {
        match p.run(&mut m, Duration::from_millis(50)) {
            zx_basic::RunState::Finished(r) => break r,
            _ => {}
        }
        m.run_frame();
        frame += 1;
        apply_keys(&mut m, events, frame);
        if frame >= max_frames {
            panic!("native run did not finish in {max_frames} frames:\n{}", screen_text(&m).join("\n"));
        }
    };
    m.run_frame();
    let text = screen_text(&m);
    (Outcome { screen: m.save_screen(), report: text[23].clone(), text, frames: frame, border: m.border() }, report)
}

/// Read the 32x24 character screen as text (ROM font, normal or inverse).
pub fn screen_text(m: &Machine) -> Vec<String> {
    let font = &ROM_48[0x3D00..0x4000];
    let mut lines = Vec::new();
    for row in 0..24u16 {
        let mut s = String::new();
        for col in 0..32u16 {
            let mut cell = [0u8; 8];
            for (i, b) in cell.iter_mut().enumerate() {
                let y = row * 8 + i as u16;
                let addr = 0x4000 | ((y & 0xC0) << 5) | ((y & 7) << 8) | ((y & 0x38) << 2) | col;
                *b = m.peek(addr);
            }
            let found = (0..96).find(|&c| {
                let g = &font[c * 8..c * 8 + 8];
                g == cell || g.iter().zip(cell.iter()).all(|(a, b)| *a == !*b)
            });
            s.push(match found {
                Some(95) => '©',
                Some(c) => (b' ' + c as u8) as char,
                None => '?',
            });
        }
        lines.push(s.trim_end().to_string());
    }
    lines
}

/// Describe the differences between two screens.
pub fn diff(a: &[u8], b: &[u8]) -> String {
    let mut out = String::new();
    let mut n = 0;
    for i in 0..6912 {
        if a[i] != b[i] {
            n += 1;
            if n <= 12 {
                if i < 6144 {
                    let y = ((i >> 8) & 7) | ((i >> 2) & 0x38) | ((i >> 5) & 0xC0);
                    let x = (i & 31) * 8;
                    out += &format!("  pixel byte {i:04X} (x {x}, y {y}): rom {:02X} native {:02X}\n", a[i], b[i]);
                } else {
                    let j = i - 6144;
                    out += &format!("  attr {} (line {}, col {}): rom {:02X} native {:02X}\n", j, j / 32, j % 32, a[i], b[i]);
                }
            }
        }
    }
    format!("{n} bytes differ\n{out}")
}

/// Compile a listing, run it both ways and require identical screens.
pub fn compare_with(listing: &str, events: &[KeyEvent], speed: u32, exact: bool) -> (Outcome, Outcome) {
    let bytes = zx_basic::tokenize_listing(listing).expect("tokenize");
    let rom = run_rom(&bytes, events, speed, 50 * 600);
    let (nat, rep) = run_native(&bytes, events, exact, 50 * 600);
    if rom.screen != nat.screen {
        panic!(
            "screens differ for:\n{listing}\n--- ROM ---\n{}\n--- native ---\n{}\n{}",
            rom.text.join("\n"),
            nat.text.join("\n"),
            diff(&rom.screen, &nat.screen)
        );
    }
    assert_eq!(rom.report, rep.message, "report text");
    assert_eq!(rom.border, nat.border, "border");
    (rom, nat)
}

pub fn compare(listing: &str) -> (Outcome, Outcome) {
    compare_with(listing, &[], 64, false)
}
