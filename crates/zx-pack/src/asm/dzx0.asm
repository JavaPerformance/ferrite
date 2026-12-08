; ---------------------------------------------------------------------
; dzx0: ZX0 (version 2) decompressor, forward.
;
;   In:   HL = compressed data, DE = destination.
;   Out:  HL = byte after the compressed data, DE = byte after the output.
;   Uses: AF, BC (no IX/IY, no shadow registers, 2 stack levels).
;
; The last offset is kept negated in the operand of the LD HL,nn at
; .off (self-modifying), so a copy costs PUSH/LD/ADD/LDIR/POP and the
; routine must run from RAM. A holds the bit buffer: bits are shifted out
; at the top and a sentinel 1 marks its end (A = 0 after a shift: load
; the next byte). Block flags and the first Elias gamma flag are read
; inline; longer Elias codes go through .flag/.more.
; ---------------------------------------------------------------------
dzx0_standard:
dzx0:   ld bc,$FFFF             ; last offset = 1
        ld (.off+1),bc
        ld a,$80                ; empty bit buffer
.lit:   ld bc,1                 ; literal length
        add a,a
        jr nz,.l1
        ld a,(hl)
        inc hl
        rla
.l1:    call nc,.more           ; flag 0: more Elias bits follow
        ldir                    ; copy the literals
        add a,a                 ; after a literal: 0 = last offset, 1 = new
        jr nz,.l2
        ld a,(hl)
        inc hl
        rla
.l2:    jr c,.new
        ld bc,1                 ; length of the copy
        add a,a
        jr nz,.l3
        ld a,(hl)
        inc hl
        rla
.l3:    call nc,.more
.copy:  push hl
.off:   ld hl,$FFFF             ; minus the last offset (patched)
        add hl,de
        ldir
        pop hl
        add a,a                 ; after a copy: 0 = literal, 1 = new offset
        jr nz,.l4
        ld a,(hl)
        inc hl
        rla
.l4:    jr nc,.lit
.new:   ld c,$FE                ; Elias(MSB+1), data bits stored inverted:
        call .flag              ; C = ~(MSB+1)
        inc c                   ; C = -(MSB+1), 0 for the end marker (256)
        ret z
        ld b,c
        ld c,(hl)               ; 7 offset bits (inverted) + first length bit
        inc hl
        rr b                    ; carry is 1 (the Elias stop bit)
        rr c                    ; BC = -offset, carry = first length flag
        ld (.off+1),bc
        ld bc,1                 ; length - 1
        call nc,.more
        inc bc
        jr .copy
.flag:  add a,a                 ; Elias gamma flag: 1 = stop
        jr nz,.f1
        ld a,(hl)
        inc hl
        rla
.f1:    ret c
.more:  add a,a                 ; data bit
        jr nz,.m1
        ld a,(hl)
        inc hl
        rla
.m1:    rl c
        rl b
        jr .flag
dzx0_end:
