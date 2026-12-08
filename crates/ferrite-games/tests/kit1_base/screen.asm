; =====================================================================
; Ferrite Game Kit - screen: glyphs (font + tiles), text, numbers,
; clearing and attribute fills. Everything draws on the current draw
; screen (scr_hi = $40 for bank 5, $C0 for bank 7, see core.asm).
; =====================================================================
;@ module screen uses core
;@ config GLYPHS
;
; Glyph planes: 8 pages at GLYPHS (page aligned). Line n of glyph g is
; the byte at GLYPHS + n*256 + g, so a glyph is drawn with
; "LD A,(DE) : LD (HL),A : INC D : INC H" and no multiplication. One
; 2 KB block holds up to 256 glyphs: by convention codes 32-127 are the
; font and 128-255 the game's tiles, so text and maps are the same
; thing. Put GLYPHS in the mirror ($DB00-$FFFF) on 128K games.
;
; Configuration: GLYPHS (page-aligned address of the planes).
;
; Colours (attribute bits; EQUs only, no bytes): INK_* + PAPER_* +
; BRIGHT + FLASH, as in BASIC's INK, PAPER, BRIGHT and FLASH.
;@ const INK_BLACK
;@ const INK_BLUE
;@ const INK_RED
;@ const INK_MAGENTA
;@ const INK_GREEN
;@ const INK_CYAN
;@ const INK_YELLOW
;@ const INK_WHITE
;@ const PAPER_BLACK
;@ const PAPER_BLUE
;@ const PAPER_RED
;@ const PAPER_MAGENTA
;@ const PAPER_GREEN
;@ const PAPER_CYAN
;@ const PAPER_YELLOW
;@ const PAPER_WHITE
;@ const BRIGHT flag
;@ const FLASH flag
INK_BLACK   equ 0
INK_BLUE    equ 1
INK_RED     equ 2
INK_MAGENTA equ 3
INK_GREEN   equ 4
INK_CYAN    equ 5
INK_YELLOW  equ 6
INK_WHITE   equ 7
PAPER_BLACK equ 0
PAPER_BLUE  equ 8
PAPER_RED   equ 16
PAPER_MAGENTA equ 24
PAPER_GREEN equ 32
PAPER_CYAN  equ 40
PAPER_YELLOW equ 48
PAPER_WHITE equ 56
BRIGHT      equ 64
FLASH       equ 128
;
; Text codes (print_str; EQUs only): TXT_END ends a text, TXT_AT col, row
; moves, TXT_ATTR attr sets the attribute, TXT_NL starts the next row.
;@ const TXT_END:char
;@ const TXT_AT:char
;@ const TXT_ATTR:char
;@ const TXT_NL:char
TXT_END     equ 0
TXT_AT      equ 1
TXT_ATTR    equ 2
TXT_NL      equ 3

; ---------------------------------------------------------------------
; cell_pix: HL = pixel address (top line) of cell B = column, C = row
; on the draw screen. Clobbers AF.  (77 T)
;@ cell_pix(B=col:u8, C=row:u8) -> HL=addr:ptr
;@   inline 20
;@   clobbers AF
;@   cost 77
; ---------------------------------------------------------------------
cell_pix:
        ld a,c
        and $18
        ld h,a
        ld a,(scr_hi)
        or h
        ld h,a
        ld a,c
        rrca
        rrca
        rrca
        and $E0
        or b
        ld l,a
        ret

; ---------------------------------------------------------------------
; cell_attr: HL = attribute address of cell B = column, C = row on the
; draw screen. Clobbers AF.  (88 T)
;@ cell_attr(B=col:u8, C=row:u8) -> HL=addr:ptr
;@   inline 20
;@   clobbers AF
;@   cost 88
; ---------------------------------------------------------------------
cell_attr:
        ld a,c
        rrca
        rrca
        rrca
        ld l,a
        and 3
        ld h,a
        ld a,(scr_hi)
        or $18
        add a,h
        ld h,a
        ld a,l
        and $E0
        or b
        ld l,a
        ret

; ---------------------------------------------------------------------
; print_glyph: draw glyph A at cell B = column, C = row with attribute
; E. B, C, E are kept.
;@ print_glyph(A=glyph:u8, B=col:u8, C=row:u8, E=colour:u8)
;@   clobbers AF AF' D HL
;@   cost 386
;@   stack 4
; ---------------------------------------------------------------------
print_glyph:
        ld d,a
        push de
        call cell_pix
        pop de
        ld a,e
        ld e,d
        ld d,GLYPHS/256
        ex af,af'
        ld a,(de)
        ld (hl),a
        inc d
        inc h
        ld a,(de)
        ld (hl),a
        inc d
        inc h
        ld a,(de)
        ld (hl),a
        inc d
        inc h
        ld a,(de)
        ld (hl),a
        inc d
        inc h
        ld a,(de)
        ld (hl),a
        inc d
        inc h
        ld a,(de)
        ld (hl),a
        inc d
        inc h
        ld a,(de)
        ld (hl),a
        inc d
        inc h
        ld a,(de)
        ld (hl),a
        ; attribute: H = (scr_hi | $18) + row / 8, same L
        ld a,c
        rrca
        rrca
        rrca
        and 3
        ld d,a
        ld a,(scr_hi)
        or $18
        add a,d
        ld h,a
        ex af,af'
        ld (hl),a
        ld e,a
        ret

