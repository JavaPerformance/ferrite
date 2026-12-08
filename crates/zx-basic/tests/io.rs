mod common;
use common::*;
use zx::Key;

/// Key events that type `text` (lowercase letters, digits, space, a few
/// symbols, '\n' = ENTER) from `start`, 4 frames down, 4 up per key.
fn typing(start: u64, text: &str) -> Vec<KeyEvent> {
    let mut v = Vec::new();
    let mut f = start;
    for ch in text.chars() {
        let keys: Vec<Key> = match ch {
            'a'..='z' => vec![letter(ch)],
            '0'..='9' => vec![digit(ch)],
            ' ' => vec![Key::Space],
            '\n' => vec![Key::Enter],
            '*' => vec![Key::Sym, Key::B],
            '+' => vec![Key::Sym, Key::K],
            '-' => vec![Key::Sym, Key::J],
            '.' => vec![Key::Sym, Key::M],
            '<' => vec![Key::Caps, Key::N0], // DELETE
            _ => panic!("typing {ch:?}"),
        };
        for &k in &keys {
            v.push(KeyEvent { frame: f, key: k, down: true });
        }
        for &k in &keys {
            v.push(KeyEvent { frame: f + 4, key: k, down: false });
        }
        f += 8;
    }
    v
}

fn letter(c: char) -> Key {
    use Key::*;
    [A, B, C, D, E, F, G, H, I, J, K, L, M, N, O, P, Q, R, S, T, U, V, W, X, Y, Z][(c as u8 - b'a') as usize]
}

fn digit(c: char) -> Key {
    use Key::*;
    [N0, N1, N2, N3, N4, N5, N6, N7, N8, N9][(c as u8 - b'0') as usize]
}

#[test]
fn inkey_with_keys() {
    let ev: Vec<KeyEvent> = press(30, 20, Key::A).into_iter().chain(press(80, 10, Key::N7)).collect();
    compare_with(
        "10 PRINT \"press\"\n\
         20 LET k$=INKEY$: IF k$=\"\" THEN GO TO 20\n\
         30 PRINT \"got \";k$;CODE k$\n\
         40 IF INKEY$<>\"\" THEN GO TO 40\n\
         50 IF INKEY$=\"\" THEN GO TO 50\n\
         60 PRINT \"then \";INKEY$",
        &ev,
        1,
        false,
    );
}

#[test]
fn input_typing() {
    let mut ev = typing(20, "bob\n");
    ev.extend(typing(80, "42\n"));
    ev.extend(typing(130, "hi there\n"));
    ev.extend(typing(230, "3\n"));
    ev.extend(typing(260, "4*5\n"));
    ev.extend(typing(310, "1.5\n"));
    let (rom, _) = compare_with(
        "10 INPUT \"Name? \";n$\n\
         20 INPUT \"Age? \";a\n\
         30 PRINT n$;\" is \";a\n\
         40 INPUT LINE l$: PRINT l$;\"|\"\n\
         50 INPUT \"x=\";x;\" y=\";y: PRINT x+y\n\
         60 DIM q(3): INPUT q(2): PRINT q(2)",
        &ev,
        1,
        false,
    );
    assert_eq!(rom.text[0], "bob is 42");
}

#[test]
fn input_delete_and_expr() {
    let mut ev = typing(20, "12<3\n");
    ev.extend(typing(80, "zz\n"));
    compare_with("10 INPUT a: PRINT a\n20 INPUT b: PRINT b", &ev, 1, false);
}

#[test]
fn pause_and_frames() {
    // At real speed the ROM's own RUN and CLS can span a frame boundary,
    // so allow 10 or 11 frames there; natively it is exactly 10.
    let src = "10 LET t=PEEK 23672+256*PEEK 23673\n\
         20 PAUSE 10\n\
         30 LET d=PEEK 23672+256*PEEK 23673-t: PRINT d=10 OR d=11\n\
         40 PAUSE 0: PRINT \"key\"";
    compare_with(src, &press(60, 10, Key::Space), 1, false);
    let bytes = zx_basic::tokenize_listing("10 LET t=PEEK 23672: PAUSE 10: PRINT PEEK 23672-t").unwrap();
    let (nat, _) = run_native(&bytes, &[], false, 500);
    assert_eq!(nat.text[0], "10");
}

#[test]
fn beep_waits() {
    let bytes = zx_basic::tokenize_listing("10 BEEP 0.2,0: BEEP 0.1,12: BEEP .01,-5: PRINT \"done\"").unwrap();
    let (nat, rep) = run_native(&bytes, &[], false, 500);
    assert_eq!(rep.message, "0 OK, 10:4");
    assert_eq!(nat.text[0], "done");
    // the program waited for most of the 0.31 s of sound
    assert!(nat.frames >= 12, "frames {}", nat.frames);
    compare_with("10 BEEP 0.2,0: BEEP 0.1,12: BEEP .01,-5: PRINT \"done\"", &[], 1, false);
    compare("10 BEEP 1,70");
    compare("10 BEEP 11,0");
}

#[test]
fn break_key() {
    let ev = [
        KeyEvent { frame: 20, key: Key::Caps, down: true },
        KeyEvent { frame: 20, key: Key::Space, down: true },
        KeyEvent { frame: 40, key: Key::Caps, down: false },
        KeyEvent { frame: 40, key: Key::Space, down: false },
    ];
    compare_with("10 PRINT \"loop\"\n20 GO TO 20", &ev, 1, false);
}

