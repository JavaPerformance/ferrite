; zxc runtime: conversions between integers, Fixed 16.16 and Float (the
; ROM's 5-byte numbers), with zxbc's observed rules (crates/zxc/tests/
; basic_oracle.rs): an integer becomes an exact normalised Float (never
; the small-integer form); a Float becomes floor(x) modulo 2^32, then the
; target type's low bytes; a Float becomes Fixed as floor(x * 65536)
; modulo 2^32. No ROM is needed (both float profiles use these).

; ---------------------------------------------------------------------
; __zxc_ffromi / __zxc_ffromu: *BC = the signed / unsigned 32-bit DEHL.
;@ __zxc_ffromi(DEHL=v:i32, BC=d:ptr)
;@   clobbers AF BC DE HL
; ---------------------------------------------------------------------
__zxc_ffromi:
        push bc
        ld b,128+32
        jr __zxc_ffromfix.sign
;@ __zxc_ffromu(DEHL=v:u32, BC=d:ptr)
;@   clobbers AF BC DE HL
__zxc_ffromu:
        push bc
        ld bc,(128+32)*256
        jr __zxc_ffromfix.mag
; ---------------------------------------------------------------------
; __zxc_ffromfix: *BC = the Fixed DEHL (DEHL / 65536, exact).
;@ __zxc_ffromfix(DEHL=v:i32, BC=d:ptr)
;@   clobbers AF BC DE HL
; ---------------------------------------------------------------------
__zxc_ffromfix:
        push bc
        ld b,128+16
.sign:  ld c,0
        bit 7,d
        jr z,.mag
        call __zxc_neg_dehl
        ld c,$80
        ; B = the exponent of 0.1xxx with the point above D, C = the sign,
        ; DEHL = the magnitude, (SP) = the destination.
.mag:   ld a,d
        or e
        or h
        or l
        jr z,.zero
.byte:  ld a,d
        or a
        jr nz,.bits
        ld d,e
        ld e,h
        ld h,l
        ld l,a
        ld a,b
        sub 8
        ld b,a
        jr .byte
.bits:  bit 7,d
        jr nz,.store
        add hl,hl
        rl e
        rl d
        dec b
        jr .bits
.store: res 7,d
        ld a,d
        or c
        ld d,a
        ld a,b
        ex (sp),hl              ; HL = the destination
        ld (hl),a
        inc hl
        ld (hl),d
        inc hl
        ld (hl),e
        inc hl
        pop de                  ; D = m3, E = m4
        ld (hl),d
        inc hl
        ld (hl),e
        ret
.zero:  pop hl
        ld b,5
.z:     ld (hl),a
        inc hl
        djnz .z
        ret

; ---------------------------------------------------------------------
; __zxc_ffromi16 / __zxc_ffromu16: *DE = the signed / unsigned 16-bit
; HL, the bytes __zxc_ffromi gives (a demoted BASIC FOR counter's Float).
;@ __zxc_ffromi16(HL=v:i16, DE=d:ptr)
;@   clobbers AF BC DE HL
; ---------------------------------------------------------------------
__zxc_ffromi16:
        ld c,0
        bit 7,h
        jr z,__zxc_ffromu16.go
        xor a                   ; HL = -HL (8000h: the magnitude 32768)
        sub l
        ld l,a
        sbc a,a
        sub h
        ld h,a
        ld c,$80
        jr __zxc_ffromu16.go
;@ __zxc_ffromu16(HL=v:u16, DE=d:ptr)
;@   clobbers AF BC DE HL
__zxc_ffromu16:
        ld c,0
.go:    ld b,128+16             ; C = the sign, B = the exponent
        ld a,h
        or a
        jr nz,.norm
        or l
        jr z,.zero
        ld h,l                  ; below 256: a byte at once
        ld l,0
        ld b,128+8
.norm:  bit 7,h
        jr nz,.store
.shift: add hl,hl
        dec b
        bit 7,h
        jr z,.shift
.store: ld a,h
        and $7F
        or c
        ex de,hl                ; HL = the destination, DE = the mantissa
        ld (hl),b
        inc hl
        ld (hl),a
        inc hl
        ld (hl),e
        inc hl
        xor a
        ld (hl),a
        inc hl
        ld (hl),a
        ret
.zero:  ex de,hl                ; A = 0
        ld b,5
.z:     ld (hl),a
        inc hl
        djnz .z
        ret

; ---------------------------------------------------------------------
; __zxc_ftoi: floor(*HL) modulo 2^32 (Float to any integer type: the
; caller keeps the low bytes it needs).
;@ __zxc_ftoi(HL=a:ptr) -> DEHL=v:i32
;@   clobbers AF BC
; ---------------------------------------------------------------------
__zxc_ftoi:
        ld b,0
        jr __zxc_ftofix.go
; ---------------------------------------------------------------------
; __zxc_ftofix: floor(*HL * 65536) modulo 2^32 (Float to Fixed).
;@ __zxc_ftofix(HL=a:ptr) -> DEHL=v:i32
;@   clobbers AF BC
; ---------------------------------------------------------------------
__zxc_ftofix:
        ld b,16
        ; B = how many bits of fraction to keep (0 or 16).
.go:    ld a,(hl)
        or a
        jr nz,.float
        ; The small-integer form [0, sign, lo, hi, 0].
        inc hl
        ld a,(hl)
        inc hl
        ld e,(hl)
        inc hl
        ld d,(hl)
        ex de,hl
        ld d,a
        ld e,a
        ld a,b
        or a
        ret z
        ld d,h                  ; << 16
        ld e,l
        ld hl,0
        ret
.float: add a,b                 ; the exponent, scaled by 2^B
        jr c,.huge
        ld b,a
        inc hl
        ld a,(hl)
        ld c,a                  ; C bit 7 = the sign
        or $80
        ld d,a
        inc hl
        ld e,(hl)
        inc hl
        ld a,(hl)
        inc hl
        ld l,(hl)
        ld h,a                  ; DEHL = the mantissa 0.1xxx
        ld a,c
        and $80
        ld c,a                  ; C: sign in bit 7, fraction lost in bit 0
        ld a,b
        sub 128+1
        jr c,.small             ; |x| < 1
        cp 32
        jr nc,.big              ; more than 32 integer bits
        neg
        add a,31
        ld b,a                  ; B = 32 - integer bits: shift right
.byte:  ld a,b
        cp 8
        jr c,.bits
        ld a,l
        or a
        jr z,.b0
        set 0,c
.b0:    ld l,h
        ld h,e
        ld e,d
        ld d,0
        ld a,b
        sub 8
        ld b,a
        jr .byte
.bits:  or a
        jr z,.sign
.bit:   srl d
        rr e
        rr h
        rr l
        jr nc,.nb
        set 0,c
.nb:    djnz .bit
.sign:  bit 7,c
        ret z
        bit 0,c                 ; negative: -(I + 1) when a fraction was lost
        jr z,.neg
        inc l
        jr nz,.neg
        inc h
        jr nz,.neg
        inc e
        jr nz,.neg
        inc d
.neg:   jp __zxc_neg_dehl
.big:   sub 31                  ; shift left by the integer bits - 32
        cp 32
        jr nc,.zero
        ld b,a
.lb:    add hl,hl
        rl e
        rl d
        djnz .lb
        bit 7,c
        ret z
        jp __zxc_neg_dehl
.huge:  inc hl                  ; beyond 2^127 * 2^16: no low bits
.zero:  ld hl,0
        ld d,h
        ld e,l
        ret
.small: ld hl,0
        ld d,h
        ld e,l
        bit 7,c
        ret z
        dec hl                  ; floor of a negative fraction: -1
        ld d,h
        ld e,l
        ret

; ---------------------------------------------------------------------
; __zxc_fsgn: the sign of the Float at HL: A = 0 (zero), 1 or $FF (the
; ROM's tests: zero when bytes 0-3 are, negative by bit 7 of byte 1).
;@ __zxc_fsgn(HL=a:ptr) -> A=r:i8
;@   clobbers F B HL
; ---------------------------------------------------------------------
__zxc_fsgn:
        ld a,(hl)
        inc hl
        ld b,(hl)
        or b
        inc hl
        or (hl)
        inc hl
        or (hl)
        ret z
        ld a,b
        rla
        sbc a,a
        or 1
        ret

; ---------------------------------------------------------------------
; __zxc_fabs: *HL = ABS *DE (the ROM's: the float form loses its sign
; bit, a small integer is negated when negative).
;@ __zxc_fabs(HL=d:ptr, DE=a:ptr)
;@   clobbers AF BC DE HL
; ---------------------------------------------------------------------
__zxc_fabs:
        push hl
        ex de,hl
        ld bc,5
        ldir
        pop hl
        ld a,(hl)
        inc hl
        or a
        jr z,.int
        res 7,(hl)
        ret
.int:   ld a,(hl)
        or a
        ret z
        ld (hl),0
        inc hl
        xor a
        sub (hl)
        ld (hl),a
        inc hl
        ld a,0
        sbc a,(hl)
        ld (hl),a
        inc hl
        ld (hl),0
        ret
