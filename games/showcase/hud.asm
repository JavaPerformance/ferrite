; =====================================================================
; Glimmerwood: the status rows (screen rows 0-1).
;   SCORE 000000  HI 000000   lives
;   GLOW [================]   lanterns
; Parts are redrawn only when they change, once on each screen (the
; flags below have one bit per screen). In play the HUD draws at most
; HUD_GLYPHS glyphs a frame (g_hudb), one while a lantern's light is
; being stamped; what is left waits for the next frame that draws that
; screen, so a busy frame (a lantern lit, the light spreading, five
; creatures moving) never gets a whole HUD redraw on top (polish,
; 2026-12-08: such a frame took up to 71.4 kT, over the 128K's). Only
; drawing changes: the game's state is 1.0's frame for frame (Glimmerwood
; 2's replay test compares it).
; =====================================================================
HUD_SCORE   equ $01             ; bit << screen
HUD_LIVES   equ $04             ; (unused since the polish: compared each frame)
HUD_LAMPS   equ $10
HUD_ATTR_LABEL equ $05          ; cyan labels
HUD_ATTR_NUM   equ $46          ; bright yellow numbers
HUD_ATTR_HI    equ $45
g_glows     equ GVARS+80        ; glow bar cells shown on screen 0 / 1
g_glowlow   equ GVARS+82        ; $FF while the bar is red (low), on screen 0 / 1

; hud_scores: the score and the best score: only the digits that differ
; from what this screen shows.
g_shown     equ GVARS+88        ; 2 screens x (score 3, hi 3)
g_lamps     equ GVARS+116       ; per screen: the lantern icons it shows lit
                                ; (bit k: lantern k); bit 7: none drawn yet
g_hudb      equ GVARS+118       ; glyphs the HUD may still draw this frame
g_livesh    equ GVARS+121       ; per screen: the life icons it shows
HUD_GLYPHS  equ 3               ; per frame in play (about 650 T each)
HUD_GLYPHS_BUSY equ 1           ; while a lantern's light is stamped
hud_scores:
        ld a,(draw_buf)
        ld e,a
        add a,a
        add a,e
        add a,a                 ; * 6
        add a,g_shown&255
        ld e,a
        ld d,g_shown/256
        ld hl,g_score
        ld bc,6*256+0
        ld a,HUD_ATTR_NUM
        call hud_digits
        ld hl,g_hiscore
        ld bc,17*256+0
        ld a,HUD_ATTR_HI
; hud_digits: 3 BCD bytes at HL against the shown copy at DE (updated),
; drawn at column B, row C in attribute A. Out: DE after the copy.
hud_digits:
        ld (.attr+1),a
        ld a,3
.byte:  push af
        ld a,(de)
        xor (hl)
        jr z,.same
        push af                 ; which nibbles differ
        ld a,(g_hudb)
        or a
        jr z,.later             ; no glyphs left this frame: later
        ld a,(hl)
        ld (de),a
        pop af
        push de
        push hl
        and $F0
        jr z,.lo
        ld a,(hl)
        rrca
        rrca
        rrca
        rrca
        and $0F
        add a,"0"
        push hl
.attr:  ld e,0
        call hud_glyph
        pop hl
.lo:    inc b
        ld a,(hl)
        and $0F
        add a,"0"
        ld e,a
        ld a,(.attr+1)
        ld d,a
        ld a,e
        ld e,d
        call hud_glyph
        dec b
        pop hl
        pop de
.same:  inc b
        inc b
        inc hl
        inc de
        pop af
        dec a
        jr nz,.byte
        ret
.later: pop af
        jr .same

; hud_full: in rare.asm (level start only).

; hud_dirty_all / hud_dirty_lamps: redraw these parts on both screens.
hud_dirty_all:
        ld a,$FF
        ld (g_hud),a
        ret
hud_dirty_lamps:
        ld a,(g_hud)
        or HUD_LAMPS*3
        ld (g_hud),a
        ret
hud_dirty_lives:                ; (the lives are compared every frame)
        ret

; hud_draw: per frame, in the drawing phase.
hud_draw:
        ld a,(g_jobl)           ; a busy frame: a lantern's light is being
        inc a                   ; stamped or starts to be this frame (a
        jr nz,.busy             ; lantern dirty or stepping): one glyph
        ld iy,LANT
        ld a,(g_nlant)
        ld b,a
        ld de,LSIZE
.d:     ld a,(iy+L_DIRTY)
        or a
        jr nz,.busy
        ld a,(iy+L_STEP)        ; a strength step this frame (light_update
        dec a                   ; stamps it at once)
        jr nz,.n
        ld a,(iy+L_STR)
        cp (iy+L_TGT)
        jr nz,.busy
.n:     add iy,de
        djnz .d
        ld a,HUD_GLYPHS
        jr .go
.busy:  ld a,HUD_GLYPHS_BUSY
.go:    ld (g_hudb),a
        call hud_parts
; hud_glow: the glow bar: redraw the cells that changed on this screen.
hud_glow:
        ld a,(draw_buf)         ; crossing the "low" line recolours it all:
        ld hl,g_glowlow         ; its 16 attributes on this screen (not
        add a,l                 ; the glyphs: redrawing the bar cost 7 kT,
        ld l,a                  ; enough to make a busy frame late)
        ld a,(g_glow)
        cp 24
        sbc a,a
        cp (hl)
        jr z,.same
        ld (hl),a
        and $42^$44             ; red when low, else bright green
        xor $44
        ld e,a
        ld a,(scr_hi)
        add a,$18
        ld h,a
        ld l,32+6               ; row 1, column 6
        ld b,16
.rc:    ld (hl),e
        inc l
        djnz .rc
.same:  ld a,(draw_buf)
        ld hl,g_glows
        add a,l
        ld l,a                  ; shown value for this screen
        ld a,(g_glow)
        srl a
        srl a                   ; quarter cells: 0-32
        cp (hl)
        ret z
        ld b,a                  ; new
        ld a,(g_hudb)
        or a
        ret z                   ; no glyphs left this frame: later
        ld c,(hl)
        ld (hl),b
        ; redraw cells from min(old,new)/2 to max/2 (2 quarter steps per
        ; pixel column pair... each cell holds 8 glow units = 2 steps)
        ld a,c
        cp $FF
        jr nz,.part
        ld c,0                  ; first time: whole bar
        ld d,16
        jr .draw
.part:  ld e,0                  ; E bit 0: the glow went down
        ld a,b
        cp c
        jr nc,.o
        inc e
        ld d,c
        ld c,b
        ld b,d                  ; C = min, B = max
.o:     ld a,c
        srl a
        ld c,a                  ; first cell
        ld a,b
        srl a
        inc a
        sub c
        ld d,a                  ; cells to draw
        ld a,c
        add a,d
        cp 17
        jr c,.bud
        ld a,16
        sub c
        ld d,a
.bud:   ld a,(g_hudb)           ; more cells than this frame's glyphs:
        cp d                    ; the cells next to the old value first,
        jr nc,.draw             ; and the shown value as if the glow had
        bit 0,e                 ; got only that far (the rest next time)
        jr nz,.down
        ld d,a                  ; up: the first A cells
        add a,c
        add a,a
        ld (hl),a
        jr .draw
.down:  ld b,a                  ; down: the last A cells
        ld a,c
        add a,d
        sub b
        ld c,a
        add a,a
        ld (hl),a
        ld d,b
.draw:  ; cell k shows glow - k*8 units, clamped 0-8
        ld a,d
        or a
        ret z
.cell:  push de
        ld a,(g_glow)
        ld e,c
        sla e
        sla e
        sla e
        sub e
        jr nc,.pos
        xor a
.pos:   cp 9
        jr c,.ok
        ld a,8
.ok:    add a,4                 ; BAR0
        ld b,c
        push bc
        ld e,a
        ld a,b
        add a,6
        ld b,a
        ld a,e
        ld e,$44                ; bright green
        push af
        ld a,(g_glow)
        cp 24
        jr nc,.col
        ld e,$42                ; red when low
.col:   pop af
        ld c,1
        call hud_glyph
        pop bc
        inc c
        pop de
        dec d
        jr nz,.cell
        ret

; hud_parts: score / hi / lives / lanterns (if flagged for this screen).
hud_parts:
        call hud_scores
        ; lives: up to 5 icons at columns 26-30: one icon at a time from
        ; the count this screen shows to the count now, while this frame's
        ; glyphs last (hud_full draws all five)
        ld a,(draw_buf)
        add a,g_livesh&255
        ld l,a
        ld h,g_livesh/256
        ld a,(g_lives)
        cp 6
        jr c,.l5
        ld a,5
.l5:    ld d,a                  ; D: icons wanted
.li:    ld a,(g_hudb)
        or a
        jr z,.nl                ; no glyphs left this frame: later
        ld a,(hl)
        cp d
        jr z,.nl                ; shown as it is
        ld c,LIFE_GLYPH
        jr c,.lup               ; fewer shown: one more icon
        dec a                   ; more shown: blank the last
        ld (hl),a
        ld c," "
        jr .lg
.lup:   inc (hl)
.lg:    add a,26
        ld b,a
        ld a,c
        ld c,0
        ld e,$46
        push hl
        push de
        call hud_glyph
        pop de
        pop hl
        jr .li
.nl:    ld a,(draw_buf)
        ld b,a
        ld a,HUD_LAMPS
        call .bit
        ret z
        ; lanterns: one icon each at columns 25-30: only those whose light
        ; (out or burning) differs from what this screen shows, while this
        ; frame's glyphs last (1.0 redrew all of them at every strength
        ; step of any lantern: about 3,000 T)
        ld a,(draw_buf)
        add a,g_lamps&255
        ld l,a
        ld h,g_lamps/256
        push hl
        ld e,(hl)               ; E: the icons shown lit (bit 7: none yet)
        ld d,1                  ; D: this lantern's bit
        ld iy,LANT
        ld bc,25*256+1
.la:    ld a,(iy+L_STR)
        or a
        jr z,.lz
        ld a,d
.lz:    ld h,a                  ; H: D if it burns, else 0
        xor e
        and d
        bit 7,e
        jr nz,.ld               ; none drawn yet: draw it
        or a
        jr z,.ln                ; shown as it is
.ld:    ld a,(g_hudb)
        or a
        jr z,.lmore             ; no glyphs left this frame
        ld a,d
        cpl
        and e
        or h
        ld e,a                  ; shown as it is from now
        push de
        ld e,$07
        ld a,h
        or a
        ld a,LANTERN_GLYPH
        jr z,.lu
        ld a,LANTERN_LIT_GLYPH
        ld e,$46
.lu:    call hud_glyph
        pop de
.ln:    push de
        ld de,LSIZE
        add iy,de
        pop de
        sla d
        inc b
        ld a,(g_nlant)
        add a,25
        cp b
        jr nz,.la
        res 7,e
        pop hl
        ld (hl),e
        ret
.lmore: pop hl                  ; icons left: flag them again for this
        ld (hl),e               ; screen
        ld a,(draw_buf)
        or a
        ld a,HUD_LAMPS
        jr z,.lm0
        add a,a
.lm0:   ld hl,g_hud
        or (hl)
        ld (hl),a
        ret
; .bit: Z if part A is not flagged for screen B; else clears it, NZ.
.bit:   inc b
        dec b
        jr z,.b0
        add a,a
.b0:    ld c,a
        ld a,(g_hud)
        and c
        ret z
        ld a,c
        cpl
        ld hl,g_hud
        and (hl)
        ld (hl),a
        or 1
        ret

; hud_glyph: print_glyph, counting it against this frame's glyphs.
hud_glyph:
        push af
        ld a,(g_hudb)
        or a
        jr z,.z
        dec a
        ld (g_hudb),a
.z:     pop af
        jp print_glyph

LIFE_GLYPH          equ 15
LANTERN_GLYPH       equ 16
LANTERN_LIT_GLYPH   equ 17
