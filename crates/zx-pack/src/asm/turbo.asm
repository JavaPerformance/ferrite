; ---------------------------------------------------------------------
; tload: Ferrite turbo loader. Loads one TZX 0x11 block: pilot, two sync
; pulses, flag byte $FF, data, XOR checksum, with pulse timings given by
; the TB_* constants (computed by zx-pack from the block timings).
;
;   In:   IX = destination, DE = length (1..65535), interrupts disabled.
;   Out:  carry set = loaded, flag and checksum right; IX/DE advanced.
;   Uses: AF, AF', BC, DE, HL, IX (not IY or HL', so BASIC survives).
;
; Edges are found by sampling EAR (bit 6 of port $FE) every 44 T-states
; while counting in B (INC B per sample, as the ROM does), so B tells the
; time since the previous edge; B wrapping to 0 is a time-out. H holds
; the last EAR level in bit 6 plus the border colour in bits 0-2: each
; edge XORs it with TB_*STRIPE and sends it to the border, so the stripes
; cost the same time whether they are visible or not.
;
; Pilot: TB_PILOT_N edges in a row that are long enough (B >= TB_PILOT_LO
; from TB_PILOT_B0). Sync: the first short edge (B < TB_SYNC_HI), then
; one more edge. Bits: two edges counted from TB_BIT (TB_FIRST for the
; first bit of a data byte, which starts after the store), a one if
; B > TB_THRESH. Both edges of a data bit are inline.
; ---------------------------------------------------------------------
tload:  ld c,$FE
        ld h,TB_PILOT_C0        ; level 0, pilot border colour
.find:  ld l,TB_PILOT_N
.pilot: ld b,TB_PILOT_B0
        call tedge
        jr nc,.find             ; nothing for too long
        ld a,b
        cp TB_PILOT_LO
        jr c,.find              ; too short for the pilot
        dec l
        jr nz,.pilot
.sync:  ld b,TB_PILOT_B0
        call tedge
        jr nc,.find
        ld a,b
        cp TB_SYNC_HI
        jr nc,.sync             ; still the pilot
        ld b,TB_PILOT_B0        ; end of the second sync pulse
        call tedge
        jr nc,.find
        ld a,h                  ; data colours from now on
        and $40
        jr z,.c0
        ld a,$40 | TB_DATA_C1
        jr .c1
.c0:    ld a,TB_DATA_C0
.c1:    ld h,a
        ld b,TB_FLAG
        call tbyte              ; flag byte
        jr nc,.find
        ld a,l
        inc a
        jr nz,.find             ; not $FF: not ours
        dec a
        ex af,af'               ; A' = checksum so far
.data:  ld l,1                  ; sentinel: 8 bits read when it leaves L
        ld b,TB_FIRST
.bit:
.e1:    inc b
        ret z
        in a,(c)
        xor h
        and $40
        jr z,.e1
        ld a,h
        xor TB_DATA_STRIPE
        ld h,a
        out ($FE),a
.e2:    inc b
        ret z
        in a,(c)
        xor h
        and $40
        jr z,.e2
        ld a,h
        xor TB_DATA_STRIPE
        ld h,a
        out ($FE),a
        ld a,TB_THRESH
        cp b                    ; carry: a long bit, a one
        ld b,TB_BIT
        rl l
        jr nc,.bit
        ld (ix+0),l
        inc ix
        ex af,af'
        xor l
        ex af,af'
        dec de
        ld a,d
        or e
        jr nz,.data
        ld b,TB_FIRST
        call tbyte              ; checksum
        ret nc
        ex af,af'
        xor l
        sub 1                   ; carry if the XOR of everything is 0
        ret

; One byte into L, B = count for its first bit. Carry set if read.
tbyte:  ld l,1
.bit:
.e1:    inc b
        ret z
        in a,(c)
        xor h
        and $40
        jr z,.e1
        ld a,h
        xor TB_DATA_STRIPE
        ld h,a
        out ($FE),a
.e2:    inc b
        ret z
        in a,(c)
        xor h
        and $40
        jr z,.e2
        ld a,h
        xor TB_DATA_STRIPE
        ld h,a
        out ($FE),a
        ld a,TB_THRESH
        cp b
        ld b,TB_BIT
        rl l
        jr nc,.bit
        ret

; Wait for one edge (pilot and sync). Carry clear on a time-out.
tedge:  inc b
        ret z
        in a,(c)
        xor h
        and $40
        jr z,tedge
        ld a,h
        xor TB_PILOT_STRIPE
        ld h,a
        out ($FE),a
        scf
        ret
tload_end:
