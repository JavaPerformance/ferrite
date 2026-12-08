; =====================================================================
; Ferrite Game Kit 2 - maths (mx_): multiply through a quarter-square
; table, divide, square root, sine and cosine, atan2 and distance, in
; the fixed-point formats games use:
;   fx88  s8.8 in 16 bits (positions, velocities): 256 = 1.0
;   fx14  s1.14 in 16 bits (unit vectors, sines): 16384 = 1.0
;   s0.7  signed byte sines: 127 = 1.0 (128 * sin, rounded, kept to +-127)
;   ang   u8 angle, 256 = one turn; ang16: u16, 65536 = one turn.
;         Angles count from +x towards +y: (cos a, sin a) points at a.
;         On the screen (y down) that is clockwise, 192 = straight up.
; Every routine is checked against a Rust model in ferrite-games
; (tests/maths.rs): exhaustively for one- and two-byte inputs, with
; 100,000 random inputs for wider ones.
;
; Worked example: a needle of length 20 at angle A from (cx, cy):
;       call mx_cos             ; A = cos, s0.7
;       ld e,20
;       call mx_mul8s           ; HL = 20 * cos * 128 (s8.7)
;       ...                     ; H*2 + (L >> 7) = x offset in pixels
;
; Configuration (EQUs, or [kit] keys once the build driver lands):
;@ module maths
;@ config MX_TRIG 1
;@ config MX_RECIP 1
;   MX_TRIG  1 = the sine tables and the trig routines (768 B), 0 = none
;   MX_RECIP 1 = mx_recip and its 512-byte table (assembled data), 0 = none
; Tables, built by mx_init (page aligned, uncontended RAM):
;@ reserve MX_QSQ 1024 page fast
;@ reserve MX_SIN 768*MX_TRIG page fast
;   MX_QSQ   quarter squares: entry i (0-511) = (i-256)^2 / 4, low bytes
;            at MX_QSQ (2 pages), high bytes at MX_QSQ+512
;   MX_SIN   sine, fx14: low bytes at MX_SIN, high bytes at MX_SIN+256;
;            s0.7 at MX_SIN+512 (cosine = sine of angle + 64)
; The routines keep no variables (all are reentrant except through the
; tables, which never change after mx_init).
; =====================================================================

        IFNDEF MX_TRIG
MX_TRIG     equ 1
        ENDIF
        IFNDEF MX_RECIP
MX_RECIP    equ 1
        ENDIF

; ---------------------------------------------------------------------
; mx_init: build the tables (about 56,000 T; MX_TRIG 0: 33,000).
;@ mx_init()
;@   clobbers AF BC DE HL
;@   stack 2
; ---------------------------------------------------------------------
mx_init:
        ld de,0                 ; f(n) = n*n/4, n = 0..255
        ld c,e
.q:     ld h,MX_QSQ/256+1       ; entry 256+n
        ld l,c
        ld (hl),e
        ld h,MX_QSQ/256+3
        ld (hl),d
        ld a,c
        neg
        jr z,.n0                ; n = 0: entry 256 only
        ld l,a                  ; entry 256-n
        ld h,MX_QSQ/256
        ld (hl),e
        ld h,MX_QSQ/256+2
        ld (hl),d
.n0:    inc c
        jr z,.top
        ld a,c                  ; f(n+1) = f(n) + (n+1)/2
        srl a
        add a,e
        ld e,a
        jr nc,.q
        inc d
        jr .q
.top:   ld hl,MX_QSQ            ; entry 0: f(256) = 16384
        ld (hl),0
        ld h,MX_QSQ/256+2
        ld (hl),$40
        IF MX_TRIG
        ld hl,mx_quarter        ; sines of angles 0..64, mirrored
        ld c,0
.s:     ld e,(hl)
        inc hl
        ld d,(hl)
        inc hl
        push hl
        ld h,MX_SIN/256         ; fx14 at k and 128-k
        ld l,c
        ld (hl),e
        inc h
        ld (hl),d
        ld a,128
        sub c
        ld l,a
        ld (hl),d
        dec h
        ld (hl),e
        ld a,e                  ; s0.7 = min(127, (s + 64) >> 7)
        add a,64
        ld b,a
        ld a,d
        adc a,0
        sla b
        rla
        cp 128
        jr c,.s8
        ld a,127
