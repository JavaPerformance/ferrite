//! Rules of the dialect that Boriel's documentation leaves open, each
//! settled by an experiment with zxbc 1.19.0 (the development oracle,
//! run only) and kept here as a named test: the program, and the screen
//! zxbc showed for it. zxc must show the same; with zxbc installed
//! (`tools/zxbc-oracle.sh`) each test also checks that zxbc still does.
//! Generated programs and the corpus cover the rest
//! (`basic_corpus.rs`).

use zxc::differ;
use zxc::Options;

/// zxc's screen (and zxbc's, when installed) must start with `want`.
fn check(src: &str, want: &[&str]) {
    let (out, _) = differ::ours(src, &Options::default()).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    assert!(out.returned, "the program did not finish");
    let got: Vec<&str> = out.text.lines().map(str::trim_end).collect();
    assert_eq!(&got[..want.len()], want, "zxc's screen:\n{}", out.text);
    if let Some(t) = differ::theirs(src, &[], &Default::default()) {
        let t = t.unwrap_or_else(|e| panic!("zxbc: {e}"));
        let theirs: Vec<&str> = t.text.lines().map(str::trim_end).collect();
        assert_eq!(&theirs[..want.len()], want, "zxbc's screen changed:\n{}", t.text);
    }
}

/// zxc rejects the program with messages containing `want`; zxbc
/// rejects it too or (for Float) builds it.
fn rejects(src: &str, want: &[&str]) {
    let ds = zxc::check_basic(&[zxc::SourceFile::new("main.bas", src)], &|_, _| None, &Options::default());
    let text: Vec<String> = ds.iter().map(|d| d.to_string()).collect();
    for w in want {
        assert!(text.iter().any(|t| t.contains(w)), "no '{w}' in:\n{}", text.join("\n"));
    }
}

/// A shift by a constant 0 keeps the value. zxbc 1.19.0 does so at 8 and
/// 32 bits and with a variable count of 0, but its 16-bit `SHL 0` / `SHR
/// 0` give unrelated values (4223, 23610 ... from what the registers
/// held) and the program does not get back to BASIC: a zxbc defect, not a
/// rule. This test notices when a zxbc version fixes it.
#[test]
fn shift_by_constant_zero() {
    let src = "DIM a AS Integer = -6765\nDIM c AS UInteger = 1234\nDIM d AS UByte = 200\nDIM e AS Long = 100000\nDIM f AS UByte = 0\nPRINT d SHL 0; \" \"; d SHR 0; \" \"; e SHL 0; \" \"; e SHR 0\nPRINT a SHR f; \" \"; c SHL f; \" \"; e SHR f\nPRINT a SHR 0; \" \"; c SHL 0; \" \"; c SHR 0\n";
    let want = ["200 200 100000 100000", "-6765 1234 100000", "-6765 1234 1234"];
    let (out, _) = differ::ours(src, &Options::default()).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    assert!(out.returned);
    let got: Vec<&str> = out.text.lines().map(str::trim_end).collect();
    assert_eq!(&got[..3], want, "zxc's screen:\n{}", out.text);
    if let Some(t) = differ::theirs(src, &[], &Default::default()) {
        let t = t.unwrap_or_else(|e| panic!("zxbc: {e}"));
        let theirs: Vec<&str> = t.text.lines().map(str::trim_end).collect();
        assert_eq!(&theirs[..2], &want[..2], "zxbc's 8/32-bit and variable shifts changed:\n{}", t.text);
        assert_ne!(theirs[2], want[2], "zxbc now keeps the value: drop the exclusion in zxc_basic::fuzz");
    }
}

