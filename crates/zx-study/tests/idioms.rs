//! S7b: idioms recognised on test snippets (assembled here), and the
//! side file's names and comments surviving a re-analysis.

use zx_study::analyse::Inst;
use zx_study::idioms::{self, IdiomKind};
use zx_study::notes::{Notes, valid_name};

/// Assemble a snippet at $8000 and decode it as the study does.
fn insts(src: &str) -> Vec<Inst> {
    let asm = z80_asm::assemble(&format!("  org $8000\n{src}")).expect("assembles");
    let (start, bytes) = &asm.chunks[0];
    let mut mem = vec![0u8; 65536];
    mem[*start as usize..*start as usize + bytes.len()].copy_from_slice(bytes);
    let mut out = Vec::new();
    let mut a = *start as u32;
    while a < *start as u32 + bytes.len() as u32 {
        let (text, len) = z80::disassemble(|x| mem[x as usize], a as u16);
        out.push(Inst { addr: a as u16, len, text });
        a += len as u32;
    }
    out
}

fn kinds(src: &str, isr: Option<u16>) -> Vec<(IdiomKind, String)> {
    idioms::find(&insts(src), isr).into_iter().map(|i| (i.kind, i.comment)).collect()
}

fn has(src: &str, k: IdiomKind) -> String {
    let found = kinds(src, None);
    found.iter().find(|(x, _)| *x == k).map(|(_, c)| c.clone()).unwrap_or_else(|| panic!("{k:?} not found in {found:?}"))
}

#[test]
fn screen_address_arithmetic() {
    // y in B, x in C: the classic pixel address calculation.
    let c = has(
        "  ld a,b\n  and $07\n  or $40\n  ld h,a\n  ld a,b\n  rra\n  rra\n  rra\n  and $18\n  or h\n  ld h,a\n  ld a,b\n  rla\n  rla\n  and $e0\n  ld l,a\n  ret",
        IdiomKind::ScreenAddress,
    );
    assert!(c.contains("screen address"), "{c}");
    has("  inc h\n  ld a,h\n  and $07\n  ret nz\n  ret", IdiomKind::NextPixelRow);
}

#[test]
fn block_copies_and_fills() {
    let c = has("  ld hl,$9000\n  ld de,$4000\n  ld bc,$1800\n  ldir\n  ret", IdiomKind::BlockCopy);
    assert!(c.contains("6144 bytes from $9000 to $4000"), "{c}");
    let f = has("  ld hl,$5800\n  ld de,$5801\n  ld bc,$02ff\n  ld (hl),$07\n  ldir\n  ret", IdiomKind::BlockFill);
    assert!(f.contains("767 bytes from $5800"), "{f}");
    has("  ld hl,$9fff\n  ld de,$5aff\n  ld bc,$0300\n  lddr\n  ret", IdiomKind::BlockCopy);
}

#[test]
fn im2_setup_and_the_interrupt_routine() {
    let src = "  di\n  ld a,$be\n  ld i,a\n  im 2\n  ei\n  ret\nisr:\n  push af\n  pop af\n  ei\n  reti";
    let found = kinds(src, Some(0x8008));
    let im2 = found.iter().find(|(k, _)| *k == IdiomKind::Im2Setup).expect("IM 2");
    assert!(im2.1.contains("vector table at $BE00") && im2.1.contains("$8008"), "{}", im2.1);
    assert!(found.iter().any(|(k, _)| *k == IdiomKind::InterruptRoutine), "{found:?}");
}

#[test]
fn keyboard_joystick_and_ay() {
    let k = has("  ld a,$fb\n  in a,($fe)\n  ret", IdiomKind::KeyboardRow);
    assert!(k.contains("Q-T"), "{k}");
    let k2 = has("  ld bc,$7ffe\n  in a,(c)\n  ret", IdiomKind::KeyboardRow);
    assert!(k2.contains("SPACE-B"), "{k2}");
    has("  in a,($1f)\n  ret", IdiomKind::Kempston);
    has("  ld bc,$fffd\n  ld a,7\n  out (c),a\n  ret", IdiomKind::AySelect);
    has("  ld bc,$bffd\n  ld a,$38\n  out (c),a\n  ret", IdiomKind::AyWrite);
    has("  ld a,(hl)\n  xor $10\n  out ($fe),a\n  ret", IdiomKind::Beeper);
    has("  ld a,2\n  out ($fe),a\n  ret", IdiomKind::Border);
}

#[test]
fn stack_sprite_and_loops() {
    let s = has(
        "  di\n  ld (save),sp\n  ld sp,$9000\n  pop hl\n  pop de\n  pop bc\n  pop af\n  ld sp,$4020\n  push af\n  push bc\n  push de\n  push hl\n  ld sp,(save)\n  ei\n  ret\nsave: dw 0",
        IdiomKind::StackSprite,
    );
    assert!(s.contains("POP/PUSH"), "{s}");
    let l = has("  ld b,8\nloop:\n  ld a,(hl)\n  ld (de),a\n  inc hl\n  inc d\n  djnz loop\n  ret", IdiomKind::Loop);
    assert!(l.contains("runs 8 times"), "{l}");
    let l0 = has("  ld b,0\nl2:\n  nop\n  djnz l2\n  ret", IdiomKind::Loop);
    assert!(l0.contains("256 times"), "{l0}");
}

#[test]
fn nothing_on_plain_code() {
    let found = kinds("  ld a,1\n  add a,b\n  ld (hl),a\n  ret", None);
    assert!(found.is_empty(), "{found:?}");
}

#[test]
fn side_file_names_are_checked() {
    assert!(valid_name("draw_sprite").is_ok());
    assert!(valid_name("2fast").is_err());
    assert!(valid_name("HL").is_err());
    assert!(valid_name("ldir").is_err());
    assert!(valid_name("my label").is_err());
    let mut n = Notes::default();
    n.rename(0x8000, "main", &|_| None).unwrap();
    assert!(n.rename(0x8010, "main", &|x| (x == "main").then_some(0x8000)).is_err(), "a name in use elsewhere");
    n.set_comment(0x8000, "the main loop\\n");
    assert_eq!(n.label(0x8000), Some("main"));
    n.rename(0x8000, "", &|_| None).unwrap();
    assert_eq!(n.label(0x8000), None, "an empty name puts the study's back");
}
