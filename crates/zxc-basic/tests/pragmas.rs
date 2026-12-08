//! `#pragma push(name)` / `pop(name)` (zxbc's option stack, which zxc's
//! libraries use for their own string base and case) and the options
//! that hold from their line on. (Run against zxbc in crates/zxc/tests/
//! basic_library.rs.)

use zxc_basic::{Diagnostic, Severity, Source, compile};

fn diags(src: &str) -> Vec<Diagnostic> {
    match compile(&[Source { path: "main.bas", text: src }], &|_, _| None, &Default::default()) {
        Ok(o) => o.warnings,
        Err(d) => d,
    }
}

fn of(src: &str, sev: Severity) -> Vec<String> {
    diags(src).iter().filter(|d| d.severity == sev && !d.is_extension()).map(|d| d.to_string()).collect()
}

/// Balanced pushes and pops, nested and of different options, say
/// nothing.
#[test]
fn push_and_pop_balance() {
    let src = "#pragma push(string_base)
#pragma string_base = 1
#pragma push(array_base)
#pragma array_base = 1
#pragma push(string_base)
#pragma string_base = 0
#pragma pop(string_base)
#pragma pop(array_base)
#pragma pop(string_base)
#pragma push(explicit)
#pragma explicit = true
DIM s$ AS String
#pragma pop(explicit)
s$ = \"ab\"
PRINT s$(0)
";
    assert_eq!(diags(src).iter().filter(|d| !d.is_extension()).map(|d| d.to_string()).collect::<Vec<_>>(), Vec::<String>::new());
}

/// A pop with no push of that option before it is an error (zxbc 1.19
/// stops with a Python traceback).
#[test]
fn pop_without_push_is_an_error() {
    let e = of("#pragma pop(string_base)\nPRINT 1\n", Severity::Error);
    assert_eq!(e.len(), 1, "{e:?}");
    assert!(e[0].starts_with("main.bas:1:"), "{e:?}");
    assert!(e[0].ends_with("#pragma pop(string_base) without a push(string_base) before it"), "{e:?}");
    // A push of another option does not count; the second pop has none
    // left.
    let e = of("#pragma push(array_base)\n#pragma push(string_base)\n#pragma pop(string_base)\n#pragma pop(string_base)\n#pragma pop(array_base)\n", Severity::Error);
    assert_eq!(e.len(), 1, "{e:?}");
    assert!(e[0].starts_with("main.bas:4:"), "{e:?}");
}

/// A push or pop of a name that is not one of zxc's options is ignored
/// with a warning that lists them (zxbc warns of an unknown pragma).
#[test]
fn push_of_an_unknown_option_is_ignored_with_a_warning() {
    let src = "#pragma push(frobnicate)\n#pragma pop(frobnicate)\nPRINT 1\n";
    assert_eq!(of(src, Severity::Error), Vec::<String>::new());
    let w = of(src, Severity::Warning);
    assert_eq!(w.len(), 2, "{w:?}");
    assert!(
        w[0].ends_with("#pragma push(frobnicate): not an option zxc keeps (array_base, string_base, case_insensitive, explicit, strict); ignored"),
        "{w:?}"
    );
    assert!(w[1].starts_with("main.bas:2:"), "{w:?}");
}

/// `explicit` holds from its line on: a variable used before it needs no
/// DIM, and a pop ends it.
#[test]
fn explicit_holds_from_its_line() {
    let ok = "a = 1\n#pragma push(explicit)\n#pragma explicit = true\nDIM b AS UByte\nb = a\n#pragma pop(explicit)\nc = b\n";
    assert_eq!(of(ok, Severity::Error), Vec::<String>::new());
    let bad = "#pragma push(explicit)\n#pragma explicit = true\nc = 1\n#pragma pop(explicit)\n";
    let e = of(bad, Severity::Error);
    assert!(!e.is_empty() && e.iter().all(|e| e.starts_with("main.bas:3:")), "{e:?}");
    assert!(e[0].ends_with("variable c is not declared (--explicit: use DIM)"), "{e:?}");
}

/// SUBs and FUNCTIONs declared where `case_insensitive` holds (zxc's
/// libraries) answer to any spelling in a case-sensitive program; the
/// program's own names keep their case.
#[test]
fn names_declared_case_insensitive_answer_to_any_case() {
    let src = "#pragma push(case_insensitive)
#pragma case_insensitive = true
FUNCTION Twice(n AS UByte) AS UByte
    RETURN n * 2
END FUNCTION
#pragma pop(case_insensitive)
FUNCTION Thrice(n AS UByte) AS UByte
    RETURN n * 3
END FUNCTION
PRINT Twice(1); TWICE(2); twice(3); Thrice(4)
";
    assert_eq!(of(src, Severity::Error), Vec::<String>::new());
    let e = of(&format!("{src}PRINT THRICE(5)\n"), Severity::Error);
    assert_eq!(e.len(), 1, "{e:?}");
    assert!(e[0].starts_with("main.bas:11:"), "{e:?}");
}
