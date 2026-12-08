; ---------------------------------------------------------------------
; dzx0_back: ZX0 decompressor for backwards streams.
;
;   In:   HL = last byte of the compressed data,
;         DE = last byte of the destination.
;   Out:  HL = byte before the compressed data, DE = byte before the
;         output.
;   Uses: AF, BC (no IX/IY, no shadow registers, 2 stack levels).
;
; Same structure as dzx0, reading and writing downwards: the offset is
; positive (copies come from DE + offset), Elias flags are inverted
; (0 = stop) and the MSB is stored as it is.
; ---------------------------------------------------------------------
dzx0_standard_back:
dzx0_back:
        ld bc,1                 ; last offset = 1
        ld (.off+1),bc
        ld a,$80                ; empty bit buffer
.lit:   ld bc,1                 ; literal length
        add a,a
        jr nz,.l1
        ld a,(hl)
        dec hl
        rla
.l1:    call c,.more            ; flag 1: more Elias bits follow
        lddr
        add a,a                 ; after a literal: 0 = last offset, 1 = new
        jr nz,.l2
        ld a,(hl)
        dec hl
        rla
.l2:    jr c,.new
        ld bc,1                 ; length of the copy
        add a,a
        jr nz,.l3
        ld a,(hl)
        dec hl
        rla
.l3:    call c,.more
.copy:  push hl
.off:   ld hl,1                 ; the last offset (patched)
        add hl,de
        lddr
        pop hl
        add a,a                 ; after a copy: 0 = literal, 1 = new offset
        jr nz,.l4
        ld a,(hl)
        dec hl
        rla
.l4:    jr nc,.lit
.new:   ld bc,1                 ; Elias(MSB+1)
        call .flag
        dec b                   ; B = 1 only for the end marker (256)
        ret z
        dec c                   ; C = MSB
        ld b,c
        ld c,(hl)               ; 7 offset bits + first length bit
        dec hl
        srl b
        rr c                    ; BC = offset - 1, carry = first length flag
        inc bc
        ld (.off+1),bc
        ld bc,1                 ; length - 1
        call c,.more
        inc bc
        jr .copy
.flag:  add a,a                 ; Elias gamma flag: 0 = stop
        jr nz,.f1
        ld a,(hl)
        dec hl
        rla
.f1:    ret nc
.more:  add a,a                 ; data bit
        jr nz,.m1
        ld a,(hl)
        dec hl
        rla
.m1:    rl c
        rl b
        jr .flag
dzx0_back_end:
