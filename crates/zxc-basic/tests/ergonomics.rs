//! The ERGONOMICS.md top-10 items M6 owns (BASIC side): the address rule
//! for contract pointers (#2, F2), the logical AND/OR/NOT warning (#3,
//! F3), the record copy rule (#8, F8) and constant text (#9, F9).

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

const PLAY: &str = "DECLARE SUB play(effect AS UInteger) CONTRACT \"sfx_play(HL=effect:ptr) clobbers AF BC DE HL\"\n";

/// #2: an array's name is its address; an 8-bit value for an address
/// is an error that names the fix; constants and UIntegers pass.
#[test]
fn address_rule() {
    let ok = format!("{PLAY}DIM fx(3) AS UByte\nDIM a AS UInteger\nplay(fx)\nplay(@fx(1))\nplay(0)\nplay(a)\nplay(a + 4)\n");
    let e = of(&ok, Severity::Error);
    assert!(e.is_empty(), "{}", e.join("\n"));
    for (call, want) in [
        ("play(b)", "main.bas:5:6: error: play: effect is an address, and b is a UByte (its value); write @b"),
        ("play(fx(0))", "play: effect is an address, and fx(0) is a UByte value; write fx or @fx(0)"),
        ("play(b + 1)", "play: effect is an address, and b + 1 is a UByte value; give an address (@name, or a UInteger)"),
    ] {
        let src = format!("{PLAY}DIM fx(3) AS UByte\nDIM b AS UByte\nb = 1\n{call}\n");
        let e = of(&src, Severity::Error).join("\n");
        assert!(e.contains(want), "{call}: {e}");
    }
}

/// #3: logical AND/OR/NOT on a single-bit constant in a condition.
#[test]
fn logical_operators_on_bits() {
    let src = "CONST RIGHT AS UByte = 16\nDIM k AS UByte\nDIM x AS UByte\n\
               IF k AND RIGHT THEN x = 1\n\
               IF (k bAND 2) = 0 AND x > 0 THEN x = 2\n\
               IF k AND 1 THEN x = 3\n\
               IF k bAND RIGHT THEN x = 4\n\
               WHILE x OR 4\n    x = 0\nWEND\n\
               IF NOT 8 THEN x = 5\n\
               IF k = 2 AND 4 THEN x = 6\n";
    let w = of(src, Severity::Warning);
    assert_eq!(w.len(), 3, "{}", w.join("\n"));
    assert!(
        w[0].contains("main.bas:4:") && w[0].ends_with("AND is logical in BASIC: k AND RIGHT is true whenever k is not 0, as RIGHT (16) is a single bit. For the bit, write (k bAND RIGHT)"),
        "{}",
        w[0]
    );
    assert!(w[1].contains("main.bas:8:") && w[1].ends_with("OR is logical in BASIC: x OR 4 is always true, as 4 is a single bit. For the bit, write (x bOR 4)"), "{}", w[1]);
    assert!(w[2].contains("main.bas:11:") && w[2].contains("NOT is logical in BASIC: NOT 8 is 0"), "{}", w[2]);
}

/// #8: a record reached through a PTR is not copied silently.
#[test]
fn record_copy_rule() {
    let t = "TYPE spr\n    x AS UByte\nEND TYPE\nDIM tbl(3) AS spr\nDIM s AS spr\nDIM p AS spr PTR\n\
             FUNCTION slot(i AS UByte) AS spr PTR\n    RETURN @tbl(i)\nEND FUNCTION\n";
    assert!(of(&format!("{t}s = tbl(1)\np = slot(2)\np.x = 3\n"), Severity::Error).is_empty());
    let e = of(&format!("{t}s = slot(2)\n"), Severity::Error).join("\n");
    assert!(
        e.contains("s = slot(2) would copy the spr record it points to, and changes to s would not reach it: declare s AS spr PTR to use the record itself, or pass it to a SUB with BYREF s AS spr"),
        "{e}"
    );
    assert!(of(&format!("{t}s = p\n"), Severity::Error).join("\n").contains("s = p would copy"));
}
