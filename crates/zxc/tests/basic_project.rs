//! BASIC in projects (`zxc::project`): a BASIC main, BASIC with C and asm
//! sources (calls both ways), a C main calling BASIC FUNCTIONs, `[basic]`
//! options, errors at their files and lines, and the zxbc fallback with
//! its compatibility-gap log.

use std::collections::HashMap;
use std::io;

use zx_pack::include::{MANIFEST, read_manifest};
use zxc::project::{ProjectBuild, build_project};
use zxc::run::{Session, screen_text};

fn files(list: &[(&str, &str)]) -> impl Fn(&str) -> io::Result<Vec<u8>> {
    let map: HashMap<String, Vec<u8>> = list.iter().map(|(k, v)| (k.to_string(), v.as_bytes().to_vec())).collect();
    move |p: &str| map.get(p).cloned().ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "not found"))
}

fn build(list: &[(&str, &str)]) -> Result<ProjectBuild, zx_pack::ProjectFailure> {
    let read = files(list);
    let m = read_manifest(&read)?;
    build_project(&m, &read)
}

/// Run as from `RANDOMIZE USR` (interrupts on) and read the screen.
fn run_screen(b: &ProjectBuild) -> String {
    let r = Session::new(&b.build, None, true).finish(20_000_000);
    assert!(r.returned, "the program did not return");
    screen_text(&r.machine)
}

#[test]
fn basic_main_with_c_and_asm() {
    for opt in ["debug", "balanced"] {
        let manifest = format!(
            "name = \"mixed\"\nsource = \"main.bas\"\nsources = [\"util.c\", \"fx.asm\", \"lib.bas\"]\nformats = [\"tap\"]\n\n[compile]\nopt = \"{opt}\"\n"
        );
        let main_bas = "\
#include \"util.bi\"
DECLARE FUNCTION add7(x AS UInteger) AS UInteger CONTRACT \"add7(HL=x:u16) -> HL=r:u16\"
DIM n AS UInteger = 5
n = twice(n)
PRINT \"twice: \"; n
PRINT \"add7: \"; add7(n)
PRINT \"lib: \"; triple(n)
";
        let util_bi = "DECLARE FUNCTION twice(x AS UInteger) AS UInteger\nDECLARE FUNCTION triple(x AS UInteger) AS UInteger\n";
        let util_c = "unsigned twice(unsigned x)\n{\n    return x + x;\n}\n";
        let lib_bas = "FUNCTION triple(x AS UInteger) AS UInteger\n    RETURN x * 3\nEND FUNCTION\n";
        let fx = ";@ add7(HL=x:u16) -> HL=r:u16\n;@   clobbers F DE\nadd7:\n        ld de,7\n        add hl,de\n        ret\n";
        let b = build(&[
            (MANIFEST, &manifest),
            ("main.bas", main_bas),
            ("util.bi", util_bi),
            ("util.c", util_c),
            ("lib.bas", lib_bas),
            ("fx.asm", fx),
        ])
        .unwrap_or_else(|e| panic!("{e}"));
        assert!(b.output.file("mixed.tap").is_some_and(|t| t.len() > 100));
        assert!(b.gaps.is_empty());
        let s = run_screen(&b);
        let lines: Vec<&str> = s.lines().map(str::trim_end).collect();
        assert_eq!(lines[..3], ["twice: 10", "add7: 17", "lib: 30"], "{opt}\n{s}");
        // Debug info covers BASIC, C and asm.
        let d = &b.build.debug;
        assert!(!d.breakpoints("main.bas", 4).is_empty(), "{opt}");
        assert!(!d.breakpoints("lib.bas", 2).is_empty(), "{opt}");
        assert!(!d.breakpoints("util.c", 3).is_empty(), "{opt}");
        let lines: Vec<(String, usize)> = (1..=b.build.origins.len()).filter_map(|l| b.origin(l)).collect();
        assert!(lines.iter().any(|(f, l)| f == "main.bas" && *l == 4), "{opt}");
    }
}

#[test]
fn c_main_calls_basic() {
    let manifest = "name = \"cb\"\nsource = \"main.c\"\nsources = [\"maths.bas\"]\nformats = [\"tap\"]\n";
    let main_c = "unsigned char clampb(int x);\nunsigned sumto(unsigned n);\nint main(void)\n{\n    return sumto(10) + clampb(300) + clampb(-4);\n}\n";
    let maths = "\
FUNCTION clampb(x AS Integer) AS UByte
    IF x < 0 THEN RETURN 0
    IF x > 255 THEN RETURN 255
    RETURN x
END FUNCTION

FUNCTION sumto(n AS UInteger) AS UInteger
    DIM s, i AS UInteger
    FOR i = 1 TO n
        s = s + i
    NEXT i
    RETURN s
END FUNCTION
";
    let b = build(&[(MANIFEST, manifest), ("main.c", main_c), ("maths.bas", maths)]).unwrap_or_else(|e| panic!("{e}"));
    let r = Session::new(&b.build, None, false).finish(1_000_000);
    assert!(r.returned);
    assert_eq!(r.bc, 55 + 255);
    // Statements outside SUBs are an error when C is the main program.
    let e = build(&[(MANIFEST, manifest), ("main.c", main_c), ("maths.bas", &format!("{maths}PRINT 1\n"))]).unwrap_err();
    assert!(e.errors.iter().any(|e| e.file == "maths.bas" && e.line == 14), "{e}");
}

