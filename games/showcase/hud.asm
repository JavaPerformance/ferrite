; =====================================================================
; Glimmerwood: the status rows (screen rows 0-1).
;   SCORE 000000  HI 000000   lives
;   GLOW [================]   lanterns
; Parts are redrawn only when they change, once on each screen (the
; flags below have one bit per screen).
; =====================================================================
HUD_SCORE   equ $01             ; bit << screen
HUD_LIVES   equ $04
HUD_LAMPS   equ $10
HUD_ATTR_LABEL equ $05          ; cyan labels
HUD_ATTR_NUM   equ $46          ; bright yellow numbers
HUD_ATTR_HI    equ $45
g_glows     equ GVARS+80        ; glow bar cells shown on screen 0 / 1
g_glowlow   equ GVARS+82        ; $FF while the bar is red (low), on screen 0 / 1

; hud_scores: the score and the best score: only the digits that differ
; from what this screen shows.
g_shown     equ GVARS+88        ; 2 screens x (score 3, hi 3)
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
        call print_glyph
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
        call print_glyph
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
        ld hl,g_shown           ; digits nobody has seen (not BCD)
        ld bc,12
        call memset
        call hud_parts
        call hud_glow
        ; screen 1 gets a copy of this screen: it shows the same
        ld hl,g_shown
        ld de,g_shown+6
        ld bc,6
        ldir
        ld a,(g_glows)
        ld (g_glows+1),a
        ld a,(g_glowlow)
        ld (g_glowlow+1),a
        xor a
        ld (g_hud),a
        ret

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
hud_dirty_lives:
        ld a,(g_hud)
        or HUD_LIVES*3
        ld (g_hud),a
        ret

; hud_draw: per frame, in the drawing phase.
hud_draw:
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
        ld c,(hl)
        ld (hl),a
        ld b,a                  ; new
        ; redraw cells from min(old,new)/2 to max/2 (2 quarter steps per
        ; pixel column pair... each cell holds 8 glow units = 2 steps)
        ld a,c
        cp $FF
        jr nz,.part
        ld c,0                  ; first time: whole bar
        ld d,16
        jr .draw
.part:  ld a,b
        cp c
        jr nc,.o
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
        jr c,.draw
        ld a,16
        sub c
        ld d,a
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
        call print_glyph
        pop bc
        inc c
        pop de
        dec d
        jr nz,.cell
        ret

; hud_parts: score / hi / lives / lanterns, if flagged for this screen.
hud_parts:
        call hud_scores
        ld a,(draw_buf)
        ld b,a
        ld a,HUD_LIVES
        call .bit
        jr z,.nl
        ; lives: up to 5 icons at columns 26-30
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
.nl:    ld a,(draw_buf)
        ld b,a
        ld a,HUD_LAMPS
        call .bit
        ret z
        ; lanterns: one icon each at columns 25-30
        ld iy,LANT
        ld a,(g_nlant)
        ld d,a
        ld bc,25*256+1
.la:    ld a,LANTERN_GLYPH
        ld e,$07
        ld a,(iy+L_STR)
        or a
        ld a,LANTERN_GLYPH
        jr z,.lu
        ld a,LANTERN_LIT_GLYPH
        ld e,$46
.lu:    push de
        call print_glyph
        pop de
        push de
        ld de,LSIZE
        add iy,de
        pop de
        inc b
        dec d
        jr nz,.la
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

LIFE_GLYPH          equ 15
LANTERN_GLYPH       equ 16
LANTERN_LIT_GLYPH   equ 17