; ---------------------------------------------------------------------
; print_str: print text.
;   In:  HL = text, B = column, C = row, E = attribute
;   Codes: 0 = end; 1,col,row = move; 2,attr = set attribute;
;          3 = newline (next row, back to the first column);
;          4-31 and 32-255 = glyphs.
;   Out: HL = after the 0, B/C = cursor, E = attribute
;   Clobbers: AF, AF', D. No wrapping: keep text inside the screen.
;@ print_str(HL=text:ptr<const char>, B=col:u8, C=row:u8, E=colour:u8) -> HL=end_ptr:ptr<const char>, B=col:u8, C=row:u8, E=colour:u8
;@   clobbers AF AF' D
;@   cost ~480 per char
;@   stack 8
;@   requires the text stays inside the screen
; ---------------------------------------------------------------------
print_str:
        ld d,b
.lin:   ld a,d
        ld (.col+1),a
.next:  ld a,(hl)
        inc hl
        or a
        ret z
        cp 4
        jr c,.ctrl
        push hl
        call print_glyph
        pop hl
        inc b
        jr .next
.ctrl:  dec a
        jr nz,.c2
        ld b,(hl)
        inc hl
        ld c,(hl)
        inc hl
        ld d,b
        jr .lin
.c2:    dec a
        jr nz,.c3
        ld e,(hl)
        inc hl
        jr .next
.c3:
.col:   ld b,0
        inc c
        jr .next

; ---------------------------------------------------------------------
; print_bcd: print packed BCD digits.
;   In: HL = first (most significant) byte, A = number of bytes,
;       B = column, C = row, E = attribute
;   Out: B after the last digit. Clobbers AF, AF', D, HL.
;   Glyph for digit n is "0"+n (so the font's digits are used).
;@ print_bcd(HL=digits:ptr, A=bytes:u8, B=col:u8, C=row:u8, E=colour:u8) -> B=col:u8
;@   clobbers AF AF' D HL
;@   cost ~950 per byte
;@   stack 12
; ---------------------------------------------------------------------
print_bcd:
.byte:  push af
        ld a,(hl)
        push hl
        push af
        rrca
        rrca
        rrca
        rrca
        and $0F
        add a,"0"
        call print_glyph
        inc b
        pop af
        and $0F
        add a,"0"
        call print_glyph
        inc b
        pop hl
        inc hl
        pop af
        dec a
        jr nz,.byte
        ret

; ---------------------------------------------------------------------
; print_u8: print A (0-255) as 3 digits ("007"). B, C, E as print_glyph.
; Out: B after the number. Clobbers AF, AF', D, HL.
;@ print_u8(A=value:u8, B=col:u8, C=row:u8, E=colour:u8) -> B=col:u8
;@   clobbers AF AF' D HL
;@   cost 1365..1595
;@   stack 8
; ---------------------------------------------------------------------
print_u8:
        ld l,a
        ld h,"0"-1
.h:     inc h
        sub 100
        jr nc,.h
        add a,100
        ld l,a
        ld a,h
        push hl
        call print_glyph
        inc b
        pop hl
        ld a,l
        ld h,"0"-1
.t:     inc h
        sub 10
        jr nc,.t
        add a,10+"0"
        ld l,a
        ld a,h
        push hl
        call print_glyph
        inc b
        pop hl
        ld a,l
        call print_glyph
        inc b
        ret

; ---------------------------------------------------------------------
; cls: clear the draw screen: bitmap 0, every attribute A.
; Keeps A. Clobbers F, BC, DE, HL.  (145212 T with LDIR)
;@ cls(A=colour:u8)
;@   clobbers F BC DE HL
;@   cost 145212
;@   stack 2
; ---------------------------------------------------------------------
cls:
        push af
        ld a,(scr_hi)
        ld h,a
        ld l,0
        ld d,h
        ld e,1
        ld bc,6143
        ld (hl),l
        ldir
        pop af
        inc hl
        inc de
        ld (hl),a
        ld bc,767
        ldir
        ret

; ---------------------------------------------------------------------
; fill_attr: fill a rectangle of attributes on the draw screen.
;   In: B = column, C = row, D = width, E = height, A = attribute
;   Keeps A, D. Clobbers F, BC, E, HL.
;@ fill_attr(B=col:u8, C=row:u8, D=width:u8, E=height:u8, A=colour:u8)
;@   clobbers F BC E HL
;@   stack 4
; ---------------------------------------------------------------------
fill_attr:
        push af
        call cell_attr
        pop af
.row:   push hl
        ld b,d
.cell:  ld (hl),a
        inc l
        djnz .cell
        pop hl
        ld bc,32
        add hl,bc
        dec e
        jr nz,.row
        ret

; ---------------------------------------------------------------------
; clear_rect: zero the pixels of a rectangle of cells.
;   In: B = column, C = row, D = width, E = height. Keeps B, D.
;   Clobbers AF, C, E, HL.
;@ clear_rect(B=col:u8, C=row:u8, D=width:u8, E=height:u8)
;@   clobbers AF C E HL
;@   stack 4
; ---------------------------------------------------------------------
clear_rect:
.row:   push bc
        call cell_pix
        ld c,8
.line:  push hl
        ld b,d
        xor a
.byte:  ld (hl),a
        inc l
        djnz .byte
        pop hl
        inc h
        dec c
        jr nz,.line
        pop bc
        inc c
        dec e
        jr nz,.row
        ret