.s8:    ld h,MX_SIN/256+2
        ld (hl),a               ; at 128-k
        ld l,c
        ld (hl),a               ; at k
        neg
        ld b,a
        ld a,c
        add a,128
        ld l,a
        ld (hl),b               ; -s at 128+k
        xor a
        sub c
        ld l,a
        ld (hl),b               ; and 256-k
        xor a                   ; fx14: -s at 128+k and 256-k
        sub e
        ld e,a
        sbc a,a
        sub d
        ld d,a
        ld h,MX_SIN/256
        ld (hl),e
        inc h
        ld (hl),d
        ld a,c
        add a,128
        ld l,a
        ld (hl),d
        dec h
        ld (hl),e
        pop hl
        inc c
        ld a,c
        cp 65
        jr nz,.s
        ENDIF
        ret

; ---------------------------------------------------------------------
; Multiplication. a*b = f(a+b) - f(a-b) with f(n) = n*n/4 rounded down
; (exact: a+b and a-b are both even or both odd).
;
; mx_mul8s: HL = A * E, signed bytes.
;@ mx_mul8s(A=a:i8, E=b:i8) -> HL=product:i16
;@   clobbers AF C DE
;@   cost 149
;@   pure
; mx_mul8u: HL = A * E, unsigned bytes (the signed table offset by
; 128 * (a + b) - 16384).
;@ mx_mul8u(A=a:u8, E=b:u8) -> HL=product:u16
;@   clobbers AF BC DE
;@   cost 183
;@   pure
; ---------------------------------------------------------------------
mx_mul8s:
        xor $80                 ; a + 128
        ld c,a
        ld a,e
        xor $80                 ; b + 128
        ld e,a
        add a,c                 ; entry a+b+256 (9 bits)
        ld l,a
        ld a,MX_QSQ/256
        adc a,0
        ld h,a
        ld a,c                  ; entry a-b+256: (a+128) - (b+128), the
        sub e                   ; page MX_QSQ+1 unless it borrowed
        ld e,a
        sbc a,a
        add a,MX_QSQ/256+1
        ld d,a
        ld a,(hl)               ; f(a+b) - f(a-b)
        ex de,hl
        sub (hl)
        ld c,a
        inc h                   ; (INC keeps the borrow)
        inc h
        inc d
        inc d
        ld a,(de)
        sbc a,(hl)
        ld h,a
        ld l,c
        ret

mx_mul8u:
        ld c,a
        add a,e                 ; s = a+b: entry s = f(s-256)
        ld l,a
        ld a,MX_QSQ/256
        adc a,0
        ld h,a
        ld a,c                  ; entry a-b+256 = f(a-b): page +1 unless
        sub e                   ; it borrowed
        ld e,a
        sbc a,a
        add a,MX_QSQ/256+1
        ld d,a
        ld a,(hl)
        ex de,hl                ; DE -> entry s from here on
        sub (hl)
        ld c,a
        inc h
        inc h
        inc d
        inc d
        ld a,(de)
        sbc a,(hl)
        ld b,a                  ; BC = f(s-256) - f(a-b)
        ld a,d                  ; + 128*s - 16384: s from DE
        sub MX_QSQ/256+2
        rra
        ld a,e
        rra                     ; A = s >> 1, carry = s & 1
        ld l,0
        rr l
        sub 64
        ld h,a
        add hl,bc
        ret

