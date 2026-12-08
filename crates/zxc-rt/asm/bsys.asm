; zxc runtime: BASIC statements and functions on the ROM (rom profile):
; BORDER, PAUSE, BEEP, INKEY, RANDOMIZE/RND, USR, STR$ of 32-bit values.

; The ROM routines used (their effects, for the contract checker).
;@ __zxc_rom_stkstore(A=e:u8, E=m1:u8, D=m2:u8, C=m3:u8, B=m4:u8)
;@   clobbers AF BC DE HL
__zxc_rom_stkstore: equ $2AB6
;@ __zxc_rom_beep()
;@   clobbers AF BC DE HL IX ALT
__zxc_rom_beep: equ $03F8
;@ __zxc_rom_beeper(DE=n:u16, HL=t:u16)
;@   clobbers AF BC DE HL IX
__zxc_rom_beeper: equ $03B5
;@ __zxc_rom_pause(BC=n:u16)
;@   clobbers AF BC
__zxc_rom_pause: equ $1F3D
;@ __zxc_rom_keyscan()
;@   clobbers AF BC DE HL
__zxc_rom_keyscan: equ $028E
;@ __zxc_rom_ktest()
;@   clobbers AF BC DE HL
__zxc_rom_ktest: equ $031E
;@ __zxc_rom_kdecode()
;@   clobbers AF BC DE HL
__zxc_rom_kdecode: equ $0333
;@ __zxc_rom_printfp()
;@   clobbers AF BC DE HL ALT
__zxc_rom_printfp: equ $2DE3

