//! More programs compared with the ROM: PRINT corners, the lower screen,
//! control codes, CLEAR/RUN, jumps, errors, and longer type-in style
//! programs.
mod common;
use common::*;

#[test]
fn print_corners() {
    compare(
        "10 PRINT \"0123456789ABCDEF0123456789ABCDEF\";\"wrap\"\n\
         20 PRINT ,\"c\",\"d\";,\"e\"\n\
         30 PRINT TAB 40;\"t\";TAB 0;\"u\";TAB 31;\"v\"\n\
         40 PRINT AT -3,-4;\"neg\"\n\
         50 PRINT CHR$ 22+CHR$ 12+CHR$ 3;\"ctl\";CHR$ 16+CHR$ 2;\"red\";CHR$ 6;\"comma\"\n\
         60 PRINT CHR$ 245;CHR$ 197;\"x\";CHR$ 128;CHR$ 143;CHR$ 133;CHR$ 1;CHR$ 8;\"b\"\n\
         70 PRINT \"a\"''\"b\"\n\
         80 PRINT AT 14,30;\"abcdef\"",
    );
}

#[test]
fn lower_screen() {
    compare(
        "10 PRINT #1;\"lower\"\n\
         20 PRINT #0;AT 1,5;\"bottom\"\n\
         30 PRINT \"upper\"\n\
         40 POKE 23659,0: PRINT AT 22,0;\"line 22\": POKE 23659,2\n\
         50 PRINT AT 23,0;\"x\"",
    );
}

#[test]
fn over_inverse_text() {
    compare(
        "10 PRINT AT 2,2;\"OVERWRITE\"\n\
         20 PRINT AT 2,2; OVER 1;\"_________\"\n\
         30 PRINT AT 3,0; INVERSE 1;\"inv\"; INVERSE 0;\"norm\"\n\
         40 OVER 1: PRINT AT 3,0;\"inv\": OVER 0\n\
         50 PAPER 9: INK 1: PRINT \"p9\": INK 9: PAPER 2: PRINT \"i9\"",
    );
}

#[test]
fn clear_and_run() {
    compare(
        "10 LET a=a+1\n\
         20 PRINT \"pass\"\n\
         30 IF a<3 THEN GO TO 10\n",
    );
    compare(
        "10 IF x=1 THEN STOP\n\
         20 LET x=1: DIM d(5): LET d(1)=7\n\
         30 PRINT \"before clear\"\n\
         40 CLEAR\n\
         50 PRINT x",
    );
    compare("5 LET n=n+1\n10 PRINT \"run \";n\n20 IF n<2 THEN RUN\n");
    compare("10 PRINT \"once\": LET z=1: IF z THEN RUN 30\n20 PRINT \"no\"\n30 PRINT \"thirty\";z");
}

#[test]
fn jumps() {
    compare("10 GO TO 25\n20 PRINT \"twenty\"\n30 PRINT \"thirty\"");
    compare("10 PRINT \"a\": GO TO 9999");
    compare("10 GO TO 70000");
    compare("10 GO SUB 30: PRINT \"ret\": STOP\n30 PRINT \"sub\": RETURN");
    compare("10 GO SUB 20\n20 PRINT \"x\";: RETURN");
    compare("10 IF 1 THEN PRINT \"a\": PRINT \"b\": IF 0 THEN PRINT \"c\": PRINT \"d\"\n20 PRINT \"e\"");
    compare("10 FOR i=1 TO 3: IF i=2 THEN NEXT i\n20 PRINT i: NEXT i");
    compare("10 FOR i=1 TO 3: GO SUB 100: NEXT i: STOP\n100 PRINT i;: RETURN");
}

#[test]
fn more_errors() {
    for p in [
        "10 DIM a(3): PRINT a(0)",
        "10 DIM a(3): PRINT a(-1)",
        "10 DIM a(2,2): PRINT a(1)",
        "10 DIM a(2,2): PRINT a(1,1,1)",
        "10 PRINT a(1)",
        "10 DIM b$(2,3): PRINT b$",
        "10 LET b$=\"x\": PRINT b$(2 TO 3)",
        "10 DIM a(70000)",
        "10 DIM a(100,100)",
        "10 PRINT VAL \"1+\"",
        "10 PRINT VAL \"q\"",
        "10 PRINT 1E38*10",
        "10 PRINT EXP 100",
        "10 PRINT ASN 2",
        "10 PRINT (-2)^2",
        "10 PRINT 0^-1",
        "10 BORDER 8",
        "10 PRINT AT 0,32;\"x\"",
        "10 PRINT AT 24,0;\"x\"",
        "10 PRINT TAB -1;\"x\"",
        "10 POKE 70000,1",
        "10 POKE 30000,256",
        "10 PRINT #4;\"x\"",
        "10 PRINT FLASH 2;\"x\"",
        "10 CIRCLE 128,88,100",
        "10 DRAW 300,0",
        "10 PLOT -1,0: PRINT \"neg plot ok\"",
        "10 DEF FN f(x)=x\n20 PRINT FN f(\"s\")",
        "10 CLEAR 100",
        "10 RANDOMIZE -1",
    ] {
        compare(p);
    }
}