; ---------------------------------------------------------------------
; mx_mul16x8u: A:HL = BC * A (unsigned, 24 bits): eight shift-and-add
; steps, the multiplier's bits leaving A at the top while the product's
; high byte comes in at the bottom (Ferrite Flight's m16x8).
;@ mx_mul16x8u(BC=a:u16, A=b:u8) -> A=high:u8, HL=low:u16
;@   clobbers F
;@   cost 225..319
;@   pure
; ---------------------------------------------------------------------
mx_mul16x8u:
        ld hl,0
        add a,a
        jr nc,$+4
        ld h,b
        ld l,c
        rept 7
        add hl,hl
        rla
        jr nc,$+5
        add hl,bc
        adc a,0
        endr
        ret

; mx_mul16: DEHL = HL * DE, unsigned. About half the time when D = 0.
;@ mx_mul16(HL=a:u16, DE=b:u16) -> DEHL=product:u32
;@   clobbers AF BC
;@   cost 283..794
;@   stack 4
;@   pure
mx_mul16:
        ld b,h
        ld c,l
        ld a,d
        or a
        jr nz,.long
        ld a,e
        call mx_mul16x8u
        ld e,a
        ret                     ; D = 0
.long:  ld a,e
        call mx_mul16x8u        ; A:HL = a * low(b)
        push hl
        ld e,a
        ld a,d
        call mx_mul16x8u        ; A:HL = a * high(b), 8 bits up
        ld d,a
        ld b,h
        ld c,l
        pop hl
        ld a,h
        add a,c
        ld h,a
        ld a,e
        adc a,b
        ld e,a
        ld a,d
        adc a,0
        ld d,a
        ret

; mx_mulfx: HL = HL * DE / 256 rounded down, signed fx88 (the result
; wraps beyond +-128.0).
;@ mx_mulfx(HL=a:i16, DE=b:i16) -> HL=product:i16
;@   clobbers AF BC DE
;@   cost 397..980
;@   stack 8
;@   pure
mx_mulfx:
        ld a,h
        xor d
        push af                 ; sign of the result
        bit 7,h
        jr z,.a
        xor a
        sub l
        ld l,a
        sbc a,a
        sub h
        ld h,a
.a:     bit 7,d
        jr z,.b
        xor a
        sub e
        ld e,a
        sbc a,a
        sub d
        ld d,a
.b:     call mx_mul16
        pop af
        jp p,.p
        xor a                   ; negate (bits 0-23 are enough)
        sub l
        ld l,a
        ld a,0
        sbc a,h
        ld h,a
        ld a,0
        sbc a,e
        ld e,a
.p:     ld l,h
        ld h,e
        ret

; mx_mul16s8: HL = HL * E / 128 rounded down (a word times an s0.7
; factor, for rotation matrices; wraps only for -32768 * -128).
;@ mx_mul16s8(HL=a:i16, E=b:i8) -> HL=product:i16
;@   clobbers AF BC
;@   cost 381..530
;@   stack 4
;@   pure
mx_mul16s8:
        ld a,h
        xor e
        push af
        bit 7,h
        jr z,.a
        xor a
        sub l
        ld l,a
        sbc a,a
        sub h
        ld h,a
.a:     ld b,h
        ld c,l
        ld a,e
        bit 7,a
        jr z,.b
        neg
.b:     call mx_mul16x8u        ; A:HL = |a| * |b|
        pop bc
        bit 7,b
        jr z,.p
        ld c,a                  ; negate the 24 bits
        xor a
        sub l
        ld l,a
        ld a,0
        sbc a,h
        ld h,a
        ld a,0
        sbc a,c
.p:     sla l                   ; >> 7: bits 7-22
        rl h
        rla
        ld l,h
        ld h,a
        ret

; ---------------------------------------------------------------------
; Division (unsigned, restoring, unrolled).
;
; mx_div16_8: HL = HL / E, A = the remainder (E <> 0). Eight steps when
; the quotient fits a byte (H < E), else sixteen.
;@ mx_div16_8(HL=n:u16, E=d:u8) -> HL=quotient:u16, A=remainder:u8
;@   clobbers F
;@   cost 288..690
;@   pure
;@   requires d <> 0
; ---------------------------------------------------------------------
mx_div16_8:
        ld a,h
        cp e
        jr nc,.full
        rept 8                  ; quotient < 256: shift L through A
        sla l
        rla
        jr c,$+5
        cp e
        jr c,$+4
        sub e
        inc l
        endr
        ld h,0
        ret
.full:  xor a
        rept 16
        add hl,hl
        rla
        jr c,$+5
        cp e
        jr c,$+4
        sub e
        inc l
        endr
        ret

; mx_div16: HL = HL / DE, DE = the remainder (DE = 0 gives $FFFF and
; the dividend).
;@ mx_div16(HL=n:u16, DE=d:u16) -> HL=quotient:u16, DE=remainder:u16
;@   clobbers AF BC
;@   cost 1292..1334
;@   pure
mx_div16:
        ld a,h
        ld c,l                  ; AC = n, the quotient comes in at the bottom
        ld hl,0
        ld b,16
.l:     sla c
        rla
        adc hl,hl
        jr c,.o                 ; 17 bits: larger than any divisor
        sbc hl,de
        jr nc,.s
        add hl,de
        djnz .l
        jr .d
.o:     or a
        sbc hl,de
.s:     inc c
        djnz .l
.d:     ex de,hl
        ld h,a
        ld l,c
        ret

; mx_div32_16: DEHL = DEHL / BC, BC = the remainder (BC <> 0). Sixteen
; steps when the quotient fits 16 bits (DE < BC), else 32. The
; remainder is kept in HL' (Ferrite Flight's divu32).
;@ mx_div32_16(DEHL=n:u32, BC=d:u16) -> DEHL=quotient:u32, BC=remainder:u16
;@   clobbers AF BC' HL'
;@   cost 1777..3600
;@   stack 2
;@   pure
;@   requires d <> 0
mx_div32_16:
        push bc
        exx
        pop bc                  ; BC' = divisor
        exx
        ld a,d                  ; DE < BC?
        cp b
        jr c,.short
        jr nz,.long
        ld a,e
        cp c
        jr c,.short
