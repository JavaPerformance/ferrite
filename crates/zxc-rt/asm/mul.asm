; zxc runtime: multiplication.

; ---------------------------------------------------------------------
; __zxc_mul16: HL = HL * DE, low 16 bits (the same for signed and
; unsigned). Eight steps when either operand is below 256.
;@ __zxc_mul16(HL=a:u16, DE=b:u16) -> HL=r:u16
;@   clobbers AF BC DE
;@   cost 410..853
; ---------------------------------------------------------------------
__zxc_mul16:
        ld a,d
        or a
        jr z,.small             ; DE < 256: E is the multiplier
        ld a,h
        or a
        jr nz,.full
        ex de,hl                ; HL < 256: swap
.small:
        ld b,h
        ld c,l
        ld hl,0
        ld a,e
        ld d,8
        jr .lo
.full:
        ld b,h
        ld c,l
        ld hl,0
        ld a,d
        ld d,8
.hi:
        add hl,hl
        add a,a
        jr nc,.hs
        add hl,bc
.hs:
        dec d
        jr nz,.hi
        ld a,e
        ld d,8
.lo:
        add hl,hl
        add a,a
        jr nc,.ls
        add hl,bc
.ls:
        dec d
        jr nz,.lo
        ret

; ---------------------------------------------------------------------
; __zxc_umul16x32: DEHL = BC * DE, unsigned 16 x 16 -> 32 bits, a byte
; of DE at a time (A:HL = BC * byte in eight unrolled steps); one byte
; when DE is below 256.
;@ __zxc_umul16x32(BC=a:u16, DE=b:u16) -> DEHL=r:u32
;@   clobbers AF BC
;@   cost 269..747
; ---------------------------------------------------------------------
__zxc_umul16x32:
        ld hl,0
        ld a,d
        or a
        jp z,.short
        add hl,hl
        rla
        jr nc,.h0
        add hl,bc
        adc a,0
.h0:
        add hl,hl
        rla
        jr nc,.h1
        add hl,bc
        adc a,0
.h1:
        add hl,hl
        rla
        jr nc,.h2
        add hl,bc
        adc a,0
.h2:
        add hl,hl
        rla
        jr nc,.h3
        add hl,bc
        adc a,0
.h3:
        add hl,hl
        rla
        jr nc,.h4
        add hl,bc
        adc a,0
.h4:
        add hl,hl
        rla
        jr nc,.h5
        add hl,bc
        adc a,0
.h5:
        add hl,hl
        rla
        jr nc,.h6
        add hl,bc
        adc a,0
.h6:
        add hl,hl
        rla
        jr nc,.h7
        add hl,bc
        adc a,0
.h7:
        push hl                 ; BC * D: A:HL, to be shifted up a byte
        ld d,a
        ld a,e
        ld hl,0
        add hl,hl
        rla
        jr nc,.l0
        add hl,bc
        adc a,0
.l0:
        add hl,hl
        rla
        jr nc,.l1
        add hl,bc
        adc a,0
.l1:
        add hl,hl
        rla
        jr nc,.l2
        add hl,bc
        adc a,0
.l2:
        add hl,hl
        rla
        jr nc,.l3
        add hl,bc
        adc a,0
.l3:
        add hl,hl
        rla
        jr nc,.l4
        add hl,bc
        adc a,0
.l4:
        add hl,hl
        rla
        jr nc,.l5
        add hl,bc
        adc a,0
.l5:
        add hl,hl
        rla
        jr nc,.l6
        add hl,bc
        adc a,0
.l6:
        add hl,hl
        rla
        jr nc,.l7
        add hl,bc
        adc a,0
.l7:
        pop bc                  ; B:C = the high product's middle bytes
        ld e,a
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
.short: ld a,e
        add hl,hl
        rla
        jr nc,.s0
        add hl,bc
        adc a,0
.s0:
        add hl,hl
        rla
        jr nc,.s1
        add hl,bc
        adc a,0
.s1:
        add hl,hl
        rla
        jr nc,.s2
        add hl,bc
        adc a,0
.s2:
        add hl,hl
        rla
        jr nc,.s3
        add hl,bc
        adc a,0
.s3:
        add hl,hl
        rla
        jr nc,.s4
        add hl,bc
        adc a,0
.s4:
        add hl,hl
        rla
        jr nc,.s5
        add hl,bc
        adc a,0
.s5:
        add hl,hl
        rla
        jr nc,.s6
        add hl,bc
        adc a,0
.s6:
        add hl,hl
        rla
        jr nc,.s7
        add hl,bc
        adc a,0
.s7:
        ld e,a
        ld d,0
        ret

; ---------------------------------------------------------------------
; __zxc_mul32: __zxc_l = __zxc_l * __zxc_r, low 32 bits.
; When both operands are 16-bit values sign-extended (the usual case for
; fixed point), one 16 x 16 multiply and two corrections do.
;@ __zxc_mul32()
;@   clobbers AF BC DE HL
;@   cost 1150..2800
;@   requires operands in __zxc_l and __zxc_r
; ---------------------------------------------------------------------
__zxc_mul32:
        ld bc,(__zxc_l)
        ld a,b
        rla
        sbc a,a                 ; the sign of the low word
        ld hl,__zxc_l+2
        cp (hl)
        jr nz,.long
        inc hl
        cp (hl)
        jr nz,.long
        ld de,(__zxc_r)
        ld a,d
        rla
        sbc a,a
        ld hl,__zxc_r+2
        cp (hl)
        jr nz,.long
        inc hl
        cp (hl)
        jr nz,.long
        call __zxc_umul16x32    ; DEHL = al * bl, unsigned
        ex de,hl                ; HL = high word
        ld a,(__zxc_l+1)
        add a,a
        jr nc,.ap
        ld bc,(__zxc_r)         ; al < 0: high -= bl
        or a
        sbc hl,bc
.ap:
        ld a,(__zxc_r+1)
        add a,a
        jr nc,.bp
        ld bc,(__zxc_l)         ; bl < 0: high -= al
        or a
        sbc hl,bc
.bp:
        ld (__zxc_l+2),hl
        ld (__zxc_l),de
        ret
.long:
        ld hl,(__zxc_l)
        ld de,(__zxc_r+2)
        call __zxc_mul16        ; al * bh
        push hl
        ld hl,(__zxc_l+2)
        ld de,(__zxc_r)
        call __zxc_mul16        ; ah * bl
        pop de
        add hl,de
        push hl                 ; the cross terms go to the high word
        ld bc,(__zxc_l)
        ld de,(__zxc_r)
        call __zxc_umul16x32    ; al * bl, 32 bits
        pop bc
        ex de,hl
        add hl,bc
        ex de,hl
        ld (__zxc_l),hl
        ld (__zxc_l+2),de
        ret
