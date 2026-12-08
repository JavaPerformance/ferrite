; zxc runtime: start-up and exit for the kit profile (kit = true).
;
; The Kit owns the machine: no return to BASIC. __zxc_start runs with
; interrupts off on the Kit's stack (STACK_TOP), zeroes the zero-
; initialised data, calls main (which calls kit_init first) and stops if
; main returns. __zxc_exit (C's exit()) stops the same way: interrupts
; off, the CPU looping at __zxc_exit.stop.

; ---------------------------------------------------------------------
; __zxc_start: program entry (kit profile).
;@ __zxc_start()
;@   noreturn
; ---------------------------------------------------------------------
__zxc_start:
        di
        ld sp,STACK_TOP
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
        ; fall through: main returned

; ---------------------------------------------------------------------
; __zxc_exit: stop the program (kit profile: interrupts off, loop).
;@ __zxc_exit(HL=status:u16)
;@   noreturn
; ---------------------------------------------------------------------
__zxc_exit:
        di
.stop:  jr .stop