.long:  exx
        ld hl,0
        exx
        ld a,32
        jr .loop
.short: push de                 ; remainder = DE, divide HL in 16 steps
        exx
        pop hl
        exx
        ld d,h
        ld e,l
        ld hl,0
        ld a,16
.loop:  add hl,hl
        rl e
        rl d
        exx
        adc hl,hl
        jr c,.over
        sbc hl,bc
        jr nc,.one
        add hl,bc
        exx
        dec a
        jr nz,.loop
        jr .done
.over:  or a
        sbc hl,bc
.one:   exx
        inc l
        dec a
        jr nz,.loop
.done:  exx
        push hl
        exx
        pop bc
        ret

; ---------------------------------------------------------------------
; mx_sqrt16: A = the square root of HL, rounded down. Digit by digit:
; four steps in bytes while the numbers are small, four in words.
;@ mx_sqrt16(HL=n:u16) -> A=root:u8
;@   clobbers F BC DE HL
;@   cost 744..820
;@   pure
; ---------------------------------------------------------------------
mx_sqrt16:
        ld b,h                  ; B = bits for the first four steps
        ld c,l                  ; C = for the last four
        ld hl,0                 ; L = remainder, E = 2 * root
        ld e,l
        rept 4
        sla b
        rl l
        sla b
        rl l                    ; remainder = remainder*4 + 2 bits
        sla e                   ; root * 2
        ld a,l
        scf
        sbc a,e                 ; remainder - (2*root*2 + 1)
        jr c,$+5
        ld l,a
        inc e                   ; a 1 bit: root*2 + 2
        inc e
        endr
        ld d,h                  ; now in words: HL remainder, DE 2*root
        rept 4
        sla c
        adc hl,hl
        sla c
        adc hl,hl
        ex de,hl
        add hl,hl
        ex de,hl
        scf
        sbc hl,de
        jr nc,$+6
        add hl,de               ; too big: put it back
        inc hl
        jr $+4
        inc de
        inc de
        endr
        srl d
        rr e
        ld a,e
        ret

