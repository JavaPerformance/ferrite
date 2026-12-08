; zxc runtime: --sinclair's CIRCLE and DRAW with an angle, by the ROM's
; own routines (rom profile: the ROM's calculator, system variables and
; PLOT-SUB).

; STACK-NUM: the 5 bytes at HL onto the calculator stack.
;@ __zxc_g_stacknum(HL=p:ptr)
;@   clobbers AF BC DE HL
__zxc_g_stacknum: equ $33B4
; The ROM's CIRCLE and DRAW x, y, a after their syntax checks (the three
; numbers on the calculator stack).
;@ __zxc_g_romcircle()
;@   clobbers AF BC DE HL ALT
__zxc_g_romcircle: equ $232D
;@ __zxc_g_romarc()
;@   clobbers AF BC DE HL ALT
__zxc_g_romarc: equ $2394

; ---------------------------------------------------------------------
; __zxc_gcircle_s / __zxc_garc_s: CIRCLE x, y, r and DRAW dx, dy, a by
; the ROM's own routines (--sinclair: its pixels need its calculator's
; arithmetic): the three numbers on the calculator stack, then the
; statement's code after its syntax checks ($232D, $2394).
;@ __zxc_gcircle_s(HL=x:ptr, DE=y:ptr, BC=r:ptr)
;@   clobbers AF BC DE HL ALT
; ---------------------------------------------------------------------
__zxc_gcircle_s:
        push iy
        ld iy,$5C3A
        push bc
        push de
        call __zxc_g_stacknum
        pop hl
        call __zxc_g_stacknum
        pop hl
        call __zxc_g_stacknum
        call __zxc_g_romcircle
        pop iy
        ret

;@ __zxc_garc_s(HL=dx:ptr, DE=dy:ptr, BC=a:ptr)
;@   clobbers AF BC DE HL ALT
__zxc_garc_s:
        push iy
        ld iy,$5C3A
        push bc
        push de
        call __zxc_g_stacknum
        pop hl
        call __zxc_g_stacknum
        pop hl
        call __zxc_g_stacknum
        call __zxc_g_romarc
        pop iy
        ret
