; zxc runtime: BASIC strings.
;
; A string is a handle: 0 for "" (no allocation), else a heap block from
; __zxc_malloc holding [length:u16][bytes] and one spare byte (a literal
; is the same layout in the program's constants, without the spare
; byte). __zxc_str_text writes a 0 into the spare byte when a String goes
; to a Kit routine's text parameter (ERGONOMICS F9), so no string
; operation pays for the terminator. The compiler frees every string a statement
; makes at its end unless a variable took it; a variable owns its block.
; Out of memory gives "" (as zxbc does without --debug-memory).

; ---------------------------------------------------------------------
; __zxc_str_new: a string of BC bytes (contents not set); HL = 0 when BC
; is 0 or the heap is full.
;@ __zxc_str_new(BC=n:u16) -> HL=s:ptr
;@   clobbers AF DE
; ---------------------------------------------------------------------
__zxc_str_new:
        ld a,b
        or c
        jr z,.empty
        push bc
        ld h,b
        ld l,c
        inc hl
        inc hl
        inc hl
        call __zxc_malloc
        pop bc
        ld a,h
        or l
        ret z
        ld (hl),c
        inc hl
        ld (hl),b
        dec hl
        ret
.empty: ld h,a
        ld l,a
        ret

; ---------------------------------------------------------------------
; __zxc_str_text: string HL as 0-terminated text (a Kit text parameter):
; the address of its characters, with a 0 written into the spare byte
; after them; "" gives a static empty text.
;@ __zxc_str_text(HL=s:ptr) -> HL=t:ptr
;@   clobbers AF BC
; ---------------------------------------------------------------------
__zxc_str_text:
        ld a,h
        or l
        jr z,.empty
        ld c,(hl)
        inc hl
        ld b,(hl)
        inc hl
        push hl
        add hl,bc
        ld (hl),0
        pop hl
        ret
.empty: ld hl,.z
        ret
.z:     db 0

; ---------------------------------------------------------------------
; __zxc_str_len: LEN.
;@ __zxc_str_len(HL=s:ptr) -> HL=n:u16
;@   clobbers AF
; ---------------------------------------------------------------------
__zxc_str_len:
        ld a,h
        or l
        ret z
        ld a,(hl)
        inc hl
        ld h,(hl)
        ld l,a
        ret

; ---------------------------------------------------------------------
; __zxc_str_dup: a copy of a string (for a variable to own).
;@ __zxc_str_dup(HL=s:ptr) -> HL=r:ptr
;@   clobbers AF BC DE
; ---------------------------------------------------------------------
__zxc_str_dup:
        ld a,h
        or l
        ret z
        ld c,(hl)
        inc hl
        ld b,(hl)
        inc hl
        push hl
        call __zxc_str_new
        pop de
        ld a,h
        or l
        ret z
        push hl
        inc hl
        inc hl
        ex de,hl
        ldir
        pop hl
        ret

; ---------------------------------------------------------------------
; __zxc_str_concat: a + b.
;@ __zxc_str_concat(HL=a:ptr, DE=b:ptr) -> HL=r:ptr
;@   clobbers AF BC DE
; ---------------------------------------------------------------------
__zxc_str_concat:
        ld (__zxc_str_a),hl
        ld (__zxc_str_b),de
        call __zxc_str_len
        ex de,hl
        call __zxc_str_len
        add hl,de
        ld b,h
        ld c,l
        call __zxc_str_new
        ld a,h
        or l
        ret z
        push hl
        inc hl
        inc hl
        ex de,hl
        ld hl,(__zxc_str_a)
        call __zxc_str_put
        ld hl,(__zxc_str_b)
        call __zxc_str_put
        pop hl
        ret

; __zxc_str_put: copy the bytes of string HL to DE (DE advances).
__zxc_str_put:
        ld a,h
        or l
        ret z
        ld c,(hl)
        inc hl
        ld b,(hl)
        inc hl
        ld a,b
        or c
        ret z
        ldir
        ret

; ---------------------------------------------------------------------
; __zxc_str_append: the string variable at HL becomes itself + b, in
; place when the heap block can grow (a$ = a$ + b$). b must not be the
; variable's own string.
;@ __zxc_str_append(HL=var:ptr, DE=b:ptr)
;@   clobbers AF BC DE HL
; ---------------------------------------------------------------------
__zxc_str_append:
        ld a,d
        or e
        ret z
        ld (__zxc_str_a),hl
        ld (__zxc_str_b),de
        ld a,(hl)
        inc hl
        ld h,(hl)
        ld l,a
        or h
        jr nz,.grow
        ex de,hl
        call __zxc_str_dup
        jr .store
.grow:  push hl
        ld e,(hl)
        inc hl
        ld d,(hl)
        ld hl,(__zxc_str_b)
        ld c,(hl)
        inc hl
        ld b,(hl)
        ex de,hl
        add hl,bc
        ld (__zxc_str_n),hl
        inc hl
        inc hl
        inc hl
        ex de,hl
        pop hl
        call __zxc_realloc
        ld a,h
        or l
        ret z
        push hl
        ld e,(hl)
        inc hl
        ld d,(hl)
        inc hl
        add hl,de
        ex de,hl
        ld hl,(__zxc_str_b)
        call __zxc_str_put
        pop hl
        ld de,(__zxc_str_n)
        ld (hl),e
        inc hl
        ld (hl),d
        dec hl