; ---------------------------------------------------------------------
; mx_sqrt32: HL = the square root of DEHL, rounded down. The top word's
; eight steps as mx_sqrt16 (keeping the remainder), then eight more with
; a 24-bit remainder (A:HL) and 2 * root in C:DE; the low word is shifted
; out of IX (kept).
;@ mx_sqrt32(DEHL=n:u32) -> HL=root:u16
;@   clobbers AF BC DE
;@   cost 1894..2132
;@   stack 4
;@   pure
; ---------------------------------------------------------------------
mx_sqrt32:
        push ix
        push hl
        pop ix                  ; IX = the low word
        ld b,d                  ; B, C = the high word's bytes
        ld c,e
        ld hl,0                 ; L = remainder, E = 2 * root
        ld e,l
        rept 4
        sla b
        rl l
        sla b
        rl l
        sla e
        ld a,l
        scf
        sbc a,e
        jr c,$+5
        ld l,a
        inc e
        inc e
        endr
        ld d,h                  ; words: HL remainder, DE = 2 * root
        rept 4
        sla c
        adc hl,hl
        sla c
        adc hl,hl
        ex de,hl
        add hl,hl
        ex de,hl
        scf
        sbc hl,de
        jr nc,$+6
        add hl,de
        inc hl
        jr $+4
        inc de
        inc de
        endr
        xor a                   ; A:HL remainder, C:DE = 2 * root
        ld c,a
        rept 8
        add ix,ix               ; remainder * 4 + the next two bits
        adc hl,hl
        rla
        add ix,ix
        adc hl,hl
        rla
        sla e                   ; C:DE = 4 * root
        rl d
        rl c
        scf                     ; remainder - (4 * root + 1)
        sbc hl,de
        sbc a,c
        jr nc,$+8
        scf                     ; too big: put it back
        adc hl,de
        adc a,c
        jr $+4
        inc e                   ; a 1 bit: 2 * (2 * root + 1)
        inc e
        endr
        srl c
        rr d
        rr e
        ex de,hl
        pop ix
        ret

        IF MX_RECIP
; ---------------------------------------------------------------------
; mx_recip: the reciprocal of HL = z (1-65535) as a mantissa and a
; shift: 1/z is about HL / 2^A, HL in 32768..65535, A in 16..31, within
; 2^-9 (0.2 %). z is shifted left until its leading 1 falls out; the
; next 8 bits pick one of 256 words, 2^31 over the middle of the range
; they stand for (mx_rec_tab, assembled data).
;@ mx_recip(HL=z:u16) -> HL=r:u16, A=shift:u8
;@   clobbers F DE
;@   cost 127..294
;@   pure
;@   requires z <> 0
; ---------------------------------------------------------------------
mx_recip:
        ld a,h
        or a
        ld a,31
        jr nz,.n
        ld h,l                  ; the high byte is 0: 8 places at once
        ld l,0
        ld a,23
.n:
        rept 8
        add hl,hl
        jr c,.k
        dec a
        endr
.k:     ld l,h                  ; the 8 bits after the leading 1
        ld h,0
        add hl,hl
        ld de,mx_rec_tab
        add hl,de
        ld e,(hl)
        inc hl
        ld d,(hl)
        ex de,hl
        ret

; mx_rec_tab: round(2^31 / (32832 + 128 k)), k = 0..255.
mx_rec_tab  equ $
        rept 256,k
        dw (2147483648 + (32832 + 128*k) / 2) / (32832 + 128*k)
        endr
        ENDIF

; ---------------------------------------------------------------------
; Sine and cosine.
        IF MX_TRIG
;
; mx_sin / mx_cos: A = sin / cos of angle A, s0.7 (-127..127).
;@ mx_sin(A=angle:u8) -> A=sine:i8
;@   clobbers HL
;@   cost 28
;@   pure
;@ mx_cos(A=angle:u8) -> A=cosine:i8
;@   clobbers F HL
;@   cost 35
;@   pure
; ---------------------------------------------------------------------
mx_cos:
        add a,64
mx_sin:
        ld l,a
        ld h,MX_SIN/256+2
        ld a,(hl)
        ret

; mx_sin14 / mx_cos14: HL = sin / cos of angle A, fx14.
;@ mx_sin14(A=angle:u8) -> HL=sine:i16
;@   clobbers AF
;@   cost 43
;@   pure
;@ mx_cos14(A=angle:u8) -> HL=cosine:i16
;@   clobbers AF
;@   cost 50
;@   pure
mx_cos14:
        add a,64
mx_sin14:
        ld l,a
        ld h,MX_SIN/256
        ld a,(hl)
        inc h
        ld h,(hl)
        ld l,a
        ret

