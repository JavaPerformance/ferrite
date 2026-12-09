; Each actor has four pre-shifted images for two-pixel horizontal steps.
; The terrain supplies the paper colour. Draw all actors after erasing the
; previous set so the last visible actor determines the ink in shared cells.

;@ prepare_actors()
;@   clobbers AF BC DE HL
prepare_actors:
        ld hl,$5800
        ld de,actor_floor_attrs
        ld bc,20*32
        ldir

        ld hl,rover_gfx
        ld de,actor_phases
        ld a,8
actor_prepare_kind:
        push af
        ld b,12
actor_prepare_aligned:
        ld a,(hl)
        inc hl
        ld (de),a
        inc de
        ld a,(hl)
        inc hl
        ld (de),a
        inc de
        xor a
        ld (de),a
        inc de
        djnz actor_prepare_aligned
        push hl
        ld hl,-36
        add hl,de
        ld b,36                  ; 3 phases, each shifted 2 from the last
actor_prepare_shifted:
        ld a,(hl)
        srl a
        srl a
        ld (de),a
        inc de
        call actor_join_bits
        call actor_join_bits
        inc hl
        djnz actor_prepare_shifted
        pop hl
        pop af
        dec a
        jr nz,actor_prepare_kind
        ret

; Carry the low two bits of the preceding source byte into the next.
actor_join_bits:
        ld a,(hl)
        rrca
        rrca
        and $C0
        ld c,a
        inc hl
        ld a,(hl)
        srl a
        srl a
        or c
        ld (de),a
        inc de
        ret

; x is the left edge in pixels (even). y is the top scanline, 0..148.
; ink=0 erases. Otherwise bits 0..2 supply INK. Bit 6 selects BRIGHT on
; black PAPER. Coloured PAPER keeps its own BRIGHT. Projectiles inherit both.
;@ actor(B=x:u8, C=y:u8, D=kind:u8, E=ink:u8)
;@   clobbers AF BC DE HL
actor:
        ld a,d
        cp 8
        ret nc
        ld a,c
        cp 149
        ret nc
        push bc
        push de
        ld a,d
        add a,a
        add a,a
        add a,a
        ld l,a
        ld a,b
        and 6
        or l
        ld l,a
        ld h,0
        ld de,actor_images
        add hl,de
        pop de
        push de
        ld a,d
        ld e,(hl)
        inc hl
        ld d,(hl)
        cp 6
        ld a,12
        jr c,actor_have_image
        ld hl,9                  ; projectiles occupy scanlines 3..7
        add hl,de
        ex de,hl
        inc c
        inc c
        inc c
        ld a,5
actor_have_image:
        push af
        ld a,b
        rrca
        rrca
        rrca
        and 31
        ld b,a
        ld a,c
        and 7
        or $40
        ld h,a
        ld a,c
        rrca
        rrca
        rrca
        and $18
        or h
        ld h,a
        ld a,c
        rlca
        rlca
        and $E0
        or b
        ld l,a
        ld c,b
        pop af
        ld b,a
        ld a,c
        cp 30
        jr c,actor_full_row
        jr z,actor_two_bytes
actor_one_byte:
        ld a,(de)
        inc de
        xor (hl)
        ld (hl),a
        inc de
        inc de
        inc h
        ld a,h
        and 7
        call z,actor_next_band
        djnz actor_one_byte
        jr actor_pixels_done
actor_two_bytes:
        ld a,(de)
        inc de
        xor (hl)
        ld (hl),a
        inc l
        ld a,(de)
        inc de
        xor (hl)
        ld (hl),a
        dec l
        inc de
        inc h
        ld a,h
        and 7
        call z,actor_next_band
        djnz actor_two_bytes
        jr actor_pixels_done
actor_full_row:
        ld a,(de)
        inc de
        xor (hl)
        ld (hl),a
        inc l
        ld a,(de)
        inc de
        xor (hl)
        ld (hl),a
        inc l
        ld a,(de)
        inc de
        xor (hl)
        ld (hl),a
        dec l
        dec l
        inc h
        ld a,h
        and 7
        call z,actor_next_band
        djnz actor_full_row
actor_pixels_done:
        pop de
        pop bc
        ld a,d
        cp 6
        ret nc

        ld a,b
        and 7
        ld d,2
        jr z,actor_width
        inc d
actor_width:
        ld a,b
        rrca
        rrca
        rrca
        and 31
        ld b,a
        ld a,32
        sub b
        cp d
        jr nc,actor_width_fits
        ld d,a
actor_width_fits:
        ld a,c
        rlca
        rlca
        and $E0
        or b
        ld l,a
        ld a,c
        rlca
        rlca
        and 3
        or $58
        ld h,a
        ld a,c
        and 7
        cp 5                     ; y mod 8 >= 5 spans three attribute rows
        ld b,2
        jr c,actor_height
        inc b
actor_height:
        ld c,d
        ld a,e
        or a
        jr z,actor_restore
        and $47
        ld d,a
actor_colour_row:
        push hl
        ld e,c
actor_colour_cell:
        ld a,(hl)
        and $38
        jr nz,actor_on_coloured_paper
        ld a,(hl)
        and $80                  ; only FLASH survives on black paper
        or d
        jr actor_store_colour
actor_on_coloured_paper:
        ld a,d
        xor (hl)
        and 7                    ; replace only the three INK bits
        xor (hl)
actor_store_colour:
        ld (hl),a
        inc hl
        dec e
        jr nz,actor_colour_cell
        pop hl
        ld a,l
        add a,32
        ld l,a
        jr nc,actor_colour_same_page
        inc h
actor_colour_same_page:
        djnz actor_colour_row
        ret

actor_restore:
        push hl
        ld de,actor_floor_attrs-$5800
        add hl,de
        pop de
actor_restore_row:
        push bc
        push hl
        push de
        ld b,0
        ldir
        pop de
        pop hl
        ld bc,32
        add hl,bc
        ex de,hl
        add hl,bc
        ex de,hl
        pop bc
        djnz actor_restore_row
        ret

; INC H already crossed the eighth scanline. Move to the next character row.
actor_next_band:
        ld a,l
        add a,32
        ld l,a
        ret c
        ld a,h
        sub 8
        ld h,a
        ret

        include "art.asm"
actor_laser_gfx:
        defb 0,0, 0,0, 0,0
        defb $01,$80, $01,$80, $01,$80, 0,$80, 0,$80
        defb 0,0, 0,0, 0,0, 0,0
actor_bolt_gfx:
        defb 0,0, 0,0, 0,0
        defb $01,0, $03,$80, $02,$80, $03,$80, $01,0
        defb 0,0, 0,0, 0,0, 0,0

actor_images:
        defw actor_phases+0,   actor_phases+36,  actor_phases+72,  actor_phases+108
        defw actor_phases+144, actor_phases+180, actor_phases+216, actor_phases+252
        defw actor_phases+288, actor_phases+324, actor_phases+360, actor_phases+396
        defw actor_phases+432, actor_phases+468, actor_phases+504, actor_phases+540
        defw actor_phases+576, actor_phases+612, actor_phases+648, actor_phases+684
        defw actor_phases+720, actor_phases+756, actor_phases+792, actor_phases+828
        defw actor_phases+864, actor_phases+900, actor_phases+936, actor_phases+972
        defw actor_phases+1008,actor_phases+1044,actor_phases+1080,actor_phases+1116
actor_phases:
        defs 8*4*12*3
actor_floor_attrs:
        defs 20*32