/// A shift whose count holds `x OR <a true constant>` (a truth value: 1).
/// zxbc 1.19.0 shifts a variable by it as by 1, but an expression
/// (`-(v)`, `v + 0`, `v * 1`; SHL and SHR, 8 and 16 bits) to 0: a zxbc
/// defect, not a rule (M7's fuzz seed 615). This test notices when a zxbc
/// version fixes it.
#[test]
fn shift_by_a_true_or_count() {
    let src = "DIM v AS UByte = 110\nDIM sb AS Byte = -110\nDIM k AS UInteger = 1\n\
               PRINT sb SHR ((k OR 2730) bAND 15); \" \"; sb SHR (k OR 0)\n\
               PRINT (-(v)) SHR ((k OR 2730) bAND 15); \" \"; (v + 0) SHR (k OR 2730)\n";
    let want = ["-55 -55", "-55 55"];
    let (out, _) = differ::ours(src, &Options::default()).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    assert!(out.returned);
    let got: Vec<&str> = out.text.lines().map(str::trim_end).collect();
    assert_eq!(&got[..2], want, "zxc's screen:\n{}", out.text);
    if let Some(t) = differ::theirs(src, &[], &Default::default()) {
        let t = t.unwrap_or_else(|e| panic!("zxbc: {e}"));
        let theirs: Vec<&str> = t.text.lines().map(str::trim_end).collect();
        assert_eq!(theirs[0], want[0], "zxbc's shift of a variable changed:\n{}", t.text);
        assert_ne!(theirs[1], want[1], "zxbc now shifts the expression too: drop the exclusion in zxc_basic::fuzz");
    }
}

/// 8-bit signed division is |a| / |b| with the divisor's sign; by zero
/// it is -1 for every dividend but -128, which gives 1 (16 and 32 bits:
/// 1 for a negative dividend, else -1).
#[test]
fn byte_division_by_zero() {
    check(
        "DIM z AS Byte = 0\nDIM a AS Byte = -128\nDIM b AS Byte = -1\nDIM c AS Byte = 5\nDIM i AS Integer = -1000\n\
         PRINT a / z; \" \"; b / z; \" \"; c / z; \" \"; i / z; \" \"; a MOD z\n",
        &["1 -1 -1 1 -128"],
    );
}

/// Built-in functions of one argument called without parentheses (`LEN a$`, `CHR$ 65`, `PEEK 40000`): the operand binds tighter than any binary operator, and may be negated.
#[test]
fn functions_without_parentheses() {
    check("DIM s AS String\nPOKE 40000, 10: POKE 40001, 20\ns = CHR$ 65 + \"x\" + STR$ 7 + CHR$ 66\nPRINT PEEK 40000 + 1; \" \"; LEN \"abc\" * 2; \" \"; CODE \"A\" + 1; \" \"; PEEK 40000 + PEEK 40001 * 2; \" \"; s\nPRINT LEN s; \" \"; PEEK(40000 + 1); \" \"; - PEEK 40000; \" \"; CODE s(2 TO)\n", &["11 6 66 50 Ax7B", "4 20 -10 55"]);
}

/// Operator precedence (loosest first): OR, AND, XOR, NOT, comparisons, bOR, bAND/bXOR, SHL/SHR, bNOT, + -, MOD, * /, unary minus, ^.
#[test]
fn precedence() {
    check("PRINT 2 + 3 * 4; \" \"; 1 + 2 SHL 1; \" \"; 6 bAND 3 + 1; \" \"; 1 = 1 bOR 2; \" \"; 10 - 4 MOD 3; \" \"; 2 * 3 MOD 4; \" \"; NOT 0 + 1 = 1\n", &["14 6 4 0 9 2 0"]);
}

/// Integer division truncates; MOD of signed values and of constants is the floor modulo (the sign of the divisor); `/` of constants is exact.
#[test]
fn division_and_mod() {
    check("DIM a AS Integer = -7\nDIM b AS Integer = 2\nDIM u AS UByte = 7\nPRINT a / b; \" \"; a MOD b; \" \"; -7 MOD 2; \" \"; 7 / 2; \" \"; u / 2; \" \"; u MOD 3\n", &["-3 1 1 3.5 3 1"]);
}