#[test]
fn exact_mode_suite() {
    for p in [
        "10 FOR a=-11 TO 12: PRINT SGN a*9^a,: NEXT a",
        "10 FOR i=0 TO 1 STEP 0.1: PRINT i;\" \";: NEXT i: PRINT i",
        "10 PRINT SIN 1;COS 1;TAN 1;ATN 1;ASN .5;ACS .5;LN 2;EXP 1;SQR 2;2^0.5;10^-3",
        "10 LET s=0: FOR i=1 TO 100: LET s=s+1/i: NEXT i: PRINT s;INT (s*1E6)",
        "10 PRINT INT (0.1*3*10);0.1+0.2;1/3*3;INT (SQR 16);INT (2^3)",
    ] {
        compare_with(p, &[], 64, true);
    }
}

#[test]
fn input_at_and_long_prompts() {
    let mut ev = typing(20, "7\n");
    ev.extend(typing(80, "hello\n"));
    ev.extend(typing(160, "5\n"));
    compare_with(
        "10 PRINT AT 18,0;\"upper text near the bottom\"\n\
         20 INPUT AT 0,0;\"first? \";a\n\
         30 INPUT \"a prompt long enough to need more than one line: \";b$\n\
         40 INPUT (\"value \"+STR$ a);\" again: \";c\n\
         50 PRINT a;b$;c",
        &ev,
        1,
        false,
    );
}

/// The lower screen while typing an INPUT value is the same as the ROM
/// editor's (prompt, echoed text, flashing cursor), frame by frame.
#[test]
fn input_display_while_typing() {
    fn view(bytes: &[u8], ev: &[KeyEvent], frames: u64, native: bool) -> Vec<u8> {
        let mut m = start(bytes);
        let mut p = if native { Some(zx_basic::compile_from_machine(&m).unwrap()) } else { None };
        if native {
            m.set_cpu_held(true);
        }
        for f in 0..frames {
            for e in ev.iter().filter(|e| e.frame == f) {
                m.key(e.key, e.down);
            }
            if let Some(p) = &mut p {
                p.run(&mut m, std::time::Duration::from_millis(10));
            }
            m.run_frame();
        }
        m.save_screen()
    }
    let bytes = zx_basic::tokenize_listing("10 INPUT \"Name? \";n$;\" age \";a\n20 PRINT n$").unwrap();
    let mut ev = typing(10, "bob\n4");
    ev.extend(typing(60, "<"));
    for frames in [5, 30, 45, 58, 70] {
        let r = view(&bytes, &ev, frames, false);
        let n = view(&bytes, &ev, frames, true);
        assert!(r == n, "frame {frames}:\n{}", diff(&r, &n));
    }
}

#[test]
fn throttle_slows_loops() {
    let bytes = zx_basic::tokenize_listing("10 FOR i=1 TO 200: NEXT i: PRINT i").unwrap();
    let mut m = start(&bytes);
    let mut p = zx_basic::compile_from_machine(&m).unwrap();
    p.set_throttle(Some(20));
    m.set_cpu_held(true);
    let mut frames = 0;
    while !matches!(p.run(&mut m, std::time::Duration::from_millis(10)), zx_basic::RunState::Finished(_)) {
        m.run_frame();
        frames += 1;
    }
    assert!((9..=11).contains(&frames), "frames {frames}");
}

/// Exact mode matches the ROM where f64 does not.
#[test]
fn exact_mode_rom_quirks() {
    for p in [
        "10 PRINT INT (0.1*3*10);0.1+0.2=0.3;INT (SQR 25);SQR 2*SQR 2=2;2^3=8;INT (2^3);EXP LN 10;10^2=100",
        "10 LET s=0: FOR i=1 TO 1000: LET s=s+0.001: NEXT i: PRINT s;\" \";s=1",
        "10 PRINT SIN PI;\" \";COS (PI/2);\" \";ATN 1*4=PI;1/3*3=1;INT (1/3*3);100*1.1;INT (100*1.1)",
        "10 FOR x=0 TO 2 STEP 1/3: PRINT x;\" \";: NEXT x",
    ] {
        compare_with(p, &[], 64, true);
    }
}

/// A rejected INPUT entry shows the ROM's flashing '?' and can be fixed.
#[test]
fn input_rejected_entry() {
    fn view(bytes: &[u8], ev: &[KeyEvent], frames: u64, native: bool) -> Vec<u8> {
        let mut m = start(bytes);
        let mut p = if native { Some(zx_basic::compile_from_machine(&m).unwrap()) } else { None };
        if native {
            m.set_cpu_held(true);
        }
        for f in 0..frames {
            for e in ev.iter().filter(|e| e.frame == f) {
                m.key(e.key, e.down);
            }
            if let Some(p) = &mut p {
                p.run(&mut m, std::time::Duration::from_millis(10));
            }
            m.run_frame();
        }
        m.save_screen()
    }
    let bytes = zx_basic::tokenize_listing("10 INPUT a: PRINT a").unwrap();
    let mut ev = typing(10, "2+\n");
    ev.extend(typing(60, "3\n"));
    for frames in [35, 50, 64] {
        let r = view(&bytes, &ev, frames, false);
        let n = view(&bytes, &ev, frames, true);
        assert!(r == n, "frame {frames}:\n{}", diff(&r, &n));
    }
    compare_with("10 INPUT a: PRINT a", &ev, 1, false);
}
