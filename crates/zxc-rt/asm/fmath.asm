; zxc runtime: Float (the ROM's 5-byte numbers) through the 48K ROM's
; calculator (DESIGN.md section 5, "Float: ROM calculator or our own").
;
; Float values live in memory; every entry takes pointers to them and the
; result goes to (HL), which may be one of the operands. The ROM needs
; IY = $5C3A and its system variables; each entry sets IY itself (the kit
; profile allocates IY) and keeps IX. The calculator's errors (6 Number
; too big, A Invalid argument) stop the program through the ROM as in
; Sinclair BASIC. The literal after RST 28 is written by the code (the
; runtime runs in RAM), so one routine serves every operation.

;@ __zxc_fr_stacknum(HL=p:ptr)
;@   clobbers AF BC DE HL
__zxc_fr_stacknum: equ $33B4
;@ __zxc_fr_stkstore(A=e:u8, E=m1:u8, D=m2:u8, C=m3:u8, B=m4:u8)
;@   clobbers AF BC DE HL
__zxc_fr_stkstore: equ $2AB6
;@ __zxc_fr_printfp()
;@   clobbers AF BC DE HL ALT
__zxc_fr_printfp: equ $2DE3

; ---------------------------------------------------------------------
; __zxc_fcalc1: *HL = op(*DE) for a one-number calculator literal C
; (SIN $1F COS $20 TAN $21 ASN $22 ACS $23 ATN $24 LN $25 EXP $26
; INT $27 SQR $28 SGN $29 ABS $2A negate $1B).
;@ __zxc_fcalc1(HL=d:ptr, DE=a:ptr, C=op:u8)
;@   clobbers AF BC DE HL ALT
; ---------------------------------------------------------------------
__zxc_fcalc1:
        ld a,c
        ld (__zxc_fcalc1.op),a
        push iy
        ld iy,$5C3A
        push hl
        ex de,hl
        call __zxc_fr_stacknum
        rst $28
.op:    db $1F
        db $38
        pop de
        call __zxc_fpop
        pop iy
        ret

; ---------------------------------------------------------------------
; __zxc_fcalc2: *HL = *DE op *BC for a two-number calculator literal A
; (subtract $03, multiply $04, division $05, to-power $06, addition $0F).
;@ __zxc_fcalc2(A=op:u8, HL=d:ptr, DE=a:ptr, BC=b:ptr)
;@   clobbers AF BC DE HL ALT
; ---------------------------------------------------------------------
__zxc_fcalc2:
        ld (__zxc_fcalc2.op),a
        push iy
        ld iy,$5C3A
        push hl
        push bc
        ex de,hl
        call __zxc_fr_stacknum
        pop hl
        call __zxc_fr_stacknum
        rst $28
.op:    db $0F
        db $38
        pop de
        call __zxc_fpop
        pop iy
        ret

; __zxc_fpop: move the number on top of the calculator stack to (DE).
__zxc_fpop:
        ld hl,($5C65)           ; STKEND
        ld bc,-5
        add hl,bc
        ld ($5C65),hl
        ld bc,5
        ldir
        ret

; ---------------------------------------------------------------------
; __zxc_fpow: *HL = *DE ^ *BC (the ROM's to-power).
;@ __zxc_fpow(HL=d:ptr, DE=a:ptr, BC=b:ptr)
;@   clobbers AF BC DE HL ALT
; ---------------------------------------------------------------------
__zxc_fpow:
        ld a,$06
        jp __zxc_fcalc2

; ---------------------------------------------------------------------
; __zxc_fval: *DE = VAL of the String HL (the ROM's VAL: any numeric
; expression; an error in it stops the program as in Sinclair BASIC).
;@ __zxc_fval(HL=s:ptr, DE=d:ptr)
;@   clobbers AF BC DE HL ALT
; ---------------------------------------------------------------------
__zxc_fval:
        push iy
        ld iy,$5C3A
        push de
        ld bc,0
        ld a,h
        or l
        jr z,.empty
        ld c,(hl)
        inc hl
        ld b,(hl)
        inc hl
.empty: ex de,hl                ; DE = the characters, BC = the length
        res 6,(iy+1)            ; a string on the calculator stack
        xor a
        call __zxc_fr_stkstore
        ; VAL tells itself from VAL$ by B: run it as the ROM's SCANNING
        ; does, the operation in B through fp-calc-2 ($3B).
        ld b,$1D
        rst $28
        db $3B
        db $38
        pop de
        call __zxc_fpop
        pop iy
        ret

; ---------------------------------------------------------------------
; __zxc_fstr: STR$ of the Float at HL: a new String in the ROM's number
; format (PRINT-FP through a channel into __zxc_fp_buf).
;@ __zxc_fstr(HL=a:ptr) -> HL=r:ptr
;@   clobbers AF BC DE ALT
; ---------------------------------------------------------------------
__zxc_fstr:
        call __zxc_ftext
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

; ---------------------------------------------------------------------
; __zxc_pr_f: PRINT the Float at HL in the ROM's number format.
;@ __zxc_pr_f(HL=a:ptr)
;@   clobbers AF BC DE HL ALT
; ---------------------------------------------------------------------
__zxc_pr_f:
        call __zxc_ftext
        ld hl,__zxc_fp_buf
.ch:    ld a,b
        or c
        ret z
        ld a,(hl)
        push hl
        push bc
        call __zxc_pr_char
        pop bc
        pop hl
        inc hl
        dec bc
        jr .ch

; __zxc_ftext: the text of the Float at HL in __zxc_fp_buf, BC = its
; length.
__zxc_ftext:
        push ix
        push iy
        ld iy,$5C3A
        call __zxc_fr_stacknum
        ld hl,($5C51)           ; CURCHL
        push hl
        ld hl,__zxc_fp_buf
        ld (__zxc_fp_p),hl
        ld hl,__zxc_fp_chan
        ld ($5C51),hl
        call __zxc_fr_printfp
        pop hl
        ld ($5C51),hl
        pop iy
        pop ix
        ld hl,(__zxc_fp_p)
        ld de,__zxc_fp_buf
        or a
        sbc hl,de
        ld b,h
        ld c,l
        ret
