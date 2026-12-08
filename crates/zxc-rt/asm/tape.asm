; zxc runtime: LOAD, SAVE and VERIFY of CODE (and SCREEN$, which is CODE
; 16384,6912) through the ROM's own tape code (the rom profile): SA-ALL
; at $075A does what the BASIC statements do, "Start tape, then press any
; key." and the header before the data on SAVE, "Bytes: name" and report
; R on a bad load or a block longer than asked for on LOAD and VERIFY.

T_ADDR  equ $5C74

; The ROM routine used (its effects, for the contract checker): SA-ALL
; takes the header (17 bytes, at IX) and the start of the data (HL);
; T_ADDR says SAVE, LOAD or VERIFY. It prints and waits for a key on
; SAVE, runs the tape's edge loops with the alternate AF, and ends in
; report R (RST 8, no return) on a bad block.
;@ __zxc_rom_saall(HL=start:u16, IX=hdr:ptr)
;@   clobbers AF BC DE HL IX ALT
__zxc_rom_saall: equ $075A
; ERROR-1 (RST 8 with the report code after it): BASIC's error report,
; no return.
;@ __zxc_rom_error()
;@   noreturn
__zxc_rom_error: equ $0008

; ---------------------------------------------------------------------
; __zxc_tape: A = 0 SAVE, 1 LOAD, 2 VERIFY (T_ADDR's values); HL = the
; name (a BASIC string; "" on LOAD/VERIFY: the first CODE block), DE =
; the start (0 on LOAD/VERIFY: the header's), BC = the length (0 on
; LOAD/VERIFY: the header's). Names longer than 10 are cut at 10, as
; the ROM does; SAVE with "" is report F, as in BASIC.
;@ __zxc_tape(HL=name:ptr, DE=start:u16, BC=len:u16, A=op:u8)
;@   clobbers AF BC DE HL ALT
;@   stack 40
; ---------------------------------------------------------------------
__zxc_tape:
        push ix
        ld (T_ADDR),a
        ld ix,__zxc_tape_hdr
        ld (ix+0),3             ; CODE
        ld (ix+11),c            ; length
        ld (ix+12),b
        ld (ix+13),e            ; start
        ld (ix+14),d
        ld (ix+15),0            ; 32768, as the ROM's CODE headers
        ld (ix+16),$80
        push de
        ld de,__zxc_tape_hdr+1
        ld b,10
        ld a,h
        or l
        jr z,.none
        ld c,(hl)
        inc hl
        ld a,(hl)
        inc hl
        or a
        jr nz,.cut
        ld a,c
        or a
        jr z,.none
        cp 11
        jr c,.copy
.cut:   ld c,10
.copy:  ld a,(hl)
        ld (de),a
        inc hl
        inc de
        dec b
        dec c
        jr nz,.copy
        jr .pad
.none:  ld a,(T_ADDR)
        or a
        jr nz,.any
        rst __zxc_rom_error     ; SAVE "": F Invalid file name
        defb $0E
.any:   ld a,$FF                ; LOAD/VERIFY "": any name
        ld (de),a
        inc de
        dec b
.pad:   ld a,b
        or a
        jr z,.named
.sp:    ld a,' '
        ld (de),a
        inc de
        djnz .sp
.named: pop hl                  ; the start
        call __zxc_rom_saall    ; SA-ALL
        pop ix
        ret
