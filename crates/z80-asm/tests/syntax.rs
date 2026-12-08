//! Syntax, expressions, symbols, directives and error reporting.

use z80_asm::{AsmError, Assembly, assemble, assemble_with};

fn asm(src: &str) -> Assembly {
    match assemble(src) {
        Ok(a) => a,
        Err(e) => panic!("{src}\n{}", e.iter().map(|e| e.to_string()).collect::<Vec<_>>().join("\n")),
    }
}

/// All output bytes (the test programs are contiguous).
fn bytes(src: &str) -> Vec<u8> {
    let a = asm(src);
    assert!(a.chunks.len() <= 1, "{:?}", a.chunks);
    a.chunks.into_iter().flat_map(|(_, b)| b).collect()
}

fn errors(src: &str) -> Vec<AsmError> {
    match assemble(src) {
        Ok(a) => panic!("expected errors in:\n{src}\ngot {:?}", a.chunks),
        Err(e) => e,
    }
}

/// (line, column, message fragment)
fn assert_errors(src: &str, expected: &[(usize, usize, &str)]) {
    let errs = errors(src);
    let shown = errs.iter().map(|e| e.to_string()).collect::<Vec<_>>().join("\n");
    assert_eq!(errs.len(), expected.len(), "{src}\n{shown}");
    for (e, (line, col, frag)) in errs.iter().zip(expected) {
        assert!(
            e.line == *line && e.column == *col && e.message.contains(frag),
            "expected {line}:{col} '{frag}', got {e}\nall:\n{shown}"
        );
    }
}

#[test]
fn numbers_and_characters() {
    assert_eq!(
        bytes(" db 10, $1F, #1F, 0x1F, 01Fh, 1Fh+0, %101, 0b101, 101b, 'A', \"B\", -1, ~0"),
        vec![10, 0x1F, 0x1F, 0x1F, 0x1F, 0x1F, 5, 5, 5, 65, 66, 0xFF, 0xFF]
    );
    // A hex number must start with a digit: "FFh" is an identifier.
    assert_eq!(bytes("FFh equ 3\n db FFh, 0FFh"), vec![3, 255]);
}

