; =====================================================================
; Glimmerwood: light. Each lantern lights a 10x10-cell pool (light_pat)
; at strength 0-3; the level of a cell (LIGHT) picks its attribute from
; its tile class's palette (pal_table). Changes go through the kit's
; background queue, a few rows per frame ("the light spreads").
; The flare is a ring of flashing cells that grows from Pip.
; =====================================================================
FLASH_ATTR  equ $6F             ; bright white on bright cyan
STAMP_ROWS  equ 1               ; light rows stamped per frame

; ---------------------------------------------------------------------
; light_update: lantern strength steps, tiles, and the stamping job.
; ---------------------------------------------------------------------
light_update:
        ld iy,LANT
        ld a,(g_nlant)
        ld b,a
        ld c,0                  ; lanterns at full strength
.l:     ld a,(iy+L_STR)
        cp (iy+L_TGT)
        jr z,.same
        dec (iy+L_STEP)
        jr nz,.same
        ld (iy+L_STEP),8
        ld d,a                  ; old strength
        jr c,.up
        dec a
        jr .set
.up:    inc a
.set:   ld (iy+L_STR),a
        ld (iy+L_DIRTY),1
        ; lit <-> out: swap the lamp's glyphs and its HUD icon (a step
        ; between strengths changes neither)
        or a
        jr z,.tiles
        ld a,d
        or a
        jr nz,.same
.tiles: push bc
        call lamp_glyphs
        pop bc
.icons: call hud_dirty_lamps
.same:  ld a,(iy+L_STR)          ; lanterns burning (any strength)
        or a
        jr z,.nf
        inc c
.nf:    ld de,LSIZE
        add iy,de
        djnz .l
        ld a,c
        ld (g_lit),a
        ; the stamping job (it waits while a flare burns: those frames
        ; are busy enough)
        ld a,(g_flare)
        or a
        ret nz
        ld a,(g_jobl)
        inc a
        jr nz,.job
        ; find a dirty lantern
        ld iy,LANT
        ld a,(g_nlant)
        ld b,a
        ld c,0
.f:     ld a,(iy+L_DIRTY)
        or a
        jr nz,.start
        ld de,LSIZE
        add iy,de
        inc c
        djnz .f
        ret
.start: ld (iy+L_DIRTY),0
        ld a,c
        ld (g_jobl),a
        xor a
        ld (g_jobr),a
.job:   ld b,STAMP_ROWS
.row:   push bc
        call stamp_row
        pop bc
        ld a,(g_jobl)
        inc a
        ret z
        djnz .row
        ret

; lamp_glyphs: set lantern IY's four cells to the lit or dark glyphs.
lamp_glyphs:
        ld a,(iy+L_STR)
        or a
        ld e,G_LAMP_TL
        jr z,.d
        ld e,G_LIT_TL
.d:     ld b,(iy+L_COL)
        ld c,(iy+L_ROW)
        ld a,e
        call .two
        inc c
        ld a,e
        add a,2
.two:   push af
        call bg_set_glyph
        pop af
        inc a
        inc b
        push af
        call bg_set_glyph
        pop af
        dec b
        ret

; stamp_row: one row of the current job's 10x10 box. About 70 T per
; unchanged cell, 400 T per cell whose light changes.
stamp_row:
        ld a,(g_jobl)
        add a,a
        add a,a
        add a,a
        add a,LANT&255
        ld iyl,a
        ld a,LANT/256
        ld iyh,a
        ld a,(g_jobr)
        ld e,a
        add a,(iy+L_ROW)
        sub 4
        ld c,a                  ; screen row
        cp 2
        jr c,.next              ; outside the playfield rows
        cp 24
        jr nc,.next
        ld a,3
        sub (iy+L_STR)
        ld (.weak+1),a          ; levels to take off
        ; pattern row: light_pat + row * 10
        ld a,e
        add a,a
        ld d,a
        add a,a
        add a,a
        add a,d
        add a,light_pat&255
        ld e,a
        ld a,light_pat/256
        adc a,0
        ld d,a
        ; light map row: LIGHT + row * 32 + first column
        ld a,(iy+L_COL)
        sub 4
        ld b,a                  ; first column (may be "negative")
        ld l,c
        ld h,0
        add hl,hl
        add hl,hl
        add hl,hl
        add hl,hl
        add hl,hl
        ld a,l
        add a,b
        ld l,a                  ; (no carry into H: stays inside the row)
        ld a,h
        add a,LIGHT/256
        ld h,a
        ld a,10
