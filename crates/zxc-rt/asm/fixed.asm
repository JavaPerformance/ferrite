; zxc runtime: Fixed 16.16 (a Long whose low word is the fraction):
; multiplication, division and PRINT. Addition, subtraction and
; comparisons are plain 32-bit operations in the compiled code.
;
; zxbc's observed rules (crates/zxc/tests/basic_oracle.rs): a product is
; the magnitudes' product rounded to the nearest 1/65536, then signed;
; PRINT shows the exact decimal value (sign, integer part, every digit of
; the fraction). Division is exact here (the quotient truncated towards
; zero); zxbc 1.19.0 divides through an imprecise reciprocal (65536 / 5
; gives 16384), which zxc does not copy.

; ---------------------------------------------------------------------
; __zxc_fixmul: DEHL = DEHL * (BC), Fixed.
;@ __zxc_fixmul(DEHL=a:i32, BC=b:ptr) -> DEHL=r:i32
;@   clobbers AF BC ALT
; ---------------------------------------------------------------------
__zxc_fixmul:
        call __zxc_fix_ops              ; magnitudes in __zxc_fix_a/b, sign in A
        push af
        ; The product's bits 0-47, P (__zxc_fix_p, 6 bytes), from 16 x 16
        ; partial products of the halves a = A1:A0, b = B1:B0:
        ; P = A0*B0 + (A0*B1 + A1*B0) << 16 + low(A1*B1) << 32.
        ; A partial product with a zero high half is skipped (small
        ; magnitudes: an integer part of 0).
        ld bc,(__zxc_fix_a)
        ld de,(__zxc_fix_b)
        call __zxc_umul16x32
        ld (__zxc_fix_p),hl
        ld (__zxc_fix_p+2),de
        ld hl,0
        ld (__zxc_fix_p+4),hl
        ld de,(__zxc_fix_b+2)
        ld a,d
        or e
        jr z,.nob1
        ld hl,(__zxc_fix_a+2)
        ld a,h
        or l
        jr z,.noa1
        call __zxc_mul16                ; A1 * B1
        ld (__zxc_fix_p+4),hl
.noa1:  ld bc,(__zxc_fix_a)
        ld de,(__zxc_fix_b+2)
        call __zxc_umul16x32            ; A0 * B1
        call .mid
.nob1:  ld bc,(__zxc_fix_a+2)
        ld a,b
        or c
        jr z,.noa1b0
        ld de,(__zxc_fix_b)
        call __zxc_umul16x32            ; A1 * B0
        call .mid
.noa1b0:
        ; r = (P + $8000) >> 16
        ld hl,(__zxc_fix_p)
        ld bc,$8000
        add hl,bc
        ld hl,(__zxc_fix_p+2)
        ld bc,0
        adc hl,bc
        ex de,hl
        ld hl,(__zxc_fix_p+4)
        adc hl,bc
        ex de,hl                        ; DEHL = bits 16..47
        pop af
        or a
        ret z
        jp __zxc_neg_dehl
; P[2..5] += DEHL (a middle partial product).
.mid:   ld bc,(__zxc_fix_p+2)
        add hl,bc
        ld (__zxc_fix_p+2),hl
        ld hl,(__zxc_fix_p+4)
        adc hl,de
        ld (__zxc_fix_p+4),hl
        ret

; ---------------------------------------------------------------------
; __zxc_fixdiv: DEHL = DEHL / (BC), Fixed: (|a| << 16) / |b| truncated,
; then signed; beyond the range (division by zero too) the largest
; magnitude.
;@ __zxc_fixdiv(DEHL=a:i32, BC=b:ptr) -> DEHL=r:i32
;@   clobbers AF BC ALT
; ---------------------------------------------------------------------
__zxc_fixdiv:
        call __zxc_fix_ops
        push af
        ; Dividend N = a << 16 (48 bits) in __zxc_fix_p[0..5]; remainder R
        ; in B'C'H'L'; 48 steps of restoring division, each quotient bit
        ; shifted into N's bottom.
        ld hl,(__zxc_fix_a)
        ld (__zxc_fix_p+2),hl
        ld hl,(__zxc_fix_a+2)
        ld (__zxc_fix_p+4),hl
        ld hl,0
        ld (__zxc_fix_p),hl
        ld a,48
        ld (__zxc_fix_n),a
        exx
        ld hl,0
        ld b,h
        ld c,l                          ; R = 0
        exx
