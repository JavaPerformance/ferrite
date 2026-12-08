; zxc runtime: start-up and exit (rom and bare profiles).
;
; __zxc_start is the program's entry when main is compiled code. It keeps
; what Sinclair BASIC needs to continue after RANDOMIZE USR (IY, HL', the
; stack), zeroes the zero-initialised data (__zxc_bss..__zxc_bss_end, laid
; out by the compiler after the loaded bytes), calls main and returns
; main's result in BC (USR's value). __zxc_exit does the same from
; anywhere (C's exit()).

; ---------------------------------------------------------------------
; __zxc_start: program entry. Returns to BASIC with BC = main's result.
;@ __zxc_start() -> BC=status:u16
;@   clobbers all
; ---------------------------------------------------------------------
__zxc_start:
        exx
        push hl                 ; HL' for BASIC
        exx
        push iy
        ld (__zxc_sp),sp
        ld hl,__zxc_bss
        ld bc,__zxc_bss_end-__zxc_bss
        ld a,b
        or c
        jr z,.nobss
        ld (hl),0
        dec bc
        ld a,b
        or c
        jr z,.nobss
        ld d,h
        ld e,l
        inc de
        ldir
.nobss:
        call _main
        ; fall through with HL = main's result

; ---------------------------------------------------------------------
; __zxc_exit: end the program with HL = status (back to BASIC with BC =
; status in the rom profile).
;@ __zxc_exit(HL=status:u16)
;@   noreturn
; ---------------------------------------------------------------------
__zxc_exit:
        ld sp,(__zxc_sp)
        pop iy
        exx
        pop hl
        exx
        ld b,h
        ld c,l
        ret

__zxc_sp:
        dw 0