.cell:  ex af,af'
        ld a,b
        cp 32
        jr nc,.skip             ; off the sides
        ld a,(de)
.weak:  sub 0
        jr nc,.lv
        xor a
.lv:    cp (hl)
        jr z,.skip
        ld (hl),a
        push bc
        push de
        push hl
        ld e,a
        call cell_relight_e
        pop hl
        pop de
        pop bc
.skip:  inc de
        inc l
        inc b
        ex af,af'
        dec a
        jr nz,.cell
.next:  ld hl,g_jobr
        inc (hl)
        ld a,(hl)
        cp 10
        ret c
        ld a,$FF
        ld (g_jobl),a
        ret

; set_light: cell B = column, C = row gets light level A (0-3): LIGHT
; and, if it changed, its attribute. Keeps BC.
set_light:
        ld e,a
        call bg_index           ; HL = row/8 page, L
        ld a,h
        add a,LIGHT/256
        ld h,a
        ld a,(hl)
        cp e
        ret z
        ld (hl),e
; cell_relight: recompute the attribute of cell B, C from its glyph and
; light (E = level) and queue it. Keeps BC.
cell_relight_e:
        ld a,h
        sub LIGHT/256
        add a,TILEMAP/256
        ld h,a
        ld a,(hl)               ; glyph
        ld l,a
        ld h,glyph_class/256
        ld a,(hl)               ; class * 4
        add a,e
        add a,pal_table&255
        ld l,a
        ld a,pal_table/256
        adc a,0
        ld h,a
        ld a,(hl)
        jp bg_set_attr

; cell_relight: cell B, C back to its normal attribute. Keeps BC.
cell_relight:
        call bg_index
        ld a,h
        add a,LIGHT/256
        ld h,a
        ld e,(hl)
        jr cell_relight_e

; ---------------------------------------------------------------------
; The flare: fire spends glow; a ring of light grows from Pip and every
; enemy it reaches (except thornspiders, which flee) bursts.
; ---------------------------------------------------------------------
flare_start:
        ld a,(g_flare)
        or a
        ret nz
        ld a,(g_glow)
        cp FLARE_COST
        jr c,.weak
        sub FLARE_COST
        ld (g_glow),a
        ld a,(ENT+E_X)
        add a,8
        rrca
        rrca
        rrca
        and $1F
        ld (g_flcx),a
        ld a,(ENT+E_Y)
        add a,8
        rrca
        rrca
        rrca
        and $1F
        ld (g_flcy),a
        ld a,1
        ld (g_flare),a
        xor a
        ld (g_fltime),a
        ld hl,sfx_flare
        ld a,6
        jp sfx_play
.weak:  ld hl,sfx_fizzle
        ld a,1
        jp sfx_play

; flare_update: the ring grows one cell every 2 frames, to radius 5.
flare_update:
        ld a,(g_flare)
        or a
        ret z
        call flare_hits
        ld hl,g_fltime
        inc (hl)
        ld a,(hl)
        and 1
        ret nz
        ld hl,g_flare
        inc (hl)
        ld a,(hl)
        cp 6
        ret c
        ld (hl),0
        ret