; ---------------------------------------------------------------------
; __zxc_str_fu32 / __zxc_str_fi32: STR$ of a ULong/Long. STR$ takes a
; Float in Boriel's dialect, so beyond 99999999 the result is the ROM's
; number format (8 significant digits, E notation, the ROM's rounding):
; the value goes on the calculator stack and the ROM's PRINT-FP prints
; it through a temporary channel into __zxc_fp_buf. Smaller values are
; their digits.
;@ __zxc_str_fu32(DEHL=v:u32) -> HL=r:ptr
;@   clobbers AF BC DE ALT
; ---------------------------------------------------------------------
__zxc_str_fu32:
        call __zxc_lt1e8
        jp c,__zxc_str_u32
        xor a
        jr __zxc_str_rom

;@ __zxc_str_fi32(DEHL=v:i32) -> HL=r:ptr
;@   clobbers AF BC DE ALT
__zxc_str_fi32:
        bit 7,d
        jr z,__zxc_str_fu32
        push de
        push hl
        call __zxc_neg_dehl
        call __zxc_lt1e8
        jr nc,.big
        pop hl
        pop de
        jp __zxc_str_i32
.big:   pop af                  ; drop the saved value
        pop af
        ld a,$80                ; the sign bit
        ; fall through

; DEHL: the magnitude (>= 1E+8), A: the sign bit.
__zxc_str_rom:
        ld c,a
        ld b,128+32             ; exponent of 0.1xxx * 2^32
.norm:  bit 7,d
        jr nz,.normd
        add hl,hl
        rl e
        rl d
        dec b
        jr .norm
.normd: ld a,d                  ; the top mantissa bit holds the sign
        and $7F
        or c
        ld c,h                  ; STK-STORE: A exponent, E D C B mantissa
        ld d,e
        ld e,a
        ld a,b
        ld b,l
        push ix
        call __zxc_rom_stkstore
        ld hl,($5C51)           ; CURCHL
        push hl
        ld hl,__zxc_fp_buf
        ld (__zxc_fp_p),hl
        ld hl,__zxc_fp_chan
        ld ($5C51),hl
        call __zxc_rom_printfp
        pop hl
        ld ($5C51),hl
        pop ix
        ld hl,(__zxc_fp_p)
        ld de,__zxc_fp_buf
        or a
        sbc hl,de
        ld b,h
        ld c,l
        push bc
        call __zxc_str_new
        pop bc
        ld a,h
        or l
        ret z
        push hl
        inc hl
        inc hl
        ex de,hl
        ld hl,__zxc_fp_buf
        ldir
        pop hl
        ret

; Carry set if DEHL < 100000000; keeps DEHL.
__zxc_lt1e8:
        push hl
        push de
        ld bc,$E100
        or a
        sbc hl,bc
        ex de,hl
        ld bc,$05F5
        sbc hl,bc
        pop de
        pop hl
        ret

; The channel record PRINT-FP prints through (output, input).
__zxc_fp_chan:
        dw __zxc_fp_out
        dw __zxc_fp_out
__zxc_fp_out:
        ld hl,(__zxc_fp_p)
        ld (hl),a
        inc hl
        ld (__zxc_fp_p),hl
        ret

; ---------------------------------------------------------------------
; __zxc_border: BORDER (also BORDCR, so the ROM keeps it).
;@ __zxc_border(A=c:u8)
;@   clobbers AF
; ---------------------------------------------------------------------
__zxc_border:
        and 7
        out ($FE),a
        rlca
        rlca
        rlca
        ld ($5C48),a
        ret

; ---------------------------------------------------------------------
; __zxc_pause: PAUSE n frames (0: until a key), through the ROM
; (interrupts must be on).
;@ __zxc_pause(HL=n:u16)
;@   clobbers AF BC
; ---------------------------------------------------------------------
__zxc_pause:
        ld b,h
        ld c,l
        jp __zxc_rom_pause

; ---------------------------------------------------------------------
; __zxc_beep: BEEP duration, pitch with integers (ROM BEEP).
;@ __zxc_beep(HL=d:i16, DE=p:i16)
;@   clobbers AF BC DE HL ALT
; ---------------------------------------------------------------------
__zxc_beep:
        push ix
        push de
        call .small
        pop hl
        call .small
        call __zxc_rom_beep
        pop ix
        ret
.small: ld a,h
        rla
        sbc a,a
        ld e,a
        ld d,l
        ld c,h
        ld b,0
        xor a
        jp __zxc_rom_stkstore

; ---------------------------------------------------------------------
; __zxc_beeper: a constant BEEP, its BEEPER parameters worked out by the
; compiler as the ROM's BEEP does (DE cycles less one, HL the timing).
;@ __zxc_beeper(DE=n:u16, HL=t:u16)
;@   clobbers AF BC DE HL
; ---------------------------------------------------------------------
__zxc_beeper:
        push ix
        call __zxc_rom_beeper
        pop ix
        ret

; ---------------------------------------------------------------------
; __zxc_beep_fp: BEEP with two 5-byte ROM numbers at HL (duration,
; pitch).
;@ __zxc_beep_fp(HL=p:ptr)
;@   clobbers AF BC DE HL ALT
; ---------------------------------------------------------------------
__zxc_beep_fp:
        push ix
        push hl
        call .stk
        pop hl
        ld de,5
        add hl,de
        call .stk
        call __zxc_rom_beep
        pop ix
        ret
.stk:   ld a,(hl)
        inc hl
        ld e,(hl)
        inc hl
        ld d,(hl)
        inc hl
        ld c,(hl)
        inc hl
        ld b,(hl)
        jp __zxc_rom_stkstore

; ---------------------------------------------------------------------
; __zxc_inkey: INKEY: the key pressed now as a 1-character string, or "".
;@ __zxc_inkey() -> HL=s:ptr
;@   clobbers AF BC DE
; ---------------------------------------------------------------------
__zxc_inkey:
        call __zxc_rom_keyscan
        jr nz,.none
        call __zxc_rom_ktest
        jr nc,.none
        dec d
        ld e,a
        ld c,0
        call __zxc_rom_kdecode
        jp __zxc_str_chr
.none:  ld hl,0
        ret

; ---------------------------------------------------------------------
; __zxc_randomize: RANDOMIZE n (0: from the frame counter).
;@ __zxc_randomize(HL=n:u16)
;@   clobbers AF HL
; ---------------------------------------------------------------------
__zxc_randomize:
        ld a,h
        or l
        jr nz,.set
        ld hl,($5C78)
        ld a,h
        or l
        jr nz,.set
        inc hl
.set:   ld (__zxc_rnd_seed),hl
        ret

; ---------------------------------------------------------------------
; __zxc_rnd: the next 16-bit random number (xorshift 7,9,8), a fraction
; of 65536.
;@ __zxc_rnd() -> HL=r:u16
;@   clobbers AF
; ---------------------------------------------------------------------
__zxc_rnd:
        ld hl,(__zxc_rnd_seed)
        ld a,h
        or l
        jr nz,.go
        ld hl,($5C78)
        ld a,h
        or l
        jr nz,.go
        inc hl
.go:    ld a,h
        rra
        ld a,l
        rra
        xor h
        ld h,a
        ld a,l
        rra
        ld a,h
        rra
        xor l
        ld l,a
        xor h
        ld h,a
        ld (__zxc_rnd_seed),hl
        ret

; ---------------------------------------------------------------------
; __zxc_usr: USR address: call machine code, HL = its BC.
;@ __zxc_usr(HL=a:ptr) -> HL=r:u16
;@   clobbers AF BC DE ALT
; ---------------------------------------------------------------------
__zxc_usr:
        push ix
        push iy
        call .go
        pop iy
        pop ix
        ld h,b
        ld l,c
        ret
.go:    jp (hl)