; mx_sin16 / mx_cos16: HL = sin / cos of the 16-bit angle HL, fx14,
; between the table's entries: s0 + (s1 - s0) * (HL & 255) / 256,
; rounded (within 2 of 16384 * sin).
;@ mx_sin16(HL=angle:u16) -> HL=sine:i16
;@   clobbers AF BC DE
;@   cost 443..568
;@   stack 4
;@   pure
;@ mx_cos16(HL=angle:u16) -> HL=cosine:i16
;@   clobbers AF BC DE
;@   cost 458..583
;@   stack 4
;@   pure
mx_cos16:
        ld a,h
        add a,64
        ld h,a
mx_sin16:
        ld c,l                  ; the fraction
        ld l,h
        ld h,MX_SIN/256
        ld e,(hl)
        inc h
        ld d,(hl)               ; DE = s0
        inc l
        ld b,(hl)
        dec h
        ld a,(hl)
        sub e
        ld l,a
        ld a,b
        sbc a,d
        ld h,a                  ; HL = s1 - s0
        ld a,c
        ld b,h                  ; the sign, in B bit 7
        bit 7,h
        jr z,.p
        xor a
        sub l
        ld l,a
        sbc a,a
        sub h
        ld h,a
        ld a,c
.p:     push bc
        ld b,h
        ld c,l
        call mx_mul16x8u        ; A:HL = |s1 - s0| * fraction
        sla l                   ; + 128, >> 8
        ld l,h
        ld h,a
        jr nc,.r
        inc hl
.r:     pop bc
        bit 7,b
        jr z,.add
        ex de,hl                ; s0 - q
        or a
        sbc hl,de
        ret
.add:   add hl,de
        ret

; ---------------------------------------------------------------------
; mx_atan2: A = the angle of the vector (dx, dy) = (A, E) (ang, 0 for
; (0, 0); within 0.65 of the exact angle). From the octant's tangent
; t = 128 * min / max, rounded, and a 129-entry arctangent table.
;@ mx_atan2(A=dx:i8, E=dy:i8) -> A=angle:u8
;@   clobbers F BC HL
;@   cost 151..704
;@   stack 10
;@   pure
; ---------------------------------------------------------------------
mx_atan2:
        push de
        ld d,a
        or a
        jp p,.x
        neg
.x:     ld b,a                  ; |dx|
        ld a,e
        or a
        jp p,.y
        neg
.y:     ld c,a                  ; |dy|
        call mx_atan_oct
        bit 7,d                 ; the quadrant: D, E bit 7 = dx, dy < 0
        jr z,.r
        neg                     ; 128 - angle
        add a,128
.r:     bit 7,e
        jr z,.d
        neg
.d:     pop de
        ret

; mx_atan2_16: A = the angle of (HL, DE), 16-bit components (within 0.9).
; Both are halved until they fit a byte, then as mx_atan2.
;@ mx_atan2_16(HL=dx:i16, DE=dy:i16) -> A=angle:u8
;@   clobbers F BC HL
;@   cost 204..1250
;@   stack 12
;@   pure
mx_atan2_16:
        push de
        ld b,h                  ; the signs, for the quadrant
        ld c,d
        push bc
        bit 7,h
        jr z,.x
        xor a
        sub l
        ld l,a
        sbc a,a
        sub h
        ld h,a
.x:     bit 7,d
        jr z,.y
        xor a
        sub e
        ld e,a
        sbc a,a
        sub d
        ld d,a
.y:     ld a,h                  ; |dx|, |dy| < 256?
        or d
        jr z,.fit
        srl h
        rr l
        srl d
        rr e
        jr .y
.fit:   ld b,l
        ld c,e
        call mx_atan_oct
        pop de                  ; D, E bit 7: dx, dy < 0
        bit 7,d                 ; the quadrant: D, E bit 7 = dx, dy < 0
        jr z,.r
        neg                     ; 128 - angle
        add a,128
.r:     bit 7,e
        jr z,.d
        neg
.d:     pop de
        ret

