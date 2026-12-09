        org $8000
ANIM_GOTO equ 1
start:  di
        ld de,$4000
        ld (de),a
        ld hl,$4000
        inc de
        ld bc,6143
        xor a
        ld (hl),a
        ldir
        ld hl,$5800
        ld de,$5801
        ld bc,767
        ld (hl),$46
        ldir
        ld hl,g_silkwing_0_0
        ld de,$486f
        call draw16
        ld hl,g_silkwing_1_0
        ld de,$4872
        call draw16
        ld hl,g_silkwing_2_0
        ld de,$4875
        call draw16
done:   jp done
; Draw one 16x16 unshifted masked frame; two 8-line character rows.
draw16: call rows8
        ld a,d
        sub 8
        ld d,a
        ld a,e
        add a,32
        ld e,a
rows8:  ld b,8
row:    inc hl
        ld a,(hl)
        ld (de),a
        inc hl
        inc hl
        inc e
        ld a,(hl)
        ld (de),a
        dec e
        inc hl
        inc d
        djnz row
        ret
        include "gen/wing.asm"
