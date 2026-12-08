; zxc runtime: <stdio.h> formatting (M6): the printf family's
; formatter, sprintf, snprintf (vsprintf and vsnprintf are the same
; routines: a va_list is the address of the variable arguments, which is
; what the compiler passes for `...`). printf and the console are in
; stdio.asm, so a program that only formats into memory does not link
; the PRINT runtime.
;
; Variable arguments (the compiler's convention): the caller stores the
; arguments after the named ones, promoted (char and short to int), one
; after the other at increasing addresses (int and pointers 2 bytes, long
; 4, little-endian), and passes their address as a hidden last argument.
;
; Conversions: %d %i %u %x %X %o %c %s %p %%; flags - 0 + space #; width
; and precision as numbers or * (an int argument; a negative width means
; -, a negative precision none); length h (int is 16 bits), hh (char),
; l (long, 32 bits), j (as l); z and t are accepted and ignored. %p is 0x
; and four hex digits; %s of NULL prints (null). Any other conversion
; character prints itself (so %% is %). No floating point (no %f %e %g),
; no %n.
;
; Not reentrant: do not format in interrupt code while the main program
; may be formatting.

; ---------------------------------------------------------------------
; __zxc_sprintf: format into memory without a limit (sprintf, vsprintf):
; HL = buffer, DE = format, BC = the arguments. Returns the characters
; written, not counting the terminating NUL.
;@ __zxc_sprintf(HL=buf:ptr, DE=fmt:ptr, BC=va:ptr) -> HL=n:i16
;@   clobbers AF BC DE
; ---------------------------------------------------------------------
__zxc_sprintf:
        ld (__zxc_pf_buf),hl
        ld hl,$FFFF
        ld (__zxc_pf_lim),hl
        jr __zxc_pf_mem

; ---------------------------------------------------------------------
; __zxc_snprintf: format into memory, at most n-1 characters and a NUL
; (none at all when n is 0): HL = buffer, DE = n, BC = format, the
; arguments' address on the stack (snprintf, vsnprintf). Returns the
; characters the whole output has, as if n were large enough.
;@ __zxc_snprintf(HL=buf:ptr, DE=n:u16, BC=fmt:ptr, stack=va:ptr) -> HL=r:i16
;@   clobbers AF BC DE
; ---------------------------------------------------------------------
__zxc_snprintf:
        ld (__zxc_pf_buf),hl
        ld (__zxc_pf_lim),de
        ld hl,2
        add hl,sp
        ld e,(hl)
        inc hl
        ld d,(hl)               ; DE = the arguments
        ld h,b
        ld l,c
        ex de,hl                ; DE = format, HL = the arguments
        ld b,h
        ld c,l
        ; fall through

; __zxc_pf_mem: format DE with the arguments at BC into the buffer, then
; the NUL (when there is room for one).
__zxc_pf_mem:
        ld hl,__zxc_pf_store
        call __zxc_pf_run
        ex de,hl                ; DE = count
        ld hl,(__zxc_pf_lim)
        ld a,h
        or l
        jr z,.done
        ld hl,(__zxc_pf_buf)
        ld (hl),0
.done:  ex de,hl
        ret

; __zxc_pf_store: put the character in E into the buffer (keeping room
; for the NUL).
__zxc_pf_store:
        ld hl,(__zxc_pf_lim)
        ld a,h
        or l
        ret z                   ; n was 0
        dec hl
        ld a,h
        or l
        ret z                   ; only the NUL fits
        ld (__zxc_pf_lim),hl
        ld hl,(__zxc_pf_buf)
        ld (hl),e
        inc hl
        ld (__zxc_pf_buf),hl
        ret

; ---------------------------------------------------------------------
; __zxc_pf_run: the formatter. HL = the output routine (character in A
; and E; may change AF BC DE HL), DE = format, BC = the arguments.
; Returns HL = the characters produced.
; ---------------------------------------------------------------------
__zxc_pf_run:
        ld (__zxc_pf_hook+1),hl
        ld h,b
        ld l,c
        ld (__zxc_pf_ap),hl
        ld hl,0
        ld (__zxc_pf_n),hl
.loop:  ld a,(de)
        or a
        jr z,.end
        inc de
        cp '%'
        jr z,.pct
        call __zxc_pf_put
        jr .loop
.end:   ld hl,(__zxc_pf_n)
        ret
        ; Flags: bit 0 '-', 1 '0', 2 '+', 3 ' ', 4 '#'; bit 5: lower case
        ; hex digits.
.pct:   xor a
        ld (__zxc_pf_flg),a
.flag:  ld a,(de)
        ld hl,.flagch
        ld bc,$0501
.f1:    cp (hl)
        jr z,.fset
        inc hl
        rlc c
        djnz .f1
        jr .width
.fset:  ld a,(__zxc_pf_flg)
        or c
        ld (__zxc_pf_flg),a
        inc de
        jr .flag
.flagch:
        db "-0+ #"
.width: call __zxc_pf_num
        bit 7,h
        jr z,.wpos
        ld a,(__zxc_pf_flg)     ; * with a negative value: '-'
        or 1
        ld (__zxc_pf_flg),a
        xor a
        sub l
        ld l,a
        sbc a,a
        sub h
        ld h,a
.wpos:  ld (__zxc_pf_wid),hl
        ld hl,$FFFF             ; no precision
        ld a,(de)
        cp '.'
        jr nz,.prec
        inc de
        call __zxc_pf_num
        bit 7,h
        jr z,.prec
        ld hl,$FFFF             ; negative: none
.prec:  ld (__zxc_pf_prec),hl
        ; Length: C = 0 (int), $FF (h), $FE (hh), 2 (l, j).
        ld c,0
.len:   ld a,(de)
        cp 'h'
        jr z,.lh
        cp 'l'
        jr z,.ll
        cp 'j'
        jr z,.ll
        cp 'z'
        jr z,.lnext
        cp 't'
        jr nz,.conv
        jr .lnext
.lh:    dec c
        jr .lnext
.ll:    ld c,2
.lnext: inc de
        jr .len
.conv:  or a
        jr z,.end               ; '%' at the end of the format
        inc de
        ld (__zxc_pf_fmt),de
        ld (__zxc_pf_cv),a
        ld b,a
        xor a
        ld (__zxc_pf_pre),a     ; no sign or 0x
        ld h,a
        ld l,a
        ld (__zxc_pf_nz),hl     ; no leading zeros
        ld a,b
        cp 'd'
        jr z,.sgn
        cp 'i'
        jr z,.sgn
        cp 'u'
        ld b,10
        jr z,.uns
        cp 'o'
        ld b,8
        jr z,.uns
        cp 'X'
        ld b,16
        jr z,.uns
        cp 'x'
        jr z,.lower
        cp 'p'
        jr z,.ptr
        cp 'c'
        jp z,.chr
        cp 's'
        jp z,.str
        call __zxc_pf_put       ; '%' and anything else: itself
        jp .next
.ptr:   ld hl,'0'+'x'*256       ; 0x and at least 4 digits
        ld (__zxc_pf_pre+1),hl
        ld a,2
        ld (__zxc_pf_pre),a
        ld hl,(__zxc_pf_prec)
        inc hl
        ld a,h
        or l
        jr nz,.p1
        ld hl,5
.p1:    dec hl
        ld (__zxc_pf_prec),hl
        ld c,0
.lower: ld a,(__zxc_pf_flg)
        or $20
        ld (__zxc_pf_flg),a
        ld b,16
.uns:   xor a
        call __zxc_pf_value
        jr .digits
.sgn:   ld a,1
        call __zxc_pf_value
        bit 7,d
        jr z,.plus
        push bc                 ; DEHL = -DEHL
        ld b,h
        ld c,l
        ld hl,0
        or a
        sbc hl,bc
        ex de,hl
        ld b,h
        ld c,l
        ld hl,0
        sbc hl,bc
        ex de,hl
        pop bc
        ld a,'-'
        jr .sign
.plus:  ld a,(__zxc_pf_flg)
        bit 2,a
        ld a,'+'
        jr nz,.sign
        ld a,(__zxc_pf_flg)
        bit 3,a
        jr z,.dec
        ld a,' '
.sign:  ld (__zxc_pf_pre+1),a
        ld a,1
        ld (__zxc_pf_pre),a
.dec:   ld b,10
        ; DEHL = the value, B = the base.
.digits:
        ld a,b
        cp 16
        jr nz,.d0
        ld a,(__zxc_pf_pre)     ; %p has its 0x already
        or a
        jr nz,.d0
        ld a,(__zxc_pf_flg)     ; '#': 0x for a value that is not 0
        bit 4,a
        jr z,.d0
        ld a,h
        or l
        or d
        or e
        jr z,.d0
        ld a,(__zxc_pf_flg)
        and $20
        add a,'X'
        ld (__zxc_pf_pre+2),a
        ld a,'0'
        ld (__zxc_pf_pre+1),a
        ld a,2
        ld (__zxc_pf_pre),a
.d0:    ld c,b
        push hl
        ld hl,__zxc_pf_dig+12
        ld (__zxc_pf_p),hl
        ld hl,(__zxc_pf_prec)   ; 0 with precision 0: no digits
        ld a,h
        or l
        pop hl
        jr nz,.d1
        ld a,h
        or l
        or d
        or e
        jr z,.d2
.d1:    call __zxc_pf_div
        add a,'0'
        cp '9'+1
        jr c,.dput
        add a,'A'-'9'-1
        ld b,a
        ld a,(__zxc_pf_flg)
        and $20
        add a,b
.dput:  push hl
        ld hl,(__zxc_pf_p)
        dec hl
        ld (hl),a
        ld (__zxc_pf_p),hl
        pop hl
        ld a,h
        or l
        or d
        or e
        jr nz,.d1
.d2:    ld de,(__zxc_pf_p)
        ld hl,__zxc_pf_dig+12
        or a
        sbc hl,de
        ld b,h
        ld c,l                  ; BC = digits
        ld hl,(__zxc_pf_prec)   ; zeros up to the precision
        ld a,h
        and l
        inc a
        jr z,.z1
        or a
        sbc hl,bc
        jr c,.z1
        ld (__zxc_pf_nz),hl
.z1:    ld a,(__zxc_pf_cv)      ; '#' octal: a leading 0
        cp 'o'
        jr nz,.z2
        ld a,(__zxc_pf_flg)
        bit 4,a
        jr z,.z2
        ld hl,(__zxc_pf_nz)
        ld a,h
        or l
        jr nz,.z2
        ld a,b
        or c
        jr z,.z3
        ld a,(de)
        cp '0'
        jr z,.z2
.z3:    inc hl
        ld (__zxc_pf_nz),hl
.z2:    ex de,hl
        jr .emit
.chr:   call __zxc_pf_arg
        ld a,l
        ld hl,__zxc_pf_dig
        ld (hl),a
        ld bc,1
        jr .text
.str:   call __zxc_pf_arg
        ld a,h
        or l
        jr nz,.s1
        ld hl,.null
.s1:    ld de,(__zxc_pf_prec)   ; the length, at most the precision
        ld bc,0
        push hl
.s2:    ld a,d
        or e
        jr z,.s3
        ld a,(hl)
        or a
        jr z,.s3
        inc hl
        inc bc
        dec de
        jr .s2
.s3:    pop hl
.text:  ld a,(__zxc_pf_flg)     ; no '0' padding for text
        and $FD
        ld (__zxc_pf_flg),a
.emit:  call __zxc_pf_emit
.next:  ld de,(__zxc_pf_fmt)
        jp .loop
.null:  db "(null)",0

; __zxc_pf_num: '*' (the next int argument) or a decimal number at DE
; (0 when there is none) in HL; DE moves past it. Changes AF BC.
__zxc_pf_num:
        ld a,(de)
        cp '*'
        jr nz,.dec
        inc de
        jr __zxc_pf_arg
.dec:   ld hl,0
.d1:    ld a,(de)
        sub '0'
        cp 10
        ret nc
        inc de
        ld b,h
        ld c,l
        add hl,hl
        add hl,hl
        add hl,bc
        add hl,hl
        ld c,a
        ld b,0
        add hl,bc
        jr .d1

; __zxc_pf_value: DEHL = the next argument by the length in C (2: long;
; $FE: char), sign-extended when A is not 0, else zero-extended.
__zxc_pf_value:
        push af
        call __zxc_pf_arg
        ld a,c
        cp 2
        jr nz,.short
        push hl
        call __zxc_pf_arg
        ex de,hl
        pop hl
        pop af
        ret
.short: inc a
        inc a
        jr nz,.word             ; not hh
        pop af
        push af
        ld h,0
        or a
        jr z,.word
        ld a,l
        rla
        sbc a,a
        ld h,a
.word:  pop af
        ld de,0
        or a
        ret z
        bit 7,h
        ret z
        dec de
        ret

; __zxc_pf_arg: HL = the next 16-bit argument. Keeps AF BC DE.
__zxc_pf_arg:
        push de
        ld hl,(__zxc_pf_ap)
        ld e,(hl)
        inc hl
        ld d,(hl)
        inc hl
        ld (__zxc_pf_ap),hl
        ex de,hl
        pop de
        ret

; __zxc_pf_div: DEHL /= C (2-16), A = the remainder. Changes B.
__zxc_pf_div:
        xor a
        ld b,32
.d1:    add hl,hl
        rl e
        rl d
        rla
        cp c
        jr c,.d2
        sub c
        inc l
.d2:    djnz .d1
        ret

; __zxc_pf_emit: put the prefix, the zeros and BC characters at HL,
; padded with spaces (or zeros: flag '0' without '-' or a precision) to
; the width; left-justified with '-'.
__zxc_pf_emit:
        push hl
        push bc
        ld hl,(__zxc_pf_nz)
        add hl,bc
        ld a,(__zxc_pf_pre)
        ld c,a
        ld b,0
        add hl,bc
        ex de,hl                ; DE = the length
        ld hl,(__zxc_pf_wid)
        or a
        sbc hl,de
        jr nc,.p1
        ld hl,0                 ; HL = padding
.p1:    ld a,(__zxc_pf_flg)
        and 3
        cp 2
        jr nz,.p2
        ld de,(__zxc_pf_prec)
        inc de
        ld a,d
        or e
        jr nz,.p2
        ld de,(__zxc_pf_nz)     ; zeros instead of spaces
        add hl,de
        ld (__zxc_pf_nz),hl
        ld hl,0
.p2:    ld a,(__zxc_pf_flg)
        rra
        jr c,.left
        ld a,' '
        call __zxc_pf_rep
.left:  push hl                 ; spaces after (left-justified)
        ld hl,__zxc_pf_pre
        ld b,(hl)
        inc b
        jr .pre2
.pre1:  inc hl
        ld a,(hl)
        call __zxc_pf_put
.pre2:  djnz .pre1
        ld hl,(__zxc_pf_nz)
        ld a,'0'
        call __zxc_pf_rep
        pop de
        pop bc
        pop hl
.b1:    ld a,b
        or c
        jr z,.b2
        ld a,(hl)
        call __zxc_pf_put
        inc hl
        dec bc
        jr .b1
.b2:    ex de,hl
        ld a,' '
        ; fall through

; __zxc_pf_rep: put A HL times; HL ends 0. Changes C.
__zxc_pf_rep:
        ld c,a
.r1:    ld a,h
        or l
        ret z
        ld a,c
        call __zxc_pf_put
        dec hl
        jr .r1

; __zxc_pf_put: count and output the character in A. Keeps all
; registers. The output routine's address is patched in by
; __zxc_pf_run (__zxc_pf_store, or the console's __zxc_pf_screen).
__zxc_pf_put:
        push af
        push bc
        push de
        push hl
        ld hl,(__zxc_pf_n)
        inc hl
        ld (__zxc_pf_n),hl
        ld e,a
__zxc_pf_hook:
        call __zxc_pf_store
        pop hl
        pop de
        pop bc
        pop af
        ret
