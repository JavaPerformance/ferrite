//! End to end: assemble a program, save it as a .tap with its BASIC
//! loader, load that into a real (emulated) 48K and 128K Spectrum, run it
//! and read the screen.

use zx::{LoadKind, Machine, Model};

static ROM_48: &[u8] = include_bytes!("../../../roms/48.rom");

/// The 32x24 character screen as text, matching each cell against the 48K
/// ROM font (normal or inverse); unknown cells are '?'. (Same as the zx
/// crate's test helper.)
fn screen_text(m: &Machine) -> Vec<String> {
    let font = &ROM_48[0x3D00..0x4000];
    (0..24u16)
        .map(|row| {
            let mut s = String::new();
            for col in 0..32u16 {
                let mut cell = [0u8; 8];
                for (i, b) in cell.iter_mut().enumerate() {
                    let y = row * 8 + i as u16;
                    *b = m.peek(0x4000 | ((y & 0xC0) << 5) | ((y & 7) << 8) | ((y & 0x38) << 2) | col);
                }
                let found = (0..96).find(|&c| {
                    let g = &font[c * 8..c * 8 + 8];
                    g == cell || g.iter().zip(cell.iter()).all(|(a, b)| *a == !*b)
                });
                s.push(match found {
                    Some(95) => '©',
                    Some(c) => (b' ' + c as u8) as char,
                    None => '?',
                });
            }
            s.trim_end().to_string()
        })
        .collect()
}

fn screen_contains(m: &Machine, needle: &str) -> bool {
    screen_text(m).iter().any(|l| l.contains(needle))
}

const PROGRAM: &str = r#"
; Prints through the ROM, writes glyphs and attributes straight into
; screen memory, sets the border, and returns to BASIC.
        org 32768
BORDCR  equ 23624               ; border colour * 8 (BASIC restores it)
CHAN_OPEN equ $1601
ROW     = 12
COL     = 4

start:  ld a,2                  ; red border
        out ($FE),a
        ld a,2*8
        ld (BORDCR),a
        ld a,2                  ; channel 2: upper screen
        call CHAN_OPEN
        ld hl,message
.print: ld a,(hl)
        or a
        jr z,direct
        rst $10
        inc hl
        jr .print

direct: ld hl,text
        ld de,$4000 | ((ROW & $18) << 8) | ((ROW & 7) << 5) | COL
.char:  ld a,(hl)
        and a
        jr z,.attrs
        push hl
        push de
        ld l,a
        ld h,0
        add hl,hl
        add hl,hl
        add hl,hl
        ld bc,$3D00 - ' ' * 8   ; ROM character set
        add hl,bc
        ld b,8
.row:   ld a,(hl)
        ld (de),a
        inc hl
        inc d
        djnz .row
        pop de
        pop hl
        inc e
        inc hl
        jr .char
.attrs: ld ix,$5800 + ROW*32 + COL
        ld b,LEN
.attr:  ld (ix+0),%00110000     ; black on yellow
        inc ix
        djnz .attr
        ld bc,0
        ret

message: db 22,5,3,"HELLO FROM Z80-ASM",0
text:   dm "DIRECT"
LEN     equ $-text
        db 0
        end start
"#;

#[test]
fn assembled_tap_runs_on_48k_and_128k() {
    let asm = z80_asm::assemble(PROGRAM).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(asm.entry, Some(32768));
    let tap = asm.to_tap("asmtest");
    for model in [Model::Spectrum48k, Model::Spectrum128k] {
        let mut m = Machine::new(model);
        let info = m.load_file("asmtest.tap", &tap).unwrap();
        assert_eq!(info.kind, LoadKind::Tape);
        let done = (0..1500).find(|_| {
            m.run_frame();
            screen_contains(&m, "0 OK")
        });
        let text = screen_text(&m).join("\n");
        assert!(done.is_some(), "{model:?}: no return to BASIC; screen:\n{text}");
        eprintln!("{model:?}: back in BASIC after {} frames\n{text}", done.unwrap());
        assert!(screen_text(&m)[5].starts_with("   HELLO FROM Z80-ASM"), "{model:?} screen:\n{text}");
        assert!(screen_text(&m)[12].starts_with("    DIRECT"), "{model:?} screen:\n{text}");
        assert_eq!(m.peek(0x5800 + 12 * 32 + 4), 0x30, "{model:?} attribute");
        assert_eq!(m.border(), 2, "{model:?} border");
        // The code is in memory as assembled.
        for (addr, bytes) in &asm.chunks {
            for (i, b) in bytes.iter().enumerate() {
                assert_eq!(m.peek(addr + i as u16), *b, "{model:?} at {:04X}", addr + i as u16);
            }
        }
    }
}