#[test]
fn string_arrays_and_slices() {
    compare(
        "10 DIM a$(3,4,5)\n\
         20 LET a$(2,3)=\"hello world\": LET a$(1,1,2)=\"Z\"\n\
         30 PRINT a$(2,3);\"|\";a$(2,3,2 TO 4);\"|\";a$(1,1);\"|\";a$(2)(1 TO 3)\n\
         40 LET s$=\"abcdef\": LET s$(2 TO 4)=\"XY\": PRINT s$\n\
         50 LET s$( TO 2)=\"1234\": PRINT s$;LEN s$\n\
         60 DIM t$(4): LET t$(2)=\"Q\": PRINT t$;\"|\";LEN t$\n\
         70 LET u$=\"\": PRINT LEN u$;u$=\"\";CODE u$",
    );
}

#[test]
fn numbers_print_edges() {
    compare(
        "10 PRINT 0.1*3;1E-5*3;-1E-38;65535*65536;2^31;2^24+1;1/7;-1/7\n\
         20 PRINT 99999999;999999999;9999999.9;0.00001;0.0001234;12345.678\n\
         30 PRINT STR$ 1E10;\"|\";STR$ -0.001;\"|\";VAL \"1E3\";VAL \".5E-2\";VAL \"1.\"\n\
         40 PRINT 1E15;1E-15;1.5E20;-2.5E-20;3E30",
    );
}

#[test]
fn bouncing_ball() {
    compare(
        "10 LET x=0: LET y=0: LET dx=1: LET dy=1: BORDER 1: PAPER 1: INK 6: CLS\n\
         20 FOR n=1 TO 300\n\
         30 PRINT AT y,x;\" \"\n\
         40 LET x=x+dx: LET y=y+dy\n\
         50 IF x=0 OR x=31 THEN LET dx=-dx: BEEP .001,10\n\
         60 IF y=0 OR y=21 THEN LET dy=-dy\n\
         70 PRINT AT y,x; INK 2;\"O\"\n\
         80 NEXT n\n\
         90 PRINT AT 10,10; FLASH 1;\"GAME OVER\"",
    );
}

#[test]
fn sine_plot() {
    compare(
        "10 FOR x=0 TO 255\n\
         20 PLOT x,88+80*SIN (x/128*PI)\n\
         30 NEXT x\n\
         40 PLOT 0,88: DRAW 255,0: PLOT 128,0: DRAW 0,175",
    );
}

#[test]
fn sieve_program() {
    compare(
        "10 LET n=500: DIM f(n)\n\
         20 FOR i=2 TO SQR n\n\
         30 IF f(i) THEN GO TO 60\n\
         40 FOR j=i*i TO n STEP i: LET f(j)=1: NEXT j\n\
         60 NEXT i\n\
         70 FOR i=2 TO n: IF NOT f(i) THEN PRINT i;\" \";\n\
         80 NEXT i",
    );
}

#[test]
fn maze_with_rnd() {
    compare(
        "10 RANDOMIZE 7: BORDER 0: PAPER 0: INK 7: CLS\n\
         20 FOR y=0 TO 20: FOR x=0 TO 31\n\
         30 PRINT AT y,x;CHR$ (128+(RND>.5)*3+(RND>.7)*12);\n\
         40 NEXT x: NEXT y",
    );
}

#[test]
fn text_adventure_style() {
    compare(
        "10 DIM r$(4,20): DIM e(4,4)\n\
         20 FOR i=1 TO 4: READ r$(i): FOR j=1 TO 4: READ e(i,j): NEXT j: NEXT i\n\
         30 LET p=1: FOR m=1 TO 6: READ d\n\
         40 PRINT \"You are in the \";r$(p)\n\
         50 IF e(p,d)=0 THEN PRINT \"You can't go that way.\": GO TO 70\n\
         60 LET p=e(p,d)\n\
         70 NEXT m\n\
         80 PRINT \"Final: \";r$(p)\n\
         100 DATA \"hall\",2,0,3,0,\"kitchen\",0,1,0,0\n\
         110 DATA \"garden\",0,0,0,1,\"cellar\",0,0,0,0\n\
         120 DATA 1,2,1,3,4,4",
    );
}

