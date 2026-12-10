; =====================================================================
; Ferrite Game Kit - the solid view (sd_): a banked horizon with
; ground bands, filled convex polygons, ground polygons, ground dots
; and row marks, for flight simulators and anything with a horizon
; (docs/kit/FLIGHT.md section 4.3).
;
;       call mx_init            ; sines (sd_init's tables use them)
;       call gx_init
;       call sd_init            ; the roll tables (about 400,000 T, once)
;       ld hl,view              ; db 0, 0, 32, 128: columns 0-31, rows 0-127
;       call sd_view
;       ld hl,patterns          ; 16 patterns x 8 rows
;       call sd_patterns
;   loop:
;       call fr_begin           ; (128K: the hidden screen)
;       ld hl,horizon           ; a sd_hz: roll, offset, patterns, bands
;       call sd_horizon         ; only the rows that changed on this screen
;       ld hl,poly
;       call sd_poly            ; a runway, an island: marks its rows
;       ...
;
; The view is a box of whole byte columns (an even number) and rows,
; one attribute: set pixels are ink, clear ones paper; everything is
; dither patterns. The horizon line goes through the point `cy` (1/16
; px) below the view's centre at the angle `roll` (256 a turn; the
; right side up for roll > 0, as the world looks when the aircraft
; banks right). Ground bands are lines parallel to it, each a distance
; (px, perpendicular) below it, each with its own pattern beyond it.
;
; Row skipping. sd_horizon works out each row's content first (one
; pattern, or up to three splits), then writes only the rows whose
; content differs from what this screen shows (both 128K screens are
; tracked). Rows something else drew on (polygons, dots, lines) must be
; marked (sd_mark; sd_poly and sd_dots mark their own) so that the next
; pass on that screen draws them again.
;
; Writing. Rows go by PUSH, right to left, in descending address order,
; with interrupts on. An interrupt may write below SP: only into bytes
; not yet written, or into the row that comes next in that order, which
; is then drawn again whatever it shows; the 32 bytes below the view's
; lowest row are kept and put back if an interrupt came while it was
; written (ISR stack at most 30 bytes).
;
; Exact model: ferrite_games::flight_kit::solid (equal byte for byte, tests
; flight_kit.rs).
;
;@ module solid uses core maths pixel
;@ reserve SD_VARS 256 page fast
;@ reserve SD_ROWS 2048 page fast
;@ reserve SD_TRIG 512 page fast
;   SD_VARS  variables; +$70 masks; +$80 the patterns, [row & 7][p]
;   SD_ROWS  per row (128 each): +$000 content (pattern, or $80 + splits),
;            +$080 the right end's byte; +$100 screen 0 shows, +$180 the
;            row end's high byte (by order); +$200/$300/$400 splits 1-3
;            (x, then +$80 the byte left of it); +$500 the rows in
;            address order, +$580 their end's low byte; +$600 screen 1;
;            +$700 per row $80 + (y & 7) * 16 (the patterns' row)
;   SD_TRIG  1/sin and cos/sin of roll 0-64 (8.8), +0 and +256 (words)
;@ struct sd_hz 17
;@   field roll:u8 @0
;@   field cy:i16 @1
;@   field flags:u8 @3
;@   field sky:u8 @4
;@   field ground:u8 @5
;@   field nbands:u8 @6
;@   field bands:u8[10] @7
;@ const SD_ALL 2
;@ struct sd_shape 34
;@   field n:u8 @0
;@   field pattern:u8 @1
;@   field xy:i16[16] @2
; sd_hz: cy is the horizon's distance below the view's centre in 1/16
; px (perpendicular to it; within +-480 px), flags SD_ALL draws every
; row this time (after the patterns changed), bands are (distance px,
; pattern) pairs, nearest last (ascending distances), at most 5.
; sd_shape (sd_poly's polygon): n 3-8 vertices (screen x, y as i16, any order round), a
; convex polygon filled with the pattern; clipped to the view.
; =====================================================================

SD_ALL      equ 2
SDR_DSIG    equ SD_ROWS/256         ; row content; +$80 the right end's byte
SDR_SIG0    equ SD_ROWS/256+1       ; screen 0 shows; +$80 end high byte (order)
SDR_X1      equ SD_ROWS/256+2       ; splits 1-3: x, +$80 byte left of it
SDR_ORD     equ SD_ROWS/256+5       ; rows in address order; +$80 end low byte
SDR_SIG1    equ SD_ROWS/256+6       ; screen 1 shows
SDR_RY      equ SD_ROWS/256+7       ; per row: $80 + ((y0 + r) & 7) * 16

;@ var sd_c0:u8
;@ var sd_y0:u8
;@ var sd_nc:u8
;@ var sd_nr:u8
;@ var sd_base:u8
;@ var sd_written:u8
sd_c0       equ SD_VARS+$00     ; the view: first column, top row,
sd_y0       equ SD_VARS+$01     ; columns, rows
sd_nc       equ SD_VARS+$02
sd_nr       equ SD_VARS+$03
sd_w1       equ SD_VARS+$04     ; width - 1 in pixels
sd_base     equ SD_VARS+$05     ; 0: draw where scr_hi says; else a buffer's high byte
sd_written  equ SD_VARS+$06     ; rows the last sd_horizon wrote
sd_nb       equ SD_VARS+$07     ; boundaries (bands + 1)
sd_sp       equ SD_VARS+$08     ; SP while writing rows
sd_rs       equ SD_VARS+$0A     ; the row being written: its start (the view's left)
sd_sgn      equ SD_VARS+$0C     ; 1: sin(roll) < 0
sd_lo       equ SD_VARS+$0D     ; boundaries beyond at the left end, the right end
sd_hi       equ SD_VARS+$0E
sd_r        equ SD_VARS+$0F     ; the row (0 = the view's top)
sd_reg      equ SD_VARS+$10     ; 7 region patterns: sky, ground, bands
sd_b        equ SD_VARS+$18     ; 6 boundaries' distances (px)
sd_tl       equ SD_VARS+$20     ; 6 left thresholds (i16)
sd_tr       equ SD_VARS+$2C     ; 6 right thresholds (i16)
sd_dk       equ SD_VARS+$38     ; 6 |D| (i16): a boundary's x from the horizon's
sd_w        equ SD_VARS+$44     ; the horizon's x (signed by sd_sgn), 16.8: 3 bytes
sd_step     equ SD_VARS+$47     ; its step a row, 3 bytes
sd_csc      equ SD_VARS+$4A     ; 1/sin, cos/sin of the roll (8.8)
sd_cot      equ SD_VARS+$4C
sd_t        equ SD_VARS+$4E     ; scratch (4 bytes)
sd_col      equ SD_VARS+$52     ; the writer: bytes still to write, splits
sd_ns       equ SD_VARS+$53
sd_cur      equ SD_VARS+$54     ; the current byte
sd_scr      equ SD_VARS+$55     ; this pass's screen-shows page
sd_dl       equ SD_VARS+$56     ; this pass's base - $40
sd_mask     equ SD_VARS+$70     ; 8 masks: the left pixels of a byte
SD_PAT      equ SD_VARS+$80     ; patterns: +(row & 7) * 16 + p

; ---------------------------------------------------------------------
; sd_init: the roll tables (from mx_sin14: mx_init first), the masks,
; a view of the whole top two thirds, all patterns clear. About 400,000 T.
;@ sd_init()
;@   clobbers AF BC DE HL BC' HL' IX IY
;@   stack 12
; ---------------------------------------------------------------------
sd_init:
        ld iy,SD_TRIG+2         ; q = 1..64: 1/sin here, cos/sin at +256
        ld ix,SD_TRIG+256+2
        ld c,1
.t:     push bc
        ld a,c
        call mx_sin14
        push hl                 ; sin14
        ld a,c
        call mx_cos14
        ld d,0                  ; DEHL = cos14 << 8 (cos >= 0 here)
        ld e,h
        ld h,l
        ld l,0
        pop bc
        push bc
        call mx_div32_16
        ld (ix+0),l             ; cot
        ld (ix+1),h
        pop bc
        ld de,$0040             ; 2^22 / sin14 = 256 / sin
        ld hl,0
        call mx_div32_16
        ld (iy+0),l
        ld (iy+1),h
        pop bc
        inc ix
        inc ix
        inc iy
        inc iy
        inc c
        ld a,c
        cp 65
        jr nz,.t
        ld hl,sd_mask           ; masks: $00 $80 $C0 ... $FE
        xor a
        ld b,8
.m:     ld (hl),a
        inc l
        scf
        rra
        djnz .m
        ld hl,SD_PAT
        ld b,128
.p:     ld (hl),0
        inc l
        djnz .p
        xor a
        ld (sd_base),a
        ld hl,sd_view0
        ; (on into sd_view)

; ---------------------------------------------------------------------
; sd_view: HL = the view (first column, top row, columns, rows): an even
; number of columns, at most 128 rows, within the screen. Every row is
; drawn at the next pass on each screen.
;@ sd_view(HL=box:ptr)
;@   clobbers AF BC DE HL
;@   cost 9000..16000
;@   requires columns even, 2 <= columns, 1 <= rows <= 128, column + columns <= 32, row + rows <= 192
; ---------------------------------------------------------------------
sd_view:
        ld de,sd_c0
        ld bc,4
        ldir
        ld a,(sd_nc)
        add a,a
        add a,a
        add a,a
        dec a
        ld (sd_w1),a
        ld a,(sd_nc)            ; the run for a whole row: PUSHEND - columns / 2
        rrca
        ld e,a
        ld d,0
        ld hl,sd_pushend
        or a
        sbc hl,de
        ld (sd2_pass.pe+1),hl
        ld a,(sd_nc)
        rrca
        dec a
        ld (sd_nh1),a
        ld hl,SDR_RY*256        ; RY[r] = $80 + ((y0 + r) & 7) * 16
        ld a,(sd_y0)
        ld c,a
.ry:    ld a,c
        and 7
        add a,a
        add a,a
        add a,a
        add a,a
        or $80
        ld (hl),a
        inc c
        inc l
        bit 7,l
        jr z,.ry
        ; the rows in descending address order: thirds 2..0, lines 7..0,
        ; character rows 7..0; those in the view, as r = y - y0
        ld hl,SDR_ORD*256
        ld c,191                ; C = the candidate (third, line, char row)
.o:     ld a,c                  ; y = third * 64 + char row * 8 + line
        and $C0                 ; C = third:2 line:3 char:3
        ld b,a
        ld a,c
        and 7
        add a,a
        add a,a
        add a,a
        or b
        ld b,a
        ld a,c
        rrca
        rrca
        rrca
        and 7
        or b                    ; A = y
        ld b,a
        ld a,(sd_y0)
        ld e,a
        ld a,b
        sub e                   ; r = y - y0
        jr c,.no
        ld e,a
        ld a,(sd_nr)
        dec a
        cp e
        jr c,.no
        ld (hl),e               ; ORD[i] = r
        push hl
        ld a,b                  ; the end: row start + c0 + nc
        ld l,a
        ld h,GX_TAB/256
        ld e,(hl)               ; low
        inc h
        ld d,(hl)               ; high (screen 0)
        ld a,(sd_c0)
        ld l,a
        ld a,(sd_nc)
        add a,l
        add a,e
        ld e,a
        jr nc,$+3
        inc d
        pop hl
        set 7,l
        ld (hl),e               ; ADL[i]
        ld h,SDR_SIG0
        ld (hl),d               ; ADH[i]
        ld h,SDR_ORD
        res 7,l
        inc l
.no:    ld a,c
        sub 1
        ld c,a
        jr nc,.o
        ; (on into sd_dirty)

; ---------------------------------------------------------------------
; sd_dirty: every row of the view is drawn again at the next pass on
; each screen.
;@ sd_dirty()
;@   clobbers AF B HL
;@   cost 2850
; ---------------------------------------------------------------------
sd_dirty:
        ld hl,SDR_SIG0*256
        ld b,128
.d:     ld (hl),$FE
        inc h
        inc h
        inc h
        inc h
        inc h
        ld (hl),$FE             ; (SDR_SIG1 = SDR_SIG0 + 5)
        dec h
        dec h
        dec h
        dec h
        dec h
        inc l
        djnz .d
        ret

sd_view0:   db 0, 0, 32, 128

; ---------------------------------------------------------------------
; sd_patterns: HL = 16 patterns of 8 bytes (rows 0-7 each). Call
; sd_dirty afterwards if a pattern on the screens changed.
;@ sd_patterns(HL=pats:ptr)
;@   clobbers AF BC DE HL
;@   cost 3000..3600
; ---------------------------------------------------------------------
sd_patterns:
        ld de,SD_PAT
        ld c,16
.p:     ld b,8
        push de
.r:     ld a,(hl)
        ld (de),a
        inc hl
        ld a,e
        add a,16
        ld e,a
        djnz .r
        pop de
        inc e
        dec c
        jr nz,.p
        ret

; ---------------------------------------------------------------------
; sd_mark: rows A to E (screen rows, inclusive; clipped to the view)
; are drawn again at the next pass on the screen being drawn.
;@ sd_mark(A=y0:u8, E=y1:u8)
;@   clobbers AF BC DE HL
;@   cost 120..2100
; ---------------------------------------------------------------------
sd_mark:
        ld hl,sd_y0
        sub (hl)                ; r0 = y0 - top
        jr nc,.a
        xor a
.a:     ld d,a
        ld a,e
        sub (hl)
        ret c                   ; ends above the view
        ld e,a
        ld a,(sd_nr)
        dec a
        cp e
        jr nc,.b
        ld e,a                  ; clip to the last row
.b:     ld a,e
        sub d
        ret c                   ; starts below the view
        inc a
        ld b,a
        call sd2_scr            ; H = this screen's page
        ld l,d
.m:     ld (hl),$FE
        inc l
        djnz .m
        ret

; sd2_scr (internal): H = the shows-page of the screen being drawn, A =
; the base's high byte.
;@ sd2_scr() -> H=page:u8, A=base:u8
;@   clobbers F
;@   cost 60..80
;@   internal
sd2_scr:
        ld a,(sd_base)
        or a
        jr nz,.b
        ld a,(scr_hi)
.b:     cp $C0
        ld h,SDR_SIG1
        ret z
        ld h,SDR_SIG0
        ret

; ---------------------------------------------------------------------
; sd_horizon: HL = a sd_hz. Works out every row's content (one pattern
; or up to three splits: more boundaries in a row than that show the
; third split's pattern to the left end), then writes the rows that
; differ from what this screen shows, and the rows with splits.
; sd_written = the rows written.
;@ sd_horizon(HL=hz:ptr<sd_hz>)
;@   clobbers AF AF' BC DE HL BC' DE' HL' IX IY
;@   cost 9000..70000
;@   stack 10
;@   requires interrupts on or off; the view set (sd_view)
; ---------------------------------------------------------------------
sd_horizon:
        push hl
        pop iy
        ld a,(iy+6)             ; boundaries: the horizon + bands
        cp 6
        jr c,$+4
        ld a,5
        inc a
        ld (sd_nb),a
        ld b,a                  ; regions: sky, ground, bands
        ld a,(iy+4)
        ld (sd_reg),a
        ld a,(iy+5)
        ld (sd_reg+1),a
        ld de,sd_reg+2
        ld hl,sd_b
        ld (hl),0               ; B0 = 0: the horizon
        inc l
        push iy
.bn:    dec b
        jr z,.bd
        ld a,(iy+7)             ; distance
        ld (hl),a
        inc l
        ld a,(iy+8)             ; pattern
        ld (de),a
        inc e
        inc iy
        inc iy
        jr .bn
.bd:    pop iy
        bit 1,(iy+3)            ; SD_ALL: this screen draws every row
        jr z,.cl
        call sd2_scr
        ld l,0
        ld b,128
.al:    ld (hl),$FE
        inc l
        djnz .al
.cl:    ld e,(iy+1)             ; cy, clamped to +-480 px
        ld d,(iy+2)
        ld hl,7680
        or a
        sbc hl,de
        jp p,.c1
        ld de,7680
.c1:    ld hl,-7680
        or a
        sbc hl,de
        jp m,.c2
        ld de,-7680
.c2:    ld a,(iy+0)             ; the roll
        or a
        jp z,sd1_level
        cp 128
        jp z,sd1_level
        call sd1_bank
        jp sd2_pass

; ---------------------------------------------------------------------
; sd1_level (internal): A = roll 0 or 128, DE = cy (1/16 px, clamped).
; Every row has one pattern: the rows are filled by ranges. Roll 0: row
; r is beyond boundary k when r >= t + B_k (t = nr/2 + ceil(cy)); roll
; 128 when r <= t - B_k (t = nr/2 - ceil(cy)).
;@ sd1_level(A=roll:u8, DE=cy:i16)
;@   clobbers AF AF' BC DE HL IX IY
;@   cost 2500..4500
;@   stack 4
;@   internal
sd1_level:
        ex af,af'
        ld hl,15                ; ceil(cy / 16)
        add hl,de
        sra h
        rr l
        sra h
        rr l
        sra h
        rr l
        sra h
        rr l
        ld a,(sd_nr)
        srl a
        ld e,a
        ld d,0
        ex af,af'
        ld ix,sd_reg
        ld iy,sd_b
        or a
        jr nz,.inv
        add hl,de               ; t
        ld (sd_t),hl
        ld hl,SDR_DSIG*256      ; L = the next row to fill
        ld a,(sd_nb)
        ld c,a
.lk:    push hl
        ld e,(iy+0)
        ld d,0
        ld hl,(sd_t)
        add hl,de               ; t + B
        ld a,(sd_nr)
        bit 7,h
        jr z,.l1
        xor a                   ; negative: from row 0
        jr .l3
.l1:    inc h
        dec h
        jr nz,.l3               ; beyond 255: never (nr)
        cp l
        jr c,.l3                ; beyond the view: nr
        ld a,l
.l3:    pop hl                  ; rows L .. A-1: region IX
        call .fill
        inc ix
        inc iy
        dec c
        jr nz,.lk
        ld a,(sd_nr)
        call .fill
        jp sd2_pass
.inv:   ex de,hl                ; t = nr/2 - ceil(cy)
        or a
        sbc hl,de
        ld (sd_t),hl
        ld a,(sd_nr)
        ld (sd_t+2),a           ; p: rows 0 .. p-1 not yet filled
        ld a,(sd_nb)
        ld c,a
.ik:    ld e,(iy+0)
        ld d,0
        ld hl,(sd_t)
        or a
        sbc hl,de               ; t - B: rows <= it are beyond
        xor a
        bit 7,h
        jr nz,.i3               ; negative: none (from row 0... tgt 0)
        ld a,(sd_nr)
        inc h
        dec h
        jr nz,.i3               ; beyond 255: all
        cp l
        jr c,.i3
        jr z,.i3
        ld a,l
        inc a                   ; tgt = t - B + 1
.i3:    ld hl,sd_t+2            ; rows tgt .. p-1: region IX; p = min(p, tgt)
        cp (hl)
        jr nc,.i4
        ld b,a
        ld a,(hl)
        ld (hl),b
        ld l,b
        ld h,SDR_DSIG
        call .fill
.i4:    inc ix
        inc iy
        dec c
        jr nz,.ik
        ld a,(sd_t+2)
        ld hl,SDR_DSIG*256
        call .fill
        jp sd2_pass
; .fill: rows L .. A-1 get region IX's pattern (none if A <= L)
.fill:  sub l
        ret z
        ret c
        ld b,a
        ld a,(ix+0)
        and 15
.f:     ld (hl),a
        inc l
        djnz .f
        ret

; ---------------------------------------------------------------------
; sd1_bank (internal): A = the roll (not 0 or 128), DE = cy. The
; horizon's x at row r (16.8, from the view's left) is x(r) = W/2 +
; cy csc + (nr/2) cot - r cot; boundary k's is x(r) + B_k csc. Kept as
; w = x signed by sin, with thresholds on w's integer part for the
; boundaries beyond at the left end (lo) and at the right end (hi). The
; integer parts are kept biased by $8000 (unsigned compares); one
; compare a row finds the next change of either count.
;@ sd1_bank(A=roll:u8, DE=cy:i16)
;@   clobbers AF AF' BC DE HL BC' DE' HL' IX IY
;@   cost 5000..8000 + 110..700 per row
;@   stack 8
;@   internal
sd1_bank:
        ld (sd_t),de            ; cy
        ld c,a
        and 63
        ld b,a                  ; q
        ld a,c
        and $40                 ; quadrants 1 and 3: 64 - q
        ld a,b
        jr z,.q
        ld a,64
        sub b
.q:     add a,a
        ld l,a
        ld h,SD_TRIG/256
        ld e,(hl)               ; |csc|
        inc l
        ld d,(hl)
        inc h
        ld b,(hl)               ; |cot|
        dec l
        ld l,(hl)
        ld h,b
        ld a,c                  ; csc < 0 in quadrants 2, 3
        rlca
        and 1
        ld (sd_sgn),a
        ld a,c                  ; cot < 0 in quadrants 1 and 3
        and $40
        jr z,.cp
        xor a
        sub l
        ld l,a
        sbc a,a
        sub h
        ld h,a
.cp:    ld (sd_cot),hl
        ld (sd_csc),de          ; (magnitude)
        ; |D_k| = B_k |csc| (integer part, at most 32000); thresholds
        ; T + 1, biased: TL = 1 - |D|, TR = TL + (W-1) (sin > 0) or - (W-1)
        ld a,(sd_nb)
        ld b,a
        ld ix,sd_b
        ld iy,sd_tl
.dk:    push bc
        ld bc,(sd_csc)
        ld a,(ix+0)
        call mx_mul16x8u        ; A:HL
        ld l,h
        ld h,a                  ; integer part
        ld a,h
        cp $7D
        jr c,.dk1
        ld hl,32000
.dk1:   ld (iy+sd_dk-sd_tl),l
        ld (iy+sd_dk-sd_tl+1),h
        ex de,hl
        ld hl,$8001             ; (1 - |D|) ^ $8000
        or a
        sbc hl,de
        ld (iy+0),l
        ld (iy+1),h
        ld a,(sd_w1)
        ld e,a
        ld d,0
        ld a,(sd_sgn)
        or a
        jr z,.tr
        or a
        sbc hl,de
        jr .tr1
.tr:    add hl,de
.tr1:   ld (iy+sd_tr-sd_tl),l
        ld (iy+sd_tr-sd_tl+1),h
        inc ix
        inc iy
        inc iy
        pop bc
        djnz .dk
        ; x(0) = W/2 + cy csc / 16 + (nr/2) cot, 16.8 in C:HL (C top)
        ld hl,(sd_t)            ; |cy|, the product's sign in B'
        ld a,(sd_sgn)
        bit 7,h
        jr z,.y1
        xor 1
        ex de,hl
        ld hl,0
        or a
        sbc hl,de
.y1:    exx
        ld b,a
        exx
        ld de,(sd_csc)
        call mx_mul16           ; DEHL = |cy| |csc| (1/4096 px)
        ld b,4                  ; >> 4: 1/256 px in E:H:L
.sh:    srl d
        rr e
        rr h
        rr l
        djnz .sh
        ld c,e
        exx
        ld a,b
        exx
        or a
        call nz,sd2_neg24       ; C:HL signed
        push bc
        push hl
        ld hl,(sd_cot)          ; (nr/2) |cot|, signed by cot
        ld a,h
        push af
        bit 7,h
        jr z,.n1
        ex de,hl
        ld hl,0
        or a
        sbc hl,de
.n1:    ld b,h
        ld c,l
        ld a,(sd_nr)
        srl a
        call mx_mul16x8u        ; A:HL
        ld c,a
        pop af
        rlca
        call c,sd2_neg24
        pop de                  ; + the cy term
        add hl,de
        pop de
        ld a,c
        adc a,e
        ld c,a
        ld a,(sd_nc)            ; + W/2 = nc * 4 px
        add a,a
        add a,a
        add a,h
        ld h,a
        ld a,c
        adc a,0
        ld c,a
        ; w = x signed by sin; step = -cot signed by sin
        ld a,(sd_sgn)
        or a
        call nz,sd2_neg24
        ld a,l
        ld (sd_w),a             ; frac
        ld l,h
        ld a,c
        xor $80
        ld h,a
        ld (sd_w+1),hl          ; integer part, biased
        ld hl,(sd_cot)
        ld a,h
        add a,a
        sbc a,a
        ld c,a                  ; C:HL = cot, 24 bits
        ld a,(sd_sgn)
        or a
        call z,sd2_neg24        ; -cot when sin > 0
        ld a,l
        ld (sd_step),a
        ld l,h
        ld h,c
        ld (sd_step+1),hl
        ; the first row's counts: leading k with w <= T[k] (w < T+1)
        ld hl,sd_tl
        call .count
        ld (sd_lo),a
        ld hl,sd_tr
        call .count
        ld (sd_hi),a
        ld a,(sd_step+2)        ; the direction: counts rise (w falls) or fall
        rlca
        ld a,$38                ; JR C: an event when w < M (rising)
        jr c,.dir
        ld a,$30                ; JR NC: when w >= M (falling)
.dir:   ld (.ev),a
        ld a,0
        rla
        ld (sd_rise),a
        ld a,(sd_sgn)           ; CPL for sin < 0, else NOP
        neg
        and $2F
        ld (.cpl),a
        call .next              ; M and the row's state
        ; the rows: alternate set HL' = w (biased), B' its fraction,
        ; C' the step's fraction; main L = r
        ld a,(sd_step)
        ld c,a
        ld a,(sd_w)
        ld b,a
        ld hl,(sd_w+1)
        exx
        ld hl,SDR_DSIG*256
.row:   exx
        ld de,(sd_m)
        or a
        sbc hl,de
        add hl,de
.ev:    jr c,.evt               ; (JR C or JR NC: patched)
.go:    exx
        ld a,(sd_mix)
        or a
        jr nz,.mx
        ld a,(sd_u)
        ld (hl),a               ; one pattern
.adv:   exx
        ld a,b                  ; w += step
        add a,c
        ld b,a
        ld de,(sd_step+1)
        adc hl,de
        exx
        inc l
        ld a,(sd_nr)
        cp l
        jr nz,.row
        ret
.mx:    ld a,(sd_one)           ; one boundary crosses the row: inline
        or a
        jr z,.mxg
        exx
        ld a,l                  ; w's low byte (sin < 0: complemented)
        exx
.cpl:   nop                     ; (patched: CPL when sin < 0)
        ld b,a
        ld a,(sd_xc)
        add a,b                 ; x
        ld (hl),$81             ; content: one split
        ld e,l
        ld d,SDR_X1
        ld (de),a               ; its x
        ld d,SDR_RY
        ld a,(de)
        ld b,a
        ld a,(sd_pl)
        or b
        ld c,a
        ld b,SD_VARS/256
        ld a,(bc)               ; the left pattern's byte
        set 7,e
        ld d,SDR_X1
        ld (de),a
        res 7,e
        ld d,SDR_RY
        ld a,(de)
        ld b,a
        ld a,(sd_prt)
        or b
        ld c,a
        ld b,SD_VARS/256
        ld a,(bc)               ; the right end's byte
        set 7,e
        ld d,SDR_DSIG
        ld (de),a
        jr .adv
.mxg:   exx
        ld (sd_w+1),hl
        exx
        push hl
        ld a,l
        ld (sd_r),a
        call sd1_split
        pop hl
        jr .adv
.evt:   ld (sd_w+1),hl          ; a count changes: walk them, then M again
        exx
        push hl
        ld a,(sd_rise)
        or a
        jr z,.ef
        ld hl,sd_lo
        ld de,sd_tl
        call .rise
        ld hl,sd_hi
        ld de,sd_tr
        call .rise
        jr .en
.ef:    ld hl,sd_lo
        ld de,sd_tl
        call .fall
        ld hl,sd_hi
        ld de,sd_tr
        call .fall
.en:    call .next
        pop hl
        exx
        ld hl,(sd_w+1)
        jp .go
; .next: M, the threshold of the nearest change, and the row's state
; (sd_mix: the counts differ; sd_u: the pattern when they agree)
.next:  ld a,(sd_rise)
        or a
        jr z,.nf
        ld hl,sd_tl             ; rising: M = max(TL[lo], TR[hi]), 0 if none
        ld a,(sd_lo)
        call .th
        push de
        ld hl,sd_tr
        ld a,(sd_hi)
        call .th
        pop hl
        or a
        sbc hl,de
        add hl,de
        jr nc,.nm
        ex de,hl                ; HL = the larger
.nm:    ld (sd_m),hl
        jr .st
.nf:    ld hl,sd_tl-2           ; falling: M = min(TL[lo-1], TR[hi-1]), $FFFF if none
        ld a,(sd_lo)
        call .thf
        push de
        ld hl,sd_tr-2
        ld a,(sd_hi)
        call .thf
        pop hl
        or a
        sbc hl,de
        add hl,de
        jr c,.nm
        ex de,hl                ; HL = the smaller
        jr .nm
.st:    ld a,(sd_lo)
        ld c,a
        ld a,(sd_hi)
        sub c
        ld (sd_mix),a
        ld b,0                  ; one split: |hi - lo| = 1
        inc a
        cp 3
        jr nc,.s1
        dec a
        jr z,.s1
        inc b
.s1:    ld a,b
        ld (sd_one),a
        ld a,c
        add a,sd_reg&255
        ld l,a
        ld h,SD_VARS/256
        ld a,(hl)
        and 15
        ld (sd_u),a
        ld (sd_pl),a            ; the left end's pattern (region lo)
        ld a,(sd_hi)
        ld b,a
        add a,sd_reg&255
        ld l,a
        ld a,(hl)
        and 15
        ld (sd_prt),a           ; the right end's (region hi)
        ld a,b                  ; the crossing boundary: min(lo, hi)
        cp c
        jr c,.s2
        ld a,c
.s2:    add a,a
        add a,sd_dk&255
        ld l,a
        ld a,(sd_sgn)
        or a
        ld a,(hl)               ; |D| low
        jr z,.s3
        neg                     ; sin < 0: x = (2 - |D|) + ~w
        add a,2
.s3:    ld (sd_xc),a
        ret
; .th: DE = T[A] (HL = T), 0 if A = nb
.th:    ld de,0
        ld c,a
        ld a,(sd_nb)
        cp c
        ret z
        ld a,c
.tl:    add a,a
        add a,l
        ld l,a
        ld e,(hl)
        inc l
        ld d,(hl)
        ret
; .thf: DE = T[A-1] (HL = T - 2), $FFFF if A = 0
.thf:   ld de,$FFFF
        or a
        ret z
        jr .tl
; .count: A = the leading boundaries k with w < T[k] (HL = T)
.count: ld b,0
.cn:    ld a,(sd_nb)
        cp b
        ld a,b
        ret z
        ld e,(hl)
        inc hl
        ld d,(hl)
        inc hl
        push hl
        call sd2_wlt
        pop hl
        ld a,b
        ret nc
        inc b
        jr .cn
; .fall: HL = &n, DE = T. While n > 0 and w >= T[n-1]: n--
.fall:  ld a,(hl)
        or a
        ret z
        push hl
        push de
        dec a
        add a,a
        add a,e
        ld l,a
        ld h,d
        ld e,(hl)
        inc hl
        ld d,(hl)
        call sd2_wlt
        pop de
        pop hl
        ret c
        dec (hl)
        jr .fall
; .rise: HL = &n, DE = T. While n < nb and w < T[n]: n++
.rise:  ld a,(sd_nb)
        cp (hl)
        ret z
        push hl
        push de
        ld a,(hl)
        add a,a
        add a,e
        ld l,a
        ld h,d
        ld e,(hl)
        inc hl
        ld d,(hl)
        call sd2_wlt
        pop de
        pop hl
        ret nc
        inc (hl)
        jr .rise

sd_m        equ SD_VARS+$5A     ; sd1_bank: the next change's threshold,
sd_mix      equ SD_VARS+$5C     ; the row has splits, its one pattern,
sd_u        equ SD_VARS+$5D     ; the counts rise
sd_rise     equ SD_VARS+$5E
sd_nh1      equ SD_VARS+$5F     ; sd_view: columns / 2 - 1
sd_one      equ SD_VARS+$1F     ; one boundary crosses the row, x's
sd_xc       equ SD_VARS+$0A     ; constant (sd_rs: free in pass 1), the
sd_pl       equ SD_VARS+$17     ; left and right ends' patterns
sd_prt      equ SD_VARS+$1E

; sd2_wlt (internal): Carry if w (biased) < DE (biased): w <= T.
;@ sd2_wlt(DE=t:u16) -> C=lt:bool
;@   clobbers AF HL
;@   cost 50
;@   internal
sd2_wlt:
        ld hl,(sd_w+1)
        or a
        sbc hl,de
        ret

; sd2_neg24 (internal): C:HL = -C:HL.
;@ sd2_neg24(C=hi:u8, HL=lo:u16) -> C=hi:u8, HL=lo:u16
;@   clobbers AF
;@   cost 52
;@   internal
sd2_neg24:
        xor a
        sub l
        ld l,a
        ld a,0
        sbc a,h
        ld h,a
        ld a,0
        sbc a,c
        ld c,a
        ret

; ---------------------------------------------------------------------
; sd1_split (internal): row sd_r with lo <> hi: its splits, right to
; left (at most 3), into the row arrays: x, and the bytes. sin > 0:
; boundaries hi-1 down to lo at x = w + |D|; sin < 0: hi up to lo-1 at
; x = 1 - w - |D| (w's integer part unbiased: only its low byte counts).
;@ sd1_split()
;@   clobbers AF BC DE HL
;@   cost 250..900
;@   internal
sd1_split:
        ld a,(sd_r)
        ld e,a                  ; E = r
        ld a,(sd_hi)
        ld c,a                  ; C = the region at the right end
        call .pat
        ld l,e
        set 7,l
        ld h,SDR_DSIG
        ld (hl),a               ; the right end's byte
        ld b,0                  ; B = splits
        ld a,(sd_sgn)
        or a
        jr nz,.neg
.pos:   ld a,(sd_lo)            ; k = hi-1 down to lo
        cp c
        jr z,.done
        dec c
        ld a,c
        add a,a
        add a,sd_dk&255
        ld l,a
        ld h,SD_VARS/256
        ld a,(sd_w+1)           ; x = w + |D| (low bytes)
        add a,(hl)
        call .put               ; left region C
        inc b
        ld a,b
        cp 3
        jr nz,.pos
        jr .done
.neg:   ld a,(sd_lo)            ; k = hi up to lo-1
        cp c
        jr z,.done
        ld a,c
        add a,a
        add a,sd_dk&255
        ld l,a
        ld h,SD_VARS/256
        ld d,(hl)
        ld a,(sd_w+1)
        cpl                     ; 1 - w - |D| = ~w - |D| + 2 ... (low byte: -w = ~w + 1)
        add a,2
        sub d
        inc c
        call .put               ; left region k + 1
        inc b
        ld a,b
        cp 3
        jr nz,.neg
.done:  ld a,b
        or $80
        ld l,e
        ld h,SDR_DSIG
        ld (hl),a
        ret
; .put: split B (0-2) of row E at x A, the left side region C
.put:   ld d,a
        ld a,SDR_X1
        add a,b
        ld h,a
        ld l,e
        ld (hl),d               ; x
        push hl
        call .pat
        pop hl
        set 7,l
        ld (hl),a               ; the byte left of it
        ret
; .pat: A = the byte of region C's pattern at row E
.pat:   ld a,c
        add a,sd_reg&255
        ld l,a
        ld h,SD_VARS/256
        ld a,(hl)
        and 15
        ld d,a
        ld l,e
        ld h,SDR_RY
        ld a,(hl)
        or d
        ld l,a
        ld h,SD_VARS/256
        ld a,(hl)
        ret

; ---------------------------------------------------------------------
; sd2_pass (internal): write the rows that differ, in address order.
; Main set: B rows left, DE into the order; the uniform rows' word in
; the alternate DE; IX the return from a run of pushes. Views of whole
; thirds step the row's end by -32 (HL'); others read it from the order.
;@ sd2_pass()
;@   clobbers AF BC DE HL BC' DE' HL' IX
;@   cost 1000..60000
;@   stack 2
;@   internal
sd2_pass:
        call sd2_scr
        sub $40
        ld (.dl+1),a
        ld (sd_dl),a
        ld a,h
        ld (.sp+1),a
        ld (.fp+1),a
        ld (sd_scr),a
        xor a
        ld (sd_written),a
        ; keep the 32 bytes below the view's lowest row
        ld a,(sd_nr)
        dec a
        or $80
        ld l,a
        ld h,SDR_ORD
        ld e,(hl)               ; the last row in order: its end
        ld h,SDR_SIG0
        ld d,(hl)
        ld a,(sd_dl)
        add a,d
        ld d,a
        ld a,(sd_nc)
        add a,32
        ld l,a
        ld a,e
        sub l
        ld l,a
        ld a,d
        sbc a,0
        ld h,a                  ; end - nc - 32
        ld (sd_keep),hl
        ld de,sd_kept
        ld bc,32
        ldir
        ld a,(frames)
        ld (.fr+1),a
        ld (sd_sp),sp
        ld a,(sd_nr)
        ld b,a
        ld de,SDR_ORD*256
.row:   ld a,(de)               ; r
        ld l,a
        ld h,SDR_DSIG
        ld a,(hl)               ; its content
.sp:    ld h,0                  ; what this screen shows (patched)
        cp (hl)
        jr nz,.wr
.next:  inc e
        djnz .row
        ld sp,(sd_sp)
        ld a,(frames)           ; an interrupt while the last row was
        ld hl,.fr+1             ; written: put back what lies below it
        cp (hl)
        ret z
        ld hl,sd_kept
        ld de,(sd_keep)
        ld bc,32
        ldir
        ret
.wr:    ld c,a
        bit 7,a                 ; (rows with splits: always drawn)
        jr z,.w1
        ld a,$FF
.w1:    ld (hl),a               ; this screen shows it now
        ld hl,sd_written
        inc (hl)
        ld a,e                  ; the row's end
        or $80
        ld l,a
        ld h,SDR_ORD
        ld a,(hl)
        ld h,SDR_SIG0
        ld h,(hl)
        ld l,a
        ld a,h
.dl:    add a,0                 ; + base - $40 (patched)
        ld h,a
        bit 7,c
        jr nz,.mix
        ld a,(de)               ; the pattern's byte at the row: RY[r] | p
        exx
        ld l,a
        ld h,SDR_RY
        ld a,(hl)
        exx
        or c
        exx
        ld l,a
        ld h,SD_VARS/256
        ld d,(hl)
        ld e,d
        exx
        ld sp,hl
        exx                     ; (the pushes: DE')
        ld ix,.back
.pe:    jp sd_pushes            ; (patched: the run for a whole row)
.back:  ld sp,(sd_sp)
        exx
.chk:   ld a,(frames)           ; an interrupt: the next row's bytes may
.fr:    cp 0                    ; have been written by it
        jr z,.next
        ld (.fr+1),a
        ld a,b
        dec a
        jr z,.next              ; (the last row: sd_kept covers it)
        inc e
        ld a,(de)
        dec e
        ld l,a
.fp:    ld h,0                  ; (patched: this screen's page)
        ld (hl),$FE
        jr .next
.mix:   ld a,c                  ; one split: inline, the row in one pass
        cp $81
        jr nz,.mixg
        ld a,(de)               ; r
        exx
        ld l,a
        ld h,SDR_X1
        ld a,(hl)               ; x
        set 7,l
        ld b,(hl)               ; B' = the byte left of it
        ld h,SDR_DSIG
        ld e,(hl)               ; DE' = the right end's byte twice
        ld d,e
        ld c,a
        and 7
        add a,sd_mask&255
        ld l,a
        ld h,SD_VARS/256
        ld a,e                  ; the split byte: R ^ ((R ^ L) & mask)
        xor b
        and (hl)
        xor e
        ld h,a
        ld a,c                  ; bx / 2 (its word); carry: bx odd
        rrca
        rrca
        rrca
        and 31
        srl a
        ld c,a                  ; C' = words left of the split's word
        jr c,.odd
        ld a,h                  ; even: (bx, bx+1) = (split, right)
        ld iyl,a
        ld a,e
        ld iyh,a
        jr .w2r
.odd:   ld a,b                  ; odd: (bx-1, bx) = (left, split)
        ld iyl,a
        ld a,h
        ld iyh,a
.w2r:   exx
        ld sp,hl                ; the row's end
        exx
        ld a,(sd_nh1)           ; the words right of it: nc/2 - 1 - C'
        sub c
        ld l,a
        ld a,sd_pushend&255
        sub l
        ld l,a
        ld h,sd_pushend/256
        ld ix,.r2
        jp (hl)
.r2:    push iy                 ; the split's word
        ld d,b
        ld e,b
        ld a,sd_pushend&255
        sub c
        ld l,a
        ld ix,.r3
        jp (hl)
.r3:    ld sp,(sd_sp)
        exx
        jp .chk
.mixg:  ld a,(de)
        ld (sd_r),a
        call sd2_mixed          ; (SP is the real stack here)
        jp .chk

; sd2_mixed (internal): write row sd_r (HL = its end) with its splits,
; right to left: runs of the current byte by PUSH, each split's byte
; pushed with the byte left of it.
;@ sd2_mixed(HL=row_end:ptr)
;@   clobbers AF HL IX
;@   cost 300..1200
;@   stack 8
;@   internal
sd2_mixed:
        push bc
        push de
        ld (sd_mret),sp
        ld a,(sd_nc)
        ld (sd_col),a
        ld c,a
        ld a,l                  ; the start = end - nc
        sub c
        ld l,a
        jr nc,$+3
        dec h
        ld (sd_rs),hl
        ld a,(sd_r)
        ld l,a
        ld h,SDR_DSIG
        ld a,(hl)
        and 3
        ld (sd_ns),a
        set 7,l
        ld a,(hl)               ; the right end's byte
        ld (sd_cur),a
        ld b,SDR_X1             ; B = the split's page
.sp1:   ld a,(sd_ns)
        or a
        jp z,.fin
        dec a
        ld (sd_ns),a
        ld a,(sd_col)
        or a
        jp z,.out               ; nothing left to write
        ld a,(sd_r)
        ld l,a
        ld h,b
        inc b
        ld c,(hl)               ; x
        set 7,l
        ld a,(hl)
        ld (sd_t),a             ; the byte left of it
        ld a,c
        and 7
        ld (sd_t+2),a
        ld a,c
        rrca
        rrca
        rrca
        and 31
        ld c,a                  ; bx
        ld a,(sd_col)
        dec a
        cp c
        jr nc,.b1
        ld c,a                  ; at most col - 1 (two splits in a byte)
.b1:    ld a,c
        ld (sd_t+3),a
        ld a,(sd_col)
        sub c
        srl a                   ; words: (col - bx) / 2
        push bc
        call nz,.run
        pop bc
        ld a,(sd_t+2)           ; the split byte: cur ^ ((cur ^ left) & mask)
        add a,sd_mask&255
        ld l,a
        ld h,SD_VARS/256
        ld a,(sd_cur)
        ld e,a
        ld a,(sd_t)
        xor e
        and (hl)
        xor e
        ld d,a
        ld a,(sd_t+3)
        or a
        jr nz,.pw
        ld hl,(sd_rs)           ; bx = 0: the byte alone, and done
        ld (hl),d
        xor a
        ld (sd_col),a
        jr .out
.pw:    ld hl,(sd_rs)           ; SP = start + bx + 1: (bx, bx-1) = (split, left)
        inc a
        add a,l
        ld l,a
        jr nc,$+3
        inc h
        ld a,(sd_t)
        ld e,a
        ld (sd_mrun),sp
        ld sp,hl
        push de
        ld sp,(sd_mrun)
        ld a,(sd_t+3)
        dec a
        ld (sd_col),a
        ld a,(sd_t)
        ld (sd_cur),a
        jp .sp1
.fin:   ld a,(sd_col)           ; the rest: col / 2 words, an odd byte alone
        srl a
        call nz,.run
        ld a,(sd_col)
        or a
        jr z,.out
        ld hl,(sd_rs)
        ld a,(sd_cur)
        ld (hl),a
.out:   pop de
        pop bc
        ret
; .run: A words of the current byte, pushed from start + col down
.run:   ld (sd_t+1),a
        ld c,a
        ld b,0
        ld hl,(sd_rs)
        ld a,(sd_col)
        add a,l
        ld l,a
        jr nc,$+3
        inc h
        ld a,(sd_cur)
        ld d,a
        ld e,a
        ld (sd_mrun),sp
        ld sp,hl
        ld hl,sd_pushend
        or a
        sbc hl,bc
        ld ix,.rb
        jp (hl)
.rb:    ld sp,(sd_mrun)
        ld a,(sd_col)
        ld hl,sd_t+1
        sub (hl)
        sub (hl)
        ld (sd_col),a
        ret

sd_mret     equ SD_VARS+$60     ; sd2_mixed's stack, .run's
sd_mrun     equ SD_VARS+$62
sd_keep     equ SD_VARS+$64     ; where the 32 bytes below the view were
sd_kept     equ SD_ROWS+$780    ; (spare half page)

; The push block: 16 pushes, entered at sd_pushend - words (its low
; byte never borrows).
        align 32
sd_pushes:
        rept 16
        push de
        endr
sd_pushend:
        jp (ix)

; ---------------------------------------------------------------------
; sd_poly: HL = a sd_poly: a convex polygon (3-8 vertices, screen x, y
; as i16, |coordinates| < 16384) filled with its pattern, clipped to
; the view; its rows are marked (sd_mark). NZ: something was drawn.
; Each edge is walked from its top (16.16 steps; a row's x is the
; edge's x at the row, rounded), each row filled from the leftmost to
; the rightmost x found. Uses the row arrays of sd_horizon as scratch:
; call it after sd_horizon in a frame.
;@ sd_poly(HL=poly:ptr<sd_shape>) -> NZ=drawn:bool
;@   clobbers AF BC DE HL BC' DE' HL' IX IY
;@   cost 1500..3000 + 2000..5000 per edge + 300..400 per row + 11 per byte
;@   stack 12
; ---------------------------------------------------------------------
sd_poly:
        xor a
; sd2_poly (internal): sd_poly in mode A: 0 pixels, 2 the rows' spans
; only (sd_cpoly's: XL..XR of the rows sd_pr0.. in the SDR_X1 pages, the
; same as mode 0's but biased by $8000; no marks, no fill).
;@ sd2_poly(HL=poly:ptr<sd_shape>, A=mode:u8) -> NZ=drawn:bool
;@   clobbers AF BC DE HL BC' DE' HL' IX IY
;@   cost 1500..3000 + 1500..5000 per edge + 150..400 per row
;@   stack 12
;@   internal
sd2_poly:
        ld (sd_pmode),a
        push hl
        pop ix
        ld a,(ix+1)
        and 15
        ld (sd_ppat),a
        ld a,(ix+0)
        cp 3
        jp c,sd2_none
        cp 9
        jp nc,sd2_none
        ld (sd_pn),a
        ld b,a                  ; the rows: min and max y
        ld hl,$7FFF
        ld (sd_py),hl
        ld hl,$8000
        ld (sd_py+2),hl
        push ix
        pop iy
.mm:    ld l,(iy+4)
        ld h,(iy+5)
        ld de,(sd_py)
        call sd2_lt
        jr nc,.m1
        ld (sd_py),hl
.m1:    ld de,(sd_py+2)
        ex de,hl
        call sd2_lt             ; max < y ?
        ex de,hl
        jr nc,.m2
        ld (sd_py+2),hl
.m2:    ld de,4
        add iy,de
        djnz .mm
        ; clip to the view's rows
        ld a,(sd_y0)
        ld e,a
        ld d,0
        ld hl,(sd_py)
        call sd2_lt             ; top < y0: top = y0
        jr nc,.c1
        ld (sd_py),de
.c1:    ld a,(sd_nr)
        add a,e
        dec a
        ld e,a                  ; y0 + nr - 1
        ld hl,(sd_py+2)
        ex de,hl
        call sd2_lt             ; last < bottom: bottom = last
        jr nc,.c2
        ld (sd_py+2),hl
.c2:    ld hl,(sd_py+2)
        ld de,(sd_py)
        call sd2_lt
        jp c,sd2_none           ; bottom < top: not in the view
        ; the rows' x ranges: XL = $7FFF, XR = $8000
        ld a,(sd_py)
        ld (sd_pyr),a
        ld a,(sd_py+2)
        ld hl,sd_y0
        sub (hl)
        ld c,a                  ; the last row's r
        ld a,(sd_py)
        sub (hl)
        ld (sd_pr0),a           ; the first's
        ld l,a
        ld a,c
        sub l
        inc a
        ld b,a
        ld (sd_prn),a
        ld a,(sd_pmode)         ; (mode 2: biased by $8000)
        or a
        ld c,$7F
        jr z,$+4
        ld c,$FF
        ld d,c
        inc d
.in:    ld h,SDR_X1
        ld (hl),$FF
        set 7,l
        ld (hl),c
        inc h
        ld (hl),d
        res 7,l
        ld (hl),$00
        inc l
        djnz .in
        ; the edges
        ld a,(sd_pn)
        ld b,a
        push ix
        pop iy
.ed:    push bc
        push iy
        ld l,(iy+2)             ; this vertex
        ld h,(iy+3)
        ld (sd_ea),hl
        ld l,(iy+4)
        ld h,(iy+5)
        ld (sd_ea+2),hl
        dec b
        jr nz,.nx
        push ix                 ; the last: to vertex 0
        pop iy
        jr .nx1
.nx:    ld de,4
        add iy,de
.nx1:   ld l,(iy+2)
        ld h,(iy+3)
        ld (sd_eb),hl
        ld l,(iy+4)
        ld h,(iy+5)
        ld (sd_eb+2),hl
        call sd2_edge
        pop iy
        ld de,4
        add iy,de
        pop bc
        djnz .ed
        ; mark and fill the rows (mode 2: the spans only, NZ)
        ld a,(sd_pmode)
        or a
        ret nz
        ld a,(sd_py)
        ld e,a
        ld a,(sd_py+2)
        ld d,e
        ld e,a
        ld a,d
        call sd_mark
.cf:    ld a,(sd_pr0)
        ld (sd_pr),a
.fr:    ld a,(sd_pr)
        ld l,a
        ld h,SDR_X1
        ld e,(hl)               ; XL
        set 7,l
        ld d,(hl)
        inc h
        ld b,(hl)               ; XR
        res 7,l
        ld c,(hl)
        ld h,b
        ld l,c
        call sd2_span
        ld hl,sd_pr
        inc (hl)
        ld hl,sd_pyr
        inc (hl)
        ld hl,sd_prn
        dec (hl)
        jr nz,.fr
        or 1
        ret

sd2_none:
        xor a
        ret

sd_ppat     equ SD_VARS+$66     ; sd_poly: the pattern, vertices,
sd_pn       equ SD_VARS+$67
sd_pyr      equ SD_VARS+$68     ; the row being filled (y), its r
sd_pr       equ SD_VARS+$69
sd_pr0      equ SD_VARS+$6A     ; the first row's r, the rows left
sd_prn      equ SD_VARS+$6B
sd_ea       equ SD_VARS+$78     ; an edge: x, y of each end (i16)
sd_eb       equ SD_VARS+$7C
sd_py       equ SD_VARS+$2E     ; top, bottom (i16 each); (sd_poly
sd_acc      equ SD_VARS+$2A     ; reuses sd_horizon's thresholds) the
sd_stp      equ SD_VARS+$26     ; edge's x (16.16) and its step

; sd2_span (internal): fill row sd_pyr from DE to HL (i16, inclusive),
; clipped to the view's columns, with the polygon's pattern.
;@ sd2_span(DE=x0:i16, HL=x1:i16)
;@   clobbers AF BC DE HL
;@   cost 100..450 + 11 per byte
;@   stack 6
;@   internal
sd2_span:
        push hl
        ld a,(sd_c0)            ; x0 = max(x0, the view's left)
        add a,a
        add a,a
        add a,a
        ld l,a
        ld h,0
        ex de,hl
        call sd2_lt             ; x0 < left ?
        jr nc,.a
        ex de,hl
.a:     ex de,hl                ; DE = x0
        pop hl
        push de
        ld a,(sd_c0)            ; x1 = min(x1, the view's right)
        add a,a
        add a,a
        add a,a
        ld e,a
        ld a,(sd_w1)
        add a,e
        ld e,a
        ld d,0
        ex de,hl                ; HL = right, DE = x1
        call sd2_lt             ; right < x1 ?
        jr c,.b
        ex de,hl
.b:     pop de                  ; DE = x0, HL = x1
        call sd2_lt             ; x1 < x0: nothing
        ret c
        ld a,(sd_pyr)           ; the pattern's byte at this row
        and 7
        add a,a
        add a,a
        add a,a
        add a,a
        ld b,a
        ld a,(sd_ppat)
        or b
        or $80
        ld c,l
        ld l,a
        ld h,SD_VARS/256
        ld a,(hl)
        ld (gx_pat),a
        ld a,(sd_pyr)
        ld l,c
        ld c,a
        ld a,e
        ld e,l
        jp gx_hline

; sd2_edge (internal): the edge sd_ea - sd_eb: its x at every row it
; crosses (rows sd_py..sd_py+2), each widening that row's XL..XR.
; x(y) = xa + (xb - xa) (y - ya) / (yb - ya), stepped in 16.16 from the
; first row in the view, rounded to the nearest pixel.
;@ sd2_edge()
;@   clobbers AF BC DE HL BC' DE' HL'
;@   cost 150..6000 + 110..130 per row
;@   stack 8
;@   internal
sd2_edge:
        ld hl,(sd_ea+2)         ; top end first
        ld de,(sd_eb+2)
        call sd2_lt
        jr c,.ok
        ret z                   ; (equal y: horizontal, the others cover it)
        ld hl,(sd_ea)           ; swap the ends
        ld de,(sd_eb)
        ld (sd_ea),de
        ld (sd_eb),hl
        ld hl,(sd_ea+2)
        ld de,(sd_eb+2)
        ld (sd_ea+2),de
        ld (sd_eb+2),hl
.ok:    ; rows: ys = max(ya, top), ye = min(yb, bottom); none if ys > ye
        ld hl,(sd_ea+2)
        ld de,(sd_py)
        call sd2_lt
        jr nc,.s1
        ex de,hl
.s1:    ld (sd_t),hl            ; ys
        ld hl,(sd_eb+2)
        ld de,(sd_py+2)
        ex de,hl
        call sd2_lt             ; bottom < yb ?
        jr c,.s2
        ex de,hl
.s2:    ld (sd_t+2),hl          ; ye (HL)
        ld de,(sd_t)
        call sd2_lt
        ret c                   ; ye < ys
        ld a,(sd_pmode)         ; mode 2: sd_cpoly's hook first (cells.asm's
        or a                    ; sd3_off: an edge beside the view), which
        jr z,.st                ; goes on at .st or returns
        ld hl,(sd_off)
        jp (hl)
.st:    ; the step: (xb - xa) * 65536 / (yb - ya), signed 16.16
        ld hl,(sd_eb+2)
        ld de,(sd_ea+2)
        or a
        sbc hl,de
        ld b,h
        ld c,l                  ; BC = dy > 0
        ld (sd_edy),bc
        ld hl,(sd_eb)
        ld de,(sd_ea)
        or a
        sbc hl,de               ; dx
        ld a,h
        ld (sd_esg),a
        call sd2_abs
        ld (sd_edx),hl
        ld a,(sd_pmode)         ; mode 2 and dy < 256: the same 16.16 step
        or a                    ; and start by 8-bit divisions
        jr z,.ex
        ld a,b
        or a
        jr nz,.ex
        ld e,c                  ; step = (|dx| << 16) / dy: q = |dx| / dy,
        call mx_div16_8         ; then two bytes of fraction from the
        push hl                 ; remainders
        ld h,a
        ld l,0
        call mx_div16_8
        ld d,l
        ld h,a
        ld l,0
        call mx_div16_8
        ld h,d                  ; HL = the fraction
        pop de                  ; DE = q
        ld a,(sd_esg)
        call sd2_neg32s
        ld (sd_stp),hl
        ld (sd_stp+2),de
        ld a,(sd_t)             ; k = ys - ya < 256: |dx| k / dy (u16)
        ld hl,sd_ea+2
        sub (hl)
        ld hl,0
        jr z,.sg
        ld bc,(sd_edx)
        call mx_mul16x8u        ; A:HL = |dx| k
        ld c,l
        ld l,h
        ld h,a
        ld a,(sd_edy)
        ld e,a
        call mx_div16_8         ; (A:H) / dy, the remainder
        ld b,l
        ld h,a
        ld l,c
        call mx_div16_8         ; (r:L) / dy
        ld h,b
        jr .sg
.ex:    ex de,hl
        ld hl,0                 ; DEHL = |dx| << 16
        call mx_div32_16
        ld a,(sd_esg)
        call sd2_neg32s         ; signed by dx
        ld (sd_stp),hl
        ld (sd_stp+2),de
        ; the start: xa + (xb - xa) (ys - ya) / dy, + 1/2
        ld hl,(sd_t)
        ld de,(sd_ea+2)
        or a
        sbc hl,de               ; k = ys - ya >= 0
        jr z,.sg                ; (0: the start is xa)
        ld de,(sd_edx)
        call mx_mul16           ; DEHL = |dx| k
        ld bc,(sd_edy)
        call mx_div32_16        ; HL = |dx| k / dy (< 32768)
.sg:    ld a,(sd_esg)
        rlca
        jr nc,.p
        ex de,hl
        ld hl,0
        or a
        sbc hl,de
.p:     ld de,(sd_ea)
        add hl,de               ; x at ys
        ld (sd_acc+2),hl
        ld hl,$8000
        ld (sd_acc),hl          ; + 1/2
        ; the rows ys..ye: r = ys - y0
        ld a,(sd_t)
        ld hl,sd_y0
        sub (hl)
        ld (sd_er),a
        ld a,(sd_t+2)
        ld hl,(sd_t)
        sub l
        inc a
        ld b,a                  ; rows
        ld a,(sd_pmode)
        or a
        jr nz,.fast
.row:   push bc
        ld a,(sd_er)
        ld l,a
        ld h,SDR_X1
        ld de,(sd_acc+2)        ; x
        ld c,(hl)               ; XL
        set 7,l
        ld b,(hl)
        push hl
        ld h,b
        ld l,c
        ex de,hl                ; HL = x, DE = XL
        call sd2_lt
        pop de                  ; DE = &XL high
        jr nc,.r1
        ex de,hl
        ld (hl),d               ; XL = x
        res 7,l
        ld (hl),e
        set 7,l
        ex de,hl
.r1:    ex de,hl                ; HL = &XL high, DE = x
        inc h                   ; &XR high
        ld b,(hl)
        res 7,l
        ld c,(hl)
        push hl
        ld h,b
        ld l,c                  ; HL = XR
        call sd2_lt             ; XR < x ?
        pop hl
        jr nc,.r2
        ld (hl),e
        set 7,l
        ld (hl),d
.r2:    ld hl,(sd_acc)          ; x += step
        ld de,(sd_stp)
        add hl,de
        ld (sd_acc),hl
        ld hl,(sd_acc+2)
        ld de,(sd_stp+2)
        adc hl,de
        ld (sd_acc+2),hl
        ld hl,sd_er
        inc (hl)
        pop bc
        djnz .row
        ret
; mode 2's rows: XL, XR biased by $8000 (so compared unsigned); x in
; DE (biased), its fraction in HL', the steps in BC and DE', the rows
; left in B'
.fast:  ld a,b
        exx
        ld b,a
        ld hl,$8000
        ld de,(sd_stp)
        exx
        ld bc,(sd_stp+2)
        ld de,(sd_acc+2)
        ld a,d
        xor $80
        ld d,a
        ld a,(sd_er)
        ld l,a
        ld h,SDR_X1
.f0:    ld a,e                  ; x < XL: XL = x
        sub (hl)
        set 7,l
        ld a,d
        sbc a,(hl)
        jr nc,.f1
        ld (hl),d
        res 7,l
        ld (hl),e
        set 7,l
.f1:    inc h                   ; XR < x: XR = x
        res 7,l
        ld a,(hl)
        sub e
        set 7,l
        ld a,(hl)
        sbc a,d
        jr nc,.f2
        ld (hl),d
        res 7,l
        ld (hl),e
.f2:    dec h
        res 7,l
        inc l
        exx
        add hl,de
        exx
        ex de,hl
        adc hl,bc
        ex de,hl
        exx
        dec b
        exx
        jr nz,.f0
        ret

sd_edy      equ SD_VARS+$20     ; an edge's dy, |dx|, dx's sign, row
sd_edx      equ SD_VARS+$22
sd_esg      equ SD_VARS+$24
sd_er       equ SD_VARS+$25

; sd2_abs (internal): HL = |HL|.
;@ sd2_abs(HL=v:i16) -> HL=mag:u16
;@   clobbers AF DE
;@   cost 20..50
;@   internal
sd2_abs:
        bit 7,h
        ret z
        ex de,hl
        ld hl,0
        or a
        sbc hl,de
        ret

; sd2_neg32s (internal): DEHL negated if A's bit 7 is set.
;@ sd2_neg32s(DEHL=v:u32, A=sign:u8) -> DEHL=v:i32
;@   clobbers AF BC
;@   cost 20..80
;@   internal
sd2_neg32s:
        rlca
        ret nc
        xor a
        sub l
        ld l,a
        ld a,0
        sbc a,h
        ld h,a
        ld a,0
        sbc a,e
        ld e,a
        ld a,0
        sbc a,d
        ld d,a
        ret

; sd2_lt (internal): Carry if HL < DE (signed), Z if equal.
;@ sd2_lt(HL=a:i16, DE=b:i16) -> C=lt:bool, Z=eq:bool
;@   clobbers AF
;@   cost 40..60
;@   internal
sd2_lt:
        ld a,h
        xor d
        jp m,.d
        push hl
        or a
        sbc hl,de
        pop hl
        ret
.d:     ld a,h                  ; signs differ: a < b iff a < 0
        rlca                    ; (NZ: they differ)
        ret

sd_pmode    equ SD_VARS+$6C     ; sd2_poly's mode (0 pixels, 2 spans for cells.asm)
sd_off      equ SD_VARS+$6E     ; mode 2: sd2_edge's hook (sd_cpoly sets it)
