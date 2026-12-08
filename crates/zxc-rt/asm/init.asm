; zxc runtime: initialisation when main is hand-written assembler.
;
; A project whose main is asm can compile C files as libraries; the asm
; calls __zxc_init once, before any compiled function, to zero the
; compiled code's zero-initialised data (globals without initialisers,
; the static frames). Programs with a compiled main get this from
; __zxc_start instead.

; ---------------------------------------------------------------------
;@ __zxc_init()
;@   clobbers AF BC DE HL
; ---------------------------------------------------------------------
__zxc_init:
        ld hl,__zxc_bss
        ld bc,__zxc_bss_end-__zxc_bss
        ld a,b
        or c
        ret z
        ld (hl),0
        dec bc
        ld a,b
        or c
        ret z
        ld d,h
        ld e,l
        inc de
        ldir
        ret
