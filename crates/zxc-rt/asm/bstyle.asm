; zxc runtime: BOLD and ITALIC (zxbc's PRINT items and statements). A
; program that uses them assembles bprint with __ZXC_STYLE (the driver
; defines it when this module is linked): PRINT then starts from the
; permanent style and every glyph line goes through __zxc_pr_sglyph.
; Programs without BOLD/ITALIC pay nothing.
;
; __zxc_pr_sty: bit 0 BOLD, bit 1 ITALIC (this PRINT's); bits 4 and 5 the
; permanent ones (the BOLD / ITALIC statements).

; ---------------------------------------------------------------------
; __zxc_pr_style: a BOLD (A = 24) or ITALIC (A = 25) item of a PRINT,
; E = 0 off, else on.
;@ __zxc_pr_style(A=code:u8, E=v:u8)
;@   clobbers AF
; ---------------------------------------------------------------------
__zxc_pr_style:
        call __zxc_pr_smask
        jr __zxc_pr_sset

; ---------------------------------------------------------------------
; __zxc_pr_sperm: the BOLD / ITALIC statement (permanent).
;@ __zxc_pr_sperm(A=code:u8, E=v:u8)
;@   clobbers AF
; ---------------------------------------------------------------------
__zxc_pr_sperm:
        call __zxc_pr_smask
        push af
        call __zxc_pr_sset
        pop af
        rlca
        rlca
        rlca
        rlca
        ; fall through

; The bits in A set (E not 0) or cleared (E = 0).
__zxc_pr_sset:
        push bc
        ld b,a
        ld a,e
        or a
        ld a,(__zxc_pr_sty)
        jr z,.clr
        or b
        jr .st
.clr:   or b
        xor b
.st:    ld (__zxc_pr_sty),a
        pop bc
        ret

; A = 1 for BOLD (code 24), 2 for ITALIC.
__zxc_pr_smask:
        cp 24
        ld a,1
        ret z
        inc a
        ret

; ---------------------------------------------------------------------
; __zxc_pr_sglyph: glyph line A styled; B = 8 - the line (8 the top).
; BOLD: the line ORed with itself rotated one pixel left. ITALIC: lines
; 0-2 one pixel right, 3-4 as they are, 5-7 one pixel left (shifted out
; at the edge). Both: ITALIC of BOLD. (zxbc's pixels, observed by running
; zxbc's output.)
;@ __zxc_pr_sglyph(A=line:u8, B=n:u8) -> A=out:u8
;@   clobbers F
; ---------------------------------------------------------------------
__zxc_pr_sglyph:
        push de
        ld e,a
        ld a,(__zxc_pr_sty)
        ld d,a
        bit 0,d
        jr z,.nobold
        ld a,e
        rlca
        or e
        ld e,a
.nobold:
        bit 1,d
        jr z,.done
        ld a,b
        cp 6
        jr c,.low
        srl e
        jr .done
.low:   cp 4
        jr nc,.done
        sla e
.done:  ld a,e
        pop de
        ret
