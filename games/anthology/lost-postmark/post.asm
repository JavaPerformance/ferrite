; Fill the Kit's glyph planes at $F800 from the Spectrum ROM and the
; post office's original stamps. Keep the tile set in the same format as text.
;@ post_font()
;@   clobbers AF BC DE HL
post_font:
        ld hl,$3D00
        ld c,96
        ld e,32
        call post_copy
        ld hl,post_stamps
        ld c,4
        ld e,128
post_copy:
        ld d,$F8
        ld b,8
post_rows:
        ld a,(hl)
        ld (de),a
        inc hl
        inc d
        djnz post_rows
        inc e
        dec c
        jr nz,post_copy
        ret
post_stamps:
        db 126,66,90,90,90,66,126,36    ; framed letter
        db 24,60,126,255,24,24,60,0    ; fir tree
        db 0,24,60,126,231,195,255,0   ; stone bridge
        db 8,24,56,120,8,255,126,0     ; gaff sail

;@ extra_keys() -> A=keys:u8
;@   clobbers F BC DE
extra_keys:
        ld bc,$FBFE
        in a,(c)
        cpl
        and 8
        ld e,a
        ld b,$7F
        in a,(c)
        cpl
        and 4
        or e
        ld e,a
        ld b,$DF
        in a,(c)
        cpl
        and 8
        rlca
        or e
        ret
;@ stamp_sound(A=period:u8)
;@   clobbers AF BC DE
stamp_sound:
        ld e,a
        ld d,16
        xor a
stamp_pulse:
        xor 16
        out ($FE),a
        ld b,e
stamp_delay:
        djnz stamp_delay
        dec d
        jr nz,stamp_pulse
        ret
