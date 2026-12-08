; zxc runtime: shifts by a variable count. Counts are unsigned; a count
; at least the width gives 0 (shl, lshr) or the sign (ashr).

; ---------------------------------------------------------------------
; __zxc_shl16: HL = HL << A.
;@ __zxc_shl16(HL=a:u16, A=n:u8) -> HL=r:u16
;@   clobbers AF B
;@   cost 20..300
; ---------------------------------------------------------------------
__zxc_shl16:
        cp 16
        jr nc,__zxc_zero16
        or a
        ret z
        ld b,a
.loop:
        add hl,hl
        djnz .loop
        ret

__zxc_zero16:
        ld hl,0
        ret

; ---------------------------------------------------------------------
; __zxc_lshr16: HL = HL >> A (logical).
;@ __zxc_lshr16(HL=a:u16, A=n:u8) -> HL=r:u16
;@   clobbers AF B
;@   cost 20..420
; ---------------------------------------------------------------------
__zxc_lshr16:
        cp 16
        jr nc,__zxc_zero16
        or a
        ret z
        ld b,a
.loop:
        srl h
        rr l
        djnz .loop
        ret

; ---------------------------------------------------------------------
; __zxc_ashr16: HL = HL >> A (arithmetic).
;@ __zxc_ashr16(HL=a:i16, A=n:u8) -> HL=r:i16
;@   clobbers AF B
;@   cost 20..420
; ---------------------------------------------------------------------
__zxc_ashr16:
        cp 16
        jr c,.ok
        ld a,15
.ok:
        or a
        ret z
        ld b,a
.loop:
        sra h
        rr l
        djnz .loop
        ret

; ---------------------------------------------------------------------
; __zxc_shl32: DEHL = DEHL << A.
;@ __zxc_shl32(DEHL=a:u32, A=n:u8) -> DEHL=r:u32
;@   clobbers AF B
;@   cost 20..1100
; ---------------------------------------------------------------------
__zxc_shl32:
        cp 32
        jr nc,__zxc_zero32
        or a
        ret z
        ld b,a
.loop:
        add hl,hl
        rl e
        rl d
        djnz .loop
        ret

__zxc_zero32:
        ld hl,0
        ld d,h
        ld e,l
        ret

; ---------------------------------------------------------------------
; __zxc_lshr32: DEHL = DEHL >> A (logical).
;@ __zxc_lshr32(DEHL=a:u32, A=n:u8) -> DEHL=r:u32
;@   clobbers AF B
;@   cost 20..1400
; ---------------------------------------------------------------------
__zxc_lshr32:
        cp 32
        jr nc,__zxc_zero32
        or a
        ret z
        ld b,a
.loop:
        srl d
        rr e
        rr h
        rr l
        djnz .loop
        ret

; ---------------------------------------------------------------------
; __zxc_ashr32: DEHL = DEHL >> A (arithmetic).
;@ __zxc_ashr32(DEHL=a:i32, A=n:u8) -> DEHL=r:i32
;@   clobbers AF B
;@   cost 20..1400
; ---------------------------------------------------------------------
__zxc_ashr32:
        cp 32
        jr c,.ok
        ld a,31
.ok:
        or a
        ret z
        ld b,a
.loop:
        sra d
        rr e
        rr h
        rr l
        djnz .loop
        ret