/// Byte division and MOD at 8 bits, including -128 / -1.
#[test]
fn byte_division() {
    check("DIM p AS Byte = -128\nDIM q AS Byte = -1\nDIM n AS UByte = 3\nPRINT p / q; \" \"; p MOD q; \" \"; p / 3; \" \"; -127 / q; \" \"; p MOD n\n", &["-128 0 42 -127 2"]);
}

/// SHR of a signed value is arithmetic; shifts keep the left operand's type (UByte wraps); variable counts work at 16 and 32 bits.
#[test]
fn shifts() {
    check("DIM a AS Integer = -16\nDIM u AS UByte = 200\nDIM n AS UByte = 3\nDIM w AS UInteger = 40000\nDIM l AS ULong = 3000000000\nPRINT a SHR 2; \" \"; a SHL 1; \" \"; u SHL 1; \" \"; u SHR n; \" \"; a SHR n\nPRINT w SHR n; \" \"; l SHR n; \" \"; w SHL n; \" \"; l SHL n\n", &["-4 -32 144 25 -2", "5000 375000000 57856 2525163520"]);
}

/// An undeclared variable takes the smallest type of its first value (UByte, Byte, UInteger, ...) and wraps in it afterwards.
#[test]
fn implicit_types() {
    check("a = 200\nb = -1\nc = 1000\na = a + 100\nb = b - 200\nPRINT a; \" \"; b; \" \"; c\n", &["44 55 1000"]);
}

/// DIM with an initialiser and no type takes the initialiser's type.
#[test]
fn dim_initialiser_type() {
    check("DIM b = 300\nb = b + 65300\nPRINT b\n", &["64"]);
}

/// Constant expressions are folded exactly: `/` keeps a fraction, MOD is the floor modulo, AND/OR give an operand, XOR/NOT 0 or 1, bNOT the complement.
#[test]
fn constant_folding() {
    check("PRINT 7 / 2; \" \"; -7 MOD 3; \" \"; 5 AND 3; \" \"; 0 OR 9; \" \"; 5 XOR 0; \" \"; NOT 5; \" \"; bNOT 5; \" \"; 2 ^ 3\n", &["3.5 2 3 9 1 0 -6 8"]);
}

/// PRINT starts at the top left; a comma moves to column 16 or the next line; a quote starts a comment, never a PRINT separator.
#[test]
fn print_position() {
    check("PRINT \"a\", \"b\"\nPRINT \"c\";\nPRINT \"d\" ' a comment\nPRINT ,\"e\"\n", &["a               b", "cd", "                e"]);
}

/// A FOR whose constant bounds never run is left out entirely: the variable keeps its value.
#[test]
fn dead_for() {
    check("DIM i AS UByte = 7\nFOR i = 5 TO 1\n    PRINT \"x\"\nNEXT i\nPRINT i\n", &["7"]);
}

/// An undeclared FOR variable takes a type that holds both bounds.
#[test]
fn for_implicit_type() {
    check("FOR k = 1 TO 300\nNEXT k\nPRINT k\n", &["301"]);
}

/// The 32nd character of a line moves the position to the next line at once: a newline then leaves an empty line.
#[test]
fn wrap_at_32() {
    check("PRINT \"0123456789012345678901234567890X\"\nPRINT \"y\"\n", &["0123456789012345678901234567890X", "", "y"]);
}

/// TAB prints spaces up to the column (on the next line if it is passed); AT outside rows 0-23 or columns 0-32 is ignored, column 32 is the next row.
#[test]
fn tab_and_at() {
    check("PRINT \"abcdef\"; TAB 3; \"X\"; TAB 10; \"Y\"\nPRINT AT 2, 5; \"Z\"; AT 1, 40; \"W\"; AT 3, 32; \"V\"; AT 24, 0; \"U\"\n", &["abcdef", "   X      Y", "     ZW", "", "VU"]);
}

