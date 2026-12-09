; Transpose the resident ROM font and our own drawings into Kit glyph planes.
; Every game can be opened and rebuilt from ordinary editable source.
;@ press_font()
;@   clobbers AF BC DE HL
press_font:
        ld de,$3d00
        ld hl,GLYPHS+32
        ld c,96
        call press_copy
        ld de,press_tiles
        ld hl,GLYPHS+128
        ld c,(press_end-press_tiles)/8
press_copy:
        push hl
        ld b,8
press_scanline:
        ld a,(de)
        ld (hl),a
        inc de
        inc h
        djnz press_scanline
        pop hl
        inc l
        dec c
        jr nz,press_copy
        ret

; Two short mechanical tones. The low bits of FE remain black.
;@ press_ping(A=pitch:u8)
;@   clobbers AF BC DE
press_ping:
        ld e,a
        ld d,12
        xor a
press_pulse:
        xor 16
        out ($fe),a
        ld b,e
press_delay:
        djnz press_delay
        dec d
        jr nz,press_pulse
        ret

press_tiles:
        db $18,$3c,$7e,$ff,$18,$3c,$3c,$66 ; 128 pit worker, hard hat
        db $18,$3c,$7e,$ff,$24,$5a,$24,$42 ; 129 second pose
        db $ff,$81,$bd,$a5,$bd,$81,$ff,$db ; 130 lift
        db $18,$18,$18,$18,$18,$18,$18,$18 ; 131 cable
        db $81,$42,$24,$18,$18,$24,$42,$81 ; 132 cross brace
        db $00,$11,$2a,$44,$00,$11,$2a,$44 ; 133 flowing water
        db $18,$3c,$3c,$7e,$7e,$ff,$18,$00 ; 134 bell
        db $e7,$42,$24,$18,$18,$24,$42,$e7 ; 135 valve shut
        db $81,$81,$81,$81,$81,$81,$81,$81 ; 136 valve open
        db $00,$18,$3c,$66,$66,$3c,$18,$00 ; 137 rivet
        db $ff,$81,$a5,$99,$99,$a5,$81,$ff ; 138 cargo
        db $02,$04,$0e,$1e,$3e,$7e,$ff,$3c ; 139 sail
        db $52,$b5,$4a,$29,$4a,$ad,$52,$a5 ; 140 reef
        db $00,$00,$00,$1b,$36,$6c,$d8,$ff ; 141 breakwater
        db $18,$18,$18,$5a,$db,$7e,$3c,$18 ; 142 mooring
        db $18,$18,$7e,$3c,$24,$66,$42,$42 ; 143 settler
        db $00,$24,$5a,$81,$42,$24,$18,$00 ; 144 oxygen
        db $18,$5a,$3c,$e7,$e7,$3c,$5a,$18 ; 145 vent
        db $ff,$c3,$a5,$99,$99,$a5,$c3,$ff ; 146 bulkhead
        db $ff,$81,$81,$81,$81,$81,$81,$ff ; 147 open hatch
        db $03,$05,$09,$11,$21,$41,$81,$ff ; 148 striped ramp
        db $18,$3c,$5a,$18,$18,$18,$18,$18 ; 149 arrow up
        db $18,$18,$18,$18,$18,$5a,$3c,$18 ; 150 arrow down
        db $00,$01,$01,$ff,$ff,$01,$01,$00 ; 151 pipe junction
        db $88,$22,$44,$11,$88,$22,$44,$11 ; 152 sand
        db $03,$05,$09,$11,$21,$41,$81,$ff ; 153 left hull
        db $c0,$a0,$90,$88,$84,$82,$81,$ff ; 154 right hull
        db $3c,$7e,$ff,$db,$ff,$66,$66,$42 ; 155 suited crew
        db $ff,$c3,$bd,$a5,$a5,$bd,$c3,$ff ; 156 pressure door
        db $08,$18,$38,$7f,$7f,$38,$18,$08 ; 157 left jet
        db $10,$18,$1c,$fe,$fe,$1c,$18,$10 ; 158 right jet
        db $81,$42,$a5,$5a,$a5,$5a,$24,$18 ; 159 warning
press_end:

; Display the four-row title marquee. The source rows are in screen order.
;@ press_heading()
;@   clobbers AF BC DE HL
press_heading:
        ld hl,press_marquee
        ld de,$4000
        ld a,4
press_art_row:
        push de
        push af
        ld a,8
press_art_line:
        push de
        ld bc,32
        ldir
        pop de
        inc d
        dec a
        jr nz,press_art_line
        pop af
        pop de
        push af
        ld a,e
        add a,32
        ld e,a
        pop af
        dec a
        jr nz,press_art_row
        ld de,$5800
        ld bc,128
        ldir
        ret
