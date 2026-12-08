//! Round trip over the whole opcode space: every 1-4 byte opcode sequence
//! (all prefixes, representative operands and displacements) is
//! disassembled with `z80::disassemble`, the text is assembled, and the
//! bytes are compared.
//!
//! Only `NOP*` (ED opcodes without a function, and a DD/FD prefix followed
//! by DD/FD/ED) is skipped. Where several encodings of one instruction
//! exist, the assembler produces the canonical one; those cases must fall
//! into one of these classes:
//!
//! * `prefix`: a DD/FD prefix in front of an opcode that does not use HL
//!   (`DD 00` = NOP, `DD 76` = HALT, `DD EB` = EX DE,HL, `DD 18 e` = JR, ...)
//!   assembles without the prefix.
//! * `ed-dup`: undocumented ED duplicates assemble to the documented
//!   opcode: NEG (ED 4C/54/5C/64/6C/74/7C → ED 44), RETN (ED 55/5D/65/6D/
//!   75/7D → ED 45), IM 0 (ED 4E/66/6E → ED 46), IM 1 (ED 76 → ED 56),
//!   IM 2 (ED 7E → ED 5E), LD (nn),HL (ED 63 → 22) and LD HL,(nn)
//!   (ED 6B → 2A).
//! * `bit-dup`: DD/FD CB d BIT with a register field other than 6 (all
//!   eight behave the same; the disassembler shows `BIT b,(IX+d)`)
//!   assembles to the z=6 form.
//! * `unreachable`: a DD/FD-prefixed JR/DJNZ with displacement +127 jumps
//!   128 bytes past its start, which the 2-byte canonical encoding cannot
//!   reach: the assembler reports "relative jump out of range" (correct).

use std::collections::{BTreeMap, BTreeSet, HashSet};

const ORG: u16 = 0x8000;
const OPERANDS: [[u8; 2]; 6] = [[0x00, 0x00], [0x05, 0x12], [0x7F, 0x34], [0x80, 0xFF], [0xFE, 0x80], [0xFF, 0x7F]];
const DISPS: [u8; 6] = [0x00, 0x01, 0x7F, 0x80, 0xFE, 0xFF];

fn sequences() -> Vec<[u8; 4]> {
    let mut seqs = Vec::new();
    for a in 0..=255u8 {
        match a {
            0xCB | 0xED => {
                for b in 0..=255u8 {
                    for [c, d] in OPERANDS {
                        seqs.push([a, b, c, d]);
                    }
                }
            }
            0xDD | 0xFD => {
                for b in 0..=255u8 {
                    if b == 0xCB {
                        for d in DISPS {
                            for op in 0..=255u8 {
                                seqs.push([a, 0xCB, d, op]);
                            }
                        }
                    } else {
                        for [c, d] in OPERANDS {
                            seqs.push([a, b, c, d]);
                        }
                    }
                }
            }
            _ => {
                for [b, c] in OPERANDS {
                    seqs.push([a, b, c, 0x00]);
                }
            }
        }
    }
    seqs
}

fn disasm(bytes: &[u8]) -> (String, usize) {
    let (text, len) = z80::disassemble(|a| bytes.get(a.wrapping_sub(ORG) as usize).copied().unwrap_or(0), ORG);
    (text, len as usize)
}

fn assemble_one(text: &str) -> Result<Vec<u8>, String> {
    let src = format!("  org ${ORG:04X}\n  {text}\n");
    match z80_asm::assemble(&src) {
        Ok(a) => {
            assert!(a.chunks.len() <= 1, "{text}: {:?}", a.chunks);
            Ok(a.chunks.into_iter().flat_map(|(_, b)| b).collect())
        }
        Err(e) => Err(e.iter().map(|e| e.to_string()).collect::<Vec<_>>().join("; ")),
    }
}

/// The opcode an instruction belongs to, without operand bytes.
fn opcode_key(b: &[u8]) -> Vec<u8> {
    match b {
        [0xDD | 0xFD, 0xCB, _, op, ..] => vec![b[0], 0xCB, *op],
        [p @ (0xCB | 0xED | 0xDD | 0xFD), op, ..] => vec![*p, *op],
        _ => vec![b[0]],
    }
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02X}")).collect::<Vec<_>>().join(" ")
}