#[test]
fn colour_bars() {
    compare(
        "10 FOR p=0 TO 7: FOR b=0 TO 1\n\
         20 PRINT PAPER p; BRIGHT b; INK 7-p;\" P\";p;\" B\";b;\" \";\n\
         30 NEXT b: NEXT p\n\
         40 FOR i=0 TO 7: PLOT INK i;i*30,100: DRAW INK i; PAPER 7-i;20,50: NEXT i",
    );
}

#[test]
fn udg_definition() {
    compare(
        "10 FOR i=0 TO 7: READ b: POKE USR \"a\"+i,b: NEXT i\n\
         20 DATA 24,60,126,219,255,36,90,165\n\
         30 FOR i=1 TO 10: PRINT INK i/2;\"\\a\";: NEXT i\n\
         40 POKE 23675,0: POKE 23676,60: PRINT \"\\a\"",
    );
}

/// A program typed on the ROM's own editor (keywords from K mode, the
/// ROM inserting the hidden numbers), compiled from memory.
#[test]
fn typed_on_the_rom() {
    use zx::Key::*;
    let mut m = boot();
    for _ in 0..100 {
        m.run_frame();
    }
    let line1: &[&[zx::Key]] = &[&[N1], &[N0], &[P], &[N2], &[Sym, B], &[N3], &[Sym, O], &[Sym, P], &[A], &[B], &[C], &[Sym, P], &[Enter]];
    let line2: &[&[zx::Key]] = &[&[N2], &[N0], &[F], &[I], &[Sym, L], &[N1], &[Sym, F], &[N3], &[Sym, Z], &[P], &[I], &[Sym, Z], &[N], &[I], &[Enter]];
    for keys in line1.iter().chain(line2.iter()) {
        tap(&mut m, keys);
    }
    for _ in 0..10 {
        m.run_frame();
    }
    let prog = m.peek(23635) as u16 | (m.peek(23636) as u16) << 8;
    let vars = m.peek(23627) as u16 | (m.peek(23628) as u16) << 8;
    let bytes: Vec<u8> = (prog..vars).map(|a| m.peek(a)).collect();
    assert!(bytes.len() > 10, "program not typed: {bytes:02X?}\n{}", screen_text(&m).join("\n"));
    let rom = run_rom(&bytes, &[], 64, 1000);
    let (nat, _) = run_native(&bytes, &[], false, 1000);
    assert_eq!(rom.screen, nat.screen, "\n{}\n{}", rom.text.join("\n"), nat.text.join("\n"));
    assert_eq!(rom.text[0], "6abc");
}

/// After a native run the ROM editor takes over with the variables in
/// place: type PRINT on the ROM and see them.
#[test]
fn hand_back_to_the_rom() {
    use zx::Key::*;
    let bytes = zx_basic::tokenize_listing(
        "10 LET a=5: LET long name=-1.5: LET b$=\"hi\": DIM c(3): LET c(2)=7: DIM d$(2,3): LET d$(2)=\"xyz\"\n\
         20 FOR i=1 TO 3: NEXT i: FOR k=1 TO 9: GO TO 30\n\
         30 STOP",
    )
    .unwrap();
    let mut m = start(&bytes);
    let mut p = zx_basic::compile_from_machine(&m).unwrap();
    m.set_cpu_held(true);
    let r = loop {
        if let zx_basic::RunState::Finished(r) = p.run(&mut m, std::time::Duration::from_millis(20)) {
            break r;
        }
        m.run_frame();
    };
    assert_eq!(r.message, "9 STOP statement, 30:1");
    zx_basic::return_to_editor(&mut m);
    m.set_cpu_held(false);
    for _ in 0..20 {
        m.run_frame();
    }
    // PRINT a;b$;c(2);d$(2);i;k;longname
    let keys: &[&[zx::Key]] = &[
        &[P], &[A], &[Sym, O], &[B], &[Sym, N4], &[Sym, O], &[C], &[Sym, N8], &[N2], &[Sym, N9], &[Sym, O],
        &[D], &[Sym, N4], &[Sym, N8], &[N2], &[Sym, N9], &[Sym, O], &[I], &[Sym, O], &[K], &[Sym, O],
        &[L], &[O], &[N], &[G], &[N], &[A], &[M], &[E], &[Enter],
    ];
    for k in keys {
        tap(&mut m, k);
    }
    for _ in 0..20 {
        m.run_frame();
    }
    let text = screen_text(&m);
    assert_eq!(text[0], "5hi7xyz41-1.5", "screen:\n{}", text.join("\n"));
    assert!(text[23].starts_with("0 OK, 0:1"), "screen:\n{}", text.join("\n"));
    // CONTINUE resumes after the STOP: NEXT k runs to the end of line 30
    tap(&mut m, &[C]);
    tap(&mut m, &[Enter]);
    for _ in 0..20 {
        m.run_frame();
    }
    let text = screen_text(&m);
    assert!(text[23].starts_with("0 OK, 30:1"), "screen:\n{}", text.join("\n"));
}

