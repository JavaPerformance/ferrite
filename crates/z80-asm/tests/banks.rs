//! `BANK n` / `ENDBANK`: output into 128K RAM banks (M8).

#[test]
fn bank_sections_go_into_their_banks() {
    let src = "        org $8000\n\
               start:  call far\n\
               \x20       ret\n\
               \x20       bank 3\n\
               far:    ld a,1\n\
               \x20       ret\n\
               \x20       endbank\n\
               after:  nop\n\
               \x20       bank 4\n\
               other:  dw far\n\
               \x20       bank 3\n\
               more:   db 7\n\
               \x20       endbank\n\
               \x20       end start\n";
    let a = z80_asm::assemble(src).unwrap();
    assert_eq!(a.chunks, vec![(0x8000, vec![0xCD, 0x00, 0xC0, 0xC9, 0x00])]);
    assert_eq!(a.symbol("far"), Some(0xC000));
    assert_eq!(a.symbol("after"), Some(0x8004));
    assert_eq!(a.symbol("other"), Some(0xC000));
    assert_eq!(a.symbol("more"), Some(0xC003));
    assert_eq!(a.banks, vec![(3, 0xC000, vec![0x3E, 0x01, 0xC9, 0x07]), (4, 0xC000, vec![0x00, 0xC0])]);
    let far = a.listing.iter().find(|l| l.source.starts_with("far:")).unwrap();
    assert_eq!((far.bank, far.address), (Some(3), 0xC000));
    let after = a.listing.iter().find(|l| l.source.starts_with("after:")).unwrap();
    assert_eq!(after.bank, None);
}

#[test]
fn bank_errors() {
    let e = z80_asm::assemble("  bank 5\n  nop\n").unwrap_err();
    assert!(e[0].message.contains("always paged in at $4000"), "{e:?}");
    let e = z80_asm::assemble("  bank 9\n").unwrap_err();
    assert!(e[0].message.contains("no bank 9"), "{e:?}");
    let e = z80_asm::assemble("  endbank\n").unwrap_err();
    assert!(e[0].message.contains("ENDBANK without BANK"), "{e:?}");
    let e = z80_asm::assemble("  bank 1\n  org $8000\n  nop\n").unwrap_err();
    assert!(e[0].message.contains("must be at $C000-$FFFF"), "{e:?}");
    let e = z80_asm::assemble("  bank 1\n  ds 16384\n  nop\n").unwrap_err();
    assert!(e[0].message.contains("bank 1 is full"), "{e:?}");
}

#[test]
fn bank_in_column_one_is_still_a_label() {
    // games/gauges: `bank equ VARS+6`.
    let a = z80_asm::assemble("VARS equ $6000\nbank equ VARS+6\n  org $8000\n  ld a,(bank)\n").unwrap();
    assert_eq!(a.symbol("bank"), Some(0x6006));
    assert!(a.banks.is_empty());
}
