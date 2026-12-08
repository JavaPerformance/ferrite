; zxc runtime: Float errors of the own Float routines (kit profile,
; replaces `ferr`).

; ---------------------------------------------------------------------
; __zxc_ferror: a Float error (L = the ROM's report byte: 5 overflow,
; 9 invalid argument): __zxc_report with code 16 + L.
;@ __zxc_ferror(L=code:u8)
;@   noreturn
; ---------------------------------------------------------------------
__zxc_ferror:
        ld a,l
        add a,16
        jp __zxc_report