/// STR$ of a Long or ULong is the ROM's Float format: exact up to 99999999, then 8 significant digits with an exponent (PRINT shows every digit).
#[test]
fn str_of_long() {
    check("DIM a AS Long = 123456789\nDIM b AS ULong = 99999999\nDIM c AS Long = -708014935\nPRINT STR$(a); \" \"; STR$(b); \" \"; a\nPRINT STR$(c)\n", &["1.2345679E+8 99999999 123456789", "-7.0801493E+8"]);
}

/// Local variables of a SUB start at 0 (and an empty String) on every call.
#[test]
fn locals_start_at_zero() {
    check("SUB t\n    DIM x AS UInteger\n    DIM y$\n    PRINT x; LEN(y$); \" \";\n    x = 5\n    y$ = \"q\"\nEND SUB\nt\nt\n", &["00 00"]);
}

/// String slices are clamped to the string; an empty range gives an empty string.
#[test]
fn slices_out_of_range() {
    check("DIM s$ = \"hello\"\nPRINT s$(3 TO 1); \"|\"; s$(10 TO 20); \"|\"; s$(2 TO 99); \"|\"; s$(4 TO 4); \"|\"; s$(TO 1)\n", &["||llo|o|he"]);
}

/// A UByte FOR counting down to 0 wraps to 255 and goes on (as zxbc): EXIT FOR ends it.
#[test]
fn ubyte_for_down_to_zero() {
    check("DIM i AS UByte\nDIM n AS UInteger\nFOR i = 2 TO 0 STEP -1\n    n = n + 1\n    IF n = 5 THEN EXIT FOR\nNEXT i\nPRINT n; \" \"; i\n", &["5 254"]);
}

/// CLS fills the screen with the permanent colours; INK 8 keeps what is on the screen.
#[test]
fn ink_8_and_cls() {
    check("PAPER 1: INK 6\nCLS\nPRINT \"x\"; INK 8; \"y\"\n", &["xy"]);
}

/// A FUNCTION without AS, an untyped parameter and DIM without a type or value are Float.
#[test]
fn float_without_type() {
    check("DIM a\nFUNCTION f(x AS UByte)\n    RETURN x * 0.25\nEND FUNCTION\nFUNCTION g(y)\n    RETURN y * 2\nEND FUNCTION\na = f(3)\nPRINT a; \" \"; g(a); \" \"; g(1) / 3\n", &["0.75 1.5 0.66666667"]);
}

/// EXIT SUB and EXIT FUNCTION are not in the dialect (zxbc rejects them): RETURN leaves a SUB.
#[test]
fn exit_sub_is_not_basic() {
    rejects("SUB s\n    EXIT SUB\nEND SUB\ns\n", &["EXIT SUB is not Boriel BASIC"]);
}

/// NOT and bNOT are taken only at their own precedence level: `1 + bNOT a` is a syntax error (as in zxbc).
#[test]
fn prefix_operators_at_their_level() {
    rejects("DIM a AS UByte = 3\nPRINT 75 + bNOT a\n", &["expected an expression"]);
}

/// MOD by a constant power of two on Byte and Integer is a mask, even for
/// negative values (other divisors: |a| MOD |b|); division by the constant
/// 2 is an arithmetic shift (other divisors truncate); Long is unaffected.
#[test]
fn power_of_two_mod_and_halving() {
    check(
        "DIM i AS Integer = -201\nDIM b AS Byte = -101\nDIM l AS Long = -201\nDIM j AS Integer = -3\n\
         PRINT i MOD 4; \" \"; i MOD 1024; \" \"; b MOD 16; \" \"; b MOD 100; \" \"; (i * 1) MOD (2 * 2); \" \"; i MOD -4\n\
         PRINT i / 2; \" \"; j / 2; \" \"; b / 2; \" \"; i / 4; \" \"; i / -2; \" \"; l / 2; \" \"; l MOD 4\n",
        &["3 823 11 1 3 1", "-101 -2 -51 -50 100 -100 1"],
    );
}