.step:  ld hl,__zxc_fix_p               ; N <<= 1, its top bit into R
        sla (hl)
        ld b,5
.sh:    inc hl
        rl (hl)
        djnz .sh
        exx
        adc hl,hl
        rl c
        rl b
        push af                         ; carry: R has 33 bits
        ld de,(__zxc_fix_b)
        or a
        sbc hl,de
        push hl
        ld h,b
        ld l,c
        ld de,(__zxc_fix_b+2)
        sbc hl,de
        ex de,hl                        ; DE' = high word of R - b
        pop hl                          ; HL' = low word of R - b
        jr nc,.take
        pop af
        jr c,.take2
        ld bc,(__zxc_fix_b)             ; R < b: restore R = (R - b) + b
        add hl,bc
        ex de,hl
        ld bc,(__zxc_fix_b+2)
        adc hl,bc
        ld b,h
        ld c,l
        ex de,hl
        exx
        jr .next
.take:  pop af
.take2: ld b,d                          ; R = R - b, quotient bit 1
        ld c,e
        exx
        ld hl,__zxc_fix_p
        inc (hl)
.next:  ld hl,__zxc_fix_n
        dec (hl)
        jr nz,.step
        ld hl,(__zxc_fix_p+2)           ; the quotient's low 32 bits
        ex de,hl
        ld hl,(__zxc_fix_p)
        ld a,(__zxc_fix_p+4)
        ld b,a
        ld a,(__zxc_fix_p+5)
        or b
        jr nz,.ovf
        bit 7,d
        jr z,.ok
.ovf:   ld hl,$FFFF                     ; beyond the range: the largest
        ld de,$7FFF
.ok:    pop af
        or a
        ret z
        jp __zxc_neg_dehl

; __zxc_fix_ops: |DEHL| to __zxc_fix_a, |(BC)| to __zxc_fix_b; A = $80
; when exactly one was negative (else 0).
__zxc_fix_ops:
        push bc
        ld c,0
        bit 7,d
        jr z,.a
        call __zxc_neg_dehl
        ld c,$80
.a:     ld (__zxc_fix_a),hl
        ld (__zxc_fix_a+2),de
        pop hl
        ld e,(hl)
        inc hl
        ld d,(hl)
        inc hl
        ld a,(hl)
        inc hl
        ld h,(hl)
        ld l,a
        ex de,hl                        ; DEHL = b
        bit 7,d
        jr z,.b
        call __zxc_neg_dehl
        ld a,c
        xor $80
        ld c,a
.b:     ld (__zxc_fix_b),hl
        ld (__zxc_fix_b+2),de
        ld a,c
        ret

; ---------------------------------------------------------------------
; __zxc_pr_fix: PRINT a Fixed: [-]integer part[.every fraction digit].
;@ __zxc_pr_fix(DEHL=v:i32)
;@   clobbers AF BC DE HL
; ---------------------------------------------------------------------
__zxc_pr_fix:
        bit 7,d
        jr z,.pos
        call __zxc_neg_dehl
        push de
        push hl
        ld a,'-'
        call __zxc_pr_char
        pop hl
        pop de
.pos:   push hl                         ; the fraction
        ex de,hl
        call __zxc_pr_u16
        pop hl
        ld a,h
        or l
        ret z
        push hl
        ld a,'.'
        call __zxc_pr_char
        pop hl
.dig:   ; HL = HL * 10, the digit = what overflows
        ld b,h
        ld c,l
        xor a
        add hl,hl
        rla
        add hl,hl
        rla
        add hl,bc
        adc a,0
        add hl,hl
        rla
        add a,'0'
        push hl
        call __zxc_pr_char
        pop hl
        ld a,h
        or l
        jr nz,.dig
        ret
