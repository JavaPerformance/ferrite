//! M10b: the front-end items (docs/compilers/PROGRESS.md, "M10b"): byte
//! multiplies by constants without the multiply helper, `1 << n` on bytes
//! from a table, records passed to PTR parameters without `@`, the
//! PRINT-item keywords as names.

mod common;

use common::*;
use zxc::run::Session;
use zxc::{Build, Options, Profile, SourceFile};

/// Debug, release, release without `--next` (the back end's `mul8` off).
fn profiles() -> [(&'static str, Options); 3] {
    [
        ("debug", Options { profile: Profile::Debug, ..Options::default() }),
        ("release", Options { profile: Profile::Release, ..Options::default() }),
        ("release, next off", Options { profile: Profile::Release, next: false, ..Options::default() }),
    ]
}

fn basic(src: &str, o: &Options) -> Build {
    zxc::build_basic(&[SourceFile::new("t.bas", src)], &[], &|_, _| None, o).unwrap_or_else(|e| panic!("{}\n{src}", e.join("\n")))
}

fn basic_screen(b: &Build) -> String {
    let r = Session::new(b, None, false).finish(50_000_000);
    assert!(r.returned, "did not return");
    zxc::run::screen_text(&r.machine)
}

fn c(src: &str, o: &Options) -> Build {
    zxc::build_c(&[SourceFile::new("t.c", src)], &[], &|_, _| None, o).unwrap_or_else(|e| panic!("{}\n{src}", e.join("\n")))
}

/// Code lines that call `name` (not its definition).
fn calls(b: &Build, name: &str) -> usize {
    b.asm.lines().filter(|l| l.trim_start().starts_with("call") && l.contains(name)).count()
}

const MULS: [u8; 9] = [3, 5, 6, 7, 10, 37, 200, 251, 255];

/// Item 1: `x * K` on a UByte or Byte (K a constant) is shifts and adds in
/// every profile: no `__zxc_mul16` (whose module links the 32-bit
/// multiplies too); the values are the wrapped products.
#[test]
fn byte_times_constant_needs_no_helper() {
    let mut src = String::from("DIM i AS UInteger\nDIM x AS UByte\nDIM b AS Byte\nDIM s AS UInteger\nDIM t AS Integer\n");
    src += "FOR i = 0 TO 255 STEP 3\n  x = i\n  b = i\n";
    for k in MULS {
        src += &format!("  s = s + x * {k}\n  t = t + b * {k}\n");
    }
    src += "NEXT i\nPRINT s; \" \"; t\n";
    let (mut s, mut t) = (0u16, 0i16);
    for i in (0..=255u16).step_by(3) {
        for k in MULS {
            s = s.wrapping_add((i as u8).wrapping_mul(k) as u16);
            t = t.wrapping_add((i as u8 as i8).wrapping_mul(k as i8) as i16);
        }
    }
    for (name, o) in profiles() {
        let b = basic(&src, &o);
        assert_eq!(calls(&b, "__zxc_mul16"), 0, "{name}: a multiply helper is called\n{}", b.asm);
        let text = basic_screen(&b);
        assert_eq!(text.lines().next().map(str::trim_end), Some(format!("{s} {t}").as_str()), "{name}");
    }
    // C: the same on unsigned char (promoted to int; narrowed in release).
    let mut csrc = String::from("unsigned char r[16];\nint main(void) { unsigned s = 0; for (unsigned i = 0; i < 256; i += 3) { unsigned char x = i;\n");
    for k in MULS {
        csrc += &format!("    r[0] = x * {k}; s += r[0];\n");
    }
    csrc += "  } return s; }\n";
    let mut want = 0u16;
    for i in (0..256u16).step_by(3) {
        for k in MULS {
            want = want.wrapping_add((i as u8).wrapping_mul(k) as u16);
        }
    }
    for (name, o) in profiles() {
        let b = c(&csrc, &o);
        assert_eq!(calls(&b, "__zxc_mul16"), 0, "C {name}\n{}", b.asm);
        assert_eq!(run_machine(&b, 50_000_000).unwrap(), want, "C {name}");
    }
}

/// Item 2: `1 << n` with a variable n, byte results (C's `(u8)(1 << i)`,
/// `near |= 1 << i`, `near & (1 << k)`; BASIC's UByte shift) and counts
/// known to be under 8 (`1 << (r & 3)`): the runtime's `__zxc_bit8` table,
/// not `__zxc_shl16`. Counts of 8 or more give 0 in a byte.
#[test]
fn one_shifted_by_a_variable_uses_the_table() {
    let csrc = "typedef unsigned char u8;
u8 cnt[24] = {0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23};
u8 near;
unsigned wide;
int main(void) {
    unsigned s = 0;
    for (u8 i = 0; i < 24; i++) {
        u8 k = cnt[i];
        near = 0;
        near |= 1 << k;
        s += near;
        if (near & (1 << (k ^ 1)))
            s += 1000;
        if ((u8)(1 << k) == 0)
            s += 7;
        wide = 1 << (k & 3);
        s += wide * 3;
    }
    return s;
}
";
    let mut want = 0u16;
    for i in 0..24u16 {
        let k = i; // cnt[i] = i
        let near = if k < 8 { 1u16 << k } else { 0 };
        want = want.wrapping_add(near);
        let other = if (k ^ 1) < 8 { 1u16 << (k ^ 1) } else { 0 };
        if near & other != 0 {
            want = want.wrapping_add(1000);
        }
        if near == 0 {
            want = want.wrapping_add(7);
        }
        want = want.wrapping_add((1u16 << (k & 3)) * 3);
    }
    for (name, o) in profiles() {
        let b = c(csrc, &o);
        assert_eq!(calls(&b, "__zxc_shl16"), 0, "C {name}: shifts by a call\n{}", b.asm);
        assert!(b.asm.contains("__zxc_bit8"), "C {name}: no table");
        assert_eq!(run_machine(&b, 50_000_000).unwrap(), want, "C {name}");
        // The interpreter reads the table's bytes from the IR (the fuzzers
        // compare against it).
        let r = zxc_ir::interp::run(&b.module, "main", &[]).unwrap().0;
        assert_eq!(r.map(|x| x as u16), Some(want), "C {name}: interpreter");
    }
    // BASIC: a UByte shift is a byte; a count over 7 gives 0.
    let bsrc = "DIM i AS UByte\nDIM r AS UByte\nDIM s AS UInteger\nFOR i = 0 TO 20\n  r = 1 << i\n  s = s + r + (1 << (i bAND 3))\nNEXT i\nPRINT s\n";
    let want: u16 = (0..=20u16).map(|i| if i < 8 { 1 << i } else { 0 } + (1 << (i & 3))).sum();
    for (name, o) in profiles() {
        let b = basic(bsrc, &o);
        assert_eq!(calls(&b, "__zxc_shl16"), 0, "BASIC {name}\n{}", b.asm);
        let text = basic_screen(&b);
        assert_eq!(text.lines().next().map(str::trim_end), Some(want.to_string().as_str()), "BASIC {name}");
    }
}

/// A 16-bit `1 << n` whose high byte is read keeps the helper (the table
/// holds bytes only).
#[test]
fn a_word_shift_keeps_the_helper() {
    let src = "unsigned w; unsigned char n; int main(void) { n = 9; w = 1 << n; return w; }";
    for (name, o) in profiles() {
        let b = c(src, &o);
        assert_eq!(run_machine(&b, 1_000_000).unwrap(), 512, "{name}");
        assert!(!b.asm.contains("__zxc_bit8"), "{name}");
    }
}

const RECS: &str = "TYPE pt
  x AS UByte
  y AS UByte
END TYPE
TYPE box
  a AS pt
  b AS pt
END TYPE
TYPE other
  z AS UByte
END TYPE
DIM a AS pt
DIM arr(3) AS pt
DIM bx AS box
DIM o AS other
DECLARE FUNCTION psum(p AS pt PTR) AS UByte CONTRACT \"psum(HL=p:ptr) -> A=r:u8 clobbers F HL\"
FUNCTION bsum(p AS pt PTR) AS UByte
  RETURN p.x + p.y
END FUNCTION
a.x = 3: a.y = 4
arr(1).x = 10: arr(1).y = 20
bx.b.x = 100: bx.b.y = 1
PRINT bsum(a); \" \"; bsum(@a); \" \"; bsum(arr(1)); \" \"; bsum(@arr(1)); \" \"; bsum(bx.b)
PRINT psum(a); \" \"; psum(@a); \" \"; psum(arr(1)); \" \"; psum(bx.b)
ASM
psum:
        ld a,(hl)
        inc hl
        add a,(hl)
        ret
END ASM
";

/// Item 3: a record for a PTR parameter (a BASIC FUNCTION's `T PTR`, a
/// contract routine's `ptr`) is passed by its address without `@`;
/// `@rec` still works; a record of another TYPE is an error.
#[test]
fn records_pass_to_pointer_parameters() {
    for (name, o) in profiles() {
        let b = basic(RECS, &o);
        let text = basic_screen(&b);
        let lines: Vec<&str> = text.lines().map(str::trim_end).collect();
        assert_eq!(&lines[..2], ["7 7 30 30 101", "7 7 30 101"], "{name}:\n{text}");
    }
    let bad = RECS.replace("PRINT psum(a)", "PRINT bsum(o)\nPRINT psum(a)");
    let e = zxc::build_basic(&[SourceFile::new("t.bas", &bad)], &[], &|_, _| None, &Options::default()).err().expect("an error");
    assert!(e.iter().any(|m| m.contains("bsum: p takes a pt PTR, and o is a record of TYPE other")), "{e:?}");
}

/// Item 4: AT, TAB, INK, PAPER, BRIGHT, FLASH, INVERSE, OVER, BOLD and
/// ITALIC are names where a keyword cannot stand; where one can (a PRINT
/// item, a colour statement) the keyword wins, and a bare one in PRINT is
/// a clear error.
#[test]
fn print_keywords_are_names_where_unambiguous() {
    let src = "CONST AT = 22
CONST INK = 16
DIM over AS UByte
DIM tab AS UByte
SUB put(flash AS UByte)
  tab = tab + flash
END SUB
over = AT + INK
tab = over
put(over + 1)
INK 2
PAPER 7
ink2 = INK
PRINT AT 1, 0; INK 1; (over); \" \"; (tab); \" \"; (INK); \" \"; ink2 + over
";
    for (name, o) in profiles() {
        let b = basic(src, &o);
        let text = basic_screen(&b);
        assert_eq!(text.lines().nth(1).map(str::trim_end), Some("38 77 16 54"), "{name}:\n{text:?}");
    }
    for (bad, msg) in [
        ("DIM ink AS UByte\nink = 3\nPRINT ink\n", "INK starts a PRINT item here (INK and its value); to print a variable named ink, write (ink)"),
        ("DIM at AS UByte\nPRINT 1; at; 2\n", "AT starts a PRINT item here (AT and its value); to print a variable named at, write (at)"),
        ("SUB bold(x AS UByte)\nEND SUB\n", "bold cannot name a SUB: BOLD (...) at the start of a statement is the colour statement BOLD"),
        ("DIM ink(3) AS UByte\n", "ink cannot name an array: INK (...) at the start of a statement is the colour statement INK"),
        ("FUNCTION tab(x AS UByte) AS UByte\nRETURN x\nEND FUNCTION\n", "tab cannot name a FUNCTION: TAB (...) at the start of a PRINT item is PRINT's TAB"),
    ] {
        let e = zxc::build_basic(&[SourceFile::new("t.bas", bad)], &[], &|_, _| None, &Options::default()).err().expect("an error");
        assert!(e.iter().any(|m| m.contains(msg)), "{bad}: {e:?}");
    }
}