#[test]
fn whole_opcode_space() {
    let mut seen = HashSet::new();
    let mut classes: BTreeMap<&str, usize> = BTreeMap::new();
    let mut exact_ops = BTreeSet::new();
    let mut alias_ops = BTreeSet::new();
    let mut skipped_ops = BTreeSet::new();
    let mut failures = Vec::new();
    let mut tested = 0;
    for seq in sequences() {
        let (text, len) = disasm(&seq);
        let orig = &seq[..len];
        // A 1-byte DD/FD NOP* is identified by the byte after it.
        let ident = if len == 1 && matches!(seq[0], 0xDD | 0xFD) { &seq[..2] } else { orig };
        if !seen.insert(ident.to_vec()) {
            continue;
        }
        let key = opcode_key(ident);
        if text == "NOP*" {
            skipped_ops.insert(key);
            *classes.entry("skipped NOP*").or_default() += 1;
            continue;
        }
        tested += 1;
        let out = match assemble_one(&text) {
            Ok(o) => o,
            Err(e) => {
                if matches!(orig, [0xDD | 0xFD, 0x10 | 0x18 | 0x20 | 0x28 | 0x30 | 0x38, 0x7F])
                    && e.contains("relative jump out of range: target is 128 bytes away")
                {
                    alias_ops.insert(key);
                    *classes.entry("unreachable").or_default() += 1;
                } else {
                    failures.push(format!("{}: {text}: {e}", hex(orig)));
                }
                continue;
            }
        };
        // Lower case must give the same bytes.
        match assemble_one(&text.to_lowercase()) {
            Ok(o) if o == out => {}
            other => failures.push(format!("{}: lower case {text}: {other:?}", hex(orig))),
        }
        if out == orig {
            exact_ops.insert(key);
            *classes.entry("exact").or_default() += 1;
            continue;
        }
        // Another encoding of the same instruction: must disassemble to the
        // same text and belong to a documented class.
        let (text2, len2) = disasm(&out);
        let class = match orig {
            [0xDD | 0xFD, 0xCB, d, op] if op & 0xC0 == 0x40 && out == [orig[0], 0xCB, *d, (op & !7) | 6] => {
                Some("bit-dup")
            }
            [0xDD | 0xFD, ..] if out.first() != Some(&orig[0]) => Some("prefix"),
            [0xED, ..] => Some("ed-dup"),
            _ => None,
        };
        match class {
            Some(c) if text2 == text && len2 == out.len() => {
                alias_ops.insert(key);
                *classes.entry(c).or_default() += 1;
            }
            _ => failures.push(format!("{}: {text} assembled to {} ({text2})", hex(orig), hex(&out))),
        }
    }
    let ed_dups: BTreeSet<Vec<u8>> = alias_ops.iter().filter(|k| k[0] == 0xED).cloned().collect();
    let expected_ed: BTreeSet<Vec<u8>> = [
        0x4C, 0x54, 0x5C, 0x64, 0x6C, 0x74, 0x7C, 0x55, 0x5D, 0x65, 0x6D, 0x75, 0x7D, 0x4E, 0x66, 0x6E, 0x76, 0x7E,
        0x63, 0x6B,
    ]
    .iter()
    .map(|&op| vec![0xED, op])
    .collect();
    eprintln!(
        "{tested} instructions tested; opcodes: {} exact, {} canonicalised, {} NOP* skipped; by class: {classes:?}",
        exact_ops.len(),
        alias_ops.len(),
        skipped_ops.len()
    );
    assert!(failures.is_empty(), "{} failures:\n{}", failures.len(), failures.join("\n"));
    assert_eq!(ed_dups, expected_ed, "ED duplicates");
    assert_eq!(classes.get("unreachable"), Some(&12));
    // 252 unprefixed + 256 CB + ED (78 documented/undocumented) + DD/FD
    // (every second byte except DD/FD/ED/CB) + DD/FD CB (256 each).
    assert_eq!(exact_ops.len() + alias_ops.len() + skipped_ops.len(), 252 + 256 + 256 + 2 * 255 + 2 * 256);
}

/// Every disassembler spelling of the undocumented instructions.
#[test]
fn undocumented_spellings() {
    for (text, bytes) in [
        ("SLL B", &[0xCB, 0x30][..]),
        ("SL1 (HL)", &[0xCB, 0x36]),
        ("SLI A", &[0xCB, 0x37]),
        ("IN F,(C)", &[0xED, 0x70]),
        ("IN (C)", &[0xED, 0x70]),
        ("OUT (C),0", &[0xED, 0x71]),
        ("LD HX,5", &[0xDD, 0x26, 0x05]),
        ("LD XL,A", &[0xDD, 0x6F]),
        ("LD A,LX", &[0xDD, 0x7D]),
        ("LD YH,B", &[0xFD, 0x60]),
        ("ADD A,HY", &[0xFD, 0x84]),
        ("CP LY", &[0xFD, 0xBD]),
        ("LD IXH,IXL", &[0xDD, 0x65]),
        ("RLC (IX+5),B", &[0xDD, 0xCB, 0x05, 0x00]),
        ("RLC B,(IX+5)", &[0xDD, 0xCB, 0x05, 0x00]),
        ("SET 7,(IY-3),A", &[0xFD, 0xCB, 0xFD, 0xFF]),
        ("RES 0,(IX),L", &[0xDD, 0xCB, 0x00, 0x85]),
        ("SLL (IY+1)", &[0xFD, 0xCB, 0x01, 0x36]),
        ("RST 7", &[0xFF]),
        ("RST 38h", &[0xFF]),
        ("RST 1", &[0xCF]),
        ("RST 8", &[0xCF]),
        ("IM 2", &[0xED, 0x5E]),
        ("EX AF,AF'", &[0x08]),
        ("ex af,af", &[0x08]),
        ("EX HL,DE", &[0xEB]),
        ("EX (SP),IY", &[0xFD, 0xE3]),
        ("JP IX", &[0xDD, 0xE9]),
        ("JP HL", &[0xE9]),
        ("ADD B", &[0x80]),
        ("SUB A,B", &[0x90]),
        ("PUSH AF,BC,IX", &[0xF5, 0xC5, 0xDD, 0xE5]),
    ] {
        assert_eq!(assemble_one(text).as_deref(), Ok(bytes), "{text}");
    }
}
