//! TYPE records (a zxc extension): declarations, fields, PTRs, and the
//! messages for their mistakes. Running programs with records is tested in
//! `crates/zxc/tests/basic_records.rs`.

use zxc_basic::{Diagnostic, Source, compile, check_compat};

fn diags(src: &str) -> Vec<Diagnostic> {
    match compile(&[Source { path: "main.bas", text: src }], &|_, _| None, &Default::default()) {
        Ok(o) => o.warnings,
        Err(d) => d,
    }
}

fn errors(src: &str) -> Vec<String> {
    diags(src).iter().filter(|d| d.is_error()).map(|d| d.to_string()).collect()
}

const POINT: &str = "TYPE point\n    x AS UByte\n    y AS Integer\nEND TYPE\n";

#[test]
fn records_compile() {
    let src = std::env::var("ZXC_RECORDS_SRC").ok().and_then(|p| std::fs::read_to_string(p).ok());
    let src = src.unwrap_or_else(|| {
        format!(
            "{POINT}TYPE thing\n    name(0 TO 3) AS UByte\n    pos AS point\n    speed AS Float\n    next AS thing PTR\nEND TYPE\n\
             DIM a AS thing\nDIM b AS thing\nDIM t(2) AS thing\nDIM p AS thing PTR\n\
             a.pos.x = 7\na.speed = 1.5\na.name(1) = 66\nb = a\np = @t(1)\np.next = @a\np.next.pos.y = -3\n\
             SUB bump(q AS thing, n AS UByte)\n    q.pos.x = q.pos.x + n\nEND SUB\n\
             FUNCTION first() AS thing PTR\n    RETURN @t(2)\nEND FUNCTION\n\
             bump(a, 3)\nbump(t(2), 1)\nPRINT first().pos.x; @a.pos - @a; b.speed * 2\n"
        )
    });
    let e = errors(&src);
    assert!(e.is_empty(), "{}", e.join("\n"));
}

/// Mistakes name the construct, say what was expected and suggest the fix.
#[test]
fn record_mistakes() {
    let cases: &[(&str, &str)] = &[
        ("DIM a AS point\nPRINT a.z\n", "TYPE point has no field z (its fields: x, y)"),
        ("DIM a AS point\nPRINT a\n", "a is a record (TYPE point), not a value: use one of its fields (a.field) or its address (@a)"),
        ("DIM n AS UByte\nPRINT n.x\n", "n is not a record: n.field needs n declared AS a TYPE or a TYPE PTR"),
        ("DIM a AS pointe\n", "TYPE pointe is not declared (declare it with TYPE pointe ... END TYPE before using it)"),
        ("TYPE s\n    t AS String\nEND TYPE\n", "field t is a String, which a record cannot hold"),
        ("DIM a(3) AS point\nPRINT a.x\n", "a is an array: give the element (a(i).field)"),
        ("DIM a AS point\nDIM b AS thing2\n", "TYPE thing2 is not declared"),
        ("FUNCTION f() AS point\nEND FUNCTION\n", "FUNCTION f returns a whole point: return its address instead (AS point PTR)"),
        ("TYPE u\n    p AS point\n    v AS w\nEND TYPE\nTYPE w\n    a AS UByte\nEND TYPE\n", "field v holds a whole w, so TYPE w must be complete (END TYPE) before TYPE u"),
        ("DIM a AS point = 3\n", "a point's initial value is the list of its fields: => {...}"),
        ("TYPE q\n    a AS UByte\n", "TYPE q without END TYPE"),
    ];
    for (src, want) in cases {
        let all = format!("{POINT}{src}");
        let e = errors(&all);
        assert!(e.iter().any(|m| m.contains(want)), "{src}: no '{want}' in:\n{}", e.join("\n"));
    }
}

/// TYPE, a TYPE PTR, DECLARE EXTERN and CONTRACT are zxc extensions:
/// `check --compat` names them (zxbc 1.19 rejects all four); a plain
/// build does not warn.
#[test]
fn extensions_are_reported_by_compat_only() {
    let src = format!(
        "{POINT}DIM p AS point PTR\nDECLARE EXTERN frames AS UInteger AT \"frames\"\n\
         DECLARE FUNCTION spr(slot AS UByte) AS point PTR _\n    CONTRACT \"spr(A=slot:u8) -> HL=p:ptr\"\nPRINT spr(1).x\n"
    );
    assert!(diags(&src).iter().all(|d| !d.is_extension()));
    let c = check_compat(&[Source { path: "main.bas", text: &src }], &|_, _| None, &Default::default());
    for code in ["Z0101", "Z0102", "Z0103", "Z0104"] {
        assert!(c.iter().any(|d| d.code == Some(code)), "no {code} in {c:?}");
    }
    assert!(c.iter().all(|d| !d.is_error()), "{c:?}");
}
