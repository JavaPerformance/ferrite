; zxc runtime: Float errors of the own Float routines (rom profile).

; ---------------------------------------------------------------------
; __zxc_ferror: stop with the ROM's report L (the byte after RST 8: 5 =
; "6 Number too big", 9 = "A Invalid argument"), as the ROM's calculator
; does: back to BASIC with the report.
;@ __zxc_ferror(L=code:u8)
;@   noreturn
; ---------------------------------------------------------------------
__zxc_ferror:
        ld iy,$5C3A
        jp __zxc_rom_error3
;@ __zxc_rom_error3(L=code:u8)
;@   noreturn
__zxc_rom_error3: equ $0055
