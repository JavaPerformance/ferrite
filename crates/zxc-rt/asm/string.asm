; zxc runtime: <string.h>. These follow the default ABI (first argument
; HL, second DE, third BC, result HL) with tighter clobber lists.

; ---------------------------------------------------------------------
; __zxc_memcpy: copy BC bytes from DE to HL (regions must not overlap).
;@ __zxc_memcpy(HL=dst:ptr, DE=src:ptr, BC=n:u16) -> HL=r:ptr
;@   clobbers AF BC DE
;@   cost 21 per byte
; ---------------------------------------------------------------------
__zxc_memcpy:
        ld a,b
        or c
        ret z
        push hl
        ex de,hl
        ldir
        pop hl
        ret

; ---------------------------------------------------------------------
; __zxc_memmove: copy BC bytes from DE to HL (regions may overlap).
;@ __zxc_memmove(HL=dst:ptr, DE=src:ptr, BC=n:u16) -> HL=r:ptr
;@   clobbers AF BC DE
; ---------------------------------------------------------------------
__zxc_memmove:
        ld a,b
        or c
        ret z
        push hl
        or a
        sbc hl,de
        pop hl
        jr c,.fwd               ; dst < src: forwards is safe
        ret z
        push hl
        add hl,bc
        dec hl
        ex de,hl                ; DE = last byte of dst
        add hl,bc
        dec hl                  ; HL = last byte of src
        lddr
        pop hl
        ret
.fwd:
        push hl
        ex de,hl
        ldir
        pop hl
        ret

; ---------------------------------------------------------------------
; __zxc_memset: fill BC bytes at HL with E.
;@ __zxc_memset(HL=dst:ptr, DE=c:i16, BC=n:u16) -> HL=r:ptr
;@   clobbers AF BC DE
; ---------------------------------------------------------------------
__zxc_memset:
        ld a,b
        or c
        ret z
        push hl
        ld (hl),e
        dec bc
        ld a,b
        or c
        jr z,.done
        ld d,h
        ld e,l
        inc de
        ldir
.done:
        pop hl
        ret

; ---------------------------------------------------------------------
; __zxc_memcmp: compare BC bytes at HL and DE: HL = first difference
; (as unsigned bytes), 0 if equal.
;@ __zxc_memcmp(HL=a:ptr, DE=b:ptr, BC=n:u16) -> HL=r:i16
;@   clobbers AF BC DE
; ---------------------------------------------------------------------
__zxc_memcmp:
        ld a,b
        or c
        jr z,__zxc_cmp_equal
.loop:
        ld a,(de)
        cp (hl)
        jr nz,__zxc_cmp_diff
        inc hl
        inc de
        dec bc
        ld a,b
        or c
        jr nz,.loop
__zxc_cmp_equal:
        ld hl,0
        ret
__zxc_cmp_diff:
        ld a,(de)
        ld e,a
        ld a,(hl)
        sub e
        ld l,a
        sbc a,a
        ld h,a
        ret

; ---------------------------------------------------------------------
; __zxc_strcmp: compare the strings at HL and DE.
;@ __zxc_strcmp(HL=a:ptr, DE=b:ptr) -> HL=r:i16
;@   clobbers AF DE
; ---------------------------------------------------------------------
__zxc_strcmp:
        ld a,(de)
        cp (hl)
        jr nz,__zxc_cmp_diff
        or a
        jr z,__zxc_cmp_equal
        inc hl
        inc de
        jr __zxc_strcmp

; ---------------------------------------------------------------------
; __zxc_strlen: length of the string at HL.
;@ __zxc_strlen(HL=s:ptr) -> HL=n:u16
;@   clobbers AF BC
;@   cost 21 per char
; ---------------------------------------------------------------------
__zxc_strlen:
        xor a
        ld b,a
        ld c,a
        cpir
        ld a,c
        cpl
        ld l,a
        ld a,b
        cpl
        ld h,a
        ret

; ---------------------------------------------------------------------
; __zxc_strcpy: copy the string at DE to HL.
;@ __zxc_strcpy(HL=dst:ptr, DE=src:ptr) -> HL=r:ptr
;@   clobbers AF DE
; ---------------------------------------------------------------------
__zxc_strcpy:
        push hl
.loop:
        ld a,(de)
        ld (hl),a
        inc de
        inc hl
        or a
        jr nz,.loop
        pop hl
        ret

; ---------------------------------------------------------------------
; __zxc_strcat: append the string at DE to the one at HL.
;@ __zxc_strcat(HL=dst:ptr, DE=src:ptr) -> HL=r:ptr
;@   clobbers AF BC DE
; ---------------------------------------------------------------------
__zxc_strcat:
        push hl
        xor a
        ld b,a
        ld c,a
        cpir
        dec hl
.loop:
        ld a,(de)
        ld (hl),a
        inc de
        inc hl
        or a
        jr nz,.loop
        pop hl
        ret

; ---------------------------------------------------------------------
; __zxc_strchr: first E in the string at HL (the terminating 0 counts),
; or 0.
;@ __zxc_strchr(HL=s:ptr, DE=c:i16) -> HL=r:ptr
;@   clobbers AF
; ---------------------------------------------------------------------
__zxc_strchr:
        ld a,(hl)
        cp e
        ret z
        or a
        jr z,.none
        inc hl
        jr __zxc_strchr
.none:
        ld hl,0
        ret