; mx_atan_oct: A = atan(C / B) * 128 / pi rounded, 0..64, for B, C
; unsigned (0 for 0, 0).
;@ mx_atan_oct(B=x:u8, C=y:u8) -> A=angle:u8
;@   clobbers F HL
;@   cost 19..543
;@   stack 6
mx_atan_oct:
        ld a,b
        or c
        ret z
        ld a,c
        cp b
        jr c,.lo                ; y < x
        jr z,.diag
        push de                 ; y > x: 64 - atan(x / y)
        ld e,c
        ld a,b
        call .tan
        neg
        add a,64
        pop de
        ret
.diag:  ld a,32
        ret
.lo:    push de
        ld e,b
        call .tan
        pop de
        ret
; A = atan(128 * A / E), A <= E
.tan:   srl a
        ld h,a                  ; HL = 128 * a + e / 2
        ld a,0
        rra
        ld l,a
        ld a,e
        srl a
        or l
        ld l,a
        call mx_div16_8         ; the quotient fits a byte (H < E)
        ld a,l
        ld hl,mx_atan_tab
        add a,l
        ld l,a
        ld a,(hl)
        ret nc
        inc h
        ld a,(hl)
        ret

; mx_atan_tab: atan(t / 128) * 128 / pi rounded, t = 0..128.
mx_atan_tab:
        db 0,0,1,1,1,2,2,2,3,3,3,3,4,4,4,5,5,5,6,6,6,7
        db 7,7,8,8,8,8,9,9,9,10,10,10,11,11,11,11,12,12,12,13,13,13
        db 13,14,14,14,15,15,15,15,16,16,16,17,17,17,17,18,18,18,18,19,19,19
        db 19,20,20,20,20,21,21,21,21,22,22,22,22,23,23,23,23,23,24,24,24,24
        db 25,25,25,25,25,26,26,26,26,26,27,27,27,27,27,28,28,28,28,28,29,29
        db 29,29,29,29,30,30,30,30,30,31,31,31,31,31,31,32,32,32,32

; mx_quarter: 16384 * sin(2 pi k / 256) rounded, k = 0..64 (mx_init).
mx_quarter:
        dw 0,402,804,1205,1606,2006,2404,2801,3196,3590,3981,4370,4756
        dw 5139,5520,5897,6270,6639,7005,7366,7723,8076,8423,8765,9102,9434
        dw 9760,10080,10394,10702,11003,11297,11585,11866,12140,12406,12665,12916,13160
        dw 13395,13623,13842,14053,14256,14449,14635,14811,14978,15137,15286,15426,15557
        dw 15679,15791,15893,15986,16069,16143,16207,16261,16305,16340,16364,16379,16384
        ENDIF

; ---------------------------------------------------------------------
; mx_dist: A = the length of (dx, dy) approximated as max + 3/8 min
; (max + min/4 + min/8, each rounded down): -3 % to +7 % of the length,
; -9 % with the rounding down for lengths of 16 and more.
;@ mx_dist(A=dx:i8, E=dy:i8) -> A=length:u8
;@   clobbers F BC
;@   cost 98..121
;@   pure
; ---------------------------------------------------------------------
mx_dist:
        or a
        jp p,.x
        neg
.x:     ld b,a
        ld a,e
        or a
        jp p,.y
        neg
.y:     cp b                    ; A = |dy|, B = |dx|
        jr c,.m                 ; |dy| < |dx|: min = A
        ld c,a
        ld a,b
        ld b,c                  ; B = max, A = min
.m:     srl a
        srl a
        ld c,a
        srl a
        add a,c
        add a,b
        ret

; mx_dist16: HL = the length of (HL, DE) as mx_dist.
;@ mx_dist16(HL=dx:i16, DE=dy:i16) -> HL=length:u16
;@   clobbers AF BC DE
;@   cost 169..208
;@   pure
mx_dist16:
        bit 7,h
        jr z,.x
        xor a
        sub l
        ld l,a
        sbc a,a
        sub h
        ld h,a
.x:     bit 7,d
        jr z,.y
        xor a
        sub e
        ld e,a
        sbc a,a
        sub d
        ld d,a
.y:     or a                    ; HL = max, DE = min
        sbc hl,de
        add hl,de
        jr nc,.m
        ex de,hl
.m:     srl d
        rr e
        srl d
        rr e
        ld b,d
        ld c,e
        srl b
        rr c
        add hl,de
        add hl,bc
        ret