#[test]
fn expressions() {
    let a = asm(r#"
v1 equ 2+3*4            ; 14
v2 equ (2+3)*4          ; 20
v3 equ 100/7 + 100%7    ; 14+2
v4 equ 1<<4 | 1         ; 17
v5 equ $F0 & $3C ^ $FF  ; ((F0&3C)^FF) = 0xCF
v6 equ -5 + 10          ; 5
v7 equ ~$00FF & $FFFF   ; $FF00
v8 equ (3 > 2) + (3 < 2) + (2 == 2) + (2 != 2) + (2 <= 2) + (3 >= 4) + (1 = 1) + (1 <> 1)
v9 equ high($1234) + low $1234 * 2
v10 equ $ABCD >> 4
v11 equ !0 + !5 + (1 && 2) + (0 || 0)
v12 equ -(-7)
"#);
    for (name, v) in [
        ("v1", 14),
        ("v2", 20),
        ("v3", 16),
        ("v4", 17),
        ("v5", 0xCF),
        ("v6", 5),
        ("v7", 0xFF00),
        ("v8", 4),
        ("v9", 0x12 + 0x34 * 2),
        ("v10", 0xABC),
        ("v11", 2),
        ("v12", 7),
    ] {
        assert_eq!(a.symbol(name), Some(v), "{name}");
    }
}

#[test]
fn current_address() {
    assert_eq!(bytes(" org $8000\n dw $, $+2\n jr $"), vec![0x00, 0x80, 0x02, 0x80, 0x18, 0xFE]);
    let a = asm(" org 30000\nstart: ds 10\nlen equ $-start");
    assert_eq!(a.symbol("len"), Some(10));
}

#[test]
fn labels_and_forward_references() {
    let a = asm("        org $8000
start:  jp later           ; forward
        ld hl,table+2
here    nop                ; label in column 1 without a colon
later:  ld a,(value)
        call nz,here
        ret
table   db 1,2,3
value   equ table+1
        end start");
    assert_eq!(a.symbol("start"), Some(0x8000));
    assert_eq!(a.symbol("here"), Some(0x8006));
    assert_eq!(a.symbol("later"), Some(0x8007));
    assert_eq!(a.symbol("table"), Some(0x800E));
    assert_eq!(a.symbol("value"), Some(0x800F));
    assert_eq!(a.entry, Some(0x8000));
    assert_eq!(
        a.chunks,
        vec![(
            0x8000,
            vec![0xC3, 0x07, 0x80, 0x21, 0x10, 0x80, 0x00, 0x3A, 0x0F, 0x80, 0xC4, 0x06, 0x80, 0xC9, 1, 2, 3]
        )]
    );
    // Chains of forward EQUs and an ORG that depends on a later symbol.
    let a = asm(" org base\nx: dw y\ny equ z+1\nz equ w*2\nw equ 4\nbase equ $9000");
    assert_eq!(a.chunks, vec![(0x9000, vec![9, 0])]);
}

#[test]
fn local_labels() {
    let a = asm("        org $8000
first:  ld b,3
.loop:  djnz .loop
        jr second.loop
COUNT   equ 5               ; EQU does not open a new scope
        jr .loop
second: ld b,COUNT
.loop   djnz .loop
        jr first.loop");
    assert_eq!(a.symbol("first.loop"), Some(0x8002));
    assert_eq!(a.symbol("second.loop"), Some(0x800A));
    assert_eq!(a.bytes_at(0x8002), Some(0x10));
    assert_eq!(a.bytes_at(0x8003), Some(0xFE)); // djnz to itself
    assert_eq!(a.bytes_at(0x8007), Some(0xFA)); // jr .loop of "first" (0x8002 - 0x8008)
    assert_eq!(a.bytes_at(0x800D), Some(0xF4)); // jr first.loop (0x8002 - 0x800E)
}

#[test]
fn case_insensitive_mnemonics_case_sensitive_labels() {
    assert_eq!(bytes(" LD A,B\n ld a,b\n Ld A,b"), vec![0x78, 0x78, 0x78]);
    let a = asm("Loop: nop\nloop: nop\n jp Loop\n jp loop");
    assert_eq!(a.symbol("Loop"), Some(0));
    assert_eq!(a.symbol("loop"), Some(1));
    assert_errors(
        "Loop: nop\n jp LOOP",
        &[(2, 5, "undefined symbol 'LOOP' (symbols are case-sensitive: did you mean 'Loop'?)")],
    );
}

#[test]
fn directives() {
    assert_eq!(
        bytes(" defb 1\n byte 2\n dw $1234\n defw 1,2\n word -1"),
        vec![1, 2, 0x34, 0x12, 1, 0, 2, 0, 0xFF, 0xFF]
    );
    assert_eq!(bytes(" ds 3\n defs 2,$AA\n block 1,-1"), vec![0, 0, 0, 0xAA, 0xAA, 0xFF]);
    assert_eq!(bytes(" dm \"Hi\"\n defm 'it''s'"), b"Hiit's".to_vec());
    assert_eq!(bytes(r#" db "a\tb\\\"\x41\0", 'x'+1, "Z"+128"#), vec![b'a', 9, b'b', b'\\', b'"', 0x41, 0, b'y', 0xDA]);
    assert_eq!(bytes(" dz \"ab\""), vec![b'a', b'b', 0]);
    assert_eq!(bytes(" dc \"ab\",\"c\""), vec![b'a', b'b' | 0x80, b'c' | 0x80]);
    assert_eq!(bytes(" db \"©£\""), vec![0x7F, 0x60]);
    // ALIGN pads with zeros (or the fill byte).
    let a = asm(" org $8001\n align 4\n db 1\n align 8,$FF\n db 2");
    assert_eq!(a.chunks, vec![(0x8001, vec![0, 0, 0, 1, 0xFF, 0xFF, 0xFF, 2])]);
    // EQU / = / DEFL: = and DEFL may be redefined, EQU may not.
    let a = asm("x = 1\n db x\nx = x+1\n db x\ny defl 7\ny defl 8\n db y");
    assert_eq!(a.chunks, vec![(0, vec![1, 2, 8])]);
    // ENT marks the entry point; END stops assembly.
    let a = asm(" org $9000\n nop\nmain: ent\n ret\n end\n this is not assembled");
    assert_eq!(a.entry, Some(0x9001));
    // Several ORGs make several chunks, in address order.
    let a = asm(" org $C000\n db 2\n org $8000\n db 1\n org $8001\n db 3");
    assert_eq!(a.chunks, vec![(0x8000, vec![1, 3]), (0xC000, vec![2])]);
    assert_eq!(a.bytes_at(0x8001), Some(3));
    assert_eq!(a.bytes_at(0x8002), None);
    // Dotted spellings and several statements on a line.
    assert_eq!(bytes(" .org 5\n .db 1 : nop : ld a,2"), vec![1, 0, 0x3E, 2]);
    // ASSERT
    asm("x equ 5\n assert x == 5");
    assert_errors("x equ 5\n assert x > 5", &[(2, 2, "assertion failed")]);
}

#[test]
fn conditional_assembly() {
    let src = "DEBUG equ 1
        if DEBUG
          db 1
          if DEBUG > 1
            db 2
          else
            db 3
          endif
        else
          db 4
          this line is never assembled ; no error
        endif
        ifdef DEBUG
          db 5
        endif
        ifndef DEBUG
          db 6
        endif
        if later         ; forward reference in IF
          db 7
        endif
later   equ 1";
    assert_eq!(bytes(src), vec![1, 3, 5, 7]);
    assert_errors(" if 1\n nop", &[(1, 2, "IF without ENDIF")]);
    assert_errors(" endif", &[(1, 2, "ENDIF without IF")]);
    assert_errors(" else", &[(1, 2, "ELSE without IF")]);
    assert_errors(" if 1\n else\n else\n endif", &[(3, 2, "second ELSE")]);
}

#[test]
fn incbin() {
    let files = |name: &str| (name == "data.bin").then(|| vec![1, 2, 3, 4, 5]);
    let a = assemble_with(" org 100\n incbin \"data.bin\"\n incbin \"data.bin\",3\n incbin \"data.bin\",1,2", &files)
        .unwrap();
    assert_eq!(a.chunks, vec![(100, vec![1, 2, 3, 4, 5, 4, 5, 2, 3])]);
    let e = assemble_with(" incbin \"nope.bin\"\n incbin \"data.bin\",4,2", &files).unwrap_err();
    assert_eq!(e.len(), 2);
    assert_eq!((e[0].line, e[0].column), (1, 2));
    assert!(e[0].message.contains("cannot read file 'nope.bin'"));
    assert!(e[1].message.contains("outside 'data.bin'"));
    assert!(assemble(" incbin \"x\"").is_err());
}

#[test]
fn index_and_relative_operands() {
    assert_eq!(
        bytes(" ld a,(ix+5)\n ld a,(iy-3)\n ld (ix),a\n ld (ix + 2*3 - 1),$12\n ld b,(ix-128)\n ld c,(iy+127)"),
        vec![0xDD, 0x7E, 5, 0xFD, 0x7E, 0xFD, 0xDD, 0x77, 0, 0xDD, 0x36, 5, 0x12, 0xDD, 0x46, 0x80, 0xFD, 0x4E, 0x7F]
    );
    // Parenthesised immediate vs memory operand.
    assert_eq!(bytes(" ld a,(2)+1\n ld a,(2)\n ld hl,(1+2)*3"), vec![0x3E, 3, 0x3A, 2, 0, 0x21, 9, 0]);
    // Relative jumps wrap around the address space like the CPU.
    assert_eq!(asm(" org $FFFE\n jr 0").chunks, vec![(0xFFFE, vec![0x18, 0x00])]);
    assert_eq!(asm(" org 0\n jr $FFFE").chunks, vec![(0, vec![0x18, 0xFC])]);
    assert_eq!(bytes(" org 100\n jr 100+129\n jr 100+2-128+2"), vec![0x18, 127, 0x18, 0x80]);
}

#[test]
fn error_positions() {
    let src = "        org $8000
start:  ld a,undefined
        ld b,300
        jr far
        ld (ix+200),a
        ld b,(1234)
        frobnicate a
        ld a,(hl
        db \"unterminated
start:  nop
        ld ixh,h
        bit 8,a
        rst $10+1
        ds -1
        db 1/0
        ld a,b+1
        im 3
        out (c),1
        org $FFFF
        dw 1
far     equ $8200
        ret pe,a";
    assert_errors(
        src,
        &[
            (2, 14, "undefined symbol 'undefined'"),
            (3, 14, "byte value 300 out of range"),
            (4, 12, "relative jump out of range"),
            (5, 15, "index offset 200 out of range (-128..127)"),
            (6, 12, "ld b,(1234) is not a Z80 instruction"),
            (7, 9, "unknown instruction or directive 'frobnicate'"),
            (8, 17, "missing ')'"),
            (9, 12, "unterminated string"),
            (10, 1, "'start' is already defined (line 2)"),
            (11, 12, "ld ixh,h is not a Z80 instruction"),
            (12, 13, "bit number 8 out of range"),
            (13, 13, "RST 17"),
            (14, 9, "DS size -1 out of range"),
            (15, 13, "division by zero"),
            (16, 14, "register b cannot be used in an expression"),
            (17, 12, "interrupt mode 3 out of range"),
            (18, 17, "only OUT (C),0"),
            (20, 9, "output goes past address $FFFF"),
            (22, 13, "ret pe,a is not a Z80 instruction"),
        ],
    );
    // Errors are reported for every line, and parsing goes on after a bad line.
    let e = errors(" nop\n ld a,\n ld q,1\n nop");
    assert_eq!(e.iter().map(|e| e.line).collect::<Vec<_>>(), vec![2, 3]);
    assert!(e[0].message.contains("missing operand"), "{}", e[0]);
    assert!(e[1].message.contains("ld q,1 is not a Z80 instruction"), "{}", e[1]);
    // A misplaced label gets a hint.
    let e = errors("  loop djnz loop");
    assert!(e[0].message.contains("a label must start in column 1 or end with ':'"), "{}", e[0]);
    // Local label not found: the full name is shown.
    let e = errors("main: jr .nowhere");
    assert!(e[0].message.contains("undefined local label '.nowhere' (looked for 'main.nowhere')"), "{}", e[0]);
    assert_eq!(e[0].to_string(), "1:10: undefined local label '.nowhere' (looked for 'main.nowhere')");
    // A register cannot be a label.
    assert_errors("hl: nop", &[(1, 1, "register name")]);
    // EQU without a label, redefining an EQU.
    assert_errors(" equ 5", &[(1, 2, "EQU needs a label")]);
    assert_errors("x equ 1\nx equ 2", &[(2, 1, "'x' is already defined (line 1)")]);
}

#[test]
fn listing() {
    let src = "        org $8000\nstart:  ld a,1 ; comment\n\n        dw start\nend_    equ 3";
    let a = asm(src);
    let l: Vec<(usize, u16, Vec<u8>)> = a.listing.iter().map(|l| (l.line, l.address, l.bytes.clone())).collect();
    assert_eq!(
        l,
        vec![
            (1, 0x8000, vec![]),
            (2, 0x8000, vec![0x3E, 1]),
            (3, 0x8002, vec![]),
            (4, 0x8002, vec![0x00, 0x80]),
            (5, 0x8004, vec![])
        ]
    );
    assert_eq!(a.listing[1].source, "start:  ld a,1 ; comment");
    assert_eq!(a.symbols, vec![("end_".to_string(), 3), ("start".to_string(), 0x8000)]);
}

#[test]
fn convergence_failure_is_reported() {
    // An ORG that depends on code after it, with no fixed point.
    let e = errors(" org x\n nop\nx: equ $ + 1");
    assert!(e.iter().any(|e| e.message.contains("still change")), "{e:?}");
}

#[test]
fn tap_layout() {
    let a = asm(" org $8000\n ld a,1\n ret\n org $C000\n db 9\n end $8000");
    let tap = a.to_tap("demo");
    // Blocks: [len][flag][data][checksum]
    let mut blocks = Vec::new();
    let mut i = 0;
    while i < tap.len() {
        let len = u16::from_le_bytes([tap[i], tap[i + 1]]) as usize;
        let b = &tap[i + 2..i + 2 + len];
        assert_eq!(b.iter().fold(0, |a, x| a ^ x), 0, "checksum");
        blocks.push(b[..len - 1].to_vec());
        i += 2 + len;
    }
    assert_eq!(blocks.len(), 6);
    // BASIC header: type 0, name, autostart 10.
    assert_eq!(&blocks[0][..12], b"\x00\x00demo      ");
    assert_eq!(u16::from_le_bytes([blocks[0][14], blocks[0][15]]), 10);
    let basic = &blocks[1][1..];
    // 10 CLEAR 32767 / 20 LOAD ""CODE / 30 LOAD ""CODE / 40 RANDOMIZE USR 32768
    let text: Vec<u8> = basic.to_vec();
    assert!(text.windows(6).any(|w| w == b"\xFD32767"), "{text:?}");
    assert_eq!(text.windows(4).filter(|w| *w == b"\xEF\"\"\xAF").count(), 2);
    assert!(text.windows(7).any(|w| w == b"\xF9\xC032768"), "{text:?}");
    // CODE headers: type 3, start address, length.
    assert_eq!(blocks[2][1], 3);
    assert_eq!(u16::from_le_bytes([blocks[2][12], blocks[2][13]]), 3);
    assert_eq!(u16::from_le_bytes([blocks[2][14], blocks[2][15]]), 0x8000);
    assert_eq!(&blocks[3][1..], &[0x3E, 1, 0xC9]);
    assert_eq!(u16::from_le_bytes([blocks[4][14], blocks[4][15]]), 0xC000);
    assert_eq!(&blocks[5][1..], &[9]);
}

#[test]
fn ifdef_sees_symbols_defined_above() {
    assert_eq!(bytes(" ifdef later\n db 1\n endif\nlater: db 2\n ifdef later\n db 3\n endif"), vec![2, 3]);
}

/// Random token soup must give results or errors, never a panic.
#[test]
fn no_panics_on_garbage() {
    const PIECES: &[&str] = &[
        " ",
        "  ",
        "ld",
        "jr",
        "djnz",
        "ex",
        "af",
        "af'",
        "(",
        ")",
        "(ix",
        "(iy+",
        "ix",
        "iyh",
        "hl",
        "a",
        "b",
        "c",
        "(c)",
        ",",
        ":",
        "+",
        "-",
        "*",
        "/",
        "%",
        "<<",
        ">>",
        "~",
        "!",
        "&&",
        "=",
        "==",
        "$",
        "$FF",
        "#",
        "%101",
        "0b2",
        "12h",
        "65536",
        "-129",
        "'",
        "'x'",
        "\"",
        "\"ab\\",
        "\\x",
        ";c",
        "org",
        "ds",
        "db",
        "dw",
        "dz",
        "dc",
        "align",
        "incbin",
        "end",
        "ent",
        "if",
        "else",
        "endif",
        "ifdef",
        "equ",
        "defl",
        "label:",
        ".loc",
        ".loc:",
        "x",
        "x:",
        "high",
        "low",
        "rst",
        "im",
        "bit",
        "set",
        "res",
        "rlc",
        "out",
        "in",
        "f",
        "push",
        "pop",
        "assert",
        "0",
        "7",
        "8",
        "999999999999999999999",
        "\t",
        "©",
        "€",
        "9223372036854775807",
    ];
    let mut seed: u64 = 0x1234_5678_9ABC_DEF0;
    let mut next = || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (seed >> 33) as usize
    };
    for _ in 0..20000 {
        let mut src = String::new();
        for _ in 0..1 + next() % 6 {
            for _ in 0..next() % 8 {
                src.push_str(PIECES[next() % PIECES.len()]);
            }
            src.push('\n');
        }
        let _ = assemble(&src).map(|a| a.to_tap("fuzz"));
    }
}

#[test]
fn column_one() {
    // Mnemonics and directives in column 1 are statements; anything else
    // there is a label.
    let a = asm("org 5\nnop\nld a,1\nlabel ld a,2\nifdef label\ndb 9\nendif\nend");
    assert_eq!(a.chunks, vec![(5, vec![0x00, 0x3E, 1, 0x3E, 2, 9])]);
    assert_eq!(a.symbol("label"), Some(8));
    // Any label with a colon, even when indented or named like a mnemonic.
    let a = asm("  here: nop\nexx: nop\n  .x: nop");
    assert_eq!(a.symbols, vec![("exx".to_string(), 1), ("exx.x".to_string(), 2), ("here".to_string(), 0)]);
}

#[test]
fn binary_percent_after_keywords() {
    let a = z80_asm::assemble("org $8000\n db %0101\n and %00001111\n cp %10\n db 7 % 4\nlbl: db lbl % 3\n").unwrap();
    assert_eq!(a.chunks[0].1, vec![0x05, 0xE6, 0x0F, 0xFE, 0x02, 0x03, (0x8006u32 % 3) as u8]);
}

#[test]
fn rept_repeats_lines() {
    // Plain repetition, the DUP/EDUP spelling, ENDM, a counter.
    assert_eq!(bytes(" rept 3\n ldi\n endr"), vec![0xED, 0xA0, 0xED, 0xA0, 0xED, 0xA0]);
    assert_eq!(bytes(" dup 2\n nop\n edup\n DUP 1\n db 7\n ENDM"), vec![0, 0, 7]);
    assert_eq!(bytes(" rept 4,k\n db k*k\n endr"), vec![0, 1, 4, 9]);
    // Register names cannot count (`i` is the I register).
    assert_errors(" rept 2,i\n endr", &[(1, 9, "counter must be a symbol")]);
    // Nested, with the counters of both levels.
    assert_eq!(bytes(" rept 2,row\n rept 3,col\n db row*10+col\n endr\n endr"), vec![0, 1, 2, 10, 11, 12]);
    // A count of 0 skips the body (its errors too); DEFL symbols carry
    // across repetitions; IF inside the body.
    assert_eq!(bytes(" rept 0\n this is not assembled\n endr\n db 1"), vec![1]);
    let src = "x = 1\n rept 5\n db x\nx = x * 2\n endr";
    assert_eq!(bytes(src), vec![1, 2, 4, 8, 16]);
    let src = " rept 6,k\n if k & 1\n db k\n else\n db $80\n endif\n endr";
    assert_eq!(bytes(src), vec![0x80, 1, 0x80, 3, 0x80, 5]);
    // A REPT in a false IF is skipped; the count may be a forward reference.
    assert_eq!(bytes(" if 0\n rept 3\n db 1\n endr\n endif\n rept n\n db 2\n endr\nn equ 2"), vec![2, 2]);
    // Labels before and after; `$` moves with every repetition; local
    // labels of the enclosing routine stay reachable.
    let a = asm(" org $8000\nfill: ld hl,0\n rept 3\n ld (hl),a\n inc l\n endr\n.end: jr .end\nafter: dw $");
    assert_eq!(a.symbol("fill.end"), Some(0x8009));
    assert_eq!(a.symbol("after"), Some(0x800B));
    assert_eq!(a.bytes_at(0x800B), Some(0x0B));
    // Unrolled code the Kit uses: 16 PUSHes and a byte table.
    assert_eq!(bytes(" rept 16\n push de\n endr").len(), 16);
    let t = bytes(" rept 256,n\n db (n*n/4) & 255\n endr");
    assert_eq!(t.len(), 256);
    assert!(t.iter().enumerate().all(|(n, &b)| b == ((n * n / 4) & 255) as u8));
}

#[test]
fn rept_listing_and_errors() {
    // Each repetition is listed (same source line, its own address).
    let a = asm(" org $9000\n rept 2\n nop\n endr");
    let l: Vec<(usize, u16, Vec<u8>)> = a.listing.iter().map(|l| (l.line, l.address, l.bytes.clone())).collect();
    assert_eq!(l, vec![(1, 0x9000, vec![]), (2, 0x9000, vec![]), (3, 0x9000, vec![0]), (4, 0x9001, vec![]), (3, 0x9001, vec![0]), (4, 0x9002, vec![])]);
    assert_errors(" rept 2\n nop", &[(1, 2, "REPT without ENDR")]);
    assert_errors(" nop\n endr", &[(2, 2, "ENDR without REPT")]);
    assert_errors(" rept -1\n endr", &[(1, 2, "REPT count -1 out of range")]);
    assert_errors(" rept 2,3\n endr", &[(1, 9, "counter must be a symbol")]);
    assert_errors(" rept\n endr", &[(1, 6, "REPT needs an operand")]);
    assert_errors(" endr 1", &[(1, 7, "ENDR takes no operands")]);
    // A label in the body is defined twice.
    assert_errors(" rept 2\nlab: nop\n endr", &[(2, 1, "'lab' is already defined")]);
    assert_errors(" rept 2\n if 1\n endr\n endif", &[(3, 2, "IF inside REPT has no ENDIF")]);
    assert_errors("x: rept 2\n endr", &[(1, 4, "REPT must be alone")]);
    // A runaway expansion stops with an error instead of hanging.
    let e = errors(" rept 65536\n rept 65536\n endr\n endr");
    assert!(e.iter().any(|e| e.message.contains("expands to more than")), "{e:?}");
    assert_errors(" rept undefined_count\n endr", &[(1, 7, "undefined symbol 'undefined_count'")]);
}
