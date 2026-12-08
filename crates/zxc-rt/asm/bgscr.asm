; zxc runtime: BASIC's SCREEN$(row, column) (with bgfx: report B outside
; the screen).

G_CHARS         equ $5C36

; ---------------------------------------------------------------------
; __zxc_gscreen: SCREEN$(row, column): the character of the font (CHARS
; + 256, codes 32-127) whose eight bytes the cell holds, plain or
; inverse, the first that matches; "" if none (as the ROM's).
;@ __zxc_gscreen(BC=row:i16, DE=col:i16) -> HL=s:ptr
;@   clobbers AF BC DE
; ---------------------------------------------------------------------
__zxc_gscreen:
        call __zxc_g_cell
        and $18                 ; H: $40 + the third, L: line * 32 + column
        or $40
        ld h,a
        ld a,c
        rrca
        rrca
        rrca
        and $E0
        or e
        ld l,a
        ld de,(G_CHARS)
        inc d                   ; DE: the font's space
        ld c,32
.char:  ld a,(de)
        xor (hl)
        jr z,.first
        inc a
        jr nz,.next             ; neither the character nor its inverse
        dec a
.first: ld b,a                  ; B: 0 plain, $FF inverse
        push de
        push hl
        push bc
        ld c,7
.rows:  inc de
        inc h
        ld a,(de)
        xor (hl)
        xor b
        jr nz,.miss
        dec c
        jr nz,.rows
        pop bc
        pop hl
        pop de
        ld a,c
        jp __zxc_str_chr
.miss:  pop bc
        pop hl
        pop de
.next:  ld a,e
        add a,8
        ld e,a
        jr nc,.nc
        inc d
.nc:    inc c
        bit 7,c
        jr z,.char
        ld hl,0                 ; ""
        ret
