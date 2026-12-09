; Combine the keyboard matrix and Kempston. read_keys is the shared 48K
; routine: its five low bits are O/P/Q/A and Space, and bit 6 is M.
;@ drive_keys() -> A=keys:u8
;@   clobbers F BC DE HL
drive_keys:
        call read_keys
        ld e,a
        and 15
        ld d,a
        bit 4,e
        jr z,drive_no_pulse
        set 5,d
drive_no_pulse:
        bit 6,e
        jr z,drive_joystick
        set 4,d
drive_joystick:
        ld bc,$001f
        in a,(c)
        ld e,a
        and $e0
        ld a,d
        ret nz
        or e
        ret

; Replace the dashboard message in one pass. The final character row starts at
; bitmap $50e0; successive rows of a glyph are one page apart on the Spectrum.
;@ dash_message(HL=text:ptr<const u8>, A=ink:u8)
;@   clobbers AF BC DE HL
dash_message:
        push hl
        ld hl,$5ae0
        ld de,$5ae1
        ld bc,31
        ld (hl),a
        ldir
        pop hl
        ld de,$50e1
        ld c,31
dash_next:
        ld a,(hl)
        or a
        jr z,dash_spaces
        inc hl
        push hl
        ld l,a
        ld h,0
        add hl,hl
        add hl,hl
        add hl,hl
        ld a,h
        add a,$3c
        ld h,a
        push de
        rept 7
        ld a,(hl)
        ld (de),a
        inc hl
        inc d
        endr
        ld a,(hl)
        ld (de),a
        pop de
        pop hl
        inc e
        dec c
        jr nz,dash_next
        ret
dash_spaces:
        push de
        rept 7
        ld (de),a
        inc d
        endr
        ld (de),a
        pop de
        inc e
        dec c
        jr nz,dash_spaces
        ret
