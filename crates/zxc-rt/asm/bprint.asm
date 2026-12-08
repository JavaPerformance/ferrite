; zxc runtime: BASIC PRINT, CLS and the colour statements (rom profile:
; the ROM font through CHARS, UDGs through UDG, the colour system
; variables ATTR_P/MASK_P/ATTR_T/MASK_T/P_FLAG).
;
; The print position starts at the top left (row 0, column 0). A
; character in column 31 moves it to the next line at once (so 32
; characters and a newline leave an empty line); below the bottom row the
; screen scrolls only when something more is printed (or another
; newline). Control codes as in
; Sinclair BASIC: 6 comma (spaces to column 16 or 32), 13 newline,
; 16-21 INK PAPER FLASH BRIGHT INVERSE OVER (one parameter; INK/PAPER 8
; and FLASH/BRIGHT 8 keep what is on the screen), 22 AT row,col, 23 TAB
; col (spaces to that column; two parameters, the second ignored).
; AT outside rows 0-23 or columns 0-32 is ignored; column 32 is the
; start of the next row. __zxc_pr_nl tells how the position came to
; column 0: 0 placed there (AT, CLS, the start), else by a newline or a
; line filled up (pos() is then 32, csrlin() the line before, as zxbc's).

ATTR_P  equ $5C8D
ATTR_T  equ $5C8F
MASK_T  equ $5C90
P_FLAG  equ $5C91

; ---------------------------------------------------------------------
; __zxc_pr_begin: start a PRINT: the temporary colours are the permanent
; ones.
;@ __zxc_pr_begin()
;@   clobbers AF HL
; ---------------------------------------------------------------------
__zxc_pr_begin:
        ld hl,(ATTR_P)
        ld (ATTR_T),hl
        ld a,(P_FLAG)
        and $AA
        ld l,a
        rrca
        or l
        ld (P_FLAG),a
        IFDEF __ZXC_STYLE
        ld a,(__zxc_pr_sty)     ; BOLD/ITALIC: the permanent ones
        and $30
        ld l,a
        rrca
        rrca
        rrca
        rrca
        or l
        ld (__zxc_pr_sty),a
        ENDIF
        xor a
        ld (__zxc_pr_ctl),a
        ret

; ---------------------------------------------------------------------
; __zxc_pr_perm: INK/PAPER/... as a statement: A = the control code
; (16-21), E = the value; sets the permanent colours.
;@ __zxc_pr_perm(A=code:u8, E=v:u8)
;@   clobbers AF BC DE HL
; ---------------------------------------------------------------------
__zxc_pr_perm:
        push af
        push de
        call __zxc_pr_begin
        pop de
        pop af
        call __zxc_pr_attr
        ld hl,(ATTR_T)
        ld (ATTR_P),hl
        ld a,(P_FLAG)
        and $55
        ld l,a
        rlca
        or l
        ld (P_FLAG),a
        ret

; ---------------------------------------------------------------------
; __zxc_pr_str: print a string (handle).
;@ __zxc_pr_str(HL=s:ptr)
;@   clobbers AF BC DE HL
; ---------------------------------------------------------------------
__zxc_pr_str:
        ld a,h
        or l
        ret z
        ld c,(hl)
        inc hl
        ld b,(hl)
        inc hl
.next:  ld a,b
        or c
        ret z
        ld a,(hl)
        inc hl
        push hl
        push bc
        cp 32
        jr c,.char              ; a control code
        ld e,a
        ld a,(__zxc_pr_ctl)
        or a
        ld a,e
        jr nz,.char             ; a control code's parameter
        call __zxc_pr_put
        jr .done
.char:  call __zxc_pr_char
.done:  pop bc
        pop hl
        dec bc
        jr .next

; ---------------------------------------------------------------------
; __zxc_pr_u16 / i16 / u32 / i32: print an integer in decimal.
;@ __zxc_pr_u16(HL=v:u16)
;@   clobbers AF BC DE HL
; ---------------------------------------------------------------------
__zxc_pr_u16:
        call __zxc_utoa16
        jr __zxc_pr_digits

;@ __zxc_pr_i16(HL=v:i16)
;@   clobbers AF BC DE HL
__zxc_pr_i16:
        bit 7,h
        jr z,__zxc_pr_u16
        xor a
        sub l
        ld l,a
        sbc a,a
        sub h
        ld h,a
        push hl
        ld a,'-'
        call __zxc_pr_char
        pop hl
        jr __zxc_pr_u16

;@ __zxc_pr_i32(DEHL=v:i32)
;@   clobbers AF BC DE HL
__zxc_pr_i32:
        bit 7,d
        jr z,__zxc_pr_u32
        call __zxc_neg_dehl
        push de
        push hl
        ld a,'-'
        call __zxc_pr_char
        pop hl
        pop de
        ; fall through

;@ __zxc_pr_u32(DEHL=v:u32)
;@   clobbers AF BC DE HL
__zxc_pr_u32:
        call __zxc_utoa
        ; fall through

; __zxc_pr_digits: print the B digits at HL (straight to pr_put unless
; a control code waits for its parameter).
__zxc_pr_digits:
        ld a,(__zxc_pr_ctl)
        or a
        jr nz,.slow
.fast:  ld a,(hl)
        inc hl
        push hl
        push bc
        call __zxc_pr_put
        pop bc
        pop hl
        djnz .fast
        ret
.slow:  ld a,(hl)
        inc hl
        push hl
        push bc
        call __zxc_pr_char
        pop bc
        pop hl
        djnz .slow
        ret

; ---------------------------------------------------------------------
; __zxc_pr_char: print a character or control code.
;@ __zxc_pr_char(A=c:u8)
;@   clobbers AF BC DE HL
; ---------------------------------------------------------------------
__zxc_pr_char:
        ld e,a
        ld a,(__zxc_pr_ctl)
        or a
        jr nz,.param
        ld a,e
        cp 32
        jp nc,__zxc_pr_put      ; (jp: 10 T, jr taken 12)
.control:
        cp 13
        jp z,__zxc_pr_newline
        cp 6
        jr z,.comma
        cp 16
        ret c
        cp 24
        ret nc
        ld (__zxc_pr_ctl),a
        ret
.comma: ld a,(__zxc_pr_col)       ; spaces to column 16 or 32
        ld b,a
        ld a,16
        sub b
        jr z,.c32
        jp nc,__zxc_pr_spaces
.c32:   add a,16
        jp __zxc_pr_spaces
.param: cp 22
        jr z,.at1
        cp 23
        jr z,.tab1
        cp 22+$80
        jr z,.at2
        cp 23+$80
        jr z,.tab2
        ld d,a
        xor a
        ld (__zxc_pr_ctl),a
        ld a,d
        jp __zxc_pr_attr
.at1:
.tab1:  or $80
        ld (__zxc_pr_ctl),a
        ld a,e
        ld (__zxc_pr_arg),a
        ret
.at2:   xor a                     ; rows 0-23, columns 0-32 (32: the
        ld (__zxc_pr_ctl),a       ; next row); anything else is ignored
        ld a,(__zxc_pr_arg)
        cp 24
        ret nc
        ld d,a
        ld a,e
        cp 33
        ret nc
        cp 32
        jr c,.colok
        ld (__zxc_pr_nl),a      ; column 32: the end of the row (pos.bas)
        inc d
        xor a
        ld (__zxc_pr_col),a
        ld a,d
        ld (__zxc_pr_row),a
        ret
.colok: ld (__zxc_pr_col),a
        ld a,d
        ld (__zxc_pr_row),a
        xor a                   ; placed by AT (pos.bas)
        ld (__zxc_pr_nl),a
        ret
.tab2:  xor a                     ; spaces to the column (mod 32)
        ld (__zxc_pr_ctl),a
        ld a,(__zxc_pr_col)
        ld b,a
        ld a,(__zxc_pr_arg)
        sub b
        and 31
        ret z
        ; fall through

; __zxc_pr_spaces: print A spaces (1-32).
__zxc_pr_spaces:
        ld b,a
.sp:    push bc
        ld a,' '
        call __zxc_pr_put
        pop bc
        djnz .sp
        ret

; __zxc_pr_put: print character A (32-255) and move on. Characters
; below 128 without INVERSE, OVER, BOLD or ITALIC are drawn here (eight rows written,
; the attribute once); the others by __zxc_pr_glyph.
__zxc_pr_put:
        ld e,a
        ld a,(__zxc_pr_row)
        cp 24
        jr c,.inside
        call __zxc_pr_wrap
        ld a,23
.inside:
        ld c,a                  ; C = the row
        ld a,e
        cp 128
        jr nc,.slow
        ld a,(P_FLAG)
        and 5
        jr nz,.slow
        IFDEF __ZXC_STYLE
        ld a,(__zxc_pr_sty)     ; BOLD/ITALIC: by __zxc_pr_glyph
        and 3
        jr nz,.slow
        ENDIF
        ld l,e
        ld h,0
        add hl,hl
        add hl,hl
        add hl,hl
        ld de,($5C36)           ; CHARS
        add hl,de
        ex de,hl                ; DE = the glyph
        ld a,c
        and $18
        or $40
        ld h,a
        ld a,c
        rrca
        rrca
        rrca
        and $E0
        ld l,a
        ld a,(__zxc_pr_col)
        or l
        ld l,a                  ; HL = the cell's top pixel row
        ld a,(de)
        ld (hl),a
        inc de
        inc h
        ld a,(de)
        ld (hl),a
        inc de
        inc h
        ld a,(de)
        ld (hl),a
        inc de
        inc h
        ld a,(de)
        ld (hl),a
        inc de
        inc h
        ld a,(de)
        ld (hl),a
        inc de
        inc h
        ld a,(de)
        ld (hl),a
        inc de
        inc h
        ld a,(de)
        ld (hl),a
        inc de
        inc h
        ld a,(de)
        ld (hl),a
        ld a,h                  ; the attribute: $58 + row / 8, same L
        rrca
        rrca
        rrca
        and 3
        or $58
        ld h,a
        ld a,(MASK_T)
        or a
        jr nz,.mask
        ld a,(ATTR_T)
        ld (hl),a
.next:  ld hl,__zxc_pr_col
        inc (hl)
        ld a,(hl)
        cp 32
        ret c
        ld (hl),0               ; past the last column: the next line
        ld hl,__zxc_pr_row
        inc (hl)
        ld (__zxc_pr_nl),a      ; (A = 32: by a full line)
        ret
.mask:  ld c,a                  ; (screen AND MASK_T) OR (ATTR_T AND NOT MASK_T)
        and (hl)
        ld b,a
        ld a,c
        cpl
        ld c,a
        ld a,(ATTR_T)
        and c
        or b
        ld (hl),a
        jr .next
.slow:  ld a,e
        call __zxc_pr_glyph
        jr .next

; __zxc_pr_newline: to the start of the next line (scrolling first if
; the previous newline left the position below the screen).
__zxc_pr_newline:
        ld a,(__zxc_pr_row)
        cp 24
        jr c,.down
        call __zxc_scroll
        ld a,23
.down:  inc a
        ld (__zxc_pr_row),a
        ld (__zxc_pr_nl),a      ; (A = the row, 1-24: by a newline)
        xor a
        ld (__zxc_pr_col),a
        ret

; __zxc_pr_wrap: before a character: below the screen, scroll.
__zxc_pr_wrap:
        ld a,(__zxc_pr_row)
        cp 24
        ret c
        push de
        call __zxc_scroll
        pop de
        ld a,23
        ld (__zxc_pr_row),a
        ret

; __zxc_pr_attr: a colour code A (16-21) with value E, on the temporary
; colours.
__zxc_pr_attr:
        cp 20
        jr nc,.flags
        sub 16
        ld hl,.table
        add a,a
        add a,a
        ld c,a
        ld b,0
        add hl,bc
        ld b,(hl)               ; the field's bits
        inc hl
        ld c,(hl)               ; shift of the value
        ld a,e
        cp 8
        jr z,.keep
        and 7
        inc c
.shift: dec c
        jr z,.set
        add a,a
        jr .shift
.set:   ld e,a                  ; the value in place
        ld a,(MASK_T)
        ld c,b
        ld d,a
        ld a,b
        cpl
        and d
        ld (MASK_T),a           ; mask bits clear
        ld a,(ATTR_T)
        ld d,a
        ld a,b
        cpl
        and d
        ld d,a
        ld a,e
        and b
        or d
        ld (ATTR_T),a
        ret
.keep:  ld a,(MASK_T)
        or b
        ld (MASK_T),a
        ret
.flags: ; 20 INVERSE (P_FLAG bit 2), 21 OVER (bit 0)
        ld b,4
        cp 20
        jr z,.fl
        ld b,1
.fl:    ld a,(P_FLAG)
        ld c,a
        ld a,b
        cpl
        and c
        ld c,a
        ld a,e
        or a
        ld a,c
        jr z,.flset
        or b
.flset: ld (P_FLAG),a
        ret
.table: db $07,0,0,0            ; INK: bits 0-2
        db $38,3,0,0            ; PAPER: bits 3-5
        db $80,7,0,0            ; FLASH: bit 7
        db $40,6,0,0            ; BRIGHT: bit 6

; __zxc_pr_glyph: draw character A (32-255) at the print position.
__zxc_pr_glyph:
        cp 128
        jr nc,.high
        ld l,a
        ld h,0
        add hl,hl
        add hl,hl
        add hl,hl
        ld bc,($5C36)           ; CHARS
        add hl,bc
        jr .draw
.high:  cp 144
        jr nc,.udg
        ld c,a
        ld hl,__zxc_pr_gfx
        call .quad
        ld a,c
        rrca
        rrca
        call .quad
        ld hl,__zxc_pr_gfx
        jr .draw
.udg:   cp 165
        jr c,.isudg
        ld a,'?'
        jr __zxc_pr_glyph
.isudg: sub 144
        ld l,a
        ld h,0
        add hl,hl
        add hl,hl
        add hl,hl
        ld bc,($5C7B)           ; UDG
        add hl,bc
.draw:  push hl
        ld a,(__zxc_pr_row)
        call __zxc_pr_rowaddr
        ld a,(__zxc_pr_col)
        or l
        ld e,a
        ld d,h
        pop hl
        ld a,(P_FLAG)
        ld c,a
        ld b,8
.line:  ld a,(hl)
        IFDEF __ZXC_STYLE
        call __zxc_pr_sglyph
        ENDIF
        bit 2,c
        jr z,.noinv
        cpl
.noinv: bit 0,c
        jr z,.store
        ex de,hl
        xor (hl)
        ex de,hl
.store: ld (de),a
        inc hl
        inc d
        djnz .line
        ; the attribute: (screen AND MASK_T) OR (ATTR_T AND NOT MASK_T)
        ld a,(__zxc_pr_row)
        ld l,a
        ld h,0
        add hl,hl
        add hl,hl
        add hl,hl
        add hl,hl
        add hl,hl
        ld a,(__zxc_pr_col)
        or l
        ld l,a
        ld de,$5800
        add hl,de
        ld a,(MASK_T)
        ld c,a
        and (hl)
        ld b,a
        ld a,c
        cpl
        ld c,a
        ld a,(ATTR_T)
        and c
        or b
        ld (hl),a
        ret
; four lines of a block graphic from bits 1 (left) and 0 (right) of A
.quad:  ld b,a
        xor a
        bit 1,b
        jr z,.q1
        or $F0
.q1:    bit 0,b
        jr z,.q2
        or $0F
.q2:    ld (hl),a
        inc hl
        ld (hl),a
        inc hl
        ld (hl),a
        inc hl
        ld (hl),a
        inc hl
        ret

; __zxc_pr_rowaddr: HL = the screen address of character row A.
__zxc_pr_rowaddr:
        ld l,a
        and $18
        or $40
        ld h,a
        ld a,l
        and 7
        rrca
        rrca
        rrca
        ld l,a
        ret

; ---------------------------------------------------------------------
; __zxc_scroll: the whole screen up one character row; the bottom row
; cleared with the permanent colours.
;@ __zxc_scroll()
;@   clobbers AF BC DE HL
; ---------------------------------------------------------------------
__zxc_scroll:
        xor a
.row:   push af
        call __zxc_pr_rowaddr
        ex de,hl
        pop af
        push af
        inc a
        call __zxc_pr_rowaddr
        ld b,8
.line:  push bc
        push hl
        push de
        ld bc,32
        ldir
        pop de
        pop hl
        pop bc
        inc h
        inc d
        djnz .line
        pop af
        inc a
        cp 23
        jr c,.row
        ld a,23
        call __zxc_pr_rowaddr
        ld b,8
.clear: push bc
        push hl
        ld d,h
        ld e,l
        inc de
        ld (hl),0
        ld bc,31
        ldir
        pop hl
        pop bc
        inc h
        djnz .clear
        ld hl,$5820
        ld de,$5800
        ld bc,736
        ldir
        ld a,(ATTR_P)
        ld hl,$5AE0
        ld de,$5AE1
        ld (hl),a
        ld bc,31
        ldir
        ret

; ---------------------------------------------------------------------
; __zxc_cls: CLS: clear the screen with the permanent colours; the
; print position goes to the top left.
;@ __zxc_cls()
;@   clobbers AF BC DE HL
; ---------------------------------------------------------------------
__zxc_cls:
        ld hl,$4000
        ld de,$4001
        ld bc,6143
        ld (hl),0
        ldir
        ld a,(ATTR_P)
        inc hl
        inc de
        ld (hl),a
        ld bc,767
        ldir
        xor a
        ld (__zxc_pr_row),a
        ld (__zxc_pr_col),a
        ld (__zxc_pr_nl),a
        ret
