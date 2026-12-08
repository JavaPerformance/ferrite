; zxc runtime: division. Division by zero gives the IR's defined values
; (unsigned: quotient all ones, remainder = dividend; signed: quotient -1
; or 1, remainder = dividend); MIN / -1 wraps to MIN with remainder 0.

; ---------------------------------------------------------------------
; __zxc_udiv16: HL = HL / DE, DE = HL % DE (unsigned). A divisor below
; 256 keeps the remainder in A (8 steps when the dividend is below 256
; too); a divisor of 256 or more gives a quotient below 256 (8 steps).
;@ __zxc_udiv16(HL=a:u16, DE=b:u16) -> HL=q:u16, DE=r:u16
;@   clobbers AF BC
;@   cost 55..927
; ---------------------------------------------------------------------
__zxc_udiv16:
        ld a,d
        or a
        jr nz,.wide
        or e
        jr z,.zero
        ld a,h
        or a
        ld b,16
        jr nz,.small
        ld h,l                  ; dividend below 256: its 8 bits on top
        ld l,a
        ld b,8
.small: xor a                   ; A = remainder, quotient bits into L
.loop:  add hl,hl
        rla
        jr c,.sub               ; 9 bits: certainly >= E
        cp e
        jr c,.next
.sub:   sub e
        inc l
.next:  djnz .loop
        ld e,a                  ; D is 0
        ret
.zero:  ex de,hl                ; x / 0: all ones, remainder x
        ld hl,$FFFF
        ret
.wide:  ld c,l                  ; the low byte's bits are left to bring down
        ld l,h
        ld h,0                  ; remainder = the high byte (below DE)
        ld b,8
.wloop:
        sla c
        adc hl,hl
        jr c,.over              ; 17 bits: certainly >= DE
        sbc hl,de               ; carry is clear here
        jr nc,.set
        add hl,de
        djnz .wloop
        jr .done
.over:
        or a
        sbc hl,de
.set:
        inc c
        djnz .wloop
.done:
        ex de,hl
        ld l,c
        ld h,0
        ret

; ---------------------------------------------------------------------
; __zxc_sdiv16: HL = HL / DE, DE = HL % DE (signed, truncating; the
; remainder has the dividend's sign).
;@ __zxc_sdiv16(HL=a:i16, DE=b:i16) -> HL=q:i16, DE=r:i16
;@   clobbers AF BC
;@   cost 195..1213
; ---------------------------------------------------------------------
__zxc_sdiv16:
        ld a,h
        xor d
        push af                 ; bit 7: quotient sign
        ld a,h
        push af                 ; bit 7: remainder sign
        bit 7,h
        call nz,__zxc_neg_hl
        bit 7,d
        jr z,.dpos
        ex de,hl
        call __zxc_neg_hl
        ex de,hl
.dpos:
        call __zxc_udiv16
        pop af
        rla
        jr nc,.rpos
        ex de,hl
        call __zxc_neg_hl
        ex de,hl
.rpos:
        pop af
        rla
        ret nc
        jp __zxc_neg_hl

; ---------------------------------------------------------------------
; __zxc_neg_hl: HL = -HL.
;@ __zxc_neg_hl(HL=a:i16) -> HL=r:i16
;@   clobbers AF
;@   cost 34
; ---------------------------------------------------------------------
__zxc_neg_hl:
        xor a
        sub l
        ld l,a
        sbc a,a
        sub h
        ld h,a
        ret

; ---------------------------------------------------------------------
; __zxc_udiv32: __zxc_l = __zxc_l / __zxc_r, __zxc_r = __zxc_l % __zxc_r
; (unsigned).
;@ __zxc_udiv32()
;@   clobbers AF BC DE HL
;@   cost ~9000
;@   requires operands in __zxc_l and __zxc_r
; ---------------------------------------------------------------------
__zxc_udiv32:
        push ix
        ld ix,__zxc_r
        ld hl,0
        ld d,h
        ld e,l                  ; DEHL = remainder
        ld b,32
.loop:
        push hl
        ld hl,__zxc_l           ; dividend <<= 1, top bit to carry
        sla (hl)
        inc hl
        rl (hl)
        inc hl
        rl (hl)
        inc hl
        rl (hl)
        pop hl
        adc hl,hl
        rl e
        rl d                    ; remainder = 2 * remainder + bit
        jr c,.sub               ; 33 bits: certainly >= divisor
        ld a,l
        sub (ix+0)
        ld a,h
        sbc a,(ix+1)
        ld a,e
        sbc a,(ix+2)
        ld a,d
        sbc a,(ix+3)
        jr c,.next
.sub:
        ld a,l
        sub (ix+0)
        ld l,a
        ld a,h
        sbc a,(ix+1)
        ld h,a
        ld a,e
        sbc a,(ix+2)
        ld e,a
        ld a,d
        sbc a,(ix+3)
        ld d,a
        ld a,(__zxc_l)
        or 1
        ld (__zxc_l),a
.next:
        djnz .loop
        ld (__zxc_r),hl
        ld (__zxc_r+2),de
        pop ix
        ret

; ---------------------------------------------------------------------
; __zxc_sdiv32: signed __zxc_udiv32 (truncating; the remainder has the
; dividend's sign).
;@ __zxc_sdiv32()
;@   clobbers AF BC DE HL
;@   cost ~9500
;@   requires operands in __zxc_l and __zxc_r
; ---------------------------------------------------------------------
__zxc_sdiv32:
        ld a,(__zxc_l+3)
        ld c,a                  ; bit 7: remainder sign
        ld hl,__zxc_r+3
        xor (hl)
        ld b,a                  ; bit 7: quotient sign
        push bc
        bit 7,c
        ld hl,__zxc_l
        call nz,__zxc_neg32
        ld a,(__zxc_r+3)
        rla
        ld hl,__zxc_r
        call c,__zxc_neg32
        call __zxc_udiv32
        pop bc
        bit 7,b
        ld hl,__zxc_l
        call nz,__zxc_neg32
        bit 7,c
        ld hl,__zxc_r
        call nz,__zxc_neg32
        ret

; ---------------------------------------------------------------------
; __zxc_neg32: negate the 32-bit number at HL.
;@ __zxc_neg32(HL=p:ptr)
;@   clobbers AF HL
;@   cost 90
; ---------------------------------------------------------------------
__zxc_neg32:
        xor a
        sub (hl)
        ld (hl),a
        inc hl
        ld a,0
        sbc a,(hl)
        ld (hl),a
        inc hl
        ld a,0
        sbc a,(hl)
        ld (hl),a
        inc hl
        ld a,0
        sbc a,(hl)
        ld (hl),a
        ret
