; zxc runtime: the ZX Printer through the ROM (the rom profile): LPRINT
; prints to stream 3 with RST $10, LLIST lists the BASIC program with the
; ROM's LIST-ALL, COPY is the ROM's COPY ($0EAC).

; The ROM routines used (their effects, for the contract checker).
;@ __zxc_rom_chanopen(A=stream:u8)
;@   clobbers AF BC DE HL
__zxc_rom_chanopen: equ $1601
;@ __zxc_rom_printa(A=c:u8)
;@   clobbers AF BC DE HL ALT
__zxc_rom_printa: equ $0010
;@ __zxc_rom_lineaddr(HL=line:u16) -> HL=addr:ptr, DE=prev:ptr
;@   clobbers AF BC DE HL
__zxc_rom_lineaddr: equ $196E
;@ __zxc_rom_listall(HL=addr:ptr, E=mode:u8)
;@   clobbers AF BC DE HL ALT
__zxc_rom_listall: equ $1833
;@ __zxc_rom_copy()
;@   clobbers AF BC DE HL ALT
__zxc_rom_copy: equ $0EAC

; ---------------------------------------------------------------------
; __zxc_lp_begin: LPRINT's channel, the printer (stream 3).
;@ __zxc_lp_begin()
;@   clobbers AF BC DE HL
; ---------------------------------------------------------------------
__zxc_lp_begin:
        ld a,3
        jp __zxc_rom_chanopen   ; CHAN-OPEN

; ---------------------------------------------------------------------
; __zxc_lp_char: a character or control code to the printer.
;@ __zxc_lp_char(A=c:u8)
;@   clobbers AF BC DE HL ALT
; ---------------------------------------------------------------------
__zxc_lp_char:
        rst __zxc_rom_printa
        ret

; ---------------------------------------------------------------------
; __zxc_lp_str: a BASIC string to the printer.
;@ __zxc_lp_str(HL=s:ptr)
;@   clobbers AF BC DE HL ALT
; ---------------------------------------------------------------------
__zxc_lp_str:
        ld a,h
        or l
        ret z
        ld c,(hl)
        inc hl
        ld b,(hl)
        inc hl
.loop:  ld a,b
        or c
        ret z
        ld a,(hl)
        push hl
        push bc
        rst __zxc_rom_printa
        pop bc
        pop hl
        inc hl
        dec bc
        jr .loop

; ---------------------------------------------------------------------
; __zxc_lp_end: the end of an LPRINT (FLAGS back to the screen's).
;@ __zxc_lp_end()
;@   clobbers AF
; ---------------------------------------------------------------------
__zxc_lp_end:
        res 1,(iy+1)
        ret

; ---------------------------------------------------------------------
; __zxc_lp_llist: LLIST, the BASIC program (the loader) to the printer.
;@ __zxc_lp_llist()
;@   clobbers AF BC DE HL ALT
;@   stack 40
; ---------------------------------------------------------------------
__zxc_lp_llist:
        ld (iy+2),0             ; TV_FLAG
        ld a,3
        call __zxc_rom_chanopen ; CHAN-OPEN: the printer
        ld hl,0
        ld ($5C49),hl           ; E_PPC: from line 0, as LLIST does
        call __zxc_rom_lineaddr ; LINE-ADDR: the first line
        ld e,1
        call __zxc_rom_listall  ; LIST-ALL: OUT-LINE returns here at the end
        res 1,(iy+1)
        ret

; ---------------------------------------------------------------------
; __zxc_lp_copy: COPY, the screen's top 22 lines to the printer.
;@ __zxc_lp_copy()
;@   clobbers AF BC DE HL ALT
;@   stack 20
; ---------------------------------------------------------------------
__zxc_lp_copy:
        jp __zxc_rom_copy
