; =====================================================================
; Ferrite Game Kit - the solid view in cells (sd_cells, sd_cpoly):
; the horizon and ground polygons as attributes, one byte a cell, with
; pixels only in the cells the horizon crosses (Kit; FLIGHT.md 4.3).
; Instead of sd_horizon and sd_poly where speed and colour matter more
; than one colour pair a cell: the edges are exact pixels (ink the
; polygon's, paper what is behind), clashing only where three colours
; meet. No self-modifying code, so it can go in a 128K game's mirrored
; region (games/skerry/mirror.asm).
;
;       call sd_view            ; (solid.asm) y0 and rows multiples of 8
;   loop:
;       call fr_begin
;       ld hl,horizon           ; a sd_hz (fl_camera makes one)
;       ld de,colours           ; db sky, ground, crossed (ink ground, paper sky)
;       call sd_cells
;       ld hl,island            ; a sd_shape (or wd_ground with $80 + attr)
;       ld a,$64                ; bright green
;       call sd_cpoly
;
; Tests: flight_kit.rs (sd_cells against its exact model, cells_model; sd_cpoly
; against its exact model, flight_kit::solid::cpoly).
;
;@ module cells uses core maths solid

; ---------------------------------------------------------------------
; sd_cells: HL = a sd_hz (its roll and cy; the patterns and bands are
; not used), DE = 3 attributes: the sky's, the ground's and the edge
; cells' (ink the ground's colour, paper the sky's). Every cell of the
; view gets one of them; the cells the horizon crosses also get their
; 8 pixel bytes (ink below the line). The others' pixels are left as
; they are: give the sky and the ground ink = paper. |roll| above 32
; (45 degrees) is drawn as 32.
;@ sd_cells(HL=hz:ptr<sd_hz>, DE=colours:ptr)
;@   clobbers AF BC DE HL IY
;@   cost 1500..2500 + 800..1100 per column + 1100..1400 per cell
;@   stack 10
;@   requires the view's top row and rows multiples of 8, rows <= 160
; ---------------------------------------------------------------------
sd_cells:
        ld a,(de)
        ld (sdc_sky),a
        inc de
        ld a,(de)
        ld (sdc_gnd),a
        inc de
        ld a,(de)
        ld (sdc_edge),a
        push hl
        pop iy
        ld a,(iy+0)             ; |roll| (at most 32), its tan |t| (8.8)
        ld (sdc_sg),a           ; (bit 7: roll < 0)
        bit 7,a
        jr z,.r1
        neg
.r1:    cp 33
        jr c,.r2
        ld a,32
.r2:    add a,a
        ld l,a
        ld h,0
        ld de,sdc_tan
        add hl,de
        ld e,(hl)
        inc hl
        ld d,(hl)
        ld (sdc_at),de
        ld a,d
        or e
        jp z,sd2_level          ; (wings level: whole rows)
        ; the masks of k ground pixels (k = 0..8): at the right of a byte
        ; when roll >= 0 (the line rises to the right), else at the left
        ld hl,sdc_tab+1
        ld b,9
        ld a,(sdc_sg)
        rlca
        ld a,0
        jr c,.ml
.mr:    ld (hl),a
        scf
        rla
        inc l
        inc l
        djnz .mr
        jr .md
.ml:    ld (hl),a
        scf
        rra
        inc l
        inc l
        djnz .ml
.md:    ld a,255
        ld (sdc_tab+16),a       ; (the end: above every row)
        ; D'k = (3.5 - k) |t| - 128, k = 0..7: the pixels' lines' offsets
        ; from the column's centre, in rising order of their first rows
        ; (D'0 kept: D'k = D'0 - k |t|, so a column steps Yb - D'k by |t|)
        ld de,(sdc_at)
        ld h,d
        ld l,e
        add hl,hl
        add hl,hl
        add hl,hl
        or a
        sbc hl,de
        srl h
        rr l
        ld bc,-128
        add hl,bc
        ld (sdc_d),hl
        ; Y (1/256 px, 64 px above the view's top = 0) at the first
        ; column's centre: 16 cy + 128 nr + (4 nc - 4) t + 64 * 256
        ld l,(iy+1)
        ld h,(iy+2)
        ld a,h
        rlca
        sbc a,a
        ld c,a
        ld b,4
.c16:   add hl,hl
        rl c
        djnz .c16
        ld a,(sd_nr)
        ld d,a
        ld e,0
        srl d
        rr e
        add hl,de
        jr nc,$+3
        inc c
        ld de,64*256
        add hl,de
        jr nc,$+3
        inc c
        ld (sdc_y),hl
        ld a,c
        ld (sdc_y+2),a
        ld bc,(sdc_at)
        ld a,(sd_nc)
        dec a
        add a,a
        add a,a
        call mx_mul16x8u        ; HL = (4 nc - 4) |t| (< 32768)
        ld a,(sdc_sg)
        rlca
        jr nc,.p1
        ex de,hl
        ld hl,0
        or a
        sbc hl,de
.p1:    ld a,h
        rlca
        sbc a,a
        ld c,a
        ld de,(sdc_y)
        add hl,de
        ld (sdc_y),hl
        ld a,(sdc_y+2)
        adc a,c
        ld (sdc_y+2),a
        ld hl,(sdc_at)          ; a column's step: -8 t
        add hl,hl
        add hl,hl
        add hl,hl
        ld a,(sdc_sg)
        rlca
        jr c,.p2
        ex de,hl
        ld hl,0
        or a
        sbc hl,de
.p2:    ld (sdc_s),hl
        ; the first column's top attribute; the cell rows
        ld a,(sd_y0)
        rrca
        rrca
        rrca
        and $1F
        ld (sdc_r0),a
        ld c,a
        and 7
        rrca
        rrca
        rrca
        ld e,a
        ld a,(sd_c0)
        ld (sdc_col),a
        add a,e
        ld l,a
        ld a,c
        rrca
        rrca
        rrca
        and 3
        ld e,a
        ld a,(scr_hi)
        add a,$18
        add a,e
        ld h,a
        ld (sdc_ap),hl
        ld a,(sd_nc)
        ld (sdc_j),a
        ld a,(sd_nr)
        rrca
        rrca
        rrca
        and $1F
        ld (sdc_nk),a
.col:   ld hl,(sdc_y)           ; Yb: Y within 8..247 px (so that
        ld a,(sdc_y+2)          ; Yb - D'k cannot wrap)
        or a
        jr z,.y0
        rlca
        jr c,.ylo
.yhi:   ld hl,247*256
        jr .yok
.y0:    ld a,h
        cp 8
        jr c,.ylo
        cp 247
        jr c,.yok
        jr .yhi
.ylo:   ld hl,8*256
.yok:   ; g'k = (Yb - D'k) / 256: the first ground row (+ 64) of the
        ; k-th pixel in rising order; g'0 the least, g'7 the most
        ; (Yb - D'0, then + |t| for each k)
        ld de,(sdc_d)
        or a
        sbc hl,de
        ld bc,(sdc_at)
        ld de,sdc_tab
        ld a,h
        ld (de),a
        rept 7
        add hl,bc
        inc e
        inc e
        ld a,h
        ld (de),a
        endr
        ld b,a
        ; the crossed cells: ks = g'0 / 8, kg = (g'7 + 7) / 8 (rows
        ; clamped to the view's)
        ld a,(sdc_tab+0)
        call .k
        rrca
        rrca
        rrca
        and $1F
        ld (sdc_ks),a
        ld a,b
        call .k
        add a,7
        rrca
        rrca
        rrca
        and $1F
        ld (sdc_kg),a
        ; the column's attributes: sky, crossed, ground
        ld hl,(sdc_ap)
        ld de,32
        ld a,(sdc_ks)
        or a
        jr z,.a1
        ld b,a
        ld a,(sdc_sky)
.as:    ld (hl),a
        add hl,de
        djnz .as
.a1:    ld a,(sdc_ks)
        ld c,a
        ld a,(sdc_kg)
        sub c
        jr z,.a2
        ld b,a
        ld a,(sdc_edge)
.ae:    ld (hl),a
        add hl,de
        djnz .ae
.a2:    ld a,(sdc_kg)
        ld c,a
        ld a,(sdc_nk)
        sub c
        jr z,.a3
        ld b,a
        ld a,(sdc_gnd)
.ag:    ld (hl),a
        add hl,de
        djnz .ag
.a3:    ld a,(sdc_kg)
        ld c,a
        ld a,(sdc_ks)
        sub c
        jp z,.next
        neg
        ld (sdc_ne),a
        ; the crossed cells' pixels: each row's byte is the mask of
        ; the count of pixels whose first ground row is in it or above
        ld a,(sdc_ks)
        ld b,a
        add a,a
        add a,a
        add a,a
        add a,65
        ld c,a                  ; the first row + 64 + 1
        ld a,(sdc_r0)
        add a,b
        ld b,a                  ; its cell row
        and 7
        rrca
        rrca
        rrca
        ld e,a
        ld a,(sdc_col)
        add a,e
        ld e,a
        ld a,b
        and $18
        ld d,a
        ld a,(scr_hi)
        add a,d
        ld d,a                  ; DE: the cell's top byte
        ld hl,sdc_tab
.cell:  ld b,8
.cnt:   ld a,(hl)
        cp c
        jr nc,.m
        inc l
        inc l
        jr .cnt
.m:     inc l
        ld a,(hl)
        dec l
        ld (de),a
        inc d
        inc c
        djnz .cnt
        ld a,(sdc_ne)
        dec a
        jr z,.next
        ld (sdc_ne),a
        ld a,e                  ; the next cell row
        add a,32
        ld e,a
        jr c,.cell              ; (the next third: D is right)
        ld a,d
        sub 8
        ld d,a
        jr .cell
.next:  ld hl,(sdc_s)           ; the next column
        ld a,h
        rlca
        sbc a,a
        ld c,a
        ld de,(sdc_y)
        add hl,de
        ld (sdc_y),hl
        ld a,(sdc_y+2)
        adc a,c
        ld (sdc_y+2),a
        ld hl,sdc_ap
        inc (hl)
        ld hl,sdc_col
        inc (hl)
        ld hl,sdc_j
        dec (hl)
        jp nz,.col
        ret
; .k: A = g' - 64 (a row) within 0..nr
.k:     sub 64
        jr nc,.k1
        xor a
        ret
.k1:    ld hl,sd_nr
        cp (hl)
        ret c
        ld a,(hl)
        ret

; sd2_level (internal): sd_cells for roll 0: the cells by whole rows,
; the crossed row's pixels by whole lines.
;@ sd2_level(IY=hz:ptr<sd_hz>)
;@   clobbers AF BC DE HL
;@   cost 900..1200 + 230 per row + 11 per byte
;@   stack 10
;@   internal
sd2_level:
        ld l,(iy+1)             ; the first ground row: (Y + 1/2) / 256 - 64
        ld h,(iy+2)
        ld a,h
        rlca
        sbc a,a
        ld c,a
        ld b,4
.c16:   add hl,hl
        rl c
        djnz .c16
        ld a,(sd_nr)
        ld d,a
        ld e,0
        srl d
        rr e
        add hl,de
        jr nc,$+3
        inc c
        ld de,64*256+128
        add hl,de
        jr nc,$+3
        inc c
        ld a,c
        or a
        ld a,h
        jr z,.g1
        bit 7,c
        ld a,0
        jr nz,.g1
        dec a
.g1:    sub 64
        jr nc,.g2
        xor a
.g2:    ld hl,sd_nr
        cp (hl)
        jr c,.g3
        ld a,(hl)
.g3:    ld (sdc_j),a            ; the first ground row
        ld b,a
        rrca
        rrca
        rrca
        and $1F
        ld (sdc_ks),a
        ld a,b
        add a,7
        rrca
        rrca
        rrca
        and $1F
        ld (sdc_kg),a
        ld a,(sd_nr)
        rrca
        rrca
        rrca
        and $1F
        ld (sdc_nk),a
        ld a,(sd_y0)            ; the view's first attribute
        rrca
        rrca
        rrca
        and $1F
        ld (sdc_r0),a
        ld c,a
        and 7
        rrca
        rrca
        rrca
        ld e,a
        ld a,(sd_c0)
        add a,e
        ld l,a
        ld a,c
        rrca
        rrca
        rrca
        and 3
        ld e,a
        ld a,(scr_hi)
        add a,$18
        add a,e
        ld h,a
        ld a,(sd_nc)
        ld e,a                  ; E = columns
        ld c,0                  ; C = the cell row
.ar:    ld a,(sdc_ks)
        ld d,a
        ld a,c
        cp d
        ld a,(sdc_sky)
        jr c,.af
        ld a,(sdc_kg)
        ld d,a
        ld a,c
        cp d
        ld a,(sdc_edge)
        jr c,.af
        ld a,(sdc_gnd)
.af:    push hl
        push de
        ld b,e
        call sd2_fill
        pop de
        pop hl
        ld a,l
        add a,32
        ld l,a
        jr nc,$+3
        inc h
        inc c
        ld a,(sdc_nk)
        cp c
        jr nz,.ar
        ld a,(sdc_kg)           ; the crossed row (one at most): its lines
        ld b,a
        ld a,(sdc_ks)
        cp b
        ret z
        ld b,a
        add a,a
        add a,a
        add a,a
        ld c,a                  ; its first line (row in the view)
        ld a,(sdc_r0)
        add a,b
        ld b,a
        and 7
        rrca
        rrca
        rrca
        ld l,a
        ld a,(sd_c0)
        add a,l
        ld l,a
        ld a,b
        and $18
        ld h,a
        ld a,(scr_hi)
        add a,h
        ld h,a
        ld a,(sdc_j)
        ld d,a
        ld b,8
.pl:    push bc
        push hl
        ld a,c
        cp d                    ; above the first ground row: 0, else $FF
        sbc a,a
        cpl
        push de
        ld b,e
        call sd2_fill
        pop de
        pop hl
        pop bc
        inc h
        inc c
        djnz .pl
        ret

; tan of roll 0..32 (256 a turn), 8.8
sdc_tan:
        dw 0, 6, 13, 19, 25, 32, 38, 44, 51, 57, 64
        dw 71, 78, 85, 92, 99, 106, 113, 121, 129, 137, 145
        dw 153, 162, 171, 180, 190, 200, 210, 221, 232, 244, 256

; ---------------------------------------------------------------------
; sd_cpoly: HL = a sd_shape (as sd_poly's: 3-8 vertices, px), A = an
; attribute (ink = paper, BRIGHT; no FLASH): the polygon on the cells.
; Its pixels are sd_poly's (the same rows and spans, clipped to the
; view). A cell it covers whole gets the attribute (its pixels are left
; as they are). A cell it covers in part gets its pixels: ink the
; polygon's colour, paper the colour that was there. Where the cell had
; two colours already (an edge of the horizon or of another polygon),
; the two of the three that cover most of it are kept (if the polygon's
; is the least, the cell is left as it was). BRIGHT is the polygon's in
; every cell it changes. The shape is left as it is. NZ: some of it was
; in the view's rows. Exact model: ferrite_games::flight_kit::solid::cpoly.
;@ sd_cpoly(HL=poly:ptr<sd_shape>, A=colour:u8) -> NZ=drawn:bool
;@   clobbers AF BC DE HL BC' DE' HL' IX IY
;@   cost 1500..3000 + 300..3000 per edge + 200..240 per row + 250..330 per line + 11 per cell + 450..1000 per border
;@   stack 16
;@   requires sd_init (its masks), the view's top row and rows multiples of 8
; ---------------------------------------------------------------------
sd_cpoly:
        ld (sd_cat),a
        ld de,sd3_off           ; (sd2_edge's hook in mode 2)
        ld (sd_off),de
        ld a,2
        call sd2_poly           ; the rows' spans (sd_poly's), no fill
        ret z
        ld a,(sd_c0)            ; the view's left and right (px)
        add a,a
        add a,a
        add a,a
        ld (sdq_lt),a
        ld hl,sd_w1
        add a,(hl)
        ld (sdq_rt),a
        ld a,(sd_pr0)           ; the lines of its first and last cell
        ld c,a                  ; rows that it misses: none
        and 7
        jr z,.b1
        ld b,a
        ld a,c
        and $F8
        call sd3_blank
.b1:    ld a,(sd_pr0)
        ld hl,sd_prn
        add a,(hl)
        ld (sdq_end),a          ; the row after its last
        ld c,a
        and 7
        jr z,.b2
        sub 8
        neg
        ld b,a
        ld a,c
        call sd3_blank
.b2:    ld a,(sd_pr0)
        and $F8
        ld (sdq_r),a
.crow:  call sd3_lines
        call sd3_cells
        ld a,(sdq_r)
        add a,8
        ld (sdq_r),a
        ld hl,sdq_end
        cp (hl)
        jr c,.crow
        or 1
        ret

; sd3_off (internal): sd2_edge's hook in mode 2, before the step
; (sd_ea, sd_eb the ends, top first; rows sd_t..sd_t+2). An edge right
; of the view's 256 px all the way (both ends at 258 or more) can only
; make its rows' XR 256 or more: XR = the most, XL as it is. One left of
; 0 (both ends at -3 or less) can only make XL negative: XL = the least.
; The spans clipped to the view are the same as when it is stepped (the
; stepped x stays within a pixel of its ends'); else on at sd2_edge.st.
;@ sd3_off()
;@   clobbers AF BC DE HL
;@   cost 60..400 + 37 per row
;@   internal
sd3_off:
        ld a,(sd_ea+1)          ; an end at 0..255: neither
        or a
        jp z,sd2_edge.st
        ld a,(sd_eb+1)
        or a
        jp z,sd2_edge.st
        ld hl,(sd_ea)
        ld de,(sd_eb)
        call sd2_lt
        jr c,$+3
        ex de,hl                ; HL = the lesser x, DE = the greater
        push de
        ld de,258
        call sd2_lt             ; the lesser < 258 ?
        pop de
        ld c,SDR_X1+1
        ld a,$FF
        jr nc,.off              ; no: right of the view (XR's page, the most)
        ex de,hl
        ld de,-2
        call sd2_lt             ; the greater < -2 ?
        jp nc,sd2_edge.st
        ld c,SDR_X1             ; yes: left of it (XL's page, the least)
        xor a
.off:   ld e,a                  ; E = both bytes, C = the page
        ld a,(sd_t)             ; rows ys..ye: r = ys - y0
        ld hl,sd_y0
        sub (hl)
        ld d,a
        ld a,(sd_t+2)
        ld hl,(sd_t)
        sub l
        inc a
        ld b,a
        ld l,d
        ld h,c
.r:     ld (hl),e
        set 7,l
        ld (hl),e
        res 7,l
        inc l
        djnz .r
        ret

; sd3_blank (internal): B rows from row A (of the view) get no span
; (sd2_poly's mode 2 sentinels: biased by $8000).
;@ sd3_blank(A=row:u8, B=count:u8)
;@   clobbers F B HL
;@   cost 70 per row
;@   internal
sd3_blank:
        ld l,a
        ld h,SDR_X1
.l:     ld (hl),$FF
        set 7,l
        ld (hl),$FF
        inc h
        ld (hl),0
        res 7,l
        ld (hl),0
        dec h
        inc l
        djnz .l
        ret

; sd3_lines (internal): the 8 lines of the cell row at row sdq_r: each
; line's span clipped to the view, a..b (px), and v = $FF (sdq_a, sdq_b,
; sdq_v); a line with none: a 255, b 0, v 0. The least and most a and b
; of the lines with spans (none: amin 255).
;@ sd3_lines()
;@   clobbers AF BC DE HL BC' DE' HL'
;@   cost 900..2200
;@   stack 4
;@   internal
sd3_lines:
        exx
        ld bc,$00FF             ; C' amin, B' amax, E' bmin, D' bmax
        ld de,$00FF
        exx
        ld bc,(sdq_lt)          ; C = the view's left, B = its right
        ld de,sdq_a             ; E: the line's a (+$10 its b, +$18 its v)
        ld a,(sdq_r)
        ld l,a
        ld h,SDR_X1
.ln:    set 7,l
        ld a,(hl)               ; XL's high byte (biased)
        res 7,l
        xor $80
        jr nz,.xo
        ld a,(hl)               ; XL 0..255: a = max(XL, left)
        cp c
        jr nc,.x1
.xl:    ld a,c
.x1:    ld (de),a
        inc h
        set 7,l
        ld a,(hl)               ; XR's high byte
        res 7,l
        xor $80
        jr nz,.yo
        ld a,(hl)               ; XR 0..255: b = min(XR, right)
        cp b
        jr c,.x3
.yr:    ld a,b
.x3:    dec h
        ex de,hl
        cp (hl)                 ; b < a: none
        ex de,hl
        jr c,.emp
        set 4,e
        ld (de),a               ; b, and its extent
        exx
        cp e
        jr nc,$+3
        ld e,a
        cp d
        jr c,$+3
        ld d,a
        exx
        set 3,e
        ld a,$FF
        ld (de),a               ; v
        ld a,e
        and $27
        ld e,a
        ld a,(de)               ; a's extent
        exx
        cp c
        jr nc,$+3
        ld c,a
        cp b
        jr c,$+3
        ld b,a
        exx
.nx:    inc l
        inc e
        bit 3,e
        jr z,.ln
        exx
        ld (sdq_amin),bc        ; amin, amax
        ld (sdq_bmin),de        ; bmin, bmax
        exx
        ret
.xo:    jp m,.xl                ; XL < 0: the view's left
        jr .emp                 ; XL >= 256: none in the view
.yo:    jp p,.yr                ; XR >= 256: the view's right
        dec h                   ; XR < 0: none
.emp:   ld a,255                ; none: a 255, b 0, v 0
        ld (de),a
        set 4,e
        xor a
        ld (de),a
        set 3,e
        ld (de),a
        ld a,e
        and $27
        ld e,a
        jr .nx

; sd3_cells (internal): the cells of the cell row at sdq_r (sd3_lines'):
; those covered whole get the attribute; the others it touches, their
; pixels (sd3_edge).
;@ sd3_cells()
;@   clobbers AF BC DE HL BC'
;@   cost 400..800 + 11 per cell + 350..1000 per border
;@   stack 8
;@   internal
sd3_cells:
        ld a,(sdq_bmax)         ; no line has a span: none
        ld hl,sdq_amin
        cp (hl)
        ret c
        ld a,(sd_y0)            ; the cell row on the screen
        ld b,a
        ld a,(sdq_r)
        add a,b
        ld b,a                  ; its top line
        and $38
        rlca
        rlca
        ld c,a
        ld a,b
        and $C0
        rrca
        rrca
        rrca
        ld hl,scr_hi
        add a,(hl)
        ld h,a
        ld l,c
        ld (sdq_pix),hl         ; its first pixel byte
        ld a,b
        and $C0
        rlca
        rlca
        add a,$18
        ld hl,scr_hi
        add a,(hl)
        ld h,a
        ld l,c
        ld (sdq_atr),hl         ; its first attribute
        ld hl,sdq_v             ; every line has a span?
        ld a,$FF
        ld c,8
.v:     and (hl)
        inc l
        dec c
        jr nz,.v
        ld (sdq_all),a
        ld a,(sdq_amax)         ; whole: fc0 = (amax + 7) / 8 .. fe - 1,
        add a,7                 ; fe = (bmin + 1) / 8 (not all: fc0 >= 1,
        rra                     ; fe <= 31)
        srl a
        srl a
        ld b,a
        ld a,(sdq_bmin)
        add a,1
        rra
        srl a
        srl a
        ld c,a
        ld a,(sdq_all)
        inc a
        jr z,.f1
        ld a,b
        or a
        jr nz,$+3
        inc b
        ld a,c
        cp 32
        jr nz,$+3
        dec c
.f1:    ld a,b
        ld (sdq_f0),a
        ld a,c
        ld (sdq_fe),a
        ld hl,sdq_f0
        sub (hl)
        jr z,.e
        jr c,.e
        ld b,a
        ld a,(sdq_all)
        inc a
        jr nz,.part
        ld a,(sdq_f0)
        ld hl,(sdq_atr)
        add a,l
        ld l,a
        ld a,(sd_cat)
        call sd2_fill
        jr .e
.part:  ld hl,sdq_v             ; else each of them gets its lines
        ld de,sdq_m
        ld c,8
.pm:    ld a,(hl)
        ld (de),a
        inc l
        inc e
        dec c
        jr nz,.pm
        ld a,(sdq_f0)
        ld c,a
.pc:    push bc
        call sd3_merge
        pop bc
        inc c
        djnz .pc
.e:     ld a,(sdq_bmax)         ; in part: amin / 8 .. bmax / 8
        rrca
        rrca
        rrca
        and $1F
        ld (sdq_ch),a
        ld a,(sdq_amin)
        rrca
        rrca
        rrca
        and $1F
        ld c,a
.ec:    ld a,(sdq_ch)
        cp c
        ret c
        ld a,c                  ; (skipping the whole ones)
        ld hl,sdq_f0
        cp (hl)
        jr c,.k
        inc l
        cp (hl)
        jr nc,.k
        ld c,(hl)
        jr .ec
.k:     push bc
        call sd3_edge
        pop bc
        inc c
        jr .ec

; sd3_edge (internal): cell C of the cell row, in part: its 8 bytes of
; the polygon (sdq_m), then sd3_merge. Left of fe every line passes the
; cell's right side; from fc0 every line starts before its left (with
; lines without spans, fc0 >= 1 and fe <= 31: their a 255 and b 0 then
; give none on those paths too).
;@ sd3_edge(C=column:u8)
;@   clobbers AF BC DE HL BC'
;@   cost 450..1300
;@   stack 6
;@   internal
sd3_edge:
        ld de,sdq_m
        ld b,8
        ld a,c
        ld hl,sdq_fe
        cp (hl)
        jr c,.left
        dec l
        cp (hl)
        jr nc,.right
        add a,a                 ; both sides: C = the cell's first pixel
        add a,a
        add a,a
        ld c,a
        ld hl,sdq_a
.gl:    ld a,(hl)
        sub c
        jr c,.gf                ; a < its left: all
        cp 8
        jr nc,.gz               ; a beyond its right: none
        push hl
        add a,sd_mask & 255
        ld l,a
        ld a,(hl)
        cpl
        pop hl
        jr .g2
.gf:    ld a,$FF
.g2:    ld (de),a
        set 4,l
        ld a,(hl)               ; b
        res 4,l
        sub c
        jr c,.gz                ; b before its left: none
        cp 7
        jr nc,.gn               ; b at its right or beyond: as it is
        push hl
        add a,sd_mask & 255
        ld l,a
        ld a,(hl)
        scf
        rra
        pop hl
        ex de,hl
        and (hl)
        ld (hl),a
        ex de,hl
        jr .gn
.gz:    xor a
        ld (de),a
.gn:    inc e
        inc l
        djnz .gl
        ld hl,sdq_m             ; none at all: the cell as it was
        xor a
        ld b,8
.go:    or (hl)
        inc l
        djnz .go
        or a
        ret z
        ld a,c
        rrca
        rrca
        rrca
        ld c,a
        jr sd3_merge
.left:  add a,a
        add a,a
        add a,a
        ld c,a
        ld hl,sdq_a
.ll:    ld a,(hl)
        sub c
        jr c,.lf                ; a < its left: all
        cp 8
        jr nc,.lz               ; a beyond its right: none
        push hl
        add a,sd_mask & 255
        ld l,a
        ld a,(hl)
        cpl
        pop hl
        jr .ls
.lf:    ld a,$FF
        jr .ls
.lz:    xor a
.ls:    ld (de),a
        inc e
        inc l
        djnz .ll
        jr .back
.right: add a,a
        add a,a
        add a,a
        ld c,a
        ld hl,sdq_b
.rl:    ld a,(hl)
        sub c
        jr c,.rz                ; b before its left: none
        cp 7
        jr nc,.rf               ; b at its right or beyond: all
        push hl
        add a,sd_mask & 255
        ld l,a
        ld a,(hl)
        scf
        rra
        pop hl
        jr .rs
.rf:    ld a,$FF
        jr .rs
.rz:    xor a
.rs:    ld (de),a
        inc e
        inc l
        djnz .rl
.back:  ld a,c
        rrca
        rrca
        rrca
        ld c,a
; sd3_merge (internal): the polygon's pixels sdq_m into cell C.
;@ sd3_merge(C=column:u8)
;@   clobbers AF BC DE HL BC'
;@   cost 300..5000
;@   stack 4
;@   internal
sd3_merge:
        ld hl,(sdq_pix)
        ld a,l
        add a,c
        ld l,a
        ld (sdq_pp),hl
        ld hl,(sdq_atr)
        ld a,l
        add a,c
        ld l,a
        ld (sdq_ap),hl
        ld a,(hl)
        ld b,a                  ; the old attribute
        and 7
        ld e,a                  ; its ink
        ld a,b
        rrca
        rrca
        rrca
        and 7
        ld d,a                  ; its paper
        cp e
        jr z,.one               ; one colour: the paper behind
        ld a,(sd_cat)
        and 7
        cp e
        jr z,.ink               ; the polygon's is the ink: add to it
        cp d
        jr z,.pap               ; the paper: take from the ink
        push de                 ; three: B = the polygon's pixels,
        ld hl,(sdq_pp)          ; C = the old ink's left
        ld de,sdq_m
        ld bc,0
.t1:    ld a,(de)
        call .pop
        add a,b
        ld b,a
        ld a,(de)
        cpl
        and (hl)
        call .pop
        add a,c
        ld c,a
        inc h
        inc e
        ld a,e
        cp $18                  ; (sdq_m + 8: SD_VARS is a page)
        jr nz,.t1
        pop de
        ld a,64                 ; the old paper's: 64 - B - C
        sub b
        sub c
        cp b
        jr c,.k1
        jr z,.k1
        ld a,b
        cp c
        ret c                   ; the polygon's the least: as it was
.k1:    ld a,64
        sub b
        sub c
        cp c
        jr nc,.one              ; the old ink's the least: paper the paper
        ld d,e                  ; else paper the old ink
.one:   ld a,d                  ; BRIGHT, paper D, ink the polygon's
        rlca
        rlca
        rlca
        ld d,a
        ld a,(sd_cat)
        and $47
        or d
        ld hl,(sdq_ap)
        ld (hl),a
        ld hl,(sdq_pp)          ; the pixels: the polygon's
        ld de,sdq_m
        rept 7
        ld a,(de)
        ld (hl),a
        inc e
        inc h
        endr
        ld a,(de)
        ld (hl),a
        ret
.ink:   call .br
.i1:    ld a,(de)
        or (hl)
        ld (hl),a
        inc e
        inc h
        djnz .i1
        ret
.pap:   call .br
.p1:    ld a,(de)
        cpl
        and (hl)
        ld (hl),a
        inc e
        inc h
        djnz .p1
        ret
; .br: the attribute B with the polygon's BRIGHT; HL = the pixels,
; DE = sdq_m, B = 8
.br:    ld a,b
        and $3F
        ld b,a
        ld a,(sd_cat)
        and $40
        or b
        ld hl,(sdq_ap)
        ld (hl),a
        ld hl,(sdq_pp)
        ld de,sdq_m
        ld b,8
        ret
; .pop: A = its bits (none and all at once; else by halves of the
; byte, in BC': BC, DE and HL kept)
.pop:   or a
        ret z
        inc a
        jr z,.p8
        dec a
        exx
        ld c,a                  ; x - (x >> 1 & $55): the pairs' counts
        rrca
        and $55
        ld b,a
        ld a,c
        sub b
        ld c,a                  ; the nibbles'
        and $33
        ld b,a
        ld a,c
        rrca
        rrca
        and $33
        add a,b
        ld c,a                  ; the two nibbles'
        rrca
        rrca
        rrca
        rrca
        add a,c
        and $0F
        exx
        ret
.p8:    ld a,8
        ret

; sd2_fill (internal): B bytes (1-32) of A from HL, within a page, by a
; jump into a run of LD (HL),A / INC L (11 T a byte; B and C kept).
;@ sd2_fill(HL=dest:ptr, B=count:u8, A=byte:u8)
;@   clobbers F DE HL
;@   cost 110 + 11 per byte
;@   stack 2
;@   internal
sd2_fill:
        push af                 ; (A on the stack's top byte)
        ex de,hl
        ld a,b
        add a,a
        ld l,a
        ld a,.end & 255         ; HL = .end - 2 B
        sub l
        ld l,a
        ld a,.end / 256
        sbc a,0
        ld h,a
        ex (sp),hl              ; the run's entry on the stack, H = A
        ld a,h
        ex de,hl
        ret
        rept 32
        ld (hl),a
        inc l
        endr
.end:   ret

sdc_sky     equ SD_VARS+$18     ; sd_cells: the attributes, roll's sign,
sdc_gnd     equ SD_VARS+$19     ; the crossed cells, the cell rows, the
sdc_edge    equ SD_VARS+$1A     ; column
sdc_sg      equ SD_VARS+$1B
sdc_ks      equ SD_VARS+$1C
sdc_kg      equ SD_VARS+$1D
sdc_nk      equ SD_VARS+$1E
sdc_col     equ SD_VARS+$1F
sdc_tab     equ SD_VARS+$20     ; 9 (first row, mask) pairs
sdc_d       equ SD_VARS+$32     ; D'0
sdc_j       equ SD_VARS+$42     ; columns left, crossed cells left
sdc_ne      equ SD_VARS+$43
sdc_y       equ SD_VARS+$44     ; Y (3 bytes), its step, the top cell row
sdc_s       equ SD_VARS+$47
sdc_r0      equ SD_VARS+$49
sdc_at      equ SD_VARS+$4E     ; |tan|, the column's top attribute
sdc_ap      equ SD_VARS+$50
sd_cat      equ SD_VARS+$6D     ; sd_cpoly's attribute; (after sd2_poly:
sdq_m       equ SD_VARS+$10     ; its scratch is free) a cell's 8 bytes,
sdq_amin    equ SD_VARS+$18     ; the cell row's least and most a, b
sdq_amax    equ SD_VARS+$19
sdq_bmin    equ SD_VARS+$1A
sdq_bmax    equ SD_VARS+$1B
sdq_f0      equ SD_VARS+$1C     ; its whole cells fc0..fe - 1
sdq_fe      equ SD_VARS+$1D
sdq_ch      equ SD_VARS+$1E     ; its last cell, its first row
sdq_r       equ SD_VARS+$1F
sdq_a       equ SD_VARS+$20     ; 8 lines' a, b and v (each 8; the
sdq_b       equ SD_VARS+$30     ; addresses' bits 3 and 4 pick them)
sdq_v       equ SD_VARS+$38
sdq_all     equ SD_VARS+$43     ; $FF: every line has a span
sdq_lt      equ SD_VARS+$40     ; the view's left and right (px), the row
sdq_rt      equ SD_VARS+$41     ; after the polygon's last
sdq_end     equ SD_VARS+$42
sdq_pix     equ SD_VARS+$44     ; the cell row's pixels and attributes
sdq_atr     equ SD_VARS+$46     ; (column 0), the cell's
sdq_pp      equ SD_VARS+$48
sdq_ap      equ SD_VARS+$4A
        assert (sdq_m & 255) == $10