.store: ex de,hl
        ld hl,(__zxc_str_a)
        ld (hl),e
        inc hl
        ld (hl),d
        ret

; ---------------------------------------------------------------------
; __zxc_str_cmp: A = -1, 0 or 1 as a < b, a = b, a > b (byte order; a
; prefix is less).
;@ __zxc_str_cmp(HL=a:ptr, DE=b:ptr) -> A=r:i8
;@   clobbers F BC DE HL
; ---------------------------------------------------------------------
__zxc_str_cmp:
        ex de,hl
        call .hdr
        ld (__zxc_str_b),bc
        ex de,hl
        call .hdr
.loop:  ld a,b
        or c
        jr z,.aend
        push hl
        ld hl,(__zxc_str_b)
        ld a,h
        or l
        jr z,.agt
        dec hl
        ld (__zxc_str_b),hl
        pop hl
        ld a,(de)
        cp (hl)
        jr nz,.diff
        inc hl
        inc de
        dec bc
        jr .loop
.diff:  ld a,1
        ret c
        ld a,-1
        ret
.agt:   pop hl
        ld a,1
        ret
.aend:  ld hl,(__zxc_str_b)
        ld a,h
        or l
        ret z
        ld a,-1
        ret
.hdr:   ld a,h
        or l
        jr z,.zero
        ld c,(hl)
        inc hl
        ld b,(hl)
        inc hl
        ret
.zero:  ld b,a
        ld c,a
        ret

; ---------------------------------------------------------------------
; __zxc_str_slice: characters from..to (0-based, inclusive) of s; to is
; cut to the end ($FFFF: the end); from > to gives "".
;@ __zxc_str_slice(HL=s:ptr, DE=from:u16, BC=to:u16) -> HL=r:ptr
;@   clobbers AF BC DE
; ---------------------------------------------------------------------
__zxc_str_slice:
        ld a,h
        or l
        ret z
        push de
        ld e,(hl)
        inc hl
        ld d,(hl)
        inc hl
        ld (__zxc_str_a),hl
        ld a,d
        or e
        jr z,.none
        ld h,b
        ld l,c
        or a
        sbc hl,de
        jr c,.tok
        ld h,d
        ld l,e
        dec hl
        ld b,h
        ld c,l
.tok:   pop de
        ld h,b
        ld l,c
        or a
        sbc hl,de
        jr c,.empty
        inc hl
        ld b,h
        ld c,l
        ld hl,(__zxc_str_a)
        add hl,de
        push hl
        call __zxc_str_new
        pop de
        ld a,h
        or l
        ret z
        push hl
        inc hl
        inc hl
        ex de,hl
        ldir
        pop hl
        ret
.none:  pop de
.empty: ld hl,0
        ret

; ---------------------------------------------------------------------
; __zxc_str_chr: CHR of one code.
;@ __zxc_str_chr(A=c:u8) -> HL=r:ptr
;@   clobbers AF BC DE
; ---------------------------------------------------------------------
__zxc_str_chr:
        ld bc,1
        push af
        call __zxc_str_new
        pop af
        ld c,a
        ld a,h
        or l
        ret z
        inc hl
        inc hl
        ld (hl),c
        dec hl
        dec hl
        ret

; ---------------------------------------------------------------------
; __zxc_str_code: CODE (0 for "").
;@ __zxc_str_code(HL=s:ptr) -> A=c:u8
;@   clobbers F HL
; ---------------------------------------------------------------------
__zxc_str_code:
        ld a,h
        or l
        ret z
        inc hl
        inc hl
        ld a,(hl)
        ret

; ---------------------------------------------------------------------
; __zxc_str_free_n: free DE string handles stored from HL on.
;@ __zxc_str_free_n(HL=p:ptr, DE=n:u16)
;@   clobbers AF BC DE HL
; ---------------------------------------------------------------------
__zxc_str_free_n:
        ld a,d
        or e
        ret z
        push de
        ld e,(hl)
        inc hl
        ld d,(hl)
        inc hl
        push hl
        ex de,hl
        call __zxc_free
        pop hl
        pop de
        dec de
        jr __zxc_str_free_n

; ---------------------------------------------------------------------
; __zxc_str_u32 / __zxc_str_i32: STR of an integer.
;@ __zxc_str_u32(DEHL=v:u32) -> HL=r:ptr
;@   clobbers AF BC DE
; ---------------------------------------------------------------------
__zxc_str_u32:
        call __zxc_utoa
        ld c,b
        ld b,0
        push hl
        push bc
        call __zxc_str_new
        pop bc
        pop de
        ld a,h
        or l
        ret z
        push hl
        inc hl
        inc hl
        ex de,hl
        ldir
        pop hl
        ret

;@ __zxc_str_i32(DEHL=v:i32) -> HL=r:ptr
;@   clobbers AF BC DE
__zxc_str_i32:
        bit 7,d
        jr z,__zxc_str_u32
        call __zxc_neg_dehl
        call __zxc_utoa
        ld c,b
        ld b,0
        inc c
        push hl
        push bc
        call __zxc_str_new
        pop bc
        pop de
        ld a,h
        or l
        ret z
        push hl
        inc hl
        inc hl
        ld (hl),'-'
        inc hl
        dec c
        ex de,hl
        ldir
        pop hl
        ret
