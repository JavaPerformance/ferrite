; =====================================================================
; Glimmerwood: routines that run rarely (a garden's start, the pause),
; in the data area (contended RAM, below $8000), which leaves the
; uncontended code area to the frame loop (polish, 2026-12-08: the HUD's
; glyph budget did not fit there otherwise).
; =====================================================================

; hud_full: draw the whole HUD on the draw screen (level start).
hud_full:
        ld hl,txt_hud
        ld bc,0
        ld e,HUD_ATTR_LABEL
        call print_str
        ld a,$FF
        ld (g_glows),a
        ld (g_glows+1),a
        ld (g_hud),a
        ld (g_hudb),a           ; every glyph
        ld hl,g_shown           ; digits nobody has seen (not BCD)
        ld bc,12
        call memset
        ld a,$80
        ld (g_lamps),a          ; no lantern icon drawn yet
        ld (g_lamps+1),a
        ld a,(g_lives)          ; hud_parts draws the lives that change:
        cp 6                    ; these five are drawn below
        jr c,.l5
        ld a,5
.l5:    ld (g_livesh),a
        ld (g_livesh+1),a
        call hud_parts
        call hud_glow
        ; lives: 5 icons or spaces at columns 26-30
        ld a,(g_lives)
        ld d,a
        ld bc,26*256+0
.li:    ld a,d
        or a
        ld a,LIFE_GLYPH
        ld e,$46
        jr nz,.lg
        ld a," "
.lg:    push de
        call print_glyph
        pop de
        ld a,d
        or a
        jr z,.l0
        dec d
.l0:    inc b
        ld a,b
        cp 31
        jr nz,.li
        ; screen 1 gets a copy of this screen: it shows the same
        ld hl,g_shown
        ld de,g_shown+6
        ld bc,6
        ldir
        ld a,(g_glows)
        ld (g_glows+1),a
        ld a,(g_lamps)
        ld (g_lamps+1),a
        ld a,(g_glowlow)
        ld (g_glowlow+1),a
        xor a
        ld (g_hud),a
        ret

; pause: everything holds (the music hushes, the border goes blue) until
; H is pressed again.
pause:
        call .release
        ld a,(mus_on)
        push af
        xor a
        ld (mus_on),a
        ld a,1
        out ($FE),a
.wait:  call frame_sync
        ld a,$BF
        in a,($FE)
        and $10
        jr nz,.wait
        call .release
        pop af
        ld (mus_on),a
        xor a
        out ($FE),a
        ret
.release:
        call frame_sync
        ld a,$BF
        in a,($FE)
        and $10
        jr z,.release
        ret
