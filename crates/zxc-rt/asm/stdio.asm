; zxc runtime: <stdio.h> console output (M6): printf, vprintf, puts,
; putchar, through BASIC's PRINT runtime (bprint.asm): the print
; position, the ROM font, the colour control codes. '\n' (10) is a new
; line (13); the other codes are Sinclair BASIC's (16-21 colours, 22 AT,
; 23 TAB, 6 comma). printf and puts start like a PRINT statement (the
; temporary colours are the permanent ones again); putchar continues
; what is being printed (so an AT or INK sequence may be put one
; character at a time). The formatting is stdfmt.asm's.

; ---------------------------------------------------------------------
; __zxc_printf: format to the screen (printf, vprintf): HL = format, DE
; = the arguments. Returns the characters printed.
;@ __zxc_printf(HL=fmt:ptr, DE=va:ptr) -> HL=n:i16
;@   clobbers AF BC DE
; ---------------------------------------------------------------------
__zxc_printf:
        ld b,d
        ld c,e
        ex de,hl
        call __zxc_pr_begin
        ld hl,__zxc_pf_screen
        jp __zxc_pf_run

; __zxc_pf_screen: print the character in A ('\n' is a new line, except
; as the parameter of a control code: AT 10,...).
__zxc_pf_screen:
        cp 10
        jp nz,__zxc_pr_char
        ld a,(__zxc_pr_ctl)
        or a
        ld a,10
        jp nz,__zxc_pr_char
        ld a,13
        jp __zxc_pr_char

; ---------------------------------------------------------------------
; __zxc_putchar: print a character ('\n' is a new line). Returns it (as
; an unsigned char).
;@ __zxc_putchar(HL=c:i16) -> HL=r:i16
;@   clobbers AF BC DE
; ---------------------------------------------------------------------
__zxc_putchar:
        ld h,0
        push hl
        ld a,l
        call __zxc_pf_screen
        pop hl
        ret

; ---------------------------------------------------------------------
; __zxc_puts: print a string and a new line. Returns 0.
;@ __zxc_puts(HL=s:ptr) -> HL=r:i16
;@   clobbers AF BC DE
; ---------------------------------------------------------------------
__zxc_puts:
        push hl
        call __zxc_pr_begin
        pop hl
.l:     ld a,(hl)
        or a
        jr z,.nl
        push hl
        call __zxc_pf_screen
        pop hl
        inc hl
        jr .l
.nl:    ld a,13
        call __zxc_pr_char
        ld hl,0
        ret