#[test]
fn unsupported_statements_are_compile_errors() {
    for (src, what) in [
        ("10 PRINT 1\n20 LPRINT 2", "LPRINT"),
        ("10 SAVE \"x\"", "SAVE"),
        ("10 LOAD \"\"", "LOAD"),
        ("10 LIST", "LIST"),
        ("10 NEW", "NEW"),
        ("10 COPY", "COPY"),
        ("10 OPEN #4,\"k\"", "OPEN #"),
        ("10 CLOSE #4", "CLOSE #"),
        ("10 MERGE \"\"", "MERGE"),
        ("10 VERIFY \"\"", "VERIFY"),
        ("10 LLIST", "LLIST"),
        ("10 CAT", "CAT"),
        ("10 FORMAT \"a\"", "FORMAT"),
        ("10 MOVE \"a\",\"b\"", "MOVE"),
        ("10 ERASE \"a\"", "ERASE"),
        ("10 CONTINUE", "CONTINUE"),
        ("10 RANDOMIZE USR 30000", "USR"),
    ] {
        match zx_basic::compile_listing(src) {
            Err(e) => assert!(e.message.contains(what) && e.message.contains("not supported natively"), "{src}: {e}"),
            Ok(_) => panic!("{src} compiled"),
        }
    }
    let e = zx_basic::compile_listing("10 PRINT 1\n20 PRINT \"a\" \"b\"").err().unwrap();
    assert_eq!((e.line, e.statement), (20, 1));
}

/// A long program (many lines and jump targets) compiles in reasonable
/// time and runs like the ROM.
#[test]
fn large_program() {
    let mut src = String::new();
    for i in 0..400 {
        let n = 10 + i * 10;
        src += &match i % 5 {
            0 => format!("{n} LET a{i}={i}: LET s=s+a{i}\n"),
            1 => format!("{n} IF s>{} THEN GO SUB 9000\n", i * 3),
            2 => format!("{n} FOR q=1 TO 2: LET t=t+q: NEXT q\n"),
            3 => format!("{n} LET b$=(STR$ s)( TO 1)\n"),
            _ => format!("{n} IF t>{} THEN GO TO {}\n", i * 2, n + 10),
        };
    }
    src = format!("1 LET s=0: LET t=0\n{src}8000 PRINT s;\" \";t;\" \";b$;\" \";g: STOP\n9000 LET g=g+1: RETURN\n");
    let src = src.replace("9000 LET g=g+1", "9000 LET g=g+1");
    let src = format!("0 LET g=0\n{src}");
    let t = std::time::Instant::now();
    let p = zx_basic::compile_listing(&src);
    let dt = t.elapsed();
    assert!(p.is_ok(), "{:?}", p.err());
    eprintln!("compile of {} lines: {:?}", src.lines().count(), dt);
    compare(&src);
}

#[test]
fn val_with_variables() {
    compare(
        "10 LET x=3: LET y$=\"ab\": DIM q(2): LET q(2)=9\n\
         20 PRINT VAL \"x*2+q(2)\";VAL$ \"y$+y$\";VAL \"SIN 0\";VAL \"  1.5e1 \"\n\
         30 DEF FN d(n)=n*2: PRINT VAL \"FN d(x)\"",
    );
}

#[test]
fn lower_screen_grows() {
    compare(
        "10 FOR i=1 TO 21: PRINT i: NEXT i\n\
         20 FOR i=1 TO 5: PRINT #1;\"low \";i: NEXT i\n\
         30 PRINT \"after\"",
    );
}

/// A character set copied to RAM and changed, selected with CHARS.
#[test]
fn custom_character_set() {
    compare(
        "10 FOR i=0 TO 767: POKE 60000+i,PEEK (15616+i): NEXT i\n\
         20 FOR i=0 TO 7: POKE 60000+8*(CODE \"A\"-32)+i,255-PEEK (60000+8*(CODE \"A\"-32)+i): NEXT i\n\
         30 LET c=60000-256: POKE 23606,c-256*INT (c/256): POKE 23607,INT (c/256)\n\
         40 PRINT \"ABBA\";SCREEN$ (0,0);SCREEN$ (0,1)\n\
         50 POKE 23606,0: POKE 23607,60: PRINT \"ABBA\";SCREEN$ (0,0)",
    );
}