#[test]
fn basic_options_and_errors() {
    let manifest = "name = \"opts\"\nsource = \"main.bas\"\nformats = [\"tap\"]\n[basic]\narray_base = 1\nstring_base = 1\n";
    let main = "DIM a(3) AS UByte => {7, 8, 9}\nDIM s$ = \"abc\"\nPRINT a(1); s$(1)\n";
    let b = build(&[(MANIFEST, manifest), ("main.bas", main)]).unwrap_or_else(|e| panic!("{e}"));
    assert!(run_screen(&b).starts_with("7a "));
    // A user error is never handed to the fallback.
    let bad = "DIM a AS UByte\na = \nPRINT b$ + 1\n";
    let e = build(&[(MANIFEST, manifest), ("main.bas", bad)]).unwrap_err();
    assert!(e.errors.iter().any(|e| e.file == "main.bas" && e.line == 2), "{e}");
}

/// A program with a feature zxc lacks (array parameters were the example
/// until M6.5 built them; now `basic.bas`, the one library include zxc
/// has no version of): an error naming it with `fallback = "none"`;
/// built by zxbc (when installed) with the gap logged otherwise.
#[test]
fn zxbc_fallback_logs_gaps() {
    let main = "\
#include <basic.bas>
DIM v(2) AS UByte => {4, 5, 6}
DIM i AS UByte
FOR i = 0 TO 2
    PRINT v(i);
NEXT i
PRINT \" \"
";
    let off = "name = \"gap\"\nsource = \"main.bas\"\nformats = [\"tap\"]\n[basic]\nfallback = \"none\"\n";
    let e = build(&[(MANIFEST, off), ("main.bas", main)]).unwrap_err();
    assert!(e.errors.iter().any(|e| e.line == 1 && e.message.contains("[B0114]") && e.message.contains("M6")), "{e}");
    let on = "name = \"gap\"\nsource = \"main.bas\"\nformats = [\"tap\"]\n";
    if zxc::zxbc::find().is_none() {
        eprintln!("zxbc not installed (tools/zxbc-oracle.sh): fallback build skipped");
        return;
    }
    let b = build(&[(MANIFEST, on), ("main.bas", main)]).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(b.gaps.len(), 1, "{:?}", b.gaps);
    assert!(b.gaps[0].starts_with("main.bas:1:1: [B0114]"), "{:?}", b.gaps);
    let log = &b.generated.iter().find(|(p, _)| p == "build/compat-gaps.log").unwrap().1;
    assert!(log.contains("main.bas:1:1: [B0114]"), "{log}");
    assert!(b.build.warnings.iter().any(|w| w.contains("built by zxbc")));
    assert!(b.output.file("gap.tap").is_some());
    assert!(run_screen(&b).starts_with("456 "));
}

/// `@label`: the address of a label in running code (an assembler label
/// placed there), of ASM code no statement reaches (kept as its own
/// piece), and errors for unknown or unreachable labels.
#[test]
fn label_addresses() {
    let build = |src: &str| zxc::build_basic(&[zxc::SourceFile::new("main.bas", src)], &[], &|_, _| None, &zxc::Options::default());
    let src = "\
DIM a AS UInteger
DIM b AS UInteger
DIM c AS UInteger
a = @mid
POKE 40000, 1
mid:
b = @mid
c = check()
END
FUNCTION check() AS UInteger
    RETURN PEEK(@value)
    value:
    ASM
        defb 77
    END ASM
END FUNCTION
";
    let b = build(src).unwrap_or_else(|e| panic!("{}", e.join("\n")));
    let r = Session::new(&b, None, true).finish(1_000_000);
    assert!(r.returned);
    let word = |n: &str| {
        let a = b.symbol(n).unwrap_or_else(|| panic!("no {n}"));
        r.machine.peek(a) as u16 | (r.machine.peek(a + 1) as u16) << 8
    };
    let mid = b.symbol("__zxc_lbl_main_mid").expect("the label's symbol");
    assert_eq!((word("_a"), word("_b"), word("_c")), (mid, mid, 77));
    let main = b.symbol("_main").unwrap();
    assert!(mid > main && b.symbol("__zxc_lbl_check_value").is_some());
    // Errors.
    let e = build("PRINT @nowhere\n").unwrap_err().join("\n");
    assert!(e.contains("@nowhere: not a variable, SUB, FUNCTION or label"), "{e}");
    let e = build("PRINT @dead\nEND\ndead:\nPRINT 1\n").unwrap_err().join("\n");
    assert!(e.contains("main.bas:1:7") && e.contains("no statement reaches label dead"), "{e}");
}
