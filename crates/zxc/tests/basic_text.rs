//! Strings to Kit text parameters (ERGONOMICS F9): every String passed
//! to a `ptr` text input ends with a 0, without `+ CHR$(0)`; constant
//! text is 0-terminated static data.

use zxc::run::Session;
use zxc::{Options, Profile, SourceFile};

const PROG: &str = r#"DECLARE FUNCTION tlen(t AS UInteger) AS UInteger CONTRACT "count_text(HL=t:ptr) -> HL=n:u16 clobbers AF BC"
DIM a AS String
DIM b AS String
DIM g AS String
' Heap blocks full of non-zero bytes, freed: later strings reuse them.
g = "ZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZ"
a = g + g
b = a + g
a = ""
b = ""
g = ""
POKE 40000, tlen("HELLO")
POKE 40001, tlen("AB" + CHR$(3) + "CD")
a = "XY"
a = a + "Z" + STR$(5)
POKE 40002, tlen(a)
b = "Q"
b = b + "RSTU"
POKE 40003, tlen(b)
b = ""
POKE 40004, tlen(b)
POKE 40005, tlen(a(1 TO 2))
POKE 40006, tlen(a + a)
POKE 40007, tlen("")
ASM
count_text:
        ld bc,0
count_text_l:
        ld a,(hl)
        or a
        jr z,count_text_e
        inc hl
        inc bc
        jr count_text_l
count_text_e:
        ld h,b
        ld l,c
        ret
END ASM
"#;

#[test]
fn text_arguments_are_terminated() {
    for p in [Profile::Debug, Profile::Release] {
        let o = Options { profile: p, ..Options::default() };
        let b = zxc::build_basic(&[SourceFile::new("t.bas", PROG)], &[], &|_, _| None, &o).unwrap_or_else(|e| panic!("{}", e.join("\n")));
        // Constant text is static data, not built at run time.
        assert!(b.asm.contains("__zxc_bz"), "no static text");
        let r = Session::new(&b, None, false).finish(20_000_000);
        assert!(r.returned);
        let got: Vec<u8> = (40000..40008).map(|a| r.machine.peek(a)).collect();
        assert_eq!(got, [5, 5, 4, 5, 0, 2, 8, 0], "{p:?}");
    }
}
