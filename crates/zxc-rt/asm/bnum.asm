; zxc runtime: decimal conversion for BASIC (PRINT and STR of integers).

; ---------------------------------------------------------------------
; __zxc_div10: DEHL = DEHL / 10 (unsigned), A = the remainder.
;@ __zxc_div10(DEHL=v:u32) -> DEHL=q:u32
;@   clobbers AF B
;@   cost ~1500
; ---------------------------------------------------------------------
__zxc_div10:
        xor a
        ld b,32
.bit:   add hl,hl
        rl e
        rl d
        rla
        cp 10
        jr c,.next
        sub 10
        inc l
.next:  djnz .bit
        ret

; ---------------------------------------------------------------------
; __zxc_utoa: the decimal digits of DEHL (unsigned) in __zxc_num_buf:
; HL = the first digit, B = how many (1 to 10). Values below 65536 take
; the 16-bit path.
;@ __zxc_utoa(DEHL=v:u32) -> HL=p:ptr
;@   clobbers AF BC DE
; ---------------------------------------------------------------------
__zxc_utoa:
        ld a,d
        or e
        jr z,__zxc_utoa16
        push hl
        ld hl,__zxc_num_buf+10
        ld (__zxc_num_p),hl
        pop hl
.digit: call __zxc_div10
        add a,'0'
        push hl
        ld hl,(__zxc_num_p)
        dec hl
        ld (hl),a
        ld (__zxc_num_p),hl
        pop hl
        ld a,h
        or l
        or e
        or d
        jr nz,.digit
        ld hl,__zxc_num_buf+10
        ld de,(__zxc_num_p)
        or a
        sbc hl,de
        ld b,l
        ex de,hl
        ret

; ---------------------------------------------------------------------
; __zxc_utoa16: the decimal digits of HL (unsigned) in __zxc_num_buf,
; ending where __zxc_utoa's end: HL = the first digit, B = how many (1
; to 5). Powers of ten are subtracted (no division).
;@ __zxc_utoa16(HL=v:u16) -> HL=p:ptr
;@   clobbers AF BC DE
;@   cost ~700
; ---------------------------------------------------------------------
__zxc_utoa16:
        ld de,__zxc_num_buf+5
        ld bc,-10000
        call .dig
        ld bc,-1000
        call .dig
        ld bc,-100
        call .dig
        ld c,-10                ; B is still $FF
        call .dig
        ld a,l
        add a,'0'
        ld (de),a
        ld hl,__zxc_num_buf+5   ; leading zeros left out (not the last)
        ld b,4
.skip:  ld a,(hl)
        cp '0'
        jr nz,.done
        inc hl
        djnz .skip
.done:  inc b
        ret
; one digit: HL / -BC, HL = the remainder
.dig:   ld a,'0'-1
.sub:   inc a
        add hl,bc
        jr c,.sub
        sbc hl,bc               ; carry is clear: add the power back
        ld (de),a
        inc de
        ret

; ---------------------------------------------------------------------
; __zxc_neg_dehl: DEHL = -DEHL.
;@ __zxc_neg_dehl(DEHL=v:u32) -> DEHL=r:u32
;@   clobbers AF
; ---------------------------------------------------------------------
__zxc_neg_dehl:
        xor a
        sub l
        ld l,a
        ld a,0
        sbc a,h
        ld h,a
        ld a,0
        sbc a,e
        ld e,a
        ld a,0
        sbc a,d
        ld d,a
        ret