; flare_draw: in the drawing phase: take this screen's old ring off
; (back to what the cell shows: background or a sprite's colours) and
; draw the current one (FLASH_ATTR) straight onto the attribute layer.
g_flr   equ GVARS+84            ; ring radius drawn on screen 0 / 1
flare_draw:
        ld a,(draw_buf)
        ld hl,g_flr
        add a,l
        ld l,a
        ld a,(g_flare)
        cp (hl)
        ret z                   ; this screen already shows it
        ld a,(hl)
        or a
        jr z,.new
        push hl
        ld b,0                  ; restore
        call flare_ring
        pop hl
.new:   ld a,(g_flare)
        ld (hl),a
        or a
        ret z
        ld b,1
; flare_ring: ring A on the draw screen's attributes: B = 1 flash,
; B = 0 back to ATTRBG.
flare_ring:
        ld c,a
        ld a,b
        ld (.mode+1),a
        ld a,(scr_hi)
        or $18
        ld (.scr+1),a
        ; the whole ring inside the playfield (the usual case)? fast path
        ld a,(g_flcx)
        cp c
        jr c,.t3                ; too near the left
        add a,c
        cp 32
        jr nc,.t3               ; the right
        ld a,(g_flcy)
        sub c
        jr c,.t3
        cp 2
        jr c,.t3                ; the top
        ld a,(g_flcy)
        add a,c
        cp 24
        jr nc,.t3               ; the bottom
        jp flare_fast
.t3:    ld a,c
        dec a
        add a,a
        ld l,a
        ld h,0
        ld de,flare_rings
        add hl,de
        ld a,(hl)
        inc hl
        ld h,(hl)
        ld l,a
        ld b,(hl)               ; cells
        inc hl
.c:     ld a,(g_flcx)
        add a,(hl)
        inc hl
        cp 32
        jr nc,.skip1
        ld e,a                  ; column
        ld a,(g_flcy)
        add a,(hl)
        cp 2
        jr c,.skip
        cp 24
        jr nc,.skip
        ; attribute address: page + row / 8, (row % 8) * 32 + column
        ld d,a
        rrca
        rrca
        rrca
        and $E0
        or e
        ld e,a
        ld a,d
        rrca
        rrca
        rrca
        and 3
        ld d,a
.mode:  ld a,0
        or a
        ld a,FLASH_ATTR
        jr nz,.put
        push hl
        call spr_cell_attr      ; the background, or the sprite painted there
        pop hl
.put:   ex af,af'
        ld a,d
.scr:   add a,0
        ld d,a
        ex af,af'
        ld (de),a
.skip:  inc hl
        djnz .c
        ret
.skip1: inc hl
        djnz .c
        ret

; flare_fast: ring C wholly inside the playfield: attribute offsets
; from the centre, no clipping. (.mode / .scr already set up.)
flare_fast:
        ld a,(g_flcy)           ; centre: (scr | $18) + row / 8, (row % 8) * 32 + col
        rrca
        rrca
        rrca
        ld e,a
        and 3
        ld d,a
        ld a,e
        and $E0
        ld e,a
        ld a,(g_flcx)
        or e
        ld e,a
        ld a,(scr_hi)
        or $18
        add a,d
        ld d,a
        ld (.ctr+1),de
        ld a,c
        dec a
        add a,a
        ld l,a
        ld h,0
        ld de,flare_offs
        add hl,de
        ld a,(hl)
        inc hl
        ld h,(hl)
        ld l,a
        ld b,(hl)               ; cells
        inc hl
        ld a,(flare_ring.mode+1)
        or a
        jr z,.restore
.fl:    ld e,(hl)
        inc hl
        ld d,(hl)
        inc hl
        push hl
.ctr:   ld hl,0
        add hl,de
        ld (hl),FLASH_ATTR
        pop hl
        djnz .fl
        ret
.restore:
        ld a,(scr_hi)
        or $18
        ld (.pg+1),a
.rs:    ld e,(hl)
        inc hl
        ld d,(hl)
        inc hl
        push hl
        ld hl,(.ctr+1)
        add hl,de
        push hl
        ex de,hl
        ld a,d
.pg:    sub 0
        ld d,a                  ; D = row / 8, E = low byte
        call spr_cell_attr
        pop hl
        ld (hl),a
        pop hl
        djnz .rs
        ret

; flare_hits: enemies within the ring's radius burst.
flare_hits:
        ld a,(g_flare)
        add a,a
        add a,a
        add a,a
        add a,8
        ld (.r+1),a             ; radius in pixels
        ld a,(g_flcx)
        add a,a
        add a,a
        add a,a
        add a,4
        ld d,a                  ; centre (pixels)
        ld a,(g_flcy)
        add a,a
        add a,a
        add a,a
        add a,4
        ld e,a
        ld ix,ENT+ESIZE
        ld b,5
.e:     push bc
        ld a,(ix+E_TYPE)
        or a
        jr z,.n
        cp ET_DEW
        jr z,.n
        ld a,(ix+E_ST)
        cp ES_DYING
        jr nc,.n
        ld a,(ix+E_X)
        add a,8
        sub d
        jr nc,.x
        neg
.x:     ld c,a
        ld a,(ix+E_Y)
        add a,8
        sub e
        jr nc,.y
        neg
.y:     cp c
        jr nc,.m
        ld a,c                  ; A = max(|dx|, |dy|)
.m:
.r:     cp 0
        jr nc,.n
        push de
        call enemy_flared
        pop de
.n:     push de
        ld de,ESIZE
        add ix,de
        pop de
        pop bc
        djnz .e
        ret