/// `0 <= c` and `0 > c`, `c` an equality of Integer or Long values, are
/// `c` and `NOT c` (as zxbc); byte equalities and `<>` compare normally.
#[test]
fn zero_against_a_wide_equality() {
    check(
        "DIM l AS Long = -32768\nDIM i AS Integer = -5\nDIM b AS UByte = 5\n\
         PRINT (0 <= (l = 5)); (0 <= (l = -32768)); (0 <= (i = 5)); (0 > (i = 5)); (0 <= (l = 5) + 0); (0 <= (b = 4)); (0 <= (l <> -32768))\n\
         IF 0 <= (l = 5) THEN PRINT \"y\" ELSE PRINT \"n\"\n",
        &["0101011", "n"],
    );
}

/// `<<` and `>>` are SHL and SHR (zxbc compiles them identically), at
/// their level, signed values shifted arithmetically.
#[test]
fn shift_operators_are_shl_and_shr() {
    check(
        "DIM a AS UByte = 9\nDIM i AS Integer = -64\n\
         PRINT a >> 1; \" \"; a << 2; \" \"; i >> 2; \" \"; a >> 1 + 1; \" \"; (a SHR 1) = (a >> 1)\n",
        &["4 36 -16 2 1"],
    );
}

/// zxbc gathers the constants of a Fixed or Float product or sum one
/// level down, folded exactly (`(c1 * c2) * (x * c3)` is
/// `x * (c1 * c2 * c3)`, `(x * c1) * (x * c2)` is `(x * x) * (c1 * c2)`,
/// `f + 0.1 + 0.2` is `f + 0.3`): the roundings and the wrap of the top
/// byte show it. Not deeper (`x * c1 * x * c2`), not `-`, not through
/// an inner product of another type (`n * 3 * 0.1`, n an Integer).
#[test]
fn constants_gathered_one_level_down() {
    check(
        "DIM x AS Fixed\nDIM y AS Fixed\nDIM f AS Float = 1.7\nDIM g AS Float\n\
         POKE @x, 172: POKE @x + 1, 38: POKE @x + 2, 119: POKE @x + 3, 142\n\
         y = (19.5 * -5.1875) * (x * -11.5): PRINT PEEK(@y + 3); \" \"; PEEK(@y)\n\
         y = -5.1875 * (x * -11.5): PRINT PEEK(@y + 3); \" \"; PEEK(@y)\n\
         y = (x * -5.1875) * (x * -11.5): PRINT PEEK(@y + 3); \" \"; PEEK(@y)\n\
         y = x + 0.1 + 0.1: PRINT PEEK(@y)\n\
         g = f + 0.1 + 0.2: PRINT PEEK(@g); \" \"; PEEK(@g + 4)\n\
         g = f * 0.1 * 0.3: PRINT PEEK(@g + 4)\n\
         y = x * -5.1875 * x * -11.5: PRINT PEEK(@y + 3); \" \"; PEEK(@y)\n\
         y = x - 0.1 - 0.1: PRINT PEEK(@y)\n\
         DIM n AS Integer = 3\n\
         PRINT n * 3 * 0.1; \" \"; 0.1 * n * 3\n",
        &["21 223", "138 5", "212 166", "223", "129 255", "65", "93 246", "122", "0.8999176025390625 0.89996337890"],
    );
}

/// A FOR with constant bounds that cannot run is left out, start
/// assignment included, unless its body has a GOTO or GOSUB at any
/// depth: then the counter gets its start (zxbc 1.19; not for ON ...
/// GOTO).
#[test]
fn loop_that_cannot_run_and_jumps() {
    check(
        "DIM f AS Float = 7\nDIM c AS UInteger = 7\nDIM d AS UInteger = 7\n\
         FOR f = 3 TO 1: GOTO out1: NEXT f\nout1:\n\
         FOR c = 3 TO 1\nIF d = 0 THEN GOSUB sub1\nNEXT c\n\
         FOR d = 3 TO 1: ON d GOTO out2: NEXT d\nout2:\n\
         PRINT f; \" \"; c; \" \"; d\nEND\nsub1:\nRETURN\n",
        &["3 3 7"],
    );
}
