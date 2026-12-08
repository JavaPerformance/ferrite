; zxc runtime: Float arithmetic through the ROM's calculator ([compile]
; float = "rom", the default). `fown` provides the same entry points
; with our own routines (float = "own"); the compiler calls these names
; only. Results are the ROM's, bit for bit (zx-romfp is the model).

; ---------------------------------------------------------------------
; __zxc_fadd .. __zxc_fdiv: *HL = *DE op *BC.
;@ __zxc_fadd(HL=d:ptr, DE=a:ptr, BC=b:ptr)
;@   clobbers AF BC DE HL ALT
; ---------------------------------------------------------------------
__zxc_fadd:
        ld a,$0F
        jp __zxc_fcalc2
;@ __zxc_fsub(HL=d:ptr, DE=a:ptr, BC=b:ptr)
;@   clobbers AF BC DE HL ALT
__zxc_fsub:
        ld a,$03
        jp __zxc_fcalc2
;@ __zxc_fmul(HL=d:ptr, DE=a:ptr, BC=b:ptr)
;@   clobbers AF BC DE HL ALT
__zxc_fmul:
        ld a,$04
        jp __zxc_fcalc2
;@ __zxc_fdiv(HL=d:ptr, DE=a:ptr, BC=b:ptr)
;@   clobbers AF BC DE HL ALT
__zxc_fdiv:
        ld a,$05
        jp __zxc_fcalc2

; ---------------------------------------------------------------------
; __zxc_fneg: *HL = -*DE (the ROM's negate).
;@ __zxc_fneg(HL=d:ptr, DE=a:ptr)
;@   clobbers AF BC DE HL ALT
; ---------------------------------------------------------------------
__zxc_fneg:
        ld c,$1B
        jp __zxc_fcalc1

; ---------------------------------------------------------------------
; __zxc_fcmp: the sign of *DE - *BC as the ROM's comparisons work it out
; (they subtract): A = 0 when the difference is zero, 1 when positive,
; $FF when negative. `a < b` is fcmp(b, a) = 1, `a <= b` is fcmp(a, b)
; <> 1, and so on, exactly as the ROM's literals $09-$0E.
;@ __zxc_fcmp(DE=a:ptr, BC=b:ptr) -> A=r:i8
;@   clobbers F BC DE HL ALT
; ---------------------------------------------------------------------
__zxc_fcmp:
        ld hl,__zxc_ftmp
        ld a,$03
        call __zxc_fcalc2
        ld hl,__zxc_ftmp
        ld a,(hl)
        inc hl
        ld c,(hl)
        or c
        inc hl
        or (hl)
        inc hl
        or (hl)
        ret z
        ld a,c
        rla
        sbc a,a
        or 1
        ret
