; zxc runtime: Float arithmetic with our own routines ([compile] float =
; "own"): the entry points of `fcalc` without the ROM, bit for bit the
; results of the ROM's calculator (zx-romfp is the model; tests/fown.rs
; compares them over a million random operations).
;
; Numbers are the ROM's 5 bytes: [exponent, m1, m2, m3, m4], the value
; 0.1m * 2^(exponent-128) with the sign in bit 7 of m1, or a small integer
; [0, sign 00/FF, lo, hi, 0]. Every entry takes pointers and puts the
; result at (HL), which may be one of the operands. The ROM's rules,
; worked out from zx-romfp:
;
; * Two small integers add and multiply as integers when the result fits
;   the small form; otherwise small integers become floats (-65536, the
;   small form 00 FF 00 00 00, becomes 0).
; * Addition: the number with the smaller exponent is shifted right to
;   line up, rounded to nearest with halves upwards (away from zero for a
;   positive number, towards zero for a negative one); a carry out of the
;   sum shifts it right by one, rounded the same way. A difference is
;   normalised without rounding; below 2^-128 it is 0, except that a
;   leading bit landing exactly on 2^-129 gives 2^-128.
; * Multiplication: the top 32 bits of the 64-bit product of the
;   mantissas, rounded half up on the next bit.
; * Division: the 32-bit quotient rounded half up on its 33rd bit when the
;   dividend's mantissa is not below the divisor's; otherwise the 33 bits
;   normalised, not rounded.
; * Results below 2^-128 are 0 (or 2^-128, as for addition); too large a
;   result, or a division by zero, ends in __zxc_ferror with L = 5 (the
;   ROM's "6 Number too big").
;
; Scratch: __zxc_fown_tmp (16 bytes, not kept between calls). IX and IY
; are not used.

__zxc_fown_dst  equ __zxc_fown_tmp      ; 2: where the result goes
__zxc_fown_ba   equ __zxc_fown_tmp+2    ; 5: a as a float; the quotient
__zxc_fown_bb   equ __zxc_fown_tmp+7    ; 5: b as a float; -b
__zxc_fown_flip equ __zxc_fown_tmp+12   ; 1: $80 subtracts a float b
__zxc_fown_exp  equ __zxc_fown_tmp+12   ; 2: the result's exponent (mul, div)
__zxc_fown_sgn  equ __zxc_fown_tmp+14   ; 1: the result's sign (bit 7)
__zxc_fown_dif  equ __zxc_fown_tmp+15   ; 1: $80 when the signs differ (add)

; ---------------------------------------------------------------------
; __zxc_fadd, __zxc_fsub: *HL = *DE + *BC, *HL = *DE - *BC (the ROM's
; subtraction adds the ROM's negation of *BC).
;@ __zxc_fadd(HL=d:ptr, DE=a:ptr, BC=b:ptr)
;@   clobbers AF BC DE HL
; ---------------------------------------------------------------------
__zxc_fadd:
        ld (__zxc_fown_dst),hl
        xor a
.go:    ld (__zxc_fown_flip),a
        ld a,(de)
        ld h,b
        ld l,c
        or (hl)
        jr nz,.gen
        ; Two small integers: the 17-bit sum, if it is a small integer.
        push bc
        push de
        inc de
        inc hl
        ld a,(de)
        ld c,a                  ; a's sign byte
        ld b,(hl)               ; b's
        inc de
        inc hl
        ld a,(de)
        add a,(hl)
        inc de
        inc hl
        ld h,(hl)
        ld l,a
        ld a,(de)
        adc a,h
        ld h,a                  ; HL = the low 16 bits
        ld a,c
        adc a,b                 ; the sign bytes and the carry: FE..01
        inc a
        cp 2
        jr nc,.big              ; not 00 or FF: too big for the small form
        dec a
        inc de
        ex de,hl
        ld c,(hl)               ; the ROM keeps a's fifth byte
        pop hl
        pop hl
        ld hl,(__zxc_fown_dst)
        ld (hl),0
        inc hl
        ld (hl),a
        inc hl
        ld (hl),e
        inc hl
        ld (hl),d
        inc hl
        ld (hl),c
        ret
.big:   pop de
        pop bc
.gen:   ; Floats: DE = a, BC = b.
        call __zxc_fown_two     ; HL = a, DE = b, A = a's exponent
        jr nz,.both
        jr nc,.copyb            ; a = 0: b (negated to subtract)
        ex de,hl                ; b = 0: a as a float
        ld de,__zxc_fown_ba
        call __zxc_fown_float
        jp z,__zxc_fown_zero
        xor a
        jp .copy
.copyb: ex de,hl
        ld a,(__zxc_fown_flip)
        jp .copy
.both:  ld c,a                  ; C = a's exponent
        inc hl
        inc de
        ld a,(hl)
        and $80
        ld (__zxc_fown_sgn),a   ; a's sign
        ld b,a
        ld a,(de)
        xor b
        ld b,a
        ld a,(__zxc_fown_flip)
        xor b
        and $80
        ld (__zxc_fown_dif),a   ; $80 if the signs differ
        dec hl
        dec de
        ld a,(de)
        sub c                   ; b's exponent - a's
        jr nc,.bbig
        neg
        jr .order
.bbig:  ex de,hl                ; HL = b, DE = a
        ld b,a
        ld a,(__zxc_fown_dif)   ; the sign of b
        ld c,a
        ld a,(__zxc_fown_sgn)
        xor c
        ld (__zxc_fown_sgn),a
        ld a,b
.order: ; HL = the number with the larger exponent ("big", its sign in
        ; sgn), DE = the other ("small"), A = the exponent difference.
        cp 33
        jp nc,.copyhl           ; small rounds to nothing: big
        push hl
        ex de,hl
        inc hl
        ld b,(hl)
        set 7,b
        inc hl
        ld c,(hl)
        inc hl
        ld d,(hl)
        inc hl
        ld e,(hl)               ; BCDE = small's mantissa
        ld h,a
        and 7
        jr z,.sbytes            ; A = 0: the guard byte below BCDE
        ld l,a
        xor a
.sbit:  srl b
        rr c
        rr d
        rr e
        rra
        dec l
        jr nz,.sbit
.sbytes:
        srl h
        srl h
        srl h
        jr z,.round
.sbyte: or a
        jr z,$+4
        ld a,1                  ; bits shifted out below the guard byte
        or e
        ld e,d
        ld d,c
        ld c,b
        ld b,0
        dec h
        jr nz,.sbyte
.round: ; The guard byte: bit 7 the first bit shifted out, 0-6 not zero
        ; if any other was set.
        add a,a
        jr nc,.lined
        jr nz,.up
        ld a,(__zxc_fown_sgn)   ; exactly half: up if small is positive
        ld l,a
        ld a,(__zxc_fown_dif)
        xor l
        jp m,.lined
.up:    inc e
        jr nz,.lined
        inc d
        jr nz,.lined
        inc c
        jr nz,.lined
        inc b
.lined: pop hl
        inc hl
        inc hl
        inc hl
        inc hl
        ld a,(__zxc_fown_dif)
        or a
        jr nz,.sub
        ; The same signs: add the magnitudes.
        ld a,(hl)
        add a,e
        ld e,a
        dec hl
        ld a,(hl)
        adc a,d
        ld d,a
        dec hl
        ld a,(hl)
        adc a,c
        ld c,a
        dec hl
        ld a,(hl)
        set 7,a
        adc a,b
        ld b,a
        dec hl
        ld a,(hl)               ; the exponent
        jp nc,__zxc_fown_pack
        rr b                    ; 33 bits: halve
        rr c
        rr d
        rr e
        inc a
        jp z,__zxc_fown_ovf
        jp nc,__zxc_fown_pack
        ld l,a
        ld a,(__zxc_fown_sgn)   ; a half: up if positive
        or a
        ld a,l
        jp m,__zxc_fown_pack
        inc e
        jp nz,__zxc_fown_pack
        inc d
        jp nz,__zxc_fown_pack
        inc c
        jp nz,__zxc_fown_pack
        inc b
        jp __zxc_fown_pack
.sub:   ; Different signs: subtract them.
        ld a,(hl)
        sub e
        ld e,a
        dec hl
        ld a,(hl)
        sbc a,d
        ld d,a
        dec hl
        ld a,(hl)
        sbc a,c
        ld c,a
        dec hl
        ld a,(hl)
        set 7,a
        sbc a,b
        ld b,a
        dec hl
        ld h,(hl)               ; H = the exponent
        jr nc,.norm
        xor a                   ; small was larger: negate, its sign
        sub e
        ld e,a
        ld a,0
        sbc a,d
        ld d,a
        ld a,0
        sbc a,c
        ld c,a
        ld a,0
        sbc a,b
        ld b,a
        ld a,(__zxc_fown_sgn)
        xor $80
        ld (__zxc_fown_sgn),a
.norm:  ld l,0                  ; L = the shift
.nbyte: ld a,b
        or a
        jr nz,.nbit
        or c
        or d
        or e
        jp z,__zxc_fown_zero
        ld b,c
        ld c,d
        ld d,e
        ld e,0
        ld a,l
        add a,8
        ld l,a
        jr .nbyte
.nbit:  jp m,.nexp
.nl:    inc l
        sla e
        rl d
        rl c
        adc a,a
        jp p,.nl
        ld b,a
.nexp:  ld a,h
        sub l
        jp z,__zxc_fown_tiny
        jp c,__zxc_fown_zero
        jp __zxc_fown_pack
.copyhl:
        inc hl                  ; big with the sign in sgn
        ld a,(__zxc_fown_sgn)
        xor (hl)
        and $80
        dec hl
.copy:  ; The float at HL with bit 7 of A flipping its sign.
        ld de,(__zxc_fown_dst)
        ld b,a
        ld a,(hl)
        ld (de),a
        inc hl
        inc de
        ld a,(hl)
        xor b
        ld (de),a
        inc hl
        inc de
        ld a,(hl)
        ld (de),a
        inc hl
        inc de
        ld a,(hl)
        ld (de),a
        inc hl
        inc de
        ld a,(hl)
        ld (de),a
        ret

;@ __zxc_fsub(HL=d:ptr, DE=a:ptr, BC=b:ptr)
;@   clobbers AF BC DE HL
__zxc_fsub:
        ld (__zxc_fown_dst),hl
        ld a,(bc)
        or a
        ld a,$80
        jp nz,__zxc_fadd.go     ; a float b: add it with the sign flipped
        push de                 ; a small integer: its negation in bb
        ld d,b
        ld e,c
        ld hl,__zxc_fown_bb
        call __zxc_fneg
        pop de
        ld bc,__zxc_fown_bb
        xor a
        jp __zxc_fadd.go

; ---------------------------------------------------------------------
; __zxc_fneg: *HL = -*DE (the ROM's negate: 0 stays as it is, a small
; integer stays small, -65536 becomes 0).
;@ __zxc_fneg(HL=d:ptr, DE=a:ptr)
;@   clobbers AF BC DE HL
; ---------------------------------------------------------------------
__zxc_fneg:
        ld a,(de)
        or a
        jr z,.small
        ld (hl),a
        inc de
        inc hl
        ld a,(de)
        xor $80
        ld (hl),a
        inc de
        inc hl
        ld a,(de)
        ld (hl),a
        inc de
        inc hl
        ld a,(de)
        ld (hl),a
        inc de
        inc hl
        ld a,(de)
        ld (hl),a
        ret
.small: push hl
        ex de,hl
        inc hl
        ld a,(hl)
        inc hl
        ld e,(hl)
        inc hl
        ld d,(hl)
        inc hl
        ld c,(hl)
        ld b,a                  ; B = the sign byte, DE = the low 16 bits
        or e
        or d
        jr z,.put               ; 0: as it is
        xor a
        sub e
        ld e,a
        sbc a,a
        sub d
        ld d,a
        ld c,0
        ld a,b
        cpl
        ld b,a
.put:   pop hl
        ld (hl),0
        inc hl
        ld (hl),b
        inc hl
        ld (hl),e
        inc hl
        ld (hl),d
        inc hl
        ld (hl),c
        ret

; ---------------------------------------------------------------------
; __zxc_fcmp: the sign of *DE - *BC as the ROM's comparisons work it out
; (they subtract): A = 0 when the difference is zero, 1 when positive,
; $FF when negative. `a < b` is fcmp(b, a) = 1, `a <= b` is fcmp(a, b)
; <> 1, and so on, exactly as the ROM's literals $09-$0E.
;@ __zxc_fcmp(DE=a:ptr, BC=b:ptr) -> A=r:i8
;@   clobbers F BC DE HL
; ---------------------------------------------------------------------
__zxc_fcmp:
        ld hl,__zxc_fown_ba
        call __zxc_fsub
        ld hl,__zxc_fown_ba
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

; ---------------------------------------------------------------------
; __zxc_fmul: *HL = *DE * *BC.
;@ __zxc_fmul(HL=d:ptr, DE=a:ptr, BC=b:ptr)
;@   clobbers AF BC DE HL ALT
; ---------------------------------------------------------------------
__zxc_fmul:
        ld (__zxc_fown_dst),hl
        ld a,(de)
        ld h,b
        ld l,c
        or (hl)
        jr nz,.gen
        ; Two small integers: the product, if it fits 16 bits.
        push bc
        push de
        inc de
        inc hl
        ld a,(de)
        xor (hl)
        ld (__zxc_fown_sgn),a   ; FF: the signs differ
        dec hl
        call __zxc_fown_mag
        ld b,d
        ld c,e                  ; BC = |b|
        pop hl
        push hl
        call __zxc_fown_mag     ; DE = |a|
        ld a,d
        or a
        jr z,.m8
        ld a,b
        or a
        jr nz,.big              ; both 256 or more
        ld a,c                  ; |b| multiplies |a|
        jr .m
.m8:    ld a,e                  ; |a| multiplies |b|
        ld d,b
        ld e,c
.m:     ld hl,0
        or a
        jr z,.mdone
        scf
        adc a,a                 ; a marker bit below the multiplier
.lz:    jr c,.one
        add a,a
        jr .lz
.one:   ld h,d
        ld l,e
.ml:    add a,a                 ; the next bit; zero after the last
        jr z,.mdone
        jr nc,.m0
        add hl,hl
        jr c,.big
        add hl,de
        jr nc,.ml
        jr .big
.m0:    add hl,hl
        jr nc,.ml
.big:   pop de
        pop bc
        jr .gen
.mdone: pop de
        pop de
        ex de,hl                ; DE = the product
        ld a,d
        or e
        jr z,.wr
        ld a,(__zxc_fown_sgn)
        or a
        jr z,.wr
        xor a
        sub e
        ld e,a
        sbc a,a
        sub d
        ld d,a
        ld a,$FF
.wr:    ld hl,(__zxc_fown_dst)
        ld (hl),0
        inc hl
        ld (hl),a
        inc hl
        ld (hl),e
        inc hl
        ld (hl),d
        inc hl
        ld (hl),0
        ret
.gen:   ; Floats: the exponent ea + eb - 128 (for the product's bit 63;
        ; then the product may need one shift), the sign.
        call __zxc_fown_two     ; HL = a, DE = b
        jp z,__zxc_fown_zero
        ld c,a
        ld a,(de)
        add a,c
        ld b,0
        jr nc,.elo
        sub $80
        jr c,.e                 ; 128..255
        jp nz,__zxc_fown_ovf    ; 257 and more
        inc b                   ; 256
        jr .e
.elo:   sub $80
        jp c,__zxc_fown_zero    ; below 0
.e:     ld c,a
        ld (__zxc_fown_exp),bc
        inc hl
        inc de
        ld a,(de)
        xor (hl)
        and $80
        ld (__zxc_fown_sgn),a
        ; The multiplier (zero bytes at its end are quick): a if its last
        ; byte is 0, as for an integer, otherwise b.
        inc hl
        inc hl
        inc hl
        ld a,(hl)
        or a
        jr nz,.bm
        ld b,h
        ld c,l                  ; BC = a's m4
        ex de,hl                ; HL = b's m1
        jr .load
.bm:    ld bc,3
        ex de,hl
        add hl,bc
        ld b,h
        ld c,l                  ; BC = b's m4
        ld hl,-3
        add hl,de               ; HL = a's m1
.load:  ld a,(hl)               ; the multiplicand to DE' DE
        or $80
        ld d,a
        inc hl
        ld e,(hl)
        inc hl
        push de
        ld d,(hl)
        inc hl
        ld e,(hl)
        exx
        pop de
        ld hl,0                 ; HL' HL = the sum
        exx
        ld hl,0
        ld a,(bc)               ; the multiplier from its last byte
        call .byte
        dec bc
        ld a,(bc)
        call .byte
        dec bc
        ld a,(bc)
        call .byte
        dec bc
        ld a,(bc)
        or $80
        call .mul8              ; A = product bits 30-24, CF = bit 31
        rra
        ex de,hl
        exx
        push hl
        exx
        pop bc                  ; BCDE = the product's top 32 bits
        jp __zxc_fown_fin
.z8:    ld l,h                  ; a zero byte: the sum moves down 8 bits
        exx
        ld a,l
        ld l,h
        ld h,0
        exx
        ld h,a
        ret
.byte:  or a
        jr z,.z8
.mul8:  ; Eight bits: add the multiplicand to the sum for a 1, halve the
        ; sum; the bits it loses go into A from the top.
        rept 8
        rra
        jr nc,$+7
        add hl,de
        exx
        adc hl,de
        exx
        exx
        rr h
        rr l
        exx
        rr h
        rr l
        endr
        ret

; ---------------------------------------------------------------------
; __zxc_fdiv: *HL = *DE / *BC (dividing by 0: "6 Number too big").
;@ __zxc_fdiv(HL=d:ptr, DE=a:ptr, BC=b:ptr)
;@   clobbers AF BC DE HL ALT
; ---------------------------------------------------------------------
__zxc_fdiv:
        ld (__zxc_fown_dst),hl
        call __zxc_fown_two     ; HL = a, DE = b
        jr nz,.nz
        jp c,__zxc_fown_ovf     ; b = 0
        jp __zxc_fown_zero      ; a = 0
.nz:    ld c,a                  ; the exponent: ea - eb + 129
        ld a,(de)
        ld b,a
        ld a,c
        sub b
        ld b,0
        jr c,.eneg
        add a,$81
        jr nc,.e                ; 129..255
        jp nz,__zxc_fown_ovf    ; 257 and more
        inc b                   ; 256
        jr .e
.eneg:  sub $7F
        jp c,__zxc_fown_zero    ; below 0
.e:     ld c,a
        ld (__zxc_fown_exp),bc
        inc hl
        inc de
        ld a,(de)
        xor (hl)
        and $80
        ld (__zxc_fown_sgn),a
        ; The remainder R (a's mantissa first) in HL' HL, the divisor in
        ; DE' DE, its negation in BC' BC.
        ld a,(hl)
        or $80
        ld b,a
        inc hl
        ld c,(hl)
        inc hl
        push bc
        ld b,(hl)
        inc hl
        ld c,(hl)
        push bc
        ex de,hl
        ld a,(hl)
        or $80
        ld d,a
        inc hl
        ld e,(hl)
        inc hl
        push de
        ld d,(hl)
        inc hl
        ld e,(hl)
        xor a
        sub e
        ld c,a
        ld a,0
        sbc a,d
        ld b,a
        exx
        pop de
        ld a,0
        sbc a,e
        ld c,a
        ld a,0
        sbc a,d
        ld b,a
        exx
        pop hl
        exx
        pop hl
        exx
        ; Non-restoring division. P: R >= 0, R = 2R - b; N: R < 0 (held
        ; as R + 2^32), R = 2R + b. The quotient bit is 1 when the new R
        ; is not negative. The first bit is a's mantissa - b's; the loops
        ; take a byte of bits (A = the byte so far below a marker bit, CF
        ; = the last bit, which is also the state).
        ld a,d
        or e
        jr z,.short
        or a
        sbc hl,de
        exx
        sbc hl,de
        exx
        ccf
        ld a,1
        call c,.p
        call nc,.n
        ld (__zxc_fown_ba+1),a  ; quotient bits 31-24
        rra
        ld a,1
        call c,.pe
        call nc,.ne
        ld (__zxc_fown_ba),a    ; 23-16
        rra
        ld a,1
        call c,.pe
        call nc,.ne
        ld (__zxc_fown_ba+3),a  ; 15-8
        rra
        ld a,1
        call c,.pe
        call nc,.ne
.last:  ; A = bits 7-0; the 33rd bit, then the quotient to fin.
        bit 0,a
        jr z,.ln
        add hl,hl
        exx
        adc hl,hl
        jr c,.lx
        exx
        add hl,bc
        exx
        adc hl,bc
        jr .lx
.ln:    add hl,hl
        exx
        adc hl,hl
        jr nc,.lx
        exx
        add hl,de
        exx
        adc hl,de
.lx:    exx                     ; CF = the 33rd bit
        ld e,a
        ld a,(__zxc_fown_ba+3)
        ld d,a
        ld bc,(__zxc_fown_ba)
        ld a,0
        rra
        jp __zxc_fown_fin
.short: ; The divisor's low half is 0.
        exx
        ld a,d
        xor $80
        or e
        jr z,.half
        or a
        sbc hl,de
        exx
        ccf
        ld a,1
        rla
        rrca
        rlca
        call .b16
        ld (__zxc_fown_ba+1),a
        rra
        ld a,1
        call .b16
        ld (__zxc_fown_ba),a
        rra
        ld a,1
        call .b16
        ld (__zxc_fown_ba+3),a
        rra
        ld a,1
        call .b16
        jr .last
.half:  push hl                 ; dividing by 0.5: a's mantissa
        exx
        ex de,hl
        pop bc
        xor a
        jp __zxc_fown_fin
        ; The loops: .n and .p take the last bit into A first, .ne and
        ; .pe start with the step.
.nlo:   exx                     ; 2R below -2^32: stays negative
        add hl,de
        exx
        adc hl,de
        exx
        or a
.n:     rla
        ret c
.ne:    add hl,hl
        exx
        adc hl,hl
        jr nc,.nlo
        exx
        add hl,de
        exx
        adc hl,de
        exx
        jr nc,.n
.p:     rla
        ret c
.pe:    add hl,hl
        exx
        adc hl,hl
        jr c,.phi
        exx
        add hl,bc
        exx
        adc hl,bc
        exx
        jr c,.p
        jr .n
.phi:   exx                     ; 2R of 2^32 or more: stays positive
        add hl,bc
        exx
        adc hl,bc
        exx
        scf
        jr .p
.b16:   ; The divisor's low half is 0: only the high halves add.
        ex af,af'
        ld a,h
        or l
        jr z,.pure
        ex af,af'
        jr c,.p16e
        jr .n16e
.n16l:  add hl,de
        exx
        or a
.n16:   rla
        ret c
.n16e:  add hl,hl
        exx
        adc hl,hl
        jr nc,.n16l
        add hl,de
        exx
        jr nc,.n16
.p16:   rla
        ret c
.p16e:  add hl,hl
        exx
        adc hl,hl
        jr c,.p16h
        add hl,bc
        exx
        jr c,.p16
        jr .n16
.p16h:  add hl,bc
        exx
        scf
        jr .p16
.pure:  ; R's low half is 0 too (and stays 0): 16 bits, in the alternate set.
        ex af,af'
        exx
        jr c,.ppe
        jr .pne
.pnl:   add hl,de
        or a
.pn:    rla
        jr c,.px
.pne:   add hl,hl
        jr nc,.pnl
        add hl,de
        jr nc,.pn
.pp:    rla
        jr c,.px
.ppe:   add hl,hl
        jr c,.pph
        add hl,bc
        jr c,.pp
        jr .pn
.pph:   add hl,bc
        scf
        jr .pp
.px:    exx
        ret

; ---------------------------------------------------------------------
; Helpers.

; __zxc_fown_two: DE = a, BC = b as floats: HL = a, DE = b, A = a's
; exponent. Z if a or b is 0, then CF if b is (and a is not converted).
__zxc_fown_two:
        ld a,(bc)
        or a
        jr z,.bs
        ld a,(de)
        or a
        jr z,.as
        ld h,b
        ld l,c
        ex de,hl
        ret
.bs:    push de                 ; b is a small integer
        ld h,b
        ld l,c
        ld de,__zxc_fown_bb
        call __zxc_fown_float
        pop de
        scf
        ret z
        push hl
        ex de,hl
        ld de,__zxc_fown_ba
        call __zxc_fown_float
        pop de
        ret
.as:    push bc                 ; a is a small integer, b a float
        ex de,hl
        ld de,__zxc_fown_ba
        call __zxc_fown_float
        pop de
        ret

; __zxc_fown_float: HL = a number; a small integer is written at DE as a
; float (or, for 0, just its exponent byte) and HL = DE. A = the
; exponent, Z for 0. Clobbers BC DE.
__zxc_fown_float:
        ld a,(hl)
        or a
        ret nz
        push de
        inc hl
        ld b,(hl)
        inc hl
        ld e,(hl)
        inc hl
        ld d,(hl)
        ex de,hl
        ld a,b
        or a
        jr z,.mag
        xor a
        sub l
        ld l,a
        sbc a,a
        sub h
        ld h,a
.mag:   ld a,h
        or l
        jr z,.zero
        ld c,$91
        ld a,h
        or a
        jr nz,.nib
        ld h,l
        ld l,a
        ld c,$89
.nib:   ld a,h
        and $F0
        jr nz,.sh
        add hl,hl
        add hl,hl
        add hl,hl
        add hl,hl
        ld a,c
        sub 4
        ld c,a
.sh:    add hl,hl               ; to the leading 1
        dec c
        jr nc,.sh
        ld a,b
        rla                     ; the sign in its place
        rr h
        rr l
        ex de,hl
        pop hl
        push hl
        ld (hl),c
        inc hl
        ld (hl),d
        inc hl
        ld (hl),e
        inc hl
        xor a
        ld (hl),a
        inc hl
        ld (hl),a
        pop hl
        ld a,c
        or a
        ret
.zero:  pop hl
        ld (hl),a
        ret

; __zxc_fown_mag: HL = a small integer: DE = its magnitude (-65536: 0).
; Clobbers AF HL.
__zxc_fown_mag:
        inc hl
        ld a,(hl)
        inc hl
        ld e,(hl)
        inc hl
        ld d,(hl)
        or a
        ret z
        xor a
        sub e
        ld e,a
        sbc a,a
        sub d
        ld d,a
        ret

; __zxc_fown_fin: multiplication and division: BCDE = the mantissa
; (bit 31 or 30 set), A = the next two bits (7, 6), exp = the exponent
; for bit 31 (0..256), sgn. Normalise, round half up, store.
__zxc_fown_fin:
        ld hl,(__zxc_fown_exp)
        bit 7,b
        jr nz,.top
        add a,a
        rl e
        rl d
        rl c
        rl b
        dec hl
.top:   dec h
        jr z,__zxc_fown_ovf     ; 256
        inc h
        jr nz,__zxc_fown_zero   ; -1
        inc l
        dec l
        jr z,__zxc_fown_tiny    ; 0
        add a,a
        ld a,l
        jr nc,__zxc_fown_pack
        inc e
        jr nz,__zxc_fown_pack
        inc d
        jr nz,__zxc_fown_pack
        inc c
        jr nz,__zxc_fown_pack
        inc b
        jr nz,__zxc_fown_pack
        ld b,$80
        inc a
        jr z,__zxc_fown_ovf
        ; falls into __zxc_fown_pack

; __zxc_fown_pack: store exponent A, mantissa BCDE, the sign sgn.
__zxc_fown_pack:
        ld hl,(__zxc_fown_dst)
        ld (hl),a
        inc hl
        res 7,b
        ld a,(__zxc_fown_sgn)
        or b
        ld (hl),a
        inc hl
        ld (hl),c
        inc hl
        ld (hl),d
        inc hl
        ld (hl),e
        ret

; __zxc_fown_tiny: store 2^-128 with the sign sgn.
__zxc_fown_tiny:
        ld hl,(__zxc_fown_dst)
        ld (hl),1
        inc hl
        ld a,(__zxc_fown_sgn)
        ld (hl),a
        jr __zxc_fown_zero.z3

; __zxc_fown_zero: store 0.
__zxc_fown_zero:
        ld hl,(__zxc_fown_dst)
        xor a
        ld (hl),a
        inc hl
        ld (hl),a
.z3:    xor a
        inc hl
        ld (hl),a
        inc hl
        ld (hl),a
        inc hl
        ld (hl),a
        ret

__zxc_fown_ovf:
        ld l,5
        jp __zxc_ferror
